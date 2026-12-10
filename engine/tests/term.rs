use seq_engine::screen::{Screen, BLACK, BLUE, BRIGHT, CYAN, GREEN, H, MARGIN, RED, W, WHITE, YELLOW};
use seq_engine::term::{real_size, Term};

fn frame(s: &mut Screen) -> Vec<u8> {
    let mut out = Vec::new();
    s.diff(&mut out);
    out
}

/// The viewer holds the engine's screen one column to the right, after a blank margin.
fn same(t: &Term, s: &Screen) {
    for y in 0..H {
        assert_eq!(t.cell(0, y).ch, ' ', "margin {y}");
        for x in 0..W {
            assert_eq!(t.cell(x + MARGIN, y), s.cell(x, y), "cell {x},{y}");
        }
    }
}

#[test]
fn rebuilds_the_engine_screen_even_when_split_at_any_byte() {
    let mut s = Screen::default();
    s.text(0, 0, " STEP EDITOR", BLACK, CYAN);
    s.text(27, 0, "PLAY 120.0 BPM", GREEN | BRIGHT, BLACK);
    s.text(10, 5, "         ", WHITE, GREEN);
    s.text(W - 10, H - 1, "Tab view", BLACK | BRIGHT, BLACK);
    s.text(W - 1, 12, "x", RED | BRIGHT, BLUE);
    let first = frame(&mut s);
    // Then only changes, as the engine sends them.
    s.text(10, 5, ".        ", WHITE, BLACK);
    s.text(0, H - 3, "reseeded vel", YELLOW, BLACK);
    let second = frame(&mut s);
    for split in [1, 2, 3, 5, 7, 64] {
        let mut t = Term::default();
        for chunk in first.chunks(split).chain(second.chunks(split)) {
            t.feed(chunk);
        }
        same(&t, &s);
    }
}

#[test]
fn a_9_7_inch_panel_on_a_14_inch_full_hd_screen() {
    // 1024 x 768 at 9.7": 197.1 x 147.8 mm. 1920 x 1080 at 14": 6.195 px per mm.
    assert_eq!(real_size((1024, 768), 9.7, (1920, 1080), 14.0), (1221, 916));
    // Same density on both sides: unchanged.
    assert_eq!(real_size((1024, 768), 9.7, (1024, 768), 9.7), (1024, 768));
}
