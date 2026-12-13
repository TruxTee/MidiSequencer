use seq_engine::control::Control;
use seq_engine::keys::{self, KeyEvent, KeyKind};
use seq_engine::library::Library;
use seq_engine::model::{Cell, DrumSound, Id, Instrument, Mark, Marker, Kind, LoopRow, Page, Rate, Retrigger, Shape, SlotRef, SysEvent, Target};
use seq_engine::presets::{CcMode, Dim, Param};
use seq_engine::screen::{Screen, BLACK, GREEN, H};
use seq_engine::sequencer::{Event, Sequencer, Source};
use seq_engine::state::State;
use seq_engine::ui::{App, View};

fn app() -> App {
    let seq = Sequencer::new(120_000);
    let dir = std::env::temp_dir().join(format!("seq-ui-{}-{}", std::process::id(), rand_id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut st = State::new("a");
    st.project.instruments = ["a", "b"].iter().map(|n| Instrument::new(n, "x", 1)).collect();
    App::new(st, seq, Library::load(&dir))
}

fn rand_id() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    N.fetch_add(1, Ordering::Relaxed)
}

fn ev(a: &mut App, code: u16, kind: KeyKind) -> Vec<Event> {
    let mut v = Vec::new();
    a.key(KeyEvent { code, kind }, 0, &mut |_, e| v.push(e));
    v
}

fn tap(a: &mut App, code: u16) {
    ev(a, code, KeyKind::Press);
    ev(a, code, KeyKind::Release);
}

fn taps(a: &mut App, codes: &[u16]) {
    for c in codes {
        tap(a, *c);
    }
}

/// Types text with the QWERTZ key positions.
fn typ(a: &mut App, text: &str) {
    for ch in text.chars() {
        let code = (0..120u16).find(|c| keys::qwertz_char(*c, false) == Some(ch)).unwrap_or_else(|| panic!("no key for {ch}"));
        tap(a, code);
    }
}

fn f(n: u16) -> u16 {
    if n <= 10 { keys::F1 + n - 1 } else if n == 11 { keys::F11 } else { keys::F12 }
}

fn screen_cell(a: &App, x: usize, y: usize) -> seq_engine::screen::Cell {
    let mut s = Screen::default();
    a.render(0, &mut s);
    s.cell(x, y)
}

fn screen(a: &App) -> Vec<String> {
    let mut s = Screen::default();
    a.render(0, &mut s);
    (0..H).map(|y| s.row(y)).collect()
}

/// Home -> pattern manager -> edit a1 -> loop list -> step mode on loop1.
fn into_step_mode(a: &mut App) {
    taps(a, &[f(1), keys::CIRCUMFLEX, keys::CIRCUMFLEX]);
    assert_eq!(a.view, View::Step);
}

fn loop1(a: &App) -> &seq_engine::model::Loop {
    &a.project.patterns.at(SlotRef::FIRST).unwrap().loops[0]
}

#[test]
fn step_keys_write_the_selected_preset_with_its_octave() {
    let mut a = app();
    into_step_mode(&mut a);
    tap(&mut a, f(2)); // note
    assert_eq!(a.param, Param::Note);
    tap(&mut a, f(2)); // cycle: presets 1 3 5 -> 3
    tap(&mut a, keys::END); // octave +1
    tap(&mut a, 16); // Q = step 9
    tap(&mut a, 44); // Y (QWERTZ) = step 25
    let l = loop1(&a);
    assert_eq!(l.degree.cell(8), Cell::Lock(3));
    assert_eq!(l.octave.cell(8), Cell::Lock(1));
    assert_eq!(l.degree.cell(24), Cell::Lock(3));
    assert_eq!(l.degree.cell(0), Cell::Empty);
    assert_eq!(l.on.cell(8), Cell::Lock(1), "writing a note switches the step on");
    assert!(a.dirty);
}

#[test]
fn holding_del_clears_only_the_current_parameter() {
    let mut a = app();
    into_step_mode(&mut a);
    tap(&mut a, 2); // F1 is On by default: step 1 on
    tap(&mut a, f(3)); // velocity
    tap(&mut a, 2);
    assert_eq!(loop1(&a).velocity.cell(0), Cell::Lock(100));
    ev(&mut a, keys::DELETE, KeyKind::Press);
    tap(&mut a, 2);
    ev(&mut a, keys::DELETE, KeyKind::Release);
    assert_eq!(loop1(&a).velocity.cell(0), Cell::Empty);
    assert_eq!(loop1(&a).on.cell(0), Cell::Lock(1));
    tap(&mut a, 3); // Del released: writes again
    assert_eq!(loop1(&a).velocity.cell(1), Cell::Lock(100));
}

#[test]
fn return_enters_a_value_that_becomes_a_new_global_preset() {
    let mut a = app();
    into_step_mode(&mut a);
    tap(&mut a, f(5)); // CC
    tap(&mut a, keys::ENTER);
    typ(&mut a, "71 99");
    tap(&mut a, keys::ENTER);
    assert_eq!(a.presets.cc.last(), Some(&(71, 99)));
    tap(&mut a, keys::END); // lock -> latch
    assert_eq!(CcMode::from_index(a.presets.dim(Dim::CcMode)), CcMode::Latch);
    tap(&mut a, 4); // step 3
    assert_eq!(loop1(&a).cc_lane(71).unwrap().cell(2), Cell::Latch(99));
    tap(&mut a, keys::BACKSPACE); // deletes the selected preset
    assert!(!a.presets.cc.contains(&(71, 99)));
}

#[test]
fn pitch_entry_refuses_degrees_outside_the_home_scale() {
    let mut a = app();
    into_step_mode(&mut a);
    tap(&mut a, f(2));
    let before = a.presets.pitch.clone();
    tap(&mut a, keys::ENTER);
    typ(&mut a, "8"); // C major has 7 degrees
    tap(&mut a, keys::ENTER);
    assert_eq!(a.presets.pitch, before);
    assert!(screen(&a)[H - 3].contains("degrees 1..7"));
}

#[test]
fn encoder_turns_set_values_and_pitch_rolls_into_the_next_octave() {
    let mut a = app();
    into_step_mode(&mut a);
    tap(&mut a, f(2));
    let mut fb = Vec::new();
    a.control(Control::EncoderTurn { index: 4, delta: 7 }, 0, &mut |_, _| {}, &mut |f| fb.push(f));
    let l = loop1(&a);
    assert_eq!((l.degree.cell(4), l.octave.cell(4)), (Cell::Lock(1), Cell::Lock(1)));
    a.control(Control::EncoderTurn { index: 4, delta: -1 }, 0, &mut |_, _| {}, &mut |_| {});
    let l = loop1(&a);
    assert_eq!((l.degree.cell(4), l.octave.cell(4)), (Cell::Lock(7), Cell::Lock(0)));
    assert!(!fb.is_empty());
}

#[test]
fn editing_a_pattern_plays_it_and_leaving_plays_the_song() {
    let mut a = app();
    let fo = a.project.focus;
    assert_eq!(a.seq.source(), Source::Song(fo.song));
    taps(&mut a, &[f(1), keys::CIRCUMFLEX]);
    assert_eq!(a.seq.source(), Source::Pattern(fo.pattern));
    tap(&mut a, keys::ESC);
    assert_eq!(a.seq.source(), Source::Song(fo.song));
}

#[test]
fn space_toggles_play_and_pause() {
    let mut a = app();
    assert_eq!(ev(&mut a, keys::SPACE, KeyKind::Press), vec![Event::Start]);
    assert!(a.seq.is_running());
    ev(&mut a, keys::SPACE, KeyKind::Press);
    assert!(!a.seq.is_running());
}

#[test]
fn manager_creates_appends_and_refuses_to_delete_what_is_used() {
    let mut a = app();
    tap(&mut a, f(1));
    tap(&mut a, keys::RIGHT); // a2
    tap(&mut a, f(1)); // new
    typ(&mut a, "bass");
    tap(&mut a, keys::ENTER);
    let a2 = SlotRef { page: 0, slot: 1 };
    assert_eq!(a.project.name_at(Kind::Pattern, a2), Some("bass"));
    tap(&mut a, f(4)); // append to the chain in focus
    let c = a.project.chains.at(SlotRef::FIRST).unwrap();
    let names: Vec<&str> = c.patterns().map(|id| a.project.name_of(Kind::Pattern, id).unwrap()).collect();
    assert_eq!(names, ["pat1", "bass"]);
    assert_eq!(c.blocks.iter().map(|b| b.start).collect::<Vec<_>>(), [0, 16], "after the last block on its row");
    assert!(c.marks.contains(&Mark { step: 32, kind: Marker::LoopOut }), "appended inside the loop");
    tap(&mut a, keys::DELETE);
    assert!(a.project.patterns.at(a2).is_some());
    let s = screen(&a);
    assert!(s.iter().any(|l| l.contains("chain chain1")), "{s:#?}");
}

#[test]
fn copy_paste_counts_the_name_up() {
    let mut a = app();
    taps(&mut a, &[f(1), f(2), keys::DOWN, f(3)]);
    tap(&mut a, keys::ENTER); // accept the proposed name
    assert_eq!(a.project.name_at(Kind::Pattern, SlotRef { page: 0, slot: 8 }), Some("pat2"));
}

#[test]
fn pages_main_stays_used_pages_are_refused() {
    let mut a = app();
    tap(&mut a, f(1));
    tap(&mut a, f(10));
    assert_eq!(a.project.patterns.pages.len(), 1);
    tap(&mut a, f(9)); // page 2, cursor there
    assert_eq!(a.project.patterns.pages.len(), 2);
    tap(&mut a, f(1));
    typ(&mut a, "x");
    tap(&mut a, keys::ENTER);
    tap(&mut a, f(4)); // the chain now uses 2.a1
    tap(&mut a, f(10));
    assert_eq!(a.project.patterns.pages.len(), 2);
    assert!(screen(&a).iter().any(|l| l.contains("x: chain chain1")));
}

#[test]
fn library_store_and_open_into_an_empty_slot() {
    let mut a = app();
    taps(&mut a, &[f(2), f(6)]); // chain manager, store chain1 with its pattern
    assert_eq!(a.writes.len(), 1);
    taps(&mut a, &[keys::RIGHT, f(7)]);
    assert_eq!(a.view, View::Library(Kind::Chain));
    tap(&mut a, keys::ENTER);
    assert_eq!(a.view, View::Manager(Kind::Chain));
    let c = a.project.chains.at(SlotRef { page: 0, slot: 1 }).unwrap();
    let pats: Vec<Id> = c.patterns().collect();
    assert_eq!(pats.iter().map(|id| a.project.patterns.find(*id)).collect::<Vec<_>>(), [Some(SlotRef { page: 1, slot: 0 })]);
    assert_ne!(pats[0], a.project.focus.pattern, "the opened copy has its own ID");
    assert_eq!(a.project.patterns.pages.len(), 2);
}

#[test]
fn loop_list_adds_names_and_lengths() {
    let mut a = app();
    taps(&mut a, &[f(1), keys::CIRCUMFLEX, f(1)]);
    for _ in 0..5 {
        tap(&mut a, keys::BACKSPACE);
    }
    typ(&mut a, "kick");
    tap(&mut a, keys::ENTER);
    tap(&mut a, keys::CIRCUMFLEX); // kick's editor: length and dest are in its settings
    setting(&mut a, 2);
    enter(&mut a, "12");
    let p = a.project.patterns.at(SlotRef::FIRST).unwrap();
    assert_eq!(p.loops[1].name, "kick");
    assert_eq!(p.loops[1].length, 12);
    taps(&mut a, &[keys::UP, keys::ENTER]); // destination a -> b
    assert_eq!(a.project.patterns.at(SlotRef::FIRST).unwrap().loops[1].dest, "b");
}

#[test]
fn transport_keys_move_position_and_dash_places_a_cue_marker() {
    let mut a = app();
    // Three patterns in the song.
    tap(&mut a, f(1));
    for slot in [1u8, 2] {
        tap(&mut a, keys::RIGHT);
        tap(&mut a, f(1));
        typ(&mut a, &format!("p{slot}"));
        tap(&mut a, keys::ENTER);
        tap(&mut a, f(4));
    }
    tap(&mut a, keys::ESC);
    assert_eq!(a.seq.timeline().placed.len(), 3);
    // Jumps move by grid cells: 16 steps.
    tap(&mut a, keys::A_UMLAUT);
    tap(&mut a, keys::A_UMLAUT);
    assert_eq!(a.seq.position(), 32);
    tap(&mut a, keys::DASH); // a cue marker on the third cell's line
    let marks = &a.project.chains.at(SlotRef::FIRST).unwrap().marks;
    assert!(marks.contains(&Mark { step: 32, kind: Marker::Cue }), "{marks:?}");
    tap(&mut a, keys::DASH);
    assert_eq!(a.project.chains.at(SlotRef::FIRST).unwrap().marks.len(), 3, "not placed twice");
    tap(&mut a, keys::DOT);
    assert_eq!(a.seq.position(), 32);
    tap(&mut a, keys::O_UMLAUT);
    assert_eq!(a.seq.position(), 16);
    tap(&mut a, keys::DOT); // no cue marker before the second cell: the chain's start
    assert_eq!(a.seq.position(), 0);
}

#[test]
fn step_screen_shows_grid_selection_line_and_fkeys() {
    let mut a = app();
    into_step_mode(&mut a);
    tap(&mut a, 2); // step 1 on
    let mut sc = Screen::default();
    a.render(0, &mut sc);
    let s: Vec<String> = (0..H).map(|y| sc.row(y)).collect();
    assert!(s[0].contains("STEP EDITOR"));
    // Step 1 on: a solid bar of 9 cells on its value row, plain ASCII spaces; step 2 off: ".".
    assert!((0..9).all(|x| sc.cell(x, 5).ch == ' ' && sc.cell(x, 5).bg == GREEN), "{:?}", s[5]);
    assert_eq!(sc.cell(9, 5).bg, BLACK);
    assert_eq!(sc.cell(10, 5).ch, '.');
    assert!(s[H - 2].starts_with("tggl  1"), "{:?}", s[H - 2]);
    tap(&mut a, 2); // the same key again: off
    assert_eq!(loop1(&a).on.cell(0), Cell::Lock(0));
    assert_eq!(screen_cell(&a, 0, 5).ch, '.');
    assert!(s[H - 1].contains("2Note") && s[H - 1].contains("6Evt") && s[H - 1].contains("7Rtch"), "{:?}", s[H - 1]);
    assert!(s[H - 1].contains("10Mut") && s[H - 1].contains("11Sol") && s[H - 1].contains("12Set"), "{:?}", s[H - 1]);
}

#[test]
fn screen_diff_sends_only_changes() {
    let mut s = Screen::default();
    let mut out = Vec::new();
    s.text(0, 0, "hello", 7, 0);
    s.diff(&mut out);
    assert!(out.starts_with(b"\x1b[0m\x1b[?25l\x1b[2J"));
    out.clear();
    s.diff(&mut out);
    assert!(out.is_empty());
    s.text(1, 0, "a", 7, 0);
    s.diff(&mut out);
    // Column 1 is sent as terminal column 3: the margin comes first.
    assert_eq!(out, b"\x1b[1;3H\x1b[0;37;40ma");
}

#[test]
fn key_wire_format_round_trips() {
    for kind in [KeyKind::Press, KeyKind::Release, KeyKind::Repeat] {
        let k = KeyEvent { code: 111, kind };
        assert_eq!(KeyEvent::decode(k.encode()), Some(k));
    }
    assert_eq!(KeyEvent::decode([0, 0, 9]), None);
    assert_eq!(keys::step_key(51), Some(31)); // , is step 32
    assert_eq!(keys::step_key(52), None); // . is transport
    assert_eq!(keys::qwertz_char(21, false), Some('z')); // German Z sits where US has Y
    assert_eq!(keys::qwertz_char(44, true), Some('Y'));
}

#[test]
fn one_extra_dimension_steps_two_extra_dimensions_cycle() {
    let mut a = app();
    into_step_mode(&mut a);
    tap(&mut a, f(2)); // note: one dimension, octave
    taps(&mut a, &[keys::END; 5]);
    assert_eq!(a.presets.dim(Dim::Octave), 3, "stepping stops at the top");
    taps(&mut a, &[keys::HOME; 9]);
    assert_eq!(a.presets.dim(Dim::Octave), -3, "and at the bottom");
    tap(&mut a, f(7)); // ratchet: two dimensions, velocity ramp and pitch ramp
    assert_eq!(a.param, Param::Ratchet);
    taps(&mut a, &[keys::HOME; 2]);
    assert_eq!((a.presets.dim(Dim::VelRamp), a.presets.dim(Dim::PitchRamp)), (2, 0));
    taps(&mut a, &[keys::HOME; 2]);
    assert_eq!(a.presets.dim(Dim::VelRamp), 0, "Home cycles round");
    tap(&mut a, keys::HOME);
    tap(&mut a, keys::END);
    tap(&mut a, f(7)); // hits: 1 -> 2
    tap(&mut a, 2); // step 1
    let l = loop1(&a);
    assert_eq!((l.ratchet.cell(0), l.ratchet_vel.cell(0), l.ratchet_pitch.cell(0)), (Cell::Lock(2), Cell::Lock(1), Cell::Lock(1)));
    assert!(screen(&a)[5].starts_with("x2/^"), "{:?}", screen(&a)[5]);
    tap(&mut a, f(1)); // On has no extra dimension: Home does nothing
    let before = a.presets.clone();
    tap(&mut a, keys::HOME);
    assert_eq!(a.presets, before);
}

/// From the loop list: the selected loop's settings box, its last field (modulators).
fn open_mods(a: &mut App) {
    taps(a, &[keys::CIRCUMFLEX, f(12)]);
    taps(a, &[keys::DOWN; 10]);
    tap(a, keys::ENTER);
    assert_eq!(a.view, View::Mods);
}

/// Loop list -> Mod screen, toggles the modulator on lane row `row`, back to the loop list.
fn toggle_mod(a: &mut App, row: usize) {
    open_mods(a);
    taps(a, &vec![keys::DOWN; row]);
    tap(a, f(1));
    tap(a, keys::ESC);
    assert_eq!(a.view, View::Loops);
}

#[test]
fn event_lane_places_reseeds_from_the_loops_modulators() {
    let mut a = app();
    into_step_mode(&mut a);
    tap(&mut a, f(6));
    tap(&mut a, 4); // step 3: no modulators yet
    assert!(loop1(&a).events[2].is_empty());
    assert!(screen(&a)[H - 3].contains("no modulators"));
    tap(&mut a, keys::CIRCUMFLEX);
    assert_eq!(a.view, View::Step, "^ does not leave step mode");
    taps(&mut a, &[keys::ESC, keys::ESC]); // the first Esc closes the open drawer
    assert_eq!(a.view, View::Loops);
    toggle_mod(&mut a, 1); // vel
    toggle_mod(&mut a, 0); // pitch
    tap(&mut a, keys::CIRCUMFLEX);
    assert_eq!(a.param, Param::Event, "step mode remembers the parameter");
    let rv = SysEvent::Reseed(Target::Velocity);
    let rp = SysEvent::Reseed(Target::Pitch);
    tap(&mut a, 4);
    tap(&mut a, f(6)); // next choice: the pitch reseed, and the focused step follows
    assert_eq!(loop1(&a).events[2], [rp]);
    tap(&mut a, keys::ESC); // ends the focus
    tap(&mut a, f(6)); // back to the velocity reseed: the step keeps its event
    assert_eq!(loop1(&a).events[2], [rp]);
    tap(&mut a, 4);
    tap(&mut a, 4); // already there: not added twice
    assert_eq!(loop1(&a).events[2], [rp, rv]);
    assert!(screen(&a)[5].contains("2 ev"));
    ev(&mut a, keys::DELETE, KeyKind::Press);
    tap(&mut a, 4);
    ev(&mut a, keys::DELETE, KeyKind::Release);
    assert_eq!(loop1(&a).events[2], [rp], "Del removes only the selected event");
    let seed = loop1(&a).mods[0].seed;
    a.key(KeyEvent { code: keys::ENTER, kind: KeyKind::Press }, 987_654_321, &mut |_, _| {});
    assert_ne!(loop1(&a).mods[0].seed, seed, "Return reseeds the selected modulator");
    assert_eq!(loop1(&a).mods[0].target, Target::Velocity);
}

#[test]
fn mod_screen_sets_shape_rate_depth_and_removing_a_mod_removes_its_events() {
    let mut a = app();
    taps(&mut a, &[f(1), keys::CIRCUMFLEX]);
    open_mods(&mut a);
    tap(&mut a, keys::DOWN); // vel
    tap(&mut a, f(1));
    tap(&mut a, f(2)); // sine -> triangle
    tap(&mut a, f(3));
    typ(&mut a, "2hz");
    tap(&mut a, keys::ENTER);
    tap(&mut a, f(4));
    typ(&mut a, "-0.5");
    tap(&mut a, keys::ENTER);
    tap(&mut a, f(6)); // retrigger off -> step
    let m = loop1(&a).mods[0];
    assert_eq!((m.target, m.shape, m.rate, m.depth, m.retrigger), (Target::Velocity, Shape::Triangle, Rate::Hz(200), -50, Retrigger::Step));
    assert!(screen(&a)[6].contains("tri") && screen(&a)[6].contains("2hz") && screen(&a)[6].contains("-0.50"), "{:?}", screen(&a)[6]);
    tap(&mut a, f(4));
    typ(&mut a, "3");
    tap(&mut a, keys::ENTER);
    assert_eq!(loop1(&a).mods[0].depth, -50, "out of range: refused");
    a.project.patterns.at_mut(SlotRef::FIRST).unwrap().loops[0].events[0].push(SysEvent::Reseed(Target::Velocity));
    tap(&mut a, f(1));
    assert!(loop1(&a).mods.is_empty());
    assert!(loop1(&a).events[0].is_empty());
}

/// Opens the settings box and Return on field `row`.
fn setting(a: &mut App, row: usize) {
    tap(a, f(12));
    taps(a, &vec![keys::DOWN; row]);
    tap(a, keys::ENTER);
}

#[test]
fn swing_is_set_for_the_chain_the_pattern_and_per_loop() {
    let mut a = app();
    taps(&mut a, &[f(2), keys::CIRCUMFLEX]);
    setting(&mut a, 1); // chain swing
    enter(&mut a, "58");
    assert_eq!(a.project.chains.at(SlotRef::FIRST).unwrap().swing, 58);
    taps(&mut a, &[keys::ESC, keys::ESC, keys::ESC]);
    taps(&mut a, &[f(1), keys::CIRCUMFLEX]);
    assert!(screen(&a)[2].contains("swing 58 (chain)"), "{:?}", screen(&a)[2]);
    setting(&mut a, 2); // pattern swing: "-" follows the chain
    enter(&mut a, "60");
    tap(&mut a, keys::ESC);
    tap(&mut a, keys::CIRCUMFLEX);
    setting(&mut a, 3); // loop swing
    enter(&mut a, "70");
    let p = a.project.patterns.at(SlotRef::FIRST).unwrap();
    assert_eq!((p.swing, p.loops[0].swing), (Some(60), Some(70)));
    tap(&mut a, keys::ENTER);
    enter(&mut a, "80");
    assert_eq!(loop1(&a).swing, Some(70), "80 is out of range");
    tap(&mut a, keys::ENTER);
    enter(&mut a, "-");
    assert_eq!(loop1(&a).swing, None, "- follows the pattern again");
    taps(&mut a, &[keys::ESC, keys::ESC]);
    setting(&mut a, 2);
    enter(&mut a, "-");
    assert_eq!(a.project.patterns.at(SlotRef::FIRST).unwrap().swing, None, "- follows the chain again");
}

/// Types into a pre-filled entry: clears it first.
fn enter(a: &mut App, text: &str) {
    taps(a, &[keys::BACKSPACE; 12]);
    typ(a, text);
    tap(a, keys::ENTER);
}

#[test]
fn managers_enter_edit_with_circumflex_and_f8_no_longer_does() {
    let mut a = app();
    taps(&mut a, &[f(1), f(8)]);
    assert_eq!(a.view, View::Manager(Kind::Pattern));
    tap(&mut a, keys::CIRCUMFLEX);
    assert_eq!(a.view, View::Loops);
}

#[test]
fn a_group_is_added_filled_with_voices_and_edited_in_its_overview() {
    let mut a = app();
    taps(&mut a, &[f(1), keys::CIRCUMFLEX]);
    tap(&mut a, f(3));
    enter(&mut a, "kit");
    tap(&mut a, keys::CIRCUMFLEX);
    assert_eq!(a.view, View::Loops, "an empty group cannot be entered");
    for name in ["kick", "hat", "ohat"] {
        tap(&mut a, f(1)); // on the group row or one of its voices: a new voice
        enter(&mut a, name);
    }
    let p = a.project.patterns.at(SlotRef::FIRST).unwrap();
    assert_eq!(p.groups.len(), 1);
    assert_eq!(p.voices(0).map(|i| p.loops[i].name.as_str()).collect::<Vec<_>>(), ["kick", "hat", "ohat"]);
    assert!(p.voices(0).all(|i| p.loops[i].dest == "a"));
    tap(&mut a, keys::CIRCUMFLEX); // the selected voice, ohat: choke is in its settings
    setting(&mut a, 5);
    enter(&mut a, "1");
    assert_eq!(a.project.patterns.at(SlotRef::FIRST).unwrap().loops[3].choke, Some(1));
    taps(&mut a, &[keys::ESC, keys::ESC]);
    assert_eq!(a.view, View::Loops);

    tap(&mut a, keys::UP);
    tap(&mut a, keys::UP);
    tap(&mut a, keys::UP); // the group row
    tap(&mut a, keys::CIRCUMFLEX);
    assert_eq!(a.view, View::Group);
    let voice = |a: &App| a.project.patterns.at(SlotRef::FIRST).unwrap().loops.iter().position(|l| l.on.value(0) != 0);
    tap(&mut a, 2); // On: step 1 of the first voice, kick
    assert_eq!(voice(&a), Some(1));
    tap(&mut a, keys::DOWN);
    tap(&mut a, 3); // step 2 of hat
    let hat = &a.project.patterns.at(SlotRef::FIRST).unwrap().loops[2];
    assert_eq!((hat.name.as_str(), hat.on.cell(1)), ("hat", Cell::Lock(1)));
    // Overview rows: kick on step 1 and hat on step 2 as one solid cell each.
    let mut sc = Screen::default();
    a.render(0, &mut sc);
    assert!(sc.row(4).starts_with("kick") && sc.row(5).starts_with("hat"));
    assert_eq!((sc.cell(9, 4).bg, sc.cell(10, 4).bg, sc.cell(11, 5).bg), (GREEN, BLACK, GREEN));
    assert_eq!(sc.cell(11, 4).ch, '.');

    tap(&mut a, f(9)); // voice stack: first press opens the drawer
    assert!(screen(&a)[H - 4].contains("ohat") || screen(&a)[H - 5].contains("ohat"));
    tap(&mut a, f(9)); // second press: next voice
    assert_eq!(a.project.patterns.at(SlotRef::FIRST).unwrap().loops[3].name, "ohat");
    tap(&mut a, 4); // step 3 of ohat
    assert_eq!(a.project.patterns.at(SlotRef::FIRST).unwrap().loops[3].on.cell(2), Cell::Lock(1));

    tap(&mut a, keys::TAB);
    assert_eq!(a.view, View::Step, "Tab: more detail, the voice's own editor");
    assert!(screen(&a)[2].contains("loop ohat"));
    tap(&mut a, keys::TAB);
    assert_eq!(a.view, View::Group, "Tab again: back to the overview");
    tap(&mut a, keys::ESC);
    assert_eq!(a.view, View::Group, "the first Esc ends the step focus");
    tap(&mut a, keys::ESC);
    assert_eq!(a.view, View::Loops);
}

#[test]
fn routing_screen_edits_instruments_and_rigs_replace_them() {
    let mut a = app();
    a.ports = vec!["rtpmidid:Laptop 130:0".into(), "Midi Through:Port-0 14:0".into()];
    tap(&mut a, f(4));
    assert_eq!(a.view, View::Routing);
    assert!(screen(&a)[5].contains("a ") && screen(&a)[5].contains("missing"));
    setting(&mut a, 1); // port: the first port that exists, without its numbers
    assert_eq!(a.project.instruments[0].port, "rtpmidid:Laptop");
    assert!(screen(&a)[6].contains("port        rtpmidid:Laptop "), "the box shows the stored name: {:?}", screen(&a)[6]);
    tap(&mut a, keys::ESC);
    assert!(screen(&a)[5].contains("rtpmidid:Laptop 130:0"), "the list shows the port found");
    setting(&mut a, 3);
    enter(&mut a, "10");
    assert_eq!(a.project.instruments[0].channel, 10);
    tap(&mut a, keys::ENTER);
    enter(&mut a, "17");
    assert_eq!(a.project.instruments[0].channel, 10, "17 is refused");
    taps(&mut a, &[keys::UP, keys::UP, keys::UP, keys::ENTER]);
    enter(&mut a, "drums");
    tap(&mut a, keys::ESC);
    assert_eq!(a.project.instruments[0].name, "drums");
    assert_eq!(loop1(&a).dest, "drums", "loops follow a rename");
    tap(&mut a, f(1));
    enter(&mut a, "synth");
    assert_eq!(a.project.instruments.len(), 3);
    tap(&mut a, f(7));
    enter(&mut a, "studio");
    assert_eq!(a.writes.len(), 1);

    tap(&mut a, f(2)); // delete synth
    tap(&mut a, keys::UP);
    tap(&mut a, f(2)); // delete b
    tap(&mut a, keys::UP);
    tap(&mut a, f(2)); // delete drums: loop1 now silent
    assert!(a.project.instruments.is_empty());
    tap(&mut a, f(8));
    assert_eq!(a.view, View::Rigs);
    tap(&mut a, keys::ENTER);
    assert_eq!(a.view, View::Routing);
    let names: Vec<&str> = a.project.instruments.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["drums", "b", "synth"]);
}

