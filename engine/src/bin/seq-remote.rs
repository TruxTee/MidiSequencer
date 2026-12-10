//! Remote viewer for the engine's text screen (Windows). Reads key presses and releases from
//! the console by physical position and sends them to the engine; shows the screen the engine
//! sends back. One window, one TCP connection. Ctrl+Q quits.
//! Usage: seq-remote [host[:port]]   (default 192.168.0.147:7700; sizes the console to 85 x 32)

#[cfg(windows)]
mod win {
    use seq_engine::keys::{KeyEvent, KeyKind};
    use std::ffi::c_void;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    type Handle = *mut c_void;
    const STD_INPUT_HANDLE: u32 = -10i32 as u32;
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const KEY_EVENT: u16 = 1;
    const ENHANCED_KEY: u32 = 0x100;
    const CTRL_PRESSED: u32 = 0x4 | 0x8;
    const ENABLE_EXTENDED_FLAGS: u32 = 0x80;
    const ENABLE_PROCESSED_OUTPUT: u32 = 0x1;
    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x4;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct KeyEventRecord {
        key_down: i32,
        repeat_count: u16,
        virtual_key: u16,
        scan_code: u16,
        unicode_char: u16,
        control_state: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct InputRecord {
        event_type: u16,
        _pad: u16,
        event: KeyEventRecord, // the union's other members are not read
    }

    #[repr(C)]
    struct Coord {
        x: i16,
        y: i16,
    }

    #[repr(C)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleScreenBufferSize(h: Handle, size: Coord) -> i32;
        fn SetConsoleWindowInfo(h: Handle, absolute: i32, r: *const SmallRect) -> i32;
        fn GetStdHandle(n: u32) -> Handle;
        fn GetConsoleMode(h: Handle, mode: *mut u32) -> i32;
        fn SetConsoleMode(h: Handle, mode: u32) -> i32;
        fn ReadConsoleInputW(h: Handle, buf: *mut InputRecord, len: u32, read: *mut u32) -> i32;
    }

    /// Windows reports extended keys (arrows, Del, Home...) as the main-block scan code plus a
    /// flag; Linux gives them codes of their own.
    fn linux_code(scan: u16, enhanced: bool) -> u16 {
        if !enhanced {
            return scan;
        }
        match scan {
            0x1C => 96,  // keypad Enter
            0x1D => 97,  // right Ctrl
            0x38 => 100, // right Alt (AltGr)
            0x47 => 102, // Home
            0x48 => 103, // Up
            0x49 => 104, // Page Up
            0x4B => 105, // Left
            0x4D => 106, // Right
            0x4F => 107, // End
            0x50 => 108, // Down
            0x51 => 109, // Page Down
            0x52 => 110, // Insert
            0x53 => 111, // Delete
            s => s,
        }
    }

    pub fn run() {
        let target = std::env::args().nth(1).unwrap_or_else(|| "192.168.0.147".into());
        let target = if target.contains(':') { target } else { format!("{target}:{}", seq_engine::remote::PORT) };
        let stream = match TcpStream::connect(&target) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("cannot connect to {target}: {e}");
                std::process::exit(1);
            }
        };
        let _ = stream.set_nodelay(true);
        let (inp, out) = unsafe { (GetStdHandle(STD_INPUT_HANDLE), GetStdHandle(STD_OUTPUT_HANDLE)) };
        let (mut in_mode, mut out_mode) = (0u32, 0u32);
        unsafe {
            GetConsoleMode(inp, &mut in_mode);
            GetConsoleMode(out, &mut out_mode);
            // No line editing, no echo, no Ctrl+C handling: every key reaches us raw.
            SetConsoleMode(inp, ENABLE_EXTENDED_FLAGS);
            SetConsoleMode(out, ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
            // The window must fit inside the buffer at every step: shrink it, set the buffer,
            // then open the window to the full size. Windows Terminal ignores this.
            let (w, h) = (seq_engine::screen::COLS as i16, seq_engine::screen::H as i16);
            SetConsoleWindowInfo(out, 1, &SmallRect { left: 0, top: 0, right: 0, bottom: 0 });
            SetConsoleScreenBufferSize(out, Coord { x: w, y: h });
            SetConsoleWindowInfo(out, 1, &SmallRect { left: 0, top: 0, right: w - 1, bottom: h - 1 });
        }

        let mut reader = stream.try_clone().expect("socket clone");
        std::thread::spawn(move || {
            let mut stdout = std::io::stdout();
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => {
                        let _ = stdout.write_all(b"\x1b[0m\x1b[?25h\r\nconnection closed (Ctrl+Q quits)\r\n");
                        let _ = stdout.flush();
                        return;
                    }
                    Ok(n) => {
                        let _ = stdout.write_all(&buf[..n]);
                        let _ = stdout.flush();
                    }
                }
            }
        });

        let mut writer = stream;
        let mut down = [false; 512];
        let mut recs = [InputRecord { event_type: 0, _pad: 0, event: unsafe { std::mem::zeroed() } }; 32];
        'outer: loop {
            let mut n = 0u32;
            if unsafe { ReadConsoleInputW(inp, recs.as_mut_ptr(), recs.len() as u32, &mut n) } == 0 {
                break;
            }
            for r in &recs[..n as usize] {
                if r.event_type != KEY_EVENT {
                    continue;
                }
                let k = r.event;
                let code = linux_code(k.scan_code, k.control_state & ENHANCED_KEY != 0);
                if k.key_down != 0 && code == 16 && k.control_state & CTRL_PRESSED != 0 {
                    break 'outer; // Ctrl+Q
                }
                let i = (code as usize).min(down.len() - 1);
                let events: &[KeyKind] = if k.key_down == 0 {
                    down[i] = false;
                    &[KeyKind::Release]
                } else if down[i] {
                    &[KeyKind::Repeat]
                } else {
                    down[i] = true;
                    &[KeyKind::Press]
                };
                for kind in events {
                    // A held key may be reported once with a repeat count.
                    let times = if *kind == KeyKind::Repeat { k.repeat_count.max(1) } else { 1 };
                    for _ in 0..times {
                        if writer.write_all(&KeyEvent { code, kind: *kind }.encode()).is_err() {
                            break 'outer;
                        }
                    }
                }
            }
        }
        unsafe {
            SetConsoleMode(inp, in_mode);
            SetConsoleMode(out, out_mode);
        }
        print!("\x1b[0m\x1b[?25h\x1b[2J\x1b[H");
    }
}

fn main() {
    #[cfg(windows)]
    win::run();
    #[cfg(not(windows))]
    {
        eprintln!("seq-remote runs on Windows");
        std::process::exit(1);
    }
}
