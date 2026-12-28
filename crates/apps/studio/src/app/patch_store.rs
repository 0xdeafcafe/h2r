//! Scoped patches in Studio (docs/tools/workspace/tag-workspace.md, "Patches"):
//! the write target's `patches.yaml`, the world the scope is resolved
//! against, and the writes every bench makes through one path. The record,
//! the resolution and the lowering are `workspace::patches`; this file
//! reads the tree and the Index for them and writes the package.
//!
//! The world is the Index's maps with each map's class from its manifest.
//! A tree that is not there (a map opened from a file) gives a world of the
//! open map and the maps its patches name, each holding what its patches
//! name, and no guard is read: the build's own `from` check stays. The
//! browser build, which has no tree, is always that.
use std::collections::BTreeMap;
#[cfg(feature = "native")]
use std::collections::HashMap;
#[cfg(feature = "native")]
use std::path::PathBuf;
use std::sync::Arc;

use ::tags::repo::TagKey;
#[cfg(feature = "native")]
use ::tags::repo::{LooseTag, TagRepo, format};
use ::workspace::SetLine;
use ::workspace::patches::{self, MapInfo, Patch, Receipt, Resolution, World};
use content::package::{MapScope, Maps};
use serde_json::{Value, json};

use super::frame::{Edited, PatchBrief, Scope};
use super::graph::Address;
use super::into_package::Puts;
use super::package_doc;
use crate::App;

mod unsorted;
pub use unsorted::{SCRATCH, SCRATCH_LABEL, UNSORTED_OFF, package_label};

/// What the Patches rows are made from (`App::patch_view_of`): the packages
/// (`App::packages_written`), the Index, and the open map, which stands in
/// for the tree while it is not read.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RowsOf {
    written: u64,
    index: Option<usize>,
    map: Option<String>,
}

/// What the app keeps of the patch layer.
#[derive(Default)]
pub struct PatchState {
    /// The class of each map of the tree, read once per tree.
    #[cfg(feature = "native")]
    classes: Option<(PathBuf, BTreeMap<String, MapScope>)>,
    /// The tree as a world, made once per Index and tree: every action
    /// invalidates the rows (`App::run`), and making it per call was most
    /// of a frame (each map's tag list, for every map).
    #[cfg(feature = "native")]
    world: Option<(PathBuf, Arc<super::graph::Index>, Arc<super::cross_game::Converted>, Arc<World>)>,
    /// The Patches window's rows, read again when a package was written or
    /// what they are resolved over is another.
    rows: Option<(RowsOf, PatchView)>,
    /// The levels that are forks, each with its base, by the packages they
    /// were listed in: listing them reads every package.
    #[cfg(feature = "native")]
    forks: Option<((u64, PathBuf), BTreeMap<String, String>)>,
    /// How many patches the window showed last: the panel is empty at none.
    pub shown: usize,
    /// Patches `(package, id)` whose change the running game does not have
    /// until its map is reloaded: a toggle, or a write that is `reload`.
    /// Cleared by [`App::map_reloaded`].
    pub waiting: BTreeMap<(String, String), &'static str>,
    /// The dialog's "New from this" or "Bring into", asked and not yet
    /// written ([`bring`]).
    pub bring: Option<bring::BringOpen>,
    /// An archive read and waiting for **Import** (`app::package_stack`).
    pub import: Option<super::package_stack::ImportOpen>,
    /// The local packages' counts, per package set (`App::package_summaries`).
    pub(super) summaries: super::changes::Summaries,
    /// The package one **Save to ▸** writes to, while it saves
    /// (`App::save_all_to`): the working package stays as it was.
    pub(super) save_once: Option<String>,
}

impl PatchState {
    /// The menu and shell.dialog start with the same proposed path.
    pub(crate) fn ask_bring(&mut self, tag: &str, copy: bool, text: Option<&str>) {
        let path = tag.split_once(':').map_or(tag, |(_, path)| path);
        let text = text.map(str::to_owned).unwrap_or_else(|| if copy { format!("{path}_copy") } else { String::new() });
        self.bring = Some(bring::BringOpen::new(tag, copy, text));
    }

    /// The tree changed: the classes are read again.
    pub fn forget(&mut self) {
        #[cfg(feature = "native")]
        {
            self.classes = None;
            self.world = None;
        }
        self.rows = None;
    }
}

