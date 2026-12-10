//! The UI's network side: one viewer at a time connects over TCP, sends key events (3 bytes
//! each, see `KeyEvent::encode`) and receives the screen as ANSI text. A new connection
//! replaces the old one and gets a full redraw.

use crate::keys::KeyEvent;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};

pub const PORT: u16 = 7700;

/// Hands frames to the network and console writers without blocking the caller.
pub struct Display {
    tx: Vec<SyncSender<Arc<Vec<u8>>>>,
    /// Set when a viewer (re)connected or a frame was dropped: redraw everything next time.
    pub need_full: Arc<AtomicBool>,
}

impl Display {
    pub fn new() -> Display {
        Display { tx: Vec::new(), need_full: Arc::new(AtomicBool::new(true)) }
    }

    /// A writer thread that sends every frame to `sink`.
    pub fn add_sink(&mut self, mut sink: impl FnMut(&[u8]) + Send + 'static) {
        let (tx, rx): (SyncSender<Arc<Vec<u8>>>, Receiver<Arc<Vec<u8>>>) = sync_channel(4);
        std::thread::spawn(move || {
            for frame in rx {
                sink(&frame);
            }
        });
        self.tx.push(tx);
    }

    pub fn send(&self, frame: Vec<u8>) {
        let frame = Arc::new(frame);
        for tx in &self.tx {
            if let Err(TrySendError::Full(_)) = tx.try_send(frame.clone()) {
                self.need_full.store(true, Ordering::Relaxed);
            }
        }
    }
}

impl Default for Display {
    fn default() -> Self {
        Self::new()
    }
}

/// Listens for viewers. Keys go to `keys`; the display gets a sink writing to the viewer.
pub fn serve(port: u16, keys: SyncSender<KeyEvent>, display: &mut Display) -> std::io::Result<()> {
    let listener = TcpListener::bind(("0.0.0.0", port))?;
    let current: Arc<Mutex<Option<TcpStream>>> = Arc::default();
    let need_full = display.need_full.clone();
    let writer = current.clone();
    display.add_sink(move |frame| {
        let mut g = writer.lock().unwrap();
        if let Some(s) = g.as_mut() {
            if s.write_all(frame).is_err() {
                *g = None;
            }
        }
    });
    std::thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let _ = conn.set_nodelay(true);
            let Ok(reader) = conn.try_clone() else { continue };
            println!("viewer connected: {}", conn.peer_addr().map(|a| a.to_string()).unwrap_or_default());
            if let Some(old) = current.lock().unwrap().replace(conn) {
                let _ = old.shutdown(std::net::Shutdown::Both);
            }
            need_full.store(true, Ordering::Relaxed);
            let keys = keys.clone();
            std::thread::spawn(move || read_keys(reader, keys));
        }
    });
    Ok(())
}

fn read_keys(mut s: TcpStream, keys: SyncSender<KeyEvent>) {
    let mut b = [0u8; 3];
    while s.read_exact(&mut b).is_ok() {
        if let Some(k) = KeyEvent::decode(b) {
            let _ = keys.try_send(k);
        }
    }
}
