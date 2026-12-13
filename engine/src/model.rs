//! Project data: books of 8 x 8 pages whose slots hold songs, chains and patterns. A song
//! lists chain slots, a chain lists pattern slots, a pattern holds its loops, a loop holds
//! lanes of step cells. Pure data: no I/O.

use serde::{Deserialize, Serialize};

pub const STEPS: usize = 32;
pub const SLOTS: usize = 64;
pub const MAX_LOOPS: usize = 32;
pub const MAX_CC_LANES: usize = 8;
pub const NAME_MAX: usize = 9;
pub const TICKS_PER_STEP: u64 = 6;
pub const MAX_GATE_TICKS: i16 = 192;
pub const MAX_HITS: i16 = 8;
/// One per target lane: four note lanes plus the CC lanes.
pub const MAX_MODS: usize = 4 + MAX_CC_LANES;
pub const MAX_EVENTS: usize = 8;
/// Song grid in steps: the default length of new patterns and loops, and the chain screen's
/// cell.
pub const DEFAULT_GRID: u8 = 16;
/// Pages that play at once in one chain; blocks on further pages stay silent.
pub const MAX_ROWS: usize = 16;
pub const SWING_MIN: u8 = 50;
pub const SWING_MAX: u8 = 75;
pub const TEMPO_MIN: u32 = 20_000;
pub const TEMPO_MAX: u32 = 300_000;
pub const DEFAULT_TEMPO: u32 = 120_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cell {
    Empty,
    /// Value for this step only; the lane reverts at the next step.
    Lock(i16),
    /// Value from this step on, until the next step with a value (reset at loop start).
    Latch(i16),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lane {
    pub default: i16,
    pub cells: Vec<Cell>,
}

impl Lane {
    pub fn new(default: i16) -> Self {
        Lane { default, cells: vec![Cell::Empty; STEPS] }
    }

    pub fn cell(&self, step: usize) -> Cell {
        self.cells.get(step).copied().unwrap_or(Cell::Empty)
    }

    /// The step's own value, or the default where it has none.
    pub fn value(&self, step: usize) -> i16 {
        match self.cell(step) {
            Cell::Lock(v) | Cell::Latch(v) => v,
            Cell::Empty => self.default,
        }
    }

    pub fn set(&mut self, step: usize, cell: Cell) {
        if let Some(c) = self.cells.get_mut(step) {
            *c = cell;
        }
    }

    /// Files from other versions may carry a different step count.
    fn normalise(&mut self) {
        self.cells.resize(STEPS, Cell::Empty);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScaleKind {
    Major,
    Minor,
    Dorian,
    MajorPentatonic,
    MinorPentatonic,
    Chromatic,
}

impl ScaleKind {
    pub const ALL: [ScaleKind; 6] = [
        ScaleKind::Major,
        ScaleKind::Minor,
        ScaleKind::Dorian,
        ScaleKind::MajorPentatonic,
        ScaleKind::MinorPentatonic,
        ScaleKind::Chromatic,
    ];

    pub fn intervals(self) -> &'static [u8] {
        match self {
            ScaleKind::Major => &[0, 2, 4, 5, 7, 9, 11],
            ScaleKind::Minor => &[0, 2, 3, 5, 7, 8, 10],
            ScaleKind::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            ScaleKind::MajorPentatonic => &[0, 2, 4, 7, 9],
            ScaleKind::MinorPentatonic => &[0, 3, 5, 7, 10],
            ScaleKind::Chromatic => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ScaleKind::Major => "major",
            ScaleKind::Minor => "minor",
            ScaleKind::Dorian => "dorian",
            ScaleKind::MajorPentatonic => "maj pent",
            ScaleKind::MinorPentatonic => "min pent",
            ScaleKind::Chromatic => "chromatic",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scale {
    /// Pitch class of the root, 0 = C.
    pub root: u8,
    pub kind: ScaleKind,
}

pub const NOTE_NAMES: [&str; 12] = ["c", "c#", "d", "d#", "e", "f", "f#", "g", "g#", "a", "a#", "b"];

impl Scale {
    pub fn len(&self) -> usize {
        self.kind.intervals().len()
    }

    /// MIDI note of a degree (1-based) in an octave. Octave 0 starts at the root above C3 (60).
    pub fn note(&self, degree: i16, octave: i16) -> i32 {
        let iv = self.kind.intervals();
        let d = (degree as i32 - 1).clamp(0, iv.len() as i32 - 1) as usize;
        60 + self.root as i32 % 12 + iv[d] as i32 + 12 * octave as i32
    }

    pub fn contains(&self, note: i32) -> bool {
        let pc = (note - self.root as i32).rem_euclid(12) as u8;
        self.kind.intervals().contains(&pc)
    }

    /// Nearest note of this scale; on a tie the lower one wins.
    pub fn snap(&self, note: i32) -> i32 {
        for dist in 0..=6 {
            if self.contains(note - dist) {
                return note - dist;
            }
            if self.contains(note + dist) {
                return note + dist;
            }
        }
        note
    }

    pub fn label(&self) -> String {
        format!("{} {}", NOTE_NAMES[self.root as usize % 12], self.kind.name())
    }
}

/// Note name with C3 = 60, e.g. 62 -> "d3".
pub fn note_name(n: i32) -> String {
    format!("{}{}", NOTE_NAMES[n.rem_euclid(12) as usize], n.div_euclid(12) - 2)
}

/// Parses "d2", "c#3", "eb-1" (C3 = 60) or a plain MIDI number.
pub fn parse_note(s: &str) -> Option<i32> {
    let s = s.trim().to_lowercase();
    if let Ok(n) = s.parse::<i32>() {
        return (0..=127).contains(&n).then_some(n);
    }
    let mut chars = s.chars();
    let pc = match chars.next()? {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let rest: String = chars.collect();
    let (pc, oct) = match rest.strip_prefix('#') {
        Some(o) => (pc + 1, o),
        None => match rest.strip_prefix('b') {
            Some(o) if !o.is_empty() => (pc - 1, o),
            _ => (pc, rest.as_str()),
        },
    };
    let oct: i32 = oct.parse().ok()?;
    let n = (oct + 2) * 12 + pc;
    (0..=127).contains(&n).then_some(n)
}

/// A named destination: loops send to it by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instrument {
    pub name: String,
    /// Matched as a case-insensitive substring of the port name.
    pub port: String,
    /// 1..=16.
    pub channel: u8,
    /// Named sounds of a drum instrument. Loops sending here pick drums by these names.
    #[serde(default)]
    pub drums: Vec<DrumSound>,
}

impl Instrument {
    pub fn new(name: &str, port: &str, channel: u8) -> Self {
        Instrument { name: name.into(), port: port.into(), channel, drums: Vec::new() }
    }
}

/// One sound of a drum instrument and the note that plays it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrumSound {
    pub name: String,
    pub note: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcLane {
    pub cc: u8,
    pub lane: Lane,
}

/// A lane a modulator can move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Pitch,
    Velocity,
    Length,
    Drum,
    Cc(u8),
}

impl Target {
    pub fn label(self) -> String {
        match self {
            Target::Pitch => "pitch".into(),
            Target::Velocity => "vel".into(),
            Target::Length => "len".into(),
            Target::Drum => "drum".into(),
            Target::Cc(cc) => format!("cc{cc}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    Sine,
    Triangle,
    SawUp,
    SawDown,
    Square,
    /// Random sample & hold: one seeded random value per cycle.
    Random,
}

impl Shape {
    pub const ALL: [Shape; 6] = [Shape::Sine, Shape::Triangle, Shape::SawUp, Shape::SawDown, Shape::Square, Shape::Random];

    pub fn name(self) -> &'static str {
        match self {
            Shape::Sine => "sine",
            Shape::Triangle => "tri",
            Shape::SawUp => "saw up",
            Shape::SawDown => "saw dn",
            Shape::Square => "square",
            Shape::Random => "rnd s&h",
        }
    }

    /// Output -1..1 at a phase 0..1 of the cycle; `held` is the cycle's random value.
    pub fn at(self, phase: f32, held: f32) -> f32 {
        match self {
            Shape::Sine => (phase * std::f32::consts::TAU).sin(),
            Shape::Triangle => 1.0 - 4.0 * ((phase + 0.25).fract() - 0.5).abs(),
            Shape::SawUp => 2.0 * phase - 1.0,
            Shape::SawDown => 1.0 - 2.0 * phase,
            Shape::Square => if phase < 0.5 { 1.0 } else { -1.0 },
            Shape::Random => held,
        }
    }
}

/// Cycle length in beats (tempo-synced) or frequency in Hz (free), both in hundredths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rate {
    Beats(u16),
    Hz(u16),
}

impl Rate {
    pub fn label(self) -> String {
        match self {
            Rate::Beats(h) => format!("{}b", h as f32 / 100.0),
            Rate::Hz(h) => format!("{}hz", h as f32 / 100.0),
        }
    }

    /// "4" or "0.25" = beats per cycle, "2hz" = Hz.
    pub fn parse(s: &str) -> Option<Rate> {
        let s = s.trim().to_lowercase().replace(',', ".");
        let (num, hz) = match s.strip_suffix("hz") {
            Some(n) => (n.trim().to_string(), true),
            None => (s.trim_end_matches('b').trim().to_string(), false),
        };
        let v: f32 = num.parse().ok()?;
        let h = (v * 100.0).round();
        if !(1.0..=u16::MAX as f32).contains(&h) {
            return None;
        }
        Some(if hz { Rate::Hz(h as u16) } else { Rate::Beats(h as u16) })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Retrigger {
    Off,
    /// Restarts on every step that plays a note.
    Step,
    /// Restarts at the loop's first step.
    Loop,
}

impl Retrigger {
    pub const ALL: [Retrigger; 3] = [Retrigger::Off, Retrigger::Step, Retrigger::Loop];

    pub fn name(self) -> &'static str {
        match self {
            Retrigger::Off => "off",
            Retrigger::Step => "step",
            Retrigger::Loop => "loop",
        }
    }
}

/// An LFO-style modulator on one lane. Played value = the step's value + the modulator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mod {
    pub target: Target,
    pub shape: Shape,
    pub rate: Rate,
    /// Percent of the target's span, -100..100.
    pub depth: i16,
    /// Percent of the target's span, -100..100.
    pub offset: i16,
    pub retrigger: Retrigger,
    /// Random sample & hold repeats the same values every pass until the seed changes.
    pub seed: u32,
}

impl Mod {
    pub fn new(target: Target) -> Self {
        Mod { target, shape: Shape::Sine, rate: Rate::Beats(400), depth: 50, offset: 0, retrigger: Retrigger::Off, seed: 1 }
    }

    /// Output in fractions of the target's span.
    pub fn amount(&self, shape_value: f32) -> f32 {
        (self.offset as f32 + self.depth as f32 * shape_value) / 100.0
    }
}

/// Internal events placed on the system event lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SysEvent {
    /// New random values for the named lane's modulator.
    Reseed(Target),
}

impl SysEvent {
    pub fn label(self) -> String {
        match self {
            SysEvent::Reseed(t) => format!("rs {}", t.label()),
        }
    }
}

/// Velocity shape across a ratchet's hits. A fixed set; new ramps are added here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VelRamp {
    None,
    Up,
    Down,
    Random,
}

impl VelRamp {
    pub const ALL: [VelRamp; 4] = [VelRamp::None, VelRamp::Up, VelRamp::Down, VelRamp::Random];

    pub fn from_index(i: i16) -> VelRamp {
        VelRamp::ALL[(i.max(0) as usize).min(VelRamp::ALL.len() - 1)]
    }

    pub fn name(self) -> &'static str {
        match self {
            VelRamp::None => "none",
            VelRamp::Up => "up",
            VelRamp::Down => "down",
            VelRamp::Random => "rnd",
        }
    }

    /// Percent of the step's velocity for hit `k` of `hits`; `noise` is any random number.
    pub fn percent(self, k: usize, hits: usize, noise: u32) -> i32 {
        const LOW: i32 = 40;
        let last = (hits.max(2) - 1) as i32;
        match self {
            VelRamp::None => 100,
            VelRamp::Up => LOW + (100 - LOW) * k as i32 / last,
            VelRamp::Down => 100 - (100 - LOW) * k as i32 / last,
            VelRamp::Random => LOW + (noise % (101 - LOW) as u32) as i32,
        }
    }
}

/// Pitch movement across a ratchet's hits: one scale degree per hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PitchRamp {
    None,
    Up,
    Down,
}

impl PitchRamp {
    pub const ALL: [PitchRamp; 3] = [PitchRamp::None, PitchRamp::Up, PitchRamp::Down];

    pub fn from_index(i: i16) -> PitchRamp {
        PitchRamp::ALL[(i.max(0) as usize).min(PitchRamp::ALL.len() - 1)]
    }

    pub fn name(self) -> &'static str {
        match self {
            PitchRamp::None => "none",
            PitchRamp::Up => "up",
            PitchRamp::Down => "down",
        }
    }

    pub fn degrees(self, k: usize) -> i16 {
        match self {
            PitchRamp::None => 0,
            PitchRamp::Up => k as i16,
            PitchRamp::Down => -(k as i16),
        }
    }
}

