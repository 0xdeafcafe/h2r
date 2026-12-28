//! Named sandbox mixes and Play bindings, carried as package data.

use std::path::Path;

use content::package::Kind;
use workspace::{GameSet, Loaded, Origin};

use crate::App;
use crate::app::assets::AssetId;
use crate::app::forge_variants::Origin as ForgeOrigin;
use crate::play::{mode::Mode, setup::Sandbox};

mod api;
mod store;

pub use api::Library;
use store::Saved;

/// The saved `(name, canonical sandbox id)` rows of the working package.
pub fn list(app: &App) -> Result<Vec<(String, String)>, String> {
    list_in(app, &app.patch_package(None))
}

/// Save a named mix in the working package, or Unsorted when none is set.
#[cfg(test)]
pub fn save(app: &mut App, name: &str, id: &str) -> Result<(), String> {
    let package = app.patch_package(None);
    save_in(app, &package, name, id).map(drop)
}

/// A saved mix and what Play uses it for, as it can be taken out of its
/// package and put back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub name: String,
    pub id: String,
    /// The package plays with it.
    pub package: bool,
    /// The sources of the map variants and game types bound to it.
    pub map_variants: Vec<String>,
    pub game_types: Vec<String>,
}

impl Kept {
    /// A mix nothing is bound to yet.
    pub fn new(name: &str, id: &str) -> Result<Self, String> {
        Ok(Self {
            name: store::name(name)?.to_owned(),
            id: canonical_id(id)?,
            package: false,
            map_variants: Vec::new(),
            game_types: Vec::new(),
        })
    }
}

/// The mix saved as `name` in `package`.
pub fn kept(app: &App, package: &str, name: &str) -> Result<Kept, String> {
    let saved = store::read_local(app, package)?;
    let id = saved.mixes.get(name).ok_or_else(|| format!("There is no saved mix {name:?} in {package}"))?;
    let bound = |to: &std::collections::BTreeMap<String, String>| to.iter().filter(|(_, mix)| *mix == name).map(|(source, _)| source.clone()).collect();
    Ok(Kept {
        name: name.to_owned(),
        id: id.clone(),
        package: saved.package.as_deref() == Some(name),
        map_variants: bound(&saved.map_variants),
        game_types: bound(&saved.game_types),
    })
}

/// Take `out` out of `package` and put `put` in, as one edit: a new mix has
/// nothing to take out, a deleted one nothing to put in, and a renamed or
/// changed one has both.
pub fn swap(app: &App, package: &str, out: Option<&Kept>, put: Option<&Kept>) -> Result<(), String> {
    store::edit(app, package, |saved| {
        if let Some(out) = out {
            if saved.mixes.remove(&out.name).is_none() {
                return Err(format!("There is no saved mix {:?} in {package}", out.name));
            }
            if saved.package.as_deref() == Some(out.name.as_str()) {
                saved.package = None;
            }
            saved.map_variants.retain(|_, mix| *mix != out.name);
            saved.game_types.retain(|_, mix| *mix != out.name);
        }
        if let Some(put) = put {
            if saved.mixes.keys().any(|name| name.eq_ignore_ascii_case(&put.name)) {
                return Err(format!("A mix is already called {}. Choose another name", put.name));
            }
            saved.mixes.insert(put.name.clone(), put.id.clone());
            if put.package {
                saved.package = Some(put.name.clone());
            }
            saved.map_variants.extend(put.map_variants.iter().map(|source| (source.clone(), put.name.clone())));
            saved.game_types.extend(put.game_types.iter().map(|source| (source.clone(), put.name.clone())));
        }
        Ok(())
    })
}

fn list_in(app: &App, package: &str) -> Result<Vec<(String, String)>, String> {
    Ok(store::read_local(app, package)?.mixes.into_iter().collect())
}

fn save_in(app: &App, package: &str, name: &str, id: &str) -> Result<String, String> {
    let name = store::name(name)?;
    let id = canonical_id(id)?;
    store::edit(app, package, |saved| {
        saved.mixes.insert(name.to_owned(), id.clone());
        Ok(())
    })?;
    Ok(id)
}

fn canonical_id(id: &str) -> Result<String, String> {
    Ok(Sandbox::parse(id)?.id().to_owned())
}

