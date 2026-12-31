// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.

//! The little drawing and window layer the installer and Spine's own window share: plain Windows, no libraries.
// Window handles are opaque numbers from Windows that only Windows reads.
#![allow(
    non_snake_case,
    clippy::upper_case_acronyms,
    clippy::not_unsafe_ptr_arg_deref
)]

use std::ffi::c_void;

pub type HANDLE = *mut c_void;
pub type Proc = unsafe extern "system" fn(HANDLE, u32, usize, isize) -> isize;

#[repr(C)]
struct WNDCLASSW {
    style: u32,
    proc: Proc,
    cls: i32,
    wnd: i32,
    instance: HANDLE,
    icon: HANDLE,
    cursor: HANDLE,
    background: HANDLE,
    menu: *const u16,
    name: *const u16,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct POINT {
    x: i32,
    y: i32,
}
#[repr(C)]
struct MONITORINFO {
    size: u32,
    monitor: RECT,
    work: RECT,
    flags: u32,
}
#[repr(C)]
struct PAINTSTRUCT {
    dc: HANDLE,
    erase: i32,
    paint: RECT,
    restore: i32,
    update: i32,
    reserved: [u8; 32],
}
#[repr(C)]
#[derive(Default)]
struct MSG {
    window: usize,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    x: i32,
    y: i32,
}
#[repr(C)]
struct StartupInput {
    version: u32,
    callback: *const c_void,
    no_thread: i32,
    no_codecs: i32,
}

#[repr(C)]
struct TrackEvent {
    size: u32,
    flags: u32,
    window: HANDLE,
    hover: u32,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(class: *const WNDCLASSW) -> u16;
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: HANDLE,
        menu: HANDLE,
        instance: HANDLE,
        param: *const c_void,
    ) -> HANDLE;
    pub fn DefWindowProcW(w: HANDLE, m: u32, wp: usize, lp: isize) -> isize;
    fn GetMessageW(msg: *mut MSG, w: HANDLE, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const MSG) -> i32;
    fn DispatchMessageW(msg: *const MSG) -> isize;
    pub fn PostQuitMessage(code: i32);
    fn BeginPaint(w: HANDLE, ps: *mut PAINTSTRUCT) -> HANDLE;
    fn EndPaint(w: HANDLE, ps: *const PAINTSTRUCT) -> i32;
    pub fn InvalidateRect(w: HANDLE, r: *const RECT, erase: i32) -> i32;
    pub fn SetTimer(w: HANDLE, id: usize, ms: u32, f: *const c_void) -> usize;
    fn LoadCursorW(instance: HANDLE, name: usize) -> HANDLE;
    fn LoadIconW(instance: HANDLE, name: usize) -> HANDLE;
    fn GetModuleHandleW(name: *const u16) -> HANDLE;
    fn GetSystemMetrics(index: i32) -> i32;
    fn SetProcessDPIAware() -> i32;
    fn GetDC(w: HANDLE) -> HANDLE;
    fn ReleaseDC(w: HANDLE, dc: HANDLE) -> i32;
    fn SetWindowRgn(w: HANDLE, region: HANDLE, redraw: i32) -> i32;
    fn SendMessageW(w: HANDLE, m: u32, wp: usize, lp: isize) -> isize;
    fn PostMessageW(w: HANDLE, m: u32, wp: usize, lp: isize) -> i32;
    fn ReleaseCapture() -> i32;
    fn DestroyWindow(w: HANDLE) -> i32;
    fn FindWindowW(class: *const u16, title: *const u16) -> HANDLE;
    fn IsIconic(w: HANDLE) -> i32;
    fn GetWindowLongW(w: HANDLE, index: i32) -> i32;
    fn IsWindow(w: HANDLE) -> i32;
    fn GetWindowRect(w: HANDLE, r: *mut RECT) -> i32;
    fn EnumWindows(f: unsafe extern "system" fn(HANDLE, isize) -> i32, lp: isize) -> i32;
    fn GetClassNameW(w: HANDLE, out: *mut u16, max: i32) -> i32;
    fn GetWindowTextW(w: HANDLE, out: *mut u16, max: i32) -> i32;
    fn ShowWindow(w: HANDLE, cmd: i32) -> i32;
    fn SetForegroundWindow(w: HANDLE) -> i32;
    fn SetCursor(cursor: HANDLE) -> HANDLE;
    fn TrackMouseEvent(event: *mut TrackEvent) -> i32;
    fn SetWindowPos(
        w: HANDLE,
        after: isize,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
    fn AdjustWindowRectEx(r: *mut RECT, style: u32, menu: i32, ex: u32) -> i32;
    fn SystemParametersInfoW(action: u32, param: u32, data: *mut c_void, flags: u32) -> i32;
    fn MonitorFromPoint(point: POINT, flags: u32) -> HANDLE;
    fn GetMonitorInfoW(monitor: HANDLE, info: *mut MONITORINFO) -> i32;
    pub fn GetAsyncKeyState(key: i32) -> i16;
}
#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(dc: HANDLE) -> HANDLE;
    fn CreateCompatibleBitmap(dc: HANDLE, w: i32, h: i32) -> HANDLE;
    fn SelectObject(dc: HANDLE, o: HANDLE) -> HANDLE;
    fn DeleteObject(o: HANDLE) -> i32;
    fn DeleteDC(dc: HANDLE) -> i32;
    fn BitBlt(
        to: HANDLE,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        from: HANDLE,
        sx: i32,
        sy: i32,
        op: u32,
    ) -> i32;
    fn CreateRoundRectRgn(l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> HANDLE;
    fn GetDeviceCaps(dc: HANDLE, index: i32) -> i32;
    fn CreateFontW(
        h: i32,
        w: i32,
        e: i32,
        o: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike: u32,
        set: u32,
        out: u32,
        clip: u32,
        quality: u32,
        pitch: u32,
        face: *const u16,
    ) -> HANDLE;
    fn SetTextColor(dc: HANDLE, colour: u32) -> u32;
    fn SetBkMode(dc: HANDLE, mode: i32) -> i32;
    fn SetTextAlign(dc: HANDLE, mode: u32) -> u32;
    fn TextOutW(dc: HANDLE, x: i32, y: i32, text: *const u16, len: i32) -> i32;
    fn GetTextExtentPoint32W(dc: HANDLE, text: *const u16, len: i32, size: *mut [i32; 2]) -> i32;
}
#[link(name = "advapi32")]
extern "system" {
    fn RegGetValueW(
        key: isize,
        sub: *const u16,
        value: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut c_void,
        size: *mut u32,
    ) -> i32;
}
#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const StartupInput, output: *mut c_void) -> i32;
    fn GdipCreateFromHDC(dc: HANDLE, g: *mut HANDLE) -> i32;
    fn GdipDeleteGraphics(g: HANDLE) -> i32;
    fn GdipSetSmoothingMode(g: HANDLE, mode: i32) -> i32;
    fn GdipSetPixelOffsetMode(g: HANDLE, mode: i32) -> i32;
    fn GdipCreateSolidFill(argb: u32, brush: *mut HANDLE) -> i32;
    fn GdipDeleteBrush(brush: HANDLE) -> i32;
    fn GdipCreatePath(mode: i32, path: *mut HANDLE) -> i32;
    fn GdipAddPathArc(path: HANDLE, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> i32;
    fn GdipClosePathFigure(path: HANDLE) -> i32;
    fn GdipFillPath(g: HANDLE, brush: HANDLE, path: HANDLE) -> i32;
    fn GdipDeletePath(path: HANDLE) -> i32;
    fn GdipCreatePen1(argb: u32, width: f32, unit: i32, pen: *mut HANDLE) -> i32;
    fn GdipDeletePen(pen: HANDLE) -> i32;
    fn GdipDrawPath(g: HANDLE, pen: HANDLE, path: HANDLE) -> i32;
    fn GdipDrawLine(g: HANDLE, pen: HANDLE, x1: f32, y1: f32, x2: f32, y2: f32) -> i32;
    fn GdipFillRectangle(g: HANDLE, brush: HANDLE, x: f32, y: f32, w: f32, h: f32) -> i32;
    fn GdipDrawEllipse(g: HANDLE, pen: HANDLE, x: f32, y: f32, w: f32, h: f32) -> i32;
    fn GdipAddPathLine(path: HANDLE, x1: f32, y1: f32, x2: f32, y2: f32) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(security: *const c_void, owner: i32, name: *const u16) -> HANDLE;
    fn GetLastError() -> u32;
}

/// True for the first process to claim the name; the claim lasts as long as that process.
pub fn first(name: &str) -> bool {
    let name = wide(name);
    // SAFETY: a live, terminated name.  The handle is kept open on purpose until the process ends.
    unsafe {
        CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        GetLastError() != 183
    }
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(w: HANDLE, attribute: u32, value: *const c_void, size: u32) -> i32;
}

/// Every colour Spine's window uses, as 0xRRGGBB.  The look lives here and in `face_name` below: change them and the
/// whole window follows.  Dark and light follow the Windows app setting.
pub struct Palette {
    pub bg: u32,
    pub ink: u32,
    pub mute: u32,
    pub rule: u32,
    pub track: u32,
    /// The soft panel behind output and errors.
    pub code: u32,
    pub blue: u32,
    pub green: u32,
    pub amber: u32,
    pub red: u32,
    pub dark: bool,
}

const DARK: Palette = Palette {
    bg: 0x1A1918,
    ink: 0xF5F4EF,
    mute: 0xB0AEA3,
    rule: 0x393836,
    track: 0x33312E,
    code: 0x252422,
    blue: 0x8FB0FF,
    green: 0x6FD79A,
    amber: 0xE8B44F,
    red: 0xFF8A80,
    dark: true,
};

const LIGHT: Palette = Palette {
    bg: 0xFFFFFF,
    ink: 0x000000,
    mute: 0x595959,
    rule: 0xE4E4E4,
    track: 0xE9E9E9,
    code: 0xF1F1F1,
    blue: 0x1F4FD6,
    green: 0x16703E,
    amber: 0x85570A,
    red: 0xB42323,
    dark: false,
};

/// The person's choice of look: 0 follows Windows, 1 is light, 2 is dark.  Set from the saved choice, which every window
/// reads from the monitor, so one press changes them all.
static CHOICE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static WINDOWS_LIGHT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
static MOTION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// The colours in use.  Windows' high-contrast mode wins over any choice; then the person's own choice; else the
/// Windows app theme (read once).
pub fn pal() -> &'static Palette {
    if light_now() {
        &LIGHT
    } else {
        &DARK
    }
}