/// One patch as the Patches window draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchRow {
    pub id: String,
    pub label: Option<String>,
    pub tag: String,
    /// The tag's group, for its type glyph.
    pub group: Option<map::FourCC>,
    /// The tag in words: its own name, else its type (`stage`, `Sky`).
    pub name: String,
    /// What the patch changes, in words: the field's label path and the
    /// value, the old one first when the patch names it
    /// (`Atmosphere › Fog: 0.5 → 0.8`).
    pub what: String,
    /// Where it applies, in words: `spillway only`, `all maps`.
    pub reach: String,
    pub op: &'static str,
    /// `maps` in words.
    pub maps: String,
    pub on: bool,
    pub effect: &'static str,
    /// The count line: `21 of 23, skipped 05a, 05b: was 6.0`.
    pub summary: String,
    /// The patch is for one level only: drawn in the warning colour.
    pub level_only: bool,
}

/// The write target's patches, for the window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PatchView {
    pub package: String,
    pub rows: Vec<PatchRow>,
    /// What the build reaches: `12 maps`, `12 maps · 2 skipped`.
    pub receipt: String,
    pub error: Option<String>,
}

/// One scope of the maps picker with its counts.
#[derive(Clone, Debug)]
pub struct PickerRow {
    pub key: String,
    pub label: String,
    pub maps: Maps,
    pub resolution: Resolution,
}

/// A guard over the tree's files: each variant is read once.
#[cfg(feature = "native")]
pub fn tree_guard(
    root: PathBuf,
) -> impl FnMut(&TagKey, Option<&str>, &SetLine) -> Result<Option<String>, String> {
    let mut read: HashMap<(TagKey, Option<String>), Result<LooseTag, String>> = HashMap::new();
    move |key, variant, line| {
        // A line that names no `from` holds nothing to read for.
        if line.from.is_none() {
            return Ok(None);
        }
        let tag = read
            .entry((key.clone(), variant.map(str::to_owned)))
            .or_insert_with(|| -> Result<LooseTag, String> {
                let repo = TagRepo::open(&root).map_err(|e| e.to_string())?;
                let bytes = std::fs::read(repo.path_of(key, variant)).map_err(|e| e.to_string())?;
                format::decode(&bytes).map_err(|e| e.to_string())
            });
        match tag {
            Ok(t) => ::workspace::edits::guard(t, line),
            Err(e) => Err(e.clone()),
        }
    }
}

/// Where a patch stands for the package page and the picker.
pub fn resolution_json(patch: &Patch, r: &Resolution) -> Value {
    json!({
        "applies": r.applying().len(),
        "of": r.total(),
        "variants": r.variants,
        "skipped": r.skipped().iter().map(|(m, why)| json!({"map": m, "why": why})).collect::<Vec<_>>(),
        "lacks": r.lacking(),
        "summary": r.summary(),
        "effect": patch.effect(),
    })
}

impl App {
    /// The class of each map of the tree, from its manifest.
    #[cfg(feature = "native")]
    pub fn map_classes(&mut self) -> Result<BTreeMap<String, MapScope>, String> {
        let root = self.tags_root();
        if let Some((r, c)) = &self.patch_state.classes
            && *r == root
        {
            return Ok(c.clone());
        }
        let repo = TagRepo::open(&root).map_err(|e| e.to_string())?;
        let mut out = BTreeMap::new();
        for stem in repo.maps().map_err(|e| e.to_string())? {
            let m = repo.manifest(&stem).map_err(|e| e.to_string())?;
            out.insert(stem, ::workspace::scope_of(m.cache_type()));
        }
        self.patch_state.classes = Some((root, out.clone()));
        Ok(out)
    }

    /// The class of `map`, when it is known.
    #[cfg(feature = "native")]
    pub(super) fn map_class(&mut self, map: &str) -> Option<MapScope> {
        self.map_classes().ok()?.get(map).copied()
    }

    /// The onto projects (map forks) by name, each with its base. Listing
    /// them reads every package, so it is done once per package set.
    #[cfg(feature = "native")]
    fn level_forks(&mut self) -> BTreeMap<String, String> {
        let of = (self.packages_written(), self.tags_root());
        if let Some((seen, forks)) = &self.patch_state.forks
            && *seen == of
        {
            return forks.clone();
        }
        let forks: BTreeMap<String, String> = ::workspace::project::list(&self.project_roots())
            .into_iter()
            .filter(|p| p.mode == Some(::workspace::Mode::Onto))
            .filter_map(|p| p.name.zip(p.base))
            .collect();
        self.patch_state.forks = Some((of, forks.clone()));
        forks
    }

