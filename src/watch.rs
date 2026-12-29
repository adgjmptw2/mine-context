//! Reads the open conversations once a second, in a thread of its own, while the window can be seen.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::claude::{self, Log, Note, Settings};
use crate::look::{Read, Row, Talk, heading, row};
use crate::sys;

const EVERY: Duration = Duration::from_secs(1);
/// A log that is not there yet or cannot be read, and the settings.
const SELDOM: Duration = Duration::from_secs(5);

/// A folder Claude Code keeps its things in: one for each account.
#[derive(Clone, Debug, PartialEq)]
pub struct Home {
    pub dir: PathBuf,
    /// `.claude.json`: in it, or beside it if it is the usual one.
    pub own: PathBuf,
}

impl Home {
    fn at(dir: PathBuf) -> Home {
        Home { own: dir.join(".claude.json"), dir }
    }
}

/// The usual folder, the one the environment names, and those of Headroom's accounts.
pub fn homes(user: &Path, named: Option<PathBuf>, accounts: &str) -> Vec<Home> {
    let mut all = vec![Home { dir: user.join(".claude"), own: user.join(".claude.json") }];
    for d in named.into_iter().chain(account_dirs(accounts, user)) {
        // The same folder may be written in more than one way.
        let one = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_owned()).to_string_lossy().trim_start_matches(r"\\?\").replace('/', "\\").to_lowercase();
        if d.is_absolute() && all.iter().all(|h| one(&h.dir) != one(&d)) {
            all.push(Home::at(d));
        }
    }
    all
}

/// `dir = "…"` under each `[[claude]]` of accounts.toml.
fn account_dirs(toml: &str, user: &Path) -> Vec<PathBuf> {
    let (mut mine, mut dirs) = (false, Vec::new());
    for l in toml.lines().map(str::trim) {
        if l.starts_with('[') {
            mine = l.split('#').next().unwrap_or_default().replace(' ', "") == "[[claude]]";
        } else if let Some((k, v)) = l.split_once('=').filter(|(k, _)| mine && k.trim() == "dir") {
            let _ = k;
            let v = v.trim();
            let Some(q) = v.chars().next().filter(|c| matches!(c, '"' | '\'')) else { continue };
            let Some(end) = v[1..].find(q) else { continue };
            let s = if q == '"' { v[1..=end].replace("\\\\", "\\") } else { v[1..=end].to_owned() };
            dirs.push(match s.strip_prefix("~/").or_else(|| s.strip_prefix("~\\")) {
                Some(rest) => user.join(rest),
                None => PathBuf::from(s),
            });
        }
    }
    dirs
}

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
}

impl Reader {
    fn new(homes: Vec<Home>) -> Reader {
        let places = homes.into_iter().map(|home| Place { home, settings: Settings::parse("", ""), stamp: [None; 2], next: None }).collect();
        Reader { places, logs: HashMap::new(), notes: HashMap::new() }
    }

    fn talks(&mut self, alive: impl Fn(u32, u64) -> bool) -> Vec<Talk> {
        let now = Instant::now();
        let mut talks = Vec::new();
        let mut notes = HashMap::new();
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

/// All there is to show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// Nothing was read yet.
    pub waits: bool,
    pub heading: String,
    pub rows: Vec<Row>,
}

/// What the window and the reading thread share.
#[derive(Default)]
pub struct Watch {
    seen: Mutex<bool>,
    wake: Condvar,
    news: Mutex<Option<Shown>>,
}

impl Watch {
    /// `homes`: asked for in the reading thread, as a folder may be slow to answer. `tell`: called when there is
    /// something else to show.
    pub fn start(homes: impl FnOnce() -> Vec<Home> + Send + 'static, tell: impl Fn() + Send + 'static) -> Arc<Watch> {
        let w = Arc::new(Watch::default());
        let own = w.clone();
        std::thread::spawn(move || own.run(Reader::new(homes()), tell));
        w
    }

    fn run(&self, mut reader: Reader, tell: impl Fn()) {
        let mut last: Option<Shown> = None;
        loop {
            let mut seen = self.seen.lock().unwrap();
            while !*seen {
                seen = self.wake.wait(seen).unwrap();
            }
            drop(seen);
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
            let talks = reader.talks(|pid, from| sys::started(pid).is_some_and(|t| if from == 0 { sys::like_claude(pid) } else { t == from }));
            let shown = Shown { waits: false, heading: heading(&talks), rows: talks.iter().map(|t| row(t, now)).collect() };
            if last.as_ref() != Some(&shown) {
                *self.news.lock().unwrap() = Some(shown.clone());
                last = Some(shown);
                tell();
            }
            let seen = self.seen.lock().unwrap();
            let _ = self.wake.wait_timeout_while(seen, EVERY, |s| *s).unwrap();
        }
    }

    /// Whether the window can be seen: nothing is read while it cannot.
    pub fn seen(&self, is: bool) {
        let mut s = self.seen.lock().unwrap();
        if *s != is {
            *s = is;
            self.wake.notify_all();
        }
    }

    pub fn take(&self) -> Option<Shown> {
        self.news.lock().unwrap().take()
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
        let mut r = Reader::new(homes(&dir, None, ""));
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

    #[test]
    fn each_accounts_folder_is_looked_in_once() {
        let u = Path::new("C:\\Users\\me");
        let toml = "[[codex]]\ndir = 'D:/codex'\n[[ claude ]] # 회사\nname = \"work\"\ndir = \"D:\\\\claude\"\n[[claude]]\ndir = \"~/.claude\"\n[[claude]]\ndir=~\n[other]\ndir = 'D:/no'\n";
        let all: Vec<PathBuf> = homes(u, Some("D:\\claude".into()), toml).into_iter().map(|h| h.dir).collect();
        assert_eq!(all, [u.join(".claude"), "D:\\claude".into()]);
    }
}
