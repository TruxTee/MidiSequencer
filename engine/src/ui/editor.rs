//! The loop editor and the group editor, one screen: rows of lanes, steps as columns of three
//! characters. A loop shows all its lanes (Tab collapses to one velocity row); a group stacks
//! its voices collapsed (Tab expands them). Step keys program the cursor's lane with the
//! selected function's preset; F1..F7 pick the function.

use super::draw::*;
use super::overlay::{Overlay, Then};
use super::{App, Cur, Key, View};
use crate::model::*;
use crate::presets::{preset_text, Axis};
use crate::screen::*;

/// A row of the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ERow {
    Title,
    /// A voice's own title line (group, expanded).
    Voice(usize),
    Lane(usize, usize),
    /// One velocity row for a voice (collapsed).
    Overview(usize),
    /// The actors panel's header line, then one row per actor.
    Actors,
    Actor(usize),
}

/// The right slice: its header line, then the presets.
const PRESET_ROW0: usize = 1;
/// Rows of the actors panel, its header included: the lower third.
const PANEL: usize = BODY / 3;
/// Width of the lane label column.
const LABEL: usize = 9;
const CELL: usize = 3;

/// Lane types `^` offers, in order.
pub const LANE_TYPES: [&str; 6] = ["note", "velocity", "length", "cc", "ratchet", "system"];

impl App {
    /// The pattern and loop of editor voice `vi`.
    pub(super) fn voice_ref(&self, vi: usize) -> Option<(Id, LoopRef)> {
        match self.view() {
            View::Loop(p, r) => Some((p, r)),
            View::Group(p, item) => Some((p, LoopRef { item, voice: Some(vi) })),
            _ => None,
        }
    }

    pub(super) fn voice(&self, vi: usize) -> Option<&Loop> {
        let (p, r) = self.voice_ref(vi)?;
        self.project.patterns.get(p)?.get(r)
    }

    pub(super) fn voice_mut(&mut self, vi: usize) -> Option<&mut Loop> {
        let (p, r) = self.voice_ref(vi)?;
        self.project.patterns.get_mut(p)?.get_mut(r)
    }

    /// The drum map of editor voice `vi`; empty for a melodic instrument.
    fn drums(&self, vi: usize) -> &[DrumSound] {
        self.voice(vi).and_then(|l| self.project.instrument(&l.instrument)).map_or(&[], |i| i.drums.as_slice())
    }

    /// The drum map of the loop at `r`, for overlays that edit it by reference.
    pub(super) fn voice_drums(&self, p: Id, r: LoopRef) -> Vec<DrumSound> {
        let l = self.project.patterns.get(p).and_then(|x| x.get(r));
        l.and_then(|l| self.project.instrument(&l.instrument)).map_or(Vec::new(), |i| i.drums.clone())
    }

    /// The drum sounds Note picks from at the cursor: the voice's map while Note is the
    /// function, else none (the preset list serves).
    fn note_drums(&self) -> &[DrumSound] {
        if self.func == Func::Note { self.drums(Self::row_voice(self.erow())) } else { &[] }
    }

    fn voices_shown(&self) -> usize {
        match self.view() {
            View::Group(p, item) => self.project.patterns.get(p).and_then(|x| x.group(item)).map_or(0, |g| g.voices.len()),
            _ => 1,
        }
    }

    /// A loop opens expanded, a group collapsed; Tab swaps.
    fn collapsed(&self) -> bool {
        self.level().tab != matches!(self.view(), View::Group(..))
    }

    pub(super) fn editor_rows(&self) -> Vec<ERow> {
        let mut rows = vec![ERow::Title];
        let group = matches!(self.view(), View::Group(..));
        for vi in 0..self.voices_shown() {
            if self.collapsed() {
                rows.push(ERow::Overview(vi));
                continue;
            }
            if group {
                rows.push(ERow::Voice(vi));
            }
            let n = self.voice(vi).map_or(0, |l| l.lanes.len());
            rows.extend((0..n).map(|li| ERow::Lane(vi, li)));
        }
        rows.push(ERow::Actors);
        rows.extend((0..self.actors().len()).map(ERow::Actor));
        rows
    }