#[test]
fn f4_moves_a_loop_out_of_its_group_and_back() {
    let mut a = app();
    taps(&mut a, &[f(1), keys::CIRCUMFLEX]);
    tap(&mut a, f(3));
    enter(&mut a, "drums");
    for name in ["kick", "hats", "bass"] {
        tap(&mut a, f(1));
        enter(&mut a, name);
    }
    tap(&mut a, keys::CIRCUMFLEX); // a choke number on bass, still a voice
    setting(&mut a, 5);
    enter(&mut a, "2");
    taps(&mut a, &[keys::ESC, keys::ESC]);
    let bass = |a: &App| {
        let l = &a.project.patterns.at(SlotRef::FIRST).unwrap().loops[3];
        assert_eq!(l.name, "bass");
        (l.group, l.choke)
    };
    assert_eq!(bass(&a), (Some(0), Some(2)));

    tap(&mut a, f(4));
    assert_eq!(bass(&a), (None, None), "out of the group, choke cleared");
    let p = a.project.patterns.at(SlotRef::FIRST).unwrap();
    assert_eq!(p.rows()[1], LoopRow::Loop(3), "ungrouped loops list first");
    assert!(screen(&a)[5].contains("bass"), "the selection followed bass to row 1");
    assert_eq!(screen_cell(&a, 2, 5).bg, seq_engine::screen::WHITE);

    tap(&mut a, f(4));
    assert_eq!(bass(&a).0, Some(0), "back into the only group");
    tap(&mut a, f(4));
    assert_eq!(bass(&a).0, None, "past the last group: out again");
}

