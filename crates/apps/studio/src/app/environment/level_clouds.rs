//! The clouds with depth of a level in the browser
//! (docs/apps/studio/clouds-editor.md, "In the browser"). `h2studio` writes
//! them in our `content/sky` ([`crate::app::clouds`]); the page has a folder
//! of its own, so they are a document of the level's there, beside its sky.
//!
//! ```text
//!  the map's `clds` tag, else the game's own for it ──> given: shown as it is
//!  tags/<map>.clds.yaml of the package edits go to <──> Kept: shown, changed
//! ```
//!
//! The file is an item of kind `tag`, as the game's own are: a build of the
//! package puts it in the map at [`TAG`]. A map has one such tag, so a level
//! that has clouds already is given no others.
//!
//! A map made here has its clouds in its sky, and none here: its build gives
//! those their depth (`sky_edit::Sky::depth`).

use std::path::Path;

use content::package::{Item, Kind, Maps};
use sky_clouds::SkyClouds;

use super::super::package_doc;
#[cfg(not(feature = "native"))]
use super::level_docs::Kept;
use crate::app::App;
use crate::app::clouds::IN_ITS_SKY;

/// Where the game looks for a map's clouds.
const TAG: &str = r"sky\clouds";

/// Why a level's clouds are not changed here.
pub(in crate::app) const GIVEN: &str = "The game has these clouds in this level already. They are changed in h2studio";

/// The package file the clouds of `map` are in.
fn file(map: &str) -> String {
    format!("tags/{map}.clds.yaml")
}

/// The clouds `package` has for `map`.
pub(super) fn read(data: &Path, package: &str, map: &str) -> Result<Option<SkyClouds>, String> {
    if package_doc::local_dir(data, package).is_err() {
        // The first edit makes it.
        return Ok(None);
    }
    let file = file(map);
    let text = package_doc::item_file(data, package, Kind::Tag, &file).map_err(|e| e.to_string())?;
    let read = |text: String| sky_clouds::tag::read_source(&text).map(|(layer, _)| layer).map_err(|e| format!("{file}: {e}"));
    text.map(read).transpose()
}

/// Has `package` keep `layer` for `map`, or keep none.
pub(super) fn keep(data: &Path, package: &str, map: &str, layer: Option<&SkyClouds>) -> Result<(), String> {
    let (file, maps) = (file(map), Maps::Names(vec![map.to_owned()]));
    let text = layer.map(|layer| crate::app::clouds::source_text(map, layer)).unwrap_or_default();
    package_doc::put_item_file(data, package, Kind::Tag, &file, maps.clone(), &text).map_err(|e| e.to_string())?;
    if layer.is_none() {
        return Ok(());
    }
    let item = Item {
        kind: Kind::Tag,
        source: Some(file.clone()),
        inputs: Vec::new(),
        tag: Some(TAG.to_owned()),
        maps,
        replaces: None,
        was: None,
        like: None,
        preset: None,
    };
    package_doc::keep_item(data, package, Kind::Tag, &file, Some(item)).map(drop).map_err(|e| e.to_string())
}

/// The clouds in the open map's own tag, and whether they stand in for
/// painted ones.
#[cfg(not(feature = "native"))]
fn in_the_map(app: &App) -> Result<Option<(SkyClouds, bool)>, String> {
    use sky_clouds::tag::{GROUP, SIZE, painted_block, read_root};
    let Some(tag) = app.tags.tags().iter().find(|t| t.group.0 == GROUP && t.size > 0) else { return Ok(None) };
    let root = app.tags.read(tag.id, tag.address, tag.size.min(SIZE as u32)).ok_or("the map's clouds could not be read")?;
    let painted = painted_block(&root).is_some_and(|(count, _)| count > 0);
    read_root(&root).map(|layer| Some((layer, painted)))
}

/// Whether the sky the open map came with has painted clouds: a map has their
/// shaders' template only with one of them.
#[cfg(not(feature = "native"))]
fn paints_clouds(app: &App) -> bool {
    app.tags.tags().iter().any(|t| t.group.0 == *b"stem" && t.name.ends_with("two_alpha_clouds"))
}

