//! Claude Code's open conversations, from what it keeps for itself: a note for each (`sessions\<pid>.json`: name, busy
//! or not) and its log (`projects\<folder>\<session>.jsonl`: how many tokens each answer was given). Neither is a
//! documented format, so whatever is missing or new is left out rather than guessed. Of what was said nothing is kept.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use crate::follow::Follow;

/// Claude Code compacts this far before its window is full: "on auto at 400K, compaction runs at about 367K"
/// (code.claude.com/docs/en/model-config).
const KEPT_FREE: u64 = 33_000;
const AUTO_WINDOW: u64 = 400_000;
const OLD_WINDOW: u64 = 200_000;

/// The note of one running Claude Code.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub pid: u32,
    /// The program's start (FILETIME): another one may have got its number since.
    pub started: u64,
    pub session: String,
    pub cwd: String,
    pub name: String,
    pub doing: Doing,
    /// Since when (ms since 1970).
    pub since: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    Works,
    /// Asks the user something.
    Asks,
    Rests,
}

pub fn note(text: &str) -> Option<Note> {
    let v: Value = serde_json::from_str(text).ok()?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().trim().to_owned();
    // `claude -p` and the like answer once and are gone.
    if v.get("kind").and_then(Value::as_str).is_some_and(|k| k != "interactive") {
        return None;
    }
    let session = s("sessionId");
    // It becomes part of a path.
    if session.is_empty() || !session.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return None;
    }
    let cwd = s("cwd");
    let mut name: String = s("name").chars().map(|c| if c.is_control() { ' ' } else { c }).take(200).collect();
    if name.trim().is_empty() {
        name = Path::new(&cwd).file_name().map_or_else(|| "이름 없는 대화".into(), |n| n.to_string_lossy().into_owned());
    }
    Some(Note {
        pid: v.get("pid")?.as_u64()?.try_into().ok()?,
        started: v.get("procStart").and_then(|p| p.as_u64().or_else(|| p.as_str()?.parse().ok())).unwrap_or(0),
        session,
        cwd,
        name,
        doing: match v.get("status").and_then(Value::as_str) {
            Some("busy" | "shell") => Doing::Works,
            Some("waiting") => Doing::Asks,
            _ => Doing::Rests,
        },
        since: ["statusUpdatedAt", "updatedAt", "startedAt"].iter().find_map(|k| v.get(*k)?.as_u64()).unwrap_or(0),
    })
}

/// The log of `session`, first where Claude Code puts one started in `cwd`.
pub fn log_of(home: &Path, session: &str, cwd: &str) -> Option<PathBuf> {
    let projects = home.join("projects");
    let file = format!("{session}.jsonl");
    let folder: String = cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let at = projects.join(folder).join(&file);
    if at.is_file() {
        return Some(at);
    }
    // Resumed from another folder, or one whose name was shortened.
    std::fs::read_dir(projects).ok()?.flatten().map(|d| d.path().join(&file)).find(|p| p.is_file())
}

/// What the log says of the conversation now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    /// Tokens the last answer was given: what Claude Code itself counts as its context.
    pub used: Option<u64>,
    pub model: String,
    pub effort: String,
    /// Compacted, and nothing answered since: how much is left of it is only known with the next answer (the log's own
    /// "postTokens" leaves out what every conversation begins with, and is less than half).
    pub compacted: bool,
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: Option<String>,
    subtype: Option<String>,
    #[serde(default, rename = "isSidechain")]
    side: bool,
    effort: Option<Value>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    model: Option<String>,
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Usage {
    input_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
}

fn has(line: &[u8], what: &str) -> bool {
    memchr::memmem::find(line, what.as_bytes()).is_some()
}

impl Now {
    /// Takes one line in. True: it said how much is used, or that all before it is gone.
    pub fn take(&mut self, line: &[u8]) -> bool {
        // Most lines are something else, and long.
        if !has(line, "\"usage\"") && !has(line, "\"compact_boundary\"") {
            return false;
        }
        let Ok(l) = serde_json::from_slice::<Line>(line) else { return false };
        if l.side {
            return false;
        }
        match (l.kind.as_deref(), l.subtype.as_deref()) {
            (Some("system"), Some("compact_boundary")) => {
                self.used = None;
                self.compacted = true;
                true
            }
            (Some("assistant"), _) => {
                let Some(m) = l.message else { return false };
                let (Some(model), Some(u)) = (m.model, m.usage) else { return false };
                let used = [u.input_tokens, u.cache_read_input_tokens, u.cache_creation_input_tokens].into_iter().flatten().fold(0u64, u64::saturating_add);
                // Claude Code's own words (an error, "interrupted") are written as an answer that used nothing.
                if used == 0 || model == "<synthetic>" {
                    return false;
                }
                *self = Now {
                    used: Some(used),
                    model,
                    effort: l.effort.as_ref().and_then(Value::as_str).unwrap_or_default().to_owned(),
                    compacted: false,
                };
                true
            }
            _ => false,
        }
    }
}

