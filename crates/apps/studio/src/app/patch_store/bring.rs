//! "New from this" and "Bring into" (docs/tools/workspace/tag-workspace.md, "New
//! and take"): a copy of a tag as a new tag, and a tag taken from one map
//! into maps that lack it, each written as a patch in the write target.
//!
//! [`App::bring_preview`] resolves the patch over the maps and counts the
//! closure of each map it applies to ([`workspace::reach`]) without
//! writing anything; [`App::bring_write`] writes the patch only when the
//! closure of every such map can be written. The dialog shows the
//! preview (`ui::bring`).
//!
//! A take's donor may be a converted Halo 1 or Halo 3 level, named by its
//! map name (`halo3_guardian`): its closure is the one the build reads
//! (`workspace::donor::reach`, the level's own copies), with the store's
//! named conversion errors added as blockers
//! ([`crate::app::cross_game`]). The preview keeps the donor's store
//! revision ([`cross_game::Donation`]), and a write after the store moved is
//! refused, so what was counted is what is written.
use std::collections::BTreeSet;
use std::sync::Arc;

use ::tags::repo::{TagKey, TagRepo};
use ::workspace::edits::{key_text, parse_key};
use ::workspace::patches::{self, MapInfo, Patch, Receipt, Resolution, World};
use ::workspace::reach::{self, Reach};
use content::package::{MapScope, Maps};
use serde_json::{Value, json};

use crate::App;
use crate::app::cross_game;
use crate::app::side_reads::Behind;

/// What was asked, before anything is written.
#[derive(Clone, Debug)]
pub struct Preview {
    /// The write target.
    pub package: String,
    /// The patch that would be written, under the id it would take.
    pub patch: Patch,
    /// Where it stands over the maps it names.
    pub resolution: Resolution,
    /// The closure of each map it applies to, in map order.
    pub closure: Vec<(String, Reach)>,
    /// A take's converted donor, as read.
    pub donor: Option<cross_game::Donation>,
}

impl Preview {
    pub(crate) fn destination(&self) -> &str {
        &self.package
    }

    /// Keep the full resolution and converted donor details in the tooltip.
    pub(crate) fn details(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(take) = &self.patch.take {
            lines.push(format!("From {}", take.from));
        }
        for (map, reach) in &self.closure {
            let added = crate::app::frame::plural(reach.added_count(), "tag", "tags");
            let held = crate::app::frame::plural(reach.held_count(), "tag", "tags");
            lines.push(format!("{map} adds {added} and reuses {held}."));
            lines.extend(reach.notes.iter().cloned());
        }
        lines
    }

    /// What stops the write, each named: no map applies, or a closure holds
    /// a blocker.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.resolution.applying().is_empty() {
            let why: Vec<String> = self
                .resolution
                .skipped()
                .into_iter()
                .map(|(m, why)| format!("{m}: {why}"))
                .collect();
            out.push(if why.is_empty() {
                "no map applies: every map named lacks the tag or holds it".to_owned()
            } else {
                format!("no map applies ({})", why.join("; "))
            });
        }
        for (m, r) in &self.closure {
            out.extend(r.blockers.iter().map(|b| format!("{m}: {b}")));
        }
        out
    }

    pub fn ok(&self) -> bool {
        self.problems().is_empty()
    }

    /// The strip's text: the count line, then the closure of each map.
    pub fn text(&self) -> String {
        let what = match (&self.patch.take, &self.patch.new) {
            (Some(t), _) => format!("BRING INTO  {} from [{}]", self.patch.tag, t.from),
            (_, Some(_)) => format!("NEW TAG  {}", self.patch.tag),
            _ => self.patch.tag.clone(),
        };
        let mut s = format!(
            "{what}  package [{}]  maps [{}]  {}",
            self.package,
            self.patch.maps_word(),
            self.resolution.summary()
        );
        if let Some(d) = &self.donor {
            s.push_str(&format!(
                "\n  {}; reads {}; {} sandbox",
                d.label(),
                d.copy.as_deref().map_or("the main file".to_owned(), |v| format!("variant {v}")),
                d.sandbox
            ));
        }
        for (m, r) in &self.closure {
            for n in &r.notes {
                s.push_str(&format!("\n  {m}: note: {n}"));
            }
        }
        for (m, r) in &self.closure {
            s.push_str(&format!("\n  {m}: {}", r.summary()));
        }
        for p in self.problems() {
            s.push_str(&format!("\n  cannot write: {p}"));
        }
        s
    }

    pub fn json(&self) -> Value {
        json!({
            "package": self.package,
            "patch": {
                "id": self.patch.id,
                "label": self.patch.label,
                "tag": self.patch.tag,
                "op": self.patch.op().map_or("none", |o| o.word()),
                "maps": serde_json::to_value(&self.patch.maps).unwrap_or(Value::Null),
                "maps_text": self.patch.maps_word(),
                "effect": self.patch.effect(),
            },
            "resolution": super::resolution_json(&self.patch, &self.resolution),
            "closure": self.closure.iter().map(|(m, r)| json!({
                "map": m,
                "summary": r.summary(),
                "added": r.added_count(),
                "held": r.held_count(),
                "raw_bytes": r.raw_bytes(),
                "ok": r.ok(),
                "blockers": r.blockers,
                "notes": r.notes,
                "tags": r.tags,
            })).collect::<Vec<_>>(),
            "donor": self.donor.as_ref().map(cross_game::Donation::json),
            "ok": self.ok(),
            "problems": self.problems(),
            "text": self.text(),
        })
    }
}

