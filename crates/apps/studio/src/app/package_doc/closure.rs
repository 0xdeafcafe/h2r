//! The packages a build of one applies, and those a level is built over.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ::workspace::Loaded;

use super::files::Refusal::Refused;
use super::files::{Known, Res, known, ordered, set_file};
use crate::app::package_set::read_set;

/// The packages a build of `id` applies, in load order, each with its folder:
/// `id` and what it `requires`, transitively. A package that is off is refused
/// with why.
pub(super) fn closure(data: &Path, k: &Known, id: &str) -> Res<Vec<(Loaded, Option<PathBuf>)>> {
    k.need(id)?;
    let file = set_file(data)?;
    let set = ordered(k, &file)?;
    if !set.loaded.iter().any(|p| p.name() == id) {
        let why = read_set(data)
            .listed
            .into_iter()
            .find(|l| l.id == id)
            .and_then(|l| l.why)
            .unwrap_or_else(|| "it is not in the set".into());
        return Err(Refused(format!(
            "package {id:?} is off ({why}): package.enable turns it on"
        )));
    }
    let mut want = BTreeSet::new();
    let mut todo = vec![id.to_owned()];
    while let Some(n) = todo.pop() {
        if want.insert(n.clone())
            && let Some((l, _)) = k.get(&n)
        {
            todo.extend(l.package.manifest.package.requires.iter().cloned());
        }
    }
    Ok(set
        .loaded
        .iter()
        .filter(|p| want.contains(p.name()))
        .filter_map(|p| k.get(p.name()).map(|(l, dir)| (l.clone(), dir.clone())))
        .collect())
}

/// [`closure`], of the packages there are now.
#[cfg(feature = "native")]
pub(in crate::app) fn build_packages(data: &Path, id: &str) -> Res<Vec<Loaded>> {
    Ok(closure(data, &known(data), id)?.into_iter().map(|(l, _)| l).collect())
}

/// The folders of them, for a build elsewhere (`app::package_levels`).
#[cfg(not(feature = "native"))]
pub(in crate::app) fn build_folders(data: &Path, id: &str) -> Res<Vec<PathBuf>> {
    Ok(closure(data, &known(data), id)?.into_iter().filter_map(|(_, dir)| dir).collect())
}
