//! `playtest.static`: the open map's static checks
//! ([`crate::app::playtest_static`]; docs/apps/studio/playtest.md, "Static
//! checks"). Read only. It starts the bots' mesh load when nothing has
//! (`nav.bots`'s load), and `wait` blocks until it is done.
//!
//! `playtest.run`, `.status`, `.result` and `.cancel` are the runner's
//! ([`crate::app::playtest`]; playtest.md, "What a run is"). The runner
//! plays through a [`Source`] (the build, the bots' mesh and `h2 sim`): the
//! headless `h2 sim batch` of [`crate::app::playtest_sim::SimSource`], opened
//! at the first run, or a fake the tests give. `playtest.compare` is the
//! runner's too, over two runs ([`crate::app::playtest::compare_runs`]).
//!
//! `playtest.matches` gives what each match came to and `playtest.watch`
//! goes over one in the World (playtest.md, "What a match leaves" and
//! "Watching a match"). `playtest.kinds` is the table of what runs with no
//! picture ([`crate::app::sim_work`]).

use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Instant;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::params::block_name;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::bot_nav::BotNavState;
use crate::app::playtest::{self as run, Films, Preset, Run, Runner, Script, Source, Spec, outcome};
use crate::app::playtest_static::{Fix, Report, Target, Verdict};

const RESULT: &str = r#"{"ok":"boolean","nav":"no_map|idle|loading|ready|failed","problems":"[{kind,text,target,at,plain}]","info":"[{kind,text,target,at,plain}]: what a retail map has by design (islands no start reaches, one-way links); never a problem","ready":"[{game_type,engine,ok,verdict: ready|needs_work|cant_run,missing,needs: [{text,blocks,fix}]}]","superbounce":"{known,proven,ok,verdict,needs}|null: the spots the bots know and those proven"}"#;
const RUN_PARAMS: &str = r#"{"preset?":"probe|standard|soak","game_types?":"[string]","seeds?":"number","minutes?":"number","bots?":"number","script?":"open|a built-in's name|a .rules file","films?":"first|all|none: the matches that leave a film, to be watched with their models","compare_to?":"run id|baseline","wait?":"boolean: answer once the matches have begun, refused with why when they cannot"}"#;
const COMPARE_PARAMS: &str = r#"{"a?":"run id|baseline","b?":"run id","game_type?":"string"}"#;
const COMPARE_RESULT: &str = r#"{"compared":"boolean","why?":"string","a":"string","b":"string","game_type":"string","measures":"[{name,a,b,spread,n_a,n_b,changed}]","changed":"[string]","traces":"{a,b}","layers":"{layer: {marks, top?, refused?}}","static":"{gained: [string], lost: [string]}"}"#;
const RUN_RESULT: &str = r#"{"run":"string","build":"string","state":"string","preparing":"string|null: what is done before the matches begin","why":"string|null: why they never began","matches":"number|null: null until they are chosen","parallel":"number|null","cached":"boolean: with wait, an earlier run answered"}"#;
const STATUS_RESULT: &str = r#"{"run":"string|null","state":"none|running|done|failed|cancelled","preparing":"string|null: what is done before the matches begin","why":"string|null: why they never began","answered_by":"string|null: the earlier run with the same level, match and seeds whose result this is","preset":"string","script":"string|null","build":"string","compare_to":"string|null","done":"number","total":"number","speedup":"number|null","stale":"boolean","coarse":"boolean","failed":"[{game_type,seed,swapped,why,died: {run,trial,tick,phase,outcome,wall_s}|null}]"}"#;
const MATCHES_RESULT: &str = r#"{"run":"string|null","state":"string","script":"string|null","now":"[string]: those still played that can be watched","matches":"[{match,game_type,seed,swapped,seconds,ticks,deaths,walked: world units all of them went,end: game_over|tick_limit|wall_limit|stopped|aborted|null,winner: {player}|{team}|null,teams: [{team,score}]|null,speed: times real time|null,digest: string|null}]","match":"the one asked for, with players: [{player,name,team,score,kills,deaths}]|null and events: [{at: seconds,tick,kind,killer,victim,place,from}] | null"}"#;
const WATCH_PARAMS: &str = r#"{"run?":"string","match?":"string: slayer-s3","play?":"boolean","at?":"seconds","speed?":"0.5 to 4","kill?":"next|last","newest?":"boolean: of a match that is still played","pace?":"realtime|x4|unpaced: a match that is still played","close?":"boolean"}"#;
const WATCH_RESULT: &str = r#"{"watching":"{run,match,map,at,long,playing,speed,open,live: still being played,film: {file,state: opening|ready|failed,why,ticks,whole}|null: with none its bots are marks,drawn: things the World shows with their models,game: {tick,speed: times real time,pace,refused}|null while it is played,bots: [{player,name,team,at: [x,y,z]|null while dead,kills,deaths}]}|null"}"#;
const LEVEL_RESULT: &str = r#"{"level":"string|null","state":"none|starting|running","tick":"number|null","speed":"times real time over the last second|null","pace":"string|null: the one last given","memory":"bytes|null","refused":"string|null: why the last start, pace or look was not done","ended":"string|null: why the last one ended by itself","follows":"boolean","squads":"[{index,name,character,team,actors: alive}]: once squads asked for them","came":"object|null: what the game answered to the last place, drop or shoot","look":"{tick,map,players,clipped_nodes: things with more joints than it carries,things,drawn: those the renderer has a model to look for,units: [{id,vehicle,team,player,at}]}|null"}"#;
const KINDS_RESULT: &str = r#"{"kinds":"[{id,name,method: string|null,params: object|null,lacks: string|null}]","at_once":"number: matches there is room for now, while none has been seen"}"#;
const RESULT_PARAMS: &str =
    r#"{"run?":"string","game_type?":"string","measure?":"heat|spawns|flow|sight|items|stuck"}"#;
