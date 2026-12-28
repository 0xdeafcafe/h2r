//! Packages in the browser (docs/apps/studio-web/web-editor.md,
//! "Packages"): the `package.*` calls the screens make, answered from the
//! page's own files, and where a change or a file of a package opens. The
//! reads and writes are `app::package_doc`'s, the native build's own. A build
//! is the page's (`app::package_levels`), and answers once it is over. What
//! needs a game that runs is refused with why.

use std::collections::{BTreeMap, BTreeSet};

use content::disc_mark::{Refused, Way};
use content::package::{Item, Kind, MapScope, Maps};
use serde_json::{Value, json};

use super::App;
use super::graph::Address;
use super::package_doc::{self, Refusal, method as m};
use super::patch_store::{SCRATCH, UNSORTED_OFF};
use super::rules_edit::Replacement;
use super::shell::{Dest, Doc};
use super::tag_api::find_tag;

/// Why nothing is played here.
pub(crate) const NO_PLAY: &str = "Not in the browser: a page cannot start the game or reach one that runs";

/// What the picker is asked a picture for: package `id`'s own.
pub(crate) fn picture_for(id: &str) -> String {
    format!("package:{id}")
}

fn text<'a>(params: &'a Value, key: &str) -> Result<&'a str, Refusal> {
    params[key].as_str().ok_or_else(|| Refusal::Params(format!("{key} is a string")))
}

fn at(params: &Value, key: &str) -> Result<usize, Refusal> {
    let n = params[key].as_u64().and_then(|n| usize::try_from(n).ok());
    n.ok_or_else(|| Refusal::Params(format!("{key} is a whole number")))
}

impl App {
    /// A `package.*` call, as the agent API's are.
    pub(in crate::app) fn package_call(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        let reply = self.package_answer(method, params).map_err(|e| e.to_string())?;
        self.packages_changed();
        self.refresh_package_document();
        Ok(reply)
    }

    fn package_answer(&mut self, method: &str, params: &Value) -> Result<Value, Refusal> {
        let data = self.data_root();
        match method {
            m::PACKAGE_NEW => package_doc::new(&data, text(params, "id")?, text(params, "name")?),
            m::PACKAGE_SET => package_doc::set(&data, text(params, "id")?, text(params, "path")?, &params["value"]),
            m::PACKAGE_ITEM_REMOVE => package_doc::item_remove(&data, text(params, "id")?, at(params, "index")?),
            m::PACKAGE_TARGET => package_doc::edit_target(&data, params["id"].as_str(), params["clear"] == true),
            m::PACKAGE_ENABLE => package_doc::enable(&data, text(params, "id")?, params["on"] == true),
            m::PACKAGE_CHECK => package_doc::check_with(&data, text(params, "id")?, None),
            m::PACKAGE_EXPORT => {
                let id = text(params, "id")?;
                let file = self.download_h2pkg(id).map_err(Refusal::Refused)?;
                Ok(json!({"id": id, "out": file}))
            }
            // The page's picker gives a file's bytes and no path.
            m::PACKAGE_PICTURE if params["picked"] == true => {
                let id = text(params, "id")?;
                let (name, bytes) = self.take_picture(&picture_for(id)).ok_or_else(|| Refusal::Params("no picture was picked".to_owned()))?;
                package_doc::picture_of(&data, id, Some((std::path::Path::new(&name), bytes)))
            }
            m::PACKAGE_PICTURE if params["clear"] == true => package_doc::picture(&data, text(params, "id")?, None),
            m::PACKAGE_BUILD => self.build_package(text(params, "id")?, params["map"].as_str()),
            m::PACKAGE_PLAY => Err(Refusal::Refused(NO_PLAY.to_owned())),
            _ => Err(Refusal::Refused(format!("Not in the browser: {method}"))),
        }
    }

    /// Why package `id` is not handed out as a file.
    pub(crate) fn export_off(&self, id: &str) -> Option<String> {
        if id == SCRATCH {
            return Some(UNSORTED_OFF.to_owned());
        }
        package_doc::archive::exportable(&self.data_root(), None, id).err().map(|why| why.to_string())
    }

    /// Why an item source cannot be exported, including a marked input of
    /// that item. Package-wide refusals are returned by `export_off`.
    pub(crate) fn export_file_findings(&self, id: &str) -> BTreeMap<String, Vec<String>> {
        let Ok((loaded, _)) = package_doc::loaded_local(&self.data_root(), id) else {
            return BTreeMap::new();
        };
        let manifest = &loaded.package.manifest;
        let marked: BTreeSet<_> = package_doc::archive::marked_files(&loaded).collect();
        let mut findings: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for item in &manifest.items {
            let Some(source) = &item.source else { continue };
            for file in item.files().filter(|file| marked.contains(file)) {
                let why = Refused { name: format!("{file} in {}", manifest.package.name), way: Way::Export }.to_string();
                let reasons = findings.entry(source.clone()).or_default();
                if !reasons.contains(&why) {
                    reasons.push(why);
                }
            }
        }
        findings
    }

    /// Text for the Log that the status bar does not say.
    pub(crate) fn log_only(&mut self, msg: impl Into<String>) {
        self.log_mut().log_only(msg);
    }

