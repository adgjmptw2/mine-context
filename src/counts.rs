//! What was used today, and how fast Claude's answers come: from the records Claude Code and Codex keep. Of what was
//! said nothing is kept.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use crate::follow::{Follow, has};
use crate::homes::{Homes, one};
use crate::top::{Counted, Speed, Used};

pub const EVERY: Duration = Duration::from_secs(5);
/// How often it is looked for new files.
const WALK: Duration = Duration::from_secs(30);
/// So many answers are drawn, and the middle one of so many is how fast it is now.
pub const DRAWN: usize = 40;
const NOW: usize = 5;
/// Shorter ones say little of how fast they came.
const LEAST: u64 = 50;
/// Codex goes on writing in the file of the day a conversation began: the last so many days' are looked at each time,
/// all others seldom.
const DAYS: usize = 7;
const ALL_DAYS: Duration = Duration::from_secs(600);
/// The longest day there is: the clocks are put back in it. What is later than that is of a clock that was wrong.
const DAY: u64 = 25 * 3_600_000;

/// One answer of Claude's: it is written in several lines, each with all of its tokens.
struct Answer {
    used: Used,
    /// When it was asked for and when it ended (ms); none for a helper's.
    from: Option<u64>,
    to: u64,
}

enum Kind {
    /// When something was said to it last.
    Claude { asked: Option<u64> },
    /// The conversation's whole count so far, and what of it is today's.
    Codex { so_far: Used, today: Used },
}

struct One {
    follow: Follow,
    kind: Kind,
}

pub struct Counts {
    claude: Vec<PathBuf>,
    codex: Vec<PathBuf>,
    /// The day that is counted began then.
    midnight: u64,
    files: HashMap<PathBuf, One>,
    answers: HashMap<u64, Answer>,
    walk: Option<Instant>,
    /// When all of Codex's days were looked at.
    all_days: Option<Instant>,
}

