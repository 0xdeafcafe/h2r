//! The dialogs and pickers Studio opens over its window, and the one place
//! that opens and closes them (docs/apps/studio/agent-api/agent-api.md,
//! "Dialogs"). The window's buttons and `shell.dialog` run the same
//! switches, so an agent sees what a click sees. A dialog whose state the
//! app holds (New map, New asset, Generate lightmaps, Imports, New tag) is
//! switched here at once; a popup only the window draws (the Scenarios
//! picker, Open package) is queued for its next frame, and the window
//! reports what it shows.

use serde_json::{Value, json};
use starter_map::Kind;

use super::App;
use super::assets::{NewTagDraft, NewTagScope};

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
    DialogInfo { id: "command-bar", label: "Command bar", about: "Search commands and destinations without running a result", window: false },
    DialogInfo { id: "new-map", label: "New map", about: "Name a map, pick a starter and build it", window: false },
    DialogInfo { id: "new-asset", label: "New asset", about: "Make a picture with Codex and keep it in a package", window: false },
    DialogInfo { id: "lightmaps", label: "Lightmaps", about: "Each BSP's lightmap, the shading views and Bake", window: false },
    DialogInfo { id: "imports", label: "Imports", about: "Halo 1 and 3 conversions: state, failures and gaps", window: false },
    DialogInfo { id: "new-tag", label: "New tag", about: "Make a tag in a package", window: false },
    DialogInfo { id: "scenarios", label: "Scenarios", about: "The picker that opens a scenario", window: true },
    DialogInfo { id: "open-package", label: "Open package", about: "The packages made for the open scenario", window: true },
];

/// The New map dialog's fields.
#[derive(Clone, Debug)]
pub struct NewMapForm {
    pub title: String,
    pub kind: Kind,
    /// A starter's name (`map.templates`).
    pub template: &'static str,
    /// Build was pressed: the dialog closes when the new map opens.
    pub built: bool,
}

impl Default for NewMapForm {
    fn default() -> Self {
        Self { title: String::new(), kind: Kind::Multiplayer, template: "courtyard", built: false }
    }
}

/// What the dialogs hold that the app owns, and the requests between the
/// socket and the window's popups.
#[derive(Default)]
pub struct Dialogs {
    /// Initial text and whether to restrict the bar to destinations.
    pub command_query: Option<(String, bool)>,
    pub new_map: Option<NewMapForm>,
    /// The build running was asked for by the dialog (or File > New scenario):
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

    fn wanted(&self, id: &str) -> Option<bool> {
        self.want.iter().find(|(w, _)| *w == id).map(|(_, open)| *open)
    }
}

/// Why a dialog did not switch.
pub enum DialogError {
    /// No such dialog: the ids are listed.
    Unknown(String),
    /// The dialog cannot be as asked now.
    Refused(String),
    /// A field is not one the dialog takes.
    Invalid(String),
}

impl App {
    /// Whether dialog `id` is open now.
    pub fn dialog_open(&self, id: &str) -> bool {
        match id {
            "new-map" => self.dialogs.new_map.is_some(),
            "new-asset" => self.new_asset.form.open,
            "lightmaps" => self.lightmaps_view.open,
            "imports" => self.imports_visible(),
            "new-tag" => self.edits.new_tag.is_some(),
            _ => self.dialogs.wanted(id).unwrap_or_else(|| self.dialogs.shown.contains(&id)),
        }
    }

    /// Every dialog with whether it is open, for `shell.dialogs`.
    pub fn dialog_list(&self) -> Vec<Value> {
        DIALOGS
            .iter()
            .map(|d| json!({"id": d.id, "label": d.label, "about": d.about, "open": self.dialog_open(d.id), "window": d.window}))
            .collect()
    }