    /// The tree as a world; `None` when there is no Index (no tree, or it
    /// is not built).
    #[cfg(feature = "native")]
    fn tree_world(&mut self) -> Option<Arc<World>> {
        let ix = self.index().ok()?;
        let root = self.tags_root();
        // The converted stores, kept while their files stand: a store
        // converted again makes a new world, so a take's donor is never
        // judged on a stale read.
        let converted = self.converted_tags();
        // The onto projects (map forks) by name, each with its base: a
        // new fork makes a new world.
        let forks = self.level_forks();
        if let Some((r, made_from, conv, world)) = &self.patch_state.world
            && *r == root
            && Arc::ptr_eq(made_from, &ix)
            && Arc::ptr_eq(conv, &converted)
            && world.forks == forks
        {
            return Some(Arc::clone(world));
        }
        let classes = self.map_classes().ok()?;
        let maps = ix
            .maps
            .keys()
            .map(|name| {
                let class = classes.get(name).copied().unwrap_or(MapScope::Shared);
                (name.clone(), MapInfo { class, tags: ix.map_tags(name).unwrap_or_default() })
            })
            .collect();
        let world = Arc::new(World { maps, donors: converted.donors(), forks });
        self.patch_state.world = Some((root, ix, converted, Arc::clone(&world)));
        Some(world)
    }

    /// The world patches `list` are resolved over: the maps of the disc once
    /// each one's tags are read (`App::disc_maps`), and until then the maps
    /// the list names, each taken at its word. Never a tree's, so with no
    /// guard.
    #[cfg(not(feature = "native"))]
    pub fn patch_world(&mut self, list: &[Patch]) -> (Arc<World>, bool) {
        let keys: Vec<TagKey> = list.iter().filter_map(|p| p.key().ok()).collect();
        // A tag that is brought in is in the map it is of, and not in the one
        // it goes to.
        let takes: Vec<(&str, TagKey)> = list.iter().filter_map(|p| Some((p.take.as_ref()?.from.as_str(), p.key().ok()?))).collect();
        let stays = |key: &&TagKey| !takes.iter().any(|(_, k)| k == *key);
        let read = self.disc_maps(&keys);
        let mut world = World { maps: read.unwrap_or_default(), ..World::default() };
        let open = self.loaded_map().map(str::to_owned);
        let named = list.iter().filter_map(|p| if let Maps::Names(n) = &p.maps { Some(n) } else { None }).flatten();
        for name in open.iter().chain(named) {
            let is_open = open.as_ref() == Some(name);
            if let Some((_, info)) = world.maps.iter_mut().find(|(map, _)| map.eq_ignore_ascii_case(name)) {
                // The open one also has what this visit put in it.
                let here = keys.iter().filter(|k| is_open && stays(k) && super::tag_api::find_key(&self.tags, k).is_some());
                info.tags.extend(here.map(|k| (k.clone(), None)));
                continue;
            }
            // The page knows what kind of map the open one is, from its header.
            let class = self.map_class(name).unwrap_or(MapScope::Shared);
            let tags = keys.iter().filter(stays).map(|k| (k.clone(), None)).collect();
            world.maps.insert(name.clone(), MapInfo { class, tags });
        }
        for (from, key) in takes {
            if !world.maps.keys().any(|map| map.eq_ignore_ascii_case(from)) {
                world.donors.entry(from.to_owned()).or_default().insert(key);
            }
        }
        (Arc::new(world), false)
    }

    /// The world patches `list` are resolved over, and whether it is the
    /// tree's (with a guard) or the open map's alone.
    #[cfg(feature = "native")]
    pub fn patch_world(&mut self, list: &[Patch]) -> (Arc<World>, bool) {
        if let Some(w) = self.tree_world() {
            return (w, true);
        }
        let mut names: Vec<String> = self.loaded_map().map(str::to_owned).into_iter().collect();
        for p in list {
            if let Maps::Names(n) = &p.maps {
                names.extend(n.iter().cloned());
            }
        }
        let keys: Vec<TagKey> = list.iter().filter_map(|p| p.key().ok()).collect();
        let maps = names
            .into_iter()
            .map(|n| {
                let tags = keys.iter().map(|k| (k.clone(), None)).collect();
                (n.clone(), MapInfo { class: MapScope::Shared, tags })
            })
            .collect();
        (Arc::new(World { maps, ..World::default() }), false)
    }

