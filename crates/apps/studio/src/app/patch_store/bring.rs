//! "New from this" and "Bring into" (docs/tools/workspace/tag-workspace.md, "New
//! and take"): a copy of a tag as a new tag, and a tag taken from one map
//! into maps that lack it, each written as a patch in the write target.
//!
//! [`App::bring_preview`] resolves the patch over the maps and counts the
//! closure of each map it applies to ([`workspace::reach`]) without
//! writing anything; [`App::bring_write`] writes the patch only when the
//! closure of every such map can be written. The edit strip shows the
//! preview (`ui::patches::bring_strip`).
use std::collections::BTreeSet;

use ::tags::repo::{TagKey, TagRepo};
use ::workspace::edits::{key_text, parse_key};
use ::workspace::patches::{self, Patch, Receipt, Resolution};
use ::workspace::reach::{self, Reach};
use content::package::Maps;
use serde_json::{Value, json};

use crate::App;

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
}

impl Preview {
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
    /// The closure counted by **Count**: the preview, or why it cannot be.
    pub preview: Option<Result<Preview, String>>,
}

impl BringOpen {
    pub fn new(tag: &str, copy: bool, text: String) -> Self {
        Self {
            tag: tag.to_owned(),
            copy,
            text,
            preview: None,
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

    /// The map that holds `tag` as its main content, preferring `prefer`:
    /// what a take comes from when none is named.
    pub fn bring_donor(&mut self, tag: &TagKey, prefer: Option<&str>) -> Result<String, String> {
        let world = self
            .tree_world()
            .ok_or_else(|| "the Index is not ready (no tree, or it is still building)".to_owned())?;
        let holds = |m: &str| {
            world
                .maps
                .get(m)
                .is_some_and(|i| i.tags.get(tag).is_some_and(Option::is_none))
        };
        if let Some(p) = prefer {
            return Ok(p.to_owned());
        }
        world
            .maps
            .keys()
            .find(|m| holds(m))
            .cloned()
            .ok_or_else(|| format!("no map holds {} as its main content", key_text(tag)))
    }

    /// A take of `tag` from `from` into `maps`, previewed.
    pub fn bring_preview_take(
        &mut self,
        pkg: &str,
        tag: &TagKey,
        from: &str,
        maps: Maps,
    ) -> Result<Preview, String> {
        let id = patches::next_id(&self.patches_read(pkg)?);
        let patch = Patch::take(&id, &key_text(tag), from, None, maps)?;
        self.bring_preview(pkg, patch)
    }

    /// A copy of `like` as new tag `to` (a path), previewed.
    pub fn bring_preview_copy(
        &mut self,
        pkg: &str,
        like: &TagKey,
        to: &str,
        maps: Maps,
    ) -> Result<Preview, String> {
        let id = patches::next_id(&self.patches_read(pkg)?);
        let patch = Patch::new_from(&id, &key_text(like), to, maps)?;
        self.bring_preview(pkg, patch)
    }

    /// `patch` resolved over the maps and each applying map's closure
    /// counted. Nothing is written.
    pub fn bring_preview(&mut self, pkg: &str, patch: Patch) -> Result<Preview, String> {
        let world = self
            .tree_world()
            .ok_or_else(|| "the Index is not ready (no tree, or it is still building)".to_owned())?;
        let resolution = self
            .patch_resolutions(std::slice::from_ref(&patch))?
            .into_iter()
            .next()
            .map(|(_, r)| r)
            .ok_or_else(|| "the patch has no resolution".to_owned())?;
        let root = self.tags_root();
        let key = patch.key()?;
        let mut closure = Vec::new();
        for m in resolution.applying() {
            let held: BTreeSet<TagKey> = world
                .maps
                .get(&m)
                .map(|i| i.tags.keys().cloned().collect())
                .unwrap_or_default();
            let r = if let Some(t) = &patch.take {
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
        })
    }

    /// Count the closure of the strip's open bring into its `preview`, over
    /// the open level.
    pub fn bring_count(&mut self) {
        let Some(open) = self.patch_state.bring.clone() else { return };
        let pkg = self.patch_package(None);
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
        if let Some(b) = &mut self.patch_state.bring {
            b.preview = Some(result);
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
        let patch = preview.patch.clone();
        self.patches_edit(&preview.package, |list| {
            if list.iter().any(|p| p.id == patch.id) {
                return Err(format!("patch {} was written meanwhile: ask again", patch.id));
            }
            list.push(patch);
            Ok(())
        })
    }
}
