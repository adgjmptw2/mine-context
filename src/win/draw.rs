//! How it looks.

use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, RECT};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_ALPHA_MODE_IGNORE, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{D2D1_ANTIALIAS_MODE_ALIASED, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, ID2D1PathGeometry};
use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_METRICS, IDWriteTextFormat, IDWriteTextLayout};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::HDC;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::core::Result;
use windows_numerics::Vector2;

use super::*;
use crate::counts::DRAWN;
use crate::look::Tone;
use crate::top::{Graph, Notes, Rule, Speed};

fn tint(t: Tone) -> u32 {
    match t {
        Tone::Calm => CALM,
        Tone::High => HIGH,
        Tone::Near => NEAR,
    }
}

impl Ui {
    /// `only`: what of it is to be drawn (pixels).
    pub(super) fn draw(&self, dc: HDC, only: Option<RECT>) {
        let mut paint = self.paint.borrow_mut();
        if paint.is_none() {
            *paint = self.target().ok();
        }
        let Some(p) = paint.as_ref() else { return };
        let mut r = RECT::default();
        let done = unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
            p.to.SetDpi(self.dpi.get() * 96., self.dpi.get() * 96.);
            p.to.BindDC(dc, &r).and_then(|_| {
                p.to.BeginDraw();
                p.to.Clear(Some(&rgb(BACK)));
                let (d, o) = (self.dpi.get(), only.unwrap_or(r));
                self.draw_all(p, &area(o.left as f32 / d, o.top as f32 / d, o.right as f32 / d, o.bottom as f32 / d));
                p.to.EndDraw(None, None)
            })
        };
        if let Err(e) = done {
            *paint = None;
            drop(paint);
            if e.code() == D2DERR_RECREATE_TARGET {
                self.redraw();
            }
        }
    }

    fn target(&self) -> Result<Paint> {
        // Drawn by the processor: a few lines of text now and then do not need the graphics card's 30 MB.
        let how = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            ..Default::default()
        };
        unsafe {
            let to = self.d2d.CreateDCRenderTarget(&how)?;
            let brush = to.CreateSolidColorBrush(&rgb(TEXT), None)?;
            Ok(Paint { to, brush })
        }
    }

    fn text(&self, s: &str, f: &IDWriteTextFormat, most: f32) -> Option<(IDWriteTextLayout, f32, f32)> {
        let s: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let l = self.dw.CreateTextLayout(&s, f, most.max(0.), 40.).ok()?;
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m).ok()?;
            Some((l, m.width, m.height))
        }
    }

    fn fill(&self, p: &Paint, a: D2D_RECT_F, c: u32) {
        unsafe {
            p.brush.SetColor(&rgb(c));
            p.to.FillRectangle(&a, &p.brush);
        }
    }

    /// Writes `s` with its middle at `y`, from `x` on, or up to it. How wide it is.
    fn write(&self, p: &Paint, s: &str, f: &IDWriteTextFormat, c: u32, x: f32, y: f32, most: f32, to_left: bool) -> f32 {
        let Some((l, w, h)) = self.text(s, f, most) else { return 0. };
        unsafe {
            p.brush.SetColor(&rgb(c));
            let at = Vector2 { X: if to_left { x - w } else { x }, Y: y - h / 2. };
            p.to.DrawTextLayout(at, &l, &p.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        w
    }

    fn draw_head(&self, p: &Paint, hair: f32, w: f32) {
        let (on_top, folded) = (self.keep.borrow().on_top, self.keep.borrow().folded);
        self.write(p, "컨텍스트", &self.fonts.title, TEXT, PAD, HEAD / 2., 200., false);
        for (b, icon) in [(Hit::Fold, if folded { "\u{E70D}" } else { "\u{E70E}" }), (Hit::Pin, if on_top { "\u{E840}" } else { "\u{E718}" }), (Hit::Menu, "\u{E713}"), (Hit::Close, "\u{E8BB}")] {
            let a = self.part(b);
            if a.right <= a.left {
                continue;
            }
            let over = self.hot.get() == b;
            if over {
                self.fill(p, a, LINE);
            }
            let (l, r) = (a.left, a.right);
            let color = if over || (b == Hit::Pin && on_top) { TEXT } else { SUB };
            if let Some((layout, iw, ih)) = self.text(icon, &self.fonts.icon, BUTTON) {
                unsafe {
                    p.brush.SetColor(&rgb(color));
                    p.to.DrawTextLayout(Vector2 { X: (l + r - iw) / 2., Y: (HEAD - ih) / 2. }, &layout, &p.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
                }
            }
        }
        self.fill(p, area(0., HEAD - hair, w, HEAD), LINE);
    }

    /// The first of `s` there is room for, else the last cut short.
    fn write_fit(&self, p: &Paint, s: &[&str], f: &IDWriteTextFormat, c: u32, x: f32, y: f32, most: f32, to_left: bool) -> f32 {
        let fits = |s: &&&str| self.text(s, f, 1000.).is_some_and(|(_, w, _)| w <= most);
        let s = s.iter().find(fits).or(s.last()).copied().unwrap_or_default();
        self.write(p, s, f, c, x, y, most, to_left)
    }

    fn draw_all(&self, p: &Paint, only: &D2D_RECT_F) {
        let wanted = |t: f32, b: f32| b > only.top && t < only.bottom;
        let (w, h) = self.size();
        let hair = 1. / self.dpi.get();
        if wanted(0., HEAD) {
            self.draw_head(p, hair, w);
        }
        let shown = self.shown.borrow();
        let Some(s) = shown.as_ref() else { return };
        let (places, high) = self.top();
        self.draw_top(p, &places, w, hair, only);
        let under = HEAD + high;
        if s.rows.is_empty() {
            let y = under + (h - under) / 2.;
            let says = if s.waits { ["대화를 읽는 중이에요", "폴더가 늦게 답하고 있어요"] } else { ["열린 Claude 대화가 없어요", "Claude Code를 켜면 여기에 나타나요"] };
            for (t, c, dy) in [(says[0], TEXT, -10.), (says[1], SUB, 10.)] {
                if let Some((_, tw, _)) = self.text(t, &self.fonts.small, w - 2. * PAD) {
                    self.write(p, t, &self.fonts.small, c, (w - tw) / 2., y + dy, w - 2. * PAD, false);
                }
            }
            return;
        }
        let y = under + HEADING / 2. + 2.;
        let used = self.write(p, &s.heading, &self.fonts.small, SUB, w - PAD, y, w / 2., true);
        self.write(p, "Claude 대화", &self.fonts.small, SUB, PAD, y, w - 3. * PAD - used, false);
        let (top, bottom) = self.list();
        unsafe { p.to.PushAxisAlignedClip(&area(0., top, w, bottom), D2D1_ANTIALIAS_MODE_ALIASED) };
        for (i, r) in s.rows.iter().enumerate() {
            let y = top + i as f32 * ROW - self.scroll.get();
            if y + ROW < top || y > bottom || !wanted(y, y + ROW) {
                continue;
            }
            if self.hot.get() == Hit::Row(i) {
                self.fill(p, area(0., y, w, y + ROW), OVER);
            }
            self.fill(p, area(PAD, y, w - PAD, y + hair), LINE);
            self.draw_row(p, r, y, w, hair);
        }
        let all = s.rows.len() as f32 * ROW + FOOT;
        let room = bottom - top;
        if all > room + 0.5 {
            let len = (room * room / all).max(24.);
            let at = top + self.scroll.get() / (all - room) * (room - len);
            self.fill(p, area(w - 4., at, w - 2., at + len), SUB);
        }
        unsafe { p.to.PopAxisAlignedClip() };
    }

    fn draw_row(&self, p: &Paint, r: &crate::look::Row, y: f32, w: f32, hair: f32) {
        let color = tint(r.tone);
        let line = y + 21.;
        let number = if r.tone == Tone::Calm { TEXT } else { color };
        let mut right = w - PAD - self.write(p, &r.percent, &self.fonts.percent, number, w - PAD, line, 80., true) - 8.;
        // The model in its box, unless the name would be left with too little.
        if let Some((_, tw, _)) = self.text(&r.model, &self.fonts.model, 200.).filter(|(_, tw, _)| *tw > 0. && right - PAD - tw - 20. >= 84.) {
            let a = area(right - tw - 12., line - 9., right, line + 9.);
            self.fill(p, a, LINE);
            self.fill(p, area(a.left + hair, a.top + hair, a.right - hair, a.bottom - hair), BOX);
            self.write(p, &r.model, &self.fonts.model, SUB, a.left + 6., line, tw + 1., false);
            right = a.left - 8.;
        }
        self.write(p, &r.name, &self.fonts.name, TEXT, PAD, line, right - PAD, false);
        let bar = y + 37.;
        self.fill(p, area(PAD, bar, w - PAD, bar + 4.), TRACK);
        if r.fill > 0. {
            self.fill(p, area(PAD, bar, PAD + ((w - 2. * PAD) * r.fill).max(2.), bar + 4.), color);
        }
        let line = y + 54.;
        let state = match r.right.as_str() {
            "작업 중" => TEXT,
            "확인 대기" => HIGH,
            _ => SUB,
        };
        let used = self.write(p, &r.right, &self.fonts.small, state, w - PAD, line, 90., true);
        let c = if r.tone == Tone::Near { NEAR } else { SUB };
        self.write(p, &r.left, &self.fonts.small, c, PAD, line, w - 2. * PAD - used - 8., false);
    }

    /// `a`: from its left to its right a line of up to `most` points, the last one at its right.
    fn line(&self, p: &Paint, a: D2D_RECT_F, points: &[f32], most: usize, c: u32) {
        let hair = 1. / self.dpi.get();
        self.fill(p, area(a.left, a.bottom - hair, a.right, a.bottom), TRACK);
        let step = (a.right - a.left) / (most.max(2) - 1) as f32;
        if let [one] = points {
            let y = a.bottom - 1. - one.clamp(0., 1.) * (a.bottom - a.top - 2.);
            self.fill(p, area(a.right - step.max(3.), y - 0.6, a.right, y + 0.6), c);
        }
        if points.len() < 2 {
            return;
        }
        let from = a.right - (points.len() - 1) as f32 * step;
        let at: Vec<Vector2> = points.iter().enumerate().map(|(i, v)| Vector2 { X: from + i as f32 * step, Y: a.bottom - 1. - v.clamp(0., 1.) * (a.bottom - a.top - 2.) }).collect();
        let shape = |under: bool| -> Result<ID2D1PathGeometry> {
            unsafe {
                let g = self.d2d.CreatePathGeometry()?;
                let s = g.Open()?;
                if under {
                    s.BeginFigure(Vector2 { X: from, Y: a.bottom }, D2D1_FIGURE_BEGIN_FILLED);
                    s.AddLines(&at);
                    s.AddLine(Vector2 { X: a.right, Y: a.bottom });
                    s.EndFigure(D2D1_FIGURE_END_CLOSED);
                } else {
                    s.BeginFigure(at[0], D2D1_FIGURE_BEGIN_HOLLOW);
                    s.AddLines(&at[1..]);
                    s.EndFigure(D2D1_FIGURE_END_OPEN);
                }
                s.Close()?;
                Ok(g)
            }
        };
        if let (Ok(under), Ok(line)) = (shape(true), shape(false)) {
            unsafe {
                p.brush.SetColor(&rgb(c));
                p.brush.SetOpacity(0.16);
                p.to.FillGeometry(&under, &p.brush, None);
                p.brush.SetOpacity(1.);
                p.to.DrawGeometry(&line, &p.brush, 1.2, None);
            }
        }
    }

    fn bar(&self, p: &Paint, a: D2D_RECT_F, full: f32, c: u32) {
        self.fill(p, a, TRACK);
        if full > 0. {
            self.fill(p, area(a.left, a.top, a.left + ((a.right - a.left) * full.min(1.)).max(2.), a.bottom), c);
        }
    }

    fn draw_top(&self, p: &Paint, places: &[Place], w: f32, hair: f32, only: &D2D_RECT_F) {
        let (system, rules, counted) = (self.system.borrow(), self.rules.borrow(), self.counted.borrow());
        let counted = counted.as_ref().and_then(|c| c.as_ref());
        let notes = places.iter().filter(|q| q.part == Part::Notes).count();
        // At the window's edges as far in as the rows; between two of them less.
        let within = |q: &Place| area(q.l + if q.l > 0. { 10. } else { PAD }, HEAD + q.t, q.r - if q.r < w { 10. } else { PAD }, HEAD + q.b);
        // All of the speeds have their unit, or none: if there is room beside the longest of them.
        let long = |t: &str, f: &IDWriteTextFormat| self.text(t, f, 1000.).map_or(0., |t| t.1);
        let unit = places.iter().filter(|q| q.part == Part::Speed).filter_map(|q| Some((within(q), counted?.speeds.get(q.cell)?))).all(|(a, s)| {
            let f = &self.fonts;
            long(&s.now.to_string(), &f.title) + long(UNIT, &f.model) + long(&s.name[0], &f.small).min(long(&s.name[1], &f.small)) + 9. <= a.right - a.left
        });
        for (n, q) in places.iter().enumerate() {
            let a = area(q.l, HEAD + q.t, q.r, HEAD + q.b);
            if a.right <= only.left || a.left >= only.right || a.bottom <= only.top || a.top >= only.bottom {
                continue;
            }
            let over = self.hot.get() == Hit::Cell(n) && self.unfolds(Hit::Cell(n));
            if over {
                self.fill(p, a, OVER);
            }
            if q.l > 0. {
                self.fill(p, area(a.left, a.top, a.left + hair, a.bottom), LINE);
            }
            // Its own line under it: it may be the only one that is drawn. The notes belong together.
            if q.part != Part::Notes || q.cell + 1 == notes {
                self.fill(p, area(a.left, a.bottom - hair, a.right, a.bottom), LINE);
            }
            let i = within(q);
            match q.part {
                Part::Speed => match counted.and_then(|c| c.speeds.get(q.cell)) {
                    Some(s) => self.draw_speed(p, s, unit, i),
                    None if q.cell == 0 => {
                        self.write(p, "답 속도 읽는 중", &self.fonts.small, SUB, i.left, i.top + 14., i.right - i.left, false);
                    }
                    None => {}
                },
                Part::System => system.as_ref().and_then(|s| s.get(q.cell)).into_iter().for_each(|c| self.draw_cell(p, c, i)),
                Part::Today => counted.into_iter().for_each(|c| self.draw_today(p, c, i)),
                Part::Rules => rules.as_ref().and_then(|r| r.files.get(q.cell)).into_iter().for_each(|r| self.draw_rule(p, r, i)),
                Part::Notes => rules.as_ref().and_then(|r| r.notes.as_ref()).into_iter().for_each(|n| self.draw_note(p, n, q.cell, notes, over, i)),
            }
        }
    }

    fn draw_speed(&self, p: &Paint, s: &Speed, unit: bool, a: D2D_RECT_F) {
        let (f, y, wide) = (&self.fonts, a.top + 14., a.right - a.left);
        // One that is not in use now steps back.
        let (number, color) = if s.old { (SUB, SUB) } else { (TEXT, CALM) };
        let mut right = a.right;
        if unit {
            right -= self.write(p, UNIT, &f.model, SUB, right, y, wide, true) + 3.;
        }
        right -= self.write(p, &s.now.to_string(), &f.title, number, right, y, wide, true) + 6.;
        self.write_fit(p, &[&s.name[0], &s.name[1]], &f.small, SUB, a.left, y, right - a.left, false);
        let best = self.write(p, &format!("최고 {}", s.best), &f.model, SUB, a.right, a.top + 34., wide, true);
        // As high as the fastest of those drawn.
        let most = s.each.iter().copied().fold(1., f32::max);
        let points: Vec<f32> = s.each.iter().map(|v| v / most).collect();
        if wide - best >= 30. {
            self.line(p, area(a.left, a.top + 25., a.right - best - 8., a.bottom - 7.), &points, DRAWN, color);
        }
    }

    fn draw_rule(&self, p: &Paint, r: &Rule, a: D2D_RECT_F) {
        let (f, y, wide, color) = (&self.fonts, a.top + 13., a.right - a.left, tint(r.tone));
        let mut right = a.right - self.write(p, &format!("{}%", r.percent), &f.title, if r.tone == Tone::Calm { TEXT } else { color }, a.right, y, wide, true) - 8.;
        let own = self.text(&r.name, &f.small, 1000.).map_or(0., |t| t.1);
        // The name first; what is left of the room is its length's, if that is enough for it.
        let room = right - a.left - own.min(right - a.left) - 10.;
        if self.text(&r.value[1], &f.small, 1000.).is_some_and(|t| t.1 <= room) {
            right -= self.write_fit(p, &[&r.value[0], &r.value[1]], &f.small, SUB, right, y, room, true) + 10.;
        }
        self.write(p, &r.name, &f.small, TEXT, a.left, y, right - a.left, false);
        self.bar(p, area(a.left, a.top + 24., a.right, a.top + 27.), r.fill, color);
    }

    /// Line `i` of `lines` of the notes: the first tells of all of them.
    fn draw_note(&self, p: &Paint, n: &Notes, i: usize, lines: usize, over: bool, a: D2D_RECT_F) {
        let (f, y) = (&self.fonts, (a.top + a.bottom) / 2.);
        let c = if over { TEXT } else { SUB };
        let (name, length, left, right) = match n.line(i, lines) {
            Some((name, length)) if i > 0 => (name, length, a.left + 10., a.right),
            _ => {
                let icon = if self.keep.borrow().notes { "\u{E70E}" } else { "\u{E70D}" };
                let used = self.write(p, icon, &f.arrow, c, a.right, y + 1., 20., true);
                (format!("메모 {}개", n.each.len()), n.size(), a.left, a.right - used - 8.)
            }
        };
        let used = self.write(p, &size(length), &f.small, c, right, y, right - left, true);
        self.write(p, &name, &f.small, c, left, y, right - left - used - 8., false);
    }

    fn draw_cell(&self, p: &Paint, c: &PcCell, a: D2D_RECT_F) {
        let (f, color) = (&self.fonts, tint(c.tone));
        let number = if c.tone == Tone::Calm { TEXT } else { color };
        let wide = a.right - a.left;
        let x = a.left + self.write(p, &c.name, &f.small, SUB, a.left, a.top + 14., wide, false) + 5.;
        self.write(p, &c.value, &f.title, number, x, a.top + 14., a.right - x, false);
        // The words need so much; what is left is the graph's, if it is enough for one.
        let room = (wide - 82.).min(64.);
        let said = if room >= 16. { wide - room - 6. } else { wide };
        self.write(p, &c.sub, &f.model, if c.tone == Tone::Calm { SUB } else { color }, a.left, a.top + 31., said, false);
        if room >= 16. {
            let g = area(a.right - room, a.top + 9., a.right, a.bottom - 9.);
            match &c.graph {
                Graph::Line { points, most } => self.line(p, g, points, *most, color),
                Graph::Bar(full) => {
                    let y = (g.top + g.bottom) / 2.;
                    self.bar(p, area(g.left, y - 2., g.right, y + 2.), *full, color);
                }
            }
        }
    }

    fn draw_today(&self, p: &Paint, c: &Counted, a: D2D_RECT_F) {
        let (f, y) = (&self.fonts, (a.top + a.bottom) / 2.);
        let mut x = a.left + self.write(p, "오늘 토큰", &f.small, SUB, a.left, y, a.right - a.left, false) + 6.;
        if c.reading {
            self.write(p, "세는 중", &f.small, SUB, x, y, a.right - x, false);
            return;
        }
        let all = c.today.iter().fold((0u64, 0u64), |a, (_, u)| (a.0.saturating_add(u.all), a.1.saturating_add(u.out)));
        x += self.write(p, &many(all.0), &f.title, TEXT, x, y, a.right - x, false) + 10.;
        // Only one of them: it is all there is.
        if c.today.len() < 2 {
            self.write(p, &format!("출력 {}", many(all.1)), &f.small, SUB, x, y, a.right - x, false);
            return;
        }
        // As many as there is room for, those that used most first; its hint has all of them.
        let own: Vec<String> = c.today.iter().map(|(by, u)| format!("{} {}", by.name(), many(u.all))).collect();
        let says: Vec<String> = (1..=own.len()).rev().map(|n| own[..n].join(" · ") + &if n < own.len() { format!(" · 외 {}", own.len() - n) } else { String::new() }).collect();
        if let Some(s) = says.iter().find(|s| self.text(s, &f.small, 1000.).is_some_and(|t| t.1 <= a.right - x)) {
            self.write(p, s, &f.small, SUB, a.right, y, a.right - x, true);
        }
    }
}
