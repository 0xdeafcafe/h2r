//! Check the exact quantised heights and collision planes sent to the game.
//! The checks run while a place is still a proposal. A rejection leaves the
//! previous choice and its gate alone.

use super::{Patch, Place, Point};
use crate::director::site::Hull;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

struct World<'a> {
    cells: BTreeMap<[i32; 2], &'a Patch>,
    solids: Vec<&'a Hull>,
    gate: Vec<&'a Hull>,
}

// Conservative upright cylinder against the half-spaces of a convex hull.
fn intersects(h: &Hull, [x, y, z]: Point, radius: f32, height: f32) -> bool {
    h.planes
        .iter()
        .all(|&[a, b, c, d]| a * x + b * y + c * z + c.min(0.) * height <= d + radius * a.hypot(b))
}

impl World<'_> {
    fn z(&self, x: f32, y: f32) -> Result<f32, String> {
        let i = (x / 32.).floor() as i32;
        let j = (y / 32.).floor() as i32;
        let patch = self
            .cells
            .get(&[i, j])
            .or_else(|| self.cells.get(&[i - 1, j]))
            .ok_or_else(|| format!("no ground at {x},{y}"))?;
        let u = (x - (patch.at[0] * 32) as f32) * 2.;
        let v = (y - (patch.at[1] * 32) as f32) * 2.;
        if !(0.0..=64.).contains(&u) || !(0.0..=64.).contains(&v) {
            return Err(format!("route outside {} at {x},{y}", patch.id));
        }
        let a = (u as usize).min(63);
        let b = (v as usize).min(63);
        let row = |r| patch.z(a, r) + (patch.z(a + 1, r) - patch.z(a, r)) * (u - a as f32);
        Ok(row(b) + (row(b + 1) - row(b)) * (v - b as f32))
    }

    fn clear(&self, [x, y, z]: Point, radius: f32, height: f32) -> Result<(), String> {
        if self
            .solids
            .iter()
            .any(|h| intersects(h, [x, y, z + 0.12], radius, height))
        {
            return Err(format!("blocked route at {x},{y},{z}"));
        }
        Ok(())
    }

    fn path(&self, line: &[Point], drive: bool) -> Result<f32, String> {
        let mut steepest = 0f32;
        for pair in line.windows(2) {
            let [x, y, z] = pair[0];
            let [dx, dy, dz] = std::array::from_fn(|i| pair[1][i] - pair[0][i]);
            let length = dx.hypot(dy);
            let steps = (length * 2.).ceil() as usize;
            if steps == 0 {
                return Err("coincident route markers".into());
            }
            let mut last = None;
            for n in 0..=steps {
                let t = n as f32 / steps as f32;
                let (x, y, z) = (x + t * dx, y + t * dy, z + t * dz);
                let ground = self.z(x, y)?;
                let actual = if drive {
                    // Check the wheel tracks too. With a centreline alone
                    // a perfectly graded road could still hang over a drop.
                    for s in [-1.25, 1.25] {
                        let wheel = self.z(x - s * dy / length, y + s * dx / length)?;
                        if (wheel - ground).abs() > 0.45 {
                            return Err(format!("uneven wheel tracks at {x},{y}"));
                        }
                    }
                    self.clear([x, y, ground], 1.5, 2.5)?;
                    ground
                } else {
                    if ground > z + 0.1 {
                        return Err(format!("buried walking surface at {x},{y},{z}"));
                    }
                    if z - ground > 0.1
                        && !self
                            .solids
                            .iter()
                            .any(|h| intersects(h, [x, y, z - 0.06], 0., 0.12))
                    {
                        return Err(format!("no walking surface at {x},{y},{z}"));
                    }
                    self.clear([x, y, z], 0.55, 1.6)?;
                    z
                };
                if let Some(old) = last {
                    let difference: f32 = actual - old;
                    let grade = (difference.abs() * steps as f32 / length)
                        .atan()
                        .to_degrees();
                    if grade > 15. {
                        return Err(format!("route grade {grade:.1} at {x},{y}"));
                    }
                    steepest = steepest.max(grade);
                }
                last = Some(actual);
            }
        }
        Ok(steepest)
    }

    fn walk_both_ways(&self, line: &[Point], [out, back]: [&str; 2]) -> Result<f32, String> {
        let forward = self.path(line, false).map_err(|e| format!("{out}: {e}"))?;
        let reverse: Vec<_> = line.iter().rev().copied().collect();
        let backward = self
            .path(&reverse, false)
            .map_err(|e| format!("{back}: {e}"))?;
        Ok(forward.max(backward))
    }
}

