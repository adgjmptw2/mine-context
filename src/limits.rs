//! How much of each AI's limits is used, from what Headroom writes down (`latest.json`; `state.json`: which login is
//! used now). It measures; here it is only read. No name of an account is taken out of these files.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;
use serde_json::Value;

use crate::homes::{Homes, one};
use crate::look::{Tone, ago, until};
use crate::top::{Limit, Span};

/// Several kinds of models are measured at once: one measured this much earlier is not any more.
const AT_ONCE: u64 = 5 * MINUTE;
/// How often the file is looked at.
const EVERY: Duration = Duration::from_secs(10);
const MINUTE: u64 = 60_000;
const DAY: u64 = 24 * 60 * MINUTE;
/// Measured longer ago than this it is said so. (Headroom asks for some only while they are used.)
const OLD: u64 = 30 * MINUTE;
const HIGH: f64 = 75.;
const NEAR: f64 = 90.;

const VENDORS: [(&str, &str); 4] = [("claude", "Claude"), ("codex", "Codex"), ("agy", "AGY"), ("opencode", "OpenCode")];
const SPANS: [(&str, &str); 3] = [("five_hour", "5시간"), ("weekly", "주"), ("monthly", "월")];

#[derive(Clone, Debug, Deserialize)]
struct Sample {
    /// When it was measured (ms).
    #[serde(default)]
    t: u64,
    vendor: String,
    #[serde(default)]
    account: String,
    window: String,
    used_percent: f64,
    /// Seconds.
    resets_at: Option<f64>,
}

#[derive(Default)]
pub struct Limits {
    /// Codex's folders and Claude's, in Headroom's way of writing them, with the name the user gave the account.
    codex: Vec<(String, String)>,
    claude: Vec<(String, String)>,
    dirs: Vec<PathBuf>,
    samples: Vec<Sample>,
    /// "claude|<folder>" or "agy": the login it has now.
    logins: BTreeMap<String, String>,
    stamp: Option<(PathBuf, [Option<(SystemTime, u64)>; 2])>,
    next: Option<Instant>,
}

impl Limits {
    pub fn new(h: &Homes) -> Limits {
        let named = |dirs: Vec<PathBuf>, vendor: &str| {
            dirs.iter().map(|d| {
                let id = one(d);
                let name = h.accounts.iter().find(|a| a.vendor == vendor && one(&a.dir) == id).map(|a| a.name.clone()).unwrap_or_default();
                (id, name)
            }).collect()
        };
        Limits { codex: named(h.codex.clone(), "codex"), claude: named(h.claude.iter().map(|c| c.dir.clone()).collect(), "claude"), dirs: h.headroom.clone(), ..Default::default() }
    }

    /// `now`: ms since 1970.
    pub fn read(&mut self, now: u64) -> Vec<Limit> {
        let at = Instant::now();
        if self.next.is_none_or(|n| at >= n) {
            self.next = Some(at + EVERY);
            self.look();
        }
        self.shown(now)
    }

    fn look(&mut self) {
        let Some(dir) = self.dirs.iter().find(|d| d.join("latest.json").is_file()) else {
            (self.samples, self.logins, self.stamp) = (Vec::new(), BTreeMap::new(), None);
            return;
        };
        let files = [dir.join("latest.json"), dir.join("state.json")];
        let stamp = Some((dir.clone(), files.each_ref().map(|f| std::fs::metadata(f).and_then(|m| Ok((m.modified()?, m.len()))).ok())));
        if stamp == self.stamp {
            return;
        }
        // Caught while it was written: as it was, until the next look.
        let read = |f: &PathBuf| std::fs::read(f).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        let Some(latest) = read(&files[0]) else { return };
        let state = read(&files[1]);
        if state.is_none() && files[1].exists() {
            return;
        }
        self.samples = latest["samples"].as_object().into_iter().flat_map(|o| o.values()).filter_map(|v| Sample::deserialize(v).ok()).filter(|s| s.used_percent.is_finite()).collect();
        self.logins = state.and_then(|s| Some(s["active_login"].as_object()?.iter().filter_map(|(k, v)| Some((k.to_lowercase(), v.as_str()?.to_owned()))).collect())).unwrap_or_default();
        self.stamp = stamp;
    }

