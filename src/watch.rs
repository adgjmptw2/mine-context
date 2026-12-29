//! Reads all there is to show while the window can be seen, in threads of its own: the open conversations, this PC, the
//! rules, and what was used today.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use crate::claude::{self, Log, Note, Settings};
use crate::counts::{self, Counts};
use crate::homes::{Home, Homes};
use crate::look::{Read, Row, Talk, heading, row};
use crate::pc::Pc;
use crate::rules;
use crate::sys;
use crate::top::{Cell, Counted, Part, Rules};

const EVERY: Duration = Duration::from_secs(1);
/// A log that is not there yet or cannot be read, and the settings.
const SELDOM: Duration = Duration::from_secs(5);

enum Kept {
    Open(Log),
    /// To be tried again then.
    Not(Read, Instant),
}

/// One home, and what is known of it.
struct Place {
    home: Home,
    settings: Settings,
    /// The two files' times and lengths when they were read, and when they are looked at again.
    stamp: [Option<(SystemTime, u64)>; 2],
    next: Option<Instant>,
}

struct Reader {
    places: Vec<Place>,
    logs: HashMap<(usize, String), Kept>,
    /// Each note as it was last read whole.
    notes: HashMap<PathBuf, Note>,
    /// The homes and the folders the open ones work in, each once.
    open: Vec<(PathBuf, String)>,
}

impl Reader {
    fn new(homes: Vec<Home>) -> Reader {
        let places = homes.into_iter().map(|home| Place { home, settings: Settings::parse("", ""), stamp: [None; 2], next: None }).collect();
        Reader { places, logs: HashMap::new(), notes: HashMap::new(), open: Vec::new() }
    }

    fn talks(&mut self, alive: impl Fn(u32, u64) -> bool) -> Vec<Talk> {
        let now = Instant::now();
        let mut talks = Vec::new();
        let mut notes = HashMap::new();
        let mut folders: Vec<(PathBuf, String)> = Vec::new();
        for (i, p) in self.places.iter_mut().enumerate() {
            let Ok(files) = std::fs::read_dir(p.home.dir.join("sessions")) else { continue };
            for f in files.flatten().map(|f| f.path()).filter(|f| f.extension().is_some_and(|e| e == "json")) {
                // Caught while it was being written: as it was before.
                let text = std::fs::read_to_string(&f).unwrap_or_default();
                let whole = serde_json::from_str::<serde::de::IgnoredAny>(&text).is_ok();
                let Some(note) = (if whole { claude::note(&text) } else { self.notes.remove(&f) }) else { continue };
                if !alive(note.pid, note.started) {
                    continue;
                }
                notes.insert(f, note.clone());
                if !note.cwd.is_empty() && folders.iter().all(|(h, c)| (h, c) != (&p.home.dir, &note.cwd)) {
                    folders.push((p.home.dir.clone(), note.cwd.clone()));
                }
                if p.next.is_none_or(|t| now >= t) {
                    p.refresh(now);
                }
                let log = follow(&mut self.logs, (i, note.session.clone()), &p.home.dir, &note.cwd, now);
                let full = match &log {
                    Read::Said(n) => p.settings.full(&n.model),
                    _ => None,
                };
                talks.push(Talk { note, log, full, compacts: p.settings.compacts() });
            }
        }
        self.notes = notes;
        // As they are read they have no order.
        folders.sort();
        self.open = folders;
        let open: Vec<&str> = talks.iter().map(|t| t.note.session.as_str()).collect();
        self.logs.retain(|(_, s), _| open.contains(&s.as_str()));
        // As they were opened: a row stays where it is.
        talks.sort_by_key(|t| (t.note.started, t.note.pid));
        talks
    }
}

impl Place {
    fn refresh(&mut self, now: Instant) {
        self.next = Some(now + SELDOM);
        let files = [self.home.dir.join("settings.json"), self.home.own.clone()];
        let stamp = files.each_ref().map(|f| std::fs::metadata(f).and_then(|m| Ok((m.modified()?, m.len()))).ok());
        if stamp != self.stamp {
            // One that is there but cannot be read, or not whole: what was read before holds until the next look.
            let first = self.stamp == [None; 2];
            let read = |f: &PathBuf| match std::fs::read_to_string(f) {
                Ok(t) if t.trim().is_empty() && !first => None,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(String::new()),
                r => r.ok(),
            };
            if let Some(s) = read(&files[0]).zip(read(&files[1])).and_then(|(all, own)| Settings::whole(&all, &own)) {
                self.settings = s;
                self.stamp = stamp;
            }
        }
    }
}

