//! The rules the AIs read each time (`MEMORY.md`, `CLAUDE.md`, `AGENTS.md`, `GEMINI.md`): how much of what is read of
//! them at most they fill. What is over it is not read, and nobody says so.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::homes::{Homes, one};
use crate::look::{Tone, commas};
use crate::top::{Notes, Rule, Rules};

pub const EVERY: Duration = Duration::from_secs(5);

/// Claude Code reads its list of notes up to here (https://code.claude.com/docs/en/memory).
const MEMORY: u64 = 25_000;
const MEMORY_LINES: u64 = 200;
/// What it advises for a CLAUDE.md; all of it is read.
const ADVISED: u64 = 200;
/// Codex reads so much of all AGENTS.md together, unless it is told another number (https://developers.openai.com/codex/guides/agents-md).
const CODEX: u64 = 32 * 1024;
/// AGY of each of its files (https://antigravity.google/docs/rules).
const AGY: u64 = 24_000;
/// Shown; of the others their hint tells.
const MOST: usize = 2;
const NEAR: f32 = 0.95;
const HIGH: f32 = 0.8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Memory,
    Claude,
    /// Read up to so much by Codex.
    Codex(u64),
    Agy,
    /// An AGENTS.md of a project: Codex reads it, and AGY if there is one.
    Both(u64),
}

struct Found {
    kind: Kind,
    path: PathBuf,
    /// Whose it is, for when there are two of the same name.
    of: String,
}

pub struct Reader {
    homes: Homes,
    /// Each file's time and length when its lines were counted, and how many it had.
    lines: HashMap<PathBuf, (Option<SystemTime>, u64, u64)>,
}

/// As Claude Code names a folder's own among its projects.
pub fn folder(cwd: &str) -> String {
    cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

fn name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned())
}

impl Reader {
    pub fn new(homes: Homes) -> Reader {
        Reader { homes, lines: HashMap::new() }
    }

    /// `open`: Claude Code's folder and the folder it works in, of each open conversation.
    pub fn read(&mut self, open: &[(PathBuf, String)]) -> Rules {
        let (found, notes) = self.found(open);
        let mut seen = Vec::new();
        let mut all: Vec<(f32, Rule)> = Vec::new();
        for f in &found {
            let id = one(&f.path);
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            let Some((size, lines)) = self.size(&f.path) else { continue };
            let file = name(&f.path);
            let two = found.iter().any(|o| name(&o.path) == file && one(&o.path) != one(&f.path));
            all.push(rule(f.kind, if two { format!("{} · {file}", f.of) } else { file }, size, lines));
        }
        self.lines.retain(|p, _| found.iter().any(|f| f.path == *p));
        // The fullest first; those that are as full stay as they were found.
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        let rest: Vec<String> = all.iter().skip(MOST).map(|(_, r)| format!("{} {}%", r.name, r.percent)).collect();
        let mut files: Vec<Rule> = all.into_iter().take(MOST).map(|(_, r)| r).collect();
        if !rest.is_empty() {
            files.iter_mut().for_each(|r| r.tip.push_str(&format!("\r\n그 밖에: {}", rest.join(", "))));
        }
        Rules { files, notes }
    }

