use serde_json::{Value, json};

use crate::checks::{Checks, Fault, player, point, verdict};
use crate::{CheckResult, Group::Campaign as GROUP, Kind, Status};

pub(crate) fn check<E>(run: &mut Checks<'_, E>, kind: Kind) -> Result<(), E> {
    if kind != Kind::Campaign {
        return run.emit(CheckResult::new(
            GROUP,
            "campaign",
            Status::NotRun,
            "This is a multiplayer level.",
        ));
    }
    let player = match player(run) {
        Ok(player) => player,
        Err(fault) => return run.fail(GROUP, "campaign.control", &fault),
    };
    run.emit(
        CheckResult::new(
            GROUP,
            "campaign.control",
            Status::Passed,
            "The opening reached gameplay with a living local player.",
        )
        .at(run.tick, point(&player["pos"]), None),
    )?;

    encounter_sample(run)?;
    let before = run.call("campaign.checkpoint", json!({}));
    let mut at = run.call("session.status", json!({})).ok();
    route(run, &mut at)?;
    checkpoint(run, before)?;
    for (id, message) in [
        (
            "campaign.starts",
            "Alternate mission start points have not been opened.",
        ),
        (
            "campaign.script_devices",
            "The route does not establish which doors or lifts blocked a script.",
        ),
        (
            "campaign.objectives",
            "Objective text has not been verified.",
        ),
    ] {
        run.emit(CheckResult::new(GROUP, id, Status::NotRun, message))?;
    }
    Ok(())
}

fn encounter_sample<E>(run: &mut Checks<'_, E>) -> Result<(), E> {
    let reply = match run.call("world.ai", json!({"movement":true})) {
        Ok(reply) => reply,
        Err(fault) => return run.fail(GROUP, "campaign.encounters", &fault),
    };
    let actors = reply["actors"].as_array();
    let alive = actors.map_or(0, Vec::len);
    let supported = actors
        .into_iter()
        .flatten()
        .filter(|v| v["movement"]["ground_normal"].is_array())
        .count();
    let firing = actors
        .into_iter()
        .flatten()
        .filter(|v| v["firing"]["phase"] == "burst")
        .count();
    run.emit(CheckResult::new(GROUP, "campaign.encounters", Status::NotRun,
        format!("The opening snapshot showed {alive} actors, {supported} with ground support and {firing} in a firing burst. Encounter-by-encounter coverage is unavailable."))
        .number("actors", alive as f64).number("supported", supported as f64).number("firing", firing as f64))
}

