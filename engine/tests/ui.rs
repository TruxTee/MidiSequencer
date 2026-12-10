use seq_engine::control::Control;
use seq_engine::keys::{self, KeyEvent, KeyKind};
use seq_engine::library::Library;
use seq_engine::model::{Cell, DrumSound, Instrument, Kind, LoopRow, Rate, Retrigger, Shape, SlotRef, SysEvent, Target};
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
    &a.project.patterns.get(SlotRef::FIRST).unwrap().loops[0]
}

#[test]
fn step_keys_write_the_selected_preset_with_its_octave() {
    let mut a = app();
    into_step_mode(&mut a);
    tap(&mut a, f(2)); // pitch
    assert_eq!(a.param, Param::Pitch);
    tap(&mut a, f(2)); // cycle: presets 1 3 5 -> 3
    tap(&mut a, keys::END); // octave +1
    tap(&mut a, 16); // Q = step 9
    tap(&mut a, 44); // Y (QWERTZ) = step 25
    let l = loop1(&a);
    assert_eq!(l.degree.cell(8), Cell::Lock(3));
    assert_eq!(l.octave.cell(8), Cell::Lock(1));
    assert_eq!(l.degree.cell(24), Cell::Lock(3));
    assert_eq!(l.degree.cell(0), Cell::Empty);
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
    tap(&mut a, f(6)); // CC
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
    assert_eq!(a.seq.source(), Source::Song(SlotRef::FIRST));
    taps(&mut a, &[f(1), keys::CIRCUMFLEX]);
    assert_eq!(a.seq.source(), Source::Pattern(SlotRef::FIRST));
    tap(&mut a, keys::ESC);
    assert_eq!(a.seq.source(), Source::Song(SlotRef::FIRST));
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
    assert_eq!(a.project.name_of(Kind::Pattern, a2), Some("bass"));
    tap(&mut a, f(4)); // append to the chain in focus
    assert_eq!(a.project.chains.get(SlotRef::FIRST).unwrap().entries, vec![SlotRef::FIRST, a2]);
    tap(&mut a, keys::DELETE);
    assert!(a.project.patterns.get(a2).is_some());
    let s = screen(&a);
    assert!(s.iter().any(|l| l.contains("chain a1 chain1")), "{s:#?}");
}

#[test]
fn copy_paste_counts_the_name_up() {
    let mut a = app();
    taps(&mut a, &[f(1), f(2), keys::DOWN, f(3)]);
    tap(&mut a, keys::ENTER); // accept the proposed name
    assert_eq!(a.project.name_of(Kind::Pattern, SlotRef { page: 0, slot: 8 }), Some("pat2"));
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
    assert!(screen(&a).iter().any(|l| l.contains("2.a1: chain a1 chain1")));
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
    let c = a.project.chains.get(SlotRef { page: 0, slot: 1 }).unwrap();
    assert_eq!(c.entries, vec![SlotRef { page: 1, slot: 0 }]);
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
    tap(&mut a, f(3));
    tap(&mut a, keys::BACKSPACE);
    tap(&mut a, keys::BACKSPACE);
    typ(&mut a, "12");
    tap(&mut a, keys::ENTER);
    let p = a.project.patterns.get(SlotRef::FIRST).unwrap();
    assert_eq!(p.loops[1].name, "kick");
    assert_eq!(p.loops[1].length, 12);
    tap(&mut a, f(4)); // destination a -> b
    assert_eq!(a.project.patterns.get(SlotRef::FIRST).unwrap().loops[1].dest, "b");
}

#[test]
fn transport_keys_move_position_and_cue() {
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
    assert_eq!(a.seq.playlist().len(), 3);
    tap(&mut a, keys::A_UMLAUT);
    tap(&mut a, keys::A_UMLAUT);
    assert_eq!(a.seq.position(), 2);
    tap(&mut a, keys::DASH);
    tap(&mut a, keys::O_UMLAUT);
    assert_eq!(a.seq.position(), 1);
    tap(&mut a, keys::DOT);
    assert_eq!(a.seq.position(), 2);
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
    assert!(s[H - 1].contains("Ptch") && s[H - 1].contains("7Evt") && s[H - 1].contains("8Rtch"), "{:?}", s[H - 1]);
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
    tap(&mut a, f(2)); // pitch: one dimension, octave
    taps(&mut a, &[keys::END; 5]);
    assert_eq!(a.presets.dim(Dim::Octave), 3, "stepping stops at the top");
    taps(&mut a, &[keys::HOME; 9]);
    assert_eq!(a.presets.dim(Dim::Octave), -3, "and at the bottom");
    tap(&mut a, f(8)); // ratchet: two dimensions, velocity ramp and pitch ramp
    assert_eq!(a.param, Param::Ratchet);
    taps(&mut a, &[keys::HOME; 2]);
    assert_eq!((a.presets.dim(Dim::VelRamp), a.presets.dim(Dim::PitchRamp)), (2, 0));
    taps(&mut a, &[keys::HOME; 2]);
    assert_eq!(a.presets.dim(Dim::VelRamp), 0, "Home cycles round");
    tap(&mut a, keys::HOME);
    tap(&mut a, keys::END);
    tap(&mut a, f(8)); // hits: 1 -> 2
    tap(&mut a, 2); // step 1
    let l = loop1(&a);
    assert_eq!((l.ratchet.cell(0), l.ratchet_vel.cell(0), l.ratchet_pitch.cell(0)), (Cell::Lock(2), Cell::Lock(1), Cell::Lock(1)));
    assert!(screen(&a)[5].starts_with("x2/^"), "{:?}", screen(&a)[5]);
    tap(&mut a, f(1)); // On has no extra dimension: Home does nothing
    let before = a.presets.clone();
    tap(&mut a, keys::HOME);
    assert_eq!(a.presets, before);
}

