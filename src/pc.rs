//! How this PC does: processor, memory, disk, graphics. All of it as any user may ask, without a driver: no
//! temperatures (what those take is seen in Argus: administrator's rights and a driver).

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::FILETIME;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::{PCWSTR, w};

use crate::look::Tone;
use crate::top::{Cell, Graph};
use crate::win::wide;

/// How often it is asked, and how many of the answers are kept: a minute.
const EVERY: Duration = Duration::from_secs(2);
const KEPT: usize = 30;
/// Not looked at for longer than this: what was before is not drawn on.
const GAP: Duration = Duration::from_secs(10);
const DISKS: Duration = Duration::from_secs(30);
/// The graphics counters may take no more than one part in this many of a core.
const SHARE: u32 = 200;
/// So often without an answer, the adapter is looked for anew (its driver was changed, or it was).
const LOST: u32 = 10;
const G: f64 = (1u64 << 30) as f64;

#[derive(Default)]
struct Kept(VecDeque<f32>);

impl Kept {
    fn add(&mut self, v: f32) {
        if self.0.len() == KEPT {
            self.0.pop_front();
        }
        self.0.push_back(v.clamp(0., 1.));
    }
    fn graph(&self) -> Graph {
        Graph::Line { points: self.0.iter().copied().collect(), most: KEPT }
    }
    /// The middle of the last `n`, if there are as many.
    fn mean(&self, n: usize) -> Option<f32> {
        (self.0.len() >= n).then(|| self.0.iter().rev().take(n).sum::<f32>() / n as f32)
    }
}

pub struct Pc {
    /// Idle and all, when it was asked last.
    times: Option<(u64, u64)>,
    cpu: Kept,
    ram: Kept,
    gpu: Kept,
    card: Option<Card>,
    counters: Option<Counters>,
    /// When the graphics counters are asked again.
    next: Instant,
    lost: u32,
    /// It was not looked at for a while.
    anew: bool,
    disk: Option<Cell>,
    disks: Instant,
    last: Option<Instant>,
}

fn percent(v: f32) -> String {
    format!("{}%", (v * 100.).round())
}

impl Pc {
    pub fn new() -> Pc {
        let now = Instant::now();
        Pc { times: None, cpu: Kept::default(), ram: Kept::default(), gpu: Kept::default(), card: card(), counters: None, next: now, lost: 0, anew: false, disk: None, disks: now, last: None }
    }

    /// When to read again. How busy it is, is known only from the second time on: that comes soon.
    pub fn next(&self) -> Duration {
        if self.cpu.0.is_empty() { Duration::from_millis(500) } else { EVERY }
    }

    pub fn read(&mut self) -> Vec<Cell> {
        let now = Instant::now();
        if self.last.replace(now).is_some_and(|l| now - l > GAP) {
            (self.times, self.cpu, self.ram, self.gpu) = (None, Kept::default(), Kept::default(), Kept::default());
            self.anew = true;
            if let Some(c) = &mut self.card {
                c.used = None;
            }
        }
        let mut all = vec![self.cpu(), self.ram()];
        if self.disk.is_none() || now >= self.disks {
            self.disk = disk();
            self.disks = now + DISKS;
        }
        all.extend(self.disk.clone());
        all.extend(self.gpu());
        all
    }

    fn cpu(&mut self) -> Cell {
        if let Some(t) = times() {
            if let Some(p) = self.times.replace(t).and_then(|l| busy(l, t)) {
                self.cpu.add(p);
            }
        }
        let most = self.cpu.0.iter().copied().fold(0., f32::max);
        let now = self.cpu.0.back();
        Cell {
            name: "CPU".into(),
            value: now.map_or("–".into(), |p| percent(*p)),
            sub: if now.is_some() { format!("1분 최고 {}", percent(most)) } else { String::new() },
            // Not for a moment's work: half a minute.
            tone: if self.cpu.mean(KEPT / 2).is_some_and(|m| m >= 0.9) { Tone::High } else { Tone::Calm },
            graph: self.cpu.graph(),
            tip: "CPU를 얼마나 쓰는지 (최근 1분)".into(),
        }
    }

