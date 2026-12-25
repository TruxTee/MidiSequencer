//! The interface: a home screen of projects, then one assembly screen per level (project,
//! song, chain, pattern, loop or group editor), each with one F12 properties overlay. Further
//! sub-screens stack as overlays. Keys keep one role everywhere: arrows move the free cursor,
//! Return goes deeper, Esc goes back, `^` adds, Backspace deletes or clears, Tab shows more
//! or less detail, Space plays the level, PgUp/PgDn/Home/End/Del handle cue and loop.

mod actors;
mod draw;
mod editor;
mod fields;
mod overlay;
mod screens;

use crate::control::{Control, Feedback, Transport, ENCODERS};
use crate::keys::{self, KeyEvent, KeyKind};
use crate::library::Library;
use crate::model::*;
use crate::screen::Screen;
use crate::sequencer::{Event, Sequencer};
use crate::store::{Loaded, Store};
use overlay::Overlay;
use std::path::PathBuf;

/// What a level's assembly screen shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Home,
    Project,
    Song(Id),
    Chain(Id),
    Pattern(Id),
    Loop(Id, LoopRef),
    Group(Id, usize),
}

/// The operation cursor: pane 0 is the assembly area, pane 1 the right slice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cur {
    pub pane: usize,
    pub row: usize,
    pub col: usize,
    pub top: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Level {
    pub view: View,
    pub cur: Cur,
    /// Tab: the other amount of detail.
    pub tab: bool,
}

/// Keys after decoding modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Esc,
    Add,
    Back,
    Tab,
    Space,
    F(u8),
    Step(usize),
    Minus,
    Plus,
    Cue,
    ToCue,
    LoopIn,
    LoopOut,
    LoopSwitch,
    Char(char),
}

/// Autosave quiet time and the longest wait are main's; this many presses repeat-held keys.
const BLINK_NS: u64 = 250_000_000;

pub struct App {
    pub seq: Sequencer,
    /// The open project; an empty one on the home screen.
    pub project: Project,
    pub open: bool,
    pub store: Store,
    pub library: Library,
    /// An edit since the last save.
    pub dirty: bool,
    /// Files to write off the timing thread (library entries are written directly).
    pub writes: Vec<(PathBuf, Vec<u8>)>,
    /// Output ports seen, for the rig's port choice.
    pub ports: Vec<String>,
    default_rig: Vec<Instrument>,
    levels: Vec<Level>,
    overlays: Vec<Overlay>,
    shift: bool,
    /// Backspace held: step keys clear.
    clearing: bool,
    msg: String,
    projects: Vec<String>,
    func: Func,
}

impl App {
    pub fn new(store: Store, library: Library, seq: Sequencer, default_rig: Vec<Instrument>) -> App {
        let projects = store.projects();
        App {
            seq,
            project: Project::new("", Vec::new()),
            open: false,
            store,
            library,
            dirty: false,
            writes: Vec::new(),
            ports: Vec::new(),
            default_rig,
            levels: vec![Level { view: View::Home, cur: Cur::default(), tab: false }],
            overlays: Vec::new(),
            shift: false,
            clearing: false,
            msg: String::new(),
            projects,
            func: Func::On,
        }
    }

    fn level(&self) -> &Level {
        &self.levels[self.levels.len() - 1]
    }

    fn level_mut(&mut self) -> &mut Level {
        let n = self.levels.len() - 1;
        &mut self.levels[n]
    }

    fn cur(&self) -> Cur {
        self.level().cur
    }

    fn set_cur(&mut self, c: Cur) {
        self.level_mut().cur = c;
    }

    pub fn view(&self) -> View {
        self.level().view
    }

    /// Opens a level; ordered lists start on their first element, the chain on step 1.
    fn push(&mut self, view: View) {
        let row = if matches!(view, View::Chain(_)) { 0 } else { 1 };
        self.levels.push(Level { view, cur: Cur { row, ..Cur::default() }, tab: false });
    }

    fn say(&mut self, s: impl Into<String>) {
        self.msg = s.into();
    }

    /// The song and chain the current level was reached through.
    fn context(&self) -> (Option<Id>, Option<Id>) {
        let (mut song, mut chain) = (None, None);
        for l in &self.levels {
            match l.view {
                View::Song(s) => song = Some(s),
                View::Chain(c) => chain = Some(c),
                _ => {}
            }
        }
        (song, chain)
    }

    fn edited(&mut self) {
        self.dirty = true;
        self.seq.rebuild(&self.project);
    }

    // ------------------------------------------------------------------ projects

