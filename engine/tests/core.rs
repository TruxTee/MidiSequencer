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
    p.instruments = insts().iter().enumerate().map(|(i, n)| Instrument::new(n, "x", i as u8 + 1)).collect();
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
    once(routed(Project::with_pattern(p, C_MAJOR)))
}

/// The chain plays its patterns once: the loop markers of a new chain removed.
fn once(mut pr: Project) -> Project {
    pr.chains.at_mut(SlotRef::FIRST).unwrap().marks.clear();
    pr
}

fn mark(step: u32, kind: Marker) -> Mark {
    Mark { step, kind }
}

/// Starts the focused chain's blocks in the order given.
fn blocks(pr: &mut Project, list: &[(Id, u32)]) {
    pr.chains.get_mut(pr.focus.chain).unwrap().blocks = list.iter().map(|&(pattern, start)| Block { pattern, start }).collect();
}

fn timed(ev: &[(u64, Event)]) -> Vec<(u64, u8)> {
    let mut v = note_ons(ev);
    v.sort_unstable();
    v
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
    s.set_source(Source::Song(pr.focus.song), pr, 0, &mut |_, _| {});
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
    let b = pr.patterns.insert(SlotRef { page: 0, slot: 1 }, pattern(2, vec![second]));
    pr.append_block(pr.focus.chain, b);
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
    let pr = once(routed(Project::with_pattern(p.clone(), d_minor)));
    let mut s = started(&pr, 120_000);
    assert_eq!(notes(&run(&mut s, &pr, 2000 * MS)), vec![62, 65, 69, 70, 72]); // D F A Bb C
    let pr = once(routed(Project::with_pattern(p, d_pent)));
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
    let bref = pr.patterns.insert(SlotRef { page: 0, slot: 1 }, pattern(16, vec![b]));
    pr.append_block(pr.focus.chain, bref);
    let mut s = started(&pr, 120_000);
    run(&mut s, &pr, 130 * MS); // steps 0 and 1 played, two ticks into step 1
    s.jump(16, 130 * MS, &mut |_, _| {}); // the second pattern's first step
    let ev = run(&mut s, &pr, 260 * MS);
    assert_eq!(note_ons(&ev), vec![(250 * MS, 64)]);
    let clocks: Vec<u64> = ev.iter().filter(|(_, e)| *e == Event::Clock).map(|(t, _)| *t).collect();
    assert!(clocks.windows(2).all(|w| w[1] - w[0] == 20_833_333 || w[1] - w[0] == 20_833_334));
}

