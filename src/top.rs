//! What is over the conversations: how fast each model answers, how this PC does, what was used today, how full the
//! rules are. Words, numbers and places only: how they are drawn is win's.

use crate::look::{Tone, ago, many};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Speed,
    System,
    Today,
    Rules,
    /// The notes under the rules: one line, or each of them under it.
    Notes,
}

/// From the top down.
pub const PARTS: [Part; 5] = [Part::Speed, Part::System, Part::Today, Part::Rules, Part::Notes];
/// Those that are wanted or not; the notes go with the rules.
pub const CHOICES: [Part; 4] = [Part::Speed, Part::System, Part::Today, Part::Rules];
/// In a window too low for all of them, the first of these goes first.
const LEAST_FIRST: [Part; 5] = [Part::Notes, Part::Rules, Part::Today, Part::System, Part::Speed];
/// From this width on there are four in a line, not two.
const FOUR: f32 = 520.;

impl Part {
    /// How high one of its lines is.
    pub fn high(self) -> f32 {
        match self {
            Part::Speed => 48.,
            Part::System => 44.,
            Part::Today => 28.,
            Part::Rules => 36.,
            Part::Notes => 24.,
        }
    }

    fn in_a_line(self, w: f32) -> usize {
        match self {
            Part::Today | Part::Rules | Part::Notes => 1,
            _ if w >= FOUR => 4,
            _ => 2,
        }
    }

    fn whole(self, w: f32, cells: usize) -> f32 {
        cells.div_ceil(self.in_a_line(w)) as f32 * self.high()
    }
}

/// Where one cell is; its top counted from the top of all of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub part: Part,
    pub cell: usize,
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
}

/// The cells there are (`cells`: how many each of `PARTS` has) in a window `w` wide, with no more than `room` for them:
/// what does not fit is left out, a part at a time, but the notes one by one. With them how high they are together.
pub fn lay(w: f32, room: f32, mut cells: [usize; 5]) -> (Vec<Place>, f32) {
    let high = |cells: &[usize; 5]| PARTS.iter().zip(cells).map(|(p, n)| p.whole(w, *n)).sum::<f32>();
    let notes = Part::Notes as usize;
    while cells[notes] > 1 && high(&cells) > room {
        // One line under their own would only say again how many there are.
        cells[notes] -= if cells[notes] == 3 { 2 } else { 1 };
    }
    for p in LEAST_FIRST {
        if high(&cells) <= room {
            break;
        }
        cells[p as usize] = 0;
    }
    let (mut all, mut t) = (Vec::new(), 0.);
    for (part, n) in PARTS.into_iter().zip(cells) {
        let most = part.in_a_line(w);
        for first in (0..n).step_by(most) {
            // The last line's share all of it.
            let here = (n - first).min(most);
            let wide = w / here as f32;
            all.extend((0..here).map(|i| Place { part, cell: first + i, l: wide * i as f32, t, r: wide * (i + 1) as f32, b: t + part.high() }));
            t += part.high();
        }
    }
    (all, t)
}

/// One thing measured of this PC.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub name: String,
    pub value: String,
    pub sub: String,
    pub tone: Tone,
    pub graph: Graph,
    pub tip: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Graph {
    /// 0 to 1, the latest last; `most` of them fill it.
    Line { points: Vec<f32>, most: usize },
    Bar(f32),
}

impl Default for Graph {
    fn default() -> Graph {
        Graph::Bar(0.)
    }
}

/// Whose an answer is; in this order they are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum By {
    Claude,
    Codex,
    Agy,
    OpenCode,
}

impl By {
    pub fn name(self) -> &'static str {
        match self {
            By::Claude => "Claude",
            By::Codex => "Codex",
            By::Agy => "AGY",
            By::OpenCode => "OpenCode",
        }
    }
}

/// Of the records the AIs keep.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counted {
    /// Not all of today was read yet.
    pub reading: bool,
    /// The models that wrote most today, each where it was before.
    pub speeds: Vec<Speed>,
    /// The others of today: their names, and how fast they were.
    pub others: Vec<(String, u64)>,
    /// What each used, the one that used most first.
    pub today: Vec<(By, Used)>,
}

