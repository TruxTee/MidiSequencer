//! Properties and settings as field tables: each form lists its fields (label, value text,
//! how Return edits it), and one function writes an edited value back. Overlays for
//! properties, instruments, parts, lane settings and matrix links all use them.

use super::editor::parse_cell;
use super::overlay::{Input, Overlay, PartList, Place, Stored, Then};
use super::{App, View};
use crate::library::Shelf;
use crate::model::*;
use crate::sequencer::Event;

/// The CC lane settings row that sends the controller once, for MIDI learn.
pub const SEND_FOR_LEARN: &str = "send for learn";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Project,
    Song(Id),
    Chain(Id),
    Pattern(Id),
    Loop(Id, LoopRef),
    Group(Id, usize),
    Lane(Id, LoopRef, usize),
    Instrument(usize),
    Part(PartList, usize),
    SongDriver(Id, usize),
    Link(Id, LoopRef, usize),
}

/// How Return edits a field.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Text,
    Num(i32, i32),
    /// A number, or empty for "follow" (swings that follow the level above).
    Follow(i32, i32),
    Choice(Vec<String>),
    Param(ParamDef),
    /// Opens a sub-screen or does something.
    Act,
    /// Shown only.
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub label: &'static str,
    pub value: String,
    pub edit: Edit,
}

fn f(label: &'static str, value: impl Into<String>, edit: Edit) -> Field {
    Field { label, value: value.into(), edit }
}

const OFF_ON: [&str; 2] = ["off", "on"];

fn names(xs: &[&str]) -> Vec<String> {
    xs.iter().map(|s| s.to_string()).collect()
}

fn opt(v: Option<u8>, none: &str) -> String {
    v.map_or(none.to_string(), |x| x.to_string())
}

/// Bus choices of a link: none, the pattern's 4 buses, the song's 8.
fn bus_names(input: bool) -> Vec<String> {
    let (p, s) = if input { ("pin", "in") } else { ("pout", "out") };
    let mut v = vec!["none".to_string()];
    v.extend((1..=PATTERN_BUSES).map(|i| format!("{p}{i}")));
    v.extend((1..=SONG_BUSES).map(|i| format!("{s}{i}")));
    v
}

fn bus_index(l: Option<&Link>) -> usize {
    l.map_or(0, |l| if l.song { 1 + PATTERN_BUSES + l.bus as usize } else { 1 + l.bus as usize })
}

fn bus_of(i: usize, gain: i16) -> Option<Link> {
    match i {
        0 => None,
        i if i <= PATTERN_BUSES => Some(Link { song: false, bus: (i - 1) as u8, gain }),
        i => Some(Link { song: true, bus: (i - 1 - PATTERN_BUSES).min(SONG_BUSES - 1) as u8, gain }),
    }
}

impl App {
    /// The setting range a system lane of voice `vi` writes.
    pub(super) fn sc_def(&self, r: ScRef, vi: usize) -> Option<ParamDef> {
        let l = self.voice(vi)?;
        let (song, _) = self.context();
        let group = match self.voice_ref(vi) {
            Some((p, LoopRef { item, voice: Some(_) })) => self.project.patterns.get(p).and_then(|x| x.group(item)),
            _ => None,
        };
        let part = match r {
            ScRef::Driver(k, _) => l.drivers.as_ref().and_then(|d| d.get(k as usize)).map(|d| d.kind.params()),
            ScRef::GroupDriver(k, _) => group.and_then(|g| g.drivers.get(k as usize)).map(|d| d.kind.params()),
            ScRef::SongDriver(k, _) => song.and_then(|s| self.project.songs.get(s)).and_then(|s| s.drivers.get(k as usize).copied().flatten()).map(|d| d.kind.params()),
            ScRef::Gen(k, _) => l.generators.get(k as usize).map(|g| g.part.kind.params()),
            ScRef::Effect(k, _) => l.effects.get(k as usize).map(|e| e.kind.params()),
            _ => None,
        };
        r.def(part)
    }

