//! `train.*`: training clankers (docs/apps/studio/design/training.md;
//! [`crate::app::training`]). The state is the app's, so these calls and the
//! Bots and training screen always show the same run. Nothing plays before
//! `train.start`, `train.resume` or `train.compare`, and what plays waits
//! while a game is being played on the machine.

use serde_json::{Map, Value, json};
use sim_bench::clanker::{self, MOVES, Player, REWARDS, Scored, Side, Step, move_of, reward_of};
use sim_bench::config::BotParams;
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, RpcError, def, err};
use crate::App;
use crate::app::training::watch::Op;
use crate::app::training::{MAX_PARALLEL, Open, Training, TrainingAction, VERSUS_ROUNDS};

const SETUP_PARAMS: &str = r#"{"maps?":"[map]","game_type?":"string","minutes?":"number, of a round","bots?":"number a side","side?":"both|red|blue: the side that learns","learner?":"easy|normal|heroic|legendary|saved clanker","rival?":"itself|easy|normal|heroic|legendary|saved clanker","rewards?":"{reward: weight}","moves?":"[number that may change]","tries?":"number a step","rounds?":"seeds a try plays a map","steps?":"number","at_once?":"rounds at once, 0 for what the machine can spare","name?":"string","seed?":"number"}"#;
const SETUP_RESULT: &str = r#"{"setup":"{maps,game_type,minutes,bots,side,learner,rival,itself,rewards,moves,tries,rounds,steps,seed}","name":"string","at_once":"number","rounds_a_step":"number","problems":"[string]: what stops it from being started","choices":"{maps: [{map,name}], game_types: [string], rewards: [{reward,name,does}], moves: [{move,name,does,part,min,max}]}"}"#;
const STATUS_RESULT: &str = r#"{"state":"idle|playing|held|paused|stopped|done|failed","why":"string|null","run":"string|null","name":"string|null","step":"number|null","steps":"number","of":"number","rounds":"{done,of}|null","under_way":"{rounds,seconds}|null","rounds_an_hour":"number|null","curve":"[{step,reward,within,win}]","moved":"{number: [began, now]}","compare":"object|null: as train.compare answers","watching":"{step,round,map,at,long,playing,speed}|null"}"#;
const STEP_RESULT: &str = r#"{"step":"number","start":"{id,reward,within,win,seeds,planned,mine,theirs,params}: the clanker as it began","tries":"[the same]: the best first","better":"number: tries that beat it","params":"{number: value}: the clanker as the step left it","rounds":"[string]: those that can be watched"}"#;
const COMPARE_RESULT: &str = r#"{"state":"idle|playing|held|stopped|done|failed","why":"string|null","a":"{name,skill,clanker}","b":"{name,skill,clanker}","players":"[a,b]","run":"string|null","setup":"object","seeds":"[number]","done":"number","total":"number","result":"{reward,within,win,seeds,planned,mine,theirs}|null: a's against b"}"#;

pub struct TrainingApi;

fn refused(why: impl Into<String>) -> RpcError {
    err(code::REFUSED, why)
}

fn invalid(why: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, why)
}