// Stay on the dispatch side of the lane all the way back to the dismount.
// The two turns in stores put solid walls between the player and anyone
// coming up the front ramp. Coordinates mirror with the actual deck.
fn east_return(place: &Place) -> [Point; 10] {
    let [x, y, top] = place.deck;
    let [_, _, bed] = place.yard;
    let s = y.signum();
    let back = y + s * 7.5;
    [
        place.deck,
        [x + 10.75, y, top],
        [x + 10.75, back, top],
        [x + 9.5, back, top],
        [x - 7.5, back, bed],
        [x - 8.6, back, bed],
        [x - 8.6, y, bed],
        [x - 4.6, y, bed],
        [x - 4.6, s * 4.8, bed],
        place.yard,
    ]
}

pub(super) fn verify(place: &Place, alternative: &[Point]) -> Result<Value, String> {
    let mut world = World {
        cells: BTreeMap::new(),
        solids: Vec::new(),
        gate: Vec::new(),
    };
    let mut ids = BTreeSet::new();
    if place.patches.len() > 48 || place.instances.len() > 200 {
        return Err("place exceeds its reservation".into());
    }
    for p in &place.patches {
        if world.cells.insert(p.at, p).is_some()
            || !ids.insert(&p.id)
            || p.holes.iter().any(|&v| v != 0)
        {
            return Err(format!("duplicate or incomplete surface {}", p.id));
        }
    }
    let mut seams = 0;
    for (&[i, j], p) in &world.cells {
        for (other, across) in [([i + 1, j], true), ([i, j + 1], false)] {
            if let Some(q) = world.cells.get(&other) {
                for k in 0..=64 {
                    let (a, b) = if across {
                        (p.z(64, k), q.z(0, k))
                    } else {
                        (p.z(k, 64), q.z(k, 0))
                    };
                    if a != b {
                        return Err(format!("open seam between {} and {}", p.id, q.id));
                    }
                }
                seams += 1;
            }
        }
    }
    for i in &place.instances {
        if !ids.insert(&i.id) {
            return Err(format!("duplicate instance {}", i.id));
        }
        if i.hulls.is_empty() || i.hulls.len() > crate::director::site::MAX_HULLS {
            return Err(format!("invalid hull count on {}", i.id));
        }
        // A concave profile renders as a different shape from the
        // intersection of its planes. Catch it before it reaches the game.
        for h in &i.hulls {
            for &[a, b, c, d] in &h.planes {
                if !(0.999..=1.001).contains(&a.hypot(b).hypot(c))
                    || !d.is_finite()
                    || h.faces
                        .iter()
                        .flat_map(|f| &f.ring)
                        .any(|&[x, y, z]| a * x + b * y + c * z > d + 0.002)
                {
                    return Err(format!("invalid convex collision on {}", i.id));
                }
            }
        }
        if place.gate.contains(&i.id) {
            world.gate.extend(&i.hulls);
        } else {
            world.solids.extend(&i.hulls);
        }
    }
    let main = world.path(&place.waypoints, true)?;
    let alternate = world.path(alternative, true)?;
    if !place.gate.is_empty() {
        // Check both entrances to each gallery and the walk behind its
        // sill. A player behind that lip can stand to see across it.
        for s in [-1., 1.] {
            let x = place.exit[0] - 80.;
            let z = super::BED;
            world.path(
                &[
                    [x + 1.9, s * 6., z],
                    [x + 1.9, s * 10., z],
                    [x + 8.1, s * 10., z],
                    [x + 8.1, s * 6., z],
                ],
                false,
            )?;
            let covered = |eye: f32| {
                world
                    .solids
                    .iter()
                    .any(|h| intersects(h, [x + 3.5, s * 6.6, z + eye], 0., 0.))
            };
            if covered(0.6) || !covered(0.36) {
                return Err(format!("invalid gallery sightline at {x}"));
            }
        }
        let &[x, y, z] = place
            .waypoints
            .iter()
            .find(|p| p[0] == place.exit[0] - 12.)
            .ok_or("missing gate line")?;
        for n in -7..=7 {
            if !world
                .gate
                .iter()
                .any(|h| intersects(h, [x, y + n as f32, z + 0.5], 0., 0.))
            {
                return Err(format!("gap in approach gate at {x},{y}"));
            }
        }
    }
    let (escape, max_walk_grade_deg) = if place.arrivals.is_empty() {
        (None, None)
    } else {
        // The encounter can start before the gate opens. Include its
        // collision on foot, unlike the through-drive above.
        world.solids.extend_from_slice(&world.gate);
        let front = world.walk_both_ways(&place.to_deck, ["front ascent", "front descent"])?;
        let route = east_return(place);
        let east = world.walk_both_ways(&route, ["east descent", "east ascent"])?;
        for &[x, y, z] in &place.arrivals {
            world.clear([x, y, z], 1., 2.)?;
            for u in [-1., 0., 1.] {
                for v in [-1., 0., 1.] {
                    if (world.z(x + u, y + v)? - z).abs() > 0.05 {
                        return Err(format!("uneven arrival at {x},{y}"));
                    }
                }
            }
        }
        let [x, y, z] = place.entry;
        world.clear([x, y, z], 1., 2.)?;
        world.clear([x + 5., y, z], 2., 2.5)?;
        (Some(route), Some(front.max(east)))
    };
    Ok(json!({
        "seams": seams,
        "max_grade_deg": main.max(alternate),
        "max_walk_grade_deg": max_walk_grade_deg,
        "arrival_sites": place.arrivals.len(),
        "walking_markers": place.to_deck.len(),
        "east_return": escape,
        "exit_sealed": !world.gate.is_empty(),
    }))
}