fn follow(logs: &mut HashMap<(usize, String), Kept>, key: (usize, String), home: &Path, cwd: &str, now: Instant) -> Read {
    let kept = match logs.remove(&key) {
        Some(Kept::Open(mut l)) => match l.more() {
            Ok(()) => Kept::Open(l),
            Err(_) => Kept::Not(Read::Failed, now + SELDOM),
        },
        Some(Kept::Not(r, again)) if now < again => Kept::Not(r, again),
        _ => match claude::log_of(home, &key.1, cwd).map(|p| Log::open(&p)) {
            Some(Ok(l)) => Kept::Open(l),
            Some(Err(_)) => Kept::Not(Read::Failed, now + SELDOM),
            None => Kept::Not(Read::Nothing, now + SELDOM),
        },
    };
    let read = match &kept {
        Kept::Open(l) => Read::Said(l.now.clone()),
        Kept::Not(r, _) => r.clone(),
    };
    logs.insert(key, kept);
    read
}

/// The open conversations.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// Nothing was read yet.
    pub waits: bool,
    pub heading: String,
    pub rows: Vec<Row>,
}

/// What is another than before; each none if it is not.
#[derive(Debug, Default)]
pub struct News {
    pub talks: Option<Shown>,
    pub system: Option<Vec<Cell>>,
    pub rules: Option<Rules>,
    /// None in it: none of the AIs keeps records here.
    pub counted: Option<Option<Counted>>,
}

/// What the window and the reading threads share.
#[derive(Default)]
pub struct Watch {
    /// What of it can be seen now: the conversations, and each of `PARTS`.
    seen: Mutex<Seen>,
    wake: Condvar,
    news: Mutex<News>,
    /// Where the open conversations work: none before they were read.
    open: Mutex<Option<Vec<(PathBuf, String)>>>,
    known: Condvar,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub talks: bool,
    pub parts: [bool; 5],
}

impl Seen {
    fn any(&self, of: &[Part]) -> bool {
        of.iter().any(|p| self.parts[*p as usize])
    }
}

/// Puts `new` where the window takes it from, if it is another than the last.
fn put<T: Clone + PartialEq>(last: &mut Option<T>, new: T, to: &mut Option<T>) -> bool {
    let other = last.as_ref() != Some(&new);
    if other {
        *last = Some(new.clone());
        *to = Some(new);
    }
    other
}

impl Watch {
    /// `homes`: asked for in the reading threads, as a folder may be slow to answer. `tell`: called when there is
    /// something else to show.
    pub fn start(homes: impl Fn() -> Homes + Send + Sync + 'static, tell: impl Fn() + Send + Sync + 'static) -> Arc<Watch> {
        let w = Arc::new(Watch::default());
        let (homes, tell) = (Arc::new(homes), Arc::new(tell));
        // What is slow holds nothing else up.
        let (own, h, t) = (w.clone(), homes.clone(), tell.clone());
        std::thread::spawn(move || own.talks(Reader::new(h().claude), &*t));
        let (own, t) = (w.clone(), tell.clone());
        std::thread::spawn(move || own.system(&*t));
        let (own, h, t) = (w.clone(), homes.clone(), tell.clone());
        std::thread::spawn(move || own.rules(rules::Reader::new(h()), &*t));
        let own = w.clone();
        std::thread::spawn(move || own.counts(Counts::new(&homes()), &*tell));
        w
    }

    /// Does `each` again and again while what it is for can be seen; it says after how long.
    fn turns(&self, is: impl Fn(&Seen) -> bool, mut each: impl FnMut() -> Duration) {
        loop {
            let mut seen = self.seen.lock().unwrap();
            while !is(&seen) {
                seen = self.wake.wait(seen).unwrap();
            }
            drop(seen);
            let every = each();
            let seen = self.seen.lock().unwrap();
            let _ = self.wake.wait_timeout_while(seen, every, |s| is(s)).unwrap();
        }
    }

    fn talks(&self, mut reader: Reader, tell: &dyn Fn()) {
        let mut last = None;
        self.turns(|s| s.talks, || {
            let talks = reader.talks(|pid, from| sys::started(pid).is_some_and(|t| if from == 0 { sys::like_claude(pid) } else { t == from }));
            let mut open = self.open.lock().unwrap();
            if open.as_ref() != Some(&reader.open) {
                *open = Some(reader.open.clone());
                self.known.notify_all();
            }
            drop(open);
            let now = sys::now();
            let shown = Shown { waits: false, heading: heading(&talks), rows: talks.iter().map(|t| row(t, now)).collect() };
            if put(&mut last, shown, &mut self.news.lock().unwrap().talks) {
                tell();
            }
            EVERY
        });
    }

    fn system(&self, tell: &dyn Fn()) {
        let (mut last, mut pc) = (None, None);
        self.turns(|s| s.any(&[Part::System]), || {
            let pc = pc.get_or_insert_with(Pc::new);
            let cells = pc.read();
            if put(&mut last, cells, &mut self.news.lock().unwrap().system) {
                tell();
            }
            pc.next()
        });
    }

