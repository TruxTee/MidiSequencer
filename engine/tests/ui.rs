use seq_engine::control::Control;
use seq_engine::keys::{self, KeyEvent, KeyKind};
use seq_engine::library::Library;
use seq_engine::model::{Cell, Kind, SlotRef};
use seq_engine::presets::{CcMode, Param};
use seq_engine::screen::Screen;
use seq_engine::sequencer::{Event, Sequencer, Source};
use seq_engine::state::State;
use seq_engine::ui::{App, View};

fn app() -> App {
    let seq = Sequencer::new(120_000, vec!["a".into(), "b".into()]);
    let dir = std::env::temp_dir().join(format!("seq-ui-{}-{}", std::process::id(), rand_id()));
    std::fs::create_dir_all(&dir).unwrap();
    App::new(State::new("a"), seq, Library::load(&dir))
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

fn screen(a: &App) -> Vec<String> {
    let mut s = Screen::default();
    a.render(0, &mut s);
    (0..24).map(|y| s.row(y)).collect()
}

/// Home -> pattern manager -> edit a1 -> loop list -> step mode on loop1.
fn into_step_mode(a: &mut App) {
    taps(a, &[f(1), f(8), keys::CIRCUMFLEX]);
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
    assert_eq!(a.presets.cc_mode, CcMode::Latch);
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
    assert!(screen(&a)[21].contains("degrees 1..7"));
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
    taps(&mut a, &[f(1), f(8)]);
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
    taps(&mut a, &[f(1), f(8), f(1)]);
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
    let s = screen(&a);
    assert!(s[0].contains("STEP EDITOR"));
    assert!(s[5].starts_with("X "), "{:?}", s[5]); // value row of step 1
    assert!(s[22].starts_with("tggl  1"), "{:?}", s[22]);
    tap(&mut a, 2); // the same key again: off
    assert_eq!(loop1(&a).on.cell(0), Cell::Lock(0));
    assert!(s[23].contains("Ptch"));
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
    assert_eq!(out, b"\x1b[1;2H\x1b[0;37;40ma");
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
