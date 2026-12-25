//! The parts that act on loops and lanes: drivers (which step plays), generators (values that
//! move), note effects (notes in, notes out), the matrices, and the system controllers that
//! address settings. Every kind declares its settings as data (`ParamDef`), so editing,
//! system lanes and the sequencer read them the same way.

use serde::{Deserialize, Serialize};

/// Settings per part.
pub const P: usize = 8;

/// How a setting's number reads on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    Num,
    Percent,
    /// Hundredths, e.g. 400 = "4.00".
    Hundredths,
    Choice(&'static [&'static str]),
    /// 0 reads as the word given (e.g. "loop" for "follow the loop length").
    ZeroIs(&'static str),
    /// Negative divides, positive multiplies (clock divider).
    Rate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParamDef {
    pub name: &'static str,
    pub min: i16,
    pub max: i16,
    pub default: i16,
    pub show: Show,
}

impl ParamDef {
    const fn new(name: &'static str, min: i16, max: i16, default: i16, show: Show) -> Self {
        ParamDef { name, min, max, default, show }
    }

    pub fn text(&self, v: i16) -> String {
        match self.show {
            Show::Num => v.to_string(),
            Show::Percent => format!("{v}%"),
            Show::Hundredths => format!("{:.2}", v as f32 / 100.0),
            Show::Choice(c) => c.get(v.max(0) as usize).copied().unwrap_or("?").into(),
            Show::ZeroIs(w) if v == 0 => w.into(),
            Show::ZeroIs(_) => v.to_string(),
            Show::Rate if v < 0 => format!("/{}", -v),
            Show::Rate => format!("x{v}"),
        }
    }

    /// Next value for Return on a choice, or `v` stepped by `by` within the range.
    pub fn step(&self, v: i16, by: i16) -> i16 {
        match self.show {
            Show::Choice(_) => {
                let n = self.max - self.min + 1;
                self.min + (v - self.min + by).rem_euclid(n)
            }
            _ => (v + by).clamp(self.min, self.max),
        }
    }

    /// A typed value: a number, or a choice's name.
    pub fn parse(&self, s: &str) -> Option<i16> {
        let s = s.trim().to_lowercase();
        if let Show::Choice(c) = self.show
            && let Some(i) = c.iter().position(|x| *x == s) {
                return Some(i as i16);
            }
        let v = if let Show::Hundredths = self.show {
            (s.replace(',', ".").parse::<f32>().ok()? * 100.0).round() as i32
        } else {
            s.trim_start_matches(['x', '/']).parse::<i32>().ok()? * if s.starts_with('/') { -1 } else { 1 }
        };
        (self.min as i32..=self.max as i32).contains(&v).then_some(v as i16)
    }

    pub fn clamp(&self, v: i32) -> i16 {
        v.clamp(self.min as i32, self.max as i32) as i16
    }

    /// The value as -1..1 of the range.
    pub fn norm(&self, v: i16) -> f32 {
        let span = (self.max - self.min).max(1) as f32;
        (v - self.min) as f32 / span * 2.0 - 1.0
    }

    /// -1..1 of the range back to a value.
    pub fn denorm(&self, x: f32) -> i16 {
        let span = (self.max - self.min) as f32;
        self.clamp((self.min as f32 + (x.clamp(-1.0, 1.0) + 1.0) / 2.0 * span).round() as i32)
    }
}

/// A kind of part with its declared settings.
pub trait PartKind: Copy + Eq + 'static {
    const ALL: &'static [Self];
    fn name(self) -> &'static str;
    fn params(self) -> &'static [ParamDef];
}

/// One part: its kind, an on/off switch (punch-in), and its settings in `kind.params()` order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part<K> {
    pub kind: K,
    pub on: bool,
    pub p: [i16; P],
}

impl<K: PartKind> Part<K> {
    pub fn new(kind: K) -> Self {
        let mut p = [0; P];
        for (i, d) in kind.params().iter().enumerate().take(P) {
            p[i] = d.default;
        }
        Part { kind, on: true, p }
    }

    pub fn get(&self, i: usize) -> i16 {
        self.p.get(i).copied().unwrap_or(0)
    }