impl Provider for TrainingApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::TRAIN_SETUP,
                "What the next clanker training is asked to be: read it, or set any part of it. Starts nothing. Answers the whole of it, what stops it from being started, and all there is to choose from.",
                SETUP_PARAMS,
                SETUP_RESULT,
                r#"{"maps":["lockout"],"rival":"heroic","rewards":{"kills":0.5}}"#,
            ),
            def(
                m::TRAIN_START,
                "Starts training what train.setup says: rounds with no window at the lowest priority, a job of its own. It waits by itself while a game is being played on this machine. Refused while another run trains.",
                "{}",
                STATUS_RESULT,
                "{}",
            ),
            def(m::TRAIN_PAUSE, "Stops the rounds. Those that ended are kept, and train.resume goes on from them.", "{}", STATUS_RESULT, "{}"),
            def(
                m::TRAIN_STOP,
                "Ends the run at its last finished step: the step under way is put away. The clanker of any finished step can be saved.",
                "{}",
                STATUS_RESULT,
                "{}",
            ),
            def(m::TRAIN_RESUME, "Goes on with the open run, paused, stopped or failed.", "{}", STATUS_RESULT, "{}"),
            def(m::TRAIN_STATUS, "The open run: its state, how far its step is, and its curve, a point a finished step.", "{}", STATUS_RESULT, "{}"),
            def(
                m::TRAIN_STEP,
                "A finished step in full: the clanker as it began, each try with its numbers and what it came to, the clanker it left, and the rounds of its best try that can be watched. The last step with none named. show puts it in front on the screen.",
                r#"{"step?":"number","show?":"boolean"}"#,
                STEP_RESULT,
                r#"{"step":1}"#,
            ),
            def(
                m::TRAIN_RUNS,
                "The training runs on this machine, the newest first.",
                "{}",
                r#"{"runs":"[{run,name,made,steps,of,reward}]","folder":"string"}"#,
                "{}",
            ),
            def(
                m::TRAIN_OPEN,
                "Opens a training run as it was left. Starts nothing. Refused while one trains.",
                r#"{"run":"string|last"}"#,
                STATUS_RESULT,
                r#"{"run":"last"}"#,
            ),
            def(
                m::TRAIN_WATCH,
                "Watches a round of a finished step in the World, on its map, or works the one that is watched: play or pause, go to a second of it, its speed, the next or the last kill, close. A round is read, not played again.",
                r#"{"step?":"number: watch this step's","round?":"string: this round, else the first","play?":"boolean","at?":"seconds","speed?":"0.5 to 4","kill?":"next|last","close?":"boolean"}"#,
                r#"{"watching":"{step,round,map,at,long,playing,speed,open,bots: [{player,team,learner,at}],score: [learner's kills, rival's]}|null. A playtest's match in place of a round has run and match (playtest.watch)"}"#,
                r#"{"step":1}"#,
            ),
            def(
                m::TRAIN_SAVE,
                "Keeps the clanker a step left, under a name, with this machine's saved clankers. The last finished step with none named. It never leaves this machine.",
                r#"{"name":"string","step?":"number"}"#,
                r#"{"clanker":"string","folder":"string"}"#,
                r#"{"name":"Rusty"}"#,
            ),
            def(m::TRAIN_UNDO, "Undo the last change to Setup or Keep. The saved files stay aside.", "{}", r#"{"step":"string"}"#, "{}"),
            def(
                m::TRAIN_MODELS,
                "The saved clankers on this machine, the newest first.",
                "{}",
                r#"{"clankers":"[{clanker,name,skill,made,run,step,maps,game_type,reward,within,win,params}]","folder":"string"}"#,
                "{}",
            ),
            def(
                m::TRAIN_COMPARE,
                "Reads a test match or plays both sides. Use a skill, a kept bot id, or step:N for the bot after step N of the open run. A step uses its run's maps, rules and rewards. Otherwise the match uses Setup. Pause training first.",
                r#"{"a?":"skill|saved clanker|step:N","b?":"skill|saved clanker|step:N","rounds?":"seeds a map, 12 with none","stop?":"boolean"}"#,
                COMPARE_RESULT,
                r#"{"a":"clanker-rusty","b":"heroic","rounds":2}"#,
            ),
            def(
                m::TRAIN_PLAY,
                "Seats a saved clanker in the game Studio is paired with, by that game's bots.add. The game takes bots in a multiplayer game it hosts, so launch the level with a bot in it first.",
                r#"{"clanker":"string","count?":"1 to 15","team?":"0 red, 1 blue: else the host balances them"}"#,
                r#"{"asked":"boolean"}"#,
                r#"{"clanker":"clanker-rusty"}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::TRAIN_SETUP => setup(app, &p),
            m::TRAIN_START => app.training_start().map_err(refused).map(|()| status(app)),
            m::TRAIN_PAUSE => app.training_pause().map_err(refused).map(|()| status(app)),
            m::TRAIN_STOP => app.training_stop().map_err(refused).map(|()| status(app)),
            m::TRAIN_RESUME => app.training_resume().map_err(refused).map(|()| status(app)),
            m::TRAIN_STATUS => Ok(status(app)),
            m::TRAIN_STEP => step(app, &p),
            m::TRAIN_RUNS => Ok(runs(&mut app.training)),
            m::TRAIN_OPEN => p.str("run").and_then(|id| app.training_open(id).map_err(refused)).map(|()| status(app)),
            m::TRAIN_WATCH => watch(app, &p),
            m::TRAIN_SAVE => save(app, &p),
            m::TRAIN_UNDO => app
                .training
                .undo_name()
                .ok_or_else(|| refused("Nothing to undo in Training"))
                .and_then(|step| app.training.undo().map_err(refused).map(|_| json!({"step": step}))),
            m::TRAIN_MODELS => Ok(models(&mut app.training)),
            m::TRAIN_COMPARE => compare(app, &p),
            m::TRAIN_PLAY => play(app, &p),
            _ => return None,
        })
    }
}

