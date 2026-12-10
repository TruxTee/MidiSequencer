//! Dev check: how long rendering and encoding a frame take (run on the target in release).
use seq_engine::keys::{self, KeyEvent, KeyKind};
use seq_engine::library::Library;
use seq_engine::screen::Screen;
use seq_engine::sequencer::Sequencer;
use seq_engine::state::State;
use seq_engine::ui::App;
use std::time::Instant;

fn main() {
    let seq = Sequencer::new(120_000, vec!["a".into()]);
    let mut a = App::new(State::new("a"), seq, Library::load(&std::env::temp_dir().join("seq-cost")));
    for code in [keys::F1, keys::F1 + 7, keys::CIRCUMFLEX] {
        a.key(KeyEvent { code, kind: KeyKind::Press }, 0, &mut |_, _| {});
    }
    let mut s = Screen::default();
    let mut out = Vec::new();
    let n = 200;
    let t = Instant::now();
    for _ in 0..n {
        a.render(0, &mut s);
    }
    let render = t.elapsed() / n;
    let t = Instant::now();
    for _ in 0..n {
        out.clear();
        s.force_full();
        s.diff(&mut out);
    }
    let full = t.elapsed() / n;
    let full_len = out.len();
    let t = Instant::now();
    for i in 0..n {
        out.clear();
        s.text(0, 5, if i % 2 == 0 { "X" } else { "." }, 7, 0);
        s.diff(&mut out);
    }
    let small = t.elapsed() / n;
    println!("render {render:?}  full diff {full:?} ({full_len} bytes)  small diff {small:?}");
}
