//! Project data: books of 8 x 8 pages whose slots hold songs, chains and patterns. A song
//! lists chain slots, a chain lists pattern slots, a pattern holds its loops, a loop holds
//! lanes of step cells. Pure data: no I/O.

use serde::{Deserialize, Serialize};
use std::fmt;

pub const STEPS: usize = 32;
pub const SLOTS: usize = 64;
pub const MAX_LOOPS: usize = 16;
pub const MAX_CC_LANES: usize = 8;
pub const NAME_MAX: usize = 9;
pub const TICKS_PER_STEP: u64 = 6;
pub const MAX_GATE_TICKS: i16 = 192;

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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcLane {
    pub cc: u8,
    pub lane: Lane,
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
        }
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
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pattern {
    pub name: String,
    /// Steps until the chain moves on.
    pub length: u8,
    /// The scale the pattern was programmed in; its degrees mean notes of this scale.
    pub home: Scale,
    pub loops: Vec<Loop>,
}

impl Pattern {
    pub fn new(name: &str, home: Scale) -> Self {
        Pattern { name: name.into(), length: 16, home, loops: Vec::new() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chain {
    pub name: String,
    pub entries: Vec<SlotRef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Song {
    pub name: String,
    /// The playing scale: every pattern snaps to it.
    pub scale: Scale,
    pub entries: Vec<SlotRef>,
}

/// Page (0 = main page) and slot (0..64, row-major) in a book.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SlotRef {
    pub page: u16,
    pub slot: u8,
}

impl SlotRef {
    pub const FIRST: SlotRef = SlotRef { page: 0, slot: 0 };
}

/// "f3" on the main page (row f, column 3), "2.f3" on page 2.
impl fmt::Display for SlotRef {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let row = (b'a' + self.slot / 8) as char;
        let col = self.slot % 8 + 1;
        if self.page == 0 { write!(f, "{row}{col}") } else { write!(f, "{}.{row}{col}", self.page + 1) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page<T> {
    pub name: String,
    pub slots: Vec<Option<T>>,
}

impl<T> Page<T> {
    pub fn new(name: &str) -> Self {
        Page { name: name.into(), slots: (0..SLOTS).map(|_| None).collect() }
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

    pub fn get(&self, r: SlotRef) -> Option<&T> {
        self.pages.get(r.page as usize)?.slots.get(r.slot as usize)?.as_ref()
    }

    pub fn get_mut(&mut self, r: SlotRef) -> Option<&mut T> {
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

    fn normalise(&mut self) {
        if self.pages.is_empty() {
            self.pages.push(Page::new("main"));
        }
        for p in &mut self.pages {
            p.slots.resize_with(SLOTS, || None);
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
    pub song: SlotRef,
    pub chain: SlotRef,
    pub pattern: SlotRef,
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
    pub tempo_milli: u32,
    pub patterns: Book<Pattern>,
    pub chains: Book<Chain>,
    pub songs: Book<Song>,
    /// The project's song sequence.
    pub setlist: Vec<SlotRef>,
    pub focus: Focus,
}

impl Project {
    /// One song, one chain, one pattern with one loop, all in slot a1 and in focus.
    pub fn new(instrument: &str) -> Self {
        let scale = Scale { root: 0, kind: ScaleKind::Major };
        let mut pattern = Pattern::new("pat1", scale);
        pattern.loops.push(Loop::new("loop1", instrument));
        Project::with_pattern(pattern, scale)
    }

    pub fn with_pattern(pattern: Pattern, scale: Scale) -> Self {
        let a1 = SlotRef::FIRST;
        let mut p = Project {
            tempo_milli: 120_000,
            patterns: Book::new(),
            chains: Book::new(),
            songs: Book::new(),
            setlist: vec![a1],
            focus: Focus { song: a1, chain: a1, pattern: a1 },
        };
        p.patterns.put(a1, Some(pattern));
        p.chains.put(a1, Some(Chain { name: "chain1".into(), entries: vec![a1] }));
        p.songs.put(a1, Some(Song { name: "song1".into(), scale, entries: vec![a1] }));
        p
    }

    pub fn focused_song(&self) -> Option<&Song> {
        self.songs.get(self.focus.song)
    }

    /// The scale everything plays in: the song in focus, or C chromatic without one.
    pub fn playing_scale(&self) -> Scale {
        self.focused_song().map(|s| s.scale).unwrap_or(Scale { root: 0, kind: ScaleKind::Chromatic })
    }

    pub fn name_of(&self, kind: Kind, r: SlotRef) -> Option<&str> {
        match kind {
            Kind::Pattern => self.patterns.get(r).map(|v| v.name.as_str()),
            Kind::Chain => self.chains.get(r).map(|v| v.name.as_str()),
            Kind::Song => self.songs.get(r).map(|v| v.name.as_str()),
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

    /// Everything that would break if the element in `r` went away: parents that list it,
    /// the setlist, and the focus.
    pub fn users(&self, kind: Kind, r: SlotRef) -> Vec<String> {
        let mut u = Vec::new();
        match kind {
            Kind::Pattern => {
                for (cr, c) in self.chains.filled() {
                    if c.entries.contains(&r) {
                        u.push(format!("chain {cr} {}", c.name));
                    }
                }
            }
            Kind::Chain => {
                for (sr, s) in self.songs.filled() {
                    if s.entries.contains(&r) {
                        u.push(format!("song {sr} {}", s.name));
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
            let r = SlotRef { page, slot };
            if self.name_of(kind, r).is_some() {
                for x in self.users(kind, r) {
                    u.push(format!("{r}: {x}"));
                }
            }
        }
        u
    }

    /// Pattern slots of a song in play order.
    pub fn song_playlist(&self, song: SlotRef, out: &mut Vec<SlotRef>) {
        out.clear();
        if let Some(s) = self.songs.get(song) {
            for c in &s.entries {
                if let Some(chain) = self.chains.get(*c) {
                    out.extend(chain.entries.iter().copied().filter(|p| self.patterns.get(*p).is_some()));
                }
            }
        }
    }

    /// Repairs files written by other versions: page sizes, step counts, lengths.
    pub fn normalise(&mut self) {
        self.patterns.normalise();
        self.chains.normalise();
        self.songs.normalise();
        for page in &mut self.patterns.pages {
            for p in page.slots.iter_mut().flatten() {
                p.length = p.length.clamp(1, STEPS as u8);
                p.loops.truncate(MAX_LOOPS);
                for l in &mut p.loops {
                    l.normalise();
                }
            }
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
