//! Scales: the built-in twelve-tone scales, Scala tunings, and how a degree becomes a pitch.

use super::NOTE_NAMES;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScaleKind {
    Major,
    Minor,
    Dorian,
    MajorPentatonic,
    MinorPentatonic,
    Chromatic,
}

impl ScaleKind {
    pub const ALL: [ScaleKind; 6] = [
        ScaleKind::Major,
        ScaleKind::Minor,
        ScaleKind::Dorian,
        ScaleKind::MajorPentatonic,
        ScaleKind::MinorPentatonic,
        ScaleKind::Chromatic,
    ];

    pub fn intervals(self) -> &'static [u8] {
        match self {
            ScaleKind::Major => &[0, 2, 4, 5, 7, 9, 11],
            ScaleKind::Minor => &[0, 2, 3, 5, 7, 8, 10],
            ScaleKind::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            ScaleKind::MajorPentatonic => &[0, 2, 4, 7, 9],
            ScaleKind::MinorPentatonic => &[0, 3, 5, 7, 10],
            ScaleKind::Chromatic => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ScaleKind::Major => "major",
            ScaleKind::Minor => "minor",
            ScaleKind::Dorian => "dorian",
            ScaleKind::MajorPentatonic => "maj pent",
            ScaleKind::MinorPentatonic => "min pent",
            ScaleKind::Chromatic => "chromatic",
        }
    }
}

/// A twelve-tone scale on a root.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scale {
    /// Pitch class of the root, 0 = C.
    pub root: u8,
    pub kind: ScaleKind,
}

impl Scale {
    pub const C_MAJOR: Scale = Scale { root: 0, kind: ScaleKind::Major };

    pub fn degree_count(&self) -> usize {
        self.kind.intervals().len()
    }

    /// MIDI note of a degree (1-based) in an octave. Octave 0 starts at the root above C3 (60).
    pub fn note(&self, degree: i16, octave: i16) -> i32 {
        let iv = self.kind.intervals();
        let d = (degree as i32 - 1).clamp(0, iv.len() as i32 - 1) as usize;
        60 + self.root as i32 % 12 + iv[d] as i32 + 12 * octave as i32
    }

    pub fn contains(&self, note: i32) -> bool {
        let pc = (note - self.root as i32).rem_euclid(12) as u8;
        self.kind.intervals().contains(&pc)
    }

    /// Nearest note of this scale; on a tie the lower one wins.
    pub fn snap(&self, note: i32) -> i32 {
        for dist in 0..=6 {
            if self.contains(note - dist) {
                return note - dist;
            }
            if self.contains(note + dist) {
                return note + dist;
            }
        }
        note
    }

    pub fn label(&self) -> String {
        format!("{} {}", NOTE_NAMES[self.root as usize % 12], self.kind.name())
    }
}

/// A Scala tuning (.scl): the pitches of degrees 2.. in cents above degree 1; the last entry
/// is the period the octave lane moves by. Degrees are unrestricted: a 128-tone list without
/// repeat plays complete.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tuning {
    pub name: String,
    pub cents: Vec<f64>,
}

/// At most this many pitches are read from a file.
const SCL_MAX: usize = 1024;

impl Tuning {
    /// Reads the Scala format: `!` comment lines, a description, the count, then one pitch per
    /// line as cents (with a dot) or a ratio (`3/2`, `2`).
    pub fn parse_scl(name: &str, text: &str) -> Result<Tuning, String> {
        let mut lines = text.lines().map(str::trim).filter(|l| !l.starts_with('!'));
        lines.next().ok_or("empty file")?;
        let count: usize = lines.next().ok_or("no count")?.split_whitespace().next().unwrap_or("").parse().map_err(|_| "bad count")?;
        if count == 0 || count > SCL_MAX {
            return Err(format!("count must be 1..{SCL_MAX}"));
        }
        let mut cents = Vec::with_capacity(count);
        for line in lines.take(count) {
            let word = line.split_whitespace().next().ok_or("empty pitch line")?;
            let c = if word.contains('.') {
                word.parse::<f64>().map_err(|_| format!("bad cents: {word}"))?
            } else {
                let (n, d) = word.split_once('/').unwrap_or((word, "1"));
                let (n, d): (f64, f64) = (n.parse().map_err(|_| format!("bad ratio: {word}"))?, d.parse().map_err(|_| format!("bad ratio: {word}"))?);
                if n <= 0.0 || d <= 0.0 {
                    return Err(format!("bad ratio: {word}"));
                }
                1200.0 * (n / d).log2()
            };
            cents.push(c);
        }
        if cents.len() != count {
            return Err("fewer pitches than the count".into());
        }
        Ok(Tuning { name: name.into(), cents })
    }

    pub fn degree_count(&self) -> usize {
        self.cents.len()
    }

    /// Cents above degree 1 of a 0-based degree counted across periods.
    pub fn cents_of(&self, degree: i32) -> f64 {
        let n = self.cents.len().max(1) as i32;
        let period = self.cents.last().copied().unwrap_or(1200.0);
        let d = degree.rem_euclid(n);
        let base = if d == 0 { 0.0 } else { self.cents[d as usize - 1] };
        base + period * degree.div_euclid(n) as f64
    }
}

/// What a song plays in: a built-in scale, or a Scala tuning from the project's copies with the
/// frequency of its degree 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SongScale {
    Builtin(Scale),
    Scala { tuning: String, root_millihz: u32 },
}

/// A pitch as MIDI note plus the remaining offset in cents (for pitch-bend tuning).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pitch {
    pub note: i32,
    pub cents: f32,
}

impl SongScale {
    pub fn label(&self) -> String {
        match self {
            SongScale::Builtin(s) => s.label(),
            SongScale::Scala { tuning, root_millihz } => format!("{tuning} @{:.1}hz", *root_millihz as f64 / 1000.0),
        }
    }

    /// Degrees per period: the home scale's size for built-in scales, the tuning's for Scala.
    pub fn degrees(&self, home: &Scale, tunings: &[Tuning]) -> usize {
        match self {
            SongScale::Builtin(_) => home.degree_count(),
            SongScale::Scala { tuning, .. } => tunings.iter().find(|t| &t.name == tuning).map_or(home.degree_count(), |t| t.degree_count().max(1)),
        }
    }

    /// The pitch of a 0-based degree counted across octaves. Built-in: the degree's note in the
    /// pattern's home scale, snapped to the playing scale. Scala: the tuning's frequency.
    pub fn pitch(&self, home: &Scale, tunings: &[Tuning], degree: i32) -> Pitch {
        match self {
            SongScale::Builtin(playing) => {
                let n = home.degree_count() as i32;
                let note = playing.snap(home.note((degree.rem_euclid(n) + 1) as i16, degree.div_euclid(n) as i16));
                Pitch { note, cents: 0.0 }
            }
            SongScale::Scala { tuning, root_millihz } => {
                let Some(t) = tunings.iter().find(|t| &t.name == tuning) else {
                    return Pitch { note: 60 + degree, cents: 0.0 };
                };
                let hz = *root_millihz as f64 / 1000.0 * (t.cents_of(degree) / 1200.0).exp2();
                let midi = 69.0 + 12.0 * (hz.max(1e-3) / 440.0).log2();
                let note = midi.round();
                Pitch { note: note as i32, cents: ((midi - note) * 100.0) as f32 }
            }
        }
    }
}
