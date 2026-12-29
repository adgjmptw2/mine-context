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
/// Percent.
const NEAR: u64 = 95;
const HIGH: u64 = 80;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Memory,
    Claude,
    /// Read by Codex up to so much of all of them; and by AGY, too?
    Codex(u64, bool),
    Agy,
}

struct Found {
    kind: Kind,
    /// Several are read as one.
    paths: Vec<PathBuf>,
    /// Whose it is, for when there are two of the same name.
    of: String,
}

impl Found {
    fn name(&self) -> String {
        let n = name(self.paths.last().unwrap());
        if self.paths.len() > 1 { format!("{n} {}개", self.paths.len()) } else { n }
    }

    fn same(&self, o: &Found) -> bool {
        self.paths.iter().map(|p| one(p)).eq(o.paths.iter().map(|p| one(p)))
    }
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

/// The folder a repository's own `.git` is in, if `root` is only a second place to work in it (`git worktree`).
fn first(root: &Path) -> Option<PathBuf> {
    let to = std::fs::read_to_string(root.join(".git")).ok()?;
    // It may be written from there on, with `..`.
    let to = std::path::absolute(root.join(to.trim().strip_prefix("gitdir:")?.trim())).ok()?;
    // <first>\.git\worktrees\<name>
    let git = to.parent().filter(|w| w.file_name().is_some_and(|n| n == "worktrees"))?.parent()?;
    // One without a place to work in has no folder of its own.
    if git.file_name()? != ".git" {
        return None;
    }
    Some(git.parent()?.to_owned())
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
        let mut all: Vec<(f32, Rule)> = Vec::new();
        for (i, f) in found.iter().enumerate() {
            if found[..i].iter().any(|o| o.same(f)) {
                continue;
            }
            let sizes: Vec<(&Path, u64, u64)> = f.paths.iter().filter_map(|p| self.size(p).map(|(size, lines)| (p.as_path(), size, lines))).collect();
            if sizes.is_empty() {
                continue;
            }
            let file = f.name();
            let two = found.iter().any(|o| o.name() == file && !o.same(f));
            all.push(rule(f.kind, if two { format!("{} · {file}", f.of) } else { file }, &sizes, &self.homes.codex));
        }
        self.lines.retain(|p, _| found.iter().any(|f| f.paths.contains(p)));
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
        let mut add = |kind, paths: Vec<PathBuf>, of: &str| {
            let paths: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
            if !paths.is_empty() {
                all.push(Found { kind, paths, of: of.to_owned() });
            }
        };
        let most = self.homes.codex.iter().find_map(|c| told(&std::fs::read_to_string(c.join("config.toml")).ok()?)).unwrap_or(CODEX);
        let (codex, agy) = (self.homes.codex.iter().any(|c| c.is_dir()), self.homes.gemini.is_dir());
        // Of a folder's two, Codex reads the first there is.
        let agents = |d: &Path| ["AGENTS.override.md", "AGENTS.md"].map(|f| d.join(f)).into_iter().find(|p| p.is_file());
        let global = self.homes.codex.iter().find_map(|c| agents(c));
        for h in &self.homes.claude {
            add(Kind::Claude, vec![h.dir.join("CLAUDE.md")], "모든 대화");
        }
        let (mut memories, mut alone): (Vec<PathBuf>, bool) = (Vec::new(), true);
        for (home, cwd) in open {
            let at = Path::new(cwd);
            // One for a whole repository, wherever in it the work is.
            let root = at.ancestors().find(|d| d.join(".git").exists());
            let own = [root.and_then(first), root.map(Path::to_owned), Some(at.to_owned())].into_iter().flatten().map(|d| (home.join("projects").join(folder(&d.to_string_lossy())).join("memory"), name(&d))).find(|d| d.0.is_dir());
            if let Some((m, of)) = own {
                add(Kind::Memory, vec![m.join("MEMORY.md")], &of);
                if memories.iter().all(|o| one(o) != one(&m)) {
                    memories.push(m);
                }
            }
            for d in at.ancestors() {
                for f in ["CLAUDE.md", ".claude\\CLAUDE.md", "CLAUDE.local.md"] {
                    add(Kind::Claude, vec![d.join(f)], &name(d));
                }
            }
            // From the repository's folder down to where the work is.
            let mut down: Vec<&Path> = at.ancestors().take_while(|d| root.map_or(*d == at, |r| d.starts_with(r))).collect();
            down.reverse();
            let here: Vec<PathBuf> = down.iter().filter_map(|d| agents(d)).collect();
            if codex && !here.is_empty() {
                alone = false;
                add(Kind::Codex(most, agy), global.iter().cloned().chain(here).collect(), &name(at));
            }
            for d in down.into_iter().filter(|_| agy) {
                add(Kind::Agy, vec![d.join("GEMINI.md")], &name(d));
                // Codex reads another one there, or is not here.
                if !codex || d.join("AGENTS.override.md").is_file() {
                    add(Kind::Agy, vec![d.join("AGENTS.md")], &name(d));
                }
            }
        }
        if alone {
            add(Kind::Codex(most, false), global.into_iter().collect(), "Codex");
        }
        for f in ["GEMINI.md", "AGENTS.md", "config\\GEMINI.md", "config\\AGENTS.md"] {
            add(Kind::Agy, vec![self.homes.gemini.join(f)], "AGY");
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

/// How full it is, and what is shown of it. `files`: each with its bytes and lines.
fn rule(kind: Kind, name: String, files: &[(&Path, u64, u64)], codex: &[PathBuf]) -> (f32, Rule) {
    let (size, lines) = files.iter().fold((0, 0), |a, f| (a.0 + f.1, a.1 + f.2));
    let of = |(n, most): (u64, u64)| n as f32 / most as f32;
    let bytes = |(n, most): (u64, u64)| [format!("{} / {} B", commas(n), commas(most)), format!("{} B", commas(n))];
    let cut = "넘으면 그 뒤는 읽히지 않아요";
    let (full, value, tip) = match kind {
        Kind::Memory => {
            let (a, b) = ((size, MEMORY), (lines, MEMORY_LINES));
            let tip = format!("Claude가 대화를 열 때마다 읽는 메모 목록\r\n{} / {}바이트, {lines} / {MEMORY_LINES}줄\r\n둘 중 하나라도 {cut}", commas(size), commas(MEMORY));
            if of(a) >= of(b) { (a, bytes(a), tip) } else { (b, [format!("{lines} / {MEMORY_LINES}줄"), format!("{lines}줄")], tip) }
        }
        Kind::Claude => ((lines, ADVISED), [format!("{lines} / 권장 {ADVISED}줄"), format!("{lines}줄")], format!("Claude가 대화를 열 때마다 읽는 규칙\r\n{lines}줄, {}바이트\r\n{ADVISED}줄 아래를 권해요. 넘어도 잘리지는 않아요", commas(size))),
        Kind::Codex(most, agy) => {
            // AGY goes by each file, and does not read those only Codex knows.
            let its = files.iter().filter(|f| agy && !codex.iter().any(|c| f.0.starts_with(c)) && f.0.file_name().is_some_and(|n| n.eq_ignore_ascii_case("AGENTS.md")));
            let largest = its.map(|f| f.1).max();
            let (all, each) = ((size, most), (largest.unwrap_or(0), AGY));
            let (full, whose) = if of(each) > of(all) { (each, "AGY") } else { (all, "Codex") };
            let mut tip = format!("{}\r\n{} / {}바이트 ({whose} 기준)\r\n{cut}", if largest.is_some() { "Codex와 AGY가 읽는 규칙" } else { "Codex가 읽는 규칙" }, commas(full.0), commas(full.1));
            if files.len() > 1 {
                files.iter().for_each(|f| tip.push_str(&format!("\r\n{}  {} B", f.0.display(), commas(f.1))));
            }
            (full, bytes(full), tip)
        }
        Kind::Agy => ((size, AGY), bytes((size, AGY)), format!("AGY가 읽는 규칙\r\n{} / {}바이트\r\n{cut}", commas(size), commas(AGY))),
    };
    // Rounded down: it is not full before it is.
    let (percent, fill) = (full.0.saturating_mul(100) / full.1, of(full));
    // Nothing of a CLAUDE.md is lost: it is never more than a hint.
    let tone = match kind {
        Kind::Claude if fill > 1. => Tone::High,
        Kind::Claude => Tone::Calm,
        _ if percent >= NEAR => Tone::Near,
        _ if percent >= HIGH => Tone::High,
        _ => Tone::Calm,
    };
    (fill, Rule { name, value, percent, fill: fill.min(1.), tone, tip })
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
        // Without Codex and AGY nobody reads this one.
        put(work.join("AGENTS.md"), &"x".repeat(26_214));
        assert_eq!(read(&mut r).0.len(), 1);
        std::fs::create_dir_all(u.join(".codex")).unwrap();
        put(work.join("CLAUDE.md"), &"x\n".repeat(150));
        assert_eq!(read(&mut r).0, [("MEMORY.md".into(), "24,000 / 25,000 B".into(), 96, Tone::Near), ("AGENTS.md".into(), "26,214 / 32,768 B".into(), 79, Tone::Calm)]);
        assert!(r.read(&open).files[0].tip.ends_with("그 밖에: CLAUDE.md 75%"));
        // Codex reads its own and one further down with it, and there another before it: together they are too much.
        put(u.join(".codex\\AGENTS.md"), &"x".repeat(100));
        put(work.join("sub\\AGENTS.md"), &"x".repeat(30_000));
        put(work.join("sub\\AGENTS.override.md"), &"x".repeat(7_000));
        assert_eq!(read(&mut r).0[0], ("AGENTS.override.md 3개".into(), "33,314 / 32,768 B".into(), 101, Tone::Near));
        // It is told to read more; AGY is here, too, and reads less of each.
        put(u.join(".codex\\config.toml"), "model = 'x'\nproject_doc_max_bytes = 65_536 # more\n[a]\nproject_doc_max_bytes = 1\n");
        assert_eq!(read(&mut r).0[0].0, "MEMORY.md");
        std::fs::create_dir_all(u.join(".gemini")).unwrap();
        // That one is not read by Codex, but by AGY.
        let both = r.read(&open).files;
        assert_eq!((both[0].name.as_str(), both[0].value[0].as_str(), both[0].percent), ("AGENTS.md", "30,000 / 24,000 B", 125));
        assert!(both[0].tip.starts_with("AGY가 읽는 규칙"));
        let first = both[1].clone();
        assert_eq!((first.value[0].as_str(), first.percent), ("26,214 / 24,000 B", 109));
        assert!(first.tip.starts_with("Codex와 AGY가 읽는 규칙") && first.tip.contains("(AGY 기준)") && first.tip.contains("sub\\AGENTS.override.md  7,000 B"));
        // One for all conversations goes by that, though it is over the folder as well.
        put(claude.join("CLAUDE.md"), "x\n");
        assert!(r.read(&open).files[0].tip.contains("모든 대화 · CLAUDE.md 0%"));
        std::fs::remove_file(claude.join("CLAUDE.md")).unwrap();
        // A long CLAUDE.md is all read.
        put(work.join("CLAUDE.md"), &"x\n".repeat(500));
        assert_eq!(read(&mut r).0[0], ("CLAUDE.md".into(), "500 / 권장 200줄".into(), 250, Tone::High));
        // Another place to work in the same repository has the same notes.
        let tree = u.join("tree");
        put(tree.join(".git"), &format!("gitdir: {}\n", work.join(".git\\worktrees\\tree").display().to_string().replace('\\', "/")));
        let there = [(claude.clone(), tree.to_string_lossy().into_owned())];
        assert_eq!(r.read(&there).notes.unwrap().each.len(), 2);
        put(tree.join(".git"), "gitdir: ../dev/app/.git/worktrees/tree\n");
        assert_eq!(r.read(&there).notes.unwrap().each.len(), 2);
        put(tree.join(".git"), "gitdir: ../dev/app/x.git/worktrees/tree\n");
        assert!(super::first(&tree).is_none() && r.read(&there).notes.is_none());
        std::fs::remove_dir_all(&u).unwrap();
        assert!(read(&mut r).0.is_empty() && r.lines.is_empty());
    }
}
