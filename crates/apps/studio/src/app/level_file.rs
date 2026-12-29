//! The open level's document in a package
//! (docs/tools/scenario-edit/level-document.md, "In Studio"). Save writes
//! the level's placements, names, volumes and scripts as the package's `level` item,
//! `levels/<map>.level.toml`, and opening the map reads them back. The
//! paths' recipes lie beside it.
//!
//! A level has one home: the package its document was read from, or the
//! write target at its first save. A map takes one document
//! (`workspace`'s `level` builder), so another package's is named and not
//! shown.
//!
//! Placement edits a package keeps as patches of the scenario are read into
//! the level as it opens ([`level_patches`]), one undo step. The next save
//! writes them with the level and takes the patches out.
use std::collections::BTreeMap;
use std::path::PathBuf;

use ::content::creatures_doc;
use ::content::level_doc::{self, LevelDoc, ScriptsDoc};
use ::content::package::{Kind, Maps};
use ::workspace::level_recordings::{self, BlockChanges};
use ::workspace::level_scripts::{self, Writes};
use ::workspace::patches::Patch;
use scenario_edit::{BlockKind, Command, LevelWrites, Scenario, TagGrown};

use super::patch_store::package_label;
use super::{App, level_patches, package_doc};
use crate::viewport::desk::ToolStore as _;

/// Where the open level is kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LevelFile {
    /// The package that has its document.
    pub package: Option<String>,
    /// Why that document is not the level shown. Save leaves it alone.
    pub unread: Option<String>,
    /// That document, as it was read or last written.
    pub text: Option<String>,
    /// The placement patches read into the level and still in their
    /// packages: each package, and its patches' ids with their text then.
    pub patches: Vec<(String, BTreeMap<String, String>)>,
    /// Where its plants are kept ([`super::plants`]).
    pub plants: super::plants::PlantsFile,
    /// Where its fog is kept ([`super::level_fog`]). The page keeps it as it
    /// is changed.
    #[cfg(feature = "native")]
    pub fog: super::level_fog::FogFile,
    /// Where its flocks are kept ([`super::creatures::file`]).
    pub creatures: super::creatures::file::CreaturesFile,
}

impl LevelFile {
    /// Whether patch `id` of `pkg` is in the level shown.
    pub(super) fn has_patch(&self, pkg: &str, id: &str) -> bool {
        self.patches.iter().any(|(p, read)| p == pkg && read.contains_key(id))
    }
}

/// All of a patch, to tell whether it is the one that was read.
fn patch_text(p: &Patch) -> String {
    serde_json::to_string(p).unwrap_or_default()
}

/// "1 placement patch", "3 placement patches".
fn patches_word(n: usize) -> String {
    if n == 1 { "1 placement patch".to_owned() } else { format!("{n} placement patches") }
}

/// What of a level `doc` keeps, for the line a save says.
fn kept(doc: &LevelDoc) -> String {
    let placed = doc.names.is_some() || !doc.named.is_empty() || !doc.blocks.is_empty();
    let parts = [
        (placed, "placements"),
        (!doc.areas.is_empty(), "areas"),
        (!doc.labels.is_empty(), "AI marks"),
        (doc.encounters.is_some(), "squads"),
        (doc.scripts.is_some(), "scripts"),
        (doc.cameras.is_some(), "camera points"),
        (doc.recordings.is_some(), "recordings"),
    ];
    let has: Vec<&str> = parts.into_iter().filter(|(has, _)| *has).map(|(_, name)| name).collect();
    has.join(" and ")
}

/// The tables of a map's scripts that outgrew it, as a session takes them.
pub(super) fn grown(w: &Writes) -> Vec<TagGrown> {
    let table = w.grown.iter();
    table.map(|g| TagGrown { root: g.root, count: g.count, bytes: g.bytes.clone() }).collect()
}

/// A block of writes as a session takes them: the patches, and what grew.
type Taken = (Vec<(u32, Vec<u8>)>, Vec<TagGrown>);

/// The writes to a map's recordings, as a session takes them.
pub(super) fn recorded(w: BlockChanges) -> Taken {
    let stream = w.grown.into_iter();
    let grown = stream.map(|g| TagGrown { root: g.root, count: g.bytes.len() as u32, bytes: g.bytes });
    (w.patches, grown.collect())
}

