//! The package stack of the global bar (docs/apps/studio/frame.md, "The
//! global bar"; docs/tools/workspace/tag-workspace.md, "Packages"): the packages
//! in load order with each one's switch, its patches and what overrides what;
//! turning a package or a patch on or off, moving it in the order, sending it
//! as a `.h2pkg` and receiving one.
//!
//! A toggle or a move rewrites `set.toml` and rebuilds what the package's
//! patches lower to (`App::patches_write` for a patch); the answer says which
//! maps the package reaches and which of its patches are `live` and which
//! need a `reload`. The game keeps what it has until the map is reloaded, so
//! each changed patch is listed as waiting (`PatchState::waiting`): the bar
//! says "N changes wait on a reload" and **Reload map** clears them
//! ([`App::map_reloaded`]).
//!
//! An import is read and checked first (`package_doc::archive::read`) and
//! put through the preflight over the tree's maps
//! ([`App::patch_preflight`]); only **Import** writes it, and what it writes
//! is off until it is ticked.
use std::collections::BTreeSet;
#[cfg(feature = "native")]
use std::path::Path;
use std::path::PathBuf;

use ::workspace::patches::{Patch, Preflight};
use content::package::{MapScope, Maps};
use serde_json::{Value, json};

use super::App;
use super::package_doc::{self, archive::{self, Archive}};

/// An archive read and waiting for **Import**.
#[derive(Debug, Clone)]
pub struct ImportOpen {
    pub path: PathBuf,
    pub archive: Archive,
    /// Over the tree's maps; none when the archive has no patches.
    pub preflight: Option<Preflight>,
    /// Whether the tree's maps and guards were there to say it.
    pub tree: bool,
    /// Packages it `requires` that are not here.
    pub requires_missing: Vec<String>,
}

impl ImportOpen {
    pub fn json(&self) -> Value {
        let p = self.preflight.as_ref();
        json!({
            "path": self.path,
            "package": self.archive.brief(),
            "summary": p.map_or_else(|| "no patches".to_owned(), |p| p.summary.clone()),
            "tree": self.tree,
            "patches": p.map_or(0, |p| p.patches),
            "maps_applied": p.map_or(0, |p| p.maps_applied),
            "skipped": p.map_or_else(Vec::new, |p| p.skipped.iter()
                .map(|(m, id, why)| json!({"map": m, "patch": id, "why": why})).collect()),
            "lacking": p.map_or_else(Vec::new, |p| p.lacking.iter()
                .map(|(m, id)| json!({"map": m, "patch": id})).collect()),
            "requires_missing": self.requires_missing,
            "replaces": self.archive.exists,
        })
    }
}

/// One package of the stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackRow {
    pub id: String,
    pub name: String,
    pub on: bool,
    /// Why it is off, when it is not by the user's switch.
    pub why: Option<String>,
    pub builtin: bool,
    pub always_on: bool,
    pub target: bool,
    pub patches_on: usize,
    pub patches_total: usize,
}

/// A field two packages both set over maps they share: the later package in
/// the order wins it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Override {
    pub tag: String,
    pub path: String,
    pub winner: (String, String),
    pub loser: (String, String),
}

fn maps_meet(a: &Maps, b: &Maps) -> bool {
    match (a, b) {
        (Maps::Scope(MapScope::All), _) | (_, Maps::Scope(MapScope::All)) => true,
        (Maps::Scope(x), Maps::Scope(y)) => x == y,
        (Maps::Names(x), Maps::Names(y)) => x.iter().any(|n| y.iter().any(|m| m.eq_ignore_ascii_case(n))),
        // A class and a list: they may share a map, and the list's maps are
        // not known here.
        _ => true,
    }
}

/// The fields `(package, patches)` in load order set twice over maps they
/// share, later wins.
pub fn overrides(stack: &[(String, Vec<Patch>)]) -> Vec<Override> {
    let mut out = Vec::new();
    for (i, (later, later_patches)) in stack.iter().enumerate() {
        for (earlier, earlier_patches) in &stack[..i] {
            for l in later_patches.iter().filter(|p| p.on) {
                for e in earlier_patches.iter().filter(|p| p.on && p.tag == l.tag) {
                    if !maps_meet(&l.maps, &e.maps) {
                        continue;
                    }
                    for line in &l.set {
                        if e.set.iter().any(|x| x.path == line.path) {
                            out.push(Override {
                                tag: l.tag.clone(),
                                path: line.path.clone(),
                                winner: (later.clone(), l.id.clone()),
                                loser: (earlier.clone(), e.id.clone()),
                            });
                        }
                    }
                }
            }
        }
    }
    out
}