fn route<E>(run: &mut Checks<'_, E>, at: &mut Option<Value>) -> Result<(), E> {
    let route = match run.call("campaign.route", json!({})) {
        Ok(route) => route,
        Err(fault) => return run.fail(GROUP, "campaign.route", &fault),
    };
    let Some(steps) = route["route"].as_array().filter(|steps| !steps.is_empty()) else {
        return run.emit(CheckResult::new(
            GROUP,
            "campaign.route",
            Status::NotRun,
            "The scripts supplied no walkable trigger volumes.",
        ));
    };
    let start_map = at
        .as_ref()
        .and_then(|v| v["at"]["map"].as_str())
        .map(str::to_owned);
    let mut bsps = Vec::new();
    if let Some(bsp) = at.as_ref().and_then(|v| v["at"]["bsp"].as_u64()) {
        bsps.push(bsp);
    }
    let mut reached = 0;
    let mut changed_level = false;
    for step in steps {
        let Some(index) = step["index"].as_u64() else {
            break;
        };
        let trigger = step["trigger"].as_str().unwrap_or("unnamed trigger");
        let script = step["script"].as_str().unwrap_or("unnamed script");
        let position = point(&step["centre"]);
        let got = run.call(
            "player.bot",
            json!({
                "to":{"trigger":index}, "engage":true, "wait_ticks":900, "stuck_seconds":8
            }),
        );
        let cancel = run.call("player.bot", json!({"on":false}));
        *at = run.call("session.status", json!({})).ok();
        if let Some(bsp) = at.as_ref().and_then(|v| v["at"]["bsp"].as_u64())
            && bsps.last() != Some(&bsp)
        {
            bsps.push(bsp);
        }
        let current_map = at.as_ref().and_then(|v| v["at"]["map"].as_str());
        changed_level = current_map
            .zip(start_map.as_deref())
            .is_some_and(|(new, old)| new != old);
        let id = format!("campaign.trigger.{index}");
        let mut row = match got {
            Ok(reply) => {
                let success =
                    reply["route"]["reached"].as_u64() == Some(1) || reply["off"] == "arrived";
                if success {
                    reached += 1;
                    CheckResult::new(
                        GROUP,
                        &id,
                        Status::Passed,
                        format!("Reached {trigger}, used by {script}."),
                    )
                } else {
                    let why = reply["off"]
                        .as_str()
                        .unwrap_or("the drive did not reach the trigger in time");
                    let last = last_script_call(run);
                    let message = format!(
                        "Stopped at {trigger}, used by {script}. The drive reported {why}. {last}"
                    );
                    CheckResult::new(GROUP, &id, Status::Failed, message)
                }
            }
            Err(fault) => crate::checks::fault_result(GROUP, &id, &fault),
        };
        if let Err(fault) = cancel
            && row.status == Status::Passed
        {
            row.status = Status::Failed;
            row.message.push_str(&format!(
                " The game did not return control. {}",
                fault.message
            ));
        }
        let success = row.status == Status::Passed;
        run.emit(row.at(run.tick, position, Some(format!("trigger_volumes:{index}"))))?;
        if !success || changed_level {
            break;
        }
    }

    let route_left_out = route["left_out"].as_array().map_or(0, Vec::len);
    let end = last_script_call(run);
    let status = if reached != steps.len() {
        Status::Failed
    } else if route_left_out > 0 {
        Status::NotRun
    } else {
        Status::Passed
    };
    run.emit(CheckResult::new(GROUP, "campaign.route", status,
        format!("Reached {reached} of {} script triggers. {route_left_out} triggers lacked a usable volume. {end}", steps.len()))
        .number("reached", reached as f64).number("triggers", steps.len() as f64))?;

    if let Some(switches) = route["switches"].as_array().filter(|v| !v.is_empty()) {
        let observed = switches
            .iter()
            .filter(|s| {
                let from = s["from"].as_u64();
                let to = s["to"].as_u64();
                bsps.windows(2)
                    .any(|w| Some(w[0]) == from && Some(w[1]) == to)
            })
            .count();
        let status = if observed == switches.len() {
            Status::Passed
        } else {
            Status::NotRun
        };
        run.emit(
            CheckResult::new(
                GROUP,
                "campaign.bsp",
                status,
                format!(
                    "The route observed {observed} of {} authored BSP transitions.",
                    switches.len()
                ),
            )
            .number("observed_switches", observed as f64)
            .number("authored_switches", switches.len() as f64),
        )?;
    }
    let end_game = run.call("hs.calls", json!({"builtin":"game_won","limit":1}));
    let ended = end_game
        .as_ref()
        .ok()
        .and_then(|v| v["calls"].as_array())
        .is_some_and(|v| !v.is_empty());
    let status = if changed_level || ended {
        Status::Passed
    } else {
        Status::NotRun
    };
    run.emit(CheckResult::new(
        GROUP,
        "campaign.end",
        status,
        if status == Status::Passed {
            "The route observed the game ending the level."
        } else {
            "The route did not observe a level transition or game_won script call."
        },
    ))
}

fn last_script_call<E>(run: &mut Checks<'_, E>) -> String {
    let trace = run.call("hs.calls", json!({"limit":1})).ok();
    let Some(call) = trace.as_ref().and_then(|v| v["calls"].as_array()?.last()) else {
        return "There was no readable last script call.".into();
    };
    let script = call["within"]
        .as_str()
        .or_else(|| call["script"].as_str())
        .unwrap_or("unnamed script");
    let builtin = call["builtin"].as_str().unwrap_or("unnamed builtin");
    let tick = call["tick"].as_u64();
    let seq = call["seq"].as_u64();
    format!(
        "The last observed script call was {script}: {builtin}, tick {}, call {}.",
        tick.map_or_else(|| "unknown".into(), |n| n.to_string()),
        seq.map_or_else(|| "unknown".into(), |n| n.to_string())
    )
}

fn checkpoint<E>(run: &mut Checks<'_, E>, before: Result<Value, Fault>) -> Result<(), E> {
    let after = run.call("campaign.checkpoint", json!({}));
    let result = before.and_then(|before| after.map(|after| (before, after)));
    match result {
        Ok((before, after)) => {
            let changed = after["last_save_tick"].is_number()
                && after["last_save_tick"] != before["last_save_tick"];
            let valid = after["valid"]
                .as_array()
                .is_some_and(|slots| slots.iter().any(|slot| slot == true));
            let (status, message) = if changed {
                (
                    verdict(valid),
                    format!(
                        "The script saved at tick {}, with {} valid checkpoint.",
                        after["last_save_tick"],
                        if valid { "a" } else { "no" }
                    ),
                )
            } else {
                (
                    Status::NotRun,
                    "The route did not observe a new checkpoint.".into(),
                )
            };
            run.emit(CheckResult::new(
                GROUP,
                "campaign.checkpoint",
                status,
                message,
            ))
        }
        Err(fault) => run.fail(GROUP, "campaign.checkpoint", &fault),
    }
}
