//! Patterns hold loops and groups of loops in order. A loop holds its lanes, drivers,
//! generators and note effects; a group holds voices (ordinary loops) and a driver list they
//! follow by default.

use super::{
    Driver, DriverKind, Effect, Form, Generator, Id, Instrument, Lane, LaneKind, Matrix, Part, Scale, ScRef, Val, MAX_LANES,
    MAX_LOOPS, PATTERN_BUSES,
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

    /// Whether a system lane of this loop may set crossing `i` to `o` of the pattern matrix
    /// (`song` false) or the song matrix away from zero: an absolute or difference value
    /// other than 0, or a generator or take moving the lane. A multiplier keeps zero at zero.
    pub fn opens(&self, song: bool, i: usize, o: usize) -> bool {
        let want = if song { ScRef::SongCross(i as u8, o as u8) } else { ScRef::PatternCross(i as u8, o as u8) };
        self.lanes.iter().filter(|x| x.kind == LaneKind::Sc(want)).any(|x| {
            let moves = |v: &Val| v.form != Form::Mult && v.a != 0;
            moves(&x.default) || x.cells.iter().flatten().any(moves) || !x.takes.is_empty() || self.generators.iter().any(|g| g.lane == x.uid)
        })
    }

    /// Sends the loop to `inst`; `was_drums` tells whether it sent to a drum instrument before.
    /// A note default that does not fit the new instrument moves to its default (the map's
    /// first sound, or degree 1), so a gate alone never sends a stray note: on a drum
    /// instrument a note outside the map, on a melodic one a note that was a drum note.
    pub fn send_to(&mut self, inst: &Instrument, was_drums: bool) {
        self.instrument = inst.name.clone();
        let start = inst.drums.first().map_or(Val::of(1), |d| Val::of(d.note as i16));
        for lane in self.lanes.iter_mut().filter(|x| x.kind == LaneKind::Note) {
            let fits = if inst.drums.is_empty() { !was_drums } else { inst.drums.iter().any(|d| d.note as i16 == lane.default.a) };
            if !fits {
                lane.default = start;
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

    /// Moves loop `r` into the group at item `to` (its last voice), or out of its group
    /// (`to` None: the item after that group). Choke numbers belong to a group, so a move
    /// clears it; a loop leaving a group gets a step driver of its own if it had none.
    /// Returns where the loop is now.
    pub fn move_to_group(&mut self, r: LoopRef, to: Option<usize>) -> Option<LoopRef> {
        if let Some(gi) = to
            && self.group(gi).is_none()
        {
            return None;
        }
        let stays = match to {
            Some(gi) => r.voice.is_some() && gi == r.item,
            None => r.voice.is_none(),
        };
        if stays {
            return Some(r);
        }
        let mut l = match r.voice {
            Some(v) => {
                let g = self.group_mut(r.item)?;
                (v < g.voices.len()).then(|| g.voices.remove(v))?
            }
            None => match self.items.remove(r.item) {
                Item::Loop(l) => l,
                other => {
                    self.items.insert(r.item, other);
                    return None;
                }
            },
        };
        l.choke = None;
        match to {
            Some(gi) => {
                let gi = if r.voice.is_none() && r.item < gi { gi - 1 } else { gi };
                let g = self.group_mut(gi)?;
                g.voices.push(l);
                Some(LoopRef { item: gi, voice: Some(g.voices.len() - 1) })
            }
            None => {
                l.drivers.get_or_insert_with(|| vec![Part::new(DriverKind::Step)]);
                self.items.insert(r.item + 1, Item::Loop(l));
                Some(LoopRef { item: r.item + 1, voice: None })
            }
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
