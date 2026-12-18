//! Offline native pathfinding for the straight approach, front ramp and
//! dispatch. The last four markers select the strip to inspect. They cannot
//! supply a missing floor. Local surface numbers never enter a live cast.

use super::{Place, Point};
use crate::director::terrain::{CELLS, SIZE};
use pathfind::{corridor, incursion};
use scenario_edit::nav_view::LevelPathfinding;
use serde_json::{Value, json};

const RADIUS: f32 = 0.55;
const HALF_WIDTH: f32 = 0.6;
pub(super) const LIFT: f32 = 0.12;
const EPS: f32 = 0.002;

type Quad = [Point; 4];

fn strip([x, y, z]: Point, [end, _, top]: Point) -> Quad {
    [
        [x, y - HALF_WIDTH, z],
        [end, y - HALF_WIDTH, top],
        [end, y + HALF_WIDTH, top],
        [x, y + HALF_WIDTH, z],
    ]
}

// For a convex solid, four corners on one upward plane and inside every
// half-space prove support for the whole quad, including between samples.
fn support(place: &Place, q: &Quad) -> Result<Value, String> {
    for item in &place.instances {
        for (hull, h) in item.hulls.iter().enumerate() {
            if let Some(plane) = h.planes.iter().position(|&[a, b, c, d]| {
                c > 0.
                    && q.iter()
                        .all(|&[x, y, z]| (a * x + b * y + c * z - d).abs() <= EPS)
            }) && h
                .planes
                .iter()
                .all(|&[a, b, c, d]| q.iter().all(|&[x, y, z]| a * x + b * y + c * z <= d + EPS))
            {
                return Ok(json!({"instance":item.id,"hull":hull,"plane":plane}));
            }
        }
    }
    Err(format!("missing support from {:?} to {:?}", q[0], q[1]))
}

// Resolve shallow paint, plates and the stores slab at the actual point.
// Never snap a downstairs point up to dispatch or down through the slab.
fn floor(place: &Place, [x, y, z]: Point) -> Point {
    let mut top = z;
    for h in place.instances.iter().flat_map(|i| &i.hulls) {
        for &[a, b, c, d] in &h.planes {
            if c < 0.7 {
                continue;
            }
            let hit = (d - a * x - b * y) / c;
            if hit > top
                && hit < z + LIFT
                && h.planes
                    .iter()
                    .all(|&[u, v, w, k]| u * x + v * y + w * hit <= k + EPS)
            {
                top = hit;
            }
        }
    }
    [x, y, top]
}

// The pilot's apron is level beneath this entire flight. Require every
// touched half-unit cell, including both copies of a shared patch edge.
// Thus neither triangle diagonal can hide a pit or pierce the ramp.
fn foundation(place: &Place, [x, y, z]: Point, end: f32) -> Result<(), String> {
    let step = SIZE / CELLS as f32;
    for i in (x / step).floor() as i32..(end / step).ceil() as i32 {
        for j in ((y - HALF_WIDTH) / step).floor() as i32..((y + HALF_WIDTH) / step).ceil() as i32 {
            let [cx, cy] = [i, j].map(|v| v.div_euclid(CELLS as i32));
            let patch = place
                .patches
                .iter()
                .find(|p| p.at == [cx, cy])
                .ok_or_else(|| format!("missing patch at {cx},{cy}"))?;
            let [u, v] = [i, j].map(|n| n.rem_euclid(CELLS as i32) as usize);
            let k = v * CELLS + u;
            if patch.holes[k / 8] & (1 << (k % 8)) != 0
                || [
                    patch.z(u, v),
                    patch.z(u + 1, v),
                    patch.z(u, v + 1),
                    patch.z(u + 1, v + 1),
                ] != [z; 4]
            {
                return Err(format!("broken foundation in {} at {u},{v}", patch.id));
            }
        }
    }
    Ok(())
}

