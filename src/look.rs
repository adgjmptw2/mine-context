//! What a conversation's row says. Only words and numbers: how they are drawn is win.rs's.

use crate::claude::{Doing, Note, Now, model_name};

/// From here on the bar is coloured, and from here on it is about to be compacted (percent).
const HIGH: u64 = 75;
const NEAR: u64 = 90;

/// An open conversation as it was last read.
#[derive(Clone, Debug, PartialEq)]
pub struct Talk {
    pub note: Note,
    pub log: Read,
    /// How much it holds, if known.
    pub full: Option<u64>,
    /// Whether it is compacted by itself when full.
    pub compacts: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Read {
    Said(Now),
    /// No log yet: nothing was asked.
    Nothing,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Calm,
    High,
    Near,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub pid: u32,
    /// When that program was started.
    pub started: u64,
    pub session: String,
    pub name: String,
    /// Model and effort.
    pub model: String,
    pub percent: String,
    /// The bar's filled part, 0 to 1.
    pub fill: f32,
    pub tone: Tone,
    pub left: String,
    pub right: String,
    pub tip: String,
}

/// The line over the rows: how many there are, and what is full if that is the same for all.
pub fn heading(talks: &[Talk]) -> String {
    let mut full: Vec<u64> = talks.iter().filter_map(|t| t.full).collect();
    full.dedup();
    match (talks.len(), full.as_slice()) {
        (0, _) => String::new(),
        (n, [f]) => format!("{n}개 · {} 기준", short(*f)),
        (n, _) => format!("{n}개"),
    }
}

/// 367000 as "367K", 1000000 as "1M", 1250000 as "1.25M".
pub fn short(n: u64) -> String {
    match n {
        0 => "0".into(),
        1..1000 => "1K 미만".into(),
        1000..1_000_000 => format!("{}K", n / 1000),
        _ => {
            let s = format!("{}.{:02}", n / 1_000_000, n % 1_000_000 / 10_000);
            format!("{}M", s.trim_end_matches('0').trim_end_matches('.'))
        }
    }
}

pub fn ago(since: u64, now: u64) -> String {
    let s = now.saturating_sub(since) / 1000;
    match s {
        // The clock was set, or it was never written down.
        _ if since == 0 => String::new(),
        0..60 => "방금".into(),
        60..3600 => format!("{}분 전", s / 60),
        3600..86400 => format!("{}시간 전", s / 3600),
        _ => format!("{}일 전", s / 86400),
    }
}

/// 5778 as "5,778".
pub fn commas(n: u64) -> String {
    let s = n.to_string();
    s.bytes().enumerate().flat_map(|(i, b)| [(i > 0 && (s.len() - i) % 3 == 0).then_some(','), Some(b as char)]).flatten().collect()
}

/// A file's length as Explorer has it: "46.9 KB".
pub fn size(n: u64) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{:.1} KB", n as f64 / 1024.),
        _ => format!("{:.1} MB", n as f64 / 1_048_576.),
    }
}

/// Tokens of a day: "153M", "2.3M", "246K", "1.2B".
pub fn many(n: u64) -> String {
    let tenths = |n: u64, of: u64, unit: &str| {
        let t = n * 10 / of;
        if t < 100 && t % 10 > 0 { format!("{}.{}{unit}", t / 10, t % 10) } else { format!("{}{unit}", t / 10) }
    };
    match n {
        0..1000 => n.to_string(),
        1000..1_000_000 => tenths(n, 1000, "K"),
        1_000_000..1_000_000_000 => tenths(n, 1_000_000, "M"),
        _ => tenths(n / 1000, 1_000_000, "B"),
    }
}

