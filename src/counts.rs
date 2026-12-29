//! What was used today, and how fast each model answers: from the records the AIs keep. Of what was said nothing is kept.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use crate::bases::{Agy, OpenCode, Said};
use crate::follow::{Follow, has};
use crate::homes::{Homes, one};
use crate::top::{By, Counted, Speed, Used};

pub const EVERY: Duration = Duration::from_secs(5);
/// How often it is looked for new files.
const WALK: Duration = Duration::from_secs(30);
/// So many models are shown.
pub const MODELS: usize = 4;
/// So many of a model's answers are drawn, and the middle one of so many is how fast it is now.
pub const DRAWN: usize = 30;
const NOW: usize = 5;
/// Shorter ones say little of how fast they came.
const LEAST: u64 = 50;
const LEAST_TIME: u64 = 500;
/// A model that has not answered for so long is not in use now.
const OLD: u64 = 30 * 60_000;
/// Codex goes on writing in the file of the day a conversation began: the last so many days' are looked at each time,
/// all others seldom.
const DAYS: usize = 7;
const ALL_DAYS: Duration = Duration::from_secs(600);
/// The longest day there is: the clocks are put back in it. What is later than that is of a clock that was wrong.
const DAY: u64 = 25 * 3_600_000;

/// Whose answers there are, by which model and how deep it thought: each a number.
#[derive(Default)]
pub struct Names(Vec<(By, String, String)>);

impl Names {
    pub fn of(&mut self, by: By, model: &str, deep: &str) -> u16 {
        let i = self.0.iter().position(|(b, m, d)| (*b, m.as_str(), d.as_str()) == (by, model, deep)).unwrap_or_else(|| {
            self.0.push((by, model.to_owned(), deep.to_owned()));
            self.0.len() - 1
        });
        i as u16
    }
}

/// One answer of Claude's: it is written in several lines, each with all of its tokens.
struct Answer {
    name: u16,
    used: Used,
    /// When it was asked for and when it ended (ms).
    from: Option<u64>,
    to: u64,
}

/// What Codex does from being asked until it has answered, with all it looks up in between.
#[derive(Default)]
struct Turn {
    out: u64,
    /// Its tools that run now, since when, and how long they ran together (ms): that is not its own time.
    run: usize,
    since: u64,
    ran: u64,
}

enum Kind {
    /// When something was said to it last; and the same of a helper's.
    Claude { asked: [Option<u64>; 2] },
    /// The conversation's whole count so far, and what of it is today's; its model, and what it answered today.
    Codex { so_far: Used, today: Used, name: Option<u16>, turn: Option<Turn>, said: Vec<Said> },
}

struct One {
    follow: Follow,
    kind: Kind,
}

pub struct Counts {
    claude: Vec<PathBuf>,
    codex: Vec<PathBuf>,
    /// The folders AGY keeps its conversations in.
    talks: [PathBuf; 2],
    agy: Agy,
    opencode: OpenCode,
    names: Names,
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
    #[serde(borrow)]
    effort: Option<Cow<'a, str>>,
    message: Option<Message>,
    #[serde(borrow)]
    payload: Option<Payload<'a>>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    model: Option<String>,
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
struct Payload<'a> {
    #[serde(rename = "type", borrow)]
    kind: Option<Cow<'a, str>>,
    info: Option<Info>,
    #[serde(borrow)]
    model: Option<Cow<'a, str>>,
    #[serde(borrow)]
    effort: Option<Cow<'a, str>>,
    duration_ms: Option<u64>,
}

#[derive(Deserialize)]
struct Info {
    total_token_usage: Option<Total>,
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
        let kind = if codex { Kind::Codex { so_far: Used::default(), today: Used::default(), name: None, turn: None, said: Vec::new() } } else { Kind::Claude { asked: [None; 2] } };
        One { follow: Follow::whole(path), kind }
    }

    fn more(&mut self, midnight: u64, answers: &mut HashMap<u64, Answer>, names: &mut Names) -> std::io::Result<bool> {
        let kind = &mut self.kind;
        self.follow.more(|l| match kind {
            Kind::Claude { asked } => claude(l, asked, midnight, answers, names),
            Kind::Codex { .. } => codex(l, kind, midnight, names),
        })
    }
}

