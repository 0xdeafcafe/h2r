//! Strings on the page. Reads use the disc's byte requests, and writes use
//! the same package item as h2studio's strings API.

use std::collections::BTreeMap;

use ::workspace::strings::{self as overrides, Override};
use content::package::{Kind, Maps};
use serde_json::Value;
use tags::localization::Language;

use super::App;
use super::localized_strings::{self, Filter};
use super::package_doc;
use super::shell::{Doc, LinkPage, Page};
use super::string_drafts::{DraftFilter, DraftKey};

impl App {
    pub(crate) fn open_string_labels(&mut self) -> super::Action {
        super::Action::StringIds(super::string_ids::Ask::Browse)
    }

    /// Map labels have no browser document.
    pub(crate) fn menus_labels(&self) -> bool {
        false
    }

    pub(crate) fn strings_in_front(&self) -> bool {
        #[cfg(feature = "web-screens")]
        if self.of_menus(self.front_page()) && (self.menus.typed.dock_focus || self.menus.words_last) {
            return true;
        }
        match self.front_page() {
            Page::Link(LinkPage::Strings) => true,
            Page::Tag | Page::Doc(Doc::Tag(_)) => self.string_table().is_some(),
            _ => false,
        }
    }

    pub(crate) fn string_table(&self) -> Option<&str> {
        let link = self.frame.chain.current()?;
        match &link.address {
            super::graph::Address::Tag { key, .. }
                if key.group.0 == *b"unic" && link.lens == "primary" =>
            {
                Some(&key.path)
            }
            _ => None,
        }
    }

    pub(crate) fn strings_source_revision(&self) -> (u64, u64) {
        (self.level, self.package_sets.rev())
    }

    /// One read serves the table and the comparison of all nine languages.
    pub(crate) fn strings_list(&self) -> Result<Value, String> {
        let name = self.loaded_map().ok_or("Open a level first")?;
        let mut rows = self.disc().read(("strings", self.level), || {
            let mut map = self.open_shown_map()?;
            let filter = Filter {
                language: None,
                query: None,
                saved: Vec::new(),
                limit: usize::MAX,
                offset: 0,
            };
            Ok(localized_strings::list_map(&mut map, None, &filter))
        })?;
        let list = localized_strings::saved(&self.data_root(), &self.patch_package(None), name);
        localized_strings::overlay(&mut rows, &list);
        Ok(rows)
    }

    pub(crate) fn strings_reset(&mut self, key: &DraftKey) -> Result<(), String> {
        let id = overrides::parse_id(&key.id)?;
        let language = key
            .language
            .parse::<Language>()
            .map_err(|why| why.to_string())?;
        let mut list = self.read_string_file(&key.package, &key.map)?;
        if let Some(at) = list
            .iter()
            .position(|line| line.id == id && line.language == language)
        {
            let old = list.remove(at);
            self.write_string_file(&key.package, &key.map, &list)?;
            self.string_drafts.taken_out(key, old.text);
        }
        Ok(())
    }

    /// Save a batch per map and package. A draft is spent only after the
    /// package accepts its file. An invalid translation stays in Not saved.
    pub(crate) fn save_string_drafts(&mut self, filter: &DraftFilter) -> Vec<String> {
        self.string_drafts.seal();
        let mut files = BTreeMap::<_, Vec<_>>::new();
        for (key, text) in self.string_drafts.matching(filter) {
            files
                .entry((key.package.clone(), key.map.clone()))
                .or_default()
                .push((key, text));
        }
        let mut failed = Vec::new();
        for ((package, map), drafts) in files {
            let mut saving = Vec::new();
            let saved = self.read_string_file(&package, &map).and_then(|mut list| {
                for (key, text) in drafts {
                    match localized_strings::put_draft(&mut list, &key, text) {
                        Ok(()) => saving.push(key),
                        Err(why) => failed.push(format!(
                            "{} ({}) was not saved: {why}",
                            key.id, key.language
                        )),
                    }
                }
                if !saving.is_empty() {
                    self.write_string_file(&package, &map, &list)?;
                }
                Ok(())
            });
            match saved {
                Ok(()) => {
                    let count = saving.len();
                    for key in saving {
                        self.string_drafts.saved(&key);
                    }
                    if count > 0 {
                        self.info(format!(
                            "Saved {} for {map} into {}",
                            super::frame::plural(count, "string", "strings"),
                            self.package_name(&package)
                        ));
                    }
                }
                Err(why) => failed.push(format!(
                    "Strings for {map} in {package} were not saved: {why}"
                )),
            }
        }
        failed
    }

    fn read_string_file(&self, package: &str, map: &str) -> Result<Vec<Override>, String> {
        if map.is_empty()
            || !map
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        {
            return Err(format!("Map {map:?} cannot name a strings file"));
        }
        let file = overrides::file_for(map);
        if package == super::patch_store::SCRATCH
            && package_doc::read(&self.data_root(), package).is_err()
        {
            return Ok(Vec::new());
        }
        match package_doc::item_file(&self.data_root(), package, Kind::Strings, &file)
            .map_err(|why| why.to_string())?
        {
            None => Ok(Vec::new()),
            Some(text) => overrides::parse(&text).map_err(|why| format!("{package}/{file}: {why}")),
        }
    }

    fn write_string_file(&self, package: &str, map: &str, list: &[Override]) -> Result<(), String> {
        let text = overrides::write(list)?;
        let package = self.save_package(Some(package))?;
        let maps = Maps::Names(vec![map.to_owned()]);
        if package_doc::put_item_file(
            &self.data_root(),
            &package,
            Kind::Strings,
            &overrides::file_for(map),
            maps,
            &text,
        )
        .map_err(|why| why.to_string())?
        {
            self.packages_changed();
        }
        Ok(())
    }

    pub(crate) fn strings_save_filter(&self) -> Option<DraftFilter> {
        let group = self.string_drafts.listed.as_ref()?;
        let filter = group.filter();
        (self.strings_in_front() && self.string_drafts.count(&filter) > 0).then_some(filter)
    }

    pub(super) fn can_step_strings(&self, undo: bool) -> bool {
        let can = self.string_drafts.can_step();
        (if undo { can.0 } else { can.1 }) || self.names_next(undo).is_some() || self.tags.string_name_step(undo).is_some()
    }

    pub(super) fn step_strings(&mut self, undo: bool) {
        if self.names_step(undo) {
            return;
        }
        let step = if let Some(step) = self.string_drafts.step(undo) {
            Ok(step)
        } else if let Some(serial) = self.tags.string_name_step(undo) {
            if undo {
                self.tags.undo_step(serial)
            } else {
                self.tags.redo_step(serial)
            }
        } else {
            return self.edit_nothing(undo);
        };
        match step {
            Ok(step) => self.info(format!("{} {step}", if undo { "Undid" } else { "Redid" })),
            Err(why) => self.error(why),
        }
    }
}