    fn slice_rows(&self) -> Vec<String> {
        let mut rows = Vec::new();
        let f = self.func;
        let p = &self.project.presets;
        let drums = self.note_drums();
        if !drums.is_empty() {
            rows.push("─ drum sounds ".into());
            let sel = p.selected(f) % drums.len();
            rows.extend(drums.iter().enumerate().map(|(i, d)| format!("{} {}", if i == sel { '>' } else { ' ' }, d.name)));
            return rows;
        }
        rows.push(format!("─ presets {} ", f.label()));
        for (i, v) in p.list(f).iter().enumerate() {
            let mark = if i == p.selected(f) { '>' } else { ' ' };
            rows.push(format!("{mark} {}", preset_text(f, v)));
        }
        rows
    }

    /// The editor row under the cursor.
    fn erow(&self) -> ERow {
        let c = self.cur();
        self.editor_rows().get(c.row).copied().unwrap_or(ERow::Title)
    }

    fn row_voice(row: ERow) -> usize {
        match row {
            ERow::Title | ERow::Actors | ERow::Actor(_) => 0,
            ERow::Voice(v) | ERow::Lane(v, _) | ERow::Overview(v) => v,
        }
    }

    /// The lane step keys write into for function `f`: the cursor's lane if it fits, else the
    /// voice's first lane of that function.
    fn target_lane(&self, f: Func) -> Option<(usize, usize)> {
        let row = self.erow();
        let vi = Self::row_voice(row);
        let l = self.voice(vi)?;
        if let ERow::Lane(_, li) = row
            && l.lanes.get(li).is_some_and(|x| f.fits(x.kind))
        {
            return Some((vi, li));
        }
        l.lanes.iter().position(|x| f.fits(x.kind)).map(|li| (vi, li))
    }

    pub(super) fn editor_key(&mut self, key: Key) {
        let c = self.cur();
        let rows = self.editor_rows();
        let row = rows.get(c.row).copied().unwrap_or(ERow::Title);
        match key {
            Key::Esc => {
                self.levels.pop();
            }
            Key::F(n @ 1..=7) => self.fkey(Func::KEYS[n as usize - 1]),
            Key::Minus | Key::Plus => {
                if !self.project.presets.axis_key(self.func, key == Key::Plus) {
                    self.say(format!("{} has no further axis", self.func.label()));
                }
                self.dirty = true;
            }
            Key::Step(s) => self.step_key(s),
            Key::Enter if c.pane == 1 => self.slice_enter(c.row),
            Key::Enter => self.editor_enter(row, c.col),
            Key::Add | Key::Back if c.pane == 1 && c.row >= PRESET_ROW0 && !self.note_drums().is_empty() => {
                self.say("drum sounds come from the instrument's drum map");
            }
            Key::Add if c.pane == 1 && c.row >= PRESET_ROW0 => {
                let f = self.func;
                self.overlays.push(Overlay::entry(&format!("new {} preset", f.label()), "", Then::PresetAdd(f)));
            }
            Key::Add => self.editor_add(row),
            Key::Back if c.pane == 1 && c.row >= PRESET_ROW0 => {
                let f = self.func;
                self.project.presets.select(f, c.row - PRESET_ROW0);
                self.project.presets.remove_selected(f);
                self.dirty = true;
            }
            Key::Back => self.editor_back(row, c.col),
            Key::Up | Key::Down if self.shift && c.pane == 0 => self.editor_shift(row, key == Key::Up),
            Key::Up | Key::Down | Key::Left | Key::Right => {
                let right = self.slice_rows().len();
                self.move_cursor(key, rows.len(), STEPS + 1, right);
            }
            _ => {}
        }
    }

