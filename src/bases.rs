//! What AGY and OpenCode keep of their answers, both in databases: which model, how many tokens, how long it took. What
//! was said is not looked at.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::counts::Names;
use crate::sql::{Row, Sql, beside};
use crate::top::{By, Used};

/// An answer that ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Said {
    pub name: u16,
    pub used: Used,
    /// When it ended, and how long it took from when it was asked for (ms).
    pub at: u64,
    pub took: u64,
}

/// When a database, and what is beside it, was written to last, and their lengths.
type Stamp = [Option<(SystemTime, u64)>; 2];

fn stamp(db: &Path) -> Stamp {
    [db.to_owned(), beside(db, "-wal")].map(|p| std::fs::metadata(p).and_then(|m| Ok((m.modified()?, m.len()))).ok())
}

// ---- AGY: a database for each conversation ----

#[derive(Default)]
struct Talk {
    stamp: Stamp,
    /// By their number; none: it was not written to its end when it was looked at.
    said: BTreeMap<i64, Option<Said>>,
}

#[derive(Default)]
pub struct Agy {
    talks: HashMap<PathBuf, Talk>,
}

impl Agy {
    /// Another day.
    pub fn clear(&mut self) {
        self.talks.clear();
    }

    /// Takes in the conversations in `dir` that were written to `since` then.
    pub fn find(&mut self, dir: &Path, since: SystemTime) {
        for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let (path, name) = (f.path(), f.file_name().to_string_lossy().into_owned());
            let (db, m) = match name.strip_suffix("-wal") {
                // It is held open, and as long as it is its folder does not tell when it was written to.
                Some(n) => (path.with_file_name(n), std::fs::metadata(&path)),
                None => (path, f.metadata()),
            };
            if db.extension().is_some_and(|e| e == "db") && m.and_then(|m| m.modified()).is_ok_and(|t| t >= since) {
                self.talks.entry(db).or_default();
            }
        }
    }

    pub fn read(&mut self, names: &mut Names) {
        for (path, t) in &mut self.talks {
            let now = stamp(path);
            // One that is gone keeps what was said in it.
            if now[0].is_none() {
                continue;
            }
            // It could not be read (it was just being written): again the next time.
            if now != t.stamp && t.more(path, names) {
                t.stamp = now;
            }
        }
    }

    pub fn said(&self) -> impl Iterator<Item = &Said> {
        self.talks.values().flat_map(|t| t.said.values().flatten())
    }
}

impl Talk {
    fn more(&mut self, path: &Path, names: &mut Names) -> bool {
        let Some(db) = Sql::open(path) else { return false };
        // From the first that was not whole on.
        let from = self.said.iter().find(|s| s.1.is_none()).or(self.said.last_key_value()).map_or(0, |s| *s.0);
        let (mut new, mut steps) = (Vec::new(), true);
        let whole = db.each("select idx, data from gen_metadata where idx >= ?1", from, |r| {
            new.extend(r.int(0).map(|i| (i, answer(r.bytes(1), &db, names, &mut steps))));
        });
        if whole && steps {
            self.said.extend(new);
        }
        whole && steps
    }
}

/// One of `gen_metadata`: a message whose fields have numbers, not names. Found by looking at what they are. `whole` is
/// false if its step could not be read.
fn answer(b: &[u8], db: &Sql, names: &mut Names, whole: &mut bool) -> Option<Said> {
    let m = bytes(b, &[1])?;
    let n = |i: u32| int(m, &[4, i]).unwrap_or(0);
    // Said to it, written by it (what it thought is in it), and read again from what it was told before.
    let used = Used { all: n(2).saturating_add(n(3)).saturating_add(n(4)).saturating_add(n(5)), out: n(3) };
    let took = |i: u32| bytes(m, &[i]).map(time);
    // Until its first word, and from there on.
    let took = took(11).unwrap_or(0).saturating_add(took(12)?);
    // Its own step is the first of those that came of it; it says when it ended.
    let step = steps(b)?;
    let mut at = None;
    *whole &= db.each("select metadata from steps where idx = ?1", step, |r| at = [8, 7].iter().find_map(|i| bytes(r.bytes(0), &[*i]).map(time).filter(|t| *t > 0)));
    let text = |i: u32| bytes(m, &[i]).and_then(|t| std::str::from_utf8(t).ok()).unwrap_or("");
    // "Gemini Neon (High)", and `gemini-4-neon`.
    let (title, id) = (text(21), text(19));
    let (plain, deep) = title.strip_suffix(')').and_then(|t| t.rsplit_once(" (")).unwrap_or((title, ""));
    let model = if id.is_empty() { plain } else { id };
    (used.all > 0 && !model.is_empty()).then_some(())?;
    Some(Said { name: names.of(By::Agy, model, deep), used, at: at?, took })
}

