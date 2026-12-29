//! The dialogs and pickers Studio opens over its window, and the one place
//! that opens and closes them (docs/apps/studio/agent-api/agent-api.md,
//! "Dialogs"). The window's buttons and `shell.dialog` run the same
//! switches, so an agent sees what a click sees. A dialog whose state the
//! app holds (New map, Games, New tag) is switched here at once; a popup
//! only the window draws (About) is
//! queued for its next frame, and the window reports what it shows. A tool
//! (New picture, Make,
//! the keyboard shortcuts) is a page, not a dialog: its id opens and closes
//! its tab ([`App::open_tool_page`]). The question about unsaved changes is
//! listed while one waits, and closing it is its Cancel; what the person does
//! in the window asks it, a call never does ([`unsaved_ask`]). The question
//! about a package file that was read ([`PACKAGE_IMPORT`]) is listed the same
//! way.

use serde_json::{Value, json};
use starter_map::Kind;

use super::{Answer, App, unsaved_ask};
use super::assets::NewTagScope;
use super::new_map::NewMapForm;

/// One dialog an agent can open and close.
pub struct DialogInfo {
    pub id: &'static str,
    pub label: &'static str,
    /// What it is for, in one line.
    pub about: &'static str,
    /// Drawn by the window alone: a headless Studio refuses it.
    pub window: bool,
}

pub const DIALOGS: &[DialogInfo] = &[
    DialogInfo { id: "play-setup", label: "Play setup", about: "Choose the level's sandbox and starting loadout", window: false },
    DialogInfo { id: "command-bar", label: "Command pane", about: "Search commands and destinations without running a result", window: false },
    DialogInfo { id: "new-map", label: "New", about: "New with Level selected. Choose a starter, name and game types", window: false },
    DialogInfo { id: "asset-new", label: "New vehicle, weapon or skybox", about: "Name a new vehicle, weapon or skybox, and say what it starts from", window: false },
    DialogInfo { id: "export-level", label: "Export level", about: "Choose this game or check the original Xbox file without saving", window: false },
    DialogInfo { id: "new-asset", label: "New asset", about: "The New picture page: paint one, bring one in or have one made, and keep it in a package", window: false },
    DialogInfo { id: "imports", label: "Games", about: "The Games page: every disc and folder of maps, its conversion, what failed and what was left out", window: false },
    DialogInfo { id: "new-tag", label: "New tag", about: "Make a tag in a package", window: false },
    DialogInfo { id: "bring", label: "Bring into", about: "Preview a tag from another level or copy it to a new path", window: false },
    // The tools: each opens its page of the strip (docs/apps/studio/frame.md, "Tool pages").
    DialogInfo { id: "make", label: "Make", about: "The Make page: pictures like one of the game's, and pictures and sounds from code", window: false },
    DialogInfo { id: "shortcuts", label: "Keyboard shortcuts", about: "The keyboard shortcuts page", window: false },
    DialogInfo { id: "training", label: "Bots and training", about: "The Bots and training page: clankers trained over rounds, test matches, and the superbounce search", window: false },
    DialogInfo { id: "settings", label: "Settings", about: "Choose a theme, notifications and assistant settings", window: false },
    DialogInfo { id: "kit", label: "Component kit", about: "The component kit page: every part of the window in every state", window: false },
    DialogInfo { id: "generate-lightmaps", label: "Generate lightmaps", about: "The Generate lightmaps page: bake maps one after another and follow the queue", window: false },
    DialogInfo { id: "scenarios", label: "Open", about: "Open levels, tags, packages and recent levels", window: false },
    DialogInfo { id: "open-package", label: "Open package", about: "Open with Packages selected", window: false },
    DialogInfo { id: "about", label: concat!("About ", crate::product!()), about: "ick's mark, the version, the credits and the .ASS Error photo", window: false },
];

