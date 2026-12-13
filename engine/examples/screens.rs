//! Dev check: drives the UI with key codes and prints each screen as text.
//! Usage: cargo run --example screens
use seq_engine::keys::{self, KeyEvent, KeyKind};
use seq_engine::library::Library;
use seq_engine::screen::{Screen, H};
use seq_engine::sequencer::Sequencer;
use seq_engine::state::State;
use seq_engine::ui::App;

fn tap(a: &mut App, code: u16, now: u64) {
    for kind in [KeyKind::Press, KeyKind::Release] {
        a.key(KeyEvent { code, kind }, now, &mut |_, _| {});
    }
}

fn show(a: &App, now: u64, title: &str) {
    let mut s = Screen::default();
    a.render(now, &mut s);
    println!("==== {title}");
    for y in 0..H {
        println!("|{}|", s.row(y));
    }
}

fn main() {
    let seq = Sequencer::new(120_000);
    let mut st = State::new("track1");
    st.project.instruments = ["track1", "track2"]
        .iter()
        .enumerate()
        .map(|(i, n)| seq_engine::model::Instrument::new(n, "Laptop", i as u8 + 1))
        .collect();
    let mut a = App::new(st, seq, Library::load(&std::env::temp_dir().join("seq-screens")));
    show(&a, 0, "home");
    tap(&mut a, keys::F1, 0);
    show(&a, 0, "pattern manager");
    tap(&mut a, keys::CIRCUMFLEX, 0);
    show(&a, 0, "loop list");
    tap(&mut a, keys::CIRCUMFLEX, 0);
    for code in [2, 4, 6, 8, 16, 18] {
        tap(&mut a, code, 0);
    }
    tap(&mut a, keys::F1 + 1, 0);
    tap(&mut a, keys::END, 0);
    tap(&mut a, 3, 0);
    show(&a, 0, "step mode, note drawer open, step 2 focused");
    tap(&mut a, keys::F12, 0);
    show(&a, 0, "step mode, loop settings box");
    tap(&mut a, keys::ESC, 0);
    tap(&mut a, keys::F1 + 7, 0);
    for code in [keys::TAB, 4, keys::TAB, 3] {
        tap(&mut a, code, 0);
    }
    show(&a, 0, "step mode, euclid 3 of 16, rotation 1 (preview)");
    tap(&mut a, keys::ESC, 0);
    tap(&mut a, keys::ESC, 0);
    tap(&mut a, keys::ESC, 0);
    // A drum group with three voices.
    tap(&mut a, keys::F1 + 2, 0);
    tap(&mut a, keys::ENTER, 0);
    for _ in 0..3 {
        tap(&mut a, keys::F1, 0);
        tap(&mut a, keys::ENTER, 0);
    }
    tap(&mut a, keys::F1 + 6, 0);
    show(&a, 0, "loop list with a group, last voice muted");
    for _ in 0..3 {
        tap(&mut a, keys::UP, 0);
    }
    tap(&mut a, keys::CIRCUMFLEX, 0);
    tap(&mut a, keys::F1, 0);
    for code in [2, 6, 10, 14] {
        tap(&mut a, code, 0);
    }
    tap(&mut a, keys::DOWN, 0);
    for code in [2, 3, 4, 5, 6, 7, 8, 9] {
        tap(&mut a, code, 0);
    }
    tap(&mut a, keys::DOWN, 0);
    tap(&mut a, 17, 0);
    show(&a, 5_000_000_000, "group overview, On");
    tap(&mut a, keys::F1 + 8, 0);
    show(&a, 0, "group overview, voice drawer");
    tap(&mut a, keys::ESC, 0);
    tap(&mut a, keys::ESC, 0);
    tap(&mut a, keys::ESC, 0);
    tap(&mut a, keys::ESC, 0);
    tap(&mut a, keys::F1 + 3, 0);
    tap(&mut a, keys::F12, 0);
    show(&a, 0, "routing, instrument settings box");
    tap(&mut a, keys::ESC, 0);
    tap(&mut a, keys::ESC, 0);
    tap(&mut a, keys::F1 + 1, 0);
    show(&a, 0, "chain manager");
    tap(&mut a, keys::CIRCUMFLEX, 0);
    tap(&mut a, keys::F1, 0);
    show(&a, 0, "chain, add browser: pages");
    tap(&mut a, keys::ENTER, 0);
    show(&a, 0, "chain, add browser: patterns on main");
}