    /// Short text: kind and settings, e.g. "euclid 16 4 0".
    pub fn label(&self) -> String {
        let mut s = self.kind.name().to_string();
        for (i, d) in self.kind.params().iter().enumerate().take(3) {
            s.push(' ');
            s.push_str(&d.text(self.get(i)));
        }
        s
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DriverKind {
    /// Fires every step; its own length can differ from the loop's.
    Step,
    /// Fires on the pulses of a Euclidean figure; each pulse plays the next step.
    Euclid,
    /// Fires every n steps, or n times per step.
    Divider,
    /// Plays steps in a seeded shuffle, with repeats, reverses and bursts.
    Remix,
    /// One of the song's drivers sd1..sd8.
    Song,
}

const STEP_P: &[ParamDef] = &[ParamDef::new("length", 0, 32, 0, Show::ZeroIs("loop"))];
const EUCLID_P: &[ParamDef] = &[
    ParamDef::new("steps", 1, 32, 16, Show::Num),
    ParamDef::new("pulses", 0, 32, 4, Show::Num),
    ParamDef::new("rotation", 0, 31, 0, Show::Num),
];
const DIVIDER_P: &[ParamDef] = &[ParamDef::new("rate", -8, 8, -2, Show::Rate)];
const REMIX_P: &[ParamDef] = &[
    ParamDef::new("jumps", 0, 100, 50, Show::Percent),
    ParamDef::new("burst", 1, 8, 1, Show::Num),
    ParamDef::new("seed", 0, 999, 1, Show::Num),
];
const SONGDRV_P: &[ParamDef] = &[ParamDef::new("sd", 1, 8, 1, Show::Num)];

impl PartKind for DriverKind {
    const ALL: &'static [DriverKind] = &[DriverKind::Step, DriverKind::Euclid, DriverKind::Divider, DriverKind::Remix, DriverKind::Song];
    fn name(self) -> &'static str {
        match self {
            DriverKind::Step => "step",
            DriverKind::Euclid => "euclid",
            DriverKind::Divider => "divider",
            DriverKind::Remix => "remix",
            DriverKind::Song => "song",
        }
    }
    fn params(self) -> &'static [ParamDef] {
        match self {
            DriverKind::Step => STEP_P,
            DriverKind::Euclid => EUCLID_P,
            DriverKind::Divider => DIVIDER_P,
            DriverKind::Remix => REMIX_P,
            DriverKind::Song => SONGDRV_P,
        }
    }
}

pub type Driver = Part<DriverKind>;

/// When a driver fires: the loop step to play and the hits within the step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fire {
    pub pos: usize,
    pub hits: u8,
}

/// The figure of a Euclidean rhythm (Bjorklund's algorithm, as in Toussaint: 3 of 8 is
/// x..x..x., 5 of 8 is x.xx.xx.), shifted later by `rotation`. Writes into `out`, returns the
/// figure's length.
pub fn euclid(steps: usize, pulses: usize, rotation: usize, out: &mut [bool; 32]) -> usize {
    let n = steps.clamp(1, 32);
    let k = pulses.min(n);
    // Bresenham form: a hit where the running count of k/n crosses a whole number. Gives the
    // same necklace as Bjorklund's algorithm, starting on a hit; its rotation can differ.
    let mut base = [false; 32];
    for (i, b) in base.iter_mut().enumerate().take(n) {
        *b = k > 0 && (i * k) % n < k;
    }
    let r = rotation % n;
    for (i, o) in out.iter_mut().enumerate().take(n) {
        *o = base[(i + n - r) % n];
    }
    n
}

