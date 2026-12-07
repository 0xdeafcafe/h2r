//! Game: save and load the machine, restart the map, load a level or a
//! test map and leave for the main menu.
//!
//! Quick save and load use one snapshot named `quick` (`state.save`,
//! `state.load`); Snapshots lists every one of this build (`state.list`).
//! A save or load waits up to three seconds of game time for a moment
//! nothing the snapshot can't carry is live; when none comes the agent
//! answers BUSY with the blockers in its message, which the menu shows as
//! the failure. A load, a restart and a quit are destructive, so each
//! asks twice.
//!
//! Load level lists the disc's campaign missions and multiplayer maps
//! (`game.levels`) and queues the pick as the next game (`game.load`), a
//! mission on Normal, a map as Slayer; it works from the main menu too.
//!
//! Load level's campaign missions start on Normal; Campaign on Easy,
//! Heroic and Legendary are the same list on that difficulty
//! (`game.load {scenario, difficulty}`). Skip cutscene skips the playing
//! cutscene as the player's A does (`cinematic.skip`).
//!
//! Lightmaps (`lighting.state`) says where each loaded BSP's lightmaps
//! come from (the bundle of its state, a stale bundle, or retail), and
//! Rebake bakes beside the running game (`lighting.rebake`): `h2 lighting
//! lightmaps` runs as a background process, the BSPs it bakes draw retail
//! lightmaps until it ends, the page shows its BSP, phase, percent and last
//! output line, Cancel stops it (`lighting.rebake.cancel`), and the new
//! lightmaps swap in without a map reload. A failed bake shows its error
//! and the game keeps what it drew
//! (docs/engine/native-render/lighting/gpu-lightmaps.md, "Rebake from the
//! game").
//!
//! Game code (`game.code`) says which game code this start runs: clang's
//! full-speed module, or the slower fast tier while clang builds the
//! full-speed one in the background, how that build is going, and offers
//! the restart into it once it is ready (`game.code.restart`).

use serde_json::{Value, json};

use super::method::{
    CINEMATIC_SKIP, GAME_CODE, GAME_CODE_RESTART, GAME_LEVELS, GAME_LOAD, GAME_MENU, LIGHTING_REBAKE, LIGHTING_REBAKE_CANCEL,
    LIGHTING_STATE, MAP_RELOAD,
    MAPS_TEST_LIST, MAPS_TEST_LOAD, SIM_SESSION, STATE_LIST, STATE_LOAD, STATE_SAVE, STATUS,
};
use super::{at_menu, get, list, nothing, problem, str_of, tag_label, writes_blocked};
use crate::model::{Answer, Call, Row, Section, text};

/// The snapshot Quick save and Quick load use.
pub const QUICK: &str = "quick";

pub fn section() -> Section {
    Section {
        id: "game".into(),
        title: "Game".into(),
        about: "checkpoints, restart, levels, cutscenes, lightmaps, quit".into(),
        calls: vec![
            Call::bare(STATE_LIST),
            Call::bare(SIM_SESSION),
            Call::bare(STATUS),
        ],
        rows: game_rows,
    }
}

pub fn pages() -> Vec<Section> {
    vec![
        Section {
            id: "game/snapshots".into(),
            title: "Snapshots".into(),
            about: "every saved snapshot of this build; select one to load it".into(),
            calls: vec![Call::bare(STATE_LIST), Call::bare(SIM_SESSION)],
            rows: snapshot_rows,
        },
        Section {
            id: "game/levels".into(),
            title: "Load level".into(),
            about: "the disc's campaign missions and multiplayer maps".into(),
            calls: vec![Call::bare(GAME_LEVELS), Call::bare(SIM_SESSION)],
            rows: level_rows,
        },
        difficulty_page("easy", "Campaign on Easy", campaign_rows::<0>),
        difficulty_page("heroic", "Campaign on Heroic", campaign_rows::<1>),
        difficulty_page("legendary", "Campaign on Legendary", campaign_rows::<2>),
        Section {
            id: "game/lightmaps".into(),
            title: "Lightmaps".into(),
            about: "each loaded BSP's lightmaps; rebake bakes beside the game and swaps them in".into(),
            calls: vec![Call::bare(LIGHTING_STATE)],
            rows: lightmap_rows,
        },
        Section {
            id: "game/code".into(),
            title: "Game code".into(),
            about: "full speed or the slower start, and the full-speed build".into(),
            calls: vec![Call::bare(GAME_CODE)],
            rows: code_rows,
        },
        Section {
            id: "game/test-maps".into(),
            title: "Test maps".into(),
            about: "maps built from recipes on your disc; select one to play it".into(),
            calls: vec![Call::bare(MAPS_TEST_LIST)],
            rows: test_map_rows,
        },
    ]
}

