//! The window: drawn anew only when something in it is another than before.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use windows::Win32::Foundation::{COLORREF, D2DERR_RECREATE_TARGET, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory,
    IDWriteTextFormat, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{BeginPaint, ClientToScreen, EndPaint, HDC, InvalidateRect, PAINTSTRUCT, ScreenToClient};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Controls::{SetWindowTheme, TOOLTIPS_CLASSW, TTF_SUBCLASS, TTM_ADDTOOLW, TTM_NEWTOOLRECTW, TTM_POP, TTM_SETMAXTIPWIDTH, TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCSTR, PCWSTR, Result, w};

use crate::dock::{self, Rect, Screen};
use crate::keep::{Keep, LEAST, WIDTH};
use crate::look::Tone;
use crate::watch::{Home, Shown, Watch};
use crate::{start_up, sys};

const HEAD: f32 = 36.;
const HEADING: f32 = 30.;
const ROW: f32 = 70.;
const FOOT: f32 = 6.;
const PAD: f32 = 16.;
const BUTTON: f32 = 32.;
/// Its edge, to make it larger or smaller by.
const EDGE: f32 = 6.;
/// As high as it gets by itself.
const MOST: f32 = 640.;
const GAP: f32 = 4.;

const NEWS: u32 = WM_APP + 1;
/// Started again: here it is.
pub const COME: u32 = WM_APP + 2;
/// The terminal was moved, closed, minimized…
const TERMINAL: u32 = WM_APP + 3;
const LOOK_FOR_IT: usize = 1;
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
    Pin,
    Menu,
    Close,
    Row(usize),
}