const RESULT_RESULT: &str = r#"{"run":"string|null","state":"string","stale":"boolean","coarse":"boolean","partial":"boolean","build":"string","map":"string","match_file":"string","seeds":"[number]","game_types":"[string]","game_type":"string","traces":"number","seconds":"number","bounce?":"{matches,matches_expected,failed:[{seed,why}],sites_tried,sites_proven,sites:[{site,proven,...counts}],...counts}. Batch and site counts include attempts, bounced_tries, failed_tries, bounce_rate, seeds_tried, seeds_bounced, practice_bounces, why, chain_bounces, chains, best_chain, chain_links_planned, chain_links_tried, chain_links_made, chain_link_rate, monster_tries, monster_bounces, bounced_deaths, launch, best_launch. Rates are null with no attempts or links tried","measures":"{name: {ok, refused?}}","measure":"string?","ok":"boolean?","value":"any?","refused":"{measure,what,have,need}?"}"#;

/// A run that was answered for and whose matches have not begun.
struct Preparing {
    run: String,
    /// The level it was asked of.
    world: u64,
    spec: Spec,
    /// The static checks, once the bots' mesh is there.
    checks: Option<Receiver<Report>>,
}

pub struct Playtest {
    runner: Runner,
    source: Option<Box<dyn Source>>,
    preparing: Option<Preparing>,
    t0: Instant,
}

impl Playtest {
    pub fn new() -> Self {
        Playtest {
            runner: Runner::new(),
            source: None,
            preparing: None,
            t0: Instant::now(),
        }
    }

    /// Plays through `source`: the seam the tests give a fake game.
    #[cfg(test)]
    pub fn with_source(source: Box<dyn Source>) -> Self {
        Playtest {
            source: Some(source),
            ..Playtest::new()
        }
    }

    fn now(&self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }

    /// Takes a run that is not playing yet a step on, and folds in the
    /// matches that ended.
    fn pump(&mut self, app: &mut App) {
        self.prepare(app);
        let now = self.now();
        if let Some(source) = self.source.as_deref_mut() {
            self.runner.pump(source, now);
        }
    }
}

impl Default for Playtest {
    fn default() -> Self {
        Self::new()
    }
}