    /// An F-key goes to its function's lane; again on that lane, it cycles the presets.
    fn fkey(&mut self, f: Func) {
        let on_lane = matches!(self.erow(), ERow::Lane(v, li) if self.voice(v).and_then(|l| l.lanes.get(li)).is_some_and(|x| f.fits(x.kind)));
        if self.func == f && on_lane {
            let drums = self.note_drums().len();
            let n = if drums > 0 { drums } else { self.project.presets.list(f).len() };
            self.project.presets.cycle(f, n);
            self.dirty = true;
            return;
        }
        self.func = f;
        let Some((vi, li)) = self.target_lane(f) else {
            self.say(format!("no {} lane here: ^ adds one", f.label()));
            return;
        };
        if self.collapsed() {
            return;
        }
        let rows = self.editor_rows();
        if let Some(r) = rows.iter().position(|x| *x == ERow::Lane(vi, li)) {
            let mut c = self.cur();
            c.pane = 0;
            c.row = r;
            c.col = c.col.max(1);
            self.set_cur(c);
        }
    }

    /// The value the selected preset writes into a lane of `kind`, and whether it sets the
    /// lane default instead of a step ("constant").
    fn preset_value(&self, kind: LaneKind, vi: usize) -> Option<(Val, bool)> {
        let p = &self.project.presets;
        let f = self.func;
        let drums = self.drums(vi);
        if kind == LaneKind::Note && !drums.is_empty() {
            return Some((Val::of(drums[p.selected(f) % drums.len()].note as i16), false));
        }
        let mut v = p.current(f)?;
        match kind {
            LaneKind::Note => v.b = p.axis(Axis::Octave),
            LaneKind::Ratchet => {
                v.b = p.axis(Axis::VelRamp);
                v.c = p.axis(Axis::PitchRamp);
            }
            LaneKind::Sc(r) => {
                let d = self.sc_def(r, vi)?;
                if v.form == Form::Abs {
                    v.a = d.min + ((d.max as i32 - d.min as i32) * v.a as i32 / 100) as i16;
                }
            }
            LaneKind::Trigger(_) => v = Val::of(1),
            _ => {}
        }
        let constant = matches!(kind, LaneKind::Cc(_) | LaneKind::Sc(_)) && p.write_mode().is_none();
        if let Some(m) = p.write_mode().filter(|_| matches!(kind, LaneKind::Cc(_) | LaneKind::Sc(_))) {
            v.mode = m;
        }
        Some((v, constant))
    }

    /// A step key: toggles a gate (On), writes the selected preset, or clears while
    /// Backspace is held. Writing the value a step already has clears it again.
    fn step_key(&mut self, s: usize) {
        let f = self.func;
        let Some((vi, li)) = self.target_lane(f).or_else(|| match self.erow() {
            ERow::Lane(v, li) if self.clearing => Some((v, li)),
            _ => None,
        }) else {
            self.say(format!("no {} lane here: ^ adds one", f.label()));
            return;
        };
        let Some(l) = self.voice(vi) else { return };
        let kind = l.lanes[li].kind;
        let clearing = self.clearing;
        let value = if clearing || f == Func::On { None } else { self.preset_value(kind, vi) };
        let before = l.clone();
        let Some((p, r)) = self.voice_ref(vi) else { return };
        let Some(l) = self.voice_mut(vi) else { return };
        if s >= l.length as usize {
            return;
        }
        let lane = &mut l.lanes[li];
        if clearing {
            lane.set(s, None);
            lane.set_gate(s, false);
        } else if f == Func::On {
            let g = lane.gate(s);
            lane.set_gate(s, !g);
        } else if let Some((v, constant)) = value {
            if constant {
                lane.default = Val { mode: Mode::Lock, ..v };
            } else if lane.cell(s) == Some(v) && (kind != LaneKind::Note || lane.gate(s)) {
                lane.set(s, None);
                lane.set_gate(s, false);
            } else {
                lane.set(s, Some(v));
                lane.set_gate(s, true);
            }
        }
        if !self.refuse_feedback(p, r, before) {
            self.edited();
        }
    }

    fn slice_enter(&mut self, row: usize) {
        if row < PRESET_ROW0 {
            return;
        }
        let f = self.func;
        self.project.presets.select(f, row - PRESET_ROW0);
        if !self.note_drums().is_empty() {
            self.dirty = true;
            return;
        }
        let text = self.project.presets.current(f).map(|v| v.text()).unwrap_or_default();
        self.overlays.push(Overlay::entry(&format!("{} preset", f.label()), &text, Then::PresetEdit(f)));
    }

