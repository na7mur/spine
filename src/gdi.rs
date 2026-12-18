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
}
#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const StartupInput, output: *mut c_void) -> i32;
    fn GdipCreateFromHDC(dc: HANDLE, g: *mut HANDLE) -> i32;
    fn GdipDeleteGraphics(g: HANDLE) -> i32;
    fn GdipSetSmoothingMode(g: HANDLE, mode: i32) -> i32;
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

pub const BG: u32 = 0x0F1115;
pub const CARD: u32 = 0x181B22;
pub const LINE: u32 = 0x2A2F3A;
pub const TEXT: u32 = 0xE8EAF0;
pub const DIM: u32 = 0x8B93A7;
pub const TRACK: u32 = 0x21252F;
pub const BLUE: u32 = 0x5B8CFF;
pub const GREEN: u32 = 0x43C27A;
pub const AMBER: u32 = 0xF0B64A;
pub const RED: u32 = 0xFF5D6C;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Draws in logical pixels; `k` is the screen's scaling.
pub struct Canvas {
    g: HANDLE,
    dc: HANDLE,
    k: f32,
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
        self.put(at, words, size, colour, bold, if left { 0 } else { 6 });
    }

    /// Text ending at the point.
    pub fn text_right(&self, at: (f32, f32), words: &str, size: f32, colour: u32) {
        self.put(at, words, size, colour, false, 2);
    }

    fn put(&self, at: (f32, f32), words: &str, size: f32, colour: u32, bold: bool, align: u32) {
        let face = wide("Segoe UI");
        let units: Vec<u16> = words.encode_utf16().collect();
        let height = (size * self.k) as i32;
        let bgr = ((colour & 255) << 16) | (colour & 0xFF00) | (colour >> 16);
        // SAFETY: live DC; the font is selected, used and deleted here.
        unsafe {
            let weight = if bold { 700 } else { 400 };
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
                face.as_ptr(),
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
        draw(&Canvas { g, dc, k });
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
    /// Where the person last left one of these windows (top-left corner): a task's window opens there, stacked below
    /// the others, instead of in its place along the right edge.
    pub at: Option<(i32, i32)>,
}

/// Where a task window's top-left corner goes: below the spot the person last left one (the next to its left once the
/// column is full), else in its place along the right edge.  Always on the screen.
pub fn tile_position(
    place: i32,
    saved: Option<(i32, i32)>,
    size: (i32, i32),
    screen: (i32, i32),
) -> (i32, i32) {
    let ((width, height), (screen_w, screen_h)) = (size, screen);
    match saved {
        Some((sx, sy)) => {
            let rows = ((screen_h - 40) / (height + 8)).max(1);
            (
                (sx - (place / rows) * (width + 8)).clamp(0, (screen_w - width).max(0)),
                (sy + (place % rows) * (height + 8)).clamp(0, (screen_h - height).max(0)),
            )
        }
        None => {
            let across = (screen_w / (width + 8)).max(1);
            (
                (screen_w - (place % across + 1) * (width + 8)).max(0),
                40 + (place / across) * 60,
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
        let (x, y) = (
            (GetSystemMetrics(0) - width) / 2,
            ((GetSystemMetrics(1) - height) / 2).max(0),
        );
        // Beside the first window, but never off the screen.
        let x = (x + shape.beside * (width + 8))
            .min(GetSystemMetrics(0) - width)
            .max(0);
        let (screen_w, screen_h) = (GetSystemMetrics(0), GetSystemMetrics(1));
        let (x, y) = match shape.tile {
            Some(place) => tile_position(place, shape.at, (width, height), (screen_w, screen_h)),
            None => (x, y),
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
            // A dark title bar, to match.
            let on: i32 = 1;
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
    use super::tile_position;

    #[test]
    fn a_task_window_opens_where_the_person_left_the_last_one() {
        let (size, screen) = ((300, 100), (1920, 1080));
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
}
