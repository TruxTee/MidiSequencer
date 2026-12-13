//! What survives a power cut: the project and the global presets, in one JSON file written
//! atomically. Milestone 1 files (one pattern of 4 tracks) are converted on load.

use crate::model::{Cell, Loop, Pattern, Project, Scale, ScaleKind, SlotRef};
use crate::presets::Presets;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub project: Project,
    pub presets: Presets,
}

impl State {
    pub fn new(instrument: &str) -> Self {
        State { project: Project::new(instrument), presets: Presets::default() }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum LoadOutcome {
    Loaded,
    /// A Milestone 1 file was converted; the original was kept at this path.
    Converted(PathBuf),
    Missing,
    /// The unreadable file was moved aside to this path.
    Corrupt(PathBuf),
}

/// Writes to a temp file, flushes it to disk, then renames it over the old file.
/// A power cut at any point leaves either the complete old file or the complete new one.
pub fn save_bytes(path: &Path, data: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    {
        let mut f = File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    // The rename itself must reach the disk too; Linux needs the directory synced for that.
    #[cfg(unix)]
    if let Some(dir) = path.parent() {
        File::open(dir)?.sync_all()?;
    }
    Ok(())
}

pub fn save_atomic(path: &Path, state: &State) -> io::Result<()> {
    save_bytes(path, &serde_json::to_vec(state).map_err(io::Error::other)?)
}

// Milestone 1 layout.
#[derive(Deserialize)]
struct OldStep {
    on: bool,
    note: u8,
    velocity: u8,
}
#[derive(Deserialize)]
struct OldTrack {
    steps: Vec<OldStep>,
}
#[derive(Deserialize)]
struct OldPattern {
    tracks: Vec<OldTrack>,
}
#[derive(Deserialize)]
struct OldState {
    pattern: OldPattern,
    bpm_milli: u32,
}

/// Each track becomes a 32-step loop routed to the instrument of the same position. Notes
/// become degrees of C chromatic, so they sound exactly as before.
fn convert(old: OldState, instruments: &[String]) -> State {
    let chromatic = Scale { root: 0, kind: ScaleKind::Chromatic };
    let mut pattern = Pattern::new("pat1", chromatic);
    pattern.length = 32;
    for (t, track) in old.pattern.tracks.iter().enumerate() {
        let dest = instruments.get(t).cloned().unwrap_or_default();
        let mut lp = Loop::new(&format!("track{}", t + 1), &dest);
        lp.length = 32;
        for (s, st) in track.steps.iter().enumerate() {
            let n = st.note as i16 - 60;
            lp.on.set(s, Cell::Lock(st.on as i16));
            lp.degree.set(s, Cell::Lock(n.rem_euclid(12) + 1));
            lp.octave.set(s, Cell::Lock(n.div_euclid(12)));
            lp.velocity.set(s, Cell::Lock(st.velocity as i16));
        }
        pattern.loops.push(lp);
    }
    let mut project = Project::with_pattern(pattern, chromatic);
    if let Some(s) = project.songs.at_mut(SlotRef::FIRST) {
        s.tempo_milli = old.bpm_milli;
    }
    State { project, presets: Presets::default() }
}

/// `instruments` are the routing names, used for a fresh project and for conversion.
pub fn load(path: &Path, instruments: &[String]) -> (State, LoadOutcome) {
    let first = instruments.first().map(String::as_str).unwrap_or("");
    let Ok(data) = fs::read(path) else {
        return (State::new(first), LoadOutcome::Missing);
    };
    if let Ok(mut s) = serde_json::from_slice::<State>(&data) {
        s.project.normalise();
        s.presets.normalise();
        return (s, LoadOutcome::Loaded);
    }
    if let Ok(old) = serde_json::from_slice::<OldState>(&data) {
        let keep = path.with_extension("m1.json");
        let _ = fs::copy(path, &keep);
        return (convert(old, instruments), LoadOutcome::Converted(keep));
    }
    let bad = path.with_extension("bad");
    let _ = fs::rename(path, &bad);
    (State::new(first), LoadOutcome::Corrupt(bad))
}

/// Decides when to save: shortly after the last edit, but never later than `max_wait`
/// after the first unsaved edit, so constant tweaking still gets saved.
pub struct Autosave {
    quiet_ns: u64,
    max_wait_ns: u64,
    first_dirty: Option<u64>,
    last_dirty: u64,
}

impl Autosave {
    pub fn new(quiet_ns: u64, max_wait_ns: u64) -> Self {
        Autosave { quiet_ns, max_wait_ns, first_dirty: None, last_dirty: 0 }
    }

    pub fn mark_dirty(&mut self, now_ns: u64) {
        self.first_dirty.get_or_insert(now_ns);
        self.last_dirty = now_ns;
    }

    pub fn due(&self, now_ns: u64) -> bool {
        match self.first_dirty {
            None => false,
            Some(first) => {
                now_ns.saturating_sub(self.last_dirty) >= self.quiet_ns
                    || now_ns.saturating_sub(first) >= self.max_wait_ns
            }
        }
    }

    pub fn saved(&mut self) {
        self.first_dirty = None;
    }
}
