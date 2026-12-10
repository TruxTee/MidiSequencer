//! Writes an example project as a state file: drums with the Sub Analog Drums map, a mono
//! bass and a poly lead, four patterns in A minor and a chain that plays them.
//! Usage: cargo run --example demo_project -- OUT.json
use seq_engine::model::{Cell, Chain, DrumSound, Group, Instrument, Lane, Loop, Pattern, Project, Scale, ScaleKind, SlotRef, Song};
use seq_engine::state::{save_atomic, State};

const SCALE: Scale = Scale { root: 9, kind: ScaleKind::Minor };

/// Sub Analog Drums, as the owner reported it (MIDI numbers, C4 = 60 in the plugin).
const DRUMS: [(&str, u8); 17] = [
    ("sub", 35),
    ("kick", 36),
    ("rim", 37),
    ("snare", 38),
    ("clap", 39),
    ("ltom", 41),
    ("chh", 42),
    ("mtom", 43),
    ("htom", 45),
    ("ohh", 46),
    ("lcng", 47),
    ("mcng", 48),
    ("hcng", 50),
    ("cym", 51),
    ("marac", 53),
    ("clave", 55),
    ("bell", 56),
];

fn note(name: &str) -> i16 {
    DRUMS.iter().find(|d| d.0 == name).expect("drum in map").1 as i16
}

/// A drum voice of group 0: one sound, hits on the given steps.
fn voice(name: &str, at: &[usize], velocity: i16) -> Loop {
    let mut l = Loop::new(name, "drums");
    l.drum = Lane::new(note(name));
    l.velocity = Lane::new(velocity);
    l.group = Some(0);
    for s in at {
        l.on.set(*s, Cell::Lock(1));
    }
    l
}

/// A melodic loop: (step, degree, octave) notes of the pattern's scale, one gate for all.
fn line(name: &str, dest: &str, notes: &[(usize, i16, i16)], gate: i16, velocity: i16) -> Loop {
    let mut l = Loop::new(name, dest);
    l.gate = Lane::new(gate);
    l.velocity = Lane::new(velocity);
    for (s, d, o) in notes {
        l.on.set(*s, Cell::Lock(1));
        l.degree.set(*s, Cell::Lock(*d));
        l.octave.set(*s, Cell::Lock(*o));
    }
    l
}

fn pattern(name: &str, swing: u8, loops: Vec<Loop>) -> Pattern {
    let mut p = Pattern::new(name, SCALE);
    p.swing = swing;
    p.groups.push(Group { name: "drums".into() });
    p.loops = loops;
    p
}

fn eighths_off() -> Vec<usize> {
    vec![2, 6, 10, 14]
}

fn main() {
    let out = std::env::args().nth(1).expect("output path");
    let four = [0, 4, 8, 12];
    let groove_bass = [(0, 1, -2), (3, 1, -2), (6, 1, -1), (8, 6, -2), (11, 6, -2), (14, 7, -2)];
    let melody = [(0, 5, 0), (3, 3, 0), (6, 1, 0), (8, 4, 0), (10, 3, 0), (12, 2, 0), (14, 7, -1)];
    // The poly lead: a third above the melody on the same steps, a second loop to the same synth.
    let thirds: Vec<(usize, i16, i16)> = melody.iter().map(|(s, d, o)| (*s, (d + 1) % 7 + 1, o + (d + 2 > 7) as i16)).collect();

    let mut chh = voice("chh", &eighths_off(), 80);
    chh.choke = Some(1);
    let mut ohh = voice("ohh", &[14], 90);
    ohh.choke = Some(1);
    let intro = pattern(
        "intro",
        50,
        vec![voice("kick", &four, 110), voice("chh", &eighths_off(), 70), line("bass", "bass", &[(0, 1, -2), (8, 1, -2)], 30, 100)],
    );
    let groove_drums = || {
        let mut c = chh.clone();
        c.on = Lane::new(0);
        for s in [2, 6, 10] {
            c.on.set(s, Cell::Lock(1));
        }
        vec![voice("kick", &four, 115), voice("clap", &[4, 12], 100), c, ohh.clone()]
    };
    let mut groove = groove_drums();
    groove.push(line("bass", "bass", &groove_bass, 5, 105));
    let groove = pattern("groove", 56, groove);
    let mut lead = groove_drums();
    lead.push(line("bass", "bass", &groove_bass, 5, 105));
    lead.push(line("lead", "lead", &melody, 5, 96));
    lead.push(line("lead hi", "lead", &thirds, 5, 80));
    let lead = pattern("lead", 56, lead);
    let brk = pattern(
        "break",
        56,
        vec![
            voice("kick", &[0, 10], 110),
            voice("rim", &[4, 12], 90),
            voice("lcng", &[2, 9], 95),
            voice("mcng", &[6, 13], 90),
            voice("hcng", &[3, 11, 15], 85),
            voice("marac", &[1, 3, 5, 7, 9, 11, 13, 15], 60),
            voice("cym", &[0], 100),
            line("bass", "bass", &[(0, 1, -2)], 24, 100),
            line("lead", "lead", &[(0, 5, 0), (8, 3, 0)], 24, 90),
        ],
    );

    let mut project = Project::with_pattern(intro, SCALE);
    project.tempo_milli = 122_000;
    let slot = |n: u8| SlotRef { page: 0, slot: n };
    project.patterns.put(slot(1), Some(groove));
    project.patterns.put(slot(2), Some(lead));
    project.patterns.put(slot(3), Some(brk));
    let order = [0, 1, 1, 2, 2, 3, 2, 2];
    project.chains.put(slot(0), Some(Chain { name: "demo".into(), entries: order.iter().map(|n| slot(*n)).collect() }));
    project.songs.put(slot(0), Some(Song { name: "demo".into(), scale: SCALE, entries: vec![slot(0)] }));
    let mut drums = Instrument::new("drums", "Laptop", 10);
    drums.drums = DRUMS.iter().map(|(n, k)| DrumSound { name: n.to_string(), note: *k }).collect();
    project.instruments = vec![drums, Instrument::new("bass", "Laptop", 2), Instrument::new("lead", "Laptop", 3)];

    let mut state = State::new("drums");
    state.project = project;
    save_atomic(std::path::Path::new(&out), &state).expect("write state");
    println!("wrote {out}");
}
