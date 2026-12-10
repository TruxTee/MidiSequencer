//! Pure timing core: no OS calls, no allocation in `advance`. Time is nanoseconds on any
//! monotonic clock. Plays a playlist of pattern slots; each pattern runs for its own length,
//! its loops wrap at theirs.

use crate::model::{Cell, Loop, Project, Scale, SlotRef, MAX_CC_LANES, MAX_LOOPS, TICKS_PER_STEP};

pub const PPQN: u64 = 24;
pub const BPM_MILLI_MIN: u32 = 20_000;
pub const BPM_MILLI_MAX: u32 = 300_000;
/// Upper bound on ticks handled per advance() call, so a stalled caller cannot spin forever.
const MAX_TICKS_PER_ADVANCE: u32 = 1024;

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

/// What the playlist is built from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Song(SlotRef),
    /// One pattern on repeat, while it is being edited.
    Pattern(SlotRef),
}

#[derive(Clone, Copy)]
struct Sounding {
    inst: u8,
    note: u8,
    off_tick: u64,
}

pub struct Sequencer {
    bpm_milli: u32,
    running: bool,
    // Tick times are computed from an anchor, never accumulated, so tempo math cannot drift.
    anchor_ns: u64,
    anchor_tick: u64,
    next_tick: u64,
    source: Source,
    playlist: Vec<SlotRef>,
    index: usize,
    cue: usize,
    /// Steps played in the current pattern.
    step: u64,
    /// Instrument names in routing order; a loop's destination is looked up here.
    instruments: Vec<String>,
    sounding: [Option<Sounding>; MAX_LOOPS],
    latched: [[Option<i16>; MAX_CC_LANES]; MAX_LOOPS],
    last_cc: [[i16; MAX_CC_LANES]; MAX_LOOPS],
}

