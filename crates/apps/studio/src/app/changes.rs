//! What the local packages hold, as the package chip and the package page
//! count it (docs/apps/studio/frame.md, "Saves to"): each local
//! package's display name, its changes (each patch and each item no patch
//! lowers to), whether it is on, its last release, and when it was last
//! written. Read once per package set (`App::package_set`), so the bar can
//! draw it every frame.
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use ::workspace::GameSet;
use hostfs as fs;
use ::workspace::patches::{self, Patch};
use content::package::{Manifest, MapScope, Maps};

use super::frame::Scope;

use super::patch_store::{SCRATCH, SCRATCH_LABEL};
use crate::App;

/// One local package as the chip's menu and the page's list show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub id: String,
    /// Its display name: [`SCRATCH_LABEL`] for Unsorted.
    pub name: String,
    /// Its patches and the items no patch lowers to.
    pub changes: usize,
    pub on: bool,
    /// `credit.release`, as written.
    pub release: Option<String>,
    /// When its manifest or patches were last written.
    pub written: Option<SystemTime>,
}

impl Summary {
    /// Whether it is Unsorted (`scratch`).
    pub fn unsorted(&self) -> bool {
        self.id == SCRATCH
    }

    /// `12 changes · v2`: the menu row's and the page row's second words.
    pub fn line(&self) -> String {
        let count = super::frame::plural(self.changes, "change", "changes");
        match self.release.as_deref() {
            Some(v) => format!("{count} \u{b7} {}", release_word(v)),
            None => count,
        }
    }
}

/// A release as the page says it: `v2` for a number, else as written.
pub fn release_word(v: &str) -> String {
    if v.chars().all(|c| c.is_ascii_digit()) { format!("v{v}") } else { v.to_owned() }
}

/// Where a tag's saves apply, as the Save receipt says it: `this map
/// (lockout)`, `every map that has this tag (32)`.
pub fn applies_words(scope: &Scope, maps: Option<usize>) -> String {
    match (scope, maps) {
        (Scope::Level(m), _) => format!("this map ({m})"),
        (Scope::Everywhere, Some(n)) => format!("every map that has this tag ({n})"),
        (Scope::Everywhere, None) => "every map that has this tag".to_owned(),
    }
}

/// The maps a new patch of `scope` names, as `App::default_maps` files it.
pub fn scope_maps(scope: &Scope) -> Maps {
    match scope {
        Scope::Level(m) => Maps::Names(vec![m.clone()]),
        Scope::Everywhere => Maps::Scope(MapScope::All),
    }
}

/// What [`App::package_summaries`] keeps, by the packages it was read from
/// (`App::packages_written`).
#[derive(Default)]
pub struct Summaries(std::cell::RefCell<super::kept_read::Kept<u64, Vec<Summary>>>);

/// Package `dir`'s patches and manifest; an unreadable file reads as none.
pub fn read_dir(dir: &Path) -> (Vec<Patch>, Option<Manifest>) {
    crate::perf::reads_files("a package's patches and manifest");
    let list = fs::read_to_string(dir.join(patches::FILE))
        .ok()
        .and_then(|t| patches::parse(&t).ok())
        .unwrap_or_default();
    let manifest = fs::read_to_string(dir.join(content::package::MANIFEST_FILE))
        .ok()
        .and_then(|t| Manifest::from_toml(&t).ok());
    (list, manifest)
}

/// How many changes `list` and `manifest` hold: each patch, and each item
/// no patch lowers to.
pub fn count(list: &[Patch], manifest: Option<&Manifest>) -> usize {
    let items = manifest.map_or(0, |m| m.items.iter().filter(|i| !patches::is_lowered(list, i)).count());
    list.len() + items
}

fn written(dir: &Path) -> Option<SystemTime> {
    [content::package::MANIFEST_FILE, patches::FILE]
        .iter()
        .filter_map(|f| fs::metadata(dir.join(f)).ok()?.modified().ok())
        .max()
}

