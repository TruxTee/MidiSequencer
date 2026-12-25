//! What survives a power cut: one JSON file per project under `<root>/projects`, written
//! atomically, and the name of the project open last.

use crate::model::{clip_name, Project};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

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

/// A project name that is also a safe file name: letters, digits, space, `-` and `_`.
pub fn clean_name(s: &str) -> String {
    let kept: String = s.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_')).collect();
    clip_name(kept.trim())
}

/// The data folder: projects, the library, the import folder.
pub struct Store {
    root: PathBuf,
}

#[derive(Debug, PartialEq)]
pub enum Loaded {
    Ok(Box<Project>),
    Missing,
    /// The unreadable file was moved aside to this path.
    Corrupt(PathBuf),
}

impl Store {
    pub fn new(root: &Path) -> Store {
        let _ = fs::create_dir_all(root.join("projects"));
        Store { root: root.to_path_buf() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join("projects").join(format!("{}.json", clean_name(name)))
    }

    /// Project names, sorted.
    pub fn projects(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.root.join("projects"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(String::from))
            .collect();
        names.sort();
        names
    }

    pub fn exists(&self, name: &str) -> bool {
        self.path(name).exists()
    }

    pub fn load(&self, name: &str) -> Loaded {
        let path = self.path(name);
        let Ok(data) = fs::read(&path) else { return Loaded::Missing };
        match serde_json::from_slice::<Project>(&data) {
            Ok(mut p) => {
                p.name = clean_name(name);
                Loaded::Ok(Box::new(p))
            }
            Err(_) => {
                let bad = path.with_extension("bad");
                let _ = fs::rename(&path, &bad);
                Loaded::Corrupt(bad)
            }
        }
    }

    /// The file a project saves to and its bytes, so the caller can write it off the UI thread.
    pub fn encode(&self, p: &Project) -> io::Result<(PathBuf, Vec<u8>)> {
        Ok((self.path(&p.name), serde_json::to_vec(p).map_err(io::Error::other)?))
    }

    pub fn save(&self, p: &Project) -> io::Result<()> {
        let (path, data) = self.encode(p)?;
        save_bytes(&path, &data)
    }

    pub fn delete(&self, name: &str) -> io::Result<()> {
        fs::remove_file(self.path(name))
    }

    pub fn last(&self) -> Option<String> {
        let s = fs::read_to_string(self.root.join("last")).ok()?;
        let s = s.trim();
        self.exists(s).then(|| s.to_string())
    }

    pub fn set_last(&self, name: &str) -> io::Result<()> {
        save_bytes(&self.root.join("last"), clean_name(name).as_bytes())
    }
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
                now_ns.saturating_sub(self.last_dirty) >= self.quiet_ns || now_ns.saturating_sub(first) >= self.max_wait_ns
            }
        }
    }

    pub fn saved(&mut self) {
        self.first_dirty = None;
    }
}
