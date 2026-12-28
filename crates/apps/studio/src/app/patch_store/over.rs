//! A package's patches over the levels that have their tags, made without
//! the app: a thread makes what the window shows of a package
//! (`App::changes_held`), and an agent's call makes the same there and then.

use std::path::PathBuf;
use std::sync::Arc;

use ::tags::repo::TagKey;
use ::workspace::SetLine;
#[cfg(feature = "native")]
use ::workspace::patches::MapInfo;
use ::workspace::patches::{self, Patch, Receipt, Resolution, World};
#[cfg(feature = "native")]
use content::package::MapScope;
use content::package::Maps;

use super::{PatchRow, PatchView, reach_words, tag_words, what_words};

/// The tags tree as a world, and what it was made from.
#[cfg(feature = "native")]
#[derive(Clone)]
pub(in crate::app) struct Tree {
    pub(super) root: PathBuf,
    /// The packages the forks were listed in (`App::packages_written`).
    written: u64,
    index: Arc<crate::app::graph::Index>,
    converted: Arc<crate::app::cross_game::Converted>,
    pub(super) classes: std::collections::BTreeMap<String, MapScope>,
    pub(super) world: Arc<World>,
}

/// What [`Tree`] is made from. Making it lists every package, and the first
/// time reads the manifest of every level.
#[cfg(feature = "native")]
pub(in crate::app) struct TreeFrom {
    pub(super) roots: ::workspace::project::Roots,
    pub(super) written: u64,
    pub(super) index: Arc<crate::app::graph::Index>,
    /// The one there was, for what of it still holds.
    pub(super) last: Option<Tree>,
}

/// The class of each map of the tree at `root`, from its manifest.
#[cfg(feature = "native")]
pub(super) fn classes_of(root: &std::path::Path) -> Result<std::collections::BTreeMap<String, MapScope>, String> {
    let repo = ::tags::repo::TagRepo::open(root).map_err(|e| e.to_string())?;
    let mut out = std::collections::BTreeMap::new();
    for stem in repo.maps().map_err(|e| e.to_string())? {
        let m = repo.manifest(&stem).map_err(|e| e.to_string())?;
        out.insert(stem, ::workspace::scope_of(m.cache_type()));
    }
    Ok(out)
}

#[cfg(feature = "native")]
impl Tree {
    /// Its world, with its files for the guard.
    pub(in crate::app) fn over(&self) -> Over {
        Over { world: Arc::clone(&self.world), tree: Some(self.root.clone()) }
    }
}

#[cfg(feature = "native")]
impl TreeFrom {
    pub(in crate::app) fn make(self) -> Option<Tree> {
        crate::perf::reads_files("the tag tree as a world");
        let root = self.roots.tree.clone();
        // The converted stores, kept while their files stand: a store
        // converted again makes a new world, so a take's donor is never
        // judged on a stale read.
        let converted = crate::app::cross_game::read_kept(&root);
        let last = self.last.filter(|l| l.root == root);
        // The onto projects (map forks) by name, each with its base: a new
        // fork makes a new world.
        let forks = match &last {
            Some(l) if l.written == self.written => l.world.forks.clone(),
            _ => ::workspace::project::list(&self.roots)
                .into_iter()
                .filter(|p| p.mode == Some(::workspace::Mode::Onto))
                .filter_map(|p| p.name.zip(p.base))
                .collect(),
        };
        if let Some(l) = &last
            && Arc::ptr_eq(&l.index, &self.index)
            && Arc::ptr_eq(&l.converted, &converted)
            && l.world.forks == forks
        {
            return last.map(|l| Tree { written: self.written, ..l });
        }
        let classes = match last {
            Some(l) => l.classes,
            None => classes_of(&root).ok()?,
        };
        let maps = self
            .index
            .maps
            .keys()
            .map(|name| {
                let class = classes.get(name).copied().unwrap_or(MapScope::Shared);
                (name.clone(), MapInfo { class, tags: self.index.map_tags(name).unwrap_or_default() })
            })
            .collect();
        let world = Arc::new(World { maps, donors: converted.donors(), forks });
        Some(Tree { root, written: self.written, index: self.index, converted, classes, world })
    }
}

