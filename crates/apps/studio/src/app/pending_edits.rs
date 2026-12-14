//! The one list of unsaved edits that Quit, Restart, another map, Close
//! scenario, Open and another font all ask about (docs/apps/studio/studio-flow.md,
//! "Unsaved edits at every exit"): the dirty tools, the string drafts by
//! map, language and package, the environment, a typed water height, the
//! variants, scripts and other drafts.
//!
//! [`App::dispatch`] holds an action while its list has edits, and the
//! unsaved-changes dialog (`ui::pending_edits`) offers Save all, Review
//! per row, Discard and Cancel. Save all saves what it can: a row whose
//! save fails, or that only its own editor saves, stays with the reason,
//! and the action waits. A list with one dirty tool alone keeps the
//! tool's own question, which offers Save as.

use serde_json::json;
use studio_proto::method;

use super::edit_owner::EditOwner;
use super::string_drafts::DraftFilter;
use super::{Action, Answer, App, Doc, SaveTarget, ToolKind, Unsaved};

/// What an action would drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Quit or Restart: every unsaved edit.
    Exit,
    /// Another map, another source, or the scenario closed: the open
    /// map's edits and bitmaps, its strings, the environment and a typed
    /// water height.
    Map,
    /// Another font in the Font editor: the open font's edits.
    Font,
    /// A tab closed that holds its own edits: a skull set, a campaign, a
    /// game variant, the game type page's script and variant.
    Doc(Doc),
}

/// One row of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingEdit {
    /// A tool's unsaved document (the map, a playlist file, the HUD).
    Tool(ToolKind),
    /// The open font (`Font · name`): Save all writes it to its output file.
    Font(String),
    /// A draft its own editor saves: pixels, a pose, an animation,
    /// shader overrides, the rules script, a Forge or game variant, a
    /// skull set, a campaign, a Firefight or Siege layout.
    Draft(String),
    /// A HaloScript draft no map has yet.
    Script(String),
    /// The string drafts of one map, language and package.
    Strings { map: String, language: String, package: String, count: usize },
    /// The environment's time of day differs from what is saved.
    Environment { map: String },
    /// A water height typed and not yet entered.
    WaterHeight { id: String },
    /// A tab's own edits, asked about as the tab closes ([`Scope::Doc`]).
    Doc(Doc),
}

impl PendingEdit {
    /// The row's words in the dialog and in a refusal.
    pub fn label(&self, app: &App) -> String {
        match self {
            Self::Tool(tool) => app.edit_owner_name(EditOwner::Tool(*tool)),
            Self::Font(name) | Self::Draft(name) | Self::Script(name) => name.clone(),
            Self::Strings { map, language, package, count } => {
                format!("{count} string{} · {map} · {language} · {package}", plural(*count))
            }
            Self::Environment { map } => format!("Environment · {map}"),
            Self::WaterHeight { id } => format!("Water height · {id}"),
            Self::Doc(doc) => app.doc_title(*doc),
        }
    }

    /// Save all can write it here; the rest are saved in their editors.
    pub fn saves_here(&self) -> bool {
        !matches!(self, Self::Draft(_) | Self::Script(_))
    }

    /// Whether `other` is this row, whatever either counts: a string group
    /// is its map, language and package, so a save that wrote some of its
    /// drafts leaves the same row with a smaller count.
    pub fn same_row(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Strings { map, language, package, .. },
                Self::Strings { map: m, language: l, package: p, .. },
            ) => map == m && language == l && package == p,
            _ => self == other,
        }
    }
}

/// Why a `strings.draft.save` reply did not write everything: the first
/// string that failed, its reason, and how many more failed. None when
/// every draft was written.
fn strings_failure(done: &serde_json::Value) -> Option<String> {
    let failed = done["failed"].as_array().filter(|f| !f.is_empty())?;
    let first = &failed[0];
    let id = first["id"].as_str().unwrap_or("a string");
    let why = first["error"].as_str().unwrap_or("it did not save");
    Some(match failed.len() - 1 {
        0 => format!("{id}: {why}"),
        more => format!("{id}: {why} (and {more} more)"),
    })
}

/// The list a held action shows: the rows, and the reason each row that
/// did not save gave.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PendingList {
    pub edits: Vec<PendingEdit>,
    pub failed: Vec<(PendingEdit, String)>,
}

