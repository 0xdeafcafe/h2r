//! **Start a level from it** (docs/apps/studio/design/games.md, "A level
//! of your own"): a whole copy of a level of the Games page, in a map
//! package of its own under `<data>/maps/`, as File > New scenario makes
//! one. It opens in the World, Save goes to it, and the game lists it under
//! Custom Maps. The level it is from is only read.
//!
//! The copy's manifest says what it was made from (`[package] copy_of`), so
//! it keeps the lighting that came with it (`app::light_bake::gate`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cmd_import::{Game, Kind};
use content::manifest::{Layer, ListInfo, STUDIO_TOOL};
use content::{Manifest, store};
use content_hash::Sha256;
use h1_store::key::{Game as StoreGame, split_map_name};
use starter_map::{Kind as Plays, Written};

use super::games::Row;
use super::imports_titles::Group;
use super::store_levels::StoreLevels;
use super::{Action, App};

/// The longest a map's name is made: the game's has 31 letters, and a
/// number may follow.
const NAME: usize = 27;

/// Where the level's bytes are.
enum Source {
    /// A map of a Halo 2 disc or a folder.
    Disc { path: PathBuf, map: String },
    /// A map of the Multiplayer Map Pack's disc.
    Pack { path: PathBuf, map: String },
    /// A level of the tag store, as the game builds it.
    Store { levels: Arc<dyn StoreLevels>, game: StoreGame, stem: String },
}

impl Source {
    /// The name the game knows it by.
    fn served(&self) -> String {
        match self {
            Self::Disc { map, .. } | Self::Pack { map, .. } => map.to_ascii_lowercase(),
            Self::Store { game, stem, .. } => game.map_name(stem),
        }
    }

    fn read(&self, data: &Path) -> Result<Vec<u8>, String> {
        let source = match self {
            Self::Disc { path, map } => {
                let at = editor_core::MapSource::open(path).and_then(|s| s.location(map));
                let (file, region) = at.map_err(|e| format!("{e:#}"))?;
                scenario_edit::MapSource::region(file, region)
            }
            Self::Pack { path, map } => {
                let at = editor_core::MapPack::open(path).and_then(|s| s.location(map));
                let (file, region) = at.map_err(|e| format!("{e:#}"))?;
                scenario_edit::MapSource::region(file, region)
            }
            Self::Store { levels, game, stem } => scenario_edit::MapSource::file("").with_store(levels.store_file(data, *game, stem)?),
        };
        source.read_base().map_err(|e| e.to_string())
    }

    /// Its picture, when it has one a package can hold.
    fn picture(&self, data: &Path) -> Option<(String, Vec<u8>)> {
        let Self::Store { game, stem, .. } = self else { return None };
        let file = h1_store::preview_path(&store::tags_root(data).join(game.dir()), stem)?;
        let bytes = std::fs::read(file).ok()?;
        let kind = store::image_kind(&bytes).ok()?;
        Some((format!("preview.{kind}"), bytes))
    }
}

/// The name of the map a `title` gives, whatever is typed: lower case
/// letters, digits and `_`. Never one that `taken` has, or that reads as a
/// converted level's.
fn map_name(title: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut name = String::new();
    for c in title.chars() {
        match c.to_ascii_lowercase() {
            c if c.is_ascii_alphanumeric() => name.push(c),
            '\'' => {}
            _ if name.ends_with('_') || name.is_empty() => {}
            _ => name.push('_'),
        }
    }
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) || split_map_name(&name).is_some() {
        name.insert_str(0, "my_");
    }
    name.truncate(NAME);
    let name = name.trim_end_matches('_');
    let numbered = (2..).map(|n| format!("{name}_{n}"));
    std::iter::once(name.to_owned()).chain(numbered).find(|n| store::is_dir_name(n) && !taken(n)).unwrap_or_default()
}

/// Write the copy.
fn write(from: &Source, data: &Path, name: &str, title: &str, plays: Plays) -> Result<Written, String> {
    let bytes = from.read(data)?;
    let sha = Sha256::of(&bytes);
    let mut manifest = Manifest::retail(name, sha);
    (manifest.base.sha256, manifest.base.derived) = (None, true);
    manifest.package.name = title.to_owned();
    manifest.package.tool = Some(STUDIO_TOOL.to_owned());
    manifest.package.copy_of = Some(from.served());
    manifest.package.space = Some(super::slug::new_space(title)?);
    let whole = format!("{name}.map");
    manifest.patches = vec![Layer { file: whole.clone(), sha256: sha }];
    if plays == Plays::Multiplayer {
        // A retail level's own entry has how many teams it takes.
        let base = (!matches!(from, Source::Store { .. })).then(|| from.served());
        manifest.list = Some(ListInfo { base, ..ListInfo::default() });
    }
    let picture = from.picture(data);
    manifest.package.image = picture.as_ref().map(|p| p.0.clone());
    let mut files = vec![(whole.as_str(), bytes.as_slice())];
    files.extend(picture.as_ref().map(|(name, bytes)| (name.as_str(), bytes.as_slice())));
    let dir = store::write_package(&store::maps_dir(data), name, &manifest, &files, false).map_err(|e| match &e {
        store::StoreError::Io(io) if io.kind() == std::io::ErrorKind::StorageFull => "there is no room left on the disk, and nothing was written".to_owned(),
        _ => e.to_string(),
    })?;
    Ok(Written { name: name.to_owned(), kind: plays, dir, map_id: manifest.map_id().to_string(), scenario: String::new(), replaced: None, before: None, timings: Vec::new() })
}