/// What the dialogs hold that the app owns, and the requests between the
/// socket and the window's popups.
#[derive(Default)]
pub struct Dialogs {
    /// The draft of a new vehicle, weapon or skybox, while its dialog is open.
    pub asset_new: Option<super::asset_docs::NewForm>,
    /// The command pane's first text.
    pub command_query: Option<String>,
    pub open_path: Option<std::path::PathBuf>,
    pub open_query: Option<String>,
    /// The Open picker's requested tab, consumed on its next frame.
    pub(crate) open_tab: Option<usize>,
    /// A draft for the Game prompt. Never submitted by a panel request.
    pub game_query: Option<String>,
    /// Sample Console replies and completion names, for isolated tours only.
    pub(crate) game_stand_in: bool,
    pub new_map: Option<NewMapForm>,
    pub(crate) tour_move: Option<(super::package_journal::ChangeRef, Option<String>)>,
    pub(crate) tour_home_query: Option<String>,
    pub(crate) level_draft: Option<NewMapForm>,
    pub(crate) tag_draft: Option<super::assets::NewTagDraft>,
    /// The build running was asked for by the dialog (or File > New):
    /// the new map opens in block-out ([`App::land_new_map`]).
    pub land: bool,
    /// Popups the window draws: `(id, open)`, in the order asked.
    want: Vec<(&'static str, bool)>,
    /// The window's popups open as it last drew.
    shown: Vec<&'static str>,
}

impl Dialogs {
    /// The request for popup `id`, taken by the code that draws it.
    pub fn take_want(&mut self, id: &str) -> Option<bool> {
        let at = self.want.iter().position(|(w, _)| *w == id)?;
        Some(self.want.remove(at).1)
    }

    /// Takes the request for popup `id` when it is to be `open`.
    pub fn take_want_if(&mut self, id: &str, open: bool) -> bool {
        match self.want.iter().position(|w| w.0 == id && w.1 == open) {
            Some(at) => {
                self.want.remove(at);
                true
            }
            None => false,
        }
    }

    /// The window drew popup `id` open or closed.
    pub fn show(&mut self, id: &'static str, open: bool) {
        self.shown.retain(|s| *s != id);
        if open {
            self.shown.push(id);
        }
    }

    fn queue(&mut self, id: &'static str, open: bool) {
        self.want.retain(|(w, _)| *w != id);
        self.want.push((id, open));
    }

    /// What popup `id` was asked to be and is not yet: open, or closed.
    pub(crate) fn wanted(&self, id: &str) -> Option<bool> {
        self.want.iter().find(|(w, _)| *w == id).map(|(_, open)| *open)
    }
}

/// The question about a package file that was read and not brought in yet.
/// `package.import` is its Import.
pub const PACKAGE_IMPORT: &str = "package-import";

/// Why a dialog did not switch.
pub enum DialogError {
    /// No such dialog: the ids are listed.
    Unknown(String),
    /// The dialog cannot be as asked now.
    Refused(String),
    /// A field is not one the dialog takes.
    Invalid(String),
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Whether dialog `id` is open now.
    pub fn dialog_open(&self, id: &str) -> bool {
        match id {
            unsaved_ask::UNSAVED => self.pending().is_some(),
            PACKAGE_IMPORT => self.patch_state.import.is_some(),
            "new-map" => self.dialogs.new_map.is_some(),
            "asset-new" => self.dialogs.asset_new.is_some(),
            "export-level" => self.xbox.asks,
            "imports" => self.imports_visible(),
            "git" => self.link_page_open(super::shell::LinkPage::History),
            "new-tag" => self.edits.new_tag.is_some(),
            "bring" => self.patch_state.bring.is_some(),
            _ if tool_page(id).is_some() => tool_page(id).is_some_and(|page| self.link_page_open(page)),
            _ => self.dialogs.wanted(id).unwrap_or_else(|| self.dialogs.shown.contains(&id)),
        }
    }

    /// Every dialog with whether it is open, for `shell.dialogs`; the
    /// question about unsaved changes first, while one waits.
    pub fn dialog_list(&self) -> Vec<Value> {
        let asked = self.unsaved_asks().map(|asks| {
            json!({
                "id": unsaved_ask::UNSAVED,
                "label": "Unsaved changes",
                "about": "What to do with the changes an action would lose",
                "open": true,
                "window": false,
                "asks": format!("{} {}", asks.question, asks.detail).trim_end(),
                "unsaved": asks.unsaved,
            })
        });
        let listed = DIALOGS
            .iter()
            .map(|d| json!({"id": d.id, "label": d.label, "about": d.about, "open": self.dialog_open(d.id), "window": d.window}));
        asked.into_iter().chain(self.import_asks()).chain(listed).collect()
    }

    /// The question about a package file, while one waits.
    fn import_asks(&self) -> Option<Value> {
        let a = &self.patch_state.import.as_ref()?.archive;
        Some(json!({
            "id": PACKAGE_IMPORT,
            "label": "Import a package",
            "about": "Whether to bring in the package file that was read",
            "open": true,
            "window": false,
            "asks": if a.exists { format!("Replace your copy of {}?", a.name) } else { format!("Import {}?", a.name) },
        }))
    }