fn number(p: &P<'_>, key: &str, out: &mut u32) -> Result<(), RpcError> {
    if let Some(n) = p.opt_u64(key)? {
        *out = u32::try_from(n).map_err(|_| invalid(format!("{key}: {n} is too many")))?;
    }
    Ok(())
}

fn words(p: &P<'_>, key: &str) -> Result<Option<Vec<String>>, RpcError> {
    let Some(value) = p.get(key).filter(|v| !v.is_null()) else { return Ok(None) };
    let all = value.as_array().and_then(|a| a.iter().map(|v| v.as_str().map(str::to_owned)).collect());
    all.map(Some).ok_or_else(|| invalid(format!("{key} is a list of words")))
}

fn setup(app: &mut App, p: &P<'_>) -> Reply {
    let mut form = app.training.form.clone();
    if let Some(maps) = words(p, "maps")? {
        form.maps = maps;
    }
    if let Some(game) = p.opt_str("game_type")? {
        form.game_type = game.to_owned();
    }
    for (key, n) in [("minutes", &mut form.minutes), ("bots", &mut form.bots), ("tries", &mut form.tries), ("rounds", &mut form.rounds), ("steps", &mut form.steps)] {
        number(p, key, n)?;
    }
    if let Some(seed) = p.opt_u64("seed")? {
        form.seed = seed;
    }
    if let Some(side) = p.opt_str("side")? {
        form.side = Side::parse(side).map_err(invalid)?;
    }
    if let Some(who) = p.opt_str("learner")? {
        form.learner = app.training_player(who).map_err(invalid)?;
    }
    match p.opt_str("rival")? {
        Some("itself") => form.itself = true,
        Some(who) => (form.rival, form.itself) = (app.training_player(who).map_err(invalid)?, false),
        None => {}
    }
    if let Some(rewards) = p.get("rewards").filter(|v| !v.is_null()) {
        for (key, weight) in rewards.as_object().ok_or_else(|| invalid("rewards is {reward: weight}"))? {
            let known = reward_of(key).ok_or_else(|| invalid(format!("no reward {key:?}")))?;
            let weight = weight.as_f64().ok_or_else(|| invalid(format!("{key}'s weight is a number")))?;
            form.rewards.insert(known.key.to_owned(), weight);
        }
    }
    if let Some(moves) = words(p, "moves")? {
        if let Some(no) = moves.iter().find(|k| move_of(k).is_none()) {
            return Err(invalid(format!("no number {no:?}")));
        }
        form.moves = moves;
    }
    let mut at_once = app.training.parallel;
    number(p, "at_once", &mut at_once)?;
    if at_once > MAX_PARALLEL {
        return Err(invalid(format!("at_once: {MAX_PARALLEL} at most")));
    }
    let name = p.opt_str("name")?.map(str::to_owned);
    // All of it was read: now it is set.
    let name = name.unwrap_or_else(|| app.training.name.clone());
    app.training.edit_setup(form, name, at_once);
    let maps: Vec<Value> = app.training_maps().into_iter().map(|(map, name)| json!({"map": map, "name": name})).collect();
    let form = &app.training.form;
    Ok(json!({
        "setup": form,
        "name": app.training.name,
        "at_once": app.training.at_once(),
        "rounds_a_step": form.rounds_a_step(),
        "problems": app.training_problems(form),
        "choices": {
            "maps": maps,
            "game_types": clanker::game_types().map(|g| g.name()).collect::<Vec<_>>(),
            "rewards": REWARDS.iter().map(|r| json!({"reward": r.key, "name": r.name, "does": r.does})).collect::<Vec<_>>(),
            "moves": MOVES.iter().map(|m| json!({"move": m.key, "name": m.name, "does": m.does, "part": if m.part == clanker::Part::Aim { "aim" } else { "play" }, "min": m.min, "max": m.max})).collect::<Vec<_>>(),
        },
    }))
}

