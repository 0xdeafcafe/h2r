//! The Package page's document: the package it shows, what was done to it
//! last and what is said of that.

use content::package::valid_slug;
use serde_json::{Value, json};

use super::method as m;
use super::files::Res;
use super::{problems, read_unchecked, read_with};
use crate::app::kept_read::Kept;
use crate::app::{App, Doc};

/// The open package as it was when its findings were read: its id, the
/// document's revision and the packages (`App::packages_written`).
type CheckedOf = (String, u64, u64);

/// A package as the Package pane shows it, by its id and the packages.
pub(crate) type PaneRead = Kept<(String, u64), Option<Value>>;

/// The package tab and its most recent command's result.
#[derive(Default)]
pub(crate) struct Document {
    pub read: Option<Value>,
    /// An item selected by a failed package check on Home.
    pub picked_item: Option<String>,
    pub reveal_item: bool,
    /// The pointer was on this listing's cover in the last frame.
    pub cover_target: Option<String>,
    pub result: Option<(&'static str, Result<Value, String>)>,
    /// What the last command did, in words ([`receipt`]); the page shows it
    /// in place of the reply.
    pub receipt: Option<String>,
    pub revision: u64,
    /// The packages `read` was read from (`App::packages_written`).
    written: u64,
    /// The findings, which are read on a thread: they are over the whole tag
    /// store.
    checked: Kept<CheckedOf, Vec<Value>>,
}

impl Document {
    pub fn id(&self) -> Option<&str> {
        self.read.as_ref()?["id"].as_str()
    }

