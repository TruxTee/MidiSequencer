//! Step programming presets, owned by the project: per function a list of values the step
//! keys write, the selected one, and the further axes cycled with `-` and `+`.

use crate::model::{Form, Func, Mode, Val};
use serde::{Deserialize, Serialize};

/// A further axis of a function, beside its preset list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Octave,
    /// Lock, latch, constant.
    WriteMode,
    VelRamp,
    PitchRamp,
}

pub const VEL_RAMPS: &[&str] = &["none", "up", "down", "random"];
pub const PITCH_RAMPS: &[&str] = &["none", "up", "down"];
pub const WRITE_MODES: &[&str] = &["lock", "latch", "const"];

impl Axis {
    pub const ALL: [Axis; 4] = [Axis::Octave, Axis::WriteMode, Axis::VelRamp, Axis::PitchRamp];

    pub fn range(self) -> (i16, i16) {
        match self {
            Axis::Octave => (-2, 2),
            Axis::WriteMode => (0, 2),
            Axis::VelRamp => (0, VEL_RAMPS.len() as i16 - 1),
            Axis::PitchRamp => (0, PITCH_RAMPS.len() as i16 - 1),
        }
    }

    pub fn index(self) -> usize {
        Axis::ALL.iter().position(|a| *a == self).unwrap_or(0)
    }

    pub fn text(self, v: i16) -> String {
        let pick = |l: &[&str]| l.get(v.max(0) as usize).copied().unwrap_or("?").to_string();
        match self {
            Axis::Octave => format!("oct {v:+}"),
            Axis::WriteMode => pick(WRITE_MODES),
            Axis::VelRamp => format!("vel {}", pick(VEL_RAMPS)),
            Axis::PitchRamp => format!("pch {}", pick(PITCH_RAMPS)),
        }
    }
}

/// The further axes of a function. One axis: `-`/`+` step it down/up. Two: `-` cycles the
/// first, `+` the second.
pub fn axes(f: Func) -> &'static [Axis] {
    match f {
        Func::Note => &[Axis::Octave],
        Func::Cc | Func::Sys => &[Axis::WriteMode],
        Func::Rtch => &[Axis::VelRamp, Axis::PitchRamp],
        Func::On | Func::Vel | Func::Len => &[],
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presets {
    /// Per function in `Func::ALL` order; On has none. Sys presets are percent of the
    /// controller's range.
    pub lists: Vec<Vec<Val>>,
    pub selected: Vec<usize>,
    /// Per axis in `Axis::ALL` order.
    pub axes: Vec<i16>,
}

impl Default for Presets {
    fn default() -> Self {
        let v = |xs: &[i16]| xs.iter().map(|x| Val::of(*x)).collect::<Vec<_>>();
        Presets {
            lists: vec![
                Vec::new(),
                v(&[1, 2, 3, 4, 5]),
                v(&[40, 64, 90, 110, 127]),
                v(&[3, 6, 12, 24]),
                v(&[0, 32, 64, 96, 127]),
                v(&[2, 3, 4, 6, 8]),
                v(&[0, 25, 50, 75, 100]),
            ],
            selected: vec![0; Func::ALL.len()],
            axes: vec![0; Axis::ALL.len()],
        }
    }
}

impl Presets {
    pub fn list(&self, f: Func) -> &[Val] {
        self.lists.get(f.index()).map_or(&[], Vec::as_slice)
    }

    pub fn selected(&self, f: Func) -> usize {
        self.selected.get(f.index()).copied().unwrap_or(0)
    }

    pub fn current(&self, f: Func) -> Option<Val> {
        self.list(f).get(self.selected(f)).copied()
    }

    pub fn axis(&self, a: Axis) -> i16 {
        self.axes.get(a.index()).copied().unwrap_or(0)
    }

    /// Moves the selection on in a list of `n` choices (drum sounds count instead of presets).
    pub fn cycle(&mut self, f: Func, n: usize) {
        if let Some(s) = self.selected.get_mut(f.index()) {
            *s = if n == 0 { 0 } else { (*s + 1) % n };
        }
    }

    pub fn select(&mut self, f: Func, i: usize) {
        if let Some(s) = self.selected.get_mut(f.index()) {
            *s = i;
        }
    }

    /// `-` (up false) or `+` on a function. Returns false when it has no further axes.
    pub fn axis_key(&mut self, f: Func, up: bool) -> bool {
        let (a, cycle) = match axes(f) {
            [a] => (*a, false),
            [a, b] => (if up { *b } else { *a }, true),
            _ => return false,
        };
        let (lo, hi) = a.range();
        let v = self.axis(a);
        let new = if cycle {
            if v >= hi { lo } else { v + 1 }
        } else {
            (v + if up { 1 } else { -1 }).clamp(lo, hi)
        };
        if let Some(x) = self.axes.get_mut(a.index()) {
            *x = new;
        }
        true
    }

    /// Adds a preset after the selected one and selects it.
    pub fn add(&mut self, f: Func, v: Val) {
        let at = (self.selected(f) + 1).min(self.list(f).len());
        if let Some(l) = self.lists.get_mut(f.index()) {
            l.insert(at, v);
            self.select(f, at);
        }
    }

    pub fn replace_selected(&mut self, f: Func, v: Val) {
        let i = self.selected(f);
        if let Some(x) = self.lists.get_mut(f.index()).and_then(|l| l.get_mut(i)) {
            *x = v;
        }
    }

    pub fn remove_selected(&mut self, f: Func) {
        let i = self.selected(f);
        if let Some(l) = self.lists.get_mut(f.index())
            && i < l.len() {
                l.remove(i);
                let n = l.len();
                self.select(f, i.min(n.saturating_sub(1)));
            }
    }

    /// The write mode axis as a cell mode, or None for "constant" (sets the lane default).
    pub fn write_mode(&self) -> Option<Mode> {
        match self.axis(Axis::WriteMode) {
            0 => Some(Mode::Lock),
            1 => Some(Mode::Latch),
            _ => None,
        }
    }
}

/// Preset text for drawers and the selection line.
pub fn preset_text(f: Func, v: &Val) -> String {
    match (f, v.form) {
        (Func::Rtch, Form::Abs) => format!("x{}", v.a),
        (Func::Len, Form::Abs) => match v.a {
            3 => "1/2".into(),
            x if x % 6 == 0 => format!("{}st", x / 6),
            x => format!("{x}t"),
        },
        (Func::Sys, Form::Abs) => format!("{}%", v.a),
        _ => v.text(),
    }
}
