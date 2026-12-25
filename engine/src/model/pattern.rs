//! Patterns hold loops and groups of loops in order. A loop holds its lanes, drivers,
//! generators and note effects; a group holds voices (ordinary loops) and a driver list they
//! follow by default.

use super::{
    Driver, DriverKind, Effect, Generator, Id, Instrument, Lane, LaneKind, Matrix, Part, Scale, Val, MAX_LANES, MAX_LOOPS,
    PATTERN_BUSES,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Loop {
    pub name: String,
    /// The rig instrument it sends to, by name.
    pub instrument: String,
    pub length: u8,
    /// Overrides the pattern's swing; None follows the pattern.
    pub swing: Option<u8>,
    /// Voices of one group with the same number cut each other off.
    pub choke: Option<u8>,
    pub lanes: Vec<Lane>,
    /// None follows the group's list (voices only).
    pub drivers: Option<Vec<Driver>>,
    pub generators: Vec<Generator>,
    pub effects: Vec<Effect>,
    /// Live mixing state, like a desk's buttons: not saved.
    #[serde(skip)]
    pub mute: bool,
    #[serde(skip)]
    pub solo: bool,
}

impl Loop {
    /// A note, a velocity and a length lane, driven by one step driver.
    pub fn new(name: &str, instrument: &str, length: u8) -> Self {
        Loop {
            name: name.into(),
            instrument: instrument.into(),
            length: length.clamp(1, super::STEPS as u8),
            swing: None,
            choke: None,
            lanes: vec![Lane::new(1, LaneKind::Note), Lane::new(2, LaneKind::Velocity), Lane::new(3, LaneKind::Length)],
            drivers: Some(vec![Part::new(DriverKind::Step)]),
            generators: Vec::new(),
            effects: Vec::new(),
            mute: false,
            solo: false,
        }
    }

    /// Sends the loop to `inst`. On a drum instrument a note default that plays no sound of
    /// the map moves to its first sound, so a gate alone never sends a stray note.
    pub fn send_to(&mut self, inst: &Instrument) {
        self.instrument = inst.name.clone();
        let Some(first) = inst.drums.first() else { return };
        for lane in self.lanes.iter_mut().filter(|x| x.kind == LaneKind::Note) {
            if !inst.drums.iter().any(|d| d.note as i16 == lane.default.a) {
                lane.default = Val::of(first.note as i16);
            }
        }
    }

    pub fn lane_by_uid(&self, uid: u8) -> Option<usize> {
        self.lanes.iter().position(|l| l.uid == uid)
    }

    /// Inserts a lane at `at`; None when the loop is full.
    pub fn add_lane(&mut self, at: usize, kind: LaneKind) -> Option<usize> {
        if self.lanes.len() >= MAX_LANES {
            return None;
        }
        let uid = (1..=u8::MAX).find(|u| self.lanes.iter().all(|l| l.uid != *u))?;
        let at = at.min(self.lanes.len());
        self.lanes.insert(at, Lane::new(uid, kind));
        Some(at)
    }

    /// Removes a lane and the generators that moved it.
    pub fn remove_lane(&mut self, i: usize) {
        if i < self.lanes.len() {
            let uid = self.lanes.remove(i).uid;
            self.generators.retain(|g| g.lane != uid);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    pub drivers: Vec<Driver>,
    pub voices: Vec<Loop>,
    #[serde(skip)]
    pub mute: bool,
    #[serde(skip)]
    pub solo: bool,
}

impl Group {
    pub fn new(name: &str) -> Self {
        Group { name: name.into(), drivers: vec![Part::new(DriverKind::Step)], voices: Vec::new(), mute: false, solo: false }
    }

    /// A new voice: an ordinary loop that follows the group's drivers.
    pub fn voice(name: &str, instrument: &str, length: u8) -> Loop {
        Loop { drivers: None, ..Loop::new(name, instrument, length) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Item {
    Loop(Loop),
    Group(Group),
}

impl Item {
    pub fn name(&self) -> &str {
        match self {
            Item::Loop(l) => &l.name,
            Item::Group(g) => &g.name,
        }
    }
}

/// Walks a pattern's loops in playing order without allocating (used on the timing path).
pub struct Voices<'a> {
    items: &'a [Item],
    item: usize,
    voice: usize,
    count: usize,
}

impl<'a> Iterator for Voices<'a> {
    type Item = (LoopRef, &'a Loop, Option<&'a Group>);

    fn next(&mut self) -> Option<Self::Item> {
        // Each pass either returns or moves to the next item, so at most items.len() passes.
        while self.count < MAX_LOOPS {
            let it = self.items.get(self.item)?;
            match it {
                Item::Loop(l) => {
                    let r = LoopRef { item: self.item, voice: None };
                    self.item += 1;
                    self.count += 1;
                    return Some((r, l, None));
                }
                Item::Group(g) => {
                    if let Some(l) = g.voices.get(self.voice) {
                        let r = LoopRef { item: self.item, voice: Some(self.voice) };
                        self.voice += 1;
                        self.count += 1;
                        return Some((r, l, Some(g)));
                    }
                    self.item += 1;
                    self.voice = 0;
                }
            }
        }
        None
    }
}

/// A loop inside a pattern: an item, and the voice when the item is a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopRef {
    pub item: usize,
    pub voice: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pattern {
    pub id: Id,
    pub name: String,
    pub length: u8,
    /// None follows the chain's swing.
    pub swing: Option<u8>,
    /// The scale it was programmed in; degrees snap from it to the playing scale.
    pub home: Scale,
    pub items: Vec<Item>,
    pub matrix: Matrix,
}

impl Pattern {
    pub fn new(name: &str, home: Scale, length: u8) -> Self {
        Pattern {
            id: Id::NONE,
            name: name.into(),
            length: length.clamp(1, super::STEPS as u8),
            swing: None,
            home,
            items: Vec::new(),
            matrix: Matrix::new(PATTERN_BUSES),
        }
    }

    /// Every loop in playing order (groups' voices in place), with its group. At most
    /// MAX_LOOPS: the voice index is the position in this order.
    pub fn voices(&self) -> Voices<'_> {
        Voices { items: &self.items, item: 0, voice: 0, count: 0 }
    }

    pub fn voice_count(&self) -> usize {
        self.items.iter().map(|it| if let Item::Group(g) = it { g.voices.len() } else { 1 }).sum::<usize>().min(MAX_LOOPS)
    }

    pub fn get(&self, r: LoopRef) -> Option<&Loop> {
        match (self.items.get(r.item)?, r.voice) {
            (Item::Loop(l), None) => Some(l),
            (Item::Group(g), Some(v)) => g.voices.get(v),
            _ => None,
        }
    }

    pub fn get_mut(&mut self, r: LoopRef) -> Option<&mut Loop> {
        match (self.items.get_mut(r.item)?, r.voice) {
            (Item::Loop(l), None) => Some(l),
            (Item::Group(g), Some(v)) => g.voices.get_mut(v),
            _ => None,
        }
    }

    pub fn group(&self, item: usize) -> Option<&Group> {
        match self.items.get(item)? {
            Item::Group(g) => Some(g),
            Item::Loop(_) => None,
        }
    }

    pub fn group_mut(&mut self, item: usize) -> Option<&mut Group> {
        match self.items.get_mut(item)? {
            Item::Group(g) => Some(g),
            Item::Loop(_) => None,
        }
    }

    pub fn any_solo(&self) -> bool {
        self.items.iter().any(|it| match it {
            Item::Loop(l) => l.solo,
            Item::Group(g) => g.solo || g.voices.iter().any(|v| v.solo),
        })
    }

    /// Solos add up and beat mutes; a group's buttons cover its voices.
    pub fn audible(&self, r: LoopRef, any_solo: bool) -> bool {
        let Some(l) = self.get(r) else { return false };
        let g = r.voice.and_then(|_| self.group(r.item));
        let muted = l.mute || g.is_some_and(|g| g.mute);
        let soloed = l.solo || g.is_some_and(|g| g.solo);
        if any_solo { soloed } else { !muted }
    }

    /// The driver list a loop follows: its own, else its group's.
    pub fn loop_drivers<'a>(&'a self, r: LoopRef, l: &'a Loop) -> &'a [Driver] {
        match &l.drivers {
            Some(d) => d,
            None => self.group(r.item).map_or(&[], |g| &g.drivers),
        }
    }
}