    fn editor_enter(&mut self, row: ERow, col: usize) {
        match row {
            ERow::Actor(k) => {
                if let Some(a) = self.actors().get(k) {
                    self.actor_open(&a.clone());
                }
            }
            ERow::Title | ERow::Voice(_) if col <= 1 => {
                let flip = |m: &mut bool, s: &mut bool| if col == 0 { *m = !*m } else { *s = !*s };
                match (row, self.view()) {
                    (ERow::Title, View::Group(p, item)) => {
                        if let Some(g) = self.project.patterns.get_mut(p).and_then(|x| x.group_mut(item)) {
                            flip(&mut g.mute, &mut g.solo);
                        }
                    }
                    _ => {
                        if let Some(l) = self.voice_mut(Self::row_voice(row)) {
                            flip(&mut l.mute, &mut l.solo);
                        }
                    }
                }
            }
            ERow::Voice(vi) | ERow::Overview(vi) if matches!(self.view(), View::Group(..)) && (col >= 2 || matches!(row, ERow::Overview(_)) && col == 0) => {
                if let Some((p, r)) = self.voice_ref(vi) {
                    self.push(View::Loop(p, r));
                    self.level_mut().cur.col = 1;
                }
            }
            ERow::Lane(vi, li) if col == 0 => {
                if let Some((p, r)) = self.voice_ref(vi) {
                    self.overlays.push(Overlay::Props { form: super::fields::Form::Lane(p, r, li), row: 0 });
                }
            }
            ERow::Lane(vi, li) => {
                let Some(l) = self.voice(vi) else { return };
                let s = col - 1;
                if s >= l.length as usize {
                    return;
                }
                let lane = &l.lanes[li];
                let text = lane.cell(s).map(|v| cell_entry_text(lane.kind, &v, self.drums(vi))).unwrap_or_default();
                let Some((p, r)) = self.voice_ref(vi) else { return };
                let prompt = format!("{} step {}", lane.kind.label(), s + 1);
                self.overlays.push(Overlay::entry(&prompt, &text, Then::Cell(p, r, li, s)));
            }
            _ => {}
        }
    }

    fn editor_add(&mut self, row: ERow) {
        match (row, self.view()) {
            (ERow::Actors | ERow::Actor(_), _) => self.actor_add(),
            (ERow::Title, View::Group(p, item)) => {
                let len = self.project.patterns.get(p).map_or(16, |x| x.length);
                let inst = self.project.rig.first().cloned();
                let Some(g) = self.project.patterns.get_mut(p).and_then(|x| x.group_mut(item)) else { return };
                let mut name = "voice1".to_string();
                for _ in 0..1000 {
                    if !g.voices.iter().any(|v| v.name == name) {
                        break;
                    }
                    name = next_name(&name);
                }
                let mut voice = Group::voice(&name, "", len);
                if let Some(i) = &inst {
                    voice.send_to(i, false);
                }
                g.voices.insert(0, voice);
                self.edited();
            }
            _ => {
                let vi = Self::row_voice(row);
                let at = match row {
                    ERow::Lane(_, li) => li + 1,
                    _ => 0,
                };
                let Some((p, r)) = self.voice_ref(vi) else { return };
                self.overlays.push(Overlay::choice("add lane", &LANE_TYPES, Then::LaneType(p, r, at)));
            }
        }
    }

    fn editor_back(&mut self, row: ERow, col: usize) {
        if let ERow::Actor(k) = row {
            if let Some(a) = self.actors().get(k).cloned() {
                self.actor_delete(&a);
                let n = self.editor_rows().len();
                let c = self.cur();
                self.set_cur(Cur { row: c.row.min(n - 1), ..c });
            }
            return;
        }
        let ERow::Lane(vi, li) = row else { return };
        let Some(l) = self.voice_mut(vi) else { return };
        if col == 0 {
            l.remove_lane(li);
            let c = self.cur();
            self.set_cur(Cur { row: c.row.saturating_sub(1), ..c });
        } else if let Some(lane) = l.lanes.get_mut(li) {
            lane.set(col - 1, None);
            lane.set_gate(col - 1, false);
        }
        self.edited();
    }

