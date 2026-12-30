use serde_json::{Value, json};

use crate::{
    CheckResult, Game,
    Group::Walk as GROUP,
    Status,
    checks::{Checks, Fault, observed, point, verdict},
};

const STRUCTURE_AND_INSTANCES: u32 = 1 | 4 | 8;

pub(crate) fn steps_and_fall<E>(
    run: &mut Checks<'_, E>,
    player: u32,
    start: &Value,
) -> Result<(), E> {
    let Some(origin) = point(&start["pos"]) else {
        for id in ["walk.step_up", "walk.fall_damage"] {
            run.emit(CheckResult::new(
                GROUP,
                id,
                Status::NotRun,
                "The player start has no world position.",
            ))?;
        }
        return Ok(());
    };
    let step = step_up(run, player, origin);
    match step {
        Ok(row) => run.emit(row)?,
        Err(fault) => run.fail(GROUP, "walk.step_up", &fault)?,
    }
    let fall = fall(run, player, origin, start);
    match fall {
        Ok(row) => run.emit(row),
        Err(fault) => run.fail(GROUP, "walk.fall_damage", &fault),
    }
}

fn ray<E>(run: &mut Checks<'_, E>, start: [f64; 3], delta: [f64; 3]) -> Result<Value, Fault> {
    run.call(
        "collision.trace",
        json!({"start":start,"delta":delta,"flags":STRUCTURE_AND_INSTANCES}),
    )
}

fn floor<E>(run: &mut Checks<'_, E>, [x, y, z]: [f64; 3]) -> Result<Option<f64>, Fault> {
    let hit = ray(run, [x, y, z + 0.6], [0.0, 0.0, -1.6])?;
    if hit["plane"][2].as_f64().is_some_and(|normal| normal >= 0.8) {
        Ok(point(&hit["position"]).map(|p| p[2]))
    } else {
        Ok(None)
    }
}

fn step_up<E>(
    run: &mut Checks<'_, E>,
    player: u32,
    origin: [f64; 3],
) -> Result<CheckResult, Fault> {
    let id = "walk.step_up";
    let at = run.tick;
    let skip = move || {
        CheckResult::new(
            GROUP,
            id,
            Status::NotRun,
            "No low riser with level floor on both sides was found near the player start.",
        )
        .at(at, Some(origin), None)
    };
    let Some(base) = floor(run, origin)? else {
        return Ok(skip());
    };
    let [x, y, _] = origin;
    for [dx, dy] in [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]] {
        let lower = [x, y, base];
        let near = [x + 0.85 * dx, y + 0.85 * dy, base];
        let far = [x + 1.15 * dx, y + 1.15 * dy, base];
        let Some(top) = floor(run, near)? else {
            continue;
        };
        let rise = top - base;
        if !(0.08..=0.28).contains(&rise) || floor(run, far)?.is_none_or(|z| (z - top).abs() > 0.04)
        {
            continue;
        }
        let edge = ray(run, [x, y, base + 0.05], [dx, dy, 0.0])?;
        if edge["plane"][2].as_f64().is_none_or(|z| z.abs() > 0.2) {
            continue;
        }
        let target = [x, y, base + 0.04];
        run.call(
            "sim.state.set",
            json!({
                "player":format!("player.{player}"),"pos":target,"exact":true,"facing":[dx,dy,0.0]
            }),
        )?;
        run.wait_ticks(5)?;
        let capture = run.call(
            "probe.move",
            json!({
                "player": player, "ticks": 25, "steps":[{"ticks":25,"left":[0.0,0.65]}]
            }),
        )?;
        let climbed = capture["ticks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| point(&row["position"]))
            .filter(|p| (p[0] - x) * dx + (p[1] - y) * dy >= 0.85)
            .map(|p| p[2] - base)
            .max_by(f64::total_cmp);
        let rise_seen = climbed.unwrap_or(0.0);
        let row = CheckResult::new(GROUP, id, verdict(rise_seen >= rise - 0.04),
            format!("The riser is {rise:.3} world units high. The player reached the far side at a height gain of {rise_seen:.3}."))
            .at(run.tick, Some(lower), None).number("riser", rise).number("observed_gain", rise_seen);
        return Ok(observed(row, &capture, run.physics));
    }
    Ok(skip())
}

fn fall<E>(
    run: &mut Checks<'_, E>,
    player: u32,
    origin: [f64; 3],
    original: &Value,
) -> Result<CheckResult, Fault> {
    const DROP: f64 = 10.0;
    let id = "walk.fall_damage";
    let unavailable = |message: &str| {
        CheckResult::new(GROUP, id, Status::NotRun, message).at(None, Some(origin), None)
    };
    let Some(ground) = floor(run, origin)? else {
        return Ok(unavailable(
            "No floor was found beneath the player start for a fall.",
        ));
    };
    let [x, y, _] = origin;
    let hit = ray(run, [x, y, ground + 0.1], [0.0, 0.0, DROP + 0.9])?;
    if hit["hit_type"].as_u64() != Some(0) {
        return Ok(unavailable(
            "The start does not have a clear 10 world-unit fall path.",
        ));
    }
    let Some(unit) = original["unit"].as_str() else {
        return Ok(unavailable(
            "The player unit could not be identified before the fall.",
        ));
    };
    let start = [x, y, ground + DROP];
    let before = body_vitality(run, unit)?;
    run.call(
        "sim.state.set",
        json!({"player":format!("player.{player}"),"pos":start,"exact":true}),
    )?;
    // The first ticks on their own: a drop that kills ends the capture it is
    // in, and what moved the player is known from the fall.
    let mut captures = Vec::new();
    for ticks in [15, 70] {
        captures.extend(run.call("probe.move", json!({"player":player,"ticks":ticks,"steps":[{"ticks":ticks}]})).ok());
    }
    let after = body_vitality(run, unit)?;
    if let Some((before, after)) = before.zip(after) {
        let damage = before - after;
        // Halo 1 hurts a player for this drop. In Halo 2 and Halo 3 they
        // land unhurt, so there the player only has to live.
        let hurts = run.physics.is_none_or(|game| game == Game::Halo1);
        let mut row = CheckResult::new(GROUP, id, verdict(if hurts { damage > 0.01 } else { after > 0.0 }),
            format!("After a {DROP:.1} world-unit drop, body and shield vitality changed by {damage:.3}."))
            .expecting(if hurts { "Lose vitality." } else { "Live." })
            .at(run.tick, Some(start), None).number("drop", DROP).number("vitality_lost", damage);
        if let Some(capture) = captures.into_iter().reduce(|mut all, mut landing| {
            if let (Some(all), Some(landing)) = (all["ticks"].as_array_mut(), landing["ticks"].as_array_mut()) {
                all.append(landing);
            }
            all
        }) {
            row = observed(row, &capture, run.physics);
        }
        return Ok(row);
    }
    Ok(unavailable(
        "The game's vitality samples did not cover both ends of the fall.",
    ))
}

fn body_vitality<E>(run: &mut Checks<'_, E>, unit: &str) -> Result<Option<f64>, Fault> {
    let id = format!("0x{unit}");
    let scan = run.call("sim.objects", json!({"kinds":["bipd"]}))?;
    Ok(scan["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|row| row["id"] == id)
        .and_then(|row| {
            Some(row["vitality"]["body"].as_f64()? + row["vitality"]["shield"].as_f64()?)
        }))
}
