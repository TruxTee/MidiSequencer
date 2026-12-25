//! Arrangement: songs, chains and patterns in ID-keyed stores, books of named pages that show
//! them, the rig, and the project that owns it all.

use super::{
    next_name, Driver, Id, Matrix, Pattern, Scale, SongScale, Tuning, DEFAULT_GRID, DEFAULT_TEMPO, MAX_TRACKS, SONG_BUSES,
    SONG_DRIVERS, SWING_MIN,
};
use crate::presets::Presets;
use serde::{Deserialize, Serialize};

/// What a store holds: songs, chains, patterns.
pub trait Element {
    fn id(&self) -> Id;
    fn set_id(&mut self, id: Id);
    fn name(&self) -> &str;
    fn set_name(&mut self, name: String);
}

macro_rules! element {
    ($($t:ty),*) => {$(
        impl Element for $t {
            fn id(&self) -> Id { self.id }
            fn set_id(&mut self, id: Id) { self.id = id; }
            fn name(&self) -> &str { &self.name }
            fn set_name(&mut self, name: String) { self.name = name; }
        }
    )*};
}
element!(Song, Chain, Pattern);

/// Elements of one kind by ID.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Store<T> {
    pub items: Vec<T>,
}

impl<T> Default for Store<T> {
    fn default() -> Self {
        Store { items: Vec::new() }
    }
}

impl<T: Element> Store<T> {
    pub fn get(&self, id: Id) -> Option<&T> {
        self.items.iter().find(|v| v.id() == id && id != Id::NONE)
    }

    pub fn get_mut(&mut self, id: Id) -> Option<&mut T> {
        self.items.iter_mut().find(|v| v.id() == id && id != Id::NONE)
    }

    pub fn next_id(&self) -> Id {
        Id(self.items.iter().map(|v| v.id().0).max().unwrap_or(0) + 1)
    }

    /// Adds `v` under a new ID and returns it.
    pub fn add(&mut self, mut v: T) -> Id {
        let id = self.next_id();
        v.set_id(id);
        self.items.push(v);
        id
    }

    pub fn remove(&mut self, id: Id) -> Option<T> {
        let i = self.items.iter().position(|v| v.id() == id)?;
        Some(self.items.remove(i))
    }

    pub fn name_of(&self, id: Id) -> &str {
        self.get(id).map_or("?", |v| v.name())
    }

    /// Whether an element other than `except` is called `name`.
    pub fn name_taken(&self, name: &str, except: Id) -> bool {
        self.items.iter().any(|v| v.id() != except && v.name() == name)
    }

    /// A name not taken yet, counted up from `base`.
    pub fn free_name(&self, base: &str) -> String {
        let mut n = base.to_string();
        // Each round makes a new number; a project holds far fewer names than this.
        for _ in 0..10_000 {
            if !self.name_taken(&n, Id::NONE) {
                break;
            }
            n = next_name(&n);
        }
        n
    }
}

/// A named page of a book; `folder` names the library import it came with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    pub items: Vec<Id>,
}

impl Page {
    pub fn new(name: &str) -> Self {
        Page { name: name.into(), folder: String::new(), items: Vec::new() }
    }

    /// "drums", or "demo/drums" for a page that came with the import "demo".
    pub fn label(&self) -> String {
        if self.folder.is_empty() { self.name.clone() } else { format!("{}/{}", self.folder, self.name) }
    }
}

/// How a level's elements are shown for picking: named pages of IDs. The main page always
/// exists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Book {
    pub pages: Vec<Page>,
}

impl Default for Book {
    fn default() -> Self {
        Book { pages: vec![Page::new("main")] }
    }
}

impl Book {
    pub fn page_of(&self, id: Id) -> Option<usize> {
        self.pages.iter().position(|p| p.items.contains(&id))
    }

    pub fn put(&mut self, page: usize, id: Id) {
        let i = page.min(self.pages.len().saturating_sub(1));
        if let Some(p) = self.pages.get_mut(i) {
            p.items.push(id);
        }
    }

