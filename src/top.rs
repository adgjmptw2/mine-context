//! What is over the conversations: how fast answers come, how this PC does, what is left of each AI's limits, what was
//! used today. Words, numbers and places only: how they are drawn is win's.

use crate::look::Tone;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Speed,
    System,
    Limits,
    Today,
}

/// From the top down.
pub const PARTS: [Part; 4] = [Part::Speed, Part::System, Part::Limits, Part::Today];
/// In a window too low for all of them, the first of these goes first.
const LEAST_FIRST: [Part; 4] = [Part::Speed, Part::Today, Part::System, Part::Limits];
/// From this width on there are four in a line, not two.
const FOUR: f32 = 520.;

impl Part {
    /// How high one of its lines is.
    pub fn high(self) -> f32 {
        match self {
            Part::Speed => 56.,
            Part::System => 44.,
            Part::Limits => 50.,
            Part::Today => 28.,
        }
    }

    fn in_a_line(self, w: f32) -> usize {
        match self {
            Part::Speed | Part::Today => 1,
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
/// what does not fit is left out, a part at a time. With them how high they are together.
pub fn lay(w: f32, room: f32, mut cells: [usize; 4]) -> (Vec<Place>, f32) {
    let high = |cells: &[usize; 4]| PARTS.iter().zip(cells).map(|(p, n)| p.whole(w, *n)).sum::<f32>();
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

/// One account's limits.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Limit {
    pub name: String,
    pub spans: Vec<Span>,
    /// It was measured long ago: when.
    pub old: Option<String>,
    pub tip: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    /// "5시간", "주", "월".
    pub label: &'static str,
    /// None: it began anew and was not measured since.
    pub percent: Option<u64>,
    pub tone: Tone,
    /// Measured long ago, or not since it began anew.
    pub old: bool,
    /// Until it begins anew, and the same shorter.
    pub left: [String; 2],
}

impl Limit {
    /// "7% · 주 22%", and shorter "7·22%".
    pub fn numbers(&self) -> [String; 2] {
        let n = |s: &Span| s.percent.map_or("–".into(), |p| p.to_string());
        let long = self.spans.iter().map(|s| format!("{}{}{}", if s.label == "5시간" { String::new() } else { format!("{} ", s.label) }, n(s), if s.percent.is_some() { "%" } else { "" }));
        let short = self.spans.iter().map(n).collect::<Vec<_>>().join("·");
        [long.collect::<Vec<_>>().join(" · "), if short.ends_with('–') { short } else { short + "%" }]
    }

    pub fn tone(&self) -> Tone {
        let worst = |t: Tone| self.spans.iter().any(|s| s.tone == t);
        if self.old.is_some() {
            Tone::Calm
        } else if worst(Tone::Near) {
            Tone::Near
        } else if worst(Tone::High) {
            Tone::High
        } else {
            Tone::Calm
        }
    }
}

/// Of the records Claude Code and Codex keep.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counted {
    /// Not all of today was read yet.
    pub reading: bool,
    pub speed: Option<Speed>,
    pub claude: Used,
    /// None: there is no Codex here.
    pub codex: Option<Used>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Used {
    pub all: u64,
    /// Of these, written by the AI.
    pub out: u64,
}

/// Tokens a second, of Claude's answers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Speed {
    pub now: u64,
    pub best: u64,
    /// The latest answers, one each, the last one last.
    pub each: Vec<f32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [usize; 4] = [1, 4, 4, 1];

    #[test]
    fn two_in_a_line_and_four_where_it_is_wide() {
        let (p, h) = lay(340., 1000., ALL);
        assert_eq!((p.len(), h), (10, 56. + 2. * 44. + 2. * 50. + 28.));
        assert_eq!(p[2], Place { part: Part::System, cell: 1, l: 170., t: 56., r: 340., b: 100. });
        let (p, h) = lay(600., 1000., ALL);
        assert_eq!(h, 56. + 44. + 50. + 28.);
        assert_eq!((p[4].l, p[4].r), (450., 600.));
    }

    #[test]
    fn the_last_line_has_no_hole() {
        let (p, h) = lay(340., 1000., [0, 3, 1, 0]);
        assert_eq!(h, 2. * 44. + 50.);
        assert_eq!((p[2].l, p[2].r, p[3].l, p[3].r), (0., 340., 0., 340.));
        assert_eq!(lay(340., 1000., [0; 4]), (vec![], 0.));
    }

    #[test]
    fn what_does_not_fit_goes_the_least_needed_first() {
        let parts = |room: f32| {
            let (p, h) = lay(340., room, ALL);
            assert!(h <= room.max(0.));
            let mut v: Vec<Part> = p.iter().map(|p| p.part).collect();
            v.dedup();
            v
        };
        assert_eq!(parts(272.), [Part::Speed, Part::System, Part::Limits, Part::Today]);
        assert_eq!(parts(271.), [Part::System, Part::Limits, Part::Today]);
        assert_eq!(parts(200.), [Part::System, Part::Limits]);
        assert_eq!(parts(100.), [Part::Limits]);
        assert_eq!(parts(99.), []);
        assert_eq!(parts(-20.), []);
    }

    #[test]
    fn a_limits_numbers_say_whose_they_are() {
        let s = |label, percent| Span { label, percent, ..Default::default() };
        let l = Limit { spans: vec![s("5시간", Some(7)), s("주", Some(22))], ..Default::default() };
        assert_eq!(l.numbers(), ["7% · 주 22%", "7·22%"]);
        let l = Limit { spans: vec![s("5시간", None), s("주", Some(2)), s("월", None)], ..Default::default() };
        assert_eq!(l.numbers(), ["– · 주 2% · 월 –", "–·2·–"]);
    }
}
