//! Layout and the parts every screen shares: header, footer, frames, the dimmed backdrop
//! of overlays, the cursor highlight and scrolling.

use super::{App, View};
use crate::model::*;
use crate::screen::*;

/// Row 0 is the header; the frames take rows 1 ..= FOOT - 2; the info line is FOOT - 1.
pub const FOOT: usize = H - 1;
pub const INFO: usize = H - 2;
pub const TOP: usize = 1;
/// Lines inside a full-height frame.
pub const BODY: usize = INFO - TOP - 2;
/// The right slice: 24 of the 84 columns.
pub const SLICE: usize = 24;
pub const LEFT_W: usize = W - SLICE;
/// The F-key row: one slot of FKEY_SLOT columns per key, F1 at the left edge.
pub const FKEYS: usize = 12;
pub const FKEY_SLOT: usize = W / FKEYS;

pub const FG: u8 = WHITE;
pub const DIM: u8 = BLACK | BRIGHT;
pub const HI_FG: u8 = BLACK;
pub const HI_BG: u8 = CYAN;
/// The cursor on a step cell: the darkest colour of the palette behind the cell's own
/// colour, so the value stays readable (black on the light cursor read as a hole).
pub const STEP_CUR_BG: u8 = BLUE;
pub const PLAY_BG: u8 = GREEN;
pub const FRAME: u8 = BLUE | BRIGHT;

/// Overlay sub-screens: all one size, a margin to the screen border.
pub const OV_X: usize = 3;
pub const OV_Y: usize = 2;
pub const OV_W: usize = W - 6;
pub const OV_H: usize = INFO - OV_Y - 1;
/// Lines inside an overlay frame.
pub const OV_BODY: usize = OV_H - 2;

/// Velocity signs, eight bar heights like a level meter; ASCII where the screen font lacks
/// the bars.
pub fn vel_sign(v: i32) -> char {
    const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    const ASCII: [char; 8] = ['_', '.', ',', '-', '=', 'o', 'O', '@'];
    let signs = if BARS.iter().all(|c| shown(*c)) { BARS } else { ASCII };
    signs[((v.clamp(1, 127) - 1) / 16) as usize]
}

/// Colours of a step cell under the step cursor: its own colour, a dimmed one lifted.
pub fn step_cursor(fg: u8) -> (u8, u8) {
    (if fg == DIM { FG } else { fg }, STEP_CUR_BG)
}

/// Cut or pad to exactly `w` characters.
pub fn fit(s: &str, w: usize) -> String {
    let mut out: String = s.chars().take(w).collect();
    let n = out.chars().count();
    out.extend(std::iter::repeat_n(' ', w - n));
    out
}

/// The first row to show so that `row` stays inside a window of `h` rows.
pub fn scroll(row: usize, top: usize, h: usize) -> usize {
    if row < top {
        row
    } else if row >= top + h {
        row + 1 - h
    } else {
        top
    }
}

impl App {
    pub(super) fn header(&self, sc: &mut Screen) {
        let mut path = String::new();
        for l in &self.levels {
            let part = match l.view {
                View::Home => "home".to_string(),
                View::Project => self.project.name.clone(),
                View::Song(id) => self.project.songs.name_of(id).to_string(),
                View::Chain(id) => self.project.chains.name_of(id).to_string(),
                View::Pattern(id) => self.project.patterns.name_of(id).to_string(),
                View::Loop(p, r) => self.project.patterns.get(p).and_then(|x| x.get(r)).map_or("?".into(), |l| l.name.clone()),
                View::Group(p, i) => self.project.patterns.get(p).and_then(|x| x.group(i)).map_or("?".into(), |g| g.name.clone()),
            };
            if !path.is_empty() {
                path.push_str(" > ");
            }
            path.push_str(&part);
        }
        sc.text(0, 0, &fit(&path, W), FG | BRIGHT, BLACK);
        let play = if self.seq.is_running() { "PLAY" } else { "stop" };
        let bpm = self.seq.bpm_milli() as f32 / 1000.0;
        let status = format!(" {play} {bpm:.1} bpm  {:>4} ", self.seq.current_step() + 1);
        let x = W - status.chars().count();
        sc.text(x, 0, &status, if self.seq.is_running() { GREEN | BRIGHT } else { FG }, BLACK);
    }