fn scored(s: &Scored) -> Value {
    json!({
        "id": s.id, "reward": s.reward, "within": s.within, "win": s.win, "seeds": s.seeds, "planned": s.planned,
        "mine": s.mine, "theirs": s.theirs, "params": s.params,
    })
}

/// Each number that may change and differs from how the run began.
fn moved(open: &Open, params: &BotParams) -> Value {
    let all = open.run.moved(params).filter(|(_, was, now)| was != now);
    Value::Object(all.map(|(m, was, now)| (m.key.to_owned(), json!([was, now]))).collect::<Map<_, _>>())
}

fn status(app: &App) -> Value {
    let t = &app.training;
    let run = t.open.as_ref().map(|o| &o.run);
    let point = |s: &Step| json!({"step": s.n, "reward": s.start.reward, "within": s.start.within, "win": s.start.win});
    json!({
        "state": t.state.name(),
        "why": t.state.why(),
        "run": t.open.as_ref().map(|o| &o.id),
        "name": run.map(|r| &r.name),
        "step": run.and_then(|r| r.doing.as_ref()).map(|d| d.n),
        "steps": run.map_or(0, |r| r.steps.len()),
        "of": run.map_or(0, |r| r.setup.steps),
        "rounds": t.progress().map(|(done, of)| json!({"done": done, "of": of})),
        "under_way": t.under_way().map(|(rounds, seconds)| json!({"rounds": rounds, "seconds": seconds})),
        "rounds_an_hour": t.rounds_an_hour(),
        "curve": run.map_or_else(Vec::new, |r| r.steps.iter().map(point).collect()),
        "moved": t.open.as_ref().map_or_else(|| json!({}), |o| moved(o, &o.run.now)),
        "compare": compared(t),
        "watching": watching(app, false),
    })
}

fn step(app: &mut App, p: &P<'_>) -> Reply {
    let open = app.training.open.as_ref().ok_or_else(|| refused("no run is open"))?;
    let step = match p.opt_u64("step")? {
        Some(n) => open.run.steps.iter().find(|s| u64::from(s.n) == n).ok_or_else(|| invalid(format!("no step {n} is finished")))?,
        None => open.run.steps.last().ok_or_else(|| refused("no step is finished yet"))?,
    };
    let n = step.n;
    let answer = json!({
        "step": n,
        "start": scored(&step.start),
        "tries": step.tries.iter().map(scored).collect::<Vec<_>>(),
        "better": step.better,
        "params": step.params,
        "rounds": app.training.rounds(n).into_iter().map(|(id, _)| id).collect::<Vec<_>>(),
    });
    if p.bool("show")? {
        app.training.view = crate::app::training::View::Train;
        app.training.step = Some(n);
        let panes = app.frame.panes.edit("training");
        use crate::app::panes::Place;
        for (pane, home) in [("compare", Place::Foot), ("values", Place::Right)] {
            panes.show(pane, panes.place(pane, home));
        }
    }
    Ok(answer)
}

fn runs(t: &mut Training) -> Value {
    t.read();
    let row = |r: &crate::app::training::Kept| json!({"run": r.id, "name": r.name, "made": r.made, "steps": r.steps, "of": r.of, "reward": r.reward});
    json!({"runs": t.runs().iter().map(row).collect::<Vec<_>>(), "folder": t.dirs().runs})
}

fn models(t: &mut Training) -> Value {
    t.read();
    let row = |c: &crate::app::training::Model| {
        json!({
            "clanker": c.id, "name": c.name, "skill": c.skill, "made": c.made, "run": c.run, "step": c.step,
            "maps": c.setup.maps, "game_type": c.setup.game_type, "reward": c.reward, "within": c.within, "win": c.win, "params": c.params,
        })
    };
    json!({"clankers": t.models().iter().map(row).collect::<Vec<_>>(), "folder": t.dirs().models})
}

fn save(app: &mut App, p: &P<'_>) -> Reply {
    let n = p.opt_u64("step")?.map(|n| u32::try_from(n).unwrap_or(u32::MAX));
    let id = app.training_save(n, p.str("name")?).map_err(refused)?;
    let folder = app.training.dirs().models.join(&id);
    Ok(json!({"clanker": id, "folder": folder}))
}

