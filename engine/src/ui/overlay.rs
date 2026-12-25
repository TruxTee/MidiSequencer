//! Overlays: sub-screens (properties, books, library, rig, parts, matrices, song drivers,
//! matrix links) all one size, each covering the one beneath; small choice and entry boxes
//! keep their own size. What a choice or entry does with its answer is a `Then`.

use super::draw::*;
use super::editor::{parse_cell, LANE_TYPES};
use super::fields::{Edit, Form};
use super::screens::{shift_in, PRow};
use super::{App, Cur, Key, View};
use crate::library::{import, Shelf, Template};
use crate::model::*;
use crate::screen::*;
use crate::sequencer::Event;

/// Where a book or library pick goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Into the project's song sequence at this index.
    Sequence(usize),
    SongChain(Id, usize),
    Block { chain: Id, step: u32, track: u8 },
    /// A loop or group template after a pattern row.
    Item(Id, PRow),
    Rig,
    Presets,
}

/// A list of parts the parts overlay edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartList {
    LoopDrivers(Id, LoopRef),
    GroupDrivers(Id, usize),
    LaneDrivers(Id, LoopRef, usize),
    Gens(Id, LoopRef),
    Effects(Id, LoopRef),
}

/// What goes into the library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stored {
    Song(Id),
    Chain(Id),
    Pattern(Id),
    Loop(Id, LoopRef),
    Group(Id, usize),
    Rig,
    Presets,
}

