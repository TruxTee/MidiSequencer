//! The Pi's own screen and keyboard (Linux only): frames are written to a virtual console,
//! keys are read from the kernel's input device, which reports press and release by physical
//! position. The keyboard is grabbed so typing does not also reach the console.

use crate::keys::{KeyEvent, KeyKind};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;

/// Opens the console for writing, e.g. /dev/tty1.
pub fn open_tty(path: &Path) -> std::io::Result<impl FnMut(&[u8]) + Send + 'static> {
    let mut f = OpenOptions::new().write(true).open(path)?;
    Ok(move |frame: &[u8]| {
        let _ = f.write_all(frame);
    })
}

/// The first keyboard under /dev/input/by-path or by-id.
pub fn find_keyboard() -> Option<PathBuf> {
    for dir in ["/dev/input/by-path", "/dev/input/by-id"] {
        if let Ok(rd) = std::fs::read_dir(dir) {
            let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            v.sort();
            if let Some(p) = v.into_iter().find(|p| p.to_string_lossy().ends_with("-event-kbd")) {
                return Some(p);
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn grab(f: &File) {
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
    }
    const EVIOCGRAB: std::ffi::c_ulong = 0x4004_4590;
    unsafe {
        ioctl(f.as_raw_fd(), EVIOCGRAB, 1i32);
    }
}

#[cfg(not(target_os = "linux"))]
fn grab(_: &File) {}

/// Reads key events in a thread until the device goes away. struct input_event is a timeval
/// (two longs) then type u16, code u16, value i32.
pub fn read_keyboard(path: PathBuf, keys: SyncSender<KeyEvent>) -> std::io::Result<()> {
    let mut f = File::open(&path)?;
    grab(&f);
    std::thread::spawn(move || {
        const TV: usize = 2 * std::mem::size_of::<std::ffi::c_long>();
        let mut b = [0u8; TV + 8];
        while f.read_exact(&mut b).is_ok() {
            let ty = u16::from_ne_bytes([b[TV], b[TV + 1]]);
            let code = u16::from_ne_bytes([b[TV + 2], b[TV + 3]]);
            let value = i32::from_ne_bytes([b[TV + 4], b[TV + 5], b[TV + 6], b[TV + 7]]);
            const EV_KEY: u16 = 1;
            if ty != EV_KEY {
                continue;
            }
            let kind = match value {
                0 => KeyKind::Release,
                1 => KeyKind::Press,
                _ => KeyKind::Repeat,
            };
            let _ = keys.try_send(KeyEvent { code, kind });
        }
        eprintln!("keyboard {} gone", path.display());
    });
    Ok(())
}
