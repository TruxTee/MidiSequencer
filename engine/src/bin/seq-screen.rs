//! Screen emulator (Windows): shows the engine's text screen the way the planned Pi monitor
//! will, in a window of its own. Keys go to the engine as with seq-remote.
//! The Pi console uses a 12 x 24 font, so the panel holds (width / 12) x (height / 24) cells
//! and the engine's 85 x 32 screen fills it. Two views, switched with Ctrl+R: the
//! panel's pixels one to one, or the panel at its physical size on this PC screen.
//! Ctrl+Q quits.
//! Usage: seq-screen [host[:port]] [--res 1024x768] [--diag 9.7] [--pc-diag 14] [--real]

#[cfg(windows)]
mod win {
    use seq_engine::keys::{KeyEvent, KeyKind};
    use seq_engine::screen::{COLS as W, H};
    use seq_engine::term::{real_size, Term};
    use std::ffi::c_void;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    type Handle = *mut c_void;
    type WndProc = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;

    const CELL_W: u32 = 12;
    const CELL_H: u32 = 24;
    const WM_DESTROY: u32 = 0x0002;
    const WM_PAINT: u32 = 0x000F;
    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_KEYDOWN: u32 = 0x0100;
    const WM_KEYUP: u32 = 0x0101;
    const WM_SYSKEYDOWN: u32 = 0x0104;
    const WM_SYSKEYUP: u32 = 0x0105;
    const WM_APP_FRAME: u32 = 0x8000;
    const WM_APP_CLOSED: u32 = 0x8001;
    const STYLE: u32 = 0x00C0_0000 | 0x0008_0000 | 0x0002_0000; // caption, system menu, minimise
    const CW_USEDEFAULT: i32 = 0x8000_0000u32 as i32;
    const VK_CONTROL: i32 = 0x11;
    const SCAN_Q: u16 = 16;
    const SCAN_R: u16 = 19;
    /// The Linux console's 16 colours.
    const PALETTE: [(u8, u8, u8); 16] = [
        (0, 0, 0),
        (170, 0, 0),
        (0, 170, 0),
        (170, 85, 0),
        (0, 0, 170),
        (170, 0, 170),
        (0, 170, 170),
        (170, 170, 170),
        (85, 85, 85),
        (255, 85, 85),
        (85, 255, 85),
        (255, 255, 85),
        (85, 85, 255),
        (255, 85, 255),
        (85, 255, 255),
        (255, 255, 255),
    ];

    #[repr(C)]
    struct WndClass {
        style: u32,
        proc_: WndProc,
        cls_extra: i32,
        wnd_extra: i32,
        instance: Handle,
        icon: Handle,
        cursor: Handle,
        background: Handle,
        menu_name: *const u16,
        class_name: *const u16,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: Handle,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
        private: u32,
    }

