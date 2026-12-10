//! The application: project, presets, library and playback, driven by keys and the controller,
//! drawn as a text screen. Pure logic plus rendering: no I/O; files to write are handed out.

use crate::control::{Control, Feedback, Transport, ENCODERS};
use crate::keys::{self, KeyEvent, KeyKind};
use crate::library::{self, Library, Row, Template};
use crate::model::{
    clip_name, hash32, next_name, note_name, Cell, Chain, DrumSound, Group, Instrument, Kind, Loop, LoopRow, Mod, Page, Pattern,
    Project, Rate, Retrigger, ScaleKind, Shape, SlotRef, Song, SysEvent, MAX_EVENTS, MAX_HITS, MAX_LOOPS, NAME_MAX,
    SLOTS, STEPS, SWING_MAX, SWING_MIN,
};
use crate::ports::{resolve, stable_name};
use crate::presets::{self, value_label, CcMode, Dim, Param, Presets, Value};
use crate::screen::{Screen, BLACK, BLUE, BRIGHT, CYAN, GREEN, H, RED, W, WHITE, YELLOW};
use crate::sequencer::{Event, Sequencer, Source};
use crate::state::State;
use std::path::PathBuf;

const DRAWER_NS: u64 = 2_000_000_000;
const ENTRY_MAX: usize = 12;
/// The bottom three rows: message or input, selection line, F-keys.
const MSG_ROW: usize = H - 3;
const SEL_ROW: usize = H - 2;
const FKEY_ROW: usize = H - 1;
/// Octave range a pitch can reach with encoders.
const ENC_OCTAVE_MIN: i16 = -4;
const ENC_OCTAVE_MAX: i16 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Home,
    Manager(Kind),
    Library(Kind),
    Loops,
    Step,
    /// All voices of a loop group, one row each.
    Group,
    /// Modulators of the selected loop.
    Mods,
    Chain,
    Song,
    /// The project's instruments.
    Routing,
    /// Rigs stored in the library.
    Rigs,
}

#[derive(Clone, Debug)]
enum Clip {
    Pattern(Pattern),
    Chain(Chain),
    Song(Song),
}