/// A bring the edit strip is asking about.
#[derive(Clone, Debug)]
pub struct BringOpen {
    /// The tag it starts from, `<group>:<path>`.
    pub tag: String,
    /// "New from this" (the text is the new path); else "Bring into" (the
    /// text is the map it is taken from).
    pub copy: bool,
    /// What the user typed.
    pub text: String,
    /// Known source levels when opened from a converted search result.
    pub(crate) donors: Vec<String>,
    /// The destination of this copy only. An unopened form uses the working package.
    pub(crate) package: Option<String>,
    pub(crate) destination: crate::app::new_asset::PackageDraft,
    /// The closure counted by **Count**: the preview, or why it cannot be.
    pub preview: Option<Result<Preview, String>>,
    /// **Count** was pressed while the levels' tags were still being read:
    /// it counts once they are in ([`App::bring_wait`]). It says how far
    /// they are.
    pub(crate) waits: Option<String>,
}

impl BringOpen {
    pub fn new(tag: &str, copy: bool, text: String) -> Self {
        Self {
            tag: tag.to_owned(),
            copy,
            text,
            donors: Vec::new(),
            package: None,
            destination: Default::default(),
            preview: None,
            waits: None,
        }
    }
}

/// The repository as `map` reads it: its variants, else the main files.
fn repo_for(root: &std::path::Path, map: &str) -> Result<TagRepo, String> {
    TagRepo::for_map(root, map)
        .or_else(|_| TagRepo::open(root))
        .map_err(|e| e.to_string())
}

impl App {
    /// The maps a bring goes to when none are named: the open level.
    pub fn bring_default_maps(&self) -> Result<Maps, String> {
        self.loaded_map()
            .map(|m| Maps::Names(vec![m.to_owned()]))
            .ok_or_else(|| "maps: no level is open, so name the maps to bring the tag into".to_owned())
    }

    /// Whether the tags of the levels are still being read off the disc or
    /// put in the Index: what needs them waits, and is done once they are in.
    pub(crate) fn levels_being_read(&self) -> bool {
        self.index_now().is_none() && (self.workspace.reads() || self.index_status()["state"] == "building")
    }

    /// Why there is no world of the levels' tags yet, and how far they are.
    fn levels_unread(&self) -> String {
        let status = self.index_status();
        if self.levels_being_read() {
            return match (status["maps_done"].as_u64(), status["maps_total"].as_u64()) {
                (Some(done), Some(of)) if of > 0 => format!("The levels' tags are still being read ({done} of {of})"),
                _ => "The levels' tags are still being read".to_owned(),
            };
        }
        match status["error"].as_str() {
            Some(why) => format!("The levels' tags did not read: {why}"),
            None => "The levels' tags are not on this computer: open the Halo 2 disc and they are read".to_owned(),
        }
    }

    /// The tree as a world, or why there is none yet.
    pub(super) fn world_read(&mut self) -> Result<Arc<World>, String> {
        if let Some(world) = self.tree_world() {
            return Ok(world);
        }
        self.reads.behind = self.levels_being_read().then_some(Behind::Index);
        Err(self.levels_unread())
    }