impl Provider for Playtest {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::MAP_REVIEW,
                "Inspect the open level before playing. Check current starts for overlap, floor, headroom, navigation and dark areas. Geometry and light samples use the loaded BSP and stored lightmaps. No game or bake. Starts on first call. Read again for results, refresh to rerun after edits, wait to finish synchronously, go to frame a finding by zero-based index, show to toggle the report in the Playtest panel.",
                r#"{"wait?":"boolean","refresh?":"boolean","go?":"integer","show?":"boolean"}"#,
                r#"{"map":"string","busy":"boolean","stale":"boolean","show":"boolean","source":"string","counts?":"{errors,warnings,starts}","skipped?":"[string]","findings?":"[{kind,message,severity,at:[x,y,z]|null}]","selected":"integer|null","highlight":"{trial,spot,positions,launches,stop}|null","trail":"{job,trial,tick,phase,done,total,outcome,seen_s}: where the run last was, kept after a failure"}"#,
                r#"{"wait":true}"#,
            ),
            def(
                m::PLAYTEST_STATIC,
                "The open map's static checks, as edited: placements off the bots' mesh, starting locations that cannot reach each other, an island with a flag on it, opposing starts in sight, and each built-in game type's readiness with what it lacks (verdict ready, needs_work or cant_run; needs in plain words, each with the placement that fixes it when one does). A problem's target is {block, index} for nav.go or {kind: poly, index} for nav.pick. Starts the bots' mesh load; wait blocks until it is done",
                r#"{"wait?":"boolean"}"#,
                RESULT,
                r#"{"wait":true}"#,
            ),
            def(
                m::PLAYTEST_SIMULATION,
                "Watch the open level's live Superbounce trials. Run starts the same fixed-step game and batch as the panel, and answers at once: while where the bots can walk is still being read, preparing says so, and why it never began is the status of a failed state. With wait it is read before the answer. Stop cancels it. Save explicitly persists the finished verdicts. Status includes the measured flight and per-spot counts.",
                r#"{"action?":"status|run|stop|save","kind?":"drops|chains|monster|crouch","scope?":"unproven|all|selected","seats?":"1..15","speed?":"1|2|4","chain?":"2..6 for chains","page?":"zero-based","page_size?":"spots per page, bounded by the trial limit","wait?":"boolean, run only: read where the bots can walk before answering"}"#,
                r#"{"state":"idle|waiting|running|done|cancelled|failed","status":"string","preparing":"string|null: what is done before the game is asked","done":"number","total":"number","busy":"boolean","can_save":"boolean","page":"number","pages":"number","page_size":"number","saved":"string|null","rows":"[{spot,stand,result,stats}]","highlight":"{trial,spot,positions,launches,stop}|null"}"#,
                r#"{"action":"status"}"#,
            ),
            def(
                m::PLAYTEST_RUN,
                "Plays the open map in headless bot matches, and answers at once with the run's name. Behind it the bots' mesh is loaded, the level is checked and a batch of sim matches starts over fixed seeds (1 to N) of the game types the static checks call ready: read status, whose preparing says what is done before the matches begin and whose why says what kept them from it. wait answers once they have begun, or is refused with why. A run with the same build, match, seeds and versions as a finished one has its result (answered_by). A newer run cancels one still going. Plays in headless `h2 sim batch` children, never in the game in the World. The first match of each game type leaves a film too, everything in the level at every tick, for playtest.watch: films says which do. Name superbounce alone in game_types to play the bounce practice (the bots practise the map's spots; the result carries a bounce block). With script the matches play that rules script over Slayer, as its text is now, whatever game types the level is ready for: open is the one in the rules editor. As many matches as the machine has room for go at once, after everything else on it and as fast as it lets them. The saved map is played: unsaved edits are refused. Refused when no h2 binary or disc is found",
                RUN_PARAMS,
                RUN_RESULT,
                r#"{"preset":"probe"}"#,
            ),
            def(
                m::PLAYTEST_STATUS,
                "A run's progress: matches done of total, the speed-up (game seconds per wall second), whether a newer build made it stale, and each failed match with why. With no run yet the state is none",
                r#"{"run?":"string"}"#,
                STATUS_RESULT,
                "{}",
            ),
            def(
                m::PLAYTEST_RESULT,
                "A run's measures over the matches that ended so far, for one game type (the first by default): heat, spawns, flow, sight, items and stuck, each ok or refused for too few events. With measure, that one in full with its bins. The result names the build, match file and seeds it came from. Superbounce includes practice totals and sites. Bounce rate counts completed tries with an award. Monster awards and tries at Monster sites are separate counts",
                RESULT_PARAMS,
                RESULT_RESULT,
                "{}",
            ),
            def(
                m::PLAYTEST_COMPARE,
                "Compares two runs over the same seeds and match: each scalar measure as its mean on each side with the spread across seeds (a seed's swapped leg is one value) and changed only when the means differ by more than the larger spread; each layer as a difference layer (marks that moved by more than counting noise, the biggest first, or why it has none); and the static problems gained and lost. a defaults to the newest run's compare_to, else the baseline (the first run with a match that ended); b to the newest run. game_type defaults to the first both played. view.layers {diff} draws the same layers",
                COMPARE_PARAMS,
                COMPARE_RESULT,
                "{}",
            ),
            def(
                m::PLAYTEST_MATCHES,
                "What each match of a run that ended came to: how it ended, the scores, how fast it was played, how far its bots walked (0 when nobody could move) and the digest of its state (two matches with one digest went the same way). With match, that one with its players and each death in order, with when and where. Reads what the matches left: starts nothing",
                r#"{"run?":"string","match?":"string: slayer-s3, slayer-s3-swapped"}"#,
                MATCHES_RESULT,
                "{}",
            ),
            def(
                m::PLAYTEST_WATCH,
                "Goes over a match in the World, with no game: who stood where, and who was killed where. Name a run or a match to put one there (the first that ended by default), or work the one that is there: play or pause, go to a second of it (an event's at), its speed, the next or the last kill, close. Opens the match's level when another is open. A match that left a film has its characters, vehicles, weapons and the rest drawn by the renderer with their own models at every tick; without one its bots are marks, five times a second. A match that leaves one is watched while it is played too, a few seconds behind it: newest goes to the end of what there is, pace has the match itself go faster or slower",
                WATCH_PARAMS,
                WATCH_RESULT,
                r#"{"match":"slayer-s1","at":30}"#,
            ),
            def(
                m::PLAYTEST_LEVEL,
                "Runs a campaign level with no window, drawing or sound, in a process of its own beside the game in the World. start answers at once: read status until state is running. The saved level is run, on the campaign's difficulty, with saves of its own. pace caps it (realtime, x4, unpaced) while it runs. look asks for the state of one tick, once: read it in status, and see it in the World while the level is open, everything with its own model; it has no shots, effects or sounds. follow looks one after another while the World is on screen, until on is false. squads names the level's squads; place puts count characters of one round a place, for its team or another, so two of two teams near each other fight; drop makes an object of a tag at a place and lets it go; shoot sends a projectile from one place to another at a unit of the last look. Read came for what the game answered. forget takes the look away, stop ends the level. Needs an h2 that has it: refused or ended says so when it has not",
                r#"{"action?":"status|start|pace|look|follow|squads|place|drop|shoot|forget|stop","level?":"string (start): the open one by default","pace?":"string (pace)","on?":"boolean (follow): true by default","squad?":"name or index (place)","count?":"1 to 64 (place): 4 by default","team?":"0 to 7 (place): 1 player, 2 human, 3 covenant, 4 flood, 5 sentinel, 6 heretic, 7 prophet","at?":"[x,y,z] (place, drop)","tag?":"vehi:path (drop)","yaw?":"degrees (drop)","projectile?":"proj:path (shoot)","target?":"a unit's id in look (shoot)","from?":"[x,y,z] (shoot)","to?":"[x,y,z] (shoot)"}"#,
                LEVEL_RESULT,
                r#"{"action":"status"}"#,
            ),
            def(
                m::PLAYTEST_KINDS,
                "What Studio has the game's simulation do with no picture: the call that starts each kind of work, or in lacks what this build can't do yet",
                "{}",
                KINDS_RESULT,
                "{}",
            ),
            def(
                m::PLAYTEST_CANCEL,
                "Stops the running run (or the one named); what came back stays",
                r#"{"run?":"string"}"#,
                r#"{"cancelled":"boolean"}"#,
                "{}",
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::MAP_REVIEW => review(app, &p),
            m::PLAYTEST_STATIC => run_static(app, &p),
            m::PLAYTEST_SIMULATION => simulation(app, params),
            m::PLAYTEST_RUN => self.start(app, &p),
            m::PLAYTEST_STATUS => self.status(app, &p),
            m::PLAYTEST_RESULT => self.result(app, &p),
            m::PLAYTEST_COMPARE => self.compare(app, &p),
            m::PLAYTEST_CANCEL => self.cancel(app, &p),
            m::PLAYTEST_MATCHES => self.matches(app, &p),
            m::PLAYTEST_WATCH => self.watch(app, &p),
            m::PLAYTEST_LEVEL => level(app, &p),
            m::PLAYTEST_KINDS => Ok(json!({
                "kinds": crate::app::sim_work::json(),
                "at_once": crate::play::room::matches(&host_shell::machine(), None),
            })),
            _ => return None,
        })
    }
}

/// `playtest.level`: a campaign level with no picture (`play::apart`).
fn level(app: &mut App, p: &P) -> Reply {
    use crate::play::apart::{Op, Set};
    let small = |k: &str| -> Result<Option<u16>, super::RpcError> {
        p.opt_u64(k)?.map(|n| u16::try_from(n).map_err(|_| err(code::INVALID_PARAMS, format!("{k}: too large")))).transpose()
    };
    let op = match p.opt_str("action")?.unwrap_or("status") {
        "status" => None,
        "start" => Some(Op::Start(p.opt_str("level")?.map(str::to_owned))),
        "pace" => Some(Op::Pace(p.str("pace")?.to_owned())),
        "look" => Some(Op::Look),
        "follow" => Some(Op::Follow(!p.has("on") || p.bool("on")?)),
        "squads" => Some(Op::Squads),
        "place" => {
            let squad = p.get("squad").and_then(Value::as_u64).map_or_else(|| p.str("squad").map(str::to_owned), |n| Ok(n.to_string()))?;
            Some(Op::Set(Set::Squad { squad, count: small("count")?.unwrap_or(4), at: p.vec3("at")?, team: small("team")? }))
        }
        "drop" => {
            let yaw = p.opt_f32("yaw")?.map(f64::from);
            Some(Op::Set(Set::Object { tag: p.str("tag")?.to_owned(), at: p.vec3("at")?, yaw }))
        }
        "shoot" => {
            let target = u32::try_from(p.u64("target")?).map_err(|_| err(code::INVALID_PARAMS, "target: a unit's id in look"))?;
            Some(Op::Set(Set::Shot { projectile: p.str("projectile")?.to_owned(), target, from: p.vec3("from")?, to: p.vec3("to")? }))
        }
        "forget" => Some(Op::Forget),
        "stop" => Some(Op::Stop),
        other => {
            let why = format!("action is status, start, pace, look, follow, squads, place, drop, shoot, forget or stop, not {other:?}");
            return Err(err(code::INVALID_PARAMS, why));
        }
    };
    match op {
        Some(op) => app.apart_act(op).map_err(|e| err(code::REFUSED, e))?,
        None => app.apart.poll(),
    }
    Ok(app.apart.json())
}