#[test]
fn note_parameter_offers_the_instruments_drum_map() {
    let mut a = app();
    a.project.instruments[0].drums = [("sub", 35), ("snare", 38), ("chh", 42)]
        .iter()
        .map(|(n, k)| DrumSound { name: n.to_string(), note: *k })
        .collect();
    into_step_mode(&mut a);
    tap(&mut a, f(2)); // Note: the map's first sound
    tap(&mut a, 2);
    assert_eq!((loop1(&a).drum.value(0), loop1(&a).on.value(0)), (35, 1));
    tap(&mut a, keys::ESC); // end the focus so step 1 keeps its sound
    tap(&mut a, f(2)); // next sound
    tap(&mut a, f(2));
    tap(&mut a, 3);
    assert_eq!(loop1(&a).drum.value(1), 42);
    assert_eq!(loop1(&a).drum.value(0), 35);
    tap(&mut a, keys::ESC);
    tap(&mut a, f(2)); // past the end: back to the first
    tap(&mut a, 4);
    assert_eq!(loop1(&a).drum.value(2), 35);
    let s = screen(&a);
    assert!(s.iter().any(|r| r.contains("chh")), "steps and drawer show names");
    tap(&mut a, keys::ENTER);
    assert!(screen(&a)[H - 3].contains("drum map"), "no note presets while a map exists");

    // A loop sending to an instrument without a map gets scale degrees (presets 1 3 5).
    a.project.patterns.at_mut(SlotRef::FIRST).unwrap().loops[0].dest = "b".into();
    tap(&mut a, 5);
    assert_eq!((loop1(&a).drum.value(3), loop1(&a).degree.cell(3)), (-1, Cell::Lock(1)));
}

