//! The dialogs and pickers Studio opens over its window, and the one place
//! that opens and closes them (docs/apps/studio/agent-api/agent-api.md,
//! "Dialogs"). The window's buttons and `shell.dialog` run the same
//! switches, so an agent sees what a click sees. A dialog whose state the
//! app holds (New map, Games, New tag) is switched here at once; a popup
//! only the window draws (the Scenarios picker, Open package, About) is
//! queued for its next frame, and the window reports what it shows. A tool
//! (New picture, Make, Versions,
//! the keyboard shortcuts) is a page, not a dialog: its id opens and closes
//! its tab ([`App::open_tool_page`]).

use std::path::Path;

use serde_json::{Value, json};
use starter_map::{Kind, replaced};

use super::App;
use super::assets::NewTagScope;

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
    DialogInfo { id: "new-map", label: "New scenario", about: "Name a scenario, pick a starter and build it", window: false },
    DialogInfo { id: "new-asset", label: "New asset", about: "The New picture page: paint one, bring one in or have one made, and keep it in a package", window: false },
    DialogInfo { id: "imports", label: "Games", about: "The Games page: every disc and folder of maps, its conversion, what failed and what was left out", window: false },
    DialogInfo { id: "new-tag", label: "New tag", about: "Make a tag in a package", window: false },
    // The tools: each opens its page of the strip (docs/apps/studio/frame.md, "Tool pages").
    DialogInfo { id: "make", label: "Make", about: "The Make page: pictures like one of the game's, and pictures and sounds from code", window: false },
    DialogInfo { id: "history", label: "Versions", about: "The Versions page: a project's folder in Git, its commits, branches and restores", window: false },
    DialogInfo { id: "shortcuts", label: "Keyboard shortcuts", about: "The keyboard shortcuts page", window: false },
    DialogInfo { id: "training", label: "Bots and training", about: "The Bots and training page: clankers trained over rounds, test matches, and the superbounce search", window: false },
    DialogInfo { id: "settings", label: "Settings", about: "The Settings page: which kinds of long job a notification tells of", window: false },
    DialogInfo { id: "kit", label: "Component kit", about: "The component kit page: every part of the window in every state", window: false },
    DialogInfo { id: "generate-lightmaps", label: "Generate lightmaps", about: "The Generate lightmaps page: bake maps one after another and follow the queue", window: false },
    DialogInfo { id: "scenarios", label: "Scenarios", about: "The picker that opens a scenario", window: true },
    DialogInfo { id: "open-package", label: "Open package", about: "A local package, or one made for the open scenario", window: true },
    DialogInfo { id: "about", label: concat!("About ", crate::product!()), about: "ick's mark, the version, the credits and the .ASS Error photo", window: true },
];

/// The New scenario dialog's fields.
#[derive(Clone, Debug)]
pub struct NewMapForm {
    pub title: String,
    pub kind: Kind,
    /// A starter's name (`map.templates`).
    pub template: &'static str,
    /// The new map takes the place of the one of its name.
    pub replace: bool,
    /// The map name looked up last, and what is said of the map that has it.
    pub there: (String, Option<There>),
    /// Build was pressed: the dialog closes when the new map opens.
    pub built: bool,
}

/// A map that has the name the dialog was given.
#[derive(Clone, Debug, PartialEq)]
pub struct There {
    pub title: String,
    /// What it has that a new map in its place has not.
    pub holds: String,
}

impl NewMapForm {
    /// The map that is called `name`, looked up when the name is another. The
    /// yes to replacing was to the last one.
    pub fn look_up(&mut self, data: &Path, name: &str) -> Option<&There> {
        if self.there.0 != name {
            if !self.there.0.is_empty() {
                self.replace = false;
            }
            self.there = (name.to_owned(), There::of(data, name));
        }
        self.there.1.as_ref()
    }
}

impl There {
    fn of(data: &Path, name: &str) -> Option<Self> {
        if name.is_empty() || !content::store::maps_dir(data).join(name).exists() {
            return None;
        }
        let mut holds = vec!["its level".to_owned(), "all that is placed in it".to_owned()];
        holds.extend(replaced::holds(data, name));
        let last = holds.pop().unwrap_or_default();
        Some(There { title: replaced::title(data, name), holds: format!("{} and {last}", holds.join(", ")) })
    }
}

impl Default for NewMapForm {
    fn default() -> Self {
        Self {
            title: String::new(),
            kind: Kind::Multiplayer,
            template: starter_map::FIRST,
            replace: false,
            there: Default::default(),
            built: false,
        }
    }
}

/// What the dialogs hold that the app owns, and the requests between the
/// socket and the window's popups.
#[derive(Default)]
pub struct Dialogs {
    /// The command pane's first text.
    pub command_query: Option<String>,
    /// The pane was opened from the Chat (mode `agent`): its Ask
    /// row comes first, so Enter sends the text to the agent.
    pub command_agent: bool,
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