fn simulation(app: &mut App, params: &Value) -> Reply {
    use crate::app::simulation::{Kind, MAX_SEATS, Scope};
    let invalid = |why| err(code::INVALID_PARAMS, why);
    let p = P(params);
    let action = p.opt_str("action")?.unwrap_or("status");
    if let Some(fields) = params.as_object() {
        for key in fields.keys().filter(|k| k.as_str() != "action") {
            if action != "run" {
                return Err(invalid("only run accepts settings"));
            }
            if !matches!(
                key.as_str(),
                "kind" | "scope" | "seats" | "speed" | "chain" | "page" | "page_size" | "wait"
            ) {
                return Err(err(code::INVALID_PARAMS, format!("unknown setting {key}")));
            }
        }
    }
    match action {
        // A run that waits for the level to be read goes on as it is asked after.
        "status" if app.sim.preparing().is_some() => app.poll_simulation(),
        "status" => {}
        "run" => {
            let kind = match p.opt_str("kind")?.unwrap_or("drops") {
                "drops" => Kind::Bounce,
                "chains" => Kind::Chain,
                "monster" => Kind::Monster,
                "crouch" => Kind::Crouch,
                _ => return Err(invalid("kind must be drops, chains, monster or crouch")),
            };
            let scope = match p.opt_str("scope")?.unwrap_or("unproven") {
                "all" => Scope::All,
                "unproven" => Scope::Unproven,
                "selected" => Scope::Selected,
                _ => return Err(invalid("scope must be all, unproven or selected")),
            };
            let seats = p.opt_u64("seats")?.unwrap_or(u64::from(MAX_SEATS));
            let speed = p.opt_u64("speed")?.unwrap_or(1);
            let chain = p.opt_u64("chain")?;
            let page = p.opt_usize("page")?.unwrap_or(0);
            let page_size = p.opt_usize("page_size")?;
            if page_size.is_some_and(|size| size == 0 || size > kind.most()) {
                return Err(err(code::INVALID_PARAMS, format!("page_size must be 1 to {} for this test", kind.most())));
            }
            if !(1..=u64::from(MAX_SEATS)).contains(&seats) || !matches!(speed, 1 | 2 | 4) {
                return Err(invalid("seats must be 1 to 15 and speed must be 1, 2 or 4"));
            }
            if chain.is_some_and(|n| {
                kind != Kind::Chain
                    || !(2..=u64::from(agent_proto::superbounce::VERIFY_MAX_CHAIN)).contains(&n)
            }) {
                return Err(invalid("chain must be 2 to 6 and requires chains"));
            }
            if app.sim.busy() {
                return Err(err(code::REFUSED, "a simulation is busy"));
            }
            if app.session.map_name().is_none() {
                return Err(err(code::NO_DOCUMENT, "open a level first"));
            }
            let wait = p.has("wait") && p.bool("wait")?;
            if wait && app.session.bot_nav().is_none() {
                app.playtest_static(true)
                    .ok_or_else(|| err(code::NO_DOCUMENT, "open a level first"))?
                    .map_err(|e| err(code::FAILED, e))?;
            }
            app.sim.kind = kind;
            app.sim.scope = scope;
            app.sim.speed = speed as u8;
            app.sim.seats = seats as u32;
            app.sim.chain = chain.unwrap_or(3) as u32;
            if page == 0 || app.sim.page_size != page_size {
                app.sim.refresh_spots();
            }
            app.sim.page_size = page_size;
            app.sim.page = page;
            app.sim_ask().map_err(|e| err(code::REFUSED, e))?;
        }
        "stop" if app.sim.phase.active() => app.sim_cancel(),
        "save" if app.sim.can_save() => app.sim_save(),
        "save" | "stop" => return Err(err(code::REFUSED, "no simulation in the required state")),
        _ => return Err(invalid("action must be status, run, stop or save")),
    }
    let s = &app.sim;
    let rows: Vec<_> = s.rows.iter().map(|row| json!({
        "spot": row.spot, "stand": row.stand, "result": row.mark.label(), "stats": row.stats,
    })).collect();
    Ok(json!({
        "state": format!("{:?}", s.phase).to_ascii_lowercase(), "status": s.status, "preparing": s.preparing(),
        "done": s.done, "total": s.total, "busy": s.busy(), "can_save": s.can_save(),
        "page": s.run_page, "page_size": s.run_capacity,
        "pages": if s.targets.is_empty() { 0 } else { 1 + s.left_out.div_ceil(s.run_capacity) },
        "saved": s.saved, "rows": rows, "highlight": s.highlight,
        "trail": {
            "job": s.trail.job, "trial": s.trail.trial, "tick": s.trail.tick,
            "phase": s.trail.phase, "done": s.trail.done, "total": s.trail.total,
            "outcome": s.trail.outcome, "seen_s": s.trail.seen_s,
        },
    }))
}

/// The sim runner a run plays through, as an error when there is none.
/// `start` opens one first; this keeps a missing one a failure, not a
/// panic on the UI thread.
fn source_of(
    source: &mut Option<Box<dyn Source>>,
) -> Result<&mut (dyn Source + 'static), agent_proto::RpcError> {
    source
        .as_deref_mut()
        .ok_or_else(|| err(code::FAILED, "the sim runner is not open"))
}