    /// Resolve `list` over the world with the tree's guard (or none).
    pub fn patch_resolutions(
        &mut self,
        list: &[Patch],
    ) -> Result<Vec<(String, Resolution)>, String> {
        // The footer needs a count even in a project with no patches.
        // There is nothing to index or resolve in that case.
        if list.is_empty() {
            return Ok(Vec::new());
        }
        let (world, tree) = self.patch_world(list);
        let mut guard = self.guard_for(tree);
        let mut made = patches::Made::default();
        list.iter()
            .map(|p| {
                let r = patches::resolve_after(p, &world, &made, &mut *guard)?;
                made.note(p, &r)?;
                Ok((p.id.clone(), r))
            })
            .collect()
    }

    pub(super) fn guard_for(
        &self,
        tree: bool,
    ) -> Box<dyn FnMut(&TagKey, Option<&str>, &SetLine) -> Result<Option<String>, String>> {
        #[cfg(feature = "native")]
        if tree {
            return Box::new(tree_guard(self.tags_root()));
        }
        let _ = tree;
        Box::new(|_, _, _| Ok(None))
    }

    /// The maps a new patch of `tag` (`<group>:<path>`) takes: the scope of
    /// the bench in front when it shows that tag (a level-scoped link is
    /// that level only, a repository one every map that has the tag), else
    /// the open level only, else every map that has it.
    pub fn default_maps(&self, tag: &str) -> Maps {
        let chain = self.frame.chain.current().and_then(|l| match &l.address {
            Address::Tag { key, .. } if ::workspace::edits::key_text(key) == tag => {
                Some(l.scope.clone())
            }
            _ => None,
        });
        match (chain, self.loaded_map()) {
            (Some(Scope::Everywhere), _) => Maps::Scope(MapScope::All),
            (Some(Scope::Level(m)), _) => Maps::Names(vec![m]),
            (None, Some(m)) => Maps::Names(vec![m.to_owned()]),
            (None, None) => Maps::Scope(MapScope::All),
        }
    }

    /// The package edits go to: the one named, else the write target, else
    /// `scratch`.
    pub fn patch_package(&self, id: Option<&str>) -> String {
        id.map(str::to_owned)
            .or_else(|| self.patch_state.save_once.clone())
            .or_else(|| self.edit_target())
            .unwrap_or_else(|| SCRATCH.to_owned())
    }

    /// The package a save goes to: `id` when named, else the working
    /// package, else Unsorted ([`SCRATCH`]), made when it is not there. One
    /// rule for every kind of save and for the agent API: nothing asks.
    pub fn save_package(&self, id: Option<&str>) -> Result<String, String> {
        let pkg = self.patch_package(id);
        if pkg == SCRATCH && package_doc::ensure_unsorted(&self.data_root()).map_err(|e| e.to_string())? {
            self.packages_changed();
        }
        // The browser plays no game.
        #[cfg(feature = "native")]
        self.play_package_saved(&pkg);
        Ok(pkg)
    }

    /// [`Self::patch_package`] for the bar's every frame.
    pub fn write_target_name(&self) -> String {
        self.patch_package(None)
    }

    /// The patches of package `pkg`.
    pub fn patches_read(&self, pkg: &str) -> Result<Vec<Patch>, String> {
        package_doc::read_patches(&self.data_root(), pkg).map_err(|e| e.to_string())
    }

    /// Write `list` to package `pkg` with what it lowers to (`scratch` is
    /// made when it is not there), and answer the build receipt. The rows
    /// the write changes are one change in the package's journal
    /// (`app::package_journal`), named by Studio.
    pub fn patches_write(&mut self, pkg: &str, list: &[Patch]) -> Result<Receipt, String> {
        self.patches_write_as(pkg, list, ::workspace::journal::Note::default(), Vec::new())
    }

    /// [`Self::patches_write`] with the change's `note` (a name, what it
    /// reverts or moves) and `extra` rows besides the patches' (a revert's
    /// files).
    pub fn patches_write_as(
        &mut self,
        pkg: &str,
        list: &[Patch],
        note: ::workspace::journal::Note,
        extra: Vec<::workspace::journal::Row>,
    ) -> Result<Receipt, String> {
        self.patches_write_recorded(pkg, list, note, extra).map(|(receipt, _)| receipt)
    }

