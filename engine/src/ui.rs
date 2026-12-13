//! The application: project, presets, library and playback, driven by keys and the controller,
//! drawn as a text screen. Pure logic plus rendering: no I/O; files to write are handed out.

use crate::control::{Control, Feedback, Transport, ENCODERS};
use crate::keys::{self, KeyEvent, KeyKind};
use crate::library::{self, Library, Row, Template};
use crate::model::{
    clip_name, hash32, next_name, note_name, Cell, Chain, DrumSound, Group, Instrument, Kind, Loop, LoopRow, Mark, Marker, Mod, Page,
    Euclid, Id, Pattern, Project, Rate, Retrigger, ScaleKind, Shape, SlotRef, Song, SysEvent, MAX_EVENTS, MAX_HITS, MAX_LOOPS, NAME_MAX,
    MAX_ROWS, NOTE_NAMES, SLOTS, STEPS, SWING_MAX, SWING_MIN, TEMPO_MAX, TEMPO_MIN,
};
use crate::ports::{resolve, stable_name};
use crate::presets::{self, value_label, CcMode, Dim, Param, Presets, Value, OCTAVE_MAX, OCTAVE_MIN};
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
/// The focused step's light on the controller blinks with this half period.
const BLINK_NS: u64 = 250_000_000;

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
    PageName { kind: Kind },
    LoopRename,
    /// The loop-wide note of a loop without a drum map: a degree, optionally an octave.
    LoopNote,
    InstrumentPort,
    InstrumentChannel,
    RigName,
    LoopLength,
    PatternLength,
    PatternSwing,
    ChainSwing,
    LoopSwing,
    ModRate,
    ModDepth,
    ModOffset,
    SongTempo,
    SongGrid,
    /// Block under the chain cursor: start step, offset from its grid line, pause after the
    /// block before it on its row.
    BlockStart,
    BlockOffset,
    BlockPause,
    /// The marker in the chain cursor's cell, moved to a step.
    MarkStep,
    Value(Param),
}

/// One field of a settings box (F12). Which fields a screen offers is declared in
/// `App::settings`; Return changes the field under the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Setting {
    Mode,
    /// Name of the element the screen edits.
    Name(Kind),
    Tempo,
    Root,
    Scale,
    ChainSwing,
    PatternLength,
    PatternSwing,
    HomeRoot,
    HomeScale,
    LoopName,
    Dest,
    LoopLength,
    LoopSwing,
    Group,
    Choke,
    Note,
    Mods,
    InstName,
    Port,
    PortTyped,
    Channel,
    Grid,
    BlockStart,
    BlockOffset,
    BlockSnapEnd,
    BlockPause,
    MarkStep,
}

impl Setting {
    fn label(self) -> &'static str {
        match self {
            Setting::Mode => "mode",
            Setting::Name(_) | Setting::LoopName | Setting::InstName => "name",
            Setting::Tempo => "tempo",
            Setting::Root => "root",
            Setting::Scale => "scale",
            Setting::ChainSwing | Setting::PatternSwing | Setting::LoopSwing => "swing",
            Setting::PatternLength | Setting::LoopLength => "length",
            Setting::HomeRoot => "home root",
            Setting::HomeScale => "home scale",
            Setting::Dest => "dest",
            Setting::Group => "group",
            Setting::Choke => "choke",
            Setting::Note => "note",
            Setting::Mods => "modulators",
            Setting::Port => "port",
            Setting::PortTyped => "port typed",
            Setting::Channel => "channel",
            Setting::Grid => "grid",
            Setting::BlockStart => "block start",
            Setting::BlockOffset => "grid offset",
            Setting::BlockSnapEnd => "snap end",
            Setting::BlockPause => "pause before",
            Setting::MarkStep => "marker",
        }
    }
}

/// Moves an entry of a song or chain list: F2 up, F3 down, F4 repeats it. Returns the
/// cursor's new place, or None if nothing moved.
fn move_entry<T: Copy>(v: &mut Vec<T>, i: usize, f: u8) -> Option<usize> {
    match f {
        2 if i > 0 && i < v.len() => {
            v.swap(i, i - 1);
            Some(i - 1)
        }
        3 if i + 1 < v.len() => {
            v.swap(i, i + 1);
            Some(i + 1)
        }
        4 if i < v.len() => {
            v.insert(i + 1, v[i]);
            Some(i + 1)
        }
        _ => None,
    }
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
    /// The element opened with `^` (pattern for the loop list and step mode, or chain, or song).
    edit: Id,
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
    /// The open settings box and its selected field.
    settings: Option<usize>,
    /// The step pad hit last in the editor: preset cycling and Home/End rewrite it.
    step_focus: Option<usize>,
    /// The manager cursor is on the page line above the grid.
    page_line: bool,
    /// The open add browser on the chain or song screen.
    browse: Option<Browse>,
    /// Euclid mode in the step editor (F8): the figure and the field the step keys set.
    euclid: Option<(Euclid, usize)>,
    /// Chain screen cursor: grid cell and row.
    chain_cell: usize,
    chain_row: usize,
}

/// F1 Add on the chain or song screen: pages and import folders first, then the elements of
/// one page.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Browse {
    /// The import folder entered; None for the top level.
    folder: Option<String>,
    /// The page entered; None while pages are listed.
    page: Option<usize>,
    sel: usize,
}