struct Fonts {
    title: IDWriteTextFormat,
    name: IDWriteTextFormat,
    percent: IDWriteTextFormat,
    small: IDWriteTextFormat,
    model: IDWriteTextFormat,
    icon: IDWriteTextFormat,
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
    scroll: Cell<f32>,
    hot: Cell<Hit>,
    /// With whose row it is: another may have come in its place before the button is let go.
    pressed: RefCell<(Hit, Option<Who>)>,
    inside: Cell<bool>,
    keep: RefCell<Keep>,
    data: PathBuf,
    /// The terminal it stays next to, and what tells of its moves.
    term: Cell<Option<(HWND, u32)>>,
    hooks: RefCell<Vec<HWINEVENTHOOK>>,
    /// Minimized (by the user: with the terminal it is hidden).
    down: Cell<bool>,
    /// Now next to it, not where the user put it.
    at_side: Cell<bool>,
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

pub fn run(class: &str, data: PathBuf, homes: impl FnOnce() -> Vec<Home> + Send + 'static) -> Result<()> {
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
                scroll: Cell::new(0.),
                hot: Cell::default(),
                pressed: RefCell::default(),
                inside: Cell::new(false),
                keep: RefCell::new(keep),
                data,
                term: Cell::new(None),
                hooks: RefCell::default(),
                down: Cell::new(false),
                at_side: Cell::new(false),
                placing: Cell::new(false),
                placed: Cell::new(None),
                screens: RefCell::default(),
                held: Cell::new(None),
                watch: RefCell::new(None),
            })
        }
    }

    fn begin(&self, me: HINSTANCE, homes: impl FnOnce() -> Vec<Home> + Send + 'static) {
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
                SendMessageW(t, TTM_SETMAXTIPWIDTH, None, Some(LPARAM((420. * self.dpi.get()) as isize)));
            }
        }
        let to = self.hwnd.0 as isize;
        // The first rows are there before the window is: it opens at its right height.
        *self.watch.borrow_mut() = Some(Watch::start(homes, move || unsafe {
            let _ = PostMessageW(Some(HWND(to as _)), NEWS, WPARAM(0), LPARAM(0));
        }));
        self.watching(true);
        self.follow();
        unsafe {
            SetTimer(Some(self.hwnd), LOOK_FOR_IT, 2000, None);
            SetTimer(Some(self.hwnd), STILL_READS, 1000, None);
        }
    }

    fn watching(&self, is: bool) {
        if let Some(w) = self.watch.borrow().as_ref() {
            w.seen(is);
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

    fn save(&self) {
        self.keep.borrow().save(&self.data);
    }

    /// On another virtual desktop nobody sees it.
    fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() && !IsIconic(self.hwnd).as_bool() && !sys::cloaked(self.hwnd) }
    }

    // ---- where it is ----

    fn count(&self) -> usize {
        self.shown.borrow().as_ref().map_or(0, |s| s.rows.len())
    }

    fn content(&self) -> f32 {
        let n = self.count();
        if n == 0 { HEAD + 88. } else { HEAD + HEADING + n as f32 * ROW + FOOT }
    }

    /// Puts it where it belongs: next to the terminal, or where the user put it.
    fn settle(&self) {
        // Minimized by the user it stays so; it is put in its place when it comes up again (WM_SIZE).
        if self.held.get().is_some() || self.shown.borrow().is_none() || unsafe { IsIconic(self.hwnd) }.as_bool() {
            return;
        }
        let k = self.keep.borrow().clone();
        let screens = sys::screens();
        let size = (k.width.max(LEAST.0), k.height.unwrap_or(self.content().min(MOST)).max(LEAST.1));
        let mut gone = false;
        *self.screens.borrow_mut() = screens.clone();
        let side = self.term.get().filter(|(t, pid)| k.beside && sys::pid_of(*t) == *pid).and_then(|(t, _)| {
            if unsafe { IsIconic(t).as_bool() || !IsWindowVisible(t).as_bool() } || sys::cloaked(t) {
                gone = true;
                return None;
            }
            if unsafe { IsZoomed(t) }.as_bool() {
                return None;
            }
            Some((t, dock::beside(sys::frame(t)?, &screens, size, GAP)?))
        });
        unsafe {
            if gone && self.at_side.get() {
                // Minimized, or on another desktop: it goes with it.
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                return;
            }
            if self.at_side.replace(side.is_some()) != side.is_some() {
                self.redraw();
            }
            let own = dock::alone(k.at, size, &screens, 24.);
            let (r, after) = match side {
                Some((t, r)) => (r, t),
                None => {
                    // No screen at all for now (asleep, being plugged in).
                    let Some(r) = own else { return };
                    (r, if k.on_top { HWND_TOPMOST } else { HWND_NOTOPMOST })
                }
            };
            let top = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            let mut flags = SWP_NOACTIVATE;
            if side.is_some() && top {
                // Behind the terminal it can only go once it is not over everything.
                let _ = SetWindowPos(self.hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            } else if side.is_none() && top == k.on_top {
                flags |= SWP_NOZORDER;
            }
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
        let own = self.placing.get() || self.held.get().is_some() || self.at_side.get();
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

    /// Finds the terminal, and asks to be told of its moves.
    fn follow(&self) {
        let now = if self.keep.borrow().beside {
            // The number of a window that is gone may be given to another program's.
            self.term.get().filter(|(t, pid)| unsafe { IsWindow(Some(*t)) }.as_bool() && sys::pid_of(*t) == *pid).or_else(|| sys::terminal().map(|t| (t, sys::pid_of(t))).filter(|(_, pid)| *pid != 0))
        } else {
            None
        };
        if now == self.term.get() && (now.is_none() || !self.hooks.borrow().is_empty()) {
            return;
        }
        self.unhook();
        self.term.set(now);
        if let Some((_, pid)) = now {
            unsafe extern "system" fn told(_: HWINEVENTHOOK, _: u32, w: HWND, object: i32, child: i32, _: u32, _: u32) {
                if object == OBJID_WINDOW.0 && child == 0 && ui().is_some_and(|u| u.term.get().is_some_and(|(t, _)| t == w)) {
                    // Many come at once: one answer is enough for all that wait.
                    let u = ui().unwrap();
                    let mut m = MSG::default();
                    unsafe {
                        if !PeekMessageW(&mut m, Some(u.hwnd), TERMINAL, TERMINAL, PM_NOREMOVE).as_bool() {
                            let _ = PostMessageW(Some(u.hwnd), TERMINAL, WPARAM(0), LPARAM(0));
                        }
                    }
                }
            }
            let mut hooks = self.hooks.borrow_mut();
            for (from, to) in [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND), (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE), (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE), (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED)] {
                let h = unsafe { SetWinEventHook(from, to, None, Some(told), pid, 0, WINEVENT_OUTOFCONTEXT) };
                if !h.is_invalid() {
                    hooks.push(h);
                }
            }
        }
        self.settle();
    }

    fn unhook(&self) {
        for h in self.hooks.borrow_mut().drain(..) {
            unsafe {
                let _ = UnhookWinEvent(h);
            }
        }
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
            let moved = (r.l - from.l).abs().max((r.t - from.t).abs());
            // Taken away from the terminal's side; a little is a slip of the hand.
            if self.at_side.get() && !wider && !higher && moved > self.px(24.) {
                k.beside = false;
            }
            if !(k.beside && self.at_side.get()) && moved > 0 {
                let r = dock::whole(r, &sys::screens());
                k.at = Some((r.l, r.t));
            }
        }
        self.save();
        self.follow();
        self.settle();
    }

    // ---- what it says ----

    fn news(&self) {
        let Some(s) = self.watch.borrow().as_ref().and_then(|w| w.take()) else { return };
        let before = self.shown.borrow().as_ref().map(|s| s.rows.len());
        let n = s.rows.len();
        *self.shown.borrow_mut() = Some(s);
        if before != Some(n) {
            self.settle();
        }
        self.redraw();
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
        (HEAD + HEADING, self.size().1)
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
            Hit::Pin => button(3.),
            Hit::Menu => button(2.),
            Hit::Close => button(1.),
            Hit::Row(i) => {
                let (t, b) = self.list();
                let y = t + i as f32 * ROW - self.scroll.get();
                area(0., y.max(t), w, (y + ROW).min(b))
            }
        }
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        let rows = (0..self.count()).map(Hit::Row);
        [Hit::Pin, Hit::Menu, Hit::Close].into_iter().chain(rows).find(|h| {
            let a = self.part(*h);
            x >= a.left && x < a.right && y >= a.top && y < a.bottom
        }).unwrap_or_default()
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
            Hit::Pin if self.at_side.get() => "터미널 옆에서는 터미널과 함께 앞뒤로 움직여요".into(),
            Hit::Pin if self.keep.borrow().on_top => "항상 위에 보이는 중 (누르면 풀기)".into(),
            Hit::Pin => "항상 위에 보이기".into(),
            Hit::Menu => "설정".into(),
            Hit::Close => "끄기".into(),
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
            Hit::None => {}
            Hit::Pin if self.at_side.get() => {}
            Hit::Pin => {
                let on = !self.keep.borrow().on_top;
                self.keep.borrow_mut().on_top = on;
                self.save();
                self.settle();
                self.redraw();
                self.hover(None);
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

    fn menu(&self, at: POINT) {
        const TOP: usize = 1;
        const BESIDE: usize = 2;
        const SIZE: usize = 3;
        const START: usize = 4;
        const END: usize = 5;
        let k = self.keep.borrow().clone();
        let chosen = unsafe {
            let Ok(m) = CreatePopupMenu() else { return };
            let add = |id: usize, text: PCWSTR, on: bool| {
                let _ = AppendMenuW(m, if on { MF_STRING | MF_CHECKED } else { MF_STRING }, id, text);
            };
            let line = || {
                let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
            };
            add(TOP, w!("항상 위에 보이기"), k.on_top);
            if self.at_side.get() {
                let _ = EnableMenuItem(m, TOP as u32, MF_GRAYED);
            }
            add(BESIDE, w!("마인터미널 옆에 붙어 다니기 (최대화가 아닐 때)"), k.beside);
            add(SIZE, w!("크기 처음대로"), false);
            line();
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
            BESIDE => {
                self.keep.borrow_mut().beside = !k.beside;
                self.save();
                self.follow();
            }
            SIZE => {
                let mut k = self.keep.borrow_mut();
                (k.width, k.height) = (WIDTH, None);
                drop(k);
                self.save();
            }
            START => start_up::set(!start_up::is_on()),
            END => return self.click(Hit::Close),
            _ => return,
        }
        self.settle();
    }

    // ---- drawing ----

    fn draw(&self, dc: HDC) {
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
                self.draw_all(p);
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
            let at = windows_numerics::Vector2 { X: if to_left { x - w } else { x }, Y: y - h / 2. };
            p.to.DrawTextLayout(at, &l, &p.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        w
    }

    fn draw_all(&self, p: &Paint) {
        let (w, h) = self.size();
        let hair = 1. / self.dpi.get();
        let on_top = self.keep.borrow().on_top && !self.at_side.get();
        self.write(p, "컨텍스트", &self.fonts.title, TEXT, PAD, HEAD / 2., 200., false);
        for (b, icon) in [(Hit::Pin, if on_top { "\u{E840}" } else { "\u{E718}" }), (Hit::Menu, "\u{E713}"), (Hit::Close, "\u{E8BB}")] {
            let a = self.part(b);
            let over = self.hot.get() == b;
            if over {
                self.fill(p, a, LINE);
            }
            let (l, r) = (a.left, a.right);
            let color = if over || (b == Hit::Pin && on_top) { TEXT } else { SUB };
            if let Some((layout, iw, ih)) = self.text(icon, &self.fonts.icon, BUTTON) {
                unsafe {
                    p.brush.SetColor(&rgb(color));
                    p.to.DrawTextLayout(windows_numerics::Vector2 { X: (l + r - iw) / 2., Y: (HEAD - ih) / 2. }, &layout, &p.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
                }
            }
        }
        self.fill(p, area(0., HEAD - hair, w, HEAD), LINE);
        let shown = self.shown.borrow();
        let Some(s) = shown.as_ref() else { return };
        if s.rows.is_empty() {
            let y = HEAD + (h - HEAD) / 2.;
            let says = if s.waits { ["대화를 읽는 중이에요", "폴더가 늦게 답하고 있어요"] } else { ["열린 Claude 대화가 없어요", "Claude Code를 켜면 여기에 나타나요"] };
            for (t, c, dy) in [(says[0], TEXT, -10.), (says[1], SUB, 10.)] {
                if let Some((_, tw, _)) = self.text(t, &self.fonts.small, w - 2. * PAD) {
                    self.write(p, t, &self.fonts.small, c, (w - tw) / 2., y + dy, w - 2. * PAD, false);
                }
            }
            return;
        }
        let y = HEAD + HEADING / 2. + 2.;
        let used = self.write(p, &s.heading, &self.fonts.small, SUB, w - PAD, y, w / 2., true);
        self.write(p, "Claude 대화", &self.fonts.small, SUB, PAD, y, w - 3. * PAD - used, false);
        let (top, bottom) = self.list();
        unsafe { p.to.PushAxisAlignedClip(&area(0., top, w, bottom), D2D1_ANTIALIAS_MODE_ALIASED) };
        for (i, r) in s.rows.iter().enumerate() {
            let y = top + i as f32 * ROW - self.scroll.get();
            if y + ROW < top || y > bottom {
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
        let color = match r.tone {
            Tone::Calm => CALM,
            Tone::High => HIGH,
            Tone::Near => NEAR,
        };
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
                self.draw(dc);
                unsafe {
                    let _ = EndPaint(self.hwnd, &ps);
                }
            }
            // Somebody takes a picture of it.
            WM_PRINTCLIENT => self.draw(HDC(wp.0 as _)),
            WM_SIZE => {
                let down = wp.0 == SIZE_MINIMIZED as usize;
                if self.down.replace(down) && !down {
                    unsafe {
                        let _ = PostMessageW(Some(self.hwnd), TERMINAL, WPARAM(0), LPARAM(0));
                    }
                }
                self.scroll_to(self.scroll.get());
                self.redraw();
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
            WM_MOUSEACTIVATE if self.keep.borrow().on_top || self.at_side.get() => return Some(LRESULT(MA_NOACTIVATE as isize)),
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
            WM_TIMER if wp.0 == LOOK_FOR_IT => {
                // Also where it is: a move it was not told of (asleep, a missed event) is made up for.
                if self.keep.borrow().beside {
                    self.follow();
                    self.settle();
                }
                self.watching(self.visible());
            }
            WM_TIMER if wp.0 == STILL_READS => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), STILL_READS);
                }
                // A folder on a drive that does not answer: the window is there all the same.
                if self.shown.borrow().is_none() {
                    *self.shown.borrow_mut() = Some(Shown { waits: true, ..Default::default() });
                    self.settle();
                }
            }
            NEWS => self.news(),
            TERMINAL => {
                self.follow();
                self.settle();
            }
            COME => unsafe {
                if IsIconic(self.hwnd).as_bool() {
                    let _ = ShowWindow(self.hwnd, SW_RESTORE);
                }
                self.settle();
                let _ = ShowWindow(self.hwnd, SW_SHOW);
                let _ = SetForegroundWindow(self.hwnd);
            },
            WM_DESTROY => {
                self.unhook();
                unsafe { PostQuitMessage(0) };
            }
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
