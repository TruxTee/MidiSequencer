//! Lanes: one parameter of a loop over its steps. A cell is either empty (the lane's default
//! plays) or holds a value. Note lanes also hold each step's on/off gate.

use super::{Driver, ScRef, TrigRef, MAX_GATE_TICKS, MAX_HITS, STEPS};
use serde::{Deserialize, Serialize};

/// How a value relates to the setting it writes: as is, added to, or multiplied with the
/// setting's own value (never the current one, so a loop sounds the same on every pass).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Form {
    #[default]
    Abs,
    Diff,
    /// `a` in thousandths: 1050 = *1.05.
    Mult,
}

/// How long a step's value holds: for its step only, or from it until the next value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Lock,
    Latch,
}

/// A value: up to three axes (note: degree and octave; ratchet: hits, velocity ramp, pitch
/// ramp), its form and its mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Val {
    pub a: i16,
    #[serde(default)]
    pub b: i16,
    #[serde(default)]
    pub c: i16,
    #[serde(default)]
    pub form: Form,
    #[serde(default)]
    pub mode: Mode,
}

impl Val {
    pub const fn of(a: i16) -> Val {
        Val { a, b: 0, c: 0, form: Form::Abs, mode: Mode::Lock }
    }

    pub const fn axes(a: i16, b: i16, c: i16) -> Val {
        Val { a, b, c, form: Form::Abs, mode: Mode::Lock }
    }

    /// The value against the setting's own value `own`.
    pub fn resolve(&self, own: i32) -> i32 {
        match self.form {
            Form::Abs => self.a as i32,
            Form::Diff => own + self.a as i32,
            Form::Mult => own * self.a as i32 / 1000,
        }
    }

    /// "64", "+10", "*0.75".
    pub fn text(&self) -> String {
        match self.form {
            Form::Abs => self.a.to_string(),
            Form::Diff => format!("{:+}", self.a),
            Form::Mult => {
                let s = format!("*{:.3}", self.a as f32 / 1000.0);
                s.trim_end_matches('0').trim_end_matches('.').to_string()
            }
        }
    }

    /// Reads "64", "+10", "-3" or "*0.75" within `lo..=hi` (for absolute values).
    pub fn parse(s: &str, lo: i16, hi: i16) -> Option<Val> {
        let s = s.trim().replace(',', ".");
        if let Some(m) = s.strip_prefix('*') {
            let x: f32 = m.parse().ok()?;
            return (0.0..=32.0).contains(&x).then(|| Val { form: Form::Mult, ..Val::of((x * 1000.0).round() as i16) });
        }
        if s.starts_with('+') || (s.starts_with('-') && lo >= 0) {
            let d: i16 = s.trim_start_matches('+').parse().ok()?;
            return Some(Val { form: Form::Diff, ..Val::of(d) });
        }
        let v: i16 = s.parse().ok()?;
        (lo..=hi).contains(&v).then(|| Val::of(v))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LaneKind {
    /// Degree and octave, or a drum sound's note when the instrument has a drum map. Holds the
    /// steps' on/off gates.
    Note,
    Velocity,
    /// Note length in ticks (6 per step).
    Length,
    Cc(u8),
    /// Hits per step, velocity ramp, pitch ramp.
    Ratchet,
    /// A system controller: a setting the lane writes.
    Sc(ScRef),
    /// A trigger system controller: fires once on each step that holds a value.
    Trigger(TrigRef),
}

/// The step programming functions, in F-key order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Func {
    On,
    Note,
    Vel,
    Len,
    Cc,
    Rtch,
    Sys,
}

impl Func {
    /// Storage order: preset lists are kept per function in this order.
    pub const ALL: [Func; 7] = [Func::On, Func::Note, Func::Vel, Func::Len, Func::Cc, Func::Rtch, Func::Sys];
    /// The F-key row, F1 first. Separate from `ALL`, so moving a key leaves stored presets alone.
    pub const KEYS: [Func; 7] = [Func::On, Func::Note, Func::Vel, Func::Len, Func::Rtch, Func::Cc, Func::Sys];

    pub fn label(self) -> &'static str {
        match self {
            Func::On => "On",
            Func::Note => "Note",
            Func::Vel => "Vel",
            Func::Len => "Len",
            Func::Cc => "CC",
            Func::Rtch => "Rtch",
            Func::Sys => "Sys",
        }
    }

    pub fn index(self) -> usize {
        Func::ALL.iter().position(|f| *f == self).unwrap_or(0)
    }