fn claude(l: &[u8], asked: &mut [Option<u64>; 2], midnight: u64, answers: &mut HashMap<u64, Answer>, names: &mut Names) {
    let says = has(l, "\"usage\"");
    if !says && !has(l, "\"type\":\"user\"") {
        return;
    }
    let Ok(l) = serde_json::from_slice::<Line>(l) else { return };
    let Some(at) = l.timestamp.and_then(ms) else { return };
    let asked = &mut asked[l.side as usize];
    match l.kind {
        Some("user") => *asked = Some(at),
        Some("assistant") if (midnight..midnight + DAY).contains(&at) => {
            let Some(Message { id: Some(id), model, usage: Some(u) }) = l.message else { return };
            let out = u.output_tokens.unwrap_or(0);
            let all = [u.input_tokens, u.cache_read_input_tokens, u.cache_creation_input_tokens].into_iter().flatten().fold(out, u64::saturating_add);
            // Claude Code's own words.
            if all == 0 {
                return;
            }
            // A conversation that was branched off has the answers before that, too: each counts once.
            let a = answers.entry(key(&id)).or_insert_with(|| Answer { name: names.of(By::Claude, model.as_deref().unwrap_or(""), l.effort.as_deref().unwrap_or("")), used: Used::default(), from: *asked, to: at });
            a.used = Used { all: a.used.all.max(all), out: a.used.out.max(out) };
            a.to = a.to.max(at);
            // If another follows at once, it is asked for now.
            *asked = Some(at);
        }
        _ => {}
    }
}

fn codex(l: &[u8], kind: &mut Kind, midnight: u64, names: &mut Names) {
    let Kind::Codex { so_far, today, name, turn, said } = kind else { return };
    if !["\"token_count\"", "\"turn_context\"", "\"task_started\"", "\"task_complete\"", "\"turn_aborted\"", "_call\"", "_call_output\""].iter().any(|w| has(l, w)) {
        return;
    }
    let Ok(Line { kind: Some(line), timestamp: Some(at), payload: Some(p), .. }) = serde_json::from_slice::<Line>(l) else { return };
    let Some(at) = ms(at) else { return };
    let is_today = (midnight..midnight + DAY).contains(&at);
    match (line, p.kind.as_deref().unwrap_or("")) {
        ("turn_context", _) => *name = p.model.map(|m| names.of(By::Codex, &m, p.effort.as_deref().unwrap_or(""))).or(*name),
        (_, "task_started") => *turn = Some(Turn::default()),
        (_, "turn_aborted") => *turn = None,
        (_, "task_complete") => {
            // It says itself how long it took: when its lines were written does not tell.
            if let (Some(t), Some(name), Some(took), true) = (turn.take(), *name, p.duration_ms, is_today) {
                said.push(Said { name, used: Used { all: t.out, out: t.out }, at, took: took.saturating_sub(t.ran) });
            }
        }
        (_, "token_count") => {
            let Some(Info { total_token_usage: Some(total), last_token_usage: last }) = p.info else { return };
            let now = Used { all: total.total_tokens, out: total.output_tokens };
            // Less than before: it counts anew.
            let more = if now.all >= so_far.all {
                Used { all: now.all - so_far.all, out: now.out.saturating_sub(so_far.out) }
            } else {
                last.map_or(now, |u| Used { all: u.total_tokens, out: u.output_tokens })
            };
            *so_far = now;
            if is_today {
                *today = sum(*today, more);
            }
            if let Some(t) = turn {
                t.out = t.out.saturating_add(more.out);
            }
        }
        ("response_item", k) => {
            let Some(t) = turn else { return };
            match k {
                "function_call" | "custom_tool_call" => {
                    if t.run == 0 {
                        t.since = at;
                    }
                    t.run += 1;
                }
                "function_call_output" | "custom_tool_call_output" if t.run > 0 => {
                    t.run -= 1;
                    if t.run == 0 {
                        t.ran = t.ran.saturating_add(at.saturating_sub(t.since));
                    }
                }
                // Others have no end of their own.
                _ => {}
            }
        }
        _ => {}
    }
}