    /// Every setting a system lane in voice `vi` can write, and the triggers.
    pub(super) fn sc_choices(&self, vi: usize) -> Vec<(String, LaneKind)> {
        let mut v: Vec<ScRef> = vec![ScRef::Tempo, ScRef::ChainSwing, ScRef::PatternSwing, ScRef::LoopSwing];
        let Some(l) = self.voice(vi) else { return Vec::new() };
        let parts = |v: &mut Vec<ScRef>, n: usize, on: fn(u8) -> ScRef, p: fn(u8, u8) -> ScRef, count: &dyn Fn(usize) -> usize| {
            for k in 0..n.min(MAX_DRIVERS) {
                v.push(on(k as u8));
                v.extend((0..count(k)).map(|i| p(k as u8, i as u8)));
            }
        };
        if let Some(d) = &l.drivers {
            parts(&mut v, d.len(), ScRef::DriverOn, ScRef::Driver, &|k| d[k].kind.params().len());
        }
        if let Some((p, LoopRef { item, voice: Some(_) })) = self.voice_ref(vi)
            && let Some(g) = self.project.patterns.get(p).and_then(|x| x.group(item))
        {
            parts(&mut v, g.drivers.len(), ScRef::GroupDriverOn, ScRef::GroupDriver, &|k| g.drivers[k].kind.params().len());
        }
        if let Some(s) = self.context().0.and_then(|s| self.project.songs.get(s)) {
            for (k, d) in s.drivers.iter().enumerate() {
                if let Some(d) = d {
                    v.push(ScRef::SongDriverOn(k as u8));
                    v.extend((0..d.kind.params().len()).map(|i| ScRef::SongDriver(k as u8, i as u8)));
                }
            }
        }
        let g = &l.generators;
        parts(&mut v, g.len(), ScRef::GenOn, ScRef::Gen, &|k| g[k].part.kind.params().len());
        let e = &l.effects;
        parts(&mut v, e.len(), ScRef::EffectOn, ScRef::Effect, &|k| e[k].kind.params().len());
        for i in 0..PATTERN_BUSES {
            v.extend((0..PATTERN_BUSES).map(|o| ScRef::PatternCross(i as u8, o as u8)));
        }
        for i in 0..SONG_BUSES {
            v.extend((0..SONG_BUSES).map(|o| ScRef::SongCross(i as u8, o as u8)));
        }
        let mut out: Vec<(String, LaneKind)> = v.into_iter().map(|r| (self.sc_name(r, l), LaneKind::Sc(r))).collect();
        out.extend((0..l.generators.len()).map(|k| (TrigRef::Reseed(k as u8).label(), LaneKind::Trigger(TrigRef::Reseed(k as u8)))));
        out
    }

    /// A controller's name with the setting's own name where there is one.
    fn sc_name(&self, r: ScRef, l: &Loop) -> String {
        let param = |params: &[ParamDef], i: u8| params.get(i as usize).map_or("?", |d| d.name);
        match r {
            ScRef::Driver(k, i) => l.drivers.as_ref().and_then(|d| d.get(k as usize)).map_or(r.label(), |d| format!("drv{} {}", k + 1, param(d.kind.params(), i))),
            ScRef::Gen(k, i) => l.generators.get(k as usize).map_or(r.label(), |g| format!("gen{} {}", k + 1, param(g.part.kind.params(), i))),
            ScRef::Effect(k, i) => l.effects.get(k as usize).map_or(r.label(), |e| format!("fx{} {}", k + 1, param(e.kind.params(), i))),
            _ => r.label(),
        }
    }

    fn scale_choices(&self) -> Vec<String> {
        let mut v: Vec<String> = ScaleKind::ALL.iter().map(|k| k.name().to_string()).collect();
        for t in &self.project.tunings {
            v.push(format!("{}.scl", t.name));
        }
        for (name, t) in crate::library::scala_files(self.store.root()) {
            if t.is_ok() && !v.contains(&format!("{name}.scl")) {
                v.push(format!("{name}.scl"));
            }
        }
        v
    }

    fn part_fields<K: PartKind>(p: &Part<K>) -> Vec<Field> {
        let mut v = vec![f("on", OFF_ON[p.on as usize], Edit::Choice(names(&OFF_ON)))];
        for (i, d) in p.kind.params().iter().enumerate().take(P) {
            v.push(f(d.name, d.text(p.get(i)), Edit::Param(*d)));
        }
        v
    }

