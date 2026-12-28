//! Where what was made is kept: a package and a tag path, checked before
//! Keep is offered.

use dear_imgui_rs::Ui;

use super::KEEP_KEY;
use crate::app::App;
use crate::app::new_asset::{Made, Target};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Combo, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::layout::{self, Pad};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::space;
use crate::ui::shell::Cx;

/// The Keep action shared by the Like and Code routes.
pub(super) fn button(ui: &Ui, does: &str, off: Option<&str>) -> bool {
    let button = Button::new("maker-keep", "Keep it", does)
        .tone(Tone::Primary).key(Bound::Panel(KEEP_KEY)).off(off);
    layout::column(ui, |column| {
        column.inset(Pad::sides(space::edge(), space::icon()), |inset| {
            inset.put(|width| button.width(button.natural(ui).min(width)).show(ui))
        })
    })
}

/// The package it goes to: the one picked, else where saves go.
fn package(app: &App) -> String {
    let picked = &app.maker.ui.package;
    if picked.is_empty() { app.write_target_name() } else { picked.clone() }
}

/// The tag path in the field, else the `usual` one.
pub(super) fn tag(app: &App, usual: &str) -> String {
    let typed = app.maker.ui.tag.trim();
    if typed.is_empty() { usual.to_owned() } else { typed.to_owned() }
}

/// What Keep would write, or why it can't. None where the package is made
/// when it is first needed.
pub(super) fn target(app: &mut App, made: Made, usual: &str) -> Result<Option<Target>, String> {
    let tag = tag(app, usual);
    if tag.is_empty() {
        return Err("Say what its tag is called first".to_owned());
    }
    let package = package(app);
    if app.maker.ui.package.is_empty() && !app.local_packages().iter().any(|(id, _)| *id == package) {
        return Ok(None);
    }
    let data = app.data_root();
    app.maker.ui.check.get(&data, &package, made, &tag).map(Some)
}

/// The package to write to, made if it is the usual one and not there yet.
pub(super) fn into(app: &App) -> Result<String, String> {
    let picked = Some(app.maker.ui.package.as_str()).filter(|p| !p.is_empty());
    app.save_package(picked)
}

/// The two fields.
pub(super) fn rows(cx: &mut Cx<'_, '_>, usual: &str) {
    let (ui, app) = (cx.ui, &mut *cx.app);
    let locals = app.local_packages();
    let to = package(app);
    let shown = locals.iter().find(|(id, _)| *id == to).map_or(to.as_str(), |(_, name)| name.as_str());
    let tip = Tip::new("Kept in", "The package it goes into");
    Property { id: "maker-package-row", tip, value: shown, ..Property::default() }.show(ui, |w, _| {
        let names: Vec<&str> = locals.iter().map(|(_, name)| name.as_str()).collect();
        let at = locals.iter().position(|(id, _)| *id == to).unwrap_or(usize::MAX);
        if let Some(n) = Combo::new("maker-package", tip, shown, w).choose(ui, &names, at) {
            app.maker.ui.package.clone_from(&locals[n].0);
        }
    });
    let tip = Tip::new("Tag", "The folders and the name of the new tag, with \\ between them").note(usual);
    let hint = if usual.is_empty() { "ui\\icons\\badge" } else { usual };
    Property { id: "maker-tag-row", tip, value: usual, ..Property::default() }.show(ui, |w, _| {
        TextField::new("maker-tag", tip, hint, w).show(ui, &mut app.maker.ui.tag);
    });
}

/// Words of the pane, over its whole width.
pub(super) fn words(cx: &Cx<'_, '_>, level: Level, words: &str) {
    let ui = cx.ui;
    layout::column_wide(ui, cx.room[0], |column| {
        column.inset(Pad::sides(space::edge(), space::icon()), |inset| {
            inset.put(|width| feedback::explain(ui, level, words, width));
        });
    });
}

/// What was kept, as the set or the run says it.
pub(super) fn kept(cx: &Cx<'_, '_>, kept: Option<&serde_json::Value>) {
    let Some(kept) = kept else { return };
    let (tag, package) = (kept["tag"].as_str().unwrap_or(""), kept["package"].as_str().unwrap_or(""));
    words(cx, Level::Done, &format!("Kept as {tag} in {package}. The game has it once the package is built and the level is loaded"));
}