/// What a level save did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Did {
    Wrote,
    /// The level is the map's own again: the package no longer has one.
    TookOut,
}

impl App {
    /// Whether the open level's placements go to a package: Studio's do. A
    /// test's document that did not ask for it goes nowhere.
    pub fn level_goes_to_package(&self) -> bool {
        self.edits.uses_target()
    }

    /// What package saves hold, for the messages that name what they do
    /// not.
    pub fn package_holds(&self) -> &'static str {
        if cfg!(not(feature = "native")) {
            "tag edits, placements, areas, AI marks, squads, scripts, camera points, recordings, plants, other maps' things, creatures and level geometry only"
        } else if self.level_goes_to_package() {
            "tag edits, pictures, placements, areas, AI marks, squads, scripts, camera points, recordings, plants, creatures, fog and level geometry only"
        } else {
            "tag edits and level geometry only"
        }
    }

    /// The text of each item of `kind` the enabled local packages have for
    /// `map`, in load order, with its package.
    pub(super) fn level_items(&self, map: &str, kind: Kind) -> Vec<(String, Result<String, String>)> {
        let data = self.data_root();
        let mut out = Vec::new();
        for pkg in self.stack_packages() {
            // A package that does not load is named by the packages list.
            let Ok((loaded, _)) = package_doc::loaded_local(&data, &pkg) else {
                continue;
            };
            for item in &loaded.package.manifest.items {
                if item.kind != kind || !item.maps.takes(map) {
                    continue;
                }
                let source = item.source.as_deref().unwrap_or_default();
                let text = loaded
                    .files
                    .get(source)
                    .ok_or_else(|| format!("{source} is not in the package"))
                    .and_then(|b| std::str::from_utf8(b).map(str::to_owned).map_err(|e| e.to_string()));
                out.push((pkg.clone(), text));
            }
        }
        out
    }

    /// Forget the tags the level was still to have: another map's things and
    /// its own new lights. Each is known by the number that one level gave it.
    pub(super) fn forget_to_come(&mut self) {
        self.lighting_tool.coming.clear();
        self.lighting_tool.own_edits = 0;
        #[cfg(feature = "native")]
        {
            self.lighting_tool.in_play = Default::default();
        }
        self.forget_brought();
    }

    /// Give the map just opened the level its package has, and the
    /// placement patches of the enabled packages. What cannot be shown is
    /// said, and stays in its package as it is.
    pub(super) fn open_saved_level(&mut self) {
        self.level_file = LevelFile::default();
        self.forget_to_come();
        #[cfg(feature = "native")]
        {
            self.fog = Default::default();
            self.creatures.forget_copy();
        }
        // What the packages give the map is without the patches read here.
        self.edits.level_index = None;
        if !self.level_goes_to_package() {
            return;
        }
        if let Some(map) = self.session.map_name().map(str::to_owned) {
            #[cfg(not(feature = "native"))]
            self.expect_copies();
            self.expect_package_lights(&map);
            self.expect_package_takes(&map);
        }
        self.open_level_item();
        self.open_plants_item();
        #[cfg(feature = "native")]
        self.open_fog_item();
        self.open_creatures_item();
        let keep = self.level_file.unread.as_ref().map(|_| "the saved level is not shown");
        self.read_level_patches(keep);
    }

    /// The tags were open before the level: the copies packages make are
    /// known to it by the ids they have there.
    #[cfg(not(feature = "native"))]
    fn expect_copies(&mut self) {
        for (id, _) in self.tags.copies() {
            let Some((group, name)) = self.tags.tag(id).map(|t| (t.group, t.name.clone())) else { continue };
            if !self.session.expect_tag_as(id, group, &name).unwrap_or(true) {
                self.level_notice(format!("{name}, which a package adds, can't be placed on this level: another tag has its number"));
            }
        }
    }

    /// Read the enabled packages' placement patches for the open map into
    /// its level as one undo step, and say so. `keep` says why they stay in
    /// their packages: then they are named and nothing is read.
    pub(super) fn read_level_patches(&mut self, keep: Option<&str>) {
        if !self.level_goes_to_package() {
            return;
        }
        let Some(map) = self.session.map_name().map(str::to_owned) else {
            return;
        };
        let mut lists = Vec::new();
        for pkg in self.stack_packages() {
            // A list that does not read is named by the packages list.
            if let Ok(list) = self.patches_read(&pkg)
                && !list.is_empty()
            {
                lists.push((pkg, list));
            }
        }
        let Some(scenario) = self.session.scenario() else {
            return;
        };
        let read = level_patches::read(scenario, &map, &lists);
        for why in &read.left {
            self.level_notice(format!(
                "{map}: the patches of {why} are not in the level shown. They stay in their package, and the game still gets them"
            ));
        }
        if read.taken.is_empty() {
            return;
        }
        let n = read.count();
        let from = read.taken.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>().join(" and ");
        let refused = match keep {
            Some(why) => Some(why.to_owned()),
            None if read.ops.is_empty() => None,
            None => {
                // One undo order with the tags' steps (`app::map_undo`).
                self.session.share_steps(self.tags.step_clock());
                let command = Command {
                    label: format!("Read {} of {from}", patches_word(n)),
                    ops: read.ops,
                    merge: None,
                };
                self.session.apply_saved_rows(command).err().map(|e| e.to_string())
            }
        };
        if let Some(why) = refused {
            self.level_notice(format!(
                "{map}: {} of {from} not read into the level ({why}). They stay in {from}, and the game still gets them",
                patches_word(n)
            ));
            return;
        }
        // The level's home is the package its placements came from.
        let home = self.level_file.package.get_or_insert_with(|| read.taken[0].0.clone()).clone();
        let said = format!(
            "read {} of {from} into the level. Save writes them with the level in {home} and takes the patches out",
            patches_word(n)
        );
        if read.kinds.contains(&BlockKind::LightFixtures) {
            self.lighting_tool.said = Some(said.clone());
        }
        self.info(format!("{map}: {said}"));
        self.level_file.patches = read
            .taken
            .into_iter()
            .map(|(pkg, ids)| {
                let list = lists.iter().find(|(p, _)| *p == pkg).map_or(&[][..], |(_, l)| l.as_slice());
                let read = list.iter().filter(|p| ids.contains(&p.id));
                let texts = read.map(|p| (p.id.clone(), patch_text(p))).collect();
                (pkg, texts)
            })
            .collect();
        self.edits.level_index = None;
    }

    /// What the open map's own file is written over with for `scripts`,
    /// where `level` says what they name.
    fn compiled_scripts(&self, level: &Scenario, scripts: &ScriptsDoc) -> Result<Writes, String> {
        let source = self.session.source().ok_or("no map is open")?;
        let mut map = source.open().map_err(|e| e.to_string())?;
        level_scripts::lay(&mut map, scripts, &|ty, name| level.script_value(ty, name))
    }

    /// Give the map just opened the level `doc` says, with its scripts
    /// compiled. All of it, or the map stays as it opened.
    fn show_level_doc(&mut self, doc: &LevelDoc) -> Result<(), String> {
        let mut writes = LevelWrites::default();
        if let Some(scripts) = &doc.scripts {
            let level = self.session.level_with(doc).map_err(|e| e.to_string())?;
            let made = self.compiled_scripts(&level, scripts)?;
            writes.scripts = Some((made.patches.clone(), grown(&made)));
        }
        if let Some(recordings) = &doc.recordings {
            let source = self.session.source().ok_or("no map is open")?;
            let mut map = source.open().map_err(|e| e.to_string())?;
            writes.recordings = Some(recorded(level_recordings::lay(&mut map, recordings)?));
        }
        self.session.open_level(doc, writes).map_err(|e| e.to_string())?;
        // The Scripts tool reads them from the level, the recordings too.
        if doc.scripts.is_some() || doc.recordings.is_some() {
            self.scripts.for_rev = None;
        }
        if doc.cameras.is_some() {
            (self.cinematics.for_rev, self.cinematics.read_rev) = (None, None);
        }
        Ok(())
    }

    /// Whether the level's scripts compile against the level as it is now:
    /// a thing they name may have another name since. The build would refuse
    /// the whole package, so the level is not saved then.
    fn check_level_scripts(&self) -> Result<(), String> {
        let Some(level) = self.session.scenario() else { return Ok(()) };
        let Some(scripts) = level.scripts_doc() else { return Ok(()) };
        match self.compiled_scripts(level, scripts) {
            Ok(_) => Ok(()),
            Err(why) => Err(format!("the level: {why}. Change the script or the name it says, then save again")),
        }
    }

    /// Reserve the full paths of the copies the enabled packages make. The
    /// saved level resolves its palette against these paths before the tag
    /// document opens and uses the same IDs.
    #[cfg(feature = "native")]
    fn expect_saved_copies(&mut self, map: &str) {
        for (_, patch) in self.patches_on(map) {
            if patch.new.as_ref().is_some_and(|new| new.like.is_some())
                && let Ok(key) = patch.key()
            {
                let _ = self.session.expect_tag(key.group, &key.path);
            }
        }
        // A vehicle built from a GLB already has an id in the tag overlay.
        // Use it when reading the level's palette, as in the draft.
        self.sync_tags();
        let vehicles: Vec<_> = self.tags.brought().into_iter().flat_map(|m| &m.models)
            .filter_map(|m| Some((m.vehicle()?, m.path.clone()))).collect();
        for (id, path) in vehicles {
            if !self.session.expect_tag_as(id, map::FourCC(*b"vehi"), &path).unwrap_or(false) {
                self.level_notice(format!("The level cannot use {path}: another tag has its number"));
            }
        }
    }

    /// Show the level the enabled packages have for the open map.
    fn open_level_item(&mut self) {
        let Some(map) = self.session.map_name().map(str::to_owned) else {
            return;
        };
        // The documents the enabled local packages have for it, in load
        // order.
        let mut docs = self.level_items(&map, Kind::Level).into_iter();
        let Some((pkg, text)) = docs.next() else {
            return;
        };
        let shown = package_label(&pkg);
        let read = text.clone().and_then(|t| LevelDoc::parse(&t)).and_then(|doc| {
            #[cfg(feature = "native")]
            self.expect_saved_copies(&map);
            self.show_level_doc(&doc)
        });
        match &read {
            Ok(()) => self.info(format!("{map}: the level saved in {shown}")),
            Err(why) => self.level_notice(format!(
                "{map}: the level saved in {shown} is not shown ({why}). Save leaves it as it is"
            )),
        }
        for (other, _) in docs {
            self.level_notice(format!(
                "{map}: {} also has a level for it. A map takes one, so {shown}'s is used",
                package_label(&other)
            ));
        }
        self.level_file = LevelFile {
            package: Some(pkg),
            unread: read.err(),
            text: text.ok(),
            ..LevelFile::default()
        };
    }

    /// Look at where the open level's documents are now, before a save: one
    /// may have been moved to another package, or taken out of its own.
    pub(super) fn settle_level_home(&mut self) {
        let Some(map) = self.session.map_name().map(str::to_owned) else {
            return;
        };
        let file = &self.level_file;
        let level = self.home_now(&map, Kind::Level, &level_doc::file(&map), file.package.as_deref(), file.text.as_deref());
        let flocks = &file.creatures;
        let creatures = self.home_now(&map, Kind::Creatures, &creatures_doc::file(&map), flocks.package.as_deref(), flocks.text.as_deref());
        // One that did not open is no more in the way once it is gone.
        if level.is_none() {
            self.level_file.unread = None;
        }
        if creatures.is_none() {
            self.level_file.creatures.unread = None;
        }
        self.level_file.package = level;
        self.level_file.creatures.package = creatures;
    }

    /// The package that has the document of `kind` for `map` which was read
    /// from `package` as `text`, or was written there: that one, or one that
    /// has the same text for it.
    fn home_now(&self, map: &str, kind: Kind, file: &str, package: Option<&str>, text: Option<&str>) -> Option<String> {
        if let Some(package) = package {
            match package_doc::item_file(&self.data_root(), package, kind, file) {
                Ok(None) => {}
                // A package that does not read says so in the save.
                Ok(Some(_)) | Err(_) => return Some(package.to_owned()),
            }
        }
        let text = text?;
        let there = self.level_items(map, kind).into_iter();
        there.filter(|(_, has)| has.as_deref() == Ok(text)).map(|(pkg, _)| pkg).next()
    }

    /// The recipe file of the open level's paths in its package.
    pub(super) fn level_paths_file(&self) -> Option<PathBuf> {
        self.tool_store().level_paths_file(self.session.map_name()?)
    }

    /// Save what was changed of the open level ([`kept`]) as a level
    /// document: in the package that has it, else in `target`. The
    /// patches read into it leave their packages then. Answers what to say
    /// of it; none when there was nothing to write.
    pub(super) fn save_level(&mut self, target: &str) -> Result<Option<String>, String> {
        let saved = self.save_level_item(target)?;
        let mut said: Vec<String> = saved.into_iter().collect();
        for (pkg, read) in std::mem::take(&mut self.level_file.patches) {
            // One changed since it was read has something the level does not.
            let (mut out_of, mut changed) = (0, Vec::new());
            let out = self.patches_edit(&pkg, |list| {
                list.retain(|p| match read.get(&p.id) {
                    Some(text) if *text == patch_text(p) => {
                        out_of += 1;
                        false
                    }
                    Some(_) => {
                        changed.push(p.id.clone());
                        true
                    }
                    None => true,
                });
                Ok(())
            });
            match out {
                Ok(_) => {
                    if out_of > 0 {
                        said.push(format!("took {} out of {pkg}", patches_word(out_of)));
                    }
                    if !changed.is_empty() {
                        self.notice(format!(
                            "{} of {pkg} changed after the level read it, so it stays in {pkg} and the game still gets it",
                            changed.join(", ")
                        ));
                    }
                }
                Err(e) => {
                    let n = patches_word(read.len());
                    self.level_file.patches.push((pkg.clone(), read));
                    said.push(format!(
                        "{n} could not be taken out of {pkg} ({e}). The level has them too, so the game would get them twice: save again"
                    ));
                }
            }
        }
        let said = (!said.is_empty()).then(|| said.join("; "));
        if self.level_file.patches.is_empty() { Ok(said) } else { Err(said.unwrap_or_default()) }
    }

    /// [`Self::save_level`]'s document.
    fn save_level_item(&mut self, target: &str) -> Result<Option<String>, String> {
        let map = self.session.map_name().ok_or("no map is open")?.to_owned();
        self.check_level_scripts()?;
        let doc = self.session.level_doc().map_err(|e| e.to_string())?;
        let home = self.level_file.package.clone();
        if doc.is_none() && home.is_none() {
            return Ok(None);
        }
        if home.is_none()
            && let Some((other, _)) = self.level_items(&map, Kind::Level).first()
        {
            let other = package_label(other);
            return Err(format!(
                "the placements: {other} already has a level for {map}, which is not the one shown. Open {map} again to edit it"
            ));
        }
        let pkg = home.unwrap_or_else(|| target.to_owned());
        let shown = package_label(&pkg);
        if let Some(why) = &self.level_file.unread {
            // The level shown is the map's own: with no edits there is
            // nothing to save, and the package keeps what it has.
            return match doc {
                None => Ok(None),
                Some(_) => Err(format!(
                    "the placements: {shown} has a level for {map} that did not open ({why}), and saving would replace it. Take its level item out of {shown} first"
                )),
            };
        }
        let did = if doc.is_some() {
            Did::Wrote
        } else {
            Did::TookOut
        };
        let what = doc.as_ref().map(kept).unwrap_or_default();
        let text = doc.map(|d| d.to_toml()).transpose()?.unwrap_or_default();
        let data = self.data_root();
        if pkg == super::patch_store::SCRATCH {
            package_doc::ensure_unsorted(&data).map_err(|e| e.to_string())?;
        }
        let maps = Maps::Names(vec![map.clone()]);
        let changed = package_doc::put_item_file(
            &data,
            &pkg,
            Kind::Level,
            &level_doc::file(&map),
            maps,
            &text,
        )
        .map_err(|e| e.to_string())?;
        self.level_file.package = Some(pkg.clone());
        self.level_file.text = Some(text);
        if changed {
            self.packages_changed();
        }
        let baked = self.paths_unsaved();
        let recipes = self.paths_now();
        if let Some(file) = self.level_paths_file() {
            if !self.paths_saved(&file, &recipes) {
                return Err(format!(
                    "the paths' recipes, which could not be written to {}",
                    file.display()
                ));
            }
            self.paths_landed(&recipes);
        }
        if did == Did::TookOut {
            self.level_file.package = None;
            self.level_file.text = None;
        }
        if !changed && baked {
            return Ok(Some(format!("saved {map}'s paths in {shown}")));
        }
        Ok(changed.then(|| match did {
            Did::Wrote => format!("saved {map}'s {what} in {shown}"),
            Did::TookOut => {
                format!("{map} is as the map has it again: took its level out of {shown}")
            }
        }))
    }
}

#[cfg(test)]
#[path = "level_file_tests.rs"]
pub(super) mod tests;