    pub(super) fn fields(&self, form: Form) -> Vec<Field> {
        let pr = &self.project;
        let store = || f("store in library", "", Edit::Act);
        match form {
            Form::Project => vec![
                f("name", pr.name.clone(), Edit::None),
                f("rig", format!("{} instruments", pr.rig.len()), Edit::Act),
                f("store rig in library", "", Edit::Act),
                f("open rig from library", "", Edit::Act),
                f("store presets in library", "", Edit::Act),
                f("open presets from library", "", Edit::Act),
            ],
            Form::Song(id) => {
                let Some(s) = pr.songs.get(id) else { return Vec::new() };
                let (root, scale) = match &s.scale {
                    SongScale::Builtin(x) => (NOTE_NAMES[x.root as usize % 12].to_string(), x.kind.name().to_string()),
                    SongScale::Scala { tuning, root_millihz } => (format!("{:.1}hz", *root_millihz as f32 / 1000.0), format!("{tuning}.scl")),
                };
                vec![
                    f("name", s.name.clone(), Edit::Text),
                    f("tempo", format!("{:.1}", s.tempo_milli as f32 / 1000.0), Edit::Num(20, 300)),
                    f("root", root, Edit::Text),
                    f("scale", scale, Edit::Choice(self.scale_choices())),
                    f("grid", s.grid.to_string(), Edit::Num(1, STEPS as i32)),
                    store(),
                ]
            }
            Form::Chain(id) => {
                let Some(c) = pr.chains.get(id) else { return Vec::new() };
                vec![
                    f("name", c.name.clone(), Edit::Text),
                    f("tracks", c.tracks.to_string(), Edit::Num(1, MAX_TRACKS as i32)),
                    f("swing", c.swing.to_string(), Edit::Num(SWING_MIN as i32, SWING_MAX as i32)),
                    store(),
                ]
            }
            Form::Pattern(id) => {
                let Some(p) = pr.patterns.get(id) else { return Vec::new() };
                vec![
                    f("name", p.name.clone(), Edit::Text),
                    f("length", p.length.to_string(), Edit::Num(1, STEPS as i32)),
                    f("swing", opt(p.swing, "chain"), Edit::Follow(SWING_MIN as i32, SWING_MAX as i32)),
                    f("home root", NOTE_NAMES[p.home.root as usize % 12], Edit::Choice(names(&NOTE_NAMES))),
                    f("home scale", p.home.kind.name(), Edit::Choice(ScaleKind::ALL.iter().map(|k| k.name().to_string()).collect())),
                    store(),
                ]
            }
            Form::Loop(p, r) => {
                let Some(pat) = pr.patterns.get(p) else { return Vec::new() };
                let Some(l) = pat.get(r) else { return Vec::new() };
                let group = r.voice.and_then(|_| pat.group(r.item)).map_or("none".to_string(), |g| g.name.clone());
                let note = l.lanes.iter().find(|x| x.kind == LaneKind::Note).map_or("-".into(), |x| super::editor::cell_entry_text(x.kind, &x.default, &self.voice_drums(p, r)));
                vec![
                    f("name", l.name.clone(), Edit::Text),
                    f("destination", l.instrument.clone(), Edit::Choice(pr.rig.iter().map(|i| i.name.clone()).collect())),
                    f("length", l.length.to_string(), Edit::Num(1, STEPS as i32)),
                    f("swing", opt(l.swing, "pattern"), Edit::Follow(SWING_MIN as i32, SWING_MAX as i32)),
                    f("choke", opt(l.choke, "none"), Edit::Follow(1, 8)),
                    f("group", group, Edit::Choice(std::iter::once("none".to_string()).chain(pat.items.iter().filter_map(|it| match it {
                        Item::Group(g) => Some(g.name.clone()),
                        Item::Loop(_) => None,
                    })).collect())),
                    f("note", note, Edit::Text),
                    store(),
                ]
            }
            Form::Group(p, item) => {
                let Some(g) = pr.patterns.get(p).and_then(|x| x.group(item)) else { return Vec::new() };
                vec![f("name", g.name.clone(), Edit::Text), store()]
            }
            Form::Lane(p, r, li) => {
                let Some(lane) = pr.patterns.get(p).and_then(|x| x.get(r)).and_then(|l| l.lanes.get(li)) else { return Vec::new() };
                let drivers = lane.drivers.as_ref().map_or("loop's".to_string(), |d| format!("{} own", d.len()));
                let mut v = vec![
                    f("default", super::editor::cell_entry_text(lane.kind, &lane.default, &self.voice_drums(p, r)), Edit::Text),
                    f("drivers", drivers, Edit::Act),
                    f("follow loop drivers", "", Edit::Act),
                ];
                if matches!(lane.kind, LaneKind::Cc(_)) {
                    v.push(f(SEND_FOR_LEARN, "", Edit::Act));
                }
                v
            }
            Form::Instrument(i) => {
                let Some(x) = pr.rig.get(i) else { return Vec::new() };
                let mut ports = vec![x.port.clone()];
                ports.extend(self.ports.iter().map(|p| crate::ports::stable_name(p).to_string()).filter(|p| *p != x.port));
                vec![
                    f("name", x.name.clone(), Edit::Text),
                    f("port", x.port.clone(), Edit::Choice(ports)),
                    f("channel", x.channel.to_string(), Edit::Num(1, 16)),
                    f("voices", if x.poly { "poly" } else { "mono" }, Edit::Choice(names(&["mono", "poly"]))),
                    f("drum map", format!("{} sounds", x.drums.len()), Edit::None),
                    f("tune by bend", OFF_ON[x.bend_tune as usize], Edit::Choice(names(&OFF_ON))),
                    f("bend range", x.bend_range.to_string(), Edit::Num(1, 24)),
                ]
            }
            Form::Part(list, k) => self.list_part_fields(list, k),
            Form::SongDriver(s, k) => pr.songs.get(s).and_then(|s| s.drivers.get(k).copied().flatten()).map_or(Vec::new(), |d| Self::part_fields(&d)),
            Form::Link(p, r, li) => {
                let Some(lane) = pr.patterns.get(p).and_then(|x| x.get(r)).and_then(|l| l.lanes.get(li)) else { return Vec::new() };
                let take = lane.takes.first();
                vec![
                    f("send", bus_names(true)[bus_index(lane.send.as_ref())].clone(), Edit::Choice(bus_names(true))),
                    f("send gain", lane.send.map_or("-".into(), |l| l.gain.to_string()), Edit::Num(-100, 100)),
                    f("take", bus_names(false)[bus_index(take)].clone(), Edit::Choice(bus_names(false))),
                    f("take gain", take.map_or("-".into(), |l| l.gain.to_string()), Edit::Num(-100, 100)),
                ]
            }
        }
    }

