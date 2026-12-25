//! Pure timing core: no OS calls, no allocation once running. Time is nanoseconds on any
//! monotonic clock. Plays a timeline: every track of a chain at once, one block per track.
//! MIDI clock runs at 24 PPQN; notes, CCs and bends go through a fixed timed queue, so
//! ratchets, echoes and swung steps can fall between clock ticks.
//!
//! Each step is computed completely before anything goes out, in this order: drivers decide
//! which lanes fire, generators compute, the pattern matrices then the song matrix, lanes
//! combine (lowest wins, clamp), then output in one burst (system controllers, CCs and pitch
//! bend before note on), notes passing through the loop's note effects.

use crate::model::*;

pub const PPQN: u64 = 24;
/// Upper bound on items handled per advance() call, so a stalled caller cannot spin forever.
const MAX_TICKS_PER_ADVANCE: u32 = 1024;
/// A full queue drops items instead of allocating.
const QUEUE: usize = 4096;
const VOICES: usize = MAX_TRACKS * MAX_LOOPS;
const CELLS: usize = VOICES * MAX_LANES;
/// Notes sounding at once across all instruments.
const SOUNDING: usize = 512;
/// System controller writes held at once.
const OVERRIDES: usize = 64;
/// Notes one voice makes on one step, after effects.
const STEP_NOTES: usize = 64;
/// Notes an arpeggiator holds.
const ARP_HELD: usize = 8;
/// Matrix passes per step: enough for a chain through every bus.
const MATRIX_PASSES: usize = PATTERN_BUSES + SONG_BUSES;
/// Lanes connected to a matrix per step.
const LINKED: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Start,
    Continue,
    Stop,
    Clock,
    NoteOn { inst: u8, note: u8, velocity: u8 },
    NoteOff { inst: u8, note: u8 },
    Cc { inst: u8, cc: u8, value: u8 },
    /// 14-bit pitch bend, 8192 = centre.
    Bend { inst: u8, value: u16 },
}

#[derive(Clone, Copy)]
struct Sounding {
    voice: u16,
    inst: u8,
    note: u8,
    serial: u32,
}

#[derive(Clone, Copy)]
enum Act {
    On { voice: u16, inst: u8, note: u8, velocity: u8, off_ns: u64, mono: bool },
    Off { serial: u32 },
    Cc { voice: u16, inst: u8, cc: u8, value: u8 },
    Bend { voice: u16, inst: u8, value: u16 },
}

impl Act {
    fn voice(&self) -> Option<u16> {
        match *self {
            Act::On { voice, .. } | Act::Cc { voice, .. } | Act::Bend { voice, .. } => Some(voice),
            Act::Off { .. } => None,
        }
    }
}

#[derive(Clone, Copy)]
struct Timed {
    at: u64,
    order: u64,
    act: Act,
}

/// Running state of one generator.
#[derive(Clone, Copy)]
struct GenRun {
    origin_tick: u64,
    origin_ns: u64,
    rng: u32,
    seed: u32,
    cycle: i64,
    held: f32,
    fresh: bool,
    /// Random and Turing: the current output -1..1.
    value: f32,
    bits: u16,
    reseeds: u32,
    started: bool,
}

const GEN_RUN: GenRun =
    GenRun { origin_tick: 0, origin_ns: 0, rng: 0, seed: 0, cycle: 0, held: 0.0, fresh: true, value: 0.0, bits: 0, reseeds: 0, started: false };

/// A system controller write that holds until its step ends (lock) or its track's block stops.
#[derive(Clone, Copy)]
struct Override {
    r: ScRef,
    scope: u32,
    value: i16,
    track: u8,
    step_only: bool,
}

/// Scope of a setting a controller writes: the whole song, a track's pattern, or one voice.
const GLOBAL: u32 = u32::MAX;
fn track_scope(t: usize) -> u32 {
    0x4000_0000 | t as u32
}
fn group_scope(t: usize, item: usize) -> u32 {
    0x2000_0000 | (t * MAX_LOOPS + item) as u32
}

fn scope_of(r: ScRef, track: usize, voice: usize, item: usize) -> u32 {
    match r {
        ScRef::Tempo | ScRef::ChainSwing | ScRef::SongDriverOn(_) | ScRef::SongDriver(..) | ScRef::SongCross(..) => GLOBAL,
        ScRef::PatternSwing | ScRef::PatternCross(..) => track_scope(track),
        ScRef::GroupDriverOn(_) | ScRef::GroupDriver(..) => group_scope(track, item),
        _ => voice as u32,
    }
}

/// A note on its way out: degree counted across octaves (or a fixed MIDI note for drums).
#[derive(Clone, Copy, Default)]
struct NoteOut {
    pitch: i32,
    drum: bool,
    velocity: i32,
    len_ns: u64,
    at: u64,
}

/// What a controller lane needs to find the setting it writes.
#[derive(Clone, Copy)]
struct ScCtx<'a> {
    song: Option<&'a Song>,
    pattern: &'a Pattern,
    l: &'a Loop,
    g: Option<&'a Group>,
    p: &'a Placed,
    sd: &'a [Option<Driver>; SONG_DRIVERS],
}

pub struct Sequencer {
    bpm_milli: u32,
    running: bool,
    // Tick times are computed from an anchor, never accumulated, so tempo math cannot drift.
    anchor_ns: u64,
    anchor_tick: u64,
    next_tick: u64,
    source: Source,
    timeline: Timeline,
    pos: u64,
    last: Option<u64>,
    /// The block each track played at the last step.
    track_block: [Option<u16>; MAX_TRACKS],
    /// Instruments a track may not sound: a block on another track started later.
    silenced: [u64; MAX_TRACKS],
    song: Id,
    sounding: Vec<Option<Sounding>>,
    serial: u32,
    queue: Vec<Timed>,
    order: u64,
    /// (group, choke number) per voice.
    choke: Vec<Option<(u8, u8)>>,
    // Per voice and lane.
    latched: Vec<Option<i16>>,
    last_cc: Vec<i16>,
    fired: Vec<bool>,
    lane_pos: Vec<u8>,
    hits: Vec<u8>,
    has_cell: Vec<bool>,
    /// A lane's value from its cells, before generators.
    raw: Vec<f32>,
    /// After generators, before matrix takes.
    base: Vec<f32>,
    val: Vec<f32>,
    /// Per voice, lane and step: the value the step played last (for the editor's cells).
    played: Vec<Option<i16>>,
    // Per voice and generator.
    gens: Vec<GenRun>,
    /// What each generator added at the last step, in fractions of its lane's span.
    gen_out: Vec<f32>,
    // Per voice: arpeggiator notes held and its place in them.
    arp: Vec<[i32; ARP_HELD]>,
    arp_n: Vec<u8>,
    arp_i: Vec<u16>,
    overrides: [Option<Override>; OVERRIDES],
    linked: Vec<(u16, u8)>,
    pin: [[f32; PATTERN_BUSES]; MAX_TRACKS],
    sin: [f32; SONG_BUSES],
    notes: Vec<NoteOut>,
    spare: Vec<NoteOut>,
}

