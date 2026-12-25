//! Writes the demo project into a data folder: drums with the Sub Analog Drums map, a mono
//! bass and a poly lead on the laptop, four patterns in A minor at 122 BPM, and a chain that
//! plays the intro once and then loops groove, lead, break, lead.
//! Usage: cargo run --example demo_project -- DATA_DIR   (writes DATA_DIR/projects/demo.json)
use seq_engine::model::*;
use seq_engine::store::Store;

const A_MINOR: Scale = Scale { root: 9, kind: ScaleKind::Minor };
const LEN: u8 = 16;

/// Sub Analog Drums, as the owner reported it (MIDI numbers).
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

fn rig() -> Vec<Instrument> {
    let mut drums = Instrument::new("drums", "Laptop", 10);
    drums.drums = DRUMS.iter().map(|(n, k)| DrumSound { name: n.to_string(), note: *k }).collect();
    let mut bass = Instrument::new("bass", "Laptop", 2);
    bass.poly = false;
    vec![drums, bass, Instrument::new("lead", "Laptop", 3)]
}

/// A drum voice playing one sound of the map on the given steps.
fn hit(name: &str, at: &[usize], velocity: i16) -> Loop {
    let note = DRUMS.iter().find(|d| d.0 == name).expect("drum in map").1;
    let mut l = Group::voice(name, "drums", LEN);
    l.lanes[0].default = Val::of(note as i16);
    l.lanes[1].default = Val::of(velocity);
    for s in at {
        l.lanes[0].set_gate(*s, true);
    }
    l
}

/// A melodic loop: (step, degree, octave) notes of the scale; `gate` in ticks (6 a step).
fn line(name: &str, dest: &str, notes: &[(usize, i16, i16)], gate: i16, velocity: i16) -> Loop {
    let mut l = Loop::new(name, dest, LEN);
    l.lanes[1].default = Val::of(velocity);
    l.lanes[2].default = Val::of(gate);
    for &(s, d, o) in notes {
        l.lanes[0].set_gate(s, true);
        l.lanes[0].set(s, Some(Val::axes(d, o, 0)));
    }
    l
}

/// `swing` None follows the chain.
fn pattern(name: &str, swing: Option<u8>, kit: Vec<Loop>, lines: Vec<Loop>) -> Pattern {
    let mut p = Pattern::new(name, A_MINOR, LEN);
    p.swing = swing;
    let mut g = Group::new("kit");
    g.voices = kit;
    p.items.push(Item::Group(g));
    p.items.extend(lines.into_iter().map(Item::Loop));
    p
}

fn main() {
    let root = std::env::args().nth(1).expect("usage: demo_project DATA_DIR");
    let four = [0, 4, 8, 12];
    let groove_bass = [(0, 1, -2), (3, 1, -2), (6, 1, -1), (8, 6, -2), (11, 6, -2), (14, 7, -2)];
    let melody = [(0, 5, 0), (3, 3, 0), (6, 1, 0), (8, 4, 0), (10, 3, 0), (12, 2, 0), (14, 7, -1)];
    // The poly lead: a third above the melody on the same steps, a second loop to the same synth.
    let thirds: Vec<(usize, i16, i16)> = melody.iter().map(|&(s, d, o)| (s, (d + 1) % 7 + 1, o + (d + 2 > 7) as i16)).collect();
    let hats = || {
        let mut chh = hit("chh", &[2, 6, 10], 80);
        let mut ohh = hit("ohh", &[14], 90);
        chh.choke = Some(1);
        ohh.choke = Some(1);
        vec![hit("kick", &four, 115), hit("clap", &[4, 12], 100), chh, ohh]
    };
    let bass = || line("bass", "bass", &groove_bass, 5, 105);

    let mut p = Project::new("demo", rig());
    let intro = pattern("intro", Some(50), vec![hit("kick", &four, 110), hit("chh", &[2, 6, 10, 14], 70)], vec![line("bass", "bass", &[(0, 1, -2), (8, 1, -2)], 30, 100)]);
    let groove = pattern("groove", None, hats(), vec![bass()]);
    let lead = pattern("lead", None, hats(), vec![bass(), line("lead", "lead", &melody, 5, 96), line("lead hi", "lead", &thirds, 5, 80)]);
    let brk = pattern(
        "break",
        None,
        vec![
            hit("kick", &[0, 10], 110),
            hit("rim", &[4, 12], 90),
            hit("lcng", &[2, 9], 95),
            hit("mcng", &[6, 13], 90),
            hit("hcng", &[3, 11, 15], 85),
            hit("marac", &[1, 3, 5, 7, 9, 11, 13, 15], 60),
            hit("cym", &[0], 100),
        ],
        vec![line("bass", "bass", &[(0, 1, -2)], 24, 100), line("lead", "lead", &[(0, 5, 0), (8, 3, 0)], 24, 90)],
    );
    let ids: Vec<Id> = [intro, groove, lead, brk].into_iter().map(|x| p.patterns.add(x)).collect();
    for id in &ids {
        p.pattern_book.put(0, *id);
    }
    let [intro, groove, lead, brk] = [ids[0], ids[1], ids[2], ids[3]];

    // The intro plays once and straight; the loop holds the rest, swung by the chain.
    let chain = p.chains.add(Chain { swing: 56, ..Chain::new("demo") });
    p.chain_book.put(0, chain);
    let order = [intro, groove, groove, lead, lead, brk, lead, lead];
    for (k, pat) in order.iter().enumerate() {
        p.place(chain, *pat, k as u32 * LEN as u32, 0);
    }
    let end = order.len() as u32 * LEN as u32;
    let c = p.chains.get_mut(chain).expect("chain");
    c.marks.toggle(Marker::LoopIn, LEN as u32);
    c.marks.toggle(Marker::LoopOut, end);

    let song = p.songs.add(Song { tempo_milli: 122_000, scale: SongScale::Builtin(A_MINOR), chains: vec![chain], ..Song::new("demo") });
    p.song_book.put(0, song);
    p.sequence.push(song);

    let store = Store::new(std::path::Path::new(&root));
    store.save(&p).expect("write project");
    println!("wrote {root}/projects/demo.json");
}