    /// Write patches and identify the change made by this write, if any.
    pub(super) fn patches_write_recorded(
        &mut self,
        pkg: &str,
        list: &[Patch],
        note: ::workspace::journal::Note,
        extra: Vec<::workspace::journal::Row>,
    ) -> Result<(Receipt, Option<super::package_journal::ChangeRef>), String> {
        let before = self.patches_read(pkg).unwrap_or_default();
        let (world, tree) = self.patch_world(list);
        let mut guard = self.guard_for(tree);
        let (lowered, receipt) = patches::lower(list, &world, &mut *guard)?;
        drop(guard);
        let data = self.data_root();
        if pkg == SCRATCH {
            package_doc::ensure_unsorted(&data).map_err(|e| e.to_string())?;
        }
        let from_disc = if let Some(from) = &note.moved_from {
            let (loaded, dir) = package_doc::loaded_local(&data, from).map_err(|e| e.to_string())?;
            loaded.package.manifest.package.built_from_disc
                || hostfs::read(dir.join(patches::FILE)).is_ok_and(|bytes| content::disc_mark::holds(&bytes))
        } else {
            false
        };
        package_doc::put_patches_from(&data, pkg, list, &lowered, from_disc).map_err(|e| e.to_string())?;
        self.packages_changed();
        self.note_waiting(pkg, &before, list);
        let mut rows = ::workspace::journal::diff_patches(&before, list);
        rows.extend(extra);
        let change = match super::package_journal::dir_of(&data, pkg)? {
            Some(dir) => super::package_journal::record(pkg, &dir, note, rows)?,
            None => None,
        };
        Ok((receipt, change.as_ref().map(|c| super::package_journal::ChangeRef::new(pkg, c))))
    }

    /// The build receipt of package `pkg`'s patches as they are on disk:
    /// what [`Self::patches_write`] answers, read again without writing.
    pub fn patches_receipt(&mut self, pkg: &str) -> Result<(Vec<Patch>, Receipt), String> {
        let list = self.patches_read(pkg)?;
        let (world, tree) = self.patch_world(&list);
        let mut guard = self.guard_for(tree);
        let (_, receipt) = patches::lower(&list, &world, &mut *guard)?;
        Ok((list, receipt))
    }

    /// A change the running game does not have until its map is reloaded
    /// that is not a patch: a package's `strings` line (`api/strings.rs`).
    /// `what` names it, one entry for each.
    pub fn note_reload(&mut self, pkg: &str, what: &str) {
        self.patch_state
            .waiting
            .insert((pkg.to_owned(), what.to_owned()), "reload");
    }

    /// The changes the running game does not have until its map is
    /// reloaded: a patch turned on or off (its class says whether the game
    /// could take the value without a reload), and a patch that is new or
    /// changed or one that left, when its op is `reload`.
    fn note_waiting(&mut self, pkg: &str, before: &[Patch], list: &[Patch]) {
        let same = |a: &Patch, b: &Patch| {
            serde_json::to_string(a).ok() == serde_json::to_string(b).ok()
        };
        for p in list {
            let held = before.iter().find(|b| b.id == p.id);
            if held.is_some_and(|b| same(b, p)) {
                continue;
            }
            let toggled = held.is_some_and(|b| b.on != p.on);
            if toggled || p.effect() == "reload" {
                self.patch_state
                    .waiting
                    .insert((pkg.to_owned(), p.id.clone()), p.effect());
            }
        }
        for b in before {
            if !list.iter().any(|p| p.id == b.id) && b.on && b.effect() == "reload" {
                self.patch_state
                    .waiting
                    .insert((pkg.to_owned(), b.id.clone()), "reload");
            }
        }
    }

    /// The patch list of an archive over the tree's maps, before it is
    /// written: what each map would get (applies, skipped by a guard, lacks
    /// the tag) and whether the tree was there to say.
    pub fn patch_preflight(
        &mut self,
        list: &[Patch],
    ) -> Result<(patches::Preflight, bool), String> {
        let (world, tree) = self.patch_world(list);
        let mut guard = self.guard_for(tree);
        patches::preflight(list, &world, &mut *guard).map(|p| (p, tree))
    }

    /// Change package `pkg`'s patches with `f` and write them: one path for
    /// rescope, revert, toggle and the benches' writes.
    pub fn patches_edit(
        &mut self,
        pkg: &str,
        f: impl FnOnce(&mut Vec<Patch>) -> Result<(), String>,
    ) -> Result<(Vec<Patch>, Receipt), String> {
        let mut list = self.patches_read(pkg)?;
        f(&mut list)?;
        let receipt = self.patches_write(pkg, &list)?;
        Ok((list, receipt))
    }