/// A conversation's log, followed.
pub struct Log {
    follow: Follow,
    pub now: Now,
}

impl Log {
    pub fn open(path: &Path) -> std::io::Result<Log> {
        let mut now = Now::default();
        let follow = Follow::start(path, |lines| {
            now = Now::default();
            // The latest that says something, and with a compaction the model of the answer before it.
            for (i, l) in lines.iter().enumerate().rev() {
                let mut n = Now::default();
                if !n.take(l) {
                    continue;
                }
                if n.compacted {
                    let mut before = Now::default();
                    if lines[..i].iter().rev().any(|l| before.take(l) && before.used.is_some()) {
                        (n.model, n.effort) = (before.model, before.effort);
                    }
                }
                now = n;
                return true;
            }
            false
        })?;
        Ok(Log { follow, now })
    }

    /// Reads what was added.
    pub fn more(&mut self) -> std::io::Result<()> {
        let now = &mut self.now;
        if !self.follow.more(|l| {
            now.take(l);
        })? {
            *self = Log::open(&self.follow.path().to_owned())?;
        }
        Ok(())
    }
}

/// `claude-opus-5-6` as "Opus 5.6"; one that is named otherwise as it is.
pub fn model_name(id: &str) -> String {
    let plain = id.split('[').next().unwrap_or(id);
    let Some(rest) = plain.strip_prefix("claude-") else { return id.to_owned() };
    let mut parts = rest.split('-');
    let Some(family) = parts.next().filter(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_alphabetic())) else { return id.to_owned() };
    // A date at the end is not part of the version.
    let version: Vec<&str> = parts.take_while(|p| p.len() < 3 && p.bytes().all(|b| b.is_ascii_digit())).collect();
    let mut name = family[..1].to_ascii_uppercase() + &family[1..];
    if !version.is_empty() {
        name.push(' ');
        name.push_str(&version.join("."));
    }
    name
}

/// What the settings say of when Claude Code compacts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    all: Value,
    /// It does not compact by itself: the window is what there is.
    off: bool,
}

/// `400000`, `"400000"`, `"200k"`, `"1M"`; "auto" and what is not known: none.
fn tokens(v: &Value) -> Option<u64> {
    let n = match v {
        Value::Number(n) => n.as_u64()?,
        Value::String(s) => {
            let s = s.trim().to_ascii_lowercase();
            let (digits, times) = match s.strip_suffix('k').map(|d| (d, 1_000)).or_else(|| s.strip_suffix('m').map(|d| (d, 1_000_000))) {
                Some((d, t)) => (d, t),
                None => (s.as_str(), 1),
            };
            digits.parse::<u64>().ok()?.checked_mul(times)?
        }
        _ => return None,
    };
    (n >= 100_000).then_some(n)
}

impl Settings {
    /// The two files' texts; none if one of them is not whole (caught while it was written).
    pub fn whole(settings: &str, own: &str) -> Option<Settings> {
        let ok = |t: &str| t.trim().is_empty() || serde_json::from_str::<serde::de::IgnoredAny>(t).is_ok();
        (ok(settings) && ok(own)).then(|| Settings::parse(settings, own))
    }

    /// `settings`: settings.json. `own`: `.claude.json`, where `/config` keeps whether it compacts by itself.
    pub fn parse(settings: &str, own: &str) -> Settings {
        #[derive(Default, Deserialize)]
        struct Own {
            #[serde(rename = "autoCompactEnabled")]
            compacts: Option<bool>,
        }
        let all: Value = serde_json::from_str(settings).unwrap_or_default();
        let set = |k: &str| all["env"][k].as_str().is_some_and(|v| matches!(v.trim(), "1" | "true" | "yes" | "on"));
        let compacts = all["autoCompactEnabled"].as_bool().or_else(|| serde_json::from_str::<Own>(own).unwrap_or_default().compacts);
        Settings { off: compacts == Some(false) || set("DISABLE_AUTO_COMPACT") || set("DISABLE_COMPACT"), all }
    }

