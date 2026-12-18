//! An island is an offshore extension of its mainland seafront. Verify
//! the quantized beaches, the actual submerged support and both landfalls.
use super::{Place, World};
use crate::director::site::Hull;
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

pub(super) fn crossing(world: &World<'_>, place: &Place, spit: &[&Hull]) -> Result<Value, String> {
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
    let mut grade = world.path(&launch, true)?.max(world.path(&landing, true)?);
    // A peninsula drives dry along its spit; an island wades the shoal.
    let causeway = if spit.is_empty() {
        world.sweep_clear(launch[1], landing[0], 1.5, 2.5)?;
        None
    } else {
        // Follow the bends of the spit from beach to beach.
        let shape = place.shape.ok_or("a causeway needs its terrain shape")?;
        let mut line = vec![launch[0]];
        for ([u, v], _) in crate::director::live::place::ground::causeway_sections(shape) {
            line.push([x + u, side * v, 0.]);
        }
        line.push(landing[1]);
        let (steepest, lowest) = causeway(world, spit, &line)?;
        grade = grade.max(steepest);
        Some(json!({
            "max_grade_deg": steepest, "lowest_crown": lowest, "reversible": true, "waypoints": line,
        }))
    };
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
        "via": if causeway.is_some() { "causeway" } else { "seafront" },
        "causeway": causeway, "sea_level":SEA_LEVEL, "bed":SHOAL_Z,
        "minimum_wet_metres":metres, "max_grade_deg":grade,
        "turnaround":{"waypoints":turn, "reverse_to":1, "max_grade_deg":return_grade},
        "waypoints":[launch[0],launch[1],landing[0],landing[1]], "reversible":true,
    }))
}

// The crown of a convex spit above (x, y): the lowest upward-facing plane,
// if the column passes through the hull at all.
fn crown(h: &Hull, x: f32, y: f32) -> Option<f32> {
    let (mut top, mut bottom) = (f32::INFINITY, f32::NEG_INFINITY);
    for &[a, b, c, d] in &h.planes {
        let rest = d - a * x - b * y;
        if c > 1e-4 {
            top = top.min(rest / c);
        } else if c < -1e-4 {
            bottom = bottom.max(rest / c);
        } else if rest < -1e-4 {
            return None;
        }
    }
    (top >= bottom).then_some(top)
}

// Drive the Warthog along the spit in both directions on whichever is
// higher, the beach or the spit's crown: level wheel tracks, a clear
// sweep and no grade over 15 degrees. Past the first and before the
// last leg every sample stays above the sea. Returns the steepest grade and the
// lowest point between the joins.
fn causeway(world: &World<'_>, spit: &[&Hull], line: &[[f32; 3]]) -> Result<(f32, f32), String> {
    let support = |x: f32, y: f32| -> Result<f32, String> {
        let deck = spit.iter().filter_map(|h| crown(h, x, y)).fold(f32::NEG_INFINITY, f32::max);
        // Open sea between the two terrains has no patch: the spit alone.
        match world.z(x, y) {
            Ok(z) => Ok(z.max(deck)),
            Err(_) if deck.is_finite() => Ok(deck),
            Err(why) => Err(why),
        }
    };
    let (mut steepest, mut lowest) = (0f32, f32::INFINITY);
    for (leg, way) in [(line.to_vec(), "out"), (line.iter().rev().copied().collect(), "home")] {
        for (k, pair) in leg.windows(2).enumerate() {
            let [x, y] = [pair[0][0], pair[0][1]];
            let [dx, dy] = [pair[1][0] - x, pair[1][1] - y];
            let length = dx.hypot(dy);
            let steps = (length * 2.).ceil() as usize;
            let mut last: Option<f32> = None;
            for n in 0..=steps {
                let t = n as f32 / steps as f32;
                let (x, y) = (x + t * dx, y + t * dy);
                let ground = support(x, y).map_err(|e| format!("causeway {way}: {e}"))?;
                for s in [-1.25, 1.25] {
                    let wheel = support(x - s * dy / length, y + s * dx / length)?;
                    if (wheel - ground).abs() > 0.45 {
                        return Err(format!("causeway {way}: uneven wheel tracks at {x},{y}"));
                    }
                }
                world.clear([x, y, ground], 1.5, 2.5).map_err(|e| format!("causeway {way}: {e}"))?;
                if k > 0 && k + 2 < leg.len() {
                    lowest = lowest.min(ground);
                    if ground <= SEA_LEVEL {
                        return Err(format!("causeway {way}: awash at {x},{y},{ground}"));
                    }
                }
                if let Some(old) = last {
                    let grade = ((ground - old) * steps as f32 / length).abs().atan().to_degrees();
                    if grade > 15. {
                        return Err(format!("causeway {way}: grade {grade:.1} at {x},{y}"));
                    }
                    steepest = steepest.max(grade);
                }
                last = Some(ground);
            }
        }
    }
    Ok((steepest, lowest))
}