#[derive(Deserialize)]
struct Line<'a> {
    #[serde(rename = "type", borrow)]
    kind: Option<&'a str>,
    timestamp: Option<&'a str>,
    #[serde(default, rename = "isSidechain")]
    side: bool,
    message: Option<Message>,
    payload: Option<Payload>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    usage: Option<Usage>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Usage {
    input_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    output_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct Payload {
    info: Option<Info>,
}

#[derive(Deserialize)]
struct Info {
    total_token_usage: Total,
    last_token_usage: Option<Total>,
}

#[derive(Clone, Copy, Deserialize)]
struct Total {
    /// What was read from the cache is in it.
    total_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
}

/// "2026-12-29T05:00:48.642Z" in ms since 1970.
fn ms(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[10] != b'T' || !s.ends_with('Z') {
        return None;
    }
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    // Days since 1970, with March as the first month.
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d - 1 - 719_468;
    let part = s.get(19..)?.strip_prefix('.').and_then(|p| p.trim_end_matches('Z').get(..3)?.parse::<i64>().ok()).unwrap_or(0);
    u64::try_from((days * 86_400 + n(11..13)? * 3600 + n(14..16)? * 60 + n(17..19)?) * 1000 + part).ok()
}

fn key(id: &str) -> u64 {
    let mut h = DefaultHasher::new();
    id.hash(&mut h);
    h.finish()
}

impl One {
    fn open(path: &Path, codex: bool) -> One {
        let kind = if codex { Kind::Codex { so_far: Used::default(), today: Used::default() } } else { Kind::Claude { asked: None } };
        One { follow: Follow::whole(path), kind }
    }

    fn more(&mut self, midnight: u64, answers: &mut HashMap<u64, Answer>) -> std::io::Result<bool> {
        let kind = &mut self.kind;
        self.follow.more(|l| match kind {
            Kind::Claude { asked } => claude(l, asked, midnight, answers),
            Kind::Codex { so_far, today } => codex(l, so_far, today, midnight),
        })
    }
}

fn claude(l: &[u8], asked: &mut Option<u64>, midnight: u64, answers: &mut HashMap<u64, Answer>) {
    let says = has(l, "\"usage\"");
    if !says && !has(l, "\"type\":\"user\"") {
        return;
    }
    let Ok(l) = serde_json::from_slice::<Line>(l) else { return };
    let Some(at) = l.timestamp.and_then(ms) else { return };
    match l.kind {
        Some("user") => *asked = Some(at),
        Some("assistant") if (midnight..midnight + DAY).contains(&at) => {
            let Some(Message { id: Some(id), usage: Some(u) }) = l.message else { return };
            let out = u.output_tokens.unwrap_or(0);
            let all = [u.input_tokens, u.cache_read_input_tokens, u.cache_creation_input_tokens].into_iter().flatten().fold(out, u64::saturating_add);
            // Claude Code's own words.
            if all == 0 {
                return;
            }
            // A conversation that was branched off has the answers before that, too: each counts once.
            let a = answers.entry(key(&id)).or_insert(Answer { used: Used::default(), from: asked.filter(|_| !l.side), to: at });
            a.used = Used { all: a.used.all.max(all), out: a.used.out.max(out) };
            a.to = a.to.max(at);
        }
        _ => {}
    }
}

fn codex(l: &[u8], so_far: &mut Used, today: &mut Used, midnight: u64) {
    if !has(l, "\"token_count\"") {
        return;
    }
    let Ok(l) = serde_json::from_slice::<Line>(l) else { return };
    let (Some(at), Some(i)) = (l.timestamp.and_then(ms), l.payload.and_then(|p| p.info)) else { return };
    let now = Used { all: i.total_token_usage.total_tokens, out: i.total_token_usage.output_tokens };
    // Less than before: it counts anew.
    let more = if now.all >= so_far.all {
        Used { all: now.all - so_far.all, out: now.out.saturating_sub(so_far.out) }
    } else {
        i.last_token_usage.map_or(now, |u| Used { all: u.total_tokens, out: u.output_tokens })
    };
    *so_far = now;
    if (midnight..midnight + DAY).contains(&at) {
        *today = Used { all: today.all + more.all, out: today.out + more.out };
    }
}

impl Counts {
    pub fn new(h: &Homes) -> Counts {
        Counts {
            claude: h.claude.iter().map(|c| c.dir.join("projects")).collect(),
            codex: h.codex.iter().map(|c| c.join("sessions")).collect(),
            midnight: 0,
            files: HashMap::new(),
            answers: HashMap::new(),
            walk: None,
            all_days: None,
        }
    }

    /// Those of `all` that are there now, each once: accounts may share one folder of conversations.
    fn there(all: &[PathBuf]) -> Vec<&PathBuf> {
        let mut seen = HashSet::new();
        all.iter().filter(|d| d.is_dir() && seen.insert(one(d))).collect()
    }

    /// Before anything was read. None: there is nothing to read.
    pub fn first(&self) -> Option<Counted> {
        let (claude, codex) = (!Self::there(&self.claude).is_empty(), !Self::there(&self.codex).is_empty());
        if !claude && !codex {
            return None;
        }
        Some(Counted { reading: true, codex: codex.then(Used::default), speed: claude.then(Speed::default), ..Default::default() })
    }

    pub fn read(&mut self, midnight: u64) -> Option<Counted> {
        let first = self.first()?;
        if midnight != self.midnight {
            // Another day: begun anew, with the logs that are written to in it. (What was read may be past its beginning.)
            self.midnight = midnight;
            // Codex may still hold on to those of the last day, and then they do not tell that they are written to.
            self.files.retain(|_, f| matches!(f.kind, Kind::Codex { today, .. } if today.all > 0));
            for (path, f) in &mut self.files {
                *f = One::open(path, true);
            }
            self.answers.clear();
            (self.walk, self.all_days) = (None, None);
        }
        let now = Instant::now();
        if self.walk.is_none_or(|w| now >= w) {
            self.walk = Some(now + WALK);
            let since = UNIX_EPOCH + Duration::from_millis(midnight);
            let mut found = Vec::new();
            Self::there(&self.claude).into_iter().for_each(|d| logs(d, since, 5, &mut found));
            let claude = found.len();
            let all = self.all_days.is_none_or(|a| now >= a);
            if all {
                self.all_days = Some(now + ALL_DAYS);
            }
            Self::there(&self.codex).into_iter().for_each(|d| days(d, since, if all { usize::MAX } else { DAYS }, &mut found));
            for (i, p) in found.into_iter().enumerate() {
                self.files.entry(p).or_insert_with_key(|p| One::open(p, i >= claude));
            }
        }
        for (path, f) in &mut self.files {
            if let Ok(false) = f.more(midnight, &mut self.answers) {
                // Another file by the same name.
                *f = One::open(path, matches!(f.kind, Kind::Codex { .. }));
                let _ = f.more(midnight, &mut self.answers);
            }
        }
        let sum = |a: Used, b: Used| Used { all: a.all + b.all, out: a.out + b.out };
        let codex = self.files.values().filter_map(|f| if let Kind::Codex { today, .. } = f.kind { Some(today) } else { None }).fold(Used::default(), sum);
        Some(Counted { reading: false, speed: first.speed.map(|_| self.speed()), claude: self.answers.values().map(|a| a.used).fold(Used::default(), sum), codex: first.codex.map(|_| codex) })
    }

    fn speed(&self) -> Speed {
        let mut all: Vec<(u64, f32)> = self.answers.values().filter_map(|a| {
            let took = a.to.checked_sub(a.from?)?;
            (a.used.out >= LEAST && took >= 500).then(|| (a.to, a.used.out as f32 * 1000. / took as f32))
        }).collect();
        all.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let each: Vec<f32> = all[all.len().saturating_sub(DRAWN)..].iter().map(|a| a.1).collect();
        let mut last = each[each.len().saturating_sub(NOW)..].to_vec();
        last.sort_by(f32::total_cmp);
        Speed { now: last.get(last.len() / 2).map_or(0, |v| v.round() as u64), best: all.iter().map(|a| a.1).fold(0., f32::max).round() as u64, each }
    }
}

/// The logs in `dir`, and in what is in it, that were written to `since` then.
fn logs(dir: &Path, since: SystemTime, deep: usize, to: &mut Vec<PathBuf>) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = f.file_type() else { continue };
        if kind.is_dir() {
            if deep > 0 {
                logs(&f.path(), since, deep - 1, to);
            }
        } else if f.path().extension().is_some_and(|e| e == "jsonl") && f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t >= since) {
            to.push(f.path());
        }
    }
}

