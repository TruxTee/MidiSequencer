//! Dev check: drives the UI with key codes and prints each screen as text.
//! Usage: cargo run --example screens
use seq_engine::keys::{self, KeyEvent, KeyKind};
use seq_engine::library::Library;
use seq_engine::screen::Screen;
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
    for y in 0..24 {
        println!("|{}|", s.row(y));
    }
}

fn main() {
    let seq = Sequencer::new(120_000, vec!["track1".into(), "track2".into()]);
    let mut a = App::new(State::new("track1"), seq, Library::load(&std::env::temp_dir().join("seq-screens")));
    show(&a, 0, "home");
    tap(&mut a, keys::F1, 0);
    show(&a, 0, "pattern manager");
    tap(&mut a, keys::F1 + 7, 0);
    show(&a, 0, "loop list");
    tap(&mut a, keys::CIRCUMFLEX, 0);
    for code in [2, 4, 6, 8, 16, 18] {
        tap(&mut a, code, 0);
    }
    tap(&mut a, keys::F1 + 1, 0);
    tap(&mut a, keys::END, 0);
    tap(&mut a, 3, 0);
    show(&a, 0, "step mode, pitch drawer open");
    tap(&mut a, keys::TAB, 0);
    show(&a, 5_000_000_000, "step mode 2x16, drawer closed");
}