    /// Whether a lane of `kind` is this function's lane.
    pub fn fits(self, kind: LaneKind) -> bool {
        matches!(
            (self, kind),
            (Func::On | Func::Note, LaneKind::Note)
                | (Func::Vel, LaneKind::Velocity)
                | (Func::Len, LaneKind::Length)
                | (Func::Cc, LaneKind::Cc(_))
                | (Func::Rtch, LaneKind::Ratchet)
                | (Func::Sys, LaneKind::Sc(_) | LaneKind::Trigger(_))
        )
    }
}

impl LaneKind {
    /// The function a lane of this kind is programmed with (note lanes: Note).
    pub fn func(self) -> Func {
        match self {
            LaneKind::Note => Func::Note,
            LaneKind::Velocity => Func::Vel,
            LaneKind::Length => Func::Len,
            LaneKind::Cc(_) => Func::Cc,
            LaneKind::Ratchet => Func::Rtch,
            LaneKind::Sc(_) | LaneKind::Trigger(_) => Func::Sys,
        }
    }

    pub fn label(self) -> String {
        match self {
            LaneKind::Note => "note".into(),
            LaneKind::Velocity => "vel".into(),
            LaneKind::Length => "len".into(),
            LaneKind::Cc(n) => format!("cc{n}"),
            LaneKind::Ratchet => "rtch".into(),
            LaneKind::Sc(r) => r.label(),
            LaneKind::Trigger(t) => t.label(),
        }
    }

    /// Range of the first axis for absolute values (notes: degrees are checked against the
    /// scale elsewhere).
    pub fn range(self) -> (i16, i16) {
        match self {
            LaneKind::Note => (0, 127),
            LaneKind::Velocity => (1, 127),
            LaneKind::Length => (1, MAX_GATE_TICKS),
            LaneKind::Cc(_) => (0, 127),
            LaneKind::Ratchet => (1, MAX_HITS),
            LaneKind::Sc(_) => (i16::MIN, i16::MAX),
            LaneKind::Trigger(_) => (0, 1),
        }
    }

    /// Default of a new lane: never silent (velocity at least 1, one step long, degree 1).
    pub fn default_val(self) -> Val {
        match self {
            LaneKind::Note => Val::axes(1, 0, 0),
            LaneKind::Velocity => Val::of(100),
            LaneKind::Length => Val::of(6),
            LaneKind::Cc(_) => Val::of(64),
            LaneKind::Ratchet => Val::axes(1, 0, 0),
            LaneKind::Sc(_) => Val { form: Form::Diff, ..Val::of(0) },
            LaneKind::Trigger(_) => Val::of(0),
        }
    }
}

/// A connection of a lane to a matrix bus, with a gain in hundredths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// The song's 8 x 8 matrix, else the pattern's 4 x 4.
    pub song: bool,
    pub bus: u8,
    pub gain: i16,
}

impl Link {
    pub fn label(&self, input: bool) -> String {
        let name = match (self.song, input) {
            (true, true) => "in",
            (true, false) => "out",
            (false, true) => "pin",
            (false, false) => "pout",
        };
        format!("{name}{} x{:.2}", self.bus + 1, self.gain as f32 / 100.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lane {
    /// Identity within its loop: generators point at lanes by it.
    pub uid: u8,
    pub kind: LaneKind,
    pub default: Val,
    pub cells: Vec<Option<Val>>,
    /// Note lanes: each step's on/off. Empty for other kinds.
    #[serde(default)]
    pub gates: Vec<bool>,
    /// Own driver list; None follows the loop's.
    #[serde(default)]
    pub drivers: Option<Vec<Driver>>,
    /// The matrix input this lane feeds.
    #[serde(default)]
    pub send: Option<Link>,
    /// Matrix outputs added to this lane.
    #[serde(default)]
    pub takes: Vec<Link>,
}

impl Lane {
    pub fn new(uid: u8, kind: LaneKind) -> Self {
        Lane {
            uid,
            kind,
            default: kind.default_val(),
            cells: vec![None; STEPS],
            gates: if kind == LaneKind::Note { vec![false; STEPS] } else { Vec::new() },
            drivers: None,
            send: None,
            takes: Vec::new(),
        }
    }

    pub fn cell(&self, step: usize) -> Option<Val> {
        self.cells.get(step).copied().flatten()
    }

    /// The step's value, or the default where it has none.
    pub fn value(&self, step: usize) -> Val {
        self.cell(step).unwrap_or(self.default)
    }

    pub fn set(&mut self, step: usize, v: Option<Val>) {
        if let Some(c) = self.cells.get_mut(step) {
            *c = v;
        }
    }

    pub fn gate(&self, step: usize) -> bool {
        self.gates.get(step).copied().unwrap_or(false)
    }

    pub fn set_gate(&mut self, step: usize, on: bool) {
        if let Some(g) = self.gates.get_mut(step) {
            *g = on;
        }
    }
}