    /// `shell.dialog` on the question about a package file: closing it is its
    /// Cancel, and nothing is brought in.
    fn import_set(&mut self, open: bool, fields: &Value) -> Result<&'static str, DialogError> {
        if open {
            return Err(DialogError::Refused("The question about a package file comes up when one is read".into()));
        }
        if !fields.is_null() {
            return Err(DialogError::Invalid("the question about a package file takes no fields".into()));
        }
        self.patch_state.import = None;
        Ok(PACKAGE_IMPORT)
    }

    /// `shell.dialog` on the question about unsaved changes: closing it is
    /// its Cancel. Save and Discard are the person's, or a call's of its own.
    fn unsaved_set(&mut self, open: bool, fields: &Value) -> Result<&'static str, DialogError> {
        if open {
            return Err(DialogError::Refused("The question about unsaved changes comes up by itself. It cannot be opened".into()));
        }
        if !fields.is_null() {
            return Err(DialogError::Invalid("the question about unsaved changes takes no fields".into()));
        }
        self.resolve(Answer::Cancel);
        Ok(unsaved_ask::UNSAVED)
    }

    /// Opens or closes dialog `id` (`shell.dialog`). `fields` presets the
    /// New map dialog (`name`, `kind`, `starter`). `window` is whether a
    /// Studio window draws. The dialog's id is answered.
    pub fn dialog_set(&mut self, id: &str, open: bool, fields: &Value, window: bool) -> Result<&'static str, DialogError> {
        if id.eq_ignore_ascii_case("git") {
            if !fields.is_null() {
                return Err(DialogError::Invalid("This page takes no fields".into()));
            }
            let page = super::shell::LinkPage::History;
            if open {
                self.open_tool_page(page);
            } else {
                self.close_tool_page(page);
            }
            return Ok("git");
        }
        if id.eq_ignore_ascii_case(unsaved_ask::UNSAVED) {
            return self.unsaved_set(open, fields);
        }
        if id.eq_ignore_ascii_case(PACKAGE_IMPORT) {
            return self.import_set(open, fields);
        }
        let info = DIALOGS.iter().find(|d| d.id.eq_ignore_ascii_case(id) || d.label.eq_ignore_ascii_case(id)).ok_or_else(|| {
            let ids: Vec<&str> = DIALOGS.iter().map(|d| d.id).collect();
            DialogError::Unknown(format!("no dialog {id:?}: the dialogs are {}", ids.join(", ")))
        })?;
        if !fields.is_null() && !matches!(info.id, "new-map" | "export-level" | "command-bar" | "bring" | "scenarios" | "open-package") {
            return Err(DialogError::Invalid(format!("the {} dialog takes no fields", info.label)));
        }
        if info.window && !window {
            return Err(DialogError::Refused(format!("{} is drawn by the ick window", info.label)));
        }
        match (info.id, open) {
            ("export-level", _) => {
                let target = match fields {
                    Value::Null => "this",
                    Value::Object(map) if map.is_empty() => "this",
                    Value::Object(map) if map.len() == 1 => map.get("target").and_then(Value::as_str).unwrap_or(""),
                    _ => "",
                };
                if !matches!(target, "this" | "xbox") {
                    return Err(DialogError::Invalid("Export level takes only target, either this or xbox".into()));
                }
                if !open {
                    if self.xbox.asks {
                        self.leave_xbox_export();
                    }
                } else if target == "xbox" {
                    if let Some(why) = self.xbox_export_off() {
                        return Err(DialogError::Refused(why.into()));
                    }
                    self.ask_xbox_export();
                } else if self.session.is_open() {
                    self.ask_game_export();
                } else {
                    return Err(DialogError::Refused("Open a level first".into()));
                }
            }
            ("play-setup", true) if self.session.map_name().is_none() => {
                return Err(DialogError::Refused("Open a map first".into()));
            }
            ("scenarios" | "open-package", true) => {
                let (query, tab) = open_fields(info.id, fields)?;
                let other = if info.id == "scenarios" { "open-package" } else { "scenarios" };
                self.dialogs.queue(other, false);
                self.dialogs.open_query = Some(query.to_owned());
                self.dialogs.open_tab = tab;
                self.dialogs.queue(info.id,true);
            }
            ("command-bar", _) => {
                let mut query = String::new();
                if !fields.is_null() {
                    let object = fields.as_object().ok_or_else(|| DialogError::Invalid("command-bar fields must be an object".into()))?;
                    for (key, value) in object {
                        match (key.as_str(), value.as_str()) {
                            ("query", Some(q)) if !q.contains('\0') => query = q.to_owned(),
                            _ => return Err(DialogError::Invalid("command-bar accepts a text query".into())),
                        }
                    }
                }
                self.dialogs.command_query = open.then_some(query);
                self.dialogs.queue(info.id, open);
            }
            ("new-map", true) => {
                let mut form = self.dialogs.new_map.clone().unwrap_or_default();
                form.built = false;
                form.route = 0;
                preset_new_map(&mut form, fields)?;
                self.dialogs.new_map = Some(form);
            }
            ("asset-new", true) => self.ask_new_asset(),
            ("asset-new", false) => self.dialogs.asset_new = None,
            ("new-map", false) => {
                self.dialogs.new_map = None;
                self.forget_new_drafts();
            }
            ("bring", false) => self.patch_state.bring = None,
            ("bring", true) => {
                let values = fields.as_object().ok_or_else(|| DialogError::Invalid("bring needs fields.tag".into()))?;
                for (key, value) in values {
                    let valid = match key.as_str() {
                        "tag" | "text" => value.as_str().is_some_and(|s| !s.chars().any(char::is_control)),
                        "copy" | "count" => value.is_boolean(),
                        _ => false,
                    };
                    if !valid {
                        return Err(DialogError::Invalid("bring takes tag and text as strings, copy and count as booleans".into()));
                    }
                }
                let tag = fields["tag"].as_str().ok_or_else(|| DialogError::Invalid("bring needs fields.tag".into()))?;
                ::workspace::edits::parse_key(tag).map_err(DialogError::Invalid)?;
                self.patch_state.ask_bring(tag, fields["copy"] == true, fields["text"].as_str());
                if fields["count"] == true {
                    self.bring_count();
                }
            }
            ("imports", _) => self.imports_show(open, None),
            (id, open) if tool_page(id).is_some() => match tool_page(id) {
                Some(page) if open => self.open_tool_page(page),
                Some(page) => self.close_tool_page(page),
                None => {}
            },
            // The one New tag flow, prefilled from the page in front.
            ("new-tag", true) if self.edits.new_tag.is_none() => {
                self.open_new_tag(NewTagScope::Repository, self.new_tag_context());
            }
            ("new-tag", true) => {}
            ("new-tag", false) => self.cancel_new_tag(),
            (_, open) => self.dialogs.queue(info.id, open),
        }
        Ok(info.id)
    }
}

