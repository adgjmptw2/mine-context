//! The window: drawn anew only when something in it is another than before.

mod draw;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{BeginPaint, ClientToScreen, EndPaint, HDC, InvalidateRect, PAINTSTRUCT, ScreenToClient};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Controls::{SetWindowTheme, TOOLTIPS_CLASSW, TTF_SUBCLASS, TTM_ADDTOOLW, TTM_NEWTOOLRECTW, TTM_POP, TTM_SETMAXTIPWIDTH, TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCSTR, PCWSTR, Result, w};

use crate::dock::{self, Rect, Screen};
use crate::counts::MODELS;
use crate::keep::{Keep, LEAST, WIDTH};
use crate::homes::Homes;
use crate::look::{many, size};
use crate::top::{CHOICES, Cell as PcCell, Counted, PARTS, Part, Place, Rules, lay};
use crate::watch::{Seen, Shown, Watch};
use crate::{start_up, sys};

const UNIT: &str = " tok/s";
const HEAD: f32 = 36.;
const HEADING: f32 = 30.;
const ROW: f32 = 70.;
const FOOT: f32 = 6.;
const PAD: f32 = 16.;
const BUTTON: f32 = 32.;
/// Its edge, to make it larger or smaller by.
const EDGE: f32 = 6.;
/// As high as it gets by itself.
const MOST: f32 = 760.;
/// What it says when there is no conversation needs this much.
const NONE: f32 = 88.;

const NEWS: u32 = WM_APP + 1;
/// Started again: here it is.
pub const COME: u32 = WM_APP + 2;
/// It is to be put in its place.
const SETTLE: u32 = WM_APP + 3;
const LOOK: usize = 1;
const STILL_READS: usize = 2;

const BACK: u32 = 0x15181d;
const OVER: u32 = 0x1c2026;
const LINE: u32 = 0x2a2f37;
const TRACK: u32 = 0x2a2f37;
const BOX: u32 = 0x20252c;
const TEXT: u32 = 0xe4e6ea;
const SUB: u32 = 0x9aa1ac;
const CALM: u32 = 0x6f9bd8;
const HIGH: u32 = 0xd9a94e;
const NEAR: u32 = 0xe57c70;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Hit {
    #[default]
    None,
    /// Puts what is over the conversations away.
    Fold,
    Pin,
    Menu,
    Close,
    /// One of those over the conversations, in the order they are laid.
    Cell(usize),
    Row(usize),
}

struct Fonts {
    title: IDWriteTextFormat,
    name: IDWriteTextFormat,
    percent: IDWriteTextFormat,
    small: IDWriteTextFormat,
    model: IDWriteTextFormat,
    icon: IDWriteTextFormat,
    arrow: IDWriteTextFormat,
}

struct Paint {
    to: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
}

#[derive(Clone, Copy)]
struct Held {
    from: Rect,
    /// As on an unscaled screen: it may be let go on one with another scale.
    size: (f32, f32),
    /// Where the mouse took hold.
    by: (i32, i32),
}

/// One conversation: a program, its start and what is talked about in it.
type Who = (u32, u64, String);

struct Ui {
    hwnd: HWND,
    tip: Cell<HWND>,
    d2d: ID2D1Factory,
    dw: IDWriteFactory,
    fonts: Fonts,
    paint: RefCell<Option<Paint>>,
    dpi: Cell<f32>,
    shown: RefCell<Option<Shown>>,
    system: RefCell<Option<Vec<PcCell>>>,
    rules: RefCell<Option<Rules>>,
    counted: RefCell<Option<Option<Counted>>>,
    /// It has waited long enough for all of it.
    late: Cell<bool>,
    scroll: Cell<f32>,
    hot: Cell<Hit>,
    /// With whose row it is: another may have come in its place before the button is let go.
    pressed: RefCell<(Hit, Option<Who>)>,
    inside: Cell<bool>,
    keep: RefCell<Keep>,
    data: PathBuf,
    down: Cell<bool>,
    /// It is being put somewhere: a screen's other scale is already reckoned with.
    placing: Cell<bool>,
    /// Where it was put last, and the screens there were.
    placed: Cell<Option<Rect>>,
    screens: RefCell<Vec<Screen>>,
    /// Being moved or resized by the user.
    held: Cell<Option<Held>>,
    watch: RefCell<Option<Arc<Watch>>>,
}