    fn list_part_fields(&self, list: PartList, k: usize) -> Vec<Field> {
        match list {
            PartList::Gens(p, r) => {
                let Some(l) = self.project.patterns.get(p).and_then(|x| x.get(r)) else { return Vec::new() };
                let Some(g) = l.generators.get(k) else { return Vec::new() };
                let mut v = Self::part_fields(&g.part);
                let lanes: Vec<String> = l.lanes.iter().map(|x| x.kind.label()).collect();
                let cur = l.lane_by_uid(g.lane).map_or("-".into(), |i| lanes[i].clone());
                v.push(f("lane", cur, Edit::Choice(lanes)));
                v.push(f("reseed", "", Edit::Act));
                v
            }
            PartList::Effects(p, r) => self.project.patterns.get(p).and_then(|x| x.get(r)).and_then(|l| l.effects.get(k)).map_or(Vec::new(), Self::part_fields),
            _ => self.driver_list(list).and_then(|d| d.get(k)).map_or(Vec::new(), Self::part_fields),
        }
    }

    /// CC lane settings "send for learn": the lane's controller goes out once with its default
    /// value on the loop's instrument, for MIDI learn on the receiving side.
    pub(super) fn send_for_learn(&mut self, p: Id, r: LoopRef, li: usize, now: u64, out: &mut impl FnMut(u64, Event)) {
        let Some(l) = self.project.patterns.get(p).and_then(|x| x.get(r)) else { return };
        let Some(lane) = l.lanes.get(li) else { return };
        let LaneKind::Cc(cc) = lane.kind else { return };
        let Some(inst) = self.project.instrument_index(&l.instrument) else {
            self.say("no instrument: set the loop's destination");
            return;
        };
        let value = lane.default.a.clamp(0, 127) as u8;
        out(now, Event::Cc { inst: inst as u8, cc, value });
        let x = &self.project.rig[inst];
        self.say(format!("sent CC {cc} = {value} to {} ch {}", x.name, x.channel));
    }

