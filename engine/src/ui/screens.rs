//! The assembly screens above the editors: home (projects), project (song sequence), song
//! (chain list), chain (the vertical assembler) and pattern (loops and groups).

use super::draw::*;
use super::overlay::{Overlay, Place, Then};
use super::{App, Key, View};
use crate::library::Shelf;
use crate::model::*;
use crate::screen::*;
use crate::sequencer::Event;

/// A row of the pattern screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PRow {
    Origin,
    Item(usize),
    Voice(usize, usize),
}

/// Moves element `i` of an ordered list one place; returns its new index.
pub fn shift_in<T>(v: &mut [T], i: usize, up: bool) -> Option<usize> {
    let j = if up { i.checked_sub(1)? } else { i + 1 };
    (j < v.len() && i < v.len()).then(|| {
        v.swap(i, j);
        j
    })
}

/// Lines past a chain's end in the condensed view, enough for any screen.
const MAX_LINES: usize = 4096;

impl App {
    // ------------------------------------------------------------------ home

    pub(super) fn home_key(&mut self, key: Key, now: u64, out: &mut impl FnMut(u64, Event)) {
        let n = self.projects.len();
        match key {
            Key::Up | Key::Down => self.move_cursor(key, n, 1, 0),
            Key::Enter => {
                if let Some(name) = self.projects.get(self.cur().row).cloned() {
                    self.open_project(&name, now, out);
                }
            }
            Key::Add => self.overlays.push(Overlay::entry("new project", "", Then::NewProject)),
            Key::Back => {
                if let Some(name) = self.projects.get(self.cur().row).cloned() {
                    let q = format!("delete project {name}?");
                    self.overlays.push(Overlay::choice(&q, &["no", "yes"], Then::DeleteProject(name)));
                }
            }
            _ => {}
        }
    }

    pub(super) fn draw_home(&self, sc: &mut Screen) {
        let (x, y) = self.panes(sc, "projects", "", &[]);
        let c = self.cur();
        if self.projects.is_empty() {
            sc.text(x + 1, y, "no projects yet: ^ creates one", DIM, BLACK);
        }
        let top = scroll(c.row, c.top, BODY);
        for (i, name) in self.projects.iter().enumerate().skip(top).take(BODY) {
            Self::line(sc, x, y + i - top, W - 2, &format!(" {name}"), c.row == i && self.overlays.is_empty());
        }
    }

    // ------------------------------------------------------------------ ordered id lists

    /// Shared keys of the project's song sequence and a song's chain list.
    fn id_list_key(&mut self, key: Key, list: &mut Vec<Id>, right_rows: usize) -> Option<Id> {
        let c = self.cur();
        let n = list.len();
        match key {
            Key::Up | Key::Down if self.shift && c.pane == 0 && c.row >= 1 => {
                if let Some(j) = shift_in(list, c.row - 1, key == Key::Up) {
                    self.set_cur(super::Cur { row: j + 1, ..c });
                }
            }
            Key::Up | Key::Down | Key::Left | Key::Right => self.move_cursor(key, n + 1, 1, right_rows),
            Key::Enter if c.pane == 0 && c.row >= 1 => return list.get(c.row - 1).copied(),
            Key::Back if c.pane == 0 && c.row >= 1 && c.row <= n => {
                list.remove(c.row - 1);
                self.set_cur(super::Cur { row: c.row - 1, ..c });
            }
            _ => {}
        }
        None
    }