    /// Opens or closes dialog `id` (`shell.dialog`). `fields` presets the
    /// New map dialog (`name`, `kind`, `starter`). `window` is whether a
    /// Studio window draws. The dialog's id is answered.
    pub fn dialog_set(&mut self, id: &str, open: bool, fields: &Value, window: bool) -> Result<&'static str, DialogError> {
        let info = DIALOGS.iter().find(|d| d.id == id || d.label.eq_ignore_ascii_case(id)).ok_or_else(|| {
            let ids: Vec<&str> = DIALOGS.iter().map(|d| d.id).collect();
            DialogError::Unknown(format!("no dialog {id:?}: the dialogs are {}", ids.join(", ")))
        })?;
        if !fields.is_null() && !matches!(info.id, "new-map" | "command-bar") {
            return Err(DialogError::Invalid(format!("the {} dialog takes no fields", info.label)));
        }
        if info.window && !window {
            return Err(DialogError::Refused(format!("{} is drawn by the Studio window", info.label)));
        }
        match (info.id, open) {
            ("play-setup", true) if self.session.map_name().is_none() => {
                return Err(DialogError::Refused("Open a map first".into()));
            }
            ("command-bar", _) => {
                let mut query = String::new();
                let mut destinations = false;
                if !fields.is_null() {
                    let object = fields.as_object().ok_or_else(|| DialogError::Invalid("command-bar fields must be an object".into()))?;
                    for (key, value) in object {
                        match (key.as_str(), value.as_str()) {
                            ("query", Some(q)) if !q.contains('\0') => query = q.to_owned(),
                            ("mode", Some("open")) => destinations = true,
                            ("mode", Some("all")) => {}
                            _ => return Err(DialogError::Invalid("command-bar accepts a text query and mode all or open".into())),
                        }
                    }
                }
                self.dialogs.command_query = open.then_some((query, destinations));
                self.dialogs.queue(info.id, open);
            }
            ("new-map", true) => {
                let mut form = self.dialogs.new_map.take().unwrap_or_default();
                form.built = false;
                preset_new_map(&mut form, fields)?;
                self.dialogs.new_map = Some(form);
            }
            ("new-map", false) => self.dialogs.new_map = None,
            ("new-asset", _) => self.new_asset.form.open = open,
            ("lightmaps", _) => self.lightmaps_view.open = open,
            ("imports", _) => self.imports_show(open, None),
            ("new-tag", true) => {
                self.edits.new_tag.get_or_insert(NewTagDraft {
                    scope: NewTagScope::Repository,
                    group: map::FourCC(*b"ligh"),
                    path: String::new(),
                    package: String::new(),
                    destination: Default::default(),
                    query: String::new(),
                    checked: None,
                });
            }
            ("new-tag", false) => self.edits.new_tag = None,
            (_, open) => self.dialogs.queue(info.id, open),
        }
        Ok(info.id)
    }
}

/// `name`, `kind` and `starter` of a `shell.dialog {id: "new-map"}`.
fn preset_new_map(form: &mut NewMapForm, fields: &Value) -> Result<(), DialogError> {
    let Some(map) = fields.as_object() else {
        return if fields.is_null() { Ok(()) } else { Err(DialogError::Invalid("fields is an object: name, kind, starter".into())) };
    };
    for (key, value) in map {
        let text = value.as_str().ok_or_else(|| DialogError::Invalid(format!("{key} is a string")))?;
        match key.as_str() {
            "name" => form.title = text.to_owned(),
            "kind" => form.kind = Kind::parse(text).map_err(|e| DialogError::Invalid(e.to_string()))?,
            "starter" => {
                form.template = starter_map::TEMPLATES
                    .iter()
                    .map(|(name, _)| *name)
                    .find(|name| *name == text)
                    .ok_or_else(|| DialogError::Invalid(format!("no starter {text:?} (map.templates lists them)")))?;
            }
            other => return Err(DialogError::Invalid(format!("the New map dialog takes name, kind and starter, not {other}"))),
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
        app.dialog_set("New map", false, &Value::Null, false).ok().unwrap();
        assert!(!app.dialog_open("new-map"));
    }

    #[test]
    fn a_popup_of_the_window_is_refused_without_one_and_queued_with_one() {
        let mut app = App::new();
        assert!(matches!(app.dialog_set("scenarios", true, &Value::Null, false), Err(DialogError::Refused(_))));
        app.dialog_set("scenarios", true, &Value::Null, true).ok().unwrap();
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
        for id in ["new-asset", "lightmaps", "imports", "new-tag"] {
            app.dialog_set(id, true, &Value::Null, false).ok().unwrap();
            assert!(app.dialog_open(id), "{id}");
            app.dialog_set(id, false, &Value::Null, false).ok().unwrap();
            assert!(!app.dialog_open(id), "{id}");
        }
    }
}
