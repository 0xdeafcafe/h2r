//! An island is an offshore extension of its mainland seafront. Verify
//! the quantized beaches, the actual submerged support and both landfalls.
use super::{Place, World};
use agent_proto::hot::{COAST_BOUNDS, ISLAND_HALF, ISLAND_U, ISLAND_V, SEA_LEVEL, SHOAL_Z};
use serde_json::{Value, json};

pub(super) fn lookout(world: &World<'_>, place: &Place) -> Result<Value, String> {
    let walk = agent_proto::hot::lookout_path(place.entry[0] - 8., place.yard[1].signum());
    let grade = world.environment_walk(&walk, ["up to lookout", "down to landing"])?;
    Ok(json!({
        "waypoints": walk, "max_grade_deg": grade, "reversible": true,
        "console": walk[10], "rear_bay": walk[12],
    }))
}

pub(super) fn crossing(world: &World<'_>, place: &Place) -> Result<Value, String> {
    let bed = place
        .instances
        .iter()
        .find(|i| i.id.ends_with(".shoal:0"))
        .filter(|i| i.hulls.len() == 1)
        .ok_or("island requires its seafront and a single submerged crossing")?;
    let x = place.entry[0] - 8.;
    let side = place.yard[1].signum();
    let near = COAST_BOUNDS[3];
    let far = ISLAND_V - ISLAND_HALF;
    if !(0. ..=0.15).contains(&(SEA_LEVEL - SHOAL_Z)) || SHOAL_Z >= SEA_LEVEL {
        return Err("island crossing requires a shallow seabed".into());
    }
    let top = &bed.hulls[0].planes;
    if !top.contains(&[0., 0., 1., SHOAL_Z]) {
        return Err("incorrect seabed elevation".into());
    }
    let point =
        |u: f32, v: f32| -> Result<_, String> { Ok([x + u, side * v, world.z(x + u, side * v)?]) };
    let launch = [point(96., 0.)?, point(96., near)?];
    let landing = [point(ISLAND_U, far)?, point(ISLAND_U, ISLAND_V - 3.)?];
    if launch[0][2] <= SEA_LEVEL || landing[1][2] <= SEA_LEVEL {
        return Err("missing dry approach to the sea".into());
    }
    // Count only consecutive wet samples on either side of the shelf.
    // The oblique drive is slightly longer than this shore-normal span.
    let wet_sand = |u, edge, step: f32, limit: f32| -> Result<f32, String> {
        let mut wet = 0.;
        for i in 1..=(limit * 2.) as u32 {
            let d = i as f32 * 0.5;
            if point(u, edge + d * step)?[2] > SEA_LEVEL {
                break;
            }
            wet = d;
        }
        Ok(wet)
    };
    let metres = (far - near + wet_sand(96., near, -1., near)?
        + wet_sand(ISLAND_U, far, 1., ISLAND_HALF)?) * 3.048;
    if !(790. ..=815.).contains(&metres) {
        return Err(format!("expected about 800 m of shallow sea, got {metres} m"));
    }
    // A convex floor supports the entire corridor if it contains both
    // wheel tracks at both ends. Test the joins on the actual heightfields.
    for [u, v] in [[96., near], [ISLAND_U, far]] {
        for offset in [-1.25, 0., 1.25] {
            let [px, py, z] = point(u + offset, v)?;
            if z != SHOAL_Z
                || top
                    .iter()
                    .any(|&[a, b, c, d]| a * px + b * py + c * z > d + 0.001)
            {
                return Err(format!("unsupported shore join at {px},{py},{z}"));
            }
        }
    }
    let grade = world.path(&launch, true)?.max(world.path(&landing, true)?);
    world.sweep_clear(launch[1], landing[0], 1.5, 2.5)?;
    // A clear centreline permits reversing all the way home, but says
    // nothing about turning around. Mirror the driven Warthog manoeuvre
    // about the mainland. Centre the five-unit turn between both cover
    // rocks by backing east off the saddle before turning west. Aim
    // back at the wet join to clear the reef on the way downhill.
    let turn = [
        landing[1],
        point(ISLAND_U + 2.5, ISLAND_V - 11.)?,
        point(ISLAND_U + 0.75, ISLAND_V - 9.)?,
        point(ISLAND_U - 1., ISLAND_V - 9.)?,
        point(ISLAND_U - 2.5, ISLAND_V - 11.)?,
        point(ISLAND_U, far + 3.)?,
        landing[0],
    ];
    let return_grade = world
        .path(&turn, true)
        .map_err(|why| format!("island turnaround: {why}"))?;
    for pair in turn.windows(2) {
        world
            .sweep_clear(pair[0], pair[1], 1.5, 2.5)
            .map_err(|why| format!("island turnaround: {why}"))?;
    }
    Ok(json!({
        "via":"seafront", "sea_level":SEA_LEVEL, "bed":SHOAL_Z,
        "minimum_wet_metres":metres, "max_grade_deg":grade,
        "turnaround":{"waypoints":turn, "reverse_to":1, "max_grade_deg":return_grade},
        "waypoints":[launch[0],launch[1],landing[0],landing[1]], "reversible":true,
    }))
}