/// Equality of the complete edge, including both shoulders, lets any
/// accepted variant in a slot precede any variant in the next.
fn edge(p: &Place, east: bool) -> Vec<u32> {
    let at = if east {
        (p.exit[0] / 32.) as i32 - 1
    } else {
        (p.entry[0] / 32.) as i32
    };
    let mut out = Vec::new();
    let mut patches = p
        .patches
        .iter()
        .filter(|cell| cell.at[0] == at)
        .collect::<Vec<_>>();
    patches.sort_by_key(|cell| cell.at[1]);
    for patch in patches {
        out.extend((0..65).map(|j| patch.z(if east { 64 } else { 0 }, j).to_bits()));
    }
    out
}

#[derive(Default)]
struct Slot {
    count: usize,
    patches: usize,
    instances: usize,
    hulls: usize,
    west: Vec<u32>,
    east: Vec<u32>,
}

impl Slot {
    fn record(&mut self, place: &Place, terminal: bool) -> Result<(), String> {
        if place.gate.is_empty() != terminal {
            return Err("incorrect gate for slot".into());
        }
        for (east, profile) in [(false, &mut self.west), (true, &mut self.east)] {
            if terminal && east {
                continue;
            }
            let sample = edge(place, east);
            if sample.len() != 6 * 65 {
                return Err("missing port samples".into());
            }
            if !profile.is_empty() && *profile != sample {
                return Err("a revision moved its port".into());
            }
            *profile = sample;
        }
        self.count += 1;
        self.patches = self.patches.max(place.patches.len());
        self.instances = self.instances.max(place.instances.len());
        self.hulls = self
            .hulls
            .max(place.instances.iter().map(|i| i.hulls.len()).sum());
        Ok(())
    }
}

fn sweep_slot(index: u32) -> Result<Slot, String> {
    use super::{Approach, Design, Exit, Kind, Layout, MAX_INDEX, Scale, Side};
    let mut slot = Slot::default();
    for kind in [Kind::Freight, Kind::Shore, Kind::Landing] {
        for side in [Side::North, Side::South] {
            for approach in [Approach::Split, Approach::Switchback] {
                for scale in [Scale::Compact, Scale::Wide] {
                    let mut layout = Layout::destination(
                        index,
                        Design {
                            kind,
                            side,
                            approach,
                            scale,
                            exit: Exit::Tunnel,
                        },
                    );
                    // Exit style controls the overhead kit alone. Both
                    // assemblies still go through the full route checks.
                    let terrain = layout
                        .ground()
                        .map_err(|e| format!("slot {index} {:?}: {e}", layout.design))?;
                    for exit in [Exit::Tunnel, Exit::Pass] {
                        layout.design.exit = exit;
                        layout
                            .with_ground(terrain.clone())
                            .and_then(|p| slot.record(&p, index == MAX_INDEX))
                            .map_err(|e| format!("slot {index} {:?}: {e}", layout.design))?;
                    }
                }
            }
        }
    }
    Ok(slot)
}