impl Playtest {
    /// `playtest.run`: what can be told at once is told at once, and the
    /// level is read, checked and played behind the answer
    /// ([`Playtest::prepare`]). With `wait` it is all done first.
    fn start(&mut self, app: &mut App, p: &P) -> Reply {
        let mut spec = spec_of(p)?;
        if let Some(asked) = p.opt_str("script")? {
            spec.script = Some(script_of(app, asked).map_err(|e| err(code::INVALID_PARAMS, e))?);
        }
        if self.source.is_none() {
            let real = crate::app::playtest_sim::SimSource::open(app)
                .map_err(|e| err(code::REFUSED, format!("no sim runner: {e}")))?;
            self.source = Some(Box::new(real));
        }
        source_of(&mut self.source)?
            .prepare(app)
            .map_err(|e| err(code::REFUSED, e))?;
        if p.has("wait") && p.bool("wait")? {
            return self.start_and_wait(app, &spec);
        }
        if !app.session.is_open() {
            return Err(err(code::NO_DOCUMENT, "no map is open"));
        }
        let now = self.now();
        let source = source_of(&mut self.source)?;
        let id = self.runner.enter(source, &spec, now).map_err(|e| err(code::FAILED, e))?;
        self.preparing = Some(Preparing { run: id.clone(), world: app.session.world_rev(), spec, checks: None });
        app.playtest_ask.follow(&id);
        self.prepare(app);
        let r = self.runner.run(Some(&id)).ok().flatten();
        self.publish_run(app, r, None);
        Ok(r.map_or(Value::Null, started_json))
    }

    fn start_and_wait(&mut self, app: &mut App, spec: &Spec) -> Reply {
        let report = app
            .playtest_static(true)
            .ok_or_else(|| err(code::NO_DOCUMENT, "no map is open"))?
            .map_err(|e| err(code::FAILED, e))?;
        let ready = ready_types(&report, spec).map_err(|e| err(code::REFUSED, e))?;
        let now = self.now();
        let source = source_of(&mut self.source)?;
        let s = self
            .runner
            .start(source, spec, &ready, now)
            .map_err(|e| err(code::FAILED, e))?;
        if !s.cached {
            self.runner.note_static(&s.run, problems_of(&report));
        }
        self.publish_run(app, self.runner.run(Some(&s.run)).ok().flatten(), None);
        Ok(json!({
            "run": s.run,
            "build": s.build,
            "state": "running",
            "preparing": null,
            "why": null,
            "matches": s.matches,
            "parallel": s.parallel,
            "cached": s.cached,
        }))
    }

    /// Takes the run whose matches have not begun as far as it goes without
    /// waiting: the bots' mesh loads and the level is checked on threads of
    /// their own, then its batch starts. Why it never does is the run's own
    /// `why`, and an error on show.
    fn prepare(&mut self, app: &mut App) {
        let Some(mut now) = self.preparing.take() else {
            return;
        };
        // Stopped, or another took its place.
        if !self.runner.is_entered(&now.run) {
            return;
        }
        match self.prepare_step(app, &mut now) {
            Ok(true) => {}
            Ok(false) => self.preparing = Some(now),
            Err(why) => {
                self.runner.fail(&now.run, &why);
                app.error(format!("The matches did not begin: {why}"));
            }
        }
    }

    /// True once the matches have begun.
    fn prepare_step(&mut self, app: &mut App, now: &mut Preparing) -> Result<bool, String> {
        let Some(checks) = now.checks.as_ref() else {
            if app.session.world_rev() != now.world {
                return Err("another level was opened before it was read".into());
            }
            app.want_bot_nav();
            app.poll_bot_nav();
            if app.bot_nav_state() == BotNavState::Loading {
                return Ok(false);
            }
            now.checks = Some(app.check_apart()?);
            self.runner.at_step(&now.run, run::Step::Checks);
            return Ok(false);
        };
        let report = match checks.try_recv() {
            Ok(report) => report,
            Err(TryRecvError::Empty) => return Ok(false),
            Err(TryRecvError::Disconnected) => return Err("the level's check stopped".into()),
        };
        let ready = ready_types(&report, &now.spec)?;
        let at = self.now();
        let source = self.source.as_deref_mut().ok_or("the sim runner is not open")?;
        self.runner.begin(source, &now.run, &now.spec, &ready, problems_of(&report), at)?;
        Ok(true)
    }

    fn compare(&mut self, app: &mut App, p: &P) -> Reply {
        self.pump(app);
        self.publish(app, None);
        let bad = |e: String| err(code::INVALID_PARAMS, e);
        let newest = self.runner.run(None).map_err(bad)?;
        let Some(newest) = newest else {
            return Ok(json!({"compared": false, "why": "no run yet"}));
        };
        let b = p
            .opt_str("b")?
            .map_or_else(|| newest.id.clone(), str::to_owned);
        let a = match p.opt_str("a")? {
            Some(a) => a.to_owned(),
            None => newest
                .compare_to
                .clone()
                .unwrap_or_else(|| "baseline".to_owned()),
        };
        if self.runner.baseline().is_none() && (a == "baseline" || b == "baseline") {
            return Ok(json!({
                "compared": false,
                "why": "no baseline yet: no run has a match that ended",
            }));
        }
        let same = self.runner.reference(&a).map_err(bad)?.id
            == self.runner.reference(&b).map_err(bad)?.id;
        if same && p.opt_str("a")?.is_none() {
            return Ok(json!({
                "compared": false,
                "why": format!("{b} is the baseline: there is nothing before it to compare with"),
            }));
        }
        let c = self
            .runner
            .compare(&a, &b, p.opt_str("game_type")?)
            .map_err(bad)?;
        let mut o = run::compared_json(&c);
        o["compared"] = json!(true);
        Ok(o)
    }

    fn the_run(&self, p: &P) -> Result<Option<&Run>, super::RpcError> {
        self.runner
            .run(p.opt_str("run")?)
            .map_err(|e| err(code::INVALID_PARAMS, e))
    }

    /// Hands the newest run's result to the viewport's playtest layers and
    /// the panel (`app::playtest_shown`), for `game_type` or the first
    /// played.
    fn publish(&self, app: &mut App, game_type: Option<&str>) {
        self.publish_run(app, self.runner.run(None).ok().flatten(), game_type);
    }

    fn publish_run(&self, app: &mut App, run: Option<&Run>, game_type: Option<&str>) {
        app.playtest.sync(&self.runner);
        match run {
            Some(r) if r.practice().is_some() => app.playtest.show(r, Some(run::SUPERBOUNCE)),
            Some(r) => app.playtest.show(r, game_type),
            None => app.playtest.clear(),
        }
    }