    /// [`Self::patches_edit`] with the files `puts` that the patches play:
    /// one change, so taking it back has the earlier files again.
    pub(super) fn patches_edit_with(
        &mut self,
        pkg: &str,
        puts: Puts,
        f: impl FnOnce(&mut Vec<Patch>) -> Result<(), String>,
    ) -> Result<(), String> {
        let written = self.patches_read(pkg).and_then(|mut list| {
            f(&mut list)?;
            self.patches_write_as(pkg, &list, ::workspace::journal::Note::default(), puts.rows())?;
            Ok(list)
        });
        match written {
            Ok(list) => {
                self.note_files(pkg, &list, &puts.files());
                Ok(())
            }
            // The files are written, which is a change of its own then.
            Err(why) => {
                puts.record(pkg)?;
                Err(why)
            }
        }
    }

    /// The running game does not have the patches of `list` whose files are
    /// among `files`, or beside one, until its map is reloaded: those are
    /// others now, and the patch is the same.
    pub(super) fn note_files(&mut self, pkg: &str, list: &[Patch], files: &[String]) {
        let folder = |file: &str| file.rsplit_once('/').map(|(folder, _)| folder.to_owned());
        let wrote = |p: &Patch| p.raw.as_ref().is_some_and(|raw| files.iter().any(|file| *file == raw.source || (file.contains('/') && folder(file) == folder(&raw.source))));
        for p in list.iter().filter(|p| p.on && wrote(p)) {
            self.patch_state.waiting.insert((pkg.to_owned(), p.id.clone()), p.effect());
        }
    }

    /// Makes the `set` patches of `tag` that `owned` names exactly `lines`
    /// (`path`, value, `from`): the write target's other patches are left
    /// alone, and the package is written only when its patches change. The
    /// HUD bench's way of keeping a session's edits as patches
    /// (`App::hud_sync_patches`).
    pub fn patch_sets_replace(
        &mut self,
        tag: &str,
        owned: impl Fn(&Patch) -> bool,
        lines: Vec<(String, Value, Option<Value>)>,
        label: &str,
    ) -> Result<(), String> {
        let pkg = self.save_package(None)?;
        let maps = self.default_maps(tag);
        let mut made = Vec::new();
        for (path, value, from) in &lines {
            let mut line = ::workspace::edits::checked_line(tag, path, value)?;
            if let Some(f) = from {
                line.from = Some(SetLine::from_json("from", f)?.value);
            }
            made.push(line);
        }
        let held = self.patches_read(&pkg)?;
        if made.is_empty() && !held.iter().any(|p| p.tag == tag && p.maps == maps && owned(p)) {
            return Ok(());
        }
        self.patches_edit(&pkg, |list| {
            list.retain(|p| !(p.tag == tag && p.maps == maps && owned(p)));
            for line in made {
                let id = patches::next_id(list);
                let mut patch = Patch::set(&id, tag, maps.clone(), line);
                patch.label = Some(label.to_owned());
                list.push(patch);
            }
            Ok(())
        })
        .map(drop)
    }

    /// The build receipt of package `pkg`: what each map gets.
    pub fn patch_receipt(&mut self, pkg: &str) -> Result<Receipt, String> {
        let list = self.patches_read(pkg)?;
        let (world, tree) = self.patch_world(&list);
        let mut guard = self.guard_for(tree);
        patches::lower(&list, &world, &mut *guard).map(|(_, r)| r)
    }

    /// The scopes the maps picker offers for `base` (this level when one is
    /// open, every map that has the tag, multiplayer, campaign, and the
    /// list `choose` when given), each resolved before anything is written.
    pub fn picker_rows(
        &mut self,
        base: &Patch,
        choose: Option<Maps>,
    ) -> Result<Vec<PickerRow>, String> {
        let mut scopes: Vec<(String, String, Maps)> = Vec::new();
        if let Some(m) = self.loaded_map().map(str::to_owned) {
            scopes.push(("level".into(), format!("This level: {m}"), Maps::Names(vec![m])));
        }
        scopes.push(("all".into(), "Every map that has it".into(), Maps::Scope(MapScope::All)));
        scopes.push(("multiplayer".into(), "Multiplayer".into(), Maps::Scope(MapScope::Multiplayer)));
        scopes.push(("campaign".into(), "Campaign".into(), Maps::Scope(MapScope::Campaign)));
        if let Some(c @ Maps::Names(_)) = choose {
            scopes.push(("choose".into(), "Choose maps".into(), c));
        }
        let probes: Vec<Patch> = scopes
            .iter()
            .map(|(k, _, m)| Patch {
                id: k.clone(),
                maps: m.clone(),
                ..base.clone()
            })
            .collect();
        let resolved = self.patch_resolutions(&probes)?;
        Ok(scopes
            .into_iter()
            .zip(resolved)
            .map(|((key, label, maps), (_, resolution))| PickerRow { key, label, maps, resolution })
            .collect())
    }