fn summaries_of(set: &GameSet) -> Vec<Summary> {
    let mut out: Vec<Summary> = set
        .listed
        .iter()
        .filter_map(|l| {
            let dir = Path::new(l.dir.as_deref()?);
            let (list, manifest) = read_dir(dir);
            let name = if l.id == SCRATCH {
                SCRATCH_LABEL.to_owned()
            } else if l.name.is_empty() {
                l.id.clone()
            } else {
                l.name.clone()
            };
            Some(Summary {
                id: l.id.clone(),
                name,
                changes: count(&list, manifest.as_ref()),
                on: l.on,
                release: manifest.and_then(|m| m.credit.release),
                written: written(dir),
            })
        })
        .collect();
    // Unsorted first, then the last written.
    out.sort_by(|a, b| b.unsorted().cmp(&a.unsorted()).then(b.written.cmp(&a.written)).then(a.id.cmp(&b.id)));
    out
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Every local package with its counts, Unsorted first and the rest by
    /// when they were last written. Unsorted is listed when it is not made
    /// yet, with nothing in it: it is always there.
    pub fn package_summaries(&self) -> Arc<Vec<Summary>> {
        let (written, set) = (self.packages_written(), self.package_set());
        let mut kept = self.patch_state.summaries.0.borrow_mut();
        // The first is wanted at once: nothing says what is written to
        // before it. After a write the last ones stand until a thread has
        // read the new ones.
        let aside = self.reads_kept_aside() && kept.has();
        let read = || {
            move || {
                let mut rows = summaries_of(&set);
                if !rows.iter().any(Summary::unsorted) {
                    rows.insert(
                        0,
                        Summary { id: SCRATCH.into(), name: SCRATCH_LABEL.into(), changes: 0, on: true, release: None, written: None },
                    );
                }
                rows
            }
        };
        kept.get(&written, aside, read).map(|(_, rows)| Arc::clone(rows)).unwrap_or_default()
    }

    /// The working package's summary: the edit target, else Unsorted.
    pub fn working_summary(&self) -> Summary {
        let id = self.edit_target().unwrap_or_else(|| SCRATCH.to_owned());
        let rows = self.package_summaries();
        // One that was just made is not counted yet, and has its name.
        rows.iter().find(|s| s.id == id).cloned().unwrap_or_else(|| Summary {
            name: self.changes_name(&id),
            id,
            changes: 0,
            on: true,
            release: None,
            written: None,
        })
    }

    /// The Save receipt's **Applies to**: tag `tag`'s patches in package
    /// `pkg` that reach `from` reach `to` instead. How many changed.
    pub fn reach_saved(&mut self, pkg: &str, tag: &str, from: &Maps, to: Maps) -> Result<usize, String> {
        let mut n = 0;
        self.patches_edit(pkg, |list| {
            for p in list.iter_mut().filter(|p| p.tag == tag && p.maps == *from) {
                p.maps = to.clone();
                n += 1;
            }
            Ok(())
        })?;
        Ok(n)
    }

    /// The chip's **Save to ▸**: save every unsaved edit to package `pkg`
    /// once, the working package left as it is. The rows that did not save,
    /// with why.
    pub fn save_all_to(&mut self, pkg: &str) -> Vec<(super::pending_edits::PendingEdit, String)> {
        let edits = self.pending_edits(super::pending_edits::Scope::Exit);
        self.patch_state.save_once = Some(pkg.to_owned());
        let left = self.save_pending(&edits);
        self.patch_state.save_once = None;
        self.packages_changed();
        let label = self.package_summaries().iter().find(|s| s.id == pkg).map_or_else(|| pkg.to_owned(), |s| s.name.clone());
        let saved = edits.len().saturating_sub(left.len());
        if saved > 0 {
            self.info(format!("saved {} to {label}", super::frame::plural(saved, "edit", "edits")));
        }
        for (_, why) in &left {
            self.error(why.clone());
        }
        left
    }

    /// Package `id`'s display name: Unsorted for `scratch`, else the name
    /// its manifest gives, else its id.
    pub fn package_name(&self, id: &str) -> String {
        if id == SCRATCH {
            return SCRATCH_LABEL.to_owned();
        }
        self.package_summaries().iter().find(|s| s.id == id).map_or_else(|| id.to_owned(), |s| s.name.clone())
    }

    /// How many unsaved edits there are: the rows Quit asks about.
    pub fn unsaved_count(&self) -> usize {
        self.pending_edits(super::pending_edits::Scope::Exit).len()
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn a_release_reads_as_a_version() {
        assert_eq!(release_word("2"), "v2");
        assert_eq!(release_word("beta"), "beta");
        let s = Summary { id: "a".into(), name: "A".into(), changes: 12, on: true, release: Some("2".into()), written: None };
        assert_eq!(s.line(), "12 changes \u{b7} v2");
    }

    #[test]
    fn unsorted_is_listed_first_before_it_is_made() {
        let t = crate::app::map_cards_tests::Temp::new("changes-unsorted");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        let rows = app.package_summaries();
        assert_eq!(rows[0].id, SCRATCH);
        assert_eq!(rows[0].name, SCRATCH_LABEL);
        let data = app.data_root();
        crate::app::package_doc::new(&data, "reach-br", "Reach BR").unwrap();
        app.packages_changed();
        let rows = app.package_summaries();
        assert_eq!(rows.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), [SCRATCH, "reach-br"]);
        assert_eq!(app.working_summary().id, SCRATCH, "no package chosen: Unsorted");
        crate::app::package_doc::edit_target(&data, Some("reach-br"), false).unwrap();
        app.packages_changed();
        assert_eq!(app.working_summary().name, "Reach BR");
    }
}