/// Loop list -> Mod screen, toggles the modulator on lane row `row`, back to the loop list.
fn toggle_mod(a: &mut App, row: usize) {
    tap(a, f(6));
    assert_eq!(a.view, View::Mods);
    taps(a, &vec![keys::DOWN; row]);
    tap(a, f(1));
    tap(a, keys::ESC);
    assert_eq!(a.view, View::Loops);
}

#[test]
fn event_lane_places_reseeds_from_the_loops_modulators() {
    let mut a = app();
    into_step_mode(&mut a);
    tap(&mut a, f(7));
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
    tap(&mut a, 4);
    tap(&mut a, f(7)); // next choice: the pitch reseed
    tap(&mut a, 4);
    tap(&mut a, 4); // already there: not added twice
    let rv = SysEvent::Reseed(Target::Velocity);
    let rp = SysEvent::Reseed(Target::Pitch);
    assert_eq!(loop1(&a).events[2], [rv, rp]);
    assert!(screen(&a)[5].contains("2 ev"));
    ev(&mut a, keys::DELETE, KeyKind::Press);
    tap(&mut a, 4);
    ev(&mut a, keys::DELETE, KeyKind::Release);
    assert_eq!(loop1(&a).events[2], [rv], "Del removes only the selected event");
    let seed = loop1(&a).mods[1].seed;
    a.key(KeyEvent { code: keys::ENTER, kind: KeyKind::Press }, 987_654_321, &mut |_, _| {});
    assert_ne!(loop1(&a).mods[1].seed, seed, "Return reseeds the selected modulator");
    assert_eq!(loop1(&a).mods[1].target, Target::Pitch);
}

#[test]
fn mod_screen_sets_shape_rate_depth_and_removing_a_mod_removes_its_events() {
    let mut a = app();
    taps(&mut a, &[f(1), keys::CIRCUMFLEX]);
    tap(&mut a, f(6));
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
    a.project.patterns.get_mut(SlotRef::FIRST).unwrap().loops[0].events[0].push(SysEvent::Reseed(Target::Velocity));
    tap(&mut a, f(1));
    assert!(loop1(&a).mods.is_empty());
    assert!(loop1(&a).events[0].is_empty());
}

