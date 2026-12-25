//! Actors: drivers, generators, note effects and matrix links. The editor's lower third lists
//! every actor acting on the loop (or the group's voices), wherever it lives, tagged with its
//! level, with its current value while the pattern plays. `^` adds an actor at the editor's
//! level, Return opens one, Backspace deletes one of the editor's level.

use super::fields::Form;
use super::overlay::{Overlay, PartList, Then};
use super::{App, View};
use crate::model::*;

/// What Return on an actor opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    Part(PartList, usize),
    SongDriver(Id, usize),
    Link(Id, LoopRef, usize),
    Matrix(bool, Id),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Actor {
    /// loop, group, pattern, song; in a group's editor a voice's own actors carry its name.
    pub level: String,
    pub text: String,
    /// The current value while the pattern plays, else empty.
    pub now: String,
    pub open: Open,
    /// Lives at the editor's level, so Backspace may delete it.
    pub own: bool,
}

/// Actor kinds `^` offers in a loop editor.
pub const ACTOR_KINDS: [&str; 4] = ["driver", "generator", "effect", "link"];

impl App {
    /// Position of loop `r` in its pattern's playing order (the sequencer's voice index).
    pub(super) fn pattern_voice(&self, p: Id, r: LoopRef) -> Option<usize> {
        self.project.patterns.get(p)?.voices().position(|(x, _, _)| x == r)
    }

    /// Every actor acting on the editor's loop, or on the group and each of its voices.
    pub(super) fn actors(&self) -> Vec<Actor> {
        let mut out = Vec::new();
        match self.view() {
            View::Loop(p, r) => self.loop_actors(p, r, "loop", true, &mut out),
            View::Group(p, item) => {
                let Some(g) = self.project.patterns.get(p).and_then(|x| x.group(item)) else { return out };
                self.driver_actors(PartList::GroupDrivers(p, item), &g.drivers, "group", true, None, &mut out);
                for (v, voice) in g.voices.iter().enumerate() {
                    self.loop_actors(p, LoopRef { item, voice: Some(v) }, &voice.name, false, &mut out);
                }
            }
            _ => {}
        }
        out
    }

    /// A loop's actors: its drivers (or its group's, tagged group, in a loop editor), lane
    /// drivers, generators, effects, links and the matrix crossings feeding its takes.
    fn loop_actors(&self, p: Id, r: LoopRef, level: &str, own: bool, out: &mut Vec<Actor>) {
        let Some(pat) = self.project.patterns.get(p) else { return };
        let Some(l) = pat.get(r) else { return };
        let pv = self.pattern_voice(p, r);
        // The step the loop's drivers play: from a lane without drivers of its own.
        let loop_lane = l.lanes.iter().position(|x| x.drivers.is_none());
        let pos = |li: Option<usize>| pv.zip(li).and_then(|(v, li)| self.seq.lane_step(p, v, li)).map_or(String::new(), |s| format!("step {}", s + 1));
        match (&l.drivers, r.voice) {
            (Some(list), _) => self.driver_actors(PartList::LoopDrivers(p, r), list, level, own, Some(pos(loop_lane)), out),
            (None, Some(_)) if own => {
                if let Some(g) = pat.group(r.item) {
                    self.driver_actors(PartList::GroupDrivers(p, r.item), &g.drivers, "group", false, Some(pos(loop_lane)), out);
                }
            }
            _ => {}
        }
        for (li, lane) in l.lanes.iter().enumerate() {
            if let Some(list) = &lane.drivers {
                for (k, d) in list.iter().enumerate() {
                    let text = format!("{}: {}{}", lane.kind.label(), if d.on { "" } else { "(off) " }, d.label());
                    out.push(Actor { level: level.into(), text, now: pos(Some(li)), open: Open::Part(PartList::LaneDrivers(p, r, li), k), own });
                }
            }
        }
        for (k, g) in l.generators.iter().enumerate() {
            let target = l.lane_by_uid(g.lane).map_or("-".into(), |i| l.lanes[i].kind.label());
            let now = pv.and_then(|v| self.seq.gen_now(p, v, k)).map_or(String::new(), |x| format!("{:+.0}%", x * 100.0));
            let text = format!("{}{} > {target}", if g.part.on { "" } else { "(off) " }, g.part.label());
            out.push(Actor { level: level.into(), text, now, open: Open::Part(PartList::Gens(p, r), k), own });
        }
        for (k, e) in l.effects.iter().enumerate() {
            out.push(Actor { level: level.into(), text: e.label(), now: String::new(), open: Open::Part(PartList::Effects(p, r), k), own });
        }
        let song = self.context().0;
        for (li, lane) in l.lanes.iter().enumerate() {
            let now = pv.and_then(|v| self.seq.lane_now(p, v, li)).map_or(String::new(), |x| format!("{x:.0}"));
            if let Some(x) = lane.send {
                let text = format!("{} > {}", lane.kind.label(), x.label(true));
                out.push(Actor { level: level.into(), text, now: now.clone(), open: Open::Link(p, r, li), own });
            }
            for t in &lane.takes {
                let text = format!("{} > {}", t.label(false), lane.kind.label());
                out.push(Actor { level: level.into(), text, now: now.clone(), open: Open::Link(p, r, li), own });
                // The crossings that feed this output, from the pattern's or the song's matrix.
                let (m, tag, id) = if t.song {
                    match song.and_then(|s| self.project.songs.get(s)) {
                        Some(s) => (&s.matrix, "song", s.id),
                        None => continue,
                    }
                } else {
                    (&pat.matrix, "pattern", p)
                };
                for i in 0..m.n {
                    let x = m.get(i, t.bus as usize);
                    let open = Open::Matrix(t.song, id);
                    let (pi, po) = if t.song { ("in", "out") } else { ("pin", "pout") };
                    let text = format!("{pi}{} > {po}{} x{:.2}", i + 1, t.bus + 1, x as f32 / 100.0);
                    if x != 0 && !out.iter().any(|a| a.open == open && a.text == text) {
                        out.push(Actor { level: tag.into(), text, now: String::new(), open, own: false });
                    }
                }
            }
        }
    }

