//! What can be done with Halo: Campaign Evolved: look into its containers,
//! and bring in the one level and the things of it that ick can make.

use std::collections::BTreeSet;
use std::path::PathBuf;

use super::details::buttons;
use crate::app::games::{EVOLVED_LEVEL, Said};
use crate::app::{Action, App};
use crate::ui::file_dialog::{FileDialog, NO_WINDOW};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::screens::captures::parts::band;
use crate::ui::screens::model::parts::words_in;
use crate::ui::shell::Cx;

const LEVEL: &str = "One level, e10, can be brought in: a grey box made of what you walk into, with Halo's own things where ick has none of its. Its scripts, its lighting and its pictures stay behind.";
const STALLS: &str = "It opens in ick. The game stalls when it starts it.";
const DEFINITIONS: &str = "Choose the folder of tag definitions (haloce_evolved)";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    /// Bring in the level.
    Level,
    /// Bring in the weapons, the player and the hands.
    Things,
    /// List what is in its containers.
    Files,
    /// List what is in one of them.
    File,
    Definitions,
}

pub(super) fn draw(cx: &mut Cx<'_, '_>, shut: &mut BTreeSet<&'static str>) -> Option<Ask> {
    let ui = cx.ui;
    if !band(ui, shut, "games-evolved", "Bring some of it in", "") {
        return None;
    }
    words_in(ui, LEVEL);
    words_in(ui, STALLS);
    let latest = cx.app.campaign_evolved_import_latest();
    let running = latest.as_ref().is_some_and(|v| v["status"] == "running").then_some("Something of it is being brought in");
    if let Some(why) = latest.as_ref().filter(|v| v["status"] == "failed").and_then(|v| v["error"].as_str()) {
        words_in(ui, &format!("The last time it stopped: {why}"));
    }
    let no_window = (!cx.studio.dialogs).then_some(NO_WINDOW);
    // What it needs is asked for when it was not found.
    let off = |there: bool| running.or(no_window.filter(|_| !there));
    let level_off = off(cx.app.campaign_evolved_import_source(EVOLVED_LEVEL).is_some());
    let things_off = off(cx.app.campaign_evolved_content_source().is_some());
    let first = buttons(
        ui,
        &[
            Button::new("games-evolved-level", "Bring e10 in", "Makes a grey box of the level, in the converted levels").tone(Tone::Primary).off(level_off),
            Button::new("games-evolved-things", "Weapons and player", "Brings in the weapons, the player and the hands").off(things_off),
        ],
    );
    let second = buttons(
        ui,
        &[
            Button::new("games-evolved-files", "See its files", "Lists what is in its containers, in the pane at the foot"),
            Button::new("games-evolved-file", "One file\u{2026}", "Lists what is in one .utoc or .pak").off(no_window),
            Button::new("games-evolved-definitions", "Definitions\u{2026}", "Picks the folder that says how its tags are read").off(no_window),
        ],
    );
    first.map(|n| [Ask::Level, Ask::Things][n]).or(second.map(|n| [Ask::Files, Ask::File, Ask::Definitions][n]))
}

pub(super) fn answer(cx: &mut Cx<'_, '_>, ask: Ask) {
    let said = match ask {
        Ask::Level => level(cx.app),
        Ask::Things => things(cx.app),
        Ask::Files => {
            let rows = cx.app.games_rows();
            if let Some(row) = cx.app.games_picked(&rows) {
                look(cx, row.path.clone());
            }
            None
        }
        Ask::File => {
            if let Some(path) = FileDialog::new().add_filter("Campaign Evolved containers", &["utoc", "pak"]).pick_file() {
                look(cx, path);
            }
            None
        }
        Ask::Definitions => definitions(cx),
    };
    if let Some(why) = said {
        cx.app.games.said = Some(Said::Refused(why));
    }
}

/// List what is in the container or the folder at `path`.
fn look(cx: &mut Cx<'_, '_>, path: PathBuf) {
    let map = if path.is_file() { path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() } else { String::new() };
    cx.actions.push(Action::SelectEvolvedMap { path, map });
    cx.show_pane(super::FILES);
}

fn definitions(cx: &mut Cx<'_, '_>) -> Option<String> {
    let path = FileDialog::new().set_title(DEFINITIONS).pick_folder()?;
    if let Err(why) = cx.app.campaign_evolved_remember_definitions(&path) {
        return Some(why);
    }
    // What is listed is read again with them.
    if let Some(source) = cx.app.campaign_evolved_scan().map(|s| s.source().to_owned()) {
        look(cx, source);
    }
    None
}

/// Bring in the level. The container is asked for when none was found, and
/// the definitions the first time.
fn level(app: &mut App) -> Option<String> {
    let title = "Choose the container of the level";
    let found = app.campaign_evolved_import_source(EVOLVED_LEVEL);
    let container = found.or_else(|| FileDialog::new().set_title(title).add_filter("IoStore container", &["utoc"]).pick_file())?;
    let path = container.to_string_lossy();
    match app.campaign_evolved_import_start(&path, EVOLVED_LEVEL, None, None) {
        Ok(_) => None,
        Err(why) if why == "definitions folder is not set" || why.starts_with("definitions folder does not exist:") || why.starts_with("invalid tag definitions:") => {
            let definitions = FileDialog::new().set_title(DEFINITIONS).pick_folder()?;
            app.campaign_evolved_import_start(&path, EVOLVED_LEVEL, None, Some(&definitions.to_string_lossy())).err()
        }
        Err(why) => Some(why),
    }
}

fn things(app: &mut App) -> Option<String> {
    let found = app.campaign_evolved_content_source();
    let container =
        found.or_else(|| FileDialog::new().set_title("Choose the shared container, pakchunk0-Windows.utoc").add_filter("IoStore container", &["utoc"]).pick_file())?;
    let definitions = app.campaign_evolved_definitions().or_else(|| FileDialog::new().set_title(DEFINITIONS).pick_folder())?;
    app.campaign_evolved_content_start(&container.to_string_lossy(), None, Some(&definitions.to_string_lossy())).err()
}