/// The focused chain's blocks as (pattern name, start step), in the order placed.
fn chain_blocks(a: &App) -> Vec<(String, u32)> {
    let c = a.project.chains.at(SlotRef::FIRST).unwrap();
    c.blocks.iter().map(|b| (a.project.name_of(Kind::Pattern, b.pattern).unwrap().to_string(), b.start)).collect()
}

fn blk(name: &str, start: u32) -> (String, u32) {
    (name.to_string(), start)
}

fn chain_marks(a: &App) -> Vec<Mark> {
    a.project.chains.at(SlotRef::FIRST).unwrap().marks.clone()
}

/// A second pattern on the main page and one on a page "bass", then into the chain screen.
fn chain_app() -> App {
    let mut a = app();
    let mut p = a.project.patterns.at(SlotRef::FIRST).unwrap().clone();
    p.name = "pat2".into();
    a.project.patterns.insert(SlotRef { page: 0, slot: 8 }, p.clone());
    a.project.patterns.pages.push(Page::new("bass"));
    p.name = "bass1".into();
    a.project.patterns.insert(SlotRef { page: 1, slot: 0 }, p);
    taps(&mut a, &[f(2), keys::CIRCUMFLEX]);
    assert_eq!(a.view, View::Chain);
    a
}

#[test]
fn chain_grid_adds_repeats_moves_and_deletes_blocks_on_page_rows() {
    let mut a = chain_app();
    assert_eq!(chain_blocks(&a), [blk("pat1", 0)]);
    assert_eq!(chain_marks(&a), [Mark { step: 0, kind: Marker::LoopIn }, Mark { step: 16, kind: Marker::LoopOut }], "a new chain loops");

    tap(&mut a, keys::RIGHT); // cell 2, right after pat1
    tap(&mut a, f(1)); // the browser lists the pages
    assert!(screen(&a).iter().any(|r| r.contains("add pattern: pages")));
    tap(&mut a, keys::ENTER); // into the main page
    assert!(screen(&a).iter().any(|r| r.contains("add pattern: main")));
    taps(&mut a, &[keys::DOWN, keys::ENTER]); // pat2 at the cursor's cell
    assert_eq!(chain_blocks(&a), [blk("pat1", 0), blk("pat2", 16)]);
    assert_eq!(chain_marks(&a)[1], Mark { step: 32, kind: Marker::LoopOut }, "the end loop out follows");
    tap(&mut a, f(4)); // repeat: right after the block under the cursor
    assert_eq!(chain_blocks(&a)[2], blk("pat2", 32));
    let shift = |a: &mut App, key| {
        ev(a, keys::LSHIFT, KeyKind::Press);
        tap(a, key);
        ev(a, keys::LSHIFT, KeyKind::Release);
    };
    shift(&mut a, keys::RIGHT);
    assert_eq!(chain_blocks(&a)[2], blk("pat2", 48), "Shift+Right moves it one cell");
    shift(&mut a, keys::LEFT);
    assert_eq!(chain_blocks(&a)[2], blk("pat2", 32), "the cursor went with the block");

    // Tab adds after the last block on the pattern's own row: bass1's page is a new row.
    taps(&mut a, &[f(1), keys::DOWN, keys::ENTER, keys::TAB]);
    assert_eq!(chain_blocks(&a)[3], blk("bass1", 0));
    let s = screen(&a);
    assert!(s[5].starts_with("main") && s[6].starts_with("bass"), "one row per page: {s:#?}");
    assert!(s[2].contains("> bass1 at step 1"), "the info line names the block under the cursor: {:?}", s[2]);
    tap(&mut a, keys::DELETE); // the cursor went to the new block: it goes again
    assert_eq!(chain_blocks(&a).len(), 3);
    tap(&mut a, keys::DOWN);
    assert_eq!(chain_blocks(&a).len(), 3, "the bass row is gone with its only block");

    // Esc goes back to the pages, then closes; nothing is added.
    let before = chain_blocks(&a);
    taps(&mut a, &[f(1), keys::ENTER, keys::ESC]);
    assert!(screen(&a).iter().any(|r| r.contains("add pattern: pages")));
    tap(&mut a, keys::ESC);
    assert!(!screen(&a).iter().any(|r| r.contains("add pattern")));
    assert_eq!(chain_blocks(&a), before);
    assert_eq!(a.view, View::Chain, "Esc closed only the browser");
}

