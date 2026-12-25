//! The project as data: songs, chains, patterns, loops and their lanes, the rig, and the parts
//! that act on lanes (drivers, generators, note effects, matrices). Pure: no I/O, no timing.

mod arrange;
mod lane;
mod parts;
mod pattern;
mod scale;
mod timeline;

pub use arrange::*;
pub use lane::*;
pub use parts::*;
pub use pattern::*;
pub use scale::*;
pub use timeline::*;

use serde::{Deserialize, Serialize};

/// Steps a loop can hold, and the width of the editor's window. 32 later: the window pages.
pub const STEPS: usize = 16;
/// Clock ticks per step (24 PPQN, 16th-note steps).
pub const TICKS_PER_STEP: u64 = 6;
pub const NAME_MAX: usize = 12;
/// Loops per pattern, counting the voices of its groups.
pub const MAX_LOOPS: usize = 32;
pub const MAX_LANES: usize = 16;
pub const MAX_DRIVERS: usize = 8;
pub const MAX_GENERATORS: usize = 8;
pub const MAX_EFFECTS: usize = 8;
/// Chain tracks that play at once.
pub const MAX_TRACKS: usize = 8;
pub const MAX_HITS: i16 = 8;
pub const MAX_GATE_TICKS: i16 = 192;
pub const SWING_MIN: u8 = 50;
pub const SWING_MAX: u8 = 75;
/// Tempo in thousandths of a BPM.
pub const TEMPO_MIN: u32 = 20_000;
pub const TEMPO_MAX: u32 = 300_000;
pub const DEFAULT_TEMPO: u32 = 120_000;
pub const DEFAULT_GRID: u8 = 16;
/// Song drivers sd1..sd8.
pub const SONG_DRIVERS: usize = 8;
/// Inputs and outputs of the pattern matrix (pin/pout) and the song matrix (in/out).
pub const PATTERN_BUSES: usize = 4;
pub const SONG_BUSES: usize = 8;

/// Hidden identity of a song, chain or pattern, unique within its kind in a project. 0 is none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Id(pub u32);

impl Id {
    pub const NONE: Id = Id(0);
}

/// Small deterministic random numbers: same input, same output.
pub fn hash32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

/// Keeps a name within NAME_MAX characters.
pub fn clip_name(s: &str) -> String {
    s.trim().chars().take(NAME_MAX).collect()
}

/// "bass" -> "bass2", "bass2" -> "bass3"; stays within NAME_MAX by cutting the stem.
pub fn next_name(name: &str) -> String {
    let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let n: u32 = name[stem.len()..].parse().unwrap_or(1) + 1;
    let num = n.to_string();
    let keep = NAME_MAX.saturating_sub(num.len());
    format!("{}{}", stem.chars().take(keep).collect::<String>(), num)
}

pub const NOTE_NAMES: [&str; 12] = ["c", "c#", "d", "d#", "e", "f", "f#", "g", "g#", "a", "a#", "b"];

/// Note name with C3 = 60, e.g. 62 -> "d3".
pub fn note_name(n: i32) -> String {
    format!("{}{}", NOTE_NAMES[n.rem_euclid(12) as usize], n.div_euclid(12) - 2)
}

/// Parses "d2", "c#3", "eb-1" (C3 = 60) or a plain MIDI number.
pub fn parse_note(s: &str) -> Option<i32> {
    let s = s.trim().to_lowercase();
    if let Ok(n) = s.parse::<i32>() {
        return (0..=127).contains(&n).then_some(n);
    }
    let mut chars = s.chars();
    let pc = match chars.next()? {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let rest: String = chars.collect();
    let (pc, oct) = match rest.strip_prefix('#') {
        Some(o) => (pc + 1, o),
        None => match rest.strip_prefix('b') {
            Some(o) if !o.is_empty() => (pc - 1, o),
            _ => (pc, rest.as_str()),
        },
    };
    let oct: i32 = oct.parse().ok()?;
    let n = (oct + 2) * 12 + pc;
    (0..=127).contains(&n).then_some(n)
}