    pub fn forget(&mut self, id: Id) {
        for p in &mut self.pages {
            p.items.retain(|x| *x != id);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Song,
    Chain,
    Pattern,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Song => "song",
            Kind::Chain => "chain",
            Kind::Pattern => "pattern",
        }
    }
}

/// Loop in, loop out and cue. A loop out jumps back to the loop in before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Marker {
    LoopIn,
    LoopOut,
    Cue,
}

/// A marker on a level that orders time. `at` is a step (chain) or a list position (song,
/// project): loop in and cue mark a start, loop out the end it jumps back from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub at: u32,
    pub kind: Marker,
}

/// Markers of one level and its loop switch (Del).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marks {
    pub list: Vec<Mark>,
    pub loop_off: bool,
}

impl Marks {
    /// Sets or removes a marker of `kind` at `at`.
    pub fn toggle(&mut self, kind: Marker, at: u32) {
        if let Some(i) = self.list.iter().position(|m| m.kind == kind && m.at == at) {
            self.list.remove(i);
        } else {
            self.list.push(Mark { at, kind });
        }
    }

    pub fn has(&self, kind: Marker, at: u32) -> bool {
        self.list.iter().any(|m| m.kind == kind && m.at == at)
    }

    /// Loop jumps as (from, to): each loop out pairs with the nearest loop in before it.
    pub fn jumps(&self) -> Vec<(u32, u32)> {
        if self.loop_off {
            return Vec::new();
        }
        let mut m = self.list.clone();
        m.sort_by_key(|m| (m.at, m.kind != Marker::LoopOut));
        let mut open: Option<u32> = None;
        let mut out = Vec::new();
        for x in m {
            match x.kind {
                Marker::LoopIn => open = Some(x.at),
                Marker::LoopOut => {
                    if let Some(from) = open.take().filter(|f| *f < x.at) {
                        out.push((x.at, from));
                    }
                }
                Marker::Cue => {}
            }
        }
        out
    }

    pub fn cues(&self) -> impl Iterator<Item = u32> + '_ {
        self.list.iter().filter(|m| m.kind == Marker::Cue).map(|m| m.at)
    }
}

/// One appearance of a pattern on a chain's timeline (a DAW's clip).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub pattern: Id,
    /// Absolute step in the chain, so a chain plays the same in every song.
    pub start: u32,
    pub track: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chain {
    pub id: Id,
    pub name: String,
    /// Columns for parallel patterns.
    pub tracks: u8,
    /// Swing of the patterns that follow the chain: 50 straight .. 75.
    pub swing: u8,
    pub blocks: Vec<Block>,
    pub marks: Marks,
}

impl Chain {
    pub fn new(name: &str) -> Self {
        Chain { id: Id::NONE, name: name.into(), tracks: 1, swing: SWING_MIN, blocks: Vec::new(), marks: Marks::default() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub id: Id,
    pub name: String,
    pub tempo_milli: u32,
    pub scale: SongScale,
    /// Steps per grid unit: new patterns and loops get it as their length.
    pub grid: u8,
    pub chains: Vec<Id>,
    pub marks: Marks,
    /// sd1..sd8.
    pub drivers: Vec<Option<Driver>>,
    pub matrix: Matrix,
}

impl Song {
    pub fn new(name: &str) -> Self {
        Song {
            id: Id::NONE,
            name: name.into(),
            tempo_milli: DEFAULT_TEMPO,
            scale: SongScale::Builtin(Scale::C_MAJOR),
            grid: DEFAULT_GRID,
            chains: Vec::new(),
            marks: Marks::default(),
            drivers: vec![None; SONG_DRIVERS],
            matrix: Matrix::new(SONG_BUSES),
        }
    }
}

/// One sound of a drum instrument and the note that plays it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrumSound {
    pub name: String,
    pub note: u8,
}

/// A named destination: loops send to it by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instrument {
    pub name: String,
    /// Matched as a case-insensitive substring of the port name.
    pub port: String,
    /// 1..=16.
    pub channel: u8,
    /// Mono: a new note ends the one sounding.
    #[serde(default = "yes")]
    pub poly: bool,
    #[serde(default)]
    pub drums: Vec<DrumSound>,
    /// Scala tunings: nearest note plus pitch bend to the exact frequency.
    #[serde(default)]
    pub bend_tune: bool,
    /// Semitones of full pitch bend.
    #[serde(default = "two")]
    pub bend_range: u8,
}

