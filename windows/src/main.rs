//! zenDraw für Windows: schlanke Bildschirm-Annotations-App.
//!
//! Aufbau wie die Mac-Version: je Monitor eine durchsichtige Zeichenebene,
//! eine schwebende Werkzeugleiste, ein Symbol im Infobereich, globale Tastenkürzel.
//! Nur Win32 und tiny-skia, keine Laufzeitumgebung.

#![windows_subsystem = "windows"]

#[cfg(not(windows))]
compile_error!("zenDraw für Windows lässt sich nur für Windows bauen: cargo build --target x86_64-pc-windows-msvc");

mod gfx;
mod model;
mod overlay;
mod palette;

use gfx::wide;
use model::Tool;
use overlay::Overlay;
use palette::{Btn, Hit, Palette, State};
use std::cell::{Cell, RefCell};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};
use tiny_skia::Point;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcess};
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const COLORS: [[u8; 3]; 6] = [
    [0xE5, 0x48, 0x4D], // Rot
    [0x34, 0x78, 0xF6], // Blau
    [0x5C, 0xC1, 0x5A], // Grün
    [0xF5, 0xC5, 0x42], // Gelb
    [0x14, 0x14, 0x14], // Schwarz
    [0xB0, 0x89, 0x5A], // Tabak, die zenDraw-Markenfarbe
];

const VERSION: &str = env!("CARGO_PKG_VERSION");
const WEBSITE: &str = "https://www.denisbitter.de";
const WM_TRAY: u32 = WM_APP + 1;
const WM_MOUSELEAVE: u32 = 0x02A3;
const HK_TOGGLE: i32 = 1;
const HK_CLEAR: i32 = 2;

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

struct App {
    hinst: HINSTANCE,
    main: HWND,
    icon: HICON,
    overlays: Vec<Overlay>,
    palette: Palette,
    palette_visible: bool,
    drawing: bool,
    tool: Tool,
    color: usize,
    levels: [usize; 7],
    active: usize,
    previous: HWND,
    hotkeys_ok: bool,
}

/// Arbeiten, die erst laufen dürfen, wenn der App-Zustand nicht mehr ausgeliehen ist
/// (Fenster aktivieren, modale Dialoge): Windows ruft dabei sofort wieder unsere Fensterfunktionen auf.
enum Post {
    Focus(HWND),
    Raise,
    Move(HWND, i32, i32),
    About,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static QUEUE: RefCell<Vec<Post>> = const { RefCell::new(Vec::new()) };
    static PALETTE_HWND: Cell<HWND> = const { Cell::new(null_mut()) };
}

fn post(p: Post) {
    QUEUE.with(|q| q.borrow_mut().push(p));
}

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    let r = APP.with(|a| {
        let mut g = a.try_borrow_mut().ok()?;
        g.as_mut().map(f)
    });
    if APP.with(|a| a.try_borrow_mut().is_ok()) {
        loop {
            let next = QUEUE.with(|q| {
                let mut q = q.borrow_mut();
                (!q.is_empty()).then(|| q.remove(0))
            });
            match next {
                Some(p) => run(p),
                None => break,
            }
        }
    }
    r
}