    fn ram(&mut self) -> Cell {
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if unsafe { GlobalMemoryStatusEx(&mut m) }.is_err() || m.ullTotalPhys == 0 {
            return Cell { name: "RAM".into(), value: "–".into(), ..Default::default() };
        }
        let (all, free) = (m.ullTotalPhys as f64, m.ullAvailPhys as f64);
        let p = 1. - (free / all) as f32;
        self.ram.add(p);
        let calm = self.ram.mean(5.min(self.ram.0.len())).unwrap_or(p);
        let own = if calm >= 0.95 { Tone::Near } else if calm >= 0.85 { Tone::High } else { Tone::Calm };
        // What programs were promised, used or not: at its end they fail, however much memory is free.
        let (most, left) = (m.ullTotalPageFile as f64, m.ullAvailPageFile as f64);
        let short = promised(left, most);
        let mut tip = format!("메모리 {:.1}GB 가운데 {:.1}GB 남음 (최근 1분)\r\n프로그램들이 잡아 둔 것 {:.1}GB, 한도 {:.1}GB", all / G, free / G, (most - left) / G, most / G);
        if short != Tone::Calm {
            tip += "\r\n한도에 닿으면 프로그램이나 화면이 멈출 수 있어요. 안 쓰는 것을 닫아 주세요";
        }
        Cell {
            name: "RAM".into(),
            value: percent(p),
            sub: if short as u8 > own as u8 { format!("한도까지 {:.1}G", left / G) } else { format!("{:.1}/{}G", (all - free) / G, size(all / G)) },
            tone: if short as u8 > own as u8 { short } else { own },
            graph: self.ram.graph(),
            tip,
        }
    }

    fn gpu(&mut self) -> Option<Cell> {
        let card = self.card.as_ref()?;
        let now = Instant::now();
        let mut used = None;
        if self.times.is_some() && now >= self.next && !self.cpu.0.is_empty() {
            // The counters take most of a second to open: only once all the rest was shown.
            if let Some(c) = &mut self.counters {
                let from = Instant::now();
                let read = c.read(&card.key);
                self.next = now + (from.elapsed() * SHARE).clamp(EVERY / 2, Duration::from_secs(60));
                match read {
                    // Since long ago: not how busy it is now.
                    Some(_) if std::mem::take(&mut self.anew) => {}
                    Some((p, m)) => {
                        self.gpu.add(p);
                        used = Some(m);
                        self.lost = 0;
                    }
                    None => self.lost += 1,
                }
            } else {
                // Read from the next time on: what it did since just now is nothing.
                self.counters = Counters::open();
                if self.counters.is_none() {
                    // Windows has none: nothing can be said of it.
                    self.card = None;
                    return None;
                }
            }
            if self.lost > LOST {
                (self.lost, self.counters, self.gpu) = (0, None, Kept::default());
                self.card = crate::pc::card();
                self.next = now + Duration::from_secs(60);
            }
        }
        let card = self.card.as_mut()?;
        if let Some(m) = used {
            card.used = m;
        }
        // One that shares the PC's memory has none of its own worth telling of.
        let own = card.memory >= 1 << 29;
        let full = card.used.filter(|_| own).map_or(0., |u| u as f64 / card.memory as f64);
        Some(Cell {
            name: "GPU".into(),
            // Asked without an answer: what it was before is not what it is.
            value: self.gpu.0.back().filter(|_| self.lost == 0).map_or("–".into(), |p| percent(*p)),
            sub: if own { format!("{}/{}G", card.used.map_or("–".into(), |u| format!("{:.1}", u as f64 / G)), size(card.memory as f64 / G)) } else { "내장 그래픽".into() },
            tone: if full >= 0.95 { Tone::High } else { Tone::Calm },
            graph: self.gpu.graph(),
            tip: format!("{} (최근 1분)", card.name),
        })
    }
}