thread_local! {
    static UI: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

fn ui() -> Option<Rc<Ui>> {
    UI.with(|u| u.try_borrow().ok()?.clone())
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn rgb(c: u32) -> D2D1_COLOR_F {
    let part = |n: u32| (c >> n & 255) as f32 / 255.;
    D2D1_COLOR_F { r: part(16), g: part(8), b: part(0), a: 1. }
}

fn area(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: r, bottom: b }
}

pub fn run(class: &str, data: PathBuf, homes: impl Fn() -> Homes + Send + Sync + 'static) -> Result<()> {
    unsafe {
        dark_menus();
        let me: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = wide(class);
        let icon = |n: i32| LoadImageW(Some(me), PCWSTR(1 as _), IMAGE_ICON, n, n, LR_SHARED).map(|h| HICON(h.0)).unwrap_or_default();
        let c = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: me,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: icon(GetSystemMetrics(SM_CXICON)),
            hIconSm: icon(GetSystemMetrics(SM_CXSMICON)),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        if RegisterClassExW(&c) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        // A frame, so that it can be resized and has a shadow; WM_NCCALCSIZE gives all of it to the inside.
        let style = WS_POPUP | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX;
        let hwnd = CreateWindowExW(WS_EX_APPWINDOW, PCWSTR(class.as_ptr()), w!("Mine Context"), style, 0, 0, 10, 10, None, None, Some(me), None)?;
        let ui = Rc::new(Ui::new(hwnd, data)?);
        UI.with(|u| *u.borrow_mut() = Some(ui.clone()));
        ui.begin(me, homes);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        // Now, not as the program ends: Direct2D then waits three seconds for threads that are gone, and as long as it
        // is there it cannot be started again.
        UI.with(|u| u.take());
        drop(ui);
        Ok(())
    }
}

/// Menus as dark as the window. Not documented, but the same since Windows 10 1903, and Explorer's own; without it they
/// are light.
fn dark_menus() {
    unsafe {
        if let Some(f) = LoadLibraryW(w!("uxtheme.dll")).ok().and_then(|l| GetProcAddress(l, PCSTR(135 as _))) {
            let set: extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            set(2);
        }
    }
}

impl Ui {
    fn new(hwnd: HWND, data: PathBuf) -> Result<Ui> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let font = |family: PCWSTR, size: f32, weight: i32| -> Result<IDWriteTextFormat> {
                let f = dw.CreateTextFormat(family, None, DWRITE_FONT_WEIGHT(weight), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("ko-kr"))?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let dots = dw.CreateEllipsisTrimmingSign(&f)?;
                f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &dots)?;
                Ok(f)
            };
            let text = w!("Segoe UI");
            let fonts = Fonts {
                title: font(text, 13., 600)?,
                name: font(text, 14., 600)?,
                percent: font(text, 14., 700)?,
                small: font(text, 12., 400)?,
                model: font(text, 11., 400)?,
                icon: font(w!("Segoe MDL2 Assets"), 12., 400)?,
                arrow: font(w!("Segoe MDL2 Assets"), 8., 400)?,
            };
            let keep = Keep::load(&data);
            Ok(Ui {
                hwnd,
                tip: Cell::default(),
                d2d,
                dw,
                fonts,
                paint: RefCell::new(None),
                dpi: Cell::new(GetDpiForWindow(hwnd).max(96) as f32 / 96.),
                shown: RefCell::new(None),
                system: RefCell::new(None),
                rules: RefCell::new(None),
                counted: RefCell::new(None),
                late: Cell::new(false),
                scroll: Cell::new(0.),
                hot: Cell::default(),
                pressed: RefCell::default(),
                inside: Cell::new(false),
                keep: RefCell::new(keep),
                data,
                down: Cell::new(false),
                placing: Cell::new(false),
                placed: Cell::new(None),
                screens: RefCell::default(),
                held: Cell::new(None),
                watch: RefCell::new(None),
            })
        }
    }

    fn begin(&self, me: HINSTANCE, homes: impl Fn() -> Homes + Send + Sync + 'static) {
        unsafe {
            let on = 1i32;
            let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const on).cast(), 4);
            let line = COLORREF(LINE.swap_bytes() >> 8);
            let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_BORDER_COLOR, (&raw const line).cast(), 4);
            // The frame is worked out anew: all of it is inside.
            let _ = SetWindowPos(self.hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            let style = WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX);
            if let Ok(t) = CreateWindowExW(WS_EX_TOPMOST, TOOLTIPS_CLASSW, None, style, 0, 0, 0, 0, Some(self.hwnd), None, Some(me), None) {
                let _ = SetWindowTheme(t, w!("DarkMode_Explorer"), None);
                self.tip.set(t);
                self.tool(TTM_ADDTOOLW, RECT::default(), "");
                self.wide_tips();
            }
        }
        let to = self.hwnd.0 as isize;
        // The first rows are there before the window is: it opens at its right height.
        *self.watch.borrow_mut() = Some(Watch::start(homes, move || unsafe {
            let _ = PostMessageW(Some(HWND(to as _)), NEWS, WPARAM(0), LPARAM(0));
        }));
        self.watching(true);
        unsafe {
            SetTimer(Some(self.hwnd), LOOK, 2000, None);
            SetTimer(Some(self.hwnd), STILL_READS, 1000, None);
        }
    }

    fn watching(&self, is: bool) {
        if let Some(w) = self.watch.borrow().as_ref() {
            let k = self.keep.borrow();
            // One there is something of but no room for is not read either. The rules cost next to nothing, and how much
            // room they need goes by what is in them.
            let there: Vec<Part> = self.top().0.iter().map(|p| p.part).collect();
            let cells = self.cells();
            w.seen(Seen { talks: is, parts: PARTS.map(|p| is && !k.folded && k.shows(p) && (there.contains(&p) || cells[p as usize] == 0 || p == Part::Rules)) });
        }
    }

    fn px(&self, v: f32) -> i32 {
        (v * self.dpi.get()).round() as i32
    }

    fn redraw(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    /// Only this part of it.
    fn redraw_at(&self, a: D2D_RECT_F) {
        let d = self.dpi.get();
        let r = RECT { left: (a.left * d) as i32, top: (a.top * d) as i32, right: (a.right * d).ceil() as i32, bottom: (a.bottom * d).ceil() as i32 };
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), Some(&r), false);
        }
    }

    fn save(&self) {
        self.keep.borrow().save(&self.data);
    }

    /// On another virtual desktop nobody sees it. Before it was ever there it is about to be.
    fn visible(&self) -> bool {
        self.placed.get().is_none() || unsafe { IsWindowVisible(self.hwnd).as_bool() && !IsIconic(self.hwnd).as_bool() && !sys::cloaked(self.hwnd) }
    }

    // ---- where it is ----

    fn count(&self) -> usize {
        self.shown.borrow().as_ref().map_or(0, |s| s.rows.len())
    }

    /// How many each of `PARTS` has, whether there is room for them or not.
    fn cells(&self) -> [usize; 5] {
        let k = self.keep.borrow();
        let counted = self.counted.borrow();
        let counted = counted.as_ref().and_then(|c| c.as_ref());
        let rules = self.rules.borrow();
        PARTS.map(|p| {
            if !k.shows(p) || k.folded {
                return 0;
            }
            match p {
                // Until they are read there is room for as many as there were the last time.
                Part::Speed => counted.map_or(0, |c| if c.reading { k.models.min(MODELS) } else { c.speeds.len() }),
                Part::System => self.system.borrow().as_ref().map_or(0, Vec::len),
                Part::Today => counted.is_some() as usize,
                Part::Rules => rules.as_ref().map_or(0, |r| r.files.len()),
                Part::Notes => rules.as_ref().and_then(|r| r.notes.as_ref()).map_or(0, |n| n.lines(k.notes)),
            }
        })
    }

    /// Whether there is anything to put away or to unfold. What is put away is not read: it is
    /// taken to be there.
    fn any(&self) -> bool {
        let k = self.keep.borrow();
        if k.folded {
            return PARTS.into_iter().any(|p| k.shows(p));
        }
        let counted = self.counted.borrow();
        let none = |p| match p {
            Part::System => false,
            Part::Rules | Part::Notes => self.rules.borrow().as_ref().is_some_and(|r| r.files.is_empty() && r.notes.is_none()),
            Part::Speed => matches!(&*counted, Some(c) if c.as_ref().is_none_or(|c| !c.reading && c.speeds.is_empty())),
            Part::Today => matches!(&*counted, Some(None)),
        };
        PARTS.into_iter().any(|p| k.shows(p) && !none(p))
    }

    /// What is over the conversations now, and how high it is. Two of them are seen under it, if the window is high
    /// enough for that much.
    fn top(&self) -> (Vec<Place>, f32) {
        let (w, h) = self.size();
        // A little more than there is: its height was rounded to whole pixels.
        lay(w, h - HEAD + 1. - if self.count() == 0 { NONE } else { HEADING + self.count().min(2) as f32 * ROW + FOOT }, self.cells())
    }

    /// How high it would be with all of it in sight.
    fn content(&self, w: f32) -> f32 {
        let n = self.count();
        HEAD + lay(w, f32::INFINITY, self.cells()).1 + if n == 0 { NONE } else { HEADING + n as f32 * ROW + FOOT }
    }

    /// Whether all there is to show was read once: it opens as high as it stays.
    fn ready(&self) -> bool {
        let k = self.keep.borrow();
        self.shown.borrow().is_some() && (self.late.get() || k.folded || ((self.system.borrow().is_some() || !k.system) && (self.rules.borrow().is_some() || !k.rules) && (self.counted.borrow().is_some() || !(k.speed || k.today))))
    }

    /// Puts it where it belongs.
    fn settle(&self) {
        // Minimized by the user it stays so; it is put in its place when it comes up again (WM_SIZE).
        if self.held.get().is_some() || !self.ready() || unsafe { IsIconic(self.hwnd) }.as_bool() {
            return;
        }
        let k = self.keep.borrow().clone();
        let screens = sys::screens();
        let w = k.width.max(LEAST.0);
        let size = (w, k.height.unwrap_or(self.content(w).min(MOST)).max(LEAST.1));
        *self.screens.borrow_mut() = screens.clone();
        // No screen at all for now (asleep, being plugged in).
        let Some(r) = dock::alone(k.at, size, &screens, 24.) else { return };
        unsafe {
            let top = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            let after = if k.on_top { HWND_TOPMOST } else { HWND_NOTOPMOST };
            let flags = if top == k.on_top { SWP_NOACTIVATE | SWP_NOZORDER } else { SWP_NOACTIVATE };
            self.placing.set(true);
            let _ = SetWindowPos(self.hwnd, Some(after), r.l, r.t, r.w(), r.h(), flags | SWP_SHOWWINDOW);
            self.placing.set(false);
            self.placed.set(self.rect());
        }
        self.scroll_to(self.scroll.get());
    }

    fn rect(&self) -> Option<Rect> {
        let mut r = RECT::default();
        unsafe { GetWindowRect(self.hwnd, &mut r) }.ok()?;
        Some(Rect::new(r.left, r.top, r.right, r.bottom))
    }

    /// Moved with the keys (Win+Shift+arrow) or by another program: that is where the user put it, too.
    fn moved(&self) {
        let own = self.placing.get() || self.held.get().is_some();
        let Some(last) = self.placed.get().filter(|_| !own && unsafe { IsWindowVisible(self.hwnd).as_bool() && !IsIconic(self.hwnd).as_bool() }) else { return };
        let Some(r) = self.rect().filter(|r| (r.l, r.t) != (last.l, last.t)) else { return };
        let screens = sys::screens();
        // A screen was unplugged and Windows took it to another: it goes back when that one is there again.
        if screens != *self.screens.borrow() {
            return;
        }
        self.placed.set(Some(r));
        let r = dock::whole(r, &screens);
        self.keep.borrow_mut().at = Some((r.l, r.t));
        self.save();
    }

    /// The user let go of it.
    fn put(&self) {
        let Some(Held { from, size, .. }) = self.held.take() else { return };
        let Some(r) = self.rect() else { return };
        {
            let mut k = self.keep.borrow_mut();
            let (w, h) = (r.w() as f32 / self.dpi.get(), r.h() as f32 / self.dpi.get());
            // Rounded to whole pixels on the way from one scale to another.
            let (wider, higher) = ((w - size.0).abs() >= 1., (h - size.1).abs() >= 1.);
            if wider {
                k.width = w;
            }
            if higher {
                k.height = Some(h);
            }
            if (r.l, r.t) != (from.l, from.t) {
                let r = dock::whole(r, &sys::screens());
                k.at = Some((r.l, r.t));
            }
        }
        self.save();
        self.settle();
    }

    // ---- what it says ----

    fn news(&self) {
        let Some(n) = self.watch.borrow().as_ref().map(|w| w.take()) else { return };
        let before = (self.ready(), self.count(), self.cells(), self.any());
        let new = [n.counted.is_some(), n.system.is_some(), n.counted.is_some(), n.rules.is_some(), n.rules.is_some()];
        let talks = n.talks.is_some();
        if n.talks.is_some() {
            *self.shown.borrow_mut() = n.talks;
        }
        if n.system.is_some() {
            *self.system.borrow_mut() = n.system;
        }
        if n.rules.is_some() {
            *self.rules.borrow_mut() = n.rules;
        }
        if let Some(c) = n.counted {
            if let Some(models) = c.as_ref().filter(|c| !c.reading).map(|c| c.speeds.len()).filter(|n| *n != self.keep.borrow().models) {
                self.keep.borrow_mut().models = models;
                self.save();
            }
            *self.counted.borrow_mut() = Some(c);
        }
        if before != (self.ready(), self.count(), self.cells(), self.any()) {
            self.settle();
            self.redraw();
            self.watching(self.visible());
        } else {
            let (places, high) = self.top();
            for p in places.iter().filter(|p| new[p.part as usize]) {
                self.redraw_at(area(p.l, HEAD + p.t, p.r, HEAD + p.b));
            }
            if talks {
                let (w, h) = self.size();
                self.redraw_at(area(0., HEAD + high, w, h));
            }
        }
        self.hover(None);
    }

    fn size(&self) -> (f32, f32) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        (r.right as f32 / self.dpi.get(), r.bottom as f32 / self.dpi.get())
    }

    /// The rows' part of the window: from its top to its bottom.
    fn list(&self) -> (f32, f32) {
        (HEAD + self.top().1 + HEADING, self.size().1)
    }

    fn scroll_to(&self, to: f32) {
        let (t, b) = self.list();
        let most = (self.count() as f32 * ROW + FOOT - (b - t)).max(0.);
        let to = to.clamp(0., most);
        if to != self.scroll.replace(to) {
            self.redraw();
        }
    }

    fn part(&self, h: Hit) -> D2D_RECT_F {
        let (w, _) = self.size();
        let button = |n: f32| area(w - PAD / 2. - BUTTON * n, 2., w - PAD / 2. - BUTTON * (n - 1.), HEAD - 2.);
        match h {
            Hit::None => area(0., 0., 0., 0.),
            // Nothing to put away: no button for it.
            Hit::Fold if !self.any() => area(0., 0., 0., 0.),
            Hit::Fold => button(4.),
            Hit::Pin => button(3.),
            Hit::Menu => button(2.),
            Hit::Close => button(1.),
            Hit::Cell(i) => self.top().0.get(i).map_or(area(0., 0., 0., 0.), |p| area(p.l, HEAD + p.t, p.r, HEAD + p.b)),
            Hit::Row(i) => {
                let (t, b) = self.list();
                let y = t + i as f32 * ROW - self.scroll.get();
                area(0., y.max(t), w, (y + ROW).min(b))
            }
        }
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        let rows = (0..self.count()).map(Hit::Row);
        let cells = (0..self.top().0.len()).map(Hit::Cell);
        [Hit::Fold, Hit::Pin, Hit::Menu, Hit::Close].into_iter().chain(cells).chain(rows).find(|h| {
            let a = self.part(*h);
            x >= a.left && x < a.right && y >= a.top && y < a.bottom
        }).unwrap_or_default()
    }

    /// The notes' own line: they are unfolded with it.
    fn unfolds(&self, h: Hit) -> bool {
        matches!(h, Hit::Cell(i) if self.top().0.get(i).is_some_and(|p| (p.part, p.cell) == (Part::Notes, 0)))
    }

    /// The conversation a row is of.
    fn whose(&self, h: Hit) -> Option<Who> {
        let Hit::Row(i) = h else { return None };
        self.shown.borrow().as_ref()?.rows.get(i).map(|r| (r.pid, r.started, r.session.clone()))
    }

    /// The mouse is at `at` (or where it was): what is under it, and its hint.
    fn hover(&self, at: Option<(f32, f32)>) {
        let hot = match at {
            Some((x, y)) => self.hit(x, y),
            None if self.inside.get() => {
                let mut p = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut p);
                    let _ = ScreenToClient(self.hwnd, &mut p);
                }
                self.hit(p.x as f32 / self.dpi.get(), p.y as f32 / self.dpi.get())
            }
            None => Hit::None,
        };
        let new = self.hot.replace(hot) != hot;
        if new {
            self.redraw();
        }
        if !new && at.is_some() {
            return;
        }
        let text = match hot {
            Hit::None => String::new(),
            Hit::Fold if self.keep.borrow().folded => "위쪽 펼치기".into(),
            Hit::Fold => "위쪽 접기 (대화만 보기)".into(),
            Hit::Pin if self.keep.borrow().on_top => "항상 위에 보이는 중 (누르면 풀기)".into(),
            Hit::Pin => "항상 위에 보이기".into(),
            Hit::Menu => "설정".into(),
            Hit::Close => "끄기".into(),
            Hit::Cell(i) => self.top().0.get(i).map(|p| self.tip_of(p)).unwrap_or_default(),
            Hit::Row(i) => self.shown.borrow().as_ref().and_then(|s| Some(s.rows.get(i)?.tip.clone())).unwrap_or_default(),
        };
        let a = self.part(hot);
        let r = RECT { left: self.px(a.left), top: self.px(a.top), right: self.px(a.right), bottom: self.px(a.bottom) };
        if new {
            unsafe { SendMessageW(self.tip.get(), TTM_POP, None, None) };
        }
        self.tool(TTM_NEWTOOLRECTW, r, &text);
        self.tool(TTM_UPDATETIPTEXTW, r, &text);
    }

    fn tip_of(&self, p: &Place) -> String {
        let counted = self.counted.borrow();
        let counted = counted.as_ref().and_then(|c| c.as_ref());
        let rules = self.rules.borrow();
        match p.part {
            Part::Speed => counted.map_or(String::new(), |c| c.speed_tip(p.cell, sys::now())),
            Part::System => self.system.borrow().as_ref().and_then(|s| Some(s.get(p.cell)?.tip.clone())).unwrap_or_default(),
            Part::Today => counted.map_or(String::new(), Counted::today_tip),
            Part::Rules => rules.as_ref().and_then(|r| Some(r.files.get(p.cell)?.tip.clone())).unwrap_or_default(),
            Part::Notes => rules.as_ref().and_then(|r| r.notes.as_ref()).map_or(String::new(), |n| {
                let lines = self.top().0.iter().filter(|p| p.part == Part::Notes).count();
                match n.line(p.cell, lines) {
                    Some((name, length)) if p.cell > 0 => format!("{name}  {}", size(length)),
                    _ if !self.keep.borrow().notes => "Claude가 필요할 때만 읽는 메모예요 (누르면 하나씩 보여요)".into(),
                    _ if lines > 1 => "Claude가 필요할 때만 읽는 메모예요 (누르면 접어요)".into(),
                    _ => "펼칠 자리가 없어요. 창을 아래로 늘리면 보여요".into(),
                }
            }),
        }
    }

    fn wide_tips(&self) {
        unsafe { SendMessageW(self.tip.get(), TTM_SETMAXTIPWIDTH, None, Some(LPARAM(self.px(420.) as isize))) };
    }

    fn tool(&self, what: u32, rect: RECT, text: &str) {
        let mut text = wide(text);
        let t = TTTOOLINFOW { cbSize: size_of::<TTTOOLINFOW>() as u32, uFlags: TTF_SUBCLASS, hwnd: self.hwnd, uId: 1, rect, lpszText: windows::core::PWSTR(text.as_mut_ptr()), ..Default::default() };
        if !self.tip.get().is_invalid() {
            unsafe { SendMessageW(self.tip.get(), what, None, Some(LPARAM(&raw const t as isize))) };
        }
    }

    // ---- what it does ----

    fn click(&self, h: Hit) {
        match h {
            Hit::Cell(_) if self.unfolds(h) => {
                let n = self.keep.borrow().notes;
                self.keep.borrow_mut().notes = !n;
                self.changed();
            }
            Hit::None | Hit::Cell(_) => {}
            Hit::Fold => {
                let f = self.keep.borrow().folded;
                self.keep.borrow_mut().folded = !f;
                self.changed();
            }
            Hit::Pin => {
                let on = !self.keep.borrow().on_top;
                self.keep.borrow_mut().on_top = on;
                self.changed();
            }
            Hit::Menu => {
                let a = self.part(Hit::Menu);
                let mut p = POINT { x: self.px(a.left), y: self.px(a.bottom) };
                unsafe {
                    let _ = ClientToScreen(self.hwnd, &mut p);
                }
                self.menu(p);
            }
            Hit::Close => unsafe {
                let _ = DestroyWindow(self.hwnd);
            },
            Hit::Row(i) => {
                if let Some(w) = self.whose(Hit::Row(i)).and_then(|(pid, since, _)| sys::window_above(pid, since)) {
                    unsafe {
                        if IsIconic(w).as_bool() {
                            let _ = ShowWindowAsync(w, SW_RESTORE);
                        }
                        let _ = SetForegroundWindow(w);
                    }
                }
            }
        }
    }

    /// Something was chosen: kept, and seen.
    fn changed(&self) {
        self.save();
        self.watching(self.visible());
        self.settle();
        self.scroll_to(self.scroll.get());
        self.redraw();
        self.hover(None);
    }

    fn menu(&self, at: POINT) {
        const TOP: usize = 1;
        const SIZE: usize = 2;
        const START: usize = 3;
        const END: usize = 4;
        /// And one for each of `CHOICES` from here on.
        const PART: usize = 10;
        let k = self.keep.borrow().clone();
        let chosen = unsafe {
            let Ok(m) = CreatePopupMenu() else { return };
            let add = |id: usize, text: PCWSTR, on: bool| {
                let _ = AppendMenuW(m, if on { MF_STRING | MF_CHECKED } else { MF_STRING }, id, text);
            };
            let line = || {
                let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
            };
            for (i, p) in CHOICES.into_iter().enumerate() {
                let text = match p {
                    Part::Speed => w!("모델별 속도 보이기"),
                    Part::System => w!("PC 상태 보이기"),
                    Part::Today => w!("오늘 쓴 토큰 보이기"),
                    Part::Rules | Part::Notes => w!("규칙 파일 용량 보이기"),
                };
                add(PART + i, text, k.shows(p) && !k.folded);
            }
            line();
            add(TOP, w!("항상 위에 보이기"), k.on_top);
            add(SIZE, w!("크기 처음대로"), false);
            add(START, w!("윈도우를 켤 때 함께 켜기"), start_up::is_on());
            line();
            add(END, w!("끄기"), false);
            // Only the front window's menu goes away with a click elsewhere. Afterwards the one before is in front again.
            let front = GetForegroundWindow();
            let _ = SetForegroundWindow(self.hwnd);
            let c = TrackPopupMenuEx(m, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, at.x, at.y, self.hwnd, None).0 as usize;
            let _ = DestroyMenu(m);
            if front != self.hwnd && !front.is_invalid() && GetForegroundWindow() == self.hwnd {
                let _ = SetForegroundWindow(front);
            }
            c
        };
        match chosen {
            TOP => return self.click(Hit::Pin),
            SIZE => {
                let mut k = self.keep.borrow_mut();
                (k.width, k.height) = (WIDTH, None);
            }
            START => return start_up::set(!start_up::is_on()),
            END => return self.click(Hit::Close),
            _ => {
                let Some(p) = chosen.checked_sub(PART).and_then(|i| CHOICES.get(i)) else { return };
                let mut k = self.keep.borrow_mut();
                if std::mem::take(&mut k.folded) {
                    // Put away none of them is seen: this one is wanted, and only this one.
                    CHOICES.iter().for_each(|o| *k.part(*o) = o == p);
                } else {
                    *k.part(*p) ^= true;
                }
            }
        }
        self.changed();
    }

    // ---- what Windows says ----

    fn message(&self, m: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let point = || ((lp.0 & 0xffff) as i16 as i32, (lp.0 >> 16 & 0xffff) as i16 as i32);
        let inside = || {
            let (x, y) = point();
            (x as f32 / self.dpi.get(), y as f32 / self.dpi.get())
        };
        match m {
            WM_NCHITTEST => {
                let (x, y) = point();
                let mut p = POINT { x, y };
                unsafe {
                    let _ = ScreenToClient(self.hwnd, &mut p);
                }
                let (x, y) = (p.x as f32 / self.dpi.get(), p.y as f32 / self.dpi.get());
                let (w, h) = self.size();
                let e = EDGE;
                let hit = match (x < e, x >= w - e, y < e / 2., y >= h - e) {
                    (true, _, true, _) => HTTOPLEFT,
                    (_, true, true, _) => HTTOPRIGHT,
                    (true, _, _, true) => HTBOTTOMLEFT,
                    (_, true, _, true) => HTBOTTOMRIGHT,
                    (true, ..) => HTLEFT,
                    (_, true, ..) => HTRIGHT,
                    (_, _, true, _) => HTTOP,
                    (_, _, _, true) => HTBOTTOM,
                    // Taken hold of anywhere but at a button or a row.
                    _ if self.hit(x, y) == Hit::None => HTCAPTION,
                    _ => HTCLIENT,
                };
                return Some(LRESULT(hit as isize));
            }
            WM_NCCALCSIZE if wp.0 != 0 => return Some(LRESULT(0)),
            WM_NCACTIVATE => return Some(LRESULT(1)),
            WM_NCPAINT | WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = unsafe { BeginPaint(self.hwnd, &mut ps) };
                self.draw(dc, Some(ps.rcPaint));
                unsafe {
                    let _ = EndPaint(self.hwnd, &ps);
                }
            }
            // Somebody takes a picture of it.
            WM_PRINTCLIENT => self.draw(HDC(wp.0 as _), None),
            WM_SIZE => {
                let down = wp.0 == SIZE_MINIMIZED as usize;
                if self.down.replace(down) && !down {
                    unsafe {
                        let _ = PostMessageW(Some(self.hwnd), SETTLE, WPARAM(0), LPARAM(0));
                    }
                }
                self.scroll_to(self.scroll.get());
                self.redraw();
                self.hover(None);
                self.watching(self.visible());
                return None;
            }
            WM_WINDOWPOSCHANGED => {
                // Moved, shown or hidden; WM_SIZE and WM_MOVE come from what Windows does with it.
                self.moved();
                self.watching(self.visible());
                return None;
            }
            WM_GETMINMAXINFO => {
                let i = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
                i.ptMinTrackSize = POINT { x: self.px(LEAST.0), y: self.px(LEAST.1) };
            }
            WM_ENTERSIZEMOVE => {
                let mut p = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut p);
                }
                let dpi = self.dpi.get();
                self.held.set(self.rect().map(|r| Held { from: r, size: (r.w() as f32 / dpi, r.h() as f32 / dpi), by: (p.x - r.l, p.y - r.t) }));
            }
            WM_MOVING => {
                // Reckoned from the mouse, not from where it was last: else it could not be pulled off an edge.
                if let Some(Held { by, .. }) = self.held.get() {
                    let r = unsafe { &mut *(lp.0 as *mut RECT) };
                    let mut p = POINT::default();
                    if unsafe { GetCursorPos(&mut p) }.is_ok() {
                        let (l, t) = (p.x - by.0, p.y - by.1);
                        let s = dock::snap(Rect::new(l, t, l + r.right - r.left, t + r.bottom - r.top), &sys::screens(), self.px(12.));
                        *r = RECT { left: s.l, top: s.t, right: s.r, bottom: s.b };
                    }
                }
                return Some(LRESULT(1));
            }
            WM_EXITSIZEMOVE => self.put(),
            WM_DPICHANGED => {
                let new = (wp.0 & 0xffff) as f32 / 96.;
                let by_how_much = new / self.dpi.replace(new);
                self.wide_tips();
                let r = unsafe { *(lp.0 as *const RECT) };
                if !self.placing.get() {
                    unsafe {
                        let _ = SetWindowPos(self.hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                    }
                }
                if let Some(h) = self.held.get() {
                    let by = |v: i32| (v as f32 * by_how_much).round() as i32;
                    self.held.set(Some(Held { by: (by(h.by.0), by(h.by.1)), ..h }));
                }
                self.redraw();
            }
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
                self.settle();
                return None;
            }
            // The keys typed go on to where they went before, the terminal most of all.
            WM_MOUSEACTIVATE if self.keep.borrow().on_top => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_MOUSEMOVE => {
                if !self.inside.replace(true) {
                    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
                    unsafe {
                        let _ = TrackMouseEvent(&mut t);
                    }
                }
                self.hover(Some(inside()));
            }
            WM_MOUSELEAVE => {
                self.inside.set(false);
                self.hover(None);
            }
            WM_LBUTTONDOWN => {
                let (x, y) = inside();
                let h = self.hit(x, y);
                if matches!(h, Hit::Cell(_)) && !self.unfolds(h) {
                    // It has a hint and nothing to press: the window is taken hold of there, too.
                    let mut p = POINT::default();
                    unsafe {
                        let _ = GetCursorPos(&mut p);
                        SendMessageW(self.hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM((p.y << 16 | p.x & 0xffff) as isize)));
                    }
                    return Some(LRESULT(0));
                }
                *self.pressed.borrow_mut() = (h, self.whose(h));
                unsafe { SetCapture(self.hwnd) };
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let (x, y) = inside();
                let h = self.hit(x, y);
                let pressed = self.pressed.take();
                if (h, self.whose(h)) == pressed {
                    self.click(h);
                }
            }
            WM_RBUTTONUP | WM_NCRBUTTONUP => {
                let mut p = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut p);
                }
                self.menu(p);
            }
            WM_MOUSEWHEEL => {
                let by = (wp.0 >> 16 & 0xffff) as i16 as f32 / 120.;
                self.scroll_to(self.scroll.get() - by * ROW);
                self.hover(None);
            }
            // On another virtual desktop, or back: nobody tells.
            WM_TIMER if wp.0 == LOOK => self.watching(self.visible()),
            WM_TIMER if wp.0 == STILL_READS => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), STILL_READS);
                }
                // A folder on a drive that does not answer: the window is there all the same.
                if !self.ready() {
                    self.late.set(true);
                    self.shown.borrow_mut().get_or_insert_with(|| Shown { waits: true, ..Default::default() });
                    self.settle();
                }
            }
            NEWS => self.news(),
            SETTLE => self.settle(),
            COME => unsafe {
                if IsIconic(self.hwnd).as_bool() {
                    let _ = ShowWindow(self.hwnd, SW_RESTORE);
                }
                self.settle();
                let _ = ShowWindow(self.hwnd, SW_SHOW);
                let _ = SetForegroundWindow(self.hwnd);
            },
            WM_DESTROY => unsafe { PostQuitMessage(0) },
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

unsafe extern "system" fn proc(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match ui().filter(|u| u.hwnd == w).and_then(|u| u.message(m, wp, lp)) {
        Some(r) => r,
        None if m == WM_NCCALCSIZE && wp.0 != 0 => LRESULT(0),
        None => unsafe { DefWindowProcW(w, m, wp, lp) },
    }
}