    pub fn name(&self) -> Option<&str> {
        self.read.as_ref()?["package"]["name"].as_str()
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn cover_drop_target(&self) -> Option<&str> {
        let doc = &self.package_document;
        let id = doc.cover_target.as_deref()?;
        (self.front_page() == crate::app::shell::Page::Doc(Doc::Package)
            && self.changes_page.view == crate::app::changes_view::View::Sharing
            && doc.id() == Some(id)
            && doc.read.as_ref()?["editable"] == true).then_some(id)
    }

    /// Opens the page for the package that gets new saves.
    pub(crate) fn open_working_package(&mut self) {
        let id = self.working_summary().id;
        self.open_package_document(&id);
    }

    pub(in crate::app) fn open_package_document(&mut self, id: &str) {
        if !valid_slug(id) {
            return self.error(format!("invalid package id {id:?}"));
        }
        let written = self.packages_written();
        match self.read_package(id) {
            Ok(read) => {
                self.package_document.written = written;
                self.package_document.cover_target = None;
                self.package_document.read = Some(read);
                self.package_document.picked_item = None;
                self.package_document.reveal_item = false;
                self.package_document.result = None;
                self.open_tab(Doc::Package);
            }
            Err(e) => self.error(e.to_string()),
        }
    }

    /// Package `id` as the page shows it. With a tag store, a file of the
    /// package that is one of the store's is a problem too.
    fn read_package(&self, id: &str) -> Res {
        #[cfg(feature = "native")]
        let store = Some(self.tags_root());
        #[cfg(not(feature = "native"))]
        let store: Option<std::path::PathBuf> = None;
        let data = self.data_root();
        if id == crate::app::patch_store::SCRATCH
            && !hostfs::exists(data.join(::workspace::PACKAGES_DIR).join(id)).unwrap_or(true)
        {
            return Ok(json!({
                "id": id, "editable": true, "on": self.working_summary().on, "target": self.working_summary().id == id,
                "package": {"name": crate::app::patch_store::SCRATCH_LABEL},
                "items": [], "problems": [],
            }));
        }
        if !self.reads_kept_aside() {
            return read_with(&data, id, store.as_deref());
        }
        // What was found of it last stands until [`Self::package_checked`]
        // has what is found of it now.
        let mut read = read_unchecked(&data, &self.package_set(), id)?;
        if let Some(last) = self.package_document.read.as_ref().filter(|last| last["id"] == id) {
            read["problems"] = last["problems"].clone();
        }
        read["checking"] = json!(true);
        Ok(read)
    }

    /// Package `id` as its page shows it; none for one that is not there.
    pub(crate) fn package_as_read(&self, id: &str) -> Option<Value> {
        self.read_package(id).ok()
    }

    /// Keeps the open document up with the packages as they are, and with
    /// what is found wrong with it, which a thread reads where opening it did
    /// not. The page asks every frame.
    pub(crate) fn package_checked(&mut self) {
        let aside = self.reads_kept_aside();
        let written = self.packages_written();
        let Some(id) = self.package_document.id().filter(|_| aside).map(str::to_owned) else { return };
        if self.package_document.written != written {
            self.package_document.written = written;
            if let Ok(read) = self.read_package(&id) {
                self.package_document.read = Some(read);
            }
        }
        if self.package_document.read.as_ref().is_none_or(|r| r["checking"] != true) {
            return;
        }
        let of = (id.clone(), self.package_document.revision, written);
        let data = self.data_root();
        #[cfg(feature = "native")]
        let store = Some(self.tags_root());
        #[cfg(not(feature = "native"))]
        let store: Option<std::path::PathBuf> = None;
        let doc = &mut self.package_document;
        let found = doc.checked.get(&of, aside, || move || problems(&data, &id, store.as_deref()));
        let mut found = found.filter(|(seen, _)| **seen == of).map(|(_, found)| Value::Array(found.to_vec()));
        if doc.checked.stopped(&of) {
            found = Some(json!([{"kind": "read", "message": "The check stopped. The Log says why"}]));
        }
        if let (Some(read), Some(found)) = (&mut doc.read, found) {
            read["problems"] = found;
            read["checking"] = json!(false);
        }
    }

    /// Package `id` for the pane beside a document, without what is wrong
    /// with it: `None` until it is read, then the last one read, which is
    /// `None` for a package that is not there.
    pub(crate) fn package_beside(&self, kept: &mut PaneRead, id: &str) -> Option<Option<Value>> {
        let of = (id.to_owned(), self.packages_written());
        let (data, set, package) = (self.data_root(), self.package_set(), id.to_owned());
        let (last, read) = kept.get(&of, self.reads_kept_aside(), || move || read_unchecked(&data, &set, &package).ok())?;
        (last.0 == id).then(|| Option::clone(read))
    }

    pub(crate) fn refresh_package_document(&mut self) {
        self.package_document.revision += 1;
        if let Some(id) = self.package_document.id()
            && let Ok(read) = self.read_package(id)
        {
            self.package_document.read = Some(read);
            self.package_document.picked_item = None;
            self.package_document.reveal_item = false;
        }
    }

    pub(in crate::app) fn package_command(&mut self, method: &'static str, params: Value) {
        // The name before a rename, for the receipt.
        let before = self.package_document.name().map(str::to_owned);
        let answer = self.package_call(method, &params).and_then(|reply| {
            if let Some(id) = reply["id"].as_str() {
                if method == m::PACKAGE_NEW {
                    self.package_call(m::PACKAGE_TARGET, &json!({"id": id}))?;
                }
                if matches!(method, m::PACKAGE_NEW | m::PACKAGE_PATCH_ADD) {
                    self.open_package_document(id);
                }
            }
            Ok(reply)
        });
        self.package_receipt(method, &params, before.as_deref(), answer);
    }

    /// Name the open package, returning a refusal to its name field.
    pub(crate) fn rename_package_document(&mut self, name: &str) -> Result<(), String> {
        let id = self.package_document.id().ok_or("Open a package first")?;
        let params = json!({"id": id, "path": "name", "value": name});
        let before = self.package_document.name().map(str::to_owned);
        let reply = self.package_call(m::PACKAGE_SET, &params)?;
        self.package_receipt(m::PACKAGE_SET, &params, before.as_deref(), Ok(reply));
        Ok(())
    }

    fn package_receipt(&mut self, method: &'static str, params: &Value, before: Option<&str>, answer: Result<Value, String>) {
        // The page and the status bar say what was done in words; the Log
        // keeps the reply.
        self.package_document.receipt = None;
        match &answer {
            Ok(reply) => {
                self.log_only(format!("{method} {reply}"));
                let said = receipt(method, params, before, reply);
                self.info(said.clone());
                self.package_document.receipt = Some(said);
            }
            Err(e) => self.error(e.clone()),
        }
        self.package_document.result = Some((method, answer));
    }
}

/// What a package command did, in words: the package page and the status
/// bar say it, and the Log keeps the reply. `before` is the package's name
/// before the command.
fn receipt(method: &str, params: &Value, before: Option<&str>, reply: &Value) -> String {
    let id = reply["id"].as_str().or(params["id"].as_str()).unwrap_or("the package");
    match method {
        m::PACKAGE_SET if params["path"] == "name" => {
            let new = params["value"].as_str().unwrap_or_default();
            match before {
                Some(old) if old != new => format!("Renamed {old} to {new}. Package ID stays {id}."),
                _ => format!("Named {new}. Package ID stays {id}."),
            }
        }
        m::PACKAGE_SET => format!("Set {} of {id}.", params["path"].as_str().unwrap_or("a field")),
        m::PACKAGE_NEW => format!("Made {} ({id}). Edits go to it.", params["name"].as_str().unwrap_or(id)),
        m::PACKAGE_TARGET => format!("Edits go to {id}."),
        m::PACKAGE_ENABLE if params["on"] == true => format!("{id} is on."),
        m::PACKAGE_ENABLE => format!("{id} is off."),
        m::PACKAGE_EXPORT => match reply["out"].as_str() {
            Some(out) => format!("Exported {id} to {out}."),
            None => format!("Exported {id}."),
        },
        m::PACKAGE_PICTURE if reply["image"].is_string() => format!("{id} has a new picture."),
        m::PACKAGE_PICTURE => format!("{id} has no picture."),
        m::PACKAGE_ITEM_REMOVE => format!("Took an item out of {id}. Its file stays in the folder."),
        m::PACKAGE_PLAY => format!("Playing {id} on {}.", params["map"].as_str().unwrap_or("its map")),
        m::PACKAGE_CHECK => format!("Checked {id}."),
        // The browser's, which goes on (`app::package_levels`).
        m::PACKAGE_BUILD if reply["building"] == true => format!("Building {id} out of your disc\u{2026}"),
        m::PACKAGE_BUILD => format!("Built {id}."),
        _ => format!("{method} done for {id}. The Log has its reply."),
    }
}

#[cfg(test)]
mod receipt_tests {
    use super::super::method as m;
    use super::receipt;
    use serde_json::json;

    #[test]
    fn a_rename_says_the_old_and_new_names_and_that_the_id_stays() {
        let params = json!({"id": "ux-5", "path": "name", "value": "ReviewUX"});
        let reply = json!({"id": "ux-5", "items": 0, "hash": "0123456789abcdef", "path": "name", "value": "ReviewUX"});
        assert_eq!(
            receipt(m::PACKAGE_SET, &params, Some("Review"), &reply),
            "Renamed Review to ReviewUX. Package ID stays ux-5."
        );
        assert_eq!(
            receipt(m::PACKAGE_ENABLE, &json!({"id": "ux-5", "on": false}), None, &json!({})),
            "ux-5 is off."
        );
        // No command's receipt is its reply.
        let other = receipt(m::PACKAGE_CHECK, &json!({"id": "ux-5"}), None, &reply);
        assert!(!other.contains("0123456789abcdef"), "{other}");
    }
}