/// Bind an asset to a mix saved in the asset's package. `None` clears the
/// binding. The asset is a `package:<id>` or a package `item:<id>:<n>` for a
/// map variant, rules script or game variant.
pub fn bind(app: &mut App, asset: &str, name: Option<&str>) -> Result<(), String> {
    let name = name.map(store::name).transpose()?;
    let (package, item) = match AssetId::parse(asset)? {
        AssetId::Package(package) => (package, None),
        AssetId::Item(package, index) => (package, Some(index)),
        _ => return Err("Choose a package or a packaged variant or game type".into()),
    };
    store::edit_loaded(app, &package, |loaded, saved| {
        if let Some(name) = name
            && !saved.mixes.contains_key(name)
        {
            return Err(format!("Save the mix {name:?} in {package} first"));
        }
        if let Some(index) = item {
            let item = loaded
                .package
                .manifest
                .items
                .get(index)
                .ok_or("The package item is missing")?;
            let source = item
                .source
                .as_deref()
                .ok_or("The package item has no source")?;
            if !workspace::h2pkg::safe_path(source) {
                return Err("The item source must be inside the package".into());
            }
            let bindings = match item.kind {
                Kind::MapVariant => &mut saved.map_variants,
                Kind::Rules | Kind::Variant => &mut saved.game_types,
                _ => return Err("Choose a packaged variant or game type".into()),
            };
            if let Some(name) = name {
                bindings.insert(source.to_owned(), name.to_owned());
            } else {
                bindings.remove(source);
            }
        } else {
            saved.package = name.map(str::to_owned);
        }
        Ok(())
    })
}

/// The active bound mix for Play. Use [`selected_for`] at launch sites that
/// already have the exact package, map variant or game type being launched.
pub fn selected(app: &App) -> Option<String> {
    current(app).ok().flatten()
}

fn current(app: &App) -> Result<Option<String>, String> {
    let Some(map) = app.session.map_name().or_else(|| app.loaded_map()) else {
        return Ok(None);
    };
    let package = app
        .level_package()
        .map(|w| w.id.clone())
        .unwrap_or_else(|| app.write_target_name());
    let variant = map_variant_asset(app, map);
    let mode = app.pairing.modes.get(map);
    let game_type = game_type_asset(app, &mode);
    selected_for(
        app,
        Some(&package),
        variant.as_deref(),
        game_type.as_deref(),
    )
}

/// The saved Forge variant for this map, resolved by its source file.
pub fn map_variant_asset(app: &App, map: &str) -> Option<String> {
    let set = app.package_set();
    app.forge_variants
        .open
        .as_ref()
        .filter(|open| open.map.eq_ignore_ascii_case(map))
        .and_then(|open| match &open.origin {
            ForgeOrigin::Item {
                path: Some(path), ..
            } => asset_at(&set, path, Kind::MapVariant),
            _ => None,
        })
}

/// The package asset for a Play mode backed by a saved rules or game variant
/// file. A built-in game type or a file outside an active package has no asset.
pub fn game_type_asset(app: &App, mode: &Mode) -> Option<String> {
    let (path, kind) = match mode {
        Mode::Variant(path) => (path.as_path(), Kind::Variant),
        Mode::Script(script) => (Path::new(script), Kind::Rules),
        _ => return None,
    };
    asset_at(&app.package_set(), path, kind)
}

fn asset_at(set: &GameSet, path: &Path, kind: Kind) -> Option<String> {
    set.on.iter().find_map(|entry| {
        let Origin::Local(dir) = &entry.origin else {
            return None;
        };
        let source = path.strip_prefix(dir).ok()?;
        let index = entry
            .loaded
            .package
            .manifest
            .items
            .iter()
            .position(|item| {
                item.kind == kind
                    && item
                        .source
                        .as_deref()
                        .is_some_and(|p| Path::new(p) == source)
            })?;
        Some(format!("item:{}:{index}", entry.loaded.package.name()))
    })
}

/// Resolve an explicit Play context using active packages. A map variant
/// takes priority over a game type, which takes priority over the package.
/// Pass item asset IDs for the variant and game type being used for this run.
pub fn selected_for(
    app: &App,
    package: Option<&str>,
    map_variant: Option<&str>,
    game_type: Option<&str>,
) -> Result<Option<String>, String> {
    let set = app.package_set();
    let data = app.data_root();
    let active = |package: &str| set.on.iter().find(|e| e.loaded.package.name() == package);
    let read = |loaded: &Loaded, origin: &Origin| {
        let Origin::Local(dir) = origin else {
            return Ok(Saved::default());
        };
        store::read(&data, dir, loaded)
    };
    for (asset, variant) in [(map_variant, true), (game_type, false)] {
        let Some(asset) = asset else { continue };
        let AssetId::Item(package, index) = AssetId::parse(asset)? else {
            return Err("Play needs a package item for its map variant or game type".into());
        };
        let Some(entry) = active(&package) else {
            continue;
        };
        let Some(item) = entry.loaded.package.manifest.items.get(index) else {
            continue;
        };
        let Some(source) = item.source.as_deref() else {
            continue;
        };
        let matches = if variant {
            item.kind == Kind::MapVariant
        } else {
            matches!(item.kind, Kind::Rules | Kind::Variant)
        };
        if !matches {
            continue;
        }
        let saved = read(&entry.loaded, &entry.origin)?;
        let bindings = if variant {
            &saved.map_variants
        } else {
            &saved.game_types
        };
        if let Some(name) = bindings.get(source) {
            return saved.resolve(Some(name));
        }
    }
    let Some(entry) = package.and_then(active) else {
        return Ok(None);
    };
    let saved = read(&entry.loaded, &entry.origin)?;
    saved.resolve(saved.package.as_deref())
}

#[cfg(test)]
mod tests;
