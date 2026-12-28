//! What the page's game has of the changes, for the Changes pane
//! (docs/apps/studio-web/web-play.md, "Edits while it plays").

use serde_json::Value;

use super::changes::{Fact, Facts, InGame};
use crate::app::{App, NavAction, tag_api};
use crate::app::Action;
use crate::play::page_sync::Told;

const NEXT: &str = "The game reads this as the level loads. Restart the game to see it there";
const STOPS: &str = "Goes with the game";

/// `None` while the level is not played.
pub(super) fn facts(app: &mut App) -> Option<Facts> {
    if !app.plays_now() {
        return None;
    }
    let during = app.during_play();
    let unsaved = app.unsaved_rows().iter().any(|(edit, _)| edit.is_level());
    let sync = &app.pairing.sync;
    let mut rows = Vec::with_capacity(sync.took.len() + sync.waits.len() + 1);
    let mut add = |told: &Told, state: InGame| {
        let of: Vec<u64> = during.rows.iter().filter(|row| row.reached.holds(app, &told.change)).map(|row| row.id).collect();
        let beside = !of.is_empty() && during.beside.holds(app, &told.change);
        let go = Some(&told.change["target"]).filter(|target| !target.is_null()).cloned();
        rows.push(Fact { id: format!("page-game-{}", rows.len()), name: told.name.clone(), state, unsaved, go, stops: STOPS, of, beside });
    };
    sync.took.iter().for_each(|told| add(told, InGame::Live));
    sync.waits.iter().for_each(|told| add(told, InGame::NextLoad(NEXT.to_owned())));
    if let Some((refused, why)) = &sync.refused {
        refused.iter().for_each(|told| add(told, InGame::Refused(why.clone())));
    }
    // The game was started with what was edited before.
    if during.others && !rows.iter().any(|row| row.of.is_empty() || row.beside) {
        let name = "Edits made before the game started".to_owned();
        rows.push(Fact { id: "page-game-before".to_owned(), name, state: InGame::Live, unsaved, go: None, stops: STOPS, of: Vec::new(), beside: false });
    }
    Some(Facts {
        untold: unsaved && rows.is_empty() && during.rows.is_empty(),
        rows,
        silent: "On its way to the game".to_owned(),
        reload: (!sync.waits.is_empty()).then_some(None),
    })
}

/// Opens what a change is of: the thing in the World, or the tag at its field.
pub(super) fn go_to(app: &mut App, target: &Value) {
    if let Some(entry) = tag_api::placement_at(app, target) {
        app.dispatch(Action::Select(Some(entry)));
        if let Err(why) = app.open_world() {
            app.error(why);
        }
        return;
    }
    match tag_api::lookup(&app.tags, &target["tag"]) {
        Ok(tag) => app.dispatch(Action::Navigate(NavAction::Go { tag, path: target["path"].as_str().map(str::to_owned), element: None })),
        Err(why) => app.error(why),
    }
}