impl Clip {
    fn kind(&self) -> Kind {
        match self {
            Clip::Pattern(_) => Kind::Pattern,
            Clip::Chain(_) => Kind::Chain,
            Clip::Song(_) => Kind::Song,
        }
    }
    fn name(&self) -> &str {
        match self {
            Clip::Pattern(p) => &p.name,
            Clip::Chain(c) => &c.name,
            Clip::Song(s) => &s.name,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NameHow {
    New,
    Rename,
    Paste,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    Name { kind: Kind, at: SlotRef, how: NameHow },
    /// A new loop, or a new voice of a group.
    LoopName { group: Option<u8> },
    GroupName,
    Choke,
    InstrumentName { rename: bool },
    InstrumentPort,
    InstrumentChannel,
    RigName,
    LoopLength,
    PatternLength,
    PatternSwing,
    LoopSwing,
    ModRate,
    ModDepth,
    ModOffset,
    Tempo,
    Value(Param),
}

#[derive(Clone, Debug)]
struct Entry {
    purpose: Purpose,
    text: String,
}

/// The entry after `cur` in `all`, wrapping round.
fn next_of<T: PartialEq + Copy>(all: &[T], cur: T) -> T {
    all[all.iter().position(|x| *x == cur).map_or(0, |i| (i + 1) % all.len())]
}

/// A list drawn from row `top` down to the message line: the first item shown and the row
/// count, scrolled so `sel` stays visible.
fn page(sel: usize, top: usize) -> (usize, usize) {
    let rows = MSG_ROW - top;
    (sel.saturating_sub(rows - 1), rows)
}

fn kind_index(k: Kind) -> usize {
    match k {
        Kind::Pattern => 0,
        Kind::Chain => 1,
        Kind::Song => 2,
    }
}

pub struct App {
    pub project: Project,
    pub presets: Presets,
    pub seq: Sequencer,
    pub library: Library,
    /// Project or presets changed: autosave should run.
    pub dirty: bool,
    /// Library files to write, taken by the caller.
    pub writes: Vec<(PathBuf, Vec<u8>)>,
    pub view: View,
    /// Output ports that exist right now, kept up to date by the caller.
    pub ports: Vec<String>,
    cursor: [SlotRef; 3],
    /// The slot opened with F8 (pattern for the loop list and step mode, or chain, or song).
    edit: SlotRef,
    loop_sel: usize,
    /// Cursor in the loop list, whose rows include groups.
    loop_row: usize,
    list_sel: usize,
    clip: Option<Clip>,
    entry: Option<Entry>,
    message: String,
    message_err: bool,
    blockers: Vec<String>,
    pub param: Param,
    drawer_until: u64,
    /// The open drawer lists the group's voices (F9) instead of presets.
    voice_drawer: bool,
    shift: bool,
    del_held: bool,
    wide: bool,
    repeats: u32,
}

impl App {
    pub fn new(state: State, seq: Sequencer, library: Library) -> App {
        let mut app = App {
            project: state.project,
            presets: state.presets,
            seq,
            library,
            dirty: false,
            writes: Vec::new(),
            view: View::Home,
            ports: Vec::new(),
            cursor: [SlotRef::FIRST; 3],
            edit: SlotRef::FIRST,
            loop_sel: 0,
            loop_row: 0,
            list_sel: 0,
            clip: None,
            entry: None,
            message: String::new(),
            message_err: false,
            blockers: Vec::new(),
            param: Param::On,
            drawer_until: 0,
            voice_drawer: false,
            shift: false,
            del_held: false,
            wide: false,
            repeats: 0,
        };
        app.seq.set_tempo(app.project.tempo_milli);
        app.sync(0, &mut |_, _| {});
        app
    }

    pub fn state(&self) -> State {
        State { project: self.project.clone(), presets: self.presets.clone() }
    }

    fn ok(&mut self, m: impl Into<String>) {
        self.message = m.into();
        self.message_err = false;
    }

    fn err(&mut self, m: impl Into<String>) {
        self.message = m.into();
        self.message_err = true;
    }

    /// Points playback at what the screen shows: the pattern being edited, or the song in focus.
    fn sync(&mut self, now: u64, out: &mut impl FnMut(u64, Event)) {
        let want = match self.view {
            View::Loops | View::Step | View::Group | View::Mods => Source::Pattern(self.edit),
            _ => Source::Song(self.project.focus.song),
        };
        if want != self.seq.source() {
            self.seq.set_source(want, &self.project, now, out);
        } else {
            self.seq.rebuild(&self.project);
        }
    }

    fn edited_pattern(&self) -> Option<&Pattern> {
        self.project.patterns.get(self.edit)
    }

    fn edited_loop(&self) -> Option<&Loop> {
        self.edited_pattern()?.loops.get(self.loop_sel)
    }

    /// Step mode on one loop, or on a group's selected voice.
    fn stepping(&self) -> bool {
        matches!(self.view, View::Step | View::Group)
    }

    fn edited_group(&self) -> Option<u8> {
        self.edited_loop()?.group
    }

    fn edited_loop_mut(&mut self) -> Option<&mut Loop> {
        let i = self.loop_sel;
        self.project.patterns.get_mut(self.edit)?.loops.get_mut(i)
    }

    // ---------------------------------------------------------------- keys

    pub fn key(&mut self, ev: KeyEvent, now: u64, out: &mut impl FnMut(u64, Event)) {
        let down = ev.kind != KeyKind::Release;
        match ev.code {
            keys::LSHIFT | keys::RSHIFT => self.shift = down,
            keys::DELETE if self.stepping() => {
                self.del_held = down;
                return;
            }
            _ => {}
        }
        if !down {
            return;
        }
        if self.entry.is_some() {
            if ev.kind == KeyKind::Press || ev.code == keys::BACKSPACE {
                self.entry_key(ev.code, now, out);
            }
            return;
        }
        self.blockers.clear();
        // Transport works on every screen.
        match ev.code {
            keys::SPACE if ev.kind == KeyKind::Press => {
                if self.seq.is_running() {
                    self.seq.pause(now, out)
                } else {
                    self.seq.play(now, out)
                }
                return;
            }
            keys::O_UMLAUT | keys::A_UMLAUT => {
                self.repeats = if ev.kind == KeyKind::Press { 0 } else { self.repeats + 1 };
                let by = match self.repeats {
                    0..=4 => 1,
                    5..=12 => 2,
                    _ => 4,
                };
                let pos = self.seq.position();
                let to = if ev.code == keys::O_UMLAUT { pos.saturating_sub(by) } else { pos + by };
                self.seq.jump(to, now, out);
                return;
            }
            keys::DASH if ev.kind == KeyKind::Press => {
                self.seq.set_cue();
                return;
            }
            keys::DOT if ev.kind == KeyKind::Press => {
                self.seq.jump_to_cue(now, out);
                return;
            }
            keys::ESC => {
                if self.stepping() && now < self.drawer_until {
                    self.drawer_until = 0;
                    return;
                }
                self.view = match self.view {
                    View::Home => View::Home,
                    View::Manager(_) => View::Home,
                    View::Library(k) => View::Manager(k),
                    View::Loops => View::Manager(Kind::Pattern),
                    View::Step | View::Group | View::Mods => View::Loops,
                    View::Chain => View::Manager(Kind::Chain),
                    View::Song => View::Manager(Kind::Song),
                    View::Routing => View::Home,
                    View::Rigs => View::Routing,
                };
                self.message.clear();
                self.sync(now, out);
                return;
            }
            _ => {}
        }
        if ev.kind == KeyKind::Repeat && !matches!(ev.code, keys::UP | keys::DOWN | keys::LEFT | keys::RIGHT) {
            return;
        }
        match self.view {
            View::Home => self.home_key(ev.code),
            View::Manager(k) => self.manager_key(k, ev.code),
            View::Library(k) => self.library_key(k, ev.code),
            View::Loops => self.loops_key(ev.code),
            View::Step | View::Group => self.step_key(ev.code, now),
            View::Mods => self.mods_key(ev.code, now),
            View::Chain | View::Song => self.list_key(ev.code),
            View::Routing => self.routing_key(ev.code),
            View::Rigs => self.rigs_key(ev.code),
        }
        self.sync(now, out);
    }

    fn start_entry(&mut self, purpose: Purpose, text: String) {
        self.entry = Some(Entry { purpose, text });
    }

    fn entry_key(&mut self, code: u16, now: u64, out: &mut impl FnMut(u64, Event)) {
        let Some(entry) = self.entry.as_mut() else { return };
        let max = match entry.purpose {
            Purpose::Name { .. } | Purpose::LoopName { .. } | Purpose::GroupName | Purpose::InstrumentName { .. } | Purpose::RigName => NAME_MAX,
            Purpose::InstrumentPort => 30,
            _ => ENTRY_MAX,
        };
        match code {
            keys::ESC => self.entry = None,
            keys::BACKSPACE => {
                entry.text.pop();
            }
            keys::ENTER | keys::KP_ENTER => {
                let e = self.entry.take().unwrap();
                self.commit(e, now);
                self.sync(now, out);
            }
            _ => {
                if let Some(c) = keys::qwertz_char(code, self.shift) {
                    if entry.text.chars().count() < max {
                        entry.text.push(c);
                    }
                }
            }
        }
    }

    fn commit(&mut self, e: Entry, _now: u64) {
        let text = e.text.trim().to_string();
        match e.purpose {
            Purpose::Name { kind, at, how } => {
                let name = clip_name(&text);
                if name.is_empty() {
                    return self.err("name is empty");
                }
                let scale = self.project.playing_scale();
                match how {
                    NameHow::New => match kind {
                        Kind::Pattern => self.project.patterns.put(at, Some(Pattern::new(&name, scale))),
                        Kind::Chain => self.project.chains.put(at, Some(Chain { name: name.clone(), entries: Vec::new() })),
                        Kind::Song => self.project.songs.put(at, Some(Song { name: name.clone(), scale, entries: Vec::new() })),
                    },
                    NameHow::Rename => match kind {
                        Kind::Pattern => {
                            if let Some(p) = self.project.patterns.get_mut(at) {
                                p.name = name.clone()
                            }
                        }
                        Kind::Chain => {
                            if let Some(p) = self.project.chains.get_mut(at) {
                                p.name = name.clone()
                            }
                        }
                        Kind::Song => {
                            if let Some(p) = self.project.songs.get_mut(at) {
                                p.name = name.clone()
                            }
                        }
                    },
                    NameHow::Paste => match self.clip.clone() {
                        Some(Clip::Pattern(mut p)) => {
                            p.name = name.clone();
                            self.project.patterns.put(at, Some(p))
                        }
                        Some(Clip::Chain(mut c)) => {
                            c.name = name.clone();
                            self.project.chains.put(at, Some(c))
                        }
                        Some(Clip::Song(mut s)) => {
                            s.name = name.clone();
                            self.project.songs.put(at, Some(s))
                        }
                        None => {}
                    },
                }
                self.dirty = true;
                self.ok(format!("{} {at} {name}", kind.name()));
            }
            Purpose::LoopName { group } => {
                let name = clip_name(&text);
                if name.is_empty() {
                    return self.err("name is empty");
                }
                // A new voice sends where its group's voices send; a new loop where the
                // selected loop does.
                let dest = self
                    .edited_pattern()
                    .and_then(|p| match group {
                        Some(g) => p.voices(g as usize).last().map(|i| p.loops[i].dest.clone()),
                        None => p.loops.get(self.loop_sel).map(|l| l.dest.clone()),
                    })
                    .or_else(|| self.project.instruments.first().map(|i| i.name.clone()))
                    .unwrap_or_default();
                let Some(p) = self.project.patterns.get_mut(self.edit) else { return };
                p.loops.push(Loop { group, ..Loop::new(&name, &dest) });
                let at = LoopRow::Voice(p.loops.len() - 1);
                let at = if group.is_some() { at } else { LoopRow::Loop(p.loops.len() - 1) };
                self.dirty = true;
                self.select_row_of(at);
            }
            Purpose::GroupName => {
                let name = clip_name(&text);
                if name.is_empty() {
                    return self.err("name is empty");
                }
                let Some(p) = self.project.patterns.get_mut(self.edit) else { return };
                p.groups.push(Group { name });
                let at = LoopRow::Group(p.groups.len() - 1);
                self.dirty = true;
                self.select_row_of(at);
            }
            Purpose::Choke => {
                let v = match text.as_str() {
                    "" | "-" => None,
                    t => match t.parse::<u8>() {
                        Ok(n) if (1..=9).contains(&n) => Some(n),
                        _ => return self.err("choke 1..9, or - for none"),
                    },
                };
                if let Some(l) = self.edited_loop_mut() {
                    l.choke = v;
                    self.dirty = true;
                }
            }
            Purpose::InstrumentName { rename } => {
                let name = clip_name(&text);
                if name.is_empty() {
                    return self.err("name is empty");
                }
                if self.project.instrument_index(&name).is_some() {
                    return self.err(format!("{name} exists already"));
                }
                if rename {
                    let Some(old) = self.project.instruments.get(self.list_sel).map(|i| i.name.clone()) else { return };
                    self.project.rename_instrument(&old, &name);
                    self.project.instruments[self.list_sel].name = name;
                } else {
                    let port = self.project.instruments.get(self.list_sel).map_or(String::new(), |i| i.port.clone());
                    self.project.instruments.push(Instrument::new(&name, &port, 1));
                    self.list_sel = self.project.instruments.len() - 1;
                }
                self.dirty = true;
            }
            Purpose::InstrumentPort => {
                if let Some(i) = self.project.instruments.get_mut(self.list_sel) {
                    i.port = text;
                    self.dirty = true;
                }
            }
            Purpose::InstrumentChannel => match text.parse::<u8>() {
                Ok(c) if (1..=16).contains(&c) => {
                    if let Some(i) = self.project.instruments.get_mut(self.list_sel) {
                        i.channel = c;
                        self.dirty = true;
                    }
                }
                _ => self.err("channel 1..16"),
            },
            Purpose::RigName => {
                let name = clip_name(&text);
                if name.is_empty() {
                    return self.err("name is empty");
                }
                let w = self.library.store(Template::Rig { name: name.clone(), instruments: self.project.instruments.clone() });
                self.writes.push(w);
                self.ok(format!("stored rig {name} in library"));
            }
            Purpose::LoopLength | Purpose::PatternLength => match text.parse::<u8>() {
                Ok(n) if (1..=STEPS as u8).contains(&n) => {
                    if e.purpose == Purpose::LoopLength {
                        if let Some(l) = self.edited_loop_mut() {
                            l.length = n;
                        }
                    } else if let Some(p) = self.project.patterns.get_mut(self.edit) {
                        p.length = n;
                    }
                    self.dirty = true;
                }
                _ => self.err(format!("length 1..{STEPS}")),
            },
            Purpose::PatternSwing | Purpose::LoopSwing => {
                let follow = e.purpose == Purpose::LoopSwing && (text.is_empty() || text == "-");
                let v = text.parse::<u8>().ok().filter(|v| (SWING_MIN..=SWING_MAX).contains(v));
                if v.is_none() && !follow {
                    return self.err(format!("swing {SWING_MIN}..{SWING_MAX}{}", if e.purpose == Purpose::LoopSwing { ", or - to follow the pattern" } else { "" }));
                }
                if e.purpose == Purpose::LoopSwing {
                    if let Some(l) = self.edited_loop_mut() {
                        l.swing = v;
                    }
                } else if let Some(p) = self.project.patterns.get_mut(self.edit) {
                    p.swing = v.unwrap_or(SWING_MIN);
                }
                self.dirty = true;
            }
            Purpose::ModRate => match Rate::parse(&text) {
                Some(r) => self.with_mod(|m| m.rate = r),
                None => self.err("rate: beats per cycle (4, 0.25) or Hz (2hz)"),
            },
            Purpose::ModDepth | Purpose::ModOffset => match text.replace(',', ".").parse::<f32>() {
                Ok(v) if (-1.0..=1.0).contains(&v) => {
                    let pct = (v * 100.0).round() as i16;
                    let depth = e.purpose == Purpose::ModDepth;
                    self.with_mod(|m| if depth { m.depth = pct } else { m.offset = pct });
                }
                _ => self.err("enter -1..1"),
            },
            Purpose::Tempo => match text.replace(',', ".").parse::<f64>() {
                Ok(b) if (20.0..=300.0).contains(&b) => {
                    self.project.tempo_milli = (b * 1000.0).round() as u32;
                    self.seq.set_tempo(self.project.tempo_milli);
                    self.dirty = true;
                }
                _ => self.err("tempo 20..300 BPM"),
            },
            Purpose::Value(p) => {
                let degrees = self.edited_pattern().map_or(12, |pt| pt.home.len());
                match presets::parse(p, &text, degrees) {
                    Ok(v) => {
                        self.presets.add(p, v);
                        self.dirty = true;
                        self.ok(format!("new {} preset {}", p.label(), value_label(p, v)));
                    }
                    Err(m) => self.err(m),
                }
            }
        }
    }

    fn home_key(&mut self, code: u16) {
        match keys::fkey(code) {
            Some(1) => self.open_manager(Kind::Pattern),
            Some(2) => self.open_manager(Kind::Chain),
            Some(3) => self.open_manager(Kind::Song),
            Some(4) => {
                self.view = View::Routing;
                self.list_sel = 0;
            }
            Some(5) => {
                let t = format!("{}", self.project.tempo_milli as f64 / 1000.0);
                self.start_entry(Purpose::Tempo, t);
            }
            _ => {}
        }
    }

    fn open_manager(&mut self, k: Kind) {
        self.view = View::Manager(k);
        self.message.clear();
    }

    fn manager_key(&mut self, k: Kind, code: u16) {
        let ki = kind_index(k);
        let at = self.cursor[ki];
        let filled = self.project.name_of(k, at).is_some();
        let pages = self.project.page_count(k) as u16;
        let (row, col) = (at.slot / 8, at.slot % 8);
        let move_to = |r: u8, c: u8| SlotRef { page: at.page, slot: r * 8 + c };
        match code {
            keys::UP if row > 0 => self.cursor[ki] = move_to(row - 1, col),
            keys::DOWN if row < 7 => self.cursor[ki] = move_to(row + 1, col),
            keys::LEFT if col > 0 => self.cursor[ki] = move_to(row, col - 1),
            keys::RIGHT if col < 7 => self.cursor[ki] = move_to(row, col + 1),
            keys::PAGE_UP if at.page > 0 => self.cursor[ki].page -= 1,
            keys::PAGE_DOWN if at.page + 1 < pages => self.cursor[ki].page += 1,
            keys::CIRCUMFLEX if filled => self.open_editor(k, at),
            keys::DELETE => {
                if !filled {
                    return;
                }
                let users = self.project.users(k, at);
                if !users.is_empty() {
                    self.err(format!("cannot delete {at}: still used"));
                    self.blockers = users;
                    return;
                }
                match k {
                    Kind::Pattern => self.project.patterns.put(at, None),
                    Kind::Chain => self.project.chains.put(at, None),
                    Kind::Song => self.project.songs.put(at, None),
                }
                self.dirty = true;
                self.ok(format!("deleted {at}"));
            }
            _ => self.manager_fkey(k, at, filled, keys::fkey(code)),
        }
    }

    fn manager_fkey(&mut self, k: Kind, at: SlotRef, filled: bool, f: Option<u8>) {
        match f {
            Some(1) => {
                let (how, text) = match self.project.name_of(k, at) {
                    Some(n) => (NameHow::Rename, n.to_string()),
                    None => (NameHow::New, String::new()),
                };
                self.start_entry(Purpose::Name { kind: k, at, how }, text);
            }
            Some(2) if filled => {
                self.clip = match k {
                    Kind::Pattern => self.project.patterns.get(at).cloned().map(Clip::Pattern),
                    Kind::Chain => self.project.chains.get(at).cloned().map(Clip::Chain),
                    Kind::Song => self.project.songs.get(at).cloned().map(Clip::Song),
                };
                self.ok(format!("copied {at}"));
            }
            Some(3) => match &self.clip {
                Some(c) if c.kind() != k => self.err(format!("clipboard holds a {}", c.kind().name())),
                Some(_) if filled => self.err(format!("{at} is not empty")),
                Some(c) => {
                    let name = next_name(c.name());
                    self.start_entry(Purpose::Name { kind: k, at, how: NameHow::Paste }, name);
                }
                None => self.err("nothing copied"),
            },
            Some(4) if filled => {
                let f = self.project.focus;
                let added = match k {
                    Kind::Pattern => self.project.chains.get_mut(f.chain).map(|c| c.entries.push(at)).is_some(),
                    Kind::Chain => self.project.songs.get_mut(f.song).map(|s| s.entries.push(at)).is_some(),
                    Kind::Song => {
                        self.project.setlist.push(at);
                        true
                    }
                };
                if added {
                    self.dirty = true;
                    self.ok(format!("appended {at}"));
                } else {
                    self.err("no parent in focus");
                }
            }
            Some(5) if filled => {
                match k {
                    Kind::Pattern => self.project.focus.pattern = at,
                    Kind::Chain => self.project.focus.chain = at,
                    Kind::Song => self.project.focus.song = at,
                }
                self.dirty = true;
            }
            Some(6) if filled => {
                if let Some(t) = library::extract(&self.project, k, at) {
                    let name = t.name().to_string();
                    let w = self.library.store(t);
                    self.writes.push(w);
                    self.ok(format!("stored {name} in library"));
                }
            }
            Some(7) => {
                if filled {
                    self.err(format!("{at} is not empty"));
                } else {
                    self.view = View::Library(k);
                    self.list_sel = 0;
                }
            }
            Some(9) => {
                let n = self.project.page_count(k) + 1;
                let name = format!("page{n}");
                match k {
                    Kind::Pattern => self.project.patterns.pages.push(Page::new(&name)),
                    Kind::Chain => self.project.chains.pages.push(Page::new(&name)),
                    Kind::Song => self.project.songs.pages.push(Page::new(&name)),
                }
                self.cursor[kind_index(k)] = SlotRef { page: n as u16 - 1, slot: 0 };
                self.dirty = true;
            }
            Some(10) => {
                if at.page == 0 {
                    return self.err("the main page stays");
                }
                let users = self.project.page_users(k, at.page);
                if !users.is_empty() {
                    self.err(format!("cannot delete page {}: still used", at.page + 1));
                    self.blockers = users;
                    return;
                }
                let p = at.page as usize;
                match k {
                    Kind::Pattern => drop(self.project.patterns.pages.remove(p)),
                    Kind::Chain => drop(self.project.chains.pages.remove(p)),
                    Kind::Song => drop(self.project.songs.pages.remove(p)),
                }
                self.shift_refs_after_page_delete(k, at.page);
                self.cursor[kind_index(k)] = SlotRef { page: at.page - 1, slot: 0 };
                self.dirty = true;
            }
            _ => {}
        }
    }

    fn open_editor(&mut self, k: Kind, at: SlotRef) {
        self.edit = at;
        self.list_sel = 0;
        self.view = match k {
            Kind::Pattern => View::Loops,
            Kind::Chain => View::Chain,
            Kind::Song => View::Song,
        };
        if k == Kind::Pattern {
            self.select_row(0);
        }
    }

    /// Pages after a deleted one move down by one; references and focus follow.
    fn shift_refs_after_page_delete(&mut self, k: Kind, page: u16) {
        let fix = |r: &mut SlotRef| {
            if r.page > page {
                r.page -= 1;
            }
        };
        let pr = &mut self.project;
        match k {
            Kind::Pattern => {
                for page in &mut pr.chains.pages {
                    for c in page.slots.iter_mut().flatten() {
                        c.entries.iter_mut().for_each(fix);
                    }
                }
                fix(&mut pr.focus.pattern);
            }
            Kind::Chain => {
                for page in &mut pr.songs.pages {
                    for s in page.slots.iter_mut().flatten() {
                        s.entries.iter_mut().for_each(fix);
                    }
                }
                fix(&mut pr.focus.chain);
            }
            Kind::Song => {
                pr.setlist.iter_mut().for_each(fix);
                fix(&mut pr.focus.song);
            }
        }
        for c in self.cursor.iter_mut() {
            fix(c);
        }
        fix(&mut self.edit);
    }

    fn library_key(&mut self, k: Kind, code: u16) {
        let rows = self.library.rows(k);
        match code {
            keys::UP => self.list_sel = self.list_sel.saturating_sub(1),
            keys::DOWN if self.list_sel + 1 < rows.len() => self.list_sel += 1,
            keys::ENTER | keys::KP_ENTER => self.library_open(k, &rows),
            _ if keys::fkey(code) == Some(7) => self.library_open(k, &rows),
            _ => {}
        }
    }

    fn library_open(&mut self, k: Kind, rows: &[Row]) {
        let Some(pick) = rows.get(self.list_sel).and_then(|r| r.pick) else {
            return self.err(format!("pick a {}", k.name()));
        };
        let Some(t) = self.library.resolve(pick) else { return };
        let at = self.cursor[kind_index(k)];
        let name = t.name().to_string();
        library::import(&mut self.project, t, at);
        self.dirty = true;
        self.view = View::Manager(k);
        self.ok(format!("opened {name} into {at}"));
    }

    fn loop_rows(&self) -> Vec<LoopRow> {
        self.edited_pattern().map_or(Vec::new(), |p| p.rows())
    }

    /// Moves the loop list cursor; a loop or voice row also becomes the edited loop.
    fn select_row(&mut self, r: usize) {
        let rows = self.loop_rows();
        self.loop_row = r.min(rows.len().saturating_sub(1));
        if let Some(LoopRow::Loop(i) | LoopRow::Voice(i)) = rows.get(self.loop_row) {
            self.loop_sel = *i;
        }
    }

    fn select_row_of(&mut self, want: LoopRow) {
        if let Some(r) = self.loop_rows().iter().position(|x| *x == want) {
            self.select_row(r);
        }
    }

    fn loops_key(&mut self, code: u16) {
        let Some(p) = self.edited_pattern() else { return };
        let n = p.loops.len();
        let row = p.rows().get(self.loop_row).copied();
        let lp = match row {
            Some(LoopRow::Loop(i) | LoopRow::Voice(i)) => Some(i),
            _ => None,
        };
        let group = match row {
            Some(LoopRow::Group(g)) => Some(g as u8),
            Some(LoopRow::Voice(i)) => p.loops[i].group,
            _ => None,
        };
        let first_voice = match row {
            Some(LoopRow::Group(g)) => p.voices(g).next(),
            _ => None,
        };
        let groups = p.groups.len();
        match code {
            keys::UP => self.select_row(self.loop_row.saturating_sub(1)),
            keys::DOWN => self.select_row(self.loop_row + 1),
            keys::CIRCUMFLEX => match (row, first_voice) {
                (Some(LoopRow::Group(_)), Some(v)) => {
                    self.loop_sel = v;
                    self.enter_steps(View::Group);
                }
                (Some(LoopRow::Group(_)), None) => self.err("the group has no voices: F1 adds one"),
                (Some(_), _) => self.enter_steps(View::Step),
                (None, _) => {}
            },
            keys::DELETE => self.delete_row(row),
            _ => match keys::fkey(code) {
                Some(1) if n >= MAX_LOOPS => self.err(format!("at most {MAX_LOOPS} loops per pattern")),
                Some(1) => {
                    let stem = if group.is_some() { "voice" } else { "loop" };
                    self.start_entry(Purpose::LoopName { group }, format!("{stem}{}", n + 1));
                }
                Some(2) => self.delete_row(row),
                Some(3) if lp.is_some() => {
                    let l = self.edited_loop().map_or(16, |l| l.length);
                    self.start_entry(Purpose::LoopLength, l.to_string());
                }
                Some(4) if lp.is_some() => {
                    let names: Vec<String> = self.project.instruments.iter().map(|i| i.name.clone()).collect();
                    if let Some(l) = self.edited_loop_mut() {
                        let i = names.iter().position(|x| *x == l.dest).map_or(0, |i| (i + 1) % names.len().max(1));
                        if let Some(d) = names.get(i) {
                            l.dest = d.clone();
                        }
                        self.dirty = true;
                    }
                }
                Some(5) => {
                    let l = self.edited_pattern().map_or(16, |p| p.length);
                    self.start_entry(Purpose::PatternLength, l.to_string());
                }
                Some(6) if lp.is_some() => {
                    self.view = View::Mods;
                    self.list_sel = 0;
                }
                Some(7) if lp.is_some() => {
                    let t = self.edited_loop().and_then(|l| l.swing).map_or("-".into(), |s| s.to_string());
                    self.start_entry(Purpose::LoopSwing, t);
                }
                Some(8) => {
                    let t = self.edited_pattern().map_or(SWING_MIN, |p| p.swing).to_string();
                    self.start_entry(Purpose::PatternSwing, t);
                }
                Some(9) => self.start_entry(Purpose::GroupName, format!("group{}", groups + 1)),
                Some(10) if matches!(row, Some(LoopRow::Voice(_))) => {
                    let t = self.edited_loop().and_then(|l| l.choke).map_or("-".into(), |c| c.to_string());
                    self.start_entry(Purpose::Choke, t);
                }
                Some(10) => self.err("choke is for voices of a group"),
                Some(11) => match lp {
                    Some(i) => {
                        // none -> first group -> ... -> last group -> none. Choke numbers belong
                        // to a group, so a move clears it.
                        let next = match group {
                            None if groups > 0 => Some(0),
                            Some(g) if (g as usize) + 1 < groups => Some(g + 1),
                            _ => None,
                        };
                        if let Some(l) = self.edited_loop_mut() {
                            l.group = next;
                            l.choke = None;
                        }
                        self.dirty = true;
                        let want = if next.is_some() { LoopRow::Voice(i) } else { LoopRow::Loop(i) };
                        self.select_row_of(want);
                    }
                    None => self.err("select a loop or voice to move it between groups"),
                },
                _ => {}
            },
        }
    }

    fn enter_steps(&mut self, view: View) {
        self.view = view;
        self.drawer_until = 0;
    }

    /// A loop or voice row removes that loop; a group row removes the group with its voices.
    fn delete_row(&mut self, row: Option<LoopRow>) {
        let Some(p) = self.project.patterns.get_mut(self.edit) else { return };
        match row {
            Some(LoopRow::Loop(i) | LoopRow::Voice(i)) => drop(p.loops.remove(i)),
            Some(LoopRow::Group(g)) => p.remove_group(g),
            None => return,
        }
        self.dirty = true;
        self.select_row(self.loop_row);
    }

    fn routing_key(&mut self, code: u16) {
        let n = self.project.instruments.len();
        let has = self.list_sel < n;
        match code {
            keys::UP => self.list_sel = self.list_sel.saturating_sub(1),
            keys::DOWN if self.list_sel + 1 < n => self.list_sel += 1,
            keys::DELETE if has => self.delete_instrument(),
            _ => match keys::fkey(code) {
                Some(1) => self.start_entry(Purpose::InstrumentName { rename: false }, format!("inst{}", n + 1)),
                Some(2) if has => self.delete_instrument(),
                Some(3) if has => {
                    let t = self.project.instruments[self.list_sel].name.clone();
                    self.start_entry(Purpose::InstrumentName { rename: true }, t);
                }
                Some(4) if has => {
                    // Cycles the ports that exist, stored without ALSA's changing numbers.
                    let mut names: Vec<&str> = self.ports.iter().map(|p| stable_name(p)).collect();
                    names.dedup();
                    let inst = &mut self.project.instruments[self.list_sel];
                    if names.is_empty() {
                        return self.err("no output ports found");
                    }
                    let i = names.iter().position(|x| *x == inst.port).map_or(0, |i| (i + 1) % names.len());
                    inst.port = names[i].to_string();
                    self.dirty = true;
                }
                Some(5) if has => {
                    let t = self.project.instruments[self.list_sel].port.clone();
                    self.start_entry(Purpose::InstrumentPort, t);
                }
                Some(6) if has => {
                    let t = self.project.instruments[self.list_sel].channel.to_string();
                    self.start_entry(Purpose::InstrumentChannel, t);
                }
                Some(7) => self.start_entry(Purpose::RigName, String::new()),
                Some(8) => {
                    self.view = View::Rigs;
                    self.list_sel = 0;
                }
                _ => {}
            },
        }
    }

    /// Loops sending to a deleted instrument stay silent until routed again.
    fn delete_instrument(&mut self) {
        let removed = self.project.instruments.remove(self.list_sel);
        self.list_sel = self.list_sel.min(self.project.instruments.len().saturating_sub(1));
        self.dirty = true;
        self.ok(format!("deleted {}: loops sending to it are silent", removed.name));
    }

    fn rigs_key(&mut self, code: u16) {
        let rigs = self.library.rigs();
        match code {
            keys::UP => self.list_sel = self.list_sel.saturating_sub(1),
            keys::DOWN if self.list_sel + 1 < rigs.len() => self.list_sel += 1,
            keys::ENTER | keys::KP_ENTER | keys::CIRCUMFLEX => {
                let Some(t) = rigs.get(self.list_sel).and_then(|(i, _)| self.library.items.get(*i)).cloned() else {
                    return self.err("no rigs stored: F7 on the routing screen stores one");
                };
                let name = t.name().to_string();
                library::import(&mut self.project, t, SlotRef::FIRST);
                self.dirty = true;
                self.view = View::Routing;
                self.list_sel = 0;
                self.ok(format!("opened rig {name}"));
            }
            _ => {}
        }
    }

    /// The lane selected on the Mod screen.
    fn mod_target(&self) -> Option<crate::model::Target> {
        self.edited_loop()?.targets().get(self.list_sel).copied()
    }

    /// Changes the selected lane's modulator, if it has one.
    fn with_mod(&mut self, f: impl FnOnce(&mut Mod)) {
        let Some(t) = self.mod_target() else { return };
        let Some(l) = self.edited_loop_mut() else { return };
        match l.mods.iter_mut().find(|m| m.target == t) {
            Some(m) => {
                f(m);
                self.dirty = true;
            }
            None => self.err("no modulator on this lane: F1 adds one"),
        }
    }

    fn new_seed(now: u64) -> u32 {
        hash32(now as u32 ^ hash32((now >> 32) as u32 ^ 0x9e37_79b9))
    }

    fn mods_key(&mut self, code: u16, now: u64) {
        let n = self.edited_loop().map_or(0, |l| l.targets().len());
        let has = self.mod_target().and_then(|t| self.edited_loop()?.mod_index(t)).is_some();
        match code {
            keys::UP => self.list_sel = self.list_sel.saturating_sub(1),
            keys::DOWN if self.list_sel + 1 < n => self.list_sel += 1,
            _ => match keys::fkey(code) {
                Some(1) => {
                    let Some(t) = self.mod_target() else { return };
                    let Some(l) = self.edited_loop_mut() else { return };
                    match l.mod_index(t) {
                        Some(i) => {
                            l.mods.remove(i);
                            // Reseed events of a removed modulator would do nothing.
                            for e in &mut l.events {
                                e.retain(|x| *x != SysEvent::Reseed(t));
                            }
                        }
                        None => l.mods.push(Mod { seed: Self::new_seed(now), ..Mod::new(t) }),
                    }
                    self.dirty = true;
                }
                Some(2) if has => self.with_mod(|m| m.shape = next_of(&Shape::ALL, m.shape)),
                Some(3) if has => self.start_entry(Purpose::ModRate, String::new()),
                Some(4) if has => self.start_entry(Purpose::ModDepth, String::new()),
                Some(5) if has => self.start_entry(Purpose::ModOffset, String::new()),
                Some(6) if has => self.with_mod(|m| m.retrigger = next_of(&Retrigger::ALL, m.retrigger)),
                Some(7) if has => {
                    let seed = Self::new_seed(now);
                    self.with_mod(|m| m.seed = seed);
                    self.ok("reseeded");
                }
                _ => {}
            },
        }
    }

    fn list_key(&mut self, code: u16) {
        let n = match self.view {
            View::Chain => self.project.chains.get(self.edit).map_or(0, |c| c.entries.len()),
            _ => self.project.songs.get(self.edit).map_or(0, |s| s.entries.len()),
        };
        match code {
            keys::UP => self.list_sel = self.list_sel.saturating_sub(1),
            keys::DOWN if self.list_sel + 1 < n => self.list_sel += 1,
            keys::DELETE if self.list_sel < n => {
                let i = self.list_sel;
                match self.view {
                    View::Chain => drop(self.project.chains.get_mut(self.edit).map(|c| c.entries.remove(i))),
                    _ => drop(self.project.songs.get_mut(self.edit).map(|s| s.entries.remove(i))),
                }
                self.list_sel = i.min(n.saturating_sub(2));
                self.dirty = true;
            }
            _ if self.view == View::Song => {
                let Some(s) = self.project.songs.get_mut(self.edit) else { return };
                match keys::fkey(code) {
                    Some(1) => s.scale.root = (s.scale.root + 1) % 12,
                    Some(2) => {
                        let i = ScaleKind::ALL.iter().position(|k| *k == s.scale.kind).unwrap_or(0);
                        s.scale.kind = ScaleKind::ALL[(i + 1) % ScaleKind::ALL.len()];
                    }
                    _ => return,
                }
                self.dirty = true;
            }
            _ => {}
        }
    }

    /// The voices of the edited loop's group, as loop indices.
    fn group_voices(&self) -> Vec<usize> {
        match (self.edited_pattern(), self.edited_group()) {
            (Some(p), Some(g)) => p.voices(g as usize).collect(),
            _ => Vec::new(),
        }
    }

    /// Moves to the next or previous voice of the group.
    fn step_voice(&mut self, by: isize) {
        let v = self.group_voices();
        if let Some(i) = v.iter().position(|x| *x == self.loop_sel) {
            let j = (i as isize + by).clamp(0, v.len() as isize - 1) as usize;
            self.loop_sel = v[j];
        }
    }

    fn step_key(&mut self, code: u16, now: u64) {
        let grouped = self.edited_group().is_some();
        match code {
            // Tab: less or more detail. A voice switches between its group's overview and its
            // own full editor; a loop of its own between 4 x 8 and 2 x 16.
            keys::TAB if self.view == View::Group => return self.enter_steps(View::Step),
            keys::TAB if grouped => return self.enter_steps(View::Group),
            keys::UP if self.view == View::Group => return self.step_voice(-1),
            keys::DOWN if self.view == View::Group => return self.step_voice(1),
            _ => {}
        }
        if keys::fkey(code) == Some(9) && self.view == View::Group {
            // The voice stack: the first press opens the drawer, the next ones cycle.
            if self.voice_drawer && now < self.drawer_until {
                let v = self.group_voices();
                let i = v.iter().position(|x| *x == self.loop_sel).map_or(0, |i| (i + 1) % v.len().max(1));
                if let Some(x) = v.get(i) {
                    self.loop_sel = *x;
                }
            }
            self.voice_drawer = true;
            self.drawer_until = now + DRAWER_NS;
            return;
        }
        if let Some(f) = keys::fkey(code) {
            if let Some(p) = Param::ALL.get(f as usize - 1) {
                self.voice_drawer = false;
                if self.param == *p {
                    let n = self.choices(*p);
                    self.presets.cycle(*p, n);
                    self.dirty = true;
                } else {
                    self.param = *p;
                }
                self.drawer_until = now + DRAWER_NS;
            }
            return;
        }
        match code {
            keys::HOME | keys::END => {
                if self.presets.dim_key(self.param, code == keys::END) {
                    self.dirty = true;
                    self.drawer_until = now + DRAWER_NS;
                }
            }
            keys::ENTER | keys::KP_ENTER if self.param == Param::On => self.err("On has no values: step keys toggle"),
            keys::ENTER | keys::KP_ENTER if self.param == Param::Event => self.fire_event(now),
            keys::ENTER | keys::KP_ENTER | keys::BACKSPACE if self.param == Param::Drum && !self.drum_map().is_empty() => {
                self.err("drums come from the instrument's drum map")
            }
            keys::ENTER | keys::KP_ENTER => self.start_entry(Purpose::Value(self.param), String::new()),
            keys::BACKSPACE if self.param == Param::Event => self.err("events come from the loop's modulators"),
            keys::BACKSPACE => {
                self.presets.remove_selected(self.param);
                self.dirty = true;
                self.drawer_until = now + DRAWER_NS;
            }
            keys::TAB => self.wide = !self.wide,
            _ => {
                if let Some(s) = keys::step_key(code) {
                    if self.del_held {
                        self.clear_step(s);
                    } else {
                        self.write_step(s);
                    }
                }
            }
        }
    }

    /// Events the F7 parameter offers: one reseed per modulator of the loop.
    fn event_choices(&self) -> Vec<SysEvent> {
        self.edited_loop().map_or(Vec::new(), |l| l.mods.iter().map(|m| SysEvent::Reseed(m.target)).collect())
    }

    fn selected_event(&self) -> Option<SysEvent> {
        let c = self.event_choices();
        c.get(self.presets.selected[Param::Event.index()].min(c.len().saturating_sub(1))).copied()
    }

    /// The drum map of the edited loop's instrument: when it has one, the Drum parameter
    /// offers its sounds instead of the note presets.
    fn drum_map(&self) -> &[DrumSound] {
        self.edited_loop().map_or(&[], |l| self.project.drums(&l.dest))
    }

    /// How many choices the F-key cycles through.
    fn choices(&self, p: Param) -> usize {
        match p {
            Param::Event => self.event_choices().len(),
            Param::Drum if !self.drum_map().is_empty() => self.drum_map().len(),
            _ => self.presets.len(p),
        }
    }

    fn choice_label(&self, p: Param, i: usize) -> String {
        match p {
            Param::Event => self.event_choices().get(i).map_or("-".into(), |e| e.label()),
            Param::Drum if !self.drum_map().is_empty() => self.drum_map().get(i).map_or("-".into(), |d| d.name.clone()),
            _ => self.presets.label(p, i),
        }
    }

    /// Return on F7: does the selected event now (a new seed is kept in the project).
    fn fire_event(&mut self, now: u64) {
        match self.selected_event() {
            Some(SysEvent::Reseed(t)) => {
                let seed = Self::new_seed(now);
                if let Some(m) = self.edited_loop_mut().and_then(|l| l.mods.iter_mut().find(|m| m.target == t)) {
                    m.seed = seed;
                    self.dirty = true;
                    self.ok(format!("reseeded {}", t.label()));
                }
            }
            None => self.err("no modulators on this loop: F6 in the loop list adds them"),
        }
    }

    /// Writes the selected preset of the current parameter into a step.
    fn write_step(&mut self, s: usize) {
        if self.param == Param::On {
            let on = self.step_on(s);
            if let Some(l) = self.edited_loop_mut() {
                l.on.set(s, Cell::Lock(!on as i16));
                self.dirty = true;
            }
            return;
        }
        if self.param == Param::Event {
            let Some(e) = self.selected_event() else {
                return self.err("no modulators on this loop: F6 in the loop list adds them");
            };
            let Some(l) = self.edited_loop_mut() else { return };
            let Some(evs) = l.events.get_mut(s) else { return };
            if !evs.contains(&e) && evs.len() < MAX_EVENTS {
                evs.push(e);
                self.dirty = true;
            }
            return;
        }
        let map = self.drum_map();
        let mapped = (self.param == Param::Drum && !map.is_empty())
            .then(|| map[self.presets.selected[Param::Drum.index()].min(map.len() - 1)].note);
        if let Some(note) = mapped {
            if let Some(l) = self.edited_loop_mut() {
                l.drum.set(s, Cell::Lock(note as i16));
                self.dirty = true;
            }
            return;
        }
        let Some(v) = self.presets.current(self.param) else {
            return self.err(format!("no {} preset: Return adds one", self.param.label()));
        };
        let param = self.param;
        let octave = self.presets.dim(Dim::Octave);
        let mode = CcMode::from_index(self.presets.dim(Dim::CcMode));
        let ramps = (self.presets.dim(Dim::VelRamp), self.presets.dim(Dim::PitchRamp));
        let degrees = self.edited_pattern().map_or(12, |p| p.home.len());
        let Some(l) = self.edited_loop_mut() else { return };
        match (param, v) {
            (Param::Pitch, Value::Single(d)) => {
                if d < 1 || d as usize > degrees {
                    return self.err(format!("degree {d} is not in the home scale (1..{degrees})"));
                }
                l.degree.set(s, Cell::Lock(d));
                l.octave.set(s, Cell::Lock(octave));
            }
            (Param::Velocity, Value::Single(x)) => l.velocity.set(s, Cell::Lock(x)),
            (Param::Length, Value::Single(x)) => l.gate.set(s, Cell::Lock(x)),
            (Param::Drum, Value::Single(x)) => l.drum.set(s, Cell::Lock(x)),
            (Param::Ratchet, Value::Single(x)) => {
                l.ratchet.set(s, Cell::Lock(x));
                l.ratchet_vel.set(s, Cell::Lock(ramps.0));
                l.ratchet_pitch.set(s, Cell::Lock(ramps.1));
            }
            (Param::Cc, Value::Cc { cc, value }) => {
                let Some(lane) = l.cc_lane_mut(cc) else {
                    return self.err("all 8 CC lanes of this loop are taken");
                };
                match mode {
                    CcMode::Lock => lane.set(s, Cell::Lock(value)),
                    CcMode::Latch => lane.set(s, Cell::Latch(value)),
                    CcMode::Constant => lane.default = value,
                }
            }
            _ => return,
        }
        self.dirty = true;
    }

    fn clear_step(&mut self, s: usize) {
        let cc = match self.presets.current(Param::Cc) {
            Some(Value::Cc { cc, .. }) => Some(cc),
            _ => None,
        };
        let event = self.selected_event();
        let param = self.param;
        let Some(l) = self.edited_loop_mut() else { return };
        match param {
            Param::On => l.on.set(s, Cell::Empty),
            Param::Pitch => {
                l.degree.set(s, Cell::Empty);
                l.octave.set(s, Cell::Empty);
            }
            Param::Velocity => l.velocity.set(s, Cell::Empty),
            Param::Length => l.gate.set(s, Cell::Empty),
            Param::Drum => l.drum.set(s, Cell::Empty),
            Param::Cc => {
                if let Some(lane) = cc.and_then(|c| l.ccs.iter_mut().find(|x| x.cc == c)) {
                    lane.lane.set(s, Cell::Empty);
                }
            }
            // Only the selected event goes; others on the step stay.
            Param::Event => {
                if let Some(evs) = l.events.get_mut(s) {
                    evs.retain(|x| Some(*x) != event);
                }
            }
            Param::Ratchet => {
                for lane in [&mut l.ratchet, &mut l.ratchet_vel, &mut l.ratchet_pitch] {
                    lane.set(s, Cell::Empty);
                }
            }
        }
        self.dirty = true;
    }

    // ---------------------------------------------------------------- controller

    /// Encoders set step values directly in step mode; transport and tempo work everywhere.
    pub fn control(&mut self, c: Control, now: u64, out: &mut impl FnMut(u64, Event), fb: &mut impl FnMut(Feedback)) {
        match c {
            Control::Transport { which: Transport::StartStop, pressed: true } | Control::Footswitch { index: 0, pressed: true } => {
                if self.seq.is_running() {
                    self.seq.pause(now, out)
                } else {
                    self.seq.play(now, out)
                }
                fb(Feedback::TransportLed { which: Transport::StartStop, on: self.seq.is_running() });
            }
            Control::Tempo { delta } => {
                let bpm = (self.project.tempo_milli as i32 + 500) / 1000 + delta as i32;
                self.project.tempo_milli = bpm.clamp(20, 300) as u32 * 1000;
                self.seq.set_tempo(self.project.tempo_milli);
                fb(Feedback::Tempo { bpm: (self.project.tempo_milli / 1000) as u16 });
                self.dirty = true;
            }
            Control::EncoderTurn { index, delta } if self.stepping() && (index as usize) < STEPS => {
                self.turn(index as usize, delta as i16);
                fb(Feedback::Ring { index, value: self.ring(index as usize) });
                fb(Feedback::EncoderLed { index, on: self.step_on(index as usize) });
            }
            Control::EncoderPush { index, pressed: true } if self.stepping() && (index as usize) < STEPS => {
                let s = index as usize;
                let on = self.step_on(s);
                if let Some(l) = self.edited_loop_mut() {
                    l.on.set(s, Cell::Lock(!on as i16));
                    self.dirty = true;
                }
                fb(Feedback::EncoderLed { index, on: self.step_on(s) });
            }
            _ => {}
        }
    }

    fn turn(&mut self, s: usize, delta: i16) {
        let (param, mode) = (self.param, CcMode::from_index(self.presets.dim(Dim::CcMode)));
        let cc = match self.presets.current(Param::Cc) {
            Some(Value::Cc { cc, .. }) => Some(cc),
            _ => None,
        };
        let n = self.edited_pattern().map_or(12, |p| p.home.len()) as i16;
        let Some(l) = self.edited_loop_mut() else { return };
        match param {
            Param::On => l.on.set(s, Cell::Lock(if delta > 0 { 1 } else { 0 })),
            Param::Pitch => {
                // Degrees count on into the next octave past the scale's top degree.
                let total = l.octave.value(s) * n + (l.degree.value(s) - 1) + delta;
                let total = total.clamp(ENC_OCTAVE_MIN * n, ENC_OCTAVE_MAX * n + n - 1);
                l.degree.set(s, Cell::Lock(total.rem_euclid(n) + 1));
                l.octave.set(s, Cell::Lock(total.div_euclid(n)));
            }
            Param::Velocity => l.velocity.set(s, Cell::Lock((l.velocity.value(s) + delta).clamp(1, 127))),
            Param::Length => l.gate.set(s, Cell::Lock((l.gate.value(s) + delta).clamp(1, crate::model::MAX_GATE_TICKS))),
            Param::Drum => {
                let v = l.drum.value(s);
                let base = if v < 0 { 36 } else { v };
                l.drum.set(s, Cell::Lock((base + delta).clamp(0, 127)));
            }
            Param::Cc => {
                let Some(cc) = cc else { return };
                let Some(lane) = l.cc_lane_mut(cc) else { return };
                match mode {
                    CcMode::Constant => lane.default = (lane.default + delta).clamp(0, 127),
                    CcMode::Lock => lane.set(s, Cell::Lock((lane.value(s) + delta).clamp(0, 127))),
                    CcMode::Latch => lane.set(s, Cell::Latch((lane.value(s) + delta).clamp(0, 127))),
                }
            }
            Param::Event => return,
            Param::Ratchet => l.ratchet.set(s, Cell::Lock((l.ratchet.value(s) + delta).clamp(1, MAX_HITS))),
        }
        self.dirty = true;
    }

    fn step_on(&self, s: usize) -> bool {
        self.edited_pattern().and_then(|p| p.loops.get(self.loop_sel)).is_some_and(|l| l.on.value(s) != 0)
    }

    /// Ring position 0..127 for the current parameter's value of a step.
    fn ring(&self, s: usize) -> u8 {
        let Some(p) = self.edited_pattern() else { return 0 };
        let Some(l) = p.loops.get(self.loop_sel) else { return 0 };
        let v = match self.param {
            Param::On => l.on.value(s) * 127,
            Param::Pitch => p.home.note(l.degree.value(s), l.octave.value(s)) as i16,
            Param::Velocity => l.velocity.value(s),
            Param::Length => l.gate.value(s) * 127 / crate::model::MAX_GATE_TICKS,
            Param::Drum => l.drum.value(s),
            Param::Cc => match self.presets.current(Param::Cc) {
                Some(Value::Cc { cc, .. }) => l.cc_lane(cc).map_or(0, |x| x.value(s)),
                _ => 0,
            },
            Param::Event => l.events_at(s).len() as i16 * 127 / MAX_EVENTS as i16,
            Param::Ratchet => l.ratchet.value(s) * 127 / MAX_HITS,
        };
        v.clamp(0, 127) as u8
    }

    /// Sends rings and step lights for step mode, or dark rings elsewhere.
    pub fn refresh(&self, fb: &mut impl FnMut(Feedback)) {
        let step = self.stepping();
        for i in 0..ENCODERS.min(STEPS) {
            fb(Feedback::Ring { index: i as u8, value: if step { self.ring(i) } else { 0 } });
            fb(Feedback::EncoderLed { index: i as u8, on: step && self.step_on(i) });
        }
        fb(Feedback::TransportLed { which: Transport::StartStop, on: self.seq.is_running() });
        fb(Feedback::Tempo { bpm: ((self.project.tempo_milli + 500) / 1000) as u16 });
    }

    // ---------------------------------------------------------------- drawing

    pub fn render(&self, now: u64, sc: &mut Screen) {
        sc.clear();
        self.header(sc);
        match self.view {
            View::Home => self.draw_home(sc),
            View::Manager(k) => self.draw_manager(k, sc),
            View::Library(k) => self.draw_library(k, sc),
            View::Loops => self.draw_loops(sc),
            View::Step => self.draw_step(now, sc),
            View::Group => self.draw_group(now, sc),
            View::Mods => self.draw_mods(sc),
            View::Chain | View::Song => self.draw_list(sc),
            View::Routing => self.draw_routing(sc),
            View::Rigs => self.draw_rigs(sc),
        }
        if !self.blockers.is_empty() {
            let y0 = 21usize.saturating_sub(self.blockers.len().min(8) + 1);
            sc.text(2, y0, &format!("{:<60}", "Blocked by (clear these first):"), WHITE | BRIGHT, RED);
            for (i, b) in self.blockers.iter().take(8).enumerate() {
                sc.text(2, y0 + 1 + i, &format!(" {b:<59}"), WHITE | BRIGHT, RED);
            }
        }
        if let Some(e) = &self.entry {
            let label = match e.purpose {
                Purpose::Name { kind, at, how } => format!(
                    "{} {} {at}",
                    match how {
                        NameHow::New => "new",
                        NameHow::Rename => "rename",
                        NameHow::Paste => "paste as",
                    },
                    kind.name()
                ),
                Purpose::LoopName { group: None } => "new loop".into(),
                Purpose::LoopName { group: Some(_) } => "new voice".into(),
                Purpose::GroupName => "new group".into(),
                Purpose::Choke => "choke group 1..9, - for none".into(),
                Purpose::InstrumentName { rename: false } => "new instrument".into(),
                Purpose::InstrumentName { rename: true } => "rename instrument (loops follow)".into(),
                Purpose::InstrumentPort => "port (part of its name)".into(),
                Purpose::InstrumentChannel => "MIDI channel 1..16".into(),
                Purpose::RigName => "store rig as".into(),
                Purpose::LoopLength => "loop length".into(),
                Purpose::PatternLength => "pattern length".into(),
                Purpose::PatternSwing => format!("pattern swing {SWING_MIN}..{SWING_MAX}"),
                Purpose::LoopSwing => format!("loop swing {SWING_MIN}..{SWING_MAX}, - follows pattern"),
                Purpose::ModRate => "rate: beats (4, 0.25) or Hz (2hz)".into(),
                Purpose::ModDepth => "depth -1..1".into(),
                Purpose::ModOffset => "offset -1..1".into(),
                Purpose::Tempo => "tempo BPM".into(),
                Purpose::Value(p) => format!("{} value", p.label()),
            };
            sc.text(0, MSG_ROW, &format!("{:<W$}", format!(" {label}: {}_   (Return ok, Esc cancel)", e.text)), BLACK, YELLOW);
        } else if !self.message.is_empty() {
            sc.text(1, MSG_ROW, &self.message, if self.message_err { RED | BRIGHT } else { GREEN | BRIGHT }, BLACK);
        }
        self.fkeys(sc);
    }

    fn header(&self, sc: &mut Screen) {
        let title = match self.view {
            View::Home => "HOME".to_string(),
            View::Manager(k) => format!("{} MANAGER", k.name().to_uppercase()),
            View::Library(k) => format!("LIBRARY > {}", k.name()),
            View::Loops => "PATTERN LOOPS".into(),
            View::Step => "STEP EDITOR".into(),
            View::Group => "GROUP".into(),
            View::Mods => "MODULATORS".into(),
            View::Chain => "CHAIN".into(),
            View::Song => "SONG".into(),
            View::Routing => "ROUTING".into(),
            View::Rigs => "LIBRARY > rig".into(),
        };
        sc.text(0, 0, &format!(" {title:<26}"), BLACK, CYAN);
        let pl = self.seq.playlist();
        let pos = self.seq.position();
        let at = pl.get(pos).map(|r| r.to_string()).unwrap_or("-".into());
        let src = match self.seq.source() {
            Source::Song(_) => "song",
            Source::Pattern(_) => "pattern",
        };
        let t = format!(
            "{} {:>5.1} BPM  {src} {}/{} {at:<6} step {:>2}  cue {}",
            if self.seq.is_running() { "PLAY " } else { "PAUSE" },
            self.project.tempo_milli as f64 / 1000.0,
            pos + 1,
            pl.len(),
            self.seq.pattern_step() + 1,
            self.seq.cue() + 1
        );
        sc.text(27, 0, &format!("{t:<w$}", w = W - 27), if self.seq.is_running() { GREEN | BRIGHT } else { WHITE }, BLACK);
        sc.text(0, 1, &"-".repeat(W), BLACK | BRIGHT, BLACK);
    }

    fn fkeys(&self, sc: &mut Screen) {
        let labels: [&str; 12] = match self.view {
            View::Home => ["Patt", "Chan", "Song", "Rout", "Tmpo", "", "", "", "", "", "", ""],
            View::Manager(k) => {
                let filled = self.project.name_of(k, self.cursor[kind_index(k)]).is_some();
                [if filled { "Name" } else { "New" }, "Copy", "Pste", "Appd", "Focs", "Lib+", "Lib>", "", "+Pg", "-Pg", "", ""]
            }
            View::Library(_) => ["", "", "", "", "", "", "Open", "", "", "", "", ""],
            View::Loops => ["Add", "Del", "LLen", "Dest", "PLen", "Mod", "LSwg", "PSwg", "Grp+", "Chok", "Grp", ""],
            View::Step => ["On", "Ptch", "Vel", "Len", "Drum", "CC", "Evt", "Rtch", "", "", "", ""],
            View::Group => ["On", "Ptch", "Vel", "Len", "Drum", "CC", "Evt", "Rtch", "Voic", "", "", ""],
            View::Routing => ["Add", "Del", "Name", "Port", "PTyp", "Chan", "Rig+", "Rig>", "", "", "", ""],
            View::Rigs => [""; 12],
            View::Mods => ["On", "Shap", "Rate", "Dpth", "Offs", "Rtrg", "Rsd", "", "", "", "", ""],
            View::Song => ["Root", "Scal", "", "", "", "", "", "", "", "", "", ""],
            View::Chain => [""; 12],
        };
        for (i, l) in labels.iter().enumerate() {
            let x = i * 6;
            let on = self.stepping() && i == self.param.index();
            // "1Patt " for F1..F9, "10-Pg " for F10..F12: number, label, one space.
            let num = (i + 1).to_string();
            let l: String = l.chars().take(5 - num.len()).collect();
            sc.text(x, FKEY_ROW, &num, CYAN | BRIGHT, BLACK);
            sc.text(x + num.len(), FKEY_ROW, &format!("{l:<w$}", w = 5 - num.len()), if on { BLACK } else { WHITE }, if on { CYAN } else { BLACK });
        }
        let hint = match self.view {
            View::Home => "Esc up",
            View::Step | View::Group => "Tab view",
            View::Loops | View::Manager(_) => "^ edit",
            View::Chain | View::Song => "Del remove",
            View::Rigs => "Ret open",
            _ => "Esc back",
        };
        sc.text(W - 10, FKEY_ROW, hint, BLACK | BRIGHT, BLACK);
    }

    fn draw_home(&self, sc: &mut Screen) {
        let p = &self.project;
        let f = p.focus;
        let nm = |k: Kind, r: SlotRef| p.name_of(k, r).unwrap_or("(empty)").to_string();
        sc.text(2, 3, "Mode: compose", WHITE, BLACK);
        sc.text(2, 4, &format!("Tempo: {:.1} BPM", p.tempo_milli as f64 / 1000.0), WHITE, BLACK);
        sc.text(2, 5, &format!("Playing scale: {}", p.playing_scale().label()), WHITE, BLACK);
        sc.text(2, 7, "Focus", YELLOW | BRIGHT, BLACK);
        sc.text(4, 8, &format!("song    {:<6} {}", f.song, nm(Kind::Song, f.song)), WHITE, BLACK);
        sc.text(4, 9, &format!("chain   {:<6} {}", f.chain, nm(Kind::Chain, f.chain)), WHITE, BLACK);
        sc.text(4, 10, &format!("pattern {:<6} {}", f.pattern, nm(Kind::Pattern, f.pattern)), WHITE, BLACK);
        sc.text(2, 12, "Song sequence", YELLOW | BRIGHT, BLACK);
        for (i, r) in p.setlist.iter().take(MSG_ROW - 13).enumerate() {
            sc.text(4, 13 + i, &format!("{:>2}. {:<6} {}", i + 1, r, nm(Kind::Song, *r)), WHITE, BLACK);
        }
    }

    fn draw_manager(&self, k: Kind, sc: &mut Screen) {
        let at = self.cursor[kind_index(k)];
        let p = &self.project;
        let focus = match k {
            Kind::Pattern => p.focus.pattern,
            Kind::Chain => p.focus.chain,
            Kind::Song => p.focus.song,
        };
        sc.text(
            1,
            2,
            &format!(
                "page {}/{} {:<9}  cursor {} {}   focus {} {}",
                at.page + 1,
                p.page_count(k),
                p.page_name(k, at.page as usize),
                at,
                p.name_of(k, at).unwrap_or(""),
                focus,
                p.name_of(k, focus).unwrap_or("")
            ),
            WHITE,
            BLACK,
        );
        for slot in 0..SLOTS as u8 {
            let r = SlotRef { page: at.page, slot };
            let (x, y) = ((slot % 8) as usize * 10, 4 + (slot / 8) as usize * 2);
            let name = p.name_of(k, r);
            let (fg, bg) = if r == at {
                (BLACK, if name.is_some() { WHITE } else { BLUE })
            } else if r == focus {
                (YELLOW | BRIGHT, BLACK)
            } else if name.is_some() {
                (WHITE, BLACK)
            } else {
                (BLACK | BRIGHT, BLACK)
            };
            let tag = format!("{}{}", (b'a' + slot / 8) as char, slot % 8 + 1);
            sc.text(x, y, &format!("{:<9}", format!("{tag}{}", if r == focus { " *" } else { "" })), fg, bg);
            sc.text(x, y + 1, &format!("{:<9}", name.unwrap_or(".")), fg, bg);
        }
        if let Some(c) = &self.clip {
            sc.text(1, MSG_ROW - 1, &format!("clipboard: {} {}", c.kind().name(), c.name()), BLACK | BRIGHT, BLACK);
        }
    }

    fn draw_library(&self, k: Kind, sc: &mut Screen) {
        let rows = self.library.rows(k);
        let into = self.cursor[kind_index(k)];
        sc.text(1, 2, &format!("open a {} into {}   (Up/Down, Return)", k.name(), into), WHITE, BLACK);
        if rows.is_empty() {
            sc.text(2, 4, "library is empty: F6 in a manager stores an element", BLACK | BRIGHT, BLACK);
        }
        let (first, shown) = page(self.list_sel, 3);
        for (i, r) in rows.iter().enumerate().skip(first).take(shown) {
            let sel = i == self.list_sel;
            let fg = if sel { BLACK } else if r.pick.is_some() { WHITE | BRIGHT } else { BLACK | BRIGHT };
            let line = format!("{}{}", "  ".repeat(r.depth), r.label);
            sc.text(2, 3 + i - first, &format!("{line:<60}"), fg, if sel { WHITE } else { BLACK });
        }
    }

    fn draw_loops(&self, sc: &mut Screen) {
        let Some(p) = self.edited_pattern() else { return };
        sc.text(
            1,
            2,
            &format!("pattern {} {}   length {}   swing {}   home scale {}", self.edit, p.name, p.length, p.swing, p.home.label()),
            WHITE,
            BLACK,
        );
        let rows = p.rows();
        if rows.is_empty() {
            sc.text(2, 4, "no loops: F1 adds a loop, F9 a group", BLACK | BRIGHT, BLACK);
        }
        let loop_line = |l: &Loop, indent: &str| {
            let used = (0..STEPS).filter(|s| l.on.value(*s) != 0).count();
            format!(
                "{indent}{:<9}  dest {:<9} len {:>2}  {:>2} on  {} cc  {} mods  swing {}{}",
                l.name,
                l.dest,
                l.length,
                used,
                l.ccs.len(),
                l.mods.len(),
                l.swing.map_or("pat".into(), |s| s.to_string()),
                l.choke.map_or(String::new(), |c| format!("  choke {c}"))
            )
        };
        let (first, shown) = page(self.loop_row, 4);
        for (r, row) in rows.iter().enumerate().skip(first).take(shown) {
            let sel = r == self.loop_row;
            let line = match row {
                LoopRow::Loop(i) => loop_line(&p.loops[*i], " "),
                LoopRow::Voice(i) => loop_line(&p.loops[*i], "   "),
                LoopRow::Group(g) => format!(" [{}]  group of {} voices", p.groups[*g].name, p.voices(*g).count()),
            };
            let fg = if sel { BLACK } else if matches!(row, LoopRow::Group(_)) { YELLOW | BRIGHT } else { WHITE };
            sc.text(1, 4 + r - first, &format!("{line:<w$}", w = W - 2), fg, if sel { WHITE } else { BLACK });
        }
    }

    /// Every voice of the group on one row: name, then 32 steps of 2 characters, grouped in
    /// fours. The selected voice is highlighted; editing works on it as in step mode.
    fn draw_group(&self, now: u64, sc: &mut Screen) {
        let Some(p) = self.edited_pattern() else { return };
        let Some(g) = self.edited_group() else { return };
        let voices = self.group_voices();
        sc.text(1, 2, &format!("group {} : {} voices   pattern {} len {}", p.groups[g as usize].name, voices.len(), p.name, p.length), WHITE, BLACK);
        let col = |s: usize| 9 + s * 2 + s / 4;
        for s in (0..STEPS).step_by(4) {
            sc.text(col(s), 3, &(s + 1).to_string(), BLACK | BRIGHT, BLACK);
        }
        let playing_here = self.seq.is_running() && self.seq.current_pattern() == Some(self.edit);
        let sel_row = voices.iter().position(|v| *v == self.loop_sel).unwrap_or(0);
        let (first, shown) = page(sel_row, 4);
        for (r, v) in voices.iter().enumerate().skip(first).take(shown) {
            let l = &p.loops[*v];
            let y = 4 + r - first;
            let sel = *v == self.loop_sel;
            sc.text(0, y, &format!("{:<8}", l.name.chars().take(8).collect::<String>()), if sel { BLACK } else { WHITE }, if sel { WHITE } else { BLACK });
            let head = playing_here.then(|| (self.seq.pattern_step() % l.length.max(1) as u64) as usize);
            for s in 0..STEPS {
                let inside = s < l.length as usize;
                let on = l.on.value(s) != 0;
                let bg = if head == Some(s) { BLUE } else { BLACK };
                if self.param == Param::On {
                    // One solid cell per step that is on, a gap after it, so steps stay apart.
                    let (t, fg, cbg) = if on { (" ", WHITE, if inside { GREEN } else { WHITE }) } else { (".", if inside { WHITE } else { BLACK | BRIGHT }, bg) };
                    sc.text(col(s), y, t, fg, cbg);
                    sc.text(col(s) + 1, y, " ", WHITE, bg);
                } else {
                    let (text, set) = self.step_text(l, s);
                    let t = if text.chars().count() <= 2 { text } else if set { "**".into() } else { "..".into() };
                    let fg = if !inside { BLACK | BRIGHT } else if set { WHITE | BRIGHT } else { CYAN };
                    sc.text(col(s), y, &format!("{t:<2}"), fg, bg);
                }
            }
        }
        self.draw_selection(now, sc);
    }

    fn draw_routing(&self, sc: &mut Screen) {
        sc.text(1, 2, "project instruments: loops send to them by name", WHITE, BLACK);
        sc.text(2, 4, &format!("{:<10} {:<24} {:>3}  {}", "name", "port", "ch", "connected to"), YELLOW | BRIGHT, BLACK);
        if self.project.instruments.is_empty() {
            sc.text(2, 5, "no instruments: F1 adds one, F8 opens a rig", BLACK | BRIGHT, BLACK);
        }
        let (first, shown) = page(self.list_sel, 5);
        for (i, inst) in self.project.instruments.iter().enumerate().skip(first).take(shown) {
            let sel = i == self.list_sel;
            let found = resolve(&self.ports, &inst.port);
            let mut line = format!("{:<10} {:<24} {:>3}  {}", inst.name, inst.port, inst.channel, found.map_or("missing", String::as_str));
            if !inst.drums.is_empty() {
                line += &format!("  ({} drums)", inst.drums.len());
            }
            let fg = if sel { BLACK } else if found.is_some() { WHITE } else { RED | BRIGHT };
            sc.text(2, 5 + i - first, &format!("{line:<w$}", w = W - 4), fg, if sel { WHITE } else { BLACK });
        }
    }

    fn draw_rigs(&self, sc: &mut Screen) {
        let rigs = self.library.rigs();
        sc.text(1, 2, "open a rig: it replaces the project's instruments", WHITE, BLACK);
        if rigs.is_empty() {
            sc.text(2, 4, "no rigs stored: F7 on the routing screen stores one", BLACK | BRIGHT, BLACK);
        }
        let (first, shown) = page(self.list_sel, 4);
        for (i, (_, name)) in rigs.iter().enumerate().skip(first).take(shown) {
            let sel = i == self.list_sel;
            sc.text(2, 4 + i - first, &format!(" {name:<20}"), if sel { BLACK } else { WHITE }, if sel { WHITE } else { BLACK });
        }
    }

    fn draw_list(&self, sc: &mut Screen) {
        let (title, entries, kind): (String, Vec<SlotRef>, Kind) = match self.view {
            View::Chain => match self.project.chains.get(self.edit) {
                Some(c) => (format!("chain {} {}", self.edit, c.name), c.entries.clone(), Kind::Pattern),
                None => return,
            },
            _ => match self.project.songs.get(self.edit) {
                Some(s) => (format!("song {} {}   scale {}", self.edit, s.name, s.scale.label()), s.entries.clone(), Kind::Chain),
                None => return,
            },
        };
        sc.text(1, 2, &title, WHITE, BLACK);
        if entries.is_empty() {
            sc.text(2, 4, &format!("empty: F4 in the {} manager appends", kind.name()), BLACK | BRIGHT, BLACK);
        }
        let (first, shown) = page(self.list_sel, 4);
        for (i, r) in entries.iter().enumerate().skip(first).take(shown) {
            let sel = i == self.list_sel;
            let name = self.project.name_of(kind, *r).unwrap_or("(missing)");
            let line = format!(" {:>2}. {:<6} {}", i + 1, r, name);
            sc.text(1, 4 + i - first, &format!("{line:<50}"), if sel { BLACK } else { WHITE }, if sel { WHITE } else { BLACK });
        }
    }

    fn step_text(&self, l: &Loop, s: usize) -> (String, bool) {
        let set = |c: Cell| c != Cell::Empty;
        match self.param {
            Param::On => ((if l.on.value(s) != 0 { "" } else { "." }).into(), set(l.on.cell(s))),
            Param::Pitch => {
                let (d, o) = (l.degree.value(s), l.octave.value(s));
                (format!("{d}{}", Dim::Octave.mark(o)), set(l.degree.cell(s)) || set(l.octave.cell(s)))
            }
            Param::Velocity => (l.velocity.value(s).to_string(), set(l.velocity.cell(s))),
            Param::Length => (l.gate.value(s).to_string(), set(l.gate.cell(s))),
            Param::Drum => {
                let v = l.drum.value(s);
                let named = self.project.drums(&l.dest).iter().find(|d| d.note as i16 == v);
                let t = match named {
                    Some(d) => d.name.clone(),
                    None if v < 0 => "-".into(),
                    None => note_name(v as i32),
                };
                (t, set(l.drum.cell(s)))
            }
            Param::Cc => match self.presets.current(Param::Cc) {
                Some(Value::Cc { cc, .. }) => match l.cc_lane(cc) {
                    Some(lane) => match lane.cell(s) {
                        Cell::Lock(v) => (format!("{v}"), true),
                        Cell::Latch(v) => (format!("{v}>"), true),
                        Cell::Empty => (format!("{}", lane.default), false),
                    },
                    None => ("".into(), false),
                },
                _ => ("".into(), false),
            },
            Param::Event => match l.events_at(s) {
                [] => (".".into(), false),
                [e] => (e.label(), true),
                many => (format!("{} ev", many.len()), true),
            },
            Param::Ratchet => {
                let marks = Dim::VelRamp.mark(l.ratchet_vel.value(s)) + &Dim::PitchRamp.mark(l.ratchet_pitch.value(s));
                (format!("x{}{marks}", l.ratchet.value(s)), set(l.ratchet.cell(s)))
            }
        }
    }

    fn draw_step(&self, now: u64, sc: &mut Screen) {
        let Some(p) = self.edited_pattern() else { return };
        let Some(l) = p.loops.get(self.loop_sel) else { return };
        let playing_here = self.seq.is_running() && self.seq.current_pattern() == Some(self.edit);
        let head = playing_here.then(|| (self.seq.pattern_step() % l.length.max(1) as u64) as usize);
        sc.text(
            1,
            2,
            &format!("loop {} -> {}  len {}  | pattern {} len {}  home {}", l.name, l.dest, l.length, p.name, p.length, p.home.label()),
            WHITE,
            BLACK,
        );
        let dims: Vec<String> = self.param.dims().iter().map(|d| d.label(self.presets.dim(*d))).collect();
        sc.text(1, 3, &dims.join("   "), YELLOW, BLACK);
        let (cols, w) = if self.wide { (16, 5) } else { (8, 10) };
        for s in 0..STEPS {
            let (r, c) = (s / cols, s % cols);
            let (x, y) = (c * w, 4 + r * if self.wide { 3 } else { 4 });
            let (text, set) = self.step_text(l, s);
            let inside = s < l.length as usize;
            let on = l.on.value(s) != 0;
            let bg = if head == Some(s) { BLUE } else { BLACK };
            let num_fg = if !inside { BLACK | BRIGHT } else if on { GREEN | BRIGHT } else { WHITE };
            let val_fg = if !inside { BLACK | BRIGHT } else if set { WHITE | BRIGHT } else { CYAN };
            sc.text(x, y, &format!("{:<w$}", format!("{:>2}", s + 1), w = w - 1), num_fg, bg);
            let t: String = text.chars().take(w - 1).collect();
            // A step that is on shows as a solid bar across its field.
            let bar = self.param == Param::On && on;
            let val_bg = if bar { if inside { GREEN } else { WHITE } } else { bg };
            sc.text(x, y + 1, &format!("{t:<w$}", w = w - 1), val_fg, val_bg);
        }
        self.draw_selection(now, sc);
    }

    /// Selection line: what each F-key's parameter writes right now (and in a group, the
    /// selected voice under F9), plus the open drawer.
    fn draw_selection(&self, now: u64, sc: &mut Screen) {
        for (i, prm) in Param::ALL.iter().enumerate() {
            let mut t = if *prm == Param::On { "tggl".into() } else { self.choice_label(*prm, self.presets.selected[i]) };
            for d in prm.dims() {
                t += &d.mark(self.presets.dim(*d));
            }
            let cur = *prm == self.param;
            sc.text(i * 6, SEL_ROW, &format!("{:<6}", t.chars().take(5).collect::<String>()), if cur { YELLOW | BRIGHT } else { WHITE }, BLACK);
        }
        if self.view == View::Group {
            let name = self.edited_loop().map_or("", |l| l.name.as_str());
            sc.text(8 * 6, SEL_ROW, &format!("{:<6}", name.chars().take(5).collect::<String>()), WHITE, BLACK);
        }
        if now < self.drawer_until {
            if self.voice_drawer {
                self.draw_voice_drawer(sc);
            } else {
                self.draw_drawer(sc);
            }
        }
    }

    fn draw_voice_drawer(&self, sc: &mut Screen) {
        let Some(p) = self.edited_pattern() else { return };
        let voices = self.group_voices();
        let shown = voices.len().min(MSG_ROW - 5);
        let sel = voices.iter().position(|v| *v == self.loop_sel).unwrap_or(0);
        let first = (sel + 1).saturating_sub(shown);
        let (x, top) = (8 * 6, MSG_ROW - shown);
        sc.text(x, top - 1, &format!(" {:<10}", "voice"), BLACK, CYAN);
        for (row, i) in (first..first + shown).enumerate() {
            let s = i == sel;
            sc.text(x, top + row, &format!(" {:<10}", p.loops[voices[i]].name), if s { BLACK } else { WHITE | BRIGHT }, if s { YELLOW } else { BLUE });
        }
    }

    /// The current parameter's presets, unfolding upward from the selection line, under one
    /// heading line per additional dimension.
    fn draw_drawer(&self, sc: &mut Screen) {
        let prm = self.param;
        let n = self.choices(prm);
        let x = (prm.index() * 6).min(W - 12);
        let heads: Vec<String> = match prm.dims() {
            [] => vec![prm.label().to_string()],
            ds => ds.iter().map(|d| d.label(self.presets.dim(*d))).collect(),
        };
        let shown = n.min(MSG_ROW - 4 - heads.len());
        let sel = self.presets.selected[prm.index()].min(n.saturating_sub(1));
        let first = (sel + 1).saturating_sub(shown);
        let top = MSG_ROW - shown;
        for (k, h) in heads.iter().enumerate() {
            let y = top - heads.len() + k;
            if y > 3 {
                sc.text(x, y, &format!(" {h:<10}"), BLACK, CYAN);
            }
        }
        for (row, i) in (first..first + shown).enumerate() {
            let t = self.choice_label(prm, i);
            let s = i == sel;
            sc.text(x, top + row, &format!(" {t:<10}"), if s { BLACK } else { WHITE | BRIGHT }, if s { YELLOW } else { BLUE });
        }
        if prm == Param::On {
            sc.text(x, MSG_ROW - 1, &format!(" {:<10}", "toggle"), BLACK, YELLOW);
        } else if n == 0 {
            let none = if prm == Param::Event { "(no mods)" } else { "(none)" };
            sc.text(x, MSG_ROW - 1, &format!(" {none:<10}"), WHITE, BLUE);
        }
    }

    fn draw_mods(&self, sc: &mut Screen) {
        let Some(l) = self.edited_loop() else { return };
        sc.text(1, 2, &format!("loop {} modulators   (Up/Down select a lane, F1 adds or removes)", l.name), WHITE, BLACK);
        sc.text(2, 4, &format!("{:<7} {:<8} {:>7} {:>6} {:>6}  {:<6} {}", "lane", "shape", "rate", "depth", "offset", "retrig", "seed"), YELLOW | BRIGHT, BLACK);
        for (i, t) in l.targets().iter().enumerate() {
            let sel = i == self.list_sel;
            let line = match l.mod_index(*t).map(|k| &l.mods[k]) {
                Some(m) => format!(
                    "{:<7} {:<8} {:>7} {:>6.2} {:>6.2}  {:<6} {:08x}",
                    t.label(),
                    m.shape.name(),
                    m.rate.label(),
                    m.depth as f32 / 100.0,
                    m.offset as f32 / 100.0,
                    m.retrigger.name(),
                    m.seed
                ),
                None => format!("{:<7} -", t.label()),
            };
            sc.text(2, 5 + i, &format!("{line:<70}"), if sel { BLACK } else { WHITE }, if sel { WHITE } else { BLACK });
        }
    }
}