    fn status(&mut self, app: &mut App, p: &P) -> Reply {
        self.pump(app);
        let run = self.the_run(p)?;
        self.publish_run(app, run, None);
        Ok(match run {
            None => json!({
                "run": null, "state": "none", "preparing": null, "why": null, "answered_by": null, "preset": null, "build": null, "compare_to": null, "done": 0, "total": 0,
                "speedup": null, "stale": false, "coarse": false, "failed": [],
            }),
            Some(r) => status_json(r),
        })
    }

    fn result(&mut self, app: &mut App, p: &P) -> Reply {
        self.pump(app);
        let measure = p.opt_str("measure")?;
        if let Some(n) = measure
            && !run::MEASURES.contains(&n)
        {
            return Err(err(
                code::INVALID_PARAMS,
                format!("unknown measure {n:?} ({})", run::MEASURES.join(", ")),
            ));
        }
        let game_type = p.opt_str("game_type")?;
        let Some(r) = self.the_run(p)? else {
            return Ok(json!({"run": null, "state": "none", "measures": {}}));
        };
        if let Some(g) = game_type
            && !r.game_types.iter().any(|x| x == g)
        {
            return Err(err(
                code::INVALID_PARAMS,
                format!(
                    "{g:?} is not one of the run's game types ({})",
                    r.game_types.join(", ")
                ),
            ));
        }
        let reply = result_json(r, game_type, measure);
        self.publish_run(app, Some(r), game_type);
        Ok(reply)
    }

    fn matches(&mut self, app: &mut App, p: &P) -> Reply {
        self.pump(app);
        let run = self.the_run(p)?;
        self.publish_run(app, run, None);
        let Some(r) = run else {
            return Ok(json!({"run": null, "state": "none", "script": null, "matches": [], "now": [], "match": null}));
        };
        let one = match p.opt_str("match")? {
            None => Value::Null,
            Some(id) => {
                let (job, trace, came) = r.match_of(Some(id)).map_err(|e| err(code::INVALID_PARAMS, e))?;
                outcome::whole(job, trace, came)
            }
        };
        Ok(json!({
            "run": r.id,
            "state": r.state.name(),
            "script": r.script,
            "matches": r.matches().map(|(job, trace, came)| outcome::short(job, trace, came)).collect::<Vec<_>>(),
            "now": r.going().map(run::JobId::id).collect::<Vec<_>>(),
            "match": one,
        }))
    }

    fn watch(&mut self, app: &mut App, p: &P) -> Reply {
        self.pump(app);
        if p.has("run") || p.has("match") {
            let run = self.the_run(p)?.ok_or_else(|| err(code::REFUSED, "no run yet: playtest.run plays one"))?;
            app.match_watch(run, p.opt_str("match")?).map_err(|e| err(code::REFUSED, e))?;
        }
        if let Some(pace) = p.opt_str("pace")? {
            app.match_pace(pace).map_err(|e| err(code::REFUSED, e))?;
        }
        super::training::work_watched(app, p)
    }

    fn cancel(&mut self, app: &mut App, p: &P) -> Reply {
        let id = p.opt_str("run")?;
        let Some(source) = self.source.as_deref_mut() else {
            return Ok(json!({"cancelled": false}));
        };
        let cancelled = self
            .runner
            .cancel(source, id)
            .map_err(|e| err(code::INVALID_PARAMS, e))?;
        self.publish(app, None);
        Ok(json!({"cancelled": cancelled}))
    }
}

/// The game types a run may choose from, or that there are none.
fn ready_types(report: &Report, spec: &Spec) -> Result<Vec<String>, String> {
    let mut ready: Vec<String> = report
        .ready
        .iter()
        .filter(|g| g.ok)
        .map(|g| g.game_type.to_owned())
        .collect();
    // Superbounce is no built-in game type: it plays when named, once
    // the bots know a spot on the map.
    if report.superbounce.as_ref().is_some_and(|s| s.known > 0) {
        ready.push(run::SUPERBOUNCE.to_owned());
    }
    // What a script needs of the level only the script knows.
    if ready.is_empty() && spec.script.is_none() {
        let lacks: Vec<String> = report
            .ready
            .iter()
            .map(|g| format!("{} lacks {}", g.game_type, g.missing.join(", ")))
            .collect();
        return Err(format!("no game type is ready: {}", lacks.join("; ")));
    }
    Ok(ready)
}

fn problems_of(report: &Report) -> Vec<String> {
    report.problems.iter().map(|p| format!("{}: {}", p.kind.name(), p.text)).collect()
}

/// What `playtest.run` answers of the run it entered.
fn started_json(r: &Run) -> Value {
    json!({
        "run": r.id,
        "build": r.build,
        "state": r.state.name(),
        "preparing": r.preparing.map(run::Step::words),
        "why": r.why,
        "matches": null,
        "parallel": null,
        "cached": false,
    })
}

/// The rules script `asked` names: the one in the editor, a `.rules` file
/// or a starter of the editor's. One that does not build plays nothing.
fn script_of(app: &App, asked: &str) -> Result<Script, String> {
    let (name, text) = if asked == "open" {
        (app.rules.title.clone(), app.rules.text.clone())
    } else if let Some((label, text)) = crate::app::rules_edit::find_starter(asked) {
        (label, text.to_owned())
    } else if asked.ends_with(".rules") {
        let text = std::fs::read_to_string(asked).map_err(|e| format!("{asked}: {e}"))?;
        let name = std::path::Path::new(asked).file_stem().map(|n| n.to_string_lossy().into_owned());
        (name.unwrap_or_else(|| asked.to_owned()), text)
    } else {
        return Err(format!("no script is called {asked:?}: open, a built-in's name or a .rules file"));
    };
    ::rules::compile(&text).map_err(|e| format!("{name} does not build: {e}"))?;
    Ok(Script { name, text: Some(text) })
}