fn sum(a: Used, b: Used) -> Used {
    Used { all: a.all.saturating_add(b.all), out: a.out.saturating_add(b.out) }
}

/// The middle one of the last few.
fn middle(each: &[f32]) -> u64 {
    let mut last = each[each.len().saturating_sub(NOW)..].to_vec();
    last.sort_by(f32::total_cmp);
    last.get(last.len() / 2).map_or(0, |v| v.round().max(1.) as u64)
}

/// `gpt-6.3-astra` as "Astra 6.3", `gemini-4-neon` as "Neon 4", `deepseek-v4.1-flash` as "DeepSeek 4.1 Flash" and shorter
/// "DeepSeek Flash".
fn called(by: By, model: &str) -> [String; 2] {
    if by == By::Claude {
        let n = crate::claude::model_name(model);
        return [n.clone(), n];
    }
    let plain = model.rsplit('/').next().unwrap_or(model);
    let is_version = |w: &str| w.trim_start_matches(['v', 'V']).starts_with(|c: char| c.is_ascii_digit());
    let word = |w: &str| match w.to_lowercase().as_str() {
        "deepseek" => "DeepSeek".into(),
        "gpt" | "glm" => w.to_uppercase(),
        _ if is_version(w) => w.trim_start_matches(['v', 'V']).to_owned(),
        _ => w.chars().next().map_or(String::new(), |c| c.to_uppercase().chain(w.chars().skip(1)).collect()),
    };
    let all: Vec<&str> = plain.split(['-', ' ']).filter(|w| !w.is_empty()).collect();
    let (versions, words): (Vec<&str>, Vec<&str>) = all.iter().copied().partition(|w| is_version(w));
    let join = |w: &[&str]| w.iter().map(|w| word(w)).collect::<Vec<_>>().join(" ");
    // One of a family with names of their own goes by that.
    if words.len() > 1 && matches!(words[0].to_lowercase().as_str(), "gpt" | "gemini") {
        let own = join(&words[1..]);
        return [format!("{own} {}", join(&versions)).trim_end().to_owned(), own];
    }
    [join(&all), if words.is_empty() { join(&all) } else { join(&words) }]
}

/// "xhigh" as "XHigh".
fn depth(d: &str) -> String {
    match d.to_lowercase().as_str() {
        "xhigh" => "XHigh".into(),
        _ => d.chars().next().map_or(String::new(), |c| c.to_uppercase().chain(d.chars().skip(1)).collect()),
    }
}