impl Sequencer {
    pub fn new(bpm_milli: u32) -> Self {
        Sequencer {
            bpm_milli: bpm_milli.clamp(TEMPO_MIN, TEMPO_MAX),
            running: false,
            anchor_ns: 0,
            anchor_tick: 0,
            next_tick: 0,
            source: Source::None,
            timeline: Timeline::default(),
            pos: 0,
            last: None,
            track_block: [None; MAX_TRACKS],
            silenced: [0; MAX_TRACKS],
            song: Id::NONE,
            sounding: vec![None; SOUNDING],
            serial: 0,
            queue: Vec::with_capacity(QUEUE),
            order: 0,
            choke: vec![None; VOICES],
            latched: vec![None; CELLS],
            last_cc: vec![-1; CELLS],
            fired: vec![false; CELLS],
            lane_pos: vec![0; CELLS],
            hits: vec![1; CELLS],
            has_cell: vec![false; CELLS],
            raw: vec![0.0; CELLS],
            base: vec![0.0; CELLS],
            val: vec![0.0; CELLS],
            played: vec![None; CELLS * STEPS],
            gens: vec![GEN_RUN; VOICES * MAX_GENERATORS],
            gen_out: vec![0.0; VOICES * MAX_GENERATORS],
            arp: vec![[0; ARP_HELD]; VOICES],
            arp_n: vec![0; VOICES],
            arp_i: vec![0; VOICES],
            overrides: [None; OVERRIDES],
            linked: Vec::with_capacity(LINKED),
            pin: [[0.0; PATTERN_BUSES]; MAX_TRACKS],
            sin: [0.0; SONG_BUSES],
            notes: Vec::with_capacity(STEP_NOTES),
            spare: Vec::with_capacity(STEP_NOTES),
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

    /// The step that plays next.
    pub fn position(&self) -> u64 {
        self.pos
    }

    /// The step played last (or the position before the first).
    pub fn current_step(&self) -> u64 {
        self.last.unwrap_or(self.pos)
    }

    pub fn cue(&self) -> u64 {
        self.timeline.cue_of(self.current_step())
    }

    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// The block step of `pattern` that played last on `track`, if a block of it plays there.
    pub fn step_in(&self, pattern: Id) -> Option<u64> {
        let last = self.last?;
        self.track_block.iter().flatten().map(|k| self.timeline.placed[*k as usize]).find(|p| p.pattern == pattern).map(|p| last - p.start)
    }

    /// The voice slot of voice `vi` of `pattern`, while a block of it plays.
    fn slot(&self, pattern: Id, vi: usize) -> Option<usize> {
        let t = (0..MAX_TRACKS).find(|t| self.track_block[*t].is_some_and(|k| self.timeline.placed[k as usize].pattern == pattern))?;
        (vi < MAX_LOOPS && self.running).then_some(t * MAX_LOOPS + vi)
    }

    /// The value step `s` of lane `li` played the last time through, while the pattern plays.
    pub fn played(&self, pattern: Id, vi: usize, li: usize, s: usize) -> Option<i16> {
        let v = self.slot(pattern, vi)?;
        (li < MAX_LANES && s < STEPS).then(|| self.played[(v * MAX_LANES + li) * STEPS + s]).flatten()
    }

    /// A lane's value at the last step, after all actors, while the pattern plays.
    pub fn lane_now(&self, pattern: Id, vi: usize, li: usize) -> Option<f32> {
        let v = self.slot(pattern, vi)?;
        (li < MAX_LANES).then(|| self.val[v * MAX_LANES + li])
    }

    /// The loop step lane `li` played last, while the pattern plays.
    pub fn lane_step(&self, pattern: Id, vi: usize, li: usize) -> Option<usize> {
        let v = self.slot(pattern, vi)?;
        (li < MAX_LANES && self.fired[v * MAX_LANES + li]).then(|| self.lane_pos[v * MAX_LANES + li] as usize)
    }

    /// What generator `gi` added at the last step, in fractions of its lane's span.
    pub fn gen_now(&self, pattern: Id, vi: usize, gi: usize) -> Option<f32> {
        let v = self.slot(pattern, vi)?;
        (gi < MAX_GENERATORS).then(|| self.gen_out[v * MAX_GENERATORS + gi])
    }

    fn tick_time(&self, tick: u64) -> u64 {
        let ticks = (tick - self.anchor_tick) as u128;
        let ns = ticks * 60_000_000_000_000u128 / (self.bpm_milli as u128 * PPQN as u128);
        self.anchor_ns + ns as u64
    }

    /// Switches what plays. A different source starts from its beginning, at its song's tempo.
    pub fn set_source(&mut self, source: Source, project: &Project, now_ns: u64, out: &mut impl FnMut(u64, Event)) {
        if source != self.source {
            self.source = source;
            self.rebuild(project);
            self.jump(0, now_ns, out);
            if let Some(s) = self.timeline.song_at(0).and_then(|s| project.songs.get(s)) {
                self.set_tempo(s.tempo_milli);
            }
        } else {
            self.rebuild(project);
        }
    }

    /// Re-reads the timeline after the project changed; keeps the position where possible.
    pub fn rebuild(&mut self, project: &Project) {
        let before = std::mem::take(&mut self.timeline.placed);
        self.timeline = project.timeline(self.source);
        if before != self.timeline.placed {
            for t in 0..MAX_TRACKS {
                if self.track_block[t].is_some_and(|k| before.get(k as usize) != self.timeline.placed.get(k as usize)) {
                    self.track_block[t] = None;
                }
            }
        }
        self.pos = self.pos.min(self.timeline.len.saturating_sub(1));
    }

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

    /// Moves to a step at once. While running, it plays from the next step boundary so MIDI
    /// clock keeps its spacing.
    pub fn jump(&mut self, to: u64, now_ns: u64, out: &mut impl FnMut(u64, Event)) {
        self.release_all(now_ns, out);
        self.pos = to.min(self.timeline.len.saturating_sub(1));
        self.last = None;
        self.reset_all();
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
        self.tempo_from(self.next_tick, bpm_milli);
    }

    /// Changes the tempo from `tick` on; `tick` keeps its time.
    fn tempo_from(&mut self, tick: u64, bpm_milli: u32) {
        let bpm_milli = bpm_milli.clamp(TEMPO_MIN, TEMPO_MAX);
        if bpm_milli == self.bpm_milli {
            return;
        }
        if self.running {
            self.anchor_ns = self.tick_time(tick);
            self.anchor_tick = tick;
        }
        self.bpm_milli = bpm_milli;
    }

    /// When the next event is due, or None while paused.
    pub fn next_due(&self) -> Option<u64> {
        let clock = self.tick_time(self.next_tick);
        self.running.then(|| self.queued().map_or(clock, |i| self.queue[i].at.min(clock)))
    }

    fn queued(&self) -> Option<usize> {
        (0..self.queue.len()).min_by_key(|i| (self.queue[*i].at, self.queue[*i].order))
    }

    fn push(&mut self, at: u64, act: Act) {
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
            if tick.is_multiple_of(TICKS_PER_STEP) {
                self.step_start(tick, clock, project, out);
            } else {
                self.stream(tick, clock, project);
            }
        }
    }

    fn act(&mut self, at: u64, act: Act, out: &mut impl FnMut(u64, Event)) {
        match act {
            Act::On { voice, inst, note, velocity, off_ns, mono } => {
                // The same note of the same voice, a mono instrument's notes, and the voices
                // of the voice's choke group end first.
                let choke = self.choke[voice as usize];
                let track = voice as usize / MAX_LOOPS;
                for s in self.sounding.iter_mut() {
                    let Some(x) = *s else { continue };
                    let same_track = x.voice as usize / MAX_LOOPS == track;
                    let choked = choke.is_some() && same_track && x.voice != voice && self.choke[x.voice as usize] == choke;
                    if (x.voice == voice && x.note == note) || (mono && x.inst == inst) || choked {
                        out(at, Event::NoteOff { inst: x.inst, note: x.note });
                        *s = None;
                    }
                }
                self.serial = self.serial.wrapping_add(1);
                if let Some(slot) = self.sounding.iter_mut().find(|s| s.is_none()) {
                    *slot = Some(Sounding { voice, inst, note, serial: self.serial });
                    out(at, Event::NoteOn { inst, note, velocity });
                    self.push(off_ns, Act::Off { serial: self.serial });
                }
            }
            Act::Off { serial } => {
                if let Some(s) = self.sounding.iter_mut().find(|s| s.is_some_and(|x| x.serial == serial))
                    && let Some(x) = s.take() {
                        out(at, Event::NoteOff { inst: x.inst, note: x.note });
                    }
            }
            Act::Cc { inst, cc, value, .. } => out(at, Event::Cc { inst, cc, value }),
            Act::Bend { inst, value, .. } => out(at, Event::Bend { inst, value }),
        }
    }

    fn override_of(&self, r: ScRef, scope: u32) -> Option<i16> {
        self.overrides.iter().flatten().find(|o| o.r == r && o.scope == scope).map(|o| o.value)
    }

    fn write_override(&mut self, r: ScRef, scope: u32, value: i16, track: u8, step_only: bool) {
        let o = Override { r, scope, value, track, step_only };
        if let Some(x) = self.overrides.iter_mut().find(|x| x.is_some_and(|x| x.r == r && x.scope == scope)) {
            *x = Some(o);
        } else if let Some(x) = self.overrides.iter_mut().find(|x| x.is_none()) {
            *x = Some(o);
        }
    }

    /// A part with the controller writes that address it applied.
    fn patched<K: PartKind>(&self, mut part: Part<K>, on: ScRef, param: impl Fn(u8) -> ScRef, scope: u32) -> Part<K> {
        if let Some(v) = self.override_of(on, scope) {
            part.on = v != 0;
        }
        for (i, d) in part.kind.params().iter().enumerate().take(P) {
            if let Some(v) = self.override_of(param(i as u8), scope) {
                part.p[i] = d.clamp(v as i32);
            }
        }
        part
    }

    fn song_drivers(&self, project: &Project, song: Id) -> [Option<Driver>; SONG_DRIVERS] {
        let mut out = [None; SONG_DRIVERS];
        if let Some(s) = project.songs.get(song) {
            for (k, d) in s.drivers.iter().enumerate().take(SONG_DRIVERS) {
                out[k] = d.map(|d| self.patched(d, ScRef::SongDriverOn(k as u8), |p| ScRef::SongDriver(k as u8, p), GLOBAL));
            }
        }
        out
    }

    fn step_start(&mut self, tick: u64, at: u64, project: &Project, out: &mut impl FnMut(u64, Event)) {
        if self.timeline.len == 0 {
            return;
        }
        if let Some((_, to)) = self.timeline.jumps.iter().find(|(from, _)| *from == self.pos) {
            self.pos = *to;
        }
        if self.pos >= self.timeline.len {
            if self.timeline.repeat {
                self.pos = 0;
            } else {
                let cue = self.timeline.cue_of(self.timeline.len - 1);
                self.running = false;
                self.release_all(at, out);
                self.reset_all();
                out(at, Event::Stop);
                self.pos = cue;
                self.last = None;
                return;
            }
        }
        let pos = self.pos;
        // Lock writes end with their step.
        for o in self.overrides.iter_mut() {
            if o.is_some_and(|o| o.step_only) {
                *o = None;
            }
        }
        let song = self.timeline.song_at(pos).unwrap_or(Id::NONE);
        if song != self.song {
            self.song = song;
            if let Some(s) = project.songs.get(song) {
                self.tempo_from(tick, s.tempo_milli);
            }
        }
        // Per track the block covering this step that started last.
        let mut active: [Option<u16>; MAX_TRACKS] = [None; MAX_TRACKS];
        for (k, p) in self.timeline.placed.iter().enumerate() {
            if p.start <= pos && pos < p.end {
                let t = p.track as usize;
                if active[t].is_none_or(|a| self.timeline.placed[a as usize].start <= p.start) {
                    active[t] = Some(k as u16);
                }
            }
        }
        // Per instrument the block that started most recently plays; ties go to the rightmost
        // track.
        let mut winner: [Option<(u64, usize)>; 64] = [None; 64];
        for (t, a) in active.iter().enumerate() {
            let Some(p) = a.map(|k| self.timeline.placed[k as usize]) else { continue };
            for (i, w) in winner.iter_mut().enumerate() {
                if p.insts & (1 << i) != 0 && w.is_none_or(|(s, wt)| p.start > s || (p.start == s && t > wt)) {
                    *w = Some((p.start, t));
                }
            }
        }
        for (t, a) in active.iter().enumerate() {
            let starts = a.is_some_and(|k| self.timeline.placed[k as usize].start == pos);
            if *a != self.track_block[t] || starts {
                self.release_track(t, at, out);
                self.reset_track(t);
            }
            self.track_block[t] = *a;
            self.silenced[t] = winner.iter().enumerate().filter(|(_, w)| w.is_some_and(|(_, wt)| wt != t)).fold(0, |m, (i, _)| m | 1 << i);
        }
        let sd = self.song_drivers(project, song);
        // 1-2: drivers and generators, per voice.
        self.linked.clear();
        for (t, k) in active.iter().enumerate() {
            let Some(k) = *k else { continue };
            let p = self.timeline.placed[k as usize];
            if let Some(pattern) = project.patterns.get(p.pattern) {
                self.compute_track(t, pattern, pos - p.start, tick, at, &sd);
            }
        }
        // 3: matrices.
        self.run_matrices(project, &active, song);
        // 4-6: combine, output, effects.
        let step_ns = self.tick_time(tick + TICKS_PER_STEP) - at;
        for (t, k) in active.iter().enumerate() {
            let Some(k) = *k else { continue };
            let p = self.timeline.placed[k as usize];
            if let Some(pattern) = project.patterns.get(p.pattern) {
                self.output_track(t, &p, pattern, pos - p.start, tick, at, step_ns, project);
            }
        }
        // A controller holds the tempo from its step on; then the song's tempo returns.
        let song_tempo = project.songs.get(song).map(|s| s.tempo_milli);
        if let Some(t) = self.override_of(ScRef::Tempo, GLOBAL).map(|v| v as u32 * 1000).or(song_tempo) {
            self.tempo_from(tick, t);
        }
        self.last = Some(pos);
        self.pos += 1;
    }

    /// Lane ranges for modulation: a generator at depth 100 % or a matrix take at gain 1
    /// moves the lane by this much.
    fn span(kind: LaneKind, degrees: usize, def: Option<ParamDef>) -> f32 {
        match kind {
            LaneKind::Note => degrees as f32,
            LaneKind::Velocity => 127.0,
            LaneKind::Length => 24.0,
            LaneKind::Cc(_) => 127.0,
            LaneKind::Ratchet => 7.0,
            LaneKind::Sc(_) => def.map_or(1.0, |d| (d.max - d.min) as f32),
            LaneKind::Trigger(_) => 0.0,
        }
    }

    /// The part a controller lane addresses, for its range.
    fn sc_part<'a>(r: ScRef, l: &'a Loop, g: Option<&'a Group>, sd: &[Option<Driver>]) -> Option<&'static [ParamDef]> {
        match r {
            ScRef::Driver(k, _) => l.drivers.as_ref()?.get(k as usize).map(|d| d.kind.params()),
            ScRef::GroupDriver(k, _) => g?.drivers.get(k as usize).map(|d| d.kind.params()),
            ScRef::SongDriver(k, _) => sd.get(k as usize).copied().flatten().map(|d| d.kind.params()),
            ScRef::Gen(k, _) => l.generators.get(k as usize).map(|x| x.part.kind.params()),
            ScRef::Effect(k, _) => l.effects.get(k as usize).map(|e| e.kind.params()),
            _ => None,
        }
    }

    fn compute_track(&mut self, t: usize, pattern: &Pattern, s: u64, tick: u64, at: u64, sd: &[Option<Driver>; SONG_DRIVERS]) {
        for (vi, (r, l, g)) in pattern.voices().enumerate() {
            let v = t * MAX_LOOPS + vi;
            self.choke[v] = r.voice.zip(l.choke).map(|(_, c)| (r.item as u8, c));
            let len = l.length.max(1) as usize;
            let loop_fire = self.loop_fire(pattern, r, l, t, v, s, sd);
            for (li, lane) in l.lanes.iter().enumerate().take(MAX_LANES) {
                let c = v * MAX_LANES + li;
                let fire = match &lane.drivers {
                    Some(list) => drive(list, s, len, sd),
                    None => loop_fire,
                };
                self.fired[c] = fire.is_some();
                if let Some(f) = fire {
                    self.lane_pos[c] = f.pos as u8;
                    self.hits[c] = f.hits;
                }
                let lp = self.lane_pos[c] as usize;
                let cell = lane.cell(lp);
                self.has_cell[c] = cell.is_some() && fire.is_some();
                let own = lane.default.a as i32;
                if fire.is_some() && lp == 0 {
                    self.latched[c] = None;
                }
                let value = match cell.filter(|_| fire.is_some()) {
                    Some(x) => {
                        let r = x.resolve(own);
                        if x.mode == Mode::Latch {
                            self.latched[c] = Some(r as i16);
                        }
                        r
                    }
                    None => self.latched[c].map_or(own, i32::from),
                };
                self.raw[c] = value as f32;
                self.base[c] = value as f32;
                self.val[c] = value as f32;
                if (lane.send.is_some() || !lane.takes.is_empty()) && self.linked.len() < LINKED {
                    self.linked.push((v as u16, li as u8));
                }
            }
            // Generators move their lane's value.
            for (gi, gn) in l.generators.iter().enumerate().take(MAX_GENERATORS) {
                let part = self.patched(gn.part, ScRef::GenOn(gi as u8), |p| ScRef::Gen(gi as u8, p), v as u32);
                let Some(li) = l.lane_by_uid(gn.lane).filter(|li| *li < MAX_LANES) else { continue };
                let c = v * MAX_LANES + li;
                let pulse = self.fired[c];
                let step_pos = (s % len as u64) as usize;
                let amount = self.generate(v * MAX_GENERATORS + gi, gn, &part, step_pos, pulse, self.fired_note(v, l), tick, at);
                self.gen_out[v * MAX_GENERATORS + gi] = if part.on { amount } else { 0.0 };
                if !part.on {
                    continue;
                }
                let lane = &l.lanes[li];
                let def = if let LaneKind::Sc(r) = lane.kind { r.def(Self::sc_part(r, l, g, sd)) } else { None };
                let span = Self::span(lane.kind, pattern.home.degree_count(), def);
                self.val[c] += amount * span;
                self.base[c] = self.val[c];
            }
        }
    }

    /// Whether any note lane of the voice plays a note this step (for "retrigger on step").
    fn fired_note(&self, v: usize, l: &Loop) -> bool {
        l.lanes.iter().enumerate().take(MAX_LANES).any(|(li, lane)| {
            let c = v * MAX_LANES + li;
            lane.kind == LaneKind::Note && self.fired[c] && lane.gate(self.lane_pos[c] as usize)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn loop_fire(&self, pattern: &Pattern, r: LoopRef, l: &Loop, t: usize, v: usize, s: u64, sd: &[Option<Driver>; SONG_DRIVERS]) -> Option<Fire> {
        let len = l.length.max(1) as usize;
        let own = l.drivers.is_some();
        let list = pattern.loop_drivers(r, l);
        // The lowest switched-on driver decides; controller writes may switch or change it.
        for (k, d) in list.iter().enumerate().rev().take(MAX_DRIVERS) {
            let d = if own {
                self.patched(*d, ScRef::DriverOn(k as u8), |p| ScRef::Driver(k as u8, p), v as u32)
            } else {
                self.patched(*d, ScRef::GroupDriverOn(k as u8), |p| ScRef::GroupDriver(k as u8, p), group_scope(t, r.item))
            };
            if d.active(sd) {
                return d.fire(s, len, sd);
            }
        }
        None
    }

    /// A generator's output (fractions of its lane's span) after advancing it.
    #[allow(clippy::too_many_arguments)]
    fn generate(&mut self, gi: usize, gn: &Generator, part: &Part<GenKind>, step_pos: usize, pulse: bool, note: bool, tick: u64, at: u64) -> f32 {
        let depth = part.get(GEN_DEPTH) as f32 / 100.0;
        let offset = part.get(GEN_OFFSET) as f32 / 100.0;
        let seed = gn.seed();
        let r = &mut self.gens[gi];
        let reseed = |r: &mut GenRun| {
            r.seed = seed;
            r.rng = hash32(seed ^ hash32(r.reseeds));
            r.fresh = true;
        };
        if !r.started || r.seed != seed {
            r.started = true;
            reseed(r);
            r.bits = (hash32(r.rng) & 0xFFFF) as u16;
        }
        let advance = match gn.advance_index().map(|i| part.get(i)) {
            Some(1) => pulse,
            _ => true,
        };
        let out = match part.kind {
            GenKind::Lfo => {
                // Same seed, same random values on every pass.
                if step_pos == 0 && pulse {
                    reseed(r);
                }
                let retrig = part.get(5);
                if (retrig == 1 && note) || (retrig == 2 && step_pos == 0 && pulse) {
                    r.origin_tick = tick;
                    r.origin_ns = at;
                    r.fresh = true;
                }
                lfo(r, part, tick, at)
            }
            GenKind::Random => {
                if step_pos == 0 && pulse {
                    reseed(r);
                }
                if advance {
                    r.rng = hash32(r.rng.wrapping_add(0x9e37_79b9));
                    r.value = r.rng as f32 / u32::MAX as f32 * 2.0 - 1.0;
                }
                r.value
            }
            GenKind::Turing => {
                let n = part.get(4).clamp(2, 16) as u32;
                if advance {
                    r.rng = hash32(r.rng.wrapping_add(0x9e37_79b9));
                    let top = (r.bits >> (n - 1)) & 1;
                    let flip = (r.rng % 100) < part.get(5) as u32;
                    let bit = top ^ flip as u16;
                    r.bits = ((r.bits << 1) | bit) & ((1u32 << n) - 1) as u16;
                    r.value = r.bits as f32 / ((1u32 << n) - 1) as f32 * 2.0 - 1.0;
                }
                r.value
            }
        };
        offset + depth * out
    }

    /// Fires a trigger controller: a reseed gives the generator new random values.
    fn trigger(&mut self, v: usize, t: TrigRef) {
        match t {
            TrigRef::Reseed(k) => {
                if let Some(r) = self.gens.get_mut(v * MAX_GENERATORS + k as usize) {
                    r.reseeds = r.reseeds.wrapping_add(1);
                    r.rng = hash32(r.seed ^ hash32(r.reseeds));
                    r.fresh = true;
                }
            }
        }
    }

    /// Feeds lane values through the pattern matrices and the song matrix. Edits refuse loops,
    /// so a fixed number of passes settles every chain.
    fn run_matrices(&mut self, project: &Project, active: &[Option<u16>; MAX_TRACKS], song: Id) {
        if self.linked.is_empty() {
            return;
        }
        let song_matrix = project.songs.get(song).map(|s| &s.matrix);
        for _ in 0..MATRIX_PASSES {
            self.pin = [[0.0; PATTERN_BUSES]; MAX_TRACKS];
            self.sin = [0.0; SONG_BUSES];
            // Sends: each input takes its lane's value as -1..1 of the lane's range.
            for i in 0..self.linked.len() {
                let (v, li) = self.linked[i];
                let (t, vi) = (v as usize / MAX_LOOPS, v as usize % MAX_LOOPS);
                let Some(l) = self.voice_loop(project, active, t, vi) else { continue };
                let Some(lane) = l.lanes.get(li as usize) else { continue };
                let Some(send) = lane.send else { continue };
                let (lo, hi) = Self::lane_range(lane.kind);
                let x = ((self.val[v as usize * MAX_LANES + li as usize] - lo) / (hi - lo).max(1.0) * 2.0 - 1.0).clamp(-1.0, 1.0) * send.gain as f32 / 100.0;
                if send.song {
                    if let Some(b) = self.sin.get_mut(send.bus as usize) {
                        *b = x;
                    }
                } else if let Some(b) = self.pin[t].get_mut(send.bus as usize) {
                    *b = x;
                }
            }
            // Takes: outputs added to the lane, from the value before any take.
            let mut changed = false;
            for i in 0..self.linked.len() {
                let (v, li) = self.linked[i];
                let (t, vi) = (v as usize / MAX_LOOPS, v as usize % MAX_LOOPS);
                let Some(k) = active[t] else { continue };
                let Some(pattern) = project.patterns.get(self.timeline.placed[k as usize].pattern) else { continue };
                let Some(l) = self.voice_loop(project, active, t, vi) else { continue };
                let Some(lane) = l.lanes.get(li as usize) else { continue };
                if lane.takes.is_empty() {
                    continue;
                }
                let mut add = 0.0;
                for tk in lane.takes.iter().take(SONG_BUSES + PATTERN_BUSES) {
                    let o = tk.bus as usize;
                    let out = if tk.song {
                        song_matrix.map_or(0.0, |m| (0..SONG_BUSES).map(|i| m.get(i, o) as f32 / 100.0 * self.sin[i]).sum::<f32>())
                    } else {
                        let ov = |i: usize, o: usize| self.override_of(ScRef::PatternCross(i as u8, o as u8), track_scope(t));
                        (0..PATTERN_BUSES).map(|i| ov(i, o).unwrap_or(pattern.matrix.get(i, o)) as f32 / 100.0 * self.pin[t][i]).sum::<f32>()
                    };
                    add += out.clamp(-1.0, 1.0) * tk.gain as f32 / 100.0;
                }
                let span = Self::span(lane.kind, pattern.home.degree_count(), None);
                let c = v as usize * MAX_LANES + li as usize;
                let new = self.base[c] + add * span;
                if (new - self.val[c]).abs() > f32::EPSILON {
                    self.val[c] = new;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    fn lane_range(kind: LaneKind) -> (f32, f32) {
        match kind {
            LaneKind::Note => (-14.0, 21.0),
            k => {
                let (lo, hi) = k.range();
                (lo.max(-1000) as f32, hi.min(1000) as f32)
            }
        }
    }

    fn voice_loop<'a>(&self, project: &'a Project, active: &[Option<u16>; MAX_TRACKS], t: usize, vi: usize) -> Option<&'a Loop> {
        let k = active.get(t).copied().flatten()?;
        let pattern = project.patterns.get(self.timeline.placed[k as usize].pattern)?;
        pattern.voices().nth(vi).map(|(_, l, _)| l)
    }

    /// The lowest lane of a kind that holds a value on this step wins; without one, the lowest
    /// lane of that kind. Returns the lane index.
    fn winner(&self, v: usize, l: &Loop, want: impl Fn(LaneKind) -> bool) -> Option<usize> {
        let mut any = None;
        let mut set = None;
        for (li, lane) in l.lanes.iter().enumerate().take(MAX_LANES) {
            if want(lane.kind) {
                any = Some(li);
                if self.has_cell[v * MAX_LANES + li] {
                    set = Some(li);
                }
            }
        }
        set.or(any)
    }

    #[allow(clippy::too_many_arguments)]
    fn output_track(&mut self, t: usize, p: &Placed, pattern: &Pattern, s: u64, tick: u64, at: u64, step_ns: u64, project: &Project) {
        let solo = pattern.any_solo();
        let song = project.songs.get(p.song);
        let sd = self.song_drivers(project, p.song);
        let chain_swing = self.override_of(ScRef::ChainSwing, GLOBAL).map_or(p.swing, |v| v as u8);
        let pattern_swing = self.override_of(ScRef::PatternSwing, track_scope(t)).map(|v| v as u8).or(pattern.swing);
        for (vi, (r, l, g)) in pattern.voices().enumerate() {
            let v = t * MAX_LOOPS + vi;
            let Some(inst_i) = project.instrument_index(&l.instrument) else { continue };
            if inst_i < 64 && self.silenced[t] & (1 << inst_i) != 0 {
                continue;
            }
            let loop_swing = self.override_of(ScRef::LoopSwing, v as u32).map(|v| v as u8).or(l.swing);
            let swing = loop_swing.or(pattern_swing).unwrap_or(chain_swing).clamp(SWING_MIN, SWING_MAX) as u64;
            // The off-beat of a step pair lands at `swing` percent of the pair.
            let delay = if s % 2 == 1 { step_ns * (swing - SWING_MIN as u64) / SWING_MIN as u64 } else { 0 };
            let when = at + delay;
            let ctx = ScCtx { song, pattern, l, g, p, sd: &sd };
            for li in 0..l.lanes.len().min(MAX_LANES) {
                let c = v * MAX_LANES + li;
                if self.fired[c] {
                    self.played[c * STEPS + self.lane_pos[c] as usize % STEPS] = Some(self.val[c].round().clamp(-32768.0, 32767.0) as i16);
                }
            }
            self.sc_writes(t, v, r.item, &ctx);
            self.cc_out(v, l, inst_i as u8, when);
            if !pattern.audible(r, solo) {
                continue;
            }
            let degrees = song.map_or(pattern.home.degree_count(), |s| s.scale.degrees(&pattern.home, &project.tunings)) as i32;
            self.collect_notes(v, l, !project.rig[inst_i].drums.is_empty(), degrees, tick, when, step_ns);
            self.effects(v, l, tick, when, step_ns);
            self.emit_notes(v, inst_i, project, song, pattern);
        }
    }

    /// System controller lanes write their settings; trigger lanes fire.
    fn sc_writes(&mut self, t: usize, v: usize, item: usize, x: &ScCtx) {
        for (li, lane) in x.l.lanes.iter().enumerate().take(MAX_LANES) {
            let c = v * MAX_LANES + li;
            let cell = lane.cell(self.lane_pos[c] as usize).filter(|_| self.fired[c]);
            match lane.kind {
                LaneKind::Sc(r) => {
                    let gen_moved = x.l.generators.iter().any(|g| g.lane == lane.uid);
                    let held = lane.default.form != Form::Diff || lane.default.a != 0;
                    if cell.is_none() && !gen_moved && lane.takes.is_empty() && !held && self.latched[c].is_none() {
                        continue;
                    }
                    let own = Self::sc_own(r, x);
                    let base = match cell {
                        Some(val) => {
                            let b = val.resolve(own);
                            if val.mode == Mode::Latch {
                                self.latched[c] = Some(b as i16);
                            }
                            b
                        }
                        None => self.latched[c].map_or_else(|| lane.default.resolve(own), i32::from),
                    };
                    let value = base as f32 + self.val[c] - self.raw[c];
                    let def = r.def(Self::sc_part(r, x.l, x.g, x.sd));
                    let value = def.map_or(value.round() as i16, |d| d.clamp(value.round() as i32));
                    let step_only = cell.is_some_and(|val| val.mode == Mode::Lock) && !gen_moved;
                    self.write_override(r, scope_of(r, t, v, item), value, t as u8, step_only);
                }
                LaneKind::Trigger(tr) if cell.is_some() => self.trigger(v, tr),
                _ => {}
            }
        }
    }

    /// For each controller number the winning lane sends, ahead of the step's notes.
    fn cc_out(&mut self, v: usize, l: &Loop, inst: u8, when: u64) {
        for (li, lane) in l.lanes.iter().enumerate().take(MAX_LANES) {
            let LaneKind::Cc(n) = lane.kind else { continue };
            if self.winner(v, l, |k| k == LaneKind::Cc(n)) != Some(li) {
                continue;
            }
            let c = v * MAX_LANES + li;
            self.send_cc(v, c, inst, n, self.val[c].round() as i32, when);
        }
    }

    /// The voice's notes this step, ratchets spread out, before effects.
    #[allow(clippy::too_many_arguments)]
    fn collect_notes(&mut self, v: usize, l: &Loop, drums: bool, degrees: i32, tick: u64, when: u64, step_ns: u64) {
        self.notes.clear();
        let pick = |li: Option<usize>, d: f32| li.map_or(d, |li| self.val[v * MAX_LANES + li]);
        let velocity = pick(self.winner(v, l, |k| k == LaneKind::Velocity), 100.0).round() as i32;
        let gate = (pick(self.winner(v, l, |k| k == LaneKind::Length), 6.0).round() as i64).clamp(1, MAX_GATE_TICKS as i64) as u64;
        let gate_ns = self.tick_time(tick + gate) - self.tick_time(tick);
        let (hits_v, vramp, pramp) = match self.winner(v, l, |k| k == LaneKind::Ratchet) {
            Some(li) => {
                let c = v * MAX_LANES + li;
                let x = l.lanes[li].value(self.lane_pos[c] as usize);
                ((self.val[c].round() as i64).clamp(1, MAX_HITS as i64) as u64, x.b, x.c)
            }
            None => (1, 0, 0),
        };
        for (li, lane) in l.lanes.iter().enumerate().take(MAX_LANES) {
            let c = v * MAX_LANES + li;
            if lane.kind != LaneKind::Note || !self.fired[c] || !lane.gate(self.lane_pos[c] as usize) {
                continue;
            }
            let x = lane.value(self.lane_pos[c] as usize);
            let moved = (self.val[c] - self.raw[c]).round() as i32;
            let pitch = if drums { x.a as i32 + moved } else { x.b as i32 * degrees + x.a as i32 - 1 + moved };
            let hits = (hits_v * self.hits[c] as u64).clamp(1, MAX_HITS as u64);
            let spacing = step_ns / hits;
            let len = if hits > 1 { gate_ns.min(spacing) } else { gate_ns };
            for k in 0..hits as usize {
                let noise = hash32(tick as u32 ^ hash32(k as u32 + 1));
                let vel = velocity * vel_ramp(vramp, k, hits as usize, noise) / 100;
                let dp = if drums { 0 } else { pitch_ramp(pramp, k) };
                if self.notes.len() < STEP_NOTES {
                    self.notes.push(NoteOut { pitch: pitch + dp, drum: drums, velocity: vel, len_ns: len, at: when + k as u64 * spacing });
                }
            }
        }
    }

    /// Turns the step's notes into MIDI notes of the song's scale, with a tuning bend first.
    fn emit_notes(&mut self, v: usize, inst_i: usize, project: &Project, song: Option<&Song>, pattern: &Pattern) {
        let inst = &project.rig[inst_i];
        for i in 0..self.notes.len() {
            let n = self.notes[i];
            let (note, cents) = if n.drum {
                (n.pitch, 0.0)
            } else {
                // Without a song the pattern plays in its home scale.
                let x = match song {
                    Some(s) => s.scale.pitch(&pattern.home, &project.tunings, n.pitch),
                    None => SongScale::Builtin(pattern.home).pitch(&pattern.home, &project.tunings, n.pitch),
                };
                (x.note, x.cents)
            };
            if inst.bend_tune && !n.drum {
                let range = inst.bend_range.max(1) as f32 * 100.0;
                let b = (8192.0 + cents / range * 8192.0).round().clamp(0.0, 16383.0) as u16;
                self.push(n.at, Act::Bend { voice: v as u16, inst: inst_i as u8, value: b });
            }
            let act = Act::On {
                voice: v as u16,
                inst: inst_i as u8,
                note: note.clamp(0, 127) as u8,
                velocity: n.velocity.clamp(1, 127) as u8,
                off_ns: n.at + n.len_ns.max(1),
                // One bend per channel: a tuned instrument plays mono.
                mono: !inst.poly || (inst.bend_tune && !n.drum),
            };
            self.push(n.at, act);
        }
    }

    /// The setting's own value a controller's differences and multipliers apply to.
    fn sc_own(r: ScRef, x: &ScCtx) -> i32 {
        let ScCtx { song, pattern, l, g, p, .. } = *x;
        let part_p = |d: Option<i16>| d.map_or(0, i32::from);
        match r {
            ScRef::Tempo => song.map_or(120, |s| (s.tempo_milli / 1000) as i32),
            ScRef::ChainSwing => p.swing as i32,
            ScRef::PatternSwing => pattern.swing.unwrap_or(p.swing) as i32,
            ScRef::LoopSwing => l.swing.or(pattern.swing).unwrap_or(p.swing) as i32,
            ScRef::DriverOn(k) => part_p(l.drivers.as_ref().and_then(|d| d.get(k as usize)).map(|d| d.on as i16)),
            ScRef::Driver(k, i) => part_p(l.drivers.as_ref().and_then(|d| d.get(k as usize)).map(|d| d.get(i as usize))),
            ScRef::GroupDriverOn(k) => part_p(g.and_then(|g| g.drivers.get(k as usize)).map(|d| d.on as i16)),
            ScRef::GroupDriver(k, i) => part_p(g.and_then(|g| g.drivers.get(k as usize)).map(|d| d.get(i as usize))),
            ScRef::SongDriverOn(k) => part_p(song.and_then(|s| s.drivers.get(k as usize).copied().flatten()).map(|d| d.on as i16)),
            ScRef::SongDriver(k, i) => part_p(song.and_then(|s| s.drivers.get(k as usize).copied().flatten()).map(|d| d.get(i as usize))),
            ScRef::GenOn(k) => part_p(l.generators.get(k as usize).map(|x| x.part.on as i16)),
            ScRef::Gen(k, i) => part_p(l.generators.get(k as usize).map(|x| x.part.get(i as usize))),
            ScRef::EffectOn(k) => part_p(l.effects.get(k as usize).map(|e| e.on as i16)),
            ScRef::Effect(k, i) => part_p(l.effects.get(k as usize).map(|e| e.get(i as usize))),
            ScRef::PatternCross(i, o) => pattern.matrix.get(i as usize, o as usize) as i32,
            ScRef::SongCross(i, o) => song.map_or(0, |s| s.matrix.get(i as usize, o as usize) as i32),
        }
    }

    /// Runs the step's notes through the loop's note effects, top to bottom.
    fn effects(&mut self, v: usize, l: &Loop, tick: u64, when: u64, step_ns: u64) {
        let tick_ns = step_ns / TICKS_PER_STEP;
        for (ei, e) in l.effects.iter().enumerate().take(MAX_EFFECTS) {
            let e = self.patched(*e, ScRef::EffectOn(ei as u8), |p| ScRef::Effect(ei as u8, p), v as u32);
            if !e.on {
                continue;
            }
            self.spare.clear();
            match e.kind {
                EffectKind::Transpose => {
                    for n in self.notes.iter_mut().filter(|n| !n.drum) {
                        n.pitch += e.get(0) as i32;
                    }
                }
                EffectKind::Chance => {
                    let seed = e.get(1) as u32;
                    let drop = e.get(0) as u32;
                    let mut i = 0;
                    self.notes.retain(|_| {
                        i += 1;
                        hash32(seed.wrapping_mul(31) ^ hash32(tick as u32 ^ (i << 20))) % 100 >= drop
                    });
                }
                EffectKind::Chord => {
                    for n in self.notes.iter().filter(|n| !n.drum) {
                        for k in 0..3 {
                            let add = e.get(k) as i32;
                            if add != 0 && self.spare.len() < STEP_NOTES {
                                self.spare.push(NoteOut { pitch: n.pitch + add, ..*n });
                            }
                        }
                    }
                    self.append_spare();
                }
                EffectKind::Echo => {
                    let time = e.get(0).max(1) as u64 * tick_ns;
                    let repeats = e.get(1).clamp(1, 8) as u64;
                    let keep = 100 - e.get(2).clamp(0, 90) as i32;
                    for n in self.notes.iter() {
                        let mut vel = n.velocity;
                        for k in 1..=repeats {
                            vel = vel * keep / 100;
                            if vel < 1 || self.spare.len() >= STEP_NOTES {
                                break;
                            }
                            let dp = if n.drum { 0 } else { e.get(3) as i32 * k as i32 };
                            self.spare.push(NoteOut { pitch: n.pitch + dp, velocity: vel, at: n.at + k * time, ..*n });
                        }
                    }
                    self.append_spare();
                }
                EffectKind::Arp => {
                    // New notes replace the held ones; without new notes the held ones go on.
                    if !self.notes.is_empty() {
                        let mut held = [0i32; ARP_HELD];
                        let mut n = 0;
                        for x in self.notes.iter().filter(|x| !x.drum).take(ARP_HELD) {
                            held[n] = x.pitch;
                            n += 1;
                        }
                        held[..n].sort_unstable();
                        self.arp[v] = held;
                        self.arp_n[v] = n as u8;
                    }
                    let n = self.arp_n[v] as usize;
                    if n == 0 {
                        continue;
                    }
                    let template = self.notes.first().copied().unwrap_or(NoteOut { velocity: 100, len_ns: step_ns / 2, at: when, ..NoteOut::default() });
                    self.notes.clear();
                    let rate = e.get(1).clamp(1, 8) as u64;
                    let spacing = step_ns / rate;
                    for k in 0..rate {
                        let i = self.arp_i[v] as usize;
                        self.arp_i[v] = self.arp_i[v].wrapping_add(1);
                        let idx = match e.get(0) {
                            1 => n - 1 - i % n,
                            2 if n > 1 => {
                                let cyc = 2 * n - 2;
                                let j = i % cyc;
                                if j < n { j } else { cyc - j }
                            }
                            3 => (hash32(tick as u32 ^ i as u32) % n as u32) as usize,
                            _ => i % n,
                        };
                        let pitch = self.arp[v][idx.min(n - 1)];
                        self.notes.push(NoteOut { pitch, drum: false, len_ns: template.len_ns.min(spacing), at: when + k * spacing, ..template });
                    }
                }
            }
        }
    }

    fn append_spare(&mut self) {
        for i in 0..self.spare.len() {
            if self.notes.len() < STEP_NOTES {
                let n = self.spare[i];
                self.notes.push(n);
            }
        }
    }

    fn send_cc(&mut self, v: usize, c: usize, inst: u8, cc: u8, value: i32, at: u64) {
        let value = value.clamp(0, 127) as i16;
        if self.last_cc[c] != value {
            self.last_cc[c] = value;
            self.push(at, Act::Cc { voice: v as u16, inst, cc: cc & 0x7F, value: value as u8 });
        }
    }

    /// Between steps, CC lanes moved by an LFO follow it at clock rate.
    fn stream(&mut self, tick: u64, at: u64, project: &Project) {
        for t in 0..MAX_TRACKS {
            let Some(k) = self.track_block[t] else { continue };
            let Some(pattern) = project.patterns.get(self.timeline.placed[k as usize].pattern) else { continue };
            for (vi, (_, l, _)) in pattern.voices().enumerate() {
                if !l.generators.iter().any(|g| g.part.kind == GenKind::Lfo) {
                    continue;
                }
                let Some(inst) = project.instrument_index(&l.instrument) else { continue };
                if inst < 64 && self.silenced[t] & (1 << inst) != 0 {
                    continue;
                }
                let v = t * MAX_LOOPS + vi;
                for (gi, gn) in l.generators.iter().enumerate().take(MAX_GENERATORS) {
                    if gn.part.kind != GenKind::Lfo {
                        continue;
                    }
                    let part = self.patched(gn.part, ScRef::GenOn(gi as u8), |p| ScRef::Gen(gi as u8, p), v as u32);
                    let Some(li) = l.lane_by_uid(gn.lane).filter(|li| *li < MAX_LANES) else { continue };
                    let LaneKind::Cc(n) = l.lanes[li].kind else { continue };
                    if !part.on {
                        continue;
                    }
                    let c = v * MAX_LANES + li;
                    let r = &mut self.gens[v * MAX_GENERATORS + gi];
                    let x = lfo(r, &part, tick, at);
                    let amount = part.get(GEN_OFFSET) as f32 / 100.0 + part.get(GEN_DEPTH) as f32 / 100.0 * x;
                    self.send_cc(v, c, inst as u8, n, (self.raw[c] + amount * 127.0).round() as i32, at);
                }
            }
        }
    }

    fn release_all(&mut self, at: u64, out: &mut impl FnMut(u64, Event)) {
        self.queue.clear();
        for slot in self.sounding.iter_mut() {
            if let Some(s) = slot.take() {
                out(at, Event::NoteOff { inst: s.inst, note: s.note });
            }
        }
    }

    /// Ends the notes of one track and drops what it still had queued.
    fn release_track(&mut self, t: usize, at: u64, out: &mut impl FnMut(u64, Event)) {
        let voices = (t * MAX_LOOPS) as u16..((t + 1) * MAX_LOOPS) as u16;
        self.queue.retain(|x| x.act.voice().is_none_or(|v| !voices.contains(&v)));
        for slot in self.sounding.iter_mut() {
            if let Some(s) = slot.filter(|s| voices.contains(&s.voice)) {
                out(at, Event::NoteOff { inst: s.inst, note: s.note });
                *slot = None;
            }
        }
    }

    /// A new block on a track: its voices start fresh and its controller writes end.
    fn reset_track(&mut self, t: usize) {
        for v in t * MAX_LOOPS..(t + 1) * MAX_LOOPS {
            self.played[v * MAX_LANES * STEPS..(v + 1) * MAX_LANES * STEPS].fill(None);
            for c in v * MAX_LANES..(v + 1) * MAX_LANES {
                self.latched[c] = None;
                self.last_cc[c] = -1;
                self.lane_pos[c] = 0;
                self.fired[c] = false;
                self.has_cell[c] = false;
            }
            self.gens[v * MAX_GENERATORS..(v + 1) * MAX_GENERATORS].fill(GEN_RUN);
            self.choke[v] = None;
            self.arp_n[v] = 0;
            self.arp_i[v] = 0;
        }
        for o in self.overrides.iter_mut() {
            if o.is_some_and(|o| o.track as usize == t) {
                *o = None;
            }
        }
    }

    fn reset_all(&mut self) {
        for t in 0..MAX_TRACKS {
            self.reset_track(t);
        }
        self.overrides = [None; OVERRIDES];
        self.track_block = [None; MAX_TRACKS];
        self.silenced = [0; MAX_TRACKS];
        self.song = Id::NONE;
    }
}

fn lfo(r: &mut GenRun, part: &Part<GenKind>, tick: u64, at: u64) -> f32 {
    let rate = part.get(3).max(1) as f64;
    let phase = if part.get(4) == 1 {
        at.saturating_sub(r.origin_ns) as f64 * rate / 100.0 / 1e9
    } else {
        tick.saturating_sub(r.origin_tick) as f64 * 100.0 / (rate * PPQN as f64)
    };
    let cycle = phase.floor() as i64;
    if r.fresh || cycle != r.cycle {
        r.fresh = false;
        r.cycle = cycle;
        r.rng = hash32(r.rng.wrapping_add(0x9e37_79b9));
        r.held = r.rng as f32 / u32::MAX as f32 * 2.0 - 1.0;
    }
    shape_at(part.get(2), phase.fract() as f32, r.held)
}

/// Percent of the step's velocity for ratchet hit `k` of `hits`.
fn vel_ramp(ramp: i16, k: usize, hits: usize, noise: u32) -> i32 {
    const LOW: i32 = 40;
    let last = (hits.max(2) - 1) as i32;
    match ramp {
        1 => LOW + (100 - LOW) * k as i32 / last,
        2 => 100 - (100 - LOW) * k as i32 / last,
        3 => LOW + (noise % (101 - LOW) as u32) as i32,
        _ => 100,
    }
}

/// Degrees a ratchet's pitch ramp moves hit `k`.
fn pitch_ramp(ramp: i16, k: usize) -> i32 {
    match ramp {
        1 => k as i32,
        2 => -(k as i32),
        _ => 0,
    }
}