/// Small deterministic random numbers: same input, same output.
pub fn hash32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

fn lane_one() -> Lane {
    Lane::new(1)
}

fn lane_zero() -> Lane {
    Lane::new(0)
}

fn straight() -> u8 {
    SWING_MIN
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Loop {
    pub name: String,
    /// Instrument name from the routing file.
    pub dest: String,
    pub length: u8,
    pub on: Lane,
    pub degree: Lane,
    pub octave: Lane,
    pub velocity: Lane,
    /// Note length in ticks (6 per step).
    pub gate: Lane,
    /// A fixed note that replaces the pitch; -1 = none.
    pub drum: Lane,
    pub ccs: Vec<CcLane>,
    /// Ratchet hits per step, 1..MAX_HITS.
    #[serde(default = "lane_one")]
    pub ratchet: Lane,
    /// Index into `VelRamp::ALL`.
    #[serde(default = "lane_zero")]
    pub ratchet_vel: Lane,
    /// Index into `PitchRamp::ALL`.
    #[serde(default = "lane_zero")]
    pub ratchet_pitch: Lane,
    /// Overrides the pattern's swing; None follows the pattern.
    #[serde(default)]
    pub swing: Option<u8>,
    /// At most one per target lane.
    #[serde(default)]
    pub mods: Vec<Mod>,
    /// System event lane: internal events per step.
    #[serde(default)]
    pub events: Vec<Vec<SysEvent>>,
    /// Index into the pattern's groups; None for a loop of its own.
    #[serde(default)]
    pub group: Option<u8>,
    /// Voices of one group with the same number cut each other off.
    #[serde(default)]
    pub choke: Option<u8>,
    /// Live mixing state, like a desk's buttons: not saved.
    #[serde(skip)]
    pub mute: bool,
    #[serde(skip)]
    pub solo: bool,
}

impl Loop {
    pub fn new(name: &str, dest: &str) -> Self {
        Loop {
            name: name.into(),
            dest: dest.into(),
            length: 16,
            on: Lane::new(0),
            degree: Lane::new(1),
            octave: Lane::new(0),
            velocity: Lane::new(100),
            gate: Lane::new(3),
            drum: Lane::new(-1),
            ccs: Vec::new(),
            ratchet: lane_one(),
            ratchet_vel: lane_zero(),
            ratchet_pitch: lane_zero(),
            swing: None,
            mods: Vec::new(),
            events: vec![Vec::new(); STEPS],
            group: None,
            choke: None,
            mute: false,
            solo: false,
        }
    }

    /// Lanes a modulator can target: the note lanes, then each CC lane.
    pub fn targets(&self) -> Vec<Target> {
        let mut t = vec![Target::Pitch, Target::Velocity, Target::Length, Target::Drum];
        t.extend(self.ccs.iter().map(|c| Target::Cc(c.cc)));
        t
    }

    pub fn mod_index(&self, t: Target) -> Option<usize> {
        self.mods.iter().position(|m| m.target == t)
    }

    pub fn events_at(&self, step: usize) -> &[SysEvent] {
        self.events.get(step).map_or(&[], Vec::as_slice)
    }

    pub fn cc_lane(&self, cc: u8) -> Option<&Lane> {
        self.ccs.iter().find(|l| l.cc == cc).map(|l| &l.lane)
    }

    /// Creates the lane if there is room. Returns None when all CC lanes are taken.
    pub fn cc_lane_mut(&mut self, cc: u8) -> Option<&mut Lane> {
        if let Some(i) = self.ccs.iter().position(|l| l.cc == cc) {
            return Some(&mut self.ccs[i].lane);
        }
        if self.ccs.len() >= MAX_CC_LANES {
            return None;
        }
        self.ccs.push(CcLane { cc, lane: Lane::new(64) });
        self.ccs.last_mut().map(|l| &mut l.lane)
    }

    fn normalise(&mut self) {
        self.length = self.length.clamp(1, STEPS as u8);
        for l in [&mut self.on, &mut self.degree, &mut self.octave, &mut self.velocity, &mut self.gate, &mut self.drum] {
            l.normalise();
        }
        self.ccs.truncate(MAX_CC_LANES);
        for c in &mut self.ccs {
            c.lane.normalise();
        }
        for l in [&mut self.ratchet, &mut self.ratchet_vel, &mut self.ratchet_pitch] {
            l.normalise();
        }
        self.swing = self.swing.map(|s| s.clamp(SWING_MIN, SWING_MAX));
        self.mods.truncate(MAX_MODS);
        self.events.resize(STEPS, Vec::new());
        for e in &mut self.events {
            e.truncate(MAX_EVENTS);
        }
    }
}

/// Loops shown and edited together (e.g. the voices of a drum kit). Its voices are ordinary
/// loops that name the group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    /// Live mixing state for all its voices: not saved.
    #[serde(skip)]
    pub mute: bool,
    #[serde(skip)]
    pub solo: bool,
}