    /// Return on a field: an entry or choice overlay, or the field's action.
    pub(super) fn field_enter(&mut self, form: Form, i: usize) {
        let Some(field) = self.fields(form).into_iter().nth(i) else { return };
        let then = Then::Field(form, i);
        match field.edit {
            Edit::Text | Edit::Num(..) | Edit::Follow(..) => {
                let text = if field.value.parse::<f32>().is_ok() || matches!(field.edit, Edit::Text) { field.value } else { String::new() };
                self.overlays.push(Overlay::entry(field.label, &text, then));
            }
            Edit::Param(d) => match d.show {
                Show::Choice(c) => self.overlays.push(Overlay::choice(field.label, c, then)),
                _ => self.overlays.push(Overlay::entry(field.label, &field.value, then)),
            },
            Edit::Choice(items) => {
                let refs: Vec<&str> = items.iter().map(String::as_str).collect();
                self.overlays.push(Overlay::choice(field.label, &refs, then));
            }
            Edit::Act => self.field_act(form, field.label),
            Edit::None => {}
        }
    }

    fn store_prompt(&mut self, what: Stored, name: &str) {
        self.overlays.push(Overlay::entry("store in library as", name, Then::Store(what)));
    }

    fn field_act(&mut self, form: Form, label: &str) {
        let pr = &self.project;
        let name = match form {
            Form::Song(id) => pr.name_of(Kind::Song, id).to_string(),
            Form::Chain(id) => pr.name_of(Kind::Chain, id).to_string(),
            Form::Pattern(id) => pr.name_of(Kind::Pattern, id).to_string(),
            Form::Loop(p, r) => pr.patterns.get(p).and_then(|x| x.get(r)).map_or(String::new(), |l| l.name.clone()),
            Form::Group(p, item) => pr.patterns.get(p).and_then(|x| x.group(item)).map_or(String::new(), |g| g.name.clone()),
            _ => pr.name.clone(),
        };
        match (form, label) {
            (Form::Project, "rig") => self.overlays.push(Overlay::Rig { row: 1 }),
            (Form::Project, "store rig in library") => self.store_prompt(Stored::Rig, "default"),
            (Form::Project, "open rig from library") => self.overlays.push(Overlay::library(&[Shelf::Rig], Place::Rig)),
            (Form::Project, "store presets in library") => self.store_prompt(Stored::Presets, &name),
            (Form::Project, "open presets from library") => self.overlays.push(Overlay::library(&[Shelf::Presets], Place::Presets)),
            (Form::Song(id), _) => self.store_prompt(Stored::Song(id), &name),
            (Form::Chain(id), _) => self.store_prompt(Stored::Chain(id), &name),
            (Form::Pattern(id), _) => self.store_prompt(Stored::Pattern(id), &name),
            (Form::Loop(p, r), _) => self.store_prompt(Stored::Loop(p, r), &name),
            (Form::Group(p, item), _) => self.store_prompt(Stored::Group(p, item), &name),
            (Form::Lane(p, r, li), "drivers") => {
                if let Some(lane) = self.project.patterns.get_mut(p).and_then(|x| x.get_mut(r)).and_then(|l| l.lanes.get_mut(li)) {
                    lane.drivers.get_or_insert_with(Vec::new);
                }
                self.overlays.push(Overlay::parts(PartList::LaneDrivers(p, r, li)));
            }
            (Form::Lane(p, r, li), _) => {
                if let Some(lane) = self.project.patterns.get_mut(p).and_then(|x| x.get_mut(r)).and_then(|l| l.lanes.get_mut(li)) {
                    lane.drivers = None;
                }
                self.edited();
            }
            (Form::Part(PartList::Gens(p, r), k), "reseed") => {
                if let Some(g) = self.project.patterns.get_mut(p).and_then(|x| x.get_mut(r)).and_then(|l| l.generators.get_mut(k)) {
                    let i = g.part.kind.params().iter().position(|d| d.name == "seed").unwrap_or(0);
                    g.part.p[i] = ((g.part.p[i] as i32 * 7 + 13) % 1000) as i16;
                }
                self.edited();
            }
            _ => {}
        }
    }