fn open_fields<'a>(id: &str, fields: &'a Value) -> Result<(&'a str, Option<usize>), DialogError> {
    let mut query = "";
    let mut tab = None;
    if fields.is_null() {
        return Ok((query, tab));
    }
    let invalid = || DialogError::Invalid(if id == "open-package" {
        "Open package takes a text query".into()
    } else {
        "Open takes a text query and tab levels, tags, recent or browse".into()
    });
    for (key, value) in fields.as_object().ok_or_else(invalid)? {
        match (key.as_str(), value.as_str()) {
            ("query", Some(text)) if !text.contains('\0') => query = text,
            ("tab", Some(name)) if id == "scenarios" => {
                tab = Some(match name {
                    "levels" => 0,
                    "tags" => 1,
                    "recent" => 3,
                    "browse" => 4,
                    _ => return Err(invalid()),
                });
            }
            _ => return Err(invalid()),
        }
    }
    Ok((query, tab))
}

/// The tool page dialog `id` opens, if it is a tool's.
fn tool_page(id: &str) -> Option<super::shell::LinkPage> {
    super::shell::LinkPage::from_key(id).filter(|p| p.is_tool())
}

/// `name`, `kind`, `starter`, `replace` and `bring` of a `shell.dialog {id: "new-map"}`.
fn preset_new_map(form: &mut NewMapForm, fields: &Value) -> Result<(), DialogError> {
    let Some(map) = fields.as_object() else {
        return if fields.is_null() { Ok(()) } else { Err(DialogError::Invalid("fields is an object: name, kind, starter, replace, bring".into())) };
    };
    for (key, value) in map {
        if key == "replace" {
            form.replace = value.as_bool().ok_or_else(|| DialogError::Invalid("replace is true or false".into()))?;
            continue;
        }
        if key == "bring" {
            form.bring = value.as_bool().ok_or_else(|| DialogError::Invalid("bring is true or false".into()))?;
            continue;
        }
        let text = value.as_str().ok_or_else(|| DialogError::Invalid(format!("{key} is a string")))?;
        match key.as_str() {
            "name" => {
                form.suggest_title = false;
                (form.title, form.there) = (text.to_owned(), Default::default());
            }
            "kind" => form.kind = Kind::parse(text).map_err(|e| DialogError::Invalid(e.to_string()))?,
            "starter" => {
                form.modes = None;
                form.template = starter_map::TEMPLATES
                    .iter()
                    .map(|(name, _)| *name)
                    .find(|name| *name == text)
                    .ok_or_else(|| DialogError::Invalid(format!("no starter {text:?} (map.templates lists them)")))?;
            }
            other => return Err(DialogError::Invalid(format!("the New dialog takes name, kind, starter, replace and bring, not {other}"))),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_new_map_dialog_opens_with_its_fields_and_closes() {
        let mut app = App::new();
        assert!(!app.dialog_open("new-map"));
        app.dialog_set("new-map", true, &json!({"name": "Hill", "starter": "empty", "kind": "campaign"}), false).ok().unwrap();
        let form = app.dialogs.new_map.clone().unwrap();
        assert_eq!((form.title.as_str(), form.template, form.kind), ("Hill", "empty", Kind::Campaign));
        assert!(app.dialog_open("new-map"));
        app.dialog_set("New", false, &Value::Null, false).ok().unwrap();
        assert!(!app.dialog_open("new-map"));
    }

    #[test]
    fn a_name_that_is_taken_says_what_of() {
        let t = tempfile::tempdir().unwrap();
        crate::app::light_bake::gate::studio_map(t.path(), "yard");
        let sources = t.path().join("maps/yard/sources/yard");
        std::fs::create_dir_all(&sources).unwrap();
        std::fs::write(sources.join("ruin.building.yaml"), "").unwrap();
        let mut form = NewMapForm { replace: true, ..NewMapForm::default() };
        let there = form.look_up(t.path(), "yard").unwrap();
        assert_eq!((there.title.as_str(), there.holds.as_str()), ("yard", "its level, all that is placed in it and 1 building"));
        assert!(form.replace, "the fields said so before it was looked up");
        assert!(form.look_up(t.path(), "hill").is_none());
        assert!(!form.replace, "that was said of the yard");
        assert!(preset_new_map(&mut form, &json!({"replace": "yes"})).is_err());
        assert!(preset_new_map(&mut form, &json!({"replace": true})).is_ok() && form.replace);
        assert!(preset_new_map(&mut form, &json!({"bring": 1})).is_err());
        assert!(preset_new_map(&mut form, &json!({"bring": true})).is_ok() && form.bring);
    }

    #[test]
    fn open_can_be_queued_for_a_capture_without_a_window() {
        let mut app = App::new();
        app.dialog_set("scenarios", true, &json!({"query":"yard","tab":"tags"}), false).ok().unwrap();
        assert_eq!(app.dialogs.open_query.as_deref(), Some("yard"));
        assert_eq!(app.dialogs.open_tab, Some(1));
        assert!(matches!(app.dialog_set("scenarios", true, &json!({"tab":"none"}), false), Err(DialogError::Invalid(_))));
        assert_eq!(app.dialogs.open_tab, Some(1));
        assert!(!app.dialog_open("open-package"));
        assert!(app.dialog_open("scenarios"));
        assert_eq!(app.dialogs.take_want("scenarios"), Some(true));
        assert_eq!(app.dialogs.take_want("scenarios"), None);
        app.dialogs.show("scenarios", true);
        assert!(app.dialog_open("scenarios"));
    }

    #[test]
    fn an_unknown_dialog_names_the_ids() {
        let mut app = App::new();
        let Err(DialogError::Unknown(why)) = app.dialog_set("nope", true, &Value::Null, true) else { panic!("unknown") };
        assert!(why.contains("new-map") && why.contains("scenarios"), "{why}");
        assert!(matches!(app.dialog_set("imports", true, &json!({"x": "y"}), true), Err(DialogError::Invalid(_))));
    }

    #[test]
    fn the_state_dialogs_switch_their_own_flags() {
        let mut app = App::new();
        for id in ["new-asset", "imports", "new-tag"] {
            app.dialog_set(id, true, &Value::Null, false).ok().unwrap();
            assert!(app.dialog_open(id), "{id}");
            app.dialog_set(id, false, &Value::Null, false).ok().unwrap();
            assert!(!app.dialog_open(id), "{id}");
        }
    }
}
