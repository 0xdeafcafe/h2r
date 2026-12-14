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
                    if (ground - z).abs() > 0.1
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
        if place.gate.contains(&i.id) {
            world.gate.extend(&i.hulls);
        } else {
            world.solids.extend(&i.hulls);
        }
    }
    let main = world.path(&place.waypoints, true)?;
    let alternate = world.path(alternative, true)?;
    if !place.gate.is_empty() {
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
    if !place.arrivals.is_empty() {
        world.path(&place.to_deck, false)?;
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
    }
    Ok(
        json!({"seams":seams,"max_grade_deg":main.max(alternate),"arrival_sites":place.arrivals.len(),
        "walking_markers":place.to_deck.len(),"exit_sealed":!world.gate.is_empty()}),
    )
}