fn yes() -> bool {
    true
}

fn two() -> u8 {
    2
}

impl Instrument {
    pub fn new(name: &str, port: &str, channel: u8) -> Self {
        Instrument { name: name.into(), port: port.into(), channel, poly: true, drums: Vec::new(), bend_tune: false, bend_range: 2 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub songs: Store<Song>,
    pub chains: Store<Chain>,
    pub patterns: Store<Pattern>,
    pub song_book: Book,
    pub chain_book: Book,
    pub pattern_book: Book,
    /// The project's song sequence.
    pub sequence: Vec<Id>,
    pub marks: Marks,
    pub rig: Vec<Instrument>,
    pub presets: Presets,
    /// Copies of the Scala files the songs use.
    pub tunings: Vec<Tuning>,
}

impl Project {
    /// An empty project with a rig.
    pub fn new(name: &str, rig: Vec<Instrument>) -> Self {
        Project {
            name: name.into(),
            songs: Store::default(),
            chains: Store::default(),
            patterns: Store::default(),
            song_book: Book::default(),
            chain_book: Book::default(),
            pattern_book: Book::default(),
            sequence: Vec::new(),
            marks: Marks::default(),
            rig,
            presets: Presets::default(),
            tunings: Vec::new(),
        }
    }

    pub fn book(&self, k: Kind) -> &Book {
        match k {
            Kind::Song => &self.song_book,
            Kind::Chain => &self.chain_book,
            Kind::Pattern => &self.pattern_book,
        }
    }

    pub fn book_mut(&mut self, k: Kind) -> &mut Book {
        match k {
            Kind::Song => &mut self.song_book,
            Kind::Chain => &mut self.chain_book,
            Kind::Pattern => &mut self.pattern_book,
        }
    }

    pub fn name_of(&self, k: Kind, id: Id) -> &str {
        match k {
            Kind::Song => self.songs.name_of(id),
            Kind::Chain => self.chains.name_of(id),
            Kind::Pattern => self.patterns.name_of(id),
        }
    }

    pub fn exists(&self, k: Kind, id: Id) -> bool {
        match k {
            Kind::Song => self.songs.get(id).is_some(),
            Kind::Chain => self.chains.get(id).is_some(),
            Kind::Pattern => self.patterns.get(id).is_some(),
        }
    }

    pub fn rename(&mut self, k: Kind, id: Id, name: String) {
        match k {
            Kind::Song => self.songs.get_mut(id).map(|v| v.set_name(name)),
            Kind::Chain => self.chains.get_mut(id).map(|v| v.set_name(name)),
            Kind::Pattern => self.patterns.get_mut(id).map(|v| v.set_name(name)),
        };
    }

    pub fn name_taken(&self, k: Kind, name: &str, except: Id) -> bool {
        match k {
            Kind::Song => self.songs.name_taken(name, except),
            Kind::Chain => self.chains.name_taken(name, except),
            Kind::Pattern => self.patterns.name_taken(name, except),
        }
    }

    pub fn free_name(&self, k: Kind, base: &str) -> String {
        match k {
            Kind::Song => self.songs.free_name(base),
            Kind::Chain => self.chains.free_name(base),
            Kind::Pattern => self.patterns.free_name(base),
        }
    }

    /// Everything that would break if the element went away.
    pub fn users(&self, k: Kind, id: Id) -> Vec<String> {
        match k {
            Kind::Pattern => self.chains.items.iter().filter(|c| c.blocks.iter().any(|b| b.pattern == id)).map(|c| format!("chain {}", c.name)).collect(),
            Kind::Chain => self.songs.items.iter().filter(|s| s.chains.contains(&id)).map(|s| format!("song {}", s.name)).collect(),
            Kind::Song => {
                if self.sequence.contains(&id) { vec!["the song sequence".into()] } else { Vec::new() }
            }
        }
    }

    /// Deletes an element that nothing uses; returns the users otherwise.
    pub fn delete(&mut self, k: Kind, id: Id) -> Result<(), Vec<String>> {
        let users = self.users(k, id);
        if !users.is_empty() {
            return Err(users);
        }
        match k {
            Kind::Song => drop(self.songs.remove(id)),
            Kind::Chain => drop(self.chains.remove(id)),
            Kind::Pattern => drop(self.patterns.remove(id)),
        }
        self.book_mut(k).forget(id);
        Ok(())
    }

    /// A copy of an element under a new ID and a counted-up name, on the original's page.
    pub fn copy(&mut self, k: Kind, id: Id) -> Option<Id> {
        let page = self.book(k).page_of(id).unwrap_or(0);
        let new = match k {
            Kind::Song => {
                let mut v = self.songs.get(id)?.clone();
                v.name = self.songs.free_name(&next_name(&v.name));
                self.songs.add(v)
            }
            Kind::Chain => {
                let mut v = self.chains.get(id)?.clone();
                v.name = self.chains.free_name(&next_name(&v.name));
                self.chains.add(v)
            }
            Kind::Pattern => {
                let mut v = self.patterns.get(id)?.clone();
                v.name = self.patterns.free_name(&next_name(&v.name));
                self.patterns.add(v)
            }
        };
        self.book_mut(k).put(page, new);
        Some(new)
    }

    pub fn instrument_index(&self, name: &str) -> Option<usize> {
        self.rig.iter().position(|i| i.name == name)
    }

    pub fn instrument(&self, name: &str) -> Option<&Instrument> {
        self.rig.iter().find(|i| i.name == name)
    }

    /// Points every loop that sends to `old` at `new`.
    pub fn rename_instrument(&mut self, old: &str, new: &str) {
        for p in &mut self.patterns.items {
            for it in &mut p.items {
                let loops: Vec<&mut super::Loop> = match it {
                    super::Item::Loop(l) => vec![l],
                    super::Item::Group(g) => g.voices.iter_mut().collect(),
                };
                for l in loops.into_iter().filter(|l| l.instrument == old) {
                    l.instrument = new.into();
                }
            }
        }
    }

    pub fn pattern_len(&self, id: Id) -> u64 {
        self.patterns.get(id).map_or(0, |p| p.length as u64)
    }

    /// Where the chain ends: its last block's end, or a loop out after it.
    pub fn chain_len(&self, c: &Chain) -> u64 {
        let blocks = c.blocks.iter().map(|b| b.start as u64 + self.pattern_len(b.pattern)).max().unwrap_or(0);
        let outs = c.marks.list.iter().filter(|m| m.kind == Marker::LoopOut).map(|m| m.at as u64).max().unwrap_or(0);
        blocks.max(outs)
    }

    /// Places a pattern on a chain; a block already starting there on that track is replaced.
    pub fn place(&mut self, chain: Id, pattern: Id, start: u32, track: u8) {
        let Some(c) = self.chains.get_mut(chain) else { return };
        let track = track.min(MAX_TRACKS as u8 - 1);
        c.blocks.retain(|b| !(b.start == start && b.track == track));
        c.blocks.push(Block { pattern, start, track });
        c.blocks.sort_by_key(|b| (b.start, b.track));
        if c.tracks <= track {
            c.tracks = track + 1;
        }
    }

    pub fn song_grid(&self, song: Option<Id>) -> u8 {
        song.and_then(|s| self.songs.get(s)).map_or(DEFAULT_GRID, |s| s.grid)
    }
}