    #[repr(C)]
    struct PaintStruct {
        hdc: Handle,
        erase: i32,
        paint: Rect,
        restore: i32,
        inc_update: i32,
        reserved: [u8; 32],
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetProcessDpiAwarenessContext(ctx: isize) -> i32;
        fn RegisterClassW(c: *const WndClass) -> u16;
        fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Handle, menu: Handle, inst: Handle, param: *mut c_void) -> Handle;
        fn DefWindowProcW(h: Handle, m: u32, w: usize, l: isize) -> isize;
        fn GetMessageW(m: *mut Msg, h: Handle, a: u32, b: u32) -> i32;
        fn DispatchMessageW(m: *const Msg) -> isize;
        fn PostMessageW(h: Handle, m: u32, w: usize, l: isize) -> i32;
        fn PostQuitMessage(code: i32);
        fn InvalidateRect(h: Handle, r: *const Rect, erase: i32) -> i32;
        fn BeginPaint(h: Handle, ps: *mut PaintStruct) -> Handle;
        fn EndPaint(h: Handle, ps: *const PaintStruct) -> i32;
        fn GetClientRect(h: Handle, r: *mut Rect) -> i32;
        fn GetWindowRect(h: Handle, r: *mut Rect) -> i32;
        fn SetWindowPos(h: Handle, after: Handle, x: i32, y: i32, w: i32, cy: i32, flags: u32) -> i32;
        fn SetWindowTextW(h: Handle, s: *const u16) -> i32;
        fn ShowWindow(h: Handle, cmd: i32) -> i32;
        fn GetSystemMetrics(i: i32) -> i32;
        fn GetKeyState(vk: i32) -> i16;
        fn FillRect(hdc: Handle, r: *const Rect, brush: Handle) -> i32;
        fn LoadCursorW(inst: Handle, name: *const u16) -> Handle;
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateCompatibleDC(hdc: Handle) -> Handle;
        fn CreateCompatibleBitmap(hdc: Handle, w: i32, h: i32) -> Handle;
        fn SelectObject(hdc: Handle, obj: Handle) -> Handle;
        fn DeleteObject(obj: Handle) -> i32;
        fn DeleteDC(hdc: Handle) -> i32;
        fn BitBlt(dst: Handle, x: i32, y: i32, w: i32, h: i32, src: Handle, sx: i32, sy: i32, rop: u32) -> i32;
        fn GetStockObject(i: i32) -> Handle;
        fn CreateFontW(h: i32, w: i32, esc: i32, orient: i32, weight: i32, italic: u32, underline: u32, strike: u32, charset: u32, out_prec: u32, clip_prec: u32, quality: u32, pitch: u32, face: *const u16) -> Handle;
        fn SetTextColor(hdc: Handle, c: u32) -> u32;
        fn SetBkColor(hdc: Handle, c: u32) -> u32;
        fn ExtTextOutW(hdc: Handle, x: i32, y: i32, opts: u32, r: *const Rect, s: *const u16, n: u32, dx: *const i32) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> Handle;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    struct Setup {
        panel: (u32, u32),
        diag: f64,
        pc_diag: f64,
        real: bool,
        connected: bool,
    }

    static TERM: Mutex<Option<Term>> = Mutex::new(None);
    static SETUP: Mutex<Option<Setup>> = Mutex::new(None);
    static LINK: Mutex<Option<TcpStream>> = Mutex::new(None);
    static HWND: AtomicUsize = AtomicUsize::new(0);
    static DOWN: Mutex<[bool; 512]> = Mutex::new([false; 512]);

    /// Same mapping as seq-remote: extended keys get their own Linux codes.
    fn linux_code(scan: u16, extended: bool) -> u16 {
        if !extended {
            return scan;
        }
        match scan {
            0x1C => 96,
            0x1D => 97,
            0x38 => 100,
            0x47 => 102,
            0x48 => 103,
            0x49 => 104,
            0x4B => 105,
            0x4D => 106,
            0x4F => 107,
            0x50 => 108,
            0x51 => 109,
            0x52 => 110,
            0x53 => 111,
            s => s,
        }
    }

    fn pc_pixels() -> (u32, u32) {
        unsafe { (GetSystemMetrics(0) as u32, GetSystemMetrics(1) as u32) }
    }

    /// Client area size for the current view.
    fn client_size(s: &Setup) -> (u32, u32) {
        if s.real { real_size(s.panel, s.diag, pc_pixels(), s.pc_diag) } else { s.panel }
    }

    fn title(s: &Setup) -> String {
        let (cols, rows) = (s.panel.0 / CELL_W, s.panel.1 / CELL_H);
        let fits = if cols >= W as u32 && rows >= H as u32 { String::new() } else { "  SCREEN DOES NOT FIT".into() };
        let view = if s.real {
            let mm = |n: u32| n as f64 * s.diag * 25.4 / ((s.panel.0 as f64).powi(2) + (s.panel.1 as f64).powi(2)).sqrt();
            format!("real size {:.0} x {:.0} mm (PC screen {}\")", mm(s.panel.0), mm(s.panel.1), s.pc_diag)
        } else {
            "pixels 1:1".into()
        };
        let link = if s.connected { "" } else { "  - connection closed" };
        format!("seq-screen  {}x{} {}\"  {cols}x{rows} cells  {view}{fits}  (Ctrl+R view, Ctrl+Q quit){link}", s.panel.0, s.panel.1, s.diag)
    }

