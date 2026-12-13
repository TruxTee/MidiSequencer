//! Pure timing core: no OS calls, no allocation in `advance`. Time is nanoseconds on any
//! monotonic clock. Plays a timeline: every row of a chain at once, one block per row, each
//! pattern for its own length, its loops wrapping at theirs. MIDI clock runs at 24 PPQN; notes
//! and CCs go through a small timed queue, so ratchet hits and swung steps can fall between
//! clock ticks.

use crate::model::{
    hash32, Cell, Id, Loop, Mod, Part, PitchRamp, Placed, Project, Rate, Retrigger, Scale, Shape, SysEvent, Target, Timeline,
    VelRamp, MAX_CC_LANES, MAX_GATE_TICKS, MAX_HITS, MAX_LOOPS, MAX_MODS, MAX_ROWS, SWING_MAX, SWING_MIN, TEMPO_MAX, TEMPO_MIN,
    TICKS_PER_STEP,
};

pub const PPQN: u64 = 24;
pub const BPM_MILLI_MIN: u32 = TEMPO_MIN;
pub const BPM_MILLI_MAX: u32 = TEMPO_MAX;
/// Upper bound on items handled per advance() call, so a stalled caller cannot spin forever.
const MAX_TICKS_PER_ADVANCE: u32 = 1024;
/// Worst case per step on a busy chain: 4 rows x 32 loops x (8 hits + 8 CCs x 2 passes) / 3,
/// with room to spare; a full queue drops items instead of allocating.
const QUEUE: usize = 4096;
/// One voice per loop per row.
const VOICES: usize = MAX_ROWS * MAX_LOOPS;
/// Span of a modulator at depth 100 %, per target.
const SPAN_VELOCITY: f32 = 127.0;
const SPAN_LENGTH: f32 = 24.0;
const SPAN_DRUM: f32 = 12.0;
const SPAN_CC: f32 = 127.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Start,
    Continue,
    Stop,
    Clock,
    NoteOn { inst: u8, note: u8, velocity: u8 },
    NoteOff { inst: u8, note: u8 },
    Cc { inst: u8, cc: u8, value: u8 },
}

/// What the timeline is built from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Song(Id),
    /// One pattern on repeat, while it is being edited.
    Pattern(Id),
}

#[derive(Clone, Copy)]
struct Sounding {
    inst: u8,
    note: u8,
    /// Which note-on this is, so a stale note-off cannot end a newer note of the same pitch.
    serial: u32,
}

#[derive(Clone, Copy)]
enum Act {
    On { v: u16, inst: u8, note: u8, velocity: u8, off_ns: u64 },
    Off { v: u16, serial: u32 },
    Cc { v: u16, inst: u8, cc: u8, value: u8 },
}

impl Act {
    fn voice(&self) -> usize {
        match *self {
            Act::On { v, .. } | Act::Off { v, .. } | Act::Cc { v, .. } => v as usize,
        }
    }
}

#[derive(Clone, Copy)]
struct Timed {
    at: u64,
    /// Push order: equal times keep it.
    order: u64,
    act: Act,
}

/// Running state of one modulator.
#[derive(Clone, Copy)]
struct ModRun {
    origin_tick: u64,
    origin_ns: u64,
    rng: u32,
    /// The model seed the random values come from; a new seed applies at the next step.
    seed: u32,
    cycle: i64,
    held: f32,
    /// Draw a new random value at the next read.
    fresh: bool,
}

const MOD_RUN: ModRun = ModRun { origin_tick: 0, origin_ns: 0, rng: 0, seed: 0, cycle: 0, held: 0.0, fresh: true };

pub struct Sequencer {
    bpm_milli: u32,
    running: bool,
    // Tick times are computed from an anchor, never accumulated, so tempo math cannot drift.
    anchor_ns: u64,
    anchor_tick: u64,
    next_tick: u64,
    source: Source,
    timeline: Timeline,
    /// The song step that plays next.
    pos: u64,
    /// The song step played last, None before the first.
    last: Option<u64>,
    /// The block each row played at the last step.
    row_block: [Option<u16>; MAX_ROWS],
    /// Instruments each row may not sound at the last step: a block on another row started
    /// later.
    silenced: [u64; MAX_ROWS],
    // Voice state, one entry per loop per row (`row * MAX_LOOPS + loop`), allocated once.
    sounding: Vec<Option<Sounding>>,
    /// (group, choke number) per voice as of its last step: playing one cuts the others of
    /// its row.
    choke: Vec<Option<(u8, u8)>>,
    serial: u32,
    queue: Vec<Timed>,
    order: u64,
    latched: Vec<[Option<i16>; MAX_CC_LANES]>,
    /// The CC lane's value before modulation, as of the last step.
    base_cc: Vec<[i16; MAX_CC_LANES]>,
    last_cc: Vec<[i16; MAX_CC_LANES]>,
    mods: Vec<[ModRun; MAX_MODS]>,
    /// Reseed events seen per modulator since the block started.
    reseeds: Vec<[u32; MAX_MODS]>,
}