    /// Writes an edited value; a value out of range or unreadable is refused with a message.
    pub(super) fn field_set(&mut self, form: Form, i: usize, input: Input) {
        let Some(field) = self.fields(form).into_iter().nth(i) else { return };
        let text = match &input {
            Input::Text(t) => t.trim().to_string(),
            Input::Pick(_) => String::new(),
        };
        let pick = match input {
            Input::Pick(k) => k,
            Input::Text(_) => 0,
        };
        let num: Option<i32> = match field.edit {
            Edit::Num(lo, hi) | Edit::Follow(lo, hi) => text.parse::<f32>().ok().map(|x| x.round() as i32).filter(|x| (lo..=hi).contains(x)),
            Edit::Param(d) => match d.show {
                Show::Choice(_) => Some(d.min as i32 + pick as i32),
                _ => d.parse(&text).map(i32::from),
            },
            _ => None,
        };
        let follow = matches!(field.edit, Edit::Follow(..)) && (text.is_empty() || text == "-");
        let needs_num = matches!(field.edit, Edit::Num(..) | Edit::Param(_)) || (matches!(field.edit, Edit::Follow(..)) && !follow);
        if needs_num && num.is_none() {
            self.say(format!("{}: value out of range", field.label));
            return;
        }
        let n = num.unwrap_or(0);
        if let (Form::Loop(p, r), "group") = (form, field.label) {
            self.move_loop(p, r, pick);
            return;
        }
        let in_loop = match form {
            Form::Loop(p, r) | Form::Lane(p, r, _) | Form::Link(p, r, _) | Form::Part(PartList::Gens(p, r), _) => Some((p, r)),
            _ => None,
        };
        let before = in_loop.and_then(|(p, r)| self.project.patterns.get(p)?.get(r).cloned());
        let ok = match form {
            Form::Song(id) => self.set_song(id, field.label, &text, n, pick),
            Form::Chain(id) => self.set_chain(id, field.label, &text, n),
            Form::Pattern(id) => self.set_pattern(id, field.label, &text, n, follow, pick),
            Form::Loop(p, r) => self.set_loop(p, r, field.label, &text, n, follow, pick),
            Form::Group(p, item) => {
                let name = clip_name(&text);
                self.project.patterns.get_mut(p).and_then(|x| x.group_mut(item)).map(|g| g.name = name).is_some()
            }
            Form::Lane(p, r, li) => self.set_lane_default(p, r, li, &text),
            Form::Instrument(k) => self.set_instrument(k, field.label, &text, n, pick),
            Form::Part(list, k) => self.set_part(list, k, i, n, pick),
            Form::SongDriver(s, k) => {
                let d = self.project.songs.get_mut(s).and_then(|s| s.drivers.get_mut(k)).and_then(|d| d.as_mut());
                d.map(|d| set_part_value(d, i, n, pick)).is_some()
            }
            Form::Link(p, r, li) => self.set_link(p, r, li, i, n, pick),
            Form::Project => false,
        };
        if let (true, Some((p, r)), Some(b)) = (ok, in_loop, before)
            && self.refuse_feedback(p, r, b)
        {
            return;
        }
        if ok {
            self.edited();
        }
    }

    fn set_song(&mut self, id: Id, label: &str, text: &str, n: i32, pick: usize) -> bool {
        let scales = self.scale_choices();
        let root = self.store.root().to_path_buf();
        let Some(s) = self.project.songs.get_mut(id) else { return false };
        match label {
            "name" => {
                let name = clip_name(text);
                if self.project.songs.name_taken(&name, id) || name.is_empty() {
                    self.say("name empty or taken");
                    return false;
                }
                self.project.rename(Kind::Song, id, name);
            }
            "tempo" => {
                s.tempo_milli = n as u32 * 1000;
                self.seq.set_tempo(s.tempo_milli);
            }
            "root" => match (&mut s.scale, parse_note(text)) {
                (SongScale::Builtin(x), Some(note)) => x.root = note.rem_euclid(12) as u8,
                (SongScale::Scala { root_millihz, .. }, _) => match text.trim_end_matches("hz").parse::<f32>() {
                    Ok(hz) if (1.0..20000.0).contains(&hz) => *root_millihz = (hz * 1000.0) as u32,
                    _ => {
                        self.say("root: a frequency in hz");
                        return false;
                    }
                },
                _ => {
                    self.say("root: a note name like c or f#");
                    return false;
                }
            },
            "scale" => {
                let Some(choice) = scales.get(pick) else { return false };
                match choice.strip_suffix(".scl") {
                    Some(name) => {
                        if !self.project.tunings.iter().any(|t| t.name == name) {
                            match crate::library::scala_files(&root).into_iter().find(|(n, _)| n == name) {
                                Some((_, Ok(t))) => self.project.tunings.push(t),
                                _ => {
                                    self.say(format!("{name}.scl not readable"));
                                    return false;
                                }
                            }
                        }
                        let Some(s) = self.project.songs.get_mut(id) else { return false };
                        s.scale = SongScale::Scala { tuning: name.to_string(), root_millihz: 261_626 };
                    }
                    None => {
                        let root = match s.scale {
                            SongScale::Builtin(x) => x.root,
                            _ => 0,
                        };
                        s.scale = SongScale::Builtin(Scale { root, kind: ScaleKind::ALL[pick.min(ScaleKind::ALL.len() - 1)] });
                    }
                }
            }
            "grid" => s.grid = n as u8,
            _ => return false,
        }
        true
    }