/// What a choice or entry does with its answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    NewProject,
    DeleteProject(String),
    PatternAdd(Id, PRow),
    LaneType(Id, LoopRef, usize),
    CcLane(Id, LoopRef, usize),
    ScLane(Id, LoopRef, usize, Vec<LaneKind>),
    Cell(Id, LoopRef, usize, usize),
    PresetAdd(Func),
    PresetEdit(Func),
    PageAdd(Kind),
    PageRename(Kind, usize),
    Field(Form, usize),
    Store(Stored),
    PartAdd(PartList, usize),
    SongDriverKind(Id, usize),
    MatrixCell(bool, Id, usize, usize),
    ActorAdd(Id, LoopRef),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Pick(usize),
    Text(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Overlay {
    Props { form: Form, row: usize },
    /// Row 0 is the page line, 1 "new", 2 "library", then the page's elements.
    Book { kind: Kind, page: usize, row: usize, place: Place },
    Library { shelves: Vec<Shelf>, row: usize, place: Place },
    Choice { title: String, items: Vec<String>, row: usize, then: Then },
    Entry { prompt: String, text: String, then: Then },
    Rig { row: usize },
    Parts { list: PartList, row: usize },
    Matrix { song: bool, id: Id, row: usize, col: usize },
    SongDrivers { song: Id, row: usize },
    Links { pattern: Id, at: LoopRef, row: usize },
    Message { lines: Vec<String> },
}

/// Longest typed text.
const ENTRY_MAX: usize = 24;
const BOOK_HEAD: usize = 3;
const DRIVER_KINDS: [&str; 4] = ["step", "euclid", "divider", "remix"];

impl Overlay {
    pub fn entry(prompt: &str, text: &str, then: Then) -> Overlay {
        Overlay::Entry { prompt: prompt.into(), text: text.into(), then }
    }

    pub fn choice(title: &str, items: &[&str], then: Then) -> Overlay {
        Overlay::Choice { title: title.into(), items: items.iter().map(|s| s.to_string()).collect(), row: 0, then }
    }

    pub fn book(kind: Kind, place: Place) -> Overlay {
        Overlay::Book { kind, page: 0, row: BOOK_HEAD, place }
    }

    pub fn library(shelves: &[Shelf], place: Place) -> Overlay {
        Overlay::Library { shelves: shelves.to_vec(), row: 0, place }
    }

    pub fn parts(list: PartList) -> Overlay {
        Overlay::Parts { list, row: 1 }
    }

    pub fn matrix(song: bool, id: Id) -> Overlay {
        Overlay::Matrix { song, id, row: 0, col: 0 }
    }
}

fn step(row: &mut usize, key: Key, n: usize) {
    match key {
        Key::Up => *row = row.saturating_sub(1),
        Key::Down => *row = (*row + 1).min(n.saturating_sub(1)),
        _ => {}
    }
}

impl App {
    fn top(&mut self) -> Option<&mut Overlay> {
        self.overlays.last_mut()
    }

    pub(super) fn overlay_key(&mut self, key: Key, now: u64, out: &mut impl FnMut(u64, Event)) {
        let Some(o) = self.overlays.last().cloned() else { return };
        if key == Key::F(12) && self.overlays.iter().any(|o| matches!(o, Overlay::Props { .. })) {
            self.overlays.clear();
            return;
        }
        if key == Key::Esc {
            self.overlays.pop();
            return;
        }
        match o {
            Overlay::Props { form, row } => {
                let n = self.fields(form).len();
                let learn = self.fields(form).get(row).is_some_and(|f| f.label == super::fields::SEND_FOR_LEARN);
                match (key, form) {
                    (Key::Enter, Form::Lane(p, r, li)) if learn => self.send_for_learn(p, r, li, now, out),
                    (Key::Enter, _) => self.field_enter(form, row),
                    _ => {
                        if let Some(Overlay::Props { row, .. }) = self.top() {
                            step(row, key, n);
                        }
                    }
                }
            }
            Overlay::Book { kind, page, row, place } => self.book_key(kind, page, row, place, key),
            Overlay::Library { shelves, row, place } => self.library_key(&shelves, row, place, key),
            Overlay::Choice { items, row, then, .. } => match key {
                Key::Enter => {
                    self.overlays.pop();
                    self.resolve(then, Input::Pick(row), now, out);
                }
                _ => {
                    if let Some(Overlay::Choice { row, .. }) = self.top() {
                        step(row, key, items.len());
                    }
                }
            },
            Overlay::Entry { text, then, .. } => match key {
                Key::Enter => {
                    self.overlays.pop();
                    self.resolve(then, Input::Text(text), now, out);
                }
                Key::Back => {
                    if let Some(Overlay::Entry { text, .. }) = self.top() {
                        text.pop();
                    }
                }
                Key::Char(c) => {
                    if let Some(Overlay::Entry { text, .. }) = self.top()
                        && text.chars().count() < ENTRY_MAX
                    {
                        text.push(c);
                    }
                }
                _ => {}
            },
            Overlay::Rig { row } => self.rig_key(row, key),
            Overlay::Parts { list, row } => self.parts_key(list, row, key),
            Overlay::Matrix { song, id, row, col } => self.matrix_key(song, id, row, col, key),
            Overlay::SongDrivers { song, row } => self.song_drivers_key(song, row, key),
            Overlay::Links { pattern, at, row } => {
                let n = self.project.patterns.get(pattern).and_then(|p| p.get(at)).map_or(0, |l| l.lanes.len());
                match key {
                    Key::Enter if row < n => self.overlays.push(Overlay::Props { form: Form::Link(pattern, at, row), row: 0 }),
                    _ => {
                        if let Some(Overlay::Links { row, .. }) = self.top() {
                            step(row, key, n);
                        }
                    }
                }
            }
            Overlay::Message { .. } => {
                self.overlays.pop();
            }
        }
    }

    // ------------------------------------------------------------------ answers

    fn resolve(&mut self, then: Then, input: Input, now: u64, out: &mut impl FnMut(u64, Event)) {
        let text = match &input {
            Input::Text(t) => t.trim().to_string(),
            Input::Pick(_) => String::new(),
        };
        let pick = match input {
            Input::Pick(k) => k,
            Input::Text(_) => 0,
        };
        match then {
            Then::NewProject => self.new_project(&text, now, out),
            Then::DeleteProject(name) if pick == 1 => {
                match self.store.delete(&name) {
                    Ok(()) => self.say(format!("deleted {name}")),
                    Err(e) => self.say(format!("cannot delete {name}: {e}")),
                }
                self.projects = self.store.projects();
                let c = self.cur();
                self.set_cur(Cur { row: c.row.min(self.projects.len().saturating_sub(1)), ..c });
            }
            Then::DeleteProject(_) => {}
            Then::PatternAdd(id, row) => self.pattern_add(id, row, pick),
            Then::LaneType(p, r, at) => self.lane_type(p, r, at, pick),
            Then::CcLane(p, r, at) => match text.parse::<u8>() {
                Ok(n) if n < 128 => self.add_lane(p, r, at, LaneKind::Cc(n)),
                _ => self.say("cc: a number 0..127"),
            },
            Then::ScLane(p, r, at, kinds) => {
                if let Some(k) = kinds.get(pick) {
                    self.add_lane(p, r, at, *k);
                }
            }
            Then::Cell(p, r, li, s) => self.set_cell(p, r, li, s, &text),
            Then::PresetAdd(f) | Then::PresetEdit(f) => self.set_preset(f, &text, matches!(then, Then::PresetAdd(_))),
            Then::PageAdd(kind) => {
                let name = clip_name(&text);
                if !name.is_empty() {
                    self.project.book_mut(kind).pages.push(Page::new(&name));
                    let n = self.project.book(kind).pages.len() - 1;
                    if let Some(Overlay::Book { page, .. }) = self.top() {
                        *page = n;
                    }
                    self.dirty = true;
                }
            }
            Then::PageRename(kind, i) => {
                let name = clip_name(&text);
                if let Some(pg) = self.project.book_mut(kind).pages.get_mut(i).filter(|_| !name.is_empty()) {
                    pg.name = name;
                    self.dirty = true;
                }
            }
            Then::Field(form, i) => self.field_set(form, i, input),
            Then::Store(what) => self.store(what, &text),
            Then::PartAdd(list, at) => self.part_insert(list, at, pick),
            Then::ActorAdd(p, r) => self.actor_kind(p, r, pick),
            Then::SongDriverKind(s, k) => {
                let kind = [DriverKind::Step, DriverKind::Euclid, DriverKind::Divider, DriverKind::Remix][pick.min(3)];
                if let Some(d) = self.project.songs.get_mut(s).and_then(|s| s.drivers.get_mut(k)) {
                    *d = Some(Part::new(kind));
                    self.edited();
                }
            }
            Then::MatrixCell(song, id, i, o) => match text.parse::<i16>() {
                Ok(v) if (-100..=100).contains(&v) => self.set_cross(song, id, i, o, v),
                _ => self.say("crossing: -100..100"),
            },
        }
    }

    fn lane_type(&mut self, p: Id, r: LoopRef, at: usize, pick: usize) {
        let kind = match LANE_TYPES.get(pick).copied() {
            Some("note") => LaneKind::Note,
            Some("velocity") => LaneKind::Velocity,
            Some("length") => LaneKind::Length,
            Some("ratchet") => LaneKind::Ratchet,
            Some("cc") => {
                self.overlays.push(Overlay::entry("cc number", "", Then::CcLane(p, r, at)));
                return;
            }
            Some("system") => {
                let vi = r.voice.filter(|_| matches!(self.view(), View::Group(..))).unwrap_or(0);
                let choices = self.sc_choices(vi);
                let labels: Vec<&str> = choices.iter().map(|(s, _)| s.as_str()).collect();
                let kinds = choices.iter().map(|(_, k)| *k).collect();
                self.overlays.push(Overlay::choice("system controller", &labels, Then::ScLane(p, r, at, kinds)));
                return;
            }
            _ => return,
        };
        self.add_lane(p, r, at, kind);
    }

    fn add_lane(&mut self, p: Id, r: LoopRef, at: usize, kind: LaneKind) {
        let Some(l) = self.project.patterns.get_mut(p).and_then(|x| x.get_mut(r)) else { return };
        match l.add_lane(at, kind) {
            Some(li) => {
                self.edited();
                let vi = r.voice.unwrap_or(0);
                let rows = self.editor_rows();
                if let Some(row) = rows.iter().position(|x| *x == super::editor::ERow::Lane(vi, li)) {
                    let c = self.cur();
                    self.set_cur(Cur { row, col: c.col.max(1), pane: 0, ..c });
                }
            }
            None => self.say(format!("a loop holds at most {MAX_LANES} lanes")),
        }
    }

    fn set_cell(&mut self, p: Id, r: LoopRef, li: usize, s: usize, text: &str) {
        let Some(kind) = self.project.patterns.get(p).and_then(|x| x.get(r)).and_then(|l| l.lanes.get(li)).map(|x| x.kind) else { return };
        let def = match kind {
            LaneKind::Sc(sc) => self.sc_def_at(p, r, sc),
            _ => None,
        };
        let v = if text.is_empty() { None } else { parse_cell(kind, text, def, &self.voice_drums(p, r)) };
        if v.is_none() && !text.is_empty() {
            self.say("value not readable or out of range");
            return;
        }
        let Some(l) = self.project.patterns.get_mut(p).and_then(|x| x.get_mut(r)) else { return };
        let before = l.clone();
        let Some(lane) = l.lanes.get_mut(li) else { return };
        lane.set(s, v);
        if kind == LaneKind::Note {
            lane.set_gate(s, v.is_some());
        }
        if !self.refuse_feedback(p, r, before) {
            self.edited();
        }
    }

    fn set_preset(&mut self, f: Func, text: &str, add: bool) {
        let (lo, hi) = match f {
            Func::Note => (1, 127),
            Func::Vel => (1, 127),
            Func::Len => (1, MAX_GATE_TICKS),
            Func::Cc => (0, 127),
            Func::Rtch => (1, MAX_HITS),
            Func::Sys => (0, 100),
            Func::On => return,
        };
        let Some(v) = Val::parse(text, lo, hi) else {
            self.say(format!("preset: {lo}..{hi}, +n, -n or *x"));
            return;
        };
        if add {
            self.project.presets.add(f, v);
        } else {
            self.project.presets.replace_selected(f, v);
        }
        self.dirty = true;
    }

    fn store(&mut self, what: Stored, name: &str) {
        let pr = &self.project;
        let t = match what {
            Stored::Song(id) => Template::song(pr, id),
            Stored::Chain(id) => Template::chain(pr, id),
            Stored::Pattern(id) => Template::pattern(pr, id),
            Stored::Loop(p, r) => pr.patterns.get(p).and_then(|x| x.get(r)).cloned().map(Template::Loop),
            Stored::Group(p, i) => pr.patterns.get(p).and_then(|x| x.group(i)).cloned().map(Template::Group),
            Stored::Rig => Some(Template::Rig(pr.rig.clone())),
            Stored::Presets => Some(Template::Presets(pr.presets.clone())),
        };
        let name = crate::store::clean_name(name);
        let (Some(t), false) = (t, name.is_empty()) else { return };
        match self.library.store(&name, t) {
            Ok(()) => self.say(format!("stored {name} in the library")),
            Err(e) => self.say(format!("library: {e}")),
        }
    }

    // ------------------------------------------------------------------ placing

    /// Puts an element picked from a book or library where the overlay was opened from.
    fn place(&mut self, place: Place, id: Id) {
        let at = match place {
            Place::Sequence(at) => {
                let at = at.min(self.project.sequence.len());
                self.project.sequence.insert(at, id);
                at + 1
            }
            Place::SongChain(s, at) => {
                let Some(song) = self.project.songs.get_mut(s) else { return };
                let at = at.min(song.chains.len());
                song.chains.insert(at, id);
                at + 1
            }
            Place::Block { chain, step, track } => {
                self.project.place(chain, id, step, track);
                self.cur().row
            }
            _ => return,
        };
        let c = self.cur();
        self.set_cur(Cur { row: at, ..c });
        self.edited();
    }

    fn place_kind(place: Place) -> Option<Kind> {
        match place {
            Place::Sequence(_) => Some(Kind::Song),
            Place::SongChain(..) => Some(Kind::Chain),
            Place::Block { .. } => Some(Kind::Pattern),
            _ => None,
        }
    }

    /// "new" in a book: a fresh child on the book's page, placed, and its screen opened.
    fn book_new(&mut self, kind: Kind, page: usize, place: Place) {
        let (song, _) = self.context();
        let grid = self.project.song_grid(song);
        let pr = &mut self.project;
        let id = match kind {
            Kind::Song => pr.songs.add(Song::new(&pr.songs.free_name("song1"))),
            Kind::Chain => pr.chains.add(Chain::new(&pr.chains.free_name("chain1"))),
            Kind::Pattern => pr.patterns.add(Pattern::new(&pr.patterns.free_name("pat1"), Scale::C_MAJOR, grid)),
        };
        pr.book_mut(kind).put(page, id);
        self.overlays.clear();
        self.place(place, id);
        self.push(match kind {
            Kind::Song => View::Song(id),
            Kind::Chain => View::Chain(id),
            Kind::Pattern => View::Pattern(id),
        });
    }

    fn book_key(&mut self, kind: Kind, page: usize, row: usize, place: Place, key: Key) {
        let pages = self.project.book(kind).pages.len();
        let items: Vec<Id> = self.project.book(kind).pages.get(page).map_or(Vec::new(), |p| p.items.clone());
        let item = row.checked_sub(BOOK_HEAD).and_then(|i| items.get(i)).copied();
        match key {
            Key::Left | Key::Right if row == 0 => {
                let p = if key == Key::Left { page.saturating_sub(1) } else { (page + 1).min(pages - 1) };
                if let Some(Overlay::Book { page, .. }) = self.top() {
                    *page = p;
                }
            }
            Key::Up | Key::Down => {
                if let Some(Overlay::Book { row, .. }) = self.top() {
                    step(row, key, items.len() + BOOK_HEAD);
                }
            }
            Key::Enter => match row {
                0 => {
                    let name = self.project.book(kind).pages[page].name.clone();
                    self.overlays.push(Overlay::entry("page name", &name, Then::PageRename(kind, page)));
                }
                1 => self.book_new(kind, page, place),
                2 => {
                    let shelf = match kind {
                        Kind::Song => Shelf::Song,
                        Kind::Chain => Shelf::Chain,
                        Kind::Pattern => Shelf::Pattern,
                    };
                    self.overlays.push(Overlay::library(&[shelf], place));
                }
                _ => {
                    if let Some(id) = item {
                        self.overlays.clear();
                        self.place(place, id);
                    }
                }
            },
            Key::Add if row == 0 => self.overlays.push(Overlay::entry("new page", "", Then::PageAdd(kind))),
            Key::Add => {
                if let Some(id) = item {
                    self.project.copy(kind, id);
                    self.edited();
                }
            }
            Key::Back if row == 0 => {
                if !items.is_empty() || pages == 1 {
                    self.say("only an empty page can go, and the last page stays");
                } else {
                    self.project.book_mut(kind).pages.remove(page);
                    if let Some(Overlay::Book { page, .. }) = self.top() {
                        *page = page.saturating_sub(1);
                    }
                    self.dirty = true;
                }
            }
            Key::Back => {
                if let Some(id) = item {
                    match self.project.delete(kind, id) {
                        Ok(()) => self.edited(),
                        Err(users) => self.blocked(users),
                    }
                }
            }
            _ => {}
        }
    }

    fn blocked(&mut self, users: Vec<String>) {
        let mut lines = vec!["in use by (remove these first):".to_string()];
        lines.extend(users);
        self.overlays.push(Overlay::Message { lines });
    }

    fn library_rows(&self, shelves: &[Shelf]) -> Vec<usize> {
        shelves.iter().flat_map(|s| self.library.shelf(*s).map(|(i, _)| i)).collect()
    }

    fn library_key(&mut self, shelves: &[Shelf], row: usize, place: Place, key: Key) {
        let rows = self.library_rows(shelves);
        let Some(&i) = rows.get(row) else {
            if matches!(key, Key::Up | Key::Down) {
                return;
            }
            return;
        };
        match key {
            Key::Up | Key::Down => {
                if let Some(Overlay::Library { row, .. }) = self.top() {
                    step(row, key, rows.len());
                }
            }
            Key::Back => {
                if let Err(e) = self.library.remove(i) {
                    self.say(format!("library: {e}"));
                }
            }
            Key::Enter => {
                let e = self.library.entries[i].clone();
                self.overlays.clear();
                self.use_template(e.template, &e.name, place);
            }
            _ => {}
        }
    }

    /// A library pick: copied into the project and placed like a book pick.
    fn use_template(&mut self, t: Template, name: &str, place: Place) {
        match (t, place) {
            (Template::Rig(rig), Place::Rig) => {
                self.project.rig = rig;
                self.say("rig replaced: loops find their instruments by name");
                self.edited();
            }
            (Template::Presets(p), Place::Presets) => {
                self.project.presets = p;
                self.dirty = true;
            }
            (Template::Loop(l), Place::Item(id, row)) => self.insert_item(id, row, Item::Loop(l)),
            (Template::Group(g), Place::Item(id, row)) => self.insert_item(id, row, Item::Group(g)),
            (t, place) => {
                let want = Self::place_kind(place);
                if let Some((kind, id)) = import(&mut self.project, t, name)
                    && Some(kind) == want
                {
                    self.place(place, id);
                } else {
                    self.say("that template does not fit here");
                }
            }
        }
    }

    fn insert_item(&mut self, id: Id, row: PRow, item: Item) {
        let Some(p) = self.project.patterns.get_mut(id) else { return };
        let adds = match &item {
            Item::Loop(_) => 1,
            Item::Group(g) => g.voices.len(),
        };
        if p.voice_count() + adds > MAX_LOOPS {
            self.say(format!("a pattern holds at most {MAX_LOOPS} loops"));
            return;
        }
        let at = match row {
            PRow::Origin => 0,
            PRow::Item(i) | PRow::Voice(i, _) => i + 1,
        };
        p.items.insert(at.min(p.items.len()), item);
        self.edited();
    }

    // ------------------------------------------------------------------ rig

    fn rig_key(&mut self, row: usize, key: Key) {
        let n = self.project.rig.len();
        match key {
            Key::Up | Key::Down if self.shift && row >= 1 => {
                if let Some(j) = shift_in(&mut self.project.rig, row - 1, key == Key::Up) {
                    if let Some(Overlay::Rig { row }) = self.top() {
                        *row = j + 1;
                    }
                    self.edited();
                }
            }
            Key::Up | Key::Down => {
                if let Some(Overlay::Rig { row }) = self.top() {
                    step(row, key, n + 1);
                }
            }
            Key::Add => {
                let mut name = "inst1".to_string();
                for _ in 0..1000 {
                    if !self.project.rig.iter().any(|i| i.name == name) {
                        break;
                    }
                    name = next_name(&name);
                }
                let port = self.project.rig.first().map(|i| i.port.clone()).unwrap_or_default();
                let channel = (n as u8 + 1).min(16);
                self.project.rig.insert(row.min(n), Instrument::new(&name, &port, channel));
                if let Some(Overlay::Rig { row }) = self.top() {
                    *row += 1;
                }
                self.edited();
            }
            Key::Enter if row >= 1 => self.overlays.push(Overlay::Props { form: Form::Instrument(row - 1), row: 0 }),
            Key::Back if row >= 1 && row <= n => {
                let name = self.project.rig[row - 1].name.clone();
                let users: Vec<String> = self
                    .project
                    .patterns
                    .items
                    .iter()
                    .flat_map(|p| p.voices().filter(|(_, l, _)| l.instrument == name).map(move |(_, l, _)| format!("pattern {} loop {}", p.name, l.name)))
                    .collect();
                if !users.is_empty() {
                    self.blocked(users);
                    return;
                }
                self.project.rig.remove(row - 1);
                if let Some(Overlay::Rig { row }) = self.top() {
                    *row -= 1;
                }
                self.edited();
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ parts

    pub(super) fn loop_mut(&mut self, p: Id, r: LoopRef) -> Option<&mut Loop> {
        self.project.patterns.get_mut(p)?.get_mut(r)
    }

    pub(super) fn driver_list(&self, list: PartList) -> Option<&Vec<Driver>> {
        let pr = &self.project;
        match list {
            PartList::LoopDrivers(p, r) => pr.patterns.get(p)?.get(r)?.drivers.as_ref(),
            PartList::GroupDrivers(p, i) => Some(&pr.patterns.get(p)?.group(i)?.drivers),
            PartList::LaneDrivers(p, r, li) => pr.patterns.get(p)?.get(r)?.lanes.get(li)?.drivers.as_ref(),
            _ => None,
        }
    }

    pub(super) fn driver_list_mut(&mut self, list: PartList) -> Option<&mut Vec<Driver>> {
        let pr = &mut self.project;
        match list {
            PartList::LoopDrivers(p, r) => pr.patterns.get_mut(p)?.get_mut(r)?.drivers.as_mut(),
            PartList::GroupDrivers(p, i) => Some(&mut pr.patterns.get_mut(p)?.group_mut(i)?.drivers),
            PartList::LaneDrivers(p, r, li) => pr.patterns.get_mut(p)?.get_mut(r)?.lanes.get_mut(li)?.drivers.as_mut(),
            _ => None,
        }
    }

    /// The parts' labels; None for a voice that follows its group's drivers.
    fn part_labels(&self, list: PartList) -> Option<Vec<String>> {
        let lp = |p: Id, r: LoopRef| self.project.patterns.get(p).and_then(|x| x.get(r));
        match list {
            PartList::Gens(p, r) => lp(p, r).map(|l| {
                l.generators.iter().map(|g| format!("{} > {}", g.part.label(), l.lane_by_uid(g.lane).map_or("-".into(), |i| l.lanes[i].kind.label()))).collect()
            }),
            PartList::Effects(p, r) => lp(p, r).map(|l| l.effects.iter().map(|e| e.label()).collect()),
            _ => self.driver_list(list).map(|d| d.iter().map(|d| format!("{}{}", if d.on { "" } else { "(off) " }, d.label())).collect()),
        }
    }

    pub(super) fn part_kinds(list: PartList) -> Vec<&'static str> {
        match list {
            PartList::Gens(..) => GenKind::ALL.iter().map(|k| k.name()).collect(),
            PartList::Effects(..) => EffectKind::ALL.iter().map(|k| k.name()).collect(),
            _ => DriverKind::ALL.iter().map(|k| k.name()).collect(),
        }
    }

    fn part_insert(&mut self, list: PartList, at: usize, kind: usize) {
        let done = match list {
            PartList::Gens(p, r) => self.loop_mut(p, r).filter(|l| l.generators.len() < MAX_GENERATORS).map(|l| {
                let lane = l.lanes.iter().find(|x| x.kind != LaneKind::Note).or(l.lanes.first()).map_or(0, |x| x.uid);
                l.generators.insert(at.min(l.generators.len()), Generator { part: Part::new(GenKind::ALL[kind]), lane });
            }),
            PartList::Effects(p, r) => self.loop_mut(p, r).filter(|l| l.effects.len() < MAX_EFFECTS).map(|l| {
                l.effects.insert(at.min(l.effects.len()), Part::new(EffectKind::ALL[kind]));
            }),
            _ => {
                if let PartList::LoopDrivers(p, r) = list
                    && let Some(l) = self.loop_mut(p, r)
                {
                    l.drivers.get_or_insert_with(Vec::new);
                }
                self.driver_list_mut(list).filter(|d| d.len() < MAX_DRIVERS).map(|d| d.insert(at.min(d.len()), Part::new(DriverKind::ALL[kind])))
            }
        };
        if done.is_some() {
            if let Some(Overlay::Parts { row, .. }) = self.top() {
                *row = at + 1;
            }
            self.edited();
        } else {
            self.say("list full");
        }
    }

    fn parts_key(&mut self, list: PartList, row: usize, key: Key) {
        let labels = self.part_labels(list);
        let n = labels.as_ref().map_or(1, Vec::len);
        let k = row.checked_sub(1).filter(|k| *k < n && labels.is_some());
        match key {
            Key::Up | Key::Down if self.shift && k.is_some() => {
                let up = key == Key::Up;
                let i = k.unwrap_or(0);
                let moved = match list {
                    PartList::Gens(p, r) => self.loop_mut(p, r).and_then(|l| shift_in(&mut l.generators, i, up)),
                    PartList::Effects(p, r) => self.loop_mut(p, r).and_then(|l| shift_in(&mut l.effects, i, up)),
                    _ => self.driver_list_mut(list).and_then(|d| shift_in(d, i, up)),
                };
                if let Some(j) = moved {
                    if let Some(Overlay::Parts { row, .. }) = self.top() {
                        *row = j + 1;
                    }
                    self.edited();
                }
            }
            Key::Up | Key::Down => {
                if let Some(Overlay::Parts { row, .. }) = self.top() {
                    step(row, key, n + 1);
                }
            }
            Key::Add => {
                let kinds = Self::part_kinds(list);
                self.overlays.push(Overlay::choice("add", &kinds, Then::PartAdd(list, row)));
            }
            Key::Enter => {
                if let Some(k) = k {
                    self.overlays.push(Overlay::Props { form: Form::Part(list, k), row: 0 });
                }
            }
            Key::Back => {
                let Some(i) = k else { return };
                match list {
                    PartList::Gens(p, r) => drop(self.loop_mut(p, r).map(|l| l.generators.remove(i))),
                    PartList::Effects(p, r) => drop(self.loop_mut(p, r).map(|l| l.effects.remove(i))),
                    _ => drop(self.driver_list_mut(list).map(|d| d.remove(i))),
                }
                if let Some(Overlay::Parts { row, .. }) = self.top() {
                    *row = row.saturating_sub(1).max(1);
                }
                self.edited();
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ matrices

    fn matrix_of(&self, song: bool, id: Id) -> Option<&Matrix> {
        if song { self.project.songs.get(id).map(|s| &s.matrix) } else { self.project.patterns.get(id).map(|p| &p.matrix) }
    }

    fn matrix_key(&mut self, song: bool, id: Id, row: usize, col: usize, key: Key) {
        let n = self.matrix_of(song, id).map_or(0, |m| m.n);
        match key {
            Key::Enter => {
                let v = self.matrix_of(song, id).map_or(0, |m| m.get(row, col));
                let prompt = format!("in {} > out {}", row + 1, col + 1);
                self.overlays.push(Overlay::entry(&prompt, &v.to_string(), Then::MatrixCell(song, id, row, col)));
            }
            Key::Back => self.set_cross(song, id, row, col, 0),
            _ => {
                if let Some(Overlay::Matrix { row, col, .. }) = self.top() {
                    match key {
                        Key::Up => *row = row.saturating_sub(1),
                        Key::Down => *row = (*row + 1).min(n.saturating_sub(1)),
                        Key::Left => *col = col.saturating_sub(1),
                        Key::Right => *col = (*col + 1).min(n.saturating_sub(1)),
                        _ => {}
                    }
                }
            }
        }
    }

    fn set_cross(&mut self, song: bool, id: Id, i: usize, o: usize, v: i16) {
        let m = if song { self.project.songs.get_mut(id).map(|s| &mut s.matrix) } else { self.project.patterns.get_mut(id).map(|p| &mut p.matrix) };
        let Some(m) = m else { return };
        let old = m.get(i, o);
        m.set(i, o, v);
        let loops = if song { self.song_feedback(id) } else { self.matrix_feedback(id) };
        if loops {
            let m = if song { self.project.songs.get_mut(id).map(|s| &mut s.matrix) } else { self.project.patterns.get_mut(id).map(|p| &mut p.matrix) };
            if let Some(m) = m {
                m.set(i, o, old);
            }
            self.say("refused: that crossing feeds the matrix back into itself");
            return;
        }
        self.edited();
    }

    /// Puts loop `r` back to `before` when an edit of it made a matrix feed back into itself.
    pub(super) fn refuse_feedback(&mut self, p: Id, r: LoopRef, before: Loop) -> bool {
        if !self.matrix_feedback(p) {
            return false;
        }
        if let Some(l) = self.project.patterns.get_mut(p).and_then(|x| x.get_mut(r)) {
            *l = before;
        }
        self.say("refused: that feeds a matrix back into itself");
        true
    }

    /// Whether the pattern's matrix and its lanes' sends and takes form a loop.
    pub(super) fn matrix_feedback(&self, pattern: Id) -> bool {
        let Some(p) = self.project.patterns.get(pattern) else { return false };
        let loops: Vec<&Loop> = p.voices().map(|(_, l, _)| l).collect();
        if has_cycle(&p.matrix, &loops, false) {
            return true;
        }
        // The song matrices this pattern's lanes reach.
        self.project.songs.items.iter().any(|s| self.song_feedback(s.id))
    }

    /// Whether a song's matrix and the lanes of the patterns in its chains form a loop.
    fn song_feedback(&self, song: Id) -> bool {
        let Some(s) = self.project.songs.get(song) else { return false };
        let mut loops: Vec<&Loop> = Vec::new();
        for c in s.chains.iter().filter_map(|c| self.project.chains.get(*c)) {
            for b in &c.blocks {
                if let Some(p) = self.project.patterns.get(b.pattern) {
                    loops.extend(p.voices().map(|(_, l, _)| l));
                }
            }
        }
        has_cycle(&s.matrix, &loops, true)
    }

    fn song_drivers_key(&mut self, song: Id, row: usize, key: Key) {
        let set = self.project.songs.get(song).and_then(|s| s.drivers.get(row).copied().flatten()).is_some();
        match key {
            Key::Enter if set => self.overlays.push(Overlay::Props { form: Form::SongDriver(song, row), row: 0 }),
            Key::Enter => self.overlays.push(Overlay::choice("song driver", &DRIVER_KINDS, Then::SongDriverKind(song, row))),
            Key::Back => {
                if let Some(d) = self.project.songs.get_mut(song).and_then(|s| s.drivers.get_mut(row)) {
                    *d = None;
                    self.edited();
                }
            }
            _ => {
                if let Some(Overlay::SongDrivers { row, .. }) = self.top() {
                    step(row, key, SONG_DRIVERS);
                }
            }
        }
    }

    // ------------------------------------------------------------------ drawing

    pub(super) fn draw_overlay(&self, o: &Overlay, active: bool, sc: &mut Screen) {
        let hi = |r: usize, row: usize| active && r == row;
        let w = OV_W - 2;
        match o {
            Overlay::Props { form, row } => {
                let (x, y) = Self::overlay_frame(sc, "properties");
                for (i, f) in self.fields(*form).iter().enumerate().take(OV_BODY) {
                    let arrow = if matches!(f.edit, Edit::Act) { ">" } else { " " };
                    Self::line(sc, x, y + i, w, &format!(" {:<26}{arrow} {}", f.label, f.value), hi(i, *row));
                }
            }
            Overlay::Book { kind, page, row, .. } => {
                let (x, y) = Self::overlay_frame(sc, &format!("{} book", kind.name()));
                let book = self.project.book(*kind);
                let pages: Vec<String> = book.pages.iter().enumerate().map(|(i, p)| if i == *page { format!("[{}]", p.label()) } else { p.label() }).collect();
                Self::line(sc, x, y, w, &format!(" page: {}", pages.join("  ")), hi(0, *row));
                Self::line(sc, x, y + 1, w, " new", hi(1, *row));
                Self::line(sc, x, y + 2, w, " library", hi(2, *row));
                let items = book.pages.get(*page).map_or(&[][..], |p| &p.items[..]);
                let h = OV_BODY - BOOK_HEAD;
                let top = scroll(row.saturating_sub(BOOK_HEAD), 0, h);
                for (i, id) in items.iter().enumerate().skip(top).take(h) {
                    Self::line(sc, x, y + BOOK_HEAD + i - top, w, &format!("   {}", self.project.name_of(*kind, *id)), hi(i + BOOK_HEAD, *row));
                }
            }
            Overlay::Library { shelves, row, .. } => {
                let names: Vec<&str> = shelves.iter().map(|s| s.name()).collect();
                let (x, y) = Self::overlay_frame(sc, &format!("library: {}", names.join(", ")));
                let rows = self.library_rows(shelves);
                if rows.is_empty() {
                    sc.text(x + 1, y, "nothing stored yet", DIM, BLACK);
                }
                let top = scroll(*row, 0, OV_BODY);
                for (r, i) in rows.iter().enumerate().skip(top).take(OV_BODY) {
                    let e = &self.library.entries[*i];
                    Self::line(sc, x, y + r - top, w, &format!(" {:<8} {}", e.template.shelf().name(), e.name), hi(r, *row));
                }
            }
            Overlay::Choice { title, items, row, .. } => {
                let h = items.len().min(OV_BODY);
                let wide = items.iter().map(|s| s.chars().count()).max().unwrap_or(0) + 2;
                let (x, y) = Self::small_frame(sc, title, wide, h);
                let top = scroll(*row, 0, h);
                for (i, s) in items.iter().enumerate().skip(top).take(h) {
                    Self::line(sc, x, y + i - top, wide, &format!(" {s}"), hi(i, *row));
                }
            }
            Overlay::Entry { prompt, text, .. } => {
                let (x, y) = Self::small_frame(sc, prompt, ENTRY_MAX + 2, 1);
                sc.text(x, y, &fit(&format!("{text}_"), ENTRY_MAX + 2), HI_FG, HI_BG);
            }
            Overlay::Rig { row } => {
                let (x, y) = Self::overlay_frame(sc, "rig");
                Self::line(sc, x, y, w, "  °", hi(0, *row));
                for (i, inst) in self.project.rig.iter().enumerate().take(OV_BODY - 1) {
                    let mode = if inst.poly { "poly" } else { "mono" };
                    let s = format!("  {:<12} {:<24} ch {:>2}  {mode}", inst.name, inst.port, inst.channel);
                    Self::line(sc, x, y + 1 + i, w, &s, hi(i + 1, *row));
                }
            }
            Overlay::Parts { list, row } => {
                let title = match list {
                    PartList::Gens(..) => "generators",
                    PartList::Effects(..) => "note effects",
                    PartList::GroupDrivers(..) => "group drivers",
                    PartList::LaneDrivers(..) => "lane drivers",
                    PartList::LoopDrivers(..) => "drivers",
                };
                let (x, y) = Self::overlay_frame(sc, title);
                Self::line(sc, x, y, w, "  °", hi(0, *row));
                match self.part_labels(*list) {
                    Some(labels) => {
                        for (i, s) in labels.iter().enumerate().take(OV_BODY - 1) {
                            Self::line(sc, x, y + 1 + i, w, &format!("  {s}"), hi(i + 1, *row));
                        }
                    }
                    None => sc.text(x + 2, y + 1, "follows the group's drivers: ^ gives it its own", DIM, BLACK),
                }
            }
            Overlay::Matrix { song, id, row, col } => {
                let title = if *song { "song matrix 8x8" } else { "pattern matrix 4x4" };
                let (x, y) = Self::overlay_frame(sc, title);
                let Some(m) = self.matrix_of(*song, *id) else { return };
                for o in 0..m.n {
                    sc.text(x + 8 + o * 6, y, &format!("out{}", o + 1), DIM, BLACK);
                }
                for i in 0..m.n {
                    sc.text(x + 1, y + 1 + i, &format!("in{}", i + 1), DIM, BLACK);
                    for o in 0..m.n {
                        let v = m.get(i, o);
                        let s = if v == 0 { "  ·".to_string() } else { format!("{v:>4}") };
                        Self::line(sc, x + 7 + o * 6, y + 1 + i, 5, &s, active && *row == i && *col == o);
                    }
                }
            }
            Overlay::SongDrivers { song, row } => {
                let (x, y) = Self::overlay_frame(sc, "song drivers");
                let Some(s) = self.project.songs.get(*song) else { return };
                for k in 0..SONG_DRIVERS {
                    let d = s.drivers.get(k).copied().flatten().map_or("-".to_string(), |d| d.label());
                    Self::line(sc, x, y + k, w, &format!(" sd{}  {d}", k + 1), hi(k, *row));
                }
            }
            Overlay::Links { pattern, at, row } => {
                let (x, y) = Self::overlay_frame(sc, "matrix links");
                let Some(l) = self.project.patterns.get(*pattern).and_then(|p| p.get(*at)) else { return };
                for (i, lane) in l.lanes.iter().enumerate().take(OV_BODY) {
                    let send = lane.send.map_or("-".into(), |s| s.label(true));
                    let take = lane.takes.first().map_or("-".into(), |t| t.label(false));
                    Self::line(sc, x, y + i, w, &format!(" {:<10} send {:<14} take {}", lane.kind.label(), send, take), hi(i, *row));
                }
            }
            Overlay::Message { lines } => {
                let wide = lines.iter().map(|s| s.chars().count()).max().unwrap_or(0);
                let (x, y) = Self::small_frame(sc, "", wide, lines.len().min(OV_BODY));
                for (i, s) in lines.iter().enumerate().take(OV_BODY) {
                    sc.text(x, y + i, &fit(s, wide), WHITE | BRIGHT, BLACK);
                }
            }
        }
    }
}

/// Bus graph of one matrix: input i reaches input j when a crossing feeds output o and a lane
/// takes output o while sending to input j. A crossing counts when it is set or a system lane
/// may set it. A cycle is a feedback loop.
fn has_cycle(m: &Matrix, loops: &[&Loop], song: bool) -> bool {
    let n = m.n;
    let open = |i: usize, o: usize| m.get(i, o) != 0 || loops.iter().any(|l| l.opens(song, i, o));
    let mut edge = vec![false; n * n];
    for lane in loops.iter().flat_map(|l| l.lanes.iter()) {
        let Some(send) = lane.send.filter(|s| s.song == song) else { continue };
        for take in lane.takes.iter().filter(|t| t.song == song) {
            for i in 0..n {
                if open(i, take.bus as usize) && (send.bus as usize) < n {
                    edge[i * n + send.bus as usize] = true;
                }
            }
        }
    }
    // Reachability by repeated squaring of the bounded graph (n <= 8).
    let mut reach = edge.clone();
    for k in 0..n {
        for i in 0..n {
            for j in 0..n {
                if reach[i * n + k] && reach[k * n + j] {
                    reach[i * n + j] = true;
                }
            }
        }
    }
    (0..n).any(|i| reach[i * n + i])
}