    fn found(&self, open: &[(PathBuf, String)]) -> (Vec<Found>, Option<Notes>) {
        let mut all = Vec::new();
        let mut add = |kind, path: PathBuf, of: &str| {
            if path.is_file() {
                all.push(Found { kind, path, of: of.to_owned() });
            }
        };
        let most = self.homes.codex.iter().find_map(|c| told(&std::fs::read_to_string(c.join("config.toml")).ok()?)).unwrap_or(CODEX);
        let agy = self.homes.gemini.is_dir();
        let mut memories: Vec<PathBuf> = Vec::new();
        for (home, cwd) in open {
            let at = Path::new(cwd);
            let of = name(at);
            // One for a whole repository, wherever in it the work is.
            let root = at.ancestors().find(|d| d.join(".git").exists());
            let own = [Some(at), root].into_iter().flatten().map(|d| home.join("projects").join(folder(&d.to_string_lossy())).join("memory")).find(|d| d.is_dir());
            if let Some(m) = own {
                add(Kind::Memory, m.join("MEMORY.md"), &of);
                if memories.iter().all(|o| one(o) != one(&m)) {
                    memories.push(m);
                }
            }
            for d in at.ancestors() {
                for f in ["CLAUDE.md", ".claude\\CLAUDE.md", "CLAUDE.local.md"] {
                    add(Kind::Claude, d.join(f), &name(d));
                }
            }
            for d in at.ancestors().take_while(|d| root.map_or(*d == at, |r| d.starts_with(r))) {
                add(if agy { Kind::Both(most.min(AGY)) } else { Kind::Both(most) }, d.join("AGENTS.md"), &name(d));
                add(Kind::Agy, d.join("GEMINI.md"), &name(d));
            }
        }
        for h in &self.homes.claude {
            add(Kind::Claude, h.dir.join("CLAUDE.md"), "모든 대화");
        }
        for c in &self.homes.codex {
            let own = c.join("AGENTS.override.md");
            add(Kind::Codex(most), if own.is_file() { own } else { c.join("AGENTS.md") }, "Codex");
        }
        for f in ["GEMINI.md", "AGENTS.md", "config\\GEMINI.md", "config\\AGENTS.md"] {
            add(Kind::Agy, self.homes.gemini.join(f), "AGY");
        }
        let mut each: Vec<(String, u64)> = memories.iter().flat_map(|m| std::fs::read_dir(m).into_iter().flatten().flatten()).filter_map(|f| {
            let n = f.file_name().to_string_lossy().into_owned();
            let m = f.metadata().ok()?;
            (m.is_file() && n.to_lowercase().ends_with(".md") && !n.eq_ignore_ascii_case("MEMORY.md")).then(|| (n, m.len()))
        }).collect();
        each.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        (all, (!each.is_empty()).then_some(Notes { each }))
    }

    /// Bytes and lines.
    fn size(&mut self, p: &Path) -> Option<(u64, u64)> {
        let m = std::fs::metadata(p).ok()?;
        let (t, size) = (m.modified().ok(), m.len());
        if let Some((_, _, lines)) = self.lines.get(p).filter(|o| (o.0, o.1) == (t, size)) {
            return Some((size, *lines));
        }
        // None is so long; one that is, is no text.
        let text = if size < 8 << 20 { std::fs::read(p).ok()? } else { Vec::new() };
        let lines = memchr::memchr_iter(b'\n', &text).count() as u64 + (text.last().is_some_and(|b| *b != b'\n')) as u64;
        self.lines.insert(p.to_owned(), (t, size, lines));
        Some((size, lines))
    }
}

/// `project_doc_max_bytes` of Codex's config.toml.
fn told(toml: &str) -> Option<u64> {
    let l = toml.lines().map(str::trim).take_while(|l| !l.starts_with('[')).find(|l| l.starts_with("project_doc_max_bytes"))?;
    l.split_once('=')?.1.split('#').next()?.trim().replace('_', "").parse().ok().filter(|n| *n > 0)
}

