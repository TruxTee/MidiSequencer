//! Playback tests: what the sequencer sends, and when, for small hand-built projects.
//! Expected times are worked out by hand: at 120 bpm a step (6 ticks) is 125 ms.

use seq_engine::model::*;
use seq_engine::sequencer::{Event, Sequencer};

const STEP: u64 = 125_000_000;

fn project(poly: bool) -> Project {
    let mut synth = Instrument::new("synth", "x", 1);
    synth.poly = poly;
    Project::new("t", vec![synth, Instrument::new("bass", "y", 2)])
}

/// A pattern with one loop on `inst`; `gates` lists (step, degree).
fn pattern(p: &mut Project, len: u8, inst: &str, gates: &[(usize, i16)]) -> Id {
    let mut pat = Pattern::new("p", Scale::C_MAJOR, len);
    let mut l = Loop::new("l", inst, len);
    for &(s, d) in gates {
        l.lanes[0].set_gate(s, true);
        l.lanes[0].set(s, Some(Val::axes(d, 0, 0)));
    }
    pat.items.push(Item::Loop(l));
    p.patterns.add(pat)
}

fn first_loop(p: &mut Project, id: Id) -> &mut Loop {
    let pat = p.patterns.get_mut(id).unwrap();
    pat.get_mut(LoopRef { item: 0, voice: None }).unwrap()
}

/// Plays `src` from time 0 up to `until` ns and returns every event but clock ticks.
fn run(p: &Project, src: Source, until: u64) -> Vec<(u64, Event)> {
    let mut seq = Sequencer::new(DEFAULT_TEMPO);
    let mut out = Vec::new();
    let mut sink = |t: u64, e: Event| {
        if e != Event::Clock {
            out.push((t, e));
        }
    };
    seq.set_source(src, p, 0, &mut sink);
    seq.play(0, &mut sink);
    while seq.next_due().is_some_and(|d| d <= until) {
        seq.advance(until, p, &mut sink);
    }
    out
}

fn ons(ev: &[(u64, Event)]) -> Vec<(u64, u8, u8)> {
    ev.iter()
        .filter_map(|(t, e)| match *e {
            Event::NoteOn { inst, note, .. } => Some((*t, inst, note)),
            _ => None,
        })
        .collect()
}

fn pat_src(pattern: Id) -> Source {
    Source::Pattern { pattern, chain: None, song: None }
}

#[test]
fn pattern_plays_its_gates_in_the_home_scale_and_repeats() {
    let mut p = project(true);
    let id = pattern(&mut p, 16, "synth", &[(0, 1), (4, 3)]);
    let ev = run(&p, pat_src(id), 16 * STEP);
    // Degree 1 and 3 of C major: c3 = 60, e3 = 64. The 16th step's end starts the next pass.
    assert_eq!(ons(&ev), vec![(0, 0, 60), (4 * STEP, 0, 64), (16 * STEP, 0, 60)]);
    assert!(ev.contains(&(STEP, Event::NoteOff { inst: 0, note: 60 })), "default length is one step");
    assert_eq!(ev[0], (0, Event::Start));
}

#[test]
fn octave_axis_moves_by_the_scale_size() {
    let mut p = project(true);
    let id = pattern(&mut p, 4, "synth", &[]);
    let l = first_loop(&mut p, id);
    l.lanes[0].set_gate(0, true);
    l.lanes[0].set(0, Some(Val::axes(2, -1, 0)));
    let ev = run(&p, pat_src(id), STEP / 2);
    assert_eq!(ons(&ev), vec![(0, 0, 50)], "d2 is degree 2 one octave down");
}

#[test]
fn ratchet_splits_the_step_into_hits() {
    let mut p = project(true);
    let id = pattern(&mut p, 4, "synth", &[(0, 1)]);
    let l = first_loop(&mut p, id);
    let r = l.add_lane(9, LaneKind::Ratchet).unwrap();
    l.lanes[r].set(0, Some(Val::axes(4, 0, 0)));
    let ev = run(&p, pat_src(id), STEP - 1);
    let times: Vec<u64> = ons(&ev).iter().map(|x| x.0).collect();
    assert_eq!(times, vec![0, STEP / 4, STEP / 2, 3 * STEP / 4]);
}