impl App {
    /// The packages in load order (on ones first, then the off ones by id),
    /// each with its patch counts.
    pub fn package_stack(&mut self) -> Vec<StackRow> {
        let target = self.patch_package(None);
        let listed = self.package_set().listed.clone();
        listed
            .into_iter()
            .map(|l| {
                let local = l.dir.is_some();
                let list = if local { self.patches_read(&l.id).unwrap_or_default() } else { Vec::new() };
                StackRow {
                    target: local && l.id == target,
                    builtin: !local,
                    patches_on: list.iter().filter(|p| p.on).count(),
                    patches_total: list.len(),
                    id: l.id,
                    name: l.name,
                    on: l.on,
                    why: l.why,
                    always_on: l.always_on,
                }
            })
            .collect()
    }

    /// What the packages that are on override each other with, in load
    /// order: the loser is named on both patches.
    pub fn stack_overrides(&mut self) -> Vec<Override> {
        let on: Vec<String> = self
            .package_set()
            .listed
            .iter()
            .filter(|l| l.on && l.dir.is_some())
            .map(|l| l.id.clone())
            .collect();
        let stack: Vec<(String, Vec<Patch>)> = on
            .into_iter()
            .map(|id| {
                let list = self.patches_read(&id).unwrap_or_default();
                (id, list)
            })
            .collect();
        overrides(&stack)
    }

    /// The stack as the API shows it.
    pub fn stack_json(&mut self) -> Value {
        let rows = self.package_stack();
        let overrides = self.stack_overrides();
        let waiting: Vec<Value> = self
            .patch_state
            .waiting
            .iter()
            .map(|((pkg, id), class)| json!({"package": pkg, "patch": id, "effect": class}))
            .collect();
        json!({
            "write_target": self.patch_package(None),
            "packages": rows.iter().map(|r| json!({
                "id": r.id, "name": r.name, "on": r.on, "why": r.why,
                "builtin": r.builtin, "always_on": r.always_on, "target": r.target,
                "patches": {"on": r.patches_on, "total": r.patches_total},
            })).collect::<Vec<_>>(),
            "overrides": overrides.iter().map(|o| json!({
                "tag": o.tag, "path": o.path,
                "winner": {"package": o.winner.0, "patch": o.winner.1},
                "loser": {"package": o.loser.0, "patch": o.loser.1},
            })).collect::<Vec<_>>(),
            "waiting": waiting,
            "waiting_count": self.patch_state.waiting.len(),
        })
    }

    /// How many changes the running game does not have yet.
    pub fn waiting_count(&self) -> usize {
        self.patch_state.waiting.len()
    }

    /// The map was reloaded: nothing waits.
    pub fn map_reloaded(&mut self) {
        self.patch_state.waiting.clear();
    }

    /// The maps package `id` reaches and how its patches that are on take
    /// effect; each of them waits on a reload.
    pub(crate) fn changed_package(&mut self, id: &str) -> Value {
        let list = self.patches_read(id).unwrap_or_default();
        let mut live = 0;
        let mut reload = 0;
        for p in list.iter().filter(|p| p.on) {
            let class = p.effect();
            if class == "live" {
                live += 1;
            } else {
                reload += 1;
            }
            self.patch_state
                .waiting
                .insert((id.to_owned(), p.id.clone()), class);
        }
        let maps: BTreeSet<String> = self
            .patch_receipt(id)
            .map(|r| {
                r.maps
                    .iter()
                    .filter(|(_, m)| !m.applies.is_empty())
                    .map(|(name, _)| name.clone())
                    .collect()
            })
            .unwrap_or_default();
        json!({"live": live, "reload": reload, "maps": maps})
    }

    /// Switch package `id` on or off. The set is written, the packages are
    /// read again, and the answer carries the effect on the maps it reaches.
    pub fn stack_toggle(&mut self, id: &str, on: bool) -> Result<Value, String> {
        let mut reply = package_doc::enable(&self.data_root(), id, on).map_err(|e| e.to_string())?;
        self.packages_changed();
        reply["effect"] = self.changed_package(id);
        Ok(reply)
    }