    /// The map that holds `tag` as its main content, preferring `prefer`:
    /// what a take comes from when none is named. A converted game's tag no
    /// Halo 2 map holds comes from the converted level that holds it
    /// cleanly, by its map name (`halo3_guardian`); `prefer` may name that
    /// level by its stem. A level whose copy did not convert cleanly is the
    /// error, with the converter's reason.
    pub fn bring_donor(&mut self, tag: &TagKey, prefer: Option<&str>) -> Result<String, String> {
        let world = self.world_read()?;
        let holds = |m: &str| {
            world
                .maps
                .get(m)
                .is_some_and(|i| i.tags.get(tag).is_some_and(Option::is_none))
        };
        let converted = cross_game::is_converted(tag).then(|| self.converted_tags());
        if let Some(p) = prefer {
            let halo2 = world.maps.keys().any(|m| m.eq_ignore_ascii_case(p));
            if !halo2 && let Some(c) = &converted {
                return c.clean_donor(tag, Some(p)).map(cross_game::Provenance::map_name);
            }
            return Ok(p.to_owned());
        }
        if let Some(m) = world.maps.keys().find(|m| holds(m)) {
            return Ok(m.clone());
        }
        match converted {
            Some(c) if c.tags.contains_key(tag) => c.clean_donor(tag, None).map(cross_game::Provenance::map_name),
            _ => Err(format!("no map holds {} as its main content", key_text(tag))),
        }
    }

    /// A take of `tag` from `from` into `maps`, previewed. A converted
    /// donor's patch is labelled with where it comes from.
    pub fn bring_preview_take(
        &mut self,
        pkg: &str,
        tag: &TagKey,
        from: &str,
        maps: Maps,
    ) -> Result<Preview, String> {
        let id = patches::next_id(&self.patches_read(pkg)?);
        let patch = Patch::take(&id, &key_text(tag), from, None, maps)?;
        let mut preview = self.bring_preview(pkg, patch)?;
        if let Some(d) = &preview.donor {
            preview.patch.label = Some(d.label());
        }
        Ok(preview)
    }

    /// A copy of `like` as new tag `to` (a path in the package's own
    /// folder), previewed.
    pub fn bring_preview_copy(
        &mut self,
        pkg: &str,
        like: &TagKey,
        to: &str,
        maps: Maps,
    ) -> Result<Preview, String> {
        let id = patches::next_id(&self.patches_read(pkg)?);
        let to = self.own_path_shown(Some(pkg), to)?;
        let patch = Patch::new_from(&id, &key_text(like), &to, maps)?;
        self.bring_preview(pkg, patch)
    }

    /// `world` with the open map in it, when `maps` is that map alone and the
    /// tree has none of its name: one made here holds what it was built with.
    fn world_with_open(&mut self, world: Arc<World>, maps: &Maps) -> Arc<World> {
        let Maps::Names(names) = maps else { return world };
        let Some(open) = self.loaded_map().map(str::to_owned) else { return world };
        let held = |world: &World| world.maps.keys().chain(world.forks.keys()).any(|m| m.eq_ignore_ascii_case(&open));
        if !matches!(&names[..], [one] if one.eq_ignore_ascii_case(&open)) || held(&world) {
            return world;
        }
        self.sync_tags();
        let tags = self.tags.tags().iter().map(|t| (TagKey::new(t.group, &t.name), None)).collect();
        let mut with = World::clone(&world);
        with.maps.insert(names[0].clone(), MapInfo { class: MapScope::Shared, tags });
        Arc::new(with)
    }