enum Value<'a> {
    Int(u64),
    Bytes(&'a [u8]),
    /// One of 4 or 8 bytes: none of those that are looked for.
    Other,
}

fn number(b: &mut &[u8]) -> Option<u64> {
    let mut n = 0u64;
    for i in 0..10 {
        let (x, rest) = b.split_first()?;
        *b = rest;
        n |= ((x & 127) as u64) << (7 * i);
        if x & 128 == 0 {
            return Some(n);
        }
    }
    None
}

/// The next field of a message, and its number. None: that was the last, or it is no message.
fn field<'a>(b: &mut &'a [u8]) -> Option<(u32, Value<'a>)> {
    let head = number(b)?;
    let mut cut = |n: usize| -> Option<&'a [u8]> {
        let (a, rest) = b.split_at_checked(n)?;
        *b = rest;
        Some(a)
    };
    let v = match head & 7 {
        0 => return Some(((head >> 3) as u32, Value::Int(number(b)?))),
        1 => cut(8).map(|_| Value::Other)?,
        5 => cut(4).map(|_| Value::Other)?,
        2 => {
            let n = number(b)?;
            Value::Bytes(b.split_at_checked(usize::try_from(n).ok()?).map(|(a, rest)| {
                *b = rest;
                a
            })?)
        }
        _ => return None,
    };
    Some(((head >> 3) as u32, v))
}

/// The first field of that number, in the first of the one before, and so on.
fn find<'a>(mut b: &'a [u8], path: &[u32]) -> Option<Value<'a>> {
    let (last, before) = path.split_last()?;
    for p in before {
        b = bytes(b, &[*p])?;
    }
    loop {
        let (n, v) = field(&mut b)?;
        if n == *last {
            return Some(v);
        }
    }
}

fn bytes<'a>(b: &'a [u8], path: &[u32]) -> Option<&'a [u8]> {
    if let Value::Bytes(v) = find(b, path)? { Some(v) } else { None }
}

/// None too if it is less than nothing.
fn int(b: &[u8], path: &[u32]) -> Option<u64> {
    if let Value::Int(v) = find(b, path)? { Some(v).filter(|v| *v <= i64::MAX as u64) } else { None }
}

/// Seconds and billionths, as ms.
fn time(b: &[u8]) -> u64 {
    int(b, &[1]).unwrap_or(0).saturating_mul(1000).saturating_add(int(b, &[2]).unwrap_or(0) / 1_000_000)
}

/// The first of the steps that came of an answer.
fn steps(b: &[u8]) -> Option<i64> {
    let n = match find(b, &[2])? {
        Value::Int(n) => n,
        Value::Bytes(mut all) => number(&mut all)?,
        Value::Other => return None,
    };
    i64::try_from(n).ok()
}

// ---- OpenCode: one database ----

pub struct OpenCode {
    db: PathBuf,
    stamp: Stamp,
    pub said: Vec<Said>,
}

impl OpenCode {
    pub fn new(db: PathBuf) -> OpenCode {
        OpenCode { db, stamp: [None; 2], said: Vec::new() }
    }

    pub fn is_there(&self) -> bool {
        self.db.is_file()
    }

    pub fn clear(&mut self) {
        (self.stamp, self.said) = ([None; 2], Vec::new());
    }

