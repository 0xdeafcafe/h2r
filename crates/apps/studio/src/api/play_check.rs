//! Run and inspect the headless play check from Studio's socket.

use std::path::PathBuf;

use play_check::{Game, Group};
use serde_json::{Value, json};
use studio_proto::code;

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::play_check::Spec;

const START: &str = "play_check.start";
const STATE: &str = "play_check.state";
const STOP: &str = "play_check.stop";
const OPEN: &str = "play_check.open";
const STATE_RESULT: &str = r#"{"state":"idle|starting|running|stopping|stopped|done|failed","out":"string","report":"object|null","level?":"object","error":"string|null","opening":"object|null","opened":"object|null"}"#;

pub(super) struct PlayCheckApi;

impl Provider for PlayCheckApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(START, "Start a headless play check of installed Halo 1, Halo 2 and Halo 3 levels. The state method gives each verdict as it arrives.",
                r#"{"game?":"halo1|halo2|halo3","level?":"string","levels?":["qualified level"],"only?":"opens|faults|spawns|walk|vehicles|weapons|grenades|devices|powerups|matches|campaign|performance","physics?":"halo1|halo2|halo3","out?":"directory","image?":"directory with the prebuilt game"}"#,
                STATE_RESULT, r#"{"game":"halo1","level":"bloodgulch","only":"vehicles"}"#),
            def(STATE, "Read the current run, or include one level's latest saved result by naming its game and level.",
                r#"{"game?":"halo1|halo2|halo3","level?":"string"}"#,
                STATE_RESULT, "{}"),
            def(STOP, "Stop the play check and keep the verdicts it has written.",
                "{}", STATE_RESULT, "{}"),
            def(OPEN, "Open a failed check in World, frame its position, select its placement where known, and start Studio's game for a manual retry. Read the opening result with play_check.state. Set play false to inspect the level without playing.",
                r#"{"game":"halo1|halo2|halo3","level":"string","check":"check id from the report","play?":"boolean"}"#,
                r#"{"requested":"boolean","game":"halo1|halo2|halo3","level":"string","check":"string"}"#,
                r#"{"game":"halo1","level":"bloodgulch","check":"open","play":false}"#),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            START => start(app, &p),
            STATE => state(app, &p),
            STOP => {
                app.poll_play_check_report();
                app.play_check.stop().map_err(|why| err(code::REFUSED, why))
                    .map(|()| app.play_check.json())
            }
            OPEN => open(app, &p),
            _ => return None,
        })
    }
}

fn game(word: &str) -> Result<Game, agent_proto::RpcError> {
    Game::parse(word).ok_or_else(|| err(code::INVALID_PARAMS, "game must be halo1, halo2 or halo3"))
}

fn start(app: &mut App, p: &P<'_>) -> Reply {
    let source = p.opt_str("game")?.map(game).transpose()?;
    let only = p.opt_str("only")?;
    if let Some(only) = only && Group::parse(only).is_none() {
        return Err(err(code::INVALID_PARAMS, format!("No check group is named {only}.")));
    }
    let levels = match p.0.get("levels") {
        None => Vec::new(),
        Some(value) => serde_json::from_value::<Vec<String>>(value.clone())
            .map_err(|_| err(code::INVALID_PARAMS, "levels must be a list of qualified level names"))?,
    };
    let level = p.opt_str("level")?.map(str::to_owned);
    if level.is_some() && !levels.is_empty() {
        return Err(err(code::INVALID_PARAMS, "Give either level or levels."));
    }
    let spec = Spec {
        game: source.map(|game| game.name().to_owned()),
        level,
        levels,
        only: only.map(str::to_owned),
        physics: p.opt_str("physics")?.map(game).transpose()?.map(|game| game.name().to_owned()),
        out: p.opt_str("out")?.map(PathBuf::from),
        image: p.opt_str("image")?.map(PathBuf::from),
    };
    app.play_check_start(spec).map_err(|why| err(code::REFUSED, why))?;
    Ok(app.play_check.json())
}

fn state(app: &mut App, p: &P<'_>) -> Reply {
    app.poll_play_check_report();
    let mut state = app.play_check.json();
    match (p.opt_str("game")?, p.opt_str("level")?) {
        (Some(source), Some(level)) => {
            let result = app.play_check.level(game(source)?, level)
                .map_err(|why| err(code::REFUSED, why))?;
            state["level"] = json!(result);
        }
        (None, None) => {}
        _ => return Err(err(code::INVALID_PARAMS, "Give both game and level to read a saved level result.")),
    }
    Ok(state)
}

fn open(app: &mut App, p: &P<'_>) -> Reply {
    let source = game(p.str("game")?)?;
    let level = p.str("level")?;
    let check = p.str("check")?;
    let play = !p.has("play") || p.bool("play")?;
    app.play_check_open(source, level, check, play).map_err(|why| err(code::REFUSED, why))?;
    Ok(json!({"requested": true, "game": source, "level": level, "check": check}))
}