/// Applies a saved choice ("light", "dark", anything else follows Windows); true when it changed what is shown.
pub fn set_theme(mode: &str) -> bool {
    let wanted = match mode {
        "light" => 1,
        "dark" => 2,
        _ => 0,
    };
    CHOICE.swap(wanted, std::sync::atomic::Ordering::Relaxed) != wanted
}

/// What the person chose: "light", "dark" or "auto" (follow Windows).
pub fn theme_choice() -> &'static str {
    match CHOICE.load(std::sync::atomic::Ordering::Relaxed) {
        1 => "light",
        2 => "dark",
        _ => "auto",
    }
}

pub fn light_now() -> bool {
    // SPINE_THEME=light or dark picks one for screenshots and tests (read once).
    static FORCED: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    let forced = FORCED.get_or_init(|| match std::env::var("SPINE_THEME").as_deref() {
        Ok("light") => Some(true),
        Ok("dark") => Some(false),
        _ => None,
    });
    if let Some(light) = forced {
        return *light;
    }
    let windows = *WINDOWS_LIGHT.get_or_init(light_theme);
    if high_contrast() {
        return windows;
    }
    match CHOICE.load(std::sync::atomic::Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => windows,
    }
}

/// Windows' high-contrast mode is on: its colours, not a choice made here, decide.  Asked of Windows at most once a
/// second: a window draws many times a second.
pub fn high_contrast() -> bool {
    static CHECKED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    static AT_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);
    static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let now = CHECKED
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis() as u64;
    let last = AT_MS.load(std::sync::atomic::Ordering::Relaxed);
    if last != u64::MAX && now.saturating_sub(last) < 1000 {
        return ON.load(std::sync::atomic::Ordering::Relaxed);
    }
    let on = ask_high_contrast();
    ON.store(on, std::sync::atomic::Ordering::Relaxed);
    AT_MS.store(now, std::sync::atomic::Ordering::Relaxed);
    on
}

