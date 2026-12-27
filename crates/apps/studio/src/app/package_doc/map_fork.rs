use std::collections::BTreeSet;
use std::io::Write;

use ::workspace::{changes_map, journal, patches};
use ::workspace::project::{self, Roots};

use super::{
    Failed, File, Item, Kind, MapScope, Maps, Params, Refused, Res, Value, Wrote, commit, json, known, read_patches,
};

/// Author a distinct map project with an explicit list of items to scope to it.
pub(crate) fn fork_map(
    roots: &Roots,
    package: &str,
    base: &str,
    name: &str,
    title: &str,
    items: &[usize],
) -> Res<Value> {
    let k = known(&roots.data);
    let (loaded, dir) = k.local(package)?;
    if roots.maps().join(name).exists()
        || project::list(roots).iter().any(|p| {
            p.name
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        })
    {
        return Err(Refused(format!("map {name:?} already exists")));
    }

    let mut manifest = loaded.package.manifest.clone();
    let mut patches = if items.is_empty() {
        Vec::new()
    } else {
        read_patches(&roots.data, package)?
    };
    let old_patches = patches.clone();
    let mut patches_changed = false;
    let mut seen = BTreeSet::new();
    for &index in items {
        let item = manifest
            .items
            .get_mut(index)
            .ok_or_else(|| Params(format!("no item {index} in package {package:?}")))?;
        if !seen.insert(index) || !changes_map(item) {
            return Err(Params(format!(
                "item {index} is repeated or cannot change a map"
            )));
        }
        let scope = Maps::Names(vec![name.to_owned()]);
        if let Some(patch) = patches.iter_mut().find(|p| patches::lowers_to(p, item)) {
            patch.maps = scope.clone();
            patches_changed = true;
        }
        item.maps = scope;
    }
    let rel = format!("maps/{name}.toml");
    let source = ::workspace::MapSpec::studio_fork(base, name, title).map_err(Params)?;
    let index = manifest.items.len();
    manifest.items.push(Item {
        kind: Kind::Map,
        source: Some(rel.clone()),
        inputs: Vec::new(),
        tag: None,
        maps: Maps::Scope(MapScope::All),
        replaces: None,
        was: None,
        like: None,
        preset: None,
    });

    let path = dir.join(&rel);
    let write_error = |e| Failed(format!("{}: {e}", path.display()));
    let patch_file = dir.join(patches::FILE);
    let patch_write = |bytes| {
        content::store::write_atomic(&patch_file, bytes)
            .map_err(|e| Failed(format!("{}: {e}", patch_file.display())))
    };
    let patch_update = if patches_changed {
        let old = std::fs::read(&patch_file)
            .map_err(|e| Failed(format!("{}: {e}", patch_file.display())))?;
        Some((old, patches::text(&patches).map_err(Failed)?))
    } else {
        None
    };
    std::fs::create_dir_all(dir.join("maps")).map_err(write_error)?;
    let mut file = File::create_new(&path).map_err(write_error)?;
    let written = file.write_all(source.as_bytes());
    drop(file);
    let mut updated_patches = false;
    if let Err(e) = written
        .map_err(write_error)
        .and_then(|()| {
            if let Some((_, text)) = &patch_update {
                patch_write(text.as_bytes())?;
                updated_patches = true;
            }
            Ok(())
        })
        .and_then(|()| commit(&roots.data, &dir, &manifest))
    {
        let _ = std::fs::remove_file(&path);
        if updated_patches && let Some((old, _)) = &patch_update {
            patch_write(old)?;
        }
        return Err(e);
    }
    let rows = if patches_changed { journal::diff_patches(&old_patches, &patches) } else { Vec::new() };
    Wrote {
        files: vec![(rel.as_str(), None, Some(source.as_bytes()))],
        ..Wrote::manifest(&loaded.package.manifest, &manifest)
    }
    .named(format!("{name} \u{b7} forked from {base}"))
    .record(package, &dir, rows)?;
    Ok(json!({
        "name": name, "base": base, "package": package, "project": format!("{package}/{name}"),
        "source": rel, "item": index, "scoped": items,
    }))
}