    pub fn open_project(&mut self, name: &str, now: u64, out: &mut impl FnMut(u64, Event)) -> bool {
        match self.store.load(name) {
            Loaded::Ok(p) => {
                self.project = *p;
                self.open = true;
                self.levels.truncate(1);
                self.push(View::Project);
                let _ = self.store.set_last(name);
                self.seq.set_source(Source::None, &self.project, now, out);
                self.say(format!("opened {name}"));
                true
            }
            Loaded::Missing => {
                self.say(format!("{name}: not found"));
                false
            }
            Loaded::Corrupt(p) => {
                self.say(format!("{name}: unreadable, moved to {}", p.display()));
                self.projects = self.store.projects();
                false
            }
        }
    }

    fn new_project(&mut self, name: &str, now: u64, out: &mut impl FnMut(u64, Event)) {
        let name = crate::store::clean_name(name);
        if name.is_empty() || self.store.exists(&name) {
            self.say("name empty or taken");
            return;
        }
        let mut p = Project::new(&name, self.default_rig.clone());
        let mut song = Song::new("song1");
        let chain = p.chains.add(Chain::new("chain1"));
        p.chain_book.put(0, chain);
        song.chains.push(chain);
        let s = p.songs.add(song);
        p.song_book.put(0, s);
        p.sequence.push(s);
        if let Err(e) = self.store.save(&p) {
            self.say(format!("cannot save: {e}"));
            return;
        }
        self.projects = self.store.projects();
        self.open_project(&name, now, out);
    }

    /// The open project's file and bytes, for the saver thread.
    pub fn save_job(&self) -> Option<(PathBuf, Vec<u8>)> {
        self.open.then(|| self.store.encode(&self.project).ok()).flatten()
    }

    fn close_project(&mut self, now: u64, out: &mut impl FnMut(u64, Event)) {
        self.seq.pause(now, out);
        if let Some(job) = self.save_job() {
            self.writes.push(job);
        }
        self.dirty = false;
        self.open = false;
        self.project = Project::new("", Vec::new());
        self.seq.set_source(Source::None, &self.project, now, out);
        self.levels.truncate(1);
        self.projects = self.store.projects();
    }

    // ------------------------------------------------------------------ keys

    fn decode(&mut self, k: KeyEvent) -> Option<Key> {
        use keys::*;
        if k.code == LSHIFT || k.code == RSHIFT {
            self.shift = k.kind != KeyKind::Release;
            return None;
        }
        if k.code == BACKSPACE {
            self.clearing = k.kind != KeyKind::Release;
        }
        if k.kind == KeyKind::Release {
            return None;
        }
        let typing = matches!(self.overlays.last(), Some(Overlay::Entry { .. }));
        Some(match k.code {
            UP => Key::Up,
            DOWN => Key::Down,
            LEFT => Key::Left,
            RIGHT => Key::Right,
            ENTER | KP_ENTER => Key::Enter,
            ESC => Key::Esc,
            CIRCUMFLEX => Key::Add,
            BACKSPACE => Key::Back,
            TAB => Key::Tab,
            SPACE if !typing => Key::Space,
            PAGE_UP => Key::Cue,
            PAGE_DOWN => Key::ToCue,
            HOME => Key::LoopIn,
            END => Key::LoopOut,
            DELETE => Key::LoopSwitch,
            c if !typing && keys::fkey(c).is_some() => Key::F(keys::fkey(c)?),
            F12 => Key::F(12),
            DASH if !typing => Key::Minus,
            // `+` sits right of ü on QWERTZ (code 27).
            27 if !typing => Key::Plus,
            c if !typing && keys::step_key(c).is_some_and(|s| s < STEPS) && self.stepping() => Key::Step(keys::step_key(c)?),
            c => Key::Char(keys::qwertz_char(c, self.shift)?),
        })
    }

    /// Whether step keys program steps: an editor with no overlay open.
    fn stepping(&self) -> bool {
        self.overlays.is_empty() && matches!(self.view(), View::Loop(..) | View::Group(..))
    }

    pub fn key(&mut self, k: KeyEvent, now: u64, out: &mut impl FnMut(u64, Event)) {
        let Some(key) = self.decode(k) else { return };
        if key != Key::Back || !self.clearing || k.kind == KeyKind::Press {
            self.msg.clear();
        }
        if key == Key::Space && self.open {
            self.play_level(now, out);
            return;
        }
        if !self.overlays.is_empty() {
            self.overlay_key(key, now, out);
            return;
        }
        match key {
            Key::F(12) if self.open => self.open_props(),
            Key::Cue | Key::LoopIn | Key::LoopOut | Key::LoopSwitch => self.marker_key(key),
            Key::ToCue => self.jump_cue(now, out),
            Key::Tab => {
                let l = self.level_mut();
                l.tab = !l.tab;
            }
            _ => self.level_key(key, now, out),
        }
    }