/// One row of the add browser.
#[derive(Clone, Debug, PartialEq, Eq)]
enum BrowseRow {
    Folder(String),
    Page(usize),
    Element(Id),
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
            edit: Id::NONE,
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
            settings: None,
            step_focus: None,
            page_line: false,
            browse: None,
            euclid: None,
            chain_cell: 0,
            chain_row: 0,
        };
        app.edit = app.project.focus.pattern;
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
        let tempo = self.project.tempo_milli().clamp(TEMPO_MIN, TEMPO_MAX);
        if tempo != self.seq.bpm_milli() {
            self.seq.set_tempo(tempo);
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
                // By grid cells of the chain that plays, from the cell's start.
                let g = self.seq.timeline().grid.max(1);
                let cur = self.seq.current_step();
                let base = self.seq.part().map_or(0, |p| p.start);
                let cell = base + (cur - base) / g * g;
                let to = if ev.code == keys::O_UMLAUT { cell.saturating_sub(by * g) } else { cell + by * g };
                self.seq.jump(to, now, out);
                return;
            }
            keys::DASH if ev.kind == KeyKind::Press => {
                self.place_cue();
                self.sync(now, out);
                return;
            }
            keys::DOT if ev.kind == KeyKind::Press => {
                self.seq.jump_to_cue(now, out);
                return;
            }
            keys::ESC => {
                if self.settings.take().is_some() {
                    return;
                }
                if self.browse.is_some() {
                    return self.browse_back();
                }
                if self.euclid.take().is_some() {
                    return self.ok("euclid discarded");
                }
                // In the editor Esc first closes the drawer and ends the step focus.
                if self.stepping() && (now < self.drawer_until || self.step_focus.is_some()) {
                    self.drawer_until = 0;
                    self.step_focus = None;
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
        if self.euclid.is_some() && self.stepping() {
            self.euclid_key(ev.code);
            self.sync(now, out);
            return;
        }
        if self.settings.is_some() || keys::fkey(ev.code) == Some(12) {
            self.settings_key(ev.code);
            self.sync(now, out);
            return;
        }
        if self.browse.is_some() {
            self.browse_key(ev.code);
            self.sync(now, out);
            return;
        }
        match self.view {
            View::Home => self.home_key(ev.code),
            View::Manager(k) => self.manager_key(k, ev.code),
            View::Library(k) => self.library_key(k, ev.code),
            View::Loops => self.loops_key(ev.code),
            View::Step | View::Group => self.step_key(ev.code, now),
            View::Mods => self.mods_key(ev.code, now),
            View::Chain => self.chain_key(ev.code),
            View::Song => self.list_key(ev.code),
            View::Routing => self.routing_key(ev.code),
            View::Rigs => self.rigs_key(ev.code),
        }
        if !self.stepping() {
            self.step_focus = None;
            self.euclid = None;
        }
        self.sync(now, out);
    }

    /// `-`: a cue marker into the playing chain, on the grid line of the cell that plays.
    fn place_cue(&mut self) {
        let Some(part) = self.seq.part().copied().filter(|p| p.chain != Id::NONE) else {
            return self.err("cue markers go into chains: play the song");
        };
        let g = self.seq.timeline().grid.max(1);
        let step = ((self.seq.current_step() - part.start) / g * g) as u32;
        let Some(chain) = self.project.chains.get_mut(part.chain) else { return };
        if chain.marks.contains(&Mark { step, kind: Marker::Cue }) {
            return self.ok("a cue marker is there already");
        }
        chain.marks.push(Mark { step, kind: Marker::Cue });
        self.dirty = true;
        let name = chain.name.clone();
        self.ok(format!("cue marker in chain {name} at cell {}", step as u64 / g + 1));
    }

    fn start_entry(&mut self, purpose: Purpose, text: String) {
        self.entry = Some(Entry { purpose, text });
    }

    fn entry_key(&mut self, code: u16, now: u64, out: &mut impl FnMut(u64, Event)) {
        let Some(entry) = self.entry.as_mut() else { return };
        let max = match entry.purpose {
            Purpose::Name { .. }
            | Purpose::LoopName { .. }
            | Purpose::LoopRename
            | Purpose::PageName { .. }
            | Purpose::GroupName
            | Purpose::InstrumentName { .. }
            | Purpose::RigName => NAME_MAX,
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
                let tempo = self.project.tempo_milli();
                let own = if how == NameHow::Rename { self.project.id_at(kind, at).unwrap_or(Id::NONE) } else { Id::NONE };
                let taken = self.project.name_taken(kind, &name, own);
                let pr = &mut self.project;
                match how {
                    NameHow::New => {
                        match kind {
                            Kind::Pattern => {
                                let length = pr.grid();
                                pr.patterns.insert(at, Pattern { length, ..Pattern::new(&name, scale) })
                            }
                            Kind::Chain => pr.chains.insert(at, Chain::new(&name)),
                            Kind::Song => pr.songs.insert(at, Song::new(&name, scale, tempo)),
                        };
                    }
                    NameHow::Rename => match kind {
                        Kind::Pattern => {
                            if let Some(p) = pr.patterns.at_mut(at) {
                                p.name = name.clone()
                            }
                        }
                        Kind::Chain => {
                            if let Some(p) = pr.chains.at_mut(at) {
                                p.name = name.clone()
                            }
                        }
                        Kind::Song => {
                            if let Some(p) = pr.songs.at_mut(at) {
                                p.name = name.clone()
                            }
                        }
                    },
                    NameHow::Paste => {
                        match self.clip.clone() {
                            Some(Clip::Pattern(mut p)) => {
                                p.name = name.clone();
                                pr.patterns.insert(at, p)
                            }
                            Some(Clip::Chain(mut c)) => {
                                c.name = name.clone();
                                pr.chains.insert(at, c)
                            }
                            Some(Clip::Song(mut s)) => {
                                s.name = name.clone();
                                pr.songs.insert(at, s)
                            }
                            None => Id::NONE,
                        };
                    }
                }
                self.dirty = true;
                if taken {
                    self.err(format!("name exists: another {} is called {name}", kind.name()));
                } else {
                    self.ok(format!("{} {name}", kind.name()));
                }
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
                let length = self.project.grid();
                let Some(p) = self.project.patterns.get_mut(self.edit) else { return };
                p.loops.push(Loop { group, length, ..Loop::new(&name, &dest) });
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
                p.groups.push(Group::new(&name));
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
            Purpose::PatternSwing | Purpose::LoopSwing | Purpose::ChainSwing => {
                let chain = e.purpose == Purpose::ChainSwing;
                let follow = !chain && (text.is_empty() || text == "-");
                let v = text.parse::<u8>().ok().filter(|v| (SWING_MIN..=SWING_MAX).contains(v));
                if v.is_none() && !follow {
                    let or = if chain { "" } else { ", or - to follow" };
                    return self.err(format!("swing {SWING_MIN}..{SWING_MAX}{or}"));
                }
                match e.purpose {
                    Purpose::LoopSwing => {
                        if let Some(l) = self.edited_loop_mut() {
                            l.swing = v;
                        }
                    }
                    Purpose::PatternSwing => {
                        if let Some(p) = self.project.patterns.get_mut(self.edit) {
                            p.swing = v;
                        }
                    }
                    _ => {
                        if let Some(c) = self.project.chains.get_mut(self.edit) {
                            c.swing = v.unwrap_or(SWING_MIN);
                        }
                    }
                }
                self.dirty = true;
            }
            Purpose::PageName { kind } => {
                let name = clip_name(&text);
                if name.is_empty() {
                    return self.err("name is empty");
                }
                let page = self.cursor[kind_index(kind)].page as usize;
                let p = match kind {
                    Kind::Pattern => self.project.patterns.pages.get_mut(page).map(|p| &mut p.name),
                    Kind::Chain => self.project.chains.pages.get_mut(page).map(|p| &mut p.name),
                    Kind::Song => self.project.songs.pages.get_mut(page).map(|p| &mut p.name),
                };
                if let Some(n) = p {
                    *n = name;
                    self.dirty = true;
                }
            }
            Purpose::LoopRename => {
                let name = clip_name(&text);
                if name.is_empty() {
                    return self.err("name is empty");
                }
                if let Some(l) = self.edited_loop_mut() {
                    l.name = name;
                    self.dirty = true;
                }
            }
            Purpose::LoopNote => {
                let degrees = self.edited_pattern().map_or(12, |p| p.home.len()) as i16;
                let mut it = text.split_whitespace().map(|x| x.parse::<i16>());
                let (d, o) = match (it.next(), it.next(), it.next()) {
                    (Some(Ok(d)), None, None) => (d, 0),
                    (Some(Ok(d)), Some(Ok(o)), None) => (d, o),
                    _ => (0, 0),
                };
                if !(1..=degrees).contains(&d) || !(OCTAVE_MIN..=OCTAVE_MAX).contains(&o) {
                    return self.err(format!("degree 1..{degrees}, then an octave {OCTAVE_MIN}..{OCTAVE_MAX} if wanted"));
                }
                if let Some(l) = self.edited_loop_mut() {
                    l.degree.default = d;
                    l.octave.default = o;
                    l.drum.default = -1;
                    self.dirty = true;
                }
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
            Purpose::SongGrid => match text.parse::<u8>() {
                Ok(n) if (1..=STEPS as u8).contains(&n) => {
                    if let Some(s) = self.project.songs.get_mut(self.edit) {
                        s.grid = n;
                        self.dirty = true;
                    }
                }
                _ => self.err(format!("grid 1..{STEPS} steps")),
            },
            Purpose::BlockStart | Purpose::BlockOffset | Purpose::BlockPause | Purpose::MarkStep => {
                let Ok(n) = text.parse::<u32>() else { return self.err("enter a number") };
                let g = self.cell_steps() as u32;
                let idx = self.cursor_block();
                let block = idx.and_then(|i| self.edited_chain().map(|c| c.blocks[i]));
                match (e.purpose, block) {
                    (Purpose::BlockStart, Some(_)) if n >= 1 => self.with_block(|b| b.start = n - 1),
                    (Purpose::BlockOffset, Some(_)) if n < g => self.with_block(|b| b.start = b.start / g * g + n),
                    (Purpose::BlockPause, Some(b)) => {
                        let from = self.block_before(b).unwrap_or(0) as u32;
                        self.with_block(|b| b.start = from + n);
                    }
                    (Purpose::MarkStep, _) if n >= 1 => {
                        let Some(i) = self.cursor_mark() else { return };
                        if let Some(c) = self.project.chains.get_mut(self.edit) {
                            c.marks[i].step = n - 1;
                            self.dirty = true;
                        }
                    }
                    (Purpose::BlockOffset, _) => self.err(format!("offset 0..{}", g - 1)),
                    _ => self.err("a step from 1"),
                }
                // The cursor follows the block it changed.
                if let Some(b) = idx.and_then(|i| self.edited_chain().and_then(|c| c.blocks.get(i).copied())) {
                    self.chain_cell = (b.start as u64 / self.cell_steps()) as usize;
                }
            }
            Purpose::SongTempo => match text.replace(',', ".").parse::<f64>() {
                Ok(b) if (20.0..=300.0).contains(&b) => {
                    if let Some(s) = self.project.songs.get_mut(self.edit) {
                        s.tempo_milli = (b * 1000.0).round() as u32;
                        self.dirty = true;
                    }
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
            _ => {}
        }
    }

    fn open_manager(&mut self, k: Kind) {
        self.view = View::Manager(k);
        self.page_line = false;
        self.message.clear();
    }

    fn manager_key(&mut self, k: Kind, code: u16) {
        let ki = kind_index(k);
        let at = self.cursor[ki];
        let filled = self.project.name_at(k, at).is_some();
        let pages = self.project.page_count(k) as u16;
        let (row, col) = (at.slot / 8, at.slot % 8);
        let move_to = |r: u8, c: u8| SlotRef { page: at.page, slot: r * 8 + c };
        if self.page_line {
            // The page line: Left/Right turn pages, Return renames, Down goes back to the grid.
            match code {
                keys::DOWN => self.page_line = false,
                keys::LEFT if at.page > 0 => self.cursor[ki].page -= 1,
                keys::RIGHT if at.page + 1 < pages => self.cursor[ki].page += 1,
                keys::ENTER | keys::KP_ENTER => {
                    let name = self.project.page_name(k, at.page as usize).to_string();
                    self.start_entry(Purpose::PageName { kind: k }, name);
                }
                _ => match keys::fkey(code) {
                    f @ Some(9 | 10) => self.manager_fkey(k, at, filled, f),
                    _ => {}
                },
            }
            return;
        }
        match code {
            keys::UP if row == 0 => self.page_line = true,
            keys::UP => self.cursor[ki] = move_to(row - 1, col),
            keys::DOWN if row < 7 => self.cursor[ki] = move_to(row + 1, col),
            keys::LEFT if col > 0 => self.cursor[ki] = move_to(row, col - 1),
            keys::RIGHT if col < 7 => self.cursor[ki] = move_to(row, col + 1),
            keys::PAGE_UP if at.page > 0 => self.cursor[ki].page -= 1,
            keys::PAGE_DOWN if at.page + 1 < pages => self.cursor[ki].page += 1,
            keys::CIRCUMFLEX if filled => self.open_editor(k, at),
            keys::DELETE => {
                let Some(id) = self.project.id_at(k, at) else { return };
                let name = self.project.name_of(k, id).unwrap_or("").to_string();
                let users = self.project.users(k, id);
                if !users.is_empty() {
                    self.err(format!("cannot delete {name}: still used"));
                    self.blockers = users;
                    return;
                }
                match k {
                    Kind::Pattern => self.project.patterns.put(at, None),
                    Kind::Chain => self.project.chains.put(at, None),
                    Kind::Song => self.project.songs.put(at, None),
                }
                self.dirty = true;
                self.ok(format!("deleted {name}"));
            }
            _ => self.manager_fkey(k, at, filled, keys::fkey(code)),
        }
    }

    fn manager_fkey(&mut self, k: Kind, at: SlotRef, filled: bool, f: Option<u8>) {
        match f {
            Some(1) => {
                let (how, text) = match self.project.name_at(k, at) {
                    Some(n) => (NameHow::Rename, n.to_string()),
                    None => (NameHow::New, String::new()),
                };
                self.start_entry(Purpose::Name { kind: k, at, how }, text);
            }
            Some(2) if filled => {
                self.clip = match k {
                    Kind::Pattern => self.project.patterns.at(at).cloned().map(Clip::Pattern),
                    Kind::Chain => self.project.chains.at(at).cloned().map(Clip::Chain),
                    Kind::Song => self.project.songs.at(at).cloned().map(Clip::Song),
                };
                self.ok(format!("copied {}", self.project.name_at(k, at).unwrap_or("")));
            }
            Some(3) => match &self.clip {
                Some(c) if c.kind() != k => self.err(format!("clipboard holds a {}", c.kind().name())),
                Some(_) if filled => self.err("the slot is not empty"),
                Some(c) => {
                    let name = next_name(c.name());
                    self.start_entry(Purpose::Name { kind: k, at, how: NameHow::Paste }, name);
                }
                None => self.err("nothing copied"),
            },
            Some(4) if filled => {
                let f = self.project.focus;
                let Some(id) = self.project.id_at(k, at) else { return };
                let added = match k {
                    Kind::Pattern => {
                        let has = self.project.chains.get(f.chain).is_some();
                        self.project.append_block(f.chain, id);
                        has
                    }
                    Kind::Chain => self.project.songs.get_mut(f.song).map(|s| s.entries.push(id)).is_some(),
                    Kind::Song => {
                        self.project.setlist.push(id);
                        true
                    }
                };
                if added {
                    self.dirty = true;
                    self.ok(format!("appended {}", self.project.name_of(k, id).unwrap_or("")));
                } else {
                    self.err("no parent in focus");
                }
            }
            Some(5) if filled => {
                let Some(id) = self.project.id_at(k, at) else { return };
                match k {
                    Kind::Pattern => self.project.focus.pattern = id,
                    Kind::Chain => self.project.focus.chain = id,
                    Kind::Song => self.project.focus.song = id,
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
                    self.err("the slot is not empty");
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
                self.shift_cursor_after_page_delete(k, at.page);
                self.cursor[kind_index(k)] = SlotRef { page: at.page - 1, slot: 0 };
                self.dirty = true;
            }
            _ => {}
        }
    }

    fn open_editor(&mut self, k: Kind, at: SlotRef) {
        self.edit = self.project.id_at(k, at).unwrap_or(Id::NONE);
        self.list_sel = 0;
        self.chain_cell = 0;
        self.chain_row = 0;
        self.view = match k {
            Kind::Pattern => View::Loops,
            Kind::Chain => View::Chain,
            Kind::Song => View::Song,
        };
        if k == Kind::Pattern {
            self.select_row(0);
        }
    }

    /// Pages after a deleted one move down by one; references hold IDs, so only the cursor
    /// follows.
    fn shift_cursor_after_page_delete(&mut self, k: Kind, page: u16) {
        let c = &mut self.cursor[kind_index(k)];
        if c.page > page {
            c.page -= 1;
        }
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
        let taken = self.project.name_taken(k, &name, Id::NONE);
        library::import(&mut self.project, t, at);
        self.dirty = true;
        self.view = View::Manager(k);
        if taken {
            return self.err(format!("opened {name}; name exists: another {} is called {name}", k.name()));
        }
        self.ok(format!("opened {name}"));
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
                Some(3) => self.start_entry(Purpose::GroupName, format!("group{}", groups + 1)),
                Some(4) => match row {
                    Some(LoopRow::Loop(_) | LoopRow::Voice(_)) => self.move_group(),
                    _ => self.err("select a loop or voice to move it between groups"),
                },
                Some(f @ (7 | 8)) => self.toggle_mix(row, f == 8),
                _ => {}
            },
        }
    }

    /// Mute (F7) or solo (F8) of a loop, a voice, or a whole group. Live state: not saved.
    fn toggle_mix(&mut self, row: Option<LoopRow>, solo: bool) {
        let Some(p) = self.project.patterns.get_mut(self.edit) else { return };
        let flag = match row {
            Some(LoopRow::Loop(i) | LoopRow::Voice(i)) => p.loops.get_mut(i).map(|l| if solo { &mut l.solo } else { &mut l.mute }),
            Some(LoopRow::Group(g)) => p.groups.get_mut(g).map(|g| if solo { &mut g.solo } else { &mut g.mute }),
            None => None,
        };
        if let Some(f) = flag {
            *f = !*f;
        }
    }

    /// Moves the edited loop on: none -> first group -> ... -> last group -> none. Choke
    /// numbers belong to a group, so a move clears it.
    fn move_group(&mut self) {
        let groups = self.edited_pattern().map_or(0, |p| p.groups.len());
        let i = self.loop_sel;
        let Some(l) = self.edited_loop_mut() else { return };
        let next = match l.group {
            None if groups > 0 => Some(0),
            Some(g) if (g as usize) + 1 < groups => Some(g + 1),
            _ => None,
        };
        l.group = next;
        l.choke = None;
        self.dirty = true;
        self.select_row_of(if next.is_some() { LoopRow::Voice(i) } else { LoopRow::Loop(i) });
        if self.view == View::Group && next.is_none() {
            self.view = View::Step;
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
                Some(7) => self.start_entry(Purpose::RigName, String::new()),
                Some(8) => {
                    self.view = View::Rigs;
                    self.list_sel = 0;
                }
                _ => {}
            },
        }
    }

    /// Cycles the selected instrument through the ports that exist, stored without ALSA's
    /// changing numbers.
    fn cycle_port(&mut self) {
        let mut names: Vec<&str> = self.ports.iter().map(|p| stable_name(p)).collect();
        names.dedup();
        let Some(inst) = self.project.instruments.get_mut(self.list_sel) else { return };
        if names.is_empty() {
            return self.err("no output ports found");
        }
        let i = names.iter().position(|x| *x == inst.port).map_or(0, |i| (i + 1) % names.len());
        inst.port = names[i].to_string();
        self.dirty = true;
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

    /// The song's chain list: F1 adds after the cursor, F2/F3 move, F4 repeats.
    fn list_key(&mut self, code: u16) {
        let n = self.project.songs.get(self.edit).map_or(0, |s| s.entries.len());
        let i = self.list_sel;
        match code {
            keys::UP => self.list_sel = i.saturating_sub(1),
            keys::DOWN if i + 1 < n => self.list_sel += 1,
            keys::DELETE if i < n => {
                if let Some(s) = self.project.songs.get_mut(self.edit) {
                    s.entries.remove(i);
                }
                self.list_sel = i.min(n.saturating_sub(2));
                self.dirty = true;
            }
            _ => match keys::fkey(code) {
                Some(1) => self.open_browse(),
                Some(f @ 2..=4) => {
                    if let Some(to) = self.project.songs.get_mut(self.edit).and_then(|s| move_entry(&mut s.entries, i, f)) {
                        self.list_sel = to;
                        self.dirty = true;
                    }
                }
                _ => {}
            },
        }
    }

    // ---------------------------------------------------------------- chain timeline

    fn edited_chain(&self) -> Option<&Chain> {
        self.project.chains.get(self.edit)
    }

    /// Steps per cell on the chain screen: the grid of the song in focus.
    fn cell_steps(&self) -> u64 {
        self.project.grid().max(1) as u64
    }

    /// The chain screen's rows: the pattern pages the chain uses.
    fn chain_rows(&self) -> Vec<u16> {
        self.edited_chain().map_or(Vec::new(), |c| self.project.chain_rows(c))
    }

    /// The block under the cursor: on the cursor's row, covering the cursor's cell, the one
    /// that starts last.
    fn cursor_block(&self) -> Option<usize> {
        let c = self.edited_chain()?;
        let row = *self.chain_rows().get(self.chain_row)?;
        let g = self.cell_steps();
        let (from, to) = (self.chain_cell as u64 * g, (self.chain_cell as u64 + 1) * g);
        c.blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| self.project.page_of(b.pattern) == Some(row))
            .filter(|(_, b)| (b.start as u64) < to && b.start as u64 + self.project.pattern_len(b.pattern) > from)
            .max_by_key(|(i, b)| (b.start, *i))
            .map(|(i, _)| i)
    }

    /// The marker inside the cursor's cell.
    fn cursor_mark(&self) -> Option<usize> {
        let g = self.cell_steps();
        let cell = self.chain_cell as u64;
        self.edited_chain()?.marks.iter().position(|m| m.step as u64 / g == cell)
    }

    fn chain_cells(&self) -> usize {
        let len = self.edited_chain().map_or(0, |c| self.project.chain_len(c));
        len.div_ceil(self.cell_steps()) as usize
    }

    /// The chain screen: arrows move the cursor by cell and row, Shift + Left/Right move the
    /// block under it by one cell, F1 adds, F4 repeats, Del removes, F5..F7 set or clear a
    /// marker on the cell's grid line.
    fn chain_key(&mut self, code: u16) {
        let rows = self.chain_rows().len();
        let g = self.cell_steps();
        match code {
            keys::LEFT | keys::RIGHT if self.shift => {
                let Some(i) = self.cursor_block() else { return self.err("no block under the cursor") };
                let Some(c) = self.project.chains.get_mut(self.edit) else { return };
                let b = &mut c.blocks[i];
                if code == keys::LEFT {
                    b.start = b.start.saturating_sub(g as u32);
                    self.chain_cell = self.chain_cell.saturating_sub(1);
                } else {
                    b.start += g as u32;
                    self.chain_cell += 1;
                }
                self.dirty = true;
            }
            keys::LEFT => self.chain_cell = self.chain_cell.saturating_sub(1),
            keys::RIGHT => self.chain_cell = (self.chain_cell + 1).min(self.chain_cells()),
            keys::UP => self.chain_row = self.chain_row.saturating_sub(1),
            keys::DOWN if self.chain_row + 1 < rows => self.chain_row += 1,
            keys::DELETE => {
                let Some(i) = self.cursor_block() else { return };
                if let Some(c) = self.project.chains.get_mut(self.edit) {
                    c.blocks.remove(i);
                    self.dirty = true;
                }
                self.chain_row = self.chain_row.min(self.chain_rows().len().saturating_sub(1));
            }
            _ => match keys::fkey(code) {
                Some(1) => self.open_browse(),
                Some(4) => {
                    let Some(b) = self.cursor_block().and_then(|i| self.edited_chain().map(|c| c.blocks[i])) else { return };
                    let end = b.start as u64 + self.project.pattern_len(b.pattern);
                    self.project.place_block(self.edit, b.pattern, end);
                    self.chain_cell = (end / g) as usize;
                    self.dirty = true;
                }
                Some(f @ 5..=7) => {
                    let kind = [Marker::LoopIn, Marker::LoopOut, Marker::Cue][f as usize - 5];
                    let step = (self.chain_cell as u64 * g) as u32;
                    let Some(c) = self.project.chains.get_mut(self.edit) else { return };
                    // The key sets the marker on the cell's line, or takes away the one there.
                    match c.marks.iter().position(|m| m.kind == kind && m.step == step) {
                        Some(i) => {
                            c.marks.remove(i);
                        }
                        None => c.marks.push(Mark { step, kind }),
                    }
                    self.dirty = true;
                }
                _ => {}
            },
        }
    }

    // ---------------------------------------------------------------- add browser

    fn open_browse(&mut self) {
        self.browse = Some(Browse { folder: None, page: None, sel: 0 });
    }

    /// What the add browser offers: patterns for a chain, chains for a song.
    fn browse_kind(&self) -> Kind {
        if self.view == View::Chain { Kind::Pattern } else { Kind::Chain }
    }

    /// The browser's rows: the project's own pages, then import folders; a folder's pages;
    /// or the elements of one page.
    fn browse_rows(&self, b: &Browse) -> Vec<(String, BrowseRow)> {
        let k = self.browse_kind();
        if let Some(page) = b.page {
            return (0..SLOTS as u8)
                .filter_map(|slot| {
                    let r = SlotRef { page: page as u16, slot };
                    Some((self.project.name_at(k, r)?.to_string(), BrowseRow::Element(self.project.id_at(k, r)?)))
                })
                .collect();
        }
        let pages = 0..self.project.page_count(k);
        let in_folder = |p: &usize, f: &str| self.project.page_folder(k, *p) == f;
        match &b.folder {
            Some(f) => pages.filter(|p| in_folder(p, f)).map(|p| (self.project.page_name(k, p).to_string(), BrowseRow::Page(p))).collect(),
            None => {
                let mut rows: Vec<(String, BrowseRow)> =
                    pages.clone().filter(|p| in_folder(p, "")).map(|p| (self.project.page_name(k, p).to_string(), BrowseRow::Page(p))).collect();
                let mut folders: Vec<String> = Vec::new();
                for p in pages {
                    let f = self.project.page_folder(k, p);
                    if !f.is_empty() && !folders.iter().any(|x| x == f) {
                        folders.push(f.to_string());
                    }
                }
                rows.extend(folders.into_iter().map(|f| (format!("{f}/"), BrowseRow::Folder(f))));
                rows
            }
        }
    }

    /// Up/Down select, Return enters a folder or page; on an element Return adds it (on a
    /// chain: at the cursor's cell), Tab adds it after the last block on its row.
    fn browse_key(&mut self, code: u16) {
        let Some(mut b) = self.browse.clone() else { return };
        let rows = self.browse_rows(&b);
        let picked = rows.get(b.sel).map(|(_, r)| r.clone());
        match (code, picked) {
            (keys::UP, _) => b.sel = b.sel.saturating_sub(1),
            (keys::DOWN, _) if b.sel + 1 < rows.len() => b.sel += 1,
            (keys::ENTER | keys::KP_ENTER, Some(BrowseRow::Folder(f))) => b = Browse { folder: Some(f), page: None, sel: 0 },
            (keys::ENTER | keys::KP_ENTER, Some(BrowseRow::Page(p))) => b = Browse { page: Some(p), sel: 0, ..b },
            (keys::ENTER | keys::KP_ENTER, Some(BrowseRow::Element(id))) => {
                self.browse = None;
                return self.insert_entry(id, false);
            }
            (keys::TAB, Some(BrowseRow::Element(id))) if self.view == View::Chain => {
                self.browse = None;
                return self.insert_entry(id, true);
            }
            _ => {}
        }
        self.browse = Some(b);
    }

    /// Esc in the browser: back one level, closed from the top.
    fn browse_back(&mut self) {
        let k = self.browse_kind();
        self.browse = match self.browse.take() {
            Some(Browse { folder, page: Some(p), .. }) => {
                let f = folder.clone().unwrap_or_default();
                let sel = (0..p).filter(|x| self.project.page_folder(k, *x) == f).count();
                Some(Browse { folder, page: None, sel })
            }
            Some(Browse { folder: Some(_), .. }) => Some(Browse { folder: None, page: None, sel: 0 }),
            _ => None,
        };
    }

    /// Puts a pattern on the chain (at the cursor's cell, or after the last block on its
    /// row), or a chain into the song after the list cursor.
    fn insert_entry(&mut self, id: Id, after_last: bool) {
        if self.view == View::Chain {
            if after_last {
                self.project.append_block(self.edit, id);
            } else {
                let at = self.chain_cell as u64 * self.cell_steps();
                self.project.place_block(self.edit, id, at);
            }
            // The cursor goes to the new block.
            if let Some(b) = self.edited_chain().and_then(|c| c.blocks.last().copied()) {
                self.chain_cell = (b.start as u64 / self.cell_steps()) as usize;
                let page = self.project.page_of(b.pattern);
                self.chain_row = self.chain_rows().iter().position(|r| Some(*r) == page).unwrap_or(0);
            }
            self.dirty = true;
            return;
        }
        let sel = self.list_sel;
        let after = |n: usize| if n == 0 { 0 } else { (sel + 1).min(n) };
        if let Some(s) = self.project.songs.get_mut(self.edit) {
            let at = after(s.entries.len());
            s.entries.insert(at, id);
            self.list_sel = at;
            self.dirty = true;
        }
    }

    // ---------------------------------------------------------------- settings boxes

    /// The fields of the settings box on the current screen; empty where there is none.
    fn settings(&self) -> Vec<Setting> {
        use Setting::*;
        match self.view {
            View::Home => vec![Mode],
            View::Song => vec![Name(Kind::Song), Tempo, Root, Scale, Grid],
            View::Chain => {
                let mut v = vec![Name(Kind::Chain), ChainSwing];
                if self.cursor_block().is_some() {
                    v.extend([BlockStart, BlockOffset, BlockSnapEnd, BlockPause]);
                }
                if self.cursor_mark().is_some() {
                    v.push(MarkStep);
                }
                v
            }
            View::Loops => vec![Name(Kind::Pattern), PatternLength, PatternSwing, HomeRoot, HomeScale],
            View::Step | View::Group if self.edited_loop().is_some() => {
                let mut v = vec![LoopName, Dest, LoopLength, LoopSwing, Group];
                if self.edited_group().is_some() {
                    v.push(Choke);
                }
                v.extend([Note, Mods]);
                v
            }
            View::Routing if self.list_sel < self.project.instruments.len() => vec![InstName, Port, PortTyped, Channel],
            _ => Vec::new(),
        }
    }

    fn settings_title(&self) -> String {
        match self.view {
            View::Home => "project".into(),
            View::Song => format!("song {}", self.project.name_of(Kind::Song, self.edit).unwrap_or("")),
            View::Chain => format!("chain {}", self.project.name_of(Kind::Chain, self.edit).unwrap_or("")),
            View::Loops => format!("pattern {}", self.project.name_of(Kind::Pattern, self.edit).unwrap_or("")),
            View::Step | View::Group => format!("loop {}", self.edited_loop().map_or("", |l| l.name.as_str())),
            _ => self.project.instruments.get(self.list_sel).map_or(String::new(), |i| format!("instrument {}", i.name)),
        }
    }

    /// F12 opens or closes the box; inside it Up/Down pick a field and Return changes it.
    fn settings_key(&mut self, code: u16) {
        let n = self.settings().len();
        let Some(sel) = self.settings else {
            if n > 0 {
                self.settings = Some(0);
                self.drawer_until = 0;
            }
            return;
        };
        match code {
            keys::UP => self.settings = Some(sel.saturating_sub(1)),
            keys::DOWN => self.settings = Some((sel + 1).min(n.saturating_sub(1))),
            keys::ENTER | keys::KP_ENTER => {
                if let Some(s) = self.settings().get(sel).copied() {
                    self.change_setting(s);
                }
            }
            _ if keys::fkey(code) == Some(12) => self.settings = None,
            _ => {}
        }
        // Fields can come and go (a loop moved out of its group loses choke).
        let n = self.settings().len();
        self.settings = self.settings.filter(|_| n > 0).map(|s| s.min(n - 1));
    }

    fn setting_value(&self, s: Setting) -> String {
        let pr = &self.project;
        let song = pr.songs.get(self.edit);
        let pat = self.edited_pattern();
        let lp = self.edited_loop();
        let inst = pr.instruments.get(self.list_sel);
        let or_dash = |v: Option<String>| v.unwrap_or_else(|| "-".into());
        match s {
            Setting::Mode => "compose".into(),
            Setting::Name(k) => pr.name_of(k, self.edit).unwrap_or("").into(),
            Setting::Tempo => or_dash(song.map(|s| format!("{:.1} BPM", s.tempo_milli as f64 / 1000.0))),
            Setting::Root => or_dash(song.map(|s| NOTE_NAMES[s.scale.root as usize % 12].into())),
            Setting::Scale => or_dash(song.map(|s| s.scale.kind.name().into())),
            Setting::ChainSwing => or_dash(pr.chains.get(self.edit).map(|c| c.swing.to_string())),
            Setting::PatternLength => or_dash(pat.map(|p| p.length.to_string())),
            Setting::PatternSwing => match pat.and_then(|p| p.swing) {
                Some(v) => v.to_string(),
                None => format!("- follows chain ({})", pr.focused_swing()),
            },
            Setting::HomeRoot => or_dash(pat.map(|p| NOTE_NAMES[p.home.root as usize % 12].into())),
            Setting::HomeScale => or_dash(pat.map(|p| p.home.kind.name().into())),
            Setting::LoopName => or_dash(lp.map(|l| l.name.clone())),
            Setting::Dest => or_dash(lp.map(|l| l.dest.clone())),
            Setting::LoopLength => or_dash(lp.map(|l| l.length.to_string())),
            Setting::LoopSwing => or_dash(lp.and_then(|l| l.swing).map(|v| v.to_string())) + if lp.is_some_and(|l| l.swing.is_none()) { " follows pattern" } else { "" },
            Setting::Group => or_dash(lp.and_then(|l| pat?.groups.get(l.group? as usize)).map(|g| g.name.clone())),
            Setting::Choke => or_dash(lp.and_then(|l| l.choke).map(|c| c.to_string())),
            Setting::Note => lp.map_or("-".into(), |l| self.note_text(l, l.drum.default, l.degree.default, l.octave.default)),
            Setting::Mods => format!("{} on   (Return opens)", lp.map_or(0, |l| l.mods.len())),
            Setting::InstName => or_dash(inst.map(|i| i.name.clone())),
            Setting::Port | Setting::PortTyped => or_dash(inst.map(|i| i.port.clone())),
            Setting::Channel => or_dash(inst.map(|i| i.channel.to_string())),
            Setting::Grid => or_dash(song.map(|s| format!("{} steps", s.grid))),
            Setting::BlockStart | Setting::BlockOffset | Setting::BlockSnapEnd | Setting::BlockPause => {
                let Some(b) = self.cursor_block().and_then(|i| self.edited_chain().map(|c| c.blocks[i])) else { return "-".into() };
                let g = self.cell_steps();
                let end = b.start as u64 + pr.pattern_len(b.pattern);
                match s {
                    Setting::BlockStart => format!("step {}", b.start + 1),
                    Setting::BlockOffset => format!("+{} from the grid line", b.start as u64 % g),
                    Setting::BlockSnapEnd => format!("ends at step {} (Return: on the next grid line)", end),
                    _ => match self.block_before(b) {
                        Some(e) if e <= b.start as u64 => format!("{} steps", b.start as u64 - e),
                        Some(_) => "overlaps the block before".into(),
                        None => format!("{} steps from the chain start", b.start),
                    },
                }
            }
            Setting::MarkStep => match self.cursor_mark().and_then(|i| self.edited_chain().map(|c| c.marks[i])) {
                Some(m) => format!("{} at step {}", m.kind.label(), m.step + 1),
                None => "-".into(),
            },
        }
    }

    /// Where the block before `b` on its row ends.
    fn block_before(&self, b: crate::model::Block) -> Option<u64> {
        let c = self.edited_chain()?;
        let row = self.project.page_of(b.pattern);
        c.blocks
            .iter()
            .filter(|x| self.project.page_of(x.pattern) == row && x.start < b.start)
            .map(|x| x.start as u64 + self.project.pattern_len(x.pattern))
            .max()
    }

    /// Changes the block under the chain cursor.
    fn with_block(&mut self, f: impl FnOnce(&mut crate::model::Block)) {
        let Some(i) = self.cursor_block() else { return };
        if let Some(c) = self.project.chains.get_mut(self.edit) {
            f(&mut c.blocks[i]);
            self.dirty = true;
        }
    }

    /// Return on a field: cycles fields with a few choices, opens typed entry for the rest.
    fn change_setting(&mut self, s: Setting) {
        let cycle = |k: ScaleKind| ScaleKind::ALL[(ScaleKind::ALL.iter().position(|x| *x == k).unwrap_or(0) + 1) % ScaleKind::ALL.len()];
        let text = self.setting_value(s);
        match s {
            Setting::Mode => self.ok("compose is the only mode so far"),
            Setting::Name(kind) => {
                let at = self.project.find(kind, self.edit).unwrap_or(SlotRef::FIRST);
                self.start_entry(Purpose::Name { kind, at, how: NameHow::Rename }, text)
            }
            Setting::Tempo => {
                let t = self.project.songs.get(self.edit).map_or(String::new(), |s| format!("{}", s.tempo_milli as f64 / 1000.0));
                self.start_entry(Purpose::SongTempo, t);
            }
            Setting::Root | Setting::Scale => {
                if let Some(song) = self.project.songs.get_mut(self.edit) {
                    if s == Setting::Root {
                        song.scale.root = (song.scale.root + 1) % 12;
                    } else {
                        song.scale.kind = cycle(song.scale.kind);
                    }
                    self.dirty = true;
                }
            }
            Setting::HomeRoot | Setting::HomeScale => {
                if let Some(p) = self.project.patterns.get_mut(self.edit) {
                    if s == Setting::HomeRoot {
                        p.home.root = (p.home.root + 1) % 12;
                    } else {
                        p.home.kind = cycle(p.home.kind);
                    }
                    self.dirty = true;
                }
            }
            Setting::ChainSwing => self.start_entry(Purpose::ChainSwing, text),
            Setting::Grid => {
                let t = self.project.songs.get(self.edit).map_or(String::new(), |s| s.grid.to_string());
                self.start_entry(Purpose::SongGrid, t);
            }
            Setting::BlockStart | Setting::BlockOffset | Setting::BlockPause | Setting::MarkStep => {
                let purpose = match s {
                    Setting::BlockStart => Purpose::BlockStart,
                    Setting::BlockOffset => Purpose::BlockOffset,
                    Setting::BlockPause => Purpose::BlockPause,
                    _ => Purpose::MarkStep,
                };
                let t: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
                self.start_entry(purpose, t);
            }
            Setting::BlockSnapEnd => {
                let Some(b) = self.cursor_block().and_then(|i| self.edited_chain().map(|c| c.blocks[i])) else { return };
                let (g, len) = (self.cell_steps(), self.project.pattern_len(b.pattern));
                let end = (b.start as u64 + len).div_ceil(g) * g;
                let start = end.saturating_sub(len) as u32;
                self.with_block(|b| b.start = start);
                self.chain_cell = (start as u64 / g) as usize;
                self.ok(format!("block ends at step {end}"));
            }
            Setting::PatternLength => self.start_entry(Purpose::PatternLength, text),
            Setting::PatternSwing => {
                let t = self.edited_pattern().and_then(|p| p.swing).map_or("-".into(), |v| v.to_string());
                self.start_entry(Purpose::PatternSwing, t);
            }
            Setting::LoopName => self.start_entry(Purpose::LoopRename, text),
            Setting::Dest => {
                let names: Vec<String> = self.project.instruments.iter().map(|i| i.name.clone()).collect();
                if let Some(l) = self.edited_loop_mut() {
                    let i = names.iter().position(|x| *x == l.dest).map_or(0, |i| (i + 1) % names.len().max(1));
                    if let Some(d) = names.get(i) {
                        l.dest = d.clone();
                    }
                    self.dirty = true;
                }
            }
            Setting::LoopLength => self.start_entry(Purpose::LoopLength, text),
            Setting::LoopSwing => {
                let t = self.edited_loop().and_then(|l| l.swing).map_or("-".into(), |v| v.to_string());
                self.start_entry(Purpose::LoopSwing, t);
            }
            Setting::Group => self.move_group(),
            Setting::Choke => self.start_entry(Purpose::Choke, text),
            Setting::Note => {
                let map: Vec<i16> = self.drum_map().iter().map(|d| d.note as i16).collect();
                if map.is_empty() {
                    let t = self.edited_loop().map_or(String::new(), |l| format!("{} {}", l.degree.default, l.octave.default));
                    return self.start_entry(Purpose::LoopNote, t);
                }
                // With a drum map: none, then each sound in turn.
                if let Some(l) = self.edited_loop_mut() {
                    let i = map.iter().position(|n| *n == l.drum.default);
                    l.drum.default = match i {
                        None => map[0],
                        Some(i) if i + 1 < map.len() => map[i + 1],
                        Some(_) => -1,
                    };
                    self.dirty = true;
                }
            }
            Setting::Mods => {
                self.settings = None;
                self.view = View::Mods;
                self.list_sel = 0;
            }
            Setting::InstName => self.start_entry(Purpose::InstrumentName { rename: true }, text),
            Setting::Port => self.cycle_port(),
            Setting::PortTyped => self.start_entry(Purpose::InstrumentPort, text),
            Setting::Channel => self.start_entry(Purpose::InstrumentChannel, text),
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
            self.step_focus = None;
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
                    self.step_focus = None;
                }
            }
            self.voice_drawer = true;
            self.drawer_until = now + DRAWER_NS;
            return;
        }
        if let Some(f) = keys::fkey(code) {
            if let Some(p) = Param::ALL.get(f as usize - 1).copied() {
                self.voice_drawer = false;
                if self.param == p {
                    let n = self.choices(p);
                    self.live(|a| a.presets.cycle(p, n));
                } else {
                    // Switching the parameter writes nothing, not even to the focused step.
                    self.param = p;
                }
                self.drawer_until = now + DRAWER_NS;
            } else if f == 10 || f == 11 {
                self.toggle_mix(Some(LoopRow::Loop(self.loop_sel)), f == 11);
            } else if f == 8 {
                self.open_euclid();
            }
            return;
        }
        match code {
            keys::HOME | keys::END if !self.dims(self.param).is_empty() => {
                let (p, end) = (self.param, code == keys::END);
                self.live(|a| {
                    a.presets.dim_key(p, end);
                });
                self.drawer_until = now + DRAWER_NS;
            }
            keys::ENTER | keys::KP_ENTER if self.param == Param::On => self.err("On has no values: step keys toggle"),
            keys::ENTER | keys::KP_ENTER if self.param == Param::Event => self.fire_event(now),
            keys::ENTER | keys::KP_ENTER | keys::BACKSPACE if self.param == Param::Note && !self.drum_map().is_empty() => {
                self.err("sounds come from the instrument's drum map")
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
                        self.step_focus = self.step_focus.filter(|f| *f != s);
                    } else {
                        self.step_focus = Some(s);
                        self.write_step(s);
                    }
                }
            }
        }
    }

    /// Euclid mode starts on the loop's length with 4 pulses (fewer on a shorter loop).
    fn open_euclid(&mut self) {
        let Some(l) = self.edited_loop() else { return };
        let steps = l.length.max(1);
        self.euclid = Some((Euclid { steps, pulses: steps.min(4), rotation: 0 }, 0));
        self.step_focus = None;
        self.drawer_until = 0;
    }

    /// Tab moves between Steps, Pulses and Rotation; step keys set the field; Return writes
    /// the On lane.
    fn euclid_key(&mut self, code: u16) {
        let Some((e, field)) = self.euclid else { return };
        match code {
            keys::TAB => self.euclid = Some((e, (field + 1) % 3)),
            keys::ENTER | keys::KP_ENTER => {
                if let Some(l) = self.edited_loop_mut() {
                    e.write(l);
                    self.dirty = true;
                }
                self.euclid = None;
                self.ok(format!("euclid {} of {} written", e.pulses.min(e.steps), e.steps));
            }
            _ => {
                if let Some(s) = keys::step_key(code) {
                    self.euclid_set(s + 1);
                }
            }
        }
    }

    /// Step key `n` (1..32): Steps n, Pulses n (at most Steps), or Rotation n - 1.
    fn euclid_set(&mut self, n: usize) {
        let Some((mut e, field)) = self.euclid else { return };
        let n = n as u8;
        match field {
            0 => {
                e.steps = n;
                e.pulses = e.pulses.min(n);
            }
            1 => e.pulses = n.min(e.steps),
            _ => e.rotation = n - 1,
        }
        self.euclid = Some((e, field));
    }

    /// The loop as it would be with the Euclid figure written, while Euclid mode is open.
    fn preview(&self, l: &Loop) -> Option<Loop> {
        let (e, _) = self.euclid?;
        let mut l = l.clone();
        e.write(&mut l);
        Some(l)
    }

    /// A change of the current parameter's selection. The focused step follows it: its value
    /// from the old selection goes and the new one is written.
    fn live(&mut self, change: impl FnOnce(&mut Self)) {
        let focus = self.step_focus.filter(|_| self.param != Param::On);
        if let Some(s) = focus {
            self.clear_step(s);
        }
        change(self);
        if let Some(s) = focus {
            self.write_step(s);
        }
        self.dirty = true;
    }

    /// Dimensions beside the value. A drum-mapped Note has none: its sounds are fixed notes.
    fn dims(&self, p: Param) -> &'static [Dim] {
        if p == Param::Note && !self.drum_map().is_empty() {
            &[]
        } else {
            p.dims()
        }
    }

    /// A note as the editor shows it: a drum sound's name (or the note), else the degree with
    /// its octave mark.
    fn note_text(&self, l: &Loop, drum: i16, degree: i16, octave: i16) -> String {
        if drum < 0 {
            return format!("{degree}{}", Dim::Octave.mark(octave));
        }
        match self.project.drums(&l.dest).iter().find(|d| d.note as i16 == drum) {
            Some(d) => d.name.clone(),
            None => note_name(drum as i32),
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

    /// The drum map of the edited loop's instrument: when it has one, the Note parameter
    /// offers its sounds instead of scale degrees.
    fn drum_map(&self) -> &[DrumSound] {
        self.edited_loop().map_or(&[], |l| self.project.drums(&l.dest))
    }

    /// How many choices the F-key cycles through.
    fn choices(&self, p: Param) -> usize {
        match p {
            Param::Event => self.event_choices().len(),
            Param::Note if !self.drum_map().is_empty() => self.drum_map().len(),
            _ => self.presets.len(p),
        }
    }

    fn choice_label(&self, p: Param, i: usize) -> String {
        match p {
            Param::Event => self.event_choices().get(i).map_or("-".into(), |e| e.label()),
            Param::Note if !self.drum_map().is_empty() => self.drum_map().get(i).map_or("-".into(), |d| d.name.clone()),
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
        let mapped = (self.param == Param::Note && !map.is_empty())
            .then(|| map[self.presets.selected[Param::Note.index()].min(map.len() - 1)].note);
        if let Some(note) = mapped {
            if let Some(l) = self.edited_loop_mut() {
                l.drum.set(s, Cell::Lock(note as i16));
                // Writing a note switches the step on.
                l.on.set(s, Cell::Lock(1));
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
            (Param::Note, Value::Single(d)) => {
                if d < 1 || d as usize > degrees {
                    return self.err(format!("degree {d} is not in the home scale (1..{degrees})"));
                }
                l.degree.set(s, Cell::Lock(d));
                l.octave.set(s, Cell::Lock(octave));
                l.drum.set(s, Cell::Empty);
                l.on.set(s, Cell::Lock(1));
            }
            (Param::Velocity, Value::Single(x)) => l.velocity.set(s, Cell::Lock(x)),
            (Param::Length, Value::Single(x)) => l.gate.set(s, Cell::Lock(x)),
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
            Param::Note => {
                for lane in [&mut l.degree, &mut l.octave, &mut l.drum] {
                    lane.set(s, Cell::Empty);
                }
            }
            Param::Velocity => l.velocity.set(s, Cell::Empty),
            Param::Length => l.gate.set(s, Cell::Empty),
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
                // The tempo knob sets the song in focus, which is what plays.
                if let Some(s) = self.project.songs.get_mut(self.project.focus.song) {
                    let bpm = (s.tempo_milli as i32 + 500) / 1000 + delta as i32;
                    s.tempo_milli = bpm.clamp(20, 300) as u32 * 1000;
                    self.dirty = true;
                }
                self.seq.set_tempo(self.project.tempo_milli());
                fb(Feedback::Tempo { bpm: ((self.seq.bpm_milli() + 500) / 1000) as u16 });
            }
            Control::EncoderTurn { index, delta } if self.stepping() && (index as usize) < STEPS => {
                self.turn(index as usize, delta as i16);
                fb(Feedback::Ring { index, value: self.ring(index as usize) });
                fb(Feedback::EncoderLed { index, on: self.step_on(index as usize) });
            }
            Control::EncoderPush { index, pressed: true } if self.euclid.is_some() && self.stepping() && (index as usize) < STEPS => {
                self.euclid_set(index as usize + 1);
            }
            Control::EncoderPush { index, pressed: true } if self.stepping() && (index as usize) < STEPS => {
                let s = index as usize;
                let on = self.step_on(s);
                self.step_focus = Some(s);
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
        let map: Vec<i16> = self.drum_map().iter().map(|d| d.note as i16).collect();
        let Some(l) = self.edited_loop_mut() else { return };
        match param {
            Param::On => l.on.set(s, Cell::Lock(if delta > 0 { 1 } else { 0 })),
            Param::Note if !map.is_empty() => {
                // Through the drum map's sounds in their order.
                let at = map.iter().position(|x| *x == l.drum.value(s)).map_or(-1, |i| i as i16);
                let i = (at + delta).clamp(0, map.len() as i16 - 1) as usize;
                l.drum.set(s, Cell::Lock(map[i]));
                l.on.set(s, Cell::Lock(1));
            }
            Param::Note => {
                // Degrees count on into the next octave past the scale's top degree.
                let total = l.octave.value(s) * n + (l.degree.value(s) - 1) + delta;
                let total = total.clamp(ENC_OCTAVE_MIN * n, ENC_OCTAVE_MAX * n + n - 1);
                l.degree.set(s, Cell::Lock(total.rem_euclid(n) + 1));
                l.octave.set(s, Cell::Lock(total.div_euclid(n)));
                l.drum.set(s, Cell::Empty);
                l.on.set(s, Cell::Lock(1));
            }
            Param::Velocity => l.velocity.set(s, Cell::Lock((l.velocity.value(s) + delta).clamp(1, 127))),
            Param::Length => l.gate.set(s, Cell::Lock((l.gate.value(s) + delta).clamp(1, crate::model::MAX_GATE_TICKS))),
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
        let Some(l) = self.edited_loop() else { return false };
        self.preview(l).as_ref().unwrap_or(l).on.value(s) != 0
    }

    /// Ring position 0..127 for the current parameter's value of a step.
    fn ring(&self, s: usize) -> u8 {
        let Some(p) = self.edited_pattern() else { return 0 };
        let Some(l) = p.loops.get(self.loop_sel) else { return 0 };
        let v = match self.param {
            Param::On => l.on.value(s) * 127,
            Param::Note if l.drum.value(s) >= 0 => l.drum.value(s),
            Param::Note => p.home.note(l.degree.value(s), l.octave.value(s)) as i16,
            Param::Velocity => l.velocity.value(s),
            Param::Length => l.gate.value(s) * 127 / crate::model::MAX_GATE_TICKS,
            Param::Cc => match self.presets.current(Param::Cc) {
                Some(Value::Cc { cc, .. }) => l.cc_lane(cc).map_or(0, |x| x.value(s)),
                _ => 0,
            },
            Param::Event => l.events_at(s).len() as i16 * 127 / MAX_EVENTS as i16,
            Param::Ratchet => l.ratchet.value(s) * 127 / MAX_HITS,
        };
        v.clamp(0, 127) as u8
    }

    /// Sends rings and step lights for step mode, or dark rings elsewhere. The focused
    /// step's light blinks.
    pub fn refresh(&self, now: u64, fb: &mut impl FnMut(Feedback)) {
        let step = self.stepping();
        let blink = (now / BLINK_NS) % 2 == 0;
        for i in 0..ENCODERS.min(STEPS) {
            let lit = if self.step_focus == Some(i) { blink } else { self.step_on(i) };
            fb(Feedback::Ring { index: i as u8, value: if step { self.ring(i) } else { 0 } });
            fb(Feedback::EncoderLed { index: i as u8, on: step && lit });
        }
        fb(Feedback::TransportLed { which: Transport::StartStop, on: self.seq.is_running() });
        fb(Feedback::Tempo { bpm: ((self.seq.bpm_milli() + 500) / 1000) as u16 });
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
            View::Chain => self.draw_chain(sc),
            View::Song => self.draw_list(sc),
            View::Routing => self.draw_routing(sc),
            View::Rigs => self.draw_rigs(sc),
        }
        self.draw_settings(sc);
        self.draw_browse(sc);
        if !self.blockers.is_empty() {
            let y0 = MSG_ROW.saturating_sub(self.blockers.len().min(8) + 1);
            sc.text(2, y0, &format!("{:<60}", "Blocked by (clear these first):"), WHITE | BRIGHT, RED);
            for (i, b) in self.blockers.iter().take(8).enumerate() {
                sc.text(2, y0 + 1 + i, &format!(" {b:<59}"), WHITE | BRIGHT, RED);
            }
        }
        if let Some(e) = &self.entry {
            let label = match e.purpose {
                Purpose::Name { kind, how, .. } => format!(
                    "{} {}",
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
                Purpose::PatternSwing => format!("pattern swing {SWING_MIN}..{SWING_MAX}, - follows chain"),
                Purpose::ChainSwing => format!("chain swing {SWING_MIN}..{SWING_MAX}"),
                Purpose::PageName { .. } => "page name".into(),
                Purpose::LoopRename => "rename loop".into(),
                Purpose::LoopNote => "loop note: degree, or degree and octave (3 -1)".into(),
                Purpose::SongGrid => format!("song grid 1..{STEPS} steps"),
                Purpose::BlockStart => "block start step".into(),
                Purpose::BlockOffset => "steps after the grid line".into(),
                Purpose::BlockPause => "steps after the block before on its row".into(),
                Purpose::MarkStep => "marker step".into(),
                Purpose::LoopSwing => format!("loop swing {SWING_MIN}..{SWING_MAX}, - follows pattern"),
                Purpose::ModRate => "rate: beats (4, 0.25) or Hz (2hz)".into(),
                Purpose::ModDepth => "depth -1..1".into(),
                Purpose::ModOffset => "offset -1..1".into(),
                Purpose::SongTempo => "song tempo BPM".into(),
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
        // The chain (or the pattern being edited) that plays, and its grid cell like a bar
        // counter.
        let g = self.seq.timeline().grid.max(1);
        let cur = self.seq.current_step();
        let (name, cell, cells, step) = match (self.seq.part(), self.seq.source()) {
            (Some(p), src) => {
                let name = match src {
                    Source::Song(_) => self.project.name_of(Kind::Chain, p.chain),
                    Source::Pattern(id) => self.project.name_of(Kind::Pattern, id),
                };
                let r = cur - p.start;
                (name.unwrap_or("-"), r / g + 1, p.len.div_ceil(g), r % g + 1)
            }
            (None, _) => ("-", 0, 0, 0),
        };
        let name: String = name.chars().take(10).collect();
        let cue = self.seq.cue();
        let cue_cell = self.seq.timeline().part_at(cue).map_or(1, |p| (cue - p.start) / g + 1);
        let t = format!(
            "{} {:>5.1} BPM  {name:<10} {cell}/{cells}  step {step:>2}  cue {cue_cell}",
            if self.seq.is_running() { "PLAY " } else { "PAUSE" },
            self.seq.bpm_milli() as f64 / 1000.0,
        );
        sc.text(27, 0, &format!("{t:<w$}", w = W - 27), if self.seq.is_running() { GREEN | BRIGHT } else { WHITE }, BLACK);
        sc.text(0, 1, &"-".repeat(W), BLACK | BRIGHT, BLACK);
    }

    fn fkeys(&self, sc: &mut Screen) {
        let labels: [&str; 12] = match self.view {
            View::Home => ["Patt", "Chan", "Song", "Rout", "", "", "", "", "", "", "", "Set"],
            View::Manager(k) => {
                let filled = self.project.name_at(k, self.cursor[kind_index(k)]).is_some();
                [if filled { "Name" } else { "New" }, "Copy", "Pste", "Appd", "Focs", "Lib+", "Lib>", "", "+Pg", "-Pg", "", ""]
            }
            View::Library(_) => ["", "", "", "", "", "", "Open", "", "", "", "", ""],
            View::Loops => ["Add", "Del", "Grp+", "Grp", "", "", "Mute", "Solo", "", "", "", "Set"],
            View::Step => ["On", "Note", "Vel", "Len", "CC", "Evt", "Rtch", "Eucl", "", "Mute", "Solo", "Set"],
            View::Group => ["On", "Note", "Vel", "Len", "CC", "Evt", "Rtch", "Eucl", "Voic", "Mute", "Solo", "Set"],
            View::Routing => ["Add", "Del", "", "", "", "", "Rig+", "Rig>", "", "", "", "Set"],
            View::Rigs => [""; 12],
            View::Mods => ["On", "Shap", "Rate", "Dpth", "Offs", "Rtrg", "Rsd", "", "", "", "", ""],
            View::Song => ["Add", "Up", "Down", "Rpt", "", "", "", "", "", "", "", "Set"],
            View::Chain => ["Add", "", "", "Rpt", "LpIn", "LpOt", "Cue", "", "", "", "", "Set"],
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
            View::Chain => "Sh+< > mv",
            View::Song => "Del remove",
            View::Rigs => "Ret open",
            _ => "Esc back",
        };
        sc.text(W - 10, FKEY_ROW, hint, BLACK | BRIGHT, BLACK);
    }

    fn draw_home(&self, sc: &mut Screen) {
        let p = &self.project;
        let f = p.focus;
        let nm = |k: Kind, id: Id| p.name_of(k, id).unwrap_or("(empty)").to_string();
        sc.text(2, 3, "Mode: compose", WHITE, BLACK);
        sc.text(2, 4, &format!("Tempo: {:.1} BPM (song in focus)", p.tempo_milli() as f64 / 1000.0), WHITE, BLACK);
        sc.text(2, 5, &format!("Playing scale: {}", p.playing_scale().label()), WHITE, BLACK);
        sc.text(2, 7, "Focus", YELLOW | BRIGHT, BLACK);
        sc.text(4, 8, &format!("song    {}", nm(Kind::Song, f.song)), WHITE, BLACK);
        sc.text(4, 9, &format!("chain   {}", nm(Kind::Chain, f.chain)), WHITE, BLACK);
        sc.text(4, 10, &format!("pattern {}", nm(Kind::Pattern, f.pattern)), WHITE, BLACK);
        sc.text(2, 12, "Song sequence", YELLOW | BRIGHT, BLACK);
        for (i, r) in p.setlist.iter().take(MSG_ROW - 13).enumerate() {
            sc.text(4, 13 + i, &format!("{:>2}. {}", i + 1, nm(Kind::Song, *r)), WHITE, BLACK);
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
        let page = format!(" page {}/{} {:<9}", at.page + 1, p.page_count(k), p.page_label(k, at.page as usize));
        let (fg, bg) = if self.page_line { (BLACK, WHITE) } else { (WHITE, BLACK) };
        sc.text(0, 2, &page, fg, bg);
        let rest = format!("  focus {}", p.name_of(k, focus).unwrap_or("-"));
        sc.text(page.len(), 2, &rest, WHITE, BLACK);
        for slot in 0..SLOTS as u8 {
            let r = SlotRef { page: at.page, slot };
            let (x, y) = ((slot % 8) as usize * 10, 4 + (slot / 8) as usize * 2);
            let name = p.name_at(k, r);
            let focused = name.is_some() && p.id_at(k, r) == Some(focus);
            let (fg, bg) = if r == at && !self.page_line {
                (BLACK, if name.is_some() { WHITE } else { BLUE })
            } else if focused {
                (YELLOW | BRIGHT, BLACK)
            } else if name.is_some() {
                (WHITE, BLACK)
            } else {
                (BLACK | BRIGHT, BLACK)
            };
            sc.text(x, y, &format!("{:<9}", if focused { "*" } else { "" }), fg, bg);
            sc.text(x, y + 1, &format!("{:<9}", name.unwrap_or(".")), fg, bg);
        }
        if let Some(c) = &self.clip {
            sc.text(1, MSG_ROW - 1, &format!("clipboard: {} {}", c.kind().name(), c.name()), BLACK | BRIGHT, BLACK);
        }
    }

    fn draw_library(&self, k: Kind, sc: &mut Screen) {
        let rows = self.library.rows(k);
        sc.text(1, 2, &format!("open a {} into the cursor slot   (Up/Down, Return)", k.name()), WHITE, BLACK);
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
            &format!(
                "pattern {}   length {}   swing {}   home scale {}",
                p.name,
                p.length,
                p.swing.map_or(format!("{} (chain)", self.project.focused_swing()), |s| s.to_string()),
                p.home.label()
            ),
            WHITE,
            BLACK,
        );
        let rows = p.rows();
        if rows.is_empty() {
            sc.text(2, 4, "no loops: F1 adds a loop, F3 a group", BLACK | BRIGHT, BLACK);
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
                l.swing.map_or("-".into(), |s| s.to_string()),
                l.choke.map_or(String::new(), |c| format!("  choke {c}"))
            )
        };
        let solo = p.any_solo();
        let mark = |mute: bool, solo: bool| if solo { 'S' } else if mute { 'M' } else { ' ' };
        let (first, shown) = page(self.loop_row, 4);
        for (r, row) in rows.iter().enumerate().skip(first).take(shown) {
            let sel = r == self.loop_row;
            let (line, audible) = match row {
                LoopRow::Loop(i) | LoopRow::Voice(i) => {
                    let l = &p.loops[*i];
                    let indent = if matches!(row, LoopRow::Voice(_)) { "   " } else { " " };
                    (format!("{}{}", mark(l.mute, l.solo), loop_line(l, indent)), p.audible(*i, solo))
                }
                LoopRow::Group(g) => {
                    let gr = &p.groups[*g];
                    let line = format!("{} [{}]  group of {} voices", mark(gr.mute, gr.solo), gr.name, p.voices(*g).count());
                    (line, p.voices(*g).any(|v| p.audible(v, solo)))
                }
            };
            let fg = if sel {
                BLACK
            } else if !audible {
                BLACK | BRIGHT
            } else if matches!(row, LoopRow::Group(_)) {
                YELLOW | BRIGHT
            } else {
                WHITE
            };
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
        let at = self.seq.is_running().then(|| self.seq.step_in(self.edit)).flatten();
        let sel_row = voices.iter().position(|v| *v == self.loop_sel).unwrap_or(0);
        let (first, shown) = page(sel_row, 4);
        for (r, v) in voices.iter().enumerate().skip(first).take(shown) {
            let sel = *v == self.loop_sel;
            let preview = if sel { self.preview(&p.loops[*v]) } else { None };
            let l = preview.as_ref().unwrap_or(&p.loops[*v]);
            let y = 4 + r - first;
            sc.text(0, y, &format!("{:<8}", l.name.chars().take(8).collect::<String>()), if sel { BLACK } else { WHITE }, if sel { WHITE } else { BLACK });
            let head = at.map(|ps| (ps % l.length.max(1) as u64) as usize);
            for s in 0..STEPS {
                let inside = s < l.length as usize;
                let on = l.on.value(s) != 0;
                let focused = sel && self.step_focus == Some(s);
                let bg = if focused { YELLOW } else if head == Some(s) { BLUE } else { BLACK };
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
        self.draw_euclid(sc);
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
        let Some(song) = self.project.songs.get(self.edit) else { return };
        let title = format!("song {}   tempo {:.1} BPM   scale {}   grid {}", song.name, song.tempo_milli as f64 / 1000.0, song.scale.label(), song.grid);
        sc.text(1, 2, &title, WHITE, BLACK);
        if song.entries.is_empty() {
            sc.text(2, 4, "empty: F1 adds a chain", BLACK | BRIGHT, BLACK);
        }
        let (first, shown) = page(self.list_sel, 4);
        for (i, id) in song.entries.iter().enumerate().skip(first).take(shown) {
            let sel = i == self.list_sel;
            let line = format!(" {:>2}. {}", i + 1, self.project.name_of(Kind::Chain, *id).unwrap_or("(missing)"));
            sc.text(1, 4 + i - first, &format!("{line:<50}"), if sel { BLACK } else { WHITE }, if sel { WHITE } else { BLACK });
        }
    }

    /// The chain as a grid: one row per pattern page, one column per grid cell. Blocks show
    /// their pattern's name across their cells; `~` marks one off the grid.
    fn draw_chain(&self, sc: &mut Screen) {
        let Some(c) = self.edited_chain() else { return };
        let pr = &self.project;
        let g = self.cell_steps();
        let len = pr.chain_len(c);
        // A one-cell block shows 3 letters: the info line names the one under the cursor.
        let under = self.cursor_block().map(|i| c.blocks[i]).map_or(String::new(), |b| {
            format!("   > {} at step {}", pr.name_of(Kind::Pattern, b.pattern).unwrap_or("?"), b.start + 1)
        });
        sc.text(1, 2, &format!("chain {}   swing {}   grid {}   {} steps{under}", c.name, c.swing, g, len), WHITE, BLACK);
        const LABEL: usize = 11;
        const CW: usize = 4;
        let visible = (W - LABEL) / CW;
        let first = self.chain_cell.saturating_sub(visible - 1);
        let x_of = |cell: usize| LABEL + (cell - first) * CW;
        // Cell numbers, the playing cell and the markers on their cells.
        let playing = self.seq.part().filter(|p| p.chain == self.edit).map(|p| (self.seq.current_step() - p.start) / g);
        for cell in first..first + visible {
            let bg = if self.seq.is_running() && playing == Some(cell as u64) { BLUE } else { BLACK };
            sc.text(x_of(cell), 3, &format!("{:<4}", cell + 1), BLACK | BRIGHT, bg);
        }
        let mut marks = vec![String::new(); visible];
        for m in &c.marks {
            let cell = (m.step as u64 / g) as usize;
            if (first..first + visible).contains(&cell) {
                let ch = match m.kind {
                    Marker::LoopIn => "[",
                    Marker::LoopOut => "]",
                    Marker::Cue => "c",
                };
                marks[cell - first] += if m.step as u64 % g == 0 { ch.to_string() } else { format!("~{ch}") }.as_str();
            }
        }
        for (i, m) in marks.iter().enumerate() {
            sc.text(LABEL + i * CW, 4, &format!("{:<4}", m.chars().take(4).collect::<String>()), YELLOW | BRIGHT, BLACK);
        }
        let rows = pr.chain_rows(c);
        if rows.is_empty() {
            sc.text(2, 6, "empty: F1 adds a pattern", BLACK | BRIGHT, BLACK);
        }
        for (r, page) in rows.iter().enumerate().take(MSG_ROW - 6) {
            let y = 5 + r;
            let label: String = pr.page_label(Kind::Pattern, *page as usize).chars().take(LABEL - 1).collect();
            let silent = r >= MAX_ROWS;
            sc.text(0, y, &format!("{label:<w$}", w = LABEL), if silent { RED | BRIGHT } else { WHITE }, BLACK);
            for cell in first..first + visible {
                let cur = r == self.chain_row && cell == self.chain_cell;
                sc.text(x_of(cell), y, ".   ", if cur { BLACK } else { BLACK | BRIGHT }, if cur { YELLOW } else { BLACK });
            }
            let mut on_row: Vec<(usize, &crate::model::Block)> = c.blocks.iter().enumerate().filter(|(_, b)| pr.page_of(b.pattern) == Some(*page)).collect();
            on_row.sort_by_key(|(i, b)| (b.start, *i));
            for (n, (i, b)) in on_row.iter().enumerate() {
                let start = b.start as u64;
                let end = start + pr.pattern_len(b.pattern);
                let (c0, c1) = ((start / g) as usize, (end.div_ceil(g) as usize).max(start as usize / g as usize + 1));
                let (from, to) = (c0.max(first), c1.min(first + visible));
                if from >= to {
                    continue;
                }
                let sel = r == self.chain_row && self.cursor_block() == Some(*i);
                let name = pr.name_of(Kind::Pattern, b.pattern).unwrap_or("?");
                let text = format!("{}{}", if start % g != 0 { "~" } else { "" }, if from > c0 { "" } else { name });
                let w = (to - from) * CW - 1;
                let text: String = format!("{text:<w$}").chars().take(w).collect();
                let bg = if sel { YELLOW } else if n % 2 == 0 { GREEN } else { CYAN };
                sc.text(x_of(from), y, &text, BLACK, bg);
            }
        }
        if rows.len() > MAX_ROWS {
            sc.text(1, MSG_ROW - 1, &format!("only {MAX_ROWS} rows play at once: red rows are silent"), RED | BRIGHT, BLACK);
        }
    }

    fn step_text(&self, l: &Loop, s: usize) -> (String, bool) {
        let set = |c: Cell| c != Cell::Empty;
        match self.param {
            Param::On => ((if l.on.value(s) != 0 { "" } else { "." }).into(), set(l.on.cell(s))),
            Param::Note => (
                self.note_text(l, l.drum.value(s), l.degree.value(s), l.octave.value(s)),
                set(l.degree.cell(s)) || set(l.octave.cell(s)) || set(l.drum.cell(s)),
            ),
            Param::Velocity => (l.velocity.value(s).to_string(), set(l.velocity.cell(s))),
            Param::Length => (l.gate.value(s).to_string(), set(l.gate.cell(s))),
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
        let preview = self.preview(l);
        let l = preview.as_ref().unwrap_or(l);
        let at = self.seq.is_running().then(|| self.seq.step_in(self.edit)).flatten();
        let head = at.map(|ps| (ps % l.length.max(1) as u64) as usize);
        sc.text(
            1,
            2,
            &format!(
                "loop {} -> {}  len {}{}  | pattern {} len {}  home {}",
                l.name,
                l.dest,
                l.length,
                if l.solo { "  SOLO" } else if l.mute { "  MUTE" } else { "" },
                p.name,
                p.length,
                p.home.label()
            ),
            WHITE,
            BLACK,
        );
        let dims: Vec<String> = self.dims(self.param).iter().map(|d| d.label(self.presets.dim(*d))).collect();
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
            // The focused step's number is marked: cycling presets rewrites it.
            let (num_fg, num_bg) = if self.step_focus == Some(s) { (BLACK, YELLOW) } else { (num_fg, bg) };
            let val_fg = if !inside { BLACK | BRIGHT } else if set { WHITE | BRIGHT } else { CYAN };
            sc.text(x, y, &format!("{:<w$}", format!("{:>2}", s + 1), w = w - 1), num_fg, num_bg);
            let t: String = text.chars().take(w - 1).collect();
            // A step that is on shows as a solid bar across its field.
            let bar = self.param == Param::On && on;
            let val_bg = if bar { if inside { GREEN } else { WHITE } } else { bg };
            sc.text(x, y + 1, &format!("{t:<w$}", w = w - 1), val_fg, val_bg);
        }
        self.draw_selection(now, sc);
        self.draw_euclid(sc);
    }

    fn draw_euclid(&self, sc: &mut Screen) {
        let Some((e, field)) = self.euclid else { return };
        let (x, y, w) = (1, MSG_ROW - 5, 60);
        sc.frame(x, y, w, 3, "euclid", WHITE | BRIGHT, BLUE);
        let values = [("steps", e.steps), ("pulses", e.pulses.min(e.steps)), ("rotation", e.rotation % e.steps.max(1))];
        let mut cx = x + 2;
        for (i, (name, v)) in values.iter().enumerate() {
            let t = format!(" {name} {v} ");
            let cur = i == field;
            sc.text(cx, y + 1, &t, if cur { BLACK } else { WHITE | BRIGHT }, if cur { YELLOW } else { BLUE });
            cx += t.len() + 2;
        }
        sc.text(x, y + 3, " Tab field   step keys set   Return write   Esc discard ", BLACK | BRIGHT, BLACK);
    }

    /// Selection line: what each F-key's parameter writes right now (and in a group, the
    /// selected voice under F9), plus the open drawer.
    fn draw_selection(&self, now: u64, sc: &mut Screen) {
        for (i, prm) in Param::ALL.iter().enumerate() {
            let mut t = if *prm == Param::On { "tggl".into() } else { self.choice_label(*prm, self.presets.selected[i]) };
            for d in self.dims(*prm) {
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
        let heads: Vec<String> = match self.dims(prm) {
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

    /// The open settings box: a frame over the screen, one field per row.
    fn draw_settings(&self, sc: &mut Screen) {
        let Some(sel) = self.settings else { return };
        let fields = self.settings();
        let (x, y, w) = (18, 4, 48);
        sc.frame(x, y, w, fields.len() + 2, &format!("{} settings", self.settings_title()), WHITE | BRIGHT, BLUE);
        for (i, f) in fields.iter().enumerate() {
            let cur = i == sel;
            let line: String = format!(" {:<11} {}", f.label(), self.setting_value(*f)).chars().take(w - 2).collect();
            sc.text(x + 1, y + 1 + i, &format!("{line:<0$}", w - 2), if cur { BLACK } else { WHITE | BRIGHT }, if cur { YELLOW } else { BLUE });
        }
        sc.text(x, y + fields.len() + 2, " Up/Down field   Return change   Esc close ", BLACK | BRIGHT, BLACK);
    }

    fn draw_browse(&self, sc: &mut Screen) {
        let Some(b) = &self.browse else { return };
        let k = self.browse_kind();
        let rows = self.browse_rows(b);
        let title = match (b.page, &b.folder) {
            (Some(p), _) => format!("add {}: {}", k.name(), self.project.page_label(k, p)),
            (None, Some(f)) => format!("add {}: {f}/", k.name()),
            (None, None) => format!("add {}: pages", k.name()),
        };
        let (x, y, w) = (18, 4, 48);
        let max = MSG_ROW - y - 3;
        let first = b.sel.saturating_sub(max - 1);
        let shown = rows.len().clamp(1, max);
        sc.frame(x, y, w, shown + 2, &title, WHITE | BRIGHT, BLUE);
        if rows.is_empty() {
            sc.text(x + 1, y + 1, &format!("{:<1$}", " (empty page)", w - 2), WHITE, BLUE);
        }
        for (i, (name, _)) in rows.iter().enumerate().skip(first).take(shown) {
            let cur = i == b.sel;
            let line: String = format!(" {name}").chars().take(w - 2).collect();
            sc.text(x + 1, y + 1 + i - first, &format!("{line:<0$}", w - 2), if cur { BLACK } else { WHITE | BRIGHT }, if cur { YELLOW } else { BLUE });
        }
        let hint = match b.page {
            None => " Up/Down page   Return open   Esc back ",
            Some(_) if self.view == View::Chain => " Return at the cursor   Tab after the last on its row   Esc back ",
            Some(_) => " Up/Down select   Return add   Esc back ",
        };
        sc.text(x, y + shown + 2, hint, BLACK | BRIGHT, BLACK);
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