    /// The accounts of `vendor` that are used now, each with its name if there may be more than one.
    fn accounts(&self, vendor: &str) -> Vec<(String, String)> {
        let all: Vec<(String, String)> = match vendor {
            "claude" => self.claude.iter().filter_map(|(dir, name)| Some((self.logins.get(&format!("claude|{dir}"))?.clone(), name.clone()))).collect(),
            // Its accounts are its folders: of others nothing is said.
            "codex" => self.codex.iter().filter(|(id, _)| self.samples.iter().any(|s| s.vendor == vendor && s.account == *id)).cloned().collect(),
            _ => self.logins.get(vendor).map(|id| (id.clone(), String::new())).into_iter().collect(),
        };
        // Two folders may have the same login.
        let mut seen = Vec::new();
        let mut all: Vec<_> = all.into_iter().filter(|(id, _)| !seen.contains(id) && { seen.push(id.clone()); true }).collect();
        if all.is_empty() && vendor != "codex" {
            // Not known which: the one measured last.
            all.extend(self.samples.iter().filter(|s| s.vendor == vendor).max_by_key(|s| s.t).map(|s| (s.account.clone(), String::new())));
        }
        all
    }

    fn shown(&self, now: u64) -> Vec<Limit> {
        let mut all = Vec::new();
        for (vendor, title) in VENDORS {
            let accounts = self.accounts(vendor);
            let many = accounts.len() > 1;
            for (i, (id, name)) in accounts.into_iter().enumerate() {
                let own: Vec<&Sample> = self.samples.iter().filter(|s| s.vendor == vendor && s.account == id).collect();
                let title = match (many, name.trim()) {
                    (false, _) => title.to_owned(),
                    // A name that is somebody's address is not shown.
                    (true, n) if n.is_empty() || n.contains('@') => format!("{title} {}", i + 1),
                    (true, n) => format!("{title} {n}"),
                };
                let active = self.logins.values().any(|l| *l == id);
                all.extend(limit(title.clone(), &own, now).or_else(|| active.then(|| waits(title))));
            }
        }
        all
    }
}

/// A login that nothing was measured of yet: what another one has used is not its.
fn waits(name: String) -> Limit {
    let spans = SPANS[..2].iter().map(|(_, label)| Span { label, ..Default::default() }).collect();
    Limit { tip: format!("{name} 사용 한도\r\n이 계정으로는 아직 재지 않았어요 (Headroom)"), name, spans, old: Some("아직 재지 않음".into()) }
}