impl Sequencer {
    pub fn new(bpm_milli: u32) -> Self {
        Sequencer {
            bpm_milli: bpm_milli.clamp(BPM_MILLI_MIN, BPM_MILLI_MAX),
            running: false,
            anchor_ns: 0,
            anchor_tick: 0,
            next_tick: 0,
            source: Source::Song(Id::NONE),
            timeline: Timeline::default(),
            pos: 0,
            last: None,
            row_block: [None; MAX_ROWS],
            silenced: [0; MAX_ROWS],
            sounding: vec![None; VOICES],
            choke: vec![None; VOICES],
            serial: 0,
            queue: Vec::with_capacity(QUEUE),
            order: 0,
            latched: vec![[None; MAX_CC_LANES]; VOICES],
            base_cc: vec![[0; MAX_CC_LANES]; VOICES],
            last_cc: vec![[-1; MAX_CC_LANES]; VOICES],
            mods: vec![[MOD_RUN; MAX_MODS]; VOICES],
            reseeds: vec![[0; MAX_MODS]; VOICES],
        }
    }

    pub fn bpm_milli(&self) -> u32 {
        self.bpm_milli
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn source(&self) -> Source {
        self.source
    }

    /// The song step that plays next.
    pub fn position(&self) -> u64 {
        self.pos
    }

    /// The song step played last (or the position before the first).
    pub fn current_step(&self) -> u64 {
        self.last.unwrap_or(self.pos)
    }

    /// Where `.` returns to from the current position.
    pub fn cue(&self) -> u64 {
        self.timeline.cue_of(self.current_step())
    }

    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// The chain playing, with its song step.
    pub fn part(&self) -> Option<&Part> {
        self.timeline.part_at(self.current_step())
    }

    /// The step of `pattern` that played last, if a block of it is playing.
    pub fn step_in(&self, pattern: Id) -> Option<u64> {
        let last = self.last?;
        self.row_block.iter().flatten().map(|k| self.timeline.placed[*k as usize]).find(|p| p.pattern == pattern).map(|p| last - p.start)
    }

    fn tick_time(&self, tick: u64) -> u64 {
        let ticks = (tick - self.anchor_tick) as u128;
        let ns = ticks * 60_000_000_000_000u128 / (self.bpm_milli as u128 * PPQN as u128);
        self.anchor_ns + ns as u64
    }

    /// Switches what plays. A different source starts from its beginning.
    pub fn set_source(&mut self, source: Source, project: &Project, now_ns: u64, out: &mut impl FnMut(u64, Event)) {
        if source != self.source {
            self.source = source;
            self.rebuild(project);
            self.jump(0, now_ns, out);
        } else {
            self.rebuild(project);
        }
    }

    /// Re-reads the timeline after the project changed; keeps the position where possible.
    /// Blocks are matched by index, so rows forget what they played when blocks change.
    pub fn rebuild(&mut self, project: &Project) {
        let before = self.timeline.placed.clone();
        match self.source {
            Source::Song(s) => project.song_timeline(s, &mut self.timeline),
            Source::Pattern(p) => project.pattern_timeline(p, &mut self.timeline),
        }
        if before != self.timeline.placed {
            for row in 0..MAX_ROWS {
                // A row whose block moved or went keeps its voices until the next step.
                if self.row_block[row].is_some_and(|k| before.get(k as usize) != self.timeline.placed.get(k as usize)) {
                    self.row_block[row] = None;
                }
            }
        }
        self.pos = self.pos.min(self.timeline.len.saturating_sub(1));
    }

    /// Play from the position, or continue after a pause.
    pub fn play(&mut self, now_ns: u64, out: &mut impl FnMut(u64, Event)) {
        if self.running {
            return;
        }
        self.running = true;
        self.anchor_ns = now_ns;
        self.anchor_tick = self.next_tick;
        let fresh = self.pos == 0 && self.last.is_none();
        out(now_ns, if fresh { Event::Start } else { Event::Continue });
    }

    pub fn pause(&mut self, now_ns: u64, out: &mut impl FnMut(u64, Event)) {
        if !self.running {
            return;
        }
        self.running = false;
        self.release_all(now_ns, out);
        out(now_ns, Event::Stop);
    }

    /// Moves to a song step at once. While running, it plays from the next step boundary so
    /// MIDI clock keeps its spacing.
    pub fn jump(&mut self, to: u64, now_ns: u64, out: &mut impl FnMut(u64, Event)) {
        self.release_all(now_ns, out);
        self.pos = to.min(self.timeline.len.saturating_sub(1));
        self.last = None;
        self.reset_lanes();
        if !self.running {
            self.next_tick -= self.next_tick % TICKS_PER_STEP;
            self.anchor_tick = self.next_tick;
        }
    }

    pub fn jump_to_cue(&mut self, now_ns: u64, out: &mut impl FnMut(u64, Event)) {
        self.jump(self.cue(), now_ns, out);
    }

    /// Takes effect from the next tick; ticks already played keep their times.
    pub fn set_tempo(&mut self, bpm_milli: u32) {
        let bpm_milli = bpm_milli.clamp(BPM_MILLI_MIN, BPM_MILLI_MAX);
        if self.running {
            self.anchor_ns = self.tick_time(self.next_tick);
            self.anchor_tick = self.next_tick;
        }
        self.bpm_milli = bpm_milli;
    }

    /// When the next event is due, or None while paused.
    pub fn next_due(&self) -> Option<u64> {
        let clock = self.tick_time(self.next_tick);
        self.running.then(|| self.queued().map_or(clock, |i| self.queue[i].at.min(clock)))
    }

    /// Index of the earliest queued item.
    fn queued(&self) -> Option<usize> {
        (0..self.queue.len()).min_by_key(|i| (self.queue[*i].at, self.queue[*i].order))
    }

    fn push(&mut self, at: u64, act: Act) {
        // Full queue: the item is dropped rather than allocating on the timing path.
        if self.queue.len() < QUEUE {
            self.order += 1;
            self.queue.push(Timed { at, order: self.order, act });
        }
    }

    /// Emits every event due at or before `now_ns`, each with its scheduled time. A clock
    /// tick goes before queued items of the same time.
    pub fn advance(&mut self, now_ns: u64, project: &Project, out: &mut impl FnMut(u64, Event)) {
        for _ in 0..MAX_TICKS_PER_ADVANCE {
            if !self.running {
                return;
            }
            let clock = self.tick_time(self.next_tick);
            if let Some(i) = self.queued().filter(|i| self.queue[*i].at < clock && self.queue[*i].at <= now_ns) {
                let t = self.queue.swap_remove(i);
                self.act(t.at, t.act, out);
                continue;
            }
            if clock > now_ns {
                return;
            }
            let tick = self.next_tick;
            self.next_tick += 1;
            out(clock, Event::Clock);
            if tick % TICKS_PER_STEP == 0 {
                self.step_start(tick, clock, project, out);
            } else {
                self.stream_mods(tick, clock, project);
            }
        }
    }

    fn act(&mut self, at: u64, act: Act, out: &mut impl FnMut(u64, Event)) {
        match act {
            Act::On { v, inst, note, velocity, off_ns } => {
                // One note per loop: a new note ends the one still sounding, and the voices
                // of its row in its choke group.
                let v = v as usize;
                let choke = self.choke[v];
                let row = v / MAX_LOOPS * MAX_LOOPS;
                for j in row..row + MAX_LOOPS {
                    if j == v || (choke.is_some() && self.choke[j] == choke) {
                        if let Some(s) = self.sounding[j].take() {
                            out(at, Event::NoteOff { inst: s.inst, note: s.note });
                        }
                    }
                }
                self.serial = self.serial.wrapping_add(1);
                out(at, Event::NoteOn { inst, note, velocity });
                self.sounding[v] = Some(Sounding { inst, note, serial: self.serial });
                self.push(off_ns, Act::Off { v: v as u16, serial: self.serial });
            }
            Act::Off { v, serial } => {
                if let Some(s) = self.sounding[v as usize].filter(|s| s.serial == serial) {
                    out(at, Event::NoteOff { inst: s.inst, note: s.note });
                    self.sounding[v as usize] = None;
                }
            }
            Act::Cc { inst, cc, value, .. } => out(at, Event::Cc { inst, cc, value }),
        }
    }

    fn step_start(&mut self, tick: u64, at: u64, project: &Project, out: &mut impl FnMut(u64, Event)) {
        let t = &self.timeline;
        if t.len == 0 {
            return;
        }
        // A loop out sends playback back to its loop in.
        if let Some((_, to)) = t.jumps.iter().find(|(from, _)| *from == self.pos) {
            self.pos = *to;
        }
        if self.pos >= self.timeline.len {
            if self.timeline.repeat {
                self.pos = 0;
            } else {
                // Song end: stop and return to the cue.
                let cue = self.timeline.cue_of(self.timeline.len - 1);
                self.running = false;
                self.release_all(at, out);
                self.reset_lanes();
                out(at, Event::Stop);
                self.pos = cue;
                self.last = None;
                return;
            }
        }
        let pos = self.pos;
        // Per row the block covering this step that started last: a block starting cuts the
        // one before.
        let mut active: [Option<u16>; MAX_ROWS] = [None; MAX_ROWS];
        for (k, p) in self.timeline.placed.iter().enumerate() {
            if p.start <= pos && pos < p.end {
                let r = p.row as usize;
                if active[r].is_none_or(|a| self.timeline.placed[a as usize].start <= p.start) {
                    active[r] = Some(k as u16);
                }
            }
        }
        // Per instrument the block that started most recently plays; ties go to the lower row.
        let mut winner: [Option<(u64, usize)>; 64] = [None; 64];
        for (r, a) in active.iter().enumerate() {
            let Some(p) = a.map(|k| self.timeline.placed[k as usize]) else { continue };
            for (i, w) in winner.iter_mut().enumerate() {
                if p.insts & (1 << i) != 0 && w.is_none_or(|(s, _)| p.start > s) {
                    *w = Some((p.start, r));
                }
            }
        }
        for (r, a) in active.iter().enumerate() {
            let starts = a.is_some_and(|k| self.timeline.placed[k as usize].start == pos);
            if *a != self.row_block[r] || starts {
                self.release_row(r, at, out);
                self.reset_row(r);
            }
            self.row_block[r] = *a;
            self.silenced[r] = winner.iter().enumerate().filter(|(_, w)| w.is_some_and(|(_, wr)| wr != r)).fold(0, |m, (i, _)| m | 1 << i);
            if let Some(k) = *a {
                let p = self.timeline.placed[k as usize];
                self.play_block(r, &p, pos - p.start, tick, at, project);
            }
        }
        self.last = Some(pos);
        self.pos += 1;
    }

    /// One step of the block on row `row`; `step` counts from the block's start.
    fn play_block(&mut self, row: usize, p: &Placed, step: u64, tick: u64, at: u64, project: &Project) {
        let Some(pattern) = project.patterns.get(p.pattern) else { return };
        let playing = project.playing_scale();
        let solo = pattern.any_solo();
        let step_ns = self.tick_time(tick + TICKS_PER_STEP) - at;
        for (i, lp) in pattern.loops.iter().take(MAX_LOOPS).enumerate() {
            let v = row * MAX_LOOPS + i;
            self.choke[v] = lp.group.zip(lp.choke);
            let Some(inst) = project.instrument_index(&lp.dest) else {
                continue;
            };
            if inst < 64 && self.silenced[row] & (1 << inst) != 0 {
                continue;
            }
            let ls = (step % lp.length.max(1) as u64) as usize;
            if ls == 0 {
                self.latched[v] = [None; MAX_CC_LANES];
            }
            self.mods_at_step(v, lp, ls, tick, at);
            // Swing delays every second step of the loop, with everything on it.
            let swing = lp.swing.or(pattern.swing).unwrap_or(p.swing).clamp(SWING_MIN, SWING_MAX) as u64;
            let delay = if step % 2 == 1 { step_ns * (swing - SWING_MIN as u64) / SWING_MIN as u64 } else { 0 };
            let when = at + delay;
            // Order at one instant: lanes returning to their default, then notes, then step values.
            self.ccs(v, inst as u8, lp, ls, CcPass::Defaults, tick, when);
            // A muted loop sounds no note, so it cuts no voice of its choke group either.
            if pattern.audible(i, solo) {
                self.note(v, inst as u8, lp, ls, &pattern.home, &playing, tick, when, step_ns);
            }
            self.ccs(v, inst as u8, lp, ls, CcPass::Values, tick, when);
        }
    }

    /// Loop start, retrigger and reseed events, before any lane reads its modulator.
    fn mods_at_step(&mut self, i: usize, lp: &Loop, ls: usize, tick: u64, at: u64) {
        let on = lp.on.value(ls) != 0;
        for (k, m) in lp.mods.iter().take(MAX_MODS).enumerate() {
            let reseeded = lp.events_at(ls).contains(&SysEvent::Reseed(m.target));
            if reseeded {
                self.reseeds[i][k] = self.reseeds[i][k].wrapping_add(1);
            }
            let r = &mut self.mods[i][k];
            if ls == 0 || reseeded || r.seed != m.seed {
                r.seed = m.seed;
                // Same seed, same random values on every pass.
                r.rng = hash32(m.seed ^ hash32(self.reseeds[i][k]));
                r.fresh = true;
            }
            let restart = match m.retrigger {
                Retrigger::Off => false,
                Retrigger::Loop => ls == 0,
                Retrigger::Step => on,
            };
            if restart {
                r.origin_tick = tick;
                r.origin_ns = at;
                r.fresh = true;
            }
        }
    }

    /// The modulator's output for a target, in units of that target's span.
    fn modulation(&mut self, i: usize, lp: &Loop, target: Target, tick: u64, at: u64) -> f32 {
        let Some(k) = lp.mod_index(target).filter(|k| *k < MAX_MODS) else {
            return 0.0;
        };
        let m: &Mod = &lp.mods[k];
        let r = &mut self.mods[i][k];
        let phase = match m.rate {
            Rate::Beats(h) => tick.saturating_sub(r.origin_tick) as f64 * 100.0 / (h.max(1) as f64 * PPQN as f64),
            Rate::Hz(h) => at.saturating_sub(r.origin_ns) as f64 * h.max(1) as f64 / 100.0 / 1e9,
        };
        let cycle = phase.floor() as i64;
        if r.fresh || cycle != r.cycle {
            r.fresh = false;
            r.cycle = cycle;
            r.rng = hash32(r.rng.wrapping_add(0x9e37_79b9));
            r.held = r.rng as f32 / u32::MAX as f32 * 2.0 - 1.0;
        }
        let shape: Shape = m.shape;
        m.amount(shape.at(phase.fract() as f32, r.held))
    }

    #[allow(clippy::too_many_arguments)]
    fn note(&mut self, i: usize, inst: u8, lp: &Loop, ls: usize, home: &Scale, playing: &Scale, tick: u64, at: u64, step_ns: u64) {
        if lp.on.value(ls) == 0 {
            return;
        }
        let n = home.len() as i16;
        let m_pitch = (self.modulation(i, lp, Target::Pitch, tick, at) * n as f32).round() as i16;
        let m_vel = (self.modulation(i, lp, Target::Velocity, tick, at) * SPAN_VELOCITY).round() as i32;
        let m_len = (self.modulation(i, lp, Target::Length, tick, at) * SPAN_LENGTH).round() as i16;
        let m_drum = (self.modulation(i, lp, Target::Drum, tick, at) * SPAN_DRUM).round() as i32;
        let drum = lp.drum.value(ls);
        let degree_total = lp.octave.value(ls) * n + lp.degree.value(ls) - 1 + m_pitch;
        let velocity = lp.velocity.value(ls) as i32 + m_vel;
        let gate = (lp.gate.value(ls) + m_len).clamp(1, MAX_GATE_TICKS) as u64;
        let gate_ns = self.tick_time(tick + gate) - self.tick_time(tick);
        let hits = lp.ratchet.value(ls).clamp(1, MAX_HITS) as u64;
        let vel_ramp = VelRamp::from_index(lp.ratchet_vel.value(ls));
        let pitch_ramp = PitchRamp::from_index(lp.ratchet_pitch.value(ls));
        let spacing = step_ns / hits;
        let len = if hits > 1 { gate_ns.min(spacing) } else { gate_ns };
        for k in 0..hits as usize {
            let note = if drum >= 0 {
                drum as i32 + m_drum
            } else {
                let d = degree_total + pitch_ramp.degrees(k);
                playing.snap(home.note(d.rem_euclid(n) + 1, d.div_euclid(n)))
            };
            let noise = hash32(tick as u32 ^ hash32(k as u32 + 1));
            let v = velocity * vel_ramp.percent(k, hits as usize, noise) / 100;
            let on = at + k as u64 * spacing;
            let act = Act::On { v: i as u16, inst, note: note.clamp(0, 127) as u8, velocity: v.clamp(1, 127) as u8, off_ns: on + len };
            self.push(on, act);
        }
    }

    /// CC values at a step. Locks and latches go out after the notes, lanes returning to
    /// their default before them.
    #[allow(clippy::too_many_arguments)]
    fn ccs(&mut self, i: usize, inst: u8, lp: &Loop, ls: usize, pass: CcPass, tick: u64, at: u64) {
        for (j, cl) in lp.ccs.iter().take(MAX_CC_LANES).enumerate() {
            let (value, from_step) = match cl.lane.cell(ls) {
                Cell::Lock(v) => (v, true),
                Cell::Latch(v) => (v, true),
                Cell::Empty => (self.latched[i][j].unwrap_or(cl.lane.default), self.latched[i][j].is_some()),
            };
            if pass == CcPass::Values {
                if let Cell::Latch(v) = cl.lane.cell(ls) {
                    self.latched[i][j] = Some(v);
                }
            }
            let wanted = if from_step { CcPass::Values } else { CcPass::Defaults };
            if pass == wanted {
                self.base_cc[i][j] = value;
                let m = (self.modulation(i, lp, Target::Cc(cl.cc), tick, at) * SPAN_CC).round() as i16;
                self.send_cc(i, j, inst, cl.cc, value + m, at);
            }
        }
    }

    fn send_cc(&mut self, i: usize, j: usize, inst: u8, cc: u8, value: i16, at: u64) {
        let value = value.clamp(0, 127);
        if self.last_cc[i][j] != value {
            self.last_cc[i][j] = value;
            self.push(at, Act::Cc { v: i as u16, inst, cc: cc & 0x7F, value: value as u8 });
        }
    }

    /// Between steps, modulated CC lanes follow their modulator at clock rate.
    fn stream_mods(&mut self, tick: u64, at: u64, project: &Project) {
        for row in 0..MAX_ROWS {
            let Some(k) = self.row_block[row] else { continue };
            let Some(pattern) = project.patterns.get(self.timeline.placed[k as usize].pattern) else { continue };
            for (i, lp) in pattern.loops.iter().take(MAX_LOOPS).enumerate() {
                if lp.mods.is_empty() {
                    continue;
                }
                let Some(inst) = project.instrument_index(&lp.dest) else {
                    continue;
                };
                if inst < 64 && self.silenced[row] & (1 << inst) != 0 {
                    continue;
                }
                let v = row * MAX_LOOPS + i;
                for (j, cl) in lp.ccs.iter().take(MAX_CC_LANES).enumerate() {
                    if lp.mod_index(Target::Cc(cl.cc)).is_none() {
                        continue;
                    }
                    let m = (self.modulation(v, lp, Target::Cc(cl.cc), tick, at) * SPAN_CC).round() as i16;
                    self.send_cc(v, j, inst as u8, cl.cc, self.base_cc[v][j] + m, at);
                }
            }
        }
    }

    /// Releases the notes that were actually started, even if steps were edited meanwhile.
    fn release_all(&mut self, at: u64, out: &mut impl FnMut(u64, Event)) {
        self.queue.clear();
        for slot in self.sounding.iter_mut() {
            if let Some(s) = slot.take() {
                out(at, Event::NoteOff { inst: s.inst, note: s.note });
            }
        }
    }

    /// Ends the notes of one row and drops what it still had queued.
    fn release_row(&mut self, row: usize, at: u64, out: &mut impl FnMut(u64, Event)) {
        let voices = row * MAX_LOOPS..(row + 1) * MAX_LOOPS;
        self.queue.retain(|t| !voices.contains(&t.act.voice()));
        for slot in &mut self.sounding[voices] {
            if let Some(s) = slot.take() {
                out(at, Event::NoteOff { inst: s.inst, note: s.note });
            }
        }
    }

    fn reset_row(&mut self, row: usize) {
        for v in row * MAX_LOOPS..(row + 1) * MAX_LOOPS {
            self.latched[v] = [None; MAX_CC_LANES];
            self.last_cc[v] = [-1; MAX_CC_LANES];
            self.mods[v] = [MOD_RUN; MAX_MODS];
            self.choke[v] = None;
            self.reseeds[v] = [0; MAX_MODS];
        }
    }

    fn reset_lanes(&mut self) {
        for r in 0..MAX_ROWS {
            self.reset_row(r);
        }
        self.row_block = [None; MAX_ROWS];
        self.silenced = [0; MAX_ROWS];
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CcPass {
    Defaults,
    Values,
}