/// 15.8, 127.
fn size(g: f64) -> String {
    if g < 99.95 { format!("{g:.1}").trim_end_matches(".0").to_owned() } else { format!("{g:.0}") }
}

/// Idle and all time of all cores since Windows was started.
fn times() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = <(FILETIME, FILETIME, FILETIME)>::default();
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let n = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
    // The kernel's has the idle time in it.
    Some((n(idle), n(kernel) + n(user)))
}

fn busy(from: (u64, u64), to: (u64, u64)) -> Option<f32> {
    let (idle, all) = (to.0.saturating_sub(from.0), to.1.saturating_sub(from.1));
    (all > 0).then(|| 1. - (idle as f64 / all as f64).min(1.) as f32)
}

/// How close programs are to the most they can be promised (memory and page file).
fn promised(left: f64, most: f64) -> Tone {
    match left / most.max(1.) {
        p if p < 0.05 => Tone::Near,
        p if p < 0.1 => Tone::High,
        _ => Tone::Calm,
    }
}

/// How bad it is with so much free of so much.
fn room(free: f64, all: f64) -> Tone {
    let (left, full) = (free / G, 1. - free / all);
    if left < 5. || (full >= 0.95 && left < 10.) {
        Tone::Near
    } else if left < 10. || (full >= 0.9 && left < 20.) {
        Tone::High
    } else {
        Tone::Calm
    }
}

/// The PC's own disks: the one with the least room if that is a worry, else the one Windows is on.
fn disk() -> Option<Cell> {
    let own = std::env::var("SystemDrive").ok().and_then(|d| d.chars().next()).unwrap_or('C').to_ascii_uppercase();
    let there = unsafe { GetLogicalDrives() };
    let mut all: Vec<(char, f64, f64)> = Vec::new();
    for letter in ('A'..='Z').filter(|c| there >> (*c as u32 - 'A' as u32) & 1 != 0) {
        let root = wide(&format!("{letter}:\\"));
        let (mut free, mut size) = (0u64, 0u64);
        const FIXED: u32 = 3;
        unsafe {
            if GetDriveTypeW(PCWSTR(root.as_ptr())) == FIXED && GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), Some(&mut free), Some(&mut size), None).is_ok() && size > 0 {
                all.push((letter, free as f64, size as f64));
            }
        }
    }
    shown(&all, own)
}

fn shown(all: &[(char, f64, f64)], own: char) -> Option<Cell> {
    let (letter, free, size) = *all.iter().max_by_key(|(l, free, size)| {
        let tone = room(*free, *size);
        // Of those that are a worry the fullest.
        (tone as u8, if tone == Tone::Calm { (*l == own) as i64 } else { -*free as i64 })
    })?;
    let full = 1. - free / size;
    let left = |free: f64| format!("{}G 남음", self::size(free / G));
    Some(Cell {
        name: format!("{letter}:"),
        // Not 100 % while there is some room.
        value: format!("{}%", ((full * 100.).round() as u32).min(if free > 0. { 99 } else { 100 })),
        sub: left(free),
        tone: room(free, size),
        graph: Graph::Bar(full as f32),
        tip: all.iter().map(|(l, free, size)| format!("{l}: {}GB 가운데 {}", self::size(size / G), left(*free))).collect::<Vec<_>>().join("\r\n"),
    })
}

struct Card {
    /// How the counters name it.
    key: String,
    name: String,
    /// Its own memory, and how much of that is used by all programs.
    memory: u64,
    used: Option<u64>,
}