impl Sequencer {
    pub fn new(bpm_milli: u32, instruments: Vec<String>) -> Self {
        Sequencer {
            bpm_milli: bpm_milli.clamp(BPM_MILLI_MIN, BPM_MILLI_MAX),
            running: false,
            anchor_ns: 0,
            anchor_tick: 0,
            next_tick: 0,
            source: Source::Song(SlotRef::FIRST),
            playlist: Vec::with_capacity(256),
            index: 0,
            cue: 0,
            step: 0,
            instruments,
            sounding: [None; MAX_LOOPS],
            latched: [[None; MAX_CC_LANES]; MAX_LOOPS],
            last_cc: [[-1; MAX_CC_LANES]; MAX_LOOPS],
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

    pub fn position(&self) -> usize {
        self.index
    }

    pub fn cue(&self) -> usize {
        self.cue
    }

    pub fn playlist(&self) -> &[SlotRef] {
        &self.playlist
    }

    pub fn instruments(&self) -> &[String] {
        &self.instruments
    }

    /// Step of the current pattern that is playing (or last played).
    pub fn pattern_step(&self) -> u64 {
        self.step.saturating_sub(1)
    }

    pub fn current_pattern(&self) -> Option<SlotRef> {
        self.playlist.get(self.index).copied()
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
            self.cue = 0;
            self.rebuild(project);
            self.jump(0, now_ns, out);
        } else {
            self.rebuild(project);
        }
    }

    /// Re-reads the playlist after the structure changed; keeps the position where possible.
    pub fn rebuild(&mut self, project: &Project) {
        match self.source {
            Source::Song(s) => project.song_playlist(s, &mut self.playlist),
            Source::Pattern(p) => {
                self.playlist.clear();
                if project.patterns.get(p).is_some() {
                    self.playlist.push(p);
                }
            }
        }
        let last = self.playlist.len().saturating_sub(1);
        self.index = self.index.min(last);
        self.cue = self.cue.min(last);
    }

    /// Play from the position, or continue after a pause.
    pub fn play(&mut self, now_ns: u64, out: &mut impl FnMut(u64, Event)) {
        if self.running {
            return;
        }
        self.running = true;
        self.anchor_ns = now_ns;
        self.anchor_tick = self.next_tick;
        let fresh = self.index == 0 && self.step == 0;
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

    pub fn set_cue(&mut self) {
        self.cue = self.index;
    }

    /// Moves to a playlist entry at once. While running, the new pattern starts at the next
    /// step boundary so MIDI clock keeps its spacing.
    pub fn jump(&mut self, index: usize, now_ns: u64, out: &mut impl FnMut(u64, Event)) {
        self.release_all(now_ns, out);
        self.index = index.min(self.playlist.len().saturating_sub(1));
        self.step = 0;
        self.reset_lanes();
        if !self.running {
            self.next_tick -= self.next_tick % TICKS_PER_STEP;
            self.anchor_tick = self.next_tick;
        }
    }

    pub fn jump_to_cue(&mut self, now_ns: u64, out: &mut impl FnMut(u64, Event)) {
        self.jump(self.cue, now_ns, out);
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
        self.running.then(|| self.tick_time(self.next_tick))
    }

    /// Emits every event due at or before `now_ns`, each with its scheduled time.
    pub fn advance(&mut self, now_ns: u64, project: &Project, out: &mut impl FnMut(u64, Event)) {
        for _ in 0..MAX_TICKS_PER_ADVANCE {
            if !self.running {
                return;
            }
            let at = self.tick_time(self.next_tick);
            if at > now_ns {
                return;
            }
            let tick = self.next_tick;
            self.next_tick += 1;
            out(at, Event::Clock);
            self.release_due(tick, at, out);
            if tick % TICKS_PER_STEP == 0 {
                self.step_start(tick, at, project, out);
            }
        }
    }

    fn step_start(&mut self, tick: u64, at: u64, project: &Project, out: &mut impl FnMut(u64, Event)) {
        let len = self.current_pattern().and_then(|r| project.patterns.get(r)).map_or(0, |p| p.length as u64);
        if self.step >= len {
            self.release_all(at, out);
            self.reset_lanes();
            self.step = 0;
            self.index += 1;
            if self.index >= self.playlist.len() {
                match self.source {
                    Source::Pattern(_) => self.index = 0,
                    Source::Song(_) => {
                        // Song end: stop and return to the cue.
                        self.running = false;
                        out(at, Event::Stop);
                        self.index = self.cue.min(self.playlist.len().saturating_sub(1));
                        return;
                    }
                }
            }
        }
        let Some(pattern) = self.current_pattern().and_then(|r| project.patterns.get(r)) else {
            return;
        };
        let playing = project.playing_scale();
        let step = self.step;
        // Order at one instant: lanes returning to their default, then notes, then step values.
        for pass in [CcPass::Defaults, CcPass::Notes, CcPass::Values] {
            for (i, lp) in pattern.loops.iter().take(MAX_LOOPS).enumerate() {
                let Some(inst) = self.instruments.iter().position(|n| *n == lp.dest) else {
                    continue;
                };
                let ls = (step % lp.length.max(1) as u64) as usize;
                if pass == CcPass::Defaults && ls == 0 {
                    self.latched[i] = [None; MAX_CC_LANES];
                }
                match pass {
                    CcPass::Notes => self.note(i, inst as u8, lp, ls, &pattern.home, &playing, tick, at, out),
                    _ => self.ccs(i, inst as u8, lp, ls, pass, at, out),
                }
            }
        }
        self.step += 1;
    }

    #[allow(clippy::too_many_arguments)]
    fn note(&mut self, i: usize, inst: u8, lp: &Loop, ls: usize, home: &Scale, playing: &Scale, tick: u64, at: u64, out: &mut impl FnMut(u64, Event)) {
        if lp.on.value(ls) == 0 {
            return;
        }
        let drum = lp.drum.value(ls);
        let note = if drum >= 0 {
            drum as i32
        } else {
            playing.snap(home.note(lp.degree.value(ls), lp.octave.value(ls)))
        };
        let note = note.clamp(0, 127) as u8;
        let velocity = lp.velocity.value(ls).clamp(1, 127) as u8;
        let gate = lp.gate.value(ls).clamp(1, crate::model::MAX_GATE_TICKS) as u64;
        if let Some(s) = self.sounding[i].take() {
            out(at, Event::NoteOff { inst: s.inst, note: s.note });
        }
        out(at, Event::NoteOn { inst, note, velocity });
        self.sounding[i] = Some(Sounding { inst, note, off_tick: tick + gate });
    }

    #[allow(clippy::too_many_arguments)]
    fn ccs(&mut self, i: usize, inst: u8, lp: &Loop, ls: usize, pass: CcPass, at: u64, out: &mut impl FnMut(u64, Event)) {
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
            let value = value.clamp(0, 127);
            if pass == wanted && self.last_cc[i][j] != value {
                self.last_cc[i][j] = value;
                out(at, Event::Cc { inst, cc: cl.cc & 0x7F, value: value as u8 });
            }
        }
    }

    fn release_due(&mut self, tick: u64, at: u64, out: &mut impl FnMut(u64, Event)) {
        for slot in self.sounding.iter_mut() {
            if let Some(s) = *slot {
                if s.off_tick <= tick {
                    out(at, Event::NoteOff { inst: s.inst, note: s.note });
                    *slot = None;
                }
            }
        }
    }

    /// Releases the notes that were actually started, even if steps were edited meanwhile.
    fn release_all(&mut self, at: u64, out: &mut impl FnMut(u64, Event)) {
        for slot in self.sounding.iter_mut() {
            if let Some(s) = slot.take() {
                out(at, Event::NoteOff { inst: s.inst, note: s.note });
            }
        }
    }

    fn reset_lanes(&mut self) {
        self.latched = [[None; MAX_CC_LANES]; MAX_LOOPS];
        self.last_cc = [[-1; MAX_CC_LANES]; MAX_LOOPS];
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CcPass {
    Defaults,
    Notes,
    Values,
}
