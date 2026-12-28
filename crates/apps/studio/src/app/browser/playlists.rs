//! The open playlists in the browser (docs/apps/studio/design/playlists.md,
//! "In the browser"): where they come from, their Save into the package the
//! page keeps, and their files. A playlist file holds no Forge map, so those
//! of its entries are a second file beside it, by the same name.

use std::path::{Path, PathBuf};

use hopper_edit::catalog::{Catalog, CatalogMap};
use hopper_edit::map_variants;
use hopper_edit::model::EditHopper;
use hopper_edit::{Format, unread_map_variants};
use live_proto::hopper::map_variants::VariantsDoc;
use tags::ui_levels::MpLevel;

use super::App;
use super::patch_store::package_label;
use super::shell::{Doc, Page};
use crate::web::start::Ask;

/// What the picker of a playlist file shows.
const FILES: &str = ".dat,.json";
/// The end of the name of the file its Forge maps are in.
const FORGE_MAPS: &str = ".map-variants.json";
/// The name of one that was never a file.
const NAME: &str = "multiplayer_hopper.dat";

/// What the page says once before it goes on.
#[derive(Default)]
pub(super) struct Held {
    /// The playlists whose changes would go: asked for again while they are
    /// still so, they do.
    drops: Option<Vec<EditHopper>>,
    /// The file whose Forge maps, which were not read, a save would replace.
    over: Option<PathBuf>,
    /// The file that was picked last, by its name and what it holds.
    came: Option<(String, Vec<u8>)>,
}

/// Where the open playlists come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaylistsFrom {
    /// Those Live serves until any are published.
    BuiltIn,
    Blank,
    /// The picker of a file.
    File,
}

impl App {
    /// A package playlist has a stable file. A clean imported or new
    /// playlist without one uses the portable hopper file and variant table.
    pub(super) fn restart_playlists(&self) -> serde_json::Value {
        let path = self.hoppers.path();
        let working = if path.is_none() && !self.hoppers.is_dirty() {
            self.hoppers.build().ok().zip(self.hoppers.format()).and_then(|(file, format)| {
                let bytes = hopper_edit::write_file(&file, format).ok()?;
                let table = self.hoppers.hoppers().map(map_variants::table).unwrap_or_default();
                Some(serde_json::json!({
                    "file": bytes,
                    "variants": live_proto::hopper::map_variants::rows(&table),
                }))
            })
        } else {
            None
        };
        let selected = self.hoppers.hoppers().and_then(|hoppers| hoppers.get(self.hopper_selected))
            .map(|hopper| &hopper.name).filter(|name| !name.is_empty());
        serde_json::json!({"path": path, "working": working, "selected": selected})
    }

    pub(super) fn restore_playlists(&mut self, value: &serde_json::Value) -> Result<(), String> {
        if let Some(path) = value["path"].as_str().map(Path::new).filter(|path| path.starts_with(self.data_root())) {
            self.open_playlist_item(path)?;
        } else if let Some(working) = value.get("working").filter(|working| !working.is_null()) {
            let bytes: Vec<u8> = serde_json::from_value(working["file"].clone()).map_err(|why| why.to_string())?;
            let variants: Vec<live_proto::hopper::map_variants::Row> =
                serde_json::from_value(working["variants"].clone()).map_err(|why| why.to_string())?;
            if !self.playlists_give_way() {
                return Err("the open playlists have edits".into());
            }
            let table = live_proto::hopper::map_variants::table(&variants)?;
            self.hoppers.open_served(&bytes, &table)?;
            self.playlists_opened();
        } else {
            self.open_doc(Doc::Playlists);
        }
        if let Some(name) = value["selected"].as_str() {
            let at = self.hoppers.hoppers().and_then(|hoppers| {
                let mut matching = hoppers.iter().enumerate().filter(|(_, row)| row.name == name);
                let first = matching.next()?.0;
                matching.next().is_none().then_some(first)
            });
            if let Some(at) = at {
                self.hopper_selected = at;
            } else {
                self.error(format!("Workspace: playlist {name:?} is unavailable"));
            }
        }
        Ok(())
    }

    /// The Playlists are in front.
    pub(crate) fn playlists_in_front(&self) -> bool {
        self.front_page() == Page::Doc(Doc::Playlists) && self.hoppers.is_open()
    }