#[test]
fn chain_swing_delays_the_off_beat() {
    let mut p = project(true);
    let id = pattern(&mut p, 4, "synth", &[(0, 1), (1, 1)]);
    let mut c = Chain::new("c");
    c.swing = 75;
    let chain = p.chains.add(c);
    let ev = run(&p, Source::Pattern { pattern: id, chain: Some(chain), song: None }, 2 * STEP);
    // 75 % of a two-step pair: half a step late.
    assert_eq!(ons(&ev).iter().map(|x| x.0).collect::<Vec<_>>(), vec![0, STEP + STEP / 2]);
}

#[test]
fn equal_starts_on_one_instrument_go_to_the_rightmost_track() {
    let mut p = project(true);
    let left = pattern(&mut p, 4, "synth", &[(0, 1)]);
    let right = pattern(&mut p, 4, "synth", &[(0, 5)]);
    let other = pattern(&mut p, 4, "bass", &[(0, 3)]);
    let chain = p.chains.add(Chain::new("c"));
    p.place(chain, left, 0, 0);
    p.place(chain, right, 0, 1);
    p.place(chain, other, 0, 2);
    let ev = run(&p, Source::Chain { chain, song: None }, STEP / 2);
    let mut got = ons(&ev);
    got.sort();
    assert_eq!(got, vec![(0, 0, 67), (0, 1, 64)], "g3 from the right track, the bass plays alongside");
}

#[test]
fn chain_stops_at_its_end_and_returns_to_the_cue() {
    let mut p = project(true);
    let id = pattern(&mut p, 4, "synth", &[(0, 1)]);
    let chain = p.chains.add(Chain::new("c"));
    p.place(chain, id, 0, 0);
    p.place(chain, id, 4, 0);
    p.chains.get_mut(chain).unwrap().marks.toggle(Marker::Cue, 4);
    let mut seq = Sequencer::new(DEFAULT_TEMPO);
    let mut ev = Vec::new();
    let mut sink = |t: u64, e: Event| ev.push((t, e));
    seq.set_source(Source::Chain { chain, song: None }, &p, 0, &mut sink);
    seq.play(0, &mut sink);
    for _ in 0..8 {
        seq.advance(9 * STEP, &p, &mut sink);
    }
    assert!(!seq.is_running());
    assert!(ev.contains(&(8 * STEP, Event::Stop)));
    assert_eq!(seq.position(), 4);
}

#[test]
fn chain_loop_markers_repeat_the_section() {
    let mut p = project(true);
    let a = pattern(&mut p, 4, "synth", &[(0, 1)]);
    let b = pattern(&mut p, 4, "synth", &[(0, 2)]);
    let c = pattern(&mut p, 4, "synth", &[(0, 3)]);
    let chain = p.chains.add(Chain::new("c"));
    p.place(chain, a, 0, 0);
    p.place(chain, b, 4, 0);
    p.place(chain, c, 8, 0);
    let ch = p.chains.get_mut(chain).unwrap();
    ch.marks.toggle(Marker::LoopIn, 4);
    ch.marks.toggle(Marker::LoopOut, 8);
    let ev = run(&p, Source::Chain { chain, song: None }, 12 * STEP);
    let notes: Vec<u8> = ons(&ev).iter().map(|x| x.2).collect();
    assert_eq!(notes, vec![60, 62, 62, 62], "e3 of the third block never plays");

    p.chains.get_mut(chain).unwrap().marks.loop_off = true;
    let ev = run(&p, Source::Chain { chain, song: None }, 8 * STEP);
    assert_eq!(ons(&ev).iter().map(|x| x.2).collect::<Vec<_>>(), vec![60, 62, 64], "loop switched off");
}

#[test]
fn mono_instrument_ends_the_sounding_note_first() {
    let mut p = project(false);
    let id = pattern(&mut p, 4, "synth", &[(0, 1), (1, 2)]);
    let l = first_loop(&mut p, id);
    l.lanes[2].set(0, Some(Val::of(24)));
    let ev = run(&p, pat_src(id), STEP + 1);
    let at_step: Vec<Event> = ev.iter().filter(|x| x.0 == STEP).map(|x| x.1).collect();
    assert_eq!(at_step, vec![Event::NoteOff { inst: 0, note: 60 }, Event::NoteOn { inst: 0, note: 62, velocity: 100 }]);
}

