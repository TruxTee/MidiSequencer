//! The global library: templates copied out of a project and back in. A chain template carries
//! the pages its patterns sit on, a song template the pages of its chains and their patterns.
//! Opening one adds those pages to the project's books, so slots keep their positions; the
//! opened elements get new IDs and their references follow.

use crate::model::{assign_slot_ids, Book, Chain, Element, Id, Instrument, Kind, Page, Pattern, Project, SlotRef, Song};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Template {
    Pattern(Pattern),
    Chain { chain: Chain, patterns: Vec<Page<Pattern>> },
    Song { song: Song, chains: Vec<Page<Chain>>, patterns: Vec<Page<Pattern>> },
    /// A project's whole instrument list.
    Rig { name: String, instruments: Vec<Instrument> },
}

impl Template {
    /// The slot kind it opens into; a rig goes to the routing screen instead.
    pub fn kind(&self) -> Option<Kind> {
        match self {
            Template::Pattern(_) => Some(Kind::Pattern),
            Template::Chain { .. } => Some(Kind::Chain),
            Template::Song { .. } => Some(Kind::Song),
            Template::Rig { .. } => None,
        }
    }

    pub fn label(&self) -> &'static str {
        self.kind().map_or("rig", Kind::name)
    }

    pub fn name(&self) -> &str {
        match self {
            Template::Pattern(p) => &p.name,
            Template::Chain { chain, .. } => &chain.name,
            Template::Song { song, .. } => &song.name,
            Template::Rig { name, .. } => name,
        }
    }
}

/// Copies the pages the elements `ids` sit on, keeping only those elements in their slots.
fn take_pages<T: Element + Clone>(book: &Book<T>, ids: impl Iterator<Item = Id>) -> Vec<Page<T>> {
    let mut order: Vec<u16> = Vec::new();
    let mut pages: Vec<Page<T>> = Vec::new();
    for id in ids {
        let (Some(r), Some(v)) = (book.find(id), book.get(id)) else { continue };
        let i = match order.iter().position(|p| *p == r.page) {
            Some(i) => i,
            None => {
                order.push(r.page);
                pages.push(Page::new(book.pages.get(r.page as usize).map_or("", |pg| pg.name.as_str())));
                pages.len() - 1
            }
        };
        pages[i].slots[r.slot as usize] = Some(v.clone());
    }
    pages
}

/// The element with `id` on template pages.
fn find_in<T: Element>(pages: &[Page<T>], id: Id) -> Option<&T> {
    pages.iter().flat_map(|p| p.slots.iter().flatten()).find(|v| v.id() == id)
}

pub fn chain_template(chain: &Chain, patterns: &Book<Pattern>) -> Template {
    let patterns = take_pages(patterns, chain.patterns());
    Template::Chain { chain: chain.clone(), patterns }
}

pub fn song_template(song: &Song, chains: &Book<Chain>, patterns: &Book<Pattern>) -> Template {
    let chain_pages = take_pages(chains, song.entries.iter().copied());
    let used = chain_pages.iter().flat_map(|p| p.slots.iter().flatten()).flat_map(|c| c.patterns()).collect::<Vec<_>>();
    let pattern_pages = take_pages(patterns, used.into_iter());
    Template::Song { song: song.clone(), chains: chain_pages, patterns: pattern_pages }
}

/// The template of the element in a slot, or None if the slot is empty.
pub fn extract(project: &Project, kind: Kind, r: SlotRef) -> Option<Template> {
    Some(match kind {
        Kind::Pattern => Template::Pattern(project.patterns.at(r)?.clone()),
        Kind::Chain => chain_template(project.chains.at(r)?, &project.patterns),
        Kind::Song => song_template(project.songs.at(r)?, &project.chains, &project.patterns),
    })
}

/// Gives the template's elements IDs not used in `book` yet; returns old and new ID pairs.
fn renumber<T: Element>(book: &Book<T>, pages: &mut [Page<T>]) -> Vec<(Id, Id)> {
    let mut next = book.next_id().0;
    let mut map = Vec::new();
    for v in pages.iter_mut().flat_map(|p| p.slots.iter_mut().flatten()) {
        map.push((v.id(), Id(next)));
        v.set_id(Id(next));
        next += 1;
    }
    map
}

fn remap(id: &mut Id, map: &[(Id, Id)]) {
    if let Some((_, new)) = map.iter().find(|(old, _)| old == id) {
        *id = *new;
    }
}

fn remap_chain(c: &mut Chain, map: &[(Id, Id)]) {
    for b in &mut c.blocks {
        remap(&mut b.pattern, map);
    }
}

/// The folder an import's pages go into: the element's name, counted up while taken.
fn folder_for(project: &Project, name: &str) -> String {
    let taken = |f: &str| {
        project.patterns.pages.iter().any(|p| p.folder == f) || project.chains.pages.iter().any(|p| p.folder == f)
    };
    let mut f = name.to_string();
    let mut n = 1;
    while taken(&f) {
        n += 1;
        f = format!("{name} {n}");
    }
    f
}

fn into_folder<T>(pages: &mut [Page<T>], folder: &str) {
    for p in pages {
        p.folder = folder.into();
    }
}