    /// All of today's: they are few, and an index leads to them.
    pub fn read(&mut self, midnight: u64, names: &mut Names) {
        let now = stamp(&self.db);
        if now == self.stamp || now[0].is_none() {
            return;
        }
        let Some(db) = Sql::open(&self.db) else { return };
        let mut said = Vec::new();
        let q = "select json_extract(data,'$.model.id'), json_extract(data,'$.model.variant'), json_extract(data,'$.tokens.input'), json_extract(data,'$.tokens.output'), json_extract(data,'$.tokens.reasoning'), json_extract(data,'$.tokens.cache.read'), json_extract(data,'$.tokens.cache.write'), json_extract(data,'$.time.created'), coalesce(json_extract(data,'$.time.streamed'), json_extract(data,'$.time.completed')) from session_message where time_created >= ?1 and type = 'assistant'";
        // One that was asked for before midnight may have ended after it.
        let whole = db.each(q, midnight.saturating_sub(3_600_000) as i64, |r| said.extend(one(r, names)));
        if whole {
            (self.said, self.stamp) = (said, now);
        }
    }
}

fn one(r: &Row, names: &mut Names) -> Option<Said> {
    let n = |i: i32| r.int(i).map_or(0, |n| n.max(0) as u64);
    // What it thought is not in what it wrote here.
    let out = n(3).saturating_add(n(4));
    let used = Used { all: [n(2), n(5), n(6)].into_iter().fold(out, u64::saturating_add), out };
    let (from, at) = (n(7), n(8));
    let text = |i: i32| std::str::from_utf8(r.bytes(i)).unwrap_or("");
    let deep = text(1);
    (used.all > 0 && at > 0 && !text(0).is_empty()).then(|| Said { name: names.of(By::OpenCode, text(0), if deep == "default" { "" } else { deep }), used, at, took: if from > 0 { at.saturating_sub(from) } else { 0 } })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::sql::make;

    /// A message: each field its number and what is in it.
    fn message(fields: &[(u32, Vec<u8>, bool)]) -> Vec<u8> {
        let num = |mut n: u64| {
            let mut v = Vec::new();
            while n > 127 {
                v.push(n as u8 | 128);
                n >>= 7;
            }
            v.push(n as u8);
            v
        };
        fields.iter().flat_map(|(n, b, is_int)| {
            let mut v = num((*n as u64) << 3 | if *is_int { 0 } else { 2 });
            if *is_int {
                v.extend(num(u64::from_le_bytes(b[..].try_into().unwrap())));
            } else {
                v.extend(num(b.len() as u64));
                v.extend(b);
            }
            v
        }).collect()
    }
    fn i(n: u32, v: u64) -> (u32, Vec<u8>, bool) {
        (n, v.to_le_bytes().to_vec(), true)
    }
    fn b(n: u32, v: Vec<u8>) -> (u32, Vec<u8>, bool) {
        (n, v, false)
    }
    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    /// One answer of AGY's, to be put in its two tables: thought and wrote `out` in `wait` + `took` seconds, up to `at` (ms).
    pub fn agy(idx: u64, at: u64, out: u64, wait: u64, took: u64, deep: &str) -> String {
        let title = format!("Gemini Neon ({deep})").into_bytes();
        let m = message(&[b(1, vec![0xff; 40]), b(4, message(&[i(1, 1532), i(2, 1000), i(3, out), i(5, 500)])), b(11, message(&[i(1, wait)])), b(12, message(&[i(1, took)])), b(19, b"gemini-4-neon".to_vec()), b(21, title)]);
        let g = message(&[b(1, m), b(2, vec![(idx * 2 + 1) as u8, (idx * 2 + 2) as u8])]);
        let s = message(&[b(1, message(&[i(1, 5)])), b(8, message(&[i(1, at / 1000), i(2, at % 1000 * 1_000_000)]))]);
        format!("insert into gen_metadata values({idx}, x'{}', 0); insert into steps values({}, 15, x'{}');", hex(&g), idx * 2 + 1, hex(&s))
    }
    pub const AGY: &str = "create table gen_metadata(idx integer primary key, data blob, size integer); create table steps(idx integer primary key, step_type integer, metadata blob);";
    pub const OPENCODE: &str = "create table session_message(id text primary key, type text, time_created integer, data text);";
    pub fn opencode(id: u32, at: u64, took: u64, out: u64) -> String {
        format!(r#"insert into session_message values('{id}', 'assistant', {0}, '{{"time":{{"created":{0},"streamed":{at},"completed":{1}}},"model":{{"id":"deepseek-v4.1-flash","variant":"low"}},"tokens":{{"input":10,"output":{out},"reasoning":100,"cache":{{"read":5,"write":0}}}}}}');"#, at - took, at + 900)
    }

    #[test]
    fn agys_answers_are_read_as_they_are_added() {
        let dir = std::env::temp_dir().join(format!("mine-context-agy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("one.db");
        make(&p, &(AGY.to_owned() + &agy(0, 1_798_520_000_500, 300, 1, 2, "High")));
        let (mut a, mut names) = (Agy::default(), Names::default());
        a.find(&dir, SystemTime::UNIX_EPOCH);
        a.read(&mut names);
        let said = |a: &Agy| a.said().copied().collect::<Vec<_>>();
        assert_eq!(said(&a), [Said { name: 0, used: Used { all: 1800, out: 300 }, at: 1_798_520_000_500, took: 3000 }]);
        // One that is not written to its end yet, and then it is.
        make(&p, "insert into gen_metadata values(1, x'0a00', 0)");
        a.read(&mut names);
        assert_eq!(said(&a).len(), 1);
        make(&p, &("delete from gen_metadata where idx=1;".to_owned() + &agy(1, 1_798_520_009_000, 90, 0, 1, "XHigh")));
        a.read(&mut names);
        assert_eq!((said(&a).len(), said(&a)[1].name), (2, 1));
        // Two at once, and the first of them is the last to be written to its end.
        make(&p, &("insert into gen_metadata values(2, x'0a00', 0);".to_owned() + &agy(3, 1_798_520_010_000, 90, 0, 1, "High")));
        a.read(&mut names);
        assert_eq!(said(&a).len(), 3);
        make(&p, &("delete from gen_metadata where idx=2;".to_owned() + &agy(2, 1_798_520_011_000, 90, 0, 1, "High")));
        a.read(&mut names);
        a.read(&mut names);
        assert_eq!(said(&a).len(), 4);
        // Nonsense in it.
        make(&p, "insert into gen_metadata values(12, x'0affffffff7f01', 0); insert into gen_metadata values(13, x'', 0); insert into gen_metadata values(9223372036854775807, null, 0)");
        a.read(&mut names);
        assert_eq!(said(&a).len(), 4);
        // Others in the folder, and long ago.
        std::fs::write(dir.join("x.db-shm"), "").unwrap();
        let mut b = Agy::default();
        b.find(&dir, SystemTime::now() + std::time::Duration::from_secs(60));
        assert!(b.talks.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
        a.read(&mut names);
        assert_eq!(said(&a).len(), 4);
    }

    #[test]
    fn opencodes_answers_are_read() {
        let dir = std::env::temp_dir().join(format!("mine-context-opencode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("opencode.db");
        let day = 1_798_470_000_000;
        make(&p, &(OPENCODE.to_owned() + &opencode(1, day + 5000, 2000, 300) + &opencode(2, day - 7_200_000, 2000, 300) + "insert into session_message values('3', 'user', 1798470009000, '{}'); insert into session_message values('4', 'assistant', 1798470009000, '{\"time\":{\"created\":1798470009000}}');"));
        let (mut o, mut names) = (OpenCode::new(p), Names::default());
        assert!(o.is_there());
        o.read(day, &mut names);
        assert_eq!(o.said, [Said { name: 0, used: Used { all: 415, out: 400 }, at: day + 5000, took: 2000 }]);
        std::fs::remove_dir_all(&dir).unwrap();
        o.read(day, &mut names);
    }
}