    /// Whether other playlists may take the place of the open ones. Those
    /// with changes stay the first time, and the Log says so.
    pub(super) fn playlists_give_way(&mut self) -> bool {
        let Some(now) = self.hoppers.hoppers().filter(|_| self.hoppers.is_dirty()).map(<[_]>::to_vec) else { return true };
        if self.playlists.drops.as_ref() == Some(&now) {
            return true;
        }
        self.playlists.drops = Some(now);
        self.error("The open playlists have changes that are not saved. Ask again to drop them, or save them first");
        false
    }

    /// Other playlists are open: their page comes to the front.
    fn playlists_opened(&mut self) {
        self.playlists.drops = None;
        self.playlists.over = None;
        self.hopper_selected = 0;
        self.hopper_preset = None;
        // Those a playlist can play are made from scripts, which are built in.
        if self.hoppers.variant_choices().is_none_or(|c| c.matchmaking.is_empty()) {
            let (schema, _) = editor_core::variant_sources::schema(None);
            self.hoppers.set_variant_sources(&schema, None);
        }
        self.refresh_playlist_map_variants();
        self.open_doc(Doc::Playlists);
    }

    /// Those Live serves are open. They came from no file.
    pub(super) fn playlists_from_live(&mut self) {
        self.playlists.came = None;
        self.playlists_opened();
    }

    pub(super) fn playlists_from(&mut self, from: PlaylistsFrom) {
        if !self.playlists_give_way() {
            return;
        }
        match from {
            PlaylistsFrom::File => return self.start.ask(Ask::Text(FILES)),
            PlaylistsFrom::BuiltIn => self.hoppers.new_default_set(),
            PlaylistsFrom::Blank => self.hoppers.new_blank(),
        }
        self.playlists.came = None;
        self.playlists_opened();
        self.info(if from == PlaylistsFrom::Blank { "New playlists: every one is unused" } else { "New playlists, from those Live starts with" });
    }

    /// Whether the file `name` is of playlists, or the Forge maps of one.
    pub(crate) fn takes_playlists(name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        name.ends_with(".dat") || name.ends_with(FORGE_MAPS)
    }

    /// Such a file, which holds `bytes`, was picked or dropped.
    pub(crate) fn playlists_came(&mut self, name: &str, bytes: &[u8]) {
        let done = if name.to_ascii_lowercase().ends_with(FORGE_MAPS) { self.forge_maps_came(bytes) } else { self.playlist_file_came(name, bytes) };
        if let Err(why) = done {
            self.error(format!("{name}: {why}"));
        }
    }

    fn playlist_file_came(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        hopper_edit::read_file(bytes).map_err(|e| e.to_string())?;
        if !self.playlists_give_way() {
            return Ok(());
        }
        // It has no path: Save makes it an item of the package.
        self.hoppers.open_bytes(bytes, None).map_err(|e| e.to_string())?;
        self.playlists.came = Some((name.to_owned(), bytes.to_vec()));
        self.playlists_opened();
        let kind = self.hoppers.format().map_or("", Format::describe);
        self.info(format!("Opened {name} ({kind}). Any Forge maps it plays are in {name}{FORGE_MAPS}: open that too"));
        Ok(())
    }

    /// The Forge maps of the file that was opened last.
    fn forge_maps_came(&mut self, bytes: &[u8]) -> Result<(), String> {
        let doc: VariantsDoc = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let (name, file) = self.playlists.came.clone().ok_or("open the playlist file it goes with first")?;
        if doc.file != content_hash::Sha256::of(&file).to_string() {
            return Err(format!("it goes with another file than {name}, or with another version of it"));
        }
        if !self.playlists_give_way() {
            return Ok(());
        }
        let table = live_proto::hopper::map_variants::table(&doc.entries)?;
        self.hoppers.open_served(&file, &table)?;
        self.playlists_opened();
        self.info(format!("{name} plays {} Forge maps", table.len()));
        Ok(())
    }

