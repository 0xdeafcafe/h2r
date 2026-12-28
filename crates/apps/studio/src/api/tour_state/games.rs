use std::{path::Path, sync::Arc};

use cmd_import::{Game, Kind};
use h1_store::key::Game as StoreGame;
use serde::Deserialize;

use crate::{
    App,
    app::{
        games::{Far, Level, LevelState, Row, State, TourCatalogue},
        imports::{ImportLog, LogLine},
        imports_titles::Group,
    },
};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Catalogue {
    None,
    Converting,
    Failed,
    States,
}

const HALO3: &str = "tour-stand-in-halo3";
const HALO1: &str = "tour-stand-in-halo1";

fn level(stem: &str, title: &str, group: Group, state: LevelState) -> Level {
    Level {
        stem: stem.into(),
        file: format!("{stem}.map"),
        title: title.into(),
        group,
        state,
        why: None,
        lacks: Vec::new(),
        left_out: 0,
    }
}

fn catalogue(root: &Path) -> Vec<Row> {
    let source = |id: &str, name: &str, place: &str, game, kind, store, levels: Vec<Level>| Row {
        id: id.into(),
        game: Some(game),
        kind: Some(kind),
        name: format!("{name} (stand-in)"),
        place: place.into(),
        path: root.join("tour-stand-in").join(place),
        disc: matches!(kind, Kind::Halo2Xbox | Kind::Halo3Xbox),
        files: levels.len(),
        bytes: 42_000_000 * levels.len() as u64,
        store,
        levels,
        state: State::Ready,
    };
    vec![
        source(
            "tour-stand-in-halo2",
            "Halo 2",
            "halo2.iso",
            Game::Halo2,
            Kind::Halo2Xbox,
            None,
            vec![
                level(
                    "beavercreek",
                    "Beaver Creek",
                    Group::Multiplayer,
                    LevelState::Opens,
                ),
                level(
                    "coagulation",
                    "Coagulation",
                    Group::Multiplayer,
                    LevelState::Opens,
                ),
                level(
                    "zanzibar",
                    "Zanzibar",
                    Group::Multiplayer,
                    LevelState::Opens,
                ),
            ],
        ),
        source(
            HALO1,
            "Halo for Windows",
            "Halo PC",
            Game::Halo1,
            Kind::Halo1Pc,
            Some(StoreGame::Halo1),
            [
                ("bloodgulch", "Blood Gulch"),
                ("boardingaction", "Boarding Action"),
                ("damnation", "Damnation"),
                ("hangemhigh", "Hang ’Em High"),
                ("infinity", "Infinity"),
                ("sidewinder", "Sidewinder"),
            ]
            .into_iter()
            .map(|(stem, title)| level(stem, title, Group::Multiplayer, LevelState::Opens))
            .collect(),
        ),
        source(
            HALO3,
            "Halo 3",
            "halo3.iso",
            Game::Halo3,
            Kind::Halo3Xbox,
            Some(StoreGame::Halo3),
            [
                ("guardian", "Guardian"),
                ("riverworld", "Valhalla"),
                ("chill", "Narrows"),
                ("construct", "Construct"),
                ("cyberdyne", "The Pit"),
                ("isolation", "Isolation"),
                ("salvation", "Epitaph"),
                ("snowbound", "Snowbound"),
            ]
            .into_iter()
            .map(|(stem, title)| level(stem, title, Group::Multiplayer, LevelState::Waits))
            .collect(),
        ),
    ]
}

pub(super) fn set(app: &mut App, pose: Catalogue) {
    if matches!(pose, Catalogue::None) {
        if app.games.tour.take().is_some() {
            app.imports.picked = None;
            app.imports.log = None;
        }
        return;
    }
    let mut rows = catalogue(&app.data_root());
    rows[2].state = State::New;
    let mut far = None;
    let mut log = None;
    let mut selected = None;
    let id = match pose {
        Catalogue::Converting => {
            rows[2].state = State::Converting(Some(37));
            for level in &mut rows[2].levels[..2] {
                level.state = LevelState::Opens;
            }
            rows[2].levels[2].state = LevelState::Now;
            rows[2].levels[2].left_out = 35;
            selected = Some("chill");
            far = Some(Far {
                source: HALO3.into(),
                share: Some(37),
                now: Some("chill".into()),
                done: vec!["guardian".into(), "riverworld".into()],
            });
            HALO3
        }
        Catalogue::Failed => {
            rows[1].state = State::Failed;
            let lost = &mut rows[1].levels[4];
            lost.state = LevelState::Failed;
            lost.lacks = vec!["bitmaps.map"];
            lost.why = Some((
                "Infinity could not find bitmaps.map".into(),
                "Find bitmaps.map to try it again".into(),
            ));
            selected = Some("infinity");
            log = Some((
                StoreGame::Halo1,
                [
                    ("Blood Gulch", "bloodgulch", true, false, "0:29"),
                    ("Infinity", "infinity", true, false, "0:13"),
                    (
                        "Missing bitmaps.map (tour stand-in)",
                        "infinity",
                        false,
                        true,
                        "",
                    ),
                    ("Five of six levels open", "infinity", false, false, ""),
                ]
                .into_iter()
                .map(|(words, level, head, bad, time)| LogLine {
                    words: words.into(),
                    level: Some(level.into()),
                    head,
                    bad,
                    time: time.into(),
                })
                .collect::<Vec<_>>(),
            ));
            HALO1
        }
        Catalogue::States => {
            rows[0].state = State::Gone;
            rows[1].state = State::Stopped("No space left on device (tour stand-in)".into());
            rows.push(Row {
                id: "tour-stand-in-unread".into(),
                name: "holiday.iso (stand-in)".into(),
                place: "Downloads/holiday.iso".into(),
                path: app.data_root().join("tour-stand-in/holiday.iso"),
                state: State::Unread("Not a disc ick can read".into()),
                game: None,
                kind: None,
                disc: true,
                files: 0,
                bytes: 0,
                store: None,
                levels: Vec::new(),
            });
            HALO1
        }
        Catalogue::None => return,
    };
    let log_view = log.as_ref().map(|(game, lines)| ImportLog {
        game: *game,
        map: selected.map(str::to_owned),
        path: None,
        lines: lines.iter().map(|line| line.words.clone()).collect(),
    });
    app.games.tour = Some(TourCatalogue {
        rows: Arc::from(rows),
        far,
        log,
    });
    app.games_pick(id);
    app.imports.picked = selected.map(str::to_owned);
    app.imports.log = log_view;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion_and_failure_share_the_games_rows_and_selection() {
        let mut app = App::new();
        set(&mut app, Catalogue::Converting);
        assert_eq!(app.games_far().unwrap().share, Some(37));
        let rows = app.games_rows();
        assert_eq!(app.games_picked(&rows).unwrap().id, HALO3);
        assert_eq!(app.imports.picked.as_deref(), Some("chill"));

        set(&mut app, Catalogue::Failed);
        let rows = app.games_rows();
        let row = app.games_picked(&rows).unwrap();
        assert_eq!(row.level("infinity").unwrap().lacks, ["bitmaps.map"]);
        assert!(
            app.imports_log_all(StoreGame::Halo1)
                .iter()
                .any(|line| line.bad)
        );
    }
}
