use seq_engine::library::{extract, import};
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
    Project::with_pattern(p, C_MAJOR)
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
    let mut s = Sequencer::new(bpm_milli, insts());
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
    let pr = Project::with_pattern(p.clone(), d_minor);
    let mut s = started(&pr, 120_000);
    assert_eq!(notes(&run(&mut s, &pr, 2000 * MS)), vec![62, 65, 69, 70, 72]); // D F A Bb C
    let pr = Project::with_pattern(p, d_pent);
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
    let mut s = Sequencer::new(120_000, insts());
    s.set_source(Source::Pattern(SlotRef::FIRST), &pr, 0, &mut |_, _| {});
    s.play(0, &mut |_, _| {});
    let ev = run(&mut s, &pr, 3600 * 1000 * MS);
    assert_eq!(note_ons(&ev).last().unwrap().0, 3_600_000 * MS);
}

#[test]
fn tempo_is_clamped_so_zero_cannot_divide() {
    let mut s = Sequencer::new(0, insts());
    assert_eq!(s.bpm_milli(), 20_000);
    s.set_tempo(1_000_000);
    assert_eq!(s.bpm_milli(), 300_000);
}

#[test]
fn one_advance_call_is_bounded() {
    let pr = project(pattern(32, vec![busy_loop(32)]));
    let mut s = Sequencer::new(300_000, insts());
    s.set_source(Source::Pattern(SlotRef::FIRST), &pr, 0, &mut |_, _| {});
    s.play(0, &mut |_, _| {});
    let mut clocks = 0;
    s.advance(u64::MAX / 2, &pr, &mut |_, e| clocks += (e == Event::Clock) as u32);
    assert_eq!(clocks, 1024);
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
    let mut s = started(&st.project, 120_000);
    let ev = run(&mut s, &st.project, 300 * MS);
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