    /// What popup `id` was asked to be and is not yet: open, or closed.
    pub(crate) fn wanted(&self, id: &str) -> Option<bool> {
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
            "imports" => self.imports_visible(),
            "new-tag" => self.edits.new_tag.is_some(),
            _ if tool_page(id).is_some() => tool_page(id).is_some_and(|page| self.link_page_open(page)),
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
    /// The Chat's row: the command pane, empty, its Ask row first.
    pub fn open_bar_for_agent(&mut self) {
        self.dialogs.command_query = Some(String::new());
        self.dialogs.command_agent = true;
        self.dialogs.queue("command-bar", true);
    }

    pub fn dialog_set(&mut self, id: &str, open: bool, fields: &Value, window: bool) -> Result<&'static str, DialogError> {
        let info = DIALOGS.iter().find(|d| d.id == id || d.label.eq_ignore_ascii_case(id)).ok_or_else(|| {
            let ids: Vec<&str> = DIALOGS.iter().map(|d| d.id).collect();
            DialogError::Unknown(format!("no dialog {id:?}: the dialogs are {}", ids.join(", ")))
        })?;
        if !fields.is_null() && !matches!(info.id, "new-map" | "command-bar") {
            return Err(DialogError::Invalid(format!("the {} dialog takes no fields", info.label)));
        }
        if info.window && !window {
            return Err(DialogError::Refused(format!("{} is drawn by the ick window", info.label)));
        }
        match (info.id, open) {
            ("play-setup", true) if self.session.map_name().is_none() => {
                return Err(DialogError::Refused("Open a map first".into()));
            }
            ("command-bar", _) => {
                let mut query = String::new();
                let mut agent = false;
                if !fields.is_null() {
                    let object = fields.as_object().ok_or_else(|| DialogError::Invalid("command-bar fields must be an object".into()))?;
                    for (key, value) in object {
                        match (key.as_str(), value.as_str()) {
                            ("query", Some(q)) if !q.contains('\0') => query = q.to_owned(),
                            ("mode", Some("agent")) => agent = true,
                            ("mode", Some("all")) => {}
                            _ => return Err(DialogError::Invalid("command-bar accepts a text query and mode all or agent".into())),
                        }
                    }
                }
                self.dialogs.command_query = open.then_some(query);
                self.dialogs.command_agent = open && agent;
                self.dialogs.queue(info.id, open);
            }
            ("new-map", true) => {
                let mut form = self.dialogs.new_map.take().unwrap_or_default();
                form.built = false;
                preset_new_map(&mut form, fields)?;
                self.dialogs.new_map = Some(form);
            }
            ("new-map", false) => self.dialogs.new_map = None,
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

/// The tool page dialog `id` opens, if it is a tool's.
fn tool_page(id: &str) -> Option<super::shell::LinkPage> {
    super::shell::LinkPage::from_key(id).filter(|p| p.is_tool())
}

/// `name`, `kind`, `starter` and `replace` of a `shell.dialog {id: "new-map"}`.
fn preset_new_map(form: &mut NewMapForm, fields: &Value) -> Result<(), DialogError> {
    let Some(map) = fields.as_object() else {
        return if fields.is_null() { Ok(()) } else { Err(DialogError::Invalid("fields is an object: name, kind, starter, replace".into())) };
    };
    for (key, value) in map {
        if key == "replace" {
            form.replace = value.as_bool().ok_or_else(|| DialogError::Invalid("replace is true or false".into()))?;
            continue;
        }
        let text = value.as_str().ok_or_else(|| DialogError::Invalid(format!("{key} is a string")))?;
        match key.as_str() {
            "name" => (form.title, form.there) = (text.to_owned(), Default::default()),
            "kind" => form.kind = Kind::parse(text).map_err(|e| DialogError::Invalid(e.to_string()))?,
            "starter" => {
                form.template = starter_map::TEMPLATES
                    .iter()
                    .map(|(name, _)| *name)
                    .find(|name| *name == text)
                    .ok_or_else(|| DialogError::Invalid(format!("no starter {text:?} (map.templates lists them)")))?;
            }
            other => return Err(DialogError::Invalid(format!("the New scenario dialog takes name, kind, starter and replace, not {other}"))),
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
        app.dialog_set("New scenario", false, &Value::Null, false).ok().unwrap();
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
        for id in ["new-asset", "imports", "new-tag"] {
            app.dialog_set(id, true, &Value::Null, false).ok().unwrap();
            assert!(app.dialog_open(id), "{id}");
            app.dialog_set(id, false, &Value::Null, false).ok().unwrap();
            assert!(!app.dialog_open(id), "{id}");
        }
    }
}