#[test]
fn chain_function_keys_toggle_markers_on_the_cell_line() {
    let mut a = chain_app();
    tap(&mut a, keys::RIGHT); // cell 2: step 16
    tap(&mut a, f(7));
    assert!(chain_marks(&a).contains(&Mark { step: 16, kind: Marker::Cue }));
    tap(&mut a, f(7));
    assert!(!chain_marks(&a).iter().any(|m| m.kind == Marker::Cue), "the same key takes it away");
    tap(&mut a, keys::LEFT);
    tap(&mut a, f(5)); // the new chain's loop in at step 0
    assert_eq!(chain_marks(&a), [Mark { step: 16, kind: Marker::LoopOut }]);
}

#[test]
fn block_settings_set_start_offset_snap_end_and_pause() {
    let mut a = chain_app();
    tap(&mut a, keys::RIGHT);
    taps(&mut a, &[f(1), keys::ENTER, keys::DOWN, keys::ENTER]); // pat2 at step 16
    let pat2 = |a: &App| chain_blocks(a)[1].1;
    let close = |a: &mut App| tap(a, f(12));
    setting(&mut a, 2); // block start, counted from 1
    enter(&mut a, "21");
    assert_eq!(pat2(&a), 20);
    close(&mut a);
    setting(&mut a, 3); // offset from the cell's grid line
    enter(&mut a, "3");
    assert_eq!(pat2(&a), 19);
    close(&mut a);
    setting(&mut a, 4); // snap end: ends on the next grid line
    assert_eq!(pat2(&a), 32);
    close(&mut a);
    setting(&mut a, 5); // pause after the block before it on its row
    enter(&mut a, "4");
    assert_eq!(pat2(&a), 20);
    close(&mut a);
    setting(&mut a, 3);
    enter(&mut a, "16");
    assert_eq!(pat2(&a), 20, "an offset of a full cell is refused");
}