pub(super) fn watching(app: &App, whole: bool) -> Value {
    let Some(w) = &app.training.watching else { return Value::Null };
    let mut out = json!({"map": w.map, "at": w.at, "long": w.long, "playing": w.playing, "speed": w.speed});
    if let Some(run) = &w.run {
        (out["run"], out["match"]) = (json!(run), json!(w.round));
    } else {
        (out["step"], out["round"]) = (json!(w.step), json!(w.round));
    }
    if whole {
        out["open"] = json!(app.training_round().is_some());
        out["live"] = json!(w.live);
        out["film"] = json!(app.training.reel.as_ref().map(|r| r.json()));
        out["drawn"] = json!(app.pairing.level_view.run_count());
        out["game"] = json!(app.training.line.as_ref().map(|line| {
            let said = line.said();
            json!({"tick": said.tick, "speed": said.speed, "pace": said.pace, "refused": said.refused})
        }));
    }
    if whole && w.run.is_some() {
        let at = |player: u8| w.now().find(|(t, ..)| t.player == player).map(|(_, at, _)| at);
        out["bots"] = w
            .tracks
            .iter()
            .map(|t| {
                let (kills, deaths) = w.tally(t);
                json!({"player": t.player, "name": t.name, "team": t.team, "at": at(t.player), "kills": kills, "deaths": deaths})
            })
            .collect();
    } else if whole {
        out["bots"] = w.now().map(|(t, at, _)| json!({"player": t.player, "team": t.team, "learner": t.learner, "at": at})).collect();
        out["score"] = json!([w.score().0, w.score().1]);
    }
    out
}

fn watch(app: &mut App, p: &P<'_>) -> Reply {
    if let Some(n) = p.opt_u64("step")? {
        let round = p.opt_str("round")?.unwrap_or_default();
        app.training_watch(u32::try_from(n).unwrap_or(u32::MAX), round).map_err(refused)?;
    }
    work_watched(app, p)
}

/// Works what is watched, a step's round or a playtest's match, as `p` says.
pub(super) fn work_watched(app: &mut App, p: &P<'_>) -> Reply {
    let mut ops = Vec::new();
    ops.extend(p.opt_f32("at")?.map(Op::To));
    ops.extend(match p.opt_str("kill")? {
        Some("next") => Some(Op::Kill { next: true }),
        Some("last") => Some(Op::Kill { next: false }),
        Some(other) => return Err(invalid(format!("kill is next or last, not {other:?}"))),
        None => None,
    });
    ops.extend(p.opt_f32("speed")?.map(Op::Speed));
    if p.has("play") {
        ops.push(Op::Play(p.bool("play")?));
    }
    if p.bool("newest")? {
        ops.push(Op::Newest);
    }
    if p.bool("close")? {
        ops.push(Op::Close);
    }
    for op in ops {
        app.training_act(TrainingAction::Watched(op)).map_err(refused)?;
    }
    Ok(json!({"watching": watching(app, true)}))
}

fn player(p: &Player) -> Value {
    json!({"name": p.name, "skill": p.skill, "clanker": p.model})
}

fn compared(t: &Training) -> Value {
    let Some(v) = &t.versus else { return Value::Null };
    json!({
        "state": v.state.name(), "why": v.state.why(), "a": player(&v.a), "b": player(&v.b), "done": v.done, "total": v.total,
        "players": v.players, "run": v.run, "setup": v.setup, "seeds": v.seeds,
        "result": v.scored.as_ref().map(scored),
    })
}

fn compare(app: &mut App, p: &P<'_>) -> Reply {
    if p.bool("stop")? {
        app.training_stop_versus().map_err(refused)?;
    } else if p.has("a") || p.has("b") {
        let players = [p.str("a")?.to_owned(), p.str("b")?.to_owned()];
        let mut rounds = VERSUS_ROUNDS;
        number(p, "rounds", &mut rounds)?;
        app.training_versus(players, rounds).map_err(refused)?;
    }
    let now = compared(&app.training);
    Ok(if now.is_null() { json!({"state": "idle", "result": null}) } else { now })
}

fn play(app: &mut App, p: &P<'_>) -> Reply {
    let small = |n: Option<u64>| n.map(|n| u8::try_from(n).unwrap_or(u8::MAX));
    let (count, team) = (small(p.opt_u64("count")?).unwrap_or(1), small(p.opt_u64("team")?));
    app.training_play(p.str("clanker")?, count, team).map_err(refused)?;
    Ok(json!({"asked": true}))
}