impl Group {
    pub fn new(name: &str) -> Self {
        Group { name: name.into(), mute: false, solo: false }
    }
}

/// One row of a pattern's loop list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopRow {
    Loop(usize),
    Group(usize),
    /// A loop inside a group.
    Voice(usize),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pattern {
    #[serde(default)]
    pub id: Id,
    pub name: String,
    /// Steps until the chain moves on.
    pub length: u8,
    /// The scale the pattern was programmed in; its degrees mean notes of this scale.
    pub home: Scale,
    pub loops: Vec<Loop>,
    /// Own swing, 50 straight .. 75; None follows the chain that plays the pattern.
    #[serde(default, rename = "own_swing")]
    pub swing: Option<u8>,
    #[serde(default)]
    pub groups: Vec<Group>,
    /// Swing as files from before chain swing stored it; `Project::normalise` converts it.
    #[serde(default, rename = "swing", skip_serializing)]
    pub old_swing: Option<u8>,
}

impl Pattern {
    pub fn new(name: &str, home: Scale) -> Self {
        Pattern { id: Id::NONE, name: name.into(), length: 16, home, loops: Vec::new(), swing: None, groups: Vec::new(), old_swing: None }
    }

    /// Any loop or group soloed: then only soloed ones play.
    pub fn any_solo(&self) -> bool {
        self.loops.iter().any(|l| l.solo) || self.groups.iter().any(|g| g.solo)
    }

