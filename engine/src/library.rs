//! The library: one system-wide shelf of templates (songs, chains, patterns, loops, groups,
//! rigs, preset sets), one JSON file each under `<root>/library`. Nothing in a project points
//! into it: storing copies an element out, using copies it in under new IDs and free names.
//! Scala files dropped into `<root>/import` are offered as tunings.

use crate::model::*;
use crate::presets::Presets;
use crate::store::{clean_name, save_bytes};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// A song or chain carries the chains and patterns it uses, a song also its Scala tuning.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Template {
    Song { song: Song, chains: Vec<Chain>, patterns: Vec<Pattern>, tunings: Vec<Tuning> },
    Chain { chain: Chain, patterns: Vec<Pattern> },
    Pattern(Pattern),
    Loop(Loop),
    Group(Group),
    Rig(Vec<Instrument>),
    Presets(Presets),
}

/// The shelves of the library, in the order they are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shelf {
    Song,
    Chain,
    Pattern,
    Loop,
    Group,
    Rig,
    Presets,
}

impl Shelf {
    pub fn name(self) -> &'static str {
        match self {
            Shelf::Song => "song",
            Shelf::Chain => "chain",
            Shelf::Pattern => "pattern",
            Shelf::Loop => "loop",
            Shelf::Group => "group",
            Shelf::Rig => "rig",
            Shelf::Presets => "presets",
        }
    }
}

impl Template {
    pub fn shelf(&self) -> Shelf {
        match self {
            Template::Song { .. } => Shelf::Song,
            Template::Chain { .. } => Shelf::Chain,
            Template::Pattern(_) => Shelf::Pattern,
            Template::Loop(_) => Shelf::Loop,
            Template::Group(_) => Shelf::Group,
            Template::Rig(_) => Shelf::Rig,
            Template::Presets(_) => Shelf::Presets,
        }
    }

    pub fn song(p: &Project, id: Id) -> Option<Template> {
        let song = p.songs.get(id)?.clone();
        let chains: Vec<Chain> = song.chains.iter().filter_map(|c| p.chains.get(*c)).cloned().collect();
        let patterns = patterns_of(p, &chains);
        let tunings = match &song.scale {
            SongScale::Scala { tuning, .. } => p.tunings.iter().filter(|t| &t.name == tuning).cloned().collect(),
            SongScale::Builtin(_) => Vec::new(),
        };
        Some(Template::Song { song, chains: dedup_by_id(chains), patterns, tunings })
    }

    pub fn chain(p: &Project, id: Id) -> Option<Template> {
        let chain = p.chains.get(id)?.clone();
        let patterns = patterns_of(p, std::slice::from_ref(&chain));
        Some(Template::Chain { chain, patterns })
    }

    pub fn pattern(p: &Project, id: Id) -> Option<Template> {
        Some(Template::Pattern(p.patterns.get(id)?.clone()))
    }
}

fn dedup_by_id(mut v: Vec<Chain>) -> Vec<Chain> {
    let mut seen = Vec::new();
    v.retain(|c| {
        let new = !seen.contains(&c.id);
        seen.push(c.id);
        new
    });
    v
}

fn patterns_of(p: &Project, chains: &[Chain]) -> Vec<Pattern> {
    let mut ids: Vec<Id> = chains.iter().flat_map(|c| c.blocks.iter().map(|b| b.pattern)).collect();
    ids.sort_by_key(|i| i.0);
    ids.dedup();
    ids.iter().filter_map(|i| p.patterns.get(*i)).cloned().collect()
}

/// Copies a template's patterns in; returns (old ID, new ID) pairs.
fn import_patterns(p: &mut Project, patterns: Vec<Pattern>, page: usize) -> Vec<(Id, Id)> {
    let mut map = Vec::new();
    for mut pat in patterns {
        let old = pat.id;
        pat.name = p.patterns.free_name(&pat.name);
        let new = p.patterns.add(pat);
        p.pattern_book.put(page, new);
        map.push((old, new));
    }
    map
}

fn import_chain(p: &mut Project, mut chain: Chain, pmap: &[(Id, Id)], page: usize) -> Id {
    for b in chain.blocks.iter_mut() {
        b.pattern = pmap.iter().find(|(o, _)| *o == b.pattern).map_or(Id::NONE, |(_, n)| *n);
    }
    chain.blocks.retain(|b| b.pattern != Id::NONE);
    chain.name = p.chains.free_name(&chain.name);
    let id = p.chains.add(chain);
    p.chain_book.put(page, id);
    id
}

