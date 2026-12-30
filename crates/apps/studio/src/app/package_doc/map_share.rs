//! What a package has for one map and no other: taken out of it when another
//! map takes that map's place, and put back with it (`app::replaced_map`).
//! What it has for other maps too only loses the map's name.

use std::collections::BTreeSet;
use std::path::Path;

use ::workspace::journal;
use ::workspace::patches::{self, Patch};
use content::package::{Item, Maps, SkyRoute, level_key};
use hostfs as fs;
use serde::{Deserialize, Serialize};

use super::files::Refusal::{Failed, Refused};
use super::files::{Res, Sides, Wrote, known, put_files, safe_path};
use super::read_patches;

/// What one package has for a map. It names the map in each `maps`, as it was.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(in crate::app) struct Share {
    pub package: String,
    /// For the map alone, patches' items among them.
    items: Vec<Item>,
    patches: Vec<Patch>,
    /// For other maps too.
    items_among: Vec<Item>,
    patches_among: Vec<Patch>,
}

impl Share {
    fn patched(&self) -> bool {
        !self.patches.is_empty() || !self.patches_among.is_empty()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum For {
    Others,
    Alone,
    Among,
}

fn names(entry: &str, map: &str) -> bool {
    SkyRoute::parse(entry).map_or_else(|| level_key(entry) == map, |route| route.takes(Some("h2"), map, None))
}

fn whose(maps: &Maps, map: &str) -> For {
    let Maps::Names(all) = maps else { return For::Others };
    match all.iter().filter(|n| names(n, map)).count() {
        0 => For::Others,
        n if n == all.len() => For::Alone,
        _ => For::Among,
    }
}

fn without(maps: &mut Maps, map: &str) {
    if let Maps::Names(all) = maps {
        all.retain(|n| !names(n, map));
    }
}

/// Puts the entries of `was` that name `map` back in `maps`.
fn with(maps: &mut Maps, was: &Maps, map: &str) {
    if let (Maps::Names(all), Maps::Names(was)) = (maps, was) {
        let back: Vec<String> = was.iter().filter(|n| names(n, map) && !all.contains(n)).cloned().collect();
        all.extend(back);
    }
}

/// The two say the same but for their maps.
fn same(a: &Item, b: &Item) -> bool {
    Item { maps: Maps::default(), ..a.clone() } == Item { maps: Maps::default(), ..b.clone() }
}

fn called(item: &Item) -> &str {
    item.source.as_deref().or(item.tag.as_deref()).unwrap_or("an entry")
}

fn is_in(list: &[Patch], patch: &Patch) -> bool {
    list.iter().any(|p| p.id == patch.id)
}

fn list_text(list: &[Patch]) -> Res<Option<Vec<u8>>> {
    let text = patches::text(list).map_err(Refused)?;
    Ok((!text.is_empty()).then(|| text.into_bytes()))
}

/// What local package `id` has for `map`; `None` when that is nothing.
pub(in crate::app) fn share_of(data: &Path, id: &str, map: &str) -> Res<Option<Share>> {
    let k = known(data);
    let (loaded, _) = k.local(id)?;
    let (items, list) = (&loaded.package.manifest.items, read_patches(data, id)?);
    let of = |what: For| items.iter().filter(|i| whose(&i.maps, map) == what).cloned().collect();
    let patched = |what: For| list.iter().filter(|p| whose(&p.maps, map) == what).cloned().collect();
    let share = Share {
        package: id.to_owned(),
        items: of(For::Alone),
        patches: patched(For::Alone),
        items_among: of(For::Among),
        patches_among: patched(For::Among),
    };
    let any = share.patched() || !share.items.is_empty() || !share.items_among.is_empty();
    Ok(any.then_some(share))
}

/// Takes `share` out of its package, as one change of it. The files are kept
/// under `keep`, by their paths in the package.
pub(in crate::app) fn take_share(data: &Path, share: &Share, map: &str, keep: &Path) -> Res<()> {
    let k = known(data);
    let (loaded, dir) = k.local(&share.package)?;
    let was = &loaded.package.manifest;
    let mut manifest = was.clone();
    manifest.items.retain(|i| !share.items.contains(i));
    for item in manifest.items.iter_mut().filter(|i| share.items_among.contains(i)) {
        without(&mut item.maps, map);
    }
    let still: BTreeSet<&str> = manifest.items.iter().flat_map(Item::files).collect();
    let mut files = Sides::new();
    for rel in share.items.iter().flat_map(Item::files) {
        let bytes = fs::read(dir.join(rel)).map_err(|e| Failed(format!("{}: {e}", dir.join(rel).display())))?;
        let kept = keep.join(rel);
        let made = kept.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::write(&kept, &bytes));
        made.map_err(|e| Failed(format!("{}: {e}", kept.display())))?;
        if !still.contains(rel) {
            files.insert(rel, [Some(bytes), None]);
        }
    }
    let before = read_patches(data, &share.package)?;
    let mut after = before.clone();
    after.retain(|p| !is_in(&share.patches, p));
    for patch in after.iter_mut().filter(|p| is_in(&share.patches_among, p)) {
        without(&mut patch.maps, map);
    }
    if share.patched() {
        files.insert(patches::FILE, [fs::read(dir.join(patches::FILE)).ok(), list_text(&after)?]);
    }
    put_files(data, &dir, &files, &manifest)?;
    files.remove(patches::FILE);
    let changed = files.iter().map(|(rel, [before, after])| (*rel, before.as_deref(), after.as_deref())).collect();
    Wrote { files: changed, ..Wrote::manifest(was, &manifest) }
        .named(format!("{map} \u{b7} kept aside with the map that was replaced"))
        .record(&share.package, &dir, journal::diff_patches(&before, &after))
}

/// Puts `share` back in its package, as one change of it, with the files
/// [`take_share`] kept. Answers what could not be, in words: what has its
/// place by now stays.
pub(in crate::app) fn give_share(data: &Path, share: &Share, map: &str, keep: &Path) -> Res<Vec<String>> {
    let k = known(data);
    let (loaded, dir) = k.local(&share.package)?;
    let was = &loaded.package.manifest;
    let mut manifest = was.clone();
    let before = read_patches(data, &share.package)?;
    let mut after = before.clone();
    let mut left = Vec::new();

    // Each file as it was called, and as it is called from here on: a patch's
    // are called after its number, which another may have by now.
    let mut items: Vec<(Item, Vec<[String; 2]>)> = Vec::new();
    let plain = |item: &Item| item.files().map(|rel| [rel.to_owned(), rel.to_owned()]).collect();
    let (mut patched, own): (Vec<&Item>, Vec<&Item>) =
        share.items.iter().partition(|i| share.patches.iter().any(|p| patches::lowers_to(p, i)));
    items.extend(own.into_iter().map(|i| (i.clone(), plain(i))));
    for patch in &share.patches {
        let mut patch = patch.clone();
        let number = patch.id.clone();
        let (mine, rest): (Vec<&Item>, Vec<&Item>) = patched.into_iter().partition(|i| patches::lowers_to(&patch, i));
        patched = rest;
        if after.iter().any(|p| p.id == number) {
            patch.id = patches::next_id(&after);
        }
        let (old, new) = (format!("{}/{number}.", patches::DIR), format!("{}/{}.", patches::DIR, patch.id));
        let renamed = |rel: &str| rel.strip_prefix(&old).map_or_else(|| rel.to_owned(), |rest| format!("{new}{rest}"));
        for item in mine {
            let files = item.files().map(|rel| [rel.to_owned(), renamed(rel)]).collect();
            let item = Item { source: item.source.as_deref().map(renamed), inputs: item.inputs.iter().map(|rel| renamed(rel)).collect(), ..item.clone() };
            items.push((item, files));
        }
        after.push(patch);
    }

    let mut puts: Vec<(String, Vec<u8>)> = Vec::new();
    'items: for (item, moved) in items {
        let what = called(&item).to_owned();
        if manifest.items.iter().any(|i| i.kind == item.kind && i.source == item.source && i.tag == item.tag) {
            left.push(format!("{what} in {}: it has another by now", share.package));
            continue;
        }
        let mut new = Vec::new();
        for [from, to] in moved {
            if !safe_path(&from) || !safe_path(&to) {
                return Err(Refused(format!("{from:?} is not a path inside the package")));
            }
            let bytes = fs::read(keep.join(&from)).map_err(|e| Failed(format!("{}: {e}", keep.join(&from).display())))?;
            match fs::read(dir.join(&to)) {
                Ok(there) if there == bytes => {}
                Ok(_) => {
                    left.push(format!("{what} in {}: another file is called {to} by now", share.package));
                    continue 'items;
                }
                Err(_) => new.push((to, bytes)),
            }
        }
        puts.extend(new);
        manifest.items.push(item);
    }
    for had in &share.items_among {
        match manifest.items.iter_mut().find(|i| same(i, had)) {
            Some(item) => with(&mut item.maps, &had.maps, map),
            None => left.push(format!("{} in {}: it is gone", called(had), share.package)),
        }
    }
    for had in &share.patches_among {
        match after.iter_mut().find(|p| p.id == had.id && p.tag == had.tag) {
            Some(patch) => with(&mut patch.maps, &had.maps, map),
            None => left.push(format!("the change of {} in {}: it is gone", had.tag, share.package)),
        }
    }

    let mut files: Sides<'_> = puts.iter().map(|(rel, bytes)| (rel.as_str(), [None, Some(bytes.clone())])).collect();
    if share.patched() {
        files.insert(patches::FILE, [fs::read(dir.join(patches::FILE)).ok(), list_text(&after)?]);
    }
    put_files(data, &dir, &files, &manifest)?;
    files.remove(patches::FILE);
    let changed = files.iter().map(|(rel, [before, after])| (*rel, before.as_deref(), after.as_deref())).collect();
    Wrote { files: changed, ..Wrote::manifest(was, &manifest) }
        .named(format!("{map} \u{b7} back with the map"))
        .record(&share.package, &dir, journal::diff_patches(&before, &after))?;
    Ok(left)
}

#[cfg(test)]
#[path = "map_share_tests.rs"]
mod tests;