    /// `patch` resolved over the maps and each applying map's closure
    /// counted. Nothing is written.
    pub fn bring_preview(&mut self, pkg: &str, patch: Patch) -> Result<Preview, String> {
        let world = self.world_read()?;
        let world = self.world_with_open(world, &patch.maps);
        let mut guard = self.guard_for(true);
        let resolution = patches::resolve_after(&patch, &world, &patches::Made::default(), &mut *guard)?;
        drop(guard);
        // Two items that make one tag turn the whole package off for a map.
        let made = self.patches_read(pkg)?;
        let makes = |m: &String| {
            made.iter().any(|p| {
                p.on && (p.new.is_some() || p.take.is_some()) && p.tag.eq_ignore_ascii_case(&patch.tag) && p.maps.takes(m)
            })
        };
        if let Some(map) = resolution.applying().iter().find(|m| makes(m)) {
            return Err(format!("the package makes {} for {map} already: change that one, or give this another path", patch.tag));
        }
        let root = self.tags_root();
        let key = patch.key()?;
        // A take from a converted level: the level read once, its fault
        // named before anything is counted.
        let donor = match &patch.take {
            Some(t) if !world.maps.keys().any(|m| m.eq_ignore_ascii_case(&t.from)) => {
                ::workspace::donor::find(&root, &t.from)?
            }
            _ => None,
        };
        let converted = donor.as_ref().map(|_| self.converted_tags());
        let donation = match (&donor, &converted) {
            (Some(d), Some(c)) => {
                let from = c.clean_donor(&key, Some(&d.name))?.clone();
                Some(cross_game::Donation::of(from, d, &key))
            }
            _ => None,
        };
        let mut closure = Vec::new();
        for m in resolution.applying() {
            let held: BTreeSet<TagKey> = world
                .maps
                .get(&m)
                .map(|i| i.tags.keys().cloned().collect())
                .unwrap_or_default();
            let r = if let (Some(d), Some(c), Some(n)) = (&donor, &converted, &donation) {
                let held = world.maps.get(&m).map(|i| i.tags.clone()).unwrap_or_default();
                let mut r = ::workspace::donor::reach(&root, d, &key, &m, &held)?;
                r.blockers.extend(c.closure_problems(&n.from, &r));
                r
            } else if let Some(t) = &patch.take {
                let mut src = repo_for(&root, &t.from)?;
                reach::reach(&mut src, std::slice::from_ref(&key), &held)?
            } else if let Some(like) = patch.new.as_ref().and_then(|n| n.like.as_deref()) {
                let like = parse_key(like)?;
                let mut src = repo_for(&root, &m)?;
                reach::copy_reach(&mut src, &like, &key, &held)?
            } else {
                return Err("a bring is a take or a copy".to_owned());
            };
            closure.push((m, r));
        }
        Ok(Preview {
            package: pkg.to_owned(),
            patch,
            resolution,
            closure,
            donor: donation,
        })
    }

    /// Count the closure of the strip's open bring into its `preview`, over
    /// the open level.
    pub fn bring_count(&mut self) {
        let Some(open) = self.patch_state.bring.clone() else { return };
        let pkg = self.patch_package(open.package.as_deref());
        self.reads.behind = None;
        let result = (|| {
            let key = parse_key(&open.tag)?;
            let maps = self.bring_default_maps()?;
            if open.copy {
                self.bring_preview_copy(&pkg, &key, &open.text, maps)
            } else {
                let from = self.bring_donor(&key, Some(open.text.trim()).filter(|t| !t.is_empty()))?;
                self.bring_preview_take(&pkg, &key, &from, maps)
            }
        })();
        let waits = self.reads.behind.take().is_some();
        if let Some(b) = &mut self.patch_state.bring {
            (b.preview, b.waits) = match result {
                Err(why) if waits => (None, Some(why)),
                result => (Some(result), None),
            };
        }
    }

    /// Count what waited for the levels' tags once they are in, and until
    /// then say how far they are.
    pub(crate) fn bring_wait(&mut self) {
        if self.patch_state.bring.as_ref().is_none_or(|b| b.waits.is_none()) {
            return;
        }
        if !self.levels_being_read() {
            return self.bring_count();
        }
        let how_far = self.levels_unread();
        if let Some(b) = &mut self.patch_state.bring {
            b.waits = Some(how_far);
        }
    }

    /// Write the strip's open bring when its closure was counted and holds.
    pub fn bring_finish(&mut self) -> Result<(), String> {
        let Some(Ok(preview)) = self.patch_state.bring.as_ref().and_then(|b| b.preview.clone()) else {
            return Err("count the closure first".to_owned());
        };
        self.bring_write(&preview)?;
        self.patch_state.bring = None;
        Ok(())
    }

    /// Write a preview's patch into its package, when nothing stops it.
    pub fn bring_write(&mut self, preview: &Preview) -> Result<(Vec<Patch>, Receipt), String> {
        let problems = preview.problems();
        if !problems.is_empty() {
            return Err(problems.join("; "));
        }
        if let Some(why) = preview.donor.as_ref().and_then(|d| d.stale(&self.tags_root())) {
            return Err(why);
        }
        let patch = preview.patch.clone();
        let written = self.patches_edit(&preview.package, |list| {
            if list.iter().any(|p| p.id == patch.id) {
                return Err(format!("patch {} was written meanwhile: ask again", patch.id));
            }
            list.push(patch);
            Ok(())
        })?;
        if preview.patch.new.is_some()
            && let Err(why) = self.open_new_copy(&preview.package, &preview.patch.id)
        {
            self.notice(format!("{} is in the package, and in the level once it is opened again: {why}", preview.patch.tag));
        }
        // One the level can place is placed from here on, with no reopening.
        if self.kept_in_package()
            && let Some(map) = self.session.map_name().map(str::to_owned)
        {
            self.expect_package_takes(&map);
        }
        Ok(written)
    }
}