/// Puts a template into slot `r` of its kind's book. Children arrive as new pages with new
/// IDs, in a folder named after the template. A rig replaces the project's instrument list.
pub fn import(project: &mut Project, t: Template, r: SlotRef) {
    let folder = folder_for(project, t.name());
    match t {
        Template::Rig { instruments, .. } => project.instruments = instruments,
        Template::Pattern(p) => {
            project.patterns.insert(r, p);
        }
        Template::Chain { mut chain, mut patterns } => {
            let map = renumber(&project.patterns, &mut patterns);
            remap_chain(&mut chain, &map);
            into_folder(&mut patterns, &folder);
            project.patterns.pages.extend(patterns);
            project.chains.insert(r, chain);
        }
        Template::Song { mut song, mut chains, mut patterns } => {
            let pmap = renumber(&project.patterns, &mut patterns);
            for c in chains.iter_mut().flat_map(|p| p.slots.iter_mut().flatten()) {
                remap_chain(c, &pmap);
            }
            let cmap = renumber(&project.chains, &mut chains);
            for e in &mut song.entries {
                remap(e, &cmap);
            }
            into_folder(&mut patterns, &folder);
            into_folder(&mut chains, &folder);
            project.patterns.pages.extend(patterns);
            project.chains.pages.extend(chains);
            project.songs.insert(r, song);
        }
    }
    // Templates stored by older versions get the same repairs as an older project file.
    project.normalise();
}

/// One row of the library page's tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub depth: usize,
    pub label: String,
    /// What opening this row brings in; None for rows of another kind.
    pub pick: Option<Pick>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Whole(usize),
    /// A chain inside a song template.
    Chain { item: usize, id: Id },
    /// A pattern inside a chain or song template.
    Pattern { item: usize, id: Id },
}

pub struct Library {
    dir: PathBuf,
    pub items: Vec<Template>,
}

fn file_name(t: &Template) -> String {
    let safe: String = t.name().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    format!("{}-{}.json", t.label(), safe)
}

impl Library {
    /// Reads every template in `dir`; unreadable files are skipped.
    pub fn load(dir: &Path) -> Library {
        let mut items = Vec::new();
        if let Ok(rd) = std::fs::read_dir(dir) {
            let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
            paths.sort();
            for p in paths {
                if let Some(mut t) = std::fs::read(&p).ok().and_then(|d| serde_json::from_slice::<Template>(&d).ok()) {
                    // Templates from before IDs: their children take the IDs of their slots.
                    match &mut t {
                        Template::Chain { patterns, .. } => assign_slot_ids(patterns),
                        Template::Song { chains, patterns, .. } => {
                            assign_slot_ids(chains);
                            assign_slot_ids(patterns);
                        }
                        Template::Pattern(_) | Template::Rig { .. } => {}
                    }
                    items.push(t);
                }
            }
        }
        Library { dir: dir.into(), items }
    }

    /// Adds or replaces (same kind and name) a template. Returns the file to write and its
    /// bytes; the caller writes it off the timing thread.
    pub fn store(&mut self, t: Template) -> (PathBuf, Vec<u8>) {
        let path = self.dir.join(file_name(&t));
        let data = serde_json::to_vec(&t).unwrap_or_default();
        match self.items.iter().position(|i| i.label() == t.label() && i.name() == t.name()) {
            Some(i) => self.items[i] = t,
            None => self.items.push(t),
        }
        (path, data)
    }

    /// The tree as shown on the library page; rows of `kind` can be opened.
    pub fn rows(&self, kind: Kind) -> Vec<Row> {
        let mut rows = Vec::new();
        let mine = |k: Kind| k == kind;
        for (item, t) in self.items.iter().enumerate() {
            let Some(k) = t.kind() else { continue };
            rows.push(Row {
                depth: 0,
                label: format!("{} {}", t.label(), t.name()),
                pick: mine(k).then_some(Pick::Whole(item)),
            });
            let pattern_rows = |rows: &mut Vec<Row>, pages: &Vec<Page<Pattern>>, depth: usize, ids: &[Id]| {
                for id in ids {
                    if let Some(p) = find_in(pages, *id) {
                        rows.push(Row {
                            depth,
                            label: format!("pattern {}", p.name),
                            pick: mine(Kind::Pattern).then_some(Pick::Pattern { item, id: *id }),
                        });
                    }
                }
            };
            match t {
                Template::Pattern(_) | Template::Rig { .. } => {}
                Template::Chain { chain, patterns } => pattern_rows(&mut rows, patterns, 1, &chain.patterns().collect::<Vec<_>>()),
                Template::Song { song, chains, patterns } => {
                    for id in &song.entries {
                        if let Some(c) = find_in(chains, *id) {
                            rows.push(Row {
                                depth: 1,
                                label: format!("chain {}", c.name),
                                pick: mine(Kind::Chain).then_some(Pick::Chain { item, id: *id }),
                            });
                            pattern_rows(&mut rows, patterns, 2, &c.patterns().collect::<Vec<_>>());
                        }
                    }
                }
            }
        }
        rows
    }

    /// Library indices and names of the stored rigs.
    pub fn rigs(&self) -> Vec<(usize, &str)> {
        self.items.iter().enumerate().filter(|(_, t)| matches!(t, Template::Rig { .. })).map(|(i, t)| (i, t.name())).collect()
    }

    /// The template a row stands for; nested picks become templates of their own.
    pub fn resolve(&self, pick: Pick) -> Option<Template> {
        match pick {
            Pick::Whole(i) => self.items.get(i).cloned(),
            Pick::Pattern { item, id } => {
                let pages = match self.items.get(item)? {
                    Template::Chain { patterns, .. } | Template::Song { patterns, .. } => patterns,
                    Template::Pattern(_) | Template::Rig { .. } => return None,
                };
                Some(Template::Pattern(find_in(pages, id)?.clone()))
            }
            Pick::Chain { item, id } => {
                let Template::Song { chains, patterns, .. } = self.items.get(item)? else { return None };
                Some(chain_template(find_in(chains, id)?, &Book { pages: patterns.clone() }))
            }
        }
    }
}