impl App {
    /// What a level of `row` is copied from; none for one ick does not open
    /// as a Halo 2 level.
    fn games_from(&self, row: &Row, stem: &str) -> Option<Source> {
        let disc = |path: &Path, map: String| Source::Disc { path: path.to_owned(), map };
        match self.games_open(row, stem)? {
            Action::OpenStoreLevel { game, map } => Some(Source::Store { levels: self.store_levels(), game, stem: map }),
            Action::OpenContent { kind: Kind::MapPack, path, map } => Some(Source::Pack { path, map }),
            Action::OpenContent { path, map, .. } if row.game == Some(Game::Halo2) => Some(disc(&path, map)),
            Action::SelectMap(map) => Some(disc(self.source()?.path(), map)),
            _ => None,
        }
    }

    /// Why no level can be started from this one now, if none can.
    pub fn games_start_off(&self, row: &Row, stem: &str) -> Option<&'static str> {
        if self.games_from(row, stem).is_none() {
            return Some("It has to open first");
        }
        if self.new_map_running().is_some() {
            return Some("Another level is being made");
        }
        self.sharing().is_some().then_some("A level is being shared")
    }

    /// Whether a map of this `name` is there already.
    fn games_name_taken(&self, name: &str) -> bool {
        let own = |e: &editor_core::packages::PackageEntry| e.map.eq_ignore_ascii_case(name) || e.dir.eq_ignore_ascii_case(name);
        self.maps().iter().any(|m| m.eq_ignore_ascii_case(name))
            || content::map_pack::MAPS.iter().any(|(m, _)| m.eq_ignore_ascii_case(name))
            || self.packages().iter().any(own)
            || store::maps_dir(&self.data_root()).join(name).exists()
    }

    /// What a level started from the one called `title` is called until
    /// somebody says otherwise: the first of `Narrows 2`, `Narrows 3`, ...
    /// that none of theirs is.
    pub fn games_start_title(&self, title: &str) -> String {
        let taken = |t: &str| self.packages().iter().any(|e| e.name.eq_ignore_ascii_case(t));
        (2..).map(|n| format!("{title} {n}")).find(|t| !taken(t)).unwrap_or_default()
    }

    /// Make a level called `title` from the level `stem` of the game `id`,
    /// and open it. It is written beside the frame (`App::poll_new_map`).
    pub fn games_start(&mut self, id: &str, stem: &str, title: &str) -> Result<(), String> {
        let title = title.trim();
        if title.is_empty() {
            return Err("Give it a name first".to_owned());
        }
        let rows = self.games_rows();
        let row = rows.iter().find(|r| r.id == id).ok_or("It is not in the list any more")?;
        let level = row.level(stem).ok_or("It is not one of its levels")?;
        if let Some(why) = self.games_start_off(row, stem) {
            return Err(why.to_owned());
        }
        let from = self.games_from(row, stem).ok_or("It has to open first")?;
        // The copy shares the textures of Halo 2's shared maps, as the level
        // does.
        if self.source().is_none() {
            let halo2 = rows.iter().find(|r| r.kind == Some(Kind::Halo2Xbox) && r.path.exists());
            let disc = halo2.map(|r| r.path.clone()).ok_or("Add your Halo 2 disc first: every level uses its textures")?;
            if self.aside() {
                self.source_before_starting_level(disc, id, stem, title);
                return Ok(());
            }
            self.open_source_checked(&disc)?;
        }
        let plays = if level.group == Group::Campaign { Plays::Campaign } else { Plays::Multiplayer };
        let name = map_name(title, |n| self.games_name_taken(n));
        let (called, doing) = (title.to_owned(), format!("copying {} into {title}...", level.title));
        self.start_map_work(&name, plays, doing, move |data, name, _| write(&from, data, name, &called, plays).map_err(starter_map::Error::Recipe))
    }
}

#[cfg(test)]
#[path = "games_start_tests.rs"]
mod tests;