    /// Whether loop `i` plays: solo wins over mute, a group's buttons cover its voices.
    pub fn audible(&self, i: usize, any_solo: bool) -> bool {
        let Some(l) = self.loops.get(i) else { return false };
        let g = l.group.and_then(|g| self.groups.get(g as usize));
        if any_solo {
            l.solo || g.is_some_and(|g| g.solo)
        } else {
            !(l.mute || g.is_some_and(|g| g.mute))
        }
    }

    /// Loops of their own first, then each group followed by its voices.
    pub fn rows(&self) -> Vec<LoopRow> {
        let mut rows: Vec<LoopRow> = (0..self.loops.len()).filter(|i| self.loops[*i].group.is_none()).map(LoopRow::Loop).collect();
        for g in 0..self.groups.len() {
            rows.push(LoopRow::Group(g));
            rows.extend(self.voices(g).map(LoopRow::Voice));
        }
        rows
    }

    /// Loop indices of a group's voices, in order.
    pub fn voices(&self, g: usize) -> impl Iterator<Item = usize> + '_ {
        (0..self.loops.len()).filter(move |i| self.loops[*i].group == Some(g as u8))
    }

    /// Removes a group with its voices; later groups move down by one.
    pub fn remove_group(&mut self, g: usize) {
        if g >= self.groups.len() {
            return;
        }
        self.groups.remove(g);
        self.loops.retain(|l| l.group != Some(g as u8));
        for l in &mut self.loops {
            if let Some(x) = l.group.filter(|x| *x as usize > g) {
                l.group = Some(x - 1);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chain {
    #[serde(default)]
    pub id: Id,
    pub name: String,
    /// Patterns placed on the chain's timeline; each sits on the row of its pattern's page.
    #[serde(default)]
    pub blocks: Vec<Block>,
    /// Loop and cue markers at step positions.
    #[serde(default)]
    pub marks: Vec<Mark>,
    /// Swing of the patterns that follow the chain: 50 straight .. 75.
    #[serde(default = "straight")]
    pub swing: u8,
    /// The pattern list of files from before timelines; `Project::normalise` converts it.
    #[serde(default, rename = "entries", skip_serializing)]
    pub old_entries: Vec<ChainItem>,
}

impl Chain {
    /// A new chain loops: a loop in at its start and a loop out at its end, which follows
    /// the end as blocks are appended.
    pub fn new(name: &str) -> Self {
        Chain {
            id: Id::NONE,
            name: name.into(),
            blocks: Vec::new(),
            marks: vec![Mark { step: 0, kind: Marker::LoopIn }, Mark { step: 0, kind: Marker::LoopOut }],
            swing: SWING_MIN,
            old_entries: Vec::new(),
        }
    }

    pub fn patterns(&self) -> impl Iterator<Item = Id> + '_ {
        self.blocks.iter().map(|b| b.pattern)
    }
}

/// One appearance of a pattern on a chain's timeline (a DAW's clip). Editing the pattern
/// changes all its blocks; moving or deleting a block touches only that one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub pattern: Id,
    /// Absolute step in the chain, so a chain plays the same in every song.
    pub start: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub step: u32,
    pub kind: Marker,
}

/// One entry of a chain list as files from before timelines stored it: a pattern, or a marker
/// between patterns. Untagged, so files from before markers (plain references) still load.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ChainItem {
    Pattern(Id),
    Marker(Marker),
}

impl ChainItem {
    pub fn pattern(&self) -> Option<Id> {
        match self {
            ChainItem::Pattern(r) => Some(*r),
            ChainItem::Marker(_) => None,
        }
    }

    pub fn pattern_mut(&mut self) -> Option<&mut Id> {
        match self {
            ChainItem::Pattern(r) => Some(r),
            ChainItem::Marker(_) => None,
        }
    }
}

/// Playback reaching a loop out goes back to the loop in before it, until the player stops.
/// A cue marks where `.` and the song's end return to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Marker {
    LoopIn,
    LoopOut,
    Cue,
}

impl Marker {
    pub fn label(self) -> &'static str {
        match self {
            Marker::LoopIn => "loop in",
            Marker::LoopOut => "loop out",
            Marker::Cue => "cue",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Song {
    #[serde(default)]
    pub id: Id,
    pub name: String,
    /// The playing scale: every pattern snaps to it.
    pub scale: Scale,
    pub entries: Vec<Id>,
    /// 0 in files from before song tempo; `Project::normalise` fills it.
    #[serde(default)]
    pub tempo_milli: u32,
    /// Steps per grid cell: new patterns and loops get it as their length.
    #[serde(default = "default_grid")]
    pub grid: u8,
}

fn default_grid() -> u8 {
    DEFAULT_GRID
}

impl Song {
    pub fn new(name: &str, scale: Scale, tempo_milli: u32) -> Self {
        Song { id: Id::NONE, name: name.into(), scale, entries: Vec::new(), tempo_milli, grid: DEFAULT_GRID }
    }
}

/// A song (or one pattern) as the sequencer plays it: every block at its song step. Built
/// outside the timing path whenever the project changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Timeline {
    pub placed: Vec<Placed>,
    /// The chains in order, each at its song step.
    pub parts: Vec<Part>,
    /// Loop outs: reaching the first step jumps to the second.
    pub jumps: Vec<(u64, u64)>,
    /// Cue markers at song steps.
    pub cues: Vec<u64>,
    pub len: u64,
    /// Steps per grid cell, for jumps and the position shown.
    pub grid: u64,
    /// Starts again at its end (a pattern being edited) instead of stopping.
    pub repeat: bool,
}

/// One block on the song's timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub pattern: Id,
    pub start: u64,
    pub end: u64,
    /// Playback row: the pattern's page, counted among the pages its chain uses.
    pub row: u8,
    /// The chain's swing, for a pattern that follows it.
    pub swing: u8,
    /// Instruments its loops send to, one bit per instrument index below 64.
    pub insts: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub chain: Id,
    pub start: u64,
    pub len: u64,
}

