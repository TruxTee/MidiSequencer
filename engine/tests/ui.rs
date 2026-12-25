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
    assert_eq!(slot(&foot, 6), " 6Rtch ");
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
