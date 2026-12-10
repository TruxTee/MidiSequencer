//! Dev check: connects to an engine's viewer port like seq-remote, sends key taps and prints
//! the screen rebuilt from the ANSI stream it receives.
//! Usage: cargo run --example ui_probe -- host:port code[,code...] [code...]
//! Each argument is one batch of key codes (Linux numbering); the screen prints after each.
use seq_engine::keys::{KeyEvent, KeyKind};
use seq_engine::screen::{COLS, H};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

struct Term {
    grid: Vec<Vec<char>>,
    row: usize,
    col: usize,
}

impl Term {
    fn feed(&mut self, data: &[u8]) {
        let s = String::from_utf8_lossy(data);
        let mut it = s.chars().peekable();
        while let Some(c) = it.next() {
            if c != '\x1b' {
                if self.row < H && self.col < COLS {
                    self.grid[self.row][self.col] = c;
                }
                self.col += 1;
                continue;
            }
            if it.next() != Some('[') {
                continue;
            }
            let mut params = String::new();
            let mut fin = ' ';
            for d in it.by_ref() {
                if d.is_ascii_alphabetic() {
                    fin = d;
                    break;
                }
                params.push(d);
            }
            match fin {
                'H' => {
                    let mut p = params.split(';').map(|x| x.parse::<usize>().unwrap_or(1));
                    self.row = p.next().unwrap_or(1) - 1;
                    self.col = p.next().unwrap_or(1) - 1;
                }
                'J' => self.grid = vec![vec![' '; COLS]; H],
                _ => {}
            }
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let target = args.next().expect("host:port");
    let mut s = TcpStream::connect(&target).expect("connect");
    s.set_read_timeout(Some(Duration::from_millis(400))).unwrap();
    let mut t = Term { grid: vec![vec![' '; COLS]; H], row: 0, col: 0 };
    let drain = |s: &mut TcpStream, t: &mut Term| {
        let mut buf = [0u8; 65536];
        // Frames keep coming while the engine plays: stop after a fixed time.
        let until = std::time::Instant::now() + Duration::from_millis(800);
        while std::time::Instant::now() < until {
            let Ok(n) = s.read(&mut buf) else { break };
            if n == 0 {
                break;
            }
            t.feed(&buf[..n]);
        }
    };
    drain(&mut s, &mut t);
    for batch in args {
        for code in batch.split(',').filter_map(|c| c.parse::<u16>().ok()) {
            for kind in [KeyKind::Press, KeyKind::Release] {
                s.write_all(&KeyEvent { code, kind }.encode()).unwrap();
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        drain(&mut s, &mut t);
        println!("==== after {batch}");
        for r in &t.grid {
            println!("|{}|", r.iter().collect::<String>());
        }
    }
}