fn ask_high_contrast() -> bool {
    #[repr(C)]
    struct HighContrast {
        size: u32,
        flags: u32,
        scheme: *const u16,
    }
    let mut info = HighContrast {
        size: std::mem::size_of::<HighContrast>() as u32,
        flags: 0,
        scheme: std::ptr::null(),
    };
    // SAFETY: SPI_GETHIGHCONTRAST fills a live structure of the size it is told.
    let ok = unsafe {
        SystemParametersInfoW(0x42, info.size, (&mut info as *mut HighContrast).cast(), 0)
    };
    ok != 0 && info.flags & 1 != 0
}

fn light_theme() -> bool {
    let (sub, name) = (
        wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
        wide("AppsUseLightTheme"),
    );
    let (mut value, mut size) = (0u32, 4u32);
    // SAFETY: live, terminated names and a 4-byte DWORD out-parameter; HKEY_CURRENT_USER, REG_DWORD only.
    let status = unsafe {
        RegGetValueW(
            0x8000_0001u32 as i32 as isize,
            sub.as_ptr(),
            name.as_ptr(),
            0x10,
            std::ptr::null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        )
    };
    status == 0 && value == 1
}

/// Reads Windows' "Animation effects" setting again (it can be changed while a window is open).  SPINE_MOTION=on or off
/// stands in for it, for tests of the moving parts; the setting itself is never changed.
pub fn refresh_motion() {
    let forced = match std::env::var("SPINE_MOTION").as_deref() {
        Ok("on") => Some(true),
        Ok("off") => Some(false),
        _ => None,
    };
    let now = forced.unwrap_or_else(|| {
        let mut on: i32 = 1;
        // SAFETY: a live out-parameter of the size the call writes (a BOOL).
        let read = unsafe { SystemParametersInfoW(0x1042, 0, (&mut on as *mut i32).cast(), 0) };
        read == 0 || on != 0
    });
    MOTION.store(now, std::sync::atomic::Ordering::Relaxed);
}

/// False when Windows is asked to cut animation down: nothing may then move.
pub fn motion() -> bool {
    MOTION.load(std::sync::atomic::Ordering::Relaxed)
}

/// The faces the window draws with: the same Arial as the websites, and Consolas for output and figures.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Body,
    Bold,
    /// Titles and the verdict word.
    Head,
    /// Output, commands and figures.
    Mono,
    /// The first line of an error.
    MonoBold,
}