/// The call's params as a run's spec.
fn spec_of(p: &P) -> Result<Spec, super::RpcError> {
    let bad = |e: String| err(code::INVALID_PARAMS, e);
    let preset = match p.opt_str("preset")? {
        Some(n) => Preset::parse(n).map_err(bad)?,
        None => Preset::Probe,
    };
    let game_types = match p.get("game_types") {
        None => Vec::new(),
        Some(v) => v
            .as_array()
            .and_then(|a| a.iter().map(|x| x.as_str().map(str::to_owned)).collect())
            .ok_or_else(|| bad("game_types: a list of names".into()))?,
    };
    let num = |k: &str| -> Result<Option<u32>, super::RpcError> {
        p.opt_u64(k)?
            .map(|n| u32::try_from(n).map_err(|_| bad(format!("{k}: too large"))))
            .transpose()
    };
    let spec = Spec {
        preset,
        game_types,
        seeds: num("seeds")?,
        minutes: num("minutes")?,
        bots: num("bots")?,
        films: match p.opt_str("films")? {
            None => Films::default(),
            Some(name) => Films::from_name(name).ok_or_else(|| bad(format!("films is first, all or none, not {name:?}")))?,
        },
        script: None,
        compare_to: p.opt_str("compare_to")?.map(str::to_owned),
    };
    spec.check().map_err(bad)?;
    Ok(spec)
}

/// A run's progress.
pub fn status_json(r: &Run) -> Value {
    json!({
        "run": r.id,
        "state": r.state.name(),
        "preparing": r.preparing.map(run::Step::words),
        "why": r.why,
        "answered_by": r.answered_by,
        "preset": r.preset.name(),
        "script": r.script,
        "build": r.build,
        "compare_to": r.compare_to,
        "done": r.done(),
        "total": r.total(),
        "speedup": r.speedup(),
        "stale": r.stale,
        "coarse": r.coarse(),
        "failed": r.failed().iter().map(|(j, why)| json!({
            "game_type": j.game_type,
            "seed": j.seed,
            "swapped": j.swapped,
            "why": why,
            "died": r.died().iter().find(|(d, _)| d == j).map(|(_, d)| died_json(d)),
        })).collect::<Vec<_>>(),
    })
}

/// Where a match died: its run directory, trial, last tick, how far it got and
/// how it ended.
fn died_json(d: &crate::app::playtest::Died) -> Value {
    json!({
        "run": d.run, "trial": d.trial, "tick": d.tick,
        "phase": d.phase, "outcome": d.outcome, "wall_s": d.wall_s,
    })
}

/// A run's measures for `game_type` (the first played by default), or
/// one in full.
pub fn result_json(r: &Run, game_type: Option<&str>, measure: Option<&str>) -> Value {
    let played = r.played();
    let shown = game_type
        .or_else(|| played.first().copied())
        .or_else(|| r.practice().map(|_| run::SUPERBOUNCE))
        .unwrap_or("");
    let m = r.measures(shown);
    let mut o = json!({
        "run": r.id,
        "state": r.state.name(),
        "stale": r.stale,
        "coarse": r.coarse(),
        "partial": r.state == run::State::Running || r.done() < r.total()
            || r.practice().is_some_and(|batch| batch.matches < r.total()),
        "build": r.build,
        "map": r.map,
        "match_file": r.dir.join("match.json").display().to_string(),
        "seeds": r.seeds,
        "game_types": r.game_types,
        "game_type": shown,
        "traces": m.as_ref().map_or(0, |m| m.traces),
        "seconds": m.as_ref().map_or(0.0, |m| m.seconds),
    });
    if shown == run::SUPERBOUNCE
        && let Some(batch) = r.practice()
    {
        o["bounce"] = bounce_json(r, batch);
    }
    let Some(x) = o.as_object_mut() else {
        return o;
    };
    match (&m, measure) {
        (Some(m), Some(n)) => {
            x.insert("measure".into(), json!(n));
            if let Some(Value::Object(v)) = run::measure_json(m, n) {
                x.extend(v);
            }
        }
        (Some(m), None) => {
            x.insert("measures".into(), run::summary_json(m));
        }
        (None, Some(n)) => {
            x.insert("measure".into(), json!(n));
            x.insert("ok".into(), json!(false));
            let reason = if shown == run::SUPERBOUNCE && r.state != run::State::Running {
                "no practice match returned a trace"
            } else {
                "no match has ended yet"
            };
            x.insert("refused".into(), json!(reason));
        }
        (None, None) => {
            x.insert("measures".into(), json!({}));
        }
    }
    o
}

/// Use the same denominators and failure categories at both levels. A Monster
/// award can come from any site, so monster_tries is not its denominator.
fn practice_counts(line: &run::PracticeStats) -> Value {
    let s = &line.stats;
    let h = &s.habits;
    json!({
        "attempts": s.attempts,
        "bounced_tries": s.bounced_tries,
        "failed_tries": s.attempts.saturating_sub(s.bounced_tries),
        "bounce_rate": line.bounce_rate(),
        "seeds_tried": line.seeds_tried,
        "seeds_bounced": line.seeds_bounced,
        "practice_bounces": s.practice_bounces,
        "why": s.why,
        "chain_bounces": s.chain_bounces,
        "chains": s.chains,
        "best_chain": s.best_chain,
        "chain_links_planned": h.chain_links_planned,
        "chain_links_tried": h.chain_links_tried,
        "chain_links_made": h.chain_links_made,
        "chain_link_rate": line.link_rate(),
        "monster_tries": h.monster_tries,
        "monster_bounces": h.monster_bounces,
        "bounced_deaths": s.bounced_deaths,
        "launch": s.launch,
        "best_launch": s.launch.map(|l| l.best),
    })
}

fn bounce_json(r: &Run, batch: &run::PracticeBatch) -> Value {
    let mut out = practice_counts(&batch.totals);
    out["matches"] = json!(batch.matches);
    out["matches_expected"] = json!(r.total());
    out["failed"] = Value::Array(
        r.failed()
            .iter()
            .map(|(j, why)| json!({"seed": j.seed, "why": why}))
            .collect(),
    );
    out["sites_tried"] = json!(batch.sites_tried());
    out["sites_proven"] = json!(batch.sites_proven());
    out["sites"] = Value::Array(
        batch
            .sites
            .iter()
            .map(|(at, line)| {
                let mut site = practice_counts(line);
                site["site"] = json!(at);
                site["proven"] = json!(line.stats.bounced_tries > 0);
                site
            })
            .collect(),
    );
    out
}