#[test]
fn tune_by_pitch_bend_plays_a_poly_instrument_mono() {
    let mut p = project(true);
    p.rig[0].bend_tune = true;
    let id = pattern(&mut p, 4, "synth", &[(0, 1), (1, 2)]);
    let l = first_loop(&mut p, id);
    l.lanes[2].set(0, Some(Val::of(24)));
    let ev = run(&p, pat_src(id), STEP + 1);
    let at_step: Vec<Event> = ev.iter().filter(|x| x.0 == STEP && !matches!(x.1, Event::Bend { .. })).map(|x| x.1).collect();
    assert_eq!(at_step, vec![Event::NoteOff { inst: 0, note: 60 }, Event::NoteOn { inst: 0, note: 62, velocity: 100 }]);
}

#[test]
fn tempo_lock_holds_for_its_step_then_the_song_tempo_returns() {
    let mut p = project(true);
    let id = pattern(&mut p, 4, "synth", &[(0, 1), (1, 1), (2, 1)]);
    let l = first_loop(&mut p, id);
    let t = l.add_lane(9, LaneKind::Sc(ScRef::Tempo)).unwrap();
    l.lanes[t].set(0, Some(Val::of(60)));
    let song = p.songs.add(Song::new("s"));
    let chain = p.chains.add(Chain::new("c"));
    p.place(chain, id, 0, 0);
    let ev = run(&p, Source::Chain { chain, song: Some(song) }, 4 * STEP);
    let times: Vec<u64> = ons(&ev).iter().map(|x| x.0).collect();
    // Step 0 runs at 60 bpm (twice as long), then 120 returns.
    assert_eq!(times[..3], [0, 2 * STEP, 3 * STEP]);
}

#[test]
fn velocity_lane_and_cc_lane_go_out_with_the_cc_first() {
    let mut p = project(true);
    let id = pattern(&mut p, 4, "synth", &[(0, 1)]);
    let l = first_loop(&mut p, id);
    l.lanes[1].set(0, Some(Val::of(40)));
    let cc = l.add_lane(9, LaneKind::Cc(74)).unwrap();
    l.lanes[cc].set(0, Some(Val::of(10)));
    let ev = run(&p, pat_src(id), STEP / 2);
    let at0: Vec<Event> = ev.iter().filter(|x| x.0 == 0 && x.1 != Event::Start).map(|x| x.1).collect();
    assert_eq!(at0, vec![Event::Cc { inst: 0, cc: 74, value: 10 }, Event::NoteOn { inst: 0, note: 60, velocity: 40 }]);
}

#[test]
fn euclid_driver_fires_its_pulses() {
    let mut p = project(true);
    let id = pattern(&mut p, 8, "synth", &[(0, 1), (1, 2), (2, 3)]);
    let l = first_loop(&mut p, id);
    let mut d = Part::new(DriverKind::Euclid);
    // Find the pulse and step settings by name, so the test does not depend on their order.
    let names: Vec<&str> = d.kind.params().iter().map(|x| x.name).collect();
    let i = |n: &str| names.iter().position(|x| *x == n).unwrap_or_else(|| panic!("no {n} in {names:?}"));
    d.p[i("steps")] = 8;
    d.p[i("pulses")] = 3;
    l.drivers = Some(vec![d]);
    let ev = run(&p, pat_src(id), 8 * STEP - 1);
    // Three pulses in eight steps, each playing the loop's next position.
    assert_eq!(ons(&ev).iter().map(|x| x.2).collect::<Vec<_>>(), vec![60, 62, 64]);
    assert_eq!(ons(&ev).len(), 3);
}

mod storage {
    use seq_engine::library::{import, scala_files, Library, Shelf, Template};
    use seq_engine::model::*;
    use seq_engine::store::{Loaded, Store};

