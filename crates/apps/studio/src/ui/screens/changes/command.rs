//! What can be done to what is picked, and doing it.

use std::path::Path;

use dear_imgui_rs::TextureId;

use super::moving::Move;
use super::Changes;
use crate::app::changes_rows::RowKey;
use crate::app::pending_edits::PendingEdit;
use crate::app::{Action, EditChoice};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::touch::Touch;
use crate::ui::shell::Cx;

/// What a press asks for.
#[derive(Clone, Debug)]
pub(super) enum Ask {
    /// Show a package.
    Show(String),
    /// Open a change where it is edited.
    Open(RowKey),
    /// Go to an edit that is not saved.
    Unsaved(PendingEdit),
    /// Save one edit.
    Save(PendingEdit),
    Turn(Vec<RowKey>, bool),
    TakeOut(Vec<RowKey>),
    Move(Vec<RowKey>),
    /// Ask where to move the dragged changes, with this destination picked.
    MoveTo { from: String, keys: Vec<RowKey>, to: String },
    /// Undo an entry of the history, by its id.
    Undo(String),
    /// Turn a package on or off.
    Switch(String, bool),
    /// Load a package earlier or later.
    Order(String, i32),
    Export(String),
    SaveHere(String),
    /// Open a package's own page.
    Page(String),
    New,
    Import,
}

pub(super) const NOTHING: &str = "Pick a change first";
const WHOLE: &str = "A file has no switch of its own: turn its package off";

/// What is picked, for what can be done to it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Picked {
    pub keys: Vec<RowKey>,
    /// Those of them with a switch, and whether any of them is on.
    pub switched: Vec<RowKey>,
    pub on: bool,
}

impl Picked {
    pub(super) fn of(cx: &mut Cx<'_, '_>) -> Self {
        let held = cx.app.changes_held();
        let keys: Vec<RowKey> = held.keys().into_iter().filter(|k| cx.app.changes_page.is_picked(k)).collect();
        let switched: Vec<RowKey> = keys.iter().filter(|k| held.saved(k).is_some()).cloned().collect();
        let on = switched.iter().any(|k| held.saved(k).is_some_and(|(_, s)| s.row.on));
        Self { keys, switched, on }
    }

    /// Why nothing can be done to it.
    pub(super) fn off(&self) -> Option<&'static str> {
        self.keys.is_empty().then_some(NOTHING)
    }

    pub(super) fn switch_off(&self) -> Option<&'static str> {
        self.off().or(self.switched.is_empty().then_some(WHOLE))
    }

    /// The name of its switch, and what pressing it does.
    pub(super) fn switch(&self) -> (&'static str, &'static str) {
        if self.on { ("Turn off", "Keeps the change, and the game does without it") } else { ("Turn on", "The game gets the change again") }
    }
}

pub(super) const ROW_DRAG: &str = "changes-rows";
pub(super) const DRAG_TIP: &str = "Drag to a package to pick it in Move to";

/// Carry the picked changes when the drag starts on one of them.
/// Otherwise carry the row or the whole card under the pointer.
/// True while a change drag owns the gesture, including its release.
pub(super) fn carry_rows(cx: &mut Cx<'_, '_>, on: &Touch, rows: &[RowKey], name: &str, icon: Icon, picture: Option<TextureId>) -> bool {
    let ui = cx.ui;
    if !rows.is_empty() {
        drag::carry(ui, on, || {
            let picked = rows.iter().any(|key| cx.app.changes_page.is_picked(key));
            let keys = if picked { Picked::of(cx).keys } else { rows.to_vec() };
            let from = cx.app.changes_package();
            let words: Vec<String> = keys.iter().map(RowKey::word).collect();
            Carried {
                what: Cargo::Entry { of: ROW_DRAG.into(), key: serde_json::json!([from, words]).to_string() },
                name: name.to_owned(),
                icon,
                picture,
                count: keys.len(),
            }
        });
    }
    drag::carries(ROW_DRAG)
}

/// Read the package and row keys captured when the drag took hold.
pub(super) fn carried_rows(carried: &Carried) -> Option<(String, Vec<RowKey>)> {
    let Cargo::Entry { of, key } = &carried.what else { return None };
    if of != ROW_DRAG {
        return None;
    }
    let (from, words): (String, Vec<String>) = serde_json::from_str(key).ok()?;
    (!words.is_empty()).then(|| (from, words.iter().map(|word| RowKey::parse(word)).collect()))
}

/// The right-click menu of what is picked.
pub(super) fn menu(cx: &mut Cx<'_, '_>) -> Option<Ask> {
    let ui = cx.ui;
    let picked = Picked::of(cx);
    let one = cx.app.changes_page.lead().cloned();
    let mut ask = None;
    let does = "Goes to the field, or to the file, on a level that has it";
    if MenuRow::new("changes-open", "Open where it is edited").icon(Icon::Open).does(does).key(Bound::Own("Return")).off(picked.off()).show(ui) {
        ask = one.map(Ask::Open);
    }
    if MenuRow::new("changes-move", "Move to\u{2026}").icon(Icon::Package).does("Puts it in another package").key(Bound::Panel(MOVE)).off(picked.off()).show(ui) {
        ask = Some(Ask::Move(picked.keys.clone()));
    }
    let (words, does) = picked.switch();
    if MenuRow::new("changes-turn", words).icon(Icon::Show).does(does).key(Bound::Panel(TURN)).off(picked.switch_off()).show(ui) {
        ask = Some(Ask::Turn(picked.switched.clone(), !picked.on));
    }
    menu::rule(ui);
    if MenuRow::new("changes-out", "Take out").icon(Icon::Delete).does(TAKE_OUT).key(Bound::Panel(OUT)).danger().off(picked.off()).show(ui) {
        ask = Some(Ask::TakeOut(picked.keys));
    }
    ask
}

