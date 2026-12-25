//! Interface tests: real key events into the app, checked against the drawn screen and the
//! project. Each test works in its own data folder.

use seq_engine::keys::{self, KeyEvent, KeyKind};
use seq_engine::library::Library;
use seq_engine::model::*;
use seq_engine::screen::{Screen, H};
use seq_engine::sequencer::{Event, Sequencer};
use seq_engine::store::Store;
use seq_engine::ui::{App, View};

struct T {
    app: App,
    now: u64,
    events: Vec<(u64, Event)>,
}

fn data(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("seq-ui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

impl T {
    fn new(name: &str) -> T {
        T::with_rig(name, vec![Instrument::new("synth", "x", 1), Instrument::new("drums", "y", 10)])
    }

    fn with_rig(name: &str, rig: Vec<Instrument>) -> T {
        let root = data(name);
        let store = Store::new(&root);
        let (library, _) = Library::load(&root);
        T { app: App::new(store, library, Sequencer::new(DEFAULT_TEMPO), rig), now: 0, events: Vec::new() }
    }

    fn send(&mut self, code: u16, kind: KeyKind) {
        let ev = &mut self.events;
        self.app.key(KeyEvent { code, kind }, self.now, &mut |t, e| ev.push((t, e)));
    }

    fn press(&mut self, code: u16) {
        self.send(code, KeyKind::Press);
        self.send(code, KeyKind::Release);
    }

    fn keys(&mut self, codes: &[u16]) {
        for c in codes {
            self.press(*c);
        }
    }

    fn shift(&mut self, code: u16) {
        self.send(keys::LSHIFT, KeyKind::Press);
        self.press(code);
        self.send(keys::LSHIFT, KeyKind::Release);
    }

    /// Types lowercase letters, digits, space and `-` on the QWERTZ layout.
    fn typ(&mut self, s: &str) {
        for ch in s.chars() {
            let code = (0u16..128).find(|c| keys::qwertz_char(*c, false) == Some(ch)).unwrap_or_else(|| panic!("no key for {ch:?}"));
            self.press(code);
        }
    }

    fn screen(&self) -> Vec<String> {
        let mut sc = Screen::default();
        self.app.render(self.now, &mut sc);
        (0..H).map(|y| sc.row(y)).collect()
    }

    fn shows(&self, text: &str) -> bool {
        self.screen().iter().any(|r| r.contains(text))
    }

    #[allow(dead_code)]
    fn dump(&self) {
        for r in self.screen() {
            println!("|{r}|");
        }
    }

    fn run_until(&mut self, until: u64) {
        let ev = &mut self.events;
        while self.app.seq.next_due().is_some_and(|d| d <= until) {
            self.app.seq.advance(until, &self.app.project, &mut |t, e| ev.push((t, e)));
        }
        self.now = until;
    }
}

/// Home, a new project named "demo", its song and chain open, a new pattern from the book.
fn to_new_pattern(t: &mut T) -> Id {
    t.press(keys::CIRCUMFLEX);
    t.typ("demo");
    t.press(keys::ENTER);
    assert_eq!(t.app.view(), View::Project);
    t.keys(&[keys::ENTER]); // the cursor starts on song1
    assert!(matches!(t.app.view(), View::Song(_)), "{:?}", t.app.view());
    t.keys(&[keys::ENTER]);
    let View::Chain(chain) = t.app.view() else { panic!("not on the chain: {:?}", t.app.view()) };
    t.press(keys::CIRCUMFLEX); // pattern book
    assert!(t.shows("pattern book"));
    t.keys(&[keys::UP, keys::UP, keys::ENTER]); // "new"
    let View::Pattern(p) = t.app.view() else { panic!("not on the pattern: {:?}", t.app.view()) };
    assert_eq!(t.app.project.chains.get(chain).unwrap().blocks, vec![Block { pattern: p, start: 0, track: 0 }]);
    p
}

#[test]
fn a_new_project_opens_on_its_song_sequence() {
    let mut t = T::new("newproj");
    assert!(t.shows("no projects yet"));
    t.press(keys::CIRCUMFLEX);
    assert!(t.shows("new project"));
    t.typ("live");
    t.press(keys::ENTER);
    assert_eq!(t.app.view(), View::Project);
    assert!(t.shows("song sequence"));
    assert!(t.shows("song1"));
    assert_eq!(t.app.project.rig.len(), 2, "the default rig");
    t.press(keys::ESC);
    assert_eq!(t.app.view(), View::Home);
    assert!(t.shows(" live"), "home lists the project");
    assert!(!t.app.writes.is_empty(), "leaving saves the project");
}

#[test]
fn steps_programmed_in_the_loop_editor_play_from_space() {
    let mut t = T::new("steps");
    let p = to_new_pattern(&mut t);
    t.press(keys::CIRCUMFLEX);
    assert!(t.shows("new loop"));
    t.press(keys::ENTER);
    assert!(matches!(t.app.view(), View::Loop(..)), "{:?}", t.app.view());
    // F2 Note goes to the note lane; degree 1 is selected. Steps 1 and 5.
    t.press(keys::F1 + 1);
    t.keys(&[keys::DIGIT_1, keys::DIGIT_1 + 4]);
    let l = t.app.project.patterns.get(p).unwrap().get(LoopRef { item: 0, voice: None }).unwrap();
    assert!(l.lanes[0].gate(0) && l.lanes[0].gate(4) && !l.lanes[0].gate(1));
    // F3 Vel: the velocity lane, preset 40 selected first; step 5 gets it.
    t.press(keys::F1 + 2);
    t.press(keys::DIGIT_1 + 4);
    let l = t.app.project.patterns.get(p).unwrap().get(LoopRef { item: 0, voice: None }).unwrap();
    assert_eq!(l.lanes[1].cell(4), Some(Val::of(40)));
    t.press(keys::SPACE);
    assert!(t.app.seq.is_running());
    t.run_until(16 * 125_000_000 - 1);
    let ons: Vec<(u64, u8, u8)> = t.events.iter().filter_map(|(at, e)| match *e {
        Event::NoteOn { note, velocity, .. } => Some((*at, note, velocity)),
        _ => None,
    }).collect();
    assert_eq!(ons, vec![(0, 60, 100), (500_000_000, 60, 40)]);
}

#[test]
fn the_chain_assembler_places_a_picked_pattern_on_the_cursor_line_and_track() {
    let mut t = T::new("chain");
    let p = to_new_pattern(&mut t);
    t.press(keys::ESC);
    let View::Chain(chain) = t.app.view() else { panic!() };
    assert!(t.shows("pat1"));
    // Tab expands to steps; the cursor moves to step 9 on track 1 and places pat1 again.
    t.press(keys::TAB);
    for _ in 0..8 {
        t.press(keys::DOWN);
    }
    assert!(t.shows("    9 "));
    t.press(keys::CIRCUMFLEX);
    t.press(keys::ENTER); // the book opens on its first element: pat1
    let blocks = &t.app.project.chains.get(chain).unwrap().blocks;
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[1], Block { pattern: p, start: 8, track: 0 });
    // Shift + Down moves it one step later in the expanded view.
    t.shift(keys::DOWN);
    assert_eq!(t.app.project.chains.get(chain).unwrap().blocks[1].start, 9);
    // Backspace removes it.
    t.press(keys::BACKSPACE);
    assert_eq!(t.app.project.chains.get(chain).unwrap().blocks.len(), 1);
}

#[test]
fn properties_open_with_f12_and_change_the_song_tempo() {
    let mut t = T::new("props");
    t.press(keys::CIRCUMFLEX);
    t.typ("p");
    t.press(keys::ENTER);
    t.press(keys::ENTER);
    let View::Song(song) = t.app.view() else { panic!() };
    t.press(keys::F12);
    assert!(t.shows("properties"));
    assert!(t.shows("tempo"));
    t.keys(&[keys::DOWN, keys::ENTER]);
    for _ in 0..5 {
        t.press(keys::BACKSPACE);
    }
    t.typ("90");
    t.press(keys::ENTER);
    assert_eq!(t.app.project.songs.get(song).unwrap().tempo_milli, 90_000);
    t.press(keys::F12);
    assert!(!t.shows("properties"), "F12 closes it again");
    // Out of range is refused with a message.
    t.press(keys::F12);
    t.keys(&[keys::DOWN, keys::ENTER, keys::BACKSPACE, keys::BACKSPACE]);
    t.typ("999");
    t.press(keys::ENTER);
    assert_eq!(t.app.project.songs.get(song).unwrap().tempo_milli, 90_000);
    assert!(t.shows("out of range"));
}

#[test]
fn a_pattern_in_use_cannot_be_deleted_from_its_book() {
    let mut t = T::new("inuse");
    let _ = to_new_pattern(&mut t);
    t.press(keys::ESC);
    t.press(keys::CIRCUMFLEX);
    t.press(keys::BACKSPACE);
    assert!(t.shows("in use by"));
    assert!(t.shows("chain chain1"));
    assert_eq!(t.app.project.patterns.items.len(), 1);
}

#[test]
fn a_stored_pattern_comes_back_from_the_library_as_a_copy() {
    let mut t = T::new("lib");
    let p = to_new_pattern(&mut t);
    t.press(keys::F12);
    // name, length, swing, home root, home scale, store in library
    t.keys(&[keys::DOWN, keys::DOWN, keys::DOWN, keys::DOWN, keys::DOWN, keys::ENTER]);
    assert!(t.shows("store in library as"));
    t.press(keys::ENTER);
    assert!(t.shows("stored pat1"));
    t.press(keys::ESC);
    t.press(keys::ESC);
    // Back on the chain: track 1, a later line, the book's library row.
    t.press(keys::DOWN);
    t.press(keys::CIRCUMFLEX);
    t.keys(&[keys::UP, keys::ENTER]);
    assert!(t.shows("library: pattern"));
    t.press(keys::ENTER);
    let names: Vec<&str> = t.app.project.patterns.items.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(names, vec!["pat1", "pat2"]);
    assert_ne!(t.app.project.patterns.items[1].id, p);
}

#[test]
fn overlays_dim_what_is_left_visible() {
    let mut t = T::new("dim");
    t.press(keys::CIRCUMFLEX);
    t.typ("d");
    t.press(keys::ENTER);
    t.press(keys::F12);
    let mut sc = Screen::default();
    t.app.render(0, &mut sc);
    // The header row stays outside the overlay and is dimmed.
    assert_eq!(sc.cell(0, 0).fg, seq_engine::screen::BLACK | seq_engine::screen::BRIGHT);
}

#[test]
fn f_key_labels_sit_at_fixed_slots() {
    let mut t = T::new("fkeys");
    t.press(keys::CIRCUMFLEX);
    t.typ("f");
    t.press(keys::ENTER);
    let foot = t.screen()[H - 1].clone();
    let slot = |s: &str, n: usize| s.chars().skip((n - 1) * 7).take(7).collect::<String>();
    assert_eq!(slot(&foot, 2), " 2     ", "no step functions outside the editors");
    assert_eq!(slot(&foot, 12), "12props");
    to_new_pattern_from_project(&mut t);
    t.press(keys::CIRCUMFLEX);
    t.press(keys::ENTER);
    let foot = t.screen()[H - 1].clone();
    assert_eq!(slot(&foot, 1), " 1On   ");
    assert_eq!(slot(&foot, 5), " 5Rtch ");
    assert_eq!(slot(&foot, 6), " 6CC   ");
    assert_eq!(slot(&foot, 8), " 8     ");
    assert_eq!(slot(&foot, 12), "12props");
}

/// From the project screen: song1, chain1, a new pattern.
fn to_new_pattern_from_project(t: &mut T) {
    t.keys(&[keys::ENTER, keys::ENTER, keys::CIRCUMFLEX, keys::UP, keys::UP, keys::ENTER]);
}

#[test]
fn f2_on_a_drum_loop_picks_sounds_from_the_drum_map() {
    let mut drums = Instrument::new("drums", "y", 10);
    drums.drums = vec![DrumSound { name: "kick".into(), note: 36 }, DrumSound { name: "snare".into(), note: 38 }];
    let mut t = T::with_rig("drummap", vec![drums, Instrument::new("synth", "x", 1)]);
    let p = to_new_pattern(&mut t);
    t.keys(&[keys::CIRCUMFLEX, keys::ENTER]);
    let at = LoopRef { item: 0, voice: None };
    let note = |t: &T| t.app.project.patterns.get(p).unwrap().get(at).unwrap().lanes[0].clone();
    assert_eq!(note(&t).default, Val::of(36), "a new drum loop plays the map's first sound");
    // F1 gates step 1 on the default; F2 twice selects snare, written to step 5.
    t.press(keys::F1);
    t.press(keys::DIGIT_1);
    t.press(keys::F1 + 1);
    t.press(keys::F1 + 1);
    assert!(t.shows("> snare"), "the drawer lists the map");
    t.press(keys::DIGIT_1 + 4);
    assert_eq!(note(&t).cell(4), Some(Val::of(38)));
    assert!(t.shows(" kic - "), "steps show the sound's name");
    assert!(t.shows("sna"));
    t.press(keys::SPACE);
    t.run_until(16 * 125_000_000 - 1);
    let ons: Vec<(u64, u8)> = t.events.iter().filter_map(|(at, e)| match *e {
        Event::NoteOn { note, .. } => Some((*at, note)),
        _ => None,
    }).collect();
    assert_eq!(ons, vec![(0, 36), (500_000_000, 38)]);
}

#[test]
fn a_system_lane_cannot_open_a_crossing_that_feeds_back() {
    let mut t = T::new("feedback");
    let p = to_new_pattern(&mut t);
    t.keys(&[keys::CIRCUMFLEX, keys::ENTER]);
    let at = LoopRef { item: 0, voice: None };
    let lane = |t: &mut T, li: usize| t.app.project.patterns.get_mut(p).unwrap().get_mut(at).unwrap().lanes[li].clone();
    {
        let l = t.app.project.patterns.get_mut(p).unwrap().get_mut(at).unwrap();
        l.lanes.push(Lane::new(9, LaneKind::Sc(ScRef::PatternCross(0, 0))));
        // Velocity sends into p-in 1 and takes p-out 1 back: crossing 1>1 would close the loop.
        l.lanes[1].send = Some(Link { song: false, bus: 0, gain: 100 });
    }
    // Without the take the crossing is free to set.
    t.press(keys::F1 + 6);
    t.press(keys::DIGIT_1);
    assert!(lane(&mut t, 3).cell(0).is_some(), "an open crossing without a loop is written");
    t.press(keys::DIGIT_1); // the same value again clears it
    assert!(lane(&mut t, 3).cell(0).is_none());
    t.app.project.patterns.get_mut(p).unwrap().get_mut(at).unwrap().lanes[1].takes = vec![Link { song: false, bus: 0, gain: 100 }];
    t.press(keys::DIGIT_1);
    assert!(lane(&mut t, 3).cell(0).is_none(), "the write is undone");
    assert!(t.shows("refused: that feeds a matrix back"));
}

#[test]
fn a_playhead_below_the_song_list_shows_as_an_arrow() {
    let mut t = T::new("arrow");
    t.press(keys::CIRCUMFLEX);
    t.typ("a");
    t.press(keys::ENTER);
    let pr = &mut t.app.project;
    let song = pr.songs.items[0].id;
    let pat = pr.patterns.add(Pattern::new("p", Scale::C_MAJOR, 1));
    let chains: Vec<Id> = (0..40).map(|i| {
        let c = pr.chains.add(Chain::new(&format!("c{i}")));
        pr.place(c, pat, 0, 0);
        c
    }).collect();
    pr.songs.get_mut(song).unwrap().chains = chains;
    t.press(keys::ENTER);
    assert_eq!(t.app.view(), View::Song(song));
    t.press(keys::SPACE);
    assert!(!t.shows("↓"), "the playhead starts on screen");
    t.run_until(35 * 125_000_000);
    assert!(t.shows("↓"), "chain 36 plays below the visible rows");
}

#[test]
fn loop_properties_move_a_loop_into_a_group_and_out_again() {
    let mut t = T::new("group");
    let p = to_new_pattern(&mut t);
    t.keys(&[keys::CIRCUMFLEX, keys::ENTER]); // loop1, its editor open
    {
        let pat = t.app.project.patterns.get_mut(p).unwrap();
        let mut g = Group::new("kit");
        g.voices.push(Group::voice("hat", "drums", 16));
        pat.items.push(Item::Group(g));
        pat.get_mut(LoopRef { item: 0, voice: None }).unwrap().choke = Some(3);
    }
    // name, destination, length, swing, choke, group
    t.press(keys::F12);
    t.keys(&[keys::DOWN, keys::DOWN, keys::DOWN, keys::DOWN, keys::DOWN, keys::ENTER, keys::DOWN, keys::ENTER]);
    let into = LoopRef { item: 0, voice: Some(1) };
    let pat = t.app.project.patterns.get(p).unwrap();
    assert_eq!(pat.items.len(), 1, "loop1 left the top level");
    let l = pat.get(into).unwrap();
    assert_eq!((l.name.as_str(), l.choke), ("loop1", None), "a move clears the choke number");
    assert_eq!(t.app.view(), View::Loop(p, into), "the editor follows the loop");
    assert!(t.shows("moved into the group"));
    t.keys(&[keys::DOWN, keys::DOWN, keys::DOWN, keys::DOWN, keys::DOWN, keys::ENTER, keys::ENTER]);
    let out = LoopRef { item: 1, voice: None };
    let pat = t.app.project.patterns.get(p).unwrap();
    assert_eq!(pat.group(0).unwrap().voices.len(), 1);
    assert_eq!(pat.get(out).unwrap().name, "loop1");
    assert_eq!(t.app.view(), View::Loop(p, out));
}

#[test]
fn a_cc_lane_sends_its_controller_once_for_midi_learn() {
    let mut t = T::new("learn");
    let p = to_new_pattern(&mut t);
    t.keys(&[keys::CIRCUMFLEX, keys::ENTER]);
    {
        let l = t.app.project.patterns.get_mut(p).unwrap().get_mut(LoopRef { item: 0, voice: None }).unwrap();
        let li = l.add_lane(3, LaneKind::Cc(74)).unwrap();
        l.lanes[li].default = Val::of(64);
    }
    // The cc lane's label (row 4), its settings: default, drivers, follow, send for learn.
    t.keys(&[keys::LEFT, keys::DOWN, keys::DOWN, keys::DOWN, keys::ENTER]);
    assert!(t.shows("send for learn"));
    t.events.clear();
    t.keys(&[keys::DOWN, keys::DOWN, keys::DOWN, keys::ENTER]);
    assert_eq!(t.events, vec![(0, Event::Cc { inst: 0, cc: 74, value: 64 })]);
    assert!(t.shows("sent CC 74 = 64 to synth ch 1"));
}

#[test]
fn the_collapsed_loop_shows_velocity_as_bars() {
    let mut t = T::new("shades");
    let p = to_new_pattern(&mut t);
    t.keys(&[keys::CIRCUMFLEX, keys::ENTER]);
    t.keys(&[keys::F1, keys::DIGIT_1, keys::DIGIT_1 + 1, keys::DIGIT_1 + 2]);
    let l = t.app.project.patterns.get_mut(p).unwrap().get_mut(LoopRef { item: 0, voice: None }).unwrap();
    l.lanes[1].set(1, Some(Val::of(70)));
    l.lanes[1].set(2, Some(Val::of(10)));
    t.press(keys::TAB);
    assert!(t.shows(" ▇  ▅  ▁  - "), "velocity 100, 70, 10, then an off step");
}

#[test]
fn copy_in_the_pattern_add_menu_duplicates_the_highlighted_loop() {
    let mut t = T::new("copy");
    let p = to_new_pattern(&mut t);
    t.keys(&[keys::CIRCUMFLEX, keys::ENTER]);
    t.keys(&[keys::F1, keys::DIGIT_1 + 2]);
    t.app.project.patterns.get_mut(p).unwrap().get_mut(LoopRef { item: 0, voice: None }).unwrap().mute = true;
    t.press(keys::ESC); // the pattern screen, cursor on loop1
    t.press(keys::CIRCUMFLEX);
    assert!(t.shows("copy"));
    t.keys(&[keys::DOWN, keys::DOWN, keys::DOWN, keys::ENTER]);
    let copy = LoopRef { item: 1, voice: None };
    assert_eq!(t.app.view(), View::Loop(p, copy), "the copy opens in its editor");
    let l = t.app.project.patterns.get(p).unwrap().get(copy).unwrap();
    assert_eq!(l.name, "loop2");
    assert!(l.lanes[0].gate(2), "the steps come along");
    assert!(!l.mute, "mute stays with the original");
}

#[test]
fn a_loop_moved_from_drums_to_a_synth_starts_on_degree_one() {
    let mut drums = Instrument::new("drums", "y", 10);
    drums.drums = vec![DrumSound { name: "kick".into(), note: 36 }];
    let mut t = T::with_rig("dest", vec![drums, Instrument::new("synth", "x", 1)]);
    let p = to_new_pattern(&mut t);
    t.keys(&[keys::CIRCUMFLEX, keys::ENTER]);
    let at = LoopRef { item: 0, voice: None };
    let default = |t: &T| t.app.project.patterns.get(p).unwrap().get(at).unwrap().lanes[0].default;
    assert_eq!(default(&t), Val::of(36));
    t.press(keys::F12);
    t.keys(&[keys::DOWN, keys::ENTER, keys::DOWN, keys::ENTER]); // destination: synth
    assert_eq!(t.app.project.patterns.get(p).unwrap().get(at).unwrap().instrument, "synth");
    assert_eq!(default(&t), Val::of(1), "drum note 36 is no degree");
}

#[test]
fn empty_cells_show_the_default_dimmed_and_the_step_cursor_keeps_the_text_light() {
    let mut t = T::new("cells");
    let _ = to_new_pattern(&mut t);
    t.keys(&[keys::CIRCUMFLEX, keys::ENTER]);
    let rows = t.screen();
    let vel = rows.iter().find(|r| r.contains(" vel ")).expect("vel row");
    assert!(vel.contains("100100100"), "velocity cells play 100: {vel}");
    assert!(!vel.contains('·'));
    let mut sc = Screen::default();
    t.app.render(0, &mut sc);
    let cur: Vec<_> = (0..H).flat_map(|y| (0..seq_engine::screen::W).map(move |x| (x, y))).map(|(x, y)| sc.cell(x, y)).filter(|c| c.bg == seq_engine::screen::BLUE).collect();
    assert!(!cur.is_empty(), "the step cursor is drawn");
    assert!(cur.iter().all(|c| c.fg != seq_engine::screen::BLACK), "no black text on the cursor");
}

/// From a fresh loop's editor, the cursor down to the actors panel's header.
fn to_actors(t: &mut T) {
    for _ in 0..12 {
        t.press(keys::DOWN);
    }
}

#[test]
fn the_actors_panel_adds_a_generator_and_return_opens_it() {
    let mut t = T::new("actors");
    let p = to_new_pattern(&mut t);
    t.keys(&[keys::CIRCUMFLEX, keys::ENTER]);
    assert!(t.shows("─ actors"));
    let drv = t.screen().into_iter().find(|r| r.contains("in charge")).expect("the loop's own step driver");
    assert!(drv.contains(" loop ") && drv.contains("step loop"), "{drv}");
    assert!(!t.shows(" generators"), "the right slice holds only presets");
    to_actors(&mut t);
    t.press(keys::CIRCUMFLEX);
    assert!(t.shows("add actor"));
    t.keys(&[keys::DOWN, keys::ENTER, keys::ENTER]); // generator, lfo
    let l = t.app.project.patterns.get(p).unwrap().get(LoopRef { item: 0, voice: None }).unwrap();
    assert_eq!(l.generators.len(), 1);
    let row = t.screen().into_iter().find(|r| r.contains("> vel")).expect("the generator's actor line");
    assert!(row.contains(" loop "), "tagged with its level: {row}");
    assert!(!t.shows("depth"));
    t.keys(&[keys::DOWN, keys::DOWN, keys::ENTER]); // below the driver
    assert!(t.shows("depth"), "Return opens the generator's properties");
    t.press(keys::ESC);
    t.press(keys::BACKSPACE);
    let l = t.app.project.patterns.get(p).unwrap().get(LoopRef { item: 0, voice: None }).unwrap();
    assert!(l.generators.is_empty(), "Backspace deletes an actor of the editor's level");
}

#[test]
fn while_playing_cells_show_what_the_actors_made_of_them_in_cyan() {
    use seq_engine::screen::{BRIGHT, CYAN, W};
    let mut t = T::new("played");
    let _ = to_new_pattern(&mut t);
    t.keys(&[keys::CIRCUMFLEX, keys::ENTER]);
    to_actors(&mut t);
    t.press(keys::CIRCUMFLEX);
    t.keys(&[keys::DOWN, keys::ENTER, keys::ENTER]); // an lfo on velocity
    let vel_y = |t: &T| t.screen().iter().position(|r| r.contains(" vel ")).expect("vel row");
    let cyan = |t: &T| {
        let mut sc = Screen::default();
        t.app.render(t.now, &mut sc);
        let y = vel_y(t);
        (0..W).filter(|x| sc.cell(*x, y).fg == CYAN | BRIGHT).count()
    };
    assert_eq!(cyan(&t), 0, "stopped, cells show what is programmed");
    t.press(keys::SPACE);
    t.run_until(16 * 125_000_000 - 1);
    assert!(cyan(&t) > 0, "moved values show in cyan");
    let row = &t.screen()[vel_y(&t)];
    assert!(!row.contains("100100100100"), "the played values replace the programmed 100: {row}");
}