    /// Open the playlists of a package, which are in the file at `path`.
    pub(super) fn open_playlist_item(&mut self, path: &Path) -> Result<(), String> {
        if self.hoppers.path() == Some(path) {
            self.open_doc(Doc::Playlists);
            return Ok(());
        }
        if !self.playlists_give_way() {
            return Ok(());
        }
        let (_, left_out) = self.hoppers.open_path(path).map_err(|e| e.to_string())?;
        self.playlists.came = None;
        self.playlists_opened();
        if let Some(why) = left_out {
            self.info(why);
        }
        Ok(())
    }

    /// Save them into the package saves go to.
    pub(super) fn save_playlists(&mut self) {
        let saved = self.save_package(None).and_then(|target| {
            let over = self.playlist_save_place()?.own.then(|| self.playlist_origin().map(Path::to_owned)).flatten();
            if let Some(path) = over
                && self.playlists.over.as_ref() != Some(&path)
                && let Some(why) = unread_map_variants(&path)
            {
                self.playlists.over = Some(path);
                return Err(format!("Playlists not saved: {why}. Save again to put the Forge maps they have here in its place"));
            }
            self.save_playlist_item(&target).map_err(|e| e.to_string())?;
            Ok(package_label(&target).to_string())
        });
        match saved {
            Ok(package) => {
                self.playlists.over = None;
                self.playlists.drops = None;
                self.packages_changed();
                self.info(format!("Saved the playlists in {package}, which this browser keeps. Download gives you the file"));
            }
            Err(why) => self.error(why),
        }
    }

    /// Give the visitor the file, and that of its Forge maps.
    pub(super) fn download_playlists(&mut self) {
        if let Err(why) = self.playlists_to_files() {
            self.error(why);
        }
    }

    fn playlists_to_files(&mut self) -> Result<(), String> {
        let file = self.hoppers.build().map_err(|e| e.to_string())?;
        let format = self.hoppers.format().ok_or("no playlists are open")?;
        let bytes = hopper_edit::write_file(&file, format).map_err(|e| e.to_string())?;
        let table = self.hoppers.hoppers().map(map_variants::table).unwrap_or_default();
        let of = self.hoppers.path().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
        let name = of.or_else(|| self.playlists.came.as_ref().map(|(name, _)| name.clone())).unwrap_or_else(|| NAME.to_owned());
        let maps = (!table.is_empty()).then(|| serde_json::to_vec_pretty(&VariantsDoc::of(&bytes, &table))).transpose().map_err(|e| e.to_string())?;
        self.info(match maps {
            Some(_) => format!("Your browser downloads {name}, and its Forge maps beside it"),
            None => format!("Your browser downloads {name}"),
        });
        if let Some(maps) = maps {
            self.start.ask(Ask::Download { name: format!("{name}{FORGE_MAPS}"), bytes: maps });
        }
        self.start.ask(Ask::Download { name, bytes });
        Ok(())
    }

    /// The picker of a game type for the entries' list.
    pub(super) fn pick_game_type(&mut self) {
        self.start.ask(Ask::Text(".h2variant"));
    }

    /// The game type in the file `name` is one an entry can be given.
    pub(super) fn game_type_came(&mut self, name: &str, text: &str) -> Result<String, String> {
        let label = self.hoppers.add_variant(Path::new(name), text)?;
        Ok(format!("Loaded {label}: pick it from the game types of a map"))
    }

    pub(super) fn playlist_choices_again(&mut self) {
        self.packages_changed();
        self.refresh_playlist_map_variants();
        self.info("Read the Forge maps of your packages again");
    }

    /// The levels the disc's menu lists, which an old playlist names its maps
    /// by.
    pub(super) fn playlist_levels(&mut self, levels: &[MpLevel]) {
        let of = self.start.disc.as_ref().map(|d| d.name.clone()).unwrap_or_default();
        let maps = levels.iter().filter(|l| !l.name.is_empty()).map(|l| CatalogMap {
            id: l.id,
            name: l.name.clone(),
            description: l.description.clone(),
            key: l.stem().map(str::to_owned),
        });
        self.hoppers.set_catalog(of.into(), Catalog { maps: maps.collect() });
    }

    /// Close them, with what is not saved.
    pub(super) fn close_playlists(&mut self) {
        self.hoppers.close();
        self.playlists = Held::default();
        self.hopper_preset = None;
    }
}