#[test]
fn add_browser_shows_import_folders_as_their_own_level() {
    let mut a = chain_app();
    let mut pg = Page::new("drums");
    pg.folder = "demo".into();
    a.project.patterns.pages.push(pg);
    let mut p = a.project.patterns.at(SlotRef::FIRST).unwrap().clone();
    p.name = "kick".into();
    a.project.patterns.insert(SlotRef { page: 2, slot: 0 }, p);
    tap(&mut a, f(1));
    let s = screen(&a);
    assert!(s.iter().any(|r| r.contains("demo/")), "{s:#?}");
    assert!(!s.iter().any(|r| r.contains("drums")), "the folder's pages stay inside it");
    taps(&mut a, &[keys::DOWN, keys::DOWN, keys::ENTER]);
    assert!(screen(&a).iter().any(|r| r.contains("add pattern: demo/")));
    tap(&mut a, keys::ENTER);
    assert!(screen(&a).iter().any(|r| r.contains("add pattern: demo/drums")));
    tap(&mut a, keys::ESC);
    assert!(screen(&a).iter().any(|r| r.contains("add pattern: demo/")), "Esc goes back one level");
    taps(&mut a, &[keys::ENTER, keys::TAB]);
    assert_eq!(chain_blocks(&a)[1], blk("kick", 0));
    assert!(screen(&a).iter().any(|r| r.starts_with("demo/drums")), "the row label carries the folder");
    taps(&mut a, &[keys::ESC, keys::ESC, f(1)]);
    taps(&mut a, &[keys::PAGE_DOWN, keys::PAGE_DOWN]);
    assert!(screen(&a)[2].contains("page 3/3 demo/drums"), "{:?}", screen(&a)[2]);
}