#[test]
fn song_end_and_dot_return_to_the_nearest_cue_marker_else_the_chain_start() {
    let mut pr = project(pattern(1, vec![busy_loop(1)]));
    for i in 1..4u8 {
        let r = pr.patterns.insert(SlotRef { page: 0, slot: i }, pattern(1, vec![busy_loop(1)]));
        pr.append_block(pr.focus.chain, r);
    }
    // Patterns at steps 0 1 | cue | 2 3.
    pr.chains.at_mut(SlotRef::FIRST).unwrap().marks.push(mark(2, Marker::Cue));
    let mut s = started(&pr, 120_000);
    s.jump(1, 0, &mut |_, _| {});
    assert_eq!(s.cue(), 0, "before the marker: the chain's start");
    s.jump(3, 0, &mut |_, _| {});
    assert_eq!(s.cue(), 2);
    s.jump_to_cue(0, &mut |_, _| {});
    assert_eq!(s.position(), 2);
    run(&mut s, &pr, 1000 * MS);
    assert!(!s.is_running());
    assert_eq!(s.position(), 2, "the song's end returns to the cue marker");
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
    pr.patterns.at_mut(SlotRef::FIRST).unwrap().loops[0].degree.default = 5;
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
    s.set_source(Source::Pattern(pr.focus.pattern), &pr, 0, &mut |_, _| {});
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
    s.set_source(Source::Pattern(pr.focus.pattern), &pr, 0, &mut |_, _| {});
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
fn chain_template_brings_its_pattern_pages_with_new_ids_and_keeps_slot_positions() {
    let mut src = project(pattern(4, vec![busy_loop(4)]));
    let first = src.focus.pattern;
    let f3 = SlotRef { page: 0, slot: 42 };
    let mut other = pattern(8, vec![]);
    other.name = "other".into();
    let other = src.patterns.insert(f3, other);
    let chain_at = SlotRef { page: 0, slot: 9 };
    let mut verse = Chain::new("verse");
    let at = |pattern, start| Block { pattern, start };
    verse.blocks = vec![at(other, 0), at(first, 8), at(other, 12)];
    verse.marks = vec![mark(0, Marker::LoopIn), mark(8, Marker::LoopOut), mark(20, Marker::LoopOut)];
    src.chains.insert(chain_at, verse);
    let t = extract(&src, Kind::Chain, chain_at).unwrap();

    let mut dst = project(pattern(4, vec![]));
    let into = SlotRef { page: 0, slot: 5 };
    import(&mut dst, t, into);
    assert_eq!(dst.patterns.pages.len(), 2);
    let c = dst.chains.at(into).unwrap();
    let ids: Vec<Id> = c.patterns().collect();
    assert_eq!(dst.patterns.find(ids[0]), Some(SlotRef { page: 1, slot: 42 }), "slot position kept");
    assert_eq!(dst.patterns.find(ids[1]), Some(SlotRef { page: 1, slot: 0 }));
    assert_eq!(ids[2], ids[0], "one pattern used twice stays one pattern");
    assert!(!ids.contains(&dst.focus.pattern), "new IDs, not the ones already in the project");
    assert_eq!(c.blocks.iter().map(|b| b.start).collect::<Vec<_>>(), [0, 8, 12], "blocks keep their steps");
    assert_eq!(c.marks, [mark(0, Marker::LoopIn), mark(8, Marker::LoopOut), mark(20, Marker::LoopOut)]);
    assert_eq!(dst.patterns.get(ids[0]).unwrap().name, "other");
    assert_eq!(dst.patterns.pages[1].slots.iter().flatten().count(), 2);
    assert_ne!(c.id, dst.focus.chain);
    // Each import gets a folder of its own, named after what was imported.
    assert_eq!(dst.patterns.pages[1].folder, "verse");
    assert_eq!(dst.page_label(Kind::Pattern, 1), "verse/main");
    let t = extract(&src, Kind::Chain, chain_at).unwrap();
    import(&mut dst, t, SlotRef { page: 0, slot: 6 });
    assert_eq!(dst.patterns.pages[2].folder, "verse 2");
    assert_eq!(dst.patterns.pages[0].folder, "", "the project's own pages stay outside folders");
}

#[test]
fn song_template_brings_chain_and_pattern_pages() {
    let mut src = project(pattern(4, vec![busy_loop(4)]));
    let t = extract(&src, Kind::Song, SlotRef::FIRST).unwrap();
    src.songs.put(SlotRef::FIRST, None);
    let into = SlotRef { page: 0, slot: 3 };
    let mut dst = project(pattern(4, vec![]));
    import(&mut dst, t, into);
    let song = dst.songs.at(into).unwrap();
    assert_eq!(dst.chains.find(song.entries[0]), Some(SlotRef { page: 1, slot: 0 }));
    let chain = dst.chains.get(song.entries[0]).unwrap();
    let pats: Vec<Id> = chain.patterns().collect();
    assert_eq!(dst.patterns.find(pats[0]), Some(SlotRef { page: 1, slot: 0 }));
    assert_eq!(dst.patterns.get(pats[0]).unwrap().loops.len(), 1);
    let mut t = Timeline::default();
    dst.song_timeline(song.id, &mut t);
    assert_eq!(t.placed.iter().map(|p| p.pattern).collect::<Vec<_>>(), pats);
}

#[test]
fn references_follow_ids_not_slots() {
    // Moving an element to another slot changes no reference.
    let mut pr = project(pattern(4, vec![busy_loop(4)]));
    let id = pr.focus.pattern;
    let p = pr.patterns.at(SlotRef::FIRST).cloned();
    pr.patterns.put(SlotRef::FIRST, None);
    pr.patterns.put(SlotRef { page: 0, slot: 20 }, p);
    assert_eq!(pr.chains.get(pr.focus.chain).unwrap().patterns().collect::<Vec<_>>(), vec![id]);
    let mut t = Timeline::default();
    pr.song_timeline(pr.focus.song, &mut t);
    assert_eq!(t.placed.len(), 1);
    assert_eq!(pr.patterns.find(t.placed[0].pattern), Some(SlotRef { page: 0, slot: 20 }));
    // A new element never reuses an ID in use.
    let n = pr.patterns.insert(SlotRef::FIRST, pattern(4, vec![]));
    assert_ne!(n, id);
}

#[test]
fn duplicate_names_are_found() {
    let mut pr = project(pattern(4, vec![]));
    let first = pr.focus.pattern;
    assert!(!pr.name_taken(Kind::Pattern, "p", first), "its own name does not count");
    assert!(pr.name_taken(Kind::Pattern, "p", Id::NONE));
    assert!(!pr.name_taken(Kind::Chain, "p", Id::NONE), "names are per kind");
    pr.patterns.insert(SlotRef { page: 0, slot: 1 }, pattern(4, vec![]));
    assert!(pr.name_taken(Kind::Pattern, "p", first));
}

#[test]
fn users_block_deletion() {
    let mut pr = project(pattern(4, vec![]));
    assert_eq!(pr.users(Kind::Pattern, pr.focus.pattern), vec!["chain chain1".to_string(), "pattern focus".to_string()]);
    let other = pr.patterns.insert(SlotRef { page: 0, slot: 1 }, pattern(4, vec![]));
    assert!(pr.users(Kind::Pattern, other).is_empty());
}

#[test]
fn save_and_load_round_trip() {
    let dir = TempDir::new();
    let path = dir.path().join("state.json");
    let mut st = State::new("a");
    st.project.songs.at_mut(SlotRef::FIRST).unwrap().tempo_milli = 98_500;
    st.project.patterns.at_mut(SlotRef::FIRST).unwrap().loops[0].velocity.set(5, Cell::Lock(77));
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
    old.project.songs.at_mut(SlotRef::FIRST).unwrap().tempo_milli = 133_000;
    save_atomic(&path, &old).unwrap();
    std::fs::write(path.with_extension("tmp"), b"{ interrupted").unwrap();
    assert_eq!(load(&path, &insts()).0.project.tempo_milli(), 133_000);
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
    assert_eq!(st.project.tempo_milli(), 131_000);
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
    p.swing = Some(75);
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
    lp.as_object_mut().unwrap().remove("own_swing");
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
    let p = st.project.patterns.at(SlotRef::FIRST).unwrap();
    assert_eq!(p.swing, None, "no swing: follows the chain");
    assert_eq!((p.loops[0].ratchet.value(3), p.loops[0].events.len()), (1, STEPS));
    assert_eq!(st.presets.pitch, [1, 3, 5, 2]);
    assert_eq!((st.presets.selected.len(), st.presets.selected[1]), (7, 3));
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
    p.groups.push(Group::new("kit"));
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
    assert_eq!(pr.patterns.at(SlotRef::FIRST).unwrap().loops[0].dest, "bass");
    assert_eq!(inst_of(&pr), Some(1));
    pr.instruments.remove(1);
    assert_eq!(inst_of(&pr), None, "an instrument that is gone leaves its loops silent");
}

#[test]
fn group_rows_and_removing_a_group_with_its_voices() {
    let mut p = pattern(16, vec![Loop::new("bass", "a"), Loop::new("k", "a"), Loop::new("lead", "a"), Loop::new("h", "a")]);
    p.groups = vec![Group::new("g0"), Group::new("kit")];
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
    let rig = vec![Instrument::new("drums", "Laptop", 10)];
    let (path, data) = lib.store(Template::Rig { name: "live".into(), instruments: rig.clone() });
    std::fs::write(&path, data).unwrap();
    let lib = Library::load(dir.path());
    assert_eq!(lib.rigs().len(), 1);
    assert!(lib.rows(Kind::Pattern).is_empty(), "rigs are not listed with patterns");
    let mut pr = project(pattern(16, vec![busy_loop(16)]));
    import(&mut pr, lib.items[lib.rigs()[0].0].clone(), SlotRef::FIRST);
    assert_eq!(pr.instruments, rig);
}

#[test]
fn loop_markers_repeat_their_patterns_until_stopped() {
    let one = |degree: i16| {
        let mut l = busy_loop(1);
        l.degree.default = degree;
        pattern(1, vec![l])
    };
    let mut pr = project(one(1)); // a1: 60
    let b = pr.patterns.insert(SlotRef { page: 0, slot: 1 }, one(5)); // 67
    let c = pr.patterns.insert(SlotRef { page: 0, slot: 2 }, one(3)); // 64
    let a = pr.focus.pattern;
    use Marker::{LoopIn, LoopOut};
    blocks(&mut pr, &[(a, 0), (b, 1), (c, 2)]);
    // An empty loop and a loop out without a loop in change nothing.
    pr.chains.at_mut(SlotRef::FIRST).unwrap().marks = vec![mark(0, LoopOut), mark(1, LoopIn), mark(1, LoopOut), mark(1, LoopIn), mark(3, LoopOut)];
    let mut s = started(&pr, 120_000);
    let ev = run(&mut s, &pr, 1000 * MS); // steps of 125 ms at 0..=1000
    assert_eq!(notes(&ev), vec![60, 67, 64, 67, 64, 67, 64, 67, 64]);
    assert!(s.is_running(), "a loop has no song end");
}

#[test]
fn feedback_mirror_tracks_what_the_controller_received() {
    use seq_engine::control::Mirror;
    let mut m = Mirror::default();
    let led_on = [0xBF, 37, 127];
    assert!(m.differs(led_on));
    assert!(m.differs(led_on), "a refused send leaves it different");
    m.sent(led_on);
    assert!(!m.differs(led_on), "same state again: nothing to send");
    assert!(m.differs([0xBF, 38, 127]), "another CC is tracked on its own");
    assert!(m.differs([0xBF, 37, 0]));
    m.sent([0xEF, 120, 0]);
    assert!(!m.differs([0xEF, 120, 0]), "tempo (pitch bend) has its own slot");
    assert!(m.differs([0xEF, 121, 0]));
    m.forget();
    assert!(m.differs(led_on), "after a reconnect everything goes out again");
}

#[test]
fn a_pattern_follows_its_chains_swing_unless_it_has_its_own() {
    let mut pr = project(pattern(16, vec![busy_loop(16)]));
    pr.chains.at_mut(SlotRef::FIRST).unwrap().swing = 75;
    let mut s = started(&pr, 120_000);
    let times = |ev: &[(u64, Event)]| ons_with_velocity(ev, 0).iter().map(|x| x.0 / 100_000).collect::<Vec<_>>();
    assert_eq!(times(&run(&mut s, &pr, 300 * MS)), [0, 1875, 2500], "the chain's 75 delays step 2 by half a step");

    pr.patterns.at_mut(SlotRef::FIRST).unwrap().swing = Some(50);
    let mut s = started(&pr, 120_000);
    assert_eq!(times(&run(&mut s, &pr, 300 * MS)), [0, 1250, 2500], "own swing wins");

    // Played alone (while edited), the pattern takes the swing of the chain in focus.
    pr.patterns.at_mut(SlotRef::FIRST).unwrap().swing = None;
    let mut s = Sequencer::new(120_000);
    s.set_source(Source::Pattern(pr.focus.pattern), &pr, 0, &mut |_, _| {});
    s.play(0, &mut |_, _| {});
    assert_eq!(times(&run(&mut s, &pr, 300 * MS)), [0, 1875, 2500]);
}

#[test]
fn mute_silences_solo_wins_and_a_muted_voice_chokes_nothing() {
    let mut a = busy_loop(16);
    a.velocity.default = 10;
    let mut b = busy_loop(16);
    b.velocity.default = 20;
    let vels = |pr: &Project| {
        let mut s = started(pr, 120_000);
        let mut v: Vec<u8> = ons_with_velocity(&run(&mut s, pr, 10 * MS), 0).iter().map(|x| x.2).collect();
        v.sort();
        v
    };
    let mut pr = project(pattern(16, vec![a, b]));
    assert_eq!(vels(&pr), [10, 20]);
    p(&mut pr).loops[0].mute = true;
    assert_eq!(vels(&pr), [20]);
    p(&mut pr).loops[0].solo = true;
    assert_eq!(vels(&pr), [10], "solo wins over mute and silences the rest");
    p(&mut pr).loops[1].solo = true;
    assert_eq!(vels(&pr), [10, 20], "solos add up");

    // A group's button covers its voices.
    let mut pr = kit(Some(1), Some(1));
    let ons = |pr: &Project| {
        let mut s = started(pr, 120_000);
        notes(&run(&mut s, pr, 600 * MS))
    };
    p(&mut pr).groups[0].mute = true;
    assert!(ons(&pr).is_empty());
    p(&mut pr).groups[0].mute = false;
    // The muted closed hat no longer cuts the open hat: it rings its full four steps.
    p(&mut pr).loops[1].mute = true;
    let mut s = started(&pr, 120_000);
    let offs = note_offs(&run(&mut s, &pr, 600 * MS));
    assert_eq!(offs, [(500 * MS, 46)]);
    assert!(!serde_json::to_string(&pr).unwrap().contains("mute"), "live state is not saved");
}

fn p(pr: &mut Project) -> &mut Pattern {
    pr.patterns.at_mut(SlotRef::FIRST).unwrap()
}

#[test]
fn files_from_before_song_tempo_and_chain_swing_are_converted() {
    let dir = TempDir::new();
    let path = dir.path().join("state.json");
    let mut st = State::new("a");
    let r2 = SlotRef { page: 0, slot: 1 };
    st.project.patterns.put(r2, Some(Pattern::new("p2", C_MAJOR)));
    let mut v = serde_json::to_value(&st).unwrap();
    v["project"]["tempo_milli"] = 97_000.into();
    let song = v["project"]["songs"]["pages"][0]["slots"][0].as_object_mut().unwrap();
    song.remove("tempo_milli");
    let slots = &mut v["project"]["patterns"]["pages"][0]["slots"];
    for (i, swing) in [(0, 50), (1, 62)] {
        let p = slots[i].as_object_mut().unwrap();
        p.remove("own_swing");
        p.insert("swing".into(), swing.into());
    }
    // Presets from before the Note parameter: Pitch second, Drum fifth.
    v["presets"]["selected"] = serde_json::json!([0, 2, 1, 3, 9, 1, 0, 4]);
    std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
    let (st, _) = load(&path, &insts());
    assert_eq!(st.project.tempo_milli(), 97_000);
    let swing = |r| st.project.patterns.at(r).unwrap().swing;
    assert_eq!((swing(SlotRef::FIRST), swing(r2)), (None, Some(62)), "straight follows the chain, others stay");
    assert_eq!(st.project.chains.at(SlotRef::FIRST).unwrap().swing, 50);
    assert_eq!(st.presets.selected, [0, 2, 1, 3, 1, 0, 4], "Drum's selection dropped");
    let again = serde_json::to_value(&st).unwrap();
    let p2 = &again["project"]["patterns"]["pages"][0]["slots"][1];
    assert_eq!((p2.get("swing"), p2["own_swing"].as_u64()), (None, Some(62)), "only the new field is written back");
    assert!(again["project"].get("tempo_milli").is_none());
}

#[test]
fn files_from_before_ids_get_ids_from_their_slots() {
    // Build a project, then write it the way files did before IDs: no element IDs, and
    // every reference a {page, slot} object.
    let dir = TempDir::new();
    let path = dir.path().join("state.json");
    let mut st = State::new("a");
    let pr = &mut st.project;
    pr.patterns.pages.push(Page::new("more"));
    let mut far = Pattern::new("far", C_MAJOR);
    far.length = 3;
    let far = pr.patterns.insert(SlotRef { page: 1, slot: 9 }, far);
    let near = pr.patterns.insert(SlotRef { page: 0, slot: 4 }, Pattern::new("near", C_MAJOR));
    let c = pr.focus.chain;
    blocks(pr, &[(far, 0), (near, 3)]);
    pr.focus.pattern = far;
    let slot_of = |pr: &Project, k: Kind, id: Id| {
        let r = pr.find(k, id).unwrap();
        serde_json::json!({ "page": r.page, "slot": r.slot })
    };
    let mut v = serde_json::to_value(&st).unwrap();
    let pr = &st.project;
    for book in ["patterns", "chains", "songs"] {
        for page in v["project"][book]["pages"].as_array_mut().unwrap() {
            for e in page["slots"].as_array_mut().unwrap().iter_mut().filter(|e| e.is_object()) {
                e.as_object_mut().unwrap().remove("id");
            }
        }
    }
    // Chains were lists then: patterns end to end, markers between them.
    let chain = v["project"]["chains"]["pages"][0]["slots"][0].as_object_mut().unwrap();
    chain.remove("blocks");
    chain.remove("marks");
    chain.insert("entries".into(), serde_json::json!([slot_of(pr, Kind::Pattern, far), "Cue", slot_of(pr, Kind::Pattern, near)]));
    v["project"]["songs"]["pages"][0]["slots"][0]["entries"][0] = slot_of(pr, Kind::Chain, c);
    v["project"]["setlist"][0] = slot_of(pr, Kind::Song, pr.focus.song);
    v["project"]["focus"] = serde_json::json!({
        "song": slot_of(pr, Kind::Song, pr.focus.song),
        "chain": slot_of(pr, Kind::Chain, c),
        "pattern": slot_of(pr, Kind::Pattern, far),
    });
    let text = serde_json::to_string(&v).unwrap();
    assert!(!text.contains("\"id\""), "the old file has no IDs");
    std::fs::write(&path, text).unwrap();

    let (st, _) = load(&path, &insts());
    let pr = &st.project;
    let mut t = Timeline::default();
    pr.song_timeline(pr.focus.song, &mut t);
    let names: Vec<(&str, u64)> = t.placed.iter().map(|i| (pr.patterns.get(i.pattern).unwrap().name.as_str(), i.start)).collect();
    assert_eq!(names, [("far", 0), ("near", 3)], "references found their elements, placed end to end");
    assert_eq!(pr.patterns.get(pr.focus.pattern).unwrap().length, 3);
    assert_eq!(pr.chains.get(pr.focus.chain).unwrap().marks, [mark(3, Marker::Cue)], "the marker sits where it stood in the list");
    assert_eq!(pr.setlist, vec![pr.focus.song]);
    let fresh = pr.patterns.next_id();
    assert!(pr.patterns.filled().all(|(_, p)| p.id != Id::NONE && p.id.0 < fresh.0), "every element has an ID below the next one");
    let again = serde_json::to_value(&st).unwrap();
    assert!(again["project"]["setlist"][0].is_u64(), "written back as IDs");
}

#[test]
fn euclid_spreads_pulses_and_rotates_later() {
    let fig = |steps, pulses, rotation| {
        let e = Euclid { steps, pulses, rotation };
        (0..steps as usize).map(|i| if e.hit(i) { 'x' } else { '.' }).collect::<String>()
    };
    assert_eq!(fig(8, 3, 0), "x..x..x.");
    assert_eq!(fig(8, 3, 1), ".x..x..x");
    assert_eq!(fig(8, 3, 9), ".x..x..x", "rotation wraps at the figure's length");
    assert_eq!(fig(16, 4, 0), "x...x...x...x...");
    assert_eq!(fig(5, 2, 0), "x.x..");
    assert_eq!(fig(8, 5, 0), "x.xx.xx.");
    assert_eq!(fig(13, 5, 0), "x..x.x..x.x..", "Toussaint's E(5,13)");
    assert_eq!(fig(4, 0, 0), "....");
    assert_eq!(fig(4, 9, 0), "xxxx", "more pulses than steps: every step");
}

#[test]
fn euclid_repeats_across_the_loop_and_is_cut_at_its_end() {
    let mut l = Loop::new("l", "a");
    l.length = 16;
    l.on.set(20, Cell::Lock(1)); // beyond the loop: untouched
    l.on.set(1, Cell::Lock(1)); // inside: overwritten
    Euclid { steps: 5, pulses: 2, rotation: 0 }.write(&mut l);
    let on: String = (0..16).map(|s| if l.on.value(s) != 0 { 'x' } else { '.' }).collect();
    assert_eq!(on, "x.x..x.x..x.x..x", "5 + 5 + 5 + 1");
    assert_eq!(l.on.cell(1), Cell::Lock(0), "off steps are written off");
    assert_eq!(l.on.cell(20), Cell::Lock(1));
}

#[test]
fn rows_play_in_parallel_and_a_later_block_cuts_the_one_on_its_row() {
    let one = |len: u8, degree: i16, dest: &str| {
        let mut l = busy_loop(len);
        l.degree.default = degree;
        l.dest = dest.into();
        pattern(len, vec![l])
    };
    let mut pr = project(one(4, 1, "a")); // 60, page 0
    let a = pr.focus.pattern;
    pr.patterns.pages.push(Page::new("bass"));
    let b = pr.patterns.insert(SlotRef { page: 1, slot: 0 }, one(4, 5, "b")); // 67, page 1: its own row
    let c = pr.patterns.insert(SlotRef { page: 0, slot: 1 }, one(2, 3, "a")); // 64, page 0: a's row
    blocks(&mut pr, &[(a, 0), (b, 0), (c, 2)]);
    let mut s = started(&pr, 120_000);
    let ev = run(&mut s, &pr, 2000 * MS);
    let at = |step: u64, note| (step * 125 * MS, note);
    assert_eq!(timed(&ev), [at(0, 60), at(0, 67), at(1, 60), at(1, 67), at(2, 64), at(2, 67), at(3, 64), at(3, 67)]);
    assert!(ev.contains(&(500 * MS, Event::Stop)), "the chain ends with its last block");
}

#[test]
fn per_instrument_the_latest_start_wins_and_a_tie_goes_to_the_lower_row() {
    let one = |len: u8, degree: i16| {
        let mut l = busy_loop(len);
        l.degree.default = degree;
        pattern(len, vec![l])
    };
    let mut pr = project(one(4, 1)); // 60 on "a", page 0
    let a = pr.focus.pattern;
    pr.patterns.pages.push(Page::new("more"));
    let d = pr.patterns.insert(SlotRef { page: 1, slot: 0 }, one(2, 5)); // 67 on "a" too, page 1
    blocks(&mut pr, &[(a, 0), (d, 2)]);
    let mut s = started(&pr, 120_000);
    assert_eq!(notes(&run(&mut s, &pr, 2000 * MS)), [60, 60, 67, 67], "d starts later: it takes instrument a");
    blocks(&mut pr, &[(d, 0), (a, 0)]);
    let mut s = started(&pr, 120_000);
    assert_eq!(notes(&run(&mut s, &pr, 2000 * MS)), [60, 60, 60, 60], "same start: row 0 keeps it");
}

#[test]
fn a_loop_out_inside_a_block_jumps_back_mid_pattern() {
    let mut l = busy_loop(4);
    for s in 0..4 {
        l.degree.set(s, Cell::Lock(s as i16 + 1));
    }
    let mut pr = project(pattern(4, vec![l]));
    pr.chains.at_mut(SlotRef::FIRST).unwrap().marks = vec![mark(1, Marker::LoopIn), mark(3, Marker::LoopOut)];
    let mut s = started(&pr, 120_000);
    let ev = run(&mut s, &pr, 760 * MS); // steps 0..=6
    assert_eq!(notes(&ev), [60, 62, 64, 62, 64, 62, 64], "steps 1 and 2 repeat; step 3 never plays");
}

#[test]
fn appended_blocks_follow_the_last_one_on_their_row_and_the_end_loop_out_follows() {
    let mut pr = routed(Project::with_pattern(pattern(4, vec![]), C_MAJOR));
    let (a, ch) = (pr.focus.pattern, pr.focus.chain);
    let marks = |pr: &Project| pr.chains.get(ch).unwrap().marks.clone();
    let starts = |pr: &Project| pr.chains.get(ch).unwrap().blocks.iter().map(|b| (b.pattern, b.start)).collect::<Vec<_>>();
    assert_eq!(marks(&pr), [mark(0, Marker::LoopIn), mark(4, Marker::LoopOut)], "a new chain loops its pattern");
    pr.patterns.pages.push(Page::new("bass"));
    let b = pr.patterns.insert(SlotRef { page: 1, slot: 0 }, pattern(8, vec![]));
    pr.append_block(ch, b);
    pr.append_block(ch, a);
    assert_eq!(starts(&pr), [(a, 0), (b, 0), (a, 4)], "b starts its own row; a follows a");
    assert_eq!(marks(&pr)[1], mark(8, Marker::LoopOut));
    pr.chains.get_mut(ch).unwrap().marks.push(mark(2, Marker::LoopOut));
    pr.append_block(ch, a);
    assert_eq!(starts(&pr)[3], (a, 8));
    assert_eq!(marks(&pr)[1..], [mark(12, Marker::LoopOut), mark(2, Marker::LoopOut)], "only the loop out at the end moves");
    pr.place_block(ch, a, 20); // off the end: a gap
    assert_eq!(marks(&pr)[1], mark(24, Marker::LoopOut));
    assert_eq!(pr.chain_len(pr.chains.get(ch).unwrap()), 24);
}

#[test]
fn song_grid_is_kept_and_clamped() {
    let mut pr = project(pattern(4, vec![]));
    assert_eq!(pr.grid(), 16);
    pr.songs.get_mut(pr.focus.song).unwrap().grid = 0;
    pr.normalise();
    assert_eq!(pr.grid(), 1);
    pr.songs.get_mut(pr.focus.song).unwrap().grid = 12;
    let text = serde_json::to_string(&pr).unwrap();
    let back: Project = serde_json::from_str(&text).unwrap();
    assert_eq!(back.grid(), 12);
}