fn game_rows(a: &[Answer]) -> Vec<Row> {
    let snaps = get(a, 0);
    // Snapshots are the machine, not the game state: a session that
    // refuses host writes (co-op) would desync on a load or a reload.
    let off = writes_blocked(a, 1);
    let menu = at_menu(a, 2);
    let grey = |row: Row, why: Option<&String>| match why {
        Some(w) => row.disabled(w.clone()),
        None => row,
    };
    let no_game = menu.clone().map(|m| format!("{m}; nothing to save"));
    let have_quick = snaps
        .as_ref()
        .map(|v| snapshots(v).iter().any(|s| str_of(s, "name") == QUICK));

    let mut save = Row::action(
        "Quick save",
        Call::new(STATE_SAVE, json!({"name": QUICK, "replace": true})),
    )
    .on_ok(|_| "saved quick snapshot".into())
    .about("a checkpoint: saves the whole machine as \"quick\"; if it can't, it says what is live");
    save = match (&snaps, &no_game) {
        (Err(e), _) => save.disabled(e.clone()),
        (_, Some(w)) => save.disabled(w.clone()),
        _ => save,
    };

    let mut load = Row::action("Quick load", Call::new(STATE_LOAD, json!({"name": QUICK})))
        .confirm()
        .on_ok(|_| "loaded quick snapshot".into())
        .about("reverts to the quick save; press again to confirm");
    load = match (&have_quick, &off) {
        (Err(e), _) => load.disabled(String::clone(e)),
        (_, Some(w)) => load.disabled(w.clone()),
        (Ok(false), _) => load.disabled("no quick save yet"),
        _ => load,
    };

    let mut restart = Row::action("Restart map", Call::bare(MAP_RELOAD))
        .confirm()
        .on_ok(restart_toast)
        .about("loads the current map again; press again to confirm");
    restart = match (&off, &menu) {
        (Some(w), _) => restart.disabled(w.clone()),
        (_, Some(m)) => restart.disabled(m.clone()),
        _ => restart,
    };

    let quit = grey(
        Row::action("Quit to main menu", Call::bare(GAME_MENU))
            .confirm()
            .on_ok(|_| "leaving for the main menu".into())
            .about("leaves the game; press again to confirm"),
        menu.as_ref(),
    );

    let skip = grey(
        Row::action("Skip cutscene", Call::bare(CINEMATIC_SKIP))
            .on_ok(|_| "cutscene skipped".into())
            .about("skips the playing cutscene as A does"),
        off.as_ref().or(menu.as_ref()),
    );

    vec![
        save,
        load,
        grey(Row::open("Snapshots", "game/snapshots"), snaps.as_ref().err()),
        restart,
        skip,
        grey(Row::open("Load level", "game/levels"), off.as_ref()),
        Row::open("Test maps", "game/test-maps"),
        grey(Row::open("Lightmaps", "game/lightmaps"), menu.as_ref())
            .about("where each BSP's lightmaps come from; rebake closes the game and comes back"),
        quit,
        Row::open("Game code", "game/code")
            .about("full speed or the slower start; restart into full speed when it's built"),
    ]
}

fn restart_toast(v: &Value) -> String {
    match v["map"].as_str() {
        Some(m) => format!("restarting {m}"),
        None => "restarting the map".into(),
    }
}

fn snapshots(v: &Value) -> Vec<Value> {
    list(v, "snapshots")
}

