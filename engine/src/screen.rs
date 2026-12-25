//! A fixed text grid in 16 colours, sent as ANSI escape codes. Only cells that changed since
//! the last frame are sent. ASCII plus the declared `EXTRA` characters, all of which the Pi's
//! console font (pi/console-font.psf: Spleen 12x24 plus the glyphs pi/make-font.py adds) has.

/// The panel: 1024 x 768 in 12 x 24 cells is 85 x 32. The first column stays blank as a
/// margin; the UI draws on the W columns right of it.
pub const COLS: usize = 85;
pub const MARGIN: usize = 1;
pub const W: usize = COLS - MARGIN;
pub const H: usize = 32;

/// Characters beyond ASCII the screen may show: frames, blocks, arrows, symbols, accents.
/// Checked against the Pi console font's glyph table on 2026-12-25.
pub const EXTRA: &str = "─│┌┐└┘├┤┬┴┼═║╔╗╚╝╠╣╦╩╬▁▂▃▄▅▆▇█░▒▓■←↑→↓↔↕▲▼•·°±×÷√∞≈≠≤≥…äöüßéèñ";

pub fn shown(ch: char) -> bool {
    (ch.is_ascii() && !ch.is_ascii_control()) || EXTRA.contains(ch)
}

pub const BLACK: u8 = 0;
pub const RED: u8 = 1;
pub const GREEN: u8 = 2;
pub const YELLOW: u8 = 3;
pub const BLUE: u8 = 4;
pub const MAGENTA: u8 = 5;
pub const CYAN: u8 = 6;
pub const WHITE: u8 = 7;
/// Add to a colour for its bright variant (foreground only: the Linux console has 8
/// background colours).
pub const BRIGHT: u8 = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cell {
    pub ch: char,
    pub fg: u8,
    pub bg: u8,
}

const BLANK: Cell = Cell { ch: ' ', fg: WHITE, bg: BLACK };

pub struct Screen {
    cells: Vec<Cell>,
    sent: Vec<Cell>,
    full: bool,
}

impl Default for Screen {
    fn default() -> Self {
        Screen { cells: vec![BLANK; W * H], sent: vec![BLANK; W * H], full: true }
    }
}

impl Screen {
    pub fn clear(&mut self) {
        self.cells.fill(BLANK);
    }

    /// Writes text from (x, y); anything past the right edge is cut.
    pub fn text(&mut self, x: usize, y: usize, s: &str, fg: u8, bg: u8) {
        if y >= H {
            return;
        }
        for (i, ch) in s.chars().enumerate() {
            if x + i >= W {
                break;
            }
            let ch = if shown(ch) { ch } else { '?' };
            self.cells[y * W + x + i] = Cell { ch, fg, bg };
        }
    }

    /// A single-line frame with `title` in its top edge; the inside is cleared.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(&mut self, x: usize, y: usize, w: usize, h: usize, title: &str, fg: u8, bg: u8) {
        if w < 2 || h < 2 {
            return;
        }
        let label = if title.is_empty() { String::new() } else { format!("─ {title} ") };
        let top: String = label.chars().chain(std::iter::repeat('─')).take(w - 2).collect();
        self.text(x, y, &format!("┌{top}┐"), fg, bg);
        for r in y + 1..y + h - 1 {
            self.text(x, r, &format!("│{}│", " ".repeat(w - 2)), fg, bg);
        }
        self.text(x, y + h - 1, &format!("└{}┘", "─".repeat(w - 2)), fg, bg);
    }

    /// Paints a run of cells' colours without changing their text.
    pub fn paint(&mut self, x: usize, y: usize, len: usize, fg: u8, bg: u8) {
        if y >= H {
            return;
        }
        for i in x..(x + len).min(W) {
            let c = &mut self.cells[y * W + i];
            c.fg = fg;
            c.bg = bg;
        }
    }

    pub fn row(&self, y: usize) -> String {
        self.cells[y * W..(y + 1) * W].iter().map(|c| c.ch).collect()
    }

    pub fn cell(&self, x: usize, y: usize) -> Cell {
        self.cells[y * W + x]
    }

    /// The next frame redraws everything (a new viewer connected).
    pub fn force_full(&mut self) {
        self.full = true;
    }

    /// Appends the escape codes that bring the viewer from the last frame to this one.
    pub fn diff(&mut self, out: &mut Vec<u8>) {
        use std::io::Write;
        if self.full {
            out.extend_from_slice(b"\x1b[0m\x1b[?25l\x1b[2J");
        }
        let mut cur: Option<(u8, u8)> = None;
        let mut pos: Option<usize> = None;
        for i in 0..W * H {
            let c = self.cells[i];
            if !self.full && c == self.sent[i] {
                continue;
            }
            if pos != Some(i) {
                let _ = write!(out, "\x1b[{};{}H", i / W + 1, i % W + 1 + MARGIN);
            }
            if cur != Some((c.fg, c.bg)) {
                let bold = if c.fg >= BRIGHT { "1;" } else { "" };
                let _ = write!(out, "\x1b[0;{bold}{};{}m", 30 + (c.fg & 7), 40 + (c.bg & 7));
                cur = Some((c.fg, c.bg));
            }
            let mut b = [0u8; 4];
            out.extend_from_slice(c.ch.encode_utf8(&mut b).as_bytes());
            // The cursor wraps at the right edge differently per terminal; re-place it.
            pos = if i % W == W - 1 { None } else { Some(i + 1) };
        }
        self.sent.copy_from_slice(&self.cells);
        self.full = false;
    }
}