fn run(p: Post) {
    unsafe {
        match p {
            Post::Focus(h) => {
                if IsWindow(h) != 0 {
                    SetForegroundWindow(h);
                }
                raise_palette();
            }
            Post::Raise => raise_palette(),
            Post::Move(h, x, y) => {
                SetWindowPos(h, null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            Post::About => about(),
        }
    }
}

fn raise_palette() {
    let h = PALETTE_HWND.with(|c| c.get());
    if !h.is_null() {
        unsafe {
            SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

fn cursor() -> (i32, i32) {
    let mut p = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

fn key_down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(vk as i32) < 0 }
}

impl App {
    fn state(&self) -> State {
        State { drawing: self.drawing, tool: self.tool, color: self.color, level: self.levels[self.tool.index()] }
    }

    fn redraw_palette(&mut self) {
        let st = self.state();
        self.palette.render(&st);
    }

    fn find(&self, hwnd: HWND) -> Option<usize> {
        self.overlays.iter().position(|o| o.hwnd == hwnd)
    }

    fn set_drawing(&mut self, on: bool) {
        let was = self.drawing;
        self.drawing = on;
        for o in &mut self.overlays {
            o.cancel();
            set_click_through(o.hwnd, !on);
            o.set_frame(on);
        }
        if on && !was {
            // Fenster merken, das vorher vorne war, damit Esc dorthin zurückkehrt
            self.previous = unsafe { GetForegroundWindow() };
            let (cx, cy) = cursor();
            let i = self.overlays.iter().position(|o| o.contains(cx, cy)).unwrap_or(self.active);
            if let Some(o) = self.overlays.get(i) {
                self.active = i;
                post(Post::Focus(o.hwnd));
            }
        } else if !on && was {
            let own = self.overlays.iter().any(|o| o.hwnd == self.previous);
            if !self.previous.is_null() && !own {
                post(Post::Focus(self.previous));
            }
        }
        self.redraw_palette();
    }

    fn set_tool(&mut self, t: Tool) {
        self.tool = t;
        self.redraw_palette();
    }

    fn set_level(&mut self, i: usize) {
        self.levels[self.tool.index()] = i.min(3);
        self.redraw_palette();
    }

    fn set_color(&mut self, i: usize) {
        if i < COLORS.len() {
            self.color = i;
            self.redraw_palette();
        }
    }

    fn undo(&mut self) {
        if let Some(o) = self.overlays.get_mut(self.active) {
            o.undo();
        }
    }

    fn redo(&mut self) {
        if let Some(o) = self.overlays.get_mut(self.active) {
            o.redo();
        }
    }

    fn clear_all(&mut self) {
        for o in &mut self.overlays {
            o.clear();
        }
    }

    fn toggle_palette(&mut self) {
        self.palette_visible = !self.palette_visible;
        unsafe {
            ShowWindow(self.palette.hwnd, if self.palette_visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }

    // ---- Zeichenebene ----

    fn mouse_down(&mut self, hwnd: HWND, p: Point) {
        if !self.drawing {
            return;
        }
        let Some(i) = self.find(hwnd) else { return };
        self.active = i;
        let o = &mut self.overlays[i];
        let width = self.tool.widths()[self.levels[self.tool.index()]] * o.scale;
        let c = COLORS[self.color];
        o.down(self.tool, p, width, [c[0], c[1], c[2], self.tool.alpha()], key_down(VK_SHIFT));
    }

    fn mouse_move(&mut self, hwnd: HWND, p: Point) {
        if let Some(i) = self.find(hwnd) {
            self.overlays[i].moved(p, key_down(VK_SHIFT));
        }
    }

    fn mouse_up(&mut self, hwnd: HWND) {
        if let Some(i) = self.find(hwnd) {
            self.overlays[i].up();
        }
    }

    fn key(&mut self, vk: VIRTUAL_KEY) {
        if key_down(VK_CONTROL) {
            match vk {
                0x5A if key_down(VK_SHIFT) => self.redo(), // Strg+Umschalt+Z
                0x5A => self.undo(),                       // Strg+Z
                0x59 => self.redo(),                       // Strg+Y
                _ => {}
            }
            return;
        }
        match vk {
            VK_ESCAPE => self.set_drawing(false),
            0x43 => self.clear_all(), // C
            0x31..=0x36 => self.set_color((vk - 0x31) as usize),
            VK_NUMPAD1..=VK_NUMPAD6 => self.set_color((vk - VK_NUMPAD1) as usize),
            VK_OEM_PLUS | VK_ADD => {
                let l = self.levels[self.tool.index()];
                self.set_level(l + 1);
            }
            VK_OEM_MINUS | VK_SUBTRACT => {
                let l = self.levels[self.tool.index()];
                self.set_level(l.saturating_sub(1));
            }
            _ => {
                if let Some(t) = Tool::from_key(vk) {
                    self.set_tool(t);
                }
            }
        }
    }

    fn palette_click(&mut self, b: Btn) {
        match b {
            Btn::Mode(d) => self.set_drawing(d),
            Btn::Tool(t) => {
                self.set_tool(t);
                if !self.drawing {
                    self.set_drawing(true);
                }
            }
            Btn::Width(i) => self.set_level(i),
            Btn::Color(i) => self.set_color(i),
            Btn::Undo => self.undo(),
            Btn::Redo => self.redo(),
            Btn::Clear => self.clear_all(),
            Btn::Info => post(Post::About),
        }
    }

    fn rebuild_overlays(&mut self) {
        self.overlays.clear(); // schließt die alten Fenster
        self.overlays = unsafe { create_overlays(self.hinst) };
        self.active = 0;
        let on = self.drawing;
        self.drawing = false;
        if on {
            self.set_drawing(true);
        }
        post(Post::Raise);
    }
}

fn set_click_through(hwnd: HWND, on: bool) {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let new = if on { ex | WS_EX_TRANSPARENT } else { ex & !WS_EX_TRANSPARENT };
        if new != ex {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new as isize);
        }
    }
}

// ---- Fensterfunktionen ----

fn local(lp: LPARAM) -> (i32, i32) {
    ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32)
}

unsafe extern "system" fn overlay_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pt = || {
        let (x, y) = local(lp);
        Point::from_xy(x as f32, y as f32)
    };
    match msg {
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            with_app(|a| a.mouse_down(hwnd, pt()));
            0
        }
        WM_MOUSEMOVE => {
            with_app(|a| a.mouse_move(hwnd, pt()));
            0
        }
        WM_LBUTTONUP => {
            ReleaseCapture();
            with_app(|a| a.mouse_up(hwnd));
            0
        }
        WM_KEYDOWN => {
            with_app(|a| a.key(wp as VIRTUAL_KEY));
            0
        }
        WM_SETCURSOR if (lp & 0xFFFF) as u32 == HTCLIENT => {
            SetCursor(LoadCursorW(null_mut(), IDC_CROSS));
            1
        }
        WM_ACTIVATE => {
            if wp & 0xFFFF != 0 {
                raise_palette(); // Zeichenebene darf die Leiste nicht verdecken
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn palette_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            let c = cursor();
            with_app(|a| a.palette.press(local(lp), c));
            0
        }
        WM_MOUSEMOVE => {
            let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            TrackMouseEvent(&mut tme);
            let c = cursor();
            with_app(|a| {
                if a.palette.pressing() {
                    if let Some((x, y)) = a.palette.drag_to(c) {
                        post(Post::Move(a.palette.hwnd, x, y));
                    }
                } else if a.palette.set_hover(Some(local(lp))) {
                    a.redraw_palette();
                }
            });
            0
        }
        WM_MOUSELEAVE => {
            with_app(|a| {
                if a.palette.set_hover(None) {
                    a.redraw_palette();
                }
            });
            0
        }
        WM_LBUTTONUP => {
            ReleaseCapture();
            with_app(|a| match a.palette.release(local(lp)) {
                Some(Hit::Tab) => {
                    a.palette.collapsed = !a.palette.collapsed;
                    a.redraw_palette();
                }
                Some(Hit::Button(b)) => a.palette_click(b),
                _ => {}
            });
            0
        }
        WM_DPICHANGED => {
            let dpi = (wp & 0xFFFF) as f32;
            let r = *(lp as *const RECT);
            with_app(|a| {
                a.palette.set_scale(dpi / 96.0);
                a.palette.x = r.left;
                a.palette.y = r.top;
                a.redraw_palette();
            });
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            with_app(|a| match wp as i32 {
                HK_TOGGLE => a.set_drawing(!a.drawing),
                HK_CLEAR => a.clear_all(),
                _ => {}
            });
            0
        }
        WM_TRAY => {
            let ev = (lp & 0xFFFF) as u32;
            if ev == WM_RBUTTONUP || ev == WM_LBUTTONUP {
                tray_menu(hwnd);
            }
            0
        }
        WM_DISPLAYCHANGE => {
            with_app(|a| a.rebuild_overlays());
            0
        }
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            // Explorer neu gestartet: Symbol wieder anlegen
            with_app(|a| tray(a.main, a.icon, NIM_ADD, a.hotkeys_ok));
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// ---- Infobereich, Menü, Über ----

fn tray(hwnd: HWND, icon: HICON, action: NOTIFY_ICON_MESSAGE, hotkeys_ok: bool) {
    unsafe {
        let mut nid: NOTIFYICONDATAW = zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = icon;
        let tip = if hotkeys_ok { "zenDraw · Strg+Umschalt+D zeichnen" } else { "zenDraw · Tastenkürzel belegt, Leiste nutzen" };
        for (i, c) in tip.encode_utf16().take(127).enumerate() {
            nid.szTip[i] = c;
        }
        Shell_NotifyIconW(action, &nid);
    }
}

fn tray_menu(hwnd: HWND) {
    let Some((drawing, visible)) = with_app(|a| (a.drawing, a.palette_visible)) else { return };
    unsafe {
        let menu = CreatePopupMenu();
        let item = |id: usize, text: &str, checked: bool| {
            let flags = MF_STRING | if checked { MF_CHECKED } else { 0 };
            AppendMenuW(menu, flags, id, wide(text).as_ptr());
        };
        item(10, "Zeichnen\tStrg+Umschalt+D", drawing);
        item(11, "Rückgängig\tStrg+Z", false);
        item(12, "Alles löschen\tStrg+Umschalt+K", false);
        item(13, "Werkzeugleiste", visible);
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        item(14, "Über zenDraw", false);
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        item(15, "zenDraw beenden", false);
        let (x, y) = cursor();
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, x, y, 0, hwnd, null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        match cmd {
            10 => {
                with_app(|a| a.set_drawing(!a.drawing));
            }
            11 => {
                with_app(|a| a.undo());
            }
            12 => {
                with_app(|a| a.clear_all());
            }
            13 => {
                with_app(|a| a.toggle_palette());
            }
            14 => about(),
            15 => quit(),
            _ => {}
        }
    }
}

fn memory_mb() -> f64 {
    unsafe {
        let mut pmc: PROCESS_MEMORY_COUNTERS_EX = zeroed();
        pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS, pmc.cb);
        pmc.PrivateUsage as f64 / 1_048_576.0
    }
}

fn about() {
    with_app(|a| {
        if a.drawing {
            a.set_drawing(false);
        }
    });
    let text = format!(
        "zenDraw {VERSION} · Windows · nativ mit Rust\n\n\
         ZEN GEDANKE  Ein Strich zeigt mehr als tausend Folien.\n\n\
         Zeichnen, markieren und zeigen – direkt auf dem Bildschirm, über jeder App.\n\n\
         Speicher gerade: {:.0} MB\n\n\
         Coding und Orchestriert by Denis Bitter\n\
         www.denisbitter.de\n\n\
         © 2026 zenDraw\n\n\
         Webseite jetzt öffnen?",
        memory_mb()
    );
    unsafe {
        let r = MessageBoxW(
            null_mut(),
            wide(&text).as_ptr(),
            wide("Über zenDraw").as_ptr(),
            MB_YESNO | MB_ICONINFORMATION | MB_TOPMOST | MB_SETFOREGROUND,
        );
        if r == IDYES {
            ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(WEBSITE).as_ptr(), null(), null(), SW_SHOWNORMAL);
        }
    }
}

fn quit() {
    let app = APP.with(|a| a.borrow_mut().take());
    if let Some(app) = app {
        unsafe {
            tray(app.main, app.icon, NIM_DELETE, true);
            UnregisterHotKey(app.main, HK_TOGGLE);
            UnregisterHotKey(app.main, HK_CLEAR);
            let (pal, main) = (app.palette.hwnd, app.main);
            drop(app); // schließt die Zeichenebenen
            DestroyWindow(pal);
            DestroyWindow(main);
        }
    }
    unsafe { PostQuitMessage(0) };
}

// ---- Start ----

unsafe extern "system" fn monitor_cb(_: HMONITOR, _: HDC, r: *mut RECT, data: LPARAM) -> BOOL {
    let v = &mut *(data as *mut Vec<RECT>);
    v.push(*r);
    1
}

unsafe fn create_overlays(hinst: HINSTANCE) -> Vec<Overlay> {
    let mut rects: Vec<RECT> = Vec::new();
    EnumDisplayMonitors(null_mut(), null(), Some(monitor_cb), &mut rects as *mut _ as LPARAM);
    let class = wide("zenDraw.Zeichenebene");
    let title = wide("zenDraw");
    rects
        .iter()
        .map(|r| {
            let (x, y, w, h) = (r.left, r.top, r.right - r.left, r.bottom - r.top);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT,
                class.as_ptr(), title.as_ptr(), WS_POPUP,
                x, y, w, h, null_mut(), null_mut(), hinst, null(),
            );
            let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
            let o = Overlay::new(hwnd, x, y, w, h, scale);
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            o
        })
        .collect()
}

unsafe fn register(hinst: HINSTANCE, name: &str, proc: WNDPROC, icon: HICON) {
    let n = wide(name);
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: proc,
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: icon,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: n.as_ptr(),
        hIconSm: icon,
    };
    RegisterClassExW(&wc);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--snapshot") {
        let dir = args.get(i + 1).cloned().unwrap_or_else(|| "snapshots".into());
        snapshot(std::path::Path::new(&dir));
        return;
    }

    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        // Nur eine zenDraw-Instanz gleichzeitig
        let _mutex = CreateMutexW(null(), 1, wide("Local\\zenDraw.einmal").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }

        let hinst = GetModuleHandleW(null());
        let icon = gfx::app_icon(GetSystemMetrics(SM_CXSMICON).max(16));
        register(hinst, "zenDraw.Haupt", Some(main_proc), icon);
        register(hinst, "zenDraw.Zeichenebene", Some(overlay_proc), icon);
        register(hinst, "zenDraw.Leiste", Some(palette_proc), icon);
        TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Ordering::Relaxed);

        let title = wide("zenDraw");
        let main = CreateWindowExW(0, wide("zenDraw.Haupt").as_ptr(), title.as_ptr(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), hinst, null());

        let mods = MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
        let hotkeys_ok = RegisterHotKey(main, HK_TOGGLE, mods, 0x44 /* D */) != 0;
        RegisterHotKey(main, HK_CLEAR, mods, 0x4B /* K */);
        tray(main, icon, NIM_ADD, hotkeys_ok);

        // Werkzeugleiste: rechts auf dem Hauptbildschirm, senkrecht mittig
        let pal_hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            wide("zenDraw.Leiste").as_ptr(), title.as_ptr(), WS_POPUP,
            0, 0, 1, 1, null_mut(), null_mut(), hinst, null(),
        );
        PALETTE_HWND.with(|c| c.set(pal_hwnd));
        let scale = GetDpiForWindow(pal_hwnd).max(96) as f32 / 96.0;
        let mut palette = Palette::new(pal_hwnd, scale);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY), &mut mi);
        let (w, h) = palette.size();
        let work = mi.rcWork;
        palette.x = work.right - w - (24.0 * scale) as i32;
        palette.y = work.top + ((work.bottom - work.top - h) / 2).max(0);

        let overlays = create_overlays(hinst);
        APP.with(|a| {
            *a.borrow_mut() = Some(App {
                hinst, main, icon, overlays, palette,
                palette_visible: true,
                drawing: false,
                tool: Tool::Pen,
                color: 0,
                levels: [1, 1, 1, 1, 1, 1, 1],
                active: 0,
                previous: null_mut(),
                hotkeys_ok,
            })
        });

        // ZENDRAW_DEMO=300 legt Test-Striche an (zum Messen des Speichers)
        let demo: usize = std::env::var("ZENDRAW_DEMO").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        with_app(|a| {
            a.redraw_palette();
            if demo > 0 {
                add_demo(a, demo);
            }
        });
        ShowWindow(pal_hwnd, SW_SHOWNOACTIVATE);

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn add_demo(a: &mut App, n: usize) {
    let Some(o) = a.overlays.first_mut() else { return };
    let mut seed = 7u32;
    let mut rnd = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / 16_777_216.0
    };
    for k in 0..n {
        let (x0, y0) = (rnd() * o.w as f32 * 0.8, rnd() * o.h as f32 * 0.9);
        let pts = (0..60).map(|i| Point::from_xy(x0 + i as f32 * 4.0, y0 + (i as f32 * 0.3).sin() * 20.0)).collect();
        let c = COLORS[k % COLORS.len()];
        o.add_demo(pts, 4.0 * o.scale, [c[0], c[1], c[2], 255]);
    }
    o.render_all();
}

