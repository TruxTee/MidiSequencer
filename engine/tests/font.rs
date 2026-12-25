//! The Pi console font (pi/seq-terminus24x12.psf) against what the screen draws.

use seq_engine::psf::Font;
use seq_engine::screen::{shown, EXTRA};

const FONT: &[u8] = include_bytes!("../../pi/seq-terminus24x12.psf");

#[test]
fn the_console_font_holds_every_character_the_screen_may_show() {
    let f = Font::parse(FONT).expect("PSF2 with a unicode table");
    assert_eq!((f.width, f.height), (12, 24));
    let missing: String = (' '..='~').chain(EXTRA.chars()).filter(|c| shown(*c) && !f.has(*c)).collect();
    assert_eq!(missing, "");
}

#[test]
fn bars_fill_the_cell_from_the_bottom() {
    let f = Font::parse(FONT).unwrap();
    let lit_rows = |c: char| (0..24).filter(|&y| (0..12).any(|x| f.lit(c, x, y))).collect::<Vec<_>>();
    assert_eq!(lit_rows('▁'), (21..24).collect::<Vec<_>>());
    assert_eq!(lit_rows('▄'), (12..24).collect::<Vec<_>>());
    assert_eq!(lit_rows('█'), (0..24).collect::<Vec<_>>());
}