impl PendingList {
    /// Why `edit` did not save, if it did not ([`PendingEdit::same_row`]:
    /// a string group's count may have changed since).
    pub fn failure(&self, edit: &PendingEdit) -> Option<&str> {
        self.failed.iter().find(|(e, _)| e.same_row(edit)).map(|(_, why)| why.as_str())
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// Whether `action` leaves the open map: the arms of `Action::discards`
/// that drop the map's edits.
pub(super) fn leaves_map(app: &App, action: &Action) -> bool {
    match action {
        Action::InLevelPanel(inner) => leaves_map(app, inner),
        Action::OpenSource(_) | Action::OpenContent { .. } | Action::OpenStoreLevel { .. } => true,
        Action::DropFile { file, .. } => super::assets::DropKind::of(file).is_none(),
        Action::SelectMap(name) if super::tag_browse::opens_as_tags(name) => false,
        Action::SelectMap(name) => app.loaded.as_deref() != Some(name.as_str()) || app.opened_package.is_some(),
        Action::OpenPackageEntry(key) => app.opened_package.as_deref() != Some(key.as_str()),
        Action::OpenMapPack(key) => {
            app.pack_entry(key).is_some_and(|m| app.opened_pack_map() != Some(m.map.as_str()))
        }
        Action::SelectHalo1Map(_) => true,
        Action::OpenAsset { asset, map: Some(name) } | Action::OpenFields { asset, map: Some(name) } => {
            !asset.starts_with("package:")
                && (app.loaded.as_deref() != Some(name.as_str())
                    || app.opened_package.is_some()
                    || app.browsing().is_some())
        }
        Action::CloseDoc(Doc::Map) => true,
        _ => false,
    }
}

/// What `action` would drop, if it drops anything this list covers.
pub fn scope_of(app: &App, action: &Action) -> Option<Scope> {
    match action {
        Action::Quit | Action::RestartStudio => Some(Scope::Exit),
        Action::OpenFont(name) if app.font_switch_drops(name) => Some(Scope::Font),
        a if leaves_map(app, a) => Some(Scope::Map),
        Action::CloseDoc(doc) if !app.doc_edits(*doc).is_empty() => Some(Scope::Doc(*doc)),
        _ => None,
    }
}

impl App {
    /// Every unsaved edit `scope` would drop, in the dialog's order.
    pub fn pending_edits(&self, scope: Scope) -> Vec<PendingEdit> {
        let font = self.font_draft();
        if scope == Scope::Font {
            return font.into_iter().map(PendingEdit::Font).collect();
        }
        let mut out = Vec::new();
        let tools: &[ToolKind] = match scope {
            Scope::Exit => &ToolKind::ALL,
            Scope::Map | Scope::Font => &[ToolKind::Scenario, ToolKind::Textures],
            Scope::Doc(doc) => {
                if !self.doc_edits(doc).is_empty() {
                    out.push(PendingEdit::Doc(doc));
                }
                return out;
            }
        };
        out.extend(tools.iter().copied().filter(|t| self.tool_dirty(*t)).map(PendingEdit::Tool));
        let map = self.loaded_map().or_else(|| self.session.map_name()).map(str::to_owned);
        for (key, count) in self.string_drafts.groups() {
            if scope == Scope::Map && map.as_deref() != Some(key.map.as_str()) {
                continue;
            }
            out.push(PendingEdit::Strings { map: key.map, language: key.language, package: key.package, count });
        }
        let env = &self.pairing.environment;
        if let Some(map) = &env.map
            && env.dirty()
        {
            out.push(PendingEdit::Environment { map: map.clone() });
        }
        if let Some((id, _)) = &self.water.height_draft {
            out.push(PendingEdit::WaterHeight { id: id.clone() });
        }
        if scope == Scope::Exit {
            // The font's row saves here; the other drafts in their editors.
            out.extend(self.unsaved_drafts().into_iter().map(|name| {
                if font.as_ref() == Some(&name) { PendingEdit::Font(name) } else { PendingEdit::Draft(name) }
            }));
            out.extend(self.unsaved_script_drafts().into_iter().map(PendingEdit::Script));
        }
        out
    }

    /// The list `action` would be held on: none when it drops nothing, or
    /// when one dirty tool is all (that tool's own question asks).
    pub(super) fn pending_list_for(&self, action: &Action) -> Option<PendingList> {
        let edits = self.pending_edits(scope_of(self, action)?);
        match edits.as_slice() {
            [] | [PendingEdit::Tool(_)] => None,
            _ => Some(PendingList { edits, failed: Vec::new() }),
        }
    }

    /// The list the held action shows, when it is held on one.
    pub fn pending_list(&self) -> Option<&PendingList> {
        match &self.pending {
            Some((_, Unsaved::List(list))) => Some(list),
            _ => None,
        }
    }

    /// Answer the list: Save all, Discard (every row, when the list is
    /// still what was shown; else it asks again), or Cancel.
    pub(super) fn resolve_list(&mut self, action: Action, list: PendingList, answer: Answer) {
        let scope = scope_of(self, &action).unwrap_or(Scope::Exit);
        match answer {
            Answer::Cancel | Answer::SaveAs(_) => {}
            Answer::Discard => {
                if self.pending_edits(scope) == list.edits {
                    for edit in &list.edits {
                        self.discard_pending(edit);
                    }
                    // A draft its editor keeps goes with the exit itself.
                    self.run(action);
                } else {
                    self.dispatch(action);
                }
            }
            Answer::Save => {
                let failed = self.save_pending(&list.edits);
                if failed.is_empty() {
                    self.dispatch(action);
                    return;
                }
                for (edit, why) in &failed {
                    let label = edit.label(self);
                    self.error(format!("{label} did not save: {why}"));
                }
                let edits = self.pending_edits(scope);
                if edits.is_empty() {
                    self.dispatch(action);
                    return;
                }
                // A string group that saved in part is the same row with a
                // smaller count: its reason stays with it.
                let failed = failed.into_iter().filter(|(e, _)| edits.iter().any(|x| x.same_row(e))).collect();
                self.pending = Some((action, Unsaved::List(PendingList { edits, failed })));
            }
        }
    }

    /// [`Action::SaveStrings`]: Save on the Strings page saves every
    /// string draft, group by group, and says which group did not.
    pub(super) fn save_strings(&mut self) {
        let edits: Vec<_> = self
            .pending_edits(Scope::Exit)
            .into_iter()
            .filter(|e| matches!(e, PendingEdit::Strings { .. }))
            .collect();
        match self.save_pending(&edits).first() {
            Some((edit, why)) => {
                let label = edit.label(self);
                self.error(format!("Strings: {label} did not save: {why}"));
            }
            None => self.info(format!("Strings: saved {} group{}", edits.len(), if edits.len() == 1 { "" } else { "s" })),
        }
    }

    /// Save each row that saves here; the rows that did not, with why.
    pub fn save_pending(&mut self, edits: &[PendingEdit]) -> Vec<(PendingEdit, String)> {
        let mut failed = Vec::new();
        for edit in edits {
            if let Err(why) = self.save_one(edit) {
                failed.push((edit.clone(), why));
            }
        }
        failed
    }

    fn save_one(&mut self, edit: &PendingEdit) -> Result<(), String> {
        match edit {
            PendingEdit::Tool(tool) => self.save_tool(*tool),
            PendingEdit::Font(_) => self.save_font_draft(),
            PendingEdit::Draft(_) | PendingEdit::Script(_) => {
                Err("its own editor saves it: Review opens it".into())
            }
            PendingEdit::Doc(doc) => self.save_doc_edits(*doc),
            PendingEdit::Strings { map, language, package, .. } => {
                let params = json!({"map": map, "language": language, "package": package});
                let done = crate::api::Api::new()
                    .call(self, method::STRINGS_DRAFT_SAVE, params)
                    .map_err(|e| e.message)?;
                strings_failure(&done).map_or(Ok(()), Err)
            }
            PendingEdit::Environment { map } => {
                if self.pairing.environment.map.as_deref() != Some(map.as_str()) {
                    return Err(format!("the environment open is not {map}'s"));
                }
                super::environment::save(self).map(|_| ())
            }
            PendingEdit::WaterHeight { id } => match self.water.height_draft.take() {
                Some((d, v)) if d == *id => {
                    let done = self.water_set(id, None, Some(v), None);
                    if done.is_err() {
                        // Kept, so its row stays and says why.
                        self.water.height_draft = Some((d, v));
                    }
                    done
                }
                other => {
                    self.water.height_draft = other;
                    Ok(())
                }
            },
        }
    }

    /// A tool's save, as its own question's Save runs it. One that needs a
    /// path or a package first says so.
    fn save_tool(&mut self, tool: ToolKind) -> Result<(), String> {
        match tool {
            ToolKind::Scenario | ToolKind::Textures => match self.save_target() {
                SaveTarget::File(_) | SaveTarget::Package(_) | SaveTarget::EditTarget(Some(_)) => {
                    self.run(Action::Save)
                }
                _ => return Err("it needs Export map: Review opens it".into()),
            },
            ToolKind::Playlists => {
                if self.edits.uses_target() && self.edit_target().is_none() {
                    return Err("it needs a package to save to: Review opens it".into());
                }
                self.run(Action::SaveHopper);
            }
            ToolKind::Hud => return Err("the HUD saves with Save as: Review opens it".into()),
            ToolKind::UiScreens => {
                self.ui_screens.edit.ours.save().map_err(|e| e.to_string())?;
            }
            ToolKind::Tags | ToolKind::Scripts | ToolKind::Package => {}
        }
        if self.tool_dirty(tool) { Err("the save failed: the Log says why".into()) } else { Ok(()) }
    }

    /// Drop one row's edits.
    pub fn discard_pending(&mut self, edit: &PendingEdit) {
        match edit {
            PendingEdit::Tool(tool) => self.close_tool(*tool),
            // Its editor keeps it until the exit (or the other font) drops it.
            PendingEdit::Font(_) | PendingEdit::Draft(_) | PendingEdit::Script(_) => {}
            PendingEdit::Strings { map, language, package, .. } => {
                self.string_drafts.discard(&DraftFilter {
                    map: Some(map.clone()),
                    language: Some(language.clone()),
                    package: Some(package.clone()),
                    id: None,
                });
            }
            PendingEdit::Environment { .. } => {
                super::environment::revert(self);
                let _ = super::environment::apply(self);
            }
            PendingEdit::WaterHeight { .. } => self.water.height_draft = None,
            PendingEdit::Doc(doc) => self.discard_doc_edits(*doc),
        }
    }

    /// Review a row: the held action is cancelled and the row's editor
    /// comes to the front.
    pub fn review_pending(&mut self, edit: &PendingEdit) {
        self.pending = None;
        match edit {
            PendingEdit::Tool(tool) => self.bring_tool_forward(*tool),
            PendingEdit::Strings { .. } => self.run(Action::OpenText),
            PendingEdit::Environment { .. } => {
                self.choose_level_tab(super::level_tab::LevelTab::Environment);
            }
            PendingEdit::WaterHeight { .. } => self.bring_tool_forward(ToolKind::Scenario),
            PendingEdit::Script(_) => self.bring_tool_forward(ToolKind::Scripts),
            PendingEdit::Font(_) => self.run(Action::OpenFonts),
            PendingEdit::Draft(name) => self.info(format!("{name}: save it in its editor")),
            PendingEdit::Doc(doc) => self.focus_tab(*doc),
        }
    }

    /// Put `tool` in front: its document's tab when one is open, else the
    /// tool.
    pub(super) fn bring_tool_forward(&mut self, tool: ToolKind) {
        let own = match tool {
            ToolKind::Scenario => Some(Doc::Map),
            ToolKind::Playlists => Some(Doc::Playlists),
            ToolKind::UiScreens => Some(Doc::Ui),
            ToolKind::Hud => Some(Doc::Hud),
            ToolKind::Package => Some(Doc::Package),
            ToolKind::Tags | ToolKind::Scripts | ToolKind::Textures => None,
        };
        let tab = own.filter(|d| self.tabs().iter().any(|t| t.doc == *d));
        match tab {
            Some(doc) => self.focus_tab(doc),
            None => self.run(Action::SetTool(tool)),
        }
    }

    /// The rows of `action`'s list that the tool question does not cover,
    /// for the agent API's refusal; `discard` drops them instead.
    pub(super) fn pending_beyond_tools(&mut self, action: &Action, discard: bool) -> Vec<String> {
        let Some(scope) = scope_of(self, action) else {
            return Vec::new();
        };
        let rows: Vec<PendingEdit> =
            self.pending_edits(scope).into_iter().filter(|e| !matches!(e, PendingEdit::Tool(_))).collect();
        if discard {
            for edit in &rows {
                self.discard_pending(edit);
            }
            return Vec::new();
        }
        rows.iter().map(|e| e.label(self)).collect()
    }
}

#[cfg(test)]
#[path = "pending_edits_tests.rs"]
mod tests;