#[test]
fn song_grid_sets_the_length_of_new_patterns() {
    let mut a = app();
    taps(&mut a, &[f(3), keys::CIRCUMFLEX]);
    assert_eq!(a.view, View::Song);
    setting(&mut a, 4);
    enter(&mut a, "8");
    assert_eq!(a.project.grid(), 8);
    tap(&mut a, f(12));
    taps(&mut a, &[keys::ESC, keys::ESC, keys::ESC]);
    taps(&mut a, &[f(1), keys::RIGHT, f(1)]);
    enter(&mut a, "short");
    assert_eq!(a.project.patterns.at(SlotRef { page: 0, slot: 1 }).unwrap().length, 8);
}

#[test]
fn controller_step_leds_follow_the_selected_voice_of_a_group() {
    use seq_engine::control::Feedback;
    let mut a = app();
    taps(&mut a, &[f(1), keys::CIRCUMFLEX, f(3)]);
    enter(&mut a, "drums");
    for name in ["kick", "clap"] {
        tap(&mut a, f(1));
        enter(&mut a, name);
    }
    let p = a.project.patterns.at_mut(SlotRef::FIRST).unwrap();
    for s in [0, 4, 8, 12] {
        p.loops[1].on.set(s, Cell::Lock(1));
    }
    for s in [4, 12] {
        p.loops[2].on.set(s, Cell::Lock(1));
    }
    taps(&mut a, &[keys::UP, keys::UP, keys::CIRCUMFLEX]); // group row: overview on kick
    assert_eq!(a.view, View::Group);
    let lit = |a: &App| {
        let mut on = Vec::new();
        a.refresh(0, &mut |f| {
            if let Feedback::EncoderLed { index, on: true } = f {
                on.push(index);
            }
        });
        on
    };
    assert_eq!(lit(&a), [0, 4, 8, 12]);
    tap(&mut a, keys::DOWN); // clap, same view
    assert_eq!(lit(&a), [4, 12]);
}

#[test]
fn the_focused_step_follows_preset_cycling_until_another_pad_or_esc() {
    use seq_engine::control::Feedback;
    let mut a = app();
    into_step_mode(&mut a);
    tap(&mut a, f(3)); // velocity presets 100 127 80 50
    tap(&mut a, 2); // step 1 gets 100 and the focus
    tap(&mut a, f(3)); // cycling: 127, written to step 1 at once
    assert_eq!(loop1(&a).velocity.cell(0), Cell::Lock(127));
    assert_eq!(loop1(&a).on.cell(0), Cell::Empty, "velocity does not switch a step on");
    let mut sc = Screen::default();
    a.render(0, &mut sc);
    assert_eq!(sc.cell(1, 4).bg, seq_engine::screen::YELLOW, "the focused step's number is marked");
    let led = |a: &App, now: u64| {
        let mut lit = false;
        a.refresh(now, &mut |f| {
            if let Feedback::EncoderLed { index: 0, on } = f {
                lit = on;
            }
        });
        lit
    };
    assert_ne!(led(&a, 0), led(&a, 250_000_000), "its controller light blinks");

    tap(&mut a, f(2)); // another parameter: nothing written
    assert_eq!((loop1(&a).degree.cell(0), loop1(&a).on.cell(0)), (Cell::Empty, Cell::Empty));
    tap(&mut a, f(2)); // cycling the note now rewrites step 1: degree 3, and the step is on
    assert_eq!((loop1(&a).degree.cell(0), loop1(&a).on.cell(0)), (Cell::Lock(3), Cell::Lock(1)));
    tap(&mut a, keys::END); // octave up, live
    assert_eq!(loop1(&a).octave.cell(0), Cell::Lock(1));

    tap(&mut a, 3); // step 2 takes the focus
    tap(&mut a, f(2));
    assert_eq!((loop1(&a).degree.cell(0), loop1(&a).degree.cell(1)), (Cell::Lock(3), Cell::Lock(5)));
    tap(&mut a, keys::ESC); // ends it, stays in the editor
    assert_eq!(a.view, View::Step);
    tap(&mut a, f(2));
    assert_eq!(loop1(&a).degree.cell(1), Cell::Lock(5));
    tap(&mut a, f(1)); // On: switching a step off keeps its note
    tap(&mut a, 3);
    assert_eq!((loop1(&a).on.cell(1), loop1(&a).degree.cell(1)), (Cell::Lock(0), Cell::Lock(5)));
}

#[test]
fn settings_boxes_hold_song_tempo_scale_and_loop_note() {
    let mut a = app();
    tap(&mut a, f(12));
    let mut sc = Screen::default();
    a.render(0, &mut sc);
    assert_eq!((sc.cell(18, 4).ch, sc.cell(65, 4).ch, sc.cell(18, 6).ch), ('┌', '┐', '└'), "{:?}", sc.row(4));
    assert!(sc.row(4).contains("project settings") && sc.row(5).contains("compose"));
    tap(&mut a, f(12)); // F12 again closes
    tap(&mut a, f(3)); // song manager
    tap(&mut a, keys::CIRCUMFLEX);
    setting(&mut a, 1);
    enter(&mut a, "90");
    assert_eq!(a.seq.bpm_milli(), 90_000, "the song in focus sets the tempo");
    taps(&mut a, &[keys::DOWN, keys::ENTER, keys::DOWN, keys::ENTER]); // root c -> c#, scale major -> minor
    let song = a.project.songs.at(SlotRef::FIRST).unwrap();
    assert_eq!((song.tempo_milli, song.scale.root, song.scale.kind), (90_000, 1, seq_engine::model::ScaleKind::Minor));
    tap(&mut a, keys::ESC);
    assert_eq!(a.view, View::Song, "Esc closes the box first");

    // Loop-wide note: degrees without a drum map, the map's sounds with one.
    let mut a = app();
    into_step_mode(&mut a);
    setting(&mut a, 5);
    enter(&mut a, "3 -1");
    assert_eq!((loop1(&a).degree.default, loop1(&a).octave.default), (3, -1));
    a.project.instruments[0].drums = vec![DrumSound { name: "kick".into(), note: 36 }];
    tap(&mut a, keys::ENTER);
    assert_eq!(loop1(&a).drum.default, 36);
    assert!(screen(&a)[10].contains("note        kick"), "{:?}", screen(&a)[10]);
    tap(&mut a, keys::ENTER);
    assert_eq!(loop1(&a).drum.default, -1, "past the last sound: none");
}