/// Copies a song, chain or pattern template into the project, on page `page` of each book.
/// Returns the new element's kind and ID; other templates return None (see `use_in`).
pub fn import(p: &mut Project, t: Template, page: usize) -> Option<(Kind, Id)> {
    match t {
        Template::Pattern(mut pat) => {
            pat.name = p.patterns.free_name(&pat.name);
            let id = p.patterns.add(pat);
            p.pattern_book.put(page, id);
            Some((Kind::Pattern, id))
        }
        Template::Chain { chain, patterns } => {
            let pmap = import_patterns(p, patterns, page);
            Some((Kind::Chain, import_chain(p, chain, &pmap, page)))
        }
        Template::Song { mut song, chains, patterns, tunings } => {
            for t in tunings {
                if !p.tunings.iter().any(|x| x.name == t.name) {
                    p.tunings.push(t);
                }
            }
            let pmap = import_patterns(p, patterns, page);
            let cmap: Vec<(Id, Id)> = chains.into_iter().map(|c| (c.id, import_chain(p, c, &pmap, page))).collect();
            song.chains = song.chains.iter().filter_map(|c| cmap.iter().find(|(o, _)| o == c).map(|(_, n)| *n)).collect();
            song.name = p.songs.free_name(&song.name);
            let id = p.songs.add(song);
            p.song_book.put(page, id);
            Some((Kind::Song, id))
        }
        _ => None,
    }
}

/// A library entry: its file and what it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub template: Template,
}

pub struct Library {
    dir: PathBuf,
    pub entries: Vec<Entry>,
}

impl Library {
    /// Reads every template in `<root>/library`; unreadable files are skipped and listed.
    pub fn load(root: &Path) -> (Library, Vec<String>) {
        let dir = root.join("library");
        let _ = fs::create_dir_all(&dir);
        let mut entries = Vec::new();
        let mut bad = Vec::new();
        let mut files: Vec<PathBuf> = fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        files.sort();
        for f in files {
            let Some(stem) = f.file_stem().and_then(|s| s.to_str()) else { continue };
            if f.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Some((_, name)) = stem.split_once('-') else { continue };
            match fs::read(&f).ok().and_then(|d| serde_json::from_slice::<Template>(&d).ok()) {
                Some(template) => entries.push(Entry { name: name.to_string(), template }),
                None => bad.push(stem.to_string()),
            }
        }
        (Library { dir, entries }, bad)
    }

    fn path(&self, shelf: Shelf, name: &str) -> PathBuf {
        self.dir.join(format!("{}-{}.json", shelf.name(), clean_name(name)))
    }

    /// Entries on one shelf, in name order.
    pub fn shelf(&self, shelf: Shelf) -> impl Iterator<Item = (usize, &Entry)> {
        self.entries.iter().enumerate().filter(move |(_, e)| e.template.shelf() == shelf)
    }

    pub fn find(&self, shelf: Shelf, name: &str) -> Option<&Template> {
        self.shelf(shelf).find(|(_, e)| e.name == name).map(|(_, e)| &e.template)
    }

    /// Stores a template under `name`, replacing one of the same shelf and name.
    pub fn store(&mut self, name: &str, template: Template) -> io::Result<()> {
        let name = clean_name(name);
        let shelf = template.shelf();
        save_bytes(&self.path(shelf, &name), &serde_json::to_vec(&template).map_err(io::Error::other)?)?;
        self.entries.retain(|e| !(e.name == name && e.template.shelf() == shelf));
        self.entries.push(Entry { name, template });
        self.entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(())
    }

    pub fn remove(&mut self, i: usize) -> io::Result<()> {
        let Some(e) = self.entries.get(i) else { return Ok(()) };
        fs::remove_file(self.path(e.template.shelf(), &e.name))?;
        self.entries.remove(i);
        Ok(())
    }
}

/// Scala files in `<root>/import`: name and the parsed tuning or why it failed.
pub fn scala_files(root: &Path) -> Vec<(String, Result<Tuning, String>)> {
    let dir = root.join("import");
    let _ = fs::create_dir_all(&dir);
    let mut out: Vec<(String, Result<Tuning, String>)> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|f| f.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("scl")))
        .filter_map(|f| {
            let name = clean_name(f.file_stem()?.to_str()?);
            let text = fs::read_to_string(&f).map_err(|e| e.to_string());
            Some((name.clone(), text.and_then(|t| Tuning::parse_scl(&name, &t))))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}