impl Timeline {
    /// The chain playing at song step `at`.
    pub fn part_at(&self, at: u64) -> Option<&Part> {
        self.parts.iter().rev().find(|p| p.start <= at)
    }

    /// Where `.` and the song's end return to from `at`: the nearest cue at or before it in
    /// the same chain, else the chain's start.
    pub fn cue_of(&self, at: u64) -> u64 {
        let Some(p) = self.part_at(at) else { return 0 };
        self.cues.iter().copied().filter(|c| *c >= p.start && *c <= at).max().unwrap_or(p.start)
    }
}

/// Hidden identity of a pattern, chain or song, unique within its kind in a project. Every
/// reference points to an ID; the grid slot is only where the element is shown. 0 is none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct Id(pub u32);

impl Id {
    pub const NONE: Id = Id(0);

    /// The ID an element gets from the slot it sat in when files referenced slots. Old
    /// references to that slot read as the same ID, so they need no rewriting.
    pub fn from_slot(r: SlotRef) -> Id {
        Id(r.page as u32 * SLOTS as u32 + r.slot as u32 + 1)
    }
}

/// Reads an ID, or a slot reference as files from before IDs wrote it.
impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Id, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Id(u32),
            Slot(SlotRef),
        }
        Ok(match Raw::deserialize(d)? {
            Raw::Id(n) => Id(n),
            Raw::Slot(r) => Id::from_slot(r),
        })
    }
}

/// Patterns, chains and songs: what a book holds.
pub trait Element {
    fn id(&self) -> Id;
    fn set_id(&mut self, id: Id);
}

macro_rules! element {
    ($($t:ty),*) => {$(
        impl Element for $t {
            fn id(&self) -> Id {
                self.id
            }
            fn set_id(&mut self, id: Id) {
                self.id = id;
            }
        }
    )*};
}
element!(Pattern, Chain, Song);

/// Page (0 = main page) and slot (0..64, row-major) in a book.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SlotRef {
    pub page: u16,
    pub slot: u8,
}

impl SlotRef {
    pub const FIRST: SlotRef = SlotRef { page: 0, slot: 0 };
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page<T> {
    pub name: String,
    /// The library import this page came with; empty for the project's own pages.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    pub slots: Vec<Option<T>>,
}

impl<T> Page<T> {
    pub fn new(name: &str) -> Self {
        Page { name: name.into(), folder: String::new(), slots: (0..SLOTS).map(|_| None).collect() }
    }