fn face_name(face: Face) -> (&'static str, i32) {
    match face {
        Face::Mono => ("Consolas", 400),
        Face::MonoBold => ("Consolas", 700),
        Face::Head | Face::Bold => ("Arial", 700),
        Face::Body => ("Arial", 400),
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Windows keeps the widths of a font's letters for the whole program.  While one thread fills them in, another can be
/// given "not known yet" as a width, so only one measures or draws words at a time.
static WORDS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn words_lock() -> std::sync::MutexGuard<'static, ()> {
    WORDS.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// One piece of text as drawn, for the layout check: where it starts and ends across, and the height of its line.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub words: String,
    pub x0: f32,
    pub x1: f32,
    /// The middle of the line, and its font size.
    pub y: f32,
    pub size: f32,
}

/// Draws in logical pixels; `k` is the screen's scaling.
pub struct Canvas {
    g: HANDLE,
    dc: HANDLE,
    k: f32,
    /// Only for the layout check: every piece of text, in order.
    log: Option<std::cell::RefCell<Vec<Drawn>>>,
    /// The off-screen bitmap of a recording canvas, freed with it (a test makes hundreds).
    bitmap: HANDLE,
}

impl Drop for Canvas {
    fn drop(&mut self) {
        if self.bitmap.is_null() {
            return;
        }
        // SAFETY: a recording canvas owns these handles, made in `recording` and freed once here.
        unsafe {
            GdipDeleteGraphics(self.g);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

impl Canvas {
    fn path(&self, x: f32, y: f32, w: f32, h: f32, r: f32) -> HANDLE {
        let (x, y, w, h) = (x * self.k, y * self.k, w * self.k, h * self.k);
        let d = (2.0 * r * self.k).min(w).min(h).max(1.0);
        let mut path: HANDLE = std::ptr::null_mut();
        // SAFETY: path is created here and every call gets that live handle.
        unsafe {
            GdipCreatePath(0, &mut path);
            GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(path);
        }
        path
    }

    pub fn fill(&self, x: f32, y: f32, w: f32, h: f32, r: f32, colour: u32) {
        let path = self.path(x, y, w, h, r);
        let mut brush: HANDLE = std::ptr::null_mut();
        // SAFETY: live graphics and path; the brush and path are freed once.
        unsafe {
            GdipCreateSolidFill(0xFF00_0000 | colour, &mut brush);
            GdipFillPath(self.g, brush, path);
            GdipDeleteBrush(brush);
            GdipDeletePath(path);
        }
    }

    pub fn outline(&self, x: f32, y: f32, w: f32, h: f32, r: f32, colour: u32) {
        let path = self.path(x, y, w, h, r);
        let mut pen: HANDLE = std::ptr::null_mut();
        // SAFETY: as in fill.
        unsafe {
            GdipCreatePen1(0xFF00_0000 | colour, self.k, 2, &mut pen);
            GdipDrawPath(self.g, pen, path);
            GdipDeletePen(pen);
            GdipDeletePath(path);
        }
    }

    pub fn tick_mark(&self, x: f32, y: f32, colour: u32) {
        let mut pen: HANDLE = std::ptr::null_mut();
        let k = self.k;
        // SAFETY: live graphics; the pen is freed once.
        unsafe {
            GdipCreatePen1(0xFF00_0000 | colour, 2.0 * k, 2, &mut pen);
            GdipDrawLine(self.g, pen, x * k, y * k, (x + 4.0) * k, (y + 4.0) * k);
            GdipDrawLine(
                self.g,
                pen,
                (x + 4.0) * k,
                (y + 4.0) * k,
                (x + 11.0) * k,
                (y - 4.0) * k,
            );
            GdipDeletePen(pen);
        }
    }

    /// A crisp, square, filled rectangle, snapped to whole screen pixels.
    pub fn block(&self, x: f32, y: f32, w: f32, h: f32, colour: u32) {
        let k = self.k;
        let (x0, y0) = ((x * k).round(), (y * k).round());
        let (x1, y1) = (((x + w) * k).round(), ((y + h) * k).round());
        let mut brush: HANDLE = std::ptr::null_mut();
        // SAFETY: live graphics; the brush is freed once.
        unsafe {
            GdipCreateSolidFill(0xFF00_0000 | colour, &mut brush);
            GdipFillRectangle(
                self.g,
                brush,
                x0,
                y0,
                (x1 - x0).max(1.0),
                (y1 - y0).max(1.0),
            );
            GdipDeleteBrush(brush);
        }
    }

    /// Like `block`, with the edges on whole pixels (no half-pixel softening): for a pattern of small dots.
    pub fn crisp(&self, x: f32, y: f32, w: f32, h: f32, colour: u32) {
        // SAFETY: live graphics; the mode is put back.
        unsafe {
            GdipSetPixelOffsetMode(self.g, 4);
        }
        self.block(x, y, w, h, colour);
        // SAFETY: as above.
        unsafe {
            GdipSetPixelOffsetMode(self.g, 0);
        }
    }

    /// One logical pixel of line, in whole screen pixels.
    fn hair(&self) -> f32 {
        (self.k.round().max(1.0)) / self.k
    }

    /// A square 1px frame, drawn inside the rectangle.
    pub fn frame(&self, x: f32, y: f32, w: f32, h: f32, colour: u32) {
        let t = self.hair();
        self.block(x, y, w, t, colour);
        self.block(x, y + h - t, w, t, colour);
        self.block(x, y, t, h, colour);
        self.block(x + w - t, y, t, h, colour);
    }

    pub fn rule(&self, x: f32, y: f32, w: f32, colour: u32) {
        self.block(x, y, w, self.hair(), colour);
    }

    /// How wide these words are when drawn, in logical pixels.
    pub fn measure(&self, words: &str, size: f32, face: Face) -> f32 {
        let (name, weight) = face_name(face);
        let name = wide(name);
        let units: Vec<u16> = words.encode_utf16().collect();
        let height = (size * self.k).round() as i32;
        let mut extent = [0i32; 2];
        let _alone = words_lock();
        // SAFETY: live DC; the font is selected, measured and deleted here.
        unsafe {
            let font = CreateFontW(
                -height,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                name.as_ptr(),
            );
            let old = SelectObject(self.dc, font);
            GetTextExtentPoint32W(self.dc, units.as_ptr(), units.len() as i32, &mut extent);
            SelectObject(self.dc, old);
            DeleteObject(font);
        }
        extent[0] as f32 / self.k
    }

    /// A frame with softly rounded corners, `t` logical pixels thick, drawn inside the rectangle.
    pub fn frame_round(&self, rect: (f32, f32, f32, f32), r: f32, t: f32, colour: u32) {
        let (x, y, w, h) = rect;
        let path = self.path(x + t / 2.0, y + t / 2.0, w - t, h - t, r);
        let mut pen: HANDLE = std::ptr::null_mut();
        // SAFETY: as in outline.
        unsafe {
            GdipCreatePen1(0xFF00_0000 | colour, t * self.k, 2, &mut pen);
            GdipDrawPath(self.g, pen, path);
            GdipDeletePen(pen);
            GdipDeletePath(path);
        }
    }

    /// A small solid triangle pointing down, centred on the point.
    pub fn tri_down(&self, cx: f32, cy: f32, half: f32, colour: u32) {
        let k = self.k;
        let mut path: HANDLE = std::ptr::null_mut();
        let mut brush: HANDLE = std::ptr::null_mut();
        // SAFETY: path and brush are created, used and freed here.
        unsafe {
            GdipCreatePath(0, &mut path);
            GdipAddPathLine(
                path,
                (cx - half) * k,
                (cy - half / 2.0) * k,
                (cx + half) * k,
                (cy - half / 2.0) * k,
            );
            GdipAddPathLine(
                path,
                (cx + half) * k,
                (cy - half / 2.0) * k,
                cx * k,
                (cy + half / 2.0) * k,
            );
            GdipClosePathFigure(path);
            GdipCreateSolidFill(0xFF00_0000 | colour, &mut brush);
            GdipFillPath(self.g, brush, path);
            GdipDeleteBrush(brush);
            GdipDeletePath(path);
        }
    }

    /// A circle outline centred on the point.
    pub fn ring(&self, cx: f32, cy: f32, r: f32, colour: u32) {
        let mut pen: HANDLE = std::ptr::null_mut();
        let k = self.k;
        // SAFETY: live graphics; the pen is freed once.
        unsafe {
            GdipCreatePen1(0xFF00_0000 | colour, 1.5 * k, 2, &mut pen);
            GdipDrawEllipse(
                self.g,
                pen,
                (cx - r) * k,
                (cy - r) * k,
                2.0 * r * k,
                2.0 * r * k,
            );
            GdipDeletePen(pen);
        }
    }

    /// A square frame `t` logical pixels thick, drawn inside the rectangle.
    pub fn frame_t(&self, x: f32, y: f32, w: f32, h: f32, t: f32, colour: u32) {
        self.block(x, y, w, t, colour);
        self.block(x, y + h - t, w, t, colour);
        self.block(x, y, t, h, colour);
        self.block(x + w - t, y, t, h, colour);
    }

    /// A straight line `thick` logical pixels wide.
    pub fn line(&self, from: (f32, f32), to: (f32, f32), thick: f32, colour: u32) {
        let mut pen: HANDLE = std::ptr::null_mut();
        let k = self.k;
        // SAFETY: live graphics; the pen is freed once.
        unsafe {
            GdipCreatePen1(0xFF00_0000 | colour, thick * k, 2, &mut pen);
            GdipDrawLine(self.g, pen, from.0 * k, from.1 * k, to.0 * k, to.1 * k);
            GdipDeletePen(pen);
        }
    }

    /// A cross centred on the point.
    pub fn cross(&self, cx: f32, cy: f32, half: f32, colour: u32) {
        let mut pen: HANDLE = std::ptr::null_mut();
        let k = self.k;
        // SAFETY: live graphics; the pen is freed once.
        unsafe {
            GdipCreatePen1(0xFF00_0000 | colour, 2.0 * k, 2, &mut pen);
            GdipDrawLine(
                self.g,
                pen,
                (cx - half) * k,
                (cy - half) * k,
                (cx + half) * k,
                (cy + half) * k,
            );
            GdipDrawLine(
                self.g,
                pen,
                (cx + half) * k,
                (cy - half) * k,
                (cx - half) * k,
                (cy + half) * k,
            );
            GdipDeletePen(pen);
        }
    }

    /// A right-pointing triangle with its left edge at x, centred on y.
    pub fn play(&self, x: f32, cy: f32, size: f32, colour: u32) {
        let k = self.k;
        let (h, top) = (size * k, (cy - size / 2.0) * k);
        let mut path: HANDLE = std::ptr::null_mut();
        let mut brush: HANDLE = std::ptr::null_mut();
        // SAFETY: path and brush are created, used and freed here.
        unsafe {
            GdipCreatePath(0, &mut path);
            GdipAddPathLine(path, x * k, top, x * k + h * 0.9, top + h / 2.0);
            GdipAddPathLine(path, x * k + h * 0.9, top + h / 2.0, x * k, top + h);
            GdipClosePathFigure(path);
            GdipCreateSolidFill(0xFF00_0000 | colour, &mut brush);
            GdipFillPath(self.g, brush, path);
            GdipDeleteBrush(brush);
            GdipDeletePath(path);
        }
    }

    /// Text centred on the point, or starting there when `left`.
    pub fn text(
        &self,
        at: (f32, f32),
        words: &str,
        size: f32,
        colour: u32,
        bold: bool,
        left: bool,
    ) {
        let face = if bold { Face::Bold } else { Face::Body };
        self.put(at, words, size, colour, face, if left { 0 } else { 6 });
    }

    /// Text in a chosen face, starting at the point.
    pub fn text_in(&self, at: (f32, f32), words: &str, size: f32, colour: u32, face: Face) {
        self.put(at, words, size, colour, face, 0);
    }

    /// Text in a chosen face, centred on the point.
    pub fn text_mid(&self, at: (f32, f32), words: &str, size: f32, colour: u32, face: Face) {
        self.put(at, words, size, colour, face, 6);
    }

    /// Text ending at the point.
    pub fn text_right(&self, at: (f32, f32), words: &str, size: f32, colour: u32) {
        self.put(at, words, size, colour, Face::Body, 2);
    }

    /// Text ending at the point, in a chosen face.
    pub fn text_right_in(&self, at: (f32, f32), words: &str, size: f32, colour: u32, face: Face) {
        self.put(at, words, size, colour, face, 2);
    }

    fn put(&self, at: (f32, f32), words: &str, size: f32, colour: u32, face: Face, align: u32) {
        if let Some(log) = &self.log {
            let width = self.measure(words, size, face);
            let x0 = match align {
                6 => at.0 - width / 2.0,
                2 => at.0 - width,
                _ => at.0,
            };
            log.borrow_mut().push(Drawn {
                words: words.to_string(),
                x0,
                x1: x0 + width,
                y: at.1,
                size,
            });
        }
        let (name, weight) = face_name(face);
        let name = wide(name);
        let units: Vec<u16> = words.encode_utf16().collect();
        let height = (size * self.k).round() as i32;
        let bgr = ((colour & 255) << 16) | (colour & 0xFF00) | (colour >> 16);
        let _alone = words_lock();
        // SAFETY: live DC; the font is selected, used and deleted here.
        unsafe {
            let font = CreateFontW(
                -height,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                name.as_ptr(),
            );
            let old = SelectObject(self.dc, font);
            SetBkMode(self.dc, 1);
            SetTextColor(self.dc, bgr);
            SetTextAlign(self.dc, align);
            let top = (at.1 * self.k) as i32 - (height as f32 * 0.66) as i32;
            TextOutW(
                self.dc,
                (at.0 * self.k) as i32,
                top,
                units.as_ptr(),
                units.len() as i32,
            );
            SelectObject(self.dc, old);
            DeleteObject(font);
        }
    }
}

/// Starts drawing support and returns the screen's scaling.  Call once, before the window.
pub fn start() -> f32 {
    // SAFETY: plain start-up calls with live out-parameters; the screen DC is released.
    unsafe {
        SetProcessDPIAware();
        refresh_motion();
        let mut token = 0usize;
        let input = StartupInput {
            version: 1,
            callback: std::ptr::null(),
            no_thread: 0,
            no_codecs: 0,
        };
        GdiplusStartup(&mut token, &input, std::ptr::null_mut());
        let screen = GetDC(std::ptr::null_mut());
        let scale = GetDeviceCaps(screen, 88).max(96) as f32 / 96.0;
        ReleaseDC(std::ptr::null_mut(), screen);
        scale
    }
}

impl Canvas {
    /// A canvas that draws on an off-screen bitmap and remembers every piece of text, so a test can check that
    /// nothing overlaps or runs out of the window.
    pub fn recording(w: i32, h: i32, k: f32) -> Canvas {
        // SAFETY: handles made here live as long as the test process; nothing is shared.
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let dc = CreateCompatibleDC(screen);
            let bitmap =
                CreateCompatibleBitmap(screen, (w as f32 * k) as i32, (h as f32 * k) as i32);
            SelectObject(dc, bitmap);
            ReleaseDC(std::ptr::null_mut(), screen);
            let mut g: HANDLE = std::ptr::null_mut();
            GdipCreateFromHDC(dc, &mut g);
            Canvas {
                g,
                dc,
                k,
                bitmap,
                log: Some(std::cell::RefCell::new(Vec::new())),
            }
        }
    }

    /// For tests: how many pixels in each row of a rectangle (physical pixels) differ from `background` (0xRRGGBB).
    pub fn ink_per_row(
        &self,
        rect: (i32, i32, i32, i32),
        size: (i32, i32),
        background: u32,
    ) -> Vec<usize> {
        extern "system" {
            fn GetDIBits(
                dc: HANDLE,
                bmp: HANDLE,
                start: u32,
                lines: u32,
                bits: *mut u8,
                info: *mut u32,
                usage: u32,
            ) -> i32;
        }
        let (w, h) = size;
        let mut header: [u32; 10] = [40, w as u32, (-h) as u32, (32 << 16) | 1, 0, 0, 0, 0, 0, 0];
        let mut data = vec![0u8; (w * h * 4) as usize];
        // SAFETY: a live bitmap made by `recording`, a buffer of exactly w*h*4 bytes and a 40-byte header.
        unsafe {
            GetDIBits(
                self.dc,
                self.bitmap,
                0,
                h as u32,
                data.as_mut_ptr(),
                header.as_mut_ptr(),
                0,
            );
        }
        let (r0, g0, b0) = (
            (background >> 16) as i32,
            ((background >> 8) & 255) as i32,
            (background & 255) as i32,
        );
        (rect.1..rect.1 + rect.3)
            .map(|y| {
                (rect.0..rect.0 + rect.2)
                    .filter(|&x| {
                        let i = ((y * w + x) * 4) as usize;
                        let diff = (i32::from(data[i + 2]) - r0).abs()
                            + (i32::from(data[i + 1]) - g0).abs()
                            + (i32::from(data[i]) - b0).abs();
                        diff > 90
                    })
                    .count()
            })
            .collect()
    }

    /// The text drawn so far (empty unless made by `recording`).
    pub fn texts(&self) -> Vec<Drawn> {
        self.log
            .as_ref()
            .map_or_else(Vec::new, |l| l.borrow().clone())
    }
}

/// Inside WM_PAINT: hands `draw` a canvas of `w` by `h` logical pixels, then shows it in one go.
pub fn paint(window: HANDLE, w: i32, h: i32, k: f32, draw: impl FnOnce(&Canvas)) {
    let mut ps = PAINTSTRUCT {
        dc: std::ptr::null_mut(),
        erase: 0,
        paint: RECT::default(),
        restore: 0,
        update: 0,
        reserved: [0; 32],
    };
    let (w, h) = ((w as f32 * k) as i32, (h as f32 * k) as i32);
    // SAFETY: every handle is created here, used, and freed once; drawing is double buffered.
    unsafe {
        let screen = BeginPaint(window, &mut ps);
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bitmap);
        let mut g: HANDLE = std::ptr::null_mut();
        GdipCreateFromHDC(dc, &mut g);
        GdipSetSmoothingMode(g, 4);
        draw(&Canvas {
            g,
            dc,
            k,
            log: None,
            bitmap: std::ptr::null_mut(),
        });
        GdipDeleteGraphics(g);
        BitBlt(screen, 0, 0, w, h, dc, 0, 0, 0x00CC_0020);
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        EndPaint(window, &ps);
    }
}

pub struct Shape<'a> {
    pub class: &'static str,
    pub title: &'a str,
    pub width: i32,
    pub height: i32,
    /// Without a Windows title bar, with rounded corners.
    pub bare: bool,
    /// Placed this many window-widths right of centre, so a second window sits beside the first.
    pub beside: i32,
    /// A task's window: shown without taking the keyboard, in this place along the right edge.
    pub tile: Option<i32>,
    /// Where the person last left one of these windows (top-left corner), on whichever screen: a task's window opens
    /// there, stacked below the others, instead of in its place along the right edge; the main window opens there too.
    pub at: Option<(i32, i32)>,
}

/// The part of a screen windows may use: left, top, right, bottom (the taskbar is not in it).
pub type Area = (i32, i32, i32, i32);

/// The usable part of the screen that holds `near` (or the closest one to it), else of the main screen.  The virtual
/// desktop may start left of or above the main screen, so the numbers can be negative.
pub fn work_area_near(near: Option<(i32, i32)>) -> Area {
    let (point, flags) = match near {
        Some((x, y)) => (POINT { x, y }, 2), // MONITOR_DEFAULTTONEAREST
        None => (POINT { x: 0, y: 0 }, 1),   // MONITOR_DEFAULTTOPRIMARY
    };
    let mut info = MONITORINFO {
        size: std::mem::size_of::<MONITORINFO>() as u32,
        monitor: RECT::default(),
        work: RECT::default(),
        flags: 0,
    };
    // SAFETY: a plain point and a live, correctly sized structure.
    let known = unsafe {
        let monitor = MonitorFromPoint(point, flags);
        !monitor.is_null() && GetMonitorInfoW(monitor, &mut info) != 0
    };
    if known && info.work.right > info.work.left && info.work.bottom > info.work.top {
        return (
            info.work.left,
            info.work.top,
            info.work.right,
            info.work.bottom,
        );
    }
    // SAFETY: plain calls with numbers only.
    unsafe { (0, 0, GetSystemMetrics(0), GetSystemMetrics(1)) }
}

/// A corner that keeps a window of this size wholly inside the area.
pub fn inside(area: Area, size: (i32, i32), (x, y): (i32, i32)) -> (i32, i32) {
    (
        x.clamp(area.0, (area.2 - size.0).max(area.0)),
        y.clamp(area.1, (area.3 - size.1).max(area.1)),
    )
}

/// Where a task window's top-left corner goes: below the spot the person last left one (the next to its left once the
/// column is full, then a little offset once the row is full too, so none ever hides another), else in its place along
/// the right edge.  Always inside the area of the screen it is on, wherever that screen is.
pub fn tile_position(
    place: i32,
    saved: Option<(i32, i32)>,
    size: (i32, i32),
    area: Area,
) -> (i32, i32) {
    let (width, height) = size;
    let (across_px, down_px) = (area.2 - area.0, area.3 - area.1);
    match saved {
        Some((sx, sy)) => {
            let rows = ((down_px - 40) / (height + 8)).max(1);
            let columns = (across_px / (width + 8)).max(1);
            let column = place / rows;
            let layer = column / columns;
            inside(
                area,
                size,
                (
                    sx - (column % columns) * (width + 8) - layer * 24,
                    sy + (place % rows) * (height + 8) + layer * 24,
                ),
            )
        }
        None => {
            let across = (across_px / (width + 8)).max(1);
            let slot = place % across;
            let layer = place / across;
            inside(
                area,
                size,
                (
                    area.2 - (slot + 1) * (width + 8),
                    area.1 + 40 + (layer % 8) * 60,
                ),
            )
        }
    }
}

/// The top-left corner of a window on the screen.
pub fn corner(window: HANDLE) -> Option<(i32, i32)> {
    let mut r = RECT::default();
    // SAFETY: our own live window and a live RECT.
    (unsafe { GetWindowRect(window, &mut r) } != 0).then_some((r.left, r.top))
}

/// Creates the window, centred, and runs its messages until it closes.
pub fn run(shape: &Shape, k: f32, handle: Proc) {
    let (class, title) = (wide(shape.class), wide(shape.title));
    // SAFETY: the class and title strings outlive the window, which lives until the loop ends.
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let window_class = WNDCLASSW {
            // No CS_DROPSHADOW: Windows already shades the window, and a second shadow looks like a ghost copy.
            style: 0,
            proc: handle,
            cls: 0,
            wnd: 0,
            instance,
            // The icon build.rs put in the file, under number 2.
            icon: LoadIconW(instance, 2),
            cursor: LoadCursorW(std::ptr::null_mut(), 32512),
            background: std::ptr::null_mut(),
            menu: std::ptr::null(),
            name: class.as_ptr(),
        };
        RegisterClassW(&window_class);
        let mut style: u32 = if shape.bare { 0x9002_0000 } else { 0x10CA_0000 };
        if shape.tile.is_some() {
            style &= !0x1000_0000; // not visible yet: shown below without activating
        }
        let mut r = RECT {
            left: 0,
            top: 0,
            right: (shape.width as f32 * k) as i32,
            bottom: (shape.height as f32 * k) as i32,
        };
        let (w, h) = (r.right, r.bottom);
        if !shape.bare {
            AdjustWindowRectEx(&mut r, style, 0, 0x0004_0000);
        }
        let (width, height) = (r.right - r.left, r.bottom - r.top);
        // On the screen the person last left it on, else the main one; never outside the usable part of that screen.
        let area = work_area_near(shape.at);
        let main = work_area_near(None);
        let centred = (
            (main.0 + main.2 - width) / 2 + shape.beside * (width + 8),
            (main.1 + main.3 - height) / 2,
        );
        let (x, y) = match (shape.tile, shape.at) {
            (Some(place), saved) => tile_position(place, saved, (width, height), area),
            (None, Some(saved)) if shape.beside == 0 => inside(area, (width, height), saved),
            (None, _) => inside(main, (width, height), centred),
        };
        let window = CreateWindowExW(
            0x0004_0000,
            class.as_ptr(),
            title.as_ptr(),
            style,
            x,
            y,
            width,
            height,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if window.is_null() {
            return;
        }
        if shape.bare {
            let round = (36.0 * k) as i32;
            SetWindowRgn(
                window,
                CreateRoundRectRgn(0, 0, w + 1, h + 1, round, round),
                1,
            );
        } else {
            // A title bar in the same theme.
            let on: i32 = i32::from(pal().dark);
            DwmSetWindowAttribute(window, 20, (&on as *const i32).cast(), 4);
        }
        if shape.tile.is_some() {
            ShowWindow(window, 4); // SW_SHOWNOACTIVATE
        }
        SetTimer(window, 1, 16, std::ptr::null());
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

pub fn close(window: HANDLE) {
    // SAFETY: our own live window.
    unsafe { DestroyWindow(window) };
}

/// Lets a window without a title bar be moved by dragging it.
pub fn drag(window: HANDLE) {
    // SAFETY: our own window; the standard drag-by-client-area messages.
    unsafe {
        ReleaseCapture();
        SendMessageW(window, 0x00A1, 2, 0);
    }
}

/// True when a window of this class and name is open; with `raise` it is also brought forward.
pub fn focus_quietly(class: &str, title: &str, raise: bool) -> bool {
    let (class, title) = (wide(class), wide(title));
    // SAFETY: a live, terminated string; the handle is only passed back to Windows.
    unsafe {
        let window = FindWindowW(class.as_ptr(), title.as_ptr());
        if window.is_null() {
            return false;
        }
        if raise {
            if IsIconic(window) != 0 {
                ShowWindow(window, 9);
            }
            SetForegroundWindow(window);
        }
        true
    }
}

/// How to recognise a window by its title.
pub enum Title<'a> {
    Exact(&'a str),
    /// The end of the title: a task window's title ends in a mark made from its key, which stays the same when the
    /// words before it change.
    Ends(&'a str),
}

struct Search<'a> {
    class: &'a str,
    title: &'a Title<'a>,
    found: HANDLE,
}

unsafe extern "system" fn each_window(w: HANDLE, lp: isize) -> i32 {
    // SAFETY: lp is the address of the Search that find_window keeps alive for the whole enumeration.
    let search = unsafe { &mut *(lp as *mut Search) };
    let mut class = [0u16; 128];
    // SAFETY: the buffer is live and its length is passed.
    let n = unsafe { GetClassNameW(w, class.as_mut_ptr(), 128) }.max(0) as usize;
    if String::from_utf16_lossy(&class[..n]) != search.class {
        return 1;
    }
    let mut text = [0u16; 512];
    // SAFETY: as above.
    let n = unsafe { GetWindowTextW(w, text.as_mut_ptr(), 512) }.max(0) as usize;
    let text = String::from_utf16_lossy(&text[..n]);
    let same = match search.title {
        Title::Exact(t) => text == *t,
        Title::Ends(t) => text.ends_with(t),
    };
    if same {
        search.found = w;
        return 0;
    }
    1
}

/// The open window of this class whose title matches.
pub fn find_window(class: &str, title: &Title) -> Option<HANDLE> {
    let mut search = Search {
        class,
        title,
        found: std::ptr::null_mut(),
    };
    // SAFETY: the callback only reads the Search passed to it, which outlives the call.
    unsafe { EnumWindows(each_window, &mut search as *mut Search as isize) };
    (!search.found.is_null()).then_some(search.found)
}

/// Brings the window to the front without taking the keyboard from what is being typed: it is put on top and
/// then let go again, never activated.  A window kept on top by its own button stays on top.
pub fn raise_quietly(class: &str, title: &Title) -> bool {
    let Some(window) = find_window(class, title) else {
        return false;
    };
    // SAFETY: a window handle just found; only its stacking order changes.
    unsafe {
        if IsIconic(window) != 0 {
            ShowWindow(window, 4); // restored without being activated
        }
        let above = GetWindowLongW(window, -20) & 0x0000_0008 != 0;
        let flags = 0x0001 | 0x0002 | 0x0010;
        SetWindowPos(window, -1, 0, 0, 0, 0, flags);
        if !above {
            SetWindowPos(window, -2, 0, 0, 0, 0, flags);
        }
    }
    true
}

/// Asks the window with this class and title to close, the same request its close box makes.
pub fn close_titled(class: &str, title: &Title) -> bool {
    let Some(window) = find_window(class, title) else {
        return false;
    };
    // SAFETY: a window handle just found; WM_CLOSE is a plain request.
    unsafe { IsWindow(window) != 0 && PostMessageW(window, 0x0010, 0, 0) != 0 }
}

/// The pointing hand, for something that can be clicked.
pub fn hand() {
    // SAFETY: a built-in cursor, loaded and set.
    unsafe { SetCursor(LoadCursorW(std::ptr::null_mut(), 32649)) };
}

/// Asks for one message (WM_MOUSELEAVE) when the mouse leaves the window.
pub fn watch_leave(window: HANDLE) {
    let mut event = TrackEvent {
        size: std::mem::size_of::<TrackEvent>() as u32,
        flags: 2,
        window,
        hover: 0,
    };
    // SAFETY: a live structure of the size it says.
    unsafe { TrackMouseEvent(&mut event) };
}

/// Closes every open window of this class (there can be several).
pub fn shut(class: &str) {
    let class = wide(class);
    // SAFETY: a live, terminated string; WM_CLOSE is a plain request.  It is posted, then given time: a hung window cannot hang us.
    unsafe {
        for _ in 0..20 {
            let window = FindWindowW(class.as_ptr(), std::ptr::null());
            if window.is_null() {
                break;
            }
            PostMessageW(window, 0x0010, 0, 0);
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    }
}

/// Keeps the window above the others, or lets it go behind them again.
pub fn stay_on_top(window: HANDLE, on: bool) {
    // SAFETY: our own live window; only its place in the stack changes.
    unsafe {
        SetWindowPos(
            window,
            if on { -1 } else { -2 },
            0,
            0,
            0,
            0,
            0x0001 | 0x0002 | 0x0010,
        )
    };
}

#[cfg(test)]
mod tests {
    use super::{inside, tile_position};

    #[test]
    fn a_task_window_opens_where_the_person_left_the_last_one() {
        let (size, screen) = ((300, 100), (0, 0, 1920, 1080));
        assert_eq!(
            tile_position(0, None, size, screen),
            (1612, 40),
            "first place along the right edge"
        );
        assert_eq!(tile_position(0, Some((500, 200)), size, screen), (500, 200));
        assert_eq!(
            tile_position(1, Some((500, 200)), size, screen),
            (500, 308),
            "the next one below it"
        );
        // A full column continues to its left, and nothing leaves the screen.
        let rows = (1080 - 40) / 108;
        assert_eq!(tile_position(rows, Some((500, 200)), size, screen).0, 192);
        assert_eq!(
            tile_position(0, Some((5000, 5000)), size, screen),
            (1620, 980)
        );
        assert_eq!(tile_position(0, Some((-300, -50)), size, screen), (0, 0));
    }

    /// Windows keeps the widths of a font's letters for the whole program, and while one thread fills them in another
    /// can read a "not known yet" as a width: "slow" was once 8,212 pixels wide.
    #[test]
    fn words_measured_on_many_threads_at_once_have_their_real_width() {
        let together = std::sync::Barrier::new(8);
        let wrong: Vec<String> = std::thread::scope(|all| {
            let threads: Vec<_> = (0..8)
                .map(|_| {
                    all.spawn(|| {
                        let c = super::Canvas::recording(10, 10, 1.0);
                        let mut wrong = vec![];
                        // A size nobody used yet is a font whose letters are not known yet.
                        for size in 20..420 {
                            for face in [super::Face::Bold, super::Face::Mono] {
                                let size = size as f32;
                                together.wait();
                                for words in ["main", "errors", "details", "slow"] {
                                    c.text_in((0.0, 0.0), words, size, 0, face);
                                }
                                for d in c.texts() {
                                    if d.x1 > d.size * d.words.len() as f32 {
                                        wrong.push(format!("{} {} at {}", d.words, d.x1, d.size));
                                    }
                                }
                                if let Some(log) = &c.log {
                                    log.borrow_mut().clear();
                                }
                            }
                        }
                        wrong
                    })
                })
                .collect();
            threads
                .into_iter()
                .flat_map(|t| t.join().unwrap_or_default())
                .collect()
        });
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn a_second_monitor_keeps_its_windows_even_left_of_or_above_the_main_one() {
        let size = (300, 100);
        // A monitor to the left of the main screen: its numbers are negative.
        let left = (-1920, 0, 0, 1080);
        assert_eq!(tile_position(0, Some((-800, 200)), size, left), (-800, 200));
        assert_eq!(tile_position(1, Some((-800, 200)), size, left), (-800, 308));
        // Past its edges, back onto that monitor and not onto the main one.
        assert_eq!(inside(left, size, (50, 50)), (-300, 50));
        assert_eq!(inside(left, size, (-5000, 5000)), (-1920, 980));
        // A monitor above the main one, and one to its right.
        assert_eq!(inside((0, -1080, 1920, 0), size, (100, -50)), (100, -100));
        assert_eq!(inside((1920, 0, 3840, 1080), size, (2000, 10)), (2000, 10));
        // Nothing saved: along the right edge of the area given, wherever it is.
        assert_eq!(
            tile_position(0, None, size, (1920, 0, 3840, 1080)),
            (3532, 40)
        );
    }

    #[test]
    fn on_a_small_screen_windows_do_not_hide_each_other() {
        // A screen that holds one window in a column and four in a row: the stack continues to the left, then offsets.
        let size = (300, 100);
        let small = (0, 0, 1280, 150);
        let spots: Vec<_> = (0..8)
            .map(|place| tile_position(place, Some((900, 20)), size, small))
            .collect();
        for (i, a) in spots.iter().enumerate() {
            assert!(
                a.0 >= 0 && a.0 + 300 <= 1280 && a.1 >= 0 && a.1 + 100 <= 150,
                "{a:?} is off the screen"
            );
            for b in &spots[i + 1..] {
                assert!(a != b, "two windows share {a:?}");
            }
        }
        // The main-screen default also gives every place its own spot, even past the bottom of the area.
        let all: Vec<_> = (0..12)
            .map(|place| tile_position(place, None, size, (0, 0, 1920, 1080)))
            .collect();
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert!(a != b, "two windows share {a:?}");
            }
        }
    }
}