impl Driver {
    /// What this driver does at block step `s` of a loop of `len` steps. Stateless: a driver
    /// switched in or out always lands where it would be. `song` resolves a song driver.
    pub fn fire(&self, s: u64, len: usize, song: &[Option<Driver>]) -> Option<Fire> {
        let len = len.max(1);
        match self.kind {
            DriverKind::Step => {
                let own = self.get(0) as usize;
                let l = if own == 0 { len } else { own };
                Some(Fire { pos: (s % l as u64) as usize % len, hits: 1 })
            }
            DriverKind::Euclid => {
                let mut f = [false; 32];
                let n = euclid(self.get(0) as usize, self.get(1) as usize, self.get(2) as usize, &mut f) as u64;
                if !f[(s % n) as usize] {
                    return None;
                }
                let per = f[..n as usize].iter().filter(|x| **x).count() as u64;
                let before = f[..(s % n) as usize].iter().filter(|x| **x).count() as u64;
                Some(Fire { pos: ((s / n * per + before) % len as u64) as usize, hits: 1 })
            }
            DriverKind::Divider => {
                let r = self.get(0);
                if r < 0 {
                    let d = (-r) as u64;
                    s.is_multiple_of(d).then(|| Fire { pos: ((s / d) % len as u64) as usize, hits: 1 })
                } else {
                    Some(Fire { pos: (s % len as u64) as usize, hits: r.clamp(1, 8) as u8 })
                }
            }
            DriverKind::Remix => {
                let seed = self.get(2) as u32;
                let h = super::hash32(seed.wrapping_mul(7919) ^ super::hash32(s as u32));
                let jump = (h % 100) < self.get(0) as u32;
                let here = (s % len as u64) as usize;
                // A jump shuffles, repeats the step before, or mirrors: a run of mirrored
                // steps plays backwards. Steps without a jump play where they would.
                let pos = match (jump, super::hash32(h ^ 0xa5) % 3) {
                    (false, _) => here,
                    (true, 0) => (super::hash32(h) % len as u32) as usize,
                    (true, 1) => (here + len - 1) % len,
                    (true, _) => len - 1 - here,
                };
                let burst = self.get(1).clamp(1, 8) as u8;
                let hits = if jump && burst > 1 { 1 + (super::hash32(h ^ 0x55) % burst as u32) as u8 } else { 1 };
                Some(Fire { pos, hits })
            }
            DriverKind::Song => {
                let k = (self.get(0) - 1).clamp(0, 7) as usize;
                match song.get(k).copied().flatten() {
                    Some(d) if d.on && d.kind != DriverKind::Song => d.fire(s, len, &[]),
                    _ => None,
                }
            }
        }
    }

    /// Whether the driver counts as switched on: a song driver also needs the song's switch.
    pub fn active(&self, song: &[Option<Driver>]) -> bool {
        self.on && (self.kind != DriverKind::Song || song.get((self.get(0) - 1).clamp(0, 7) as usize).copied().flatten().is_some_and(|d| d.on))
    }
}

/// The lowest switched-on driver of a list decides; a list without one does not move.
pub fn drive(list: &[Driver], s: u64, len: usize, song: &[Option<Driver>]) -> Option<Fire> {
    let d = list.iter().rev().find(|d| d.active(song))?;
    d.fire(s, len, song)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GenKind {
    /// Today's modulators: shapes, rate in beats or Hz, retrigger.
    Lfo,
    /// A new seeded value each time it advances.
    Random,
    /// A loop of bits that moves one place per advance; the bit coming round may flip.
    Turing,
}

pub const SHAPES: &[&str] = &["sine", "tri", "saw up", "saw dn", "square", "s&h"];
pub const ADVANCE: &[&str] = &["step", "pulse"];
const LFO_P: &[ParamDef] = &[
    ParamDef::new("depth", -100, 100, 50, Show::Percent),
    ParamDef::new("offset", -100, 100, 0, Show::Percent),
    ParamDef::new("shape", 0, 5, 0, Show::Choice(SHAPES)),
    ParamDef::new("rate", 1, 6400, 400, Show::Hundredths),
    ParamDef::new("unit", 0, 1, 0, Show::Choice(&["beats", "hz"])),
    ParamDef::new("retrig", 0, 2, 0, Show::Choice(&["off", "step", "loop"])),
    ParamDef::new("seed", 0, 999, 1, Show::Num),
];
const RANDOM_P: &[ParamDef] = &[
    ParamDef::new("depth", -100, 100, 50, Show::Percent),
    ParamDef::new("offset", -100, 100, 0, Show::Percent),
    ParamDef::new("advance", 0, 1, 0, Show::Choice(ADVANCE)),
    ParamDef::new("seed", 0, 999, 1, Show::Num),
];
const TURING_P: &[ParamDef] = &[
    ParamDef::new("depth", -100, 100, 100, Show::Percent),
    ParamDef::new("offset", -100, 100, 0, Show::Percent),
    ParamDef::new("advance", 0, 1, 0, Show::Choice(ADVANCE)),
    ParamDef::new("seed", 0, 999, 1, Show::Num),
    ParamDef::new("length", 2, 16, 8, Show::Num),
    ParamDef::new("change", 0, 100, 10, Show::Percent),
];

/// Indices shared by every generator kind.
pub const GEN_DEPTH: usize = 0;
pub const GEN_OFFSET: usize = 1;

impl PartKind for GenKind {
    const ALL: &'static [GenKind] = &[GenKind::Lfo, GenKind::Random, GenKind::Turing];
    fn name(self) -> &'static str {
        match self {
            GenKind::Lfo => "lfo",
            GenKind::Random => "random",
            GenKind::Turing => "turing",
        }
    }
    fn params(self) -> &'static [ParamDef] {
        match self {
            GenKind::Lfo => LFO_P,
            GenKind::Random => RANDOM_P,
            GenKind::Turing => TURING_P,
        }
    }
}