/// The one with the most memory of its own.
fn card() -> Option<Card> {
    unsafe {
        let f: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let all = (0..).map_while(|i| f.EnumAdapters1(i).ok()).filter_map(|a| a.GetDesc1().ok());
        let d = all.filter(|d| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0).reduce(|a, b| if b.DedicatedVideoMemory > a.DedicatedVideoMemory { b } else { a })?;
        let end = d.Description.iter().position(|c| *c == 0).unwrap_or(d.Description.len());
        Some(Card {
            key: format!("luid_0x{:08x}_0x{:08x}_", d.AdapterLuid.HighPart, d.AdapterLuid.LowPart),
            name: String::from_utf16_lossy(&d.Description[..end]).trim().to_owned(),
            memory: d.DedicatedVideoMemory as u64,
            used: None,
        })
    }
}

/// Windows' own counters of the graphics cards: what the Task Manager shows, too.
struct Counters {
    query: PDH_HQUERY,
    busy: PDH_HCOUNTER,
    memory: Option<PDH_HCOUNTER>,
    /// Eight bytes each: they begin with numbers that want it so.
    buf: Vec<u64>,
}

impl Drop for Counters {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

impl Counters {
    fn open() -> Option<Counters> {
        unsafe {
            let mut c = Counters { query: PDH_HQUERY::default(), busy: PDH_HCOUNTER::default(), memory: None, buf: Vec::new() };
            if PdhOpenQueryW(None, 0, &mut c.query) != 0 {
                std::mem::forget(c);
                return None;
            }
            if PdhAddEnglishCounterW(c.query, w!("\\GPU Engine(*)\\Utilization Percentage"), 0, &mut c.busy) != 0 {
                return None;
            }
            let mut m = PDH_HCOUNTER::default();
            c.memory = (PdhAddEnglishCounterW(c.query, w!("\\GPU Adapter Memory(*)\\Dedicated Usage"), 0, &mut m) == 0).then_some(m);
            // How busy it is, is reckoned from one to the next.
            PdhCollectQueryData(c.query);
            Some(c)
        }
    }

    /// How busy the card `key` is (0 to 1), and how much of its own memory is used.
    fn read(&mut self, key: &str) -> Option<(f32, Option<u64>)> {
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return None;
        }
        // Each program has its own for each engine; the card is as busy as its busiest engine.
        let mut engines: HashMap<String, f64> = HashMap::new();
        self.each(self.busy, |name, v| {
            if let Some(e) = after(name, key) {
                *engines.entry(e.to_owned()).or_default() += v;
            }
        });
        let most = engines.into_values().reduce(f64::max)?;
        let mut used = None;
        if let Some(m) = self.memory {
            self.each(m, |name, v| {
                if after(name, key).is_some() {
                    used = Some(used.unwrap_or(0) + v as u64);
                }
            });
        }
        Some(((most / 100.) as f32, used))
    }

    fn each(&mut self, c: PDH_HCOUNTER, mut to: impl FnMut(&str, f64)) {
        // There may be more of them the moment after it was asked how many.
        for _ in 0..3 {
            let (mut bytes, mut n) = ((self.buf.len() * 8) as u32, 0);
            let at = if self.buf.is_empty() { None } else { Some(self.buf.as_mut_ptr().cast()) };
            match unsafe { PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut bytes, &mut n, at) } {
                PDH_MORE_DATA => self.buf = vec![0; bytes as usize / 8 + 64],
                0 if !self.buf.is_empty() => {
                    let all = unsafe { std::slice::from_raw_parts(self.buf.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(), n as usize) };
                    for i in all.iter().filter(|i| i.FmtValue.CStatus <= 1) {
                        if let Ok(name) = unsafe { i.szName.to_string() } {
                            to(&name, unsafe { i.FmtValue.Anonymous.doubleValue });
                        }
                    }
                    return;
                }
                _ => return,
            }
        }
    }
}