    fn draw_id_list(&self, sc: &mut Screen, w: usize, kind: Kind, list: &[Id], marks: &Marks) {
        let (x, y) = (1, TOP + 1);
        let c = self.cur();
        let top = scroll(c.row, c.top, BODY);
        let playing = self.seq.timeline();
        // The playhead: the entry the sequencer is in.
        let here = |id: Id| {
            self.seq.is_running()
                && match kind {
                    Kind::Song => playing.songs.len() > 1 && playing.song_at(self.seq.current_step()) == Some(id),
                    _ => playing.chain_at(self.seq.current_step()).is_some_and(|s| s.id == id),
                }
        };
        for row in top..(list.len() + 1).min(top + BODY) {
            let hi = c.pane == 0 && c.row == row && self.overlays.is_empty();
            if row == 0 {
                Self::line(sc, x, y, w, "  °", hi);
                continue;
            }
            let id = list[row - 1];
            let (sign, dim) = Self::marker_sign(marks, row as u32 - 1, row as u32);
            let s = format!("{sign} {:>3} {}", row, self.project.name_of(kind, id));
            Self::line(sc, x, y + row - top, w, &s, hi);
            if dim {
                sc.paint(x, y + row - top, 1, DIM, if hi { HI_BG } else { BLACK });
            }
            if here(id) && !hi {
                sc.paint(x + 2, y + row - top, 3, BLACK, PLAY_BG);
            }
        }
        // A playhead off screen shows as an arrow at the edge it lies beyond.
        match list.iter().position(|id| here(*id)).map(|i| i + 1) {
            Some(r) if r < top => sc.text(x + 1, y, "↑", GREEN | BRIGHT, BLACK),
            Some(r) if r >= top + BODY => sc.text(x + 1, y + BODY - 1, "↓", GREEN | BRIGHT, BLACK),
            _ => {}
        }
    }

    // ------------------------------------------------------------------ project

    pub(super) fn project_key(&mut self, key: Key, now: u64, out: &mut impl FnMut(u64, Event)) {
        match key {
            Key::Esc => self.back(now, out),
            Key::Add => {
                let at = self.cur().row;
                self.overlays.push(Overlay::book(Kind::Song, Place::Sequence(at)));
            }
            _ => {
                let mut list = std::mem::take(&mut self.project.sequence);
                let before = list.clone();
                let open = self.id_list_key(key, &mut list, 0);
                let changed = list != before;
                self.project.sequence = list;
                if changed {
                    self.edited();
                }
                if let Some(id) = open {
                    self.push(View::Song(id));
                }
            }
        }
    }

    pub(super) fn draw_project(&self, sc: &mut Screen) {
        self.panes(sc, "song sequence", "", &[]);
        self.draw_id_list(sc, W - 2, Kind::Song, &self.project.sequence, &self.project.marks);
    }

    // ------------------------------------------------------------------ song