    /// Sizes the window so its inside matches the view, and updates the title.
    fn apply_view(hwnd: Handle) {
        // The lock is released before any window call, which may re-enter the window procedure.
        let (w, h, text) = {
            let guard = SETUP.lock().unwrap();
            let Some(s) = guard.as_ref() else { return };
            let (w, h) = client_size(s);
            (w, h, title(s))
        };
        let (mut win, mut cli) = (Rect::default(), Rect::default());
        unsafe {
            GetWindowRect(hwnd, &mut win);
            GetClientRect(hwnd, &mut cli);
            let extra_w = (win.right - win.left) - cli.right;
            let extra_h = (win.bottom - win.top) - cli.bottom;
            SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, w as i32 + extra_w, h as i32 + extra_h, 0x0002 | 0x0004);
            SetWindowTextW(hwnd, wide(&text).as_ptr());
            InvalidateRect(hwnd, std::ptr::null(), 0);
        }
    }

    fn rgb(i: u8) -> u32 {
        let (r, g, b) = PALETTE[i as usize & 15];
        r as u32 | (g as u32) << 8 | (b as u32) << 16
    }

    fn paint(hwnd: Handle) {
        let scale = {
            let g = SETUP.lock().unwrap();
            let Some(s) = g.as_ref() else { return };
            client_size(s).0 as f64 / s.panel.0 as f64
        };
        let mut ps = PaintStruct { hdc: std::ptr::null_mut(), erase: 0, paint: Rect::default(), restore: 0, inc_update: 0, reserved: [0; 32] };
        let mut rc = Rect::default();
        unsafe {
            let hdc = BeginPaint(hwnd, &mut ps);
            GetClientRect(hwnd, &mut rc);
            // Drawn off screen first, then copied in one go: no flicker.
            let mem = CreateCompatibleDC(hdc);
            let bmp = CreateCompatibleBitmap(hdc, rc.right, rc.bottom);
            let old_bmp = SelectObject(mem, bmp);
            FillRect(mem, &rc, GetStockObject(4)); // black brush
            let px = |n: u32| (n as f64 * scale).round() as i32;
            let face = wide("Consolas");
            // Quality 5: ClearType; pitch 0x31: fixed pitch, modern family.
            let font = CreateFontW(px(CELL_H), px(CELL_W), 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0x31, face.as_ptr());
            let old_font = SelectObject(mem, font);
            if let Some(t) = TERM.lock().unwrap().as_ref() {
                for y in 0..H {
                    for x in 0..W {
                        let c = t.cell(x, y);
                        let r = Rect {
                            left: px(x as u32 * CELL_W),
                            top: px(y as u32 * CELL_H),
                            right: px((x as u32 + 1) * CELL_W),
                            bottom: px((y as u32 + 1) * CELL_H),
                        };
                        SetTextColor(mem, rgb(c.fg));
                        SetBkColor(mem, rgb(c.bg));
                        let ch = [c.ch as u16];
                        ExtTextOutW(mem, r.left, r.top, 0x2 | 0x4, &r, ch.as_ptr(), 1, std::ptr::null());
                    }
                }
            }
            BitBlt(hdc, 0, 0, rc.right, rc.bottom, mem, 0, 0, 0x00CC_0020);
            SelectObject(mem, old_font);
            DeleteObject(font);
            SelectObject(mem, old_bmp);
            DeleteObject(bmp);
            DeleteDC(mem);
            EndPaint(hwnd, &ps);
        }
    }

    fn send_key(code: u16, kind: KeyKind) {
        if let Some(s) = LINK.lock().unwrap().as_mut() {
            let _ = s.write_all(&KeyEvent { code, kind }.encode());
        }
    }

    fn key(hwnd: Handle, lparam: isize, down: bool) {
        let scan = ((lparam >> 16) & 0xFF) as u16;
        let code = linux_code(scan, (lparam >> 24) & 1 != 0);
        let ctrl = unsafe { GetKeyState(VK_CONTROL) } < 0;
        if down && ctrl && code == SCAN_Q {
            unsafe { PostQuitMessage(0) };
            return;
        }
        if down && ctrl && code == SCAN_R {
            if let Some(s) = SETUP.lock().unwrap().as_mut() {
                s.real = !s.real;
            }
            apply_view(hwnd);
            return;
        }
        let i = (code as usize).min(511);
        let kind = {
            let mut d = DOWN.lock().unwrap();
            let kind = if !down {
                KeyKind::Release
            } else if d[i] {
                KeyKind::Repeat
            } else {
                KeyKind::Press
            };
            d[i] = down;
            kind
        };
        send_key(code, kind);
    }

    unsafe extern "system" fn wnd_proc(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> isize {
        match msg {
            WM_PAINT => paint(hwnd),
            WM_ERASEBKGND => return 1,
            WM_APP_FRAME => unsafe {
                InvalidateRect(hwnd, std::ptr::null(), 0);
            },
            WM_APP_CLOSED => apply_view(hwnd),
            // System keys too (F10, Alt): handled here so Windows does not open the menu.
            WM_KEYDOWN | WM_SYSKEYDOWN => key(hwnd, lparam, true),
            WM_KEYUP | WM_SYSKEYUP => key(hwnd, lparam, false),
            WM_DESTROY => unsafe { PostQuitMessage(0) },
            _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
        0
    }

    fn usage() -> ! {
        eprintln!("usage: seq-screen [host[:port]] [--res 1024x768] [--diag 9.7] [--pc-diag 14] [--real]");
        std::process::exit(2);
    }

    pub fn run() {
        let mut host = "192.168.0.147".to_string();
        let mut s = Setup { panel: (1024, 768), diag: 9.7, pc_diag: 14.0, real: false, connected: true };
        let mut args = std::env::args().skip(1);
        while let Some(a) = args.next() {
            match a.as_str() {
                "--res" => {
                    let v = args.next().unwrap_or_else(|| usage());
                    let Some((w, h)) = v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))) else { usage() };
                    s.panel = (w, h);
                }
                "--diag" => s.diag = args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| usage()),
                "--pc-diag" => s.pc_diag = args.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| usage()),
                "--real" => s.real = true,
                h if !h.starts_with('-') => host = h.into(),
                _ => usage(),
            }
        }
        if s.panel.0 == 0 || s.panel.1 == 0 || s.diag <= 0.0 || s.pc_diag <= 0.0 {
            usage();
        }
        let target = if host.contains(':') { host } else { format!("{host}:{}", seq_engine::remote::PORT) };
        let stream = match TcpStream::connect(&target) {
            Ok(st) => st,
            Err(e) => {
                eprintln!("cannot connect to {target}: {e}");
                std::process::exit(1);
            }
        };
        let _ = stream.set_nodelay(true);
        let mut reader = stream.try_clone().expect("socket clone");
        *LINK.lock().unwrap() = Some(stream);
        *TERM.lock().unwrap() = Some(Term::default());
        *SETUP.lock().unwrap() = Some(s);

        unsafe {
            // Real pixels, not Windows' scaled ones: sizes would be off otherwise.
            SetProcessDpiAwarenessContext(-4);
            let inst = GetModuleHandleW(std::ptr::null());
            let class = wide("seq-screen");
            let wc = WndClass {
                style: 0,
                proc_: wnd_proc,
                cls_extra: 0,
                wnd_extra: 0,
                instance: inst,
                icon: std::ptr::null_mut(),
                cursor: LoadCursorW(std::ptr::null_mut(), 32512 as *const u16),
                background: std::ptr::null_mut(),
                menu_name: std::ptr::null(),
                class_name: class.as_ptr(),
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), STYLE, CW_USEDEFAULT, CW_USEDEFAULT, 800, 600, std::ptr::null_mut(), std::ptr::null_mut(), inst, std::ptr::null_mut());
            HWND.store(hwnd as usize, Ordering::Relaxed);
            apply_view(hwnd);
            ShowWindow(hwnd, 5);
        }

        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                let n = match reader.read(&mut buf) {
                    Ok(0) | Err(_) => {
                        if let Some(s) = SETUP.lock().unwrap().as_mut() {
                            s.connected = false;
                        }
                        unsafe { PostMessageW(HWND.load(Ordering::Relaxed) as Handle, WM_APP_CLOSED, 0, 0) };
                        return;
                    }
                    Ok(n) => n,
                };
                if let Some(t) = TERM.lock().unwrap().as_mut() {
                    t.feed(&buf[..n]);
                }
                unsafe { PostMessageW(HWND.load(Ordering::Relaxed) as Handle, WM_APP_FRAME, 0, 0) };
            }
        });

        let mut msg = Msg { hwnd: std::ptr::null_mut(), message: 0, wparam: 0, lparam: 0, time: 0, pt_x: 0, pt_y: 0, private: 0 };
        unsafe {
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                DispatchMessageW(&msg);
            }
        }
    }
}

fn main() {
    #[cfg(windows)]
    win::run();
    #[cfg(not(windows))]
    {
        eprintln!("seq-screen runs on Windows");
        std::process::exit(1);
    }
}
