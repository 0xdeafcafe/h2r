//! Build the complete route offline. All bordering cells use the same
//! quantised edge before any part of the route reaches a game.
use super::{
    crossing,
    layout::{self, Connector, Place},
};
use crate::director::{
    site::{self, Instance},
    terrain::{self, Feature, Ground, Patch},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Region {
    pub patches: Vec<Patch>,
    pub instances: Vec<Instance>,
    pub gate: Vec<String>,
}
pub(super) struct Road {
    pub regions: Vec<Region>,
    pub chicane: Vec<String>,
    pub report: Value,
}

// Keep a continuous grade through forks and across the flat station yards.
// The first seven units lie just beneath the start pad.
fn grade(x: f32) -> f32 {
    let profile = [
        (0., -0.06),
        (7., -0.06),
        (54., 5.4),
        (62., 5.4),
        (200., 7.),
        (376., 7.),
        (416., 5.),
        (512., 4.),
        (768., 4.),
        (992., 9.),
        (1088., 8.),
        (1250., 2.2),
        (1280., 2.2),
    ];
    for w in profile.windows(2) {
        let [(a, z), (b, h)] = [w[0], w[1]];
        if x <= b {
            return z + (h - z) * (x - a) / (b - a);
        }
    }
    2.2
}
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn distance([x, y]: [f32; 2], [a, b]: [f32; 2], [c, d]: [f32; 2]) -> f32 {
    let (u, v) = (c - a, d - b);
    let t = (((x - a) * u + (y - b) * v) / (u * u + v * v).max(0.001)).clamp(0., 1.);
    (x - a - t * u).hypot(y - b - t * v)
}
fn resample(p: &mut Patch, mut f: impl FnMut(f32, f32, f32) -> f32) -> Result<(), String> {
    let mut samples = Vec::with_capacity(65 * 65);
    for r in 0..65 {
        for c in 0..65 {
            let z = f(
                (p.at[0] * 32) as f32 + c as f32 * 0.5,
                (p.at[1] * 32) as f32 + r as f32 * 0.5,
                p.z(c, r),
            );
            if !z.is_finite() {
                return Err(format!("{}: non-finite road height", p.id));
            }
            samples.push((z * 512.).round() as i32);
        }
    }
    p.z0 = *samples.iter().min().unwrap();
    for (q, z) in p.heights.iter_mut().zip(samples) {
        *q = (z - p.z0)
            .try_into()
            .map_err(|_| format!("{}: height range exceeds patch", p.id))?;
    }
    Ok(())
}

fn place(p: &Place) -> Result<Region, String> {
    let mut spec = p.stamp.terrain.clone();
    if p.id == "canyon" {
        spec.features.push(Feature::Road {
            points: vec![[32., -7.], [54., -12.], [62., -12.]],
            width: 5.,
            shoulder: 3.,
            grade_deg: 9.,
            z: Some([grade(32.), 5.4]),
        });
    }
    let mut patches = terrain::build(&spec, &format!("falls.{}", p.id), None)?.patches;
    let mut segments = vec![];
    for feature in &spec.features {
        if let Feature::Road { points, .. } = feature {
            segments.extend(points.windows(2).map(|pair| (pair[0], pair[1])));
        }
    }
    let [nx, ny] = p.size.map(|s| s as usize * 32 + 1);
    let mut ground = Ground {
        at: p.cell.map(|c| (c * 32) as f32),
        size: [nx, ny],
        step: 1.,
        z: vec![None; nx * ny],
    };
    for patch in &mut patches {
        resample(patch, |x, y, h| {
            let d = segments
                .iter()
                .map(|&(a, b)| distance([x, y], a, b))
                .fold(f32::INFINITY, f32::min);
            // Climb on the northern lines, with a level deck at the pylon.
            // The forks meet at the same height before they diverge in y.
            let rise = match p.id.as_str() {
                "canyon" => {
                    ((x - 67.).min(204. - x) * 0.085).clamp(0., 4.) * smooth((y + 18.) / 21.)
                }
                "island" => {
                    ((x - 558.).min(709. - x) * 0.155).clamp(0., 6.4) * smooth((y + 20.) / 22.)
                }
                _ => 0.,
            };
            let z = grade(x) + rise;
            z + (h - z) * smooth((d - 3.5) / 5.)
        })?;
        let x = (patch.at[0] - p.cell[0]) as usize * 32;
        let y = (patch.at[1] - p.cell[1]) as usize * 32;
        for j in 0..=32 {
            for i in 0..=32 {
                ground.z[(y + j) * nx + x + i] = Some(patch.z(2 * i, 2 * j));
            }
        }
    }
    let mut instances = Vec::new();
    for (id, spec) in &p.stamp.sites {
        let prefix = format!("falls.{}.{}", p.id, id);
        instances.extend(
            site::build(spec, &prefix, Some(&ground))
                .map_err(|e| format!("{prefix}: {e}"))?
                .instances,
        );
    }
    Ok(Region {
        patches,
        instances,
        gate: vec![],
    })
}

// Interpolate the whole border including both shoulders, then pin the
// centreline. Keep the end columns bit identical to the adjoining places.
fn join(
    from: Option<&Region>,
    to: &Region,
    link: Option<&Connector>,
) -> Result<Vec<Patch>, String> {
    let (a, b) = link.map_or((0, 1), |e| {
        ((e.from[0] / 32.) as i32, (e.to[0] / 32.) as i32)
    });
    let center =
        |x: f32| link.map_or_else(|| -7. * smooth((x - 6.) / 26.), |e| crossing::center(e, x));
    let mut patches = vec![];
    for j in -1..=0 {
        let edge = |region: &Region, i: i32| {
            region
                .patches
                .iter()
                .position(|p| p.at == [i, j])
                .ok_or_else(|| format!("missing edge {i},{j}"))
        };
        let left = from
            .map(|r| edge(r, a - 1).map(|k| &r.patches[k]))
            .transpose()?;
        let right = &to.patches[edge(to, b)?];
        for i in a..b {
            let mut patch = Patch {
                id: format!("falls.link.{i}.{j}"),
                at: [i, j],
                z0: 0,
                heights: vec![0; 4225],
                holes: vec![0; 512],
                materials: vec![
                    "starter/human_floor".into(),
                    "starter/human_concrete".into(),
                ],
                weights: vec![0; 16384],
            };
            resample(&mut patch, |x, y, _| {
                let r = ((y - (j * 32) as f32) * 2.) as usize;
                let l = left.map_or(grade(0.), |p| p.z(64, r));
                let h = right.z(0, r);
                let dx = x - (32 * a) as f32;
                let len = (32 * (b - a)) as f32;
                if dx == 0. || (from.is_none() && x <= 7.) {
                    return l;
                }
                if dx == len {
                    return h;
                }
                let side = l + (h - l) * smooth(dx / len);
                let bed = grade(x);
                let blend = smooth((dx.min(len - dx)) / 5.)
                    * (1. - smooth(((y - center(x)).abs() - 4.) / 5.));
                side + (bed - side) * blend
            })?;
            for (k, weights) in patch.weights.chunks_exact_mut(4).enumerate() {
                let x = (32 * i) as f32 + (k % 64) as f32 * 0.5 + 0.25;
                let y = (32 * j) as f32 + (k / 64) as f32 * 0.5 + 0.25;
                weights[usize::from((y - center(x)).abs() < 2.5)] = 255;
            }
            patches.push(patch);
        }
    }
    Ok(patches)
}
fn seams(regions: &[Region]) -> Result<usize, String> {
    let mut cells = BTreeMap::new();
    for p in regions.iter().flat_map(|r| &r.patches) {
        if cells.insert(p.at, p).is_some() {
            return Err(format!("overlapping patch {}", p.id));
        }
    }
    let mut seams = 0;
    for (&[i, j], p) in &cells {
        for (di, dj) in [(1, 0), (0, 1)] {
            let Some(q) = cells.get(&[i + di, j + dj]) else {
                continue;
            };
            for k in 0..=64 {
                let (a, b) = if di == 1 {
                    (p.z(64, k), q.z(0, k))
                } else {
                    (p.z(k, 64), q.z(k, 0))
                };
                if a != b {
                    return Err(format!("{} to {} sample {k}: {a} vs {b}", p.id, q.id));
                }
            }
            seams += 1;
        }
    }
    Ok(seams)
}

// Low-road reference line used by the driving check. Crossing samples
// come from the same curve that sets tunnel walls and pavement.
fn waypoints(places: &[Place]) -> Vec<[f32; 2]> {
    let mut points = vec![];
    for (n, p) in places.iter().enumerate() {
        let line: &[[f32; 2]] = match n {
            0 => &[
                [2., 0.],
                [7., 0.],
                [20., -4.],
                [32., -7.],
                [54., -12.],
                [62., -12.],
                [88., -36.],
                [128., -44.],
                [168., -38.],
                [192., -24.],
                [204., -8.],
                [212., -8.],
                [224., -8.],
            ],
            1 => &[
                [260., 0.],
                [270., -2.],
                [282., 2.],
                [296., 0.],
                [312., 0.],
                [336., -8.],
                [376., -4.],
                [416., 0.],
            ],
            2 => &[
                [553., 0.],
                [588., -36.],
                [626., -52.],
                [638., -52.],
                [680., -40.],
                [712., -4.],
                [736., -4.],
            ],
            3 => &[
                [788., -14.],
                [812., -40.],
                [880., -48.],
                [948., -40.],
                [972., -14.],
                [992., -12.],
            ],
            _ => &[
                [1124., 0.],
                [1152., -24.],
                [1188., -36.],
                [1220., -26.],
                [1238., -8.],
                [1250., 0.],
                [1262., -4.],
            ],
        };
        points.extend_from_slice(line);
        if let Some(e) = &p.exit {
            for x in ((e.from[0] as i32 + 4)..=e.to[0] as i32).step_by(4) {
                points.push([x as f32, crossing::center(e, x as f32)]);
            }
        }
    }
    points
}

/// Sample the low road at most half a unit apart. Use the same patch
/// coordinates on either side of zero, including negative y.
fn survey(regions: &[Region], line: &[[f32; 2]]) -> Result<Value, String> {
    // The camps are scenery beside the low road. Unlike the chicane and
    // pass, no roof or barricade should narrow the lane.
    let camp = regions
        .iter()
        .flat_map(|r| &r.instances)
        .filter(|i| {
            i.id.starts_with("falls.island.camp:") || i.id.starts_with("falls.forest.last_line:")
        })
        .flat_map(|i| &i.hulls)
        .map(|h| {
            let mut lo = [f32::INFINITY; 2];
            let mut hi = [f32::NEG_INFINITY; 2];
            for v in h.faces.iter().flat_map(|f| &f.ring) {
                for k in 0..2 {
                    lo[k] = lo[k].min(v[k]);
                    hi[k] = hi[k].max(v[k]);
                }
            }
            (lo, hi)
        })
        .collect::<Vec<_>>();
    if camp.is_empty() {
        return Err("missing roadside camps".into());
    }
    let mut clearance = f32::INFINITY;
    let cells = regions
        .iter()
        .flat_map(|r| &r.patches)
        .map(|p| (p.at, p))
        .collect::<BTreeMap<_, _>>();
    let height = |x: f32, y: f32| -> Result<f32, String> {
        let key = [x, y].map(|v| (v / 32.).floor() as i32);
        let p = cells
            .get(&key)
            .ok_or_else(|| format!("road leaves the ground at {x}, {y}"))?;
        let [u, v] = [x, y].map(|v| v.rem_euclid(32.) * 2.);
        let (i, j) = ((u as usize).min(63), (v as usize).min(63));
        let k = j * 64 + i;
        if p.holes[k / 8] & (1 << (k % 8)) != 0 {
            return Err(format!("hole in road at {x}, {y}"));
        }
        let row = |r| p.z(i, r) + (u - i as f32) * (p.z(i + 1, r) - p.z(i, r));
        Ok(row(j) + (v - j as f32) * (row(j + 1) - row(j)))
    };
    let mut length = 0.;
    let mut steepest = 0_f32;
    let mut at = [0., 0.];
    for pair in line.windows(2) {
        let [a, b] = pair[0];
        let [c, d] = pair[1];
        let dist = (c - a).hypot(d - b);
        length += dist;
        let n = (dist * 2.).ceil() as usize;
        let mut z = height(a, b)?;
        for step in 1..=n {
            let t = step as f32 / n as f32;
            let (x, y) = (a + (c - a) * t, b + (d - b) * t);
            let next = height(x, y)?;
            for &(lo, hi) in &camp {
                let d = (x - x.clamp(lo[0], hi[0])).hypot(y - y.clamp(lo[1], hi[1]));
                clearance = clearance.min(d);
            }
            let slope = ((next - z).abs() * n as f32 / dist).atan().to_degrees();
            if slope > steepest {
                steepest = slope;
                at = [x, y];
            }
            z = next;
        }
    }
    // Half the sample spacing covers the worst case between samples.
    if clearance < 4.25 {
        return Err(format!(
            "camp narrows the low road to {clearance:.2} wu from centre"
        ));
    }
    Ok(json!({"length_wu":length,"steepest_deg":steepest,"at":at,"camp_clearance_wu":clearance}))
}

pub(super) fn build() -> Result<Road, String> {
    let places = layout::load()?;
    let mut regions = places.iter().map(place).collect::<Result<Vec<_>, _>>()?;
    let approach = join(None, &regions[0], None)?;
    regions[0].patches.extend(approach);
    for (n, p) in places.iter().enumerate() {
        if let Some(e) = &p.exit {
            let links = join(Some(&regions[n]), &regions[n + 1], Some(e))?;
            let (walls, gate) = crossing::build(n, e)?;
            let r = &mut regions[n];
            r.patches.extend(links);
            r.instances.extend(walls);
            r.gate = gate.iter().map(|i| i.id.clone()).collect();
            r.instances.extend(gate);
        }
    }
    let barriers = crossing::chicane()?;
    let chicane = barriers.iter().map(|i| i.id.clone()).collect();
    regions[1].instances.extend(barriers);
    let seams = seams(&regions)?;
    let patches: usize = regions.iter().map(|r| r.patches.len()).sum();
    let instances: usize = regions.iter().map(|r| r.instances.len()).sum();
    if patches > 256 || instances > 1024 {
        return Err(format!(
            "route exceeds game capacity: {patches} patches, {instances} instances"
        ));
    }
    let info=places.iter().zip(&regions).map(|(p,r)|json!({
        "id":p.id,"patches":r.patches.len(),"instances":r.instances.len(),"order":p.order,
        "encounters":p.encounters,"exit":p.exit.as_ref().map(|e|json!({"id":e.id,"kind":e.kind,"length_wu":e.length_wu,"from":e.from,"to":e.to}))
    })).collect::<Vec<_>>();
    let waypoints = waypoints(&places);
    let survey = survey(&regions, &waypoints)?;
    let report = json!({"places":info,"patches":patches,"instances":instances,"seams":seams,"waypoints":waypoints,"low_road":survey});
    Ok(Road {
        regions,
        chicane,
        report,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn five_places_join_the_pad_with_closed_gates() {
        let mut road = build().unwrap();
        assert!(
            road.report["low_road"]["camp_clearance_wu"]
                .as_f64()
                .unwrap()
                > 4.25
        );
        assert!(road.report["low_road"]["steepest_deg"].as_f64().unwrap() < 11.);
        assert_eq!(road.report["patches"], 155);
        assert_eq!(road.regions.len(), 5);
        assert!(road.regions[..4].iter().all(|r| !r.gate.is_empty()));
        assert!(road.regions[4].gate.is_empty());
        let ids = road
            .regions
            .iter()
            .flat_map(|r| &r.instances)
            .map(|i| &i.id)
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(
            ids.len(),
            road.report["instances"].as_u64().unwrap() as usize
        );
        // Recreate the camp at the bend, where a car tracking wide can
        // catch the shelter wall even though the centreline is clear.
        for vertex in road.regions[2]
            .instances
            .iter_mut()
            .filter(|i| i.id.starts_with("falls.island.camp:"))
            .flat_map(|i| &mut i.hulls)
            .flat_map(|h| &mut h.faces)
            .flat_map(|f| &mut f.ring)
        {
            vertex[1] -= 11.;
        }
        let line: Vec<[f32; 2]> = serde_json::from_value(road.report["waypoints"].clone()).unwrap();
        assert!(
            survey(&road.regions, &line)
                .unwrap_err()
                .contains("camp narrows")
        );
        let p = road.regions[0]
            .patches
            .iter_mut()
            .find(|p| p.at == [0, 0])
            .unwrap();
        assert!(p.z(4, 0) < 0.);
        p.heights[64] += 1;
        assert!(seams(&road.regions).is_err());
    }
}