impl Counted {
    /// What there is to say of model `i`.
    pub fn speed_tip(&self, i: usize, now: u64) -> String {
        let Some(s) = self.speeds.get(i) else { return "오늘 답이 얼마나 빨랐는지 기록에서 읽는 중이에요".into() };
        let list = |all: &[(String, u64)]| all.iter().map(|(n, s)| format!("{n} {s}")).collect::<Vec<_>>().join(", ");
        let mut all = vec![format!("{}: 1초에 {}토큰 (마지막 답 5개의 가운데 값)", s.name[0], s.now)];
        all.push(format!("오늘 최고 {}, 마지막 답 {}", s.best, ago(s.last, now)));
        if !s.deep.is_empty() {
            all.push(format!("생각 깊이별: {}", list(&s.deep)));
        }
        all.push("물은 때부터 답이 끝날 때까지로 재요. 생각하는 시간도 들어 있고, 아주 짧은 답은 빼요".into());
        if !self.others.is_empty() {
            all.push(format!("그 밖에 오늘 쓴 모델: {}", list(&self.others)));
        }
        all.join("\r\n")
    }

    pub fn today_tip(&self) -> String {
        if self.reading {
            return "오늘 0시부터 쓴 토큰을 기록에서 세는 중이에요".into();
        }
        let mut all = vec!["오늘 0시부터 쓴 토큰. 캐시에서 다시 읽은 것도 들어 있어요".to_owned()];
        all.extend(self.today.iter().map(|(by, u)| format!("{} {} (출력 {})", by.name(), many(u.all), many(u.out))));
        all.join("\r\n")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Used {
    pub all: u64,
    /// Of these, written by the AI.
    pub out: u64,
}

/// Tokens a second, of one model's answers of today.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Speed {
    /// Its name, and a shorter one.
    pub name: [String; 2],
    pub now: u64,
    pub best: u64,
    /// The latest answers, one each, the last one last.
    pub each: Vec<f32>,
    /// When the last one ended (ms), and whether that is long ago.
    pub last: u64,
    pub old: bool,
    /// How fast it is for each depth it thought in.
    pub deep: Vec<(String, u64)>,
}

/// The files with rules, the fullest first, and the notes that are only read when they are needed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    pub files: Vec<Rule>,
    pub notes: Option<Notes>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rule {
    pub name: String,
    /// "5,778 / 25,000 B", and shorter.
    pub value: [String; 2],
    pub percent: u64,
    pub fill: f32,
    pub tone: Tone,
    pub tip: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notes {
    /// Their names and lengths, the longest first.
    pub each: Vec<(String, u64)>,
}

/// Lines under the notes' own when they are unfolded.
const NOTES: usize = 10;

impl Notes {
    pub fn size(&self) -> u64 {
        self.each.iter().map(|n| n.1).sum()
    }

    /// How many lines it has with its own.
    pub fn lines(&self, unfolded: bool) -> usize {
        1 + if unfolded { self.each.len().min(NOTES) } else { 0 }
    }

    /// What is said in its line `i` (from 1), if there are `lines` of them: the last one has all there was no room for.
    pub fn line(&self, i: usize, lines: usize) -> Option<(String, u64)> {
        let (shown, nth) = (lines.checked_sub(1)?, i.checked_sub(1)?);
        if i == shown && self.each.len() > shown {
            let rest = &self.each[shown - 1..];
            return Some((format!("그 밖에 {}개", rest.len()), rest.iter().map(|n| n.1).sum()));
        }
        self.each.get(nth).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [usize; 5] = [4, 4, 1, 1, 1];

    #[test]
    fn two_in_a_line_and_four_where_it_is_wide() {
        let (p, h) = lay(340., 1000., ALL);
        assert_eq!((p.len(), h), (11, 2. * 48. + 2. * 44. + 28. + 36. + 24.));
        assert_eq!(p[5], Place { part: Part::System, cell: 1, l: 170., t: 96., r: 340., b: 140. });
        let (p, h) = lay(600., 1000., ALL);
        assert_eq!(h, 48. + 44. + 28. + 36. + 24.);
        assert_eq!((p[7].l, p[7].r), (450., 600.));
    }

    #[test]
    fn the_last_line_has_no_hole() {
        let (p, h) = lay(340., 1000., [3, 0, 1, 0, 0]);
        assert_eq!(h, 2. * 48. + 28.);
        assert_eq!((p[2].l, p[2].r, p[3].l, p[3].r), (0., 340., 0., 340.));
        assert_eq!(lay(340., 1000., [0; 5]), (vec![], 0.));
    }

    #[test]
    fn what_does_not_fit_goes_the_least_needed_first() {
        let parts = |room: f32, cells| {
            let (p, h) = lay(340., room, cells);
            assert!(h <= room.max(0.));
            p.iter().map(|p| p.part).collect::<Vec<_>>()
        };
        let each = |room: f32| {
            let mut v = parts(room, ALL);
            v.dedup();
            v
        };
        assert_eq!(each(272.), PARTS);
        assert_eq!(each(271.), [Part::Speed, Part::System, Part::Today, Part::Rules]);
        assert_eq!(each(230.), [Part::Speed, Part::System, Part::Today]);
        assert_eq!(each(200.), [Part::Speed, Part::System]);
        assert_eq!(each(100.), [Part::Speed]);
        assert_eq!(each(95.), []);
        assert_eq!(each(-20.), []);
        // Unfolded the notes give way one by one, and their own line stays.
        let notes = |room: f32| parts(room, [4, 4, 1, 1, 9]).iter().filter(|p| **p == Part::Notes).count();
        assert_eq!((notes(1000.), notes(272. + 3. * 24.), notes(272. + 2. * 24.), notes(272. + 24.), notes(272.), notes(271.)), (9, 4, 3, 1, 1, 0));
    }

    #[test]
    fn the_hints_say_all_there_is() {
        let mut c = Counted { reading: true, ..Default::default() };
        assert!(c.speed_tip(0, 0).contains("읽는 중") && c.today_tip().contains("세는 중"));
        c.speeds.push(Speed { name: ["Neon 4".into(), "Neon".into()], now: 53, best: 215, last: 1000, deep: vec![("High".into(), 119), ("XHigh".into(), 53)], ..Default::default() });
        assert_eq!(c.speed_tip(0, 121_000).lines().take(3).collect::<Vec<_>>(), ["Neon 4: 1초에 53토큰 (마지막 답 5개의 가운데 값)", "오늘 최고 215, 마지막 답 2분 전", "생각 깊이별: High 119, XHigh 53"]);
        assert!(!c.speed_tip(0, 0).contains("그 밖에"));
        c.others.push(("Helium 4".into(), 209));
        assert!(c.speed_tip(0, 0).ends_with("그 밖에 오늘 쓴 모델: Helium 4 209"));
        c.reading = false;
        c.today.push((By::Agy, Used { all: 6_000_000, out: 780_000 }));
        assert!(c.today_tip().ends_with("AGY 6M (출력 780K)"));
    }

    #[test]
    fn the_notes_there_is_no_room_for_are_counted() {
        let n = Notes { each: (0..14).map(|i| (format!("{i}.md"), 100 - i)).collect() };
        assert_eq!((n.lines(false), n.lines(true)), (1, 11));
        assert_eq!((n.line(1, 11), n.line(9, 11)), (Some(("0.md".into(), 100)), Some(("8.md".into(), 92))));
        assert_eq!(n.line(10, 11), Some(("그 밖에 5개".into(), 91 + 90 + 89 + 88 + 87)));
        // Its own line.
        assert_eq!((n.line(0, 1), n.line(0, 11), n.line(0, 0)), (None, None, None));
        assert_eq!(n.line(1, 2), Some(("그 밖에 14개".into(), n.size())));
        let few = Notes { each: vec![("a.md".into(), 1), ("b.md".into(), 1)] };
        assert_eq!((few.lines(true), few.line(2, 3)), (3, Some(("b.md".into(), 1))));
    }
}