/// A generator instance: a part plus the lane it moves (by the lane's uid).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Generator {
    pub part: Part<GenKind>,
    pub lane: u8,
}

impl Generator {
    /// The setting index of "advance" (step or pulse), or None for kinds that run in time.
    pub fn advance_index(&self) -> Option<usize> {
        self.part.kind.params().iter().position(|d| d.name == "advance")
    }

    pub fn seed(&self) -> u32 {
        let i = self.part.kind.params().iter().position(|d| d.name == "seed").unwrap_or(0);
        self.part.get(i) as u32
    }
}

/// LFO output -1..1 at a phase 0..1 of the cycle; `held` is the cycle's random value.
pub fn shape_at(shape: i16, phase: f32, held: f32) -> f32 {
    match shape {
        0 => (phase * std::f32::consts::TAU).sin(),
        1 => 1.0 - 4.0 * ((phase + 0.25).fract() - 0.5).abs(),
        2 => 2.0 * phase - 1.0,
        3 => 1.0 - 2.0 * phase,
        4 => {
            if phase < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        _ => held,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectKind {
    Echo,
    Chance,
    Chord,
    Transpose,
    Arp,
}

pub const ARP_MODES: &[&str] = &["up", "down", "updown", "random"];
const ECHO_P: &[ParamDef] = &[
    ParamDef::new("time", 1, 96, 12, Show::Num),
    ParamDef::new("repeats", 1, 8, 3, Show::Num),
    ParamDef::new("drop", 0, 90, 30, Show::Percent),
    ParamDef::new("pitch", -7, 7, 0, Show::Num),
];
const CHANCE_P: &[ParamDef] = &[ParamDef::new("drop", 0, 100, 25, Show::Percent), ParamDef::new("seed", 0, 999, 1, Show::Num)];
const CHORD_P: &[ParamDef] = &[
    ParamDef::new("add 1", 0, 14, 2, Show::Num),
    ParamDef::new("add 2", 0, 14, 4, Show::Num),
    ParamDef::new("add 3", 0, 14, 0, Show::Num),
];
const TRANSPOSE_P: &[ParamDef] = &[ParamDef::new("degrees", -14, 14, 0, Show::Num)];
const ARP_P: &[ParamDef] = &[ParamDef::new("mode", 0, 3, 0, Show::Choice(ARP_MODES)), ParamDef::new("rate", 1, 8, 2, Show::Num)];

impl PartKind for EffectKind {
    const ALL: &'static [EffectKind] = &[EffectKind::Echo, EffectKind::Chance, EffectKind::Chord, EffectKind::Transpose, EffectKind::Arp];
    fn name(self) -> &'static str {
        match self {
            EffectKind::Echo => "echo",
            EffectKind::Chance => "chance",
            EffectKind::Chord => "chord",
            EffectKind::Transpose => "transpose",
            EffectKind::Arp => "arp",
        }
    }
    fn params(self) -> &'static [ParamDef] {
        match self {
            EffectKind::Echo => ECHO_P,
            EffectKind::Chance => CHANCE_P,
            EffectKind::Chord => CHORD_P,
            EffectKind::Transpose => TRANSPOSE_P,
            EffectKind::Arp => ARP_P,
        }
    }
}

pub type Effect = Part<EffectKind>;

/// Crossings between inputs and outputs, in hundredths (-100..100), row = input.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Matrix {
    pub n: usize,
    pub cross: Vec<i16>,
}