#[test]
fn mute_and_solo_are_live_buttons_in_the_loop_list_and_editor() {
    let mut a = app();
    taps(&mut a, &[f(1), keys::CIRCUMFLEX, f(1)]);
    enter(&mut a, "bass");
    a.dirty = false;
    tap(&mut a, keys::UP); // loop1
    tap(&mut a, f(7));
    let p = |a: &App| a.project.patterns.at(SlotRef::FIRST).unwrap().clone();
    assert!(p(&a).loops[0].mute);
    assert!(screen(&a)[4].starts_with(" M loop1"), "{:?}", screen(&a)[4]);
    assert_eq!(screen_cell(&a, 2, 5).fg, seq_engine::screen::WHITE, "bass still plays");
    tap(&mut a, keys::DOWN);
    tap(&mut a, f(8)); // solo bass
    assert!(p(&a).loops[1].solo && !p(&a).audible(0, true));
    tap(&mut a, keys::CIRCUMFLEX);
    tap(&mut a, f(11)); // the editor's solo button: bass unsoloed
    assert!(!p(&a).loops[1].solo);
    tap(&mut a, f(10));
    assert!(p(&a).loops[1].mute && screen(&a)[2].contains("MUTE"));
    assert!(!a.dirty, "live state is not saved, so nothing is due");
}

#[test]
fn manager_cursor_leaves_the_grid_upward_onto_the_page_line() {
    let mut a = app();
    taps(&mut a, &[f(1), f(9)]); // a second page, cursor on it
    taps(&mut a, &[keys::UP, keys::LEFT]);
    assert_eq!(a.view, View::Manager(Kind::Pattern));
    let s = screen(&a);
    assert!(s[2].starts_with(" page 1/2 main"), "{:?}", s[2]);
    assert_eq!(screen_cell(&a, 1, 2).bg, seq_engine::screen::WHITE, "the page line is selected");
    tap(&mut a, keys::ENTER);
    enter(&mut a, "drums");
    assert_eq!(a.project.patterns.pages[0].name, "drums");
    tap(&mut a, keys::RIGHT);
    tap(&mut a, keys::DOWN); // back into the grid on page 2
    tap(&mut a, keys::RIGHT);
    tap(&mut a, f(1));
    enter(&mut a, "x");
    assert_eq!(a.project.name_at(Kind::Pattern, SlotRef { page: 1, slot: 1 }), Some("x"));
}

#[test]
fn song_list_adds_moves_and_repeats_chains() {
    let mut a = app();
    // A second page holding chain "verse".
    a.project.chains.pages.push(Page::new("parts"));
    let mut c = a.project.chains.at(SlotRef::FIRST).unwrap().clone();
    c.name = "verse".into();
    a.project.chains.insert(SlotRef { page: 1, slot: 5 }, c);
    taps(&mut a, &[f(3), keys::CIRCUMFLEX, f(1), keys::DOWN, keys::ENTER]);
    assert!(screen(&a).iter().any(|r| r.contains("add chain: parts")));
    tap(&mut a, keys::ENTER);
    let song = |a: &App| {
        let s = a.project.songs.at(SlotRef::FIRST).unwrap();
        s.entries.iter().map(|r| a.project.name_of(Kind::Chain, *r).unwrap().to_string()).collect::<Vec<_>>()
    };
    assert_eq!(song(&a), ["chain1", "verse"]);
    tap(&mut a, f(4));
    tap(&mut a, f(2));
    assert_eq!(song(&a), ["chain1", "verse", "verse"]);
    tap(&mut a, f(2));
    assert_eq!(song(&a), ["verse", "chain1", "verse"]);
}

#[test]
fn duplicate_names_are_allowed_with_a_warning() {
    let mut a = app();
    taps(&mut a, &[f(1), keys::RIGHT, f(1)]);
    enter(&mut a, "pat1");
    assert_eq!(a.project.name_at(Kind::Pattern, SlotRef { page: 0, slot: 1 }), Some("pat1"), "the name is kept");
    assert!(screen(&a)[H - 3].contains("name exists"));
    tap(&mut a, f(1)); // rename to its own name: no warning
    enter(&mut a, "pat1x");
    assert!(!screen(&a)[H - 3].contains("name exists"));
    tap(&mut a, f(1));
    enter(&mut a, "pat1x");
    assert!(!screen(&a)[H - 3].contains("name exists"), "its own name does not count");
}

#[test]
fn euclid_mode_sets_fields_with_step_keys_previews_and_writes_the_on_lane() {
    use seq_engine::control::{Control, Feedback};
    let mut a = app();
    into_step_mode(&mut a);
    a.project.patterns.at_mut(SlotRef::FIRST).unwrap().loops[0].length = 16;
    tap(&mut a, f(8));
    assert!(screen(&a).iter().any(|r| r.contains("steps 16") && r.contains("pulses 4") && r.contains("rotation 0")));
    tap(&mut a, 9); // step key 8: steps 8
    tap(&mut a, keys::TAB);
    tap(&mut a, 4); // step key 3: pulses 3
    tap(&mut a, keys::TAB);
    tap(&mut a, 3); // step key 2: rotation 1
    assert!(screen(&a).iter().any(|r| r.contains("steps 8") && r.contains("pulses 3") && r.contains("rotation 1")));
    assert!(loop1(&a).on.value(1) == 0, "nothing written yet");
    // The step lights show the figure while dialing in.
    let mut lit = vec![false; 16];
    a.refresh(1, &mut |f| {
        if let Feedback::EncoderLed { index, on } = f {
            if (index as usize) < 16 {
                lit[index as usize] = on;
            }
        }
    });
    let shown: String = lit.iter().map(|on| if *on { 'x' } else { '.' }).collect();
    assert_eq!(shown, ".x..x..x.x..x..x");
    // An encoder push sets the field like a step key.
    a.control(Control::EncoderPush { index: 0, pressed: true }, 0, &mut |_, _| {}, &mut |_| {});
    assert!(screen(&a).iter().any(|r| r.contains("rotation 0")));
    tap(&mut a, keys::ENTER);
    let on: String = (0..16).map(|s| if loop1(&a).on.value(s) != 0 { 'x' } else { '.' }).collect();
    assert_eq!(on, "x..x..x.x..x..x.");
    assert!(!screen(&a).iter().any(|r| r.contains("euclid") && r.contains("steps")), "closed after writing");
    assert_eq!(a.view, View::Step);

    // Esc discards: the lane stays as written.
    taps(&mut a, &[f(8), 2, keys::TAB, 2, keys::ESC]);
    assert_eq!((0..16).map(|s| if loop1(&a).on.value(s) != 0 { 'x' } else { '.' }).collect::<String>(), on);
    assert_eq!(a.view, View::Step, "Esc left only Euclid mode");
}