fn review(app: &mut App, p: &P) -> Reply {
    let wait = p.bool("wait")?;
    let refresh = p.bool("refresh")?;
    let go = p.opt_usize("go")?;
    let show = p.get("show").map(|_| p.bool("show")).transpose()?;
    if !app.session.is_open() {
        return Err(err(code::NO_DOCUMENT, "Open a scenario to review it"));
    }
    if refresh && go.is_some() {
        return Err(err(code::INVALID_PARAMS, "Use go with an existing review"));
    }
    app.poll_map_review(wait).map_err(|why| err(code::FAILED, why))?;
    if let Some(i) = go {
        app.review_go(i).map_err(|why| err(code::REFUSED, why))?;
    } else if refresh || (show != Some(false) && app.map_review.report.is_none() && !app.map_review.running()) {
        app.review_map().map_err(|why| err(code::REFUSED, why))?;
        app.poll_map_review(wait).map_err(|why| err(code::FAILED, why))?;
    }
    if let Some(show) = show {
        app.map_review.open = show;
    }
    Ok(app.map_review_json())
}

fn run_static(app: &mut App, p: &P) -> Reply {
    let wait = p.bool("wait")?;
    let report = app
        .playtest_static(wait)
        .ok_or_else(|| err(code::NO_DOCUMENT, "no map is open"))?
        .map_err(|e| err(code::FAILED, e))?;
    Ok(report_json(&report, app.bot_nav_state().name()))
}

fn target_json(target: Option<Target>) -> Value {
    match target {
        Some(Target::Placement(kind, index)) => json!({"block": block_name(kind), "index": index}),
        Some(Target::Poly(index)) => json!({"kind": "poly", "index": index}),
        None => Value::Null,
    }
}

fn verdict_name(v: Verdict) -> &'static str {
    match v {
        Verdict::Ready => "ready",
        Verdict::NeedsWork => "needs_work",
        Verdict::CantRun => "cant_run",
    }
}

/// A need's fix: the placement the panel's button adds.
fn fix_json(fix: Fix) -> Value {
    match fix {
        Fix::AddFlag { flag_type, team } => {
            json!({"add": "netgame_flag", "type": flag_type, "team": team})
        }
        Fix::AddStart { team } => json!({"add": "starting_location", "team": team}),
    }
}

fn finding_json(p: &crate::app::playtest_static::Problem) -> Value {
    json!({
        "kind": p.kind.name(),
        "text": p.text,
        "target": target_json(p.target),
        "at": p.at,
        "plain": p.plain,
    })
}

/// The report as `playtest.static` answers it.
pub fn report_json(r: &Report, nav: &str) -> Value {
    json!({
        "ok": r.ok(),
        "nav": nav,
        "problems": r.problems.iter().map(finding_json).collect::<Vec<_>>(),
        "info": r.info.iter().map(finding_json).collect::<Vec<_>>(),
        "ready": r.ready.iter().map(|g| json!({
            "game_type": g.game_type,
            "engine": g.engine,
            "ok": g.ok,
            "verdict": verdict_name(g.verdict()),
            "missing": g.missing,
            "needs": g.needs.iter().map(|n| json!({
                "text": n.text,
                "blocks": n.blocks,
                "fix": n.fix.map(fix_json),
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "superbounce": r.superbounce.as_ref().map(|s| json!({
            "known": s.known,
            "proven": s.proven,
            "ok": s.ready.ok,
            "verdict": verdict_name(s.ready.verdict()),
            "needs": s.ready.needs.iter().map(|n| n.text.clone()).collect::<Vec<_>>(),
        })),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_bench::bounce::{BounceReport, SiteBounce, Stats};

    #[test]
    fn a_missing_sim_runner_is_an_error_not_a_panic() {
        let e = source_of(&mut None).err().unwrap();
        assert_eq!(e.code, code::FAILED);
        let dir = tempfile::tempdir().unwrap();
        let mut source: Option<Box<dyn Source>> =
            Some(Box::new(run::fake::Fake::new(dir.path().into())));
        assert!(source_of(&mut source).is_ok());
    }

    #[test]
    fn practice_result_distinguishes_missing_reports_empty_sites_and_unsuccessful_tries() {
        let dir = tempfile::tempdir().unwrap();
        let mut fake = run::fake::Fake::new(dir.path().into());
        let mut runner = Runner::new();
        let spec = Spec {
            seeds: Some(2),
            game_types: vec![run::SUPERBOUNCE.into()],
            ..Spec::default()
        };
        runner
            .start(&mut fake, &spec, &spec.game_types, 0.0)
            .unwrap();
        let result = |r: &Runner| result_json(r.run(None).unwrap().unwrap(), None, None);
        let empty = result(&runner);
        assert_eq!(empty["bounce"]["matches"], 0);
        assert_eq!(empty["bounce"]["bounce_rate"], Value::Null);
        let jobs = fake.jobs();
        fake.end(&jobs[0]); // A trace without a practice report.
        fake.end(&jobs[1]);
        let mut stats = Stats {
            attempts: 3,
            ..Stats::default()
        };
        stats.habits.monster_bounces = 1;
        stats.habits.chain_links_planned = 2;
        stats.why.insert("missed".into(), 2);
        fake.w().ended.last_mut().unwrap().bounce = Some(BounceReport {
            totals: stats.clone(),
            sites: vec![
                SiteBounce {
                    site: [1.0; 3],
                    stats,
                },
                SiteBounce::default(),
            ],
            ..BounceReport::default()
        });
        runner.pump(&mut fake, 1.0);
        let report = result(&runner);
        assert_eq!(report["partial"], true);
        let b = &report["bounce"];
        assert_eq!(b["matches_expected"], 2);
        assert_eq!(b["matches"], 1);
        assert_eq!(b["failed"][0]["seed"], 1);
        assert_eq!(b["failed_tries"], 3);
        assert_eq!(b["why"]["missed"], 2);
        assert_eq!(b["bounce_rate"], 0.0);
        assert_eq!(b["chain_link_rate"], Value::Null);
        assert_eq!(b["sites_tried"], 1);
        assert_eq!(b["sites"][0]["monster_bounces"], 1);
        assert_eq!(b["sites"][0]["monster_tries"], 0);
        assert_eq!(b["sites"][0]["proven"], false);
        assert_eq!(b["sites"][1]["bounce_rate"], Value::Null);
        assert_eq!(b["best_launch"], Value::Null);
    }
}