#[test]
fn swing_is_typed_for_the_pattern_and_per_loop() {
    let mut a = app();
    taps(&mut a, &[f(1), keys::CIRCUMFLEX]);
    tap(&mut a, f(8));
    taps(&mut a, &[keys::BACKSPACE; 2]);
    typ(&mut a, "60");
    tap(&mut a, keys::ENTER);
    tap(&mut a, f(7));
    tap(&mut a, keys::BACKSPACE);
    typ(&mut a, "70");
    tap(&mut a, keys::ENTER);
    let p = a.project.patterns.get(SlotRef::FIRST).unwrap();
    assert_eq!((p.swing, p.loops[0].swing), (60, Some(70)));
    tap(&mut a, f(8));
    taps(&mut a, &[keys::BACKSPACE; 2]);
    typ(&mut a, "80");
    tap(&mut a, keys::ENTER);
    assert_eq!(a.project.patterns.get(SlotRef::FIRST).unwrap().swing, 60, "80 is out of range");
    tap(&mut a, f(7));
    taps(&mut a, &[keys::BACKSPACE; 2]);
    typ(&mut a, "-");
    tap(&mut a, keys::ENTER);
    assert_eq!(loop1(&a).swing, None, "- follows the pattern again");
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
    tap(&mut a, f(9));
    enter(&mut a, "kit");
    tap(&mut a, keys::CIRCUMFLEX);
    assert_eq!(a.view, View::Loops, "an empty group cannot be entered");
    for name in ["kick", "hat", "ohat"] {
        tap(&mut a, f(1)); // on the group row or one of its voices: a new voice
        enter(&mut a, name);
    }
    let p = a.project.patterns.get(SlotRef::FIRST).unwrap();
    assert_eq!(p.groups.len(), 1);
    assert_eq!(p.voices(0).map(|i| p.loops[i].name.as_str()).collect::<Vec<_>>(), ["kick", "hat", "ohat"]);
    assert!(p.voices(0).all(|i| p.loops[i].dest == "a"));
    tap(&mut a, f(10)); // choke on the selected voice, ohat
    enter(&mut a, "1");
    assert_eq!(a.project.patterns.get(SlotRef::FIRST).unwrap().loops[3].choke, Some(1));

    tap(&mut a, keys::UP);
    tap(&mut a, keys::UP);
    tap(&mut a, keys::UP); // the group row
    tap(&mut a, keys::CIRCUMFLEX);
    assert_eq!(a.view, View::Group);
    let voice = |a: &App| a.project.patterns.get(SlotRef::FIRST).unwrap().loops.iter().position(|l| l.on.value(0) != 0);
    tap(&mut a, 2); // On: step 1 of the first voice, kick
    assert_eq!(voice(&a), Some(1));
    tap(&mut a, keys::DOWN);
    tap(&mut a, 3); // step 2 of hat
    let hat = &a.project.patterns.get(SlotRef::FIRST).unwrap().loops[2];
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
    assert_eq!(a.project.patterns.get(SlotRef::FIRST).unwrap().loops[3].name, "ohat");
    tap(&mut a, 4); // step 3 of ohat
    assert_eq!(a.project.patterns.get(SlotRef::FIRST).unwrap().loops[3].on.cell(2), Cell::Lock(1));

    tap(&mut a, keys::TAB);
    assert_eq!(a.view, View::Step, "Tab: more detail, the voice's own editor");
    assert!(screen(&a)[2].contains("loop ohat"));
    tap(&mut a, keys::TAB);
    assert_eq!(a.view, View::Group, "Tab again: back to the overview");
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
    tap(&mut a, f(4)); // port: the first port that exists, without its numbers
    assert_eq!(a.project.instruments[0].port, "rtpmidid:Laptop");
    assert!(screen(&a)[5].contains("rtpmidid:Laptop 130:0"));
    tap(&mut a, f(6));
    enter(&mut a, "10");
    assert_eq!(a.project.instruments[0].channel, 10);
    tap(&mut a, f(6));
    enter(&mut a, "17");
    assert_eq!(a.project.instruments[0].channel, 10, "17 is refused");
    tap(&mut a, f(3));
    enter(&mut a, "drums");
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
fn f11_moves_a_loop_out_of_its_group_and_back() {
    let mut a = app();
    taps(&mut a, &[f(1), keys::CIRCUMFLEX]);
    tap(&mut a, f(9));
    enter(&mut a, "drums");
    for name in ["kick", "hats", "bass"] {
        tap(&mut a, f(1));
        enter(&mut a, name);
    }
    tap(&mut a, f(10)); // a choke number on bass, still a voice
    enter(&mut a, "2");
    let bass = |a: &App| {
        let l = &a.project.patterns.get(SlotRef::FIRST).unwrap().loops[3];
        assert_eq!(l.name, "bass");
        (l.group, l.choke)
    };
    assert_eq!(bass(&a), (Some(0), Some(2)));

    tap(&mut a, f(11));
    assert_eq!(bass(&a), (None, None), "out of the group, choke cleared");
    let p = a.project.patterns.get(SlotRef::FIRST).unwrap();
    assert_eq!(p.rows()[1], LoopRow::Loop(3), "ungrouped loops list first");
    assert!(screen(&a)[5].contains("bass"), "the selection followed bass to row 1");
    assert_eq!(screen_cell(&a, 2, 5).bg, seq_engine::screen::WHITE);

    tap(&mut a, f(11));
    assert_eq!(bass(&a).0, Some(0), "back into the only group");
    tap(&mut a, f(11));
    assert_eq!(bass(&a).0, None, "past the last group: out again");
}

#[test]
fn drum_parameter_offers_the_instruments_drum_map() {
    let mut a = app();
    a.project.instruments[0].drums = [("sub", 35), ("snare", 38), ("chh", 42)]
        .iter()
        .map(|(n, k)| DrumSound { name: n.to_string(), note: *k })
        .collect();
    into_step_mode(&mut a);
    tap(&mut a, f(5)); // Drum: the map's first sound
    tap(&mut a, 2);
    assert_eq!(loop1(&a).drum.value(0), 35);
    tap(&mut a, f(5)); // next sound
    tap(&mut a, f(5));
    tap(&mut a, 3);
    assert_eq!(loop1(&a).drum.value(1), 42);
    tap(&mut a, f(5)); // past the end: back to the first
    tap(&mut a, 4);
    assert_eq!(loop1(&a).drum.value(2), 35);
    let s = screen(&a);
    assert!(s.iter().any(|r| r.contains("chh")), "steps and drawer show names");
    tap(&mut a, keys::ENTER);
    assert!(screen(&a)[H - 3].contains("drum map"), "no note presets while a map exists");

    // A loop sending to an instrument without a map keeps the note presets (36 first).
    a.project.patterns.get_mut(SlotRef::FIRST).unwrap().loops[0].dest = "b".into();
    tap(&mut a, 5);
    assert_eq!(loop1(&a).drum.value(3), 36);
}
