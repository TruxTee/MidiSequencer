//! Step parameters and their global preset lists. A preset is what a step key writes.

use crate::model::{note_name, parse_note, PitchRamp, VelRamp, MAX_GATE_TICKS, MAX_HITS};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Param {
    On,
    Pitch,
    Velocity,
    Length,
    Drum,
    Cc,
    /// System events; the choices come from the loop's modulators.
    Event,
    Ratchet,
}

impl Param {
    /// In F-key order: F1 is On.
    pub const ALL: [Param; 8] =
        [Param::On, Param::Pitch, Param::Velocity, Param::Length, Param::Drum, Param::Cc, Param::Event, Param::Ratchet];

    /// Additional dimensions beside the primary value. One: Home and End step it down and up.
    /// Two: Home cycles the first, End the second.
    pub fn dims(self) -> &'static [Dim] {
        match self {
            Param::Pitch => &[Dim::Octave],
            Param::Cc => &[Dim::CcMode],
            Param::Ratchet => &[Dim::VelRamp, Dim::PitchRamp],
            _ => &[],
        }
    }

    pub fn index(self) -> usize {
        Param::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }

    pub fn label(self) -> &'static str {
        match self {
            Param::On => "On",
            Param::Pitch => "Pitch",
            Param::Velocity => "Vel",
            Param::Length => "Len",
            Param::Drum => "Drum",
            Param::Cc => "CC",
            Param::Event => "Evt",
            Param::Ratchet => "Rtch",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dim {
    Octave,
    CcMode,
    VelRamp,
    PitchRamp,
}

impl Dim {
    pub const ALL: [Dim; 4] = [Dim::Octave, Dim::CcMode, Dim::VelRamp, Dim::PitchRamp];

    pub fn index(self) -> usize {
        Dim::ALL.iter().position(|d| *d == self).unwrap_or(0)
    }

    pub fn range(self) -> (i16, i16) {
        match self {
            Dim::Octave => (OCTAVE_MIN, OCTAVE_MAX),
            Dim::CcMode => (0, CcMode::ALL.len() as i16 - 1),
            Dim::VelRamp => (0, VelRamp::ALL.len() as i16 - 1),
            Dim::PitchRamp => (0, PitchRamp::ALL.len() as i16 - 1),
        }
    }

    /// Drawer heading text for a value.
    pub fn label(self, v: i16) -> String {
        match self {
            Dim::Octave => format!("oct {v:+}"),
            Dim::CcMode => CcMode::from_index(v).name().into(),
            Dim::VelRamp => format!("vel {}", VelRamp::from_index(v).name()),
            Dim::PitchRamp => format!("pch {}", PitchRamp::from_index(v).name()),
        }
    }

    /// Compact mark appended to a value, empty for the neutral setting.
    pub fn mark(self, v: i16) -> String {
        match self {
            Dim::Octave if v != 0 => format!("{v:+}"),
            Dim::VelRamp => ["", "/", "\\", "?"][VelRamp::from_index(v) as usize].into(),
            Dim::PitchRamp => ["", "^", "v"][PitchRamp::from_index(v) as usize].into(),
            _ => String::new(),
        }
    }
}

/// How a CC value is written: for one step, from a step on, or as the lane's default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CcMode {
    Lock,
    Latch,
    Constant,
}

impl CcMode {
    pub const ALL: [CcMode; 3] = [CcMode::Lock, CcMode::Latch, CcMode::Constant];

    pub fn from_index(i: i16) -> CcMode {
        CcMode::ALL[(i.max(0) as usize).min(CcMode::ALL.len() - 1)]
    }

    pub fn name(self) -> &'static str {
        match self {
            CcMode::Lock => "lock",
            CcMode::Latch => "latch",
            CcMode::Constant => "constant",
        }
    }
}