fn snapshot_rows(a: &[Answer]) -> Vec<Row> {
    let v = match get(a, 0) {
        Ok(v) => v,
        Err(e) => return vec![problem("Snapshots", e)],
    };
    let off = writes_blocked(a, 1);
    let snaps = snapshots(&v);
    if snaps.is_empty() {
        return nothing("No snapshots", "Quick save makes one");
    }
    snaps
        .iter()
        .map(|s| {
            let name = str_of(s, "name");
            let size = s["bytes"].as_u64().map_or(String::new(), |b| {
                format!(", {} MB", (b as f64 / 1_048_576.0).round())
            });
            let map = s["notes"]["map"]
                .as_str()
                .map_or(String::new(), |m| format!("{m}, "));
            let row = Row::action(
                name.clone(),
                Call::new(STATE_LOAD, json!({ "name": name })),
            )
            .confirm()
            .on_ok(|v| format!("loaded {}", text(&v["name"])))
            .about(format!(
                "{map}tick {}{size}; select twice to load",
                text(&s["tick"])
            ));
            match &off {
                Some(w) => row.disabled(w.clone()),
                None => row,
            }
        })
        .collect()
}

fn level_rows(a: &[Answer]) -> Vec<Row> {
    let v = match get(a, 0) {
        Ok(v) => v,
        Err(e) => return vec![problem("Levels", e)],
    };
    // A load is a host write (the game's options change): refused in a
    // co-op session, as game.load refuses it.
    let off = writes_blocked(a, 1);
    let kinds = [
        ("Campaign", "campaign", "starts the mission on Normal; select twice to load"),
        ("Multiplayer", "multiplayer", "a Slayer game on the map; select twice to load"),
    ];
    let mut out = Vec::new();
    for (title, key, note) in kinds {
        let levels = list(&v, key);
        if levels.is_empty() {
            continue;
        }
        out.push(Row::heading(title));
        out.extend(levels.iter().map(|l| {
            let name = str_of(l, "name");
            let row = Row::action(
                tag_label(&name),
                Call::new(GAME_LOAD, json!({"scenario": name})),
            )
            .confirm()
            .on_ok(level_toast)
            .about(note);
            match &off {
                Some(w) => row.disabled(w.clone()),
                None => row,
            }
        }));
    }
    if out.is_empty() {
        return nothing("No levels", "game.levels listed nothing");
    }
    if !list(&v, "campaign").is_empty() {
        let at = out.iter().position(|r| r.heading && r.label == "Multiplayer").unwrap_or(out.len());
        let others = DIFFICULTIES.iter().map(|(id, title)| {
            let row = Row::open(*title, &format!("game/levels/{id}"));
            match &off {
                Some(w) => row.disabled(w.clone()),
                None => row,
            }
        });
        out.splice(at..at, others);
    }
    out
}

/// The campaign difficulties with a page of their own (Normal is Load
/// level's).
const DIFFICULTIES: [(&str, &str); 3] =
    [("easy", "Campaign on Easy"), ("heroic", "Campaign on Heroic"), ("legendary", "Campaign on Legendary")];

fn difficulty_page(id: &str, title: &str, rows: fn(&[Answer]) -> Vec<Row>) -> Section {
    Section {
        id: format!("game/levels/{id}"),
        title: title.into(),
        about: format!("the campaign's missions on {id}"),
        calls: vec![Call::bare(GAME_LEVELS), Call::bare(SIM_SESSION)],
        rows,
    }
}

/// The campaign missions on [`DIFFICULTIES`]`[D]`.
fn campaign_rows<const D: usize>(a: &[Answer]) -> Vec<Row> {
    let v = match get(a, 0) {
        Ok(v) => v,
        Err(e) => return vec![problem("Levels", e)],
    };
    let off = writes_blocked(a, 1);
    let difficulty = DIFFICULTIES[D].0;
    let levels = list(&v, "campaign");
    if levels.is_empty() {
        return nothing("No missions", "the disc lists no campaign");
    }
    levels
        .iter()
        .map(|l| {
            let name = str_of(l, "name");
            let row = Row::action(
                tag_label(&name),
                Call::new(GAME_LOAD, json!({"scenario": name, "difficulty": difficulty})),
            )
            .confirm()
            .on_ok(level_toast)
            .about(format!("starts the mission on {difficulty}; select twice to load"));
            match &off {
                Some(w) => row.disabled(w.clone()),
                None => row,
            }
        })
        .collect()
}

/// `lighting.state`'s `source` in words.
fn lightmap_source(source: &str) -> &'static str {
    match source {
        "bundle" => "current",
        "stale" => "stale",
        "retail" => "retail (no bundle)",
        _ => "unknown",
    }
}