/// The slow, explicitly requested offline check. One worker per destination
/// bounds both concurrency and memory. Each retains only two edge profiles.
pub(in crate::director::live) fn sweep(opening: &Place) -> Result<Value, String> {
    use super::MAX_INDEX;
    let slots = std::thread::scope(|scope| {
        let jobs = (1..=MAX_INDEX)
            .map(|i| scope.spawn(move || sweep_slot(i)))
            .collect::<Vec<_>>();
        jobs.into_iter()
            .map(|job| job.join().map_err(|_| "geometry worker failed")?)
            .collect::<Result<Vec<_>, String>>()
    })?;
    let mut previous = edge(opening, true);
    let mut patches = opening.patches.len();
    let mut instances = opening.instances.len();
    let mut hulls: usize = opening.instances.iter().map(|i| i.hulls.len()).sum();
    for (i, s) in slots.iter().enumerate() {
        if previous != s.west {
            return Err(format!("open seam before destination {}", i + 1));
        }
        previous = s.east.clone();
        patches += s.patches;
        instances += s.instances;
        hulls += s.hulls;
    }
    if patches > 256 || instances > 1024 {
        return Err(format!(
            "route capacity exceeded: {patches} patches, {instances} instances"
        ));
    }
    Ok(
        json!({"sweep":{"slots":slots.len(),"designs":slots[0].count,
        "checked":slots.iter().map(|s|s.count).sum::<usize>(),
        "max_patches":patches,"max_instances":instances,"max_hulls":hulls,"joins":slots.len()}}),
    )
}

#[cfg(test)]
mod tests {
    use super::super::{Design, MAX_INDEX, Scale, Side, build, canyon};
    use super::*;

    #[test]
    fn canyon_reports_only_a_driving_grade() {
        let place = canyon().unwrap();
        let checks = &place.report["checks"];
        assert!(checks["max_grade_deg"].as_f64().unwrap() > 0.);
        assert_eq!(checks.get("max_walk_grade_deg"), Some(&Value::Null));
    }

    #[test]
    fn east_door_loops_through_stores_without_the_front_ramp_or_an_open_gate() {
        for (index, side, scale) in [
            (1, Side::North, Scale::Compact),
            (MAX_INDEX, Side::South, Scale::Wide),
        ] {
            let mut place = build(
                index,
                &Design {
                    side,
                    scale,
                    ..Default::default()
                },
            )
            .unwrap();
            let alt: Vec<Point> =
                serde_json::from_value(place.report["alternative"].clone()).unwrap();
            let route = east_return(&place);
            let checks = &place.report["checks"];
            assert_eq!(checks["east_return"], json!(route));
            let walk = checks["max_walk_grade_deg"].as_f64().unwrap();
            assert!((walk - (3.5_f64 / 17.).atan().to_degrees()).abs() < 0.001);
            assert_eq!(checks["max_grade_deg"].as_f64(), Some(0.));
            assert_eq!(route.first(), Some(&place.deck));
            assert_eq!(route.last(), Some(&place.yard));
            assert!(route[1][0] > place.deck[0] + 6.);
            assert!(route.iter().all(|p| p[0] >= place.yard[0]));
            assert_eq!(route[4][2], place.yard[2]);

            // Probe the crest more finely than path's half-unit spacing.
            // A separate wedge can catch the cylinder on the flat side.
            let [x, y, top] = route[3];
            for step in -12..=12 {
                let dx = step as f32 * 0.05;
                let z = top + dx.min(0.) * (top - route[4][2]) / (x - route[4][0]);
                let point = [x + dx, y, z + 0.12];
                for item in &place.instances {
                    assert!(
                        !item.hulls.iter().any(|h| intersects(h, point, 0.55, 1.6)),
                        "{} blocks crest at {point:?}",
                        item.id
                    );
                }
            }

            // A missing flight must fail publication even though the main
            // walk and both drives are still intact.
            place.instances.retain(|i| !i.id.contains(".return:"));
            let error = verify(&place, &alt).unwrap_err();
            assert!(
                error.contains("east descent: no walking surface"),
                "{error}"
            );
        }
    }
}
