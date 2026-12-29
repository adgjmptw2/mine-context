//! Where the window goes: where the user put it, or next to Mine Terminal's. Only sums, no windows.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl Rect {
    pub const fn new(l: i32, t: i32, r: i32, b: i32) -> Rect {
        Rect { l, t, r, b }
    }
    pub fn w(&self) -> i32 {
        self.r - self.l
    }
    pub fn h(&self) -> i32 {
        self.b - self.t
    }
    fn shared(&self, o: &Rect) -> i64 {
        let (w, h) = (self.r.min(o.r) - self.l.max(o.l), self.b.min(o.b) - self.t.max(o.t));
        if w > 0 && h > 0 { w as i64 * h as i64 } else { 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub all: Rect,
    /// Without the taskbar.
    pub work: Rect,
    /// 1.5 at 150 %.
    pub scale: f32,
}

impl Screen {
    pub fn px(&self, v: f32) -> i32 {
        (v * self.scale).round() as i32
    }
}

/// The screen most of `r` is on.
pub fn screen_of(r: &Rect, screens: &[Screen]) -> Option<Screen> {
    screens.iter().copied().max_by_key(|s| s.all.shared(r)).filter(|s| s.all.shared(r) > 0)
}

/// Lower than this nothing could be read.
const LOW: f32 = 120.;

/// Next to a terminal that is at `term`, on the same screen: at its right, or at its left. None: there is no room (it
/// is maximized, say), and it is not covered. `size` and `gap` as on an unscaled screen.
pub fn beside(term: Rect, screens: &[Screen], size: (f32, f32), gap: f32) -> Option<Rect> {
    let s = screen_of(&term, screens)?;
    let (k, w, gap) = (s.work, s.px(size.0), s.px(gap));
    let t = term.t.max(k.t);
    let b = (t + s.px(size.1)).min(term.b).min(k.b);
    [term.r + gap, term.l - gap - w].into_iter().map(|l| Rect::new(l, t, l + w, b)).find(|r| r.l >= k.l && r.r <= k.r && r.h() >= s.px(LOW))
}

/// All of it on the screen it is mostly on: where it is from now on.
pub fn whole(r: Rect, screens: &[Screen]) -> Rect {
    let Some(k) = screen_of(&r, screens).map(|s| s.work) else { return r };
    let (w, h) = (r.w().min(k.w()), r.h().min(k.h()));
    let (x, y) = (r.l.min(k.r - w).max(k.l), r.t.min(k.b - h).max(k.t));
    Rect::new(x, y, x + w, y + h)
}

/// Where it was put, all of it on that screen; if that screen is gone, at the top right of the first one.
pub fn alone(at: Option<(i32, i32)>, size: (f32, f32), screens: &[Screen], margin: f32) -> Option<Rect> {
    let put = at.and_then(|(x, y)| {
        // The screen its corner is on (see `whole`); else the one most of its top is on.
        if let Some(s) = screens.iter().find(|s| s.all.shared(&Rect::new(x, y, x + 1, y + 1)) > 0) {
            return Some((x, y, s));
        }
        let s = screens.iter().max_by_key(|s| s.all.shared(&Rect::new(x, y, x + s.px(size.0), y + s.px(LOW))))?;
        (s.all.shared(&Rect::new(x, y, x + s.px(size.0), y + s.px(LOW))) > 0).then_some((x, y, s))
    });
    let (x, y, s) = put.or_else(|| {
        let s = screens.first()?;
        Some((s.work.r - s.px(size.0) - s.px(margin), s.work.t + s.px(margin), s))
    })?;
    let k = s.work;
    let (w, h) = (s.px(size.0).min(k.w()), s.px(size.1).min(k.h()));
    let (x, y) = (x.min(k.r - w).max(k.l), y.min(k.b - h).max(k.t));
    Some(Rect::new(x, y, x + w, y + h))
}

/// While it is moved: a side that comes this `near` to the screen's edge goes to it.
pub fn snap(r: Rect, screens: &[Screen], near: i32) -> Rect {
    let Some(k) = screen_of(&r, screens).map(|s| s.work) else { return r };
    let to = |low: i32, high: i32, a: i32, b: i32| {
        if (a - low).abs() <= near {
            low - a
        } else if (b - high).abs() <= near {
            high - b
        } else {
            0
        }
    };
    let (x, y) = (to(k.l, k.r, r.l, r.r), to(k.t, k.b, r.t, r.b));
    Rect::new(r.l + x, r.t + y, r.r + x, r.b + y)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Screen = Screen { all: Rect::new(0, 0, 1920, 1080), work: Rect::new(0, 0, 1920, 1032), scale: 1. };
    const TWO: Screen = Screen { all: Rect::new(1920, 0, 3840, 1080), work: Rect::new(1920, 0, 3840, 1032), scale: 1. };
    const S: (f32, f32) = (340., 300.);

    #[test]
    fn next_to_the_terminal_where_there_is_room() {
        let t = Rect::new(400, 100, 1400, 900);
        assert_eq!(beside(t, &[ONE, TWO], S, 4.), Some(Rect::new(1404, 100, 1744, 400)));
        assert_eq!(beside(Rect::new(960, 0, 1920, 1032), &[ONE, TWO], S, 4.), Some(Rect::new(616, 0, 956, 300)));
        // No higher than it is, and not under the taskbar.
        assert_eq!(beside(Rect::new(400, 100, 1400, 300), &[ONE], S, 4.), Some(Rect::new(1404, 100, 1744, 300)));
        assert_eq!(beside(Rect::new(400, 800, 1400, 1200), &[ONE], S, 4.), Some(Rect::new(1404, 800, 1744, 1032)));
    }

    #[test]
    fn never_on_it_nor_on_the_other_screen() {
        assert_eq!(beside(TWO.work, &[ONE, TWO], S, 4.), None);
        assert_eq!(beside(Rect::new(100, 50, 1900, 1000), &[ONE, TWO], S, 4.), None);
        assert_eq!(beside(Rect::new(400, 950, 1400, 1200), &[ONE], S, 4.), None);
        assert_eq!(beside(Rect::new(-31993, -32000, -31847, -31979), &[ONE, TWO], S, 4.), None);
    }

    #[test]
    fn it_is_as_large_as_the_screen_it_goes_to_asks_for() {
        let large = Screen { scale: 1.5, ..TWO };
        // 510 wide there, 340 here: there is room for that.
        assert_eq!(beside(Rect::new(500, 100, 1560, 900), &[ONE, large], S, 4.), Some(Rect::new(1564, 100, 1904, 400)));
        assert_eq!(beside(Rect::new(2500, 100, 3440, 900), &[ONE, large], S, 4.), Some(Rect::new(1984, 100, 2494, 550)));
        assert_eq!(alone(Some((2000, 40)), S, &[ONE, large], 24.), Some(Rect::new(2000, 40, 2510, 490)));
    }

    #[test]
    fn it_stays_on_the_screen_it_was_let_go_on() {
        let large = Screen { scale: 2., ..TWO };
        // Close to the other screen, where it would be twice as wide.
        assert_eq!(alone(Some((1580, 40)), S, &[ONE, large], 24.), Some(Rect::new(1580, 40, 1920, 340)));
        // Let go on the edge between them: it goes to the one it is mostly on.
        let r = whole(Rect::new(1890, 40, 2570, 640), &[ONE, large]);
        assert_eq!(r, Rect::new(1920, 40, 2600, 640));
        assert_eq!(alone(Some((r.l, r.t)), S, &[ONE, large], 24.), Some(r));
        assert_eq!(whole(Rect::new(1500, 900, 1900, 1200), &[ONE, large]), Rect::new(1500, 732, 1900, 1032));
        assert_eq!(whole(Rect::new(-900, -900, -500, -600), &[ONE]), Rect::new(-900, -900, -500, -600));
    }

    #[test]
    fn it_can_always_be_seen() {
        assert_eq!(alone(None, S, &[ONE, TWO], 24.), Some(Rect::new(1556, 24, 1896, 324)));
        assert_eq!(alone(Some((2000, 40)), S, &[ONE, TWO], 24.), Some(Rect::new(2000, 40, 2340, 340)));
        // The second screen is gone.
        assert_eq!(alone(Some((2000, 40)), S, &[ONE], 24.), Some(Rect::new(1556, 24, 1896, 324)));
        // Its buttons would be off the screen, or it is larger than that.
        assert_eq!(alone(Some((1500, 40)), (900., 300.), &[ONE], 24.), Some(Rect::new(1020, 40, 1920, 340)));
        assert_eq!(alone(Some((100, 800)), (4000., 640.), &[ONE], 24.), Some(Rect::new(0, 392, 1920, 1032)));
        assert_eq!(alone(Some((100, 800)), (340., 4000.), &[ONE], 24.), Some(Rect::new(100, 0, 440, 1032)));
        assert_eq!(alone(None, S, &[], 24.), None);
    }

    #[test]
    fn it_goes_to_an_edge_it_comes_near() {
        assert_eq!(snap(Rect::new(1590, 6, 1930, 306), &[ONE, TWO], 12), Rect::new(1580, 0, 1920, 300));
        assert_eq!(snap(Rect::new(1925, 740, 2265, 1040), &[ONE, TWO], 12), Rect::new(1920, 732, 2260, 1032));
        let free = Rect::new(500, 400, 840, 700);
        assert_eq!(snap(free, &[ONE, TWO], 12), free);
    }
}