    /// The archive of a package the visitor picked or dropped: read, and
    /// shown before anything is written (`ui::package_dialogs`).
    pub(crate) fn package_came(&mut self, name: &str, bytes: &[u8]) {
        if let Err(why) = self.import_bytes(name.into(), bytes) {
            self.error(format!("{name}: {why}"));
        }
    }

    /// The page's files changed, or those of the last visit came back.
    pub(crate) fn package_files_changed(&mut self) {
        self.packages_changed();
        self.refresh_package_document();
    }

    /// One hop along the chain, as the native build's.
    pub(crate) fn hop_to(&mut self, address: Address, lens: &str) {
        if let Err(why) = self.go(Dest::Hop { address, lens: lens.to_owned() }) {
            self.error(why);
        }
    }

    /// Open what `asset` names where it is edited: a tag, a package or an
    /// item of one. `map` is the level it is on.
    pub(super) fn open_asset(&mut self, asset: &str, map: Option<&str>) -> Result<(), String> {
        if let Some(id) = asset.strip_prefix("package:") {
            self.open_package_document(id);
            return Ok(());
        }
        if let Some(item) = asset.strip_prefix("item:") {
            let (package, n) = item.rsplit_once(':').ok_or_else(|| format!("{asset} names no item"))?;
            let n: usize = n.parse().map_err(|_| format!("{asset} names no item"))?;
            return self.open_item(package, n, map);
        }
        self.on_open_level(map)?;
        self.open_tag_named(asset.strip_prefix("tag:").unwrap_or(asset))
    }

    /// Whether `map`, where one is named, is the open level.
    fn on_open_level(&self, map: Option<&str>) -> Result<(), String> {
        match map.filter(|m| self.loaded_map().is_none_or(|open| !open.eq_ignore_ascii_case(m))) {
            Some(map) => Err(format!("That is on {}. Open the level from Home first", self.name_of_map(map))),
            None => Ok(()),
        }
    }

    fn open_tag_named(&mut self, name: &str) -> Result<(), String> {
        let Some(open) = self.loaded_map().map(str::to_owned) else {
            return Err("Open a level that has it first: File > Open disc image, then a map".to_owned());
        };
        let id = find_tag(&self.tags, name).ok_or_else(|| format!("{} does not have it", self.name_of_map(&open)))?;
        self.open_doc(Doc::Tag(id));
        Ok(())
    }

    /// The item `n` of `package`, in the editor of its kind. All but a
    /// script open over their level, `map`.
    fn open_item(&mut self, package: &str, n: usize, map: Option<&str>) -> Result<(), String> {
        let (loaded, dir) = package_doc::loaded_local(&self.data_root(), package).map_err(|e| e.to_string())?;
        let item: Item = loaded.package.manifest.items.get(n).cloned().ok_or_else(|| format!("{package} has no item {n}"))?;
        // A camera track opens with no level open.
        if item.kind == Kind::Tag && self.open_source_asset(&format!("item:{package}:{n}"), true) {
            return Ok(());
        }
        match (item.kind, &item.source) {
            (Kind::Rules, Some(file)) => {
                if self.rules_replace(Replacement::Path(dir.join(file)))? {
                    self.sync_tool_tabs(true);
                }
                Ok(())
            }
            (Kind::Playlist, Some(file)) => self.open_playlist_item(&dir.join(file)),
            (Kind::MapVariant, Some(file)) => {
                let path = dir.join(file);
                let bytes = hostfs::read(&path).map_err(|e| format!("{file}: {e}"))?;
                self.open_forge_item(&format!("item:{package}:{n}"), file, Some(&bytes), Some(path));
                Ok(())
            }
            // A sound opens with its tracks, when it was made here, or as it is.
            (Kind::Data, Some(file)) if file.ends_with(".mix.yaml") => self.mix_open(&dir.join(file)).map(drop),
            (Kind::Sound, Some(file)) if !file.ends_with(::sound_edit::mouths::EXTENSION) => self.mix_open_item(package, file).map(drop),
            // One a package adds is painted with no level open.
            (Kind::Bitmap, _) => {
                let opened = self.open_source_asset(&format!("item:{package}:{n}"), true);
                if opened { Ok(()) } else { Err("Its picture did not read".to_owned()) }
            }
            (Kind::Edits, _) => {
                self.on_open_level(map)?;
                let edits = package_doc::edits_of(&loaded, &item)?;
                let tag = edits.first().ok_or("It changes no tag")?;
                self.open_tag_named(&tag.tag)
            }
            (Kind::MapPatch | Kind::Level | Kind::Creatures | Kind::Plants | Kind::Fog | Kind::Skybox | Kind::Water | Kind::SkyLight, _) => {
                let open = self.loaded_map().ok_or("Open its level from Home first")?;
                let here = match &item.maps {
                    Maps::Names(names) => names.iter().any(|m| m.eq_ignore_ascii_case(open)),
                    Maps::Scope(scope) => *scope == MapScope::All,
                };
                if !here {
                    return Err("Open its level from Home first".to_owned());
                }
                self.open_world()
            }
            _ => match &item.tag {
                Some(tag) if find_tag(&self.tags, tag).is_some() => self.open_tag_named(tag),
                _ => Err("Not in the browser: this kind of file is opened in h2studio, from the package you export".to_owned()),
            },
        }
    }
}