    /// Whether a conversation is compacted by itself when it is full.
    pub fn compacts(&self) -> bool {
        !self.off
    }

    /// How much a conversation with `model` holds: up to where it is compacted, or all of the window. None: not a model
    /// whose window is known.
    pub fn full(&self, model: &str) -> Option<u64> {
        let id = model.split('[').next().unwrap_or(model);
        if !id.starts_with("claude-") {
            return None;
        }
        let a = &self.all;
        let env = tokens(&a["env"]["CLAUDE_CODE_AUTO_COMPACT_WINDOW"]);
        let own = env.or_else(|| tokens(&a["modelSettings"][id]["autoCompactWindow"])).or_else(|| tokens(&a["autoCompactWindow"]));
        let most = if wide(id) || model.ends_with("[1m]") { 1_000_000 } else { OLD_WINDOW };
        if self.off {
            return Some(most);
        }
        Some(own.unwrap_or(if most > OLD_WINDOW { AUTO_WINDOW } else { OLD_WINDOW }).min(most) - KEPT_FREE)
    }
}

/// Those with a window of a million of their own: Opus from 4.7, Sonnet from 5, Haiku from 5.5, Fable. One not known yet
/// is newer still.
fn wide(id: &str) -> bool {
    let Some(rest) = id.strip_prefix("claude-") else { return false };
    let mut parts = rest.split('-');
    let family = parts.next().unwrap_or_default();
    // `claude-3-5-haiku-…`: the oldest ones have the version first.
    if family.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut n = parts.map_while(|p| if p.len() < 3 { p.parse::<u32>().ok() } else { None });
    let v = (n.next().unwrap_or(0), n.next().unwrap_or(0));
    match family {
        "opus" => v >= (4, 7),
        "sonnet" => v >= (5, 0),
        "haiku" => v >= (5, 5),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(tokens: u64, more: &str) -> String {
        format!(
            r#"{{"type":"assistant","isSidechain":false,"timestamp":"2026-12-29T01:00:00.000Z","effort":"xhigh","message":{{"model":"claude-opus-5-6","content":[{{"type":"text","text":"비밀"}}],"usage":{{"input_tokens":2,"cache_read_input_tokens":{tokens},"cache_creation_input_tokens":8,"output_tokens":999}}}}{more}}}"#
        )
    }
    const COMPACTED: &str = r#"{"type":"system","subtype":"compact_boundary","timestamp":"2026-12-29T02:00:00.000Z","isSidechain":false,"compactMetadata":{"trigger":"auto","preTokens":365365,"postTokens":42454}}"#;

    fn after(lines: &[&str]) -> Now {
        let mut n = Now::default();
        for l in lines {
            n.take(l.as_bytes());
        }
        n
    }

    #[test]
    fn the_context_is_what_the_last_answer_was_given() {
        let n = after(&[&answer(100, ""), &answer(5000, "")]);
        assert_eq!((n.used, n.model.as_str(), n.effort.as_str()), (Some(5010), "claude-opus-5-6", "xhigh"));
    }

    #[test]
    fn a_helper_or_claude_codes_own_words_change_nothing() {
        let own = answer(0, "").replace("\"input_tokens\":2", "\"input_tokens\":0").replace(":8,", ":0,");
        let synthetic = answer(70, "").replace("claude-opus-5-6", "<synthetic>");
        let helper = answer(9, "").replace("\"isSidechain\":false", "\"isSidechain\":true");
        let said = r#"{"type":"user","message":{"role":"user","content":"\"usage\" 와 \"compact_boundary\""}}"#;
        assert_eq!(after(&[&answer(5000, ""), &own, &synthetic, &helper, said, "{\"usage\" 깨진 줄"]).used, Some(5010));
    }

    #[test]
    fn after_a_compaction_there_is_no_number_until_the_next_answer() {
        let n = after(&[&answer(5000, ""), COMPACTED]);
        assert_eq!((n.used, n.compacted, n.model.as_str()), (None, true, "claude-opus-5-6"));
        let n = after(&[&answer(5000, ""), COMPACTED, &answer(90, "")]);
        assert_eq!((n.used, n.compacted), (Some(100), false));
    }

    #[test]
    fn a_log_is_read_from_its_end_and_then_as_it_grows() {
        let p = std::env::temp_dir().join(format!("mine-context-log-{}.jsonl", std::process::id()));
        std::fs::write(&p, format!("{}\n{COMPACTED}\n", answer(5000, ""))).unwrap();
        let mut l = Log::open(&p).unwrap();
        assert_eq!((l.now.used, l.now.compacted, l.now.model.as_str()), (None, true, "claude-opus-5-6"));
        std::fs::write(&p, format!("{}\n{COMPACTED}\n{}\n", answer(5000, ""), answer(90, ""))).unwrap();
        l.more().unwrap();
        assert_eq!(l.now.used, Some(100));
        std::fs::write(&p, format!("{}\n", answer(1, ""))).unwrap();
        l.more().unwrap();
        assert_eq!(l.now.used, Some(11));
    }

    #[test]
    fn a_note_is_an_open_conversation() {
        let text = r#"{"pid":14560,"sessionId":"c2aba79a-8113","cwd":"C:\\Users\\me\\일","procStart":"134429805385886096","kind":"interactive","name":"컨텍스트\n현황","status":"busy","updatedAt":7,"statusUpdatedAt":5}"#;
        let n = note(text).unwrap();
        assert_eq!((n.pid, n.started, n.name.as_str(), n.doing, n.since), (14560, 134429805385886096, "컨텍스트 현황", Doing::Works, 5));
        assert_eq!(note(&text.replace("busy", "waiting")).unwrap().doing, Doing::Asks);
        assert_eq!(note(&text.replace("컨텍스트\\n현황", "")).unwrap().name, "일");
        assert!(note(&text.replace("interactive", "print")).is_none());
        assert!(note(&text.replace("c2aba79a-8113", "..\\\\..\\\\x")).is_none());
        assert!(note("{").is_none());
    }

    #[test]
    fn models_are_named_as_people_do() {
        for (id, name) in [("claude-opus-5-6", "Opus 5.6"), ("claude-haiku-5-5-20260901", "Haiku 5.5"), ("claude-opus-5-6[1m]", "Opus 5.6"), ("claude-sonnet-5", "Sonnet 5"), ("gpt-6", "gpt-6"), ("", ""), ("claude-", "claude-")] {
            assert_eq!(model_name(id), name);
        }
    }

    #[test]
    fn where_it_is_compacted() {
        assert_eq!(Settings::parse("{}", "").full("deepseek-v4"), None);
        trait Of {
            fn of(&self, model: &str) -> u64;
        }
        impl Of for Settings {
            fn of(&self, model: &str) -> u64 {
                self.full(model).unwrap()
            }
        }
        let s = Settings::parse(r#"{"modelSettings":{"claude-opus-5-6":{"effortLevel":"xhigh"}}}"#, "");
        assert_eq!(s.of("claude-opus-5-6"), 367_000);
        assert_eq!(s.of("claude-sonnet-4-6"), 167_000);
        assert_eq!(s.of("claude-3-5-haiku-20241022"), 167_000);
        assert_eq!(s.of("claude-fable-5-2"), 367_000);
        let s = Settings::parse(r#"{"autoCompactWindow":"1M","modelSettings":{"claude-opus-5-6":{"autoCompactWindow":250000}}}"#, "");
        assert_eq!((s.of("claude-opus-5-6"), s.of("claude-sonnet-5-6"), s.of("claude-haiku-4-5")), (217_000, 967_000, 167_000));
        let s = Settings::parse(r#"{"autoCompactWindow":"auto","env":{"CLAUDE_CODE_AUTO_COMPACT_WINDOW":"300k"}}"#, "");
        assert_eq!(s.of("claude-opus-5-6"), 267_000);
        assert_eq!(Settings::parse("[", "").of("claude-opus-5-6"), 367_000);
        assert_eq!(Settings::parse(r#"{"autoCompactWindow":5}"#, "").of("claude-opus-5-6"), 367_000);
        let s = Settings::parse("{}", r#"{"projects":{},"autoCompactEnabled":false}"#);
        assert_eq!((s.compacts(), s.of("claude-opus-5-6"), s.of("claude-sonnet-4-6")), (false, 1_000_000, 200_000));
        assert!(Settings::parse(r#"{"autoCompactEnabled":true}"#, r#"{"autoCompactEnabled":false}"#).compacts());
    }
}