impl Matrix {
    pub fn new(n: usize) -> Self {
        Matrix { n, cross: vec![0; n * n] }
    }

    pub fn get(&self, input: usize, output: usize) -> i16 {
        self.cross.get(input * self.n + output).copied().unwrap_or(0)
    }

    pub fn set(&mut self, input: usize, output: usize, v: i16) {
        let n = self.n;
        if let Some(c) = self.cross.get_mut(input * n + output) {
            *c = v.clamp(-100, 100);
        }
    }
}

/// A setting a system lane can write, relative to the loop the lane sits in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScRef {
    Tempo,
    ChainSwing,
    PatternSwing,
    LoopSwing,
    /// The loop's own drivers: switch, and setting k.
    DriverOn(u8),
    Driver(u8, u8),
    /// The drivers of the loop's group.
    GroupDriverOn(u8),
    GroupDriver(u8, u8),
    SongDriverOn(u8),
    SongDriver(u8, u8),
    GenOn(u8),
    Gen(u8, u8),
    EffectOn(u8),
    Effect(u8, u8),
    PatternCross(u8, u8),
    SongCross(u8, u8),
}

const ON_OFF: ParamDef = ParamDef::new("on", 0, 1, 1, Show::Choice(&["off", "on"]));
const SWING: ParamDef = ParamDef::new("swing", 50, 75, 50, Show::Num);
const TEMPO: ParamDef = ParamDef::new("tempo", 20, 300, 120, Show::Num);
const CROSS: ParamDef = ParamDef::new("cross", -100, 100, 0, Show::Num);

impl ScRef {
    /// Short name for lane labels.
    pub fn label(&self) -> String {
        match *self {
            ScRef::Tempo => "tempo".into(),
            ScRef::ChainSwing => "ch swing".into(),
            ScRef::PatternSwing => "pt swing".into(),
            ScRef::LoopSwing => "lp swing".into(),
            ScRef::DriverOn(k) => format!("drv{} on", k + 1),
            ScRef::Driver(k, p) => format!("drv{}.{}", k + 1, p + 1),
            ScRef::GroupDriverOn(k) => format!("grp{} on", k + 1),
            ScRef::GroupDriver(k, p) => format!("grp{}.{}", k + 1, p + 1),
            ScRef::SongDriverOn(k) => format!("sd{} on", k + 1),
            ScRef::SongDriver(k, p) => format!("sd{}.{}", k + 1, p + 1),
            ScRef::GenOn(k) => format!("gen{} on", k + 1),
            ScRef::Gen(k, p) => format!("gen{}.{}", k + 1, p + 1),
            ScRef::EffectOn(k) => format!("fx{} on", k + 1),
            ScRef::Effect(k, p) => format!("fx{}.{}", k + 1, p + 1),
            ScRef::PatternCross(i, o) => format!("p{}>{}", i + 1, o + 1),
            ScRef::SongCross(i, o) => format!("s{}>{}", i + 1, o + 1),
        }
    }

    /// The range of the setting, given the part it addresses (None if the part is missing).
    pub fn def(&self, part: Option<&[ParamDef]>) -> Option<ParamDef> {
        Some(match *self {
            ScRef::Tempo => TEMPO,
            ScRef::ChainSwing | ScRef::PatternSwing | ScRef::LoopSwing => SWING,
            ScRef::DriverOn(_) | ScRef::GroupDriverOn(_) | ScRef::SongDriverOn(_) | ScRef::GenOn(_) | ScRef::EffectOn(_) => ON_OFF,
            ScRef::Driver(_, p) | ScRef::GroupDriver(_, p) | ScRef::SongDriver(_, p) | ScRef::Gen(_, p) | ScRef::Effect(_, p) => *part?.get(p as usize)?,
            ScRef::PatternCross(..) | ScRef::SongCross(..) => CROSS,
        })
    }
}

/// A one-shot action a trigger SC fires.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrigRef {
    /// New random values for generator k of the loop.
    Reseed(u8),
}

impl TrigRef {
    pub fn label(&self) -> String {
        match self {
            TrigRef::Reseed(k) => format!("reseed g{}", k + 1),
        }
    }
}
