use std::{path::Path, sync::Arc};

use cmd_import::{Game, Kind};
use h1_store::key::Game as StoreGame;
use serde::Deserialize;

use crate::{
    App,
    app::{
        games::{Far, Level, LevelState, Reason, Row, State, TourCatalogue},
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
    New,
    Done,
    Unread,
    Gone,
    NoRoom,
    Older,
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
    let mut rows = vec![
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
                ("010_jungle", "Sierra 117"),
                ("020_base", "Crow’s Nest"),
                ("030_outskirts", "Tsavo Highway"),
                ("040_voi", "The Storm"),
                ("050_floodvoi", "Floodgate"),
                ("070_waste", "The Ark"),
                ("100_citadel", "The Covenant"),
                ("110_hc", "Cortana"),
                ("120_halo", "Halo"),
                ("construct", "Construct"),
                ("salvation", "Epitaph"),
                ("guardian", "Guardian"),
                ("deadlock", "High Ground"),
                ("isolation", "Isolation"),
                ("zanzibar", "Last Resort"),
                ("chill", "Narrows"),
                ("shrine", "Sandtrap"),
                ("snowbound", "Snowbound"),
                ("cyberdyne", "The Pit"),
                ("riverworld", "Valhalla"),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (stem, title))| {
                let group = if i < 9 {
                    Group::Campaign
                } else {
                    Group::Multiplayer
                };
                level(stem, title, group, LevelState::Opens)
            })
            .collect(),
        ),
    ];
    let mut extras = [
        (
            "pack",
            "Multiplayer Map Pack",
            "mappack.iso",
            0,
            State::Ready,
        ),
        (
            "downloaded",
            "Downloaded levels",
            "Xbox/TDATA",
            0,
            State::Ready,
        ),
        (
            "halo2-pc",
            "Halo 2 for Windows",
            "Windows/maps",
            0,
            State::Ready,
        ),
        ("halo1-disc", "Halo", "halo1.iso", 1, State::Ready),
        (
            "halo1-ce",
            "Halo Custom Edition",
            "Windows/ce/maps",
            1,
            State::Ready,
        ),
        (
            "halo3-dlc",
            "Halo 3 downloaded maps",
            "Xbox360/maps",
            2,
            State::Older,
        ),
    ]
    .map(|(id, name, place, i, state)| {
        let original = &rows[i];
        let mut row = source(
            &format!("tour-stand-in-{id}"),
            name,
            place,
            original.game.unwrap(),
            original.kind.unwrap(),
            original.store,
            Vec::new(),
        );
        row.disc = place.ends_with(".iso");
        row.state = state;
        row
    })
    .into_iter();
    rows.splice(1..1, extras.by_ref().take(3));
    rows.insert(4, extras.next().unwrap());
    rows.insert(6, extras.next().unwrap());
    rows.extend(extras);
    rows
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
    const H1: usize = 5;
    const H3: usize = 7;
    rows[H1].state = State::Failed;
    rows[H1].levels[4].state = LevelState::Failed;
    rows[H3].state = State::Older;
    let mut far = None;
    let mut log = None;
    let mut selected = None;
    let id = match pose {
        Catalogue::Converting => {
            rows[H3].state = State::Converting(Some(37));
            rows[H3 + 1].state = State::Next("Halo 3".into());
            rows[H3].levels[3].state = LevelState::Now;
            rows[H3].levels[15].left_out = 6_655;
            selected = Some("chill");
            far = Some(Far {
                source: HALO3.into(),
                share: Some(37),
                now: Some("040_voi".into()),
                done: rows[H3]
                    .levels
                    .iter()
                    .filter(|level| level.state == LevelState::Opens)
                    .map(|level| level.stem.clone())
                    .collect(),
            });
            HALO3
        }
        Catalogue::Failed => {
            rows[H1].state = State::Failed;
            let lost = &mut rows[H1].levels[4];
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
        Catalogue::New => {
            rows[H3].state = State::New;
            for level in &mut rows[H3].levels {
                level.state = LevelState::Waits;
            }
            HALO3
        }
        Catalogue::Done => {
            rows[H3].state = State::Ready;
            rows[H3].levels[15].left_out = 6_655;
            selected = Some("chill");
            HALO3
        }
        Catalogue::Older => HALO3,
        Catalogue::Gone => {
            rows[H1].state = State::Kept;
            HALO1
        }
        Catalogue::NoRoom => {
            rows[H3].state = State::Stopped("The disk filled up at The Ark (stand-in)".into());
            HALO3
        }
        Catalogue::States | Catalogue::Unread => {
            if matches!(pose, Catalogue::States) {
                rows[0].state = State::Gone;
                rows[H1].state = State::Stopped("No space left on device (tour stand-in)".into());
            }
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
            if matches!(pose, Catalogue::Unread) {
                "tour-stand-in-unread"
            } else {
                HALO1
            }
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
        narrows: if matches!(pose, Catalogue::Converting | Catalogue::Done) {
            [
                ("Decals that fade with distance", 904),
                ("Light from all round", 378),
                ("Beams of light", 39),
                ("Motion blur", 35),
            ]
            .into_iter()
            .map(|(why, count)| Reason {
                why: why.into(),
                error: false,
                of: (1..=count)
                    .map(|n| ("Conversion".into(), format!("{why} {n} (stand-in)")))
                    .collect(),
            })
            .collect()
        } else {
            Arc::from([])
        },
    });
    app.games_pick(id);
    if let Some(game) = app
        .games
        .tour
        .as_ref()
        .and_then(|tour| tour.rows.iter().find(|row| row.id == id))
        .and_then(|row| row.store)
    {
        app.imports.tab = StoreGame::all()
            .iter()
            .position(|candidate| *candidate == game)
            .unwrap_or_default();
    }
    app.imports.picked = selected.map(str::to_owned);
    app.imports.log = log_view;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_source_state_selects_its_own_row() {
        let mut app = App::new();
        for (pose, expected) in [
            (Catalogue::New, "new"),
            (Catalogue::Done, "ready"),
            (Catalogue::Gone, "kept"),
            (Catalogue::Unread, "unread"),
            (Catalogue::NoRoom, "stopped"),
            (Catalogue::Older, "older"),
        ] {
            set(&mut app, pose);
            let rows = app.games_rows();
            assert_eq!(app.games_picked(&rows).unwrap().state.id(), expected);
        }
    }

    #[test]
    fn conversion_and_failure_share_the_games_rows_and_selection() {
        let mut app = App::new();
        set(&mut app, Catalogue::Converting);
        assert_eq!(app.games_far().unwrap().share, Some(37));
        let rows = app.games_rows();
        assert_eq!(app.games_picked(&rows).unwrap().id, HALO3);
        assert_eq!(app.imports.picked.as_deref(), Some("chill"));
        assert_eq!(rows.len(), 9);
        assert_eq!(app.games_picked(&rows).unwrap().levels.len(), 20);
        assert!(
            app.games_left_out(StoreGame::Halo3, &["chill".into()])
                .iter()
                .any(|reason| reason.why == "Motion blur" && reason.of.len() == 35)
        );

        set(&mut app, Catalogue::Failed);
        let rows = app.games_rows();
        let row = app.games_picked(&rows).unwrap();
        assert_eq!(row.level("infinity").unwrap().lacks, ["bitmaps.map"]);
        app.show_import_log(StoreGame::Halo1);
        assert!(
            app.imports
                .log
                .as_ref()
                .unwrap()
                .lines
                .iter()
                .any(|line| line.contains("bitmaps.map"))
        );
        assert!(
            app.imports_log_all(StoreGame::Halo1)
                .iter()
                .any(|line| line.bad)
        );
    }
}