pub(super) const EXPORTS: &str = if cfg!(feature = "native") {
    "Writes it to a .h2pkg file, and shows the file"
} else {
    "Gives you the package as a .h2pkg file, unless parts of it are from your disc"
};
pub(super) const UNDO: &str = "Undo this change";
pub(super) const UNDOES: &str = "Puts back what it changed, as a change of its own";
pub(super) const TAKE_OUT: &str = "Takes it out of the package. History puts it back";
/// The rows of the shortcuts these are.
pub(super) const MOVE: &str = "Move the changes picked to another package";
pub(super) const TURN: &str = "Turn the changes picked on or off";
pub(super) const OUT: &str = "Take the changes picked out";
pub(super) const EARLIER: &str = "Load the package earlier";
pub(super) const LATER: &str = "Load the package later";

impl Changes {
    pub(super) fn answer(&mut self, cx: &mut Cx<'_, '_>, ask: Ask) {
        let app = &mut *cx.app;
        let pkg = app.changes_package();
        let done = match ask {
            // On a package's own page another one has its own page too.
            Ask::Show(id) if self.own => {
                cx.actions.push(Action::OpenAsset { asset: format!("package:{id}"), map: None });
                Ok(())
            }
            Ask::Show(id) => app.changes_show(&id),
            Ask::Open(key) => {
                let opens = app.changes_opens(&key);
                cx.actions.extend(opens);
                Ok(())
            }
            Ask::Unsaved(edit) => {
                app.review_pending(&edit);
                Ok(())
            }
            Ask::Save(edit) => {
                let why = app.save_pending(&[edit]).into_iter().next().map(|(_, why)| why);
                why.map_or(Ok(()), Err)
            }
            Ask::Turn(keys, on) => app.toggle_rows(&pkg, &keys, on),
            Ask::TakeOut(keys) => app.revert_rows(&pkg, &keys).map(|n| {
                let name = app.changes_name(&pkg);
                app.info(format!("Took {} out of {name}. History puts them back", super::parts::counted(n, "change")));
            }),
            Ask::Move(keys) => {
                self.moving = Some(Move::rows(app, &pkg, keys));
                Ok(())
            }
            Ask::MoveTo { from, keys, to } => {
                self.drop_to = Some((from, keys, to));
                Ok(())
            }
            Ask::Undo(id) => {
                match app.change_revert(&pkg, &id) {
                    Ok(made) => app.changes_enter(&made.id),
                    // Said on the entry too, whole.
                    Err(why) => {
                        self.side.refused = Some((id, why.clone()));
                        app.error(why);
                    }
                }
                Ok(())
            }
            Ask::Switch(id, on) => app.stack_toggle(&id, on).map(|_| ()),
            Ask::Order(id, by) => app.stack_move(&id, by).map(|_| ()),
            Ask::Export(id) => export(cx, &id),
            Ask::SaveHere(id) if id == crate::app::patch_store::SCRATCH => {
                crate::app::package_doc::edit_target(&app.data_root(), None, true).map(|_| app.packages_changed()).map_err(|e| e.to_string())
            }
            Ask::SaveHere(id) => {
                cx.actions.push(Action::ChooseEditTarget(EditChoice::Existing(id)));
                Ok(())
            }
            Ask::Page(id) => {
                cx.actions.push(Action::OpenAsset { asset: format!("package:{id}"), map: None });
                Ok(())
            }
            Ask::New => {
                app.edits.open_picker();
                Ok(())
            }
            Ask::Import => {
                crate::ui::package_dialogs::ask_import(app, cx.studio.dialogs);
                Ok(())
            }
        };
        if let Err(why) = done {
            cx.app.error(why);
        }
    }
}

/// Show `path` outside Studio.
#[cfg(feature = "native")]
pub(super) fn reveal(cx: &mut Cx<'_, '_>, path: &Path) {
    cx.actions.push(Action::RevealPath(path.display().to_string()));
}

/// A page has no folders to show.
#[cfg(not(feature = "native"))]
pub(super) fn reveal(_cx: &mut Cx<'_, '_>, _path: &Path) {}

/// Write package `id` to its `.h2pkg` file, and show the file.
#[cfg(feature = "native")]
fn export(cx: &mut Cx<'_, '_>, id: &str) -> Result<(), String> {
    let path = cx.app.export_h2pkg(id, None)?;
    cx.app.info(format!("Exported {} to {}", cx.app.changes_name(id), path.display()));
    reveal(cx, &path);
    Ok(())
}

/// Give the visitor package `id` as its `.h2pkg` file.
#[cfg(not(feature = "native"))]
fn export(cx: &mut Cx<'_, '_>, id: &str) -> Result<(), String> {
    let file = cx.app.download_h2pkg(id)?;
    cx.app.info(format!("Exported {} as {file}. Your browser downloads it", cx.app.changes_name(id)));
    Ok(())
}