    /// Shift + Up/Down: a lane moves within its loop (the lowest wins), a voice within its
    /// group.
    fn editor_shift(&mut self, row: ERow, up: bool) {
        let moved = match row {
            ERow::Lane(vi, li) => {
                let Some(l) = self.voice_mut(vi) else { return };
                super::screens::shift_in(&mut l.lanes, li, up).map(|j| ERow::Lane(vi, j))
            }
            ERow::Voice(vi) | ERow::Overview(vi) => {
                let View::Group(p, item) = self.view() else { return };
                let Some(g) = self.project.patterns.get_mut(p).and_then(|x| x.group_mut(item)) else { return };
                super::screens::shift_in(&mut g.voices, vi, up).map(|j| if matches!(row, ERow::Voice(_)) { ERow::Voice(j) } else { ERow::Overview(j) })
            }
            _ => None,
        };
        if let Some(m) = moved {
            let r = self.editor_rows().iter().position(|x| *x == m);
            let c = self.cur();
            self.set_cur(Cur { row: r.unwrap_or(c.row), ..c });
            self.edited();
        }
    }

    // ------------------------------------------------------------------ controller

    /// The loop step that played last, while this editor's pattern plays.
    pub(super) fn editor_play_step(&self) -> Option<usize> {
        let (p, _) = self.voice_ref(0)?;
        let len = self.voice(Self::row_voice(self.erow()))?.length.max(1) as u64;
        self.seq.is_running().then(|| self.seq.step_in(p)).flatten().map(|s| (s % len) as usize)
    }

    /// The cursor's lane for the encoders.
    fn encoder_lane(&self) -> Option<(usize, usize)> {
        match self.erow() {
            ERow::Lane(v, li) if self.stepping() => Some((v, li)),
            _ => None,
        }
    }

    pub(super) fn encoder_state(&self, s: usize) -> (u8, bool) {
        let Some((vi, li)) = self.encoder_lane() else { return (0, false) };
        let Some(lane) = self.voice(vi).and_then(|l| l.lanes.get(li)) else { return (0, false) };
        let (lo, hi) = lane_span(lane.kind, !self.drums(vi).is_empty());
        let v = lane.value(s).a as i32;
        let ring = ((v - lo) * 127 / (hi - lo).max(1)).clamp(0, 127) as u8;
        let lit = if lane.kind == LaneKind::Note { lane.gate(s) } else { lane.cell(s).is_some() };
        (ring, lit)
    }

    pub(super) fn encoder_turn(&mut self, s: usize, delta: i16) -> bool {
        let Some((vi, li)) = self.encoder_lane() else { return false };
        let drums = !self.drums(vi).is_empty();
        let (Some(before), Some((p, r))) = (self.voice(vi).cloned(), self.voice_ref(vi)) else { return false };
        let Some(lane) = self.voice_mut(vi).and_then(|l| l.lanes.get_mut(li)) else { return false };
        let (lo, hi) = lane_span(lane.kind, drums);
        let mut v = lane.value(s);
        v.a = (v.a as i32 + delta as i32).clamp(lo, hi) as i16;
        lane.set(s, Some(v));
        !self.refuse_feedback(p, r, before)
    }

    pub(super) fn encoder_push(&mut self, s: usize) -> bool {
        let Some((vi, li)) = self.encoder_lane() else { return false };
        let Some(lane) = self.voice_mut(vi).and_then(|l| l.lanes.get_mut(li)) else { return false };
        if lane.kind == LaneKind::Note {
            let g = lane.gate(s);
            lane.set_gate(s, !g);
        } else if lane.cell(s).is_some() {
            lane.set(s, None);
        } else {
            let d = lane.default;
            lane.set(s, Some(d));
        }
        true
    }