    fn level_key(&mut self, key: Key, now: u64, out: &mut impl FnMut(u64, Event)) {
        match self.view() {
            View::Home => self.home_key(key, now, out),
            View::Project => self.project_key(key, now, out),
            View::Song(id) => self.song_key(id, key),
            View::Chain(id) => self.chain_key(id, key),
            View::Pattern(id) => self.pattern_key(id, key),
            View::Loop(..) | View::Group(..) => self.editor_key(key),
        }
    }

    /// Esc on an assembly screen: back to the level above (the project screen exits home).
    fn back(&mut self, now: u64, out: &mut impl FnMut(u64, Event)) {
        match self.view() {
            View::Home => {}
            View::Project => self.close_project(now, out),
            _ => {
                self.levels.pop();
            }
        }
    }

    /// Moves the cursor within `rows` rows of the current pane, `cols` columns per row, and
    /// across to the other pane at the edges when `right_rows` > 0.
    fn move_cursor(&mut self, key: Key, rows: usize, cols: usize, right_rows: usize) {
        let mut c = self.cur();
        let (rows, cols) = if c.pane == 1 { (right_rows, 1) } else { (rows, cols) };
        match key {
            Key::Up => c.row = c.row.saturating_sub(1),
            Key::Down => c.row = (c.row + 1).min(rows.saturating_sub(1)),
            Key::Left if c.pane == 1 => {
                c.pane = 0;
                c.col = cols.saturating_sub(1).max(c.col);
            }
            Key::Left => c.col = c.col.saturating_sub(1),
            Key::Right if c.pane == 0 && c.col + 1 >= cols && right_rows > 0 => {
                c.pane = 1;
                c.row = c.row.min(right_rows - 1);
            }
            Key::Right if c.pane == 0 => c.col += 1,
            _ => {}
        }
        if c.pane == 0 {
            c.col = c.col.min(cols.saturating_sub(1));
        }
        self.set_cur(c);
    }

    // ------------------------------------------------------------------ transport and markers

    /// What Space plays on the current level.
    fn level_source(&self) -> Source {
        let (song, chain) = self.context();
        match self.view() {
            View::Home => Source::None,
            View::Project => Source::Project,
            View::Song(s) => Source::Song(s),
            View::Chain(c) => Source::Chain { chain: c, song },
            View::Pattern(p) | View::Loop(p, _) | View::Group(p, _) => Source::Pattern { pattern: p, chain, song },
        }
    }

    fn play_level(&mut self, now: u64, out: &mut impl FnMut(u64, Event)) {
        let src = self.level_source();
        if self.seq.source() != src {
            self.seq.pause(now, out);
            self.seq.set_source(src, &self.project, now, out);
            self.seq.play(now, out);
        } else if self.seq.is_running() {
            self.seq.pause(now, out);
        } else {
            self.seq.play(now, out);
        }
    }

    fn jump_cue(&mut self, now: u64, out: &mut impl FnMut(u64, Event)) {
        let src = self.level_source();
        if self.seq.source() != src {
            self.seq.set_source(src, &self.project, now, out);
        }
        self.seq.jump_to_cue(now, out);
    }

    /// The markers of the current level and the position the cursor's line stands for: its
    /// start, and its end for a loop out.
    fn marker_at(&self) -> Option<(u32, u32)> {
        let c = self.cur();
        if c.pane != 0 {
            return None;
        }
        match self.view() {
            View::Project | View::Song(_) => {
                let i = c.row.checked_sub(1)? as u32;
                Some((i, i + 1))
            }
            View::Chain(id) => {
                let lines = self.chain_lines(id);
                let at = *lines.get(c.row)?;
                let next = lines.get(c.row + 1).copied().unwrap_or(at + 1);
                Some((at as u32, next as u32))
            }
            _ => None,
        }
    }

    fn marks_mut(&mut self) -> Option<&mut Marks> {
        match self.view() {
            View::Project => Some(&mut self.project.marks),
            View::Song(id) => self.project.songs.get_mut(id).map(|s| &mut s.marks),
            View::Chain(id) => self.project.chains.get_mut(id).map(|c| &mut c.marks),
            _ => None,
        }
    }