/// The same of Codex's `sessions\<year>\<month>\<day>`, of the last `most` days. It holds on to its files, and as long
/// as it does their folder does not tell when they were written to: each is asked.
fn days(dir: &Path, since: SystemTime, most: usize, to: &mut Vec<PathBuf>) {
    let mut days = vec![dir.to_owned()];
    for _ in 0..3 {
        days = days.iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()).map(|d| d.path()).filter(|d| d.is_dir()).collect();
        // By name they are by age.
        days.sort_by(|a, b| b.cmp(a));
        days.truncate(most);
    }
    for f in days.iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()).map(|f| f.path()) {
        if f.extension().is_some_and(|e| e == "jsonl") && std::fs::metadata(&f).and_then(|m| m.modified()).is_ok_and(|t| t >= since) {
            to.push(f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::homes::Home;
    use std::io::Write;

    const TODAY: &str = "2026-12-29T";

    fn asked(at: &str) -> String {
        format!("{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"\\\"usage\\\"\"}},\"timestamp\":\"{at}\"}}\n")
    }
    fn answer(id: &str, at: &str, read: u64, out: u64) -> String {
        format!("{{\"type\":\"assistant\",\"timestamp\":\"{at}\",\"message\":{{\"id\":\"{id}\",\"usage\":{{\"input_tokens\":2,\"cache_read_input_tokens\":{read},\"cache_creation_input_tokens\":8,\"output_tokens\":{out}}}}}}}\n")
    }
    fn count(at: &str, all: u64, out: u64, last: u64) -> String {
        format!("{{\"timestamp\":\"{at}\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"token_count\",\"info\":{{\"total_token_usage\":{{\"total_tokens\":{all},\"output_tokens\":{out}}},\"last_token_usage\":{{\"total_tokens\":{last},\"output_tokens\":1}}}},\"rate_limits\":null}}}}\n")
    }
    fn put(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::File::options().create(true).append(true).open(p).unwrap().write_all(text.as_bytes()).unwrap();
    }
    fn at(h: &str) -> String {
        format!("{TODAY}{h}Z")
    }

    #[test]
    fn times_are_read() {
        assert_eq!(ms("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(ms("2026-12-29T05:00:48.642Z"), Some(1_798_520_448_642));
        assert_eq!(ms("2024-02-29T23:59:59Z"), Some(1_709_251_199_000));
        assert_eq!(ms("2026-12-29T05:00:48.642+09:00"), None);
        assert_eq!(ms("어제"), None);
    }

    #[test]
    fn each_answer_of_today_counts_once() {
        let u = std::env::temp_dir().join(format!("mine-context-counts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&u);
        let (a, b) = (u.join(".claude\\projects\\C--w\\a.jsonl"), u.join(".claude\\projects\\C--w\\b.jsonl"));
        let day = ms(&at("00:00:00.000")).unwrap();
        put(&a, &(answer("old", "2026-12-28T23:59:59.000Z", 1_000_000, 9) + &asked(&at("01:00:00.000")) + &answer("one", &at("01:00:04.000"), 90, 1000) + &answer("one", &at("01:00:10.000"), 90, 1000)));
        // Branched off: the same answer again, and one of its own.
        put(&b, &(asked(&at("01:00:00.000")) + &answer("one", &at("01:00:10.000"), 90, 1000) + &asked(&at("02:00:00.000")) + &answer("two", &at("02:00:01.000"), 0, 300)));
        put(&u.join(".claude\\projects\\C--w\\a\\subagents\\h.jsonl"), &answer("three", &at("02:00:01.000"), 0, 90).replace("\"type\"", "\"isSidechain\":true,\"type\""));
        let x = u.join(".codex\\sessions\\2026\\12\\28\\r.jsonl");
        put(&x, &(count("2026-12-28T10:00:00.000Z", 5000, 50, 5000) + &count(&at("03:00:00.000"), 7000, 80, 2000) + &count(&at("03:00:01.000"), 7000, 80, 2000)));
        let h = Homes { claude: vec![Home { dir: u.join(".claude"), own: u.join(".claude.json") }], codex: vec![u.join(".codex")], ..Default::default() };
        let mut c = Counts::new(&h);
        assert_eq!(c.first().unwrap().codex, Some(Used::default()));
        let r = c.read(day).unwrap();
        assert_eq!(r.claude, Used { all: 1100 + 310 + 100, out: 1390 });
        assert_eq!(r.codex, Some(Used { all: 2000, out: 30 }));
        // 1000 in 10 seconds, 300 in one; the helper's is not known.
        assert_eq!(r.speed, Some(Speed { now: 300, best: 300, each: vec![100., 300.] }));
        // Only what is added is read.
        put(&a, &(asked(&at("04:00:00.000")) + &answer("four", &at("04:00:02.000"), 0, 400)));
        put(&x, &(count(&at("05:00:00.000"), 100, 1, 100) + &count(&at("05:00:01.000"), 250, 2, 150)));
        let r = c.read(day).unwrap();
        assert_eq!((r.claude.out, r.codex, r.speed.unwrap().each), (1790, Some(Used { all: 2250, out: 32 }), vec![100., 300., 200.]));
        // The next day begins with nothing, but for what was read of it already.
        put(&x, &count("2026-12-30T02:00:01.000Z", 1250, 12, 1000));
        std::fs::File::options().write(true).open(&x).unwrap().set_modified(UNIX_EPOCH + Duration::from_millis(day + 86_401_000)).unwrap();
        c.read(day).unwrap();
        let r = c.read(day + 86_400_000).unwrap();
        assert_eq!((r.claude, r.codex, r.speed), (Used::default(), Some(Used { all: 1000, out: 10 }), Some(Speed::default())));
        // And the clock set back: all of it again, and nothing of the days after.
        let r = c.read(day).unwrap();
        assert_eq!((r.claude.out, r.codex), (1790, Some(Used { all: 2250, out: 32 })));
        // A conversation begun long ago that goes on today.
        (10..19).for_each(|d| put(&u.join(format!(".codex\\sessions\\2026\\12\\{d}\\r.jsonl")), &count(&at("06:00:00.000"), 10, 0, 10)));
        c.walk = None;
        let some = c.read(day).unwrap().codex.unwrap().all;
        (c.walk, c.all_days) = (None, None);
        assert_eq!((some, c.read(day).unwrap().codex.unwrap().all), (2250 + 60, 2250 + 90));
        std::fs::remove_dir_all(&u).unwrap();
        assert!(Counts::new(&h).first().is_none());
    }

    /// `cargo test --release real_records -- --ignored --nocapture`: with this PC's own.
    #[test]
    #[ignore]
    fn real_records() {
        let user = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
        let mut c = Counts::new(&crate::homes::homes(&user, Default::default()));
        let t = Instant::now();
        let r = c.read(crate::sys::midnight());
        println!("{:?}: {r:?}", t.elapsed());
        for _ in 0..3 {
            let t = Instant::now();
            c.read(crate::sys::midnight());
            println!("again {:?}, {} files", t.elapsed(), c.files.len());
        }
    }
}
