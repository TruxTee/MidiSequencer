//! MIDI byte encoding (pure) and routing of instruments to output ports.

use crate::sequencer::Event;
use serde::Deserialize;

/// Encodes an event for one MIDI channel (1..=16, clamped). Returns the bytes and their count.
pub fn encode(e: Event, channel: u8) -> ([u8; 3], usize) {
    let ch = channel.clamp(1, 16) - 1;
    match e {
        Event::NoteOn { note, velocity, .. } => ([0x90 | ch, note & 0x7F, velocity & 0x7F], 3),
        Event::NoteOff { note, .. } => ([0x80 | ch, note & 0x7F, 0], 3),
        Event::Cc { cc, value, .. } => ([0xB0 | ch, cc & 0x7F, value & 0x7F], 3),
        Event::Clock => ([0xF8, 0, 0], 1),
        Event::Start => ([0xFA, 0, 0], 1),
        Event::Continue => ([0xFB, 0, 0], 1),
        Event::Stop => ([0xFC, 0, 0], 1),
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Instrument {
    pub name: String,
    /// Matched as a case-insensitive substring of the port name.
    pub port: String,
    pub channel: u8,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Routing {
    /// Loops name their destination; the engine looks it up here.
    pub instruments: Vec<Instrument>,
}

impl Routing {
    pub fn names(&self) -> Vec<String> {
        self.instruments.iter().map(|i| i.name.clone()).collect()
    }
}

pub struct Outputs {
    conns: Vec<midir::MidiOutputConnection>,
    /// Connection and channel per instrument, in routing order.
    instruments: Vec<Option<(usize, u8)>>,
}

impl Outputs {
    /// Opens the resolved port of each instrument (see `ports::wiring`); instruments sharing a
    /// port share one connection. A missing port is reported and its instrument stays silent.
    pub fn open(routing: &Routing, ports: &[Option<String>]) -> (Outputs, Vec<String>) {
        let mut warnings = Vec::new();
        let mut opened: Vec<(String, midir::MidiOutputConnection)> = Vec::new();
        let mut tracks = vec![None; routing.instruments.len()];
        for (t, inst) in routing.instruments.iter().enumerate() {
            let Some(Some(name)) = ports.get(t) else {
                warnings.push(format!("{}: no port matching '{}'", inst.name, inst.port));
                continue;
            };
            let channel = inst.channel.clamp(1, 16);
            if let Some(i) = opened.iter().position(|(n, _)| n == name) {
                tracks[t] = Some((i, channel));
                continue;
            }
            let Ok(out) = midir::MidiOutput::new("seq-engine") else {
                warnings.push("MIDI system unavailable".into());
                break;
            };
            let Some(port) = out.ports().into_iter().find(|p| out.port_name(p).ok().as_ref() == Some(name)) else {
                warnings.push(format!("{}: port '{name}' vanished", inst.name));
                continue;
            };
            match out.connect(&port, "seq-engine") {
                Ok(c) => {
                    tracks[t] = Some((opened.len(), channel));
                    opened.push((name.clone(), c));
                }
                Err(e) => warnings.push(format!("{}: cannot open '{name}': {e}", inst.name)),
            }
        }
        let conns = opened.into_iter().map(|(_, c)| c).collect();
        (Outputs { conns, instruments: tracks }, warnings)
    }

    /// No ports: everything is dropped until the next `open`.
    pub fn none() -> Outputs {
        Outputs { conns: Vec::new(), instruments: Vec::new() }
    }

    /// All Notes Off (CC 123) on every routed channel, so notes left hanging by a crash stop.
    pub fn all_notes_off(&mut self) {
        for (i, ch) in self.instruments.iter().flatten() {
            let _ = self.conns[*i].send(&[0xB0 | (ch - 1), 123, 0]);
        }
    }

    pub fn send(&mut self, e: Event) {
        match e {
            Event::NoteOn { inst, .. } | Event::NoteOff { inst, .. } | Event::Cc { inst, .. } => {
                if let Some(Some((i, ch))) = self.instruments.get(inst as usize) {
                    let (b, n) = encode(e, *ch);
                    let _ = self.conns[*i].send(&b[..n]);
                }
            }
            // Transport and clock go to every open port.
            _ => {
                let (b, n) = encode(e, 1);
                for c in self.conns.iter_mut() {
                    let _ = c.send(&b[..n]);
                }
            }
        }
    }
}
