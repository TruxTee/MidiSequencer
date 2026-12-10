use seq_engine::library::{extract, import, Library, Template};
use seq_engine::model::*;
use seq_engine::sequencer::{Event, Sequencer, Source};
use seq_engine::state::{load, save_atomic, Autosave, LoadOutcome, State};

const MS: u64 = 1_000_000;

/// Unique scratch directory per test, removed on drop.
struct TempDir(std::path::PathBuf);
impl TempDir {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!("seq-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
    fn path(&self) -> &std::path::Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn insts() -> Vec<String> {
    vec!["a".into(), "b".into()]
}

/// Instruments "a" (channel 1) and "b" (channel 2), so loops sending to them play.
fn routed(mut p: Project) -> Project {
    p.instruments = insts().iter().enumerate().map(|(i, n)| Instrument { name: n.clone(), port: "x".into(), channel: i as u8 + 1 }).collect();
    p
}

const C_MAJOR: Scale = Scale { root: 0, kind: ScaleKind::Major };

/// A loop with every step on, degree 1, routed to instrument "a".
fn busy_loop(len: u8) -> Loop {
    let mut l = Loop::new("l", "a");
    l.length = len;
    l.on.default = 1;
    l
}

fn pattern(len: u8, loops: Vec<Loop>) -> Pattern {
    let mut p = Pattern::new("p", C_MAJOR);
    p.length = len;
    p.loops = loops;
    p
}

fn project(p: Pattern) -> Project {
    routed(Project::with_pattern(p, C_MAJOR))
}

fn run(seq: &mut Sequencer, pr: &Project, until_ns: u64) -> Vec<(u64, Event)> {
    let mut v = Vec::new();
    // advance() handles at most 1024 ticks per call; loop like the real caller does.
    for _ in 0..1_000_000 {
        let before = v.len();
        seq.advance(until_ns, pr, &mut |t, e| v.push((t, e)));
        if v.len() == before {
            break;
        }
    }
    v
}

fn started(pr: &Project, bpm_milli: u32) -> Sequencer {
    let mut s = Sequencer::new(bpm_milli);
    s.set_source(Source::Song(SlotRef::FIRST), pr, 0, &mut |_, _| {});
    s.play(0, &mut |_, _| {});
    s
}

fn note_ons(ev: &[(u64, Event)]) -> Vec<(u64, u8)> {
    ev.iter()
        .filter_map(|&(t, e)| match e {
            Event::NoteOn { note, .. } => Some((t, note)),
            _ => None,
        })
        .collect()
}

fn notes(ev: &[(u64, Event)]) -> Vec<u8> {
    note_ons(ev).into_iter().map(|(_, n)| n).collect()
}

#[test]
fn sixteenths_at_120_bpm_are_125_ms_apart_with_half_step_gate() {
    let pr = project(pattern(16, vec![busy_loop(16)]));
    let mut s = started(&pr, 120_000);
    let ev = run(&mut s, &pr, 300 * MS);
    assert_eq!(note_ons(&ev), vec![(0, 60), (125 * MS, 60), (250 * MS, 60)]);
    let first_off = ev.iter().find(|(_, e)| matches!(e, Event::NoteOff { .. })).unwrap();
    assert_eq!(first_off.0, 62_500_000);
}

#[test]
fn twenty_four_clocks_per_beat() {
    let pr = project(pattern(16, vec![busy_loop(16)]));
    let mut s = started(&pr, 120_000);
    let ev = run(&mut s, &pr, 1000 * MS);
    assert_eq!(ev.iter().filter(|(_, e)| *e == Event::Clock).count(), 49); // ticks 0..=48
}

#[test]
fn short_loop_wraps_inside_the_pattern_and_the_pattern_length_decides_the_end() {
    // Pattern of 5 steps, loop of 3 steps with degrees 1 2 3: plays 1 2 3 1 2, then the song
    // (one pattern) ends.
    let mut l = busy_loop(3);
    for s in 0..3 {
        l.degree.set(s, Cell::Lock(s as i16 + 1));
    }
    let pr = project(pattern(5, vec![l]));
    let mut s = started(&pr, 120_000);
    let ev = run(&mut s, &pr, 2000 * MS);
    assert_eq!(notes(&ev), vec![60, 62, 64, 60, 62]);
    assert!(ev.contains(&(625 * MS, Event::Stop)));
    assert!(!s.is_running());
}

#[test]
fn loop_longer_than_the_pattern_is_cut_and_the_chain_moves_on() {
    let mut first = busy_loop(8); // degree 1 = 60, but the pattern lasts 2 steps
    first.degree.default = 1;
    let mut second = busy_loop(8);
    second.degree.default = 5; // 67
    let mut pr = project(pattern(2, vec![first]));
    let b = SlotRef { page: 0, slot: 1 };
    pr.patterns.put(b, Some(pattern(2, vec![second])));
    pr.chains.get_mut(SlotRef::FIRST).unwrap().entries.push(b);
    let mut s = started(&pr, 120_000);
    assert_eq!(notes(&run(&mut s, &pr, 2000 * MS)), vec![60, 60, 67, 67]);
}

#[test]
fn degrees_snap_from_the_home_scale_to_the_playing_scale() {
    // The design doc's example: D minor degrees 1 3 5 6 7 in D minor pentatonic.
    let d_minor = Scale { root: 2, kind: ScaleKind::Minor };
    let d_pent = Scale { root: 2, kind: ScaleKind::MinorPentatonic };
    let mut l = busy_loop(5);
    for (s, d) in [1, 3, 5, 6, 7].iter().enumerate() {
        l.degree.set(s, Cell::Lock(*d));
    }
    let mut p = pattern(5, vec![l]);
    p.home = d_minor;
    let pr = routed(Project::with_pattern(p.clone(), d_minor));
    let mut s = started(&pr, 120_000);
    assert_eq!(notes(&run(&mut s, &pr, 2000 * MS)), vec![62, 65, 69, 70, 72]); // D F A Bb C
    let pr = routed(Project::with_pattern(p, d_pent));
    let mut s = started(&pr, 120_000);
    assert_eq!(notes(&run(&mut s, &pr, 2000 * MS)), vec![62, 65, 69, 69, 72]); // D F A A C
}

#[test]
fn octave_and_drum_lanes() {
    let mut l = busy_loop(3);
    l.octave.set(1, Cell::Lock(-1));
    l.drum.set(2, Cell::Lock(38));
    let pr = project(pattern(3, vec![l]));
    let mut s = started(&pr, 120_000);
    assert_eq!(notes(&run(&mut s, &pr, 2000 * MS)), vec![60, 48, 38]);
}

#[test]
fn cc_lock_reverts_latch_holds_and_only_changes_are_sent() {
    let mut l = busy_loop(6);
    let lane = l.cc_lane_mut(74).unwrap();
    lane.default = 10;
    lane.set(1, Cell::Lock(100));
    lane.set(3, Cell::Latch(50));
    let pr = project(pattern(6, vec![l]));
    let mut s = started(&pr, 120_000);
    let ev = run(&mut s, &pr, 700 * MS);
    let seq: Vec<String> = ev
        .iter()
        .filter_map(|(_, e)| match e {
            Event::NoteOn { .. } => Some("N".to_string()),
            Event::Cc { value, .. } => Some(format!("c{value}")),
            _ => None,
        })
        .collect();
    // Step 0 default before the note; lock after its note; revert before the next note;
    // latch after its note, then held through steps 4 and 5 without resending.
    assert_eq!(seq, ["c10", "N", "N", "c100", "c10", "N", "N", "c50", "N", "N"]);
}

#[test]
fn jump_while_running_starts_the_new_pattern_on_the_next_step_boundary() {
    let mut a = busy_loop(16);
    a.degree.default = 1;
    let mut b = busy_loop(16);
    b.degree.default = 3;
    let mut pr = project(pattern(16, vec![a]));
    let bref = SlotRef { page: 0, slot: 1 };
    pr.patterns.put(bref, Some(pattern(16, vec![b])));
    pr.chains.get_mut(SlotRef::FIRST).unwrap().entries.push(bref);
    let mut s = started(&pr, 120_000);
    run(&mut s, &pr, 130 * MS); // steps 0 and 1 played, two ticks into step 1
    s.jump(1, 130 * MS, &mut |_, _| {});
    let ev = run(&mut s, &pr, 260 * MS);
    assert_eq!(note_ons(&ev), vec![(250 * MS, 64)]);
    let clocks: Vec<u64> = ev.iter().filter(|(_, e)| *e == Event::Clock).map(|(t, _)| *t).collect();
    assert!(clocks.windows(2).all(|w| w[1] - w[0] == 20_833_333 || w[1] - w[0] == 20_833_334));
}

#[test]
fn song_end_returns_to_the_cue() {
    let mut pr = project(pattern(1, vec![busy_loop(1)]));
    for i in 1..3u8 {
        let r = SlotRef { page: 0, slot: i };
        pr.patterns.put(r, Some(pattern(1, vec![busy_loop(1)])));
        pr.chains.get_mut(SlotRef::FIRST).unwrap().entries.push(r);
    }
    let mut s = started(&pr, 120_000);
    s.jump(1, 0, &mut |_, _| {});
    s.set_cue();
    run(&mut s, &pr, 1000 * MS);
    assert!(!s.is_running());
    assert_eq!(s.position(), 1);
}

#[test]
fn pause_releases_notes_and_resume_continues() {
    let pr = project(pattern(16, vec![busy_loop(16)]));
    let mut s = started(&pr, 120_000);
    run(&mut s, &pr, 10 * MS);
    let mut ev = Vec::new();
    s.pause(10 * MS, &mut |t, e| ev.push((t, e)));
    assert_eq!(ev, vec![(10 * MS, Event::NoteOff { inst: 0, note: 60 }), (10 * MS, Event::Stop)]);
    assert!(run(&mut s, &pr, 5000 * MS).is_empty());
    let mut ev = Vec::new();
    s.play(6000 * MS, &mut |t, e| ev.push((t, e)));
    assert_eq!(ev, vec![(6000 * MS, Event::Continue)]);
}

#[test]
fn edit_while_sounding_releases_the_note_that_was_started() {
    let mut pr = project(pattern(16, vec![busy_loop(16)]));
    let mut s = started(&pr, 120_000);
    run(&mut s, &pr, 0);
    pr.patterns.get_mut(SlotRef::FIRST).unwrap().loops[0].degree.default = 5;
    let ev = run(&mut s, &pr, 62_500_000);
    assert!(ev.contains(&(62_500_000, Event::NoteOff { inst: 0, note: 60 })));
}

#[test]
fn unknown_destination_is_silent() {
    let mut l = busy_loop(4);
    l.dest = "nowhere".into();
    let pr = project(pattern(4, vec![l]));
    let mut s = started(&pr, 120_000);
    assert!(notes(&run(&mut s, &pr, 400 * MS)).is_empty());
}

#[test]
fn no_drift_after_one_hour_on_a_repeating_pattern() {
    let pr = project(pattern(16, vec![busy_loop(16)]));
    let mut s = Sequencer::new(120_000);
    s.set_source(Source::Pattern(SlotRef::FIRST), &pr, 0, &mut |_, _| {});
    s.play(0, &mut |_, _| {});
    let ev = run(&mut s, &pr, 3600 * 1000 * MS);
    assert_eq!(note_ons(&ev).last().unwrap().0, 3_600_000 * MS);
}

#[test]
fn tempo_is_clamped_so_zero_cannot_divide() {
    let mut s = Sequencer::new(0);
    assert_eq!(s.bpm_milli(), 20_000);
    s.set_tempo(1_000_000);
    assert_eq!(s.bpm_milli(), 300_000);
}

#[test]
fn one_advance_call_is_bounded() {
    let pr = project(pattern(32, vec![busy_loop(32)]));
    let mut s = Sequencer::new(300_000);
    s.set_source(Source::Pattern(SlotRef::FIRST), &pr, 0, &mut |_, _| {});
    s.play(0, &mut |_, _| {});
    // Clock ticks and queued notes share one budget of 1024 items per call.
    let mut clocks = 0;
    s.advance(u64::MAX / 2, &pr, &mut |_, e| clocks += (e == Event::Clock) as u32);
    assert!((500..1024).contains(&clocks), "{clocks}");
    let mut more = 0;
    s.advance(u64::MAX / 2, &pr, &mut |_, e| more += (e == Event::Clock) as u32);
    assert!(more > 500, "the next call carries on: {more}");
}

#[test]
fn scale_math() {
    assert_eq!(C_MAJOR.note(9, 0), 71); // past the top degree clamps to it
    assert_eq!(C_MAJOR.note(7, 0), 71);
    assert_eq!(C_MAJOR.note(1, 1), 72);
    assert_eq!(C_MAJOR.snap(61), 60); // c# sits between c and d: the tie goes down
    assert_eq!(C_MAJOR.snap(66), 65); // f# -> f
    assert_eq!(Scale { root: 0, kind: ScaleKind::MajorPentatonic }.snap(65), 64); // f -> e
}

#[test]
fn note_names_use_c3_as_60() {
    assert_eq!(parse_note("c3"), Some(60));
    assert_eq!(parse_note("d2"), Some(50));
    assert_eq!(parse_note("C#1"), Some(37));
    assert_eq!(parse_note("eb-1"), Some(15));
    assert_eq!(parse_note("c-2"), Some(0));
    assert_eq!(parse_note("42"), Some(42));
    assert_eq!(parse_note("h2"), None);
    assert_eq!(note_name(36), "c1");
    assert_eq!(note_name(61), "c#3");
}

#[test]
fn names_count_up_within_nine_characters() {
    assert_eq!(next_name("bass"), "bass2");
    assert_eq!(next_name("bass9"), "bass10");
    assert_eq!(next_name("abcdefghi"), "abcdefgh2");
    assert_eq!(next_name("abcdefgh9"), "abcdefg10");
}

#[test]
fn slot_names() {
    assert_eq!(SlotRef { page: 0, slot: 42 }.to_string(), "f3");
    assert_eq!(SlotRef { page: 1, slot: 0 }.to_string(), "2.a1");
}

#[test]
fn chain_template_brings_its_pattern_pages_and_keeps_slot_positions() {
    let mut src = project(pattern(4, vec![busy_loop(4)]));
    let f3 = SlotRef { page: 0, slot: 42 };
    let mut other = pattern(8, vec![]);
    other.name = "other".into();
    src.patterns.put(f3, Some(other));
    let chain_at = SlotRef { page: 0, slot: 9 };
    src.chains.put(chain_at, Some(Chain { name: "verse".into(), entries: vec![f3, SlotRef::FIRST, f3] }));
    let t = extract(&src, Kind::Chain, chain_at).unwrap();

    let mut dst = project(pattern(4, vec![]));
    let into = SlotRef { page: 0, slot: 5 };
    import(&mut dst, t, into);
    assert_eq!(dst.patterns.pages.len(), 2);
    let c = dst.chains.get(into).unwrap();
    let p1 = SlotRef { page: 1, slot: 42 };
    assert_eq!(c.entries, vec![p1, SlotRef { page: 1, slot: 0 }, p1]);
    assert_eq!(dst.patterns.get(p1).unwrap().name, "other");
    assert_eq!(dst.patterns.pages[1].slots.iter().flatten().count(), 2);
}

#[test]
fn song_template_brings_chain_and_pattern_pages() {
    let mut src = project(pattern(4, vec![busy_loop(4)]));
    let t = extract(&src, Kind::Song, SlotRef::FIRST).unwrap();
    src.songs.put(SlotRef::FIRST, None);
    let into = SlotRef { page: 0, slot: 3 };
    let mut dst = project(pattern(4, vec![]));
    import(&mut dst, t, into);
    let song = dst.songs.get(into).unwrap();
    assert_eq!(song.entries, vec![SlotRef { page: 1, slot: 0 }]);
    let chain = dst.chains.get(song.entries[0]).unwrap();
    assert_eq!(chain.entries, vec![SlotRef { page: 1, slot: 0 }]);
    assert_eq!(dst.patterns.get(chain.entries[0]).unwrap().loops.len(), 1);
    let mut list = Vec::new();
    dst.song_playlist(into, &mut list);
    assert_eq!(list, vec![SlotRef { page: 1, slot: 0 }]);
}

#[test]
fn users_block_deletion() {
    let pr = project(pattern(4, vec![]));
    assert_eq!(pr.users(Kind::Pattern, SlotRef::FIRST), vec!["chain a1 chain1".to_string(), "pattern focus".to_string()]);
    assert!(pr.users(Kind::Pattern, SlotRef { page: 0, slot: 1 }).is_empty());
}

#[test]
fn save_and_load_round_trip() {
    let dir = TempDir::new();
    let path = dir.path().join("state.json");
    let mut st = State::new("a");
    st.project.tempo_milli = 98_500;
    st.project.patterns.get_mut(SlotRef::FIRST).unwrap().loops[0].velocity.set(5, Cell::Lock(77));
    save_atomic(&path, &st).unwrap();
    let (back, outcome) = load(&path, &insts());
    assert_eq!(outcome, LoadOutcome::Loaded);
    assert_eq!(back, st);
    assert!(!path.with_extension("tmp").exists());
}

#[test]
fn missing_file_gives_a_fresh_project_on_the_first_instrument() {
    let dir = TempDir::new();
    let (st, outcome) = load(&dir.path().join("none.json"), &insts());
    assert_eq!(outcome, LoadOutcome::Missing);
    assert_eq!(st, State::new("a"));
}

#[test]
fn corrupt_file_is_moved_aside() {
    let dir = TempDir::new();
    let path = dir.path().join("state.json");
    std::fs::write(&path, b"{ half a fi").unwrap();
    let (st, outcome) = load(&path, &insts());
    assert_eq!(outcome, LoadOutcome::Corrupt(path.with_extension("bad")));
    assert_eq!(st, State::new("a"));
    assert!(path.with_extension("bad").exists());
}

#[test]
fn cut_before_rename_keeps_old_state() {
    let dir = TempDir::new();
    let path = dir.path().join("state.json");
    let mut old = State::new("a");
    old.project.tempo_milli = 133_000;
    save_atomic(&path, &old).unwrap();
    std::fs::write(path.with_extension("tmp"), b"{ interrupted").unwrap();
    assert_eq!(load(&path, &insts()).0.project.tempo_milli, 133_000);
}

#[test]
fn milestone_one_state_is_converted_and_sounds_the_same() {
    let dir = TempDir::new();
    let path = dir.path().join("state.json");
    let step = |on: bool, note: u8| serde_json::json!({"on": on, "note": note, "velocity": 90});
    let mut t0: Vec<_> = (0..32).map(|_| step(false, 60)).collect();
    t0[0] = step(true, 64);
    t0[1] = step(true, 47);
    t0[2] = step(true, 73);
    let t1: Vec<_> = (0..32).map(|i| step(i == 0, 30)).collect();
    let old = serde_json::json!({"pattern": {"tracks": [{"steps": t0}, {"steps": t1}]}, "bpm_milli": 131000});
    std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
    let (st, outcome) = load(&path, &insts());
    assert_eq!(outcome, LoadOutcome::Converted(path.with_extension("m1.json")));
    assert_eq!(st.project.tempo_milli, 131_000);
    assert!(st.project.instruments.is_empty(), "the engine fills the rig from its routing file");
    let pr = routed(st.project);
    let mut s = started(&pr, 120_000);
    let ev = run(&mut s, &pr, 300 * MS);
    let got: Vec<(u8, u8)> = ev
        .iter()
        .filter_map(|(_, e)| match e {
            Event::NoteOn { inst, note, .. } => Some((*inst, *note)),
            _ => None,
        })
        .collect();
    assert_eq!(got, vec![(0, 64), (1, 30), (0, 47), (0, 73)]);
}

#[test]
fn autosave_waits_for_quiet_but_not_forever() {
    let mut a = Autosave::new(3000 * MS, 10_000 * MS);
    assert!(!a.due(0));
    a.mark_dirty(0);
    assert!(!a.due(2999 * MS));
    assert!(a.due(3000 * MS));
    a.saved();
    assert!(!a.due(9000 * MS));

    let mut b = Autosave::new(3000 * MS, 10_000 * MS);
    for sec in 0..10 {
        b.mark_dirty(sec * 1000 * MS);
        assert!(!b.due(sec * 1000 * MS + 999 * MS));
    }
    assert!(b.due(10_000 * MS));
}

#[test]
fn midi_bytes_follow_the_spec() {
    use seq_engine::midi::encode;
    assert_eq!(encode(Event::NoteOn { inst: 0, note: 60, velocity: 100 }, 1), ([0x90, 60, 100], 3));
    assert_eq!(encode(Event::NoteOff { inst: 2, note: 64 }, 16), ([0x8F, 64, 0], 3));
    assert_eq!(encode(Event::NoteOn { inst: 0, note: 60, velocity: 100 }, 0), ([0x90, 60, 100], 3)); // channel clamped
    assert_eq!(encode(Event::Cc { inst: 0, cc: 74, value: 100 }, 3), ([0xB2, 74, 100], 3));
    assert_eq!(encode(Event::Clock, 5).0[0], 0xF8);
    assert_eq!(encode(Event::Start, 5).0[0], 0xFA);
    assert_eq!(encode(Event::Continue, 5).0[0], 0xFB);
    assert_eq!(encode(Event::Stop, 5).0[0], 0xFC);
}

fn ons_with_velocity(ev: &[(u64, Event)], want: u8) -> Vec<(u64, u8, u8)> {
    ev.iter()
        .filter_map(|&(t, e)| match e {
            Event::NoteOn { inst, note, velocity } if inst == want => Some((t, note, velocity)),
            _ => None,
        })
        .collect()
}

#[test]
fn ratchet_splits_a_step_into_even_hits_with_velocity_and_pitch_ramps() {
    let mut l = busy_loop(16);
    l.ratchet.set(0, Cell::Lock(4));
    l.ratchet_vel.set(0, Cell::Lock(1)); // up
    l.ratchet_pitch.set(0, Cell::Lock(1)); // up one degree per hit
    let pr = project(pattern(16, vec![l]));
    let mut s = started(&pr, 120_000);
    let ev = run(&mut s, &pr, 130 * MS);
    assert_eq!(
        ons_with_velocity(&ev, 0),
        vec![(0, 60, 40), (31_250_000, 62, 60), (62_500_000, 64, 80), (93_750_000, 65, 100), (125 * MS, 60, 100)]
    );
    // Each hit ends before the next starts (gate 62.5 ms is cut to the 31.25 ms spacing).
    let kinds: Vec<&str> = ev
        .iter()
        .filter_map(|(_, e)| match e {
            Event::NoteOn { .. } => Some("on"),
            Event::NoteOff { .. } => Some("off"),
            _ => None,
        })
        .collect();
    assert_eq!(kinds, ["on", "off", "on", "off", "on", "off", "on", "off", "on"]);
}

#[test]
fn swing_delays_every_second_step_and_a_loop_can_override_it() {
    let mut straight = busy_loop(16);
    straight.dest = "b".into();
    straight.swing = Some(50);
    let mut p = pattern(16, vec![busy_loop(16), straight]);
    p.swing = 75;
    let pr = project(p);
    let mut s = started(&pr, 120_000);
    let ev = run(&mut s, &pr, 450 * MS);
    let times = |inst| ons_with_velocity(&ev, inst).iter().map(|x| x.0 / 100_000).collect::<Vec<_>>();
    assert_eq!(times(0), [0, 1875, 2500, 4375]); // 0, 187.5, 250, 437.5 ms
    assert_eq!(times(1), [0, 1250, 2500, 3750]);
}

#[test]
fn sine_modulator_moves_velocity_in_time_with_the_beat() {
    let mut l = busy_loop(16);
    l.velocity.default = 64;
    let mut m = Mod::new(Target::Velocity);
    m.rate = Rate::Beats(400); // one cycle per 16 steps
    m.depth = 25;
    m.retrigger = Retrigger::Loop;
    l.mods.push(m);
    let pr = project(pattern(16, vec![l]));
    let mut s = started(&pr, 120_000);
    let ev = run(&mut s, &pr, 2000 * MS - 1);
    let v: Vec<u8> = ons_with_velocity(&ev, 0).iter().map(|x| x.2).collect();
    // 64 + 0.25 * 127 * sin(2 pi k / 16): k 0 -> 64, k 2 -> 86, k 4 -> 96, k 12 -> 32.
    assert_eq!((v[0], v[2], v[4], v[8], v[12]), (64, 86, 96, 64, 32));
}

#[test]
fn pitch_modulation_moves_scale_degrees() {
    let mut l = busy_loop(16);
    let mut m = Mod::new(Target::Pitch);
    m.depth = 0;
    m.offset = 15; // 0.15 of 7 degrees rounds to one degree
    l.mods.push(m);
    let pr = project(pattern(16, vec![l]));
    let mut s = started(&pr, 120_000);
    assert_eq!(notes(&run(&mut s, &pr, 10 * MS)), [62]);
}

fn random_velocities(reseed_each_pass: bool) -> Vec<u8> {
    let mut l = busy_loop(4);
    l.velocity.default = 64;
    let mut m = Mod::new(Target::Velocity);
    m.shape = Shape::Random;
    m.depth = 50;
    m.retrigger = Retrigger::Step;
    m.seed = 1234;
    l.mods.push(m);
    if reseed_each_pass {
        l.events[0].push(SysEvent::Reseed(Target::Velocity));
    }
    let pr = project(pattern(8, vec![l]));
    let mut s = started(&pr, 120_000);
    ons_with_velocity(&run(&mut s, &pr, 1000 * MS - 1), 0).iter().map(|x| x.2).collect()
}

#[test]
fn random_sample_and_hold_repeats_each_pass_until_reseeded() {
    let v = random_velocities(false);
    assert_eq!(v.len(), 8);
    assert_eq!(v[..4], v[4..], "same seed, same values every pass");
    assert!(v[..4].iter().any(|x| *x != v[0]), "values vary within a pass: {v:?}");
    let r = random_velocities(true);
    assert_ne!(r[..4], r[4..], "a reseed event on step 1 gives new values every pass");
}

#[test]
fn modulated_cc_streams_between_steps_at_clock_rate() {
    let mut l = busy_loop(16);
    l.cc_lane_mut(74).unwrap().default = 64;
    let mut m = Mod::new(Target::Cc(74));
    m.rate = Rate::Beats(100);
    m.depth = 50;
    l.mods.push(m);
    let pr = project(pattern(16, vec![l]));
    let mut s = started(&pr, 120_000);
    let ccs: Vec<(u64, u8)> = run(&mut s, &pr, 45 * MS)
        .iter()
        .filter_map(|&(t, e)| match e {
            Event::Cc { value, .. } => Some((t, value)),
            _ => None,
        })
        .collect();
    // 64 + 0.5 * 127 * sin(2 pi t / 24 ticks): tick 1 -> 80, tick 2 -> 96.
    assert_eq!(ccs, [(0, 64), (20_833_333, 80), (41_666_666, 96)]);
}

#[test]
fn state_files_from_before_milestone_3_still_load() {
    let dir = TempDir::new();
    let path = dir.path().join("state.json");
    let mut v = serde_json::to_value(State::new("a")).unwrap();
    let lp = &mut v["project"]["patterns"]["pages"][0]["slots"][0];
    lp.as_object_mut().unwrap().remove("swing");
    for k in ["ratchet", "ratchet_vel", "ratchet_pitch", "swing", "mods", "events"] {
        lp["loops"][0].as_object_mut().unwrap().remove(k);
    }
    v["presets"] = serde_json::json!({
        "pitch": [1, 3, 5, 2], "velocity": [100], "length": [3], "drum": [36], "cc": [[74, 0]],
        "selected": [0, 3, 0, 0, 0, 0], "octave": 1, "cc_mode": "Lock"
    });
    std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
    let (st, outcome) = load(&path, &insts());
    assert_eq!(outcome, LoadOutcome::Loaded);
    let p = st.project.patterns.get(SlotRef::FIRST).unwrap();
    assert_eq!(p.swing, 50);
    assert_eq!((p.loops[0].ratchet.value(3), p.loops[0].events.len()), (1, STEPS));
    assert_eq!(st.presets.pitch, [1, 3, 5, 2]);
    assert_eq!((st.presets.selected.len(), st.presets.selected[1]), (8, 3));
    assert_eq!(st.presets.ratchet, [1, 2, 3, 4, 6, 8]);
}

fn kit(choke_closed: Option<u8>, choke_open: Option<u8>) -> Project {
    let mut open = Loop::new("open", "a");
    open.on.set(0, Cell::Lock(1));
    open.drum.default = 46;
    open.gate.default = 24; // four steps
    open.group = Some(0);
    open.choke = choke_open;
    let mut closed = Loop::new("closed", "a");
    closed.on.set(1, Cell::Lock(1));
    closed.drum.default = 42;
    closed.group = Some(0);
    closed.choke = choke_closed;
    let mut p = pattern(16, vec![open, closed]);
    p.groups.push(Group { name: "kit".into() });
    project(p)
}

fn note_offs(ev: &[(u64, Event)]) -> Vec<(u64, u8)> {
    ev.iter()
        .filter_map(|&(t, e)| match e {
            Event::NoteOff { note, .. } => Some((t, note)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_voice_cuts_the_voices_of_its_choke_group() {
    let pr = kit(Some(1), Some(1));
    let mut s = started(&pr, 120_000);
    let ev = run(&mut s, &pr, 600 * MS);
    // The closed hat at 125 ms ends the open hat, right before its own note.
    assert_eq!(note_offs(&ev)[0], (125 * MS, 46));
    let i_off = ev.iter().position(|(_, e)| matches!(e, Event::NoteOff { note: 46, .. })).unwrap();
    let i_on = ev.iter().position(|(_, e)| matches!(e, Event::NoteOn { note: 42, .. })).unwrap();
    assert!(i_off < i_on);

    // Different numbers: the open hat rings for its full four steps.
    let pr = kit(Some(1), Some(2));
    let mut s = started(&pr, 120_000);
    let offs = note_offs(&run(&mut s, &pr, 600 * MS));
    assert!(offs.contains(&(500 * MS, 46)), "{offs:?}");
}

#[test]
fn loops_send_to_instruments_by_name_and_follow_a_rename() {
    let mut l = busy_loop(16);
    l.dest = "b".into();
    let mut pr = project(pattern(16, vec![l]));
    let inst_of = |pr: &Project| {
        let mut s = started(pr, 120_000);
        run(&mut s, pr, 10 * MS).iter().find_map(|(_, e)| match e {
            Event::NoteOn { inst, .. } => Some(*inst),
            _ => None,
        })
    };
    assert_eq!(inst_of(&pr), Some(1));
    pr.rename_instrument("b", "bass");
    pr.instruments[1].name = "bass".into();
    assert_eq!(pr.patterns.get(SlotRef::FIRST).unwrap().loops[0].dest, "bass");
    assert_eq!(inst_of(&pr), Some(1));
    pr.instruments.remove(1);
    assert_eq!(inst_of(&pr), None, "an instrument that is gone leaves its loops silent");
}

#[test]
fn group_rows_and_removing_a_group_with_its_voices() {
    let mut p = pattern(16, vec![Loop::new("bass", "a"), Loop::new("k", "a"), Loop::new("lead", "a"), Loop::new("h", "a")]);
    p.groups = vec![Group { name: "g0".into() }, Group { name: "kit".into() }];
    p.loops[1].group = Some(1);
    p.loops[3].group = Some(1);
    assert_eq!(
        p.rows(),
        [LoopRow::Loop(0), LoopRow::Loop(2), LoopRow::Group(0), LoopRow::Group(1), LoopRow::Voice(1), LoopRow::Voice(3)]
    );
    p.remove_group(0);
    assert_eq!(p.groups.len(), 1);
    assert_eq!(p.loops[1].group, Some(0), "later groups move down");
    p.remove_group(0);
    let names: Vec<&str> = p.loops.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["bass", "lead"]);
}

#[test]
fn a_rig_from_the_library_replaces_the_instruments() {
    let dir = TempDir::new();
    let mut lib = Library::load(dir.path());
    let rig = vec![Instrument { name: "drums".into(), port: "Laptop".into(), channel: 10 }];
    let (path, data) = lib.store(Template::Rig { name: "live".into(), instruments: rig.clone() });
    std::fs::write(&path, data).unwrap();
    let lib = Library::load(dir.path());
    assert_eq!(lib.rigs().len(), 1);
    assert!(lib.rows(Kind::Pattern).is_empty(), "rigs are not listed with patterns");
    let mut pr = project(pattern(16, vec![busy_loop(16)]));
    import(&mut pr, lib.items[lib.rigs()[0].0].clone(), SlotRef::FIRST);
    assert_eq!(pr.instruments, rig);
}