fn limit(name: String, own: &[&Sample], now: u64) -> Option<Limit> {
    let last = own.iter().map(|s| s.t).max()?;
    let over = |s: &Sample| s.resets_at.is_some_and(|r| r * 1000. <= now as f64);
    // An account not used any more.
    if own.iter().all(|s| over(s)) && now.saturating_sub(last) > DAY {
        return None;
    }
    let long_ago = |s: &Sample| now.saturating_sub(s.t) > OLD;
    let old = now.saturating_sub(last) > OLD;
    let mut tip = vec![format!("{name} 사용 한도 (쓴 만큼)")];
    let (mut spans, mut oldest) = (Vec::new(), last);
    for (key, label) in SPANS {
        // Of several kinds of models the one that is used most, of those measured last.
        let newest = own.iter().filter(|s| s.window == key).map(|s| s.t).max().unwrap_or(0);
        let Some(s) = own.iter().filter(|s| s.window == key && s.t + AT_ONCE >= newest).max_by(|a, b| (!over(a), a.used_percent).partial_cmp(&(!over(b), b.used_percent)).unwrap()) else { continue };
        if over(s) {
            spans.push(Span { label, percent: None, old: true, left: ["새로 시작".into(), String::new()], ..Default::default() });
            tip.push(format!("{label}: 새로 시작했고 아직 재지 않음"));
            continue;
        }
        let used = s.used_percent.clamp(0., 100.);
        let left = s.resets_at.map(|r| until((r * 1000.) as u64, now));
        // 99.8 is not all of it.
        let percent = if used < 100. { (used.round() as u64).min(99) } else { 100 };
        oldest = oldest.min(s.t);
        let when = if long_ago(s) { format!(" ({}에 잼)", ago(s.t, now)) } else { String::new() };
        tip.push(format!("{label}: {percent}%{}{when}", left.as_ref().map_or(String::new(), |l| format!(", {} 뒤 새로 시작", l[0]))));
        let tone = if long_ago(s) { Tone::Calm } else if used >= NEAR { Tone::Near } else if used >= HIGH { Tone::High } else { Tone::Calm };
        spans.push(Span { label, percent: Some(percent), tone, old: long_ago(s), left: left.unwrap_or_default() });
    }
    if spans.is_empty() {
        return None;
    }
    tip.push(format!("{} 잰 값 (Headroom)", ago(last, now)));
    Some(Limit { name, spans, old: old.then(|| format!("{} 값", ago(oldest, now))), tip: tip.join("\r\n") })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::homes::{Account, Home};

    const NOW: u64 = 1_798_520_700_000;

    fn sample(vendor: &str, account: &str, window: &str, used: f64, minutes_ago: u64, hours_left: f64) -> Value {
        serde_json::json!({"t": NOW - minutes_ago * MINUTE, "vendor": vendor, "account": account, "window": window, "used_percent": used, "resets_at": NOW as f64 / 1000. + hours_left * 3600., "source": "x"})
    }
    fn limits(name: &str, samples: Vec<Value>, state: Value, h: &Homes) -> Limits {
        let dir = std::env::temp_dir().join(format!("mine-context-limits-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let all: serde_json::Map<String, Value> = samples.into_iter().enumerate().map(|(i, s)| (i.to_string(), s)).collect();
        std::fs::write(dir.join("latest.json"), serde_json::json!({ "samples": all }).to_string()).unwrap();
        std::fs::write(dir.join("state.json"), state.to_string()).unwrap();
        Limits::new(&Homes { headroom: vec![dir], ..h.clone() })
    }
    fn home() -> Homes {
        Homes { claude: vec![Home { dir: "X:\\me\\.claude".into(), own: "X:\\me\\.claude.json".into() }], codex: vec!["X:\\me\\.codex".into()], ..Default::default() }
    }

    #[test]
    fn the_logins_used_now_and_no_other() {
        let s = vec![
            sample("claude", "id:a", "five_hour", 7., 1, 2.5),
            sample("claude", "id:a", "weekly", 22.4, 1, 74.),
            sample("claude", "id:b", "weekly", 99., 0, 90.),
            sample("agy", "id:c", "five_hour", 99.79, 2, 0.5),
            sample("codex", "x:\\me\\.codex", "weekly", 16., 1, 100.),
            sample("codex", "x:\\test", "weekly", 80., 0, 100.),
            sample("opencode", "opencode", "monthly", 6., 1, 200.),
        ];
        let mut l = limits("now", s, serde_json::json!({"active_login": {"agy": "id:c", "claude|x:\\me\\.claude": "id:a"}}), &home());
        let all = l.read(NOW);
        let said: Vec<(&str, String)> = all.iter().map(|l| (l.name.as_str(), l.numbers()[0].clone())).collect();
        assert_eq!(said, [("Claude", "7% · 주 22%".into()), ("Codex", "주 16%".into()), ("AGY", "99%".into()), ("OpenCode", "월 6%".into())]);
        assert_eq!(all[0].spans[0].left, ["2시간 30분", "2시간"]);
        assert_eq!((all[0].tone(), all[2].tone()), (Tone::Calm, Tone::Near));
        assert!(all[0].tip.contains("주: 22%, 3일 2시간 뒤 새로 시작"), "{}", all[0].tip);
        assert!(all.iter().all(|l| !l.tip.contains("id:")));
    }

    /// `cargo test --release real_limits -- --ignored --nocapture`: to be held next to `headroom status`.
    #[test]
    #[ignore]
    fn real_limits() {
        let user = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
        let now = SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        for l in Limits::new(&crate::homes::homes(&user, Default::default())).read(now) {
            println!("{} {} {:?}", l.name, l.numbers()[0], l.old);
        }
    }

    #[test]
    fn what_was_measured_long_ago_is_said_to_be_so() {
        let s = vec![sample("codex", "x:\\me\\.codex", "five_hour", 95., 200, -1.), sample("codex", "x:\\me\\.codex", "weekly", 95., 200, 20.), sample("agy", "id:gone", "weekly", 40., 3000, -5.)];
        let all = limits("old", s, serde_json::json!({}), &home()).read(NOW);
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].numbers()[0].as_str(), all[0].old.as_deref(), all[0].tone()), ("– · 주 95%", Some("3시간 전 값"), Tone::Calm));
    }

    #[test]
    fn another_logins_numbers_are_not_this_ones() {
        let s = vec![sample("claude", "id:before", "weekly", 88., 1, 20.), sample("codex", "x:\\test", "weekly", 80., 0, 100.)];
        let all = limits("other", s, serde_json::json!({"active_login": {"claude|x:\\me\\.claude": "id:new"}}), &home()).read(NOW);
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].numbers()[0].as_str(), all[0].old.as_deref()), ("– · 주 –", Some("아직 재지 않음")));
    }

    #[test]
    fn each_span_is_as_old_as_it_was_measured() {
        let s = vec![sample("opencode", "o", "five_hour", 10., 1, 3.), sample("opencode", "o", "weekly", 96., 120, 30.), sample("agy", "b", "weekly", 90., 200, 9.), sample("agy", "b", "weekly", 12., 1, 9.)];
        let all = limits("spans", s, serde_json::json!({}), &home()).read(NOW);
        assert_eq!((all[1].spans[1].old, all[1].tone(), all[1].old.as_deref()), (true, Tone::Calm, None));
        assert!(all[1].tip.contains("주: 96%, 1일 6시간 뒤 새로 시작 (2시간 전에 잼)"), "{}", all[1].tip);
        assert_eq!(all[0].spans[0].percent, Some(12));
    }

    #[test]
    fn two_accounts_of_one_are_told_apart() {
        let mut h = home();
        h.codex.push("X:\\work".into());
        h.accounts = vec![Account { vendor: "codex".into(), name: "work".into(), dir: "X:\\work".into() }];
        let s = vec![sample("codex", "x:\\me\\.codex", "weekly", 1., 1, 20.), sample("codex", "x:\\work", "weekly", 2., 1, 20.)];
        let all = limits("two", s, serde_json::json!({}), &h).read(NOW);
        assert_eq!(all.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Codex 1", "Codex work"]);
    }

    #[test]
    fn without_headroom_there_is_nothing_and_half_a_file_changes_nothing() {
        assert!(Limits::new(&home()).read(NOW).is_empty());
        let mut l = limits("half", vec![sample("opencode", "o", "weekly", 5., 1, 20.)], serde_json::json!({}), &home());
        assert_eq!(l.read(NOW).len(), 1);
        std::fs::write(l.dirs[0].join("latest.json"), "{\"samples\":{").unwrap();
        l.next = None;
        assert_eq!(l.read(NOW).len(), 1);
        std::fs::remove_dir_all(&l.dirs[0]).unwrap();
        l.next = None;
        assert!(l.read(NOW).is_empty());
    }
}