/// The level `map` was just opened, with its edits in `package`.
#[cfg(not(feature = "native"))]
pub(super) fn opened(app: &mut App, package: &str, map: &str) {
    let given = match in_the_map(app) {
        Ok(None) => crate::app::clouds::shipped::of(map).map(|given| given.map(|(layer, painted)| (layer, !painted.is_empty()))),
        there => there,
    };
    let kept = match &given {
        Ok(None) => Kept::read(read(&app.data_root(), package, map)),
        Ok(Some(_)) => Kept::default(),
        Err(why) => Kept::read(Err(why.clone())),
    };
    if kept.doc.is_some() {
        let home = app.package_name(package);
        app.info(format!("{map}: with the clouds this browser keeps for it, in {home}"));
    }
    if let Some(why) = &kept.unread {
        app.error(format!("{map}: the clouds kept for it are not shown ({why}). They are left as they are"));
    }
    let painted = paints_clouds(app);
    let own = &mut app.pairing.environment.own;
    own.clouds_were = kept.doc;
    own.clouds = kept;
    let given = given.ok().flatten();
    // Ones that list no painted clouds stand in for all that the sky has.
    own.clouds_in_the_painting = given.is_some_and(|(_, listed)| listed) || painted;
    own.clouds_given = given.map(|(layer, _)| layer);
}

/// The clouds the level has now, the game's or its own.
pub(in crate::app) fn now(app: &App) -> Option<SkyClouds> {
    let own = &app.pairing.environment.own;
    own.clouds_given.or(own.clouds.doc)
}

/// What Put back goes to: the clouds as the level opened with them, or as they
/// were added.
pub(in crate::app) fn were(app: &App) -> Option<SkyClouds> {
    let own = &app.pairing.environment.own;
    own.clouds_given.or(own.clouds_were)
}

/// The game has the level's clouds, so they are shown and not changed.
pub(in crate::app) fn given(app: &App) -> bool {
    app.pairing.environment.own.clouds_given.is_some()
}

/// They stand in for clouds the level's sky has painted. The page's picture
/// draws that sky whole, so it leaves these out: a sky has one kind of cloud.
#[cfg(not(feature = "native"))]
pub(crate) fn in_the_painting(app: &App) -> bool {
    app.pairing.environment.own.clouds_in_the_painting && (given(app) || app.level_sky().is_none())
}

/// Why the clouds that are kept for the level are not shown.
pub(in crate::app) fn unread(app: &App) -> Option<&str> {
    app.pairing.environment.own.clouds.unread.as_deref()
}

/// Puts `next` in the level, or none. Answers the clouds before. The file
/// follows once they rest.
pub(in crate::app) fn swap(app: &mut App, next: Option<SkyClouds>) -> Option<SkyClouds> {
    let was = now(app).filter(|_| !given(app));
    let own = &mut app.pairing.environment.own;
    own.clouds.put(next);
    if next.is_some() && own.clouds_were.is_none() {
        own.clouds_were = next;
    }
    was
}

/// Puts clouds in a level that has none: the ones it opened with or had last,
/// else the usual. One step of Undo.
pub(in crate::app) fn add(app: &mut App) -> Result<SkyClouds, String> {
    if crate::app::clouds::in_its_sky(app) {
        return Err(IN_ITS_SKY.to_owned());
    }
    if given(app) {
        return Err(GIVEN.to_owned());
    }
    app.pairing.environment.own.clouds.open()?;
    if now(app).is_some() {
        return Err("The level has clouds with depth already".to_owned());
    }
    let layer = app.pairing.environment.own.clouds_were.unwrap_or_default();
    let was = swap(app, Some(layer));
    super::super::environment_undo::note_level_clouds(app, was);
    Ok(layer)
}

/// Takes them out of the level. One step of Undo.
pub(in crate::app) fn remove(app: &mut App) -> Result<(), String> {
    if given(app) {
        return Err(GIVEN.to_owned());
    }
    app.pairing.environment.own.clouds.open()?;
    now(app).ok_or("The level has no clouds with depth")?;
    let was = swap(app, None);
    app.pairing.environment.own.clouds_were = was;
    super::super::environment_undo::note_level_clouds(app, was);
    Ok(())
}

#[cfg(test)]
#[path = "level_clouds_tests.rs"]
mod tests;