    /// A driver list; the lowest switched-on driver is in charge. Song drivers it uses follow,
    /// tagged song.
    fn driver_actors(&self, list: PartList, drivers: &[Driver], level: &str, own: bool, pos: Option<String>, out: &mut Vec<Actor>) {
        let song = self.context().0.and_then(|s| self.project.songs.get(s));
        let sd = song.map(|s| s.drivers.as_slice()).unwrap_or(&[]);
        let charge = drivers.iter().rposition(|d| d.active(sd));
        for (k, d) in drivers.iter().enumerate() {
            let text = format!("{}{}", if d.on { "" } else { "(off) " }, d.label());
            let now = if Some(k) == charge { format!("in charge {}", pos.clone().unwrap_or_default()) } else { String::new() };
            out.push(Actor { level: level.into(), text, now: now.trim_end().into(), open: Open::Part(list, k), own });
            if let (DriverKind::Song, Some(s)) = (d.kind, song) {
                let n = (d.get(0) - 1).clamp(0, 7) as usize;
                let text = match s.drivers.get(n).copied().flatten() {
                    Some(x) => format!("sd{} {}{}", n + 1, if x.on { "" } else { "(off) " }, x.label()),
                    None => format!("sd{} (not set)", n + 1),
                };
                let open = Open::SongDriver(s.id, n);
                if !out.iter().any(|a| a.open == open) {
                    out.push(Actor { level: "song".into(), text, now: String::new(), open, own: false });
                }
            }
        }
    }

    pub(super) fn actor_open(&mut self, a: &Actor) {
        let form = match a.open {
            Open::Part(list, k) => Form::Part(list, k),
            Open::SongDriver(s, k) => Form::SongDriver(s, k),
            Open::Link(p, r, li) => Form::Link(p, r, li),
            Open::Matrix(song, id) => {
                self.overlays.push(Overlay::matrix(song, id));
                return;
            }
        };
        self.overlays.push(Overlay::Props { form, row: 0 });
    }

    /// `^` in the actors panel: a loop editor offers every kind, a group editor its drivers.
    pub(super) fn actor_add(&mut self) {
        match self.view() {
            View::Loop(p, r) => self.overlays.push(Overlay::choice("add actor", &ACTOR_KINDS, Then::ActorAdd(p, r))),
            View::Group(p, item) => {
                let n = self.project.patterns.get(p).and_then(|x| x.group(item)).map_or(0, |g| g.drivers.len());
                let list = PartList::GroupDrivers(p, item);
                self.overlays.push(Overlay::choice("add group driver", &Self::part_kinds(list), Then::PartAdd(list, n)));
            }
            _ => {}
        }
    }

    /// The kind picked after `^` in a loop editor: its kinds follow, or the links overlay.
    pub(super) fn actor_kind(&mut self, p: Id, r: LoopRef, pick: usize) {
        let Some(l) = self.project.patterns.get(p).and_then(|x| x.get(r)) else { return };
        let (list, n) = match pick {
            0 => (PartList::LoopDrivers(p, r), l.drivers.as_ref().map_or(0, Vec::len)),
            1 => (PartList::Gens(p, r), l.generators.len()),
            2 => (PartList::Effects(p, r), l.effects.len()),
            _ => {
                self.overlays.push(Overlay::Links { pattern: p, at: r, row: 0 });
                return;
            }
        };
        self.overlays.push(Overlay::choice("add", &Self::part_kinds(list), Then::PartAdd(list, n)));
    }

    /// Backspace on an actor of the editor's level deletes it.
    pub(super) fn actor_delete(&mut self, a: &Actor) {
        if !a.own {
            self.say(format!("this actor lives at the {} level: delete it there", a.level));
            return;
        }
        match a.open {
            Open::Part(PartList::Gens(p, r), k) => drop(self.loop_mut(p, r).map(|l| (k < l.generators.len()).then(|| l.generators.remove(k)))),
            Open::Part(PartList::Effects(p, r), k) => drop(self.loop_mut(p, r).map(|l| (k < l.effects.len()).then(|| l.effects.remove(k)))),
            Open::Part(list, k) => drop(self.driver_list_mut(list).map(|d| (k < d.len()).then(|| d.remove(k)))),
            _ => {
                self.say("Return opens the link: set it to none there");
                return;
            }
        }
        self.edited();
    }
}