    pub(super) fn footer(&self, sc: &mut Screen) {
        sc.text(0, INFO, &fit(&self.msg, W), YELLOW | BRIGHT, BLACK);
        self.fkey_bar(sc);
    }

    /// Darkens everything drawn so far: the backdrop of an overlay.
    pub(super) fn dim(sc: &mut Screen) {
        for y in 0..H {
            sc.paint(0, y, W, DIM, BLACK);
        }
    }

    /// A full-size overlay frame; returns the inner origin.
    pub(super) fn overlay_frame(sc: &mut Screen, title: &str) -> (usize, usize) {
        Self::dim(sc);
        sc.frame(OV_X, OV_Y, OV_W, OV_H, title, FRAME, BLACK);
        (OV_X + 1, OV_Y + 1)
    }

    /// A small centred box sized to its lines.
    pub(super) fn small_frame(sc: &mut Screen, title: &str, w: usize, h: usize) -> (usize, usize) {
        Self::dim(sc);
        let w = (w + 4).max(title.chars().count() + 6).min(W - 2);
        let x = (W - w) / 2;
        let y = (H - h - 2) / 2;
        sc.frame(x, y, w, h + 2, title, FRAME, BLACK);
        (x + 2, y + 1)
    }

    /// One list line: highlighted when it is the cursor's.
    pub(super) fn line(sc: &mut Screen, x: usize, y: usize, w: usize, s: &str, hi: bool) {
        let (fg, bg) = if hi { (HI_FG, HI_BG) } else { (FG, BLACK) };
        sc.text(x, y, &fit(s, w), fg, bg);
    }

    /// The left assembly frame and, if `slice` is not empty, the right slice with its rows.
    pub(super) fn panes(&self, sc: &mut Screen, title: &str, slice_title: &str, slice: &[String]) -> (usize, usize) {
        let full = slice.is_empty();
        let w = if full { W } else { LEFT_W };
        sc.frame(0, TOP, w, INFO - TOP, title, FRAME, BLACK);
        if !full {
            sc.frame(LEFT_W, TOP, SLICE, INFO - TOP, slice_title, FRAME, BLACK);
            let c = self.cur();
            for (i, s) in slice.iter().enumerate().take(BODY) {
                Self::line(sc, LEFT_W + 1, TOP + 1 + i, SLICE - 2, s, c.pane == 1 && c.row == i && self.overlays.is_empty());
            }
        }
        (1, TOP + 1)
    }

    /// The F-key row: twelve fixed slots, each its key number then its label, so a label
    /// always sits above its key. F1..F7 program steps in the editors; F12 is properties.
    pub(super) fn fkey_bar(&self, sc: &mut Screen) {
        let editor = matches!(self.view(), View::Loop(..) | View::Group(..));
        for n in 1..=FKEYS {
            let x = (n - 1) * FKEY_SLOT;
            let func = Func::KEYS.get(n - 1).filter(|_| editor);
            let label = match (n, func) {
                (12, _) if self.open => "props",
                (_, Some(f)) => f.label(),
                _ => "",
            };
            let on = func == Some(&self.func);
            sc.text(x, FOOT, &format!("{n:>2}"), FG, BLACK);
            let (fg, bg) = if on { (BLACK, YELLOW) } else if label.is_empty() { (FG, BLACK) } else { (HI_FG, HI_BG) };
            sc.text(x + 2, FOOT, &fit(label, FKEY_SLOT - 2), fg, bg);
        }
    }
}
