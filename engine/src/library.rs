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
    /// `pages` names each element's book page in the project it was stored from.
    Song { song: Song, chains: Vec<Chain>, patterns: Vec<Pattern>, tunings: Vec<Tuning>, #[serde(default)] pages: Pages },
    Chain { chain: Chain, patterns: Vec<Pattern>, #[serde(default)] pages: Pages },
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

    fn pages(p: &Project, songs: &[Id], chains: &[Chain], patterns: &[Pattern]) -> Pages {
        let name = |b: &Book, id: Id| b.page_of(id).and_then(|i| b.pages.get(i)).map_or(String::new(), |x| x.name.clone());
        Pages {
            songs: songs.iter().map(|s| name(&p.song_book, *s)).collect(),
            chains: chains.iter().map(|c| name(&p.chain_book, c.id)).collect(),
            patterns: patterns.iter().map(|x| name(&p.pattern_book, x.id)).collect(),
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
        let chains = dedup_by_id(chains);
        let pages = Template::pages(p, &[id], &chains, &patterns);
        Some(Template::Song { song, chains, patterns, tunings, pages })
    }

    pub fn chain(p: &Project, id: Id) -> Option<Template> {
        let chain = p.chains.get(id)?.clone();
        let patterns = patterns_of(p, std::slice::from_ref(&chain));
        let pages = Template::pages(p, &[], std::slice::from_ref(&chain), &patterns);
        Some(Template::Chain { chain, patterns, pages })
    }

    pub fn pattern(p: &Project, id: Id) -> Option<Template> {
        Some(Template::Pattern(p.patterns.get(id)?.clone()))
    }
}

/// Page names of a template's elements, in the order of its lists (songs: the song itself).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pages {
    pub songs: Vec<String>,
    pub chains: Vec<String>,
    pub patterns: Vec<String>,
}

/// Where an import puts its elements: a folder of its own, pages named as in the source.
struct Dest<'a> {
    folder: &'a str,
    pages: &'a [String],
}

impl Dest<'_> {
    fn put(&self, book: &mut Book, k: usize, id: Id) {
        let name = self.pages.get(k).filter(|n| !n.is_empty()).map_or("main", |n| n.as_str());
        let i = match book.pages.iter().position(|x| x.folder == self.folder && x.name == name) {
            Some(i) => i,
            None => {
                book.pages.push(Page { folder: self.folder.to_string(), ..Page::new(name) });
                book.pages.len() - 1
            }
        };
        book.put(i, id);
    }
}

/// The folder for an import named `name`: the name, or "name 2", "name 3" once taken.
fn free_folder(p: &Project, name: &str) -> String {
    let taken = |f: &str| [&p.song_book, &p.chain_book, &p.pattern_book].iter().any(|b| b.pages.iter().any(|x| x.folder == f));
    let mut f = name.to_string();
    for n in 2..1000 {
        if !taken(&f) {
            break;
        }
        f = format!("{name} {n}");
    }
    f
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
fn import_patterns(p: &mut Project, patterns: Vec<Pattern>, to: &Dest) -> Vec<(Id, Id)> {
    let mut map = Vec::new();
    for (k, mut pat) in patterns.into_iter().enumerate() {
        let old = pat.id;
        pat.name = p.patterns.free_name(&pat.name);
        let new = p.patterns.add(pat);
        to.put(&mut p.pattern_book, k, new);
        map.push((old, new));
    }
    map
}

fn import_chain(p: &mut Project, mut chain: Chain, pmap: &[(Id, Id)], to: &Dest, k: usize) -> Id {
    for b in chain.blocks.iter_mut() {
        b.pattern = pmap.iter().find(|(o, _)| *o == b.pattern).map_or(Id::NONE, |(_, n)| *n);
    }
    chain.blocks.retain(|b| b.pattern != Id::NONE);
    chain.name = p.chains.free_name(&chain.name);
    let id = p.chains.add(chain);
    to.put(&mut p.chain_book, k, id);
    id
}

/// Copies a song, chain or pattern template named `name` into the project. A pattern goes on
/// the main page; a song or chain brings its children, all under a folder of their own
/// ("demo/drums", a second import "demo 2/drums"). Returns the new element's kind and ID;
/// other templates return None (see `use_in`).
pub fn import(p: &mut Project, t: Template, name: &str) -> Option<(Kind, Id)> {
    let folder = free_folder(p, name);
    match t {
        Template::Pattern(mut pat) => {
            pat.name = p.patterns.free_name(&pat.name);
            let id = p.patterns.add(pat);
            p.pattern_book.put(0, id);
            Some((Kind::Pattern, id))
        }
        Template::Chain { chain, patterns, pages } => {
            let pmap = import_patterns(p, patterns, &Dest { folder: &folder, pages: &pages.patterns });
            Some((Kind::Chain, import_chain(p, chain, &pmap, &Dest { folder: &folder, pages: &pages.chains }, 0)))
        }
        Template::Song { mut song, chains, patterns, tunings, pages } => {
            for t in tunings {
                if !p.tunings.iter().any(|x| x.name == t.name) {
                    p.tunings.push(t);
                }
            }
            let pmap = import_patterns(p, patterns, &Dest { folder: &folder, pages: &pages.patterns });
            let to = Dest { folder: &folder, pages: &pages.chains };
            let cmap: Vec<(Id, Id)> = chains.into_iter().enumerate().map(|(k, c)| (c.id, import_chain(p, c, &pmap, &to, k))).collect();
            song.chains = song.chains.iter().filter_map(|c| cmap.iter().find(|(o, _)| o == c).map(|(_, n)| *n)).collect();
            song.name = p.songs.free_name(&song.name);
            let id = p.songs.add(song);
            Dest { folder: &folder, pages: &pages.songs }.put(&mut p.song_book, 0, id);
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