    /// Package `pkg`'s patches for its page; read again only
    /// when a package was written since or another package is asked for.
    pub fn patch_view_of(&mut self, pkg: &str) -> PatchView {
        let pkg = pkg.to_owned();
        let of = RowsOf {
            written: self.packages_written(),
            index: self.index_now().map(|i| Arc::as_ptr(&i) as usize),
            map: self.loaded_map().map(str::to_owned),
        };
        if let Some((r, v)) = &self.patch_state.rows
            && *r == of
            && v.package == pkg
        {
            return v.clone();
        }
        let mut view = PatchView { package: pkg.clone(), ..Default::default() };
        match self.patches_read(&pkg) {
            Err(e) => view.error = Some(e),
            Ok(list) => {
                let resolved = self.patch_resolutions(&list).unwrap_or_default();
                for p in &list {
                    let summary = resolved
                        .iter()
                        .find(|(id, _)| *id == p.id)
                        .map_or_else(String::new, |(_, r)| r.summary());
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
                if let Ok(r) = self.patch_receipt(&pkg) {
                    let skips: usize = r.maps.values().map(|m| m.skips.len()).sum();
                    let maps = super::frame::plural(r.maps.len(), "map", "maps");
                    view.receipt = if skips == 0 { maps } else { format!("{maps} \u{b7} {skips} skipped") };
                }
            }
        }
        if pkg == self.patch_package(None) {
            self.patch_state.shown = view.rows.len();
        }
        self.patch_state.rows = Some((of, view.clone()));
        view
    }

    /// What every local package's patches say of `tag`, and who else
    /// changes it, for the strip and the chip.
    pub fn edited_for(&mut self, tag: &str, pkg: &str) -> Edited {
        let mut out = Edited::default();
        let Ok(list) = self.patches_read(pkg) else {
            return out;
        };
        let mine: Vec<Patch> = list.into_iter().filter(|p| p.tag == tag).collect();
        if mine.is_empty() {
            return out;
        }
        let rows = self.patch_resolutions(&mine).unwrap_or_default();
        for p in &mine {
            let summary = rows
                .iter()
                .find(|(id, _)| *id == p.id)
                .map_or_else(String::new, |(_, r)| r.summary());
            out.patches.push(PatchBrief {
                id: p.id.clone(),
                op: p.op().map_or("?", |o| o.word()),
                maps: p.maps_word(),
                on: p.on,
                effect: p.effect(),
                summary,
            });
        }
        out
    }
}

/// A patch's tag in words: its group, and its own name (the path's last
/// readable part), else its type (`Sky`), else the group's code.
pub(super) fn tag_words(tag: &str) -> (Option<map::FourCC>, String) {
    let (group, path) = tag.split_once(':').unwrap_or(("", tag));
    let fourcc = ::tags::defs::parse_fourcc(group);
    let name = super::tag_api::path_leaf(path).map(str::to_owned).unwrap_or_else(|| {
        fourcc
            .and_then(super::kinds::group_word)
            .map_or_else(|| fourcc.map_or_else(|| group.to_owned(), super::kinds::group_id), str::to_owned)
    });
    (fourcc, name)
}

/// What a patch changes, in words: the field's label path (`Fog ›
/// Color`), then the value, the old one first when the line names it; the
/// first line of several with how many more.
pub(super) fn what_words(p: &Patch) -> String {
    use super::field_addr::FieldPath;
    let more = |n: usize| if n > 1 { format!(" and {} more", n - 1) } else { String::new() };
    if let Some(line) = p.set.first() {
        let field = FieldPath::new(line.path.as_str()).words();
        let to = value_words(&line.value);
        let change = match &line.from {
            Some(from) => format!("{} \u{2192} {to}", value_words(from)),
            None => format!("\u{2192} {to}"),
        };
        return format!("{field}: {change}{}", more(p.set.len()));
    }
    if let Some(line) = p.block.first() {
        let (list, what) = block_words(line);
        return format!("{list}: {what}{}", more(p.block.len()));
    }
    if let Some(raw) = &p.raw {
        let file = raw.source.rsplit(['/', '\\']).next().unwrap_or(&raw.source);
        return match raw.image {
            _ if file.ends_with(::sound_edit::mouths::EXTENSION) => "Given a mouth".to_owned(),
            Some(i) => format!("Image {i} replaced by {file}"),
            None => format!("Replaced by {file}"),
        };
    }
    if let Some(new) = &p.new {
        return match &new.like {
            Some(like) => format!("A new tag like {}", tag_words(like).1),
            None => "A new tag".to_owned(),
        };
    }
    if let Some(take) = &p.take {
        return format!("Taken from {}", take.from);
    }
    String::new()
}

/// Puts `new` into `list` in place of the patches that `gone` picks. One of
/// the same tag, for its audio or for the same field, has the id of the one
/// that goes: it is that patch, changed. The ids of the new ones.
pub(super) fn patches_replace(list: &mut Vec<Patch>, gone: impl Fn(&Patch) -> bool, new: Vec<Patch>) -> Vec<String> {
    let mut known = list.clone();
    let (mut went, stay): (Vec<Patch>, Vec<Patch>) = std::mem::take(list).into_iter().partition(|p| gone(p));
    *list = stay;
    let same = |a: &Patch, b: &Patch| a.tag == b.tag && a.raw.is_some() == b.raw.is_some() && a.set.first().map(|l| &l.path) == b.set.first().map(|l| &l.path);
    let mut ids = Vec::new();
    for mut patch in new {
        patch.id = match went.iter().position(|old| same(old, &patch)) {
            Some(at) => went.remove(at).id,
            None => patches::next_id(&known),
        };
        ids.push(patch.id.clone());
        known.push(patch.clone());
        list.push(patch);
    }
    ids
}

/// A line that adds, takes out or moves an element: the list, and what is
/// done to it.
pub(super) fn block_words(line: &::workspace::BlockLine) -> (String, String) {
    use ::workspace::Op;
    let what = match (line.op, line.index, line.to) {
        (Op::Add, ..) => "an element added".to_owned(),
        (Op::Remove, Some(i), _) => format!("element {i} removed"),
        (Op::Remove, None, _) => "an element removed".to_owned(),
        (Op::Move, Some(i), Some(to)) => format!("element {i} moved to {to}"),
        (Op::Move, Some(i), None) => format!("element {i} moved"),
        (Op::Move, None, _) => "an element moved".to_owned(),
    };
    (super::field_addr::FieldPath::new(line.path.as_str()).words(), what)
}

/// A patch's value in words: a number or word as it is, a list in
/// brackets, a long string (hex bytes, a hash) cut.
pub(super) fn value_words(v: &serde_yaml_ng::Value) -> String {
    use serde_yaml_ng::Value as Y;
    match v {
        Y::Null => "none".to_owned(),
        Y::Bool(b) => if *b { "on" } else { "off" }.to_owned(),
        // Tag floats are f32: printed as one, 0.26 rather than 0.25999999046325684.
        Y::Number(n) if n.is_f64() => n.as_f64().map_or_else(|| n.to_string(), |f| {
            let s = (f as f32).to_string();
            if s.contains(['.', 'e', 'i', 'N']) { s } else { format!("{s}.0") }
        }),
        Y::Number(n) => n.to_string(),
        // Hex bytes and a payload's SHA-256 are cut: the tooltip has the patch.
        Y::String(s) if s.chars().count() > 24 => format!("{}\u{2026}", s.chars().take(12).collect::<String>()),
        Y::String(s) => s.clone(),
        Y::Sequence(items) => format!("[{}]", items.iter().map(value_words).collect::<Vec<_>>().join(", ")),
        Y::Mapping(_) => "{\u{2026}}".to_owned(),
        Y::Tagged(t) => value_words(&t.value),
    }
}

/// Where a patch applies, in words: `spillway only`, `3 maps`, `all
/// maps`, `campaign maps`.
fn reach_words(maps: &Maps) -> String {
    match maps {
        Maps::Names(n) if n.len() == 1 => format!("{} only", n[0]),
        Maps::Names(n) => super::frame::plural(n.len(), "map", "maps"),
        Maps::Scope(MapScope::All) => "all maps".to_owned(),
        Maps::Scope(MapScope::Mainmenu) => "main menu".to_owned(),
        Maps::Scope(MapScope::Shared) => "shared maps".to_owned(),
        Maps::Scope(s) => format!("{} maps", s.word()),
    }
}

#[cfg_attr(not(feature = "native"), path = "browser/new_tag.rs")]
pub mod bring;
#[cfg(feature = "native")]
pub mod sky_acquire;

#[cfg(all(test, feature = "native"))]
pub(crate) mod tests;