/// `zenDraw.exe --snapshot <ordner>`: Werkzeugleiste und eine Probezeichnung als BMP, ohne Fenster.
fn snapshot(dir: &std::path::Path) {
    use tiny_skia::{Pixmap, Transform};
    let _ = std::fs::create_dir_all(dir);
    let bg = [0xF4, 0xF4, 0xF2];
    let mut pal = Palette::new(null_mut(), 2.0);
    let shots = [
        ("werkzeugleiste.bmp", State { drawing: false, tool: Tool::Pen, color: 0, level: 1 }, false),
        ("werkzeugleiste-zeichnen.bmp", State { drawing: true, tool: Tool::Highlighter, color: 3, level: 2 }, false),
        ("werkzeugleiste-eingeklappt.bmp", State { drawing: false, tool: Tool::Pen, color: 0, level: 1 }, true),
    ];
    for (name, st, collapsed) in shots {
        pal.collapsed = collapsed;
        let pix = pal.draw(&st);
        let _ = gfx::save_bmp(&dir.join(name), &pix, bg);
    }

    // Probezeichnung mit allen Werkzeugen
    let Some(mut pix) = Pixmap::new(900, 420) else { return };
    let t = Transform::identity();
    let c = |i: usize, a: u8| {
        let k = COLORS[i];
        ([k[0], k[1], k[2]], a)
    };
    let pts: Vec<Point> = (0..80).map(|i| Point::from_xy(40.0 + i as f32 * 4.0, 120.0 + (i as f32 * 0.15).sin() * 50.0)).collect();
    if let Some(p) = model::freehand_path(&pts) {
        let (k, a) = c(0, 255);
        gfx::stroke(&mut pix, &p, 6.0, k, a, t);
    }
    let hl: Vec<Point> = (0..60).map(|i| Point::from_xy(60.0 + i as f32 * 5.0, 260.0)).collect();
    if let Some(p) = model::freehand_path(&hl) {
        let (k, a) = c(3, Tool::Highlighter.alpha());
        gfx::stroke(&mut pix, &p, 28.0, k, a, t);
    }
    let shapes = [
        (Tool::Arrow, (420.0, 340.0), (560.0, 80.0), 1),
        (Tool::Rect, (600.0, 60.0), (840.0, 180.0), 2),
        (Tool::Ellipse, (600.0, 220.0), (840.0, 380.0), 4),
        (Tool::Line, (60.0, 360.0), (380.0, 360.0), 1),
    ];
    for (tool, a, b, ci) in shapes {
        if let Some((p, _)) = model::shape(tool, Point::from_xy(a.0, a.1), Point::from_xy(b.0, b.1), 5.0, false) {
            let (k, al) = c(ci, 255);
            gfx::stroke(&mut pix, &p, 5.0, k, al, t);
        }
    }
    let _ = gfx::save_bmp(&dir.join("zeichnung.bmp"), &pix, [0xFF, 0xFF, 0xFF]);
}