    // ------------------------------------------------------------------ drawing

    pub(super) fn draw_editor(&self, now: u64, sc: &mut Screen) {
        let _ = now;
        let title = match self.view() {
            View::Group(..) => "group",
            _ => "loop",
        };
        let (x, y) = self.panes(sc, title, "presets", &self.slice_rows());
        let c = self.cur();
        let play = self.editor_play_step();
        // Step numbers above the cells; the playing step lit.
        for s in 0..STEPS {
            let here = play == Some(s);
            sc.text(x + LABEL + s * CELL, y, &format!("{:>2} ", s + 1), if here { BLACK } else { DIM }, if here { PLAY_BG } else { BLACK });
        }
        let rows = self.editor_rows();
        // Lanes in the upper two thirds, the actors panel below; each scrolls on its own.
        let split = rows.iter().position(|r| *r == ERow::Actors).unwrap_or(rows.len());
        let h = BODY - 1 - PANEL;
        let top = scroll(c.row.min(split.saturating_sub(1)), c.top, h);
        for (r, row) in rows.iter().enumerate().take(split).skip(top).take(h) {
            let yy = y + 1 + r - top;
            let hi = |col: usize| c.pane == 0 && c.row == r && c.col == col && self.overlays.is_empty();
            match *row {
                ERow::Title | ERow::Voice(_) => self.draw_title_row(sc, x, yy, *row, &hi),
                ERow::Lane(vi, li) => {
                    let Some(l) = self.voice(vi) else { continue };
                    let lane = &l.lanes[li];
                    let drums = self.drums(vi);
                    let pv = self.voice_ref(vi).and_then(|(p, r)| Some((p, self.pattern_voice(p, r)?)));
                    Self::line(sc, x, yy, LABEL - 1, &format!(" {}", lane.kind.label()), hi(0));
                    for s in 0..STEPS {
                        let played = pv.and_then(|(p, v)| self.seq.played(p, v, li, s));
                        let (text, fg) = if s >= l.length as usize { ("   ".to_string(), DIM) } else { cell_text(lane, s, drums, played) };
                        let (fg, bg) = if hi(s + 1) { step_cursor(fg) } else { (fg, BLACK) };
                        sc.text(x + LABEL + s * CELL, yy, &text, fg, bg);
                    }
                }
                ERow::Overview(vi) => {
                    let Some(l) = self.voice(vi) else { continue };
                    Self::line(sc, x, yy, LABEL - 1, &format!(" {}", l.name), hi(0));
                    for s in 0..STEPS {
                        let ch = if s < l.length as usize { overview_sign(l, s) } else { ' ' };
                        let (fg, bg) = if hi(s + 1) { step_cursor(FG) } else { (FG, BLACK) };
                        sc.text(x + LABEL + s * CELL, yy, &format!(" {ch} "), fg, bg);
                    }
                }
                ERow::Actors | ERow::Actor(_) => {}
            }
        }
        self.draw_actors(sc, x, y + 1 + h, split);
        if self.msg.is_empty() {
            sc.text(0, INFO, &fit(&self.cell_info(), W), FG, BLACK);
        }
    }

    /// The actors panel: a header line, then `level  actor  value`, the value live in cyan.
    fn draw_actors(&self, sc: &mut Screen, x: usize, y: usize, split: usize) {
        let c = self.cur();
        let w = LEFT_W - 2;
        let on = |r: usize| c.pane == 0 && c.row == r && self.overlays.is_empty();
        Self::line(sc, x, y, w, &format!("{:─<w$}", "─ actors "), on(split));
        let actors = self.actors();
        if actors.is_empty() {
            sc.text(x, y + 1, &fit("  none: ^ adds one", w), DIM, BLACK);
        }
        let h = PANEL - 1;
        let top = scroll(c.row.saturating_sub(split + 1), 0, h);
        const NOW: usize = 14;
        for (k, a) in actors.iter().enumerate().skip(top).take(h) {
            let yy = y + 1 + k - top;
            let text = fit(&format!(" {:<8} {}", fit(&a.level, 8), a.text), w - NOW - 1);
            let hi = on(split + 1 + k);
            Self::line(sc, x, yy, w, &format!("{text} {:>NOW$}", fit(&a.now, NOW)), hi);
            if !hi {
                sc.text(x + 1, yy, &fit(&a.level, 8), DIM, BLACK);
                sc.text(x + w - NOW, yy, &format!("{:>NOW$}", fit(&a.now, NOW)), CYAN | BRIGHT, BLACK);
            }
        }
    }