impl Counts {
    pub fn new(h: &Homes) -> Counts {
        Counts {
            claude: h.claude.iter().map(|c| c.dir.join("projects")).collect(),
            codex: h.codex.iter().map(|c| c.join("sessions")).collect(),
            talks: ["antigravity-cli", "antigravity"].map(|d| h.gemini.join(d).join("conversations")),
            agy: Agy::default(),
            opencode: OpenCode::new(h.opencode.clone()),
            names: Names::default(),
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
        let any = [&self.claude[..], &self.codex, &self.talks].iter().any(|d| !Self::there(d).is_empty()) || self.opencode.is_there();
        any.then(|| Counted { reading: true, ..Default::default() })
    }

    /// `now`: in ms, as `midnight`.
    pub fn read(&mut self, midnight: u64, now: u64) -> Option<Counted> {
        self.first()?;
        if midnight != self.midnight {
            // Another day: begun anew, with the logs that are written to in it. (What was read may be past its beginning.)
            self.midnight = midnight;
            // Codex may still hold on to those of the last day, and then they do not tell that they are written to.
            self.files.retain(|_, f| matches!(&f.kind, Kind::Codex { today, turn, .. } if today.all > 0 || turn.is_some()));
            for (path, f) in &mut self.files {
                *f = One::open(path, true);
            }
            self.answers.clear();
            self.agy.clear();
            self.opencode.clear();
            (self.walk, self.all_days) = (None, None);
        }
        let at = Instant::now();
        if self.walk.is_none_or(|w| at >= w) {
            self.walk = Some(at + WALK);
            let since = UNIX_EPOCH + Duration::from_millis(midnight);
            let mut found = Vec::new();
            Self::there(&self.claude).into_iter().for_each(|d| logs(d, since, 5, &mut found));
            let claude = found.len();
            let all = self.all_days.is_none_or(|a| at >= a);
            if all {
                self.all_days = Some(at + ALL_DAYS);
            }
            Self::there(&self.codex).into_iter().for_each(|d| days(d, since, if all { usize::MAX } else { DAYS }, &mut found));
            for (i, p) in found.into_iter().enumerate() {
                self.files.entry(p).or_insert_with_key(|p| One::open(p, i >= claude));
            }
            Self::there(&self.talks).into_iter().for_each(|d| self.agy.find(d, since));
        }
        for (path, f) in &mut self.files {
            if let Ok(false) = f.more(midnight, &mut self.answers, &mut self.names) {
                // Another file by the same name.
                *f = One::open(path, matches!(f.kind, Kind::Codex { .. }));
                let _ = f.more(midnight, &mut self.answers, &mut self.names);
            }
        }
        self.agy.read(&mut self.names);
        self.opencode.read(midnight, &mut self.names);
        let codex = self.files.values().filter_map(|f| if let Kind::Codex { today, .. } = f.kind { Some(today) } else { None }).fold(Used::default(), sum);
        let of = |by: By| self.bases().filter(|s| self.names.0[s.name as usize].0 == by).map(|s| s.used).fold(Used::default(), sum);
        let mut today = vec![(By::Claude, self.answers.values().map(|a| a.used).fold(Used::default(), sum)), (By::Codex, codex), (By::Agy, of(By::Agy)), (By::OpenCode, of(By::OpenCode))];
        today.retain(|(_, u)| u.all > 0);
        today.sort_by(|a, b| b.1.all.cmp(&a.1.all));
        let (speeds, others) = self.speeds(now);
        Some(Counted { reading: false, speeds, others, today })
    }

    /// What was answered today by those that keep a database.
    fn bases(&self) -> impl Iterator<Item = &Said> {
        self.agy.said().chain(&self.opencode.said).filter(|s| (self.midnight..self.midnight + DAY).contains(&s.at))
    }

    fn speeds(&self, now: u64) -> (Vec<Speed>, Vec<(String, u64)>) {
        // In the order they are shown: a model stays where it is, whichever answered last.
        let mut by: BTreeMap<(By, &str), Vec<(u64, f32, &str)>> = BTreeMap::new();
        let mut wrote: HashMap<(By, &str), u64> = HashMap::new();
        let mut add = |name: u16, at: u64, out: u64, took: u64| {
            let (b, m, d) = &self.names.0[name as usize];
            if out >= LEAST && took >= LEAST_TIME && !m.is_empty() {
                by.entry((*b, m)).or_default().push((at, out as f32 * 1000. / took as f32, d));
                *wrote.entry((*b, m)).or_default() += out;
            }
        };
        self.answers.values().for_each(|a| add(a.name, a.to, a.used.out, a.from.map_or(0, |f| a.to.saturating_sub(f))));
        for f in self.files.values() {
            if let Kind::Codex { said, .. } = &f.kind {
                said.iter().for_each(|s| add(s.name, s.at, s.used.out, s.took));
            }
        }
        self.bases().for_each(|s| add(s.name, s.at, s.used.out, s.took));
        // Those that wrote most today are shown: they are not others every few minutes.
        let mut most: Vec<(By, &str)> = by.keys().copied().collect();
        most.sort_by_key(|k| std::cmp::Reverse(wrote[k]));
        most.truncate(MODELS);
        let (mut all, mut others) = (Vec::new(), Vec::new());
        for ((by, model), mut v) in by {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let each: Vec<f32> = v.iter().map(|a| a.1).collect();
            let (name, fast) = (called(by, model), middle(&each));
            if !most.contains(&(by, model)) {
                others.push((name[0].clone(), fast));
                continue;
            }
            let last = v.last().map_or(0, |a| a.0);
            let mut deep: Vec<&str> = v.iter().map(|a| a.2).filter(|d| !d.is_empty()).collect();
            deep.sort();
            deep.dedup();
            let deep = deep.into_iter().map(|d| (depth(d), middle(&v.iter().filter(|a| a.2 == d).map(|a| a.1).collect::<Vec<_>>()))).collect();
            let best = each.iter().copied().fold(0., f32::max).round().max(1.) as u64;
            all.push(Speed { name, now: fast, best, each: each[each.len().saturating_sub(DRAWN)..].to_vec(), last, old: now.saturating_sub(last) > OLD, deep });
        }
        (all, others)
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
    use std::io::Write;

    const TODAY: &str = "2026-12-29T";

    fn asked(at: &str) -> String {
        format!("{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"\\\"usage\\\"\"}},\"timestamp\":\"{at}\"}}\n")
    }
    fn answer(id: &str, at: &str, read: u64, out: u64) -> String {
        format!("{{\"type\":\"assistant\",\"timestamp\":\"{at}\",\"message\":{{\"id\":\"{id}\",\"model\":\"claude-opus-5-6\",\"usage\":{{\"input_tokens\":2,\"cache_read_input_tokens\":{read},\"cache_creation_input_tokens\":8,\"output_tokens\":{out}}}}}}}\n")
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

    fn used(c: &Counted, by: By) -> Used {
        c.today.iter().find(|t| t.0 == by).map_or(Used::default(), |t| t.1)
    }
    fn each(c: &Counted, name: &str) -> Vec<f32> {
        c.speeds.iter().find(|s| s.name[0] == name).map_or(vec![], |s| s.each.clone())
    }

    #[test]
    fn models_go_by_their_short_names() {
        let n = |by, m| called(by, m).join("|");
        assert_eq!(n(By::Claude, "claude-opus-5-6"), "Opus 5.6|Opus 5.6");
        assert_eq!(n(By::Codex, "gpt-6.3-astra"), "Astra 6.3|Astra");
        assert_eq!(n(By::Codex, "gpt-6.3"), "GPT 6.3|GPT");
        assert_eq!(n(By::Agy, "gemini-4-neon"), "Neon 4|Neon");
        assert_eq!(n(By::Agy, "Gemini Neon"), "Neon|Neon");
        assert_eq!(n(By::OpenCode, "deepseek-v4.1-flash"), "DeepSeek 4.1 Flash|DeepSeek Flash");
        assert_eq!(n(By::OpenCode, "a/kimi-k3.1-pro"), "Kimi K3.1 Pro|Kimi K3.1 Pro");
        assert_eq!((n(By::OpenCode, "7"), n(By::OpenCode, "-")), ("7|7".into(), "|".into()));
        assert_eq!((depth("xhigh"), depth("high"), depth("")), ("XHigh".into(), "High".into(), String::new()));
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
        // A helper's, with another model and a log of its own.
        let side = |s: String| s.replace("{\"type\"", "{\"isSidechain\":true,\"type\"").replace("opus-5-6", "sonnet-5-6");
        put(&u.join(".claude\\projects\\C--w\\a\\subagents\\h.jsonl"), &side(asked(&at("02:00:00.000")) + &answer("three", &at("02:00:02.000"), 0, 90)));
        let x = u.join(".codex\\sessions\\2026\\12\\28\\r.jsonl");
        put(&x, &(count("2026-12-28T10:00:00.000Z", 5000, 50, 5000) + &count(&at("03:00:00.000"), 7000, 80, 2000) + &count(&at("03:00:01.000"), 7000, 80, 2000)));
        let h = crate::homes::homes(&u, Default::default());
        let mut c = Counts::new(&h);
        assert!(c.first().unwrap().reading);
        let read = |c: &mut Counts| c.read(day, day + 10_800_000).unwrap();
        let r = read(&mut c);
        assert_eq!(r.today, [(By::Codex, Used { all: 2000, out: 30 }), (By::Claude, Used { all: 1100 + 310 + 100, out: 1390 })]);
        // 1000 in 10 seconds, 300 in one; the helper's 90 in two.
        assert_eq!((each(&r, "Opus 5.6"), each(&r, "Sonnet 5.6")), (vec![100., 300.], vec![45.]));
        assert_eq!((r.speeds[0].now, r.speeds[0].best, r.speeds[0].old), (300, 300, true));
        // Only what is added is read.
        put(&a, &(asked(&at("04:00:00.000")) + &answer("four", &at("04:00:02.000"), 0, 400)));
        put(&x, &(count(&at("05:00:00.000"), 100, 1, 100) + &count(&at("05:00:01.000"), 250, 2, 150)));
        let r = read(&mut c);
        assert_eq!((used(&r, By::Claude).out, used(&r, By::Codex)), (1790, Used { all: 2250, out: 32 }));
        assert_eq!((each(&r, "Opus 5.6"), r.speeds[0].old), (vec![100., 300., 200.], false));
        // The next day begins with nothing, but for what was read of it already.
        put(&x, &count("2026-12-30T02:00:01.000Z", 1250, 12, 1000));
        std::fs::File::options().write(true).open(&x).unwrap().set_modified(UNIX_EPOCH + Duration::from_millis(day + 86_401_000)).unwrap();
        read(&mut c);
        let r = c.read(day + 86_400_000, day + 86_400_000).unwrap();
        assert_eq!((r.today, r.speeds), (vec![(By::Codex, Used { all: 1000, out: 10 })], vec![]));
        // And the clock set back: all of it again, and nothing of the days after.
        let r = read(&mut c);
        assert_eq!((used(&r, By::Claude).out, used(&r, By::Codex)), (1790, Used { all: 2250, out: 32 }));
        // A conversation begun long ago that goes on today.
        (10..19).for_each(|d| put(&u.join(format!(".codex\\sessions\\2026\\12\\{d}\\r.jsonl")), &count(&at("06:00:00.000"), 10, 0, 10)));
        c.walk = None;
        let some = used(&read(&mut c), By::Codex).all;
        (c.walk, c.all_days) = (None, None);
        assert_eq!((some, used(&read(&mut c), By::Codex).all), (2250 + 60, 2250 + 90));
        std::fs::remove_dir_all(&u).unwrap();
        assert!(Counts::new(&h).first().is_none());
    }

    #[test]
    fn codex_says_how_long_it_took_and_its_tools_time_is_not_its_own() {
        let u = std::env::temp_dir().join(format!("mine-context-codex-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&u);
        let x = u.join(".codex\\sessions\\2026\\12\\29\\r.jsonl");
        let l = |at_: &str, kind: &str, payload: &str| format!("{{\"timestamp\":\"{}\",\"type\":\"{kind}\",\"payload\":{{{payload}}}}}\n", at(at_));
        let turn = |model: &str, effort: &str| l("01:00:00.000", "event_msg", "\"type\":\"task_started\"") + &l("01:00:00.000", "turn_context", &format!("\"model\":\"{model}\",\"effort\":\"{effort}\""));
        let done = |i: u32, ms: u64| l(&format!("01:0{i}:00.000"), "event_msg", &format!("\"type\":\"task_complete\",\"duration_ms\":{ms},\"last_agent_message\":\"\\\"token_count\\\"\""));
        // Two tools at once, two seconds and four: four together. 400 tokens in ten seconds less four.
        let tools = l("01:00:02.000", "response_item", "\"type\":\"custom_tool_call\"") + &l("01:00:02.000", "response_item", "\"type\":\"function_call\"") + &l("01:00:04.000", "response_item", "\"type\":\"custom_tool_call_output\"") + &l("01:00:06.000", "response_item", "\"type\":\"function_call_output\"");
        put(&x, &(turn("gpt-6.3-astra", "high") + &tools + &count(&at("01:00:06.100"), 1000, 200, 1000) + &count(&at("01:00:09.000"), 2000, 400, 1000) + &done(1, 10_000)));
        // One whose end is all there is of it takes nothing away.
        put(&x, &(turn("gpt-6.3-astra", "low") + &l("01:00:01.000", "response_item", "\"type\":\"function_call_output\"") + &l("01:00:02.000", "response_item", "\"type\":\"web_search_call\"") + &count(&at("01:00:09.000"), 2100, 500, 100) + &done(0, 10_000)));
        // Given up, and one that said next to nothing.
        put(&x, &(turn("gpt-6.3-astra", "xhigh") + &count(&at("01:00:09.000"), 3000, 900, 900) + &l("01:00:10.000", "event_msg", "\"type\":\"turn_aborted\"") + &done(2, 10_000)));
        put(&x, &(turn("gpt-6.3-astra", "xhigh") + &count(&at("01:00:09.000"), 3500, 930, 500) + &done(3, 10_000)));
        put(&x, &(turn("gpt-6.3-astra", "xhigh") + &count(&at("01:00:09.000"), 4500, 1330, 500) + &done(4, 10_000)));
        let mut c = Counts::new(&crate::homes::homes(&u, Default::default()));
        let day = ms(&at("00:00:00.000")).unwrap();
        let r = c.read(day, day).unwrap();
        assert_eq!(r.speeds.len(), 1);
        assert_eq!((each(&r, "Astra 6.3"), r.speeds[0].deep.clone()), (vec![10., 400. / 6., 40.], vec![("High".into(), 67), ("Low".into(), 10), ("XHigh".into(), 40)]));
        std::fs::remove_dir_all(&u).unwrap();
    }

    #[test]
    fn those_with_databases_count_too_and_four_models_are_shown() {
        use crate::bases::tests::{AGY, OPENCODE, agy, opencode};
        let u = std::env::temp_dir().join(format!("mine-context-bases-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&u);
        let day = ms(&at("00:00:00.000")).unwrap();
        let h = crate::homes::homes(&u, Default::default());
        let talks = h.gemini.join("antigravity-cli\\conversations");
        std::fs::create_dir_all(&talks).unwrap();
        std::fs::create_dir_all(h.opencode.parent().unwrap()).unwrap();
        // One of yesterday, one of today.
        crate::sql::make(&talks.join("a.db"), &(AGY.to_owned() + &agy(0, day - 1000, 300, 1, 2, "High") + &agy(1, day + 1000, 300, 1, 2, "High")));
        crate::sql::make(&h.opencode, &(OPENCODE.to_owned() + &opencode(1, day + 5000, 2000, 300)));
        for (i, m) in ["opus-5-6", "sonnet-5-6", "haiku-5-5"].iter().enumerate() {
            let t = format!("0{}:00:0", i + 1);
            put(&u.join(format!(".claude\\projects\\C--w\\{m}.jsonl")), &(asked(&at(&(t.clone() + "0.000"))) + &answer(m, &at(&(t + "2.000")), 0, 200 - 10 * i as u64)).replace("opus-5-6", m));
        }
        let mut c = Counts::new(&h);
        let r = c.read(day, day).unwrap();
        assert_eq!((used(&r, By::Agy), used(&r, By::OpenCode)), (Used { all: 1800, out: 300 }, Used { all: 415, out: 400 }));
        // The one that wrote least is not among them.
        let names: Vec<&str> = r.speeds.iter().map(|s| s.name[0].as_str()).collect();
        assert_eq!(names, ["Opus 5.6", "Sonnet 5.6", "Neon 4", "DeepSeek 4.1 Flash"]);
        assert_eq!(r.others, [("Haiku 5.5".into(), 90)]);
        std::fs::remove_dir_all(&u).unwrap();
    }

    /// `cargo test --release real_records -- --ignored --nocapture`: with this PC's own.
    #[test]
    #[ignore]
    fn real_records() {
        let user = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
        let mut c = Counts::new(&crate::homes::homes(&user, Default::default()));
        let t = Instant::now();
        let now = || SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
        let r = c.read(crate::sys::midnight(), now()).unwrap();
        println!("{:?}: {:?}", t.elapsed(), r.today);
        for s in &r.speeds {
            println!("{} {} best {} of {} {:?} old {}", s.name[0], s.now, s.best, s.each.len(), s.deep, s.old);
        }
        println!("others {:?}", r.others);
        for _ in 0..3 {
            let t = Instant::now();
            c.read(crate::sys::midnight(), now());
            println!("again {:?}, {} files", t.elapsed(), c.files.len());
        }
    }
}