pub fn row(t: &Talk, now_ms: u64) -> Row {
    let n = &t.note;
    let mut r = Row {
        pid: n.pid,
        started: n.started,
        session: n.session.clone(),
        name: n.name.clone(),
        percent: "–".into(),
        right: match n.doing {
            Doing::Works => "작업 중".into(),
            Doing::Asks => "확인 대기".into(),
            Doing::Rests => ago(n.since, now_ms),
        },
        ..Default::default()
    };
    let mut tip = vec![n.name.clone()];
    match &t.log {
        Read::Failed => r.left = "기록을 읽지 못함".into(),
        Read::Said(s) if s.compacted => {
            r.left = "방금 압축됨 · 다음 답부터 표시".into();
            tip.push("압축 뒤의 크기는 다음 답이 와야 알 수 있어요".into());
        }
        Read::Said(Now { used: Some(used), model, effort, .. }) => {
            let who = [model_name(model), effort.clone()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" ");
            if let Some(full) = t.full.filter(|f| *f > 0) {
                let p = used * 100 / full;
                r.percent = format!("{p}%");
                r.fill = (*used as f32 / full as f32).clamp(0., 1.);
                r.tone = if p >= NEAR { Tone::Near } else if p >= HIGH { Tone::High } else { Tone::Calm };
                let last = if p < NEAR { "" } else if t.compacts { " · 곧 자동 압축" } else { " · 거의 가득" };
                r.left = format!("{} / {} 토큰{last}", short(*used), short(full));
                tip.push(match (t.compacts, full.saturating_sub(*used)) {
                    (true, 0) => format!("이번 답이 끝나면 자동 압축 (기준 {})", short(full)),
                    (true, left) => format!("자동 압축까지 {} 남음 (기준 {})", short(left), short(full)),
                    (false, left) => format!("{} 남음, 자동 압축은 꺼져 있어요", short(left)),
                });
            } else {
                r.percent = short(*used);
                r.left = "가득 차는 기준을 모름".into();
            }
            tip.push(who.clone());
            r.model = who;
        }
        Read::Said(_) | Read::Nothing => r.left = "아직 답 없음".into(),
    }
    if !n.cwd.is_empty() {
        tip.push(n.cwd.clone());
    }
    r.tip = tip.join("\r\n");
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_798_500_000_000;

    fn talk(used: Option<u64>) -> Talk {
        Talk {
            note: Note { pid: 7, started: 1, session: "a".into(), cwd: "C:\\일".into(), name: "마인챗".into(), doing: Doing::Rests, since: NOW - 180_000 },
            log: Read::Said(Now { used, model: "claude-opus-5-6".into(), effort: "xhigh".into(), compacted: false }),
            full: Some(367_000),
            compacts: true,
        }
    }

    #[test]
    fn a_row_says_how_full_it_is() {
        let r = row(&talk(Some(163_827)), NOW);
        assert_eq!((r.percent.as_str(), r.model.as_str(), r.left.as_str(), r.right.as_str(), r.tone), ("44%", "Opus 5.6 xhigh", "163K / 367K 토큰", "3분 전", Tone::Calm));
        assert!((r.fill - 0.4464).abs() < 0.001);
        assert_eq!(r.tip, "마인챗\r\n자동 압축까지 203K 남음 (기준 367K)\r\nOpus 5.6 xhigh\r\nC:\\일");
    }

    #[test]
    fn close_to_full_is_said_in_words_too() {
        assert_eq!(row(&talk(Some(280_000)), NOW).tone, Tone::High);
        let r = row(&talk(Some(341_000)), NOW);
        assert_eq!((r.tone, r.left.as_str()), (Tone::Near, "341K / 367K 토큰 · 곧 자동 압축"));
        let r = row(&talk(Some(408_000)), NOW);
        assert_eq!((r.percent.as_str(), r.fill), ("111%", 1.));
        assert!(r.tip.contains("이번 답이 끝나면"));
        let r = row(&Talk { compacts: false, full: Some(1_000_000), ..talk(Some(950_000)) }, NOW);
        assert_eq!(r.left, "950K / 1M 토큰 · 거의 가득");
    }

    #[test]
    fn what_is_not_known_is_not_made_up() {
        let r = row(&talk(None), NOW);
        assert_eq!((r.percent.as_str(), r.left.as_str(), r.fill), ("–", "아직 답 없음", 0.));
        let r = row(&Talk { log: Read::Said(Now { compacted: true, ..Default::default() }), ..talk(None) }, NOW);
        assert_eq!((r.percent.as_str(), r.left.as_str()), ("–", "방금 압축됨 · 다음 답부터 표시"));
        let r = row(&Talk { log: Read::Failed, ..talk(None) }, NOW);
        assert_eq!(r.left, "기록을 읽지 못함");
        let r = row(&Talk { full: None, ..talk(Some(214_000)) }, NOW);
        assert_eq!((r.percent.as_str(), r.fill), ("214K", 0.));
    }

    #[test]
    fn the_heading_says_what_is_full_if_it_is_one() {
        let (a, b) = (talk(Some(1000)), Talk { full: Some(167_000), ..talk(Some(1000)) });
        assert_eq!(heading(&[]), "");
        assert_eq!(heading(&[a.clone(), Talk { full: None, ..a.clone() }, a.clone()]), "3개 · 367K 기준");
        assert_eq!(heading(&[a, b]), "2개");
    }

    #[test]
    fn numbers_and_times_are_short() {
        for (n, s) in [(0, "0"), (999, "1K 미만"), (1000, "1K"), (367_999, "367K"), (1_000_000, "1M"), (1_250_000, "1.25M"), (1_500_000, "1.5M")] {
            assert_eq!(short(n), s);
        }
        for (s, t) in [(0, "방금"), (59, "방금"), (60, "1분 전"), (3599, "59분 전"), (3600, "1시간 전"), (86_400, "1일 전")] {
            assert_eq!(ago(NOW - s * 1000, NOW), t);
        }
        for (n, s) in [(0, "0"), (999, "999"), (5778, "5,778"), (25_000, "25,000"), (1_234_567, "1,234,567")] {
            assert_eq!(commas(n), s);
        }
        for (n, s) in [(0, "0 B"), (1023, "1023 B"), (47_999, "46.9 KB"), (3 << 20, "3.0 MB")] {
            assert_eq!(size(n), s);
        }
        for (n, s) in [(0, "0"), (999, "999"), (1000, "1K"), (9_950, "9.9K"), (246_953, "246K"), (1_532_808, "1.5M"), (153_166_761, "153M"), (1_250_000_000, "1.2B")] {
            assert_eq!(many(n), s);
        }
        assert_eq!((ago(0, NOW).as_str(), ago(NOW + 5000, NOW).as_str()), ("", "방금"));
    }
}