    /// "drums", or "demo/drums" for a page that came with the import "demo".
    pub fn label(&self) -> String {
        if self.folder.is_empty() { self.name.clone() } else { format!("{}/{}", self.folder, self.name) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Book<T> {
    pub pages: Vec<Page<T>>,
}

impl<T> Book<T> {
    pub fn new() -> Self {
        Book { pages: vec![Page::new("main")] }
    }

    /// The element shown in slot `r`.
    pub fn at(&self, r: SlotRef) -> Option<&T> {
        self.pages.get(r.page as usize)?.slots.get(r.slot as usize)?.as_ref()
    }

    pub fn at_mut(&mut self, r: SlotRef) -> Option<&mut T> {
        self.pages.get_mut(r.page as usize)?.slots.get_mut(r.slot as usize)?.as_mut()
    }

    pub fn put(&mut self, r: SlotRef, v: Option<T>) {
        if let Some(s) = self.pages.get_mut(r.page as usize).and_then(|p| p.slots.get_mut(r.slot as usize)) {
            *s = v;
        }
    }

    pub fn filled(&self) -> impl Iterator<Item = (SlotRef, &T)> {
        self.pages.iter().enumerate().flat_map(|(p, page)| {
            page.slots.iter().enumerate().filter_map(move |(s, v)| {
                v.as_ref().map(|v| (SlotRef { page: p as u16, slot: s as u8 }, v))
            })
        })
    }

}

impl<T: Element> Book<T> {
    pub fn get(&self, id: Id) -> Option<&T> {
        self.pages.iter().flat_map(|p| p.slots.iter().flatten()).find(|v| v.id() == id && id != Id::NONE)
    }

    pub fn get_mut(&mut self, id: Id) -> Option<&mut T> {
        self.pages.iter_mut().flat_map(|p| p.slots.iter_mut().flatten()).find(|v| v.id() == id && id != Id::NONE)
    }

    /// The slot the element with `id` is shown in.
    pub fn find(&self, id: Id) -> Option<SlotRef> {
        self.filled().find(|(_, v)| v.id() == id && id != Id::NONE).map(|(r, _)| r)
    }

    /// The ID of the element in slot `r`.
    pub fn id_at(&self, r: SlotRef) -> Option<Id> {
        self.at(r).map(Element::id)
    }

    /// One more than the highest ID in use.
    pub fn next_id(&self) -> Id {
        Id(self.filled().map(|(_, v)| v.id().0).max().unwrap_or(0) + 1)
    }

    /// Puts `v` into slot `r` under a new ID and returns it.
    pub fn insert(&mut self, r: SlotRef, mut v: T) -> Id {
        let id = self.next_id();
        v.set_id(id);
        self.put(r, Some(v));
        id
    }

    fn normalise(&mut self) {
        if self.pages.is_empty() {
            self.pages.push(Page::new("main"));
        }
        for p in &mut self.pages {
            p.slots.resize_with(SLOTS, || None);
        }
        assign_slot_ids(&mut self.pages);
    }
}

/// Elements from before IDs get the ID of the slot they sit in, which is what their old
/// references read as.
pub fn assign_slot_ids<T: Element>(pages: &mut [Page<T>]) {
    for (p, page) in pages.iter_mut().enumerate() {
        for (s, v) in page.slots.iter_mut().enumerate() {
            if let Some(v) = v.as_mut().filter(|v| v.id() == Id::NONE) {
                v.set_id(Id::from_slot(SlotRef { page: p as u16, slot: s as u8 }));
            }
        }
    }
}

impl<T> Default for Book<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Focus {
    pub song: Id,
    pub chain: Id,
    pub pattern: Id,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Pattern,
    Chain,
    Song,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Pattern => "pattern",
            Kind::Chain => "chain",
            Kind::Song => "song",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// Tempo as files from before song tempo stored it; `normalise` moves it to the songs.
    #[serde(default, rename = "tempo_milli", skip_serializing)]
    pub old_tempo: Option<u32>,
    pub patterns: Book<Pattern>,
    pub chains: Book<Chain>,
    pub songs: Book<Song>,
    /// The project's song sequence.
    pub setlist: Vec<Id>,
    pub focus: Focus,
    /// The project's rig. Empty in files from before per-project routing; the engine then
    /// fills it from its routing file.
    #[serde(default)]
    pub instruments: Vec<Instrument>,
}

impl Project {
    /// One song, one chain, one pattern with one loop, all in the first slot and in focus.
    pub fn new(instrument: &str) -> Self {
        let scale = Scale { root: 0, kind: ScaleKind::Major };
        let mut pattern = Pattern::new("pat1", scale);
        pattern.loops.push(Loop::new("loop1", instrument));
        Project::with_pattern(pattern, scale)
    }

    pub fn with_pattern(pattern: Pattern, scale: Scale) -> Self {
        let a1 = SlotRef::FIRST;
        let mut p = Project {
            old_tempo: None,
            patterns: Book::new(),
            chains: Book::new(),
            songs: Book::new(),
            setlist: Vec::new(),
            focus: Focus { song: Id::NONE, chain: Id::NONE, pattern: Id::NONE },
            instruments: Vec::new(),
        };
        let pat = p.patterns.insert(a1, pattern);
        let chain = p.chains.insert(a1, Chain::new("chain1"));
        p.append_block(chain, pat);
        let song = p.songs.insert(a1, Song { entries: vec![chain], ..Song::new("song1", scale, DEFAULT_TEMPO) });
        p.setlist.push(song);
        p.focus = Focus { song, chain, pattern: pat };
        p
    }

    pub fn focused_song(&self) -> Option<&Song> {
        self.songs.get(self.focus.song)
    }

    /// The tempo everything plays at: the song in focus.
    pub fn tempo_milli(&self) -> u32 {
        self.focused_song().map_or(DEFAULT_TEMPO, |s| s.tempo_milli)
    }

    /// Swing of the chain in focus, for a pattern played alone.
    pub fn focused_swing(&self) -> u8 {
        self.chains.get(self.focus.chain).map_or(SWING_MIN, |c| c.swing)
    }

    /// The scale everything plays in: the song in focus, or C chromatic without one.
    pub fn playing_scale(&self) -> Scale {
        self.focused_song().map(|s| s.scale).unwrap_or(Scale { root: 0, kind: ScaleKind::Chromatic })
    }

    /// Name of the element shown in slot `r`.
    pub fn name_at(&self, kind: Kind, r: SlotRef) -> Option<&str> {
        match kind {
            Kind::Pattern => self.patterns.at(r).map(|v| v.name.as_str()),
            Kind::Chain => self.chains.at(r).map(|v| v.name.as_str()),
            Kind::Song => self.songs.at(r).map(|v| v.name.as_str()),
        }
    }

    pub fn name_of(&self, kind: Kind, id: Id) -> Option<&str> {
        match kind {
            Kind::Pattern => self.patterns.get(id).map(|v| v.name.as_str()),
            Kind::Chain => self.chains.get(id).map(|v| v.name.as_str()),
            Kind::Song => self.songs.get(id).map(|v| v.name.as_str()),
        }
    }

    pub fn id_at(&self, kind: Kind, r: SlotRef) -> Option<Id> {
        match kind {
            Kind::Pattern => self.patterns.id_at(r),
            Kind::Chain => self.chains.id_at(r),
            Kind::Song => self.songs.id_at(r),
        }
    }

    pub fn find(&self, kind: Kind, id: Id) -> Option<SlotRef> {
        match kind {
            Kind::Pattern => self.patterns.find(id),
            Kind::Chain => self.chains.find(id),
            Kind::Song => self.songs.find(id),
        }
    }

    /// Whether another element of `kind` than `except` is already called `name`.
    pub fn name_taken(&self, kind: Kind, name: &str, except: Id) -> bool {
        let taken = |id: Id, n: &str| id != except && n == name;
        match kind {
            Kind::Pattern => self.patterns.filled().any(|(_, v)| taken(v.id, &v.name)),
            Kind::Chain => self.chains.filled().any(|(_, v)| taken(v.id, &v.name)),
            Kind::Song => self.songs.filled().any(|(_, v)| taken(v.id, &v.name)),
        }
    }

    pub fn page_count(&self, kind: Kind) -> usize {
        match kind {
            Kind::Pattern => self.patterns.pages.len(),
            Kind::Chain => self.chains.pages.len(),
            Kind::Song => self.songs.pages.len(),
        }
    }

    pub fn page_name(&self, kind: Kind, page: usize) -> &str {
        let n = match kind {
            Kind::Pattern => self.patterns.pages.get(page).map(|p| &p.name),
            Kind::Chain => self.chains.pages.get(page).map(|p| &p.name),
            Kind::Song => self.songs.pages.get(page).map(|p| &p.name),
        };
        n.map(String::as_str).unwrap_or("")
    }

    /// The page's name with its import folder, e.g. "demo/drums".
    pub fn page_label(&self, kind: Kind, page: usize) -> String {
        match kind {
            Kind::Pattern => self.patterns.pages.get(page).map(Page::label),
            Kind::Chain => self.chains.pages.get(page).map(Page::label),
            Kind::Song => self.songs.pages.get(page).map(Page::label),
        }
        .unwrap_or_default()
    }

    pub fn page_folder(&self, kind: Kind, page: usize) -> &str {
        let f = match kind {
            Kind::Pattern => self.patterns.pages.get(page).map(|p| &p.folder),
            Kind::Chain => self.chains.pages.get(page).map(|p| &p.folder),
            Kind::Song => self.songs.pages.get(page).map(|p| &p.folder),
        };
        f.map(String::as_str).unwrap_or("")
    }

    /// The grid of the song in focus.
    pub fn grid(&self) -> u8 {
        self.focused_song().map_or(DEFAULT_GRID, |s| s.grid)
    }

    pub fn pattern_len(&self, id: Id) -> u64 {
        self.patterns.get(id).map_or(0, |p| p.length as u64)
    }

    /// The page a pattern sits on, which is its row on chain timelines.
    pub fn page_of(&self, id: Id) -> Option<u16> {
        self.patterns.find(id).map(|r| r.page)
    }

    /// The pattern pages a chain uses, in page order: its rows.
    pub fn chain_rows(&self, c: &Chain) -> Vec<u16> {
        let mut rows: Vec<u16> = c.patterns().filter_map(|id| self.page_of(id)).collect();
        rows.sort_unstable();
        rows.dedup();
        rows
    }

    fn block_end(&self, b: &Block) -> u64 {
        b.start as u64 + self.pattern_len(b.pattern)
    }

    /// Where the chain ends: its last block's end, or a loop out after it.
    pub fn chain_len(&self, c: &Chain) -> u64 {
        let blocks = c.blocks.iter().map(|b| self.block_end(b)).max().unwrap_or(0);
        let outs = c.marks.iter().filter(|m| m.kind == Marker::LoopOut).map(|m| m.step as u64).max().unwrap_or(0);
        blocks.max(outs)
    }

    /// Places a block. A loop out sitting at the chain's end follows the end.
    pub fn place_block(&mut self, chain: Id, pattern: Id, start: u64) {
        let Some(c) = self.chains.get(chain) else { return };
        let old = c.blocks.iter().map(|b| self.block_end(b)).max().unwrap_or(0);
        let new = old.max(start + self.pattern_len(pattern));
        let Some(c) = self.chains.get_mut(chain) else { return };
        c.blocks.push(Block { pattern, start: start as u32 });
        if new > old {
            for m in c.marks.iter_mut().filter(|m| m.kind == Marker::LoopOut && m.step as u64 == old) {
                m.step = new as u32;
            }
        }
    }

    /// Snap to last: after the last block on the pattern's own row.
    pub fn append_block(&mut self, chain: Id, pattern: Id) {
        let row = self.page_of(pattern);
        let Some(c) = self.chains.get(chain) else { return };
        let start = c.blocks.iter().filter(|b| self.page_of(b.pattern) == row).map(|b| self.block_end(b)).max().unwrap_or(0);
        self.place_block(chain, pattern, start);
    }

    /// Everything that would break if the element `r` went away: parents that list it, the
    /// setlist, and the focus.
    pub fn users(&self, kind: Kind, r: Id) -> Vec<String> {
        let mut u = Vec::new();
        match kind {
            Kind::Pattern => {
                for (_, c) in self.chains.filled() {
                    if c.patterns().any(|p| p == r) {
                        u.push(format!("chain {}", c.name));
                    }
                }
            }
            Kind::Chain => {
                for (_, s) in self.songs.filled() {
                    if s.entries.contains(&r) {
                        u.push(format!("song {}", s.name));
                    }
                }
            }
            Kind::Song => {
                if self.setlist.contains(&r) {
                    u.push("project song sequence".into());
                }
            }
        }
        let focused = match kind {
            Kind::Pattern => self.focus.pattern,
            Kind::Chain => self.focus.chain,
            Kind::Song => self.focus.song,
        };
        if focused == r {
            u.push(format!("{} focus", kind.name()));
        }
        u
    }

    /// Users of any slot on a page, for the delete-page check.
    pub fn page_users(&self, kind: Kind, page: u16) -> Vec<String> {
        let mut u = Vec::new();
        for slot in 0..SLOTS as u8 {
            let Some(id) = self.id_at(kind, SlotRef { page, slot }) else { continue };
            let name = self.name_of(kind, id).unwrap_or("");
            for x in self.users(kind, id) {
                u.push(format!("{name}: {x}"));
            }
        }
        u
    }

    /// Index of the instrument a loop sends to, by name.
    pub fn instrument_index(&self, name: &str) -> Option<usize> {
        self.instruments.iter().position(|i| i.name == name)
    }

    /// The drum map of the instrument a loop sends to; empty if it has none.
    pub fn drums(&self, dest: &str) -> &[DrumSound] {
        self.instrument_index(dest).map_or(&[], |i| &self.instruments[i].drums)
    }

    /// Points every loop that sends to `old` at `new`.
    pub fn rename_instrument(&mut self, old: &str, new: &str) {
        for page in &mut self.patterns.pages {
            for p in page.slots.iter_mut().flatten() {
                for l in p.loops.iter_mut().filter(|l| l.dest == old) {
                    l.dest = new.into();
                }
            }
        }
    }

    /// Adds one chain to a timeline at song step `at`; returns its length.
    fn add_chain(&self, chain: Id, at: u64, t: &mut Timeline) -> u64 {
        let Some(c) = self.chains.get(chain) else { return 0 };
        let len = self.chain_len(c);
        if len == 0 {
            return 0;
        }
        let rows = self.chain_rows(c);
        for b in &c.blocks {
            let Some(row) = self.page_of(b.pattern).and_then(|p| rows.iter().position(|r| *r == p)) else { continue };
            if row >= MAX_ROWS {
                continue;
            }
            let insts = self.patterns.get(b.pattern).map_or(0, |p| {
                p.loops.iter().filter_map(|l| self.instrument_index(&l.dest)).filter(|i| *i < 64).fold(0u64, |m, i| m | 1 << i)
            });
            let start = at + b.start as u64;
            t.placed.push(Placed { pattern: b.pattern, start, end: start + self.pattern_len(b.pattern), row: row as u8, swing: c.swing, insts });
        }
        // Each loop out pairs with the nearest unused loop in before it; an empty loop is
        // ignored.
        let mut marks: Vec<Mark> = c.marks.clone();
        marks.sort_by_key(|m| m.step);
        let mut open: Option<u64> = None;
        for m in marks {
            let step = m.step as u64;
            match m.kind {
                Marker::LoopIn => open = Some(step),
                Marker::LoopOut => {
                    if let Some(from) = open.take().filter(|f| *f < step) {
                        t.jumps.push((at + step, at + from));
                    }
                }
                Marker::Cue => t.cues.push(at + step),
            }
        }
        t.parts.push(Part { chain, start: at, len });
        len
    }

    /// The song's chains one after another.
    pub fn song_timeline(&self, song: Id, t: &mut Timeline) {
        *t = Timeline { grid: self.songs.get(song).map_or(DEFAULT_GRID, |s| s.grid) as u64, ..Timeline::default() };
        let Some(s) = self.songs.get(song) else { return };
        let mut at = 0;
        for c in &s.entries {
            at += self.add_chain(*c, at, t);
        }
        t.len = at;
    }

    /// One pattern on repeat, with the swing of the chain in focus.
    pub fn pattern_timeline(&self, pattern: Id, t: &mut Timeline) {
        *t = Timeline { grid: self.grid() as u64, repeat: true, ..Timeline::default() };
        let len = self.pattern_len(pattern);
        if len == 0 {
            return;
        }
        let insts = self.patterns.get(pattern).map_or(0, |p| {
            p.loops.iter().filter_map(|l| self.instrument_index(&l.dest)).filter(|i| *i < 64).fold(0u64, |m, i| m | 1 << i)
        });
        t.placed.push(Placed { pattern, start: 0, end: len, row: 0, swing: self.focused_swing(), insts });
        t.parts.push(Part { chain: Id::NONE, start: 0, len });
        t.len = len;
    }

    /// Repairs files written by other versions: page sizes, step counts, lengths.
    pub fn normalise(&mut self) {
        self.patterns.normalise();
        self.chains.normalise();
        self.songs.normalise();
        let tempo = self.old_tempo.take().unwrap_or(DEFAULT_TEMPO);
        for s in self.songs.pages.iter_mut().flat_map(|p| p.slots.iter_mut().flatten()) {
            if s.tempo_milli == 0 {
                s.tempo_milli = tempo;
            }
            s.tempo_milli = s.tempo_milli.clamp(TEMPO_MIN, TEMPO_MAX);
        }
        for s in self.songs.pages.iter_mut().flat_map(|p| p.slots.iter_mut().flatten()) {
            s.grid = s.grid.clamp(1, STEPS as u8);
        }
        // Chain lists from before timelines: patterns end to end, markers where they stood.
        let lens: Vec<(Id, u32)> = self.patterns.filled().map(|(_, p)| (p.id, p.length.clamp(1, STEPS as u8) as u32)).collect();
        for c in self.chains.pages.iter_mut().flat_map(|p| p.slots.iter_mut().flatten()) {
            c.swing = c.swing.clamp(SWING_MIN, SWING_MAX);
            let mut at = 0;
            for e in std::mem::take(&mut c.old_entries) {
                match e {
                    ChainItem::Pattern(id) => {
                        let Some((_, len)) = lens.iter().find(|(p, _)| *p == id) else { continue };
                        c.blocks.push(Block { pattern: id, start: at });
                        at += len;
                    }
                    ChainItem::Marker(kind) => c.marks.push(Mark { step: at, kind }),
                }
            }
        }
        for page in &mut self.patterns.pages {
            for p in page.slots.iter_mut().flatten() {
                p.length = p.length.clamp(1, STEPS as u8);
                // Straight swing in older files becomes "follows the chain".
                if let Some(old) = p.old_swing.take() {
                    p.swing = (old != SWING_MIN).then_some(old);
                }
                p.swing = p.swing.map(|s| s.clamp(SWING_MIN, SWING_MAX));
                p.loops.truncate(MAX_LOOPS);
                let groups = p.groups.len();
                for l in &mut p.loops {
                    l.normalise();
                    l.group = l.group.filter(|g| (*g as usize) < groups);
                }
            }
        }
    }
}

/// A Euclidean rhythm: `pulses` hits spread as evenly as possible over `steps`, shifted
/// later by `rotation` steps. Repeated across a loop, cut at the loop's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Euclid {
    pub steps: u8,
    pub pulses: u8,
    pub rotation: u8,
}

impl Euclid {
    /// The figure over `steps` (Bjorklund's algorithm, as in Toussaint's Euclidean rhythms:
    /// 3 of 8 is x..x..x., 5 of 8 is x.xx.xx.), shifted later by `rotation`.
    pub fn figure(&self) -> Vec<bool> {
        let n = self.steps.clamp(1, STEPS as u8) as usize;
        let k = (self.pulses as usize).min(n);
        let mut a: Vec<Vec<bool>> = vec![vec![true]; k];
        let mut b: Vec<Vec<bool>> = vec![vec![false]; n - k];
        // Pair the hit groups with the rest groups until one rest group or none is left;
        // every round shortens b, so at most n rounds.
        while b.len() > 1 && !a.is_empty() {
            let m = a.len().min(b.len());
            let rest = if a.len() > m { a.split_off(m) } else { b.split_off(m) };
            for (x, y) in a.iter_mut().zip(b.drain(..)) {
                x.extend(y);
            }
            b = rest;
        }
        let base: Vec<bool> = a.into_iter().chain(b).flatten().collect();
        let r = self.rotation as usize % n;
        (0..n).map(|i| base[(i + n - r) % n]).collect()
    }

    /// Whether step `i` of the loop is a hit: the figure repeats from step 1.
    pub fn hit(&self, i: usize) -> bool {
        let f = self.figure();
        f[i % f.len()]
    }

    /// Writes the figure into the On lane over the loop's length: hits on, the rest off.
    pub fn write(&self, l: &mut Loop) {
        let f = self.figure();
        for s in 0..(l.length as usize).min(STEPS) {
            l.on.set(s, Cell::Lock(f[s % f.len()] as i16));
        }
    }
}

/// Keeps a name within NAME_MAX characters.
pub fn clip_name(s: &str) -> String {
    s.chars().take(NAME_MAX).collect()
}

/// "bass" -> "bass2", "bass2" -> "bass3"; stays within NAME_MAX by cutting the stem.
pub fn next_name(name: &str) -> String {
    let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let n: u32 = name[stem.len()..].parse().unwrap_or(1) + 1;
    let num = n.to_string();
    let keep = NAME_MAX.saturating_sub(num.len());
    format!("{}{}", stem.chars().take(keep).collect::<String>(), num)
}
