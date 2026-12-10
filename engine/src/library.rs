//! The global library: templates copied out of a project and back in. A chain template carries
//! the pages its patterns sit on, a song template the pages of its chains and their patterns.
//! Opening one adds those pages to the project's books, so slots keep their positions.

use crate::model::{Book, Chain, Instrument, Kind, Page, Pattern, Project, SlotRef, Song};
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

/// Copies the pages that `refs` point into, keeping only the referenced slots, and rewrites
/// `refs` to the copied pages' positions.
fn take_pages<T: Clone>(book: &Book<T>, refs: &mut [SlotRef]) -> Vec<Page<T>> {
    let mut order: Vec<u16> = Vec::new();
    for r in refs.iter() {
        if !order.contains(&r.page) {
            order.push(r.page);
        }
    }
    let mut pages: Vec<Page<T>> = order
        .iter()
        .map(|p| Page::new(book.pages.get(*p as usize).map_or("", |pg| pg.name.as_str())))
        .collect();
    for r in refs.iter_mut() {
        let i = order.iter().position(|p| *p == r.page).unwrap_or(0);
        if let Some(v) = book.get(*r) {
            pages[i].slots[r.slot as usize] = Some(v.clone());
        }
        r.page = i as u16;
    }
    pages
}

pub fn chain_template(chain: &Chain, patterns: &Book<Pattern>) -> Template {
    let mut chain = chain.clone();
    let patterns = take_pages(patterns, &mut chain.entries);
    Template::Chain { chain, patterns }
}

pub fn song_template(song: &Song, chains: &Book<Chain>, patterns: &Book<Pattern>) -> Template {
    let mut song = song.clone();
    let mut chain_pages = take_pages(chains, &mut song.entries);
    // Every pattern used by any of the copied chains, collected across them so a pattern
    // used twice is copied once.
    let mut refs: Vec<SlotRef> = Vec::new();
    for page in &chain_pages {
        for c in page.slots.iter().flatten() {
            refs.extend(c.entries.iter().copied());
        }
    }
    let originals = refs.clone();
    let pattern_pages = take_pages(patterns, &mut refs);
    for page in &mut chain_pages {
        for c in page.slots.iter_mut().flatten() {
            for e in &mut c.entries {
                if let Some(i) = originals.iter().position(|o| o == e) {
                    *e = refs[i];
                }
            }
        }
    }
    Template::Song { song, chains: chain_pages, patterns: pattern_pages }
}

/// The template of the element in a slot, or None if the slot is empty.
pub fn extract(project: &Project, kind: Kind, r: SlotRef) -> Option<Template> {
    Some(match kind {
        Kind::Pattern => Template::Pattern(project.patterns.get(r)?.clone()),
        Kind::Chain => chain_template(project.chains.get(r)?, &project.patterns),
        Kind::Song => song_template(project.songs.get(r)?, &project.chains, &project.patterns),
    })
}

fn append_pages<T>(book: &mut Book<T>, pages: Vec<Page<T>>) -> u16 {
    let base = book.pages.len() as u16;
    book.pages.extend(pages);
    base
}

/// Puts a template into slot `r` of its kind's book. Children arrive as new pages. A rig
/// replaces the project's instrument list.
pub fn import(project: &mut Project, t: Template, r: SlotRef) {
    match t {
        Template::Rig { instruments, .. } => project.instruments = instruments,
        Template::Pattern(p) => project.patterns.put(r, Some(p)),
        Template::Chain { mut chain, patterns } => {
            let base = append_pages(&mut project.patterns, patterns);
            for e in &mut chain.entries {
                e.page += base;
            }
            project.chains.put(r, Some(chain));
        }
        Template::Song { mut song, mut chains, patterns } => {
            let pbase = append_pages(&mut project.patterns, patterns);
            for page in &mut chains {
                for c in page.slots.iter_mut().flatten() {
                    for e in &mut c.entries {
                        e.page += pbase;
                    }
                }
            }
            let cbase = append_pages(&mut project.chains, chains);
            for e in &mut song.entries {
                e.page += cbase;
            }
            project.songs.put(r, Some(song));
        }
    }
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
    Chain { item: usize, at: SlotRef },
    /// A pattern inside a chain or song template.
    Pattern { item: usize, at: SlotRef },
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
                if let Some(t) = std::fs::read(&p).ok().and_then(|d| serde_json::from_slice(&d).ok()) {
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
            let pattern_rows = |rows: &mut Vec<Row>, pages: &Vec<Page<Pattern>>, depth: usize, refs: &[SlotRef]| {
                for at in refs {
                    if let Some(p) = pages.get(at.page as usize).and_then(|pg| pg.slots[at.slot as usize].as_ref()) {
                        rows.push(Row {
                            depth,
                            label: format!("pattern {}", p.name),
                            pick: mine(Kind::Pattern).then_some(Pick::Pattern { item, at: *at }),
                        });
                    }
                }
            };
            match t {
                Template::Pattern(_) | Template::Rig { .. } => {}
                Template::Chain { chain, patterns } => pattern_rows(&mut rows, patterns, 1, &chain.entries),
                Template::Song { song, chains, patterns } => {
                    for at in &song.entries {
                        if let Some(c) = chains.get(at.page as usize).and_then(|pg| pg.slots[at.slot as usize].as_ref()) {
                            rows.push(Row {
                                depth: 1,
                                label: format!("chain {}", c.name),
                                pick: mine(Kind::Chain).then_some(Pick::Chain { item, at: *at }),
                            });
                            pattern_rows(&mut rows, patterns, 2, &c.entries);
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
            Pick::Pattern { item, at } => {
                let pages = match self.items.get(item)? {
                    Template::Chain { patterns, .. } | Template::Song { patterns, .. } => patterns,
                    Template::Pattern(_) | Template::Rig { .. } => return None,
                };
                Some(Template::Pattern(pages.get(at.page as usize)?.slots.get(at.slot as usize)?.clone()?))
            }
            Pick::Chain { item, at } => {
                let Template::Song { chains, patterns, .. } = self.items.get(item)? else { return None };
                let chain = chains.get(at.page as usize)?.slots.get(at.slot as usize)?.clone()?;
                Some(chain_template(&chain, &Book { pages: patterns.clone() }))
            }
        }
    }
}
