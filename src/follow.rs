//! One log that only grows (`*.jsonl`): its end first, looked at from the back, then no more than what is added.
//! Logs here reach 160 MB and a line 3 MB, so nothing is ever read whole.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// The first look back, doubled until what is wanted is found.
const FIRST: u64 = 512 * 1024;
/// Never further back than this: a conversation that has said nothing for so long is shown without a number.
const FURTHEST: u64 = 64 * 1024 * 1024;
/// A line longer than this is skipped, not kept in memory.
const LONGEST: usize = 32 * 1024 * 1024;
/// Grown by more than this since the last look (it was hidden for hours): looked at from its end again.
const FAR: u64 = 16 * 1024 * 1024;
/// Read at once.
const CHUNK: usize = 256 * 1024;

pub struct Follow {
    path: PathBuf,
    /// Up to here every whole line has been given out.
    at: u64,
    /// The beginning of a line whose end is not written yet.
    part: Vec<u8>,
    /// In a line that is too long: nothing is kept up to its end.
    skipping: bool,
    /// Grown by more than this at once, it is started again from its end.
    far: u64,
}

pub fn has(line: &[u8], what: &str) -> bool {
    memchr::memmem::find(line, what.as_bytes()).is_some()
}

fn open(path: &Path) -> io::Result<File> {
    // Its writer may go on writing, rename it or delete it meanwhile.
    File::options().read(true).share_mode(7).open(path)
}

impl Follow {
    /// `take` gets the lines at the end of the log, oldest first, and says whether they were enough. If not, it gets
    /// more of them, again from the oldest: it starts anew each time.
    pub fn start(path: &Path, mut take: impl FnMut(&[&[u8]]) -> bool) -> io::Result<Follow> {
        let mut f = open(path)?;
        let size = f.metadata()?.len();
        let mut back = FIRST;
        loop {
            let from = size.saturating_sub(back);
            f.seek(SeekFrom::Start(from))?;
            let mut buf = Vec::new();
            (&mut f).take(size - from).read_to_end(&mut buf)?;
            let end = buf.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
            // Begun in the middle of a line, unless it is the log's first.
            let begin = if from == 0 { 0 } else { buf.iter().position(|b| *b == b'\n').map_or(end, |i| i + 1) };
            let lines: Vec<&[u8]> = buf[begin.min(end)..end].split(|b| *b == b'\n').filter(|l| !l.is_empty()).collect();
            if take(&lines) || from == 0 || back >= FURTHEST {
                let whole = from == 0 || end > 0;
                return Ok(Follow {
                    path: path.to_owned(),
                    at: from + buf.len() as u64,
                    part: if whole { buf[end..].to_vec() } else { Vec::new() },
                    skipping: !whole,
                    far: FAR,
                });
            }
            back *= 2;
        }
    }

    /// All of it, from its first line on, however long: a piece at a time, with the first `more`.
    pub fn whole(path: &Path) -> Follow {
        Follow { path: path.to_owned(), at: 0, part: Vec::new(), skipping: false, far: u64::MAX }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Gives `each` the lines written since. False: the log is not the one it was (shorter now), or far longer: start
    /// again.
    pub fn more(&mut self, mut each: impl FnMut(&[u8])) -> io::Result<bool> {
        let mut f = open(&self.path)?;
        let size = f.metadata()?.len();
        if size < self.at || size - self.at > self.far {
            return Ok(false);
        }
        if size == self.at {
            return Ok(true);
        }
        f.seek(SeekFrom::Start(self.at))?;
        let mut left = size - self.at;
        let mut buf = vec![0; CHUNK.min(left as usize)];
        while left > 0 {
            let want = buf.len().min(left as usize);
            let n = f.read(&mut buf[..want])?;
            if n == 0 {
                break;
            }
            left -= n as u64;
            self.at += n as u64;
            let mut rest = &buf[..n];
            while let Some(i) = memchr::memchr(b'\n', rest) {
                if !std::mem::take(&mut self.skipping) {
                    if self.part.is_empty() {
                        each(&rest[..i]);
                    } else {
                        self.part.extend_from_slice(&rest[..i]);
                        each(&self.part);
                    }
                }
                self.part.clear();
                rest = &rest[i + 1..];
            }
            if !self.skipping {
                self.part.extend_from_slice(rest);
                if self.part.len() > LONGEST {
                    self.part = Vec::new();
                    self.skipping = true;
                }
            }
        }
        // There are many logs: a line's room is not kept for the ones after it.
        if self.part.is_empty() {
            self.part = Vec::new();
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn log(name: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mine-context-follow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        p
    }
    fn add(p: &Path, text: &str) {
        File::options().append(true).open(p).unwrap().write_all(text.as_bytes()).unwrap();
    }
    fn more(f: &mut Follow) -> Vec<String> {
        let mut v = Vec::new();
        assert!(f.more(|l| v.push(String::from_utf8_lossy(l).into_owned())).unwrap());
        v
    }

    #[test]
    fn a_half_written_line_waits_for_its_end() {
        let p = log("half", "하나\n둘\n셋의 앞");
        let mut seen = Vec::new();
        let mut f = Follow::start(&p, |l| {
            seen = l.iter().map(|l| String::from_utf8_lossy(l).into_owned()).collect();
            true
        })
        .unwrap();
        assert_eq!(seen, ["하나", "둘"]);
        assert!(more(&mut f).is_empty());
        add(&p, "과 뒤\n넷\n다섯");
        assert_eq!(more(&mut f), ["셋의 앞과 뒤", "넷"]);
        add(&p, "\n");
        assert_eq!(more(&mut f), ["다섯"]);
    }

    #[test]
    fn it_looks_further_back_until_it_is_enough() {
        let mut text = String::from("찾는 것\n");
        for _ in 0..40_000 {
            text.push_str("아무 상관 없는 줄이 아주 많이 이어진다\n");
        }
        assert!(text.len() as u64 > 3 * FIRST);
        let p = log("back", &text);
        let (mut looks, mut found) = (0, false);
        let mut f = Follow::start(&p, |l| {
            looks += 1;
            found = l.iter().any(|l| *l == "찾는 것".as_bytes());
            found
        })
        .unwrap();
        assert!(found && looks > 1, "{looks}");
        add(&p, "새 줄\n");
        assert_eq!(more(&mut f), ["새 줄"]);
    }

    #[test]
    fn a_line_longer_than_the_first_look_is_whole() {
        let long = "가".repeat(FIRST as usize);
        let p = log("long", &format!("앞\n{long}\n"));
        let mut last = 0;
        Follow::start(&p, |l| {
            last = l.last().map_or(0, |l| l.len());
            !l.is_empty()
        })
        .unwrap();
        assert_eq!(last, long.len());
    }

    #[test]
    fn a_log_that_got_shorter_is_told() {
        let p = log("short", "하나\n둘\n");
        let mut f = Follow::start(&p, |_| true).unwrap();
        std::fs::write(&p, "새\n").unwrap();
        assert!(!f.more(|_| {}).unwrap());
    }
}