pub(super) fn verify(place: &Place) -> Result<Value, String> {
    let [.., turn, toe, crest, deck] = place.to_deck.as_slice() else {
        return Err("missing front ramp markers".into());
    };
    let [x, y, z] = *turn;
    let seam = [((x / SIZE).floor() + 1.) * SIZE, y, z];
    let end = [deck[0] + 1., y, deck[2]];
    if !(x < seam[0]
        && seam[0] < toe[0]
        && toe[0] < crest[0]
        && crest[0] < deck[0]
        && toe[1] == y
        && crest[1] == y
        && deck[1] == y
        && toe[2] == z
        && crest[2] > z
        && crest[2] == deck[2]
        && *deck == place.deck)
    {
        return Err("expected a level patch join, uphill ramp and dispatch landing".into());
    }
    foundation(place, *turn, deck[0] + 6.)?;
    let start = floor(place, [(x + seam[0]) * 0.5, y, z]);
    let goal = floor(place, *deck);
    let below = floor(place, [deck[0], y, z]);
    let low = [below[0] - 5.5, y, below[2]];
    let high = [below[0] + 6., y, below[2]];
    let quads = [
        strip(*turn, seam),
        strip(seam, *toe),
        strip(*toe, *crest),
        strip(*crest, end),
        strip(low, high),
    ];
    let patch = |p: Point| [p[0], p[1]].map(|v| (v / SIZE).floor() as i32);
    let sources = [
        json!({"patch":patch(*turn)}),
        json!({"patch":patch(seam)}),
        support(place, &quads[2])?,
        support(place, &quads[3])?,
        support(place, &quads[4])?,
    ];
    // At equal heights the live cast can hit either surface. Only the
    // deck owns the landing, even where a return walk starts on it.
    if place.route.is_some() {
        let [x, y, z] = *deck;
        for item in &place.instances {
            if item.id.ends_with(".walk:1") {
                continue;
            }
            if item.hulls.iter().any(|h| {
                h.planes.iter().all(|&[a, b, c, d]| a * x + b * y + c * z <= d + EPS)
                    && h.planes.iter().any(|&[a, b, c, d]| c > 0.7 && (a * x + b * y + c * z - d).abs() <= EPS)
            }) {
                return Err(format!("{} overlaps the native landing at {deck:?}", item.id));
            }
        }
    }
    for (from, to) in [(*turn, *toe), (*toe, *crest), (*crest, end), (low, high)] {
        if let Some(item) = place.instances.iter().find(|i| {
            i.hulls
                .iter()
                .any(|h| incursion::blocks_walk(&h.planes, from, to))
        }) {
            return Err(format!(
                "{} blocks native corridor from {from:?} to {to:?}",
                item.id
            ));
        }
    }

    // A changed layout must never select an unrelated packed flight.
    let (turn_x, _, _) = incursion::profile(y as i32).ok_or("unknown flight profile")?;
    let index = (1..=4u8)
        .find(|&i| x == 224. + turn_x + 256. * f32::from(i - 1))
        .ok_or("unknown destination flight")?;
    let expected = pathfind::incursion::quads(index, y as i32)?;
    if quads
        .iter()
        .flatten()
        .flatten()
        .zip(expected.iter().flatten().flatten())
        .any(|(a, b)| !a.is_finite() || (a - b).abs() > EPS)
    {
        return Err("solved flight differs from the Incursion starter".into());
    }
    let pf = corridor::from_quads(&quads)?;
    let out = corridor::walk(&pf, &[0, 1, 2, 3], 2. * RADIUS)?;
    let back = corridor::walk(&pf, &[3, 2, 1, 0], 2. * RADIUS)?;
    // Cross-check the surface refs with the same 3D lookup used for
    // Studio encounter placement, including both floors at identical XY.
    let mut level = LevelPathfinding::default();
    level.add(0, map::TagId::NULL, Some(&pf));
    let islands = level.islands();
    let bind = |s, p: Point| {
        let hit = level
            .locate(p, Some(0))
            .filter(|h| h.floor && h.distance <= LIFT)
            .ok_or_else(|| format!("no floor sector at {p:?}"))?;
        if pf.sector_for_surface(s, p[0], p[1]) != Some(hit.sector as u32) {
            return Err(format!("wrong sector for surface {s} at {p:?}"));
        }
        Ok(hit)
    };
    let launch = bind(0, start)?;
    let dispatch = bind(3, goal)?;
    let stores = bind(4, below)?;
    let [crew, defender] = incursion::posts(&quads).map(|p| floor(place, p));
    bind(2, crew)?;
    let mut defense = Vec::new();
    for (i, post) in incursion::checked_posts(defender) {
        let at = floor(place, post);
        let surface = incursion::defender_surface(i);
        bind(surface, at)?;
        defense.push(json!({"surface":surface, "at":at}));
        let from = if surface == 4 { below } else { crew };
        if let Some(item) = place.instances.iter().find(|i| {
            i.hulls
                .iter()
                .any(|h| incursion::obscures_posts(&h.planes, [from, at]))
        }) {
            return Err(format!("{} obscures native posts", item.id));
        }
    }
    if islands[launch.index] != islands[dispatch.index]
        || islands[dispatch.index] == islands[stores.index]
    {
        return Err("incorrect landing connectivity".into());
    }
    Ok(json!({
        "scope":"offline","walk":{"index":index,"y":y as i32}, "seam_x":seam[0], "start":start, "deck":goal, "below":below,
        "crew":crew,"defender":defender,"defense":defense,"eye_height":incursion::EYE_HEIGHT,
        "sectors":pf.sectors.len(),"links":pf.links.len(),"surfaces":sources,
        "outbound":out, "return":back, "below_sector":stores.sector
    }))
}