/// The world of the map `open` and those `list` names, each holding what the
/// list names: with no tree, each is taken at its word.
#[cfg(feature = "native")]
pub(in crate::app) fn open_world(open: Option<String>, list: &[Patch]) -> World {
    let named = list.iter().filter_map(|p| if let Maps::Names(n) = &p.maps { Some(n) } else { None });
    let keys: Vec<TagKey> = list.iter().filter_map(|p| p.key().ok()).collect();
    let maps = open
        .into_iter()
        .chain(named.flatten().cloned())
        .map(|n| {
            let tags = keys.iter().map(|k| (k.clone(), None)).collect();
            (n, MapInfo { class: MapScope::Shared, tags })
        })
        .collect();
    World { maps, ..World::default() }
}

/// A world with the root of the tree it is of, whose files the guard reads;
/// none where nothing is guarded.
pub(in crate::app) struct Over {
    pub(in crate::app) world: Arc<World>,
    pub(in crate::app) tree: Option<PathBuf>,
}

/// What says of a line whether the tag still has the value it was made from.
pub(in crate::app) type Guard = Box<dyn FnMut(&TagKey, Option<&str>, &SetLine) -> Result<Option<String>, String>>;

pub(super) fn guard_of(tree: Option<PathBuf>) -> Guard {
    #[cfg(feature = "native")]
    if let Some(root) = tree {
        return Box::new(super::tree_guard(root));
    }
    let _ = tree;
    Box::new(|_, _, _| Ok(None))
}

impl Over {
    /// One guard for a whole read: a tag's file is read once.
    pub(in crate::app) fn guard(&self) -> Guard {
        guard_of(self.tree.clone())
    }

    /// Where each of `list` stands.
    pub(super) fn resolutions(&self, list: &[Patch], guard: &mut Guard) -> Result<Vec<(String, Resolution)>, String> {
        let mut made = patches::Made::default();
        list.iter()
            .map(|p| {
                let r = patches::resolve_after(p, &self.world, &made, &mut **guard)?;
                made.note(p, &r)?;
                Ok((p.id.clone(), r))
            })
            .collect()
    }

    pub(super) fn receipt(&self, list: &[Patch], guard: &mut Guard) -> Result<Receipt, String> {
        patches::lower(list, &self.world, &mut **guard).map(|(_, r)| r)
    }

    /// The patches of package `pkg` as its page has them.
    pub(in crate::app) fn view(&self, pkg: &str, list: Result<&[Patch], String>, guard: &mut Guard) -> PatchView {
        let mut view = PatchView { package: pkg.to_owned(), ..Default::default() };
        let list = match list {
            Ok(list) => list,
            Err(e) => {
                view.error = Some(e);
                return view;
            }
        };
        let resolved = self.resolutions(list, guard).unwrap_or_default();
        for p in list {
            let summary = resolved.iter().find(|(id, _)| *id == p.id).map_or_else(String::new, |(_, r)| r.summary());
            let (group, name) = tag_words(&p.tag);
            view.rows.push(PatchRow {
                id: p.id.clone(),
                label: p.label.clone(),
                tag: p.tag.clone(),
                group,
                name,
                what: what_words(p),
                reach: reach_words(&p.maps),
                op: p.op().map_or("?", |o| o.word()),
                maps: p.maps_word(),
                on: p.on,
                effect: p.effect(),
                summary,
                level_only: matches!(&p.maps, Maps::Names(n) if n.len() == 1),
            });
        }
        if let Ok(r) = self.receipt(list, guard) {
            let skips: usize = r.maps.values().map(|m| m.skips.len()).sum();
            let maps = crate::app::frame::plural(r.maps.len(), "map", "maps");
            view.receipt = if skips == 0 { maps } else { format!("{maps} \u{b7} {skips} skipped") };
        }
        view
    }
}