    fn marker_key(&mut self, key: Key) {
        let at = self.marker_at();
        let Some(m) = self.marks_mut() else { return };
        match (key, at) {
            (Key::Cue, Some((s, _))) => m.toggle(Marker::Cue, s),
            (Key::LoopIn, Some((s, _))) => m.toggle(Marker::LoopIn, s),
            (Key::LoopOut, Some((_, e))) => m.toggle(Marker::LoopOut, e),
            (Key::LoopSwitch, _) => m.loop_off = !m.loop_off,
            _ => return,
        }
        self.edited();
    }

    /// The marker column for a line from `start` to `end`: `[`, `]`, `>` or blank.
    fn marker_sign(marks: &Marks, start: u32, end: u32) -> (char, bool) {
        let sign = if marks.has(Marker::Cue, start) {
            '>'
        } else if marks.has(Marker::LoopIn, start) {
            '['
        } else if marks.has(Marker::LoopOut, end) {
            ']'
        } else {
            ' '
        };
        (sign, marks.loop_off && sign != '>')
    }

    // ------------------------------------------------------------------ properties

    fn open_props(&mut self) {
        let form = match self.view() {
            View::Home => return,
            View::Project => fields::Form::Project,
            View::Song(id) => fields::Form::Song(id),
            View::Chain(id) => fields::Form::Chain(id),
            View::Pattern(id) => fields::Form::Pattern(id),
            View::Loop(p, r) => fields::Form::Loop(p, r),
            View::Group(p, item) => fields::Form::Group(p, item),
        };
        self.overlays.push(Overlay::Props { form, row: 0 });
    }

    // ------------------------------------------------------------------ controller

    pub fn control(&mut self, c: Control, now: u64, out: &mut impl FnMut(u64, Event), fb: &mut impl FnMut(Feedback)) {
        match c {
            Control::Transport { which: Transport::StartStop, pressed: true } | Control::Footswitch { index: 0, pressed: true } => {
                if self.open {
                    self.play_level(now, out);
                }
                fb(Feedback::TransportLed { which: Transport::StartStop, on: self.seq.is_running() });
            }
            Control::Tempo { delta } => {
                let song = self.seq.timeline().song_at(self.seq.current_step());
                let bpm = match song.and_then(|s| self.project.songs.get_mut(s)) {
                    Some(s) => {
                        let bpm = ((s.tempo_milli as i32 + 500) / 1000 + delta as i32).clamp(20, 300);
                        s.tempo_milli = bpm as u32 * 1000;
                        self.dirty = true;
                        bpm
                    }
                    None => ((self.seq.bpm_milli() as i32 + 500) / 1000 + delta as i32).clamp(20, 300),
                };
                self.seq.set_tempo(bpm as u32 * 1000);
                fb(Feedback::Tempo { bpm: bpm as u16 });
            }
            Control::EncoderTurn { index, delta } if (index as usize) < STEPS => {
                if self.encoder_turn(index as usize, delta as i16) {
                    self.edited();
                }
                self.refresh(now, fb);
            }
            Control::EncoderPush { index, pressed: true } if (index as usize) < STEPS => {
                if self.encoder_push(index as usize) {
                    self.edited();
                }
                self.refresh(now, fb);
            }
            _ => {}
        }
    }

    /// Rings show the cursor lane's step values, lights its gates (or set cells).
    pub fn refresh(&self, now: u64, fb: &mut impl FnMut(Feedback)) {
        let blink = (now / BLINK_NS).is_multiple_of(2);
        let playing = self.editor_play_step();
        for i in 0..ENCODERS.min(STEPS) {
            let (ring, lit) = self.encoder_state(i);
            let lit = if playing == Some(i) { lit != blink } else { lit };
            fb(Feedback::Ring { index: i as u8, value: ring });
            fb(Feedback::EncoderLed { index: i as u8, on: lit });
        }
        fb(Feedback::TransportLed { which: Transport::StartStop, on: self.seq.is_running() });
        fb(Feedback::Tempo { bpm: ((self.seq.bpm_milli() + 500) / 1000) as u16 });
    }

    // ------------------------------------------------------------------ drawing

    pub fn render(&self, now: u64, sc: &mut Screen) {
        sc.clear();
        self.header(sc);
        match self.view() {
            View::Home => self.draw_home(sc),
            View::Project => self.draw_project(sc),
            View::Song(id) => self.draw_song(id, sc),
            View::Chain(id) => self.draw_chain(id, sc),
            View::Pattern(id) => self.draw_pattern(id, sc),
            View::Loop(..) | View::Group(..) => self.draw_editor(now, sc),
        }
        self.footer(sc);
        for (i, o) in self.overlays.iter().enumerate() {
            self.draw_overlay(o, i + 1 == self.overlays.len(), sc);
        }
    }
}