/// The rebake's rows: while it runs its BSP, phase, percent and last
/// line with Cancel; after, how it ended.
fn rebake_rows(r: &Value) -> Vec<Row> {
    let state = r["state"].as_str().unwrap_or("idle");
    let percent = r["percent"].as_u64().unwrap_or(0);
    let phase = r["phase"].as_str().unwrap_or("");
    let last = r["log_tail"].as_array().and_then(|t| t.last()).and_then(Value::as_str).unwrap_or("");
    let mut out = Vec::new();
    match state {
        "running" => {
            let bsp = r["bsp"].as_u64().map(|b| format!("BSP {b}, ")).unwrap_or_default();
            out.push(Row::info("Baking", format!("{bsp}{percent}%")).about(format!(
                "{phase}; {}",
                r["note"].as_str().unwrap_or("retail lightmaps until done")
            )));
            if !last.is_empty() {
                out.push(Row::info("Bake output", last.to_owned()).about("the bake's last line"));
            }
            out.push(
                Row::action("Cancel bake", Call::bare(LIGHTING_REBAKE_CANCEL))
                    .on_ok(|_| "cancelling; back to the lightmaps it had".into())
                    .about("stops the bake; its BSPs go back to what they drew before"),
            );
        }
        "reloading" => out.push(Row::info("Last bake", "swapping the new lightmaps in").about(phase.to_owned())),
        "done" => out.push(Row::info("Last bake", "done").about(phase.to_owned())),
        "cancelled" => out.push(Row::info("Last bake", "cancelled").about(phase.to_owned())),
        "failed" => out.push(
            Row::info("Last bake", format!("failed: {}", r["error"].as_str().unwrap_or("see the log")))
                .about(if last.is_empty() { phase.to_owned() } else { format!("{phase}; last line: {last}") }),
        ),
        _ => {}
    }
    out
}

/// Each loaded BSP's lightmaps, the rebake under way or its outcome, then
/// the rebakes and the command to run by hand.
fn lightmap_rows(a: &[Answer]) -> Vec<Row> {
    let v = match get(a, 0) {
        Ok(v) => v,
        Err(e) => return vec![problem("Lightmaps", e)],
    };
    let bsps = list(&v, "bsps");
    if bsps.is_empty() {
        return nothing("No BSP loaded", "start a level first");
    }
    let map = str_of(&bsps[0], "map");
    let mut out = vec![Row::heading(tag_label(&map))];
    let mut stale = 0;
    for b in &bsps {
        let source = str_of(b, "source");
        if source != "bundle" {
            stale += 1;
        }
        let tier = b["tier"].as_str().map(|t| format!(" ({t})")).unwrap_or_default();
        let why = str_of(b, "why");
        let shown = if b["baking"].as_bool() == Some(true) {
            "baking: retail lightmaps until done".to_owned()
        } else {
            format!("{}{tier}", lightmap_source(&source))
        };
        out.push(Row::info(format!("BSP {}", text(&b["bsp"])), shown).about(
            if why.is_empty() { "drawn from the bundle baked for its state".to_owned() } else { why },
        ));
    }
    let rebake = &v["rebake"];
    out.extend(rebake_rows(rebake));
    let refused = match (rebake["ok"].as_bool(), rebake["running"].as_bool()) {
        (_, Some(true)) => Some("a bake is running: cancel it first".to_owned()),
        (Some(true), _) => None,
        _ => Some(rebake["why"].as_str().unwrap_or("this game can't bake beside itself").to_owned()),
    };
    let grey = |row: Row, why: Option<String>| match why {
        Some(w) => row.disabled(w),
        None => row,
    };
    out.push(grey(
        Row::action("Rebake stale BSPs", Call::bare(LIGHTING_REBAKE))
            .confirm()
            .on_ok(|_| "baking; retail lightmaps until done".into())
            .about("bakes the stale and retail BSPs beside the game, which keeps running; they draw retail lightmaps until the new ones swap in; press again to confirm"),
        refused.clone().or_else(|| (stale == 0).then(|| "every loaded BSP is current".to_owned())),
    ));
    out.push(grey(
        Row::action("Rebake every loaded BSP", Call::new(LIGHTING_REBAKE, json!({"all": true})))
            .confirm()
            .on_ok(|_| "baking; retail lightmaps until done".into())
            .about("the same for every loaded BSP, current ones too; press again to confirm"),
        refused,
    ));
    if let Some(cmd) = bsps.iter().find_map(|b| b["bake_command"].as_str()) {
        out.push(Row::info("By hand", cmd.to_owned()).about("the command that bakes it from a terminal"));
    }
    out
}