pub const OCTAVE_MIN: i16 = -3;
pub const OCTAVE_MAX: i16 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Single(i16),
    Cc { cc: u8, value: i16 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Presets {
    /// Scale degrees. (On has no presets: a step key toggles it.)
    pub pitch: Vec<i16>,
    pub velocity: Vec<i16>,
    /// Ticks, 6 per step.
    pub length: Vec<i16>,
    pub drum: Vec<i16>,
    pub cc: Vec<(u8, i16)>,
    /// Hits per step.
    pub ratchet: Vec<i16>,
    /// Selected preset per parameter, in `Param::ALL` order.
    pub selected: Vec<usize>,
    /// Value per additional dimension, in `Dim::ALL` order.
    pub dims: Vec<i16>,
}

impl Default for Presets {
    fn default() -> Self {
        Presets {
            pitch: vec![1, 3, 5],
            velocity: vec![100, 127, 80, 50],
            length: vec![3, 1, 6, 12, 24],
            drum: vec![36, 38, 42, 46],
            cc: vec![(74, 0), (74, 64), (74, 127)],
            ratchet: vec![1, 2, 3, 4, 6, 8],
            selected: vec![0; Param::ALL.len()],
            dims: vec![0; Dim::ALL.len()],
        }
    }
}

impl Presets {
    /// Files from other versions may have fewer parameters or dimensions.
    pub fn normalise(&mut self) {
        self.selected.resize(Param::ALL.len(), 0);
        self.dims.resize(Dim::ALL.len(), 0);
        for d in Dim::ALL {
            let (lo, hi) = d.range();
            self.dims[d.index()] = self.dims[d.index()].clamp(lo, hi);
        }
    }

    pub fn dim(&self, d: Dim) -> i16 {
        self.dims.get(d.index()).copied().unwrap_or(0)
    }

    /// Home (`end` false) or End on a parameter, by its number of dimensions.
    /// Returns false when the parameter has none.
    pub fn dim_key(&mut self, p: Param, end: bool) -> bool {
        let (d, cycle) = match p.dims() {
            [d] => (*d, false),
            [a, b] => (if end { *b } else { *a }, true),
            _ => return false,
        };
        let (lo, hi) = d.range();
        let v = self.dim(d);
        self.dims[d.index()] = if cycle {
            if v >= hi { lo } else { v + 1 }
        } else {
            (v + if end { 1 } else { -1 }).clamp(lo, hi)
        };
        true
    }

    pub fn len(&self, p: Param) -> usize {
        match p {
            Param::On | Param::Event => 0,
            Param::Ratchet => self.ratchet.len(),
            Param::Pitch => self.pitch.len(),
            Param::Velocity => self.velocity.len(),
            Param::Length => self.length.len(),
            Param::Drum => self.drum.len(),
            Param::Cc => self.cc.len(),
        }
    }

    pub fn get(&self, p: Param, i: usize) -> Option<Value> {
        let single = |v: &Vec<i16>| v.get(i).map(|x| Value::Single(*x));
        match p {
            Param::On | Param::Event => None,
            Param::Ratchet => single(&self.ratchet),
            Param::Pitch => single(&self.pitch),
            Param::Velocity => single(&self.velocity),
            Param::Length => single(&self.length),
            Param::Drum => single(&self.drum),
            Param::Cc => self.cc.get(i).map(|(cc, value)| Value::Cc { cc: *cc, value: *value }),
        }
    }

    /// The selected preset of a parameter, if its list is not empty.
    pub fn current(&self, p: Param) -> Option<Value> {
        self.get(p, self.selected[p.index()])
    }

    /// Moves the selection on in a list of `n` choices.
    pub fn cycle(&mut self, p: Param, n: usize) {
        let s = &mut self.selected[p.index()];
        *s = if n == 0 { 0 } else { (*s + 1) % n };
    }

    /// Stores a new preset and selects it.
    pub fn add(&mut self, p: Param, v: Value) {
        match (p, v) {
            (Param::Cc, Value::Cc { cc, value }) => self.cc.push((cc, value)),
            (_, Value::Single(x)) => match p {
                Param::On | Param::Event => return,
                Param::Ratchet => self.ratchet.push(x),
                Param::Pitch => self.pitch.push(x),
                Param::Velocity => self.velocity.push(x),
                Param::Length => self.length.push(x),
                Param::Drum => self.drum.push(x),
                Param::Cc => return,
            },
            _ => return,
        }
        self.selected[p.index()] = self.len(p) - 1;
    }

    /// Deletes the selected preset; the selection moves to its neighbour.
    pub fn remove_selected(&mut self, p: Param) {
        let i = self.selected[p.index()];
        if i >= self.len(p) {
            return;
        }
        match p {
            Param::On | Param::Event => return,
            Param::Ratchet => drop(self.ratchet.remove(i)),
            Param::Pitch => drop(self.pitch.remove(i)),
            Param::Velocity => drop(self.velocity.remove(i)),
            Param::Length => drop(self.length.remove(i)),
            Param::Drum => drop(self.drum.remove(i)),
            Param::Cc => drop(self.cc.remove(i)),
        }
        self.selected[p.index()] = i.min(self.len(p).saturating_sub(1));
    }

    /// Short text for one preset, as shown in drawers and the selection line.
    pub fn label(&self, p: Param, i: usize) -> String {
        match self.get(p, i) {
            None => "-".into(),
            Some(v) => value_label(p, v),
        }
    }
}

pub fn value_label(p: Param, v: Value) -> String {
    match (p, v) {
        (Param::On, Value::Single(x)) => if x != 0 { "on" } else { "off" }.into(),
        (Param::Drum, Value::Single(x)) => if x < 0 { "-".into() } else { note_name(x as i32) },
        (Param::Ratchet, Value::Single(x)) => format!("x{x}"),
        (_, Value::Single(x)) => x.to_string(),
        (_, Value::Cc { cc, value }) => format!("{cc}:{value}"),
    }
}

/// Parses a typed value for a parameter. `degrees` is the size of the home scale.
pub fn parse(p: Param, text: &str, degrees: usize) -> Result<Value, String> {
    let t = text.trim().to_lowercase();
    let num = |lo: i16, hi: i16| -> Result<Value, String> {
        match t.parse::<i16>() {
            Ok(x) if (lo..=hi).contains(&x) => Ok(Value::Single(x)),
            _ => Err(format!("enter {lo}..{hi}")),
        }
    };
    match p {
        Param::On => Err("On has no values: step keys toggle".into()),
        Param::Event => Err("events come from the loop's modulators".into()),
        Param::Ratchet => num(1, MAX_HITS),
        Param::Pitch => num(1, degrees as i16).map_err(|_| format!("home scale has degrees 1..{degrees}")),
        Param::Velocity => num(1, 127),
        Param::Length => num(1, MAX_GATE_TICKS),
        Param::Drum => parse_note(&t).map(|n| Value::Single(n as i16)).ok_or_else(|| "enter a note (d2) or 0..127".into()),
        Param::Cc => {
            let mut it = t.split_whitespace();
            let (Some(a), Some(b), None) = (it.next(), it.next(), it.next()) else {
                return Err("enter \"cc value\", e.g. 74 100".into());
            };
            match (a.parse::<u8>(), b.parse::<i16>()) {
                (Ok(cc), Ok(value)) if cc <= 127 && (0..=127).contains(&value) => Ok(Value::Cc { cc, value }),
                _ => Err("cc 0..127, value 0..127".into()),
            }
        }
    }
}