    fn rules(&self, mut reader: rules::Reader, tell: &dyn Fn()) {
        let mut last = None;
        self.turns(|s| s.any(&[Part::Rules]), || {
            // Which of them are read goes by where the conversations work: it is known in a moment.
            let open = self.known.wait_while(self.open.lock().unwrap(), |o| o.is_none()).unwrap().clone();
            let new = reader.read(&open.unwrap_or_default());
            if put(&mut last, new, &mut self.news.lock().unwrap().rules) {
                tell();
            }
            rules::EVERY
        });
    }

    fn counts(&self, mut counts: Counts, tell: &dyn Fn()) {
        let mut last = None;
        // There is room for it before all of it was read.
        if put(&mut last, counts.first(), &mut self.news.lock().unwrap().counted) {
            tell();
        }
        self.turns(|s| s.any(&[Part::Speed, Part::Today]), || {
            let day = sys::midnight();
            let mut c = counts.read(day, sys::now());
            // It took until after midnight.
            if sys::midnight() != day {
                c = counts.read(sys::midnight(), sys::now());
            }
            if put(&mut last, c, &mut self.news.lock().unwrap().counted) {
                tell();
            }
            counts::EVERY
        });
    }

    /// Nothing is read of what cannot be seen.
    pub fn seen(&self, is: Seen) {
        let mut s = self.seen.lock().unwrap();
        if *s != is {
            *s = is;
            self.wake.notify_all();
        }
    }

    pub fn take(&self) -> News {
        std::mem::take(&mut self.news.lock().unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: PathBuf, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    fn note(pid: u32, session: &str, name: &str) -> String {
        format!(r#"{{"pid":{pid},"sessionId":"{session}","cwd":"C:\\w","procStart":"{pid}0","kind":"interactive","name":"{name}","status":"idle","updatedAt":1}}"#)
    }
    fn answer(tokens: u64) -> String {
        format!("{{\"type\":\"assistant\",\"isSidechain\":false,\"message\":{{\"model\":\"claude-opus-5-6\",\"usage\":{{\"input_tokens\":{tokens}}}}}}}\n")
    }

    #[test]
    fn the_open_ones_are_found_and_followed_and_the_closed_ones_are_not() {
        let dir = std::env::temp_dir().join(format!("mine-context-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let c = dir.join(".claude");
        write(c.join("sessions\\3.json"), &note(3, "c", "셋째"));
        write(c.join("sessions\\1.json"), &note(1, "a", "첫째"));
        write(c.join("sessions\\2.json"), &note(2, "b", "닫힌 것"));
        write(c.join("sessions\\1.abc.key"), "x");
        write(c.join("sessions\\9.json"), "{\"pid\":9,");
        write(c.join("projects\\C--w\\a.jsonl"), &answer(100_000));
        // Not where it would be put by its folder.
        write(c.join("projects\\elsewhere\\c.jsonl"), &answer(5_000));
        let mut r = Reader::new(crate::homes::homes(&dir, Default::default()).claude);
        let alive = |pid: u32, from: u64| pid != 2 && from == pid as u64 * 10;
        let used = |t: &[Talk]| -> Vec<(String, Option<u64>)> {
            t.iter().map(|t| (t.note.name.clone(), if let Read::Said(n) = &t.log { n.used } else { None })).collect()
        };
        assert_eq!(used(&r.talks(alive)), [("첫째".into(), Some(100_000)), ("셋째".into(), Some(5_000))]);
        write(c.join("projects\\C--w\\a.jsonl"), &(answer(100_000) + &answer(120_000)));
        write(c.join("settings.json"), r#"{"autoCompactWindow":"200k"}"#);
        r.places[0].next = None;
        let t = r.talks(alive);
        assert_eq!((used(&t)[0].1, t[0].full), (Some(120_000), Some(167_000)));
        // Caught half written: what was read before holds.
        write(c.join("settings.json"), r#"{"autoCompactWindow":"#);
        write(c.join("sessions\\1.json"), "{\"pid\":1,");
        r.places[0].next = None;
        let t = r.talks(alive);
        assert_eq!((t.len(), used(&t)[0].1, t[0].full), (2, Some(120_000), Some(167_000)));
        write(c.join("settings.json"), "");
        r.places[0].next = None;
        assert_eq!(r.talks(alive)[1].full, Some(167_000));
        write(c.join("settings.json"), "{}");
        r.places[0].next = None;
        assert_eq!(r.talks(alive)[1].full, Some(367_000));
        // `/clear`: the same program, another conversation that has said nothing.
        write(c.join("sessions\\1.json"), &note(1, "new", "첫째"));
        assert_eq!(r.talks(alive)[0].log, Read::Nothing);
        assert_eq!(r.logs.len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(r.talks(alive).is_empty());
    }
}