fn level_toast(v: &Value) -> String {
    match v["name"].as_str() {
        Some(n) => format!("loading {}", tag_label(n)),
        None => "loading".into(),
    }
}

fn test_map_rows(a: &[Answer]) -> Vec<Row> {
    let v = match get(a, 0) {
        Ok(v) => v,
        Err(e) => return vec![problem("Test maps", e)],
    };
    let maps = list(&v, "maps");
    if maps.is_empty() {
        return nothing("No test maps", "build one with maps.test.create");
    }
    maps.iter()
        .map(|m| {
            let name = str_of(m, "name");
            let base = str_of(m, "base");
            match m["state"].as_str() {
                Some("ready") => Row::action(
                    name.clone(),
                    Call::new(MAPS_TEST_LOAD, json!({ "name": name })),
                )
                .confirm()
                .on_ok(|v| format!("loading {}", text(&v["name"])))
                .about(format!("on {base}; starts a game there, press again to confirm")),
                Some("failed") => Row::info(name, "failed").disabled(
                    m["error"]
                        .as_str()
                        .unwrap_or("the build failed")
                        .to_owned(),
                ),
                _ => Row::info(name, "building").disabled("still being built"),
            }
        })
        .collect()
}

/// Minutes, rounded up, for a build's elapsed and remaining time.
fn minutes(secs: u64) -> u64 {
    secs.div_ceil(60).max(1)
}

fn code_rows(a: &[Answer]) -> Vec<Row> {
    let v = match get(a, 0) {
        Ok(v) => v,
        Err(e) => return vec![problem("Game code", e)],
    };
    let full = v["full_speed"].as_bool().unwrap_or(false);
    let running = if full {
        format!("full speed ({})", text(&v["tier"]))
    } else {
        "slower start (fast tier)".to_owned()
    };
    let bg = &v["background"];
    let state = bg["state"].as_str().unwrap_or("none");
    let build = match state {
        "building" => {
            let done = bg["elapsed_s"].as_u64().unwrap_or(0);
            let left = bg["typical_s"].as_u64().unwrap_or(0).saturating_sub(done);
            format!("building, {} min in, about {} min left", minutes(done), minutes(left))
        }
        "ready" => "ready: restart to use it".to_owned(),
        "failed" => "failed: see the log".to_owned(),
        _ => "not needed".to_owned(),
    };
    let mut rows = vec![
        Row::info("Running", running).about(if full {
            "the optimised clang module: the game at full speed"
        } else {
            "the Cranelift fast tier, built in seconds so the game starts; it runs slower"
        }),
        Row::info("Full-speed build", build)
            .about("clang builds the full-speed module in the background; the next start uses it"),
    ];
    if state == "building"
        && let Some(step) = bg["step"].as_str()
    {
        rows.push(Row::info("Last step", step.to_owned()).about("the build log's last line"));
    }
    if let Some(log) = bg["log"].as_str() {
        rows.push(Row::info("Build log", log.to_owned()));
    }
    rows.push(Row::info("Module", text(&v["module"])).about("the game code this start loaded"));
    if let Some(stamp) = v["stamp"].as_str() {
        rows.push(Row::info("Stamp", stamp.to_owned()).about("image and generator the module was built for"));
    }
    let restart = Row::action("Restart at full speed", Call::bare(GAME_CODE_RESTART))
        .confirm()
        .on_ok(|_| "restarting at full speed".into())
        .about("starts the game again on the full-speed module; unsaved progress is lost, press again to confirm");
    rows.push(match v["restart"]["why"].as_str() {
        Some(why) if v["restart"]["ok"] != Value::Bool(true) => restart.disabled(why.to_owned()),
        _ => restart,
    });
    rows
}

#[cfg(test)]
mod tests {
    use super::super::fake::{Game, page, row};
    use super::*;
    use crate::model::Edit;

    fn call_of(r: &Row) -> Call {
        match &r.edit {
            Edit::Action(c) => c.clone(),
            other => panic!("not an action: {other:?}"),
        }
    }