    fn set_chain(&mut self, id: Id, label: &str, text: &str, n: i32) -> bool {
        match label {
            "name" => self.rename_checked(Kind::Chain, id, text),
            "tracks" => {
                let Some(c) = self.project.chains.get_mut(id) else { return false };
                if c.blocks.iter().any(|b| b.track as i32 >= n) {
                    self.say("blocks sit on the tracks to remove: move them first");
                    return false;
                }
                c.tracks = n as u8;
                true
            }
            "swing" => self.project.chains.get_mut(id).map(|c| c.swing = n as u8).is_some(),
            _ => false,
        }
    }

    fn rename_checked(&mut self, k: Kind, id: Id, text: &str) -> bool {
        let name = clip_name(text);
        if name.is_empty() || self.project.name_taken(k, &name, id) {
            self.say("name empty or taken");
            return false;
        }
        self.project.rename(k, id, name);
        true
    }

    fn set_pattern(&mut self, id: Id, label: &str, text: &str, n: i32, follow: bool, pick: usize) -> bool {
        if label == "name" {
            return self.rename_checked(Kind::Pattern, id, text);
        }
        let Some(p) = self.project.patterns.get_mut(id) else { return false };
        match label {
            "length" => p.length = n as u8,
            "swing" => p.swing = (!follow).then_some(n as u8),
            "home root" => p.home.root = pick as u8,
            "home scale" => p.home.kind = ScaleKind::ALL[pick.min(ScaleKind::ALL.len() - 1)],
            _ => return false,
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn set_loop(&mut self, p: Id, r: LoopRef, label: &str, text: &str, n: i32, follow: bool, pick: usize) -> bool {
        let inst = self.project.rig.get(pick).cloned();
        let drums = self.voice_drums(p, r);
        let was_drums = !drums.is_empty();
        let Some(l) = self.project.patterns.get_mut(p).and_then(|x| x.get_mut(r)) else { return false };
        match label {
            "name" => l.name = clip_name(text),
            "destination" => match &inst {
                Some(i) => l.send_to(i, was_drums),
                None => l.instrument.clear(),
            },
            "length" => l.length = n as u8,
            "swing" => l.swing = (!follow).then_some(n as u8),
            "choke" => l.choke = (!follow).then_some(n as u8),
            "note" => {
                let Some(lane) = l.lanes.iter_mut().find(|x| x.kind == LaneKind::Note) else { return false };
                let Some(v) = parse_cell(LaneKind::Note, text, None, &drums) else {
                    self.say("note: degree and octave, or a drum sound");
                    return false;
                };
                lane.default = v;
            }
            _ => return false,
        }
        true
    }

    /// Loop properties "group": `pick` 0 is none, then the pattern's groups in order. The
    /// editor follows the loop to its new place.
    fn move_loop(&mut self, p: Id, r: LoopRef, pick: usize) {
        let Some(pat) = self.project.patterns.get_mut(p) else { return };
        let groups: Vec<usize> = (0..pat.items.len()).filter(|i| pat.group(*i).is_some()).collect();
        let to = pick.checked_sub(1).and_then(|k| groups.get(k).copied());
        let Some(new) = pat.move_to_group(r, to) else { return };
        if new == r {
            return;
        }
        if let Some(i) = self.levels.iter().rposition(|x| x.view == View::Loop(p, r)) {
            self.levels.truncate(i);
            self.push(View::Loop(p, new));
        }
        self.overlays.clear();
        self.overlays.push(Overlay::Props { form: Form::Loop(p, new), row: 0 });
        self.say(if to.is_some() { "moved into the group" } else { "moved out of the group" });
        self.edited();
    }

    fn set_lane_default(&mut self, p: Id, r: LoopRef, li: usize, text: &str) -> bool {
        let Some(kind) = self.project.patterns.get(p).and_then(|x| x.get(r)).and_then(|l| l.lanes.get(li)).map(|x| x.kind) else { return false };
        let def = match kind {
            LaneKind::Sc(sc) => self.sc_def_at(p, r, sc),
            _ => None,
        };
        let Some(v) = parse_cell(kind, text, def, &self.voice_drums(p, r)) else {
            self.say("default: value not readable or out of range");
            return false;
        };
        self.project.patterns.get_mut(p).and_then(|x| x.get_mut(r)).and_then(|l| l.lanes.get_mut(li)).map(|x| x.default = v).is_some()
    }

    /// `sc_def` for a loop given by reference (from overlays, where the editor voice is known
    /// by its pattern and loop).
    pub(super) fn sc_def_at(&self, p: Id, r: LoopRef, sc: ScRef) -> Option<ParamDef> {
        let vi = match self.view() {
            View::Group(..) => r.voice.unwrap_or(0),
            _ => 0,
        };
        match self.voice_ref(vi) {
            Some(x) if x == (p, r) => self.sc_def(sc, vi),
            _ => sc.def(None),
        }
    }

    fn set_instrument(&mut self, k: usize, label: &str, text: &str, n: i32, pick: usize) -> bool {
        let ports = match self.fields(Form::Instrument(k)).get(1).map(|f| f.edit.clone()) {
            Some(Edit::Choice(v)) => v,
            _ => Vec::new(),
        };
        if label == "name" {
            let name = clip_name(text);
            let old = self.project.rig.get(k).map(|i| i.name.clone()).unwrap_or_default();
            if name.is_empty() || self.project.rig.iter().enumerate().any(|(j, i)| j != k && i.name == name) {
                self.say("name empty or taken");
                return false;
            }
            self.project.rename_instrument(&old, &name);
            return true;
        }
        let Some(x) = self.project.rig.get_mut(k) else { return false };
        match label {
            "port" => x.port = ports.get(pick).cloned().unwrap_or_default(),
            "channel" => x.channel = n as u8,
            "voices" => x.poly = pick == 1,
            "tune by bend" => x.bend_tune = pick == 1,
            "bend range" => x.bend_range = n as u8,
            _ => return false,
        }
        true
    }

    fn set_part(&mut self, list: PartList, k: usize, i: usize, n: i32, pick: usize) -> bool {
        match list {
            PartList::Gens(p, r) => {
                let Some(l) = self.project.patterns.get_mut(p).and_then(|x| x.get_mut(r)) else { return false };
                let uid = l.lanes.get(pick).map(|x| x.uid);
                let Some(g) = l.generators.get_mut(k) else { return false };
                let n_params = g.part.kind.params().len().min(P);
                if i == n_params + 1 {
                    g.lane = uid.unwrap_or(g.lane);
                    return true;
                }
                set_part_value(&mut g.part, i, n, pick);
                true
            }
            PartList::Effects(p, r) => {
                let e = self.project.patterns.get_mut(p).and_then(|x| x.get_mut(r)).and_then(|l| l.effects.get_mut(k));
                e.map(|e| set_part_value(e, i, n, pick)).is_some()
            }
            _ => self.driver_list_mut(list).and_then(|d| d.get_mut(k)).map(|d| set_part_value(d, i, n, pick)).is_some(),
        }
    }

    fn set_link(&mut self, p: Id, r: LoopRef, li: usize, i: usize, n: i32, pick: usize) -> bool {
        let Some(lane) = self.project.patterns.get_mut(p).and_then(|x| x.get_mut(r)).and_then(|l| l.lanes.get_mut(li)) else { return false };
        match i {
            0 => lane.send = bus_of(pick, lane.send.map_or(100, |l| l.gain)),
            1 => {
                let Some(s) = lane.send.as_mut() else { return false };
                s.gain = n as i16;
            }
            2 => {
                let gain = lane.takes.first().map_or(100, |l| l.gain);
                lane.takes = bus_of(pick, gain).into_iter().collect();
            }
            3 => {
                let Some(t) = lane.takes.first_mut() else { return false };
                t.gain = n as i16;
            }
            _ => return false,
        }
        true
    }
}

/// Field `i` of a part's form: 0 is the switch, then its settings.
fn set_part_value<K: PartKind>(p: &mut Part<K>, i: usize, n: i32, pick: usize) {
    if i == 0 {
        p.on = pick == 1;
    } else if let Some(d) = p.kind.params().get(i - 1) {
        p.p[i - 1] = d.clamp(n);
    }
}