    const SONG_SLICE: [&'static str; 2] = ["drivers sd1-sd8", "matrix 8x8"];

    pub(super) fn song_key(&mut self, id: Id, key: Key) {
        let c = self.cur();
        match key {
            Key::Esc => {
                self.levels.pop();
            }
            Key::Add if c.pane == 0 => self.overlays.push(Overlay::book(Kind::Chain, Place::SongChain(id, c.row))),
            Key::Enter if c.pane == 1 => {
                let o = if c.row == 0 { Overlay::SongDrivers { song: id, row: 0 } } else { Overlay::matrix(true, id) };
                self.overlays.push(o);
            }
            _ => {
                let Some(song) = self.project.songs.get_mut(id) else { return };
                let mut list = std::mem::take(&mut song.chains);
                let before = list.clone();
                let open = self.id_list_key(key, &mut list, Self::SONG_SLICE.len());
                let changed = list != before;
                if let Some(song) = self.project.songs.get_mut(id) {
                    song.chains = list;
                }
                if changed {
                    self.edited();
                }
                if let Some(ch) = open {
                    self.push(View::Chain(ch));
                }
            }
        }
    }

    pub(super) fn draw_song(&self, id: Id, sc: &mut Screen) {
        let Some(song) = self.project.songs.get(id) else { return };
        let slice: Vec<String> = Self::SONG_SLICE.iter().map(|s| format!(" {s}")).collect();
        self.panes(sc, "chains", "song", &slice);
        self.draw_id_list(sc, LEFT_W - 2, Kind::Chain, &song.chains, &song.marks);
    }

    // ------------------------------------------------------------------ chain

    /// The step each line of the chain assembler stands for. Condensed: line 0, every block
    /// start, then the end and song-grid units past it. Expanded (Tab): one line per step.
    pub(super) fn chain_lines(&self, id: Id) -> Vec<u64> {
        let Some(c) = self.project.chains.get(id) else { return vec![0] };
        let end = self.project.chain_len(c);
        let cur = self.cur();
        let need = (cur.row.max(cur.top) + BODY + 1).min(MAX_LINES);
        if self.level().tab {
            return (0..(end as usize).max(need) as u64).collect();
        }
        let mut lines: Vec<u64> = std::iter::once(0).chain(c.blocks.iter().map(|b| b.start as u64)).collect();
        lines.sort_unstable();
        lines.dedup();
        let grid = self.project.song_grid(self.context().0).max(1) as u64;
        let mut next = end;
        while lines.len() < need {
            if lines.last().is_none_or(|l| *l < next) {
                lines.push(next);
            }
            next += grid;
        }
        lines
    }

    /// The block on `track` that starts at `step`, else the one covering it (a later start on
    /// the same track cuts a block short).
    fn block_at(&self, chain: &Chain, step: u64, track: u8) -> Option<usize> {
        let on: Vec<usize> = (0..chain.blocks.len()).filter(|i| chain.blocks[*i].track == track).collect();
        if let Some(i) = on.iter().find(|i| chain.blocks[**i].start as u64 == step) {
            return Some(*i);
        }
        on.iter().copied().filter(|i| (chain.blocks[*i].start as u64) < step).max_by_key(|i| chain.blocks[*i].start).filter(|i| {
            let b = chain.blocks[*i];
            (b.start as u64 + self.project.pattern_len(b.pattern)) > step
        })
    }

    pub(super) fn chain_key(&mut self, id: Id, key: Key) {
        let Some(chain) = self.project.chains.get(id).cloned() else { return };
        let c = self.cur();
        let lines = self.chain_lines(id);
        let step = lines.get(c.row).copied().unwrap_or(0);
        let track = c.col as u8;
        match key {
            Key::Esc => {
                self.levels.pop();
            }
            Key::Add => self.overlays.push(Overlay::book(Kind::Pattern, Place::Block { chain: id, step: step as u32, track })),
            Key::Enter => {
                if let Some(i) = self.block_at(&chain, step, track) {
                    self.push(View::Pattern(chain.blocks[i].pattern));
                }
            }
            Key::Back => {
                if let Some(i) = self.block_at(&chain, step, track)
                    && let Some(ch) = self.project.chains.get_mut(id)
                {
                    ch.blocks.remove(i);
                    self.edited();
                }
            }
            Key::Up | Key::Down | Key::Left | Key::Right if self.shift => self.move_block(id, &chain, step, track, key),
            Key::Up | Key::Down | Key::Left | Key::Right => {
                let rows = if key == Key::Down { (c.row + 2).min(MAX_LINES) } else { lines.len() };
                self.move_cursor(key, rows, chain.tracks.max(1) as usize, 0);
            }
            _ => {}
        }
    }

    /// Shift + arrows: a block moves in time (a step expanded, a grid unit condensed) or
    /// between tracks; the cursor follows it.
    fn move_block(&mut self, id: Id, chain: &Chain, step: u64, track: u8, key: Key) {
        let Some(i) = chain.blocks.iter().position(|b| b.start as u64 == step && b.track == track) else { return };
        let b = chain.blocks[i];
        let unit = if self.level().tab { 1 } else { self.project.song_grid(self.context().0).max(1) as u32 };
        let (start, tr) = match key {
            Key::Up => (b.start.saturating_sub(unit), b.track),
            Key::Down => (b.start + unit, b.track),
            Key::Left => (b.start, b.track.saturating_sub(1)),
            _ => (b.start, (b.track + 1).min(chain.tracks.saturating_sub(1))),
        };
        if (start, tr) == (b.start, b.track) || chain.blocks.iter().any(|x| x.start == start && x.track == tr) {
            return;
        }
        if let Some(ch) = self.project.chains.get_mut(id) {
            ch.blocks.remove(i);
        }
        self.project.place(id, b.pattern, start, tr);
        self.edited();
        let lines = self.chain_lines(id);
        let mut c = self.cur();
        c.row = lines.iter().position(|l| *l == start as u64).unwrap_or(c.row);
        c.col = tr as usize;
        self.set_cur(c);
    }

    pub(super) fn draw_chain(&self, id: Id, sc: &mut Screen) {
        let Some(chain) = self.project.chains.get(id) else { return };
        let title = if self.level().tab { "chain: steps" } else { "chain: blocks" };
        let (x, y) = self.panes(sc, title, "", &[]);
        let tracks = chain.tracks.max(1) as usize;
        let tw = ((W - 2 - 7) / tracks).min(16);
        for t in 0..tracks {
            sc.text(x + 7 + t * tw, y, &fit(&format!("track {}", t + 1), tw), DIM, BLACK);
        }
        let lines = self.chain_lines(id);
        let c = self.cur();
        let h = BODY - 1;
        let top = scroll(c.row, c.top, h);
        let play = self.playing_here(Source::Chain { chain: id, song: self.context().0 }).then(|| self.seq.current_step());
        for (row, step) in lines.iter().enumerate().skip(top).take(h) {
            let yy = y + 1 + row - top;
            let next = lines.get(row + 1).copied().unwrap_or(step + 1);
            let (sign, dim) = Self::marker_sign(&chain.marks, *step as u32, next as u32);
            let here = play.is_some_and(|p| p >= *step && p < next);
            sc.text(x, yy, &format!("{:>5}", step + 1), if here { BLACK } else { FG }, if here { PLAY_BG } else { BLACK });
            sc.text(x + 5, yy, &sign.to_string(), if dim { DIM } else { YELLOW | BRIGHT }, BLACK);
            for t in 0..tracks {
                let starts = chain.blocks.iter().find(|b| b.start as u64 == *step && b.track as usize == t);
                let text = match starts {
                    Some(b) => self.project.patterns.name_of(b.pattern).to_string(),
                    None if self.block_at(chain, *step, t as u8).is_some() => if self.level().tab { "!" } else { "|" }.into(),
                    None => "·".into(),
                };
                let hi = c.row == row && c.col == t && self.overlays.is_empty();
                Self::line(sc, x + 7 + t * tw, yy, tw - 1, &text, hi);
            }
        }
        if let Some(p) = play {
            let first = lines.get(top).copied().unwrap_or(0);
            let last = lines.get((top + h).min(lines.len()) - 1).copied().unwrap_or(0);
            if p < first {
                sc.text(x, y, "  ↑", GREEN | BRIGHT, BLACK);
            } else if p > last {
                sc.text(x, y + h, "  ↓", GREEN | BRIGHT, BLACK);
            }
        }
    }

    /// Whether the sequencer plays `src` right now.
    pub(super) fn playing_here(&self, src: Source) -> bool {
        self.seq.is_running() && self.seq.source() == src
    }

    // ------------------------------------------------------------------ pattern

    pub(super) fn pattern_rows(p: &Pattern) -> Vec<PRow> {
        let mut rows = vec![PRow::Origin];
        for (i, item) in p.items.iter().enumerate() {
            rows.push(PRow::Item(i));
            if let Item::Group(g) = item {
                rows.extend((0..g.voices.len()).map(|v| PRow::Voice(i, v)));
            }
        }
        rows
    }

    pub(super) fn pattern_key(&mut self, id: Id, key: Key) {
        let Some(p) = self.project.patterns.get(id) else { return };
        let rows = Self::pattern_rows(p);
        let c = self.cur();
        let row = rows.get(c.row).copied().unwrap_or(PRow::Origin);
        match key {
            Key::Esc => {
                self.levels.pop();
            }
            Key::Enter if c.pane == 1 => self.overlays.push(Overlay::matrix(false, id)),
            Key::Add if c.pane == 0 => {
                let items = ["new loop", "new group", "library", "copy"];
                self.overlays.push(Overlay::choice("add", &items, Then::PatternAdd(id, row)));
            }
            Key::Enter => self.pattern_enter(id, row, c.col),
            Key::Back if c.pane == 0 => {
                let Some(p) = self.project.patterns.get_mut(id) else { return };
                match row {
                    PRow::Item(i) => drop(p.items.remove(i)),
                    PRow::Voice(i, v) => {
                        if let Some(g) = p.group_mut(i) {
                            g.voices.remove(v);
                        }
                    }
                    PRow::Origin => return,
                }
                self.set_cur(super::Cur { row: c.row - 1, ..c });
                self.edited();
            }
            Key::Up | Key::Down if self.shift && c.pane == 0 => {
                let up = key == Key::Up;
                let Some(p) = self.project.patterns.get_mut(id) else { return };
                let moved = match row {
                    PRow::Item(i) => shift_in(&mut p.items, i, up).map(PRow::Item),
                    PRow::Voice(i, v) => p.group_mut(i).and_then(|g| shift_in(&mut g.voices, v, up)).map(|j| PRow::Voice(i, j)),
                    PRow::Origin => None,
                };
                if let Some(m) = moved {
                    let rows = Self::pattern_rows(self.project.patterns.get(id).unwrap_or(&Pattern::new("", Scale::C_MAJOR, 1)));
                    let r = rows.iter().position(|x| *x == m).unwrap_or(c.row);
                    self.set_cur(super::Cur { row: r, ..c });
                    self.edited();
                }
            }
            Key::Up | Key::Down | Key::Left | Key::Right => self.move_cursor(key, rows.len(), 3, 1),
            _ => {}
        }
    }

    /// Return on the pattern screen: M and S toggle, the name opens its editor.
    fn pattern_enter(&mut self, id: Id, row: PRow, col: usize) {
        let Some(p) = self.project.patterns.get_mut(id) else { return };
        let (mute, solo) = match row {
            PRow::Origin => return,
            PRow::Item(i) => match &mut p.items[i] {
                Item::Loop(l) => (&mut l.mute, &mut l.solo),
                Item::Group(g) => (&mut g.mute, &mut g.solo),
            },
            PRow::Voice(i, v) => match p.group_mut(i).and_then(|g| g.voices.get_mut(v)) {
                Some(l) => (&mut l.mute, &mut l.solo),
                None => return,
            },
        };
        match col {
            0 => *mute = !*mute,
            1 => *solo = !*solo,
            _ => {
                let view = match row {
                    PRow::Item(i) if matches!(p.items[i], Item::Group(_)) => View::Group(id, i),
                    PRow::Item(i) => View::Loop(id, LoopRef { item: i, voice: None }),
                    PRow::Voice(i, v) => View::Loop(id, LoopRef { item: i, voice: Some(v) }),
                    PRow::Origin => return,
                };
                self.push(view);
                self.level_mut().cur.row = 1;
                self.level_mut().cur.col = 1;
            }
        }
    }

    pub(super) fn draw_pattern(&self, id: Id, sc: &mut Screen) {
        let Some(p) = self.project.patterns.get(id) else { return };
        let (x, y) = self.panes(sc, "loops", "pattern", &[" matrix 4x4".to_string()]);
        let rows = Self::pattern_rows(p);
        let c = self.cur();
        let top = scroll(c.row, c.top, BODY);
        let w = LEFT_W - 2;
        let ms = |m: bool, s: bool| (if m { "M" } else { "·" }, if s { "S" } else { "·" });
        for (r, row) in rows.iter().enumerate().skip(top).take(BODY) {
            let yy = y + r - top;
            let hi = |col: usize| c.pane == 0 && c.row == r && c.col == col && self.overlays.is_empty();
            let (m, s, name) = match *row {
                PRow::Origin => {
                    Self::line(sc, x, yy, w, "    °", c.pane == 0 && c.row == r && self.overlays.is_empty());
                    continue;
                }
                PRow::Item(i) => match &p.items[i] {
                    Item::Loop(l) => {
                        let (m, s) = ms(l.mute, l.solo);
                        (m, s, format!("{:<12} {:<10} {:>2} st", l.name, l.instrument, l.length))
                    }
                    Item::Group(g) => {
                        let (m, s) = ms(g.mute, g.solo);
                        (m, s, format!("{:<12} group of {}", g.name, g.voices.len()))
                    }
                },
                PRow::Voice(i, v) => {
                    let Some(l) = p.group(i).and_then(|g| g.voices.get(v)) else { continue };
                    let (m, s) = ms(l.mute, l.solo);
                    (m, s, format!("  {:<10} {:<10} {:>2} st", l.name, l.instrument, l.length))
                }
            };
            Self::line(sc, x + 1, yy, 1, m, hi(0));
            Self::line(sc, x + 3, yy, 1, s, hi(1));
            Self::line(sc, x + 5, yy, w - 5, &name, hi(2));
        }
    }

    /// Adds a new loop, group, library pick or copy after the pattern row `row`.
    pub(super) fn pattern_add(&mut self, id: Id, row: PRow, what: usize) {
        if what == 2 {
            self.overlays.push(Overlay::library(&[Shelf::Loop, Shelf::Group], Place::Item(id, row)));
            return;
        }
        if what == 3 {
            self.pattern_copy(id, row);
            return;
        }
        let inst = self.project.rig.first().cloned();
        let sent = |mut l: Loop| {
            if let Some(i) = &inst {
                l.send_to(i, false);
            }
            l
        };
        let Some(p) = self.project.patterns.get_mut(id) else { return };
        if p.voice_count() >= MAX_LOOPS {
            self.say(format!("a pattern holds at most {MAX_LOOPS} loops"));
            return;
        }
        let len = p.length;
        let names: Vec<String> = p.voices().map(|(_, l, _)| l.name.clone()).collect();
        let free = |base: &str| {
            let mut n = base.to_string();
            for _ in 0..1000 {
                if !names.contains(&n) {
                    break;
                }
                n = next_name(&n);
            }
            n
        };
        let in_group = match row {
            PRow::Voice(i, v) => Some((i, v + 1)),
            PRow::Item(i) if matches!(p.items[i], Item::Group(_)) => Some((i, 0)),
            _ => None,
        };
        let view = match (what, in_group) {
            (0, Some((i, v))) => {
                let voice = sent(Group::voice(&free("voice1"), "", len));
                let Some(g) = p.group_mut(i) else { return };
                g.voices.insert(v.min(g.voices.len()), voice);
                View::Loop(id, LoopRef { item: i, voice: Some(v.min(g.voices.len() - 1)) })
            }
            _ => {
                let at = match row {
                    PRow::Origin => 0,
                    PRow::Item(i) | PRow::Voice(i, _) => i + 1,
                };
                if what == 0 {
                    p.items.insert(at, Item::Loop(sent(Loop::new(&free("loop1"), "", len))));
                    View::Loop(id, LoopRef { item: at, voice: None })
                } else {
                    let mut g = Group::new(&free("group1"));
                    g.voices.push(sent(Group::voice(&free("voice1"), "", len)));
                    p.items.insert(at, Item::Group(g));
                    View::Group(id, at)
                }
            }
        };
        self.edited();
        self.push(view);
        self.level_mut().cur.col = 1;
    }

    /// A copy of the loop, voice or group on `row`, auto-renamed, below the original; it opens
    /// in its editor. Mute and solo are not copied.
    fn pattern_copy(&mut self, id: Id, row: PRow) {
        let Some(p) = self.project.patterns.get_mut(id) else { return };
        let mut names: Vec<String> = p.voices().map(|(_, l, _)| l.name.clone()).collect();
        names.extend(p.items.iter().filter_map(|it| if let Item::Group(g) = it { Some(g.name.clone()) } else { None }));
        let mut fresh = |base: &str| {
            let mut n = base.to_string();
            for _ in 0..1000 {
                if !names.contains(&n) {
                    break;
                }
                n = next_name(&n);
            }
            names.push(n.clone());
            n
        };
        let quiet = |mut l: Loop, name: String| {
            l.name = name;
            l.mute = false;
            l.solo = false;
            l
        };
        let adds = match row {
            PRow::Item(i) => p.group(i).map_or(1, |g| g.voices.len()),
            _ => 1,
        };
        if p.voice_count() + adds > MAX_LOOPS {
            self.say(format!("a pattern holds at most {MAX_LOOPS} loops"));
            return;
        }
        let view = match row {
            PRow::Origin => {
                self.say("nothing to copy here: pick a loop or group");
                return;
            }
            PRow::Voice(i, v) => {
                let Some(g) = p.group_mut(i) else { return };
                let Some(l) = g.voices.get(v).cloned() else { return };
                let name = fresh(&l.name);
                g.voices.insert(v + 1, quiet(l, name));
                View::Loop(id, LoopRef { item: i, voice: Some(v + 1) })
            }
            PRow::Item(i) => match p.items[i].clone() {
                Item::Loop(l) => {
                    let name = fresh(&l.name);
                    p.items.insert(i + 1, Item::Loop(quiet(l, name)));
                    View::Loop(id, LoopRef { item: i + 1, voice: None })
                }
                Item::Group(mut g) => {
                    g.name = fresh(&g.name);
                    g.mute = false;
                    g.solo = false;
                    g.voices = g.voices.into_iter().map(|v| {
                        let name = fresh(&v.name);
                        quiet(v, name)
                    }).collect();
                    p.items.insert(i + 1, Item::Group(g));
                    View::Group(id, i + 1)
                }
            },
        };
        self.edited();
        self.push(view);
        self.level_mut().cur.col = 1;
    }
}