    fn draw_title_row(&self, sc: &mut Screen, x: usize, y: usize, row: ERow, hi: &dyn Fn(usize) -> bool) {
        let (m, s, text) = match (row, self.view()) {
            (ERow::Title, View::Group(p, item)) => {
                let Some(g) = self.project.patterns.get(p).and_then(|x| x.group(item)) else { return };
                (g.mute, g.solo, format!("{}  {} voices", g.name, g.voices.len()))
            }
            _ => {
                let Some(l) = self.voice(Self::row_voice(row)) else { return };
                let drivers = l.drivers.as_ref().map_or("group".to_string(), |d| d.first().map_or("none".into(), |d| d.label()));
                (l.mute, l.solo, format!("{} > {}  {} st  {drivers}", l.name, l.instrument, l.length))
            }
        };
        Self::line(sc, x, y, 1, if m { "M" } else { "·" }, hi(0));
        Self::line(sc, x + 2, y, 1, if s { "S" } else { "·" }, hi(1));
        let w = LEFT_W - 2 - 4;
        Self::line(sc, x + 4, y, w, &text, (2..=STEPS).any(hi));
    }

    /// The info line: the cursor cell in full.
    fn cell_info(&self) -> String {
        let c = self.cur();
        if let ERow::Actor(k) = self.erow() {
            return self.actors().get(k).map_or(String::new(), |a| format!("{}: {}  {}", a.level, a.text, a.now));
        }
        let ERow::Lane(vi, li) = self.erow() else { return String::new() };
        let Some(l) = self.voice(vi) else { return String::new() };
        let lane = &l.lanes[li];
        let drums = self.drums(vi);
        let default = cell_entry_text(lane.kind, &lane.default, drums);
        if c.pane != 0 || c.col == 0 {
            return format!("{}: default {default}", lane.kind.label());
        }
        let s = c.col - 1;
        let v = match lane.cell(s) {
            Some(v) => format!("{} {}", cell_entry_text(lane.kind, &v, drums), if v.mode == Mode::Latch { "latch" } else { "" }),
            None => format!("default {default}"),
        };
        let gate = if lane.kind == LaneKind::Note { if lane.gate(s) { " on" } else { " off" } } else { "" };
        format!("{} step {}{gate}: {v}", lane.kind.label(), s + 1)
    }
}

/// The range an encoder turns a lane's first axis through: a drum voice's note is a MIDI note.
fn lane_span(kind: LaneKind, drums: bool) -> (i32, i32) {
    match kind {
        LaneKind::Note if drums => (0, 127),
        LaneKind::Note => (1, 12),
        LaneKind::Sc(_) => (-100, 100),
        k => {
            let (lo, hi) = k.range();
            (lo as i32, hi as i32)
        }
    }
}

