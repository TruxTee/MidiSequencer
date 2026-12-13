//! The receiving side of `Screen::diff`: rebuilds the engine's 85 x 32 text screen from the
//! ANSI stream, for viewers that draw it themselves. A frame may arrive split at any byte.

use crate::screen::{Cell, BLACK, BRIGHT, COLS as W, H, WHITE};

const BLANK: Cell = Cell { ch: ' ', fg: WHITE, bg: BLACK };

enum State {
    Text,
    Esc,
    /// Inside "ESC [": parameter bytes so far.
    Csi(Vec<u8>),
    /// Inside a UTF-8 sequence: the bytes so far and how many it has in all.
    Utf8([u8; 4], usize, usize),
}

pub struct Term {
    pub cells: Vec<Cell>,
    row: usize,
    col: usize,
    fg: u8,
    bg: u8,
    bold: bool,
    state: State,
}

impl Default for Term {
    fn default() -> Self {
        Term { cells: vec![BLANK; W * H], row: 0, col: 0, fg: WHITE, bg: BLACK, bold: false, state: State::Text }
    }
}

impl Term {
    pub fn cell(&self, x: usize, y: usize) -> Cell {
        self.cells[y * W + x]
    }

    pub fn feed(&mut self, data: &[u8]) {
        for &b in data {
            match std::mem::replace(&mut self.state, State::Text) {
                State::Text => match b {
                    0x1b => self.state = State::Esc,
                    0x20..=0x7e => self.put(b as char),
                    0xc0..=0xf7 => {
                        let len = if b >= 0xf0 { 4 } else if b >= 0xe0 { 3 } else { 2 };
                        self.state = State::Utf8([b, 0, 0, 0], 1, len);
                    }
                    _ => {}
                },
                State::Utf8(mut buf, n, len) => {
                    if b & 0xc0 != 0x80 {
                        // A broken sequence shows as one '?'; the byte starts anew.
                        self.put('?');
                        self.feed(&[b]);
                        continue;
                    }
                    buf[n] = b;
                    if n + 1 < len {
                        self.state = State::Utf8(buf, n + 1, len);
                    } else {
                        let ch = std::str::from_utf8(&buf[..len]).ok().and_then(|t| t.chars().next());
                        self.put(ch.unwrap_or('?'));
                    }
                }
                State::Esc => {
                    if b == b'[' {
                        self.state = State::Csi(Vec::new());
                    }
                }
                State::Csi(mut p) => {
                    if (0x40..=0x7e).contains(&b) {
                        self.csi(&p, b);
                    } else if p.len() < 32 {
                        p.push(b);
                        self.state = State::Csi(p);
                    }
                }
            }
        }
    }

    fn put(&mut self, ch: char) {
        if self.row < H && self.col < W {
            let fg = if self.bold { self.fg | BRIGHT } else { self.fg };
            self.cells[self.row * W + self.col] = Cell { ch, fg, bg: self.bg };
        }
        self.col += 1;
    }

    fn csi(&mut self, params: &[u8], fin: u8) {
        let text = String::from_utf8_lossy(params);
        let nums: Vec<usize> = text.trim_start_matches('?').split(';').map(|n| n.parse().unwrap_or(0)).collect();
        match fin {
            b'H' => {
                self.row = nums.first().copied().unwrap_or(1).max(1) - 1;
                self.col = nums.get(1).copied().unwrap_or(1).max(1) - 1;
            }
            b'J' if nums.first() == Some(&2) => self.cells.fill(BLANK),
            b'm' => {
                for n in nums {
                    match n {
                        0 => (self.fg, self.bg, self.bold) = (WHITE, BLACK, false),
                        1 => self.bold = true,
                        30..=37 => self.fg = (n - 30) as u8,
                        40..=47 => self.bg = (n - 40) as u8,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

/// Window size in pixels of the PC screen that shows a panel at its physical size: a panel
/// of `panel` pixels and `panel_diag` inches, on a PC screen of `pc` pixels and `pc_diag`.
pub fn real_size(panel: (u32, u32), panel_diag: f64, pc: (u32, u32), pc_diag: f64) -> (u32, u32) {
    let hyp = |(w, h): (u32, u32)| ((w as f64).powi(2) + (h as f64).powi(2)).sqrt();
    let panel_mm_per_px = panel_diag * 25.4 / hyp(panel);
    let pc_px_per_mm = hyp(pc) / (pc_diag * 25.4);
    let px = |n: u32| (n as f64 * panel_mm_per_px * pc_px_per_mm).round() as u32;
    (px(panel.0), px(panel.1))
}