/// How full it is, and what is shown of it.
fn rule(kind: Kind, name: String, size: u64, lines: u64) -> (f32, Rule) {
    let of = |n: u64, most: u64| n as f32 / most as f32;
    let (full, value, short, tip) = match kind {
        Kind::Memory => {
            let (a, b) = (of(size, MEMORY), of(lines, MEMORY_LINES));
            let by_size = [format!("{} / {} B", commas(size), commas(MEMORY)), format!("{} B", commas(size))];
            let by_lines = [format!("{lines} / {MEMORY_LINES}줄"), format!("{lines}줄")];
            let [value, short] = if a >= b { by_size } else { by_lines };
            (a.max(b), value, short, format!("Claude가 대화를 열 때마다 읽는 메모 목록\r\n{} / {}바이트, {lines} / {MEMORY_LINES}줄\r\n둘 중 하나라도 넘으면 그 뒤는 읽히지 않아요", commas(size), commas(MEMORY)))
        }
        Kind::Claude => (of(lines, ADVISED), format!("{lines} / 권장 {ADVISED}줄"), format!("{lines}줄"), format!("Claude가 대화를 열 때마다 읽는 규칙\r\n{lines}줄, {}바이트\r\n{ADVISED}줄 아래를 권해요. 넘어도 잘리지는 않아요", commas(size))),
        Kind::Codex(most) | Kind::Both(most) => {
            let who = if kind == Kind::Codex(most) { "Codex가 읽는 규칙" } else { "Codex와 AGY가 읽는 규칙" };
            (of(size, most), format!("{} / {} B", commas(size), commas(most)), format!("{} B", commas(size)), format!("{who}\r\n{} / {}바이트\r\n넘으면 그 뒤는 읽히지 않아요", commas(size), commas(most)))
        }
        Kind::Agy => (of(size, AGY), format!("{} / {} B", commas(size), commas(AGY)), format!("{} B", commas(size)), format!("AGY가 읽는 규칙\r\n{} / {}바이트\r\n넘으면 그 뒤는 읽히지 않아요", commas(size), commas(AGY))),
    };
    // Nothing of a CLAUDE.md is lost: it is never more than a hint.
    let tone = match kind {
        Kind::Claude if full > 1. => Tone::High,
        Kind::Claude => Tone::Calm,
        _ if full >= NEAR => Tone::Near,
        _ if full >= HIGH => Tone::High,
        _ => Tone::Calm,
    };
    // Rounded down: it is not full before it is.
    (full, Rule { name, value: [value, short], percent: (full * 100. + 0.001) as u64, fill: full.min(1.), tone, tip })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::homes::homes;

    fn put(p: PathBuf, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn what_is_read_each_time_and_how_full_it_is() {
        let u = std::env::temp_dir().join(format!("mine-context-rules-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&u);
        let work = u.join("dev\\app");
        std::fs::create_dir_all(work.join("sub")).unwrap();
        let claude = u.join(".claude");
        let open = [(claude.clone(), work.join("sub").to_string_lossy().into_owned())];
        let read = |r: &mut Reader| {
            let r = r.read(&open);
            (r.files.iter().map(|f| (f.name.clone(), f.value[0].clone(), f.percent, f.tone)).collect::<Vec<_>>(), r.notes)
        };
        let mut r = Reader::new(homes(&u, Default::default()));
        assert_eq!(read(&mut r), (vec![], None));
        // Its notes are its repository's.
        std::fs::create_dir_all(work.join(".git")).unwrap();
        let m = claude.join("projects").join(folder(&work.to_string_lossy())).join("memory");
        put(m.join("MEMORY.md"), &"가\n".repeat(20));
        put(m.join("a.md"), "12345");
        put(m.join("b.MD"), "1234567");
        put(m.join("c.txt"), "1");
        let (files, notes) = read(&mut r);
        // 20 of 200 lines are more than 80 of 25,000 bytes.
        assert_eq!(files, [("MEMORY.md".into(), "20 / 200줄".into(), 10, Tone::Calm)]);
        assert_eq!(notes.unwrap().each, [("b.MD".into(), 7), ("a.md".into(), 5)]);
        put(m.join("MEMORY.md"), &"x".repeat(24_000));
        put(work.join("AGENTS.md"), &"x".repeat(26_214));
        put(work.join("CLAUDE.md"), &"x\n".repeat(150));
        assert_eq!(read(&mut r).0, [("MEMORY.md".into(), "24,000 / 25,000 B".into(), 96, Tone::Near), ("AGENTS.md".into(), "26,214 / 32,768 B".into(), 79, Tone::Calm)]);
        assert!(r.read(&open).files[0].tip.ends_with("그 밖에: CLAUDE.md 75%"));
        // AGY is here, too, and reads less of it; Codex has one of its own, and is told to read more.
        std::fs::create_dir_all(u.join(".gemini")).unwrap();
        put(u.join(".codex\\AGENTS.md"), &"x".repeat(100));
        put(u.join(".codex\\config.toml"), "model = 'x'\nproject_doc_max_bytes = 65_536 # more\n[a]\nproject_doc_max_bytes = 1\n");
        let (files, _) = read(&mut r);
        assert_eq!(files[0], ("app · AGENTS.md".into(), "26,214 / 24,000 B".into(), 109, Tone::Near));
        assert!(r.read(&open).files[0].tip.contains("Codex · AGENTS.md 0%"));
        // A long CLAUDE.md is all read.
        put(work.join("CLAUDE.md"), &"x\n".repeat(500));
        assert_eq!(read(&mut r).0[0], ("CLAUDE.md".into(), "500 / 권장 200줄".into(), 250, Tone::High));
        std::fs::remove_dir_all(&u).unwrap();
        assert!(read(&mut r).0.is_empty() && r.lines.is_empty());
    }
}
