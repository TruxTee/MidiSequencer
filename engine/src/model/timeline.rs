//! What plays: a level (project, song, chain or pattern) laid out as blocks at absolute steps.
//! Built outside the timing path whenever the project changes. Only the playing level's
//! markers count; the levels below play straight through.

use super::{Chain, Id, Marks, Project, MAX_TRACKS};

/// What the timeline is built from. Chains and patterns carry the song (and chain) they were
/// reached through, for tempo, scale, swing and grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    None,
    Project,
    Song(Id),
    Chain { chain: Id, song: Option<Id> },
    /// One pattern on repeat.
    Pattern { pattern: Id, chain: Option<Id>, song: Option<Id> },
}

/// One block on the timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub pattern: Id,
    pub start: u64,
    pub end: u64,
    pub track: u8,
    /// The chain's swing, for a pattern that follows it.
    pub swing: u8,
    /// Instruments its loops send to, one bit per instrument index below 64.
    pub insts: u64,
    /// The song it plays in (tempo, scale, song drivers, song matrix); NONE without one.
    pub song: Id,
}

/// A song or chain span, for the position shown and tempo changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub id: Id,
    pub start: u64,
    pub len: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Timeline {
    pub placed: Vec<Placed>,
    pub songs: Vec<Span>,
    pub chains: Vec<Span>,
    /// Loop outs: reaching the first step jumps to the second.
    pub jumps: Vec<(u64, u64)>,
    pub cues: Vec<u64>,
    pub len: u64,
    /// Starts again at its end (a pattern) instead of stopping.
    pub repeat: bool,
}

impl Timeline {
    /// The song playing at step `at`.
    pub fn song_at(&self, at: u64) -> Option<Id> {
        self.songs.iter().rev().find(|s| s.start <= at).map(|s| s.id)
    }

    pub fn chain_at(&self, at: u64) -> Option<&Span> {
        self.chains.iter().rev().find(|s| s.start <= at && at < s.start + s.len)
    }

    /// Where a jump to the cue goes from `at`: the nearest cue at or before it, else the start.
    pub fn cue_of(&self, at: u64) -> u64 {
        self.cues.iter().copied().filter(|c| *c <= at).max().unwrap_or(0)
    }
}

impl Project {
    fn insts(&self, pattern: Id) -> u64 {
        self.patterns.get(pattern).map_or(0, |p| {
            p.voices().filter_map(|(_, l, _)| self.instrument_index(&l.instrument)).filter(|i| *i < 64).fold(0u64, |m, i| m | 1 << i)
        })
    }

    /// Adds a chain's blocks at step `at`; returns its length.
    fn lay_chain(&self, c: &Chain, song: Id, at: u64, t: &mut Timeline) -> u64 {
        let len = self.chain_len(c);
        for b in &c.blocks {
            if b.track as usize >= MAX_TRACKS {
                continue;
            }
            let start = at + b.start as u64;
            let end = start + self.pattern_len(b.pattern);
            t.placed.push(Placed { pattern: b.pattern, start, end, track: b.track, swing: c.swing, insts: self.insts(b.pattern), song });
        }
        if len > 0 {
            t.chains.push(Span { id: c.id, start: at, len });
        }
        len
    }

    /// A song's chains one after another; returns its length.
    fn lay_song(&self, song: Id, at: u64, t: &mut Timeline) -> u64 {
        let Some(s) = self.songs.get(song) else { return 0 };
        t.songs.push(Span { id: song, start: at, len: 0 });
        let mut pos = at;
        for c in s.chains.iter().filter_map(|c| self.chains.get(*c)) {
            pos += self.lay_chain(c, song, pos, t);
        }
        if let Some(last) = t.songs.last_mut() {
            last.len = pos - at;
        }
        pos - at
    }

    /// Markers of a list level: positions are entries, turned into the entries' steps.
    fn list_marks(marks: &Marks, starts: &[u64], end: u64, t: &mut Timeline) {
        let step = |i: u32| starts.get(i as usize).copied().unwrap_or(end);
        for (from, to) in marks.jumps() {
            t.jumps.push((step(from), step(to)));
        }
        t.cues.extend(marks.cues().map(step));
    }

    pub fn timeline(&self, src: Source) -> Timeline {
        let mut t = Timeline::default();
        match src {
            Source::None => {}
            Source::Project => {
                let mut starts = Vec::new();
                for s in &self.sequence {
                    starts.push(t.len);
                    t.len += self.lay_song(*s, t.len, &mut t);
                }
                Self::list_marks(&self.marks, &starts, t.len, &mut t);
            }
            Source::Song(id) => {
                let Some(s) = self.songs.get(id) else { return t };
                t.songs.push(Span { id, start: 0, len: 0 });
                let mut starts = Vec::new();
                for c in &s.chains {
                    starts.push(t.len);
                    if let Some(c) = self.chains.get(*c) {
                        t.len += self.lay_chain(c, id, t.len, &mut t);
                    }
                }
                t.songs[0].len = t.len;
                Self::list_marks(&s.marks, &starts, t.len, &mut t);
            }
            Source::Chain { chain, song } => {
                let Some(c) = self.chains.get(chain) else { return t };
                let song = song.unwrap_or(Id::NONE);
                t.songs.push(Span { id: song, start: 0, len: 0 });
                t.len = self.lay_chain(c, song, 0, &mut t);
                t.songs[0].len = t.len;
                t.jumps.extend(c.marks.jumps().into_iter().map(|(a, b)| (a as u64, b as u64)));
                t.cues.extend(c.marks.cues().map(u64::from));
            }
            Source::Pattern { pattern, chain, song } => {
                let len = self.pattern_len(pattern);
                if len == 0 {
                    return t;
                }
                let swing = chain.and_then(|c| self.chains.get(c)).map_or(super::SWING_MIN, |c| c.swing);
                let song = song.unwrap_or(Id::NONE);
                t.songs.push(Span { id: song, start: 0, len });
                t.placed.push(Placed { pattern, start: 0, end: len, track: 0, swing, insts: self.insts(pattern), song });
                t.len = len;
                t.repeat = true;
            }
        }
        t
    }
}