/// Three characters for a step: the value cut to fit, `-` for an off gate, `·` for empty.
/// While the pattern plays, `played` is what the step played last: shown in its place, in
/// cyan where actors moved it off the programmed value.
fn cell_text(lane: &Lane, s: usize, drums: &[DrumSound], played: Option<i16>) -> (String, u8) {
    // Output clamps velocity, length and controllers to their range; a degree past 12 is an octave up.
    let (lo, hi) = lane_span(lane.kind, !drums.is_empty());
    let played = played.map(|x| if lane.kind == LaneKind::Note { x } else { (x as i32).clamp(lo, hi) as i16 });
    let show = |mut v: Val, fg: u8| match played {
        Some(x) if x != v.a => {
            v.a = x;
            (v, CYAN | BRIGHT)
        }
        _ => (v, fg),
    };
    if lane.kind == LaneKind::Note {
        if !lane.gate(s) {
            return (" - ".into(), DIM);
        }
        let (v, fg) = show(lane.value(s), if lane.cell(s).is_some() { YELLOW | BRIGHT } else { FG });
        if !drums.is_empty() {
            return (fit(&cell_entry_text(lane.kind, &v, drums), CELL), fg);
        }
        let oct = match v.b {
            0 => String::new(),
            b if b > 0 => "'".repeat(b as usize),
            b => ",".repeat((-b) as usize),
        };
        let t = format!("{}{oct}", v.a);
        return (fit(&format!("{t:>2}"), CELL), fg);
    }
    // An empty cell plays the lane default: shown dimmed. A trigger without a cell fires nothing.
    let (v, fg) = match (lane.cell(s), lane.kind) {
        (None, LaneKind::Trigger(_)) => return (" · ".into(), DIM),
        (Some(v), LaneKind::Trigger(_)) => (v, YELLOW | BRIGHT),
        (Some(v), _) => show(v, YELLOW | BRIGHT),
        (None, _) => show(lane.default, DIM),
    };
    (fit(&format!("{:>2}", cell_entry_text(lane.kind, &v, drums)), CELL), fg)
}

/// A cell's value as typed: "3" or "3 -1" for notes (a drum voice: the sound's name, or the
/// MIDI note when the map has none for it), "4 1 0" for ratchets, else the value.
pub fn cell_entry_text(kind: LaneKind, v: &Val, drums: &[DrumSound]) -> String {
    match kind {
        LaneKind::Note if !drums.is_empty() => drums.iter().find(|d| d.note as i16 == v.a).map_or(v.a.to_string(), |d| d.name.clone()),
        LaneKind::Note if v.b != 0 => format!("{} {}", v.a, v.b),
        LaneKind::Ratchet if v.b != 0 || v.c != 0 => format!("{} {} {}", v.a, v.b, v.c),
        _ => v.text(),
    }
}

/// Reads a typed cell value for a lane of `kind`; `def` is a system lane's range. A drum
/// voice's note takes a sound's name or a MIDI note.
pub fn parse_cell(kind: LaneKind, s: &str, def: Option<ParamDef>, drums: &[DrumSound]) -> Option<Val> {
    let words: Vec<&str> = s.split_whitespace().collect();
    let num = |i: usize| words.get(i).and_then(|w| w.parse::<i16>().ok());
    match kind {
        LaneKind::Note if !drums.is_empty() => {
            let a = drums.iter().find(|d| d.name.eq_ignore_ascii_case(s.trim())).map(|d| d.note as i16).or_else(|| num(0))?;
            (words.len() == 1 && (0..=127).contains(&a)).then(|| Val::of(a))
        }
        LaneKind::Note => {
            let a = num(0)?;
            let b = if words.len() > 1 { num(1)? } else { 0 };
            ((0..=127).contains(&a) && (-4..=4).contains(&b)).then(|| Val::axes(a, b, 0))
        }
        LaneKind::Ratchet => {
            let a = num(0)?;
            let b = if words.len() > 1 { num(1)? } else { 0 };
            let c = if words.len() > 2 { num(2)? } else { 0 };
            ((1..=MAX_HITS).contains(&a) && (0..=3).contains(&b) && (0..=2).contains(&c)).then(|| Val::axes(a, b, c))
        }
        LaneKind::Sc(_) => {
            let d = def?;
            Val::parse(s, d.min, d.max)
        }
        k => {
            let (lo, hi) = k.range();
            Val::parse(s, lo, hi)
        }
    }
}

/// The collapsed view's sign for a step: the velocity of a note that plays, `-` otherwise.
fn overview_sign(l: &Loop, s: usize) -> char {
    let on = l.lanes.iter().any(|x| x.kind == LaneKind::Note && x.gate(s));
    if !on {
        return '-';
    }
    let vel = l.lanes.iter().find(|x| x.kind == LaneKind::Velocity).map_or(100, |x| x.value(s).resolve(100));
    vel_sign(vel)
}