    fn temp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("seq-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_project_saves_lists_and_loads_back_equal() {
        let root = temp("store");
        let store = Store::new(&root);
        let mut p = Project::new("live set", vec![Instrument::new("synth", "x", 1)]);
        let id = p.patterns.add(Pattern::new("verse", Scale::C_MAJOR, 16));
        p.pattern_book.put(0, id);
        store.save(&p).unwrap();
        store.set_last("live set").unwrap();
        assert_eq!(store.projects(), vec!["live set".to_string()]);
        assert_eq!(store.last().as_deref(), Some("live set"));
        assert_eq!(store.load("live set"), Loaded::Ok(Box::new(p)));
        std::fs::write(root.join("projects/broken.json"), b"{").unwrap();
        assert!(matches!(store.load("broken"), Loaded::Corrupt(_)));
        assert_eq!(store.projects(), vec!["live set".to_string()], "the broken file was moved aside");
    }

    #[test]
    fn a_chain_template_comes_back_with_new_ids_and_free_names() {
        let root = temp("lib");
        let mut src = Project::new("a", Vec::new());
        let pat = src.patterns.add(Pattern::new("beat", Scale::C_MAJOR, 4));
        let chain = src.chains.add(Chain::new("intro"));
        src.place(chain, pat, 0, 0);
        src.place(chain, pat, 4, 0);
        src.pattern_book.pages.push(Page::new("drums"));
        src.pattern_book.put(1, pat);
        let (mut lib, bad) = Library::load(&root);
        assert!(bad.is_empty());
        lib.store("intro", Template::chain(&src, chain).unwrap()).unwrap();

        let (lib, _) = Library::load(&root);
        let mut dst = Project::new("b", Vec::new());
        dst.patterns.add(Pattern::new("beat", Scale::C_MAJOR, 8));
        let t = lib.find(Shelf::Chain, "intro").unwrap().clone();
        let (kind, id) = import(&mut dst, t.clone(), "intro").unwrap();
        assert_eq!(kind, Kind::Chain);
        let c = dst.chains.get(id).unwrap();
        let used = c.blocks[0].pattern;
        assert_eq!(c.blocks.len(), 2);
        assert!(c.blocks.iter().all(|b| b.pattern == used), "both blocks point at the one copy");
        assert_eq!(dst.patterns.name_of(used), "beat2");
        assert_eq!(dst.pattern_len(used), 4);
        // Imports keep their pages, each import in a folder of its own.
        let label = |b: &Book, id: Id| b.pages[b.page_of(id).unwrap()].label();
        assert_eq!(label(&dst.pattern_book, used), "intro/drums");
        assert_eq!(label(&dst.chain_book, id), "intro/main");
        let (_, again) = import(&mut dst, t, "intro").unwrap();
        assert_eq!(label(&dst.chain_book, again), "intro 2/main");
    }

    #[test]
    fn scala_files_in_the_import_folder_are_offered() {
        let root = temp("scl");
        std::fs::create_dir_all(root.join("import")).unwrap();
        std::fs::write(root.join("import/fifths.scl"), "! fifths\nfifths\n2\n701.955\n2/1\n").unwrap();
        std::fs::write(root.join("import/bad.scl"), "x\n").unwrap();
        let got = scala_files(&root);
        assert_eq!(got.len(), 2);
        assert!(got[0].1.is_err(), "bad.scl has no count");
        assert_eq!(got[1].1.as_ref().unwrap().cents, vec![701.955, 1200.0]);
    }
}

#[test]
fn remix_jumps_shuffle_repeat_and_reverse_and_others_play_in_place() {
    let mut d = Driver::new(DriverKind::Remix);
    d.p[0] = 100; // every step jumps
    let pos: Vec<usize> = (0..96u64).map(|s| d.fire(s, 16, &[]).unwrap().pos).collect();
    let repeats = (0..96).filter(|&s| pos[s] == (s + 15) % 16).count();
    let mirrored = (0..96).filter(|&s| pos[s] == 15 - s % 16).count();
    // A shuffle alone hits either about 6 times in 96.
    assert!(repeats > 20, "repeats {repeats}");
    assert!(mirrored > 20, "mirrored {mirrored}");
    d.p[0] = 0; // no jumps: every step where it would be
    assert!((0..96u64).all(|s| d.fire(s, 16, &[]).unwrap().pos == (s % 16) as usize));
}