    /// Move package `id` by `delta` places in the order (negative: earlier).
    pub fn stack_move(&mut self, id: &str, delta: i32) -> Result<Value, String> {
        let mut ids: Vec<String> = self.package_set().listed.iter().map(|l| l.id.clone()).collect();
        let at = ids
            .iter()
            .position(|i| i == id)
            .ok_or_else(|| format!("no package {id:?}"))?;
        let to = (at as i64 + i64::from(delta)).clamp(0, ids.len() as i64 - 1) as usize;
        let one = ids.remove(at);
        ids.insert(to, one);
        let mut reply = package_doc::order(&self.data_root(), &ids).map_err(|e| e.to_string())?;
        self.packages_changed();
        reply["effect"] = self.changed_package(id);
        Ok(reply)
    }

    /// Hands the visitor package `id` as a `.h2pkg` file. Refused, as
    /// there, for one with parts made from the disc: it stays in the page.
    #[cfg(not(feature = "native"))]
    pub fn download_h2pkg(&mut self, id: &str) -> Result<String, String> {
        if id == super::patch_store::SCRATCH {
            return Err(super::patch_store::UNSORTED_OFF.to_owned());
        }
        let bytes = archive::pack(&self.data_root(), None, id).map_err(|e| e.to_string())?;
        let name = format!("{id}.{}", ::workspace::h2pkg::EXT);
        self.start.ask(crate::web::start::Ask::Download { name: name.clone(), bytes });
        Ok(name)
    }

    /// Package `id` as a `.h2pkg` file: `out`, else
    /// `<data>/exports/<id>.h2pkg`. Answers the path.
    #[cfg(feature = "native")]
    pub fn export_h2pkg(&mut self, id: &str, out: Option<&Path>) -> Result<PathBuf, String> {
        if id == super::patch_store::SCRATCH {
            return Err(super::patch_store::UNSORTED_OFF.to_owned());
        }
        let data = self.data_root();
        let bytes = archive::pack(&data, Some(&self.tags_root()), id).map_err(|e| e.to_string())?;
        let path = out.map_or_else(
            || data.join("exports").join(format!("{id}.{}", ::workspace::h2pkg::EXT)),
            Path::to_path_buf,
        );
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }

    /// Read the archive at `path` and put its patches through the preflight;
    /// it waits for [`Self::import_apply`]. Nothing is written.
    #[cfg(feature = "native")]
    pub fn import_read(&mut self, path: &Path) -> Result<Value, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        self.import_bytes(path.to_path_buf(), &bytes)
    }

    /// [`Self::import_read`] of an archive's `bytes`; `path` is its name.
    pub fn import_bytes(&mut self, path: PathBuf, bytes: &[u8]) -> Result<Value, String> {
        let archive = archive::read(&self.data_root(), bytes).map_err(|e| e.to_string())?;
        let (preflight, tree) = if archive.patches.is_empty() {
            (None, false)
        } else {
            let (p, tree) = self.patch_preflight(&archive.patches)?;
            (Some(p), tree)
        };
        let here: BTreeSet<String> = self.package_set().listed.iter().map(|l| l.id.clone()).collect();
        let requires_missing = archive
            .requires
            .iter()
            .filter(|r| !here.contains(*r))
            .cloned()
            .collect();
        let open = ImportOpen { path, archive, preflight, tree, requires_missing };
        let json = open.json();
        self.patch_state.import = Some(open);
        Ok(json)
    }

    /// Write the archive that was read, off in the set. A package of the
    /// same id is replaced only with `replace`. When the tree's maps are
    /// there, its patches are lowered again over them.
    pub fn import_apply(&mut self, replace: bool) -> Result<Value, String> {
        let open = self
            .patch_state
            .import
            .clone()
            .ok_or("no archive was read: package.import.check reads one")?;
        let words = match open.archive.exists {
            true => format!("Before {} was replaced", open.archive.name),
            false => format!("Before {} was brought in", open.archive.name),
        };
        let mut reply = self.past_around(&words, |app| {
            let reply = archive::install(&app.data_root(), &open.archive, replace).map_err(|e| e.to_string());
            app.packages_changed();
            reply
        })?;
        self.patch_state.import = None;
        if open.tree && !open.archive.patches.is_empty() {
            let id = open.archive.id.clone();
            if let Err(e) = self.patches_write(&id, &open.archive.patches) {
                reply["relower"] = json!(format!("the patches were not built over this tree: {e}"));
            }
        }
        // What it wrote waits on nothing: it is off.
        self.patch_state.waiting.retain(|k, _| k.0 != open.archive.id);
        Ok(reply)
    }
}

#[cfg(all(test, feature = "native"))]
mod tests;