/// "pid_14_luid_0x00000000_0x0000B5B8_phys_0_eng_0_engtype_3D": what comes after the card's own number.
fn after<'a>(name: &'a str, key: &str) -> Option<&'a str> {
    let at = name.find("luid_")?;
    let rest = &name[at..];
    (rest.is_char_boundary(key.len()) && rest[..key.len()].eq_ignore_ascii_case(key)).then(|| &rest[key.len()..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_can_be_asked_without_any_rights() {
        let mut p = Pc::new();
        p.read();
        std::thread::sleep(Duration::from_millis(300));
        let all = p.read();
        assert_eq!((all[0].name.as_str(), all[1].name.as_str()), ("CPU", "RAM"));
        assert!(all[..3].iter().all(|c| c.value.ends_with('%')), "{all:?}");
        assert!(all[2].sub.ends_with("G 남음"), "{all:?}");
    }

    #[test]
    fn how_busy_from_one_time_to_the_next() {
        assert_eq!(busy((100, 200), (150, 400)), Some(0.75));
        assert_eq!(busy((100, 200), (100, 200)), None);
        assert_eq!(busy((100, 200), (400, 400)), Some(0.));
    }

    #[test]
    fn a_disk_is_a_worry_by_what_is_left_and_not_by_its_share_alone() {
        assert_eq!(room(2.7 * G, 238. * G), Tone::Near);
        assert_eq!(room(9. * G, 400. * G), Tone::Near);
        assert_eq!(room(9. * G, 60. * G), Tone::High);
        assert_eq!(room(18. * G, 238. * G), Tone::High);
        assert_eq!(room(180. * G, 4000. * G), Tone::Calm);
        let all = [('C', 100. * G, 238. * G), ('D', 3. * G, 931. * G)];
        let c = shown(&all, 'C').unwrap();
        assert_eq!((c.name.as_str(), c.value.as_str(), c.sub.as_str()), ("D:", "99%", "3G 남음"));
        assert_eq!(shown(&all[..1], 'C').unwrap().value, "58%");
        assert_eq!(shown(&[('C', 90. * G, 238. * G), ('D', 100. * G, 931. * G)], 'C').unwrap().name, "C:");
        assert_eq!(shown(&[('C', 4. * G, 238. * G), ('D', 0.1 * G, 931. * G)], 'C').unwrap().name, "D:");
        assert_eq!(shown(&[], 'C'), None);
    }

    #[test]
    fn memory_can_run_out_while_much_of_it_is_free() {
        assert_eq!([promised(2.4 * G, 17.7 * G), promised(1.5 * G, 17.7 * G), promised(0.5 * G, 17.7 * G)], [Tone::Calm, Tone::High, Tone::Near]);
    }

    #[test]
    fn a_minute_is_kept_and_a_moment_is_no_worry() {
        let mut k = Kept::default();
        (0..40).for_each(|_| k.add(0.5));
        assert_eq!((k.0.len(), k.mean(15)), (KEPT, Some(0.5)));
        let mut p = Pc::new();
        (0..14).for_each(|_| p.cpu.add(1.));
        assert_eq!(p.cpu.mean(15), None);
        k.add(9.);
        assert_eq!(k.0.back(), Some(&1.));
    }

    #[test]
    fn a_counter_is_known_by_its_cards_number() {
        let n = "pid_1416_luid_0x00000000_0x0000B5B8_phys_0_eng_0_engtype_3D";
        assert_eq!(after(n, "luid_0x00000000_0x0000b5b8_"), Some("phys_0_eng_0_engtype_3D"));
        assert_eq!(after(n, "luid_0x00000000_0x0000b5b9_"), None);
        assert_eq!(after("luid_0x", "luid_0x00000000_0x0000b5b9_"), None);
    }

    /// `cargo test --release real_pc -- --ignored --nocapture`: to be held next to what Windows says.
    #[test]
    #[ignore]
    fn real_pc() {
        let mut p = Pc::new();
        for _ in 0..12 {
            let all = p.read();
            println!("{}", all.iter().map(|c| format!("{} {} {}", c.name, c.value, c.sub)).collect::<Vec<_>>().join(" | "));
            std::thread::sleep(p.next());
        }
    }

    #[test]
    fn sizes_are_short() {
        assert_eq!([size(15.76), size(24.), size(127.4), size(2.66)], ["15.8", "24", "127", "2.7"]);
    }
}