    #[test]
    fn the_page_is_save_load_snapshots_restart_maps_quit() {
        let mut g = Game::default();
        let rows = page(&mut g, "game");
        let labels: Vec<_> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Quick save",
                "Quick load",
                "Snapshots",
                "Restart map",
                "Skip cutscene",
                "Load level",
                "Test maps",
                "Lightmaps",
                "Quit to main menu",
                "Game code"
            ]
        );
        assert_eq!(call_of(&row(&rows, "Skip cutscene")), Call::bare("cinematic.skip"));
        assert_eq!(
            call_of(&row(&rows, "Quick save")),
            Call::new("state.save", json!({"name": "quick", "replace": true}))
        );
        assert_eq!(
            call_of(&row(&rows, "Quick load")),
            Call::new("state.load", json!({"name": "quick"}))
        );
        assert_eq!(call_of(&row(&rows, "Restart map")).method, "map.reload");
        assert_eq!(call_of(&row(&rows, "Quit to main menu")).method, "game.menu");
        assert!(rows.iter().all(|r| r.disabled.is_none()));
    }

    #[test]
    fn load_needs_a_quick_save_and_a_session_that_allows_it() {
        let mut g = Game {
            snapshots: vec!["other"],
            ..Game::default()
        };
        let rows = page(&mut g, "game");
        assert_eq!(
            row(&rows, "Quick load").disabled.as_deref(),
            Some("no quick save yet")
        );
        assert!(row(&rows, "Quick save").disabled.is_none());

        let mut g = Game {
            kind: "coop_host",
            ..Game::default()
        };
        let rows = page(&mut g, "game");
        assert!(row(&rows, "Quick load").disabled.as_deref().unwrap().contains("co-op"));
        assert!(row(&rows, "Restart map").disabled.is_some());
        assert!(row(&rows, "Quit to main menu").disabled.is_none(), "leaving is always allowed");
    }

    #[test]
    fn at_the_main_menu_there_is_nothing_to_save_or_leave() {
        let mut g = Game {
            mode: "main_menu",
            ..Game::default()
        };
        let rows = page(&mut g, "game");
        for l in ["Quick save", "Restart map", "Quit to main menu"] {
            assert!(row(&rows, l).disabled.as_deref().unwrap().contains("main menu"), "{l}");
        }
    }

    #[test]
    fn snapshots_load_by_name_and_say_what_is_in_them() {
        let mut g = Game::default();
        let rows = page(&mut g, "game/snapshots");
        assert_eq!(rows.len(), 2);
        let r = row(&rows, "before_the_bridge");
        assert_eq!(
            call_of(&r),
            Call::new("state.load", json!({"name": "before_the_bridge"}))
        );
        assert_eq!(r.about, "coagulation, tick 4000, 50 MB; select twice to load");
        let mut none = Game {
            snapshots: vec![],
            ..Game::default()
        };
        assert_eq!(page(&mut none, "game/snapshots")[0].label, "No snapshots");
    }

    #[test]
    fn test_maps_load_when_ready_and_explain_when_not() {
        let mut g = Game::default();
        let rows = page(&mut g, "game/test-maps");
        assert_eq!(
            call_of(&row(&rows, "bridge-rig")),
            Call::new("maps.test.load", json!({"name": "bridge-rig"}))
        );
        assert_eq!(row(&rows, "half-built").disabled.as_deref(), Some("still being built"));
        assert_eq!(row(&rows, "broken").disabled.as_deref(), Some("no BSP"));
    }

    #[test]
    fn load_level_lists_the_discs_maps_and_loads_on_confirm() {
        let mut g = Game::default();
        let rows = page(&mut g, "game/levels");
        let labels: Vec<_> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Campaign",
                "03a Oldmombasa",
                "Campaign on Easy",
                "Campaign on Heroic",
                "Campaign on Legendary",
                "Multiplayer",
                "Coagulation",
                "Lockout"
            ]
        );
        let legendary = page(&mut g, "game/levels/legendary");
        assert_eq!(
            call_of(&row(&legendary, "03a Oldmombasa")),
            Call::new("game.load", json!({"scenario": "03a_oldmombasa", "difficulty": "legendary"}))
        );
        let r = row(&rows, "Lockout");
        assert_eq!(
            call_of(&r),
            Call::new("game.load", json!({"scenario": "lockout"}))
        );
        assert!(r.confirm, "a load is destructive");
        assert_eq!(level_toast(&json!({"name": "lockout"})), "loading Lockout");
        // In a co-op session the load would desync the guests: greyed with
        // the session's reason.
        let mut g = Game {
            kind: "coop_host",
            ..Game::default()
        };
        let rows = page(&mut g, "game/levels");
        assert!(
            rows.iter()
                .filter(|r| !r.heading)
                .all(|r| r.disabled.as_deref().is_some_and(|d| d.contains("co-op"))),
            "{rows:?}"
        );
    }

    #[test]
    fn lightmaps_say_each_bsps_source_and_rebake_beside_the_game() {
        let mut g = Game::default();
        let rows = page(&mut g, "game/lightmaps");
        let labels: Vec<_> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            labels,
            ["Ascension", "BSP 0", "BSP 1", "Rebake stale BSPs", "Rebake every loaded BSP", "By hand"]
        );
        assert_eq!(row(&rows, "BSP 0").shown(), "current (final)");
        assert_eq!(row(&rows, "BSP 1").shown(), "stale (standard)");
        let r = row(&rows, "Rebake stale BSPs");
        assert!(r.confirm && r.disabled.is_none());
        assert_eq!(call_of(&r), Call::bare("lighting.rebake"));
        assert_eq!(
            call_of(&row(&rows, "Rebake every loaded BSP")),
            Call::new("lighting.rebake", json!({"all": true}))
        );
        assert_eq!(row(&rows, "By hand").shown(), "h2 lighting lightmaps ascension --bsp 1");
        // A game that can't bake beside itself: greyed with the method's reason.
        g.rebake_offered = false;
        let rows = page(&mut g, "game/lightmaps");
        assert!(row(&rows, "Rebake stale BSPs").disabled.as_deref().unwrap().contains("h2 play"));
    }

    #[test]
    fn a_running_rebake_shows_its_progress_and_cancels() {
        let mut g = Game { rebake: Some("running"), ..Game::default() };
        let rows = page(&mut g, "game/lightmaps");
        assert_eq!(row(&rows, "BSP 1").shown(), "baking: retail lightmaps until done");
        assert_eq!(row(&rows, "Baking").shown(), "BSP 1, 40%");
        assert_eq!(row(&rows, "Bake output").shown(), "ascension BSP 1: transport 3.0 s, fit 1.0 s, cached in d");
        let cancel = row(&rows, "Cancel bake");
        assert_eq!(call_of(&cancel), Call::bare("lighting.rebake.cancel"));
        assert!(row(&rows, "Rebake every loaded BSP").disabled.as_deref().unwrap().contains("running"));

        let mut g = Game { rebake: Some("failed"), ..Game::default() };
        let rows = page(&mut g, "game/lightmaps");
        assert_eq!(row(&rows, "Last bake").shown(), "failed: BSP 1: out of GPU memory");
        assert_eq!(row(&rows, "BSP 1").shown(), "stale (standard)", "back to what it drew");
        assert!(row(&rows, "Rebake every loaded BSP").disabled.is_none());
        assert!(rows.iter().all(|r| r.label != "Cancel bake"));
    }

    #[test]
    fn toasts_read_the_results() {
        assert_eq!(restart_toast(&json!({"queued": true, "map": "coagulation"})), "restarting coagulation");
        assert_eq!(restart_toast(&json!({"queued": true})), "restarting the map");
    }

    #[test]
    fn game_code_says_slower_start_build_progress_and_waits_to_restart() {
        let mut g = Game::default();
        let rows = page(&mut g, "game/code");
        assert_eq!(row(&rows, "Running").shown(), "slower start (fast tier)");
        assert_eq!(row(&rows, "Full-speed build").shown(), "building, 4 min in, about 12 min left");
        assert_eq!(row(&rows, "Last step").shown(), "emit: 2.6s, 18662 owners");
        let r = row(&rows, "Restart at full speed");
        assert_eq!(r.disabled.as_deref(), Some("the full-speed version is still building"));
        assert_eq!(call_of(&r).method, "game.code.restart");
        assert!(r.confirm);

        g.code_ready = true;
        let rows = page(&mut g, "game/code");
        assert_eq!(row(&rows, "Full-speed build").shown(), "ready: restart to use it");
        assert!(row(&rows, "Restart at full speed").disabled.is_none());
        assert!(rows.iter().all(|r| r.label != "Last step"));
    }
}
