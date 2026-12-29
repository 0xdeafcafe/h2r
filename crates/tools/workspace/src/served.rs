//! What the packages of a set did to each map ([`ServedMap`]), and which of
//! them a map takes ([`applied_to`]): shared by the game's rewrite
//! ([`crate::rewrite`]) and the level images ([`crate::level`],
//! [`crate::level_sandbox`]), which need no game.
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

use content::package::{Kind, Refusal};
use map::Map;
use serde::{Deserialize, Serialize};

use crate::build::{Loaded, Target};
use crate::builders::changes_map;
use crate::load::added_tag;

/// What happened to one map.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServedMap {
    /// The map's class, by its header.
    pub scope: String,
    /// The packages applied, in order.
    pub packages: Vec<String>,
    /// Packages for the map that it already holds, left out.
    pub held: Vec<String>,
    /// Packages off for this map, whole, and why (docs/tools/workspace/asset-store.md, "Conflicts").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<Refusal>,
    /// The inner level backend already applied the set to this image.
    #[serde(skip)]
    pub(crate) prepared: bool,
    /// The rewrite cache key or level image ID, empty when nothing was applied.
    pub key: String,
    /// Reads served from the cache, and builds.
    pub hits: u32,
    pub builds: u32,
    /// Tags added and changed by the last build or the receipt.
    pub added: usize,
    pub changed: usize,
    /// Why the map was served unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Every map the rewrite was asked for, by name, shared with
/// `packages.list`.
pub type Served = Arc<Mutex<BTreeMap<String, ServedMap>>>;

pub(crate) fn lock(s: &Served) -> MutexGuard<'_, BTreeMap<String, ServedMap>> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

/// The packages of `packages` (load order) with an item for `target`,
/// whose base is `map`: (the ones to apply, the names of those the map
/// already holds). A package whose added tags are all in the map already
/// is held, not applied; a map a `map` item built holds the items it took
/// (`built`, [`crate::without_taken`]). The game's rewrite and the level
/// images ([`crate::level::assemble`]) choose the same way.
pub(crate) fn applied_to<R: std::io::Read + std::io::Seek>(
    packages: &[Loaded],
    built: &HashSet<String>,
    target: &Target<'_>,
    map: &Map<R>,
) -> (Vec<Loaded>, Vec<String>) {
    let name = target.name.to_ascii_lowercase();
    let cut;
    let packages = if built.contains(&name) {
        cut = crate::maps::without_taken(packages, &name);
        &cut
    } else {
        packages
    };
    let mut applied = Vec::new();
    let mut held = Vec::new();
    let mut index_may_change = false;
    for p in packages {
        let items: Vec<_> = p
            .package
            .manifest
            .items
            .iter()
            .filter(|i| changes_map(i) && target.takes(&i.maps))
            .collect();
        if items.is_empty() {
            continue;
        }
        // A package of scoped patches has no work on this map if none of
        // their tags exists. Once an earlier builder could have added a
        // tag, only the built index can answer, in build::run. Invalid
        // sources also go through the build for their normal diagnostics.
        if !index_may_change
            && items.iter().all(|i| {
                crate::edits::scoped_tag(i).is_some_and(|tag| {
                    crate::edits::parse_key(tag).is_ok_and(|key| {
                        !map.tags().iter().any(|t| {
                            t.group == key.group
                                && t.name.as_deref() == Some(key.path.as_str())
                                && t.location.is_some_and(|loc| loc.size != 0)
                        })
                    })
                })
            })
            && crate::check_package(p).is_empty()
        {
            continue;
        }
        let adds: Vec<_> = items.iter().filter_map(|i| added_tag(i)).collect();
        let holds = !adds.is_empty()
            && adds.iter().all(|k| {
                map.tags().iter().any(|t| {
                    t.group == k.group
                        && (crate::pogo_kit::held_by_group(p, k.group)
                            || t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&k.path)))
                })
            });
        if holds {
            held.push(p.package.name().to_owned());
        } else {
            index_may_change |= items.iter().any(|i| i.kind != Kind::Edits);
            applied.push(p.clone());
        }
    }
    (applied, held)
}

/// Fold `now` into the map's record, keeping the counts.
pub(crate) fn merge(served: &Served, name: &str, mut now: ServedMap) {
    let mut all = lock(served);
    if let Some(was) = all.get(name) {
        now.hits += was.hits;
        now.builds += was.builds;
    }
    all.insert(name.to_owned(), now);
}

/// `maps\<stem>.map`'s stem, lower case.
pub fn stem_of(path: &str) -> Option<String> {
    let lower = path.to_ascii_lowercase().replace('/', "\\");
    let stem = lower.strip_prefix("maps\\")?.strip_suffix(".map")?;
    (!stem.is_empty() && !stem.contains('\\')).then(|| stem.to_owned())
}
