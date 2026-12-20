//! Check the exact quantised heights and collision planes sent to the game.
//! The checks run while a place is still a proposal. A rejection leaves the
//! previous choice and its gate alone.

use super::{Patch, Place, Point, WEB_OFFSETS, neural};
use crate::director::site::Hull;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub mod footing;
mod interior;
mod sea;
mod valley;
pub use valley::survey;

const INSTANCE_LIMIT: usize = 200;

struct World<'a> {
    cells: BTreeMap<[i32; 2], &'a Patch>,
    solids: Vec<&'a Hull>,
    gate: Vec<&'a Hull>,
}

// Conservative upright cylinder against the half-spaces of a convex hull.
fn intersects(h: &Hull, p: Point, radius: f32, height: f32) -> bool {
    pathfind::incursion::intersects(&h.planes, p, p, 0., height, radius)
}

impl World<'_> {
    /// Whether the ground rises over the sight line between two standing
    /// eye proxies ([`pathfind::incursion::EYE_HEIGHT`] over each point),
    /// sampled every half unit between them.
    fn ground_obscures(&self, from: Point, to: Point) -> bool {
        let eye = pathfind::incursion::EYE_HEIGHT;
        let n = ((to[0] - from[0]).hypot(to[1] - from[1]) / 0.5).ceil() as usize;
        (1..n).any(|i| {
            let t = i as f32 / n as f32;
            let line = from[2] + (to[2] - from[2]) * t + eye;
            self.z(from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t).is_ok_and(|z| z > line)
        })
    }

    fn z(&self, x: f32, y: f32) -> Result<f32, String> {
        let i = (x / 32.).floor() as i32;
        let j = (y / 32.).floor() as i32;
        let patch = self
            .cells
            .get(&[i, j])
            .or_else(|| self.cells.get(&[i - 1, j]))
            .or_else(|| self.cells.get(&[i, j - 1]))
            .or_else(|| self.cells.get(&[i - 1, j - 1]))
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

    fn footing(&self, [x, y, z]: Point, ground: f32) -> Result<(), String> {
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
        self.clear([x, y, z], 0.55, 1.6)
    }

    fn path(&self, line: &[Point], drive: bool) -> Result<f32, String> {
        self.traverse(line, drive, &[])
    }

    fn traverse(&self, line: &[Point], drive: bool, spans: &[&Hull]) -> Result<f32, String> {
        let support = |x, y| -> Result<f32, String> {
            let z = self.z(x, y)?;
            // A bridge carries both wheels across empty space. Require a
            // real deck plane here, independent of the sampled river bed.
            if z < super::BED && spans.iter().any(|h| intersects(h, [x, y, super::BED - 0.01], 0., 0.01)) {
                return Ok(super::BED);
            }
            Ok(z)
        };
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
                let ground = support(x, y)?;
                let actual = if drive {
                    // Check the wheel tracks too. With a centreline alone
                    // a perfectly graded road could still hang over a drop.
                    for s in [-1.25, 1.25] {
                        let wheel = support(x - s * dy / length, y + s * dx / length)?;
                        if (wheel - ground).abs() > 0.45 {
                            return Err(format!("uneven wheel tracks at {x},{y}"));
                        }
                    }
                    self.clear([x, y, ground], 1.5, 2.5)?;
                    ground
                } else {
                    self.footing([x, y, z], ground)?;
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

    fn environment_walk(&self, line: &[Point], labels: [&str; 2]) -> Result<f32, String> {
        let grade = self.walk_both_ways(line, labels)?;
        for pair in line.windows(2) {
            if self
                .solids
                .iter()
                .any(|h| pathfind::incursion::blocks_walk(&h.planes, pair[0], pair[1]))
            {
                return Err(format!("blocked environment walk {pair:?}"));
            }
        }
        Ok(grade)
    }

    // Clip the whole segment against each expanded solid. A thin rib or a
    // lamp between two probes must still block the passage. Enclose the
    // full rise between adjoining terrain rows in the vertical interval.
    fn sweep_clear(&self, from: Point, to: Point, radius: f32, height: f32) -> Result<(), String> {
        let bottom = from[2].min(to[2]) + 0.12;
        let top = from[2].max(to[2]) + 0.12 + height;
        for hull in &self.solids {
            let (mut enter, mut leave) = (0f32, 1f32);
            let hit = hull.planes.iter().all(|&[a, b, c, d]| {
                let z = if c < 0. { top } else { bottom };
                let start = a * from[0] + b * from[1] + c * z - d - radius * a.hypot(b);
                let delta = a * (to[0] - from[0]) + b * (to[1] - from[1]);
                if delta < 0. {
                    enter = enter.max(-start / delta);
                } else if delta > 0. {
                    leave = leave.min(-start / delta);
                } else {
                    return start <= 0.;
                }
                enter <= leave
            });
            if hit {
                return Err(format!("blocked route between {from:?} and {to:?}"));
            }
        }
        Ok(())
    }

    fn fork(
        &self,
        place: &Place,
        alternative: &[Point],
        linked: bool,
    ) -> Result<Option<Value>, String> {
        let x = place.entry[0] - 8. + super::ground::CROSSING;
        let join = *alternative.last().ok_or("missing fork join")?;
        let landing = |line: &[Point]| -> Result<Point, String> {
            let mut last = None;
            let mut turn = None;
            for pair in line.windows(2).take_while(|p| p[0][0] < join[0]) {
                let [a, b] = [pair[0], pair[1]];
                // Every four-unit driver chord crosses eight half-unit rows.
                for step in 0..8 {
                    let t = step as f32 / 8.;
                    let u = a[0] + t * (b[0] - a[0]);
                    let v = a[1] + t * (b[1] - a[1]);
                    let point = [u, v, self.z(u, v)?];
                    if let Some(prev) = last {
                        self.sweep_clear(prev, point, 1.5, 2.5)?;
                    }
                    last = Some(point);
                    if u == x {
                        turn = Some(point);
                    }
                }
            }
            self.sweep_clear(last.ok_or("missing fork approach")?, join, 1.5, 2.5)?;
            turn.ok_or_else(|| format!("missing fork landing at {x}"))
        };
        let mut ends = [landing(&place.waypoints)?, landing(alternative)?];
        ends.sort_by(|a, b| b[2].total_cmp(&a[2]));
        let [rim, wash] = ends;
        if rim[2] <= super::BED || wash[2] >= super::BED || rim[2] - wash[2] < 2. {
            return Err(format!("missing rim or wash at {x}"));
        }
        if !linked {
            return Ok(None);
        }
        // This walk runs along a mesh edge. Include every vertex between
        // the actual wheel centres so even one bad tread fails the grade.
        let mut walk = vec![rim];
        let dir = (wash[1] - rim[1]).signum();
        let mut row = (rim[1] * dir * 2.).floor() as i32 + 1;
        while (row as f32) < wash[1] * dir * 2. {
            let y = row as f32 * dir * 0.5;
            walk.push([x, y, self.z(x, y)?]);
            row += 1;
        }
        walk.push(wash);
        let grade = self.walk_both_ways(&walk, ["crosslink to wash", "crosslink to rim"])?;
        for pair in walk.windows(2) {
            self.sweep_clear(pair[0], pair[1], 0.55, 1.6)?;
        }
        Ok(Some(
            json!({"waypoints": walk, "max_grade_deg": grade, "reversible": true}),
        ))
    }

    fn veranda_walk(&self, place: &Place) -> Result<Value, String> {
        let x = place.yard[0] - 96.;
        let s = -place.deck[1].signum();
        let rim = place
            .waypoints
            .iter()
            .chain(&place.alternative)
            .find(|p| p[0] == x + 64. && p[1] * s > 0.)
            .ok_or("missing veranda dismount")?;
        let at =
            |u: f32, v: f32| -> Result<Point, String> { Ok([x + u, s * v, self.z(x + u, s * v)?]) };
        let start = at(64., s * rim[1])?;
        let elbow = at(64., 9.)?;
        let mouth = at(76., 3.5)?;
        let mut walk = vec![start];
        // Follow patch edges so even one bad half-unit tread rejects the cut.
        for i in (18..(2. * rim[1].abs()).ceil() as i32).rev() {
            walk.push(at(64., i as f32 * 0.5)?);
        }
        for i in 129..=152 {
            walk.push(at(i as f32 * 0.5, 9.)?);
        }
        walk.push(mouth);
        walk.push(place.to_deck[1]);
        let grade = self.walk_both_ways(&walk, ["veranda to ramp", "ramp to veranda"])?;
        for pair in walk.windows(2) {
            self.sweep_clear(pair[0], pair[1], 0.55, 1.6)?;
        }
        // Only the permanent rock, bearing and ground count. A closed gate
        // on the far side of the basin cannot prove a blind approach. On
        // retail ground a bank stands in for the veranda (`Layout::screen`).
        let screened = |from: Point, to: Point| {
            place
                .instances
                .iter()
                .filter(|item| item.id.contains(".veranda:"))
                .flat_map(|item| &item.hulls)
                .any(|h| pathfind::incursion::obscures_posts(&h.planes, [from, to]))
                || self.ground_obscures(from, to)
        };
        if !screened(start, place.yard) {
            return Err("veranda exposes the yard before the bend".into());
        }
        if !screened(start, place.exit) || !screened(elbow, place.exit) {
            return Err("veranda exposes the exit before the reveal".into());
        }
        if self
            .solids
            .iter()
            .any(|h| pathfind::incursion::obscures_posts(&h.planes, [mouth, place.yard]))
        {
            return Err("blocked view from the veranda to the yard".into());
        }
        Ok(
            json!({"waypoints": walk, "max_grade_deg": grade, "reversible": true,
            "dismount": start, "reveal": mouth}),
        )
    }

    fn crown_walk(&self, high: &[Point], low: &[Point]) -> Result<Vec<Point>, String> {
        use super::ground::{HIGH_TURN, LOW_TURN};
        let road_y = |line: &[Point], x| {
            line.iter()
                .find(|p| p[0] == x)
                .map(|p| p[1])
                .ok_or_else(|| format!("missing crown turn at {x}"))
        };
        let start = road_y(high, HIGH_TURN)?;
        let end = road_y(low, LOW_TURN)?;
        // Stay on grid edges and include every vertex, even on the seam.
        // Only the two short links to the road centres end inside an edge.
        // This makes path measure the actual terrain grade on every step.
        let mut walk = vec![];
        let mut mark = |x, y| -> Result<(), String> {
            walk.push([x, y, self.z(x, y)?]);
            Ok(())
        };
        mark(HIGH_TURN, start)?;
        for j in (1..(start * 2.).ceil() as i32).rev() {
            mark(HIGH_TURN, j as f32 * 0.5)?;
        }
        for i in (HIGH_TURN * 2.) as i32..=(LOW_TURN * 2.) as i32 {
            mark(i as f32 * 0.5, 0.)?;
        }
        for j in 1..(-end * 2.).ceil() as i32 {
            mark(LOW_TURN, j as f32 * -0.5)?;
        }
        mark(LOW_TURN, end)?;
        Ok(walk)
    }
}

fn loading_turn(place: &Place) -> Point {
    let [x, y, _] = place.deck;
    [x - 4.6, y.signum() * 3., place.yard[2]]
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
        loading_turn(place),
        place.yard,
    ]
}

// Enter through the tied-back flap on the yard side and turn between
// the bulkheads on the way to the intel.
fn stores_entry(place: &Place) -> Vec<Point> {
    let [x, y, _] = place.deck;
    let [_, _, z] = place.stores_point();
    let at = |u, v| [x - 116. + u, y + y.signum() * v, z];
    let [(a, rear_a), (b, rear_b)] = place.kind.bulkheads();
    let middle = (a + b) * 0.5;
    let first = if rear_a { 4.2 } else { 2.4 };
    let last = if rear_b { 4.2 } else { 2.4 };
    let mut walk = vec![
        at(111.4, -7.5),
        at(111.4, 0.),
        at(113., 0.),
        at(113., first),
        at(middle, first),
    ];
    if first != last {
        walk.push(at(middle, last));
    }
    walk.extend([at(122., last), place.stores_point()]);
    walk
}

fn stores_walk(place: &Place) -> Vec<Point> {
    let [x, y, _] = place.deck;
    let [_, _, z] = place.stores_point();
    let mut walk = stores_entry(place);
    walk.extend([
        [x + 9., y + y.signum() * 3.5, z],
        [x + 9., y, z],
        [x + 12., y, z],
    ]);
    walk
}

impl Place {
    /// The relay's foot route leaves the dismount towards the lit loading
    /// door. The front ascent stays bound to the native flight.
    pub(in super::super) fn intel_route(&self) -> Vec<Point> {
        if let Some(route) = &self.route {
            return route.intel.clone();
        }
        let mut route = vec![self.yard, loading_turn(self)];
        route.extend(stores_entry(self));
        route
    }
}

// A single convex backing must contain all eight corners, so there is no
// unsampled crack between panels. Never count either leaf or another web
// towards the proof. Keep every removable face inside its own narrow slice.
fn check_webs(place: &Place, world: &World<'_>) -> Result<(), String> {
    if place.webs.len() != WEB_OFFSETS.len() {
        return Err("incomplete portal webs".into());
    }
    let [end, _, z] = place.exit;
    let center = |x: f32| {
        place
            .waypoints
            .iter()
            .find(|p| p[0] == x)
            .map(|p| p[1])
            .ok_or("missing portal station")
    };
    for (id, offset) in place.webs.iter().zip(WEB_OFFSETS) {
        let x = end - offset;
        let bay = end - (offset / 8.).ceil() * 8.;
        let y = center(bay)?;
        let slope = (center(bay + 8.)? - y) / 8.;
        let web = place
            .instances
            .iter()
            .find(|i| i.id == *id)
            .ok_or("missing portal web")?;
        if web
            .hulls
            .iter()
            .flat_map(|h| &h.faces)
            .flat_map(|f| &f.ring)
            .any(|p| (p[0] - x).abs() > 0.6)
            || !web.hulls.iter().any(|h| {
                h.planes.len() == 6
                    && h.faces.len() == 6
                    && [x - 0.15, x + 0.15].into_iter().all(|u| {
                        let mid = y + slope * (u - bay);
                        [mid - 8.3, mid + 8.3].into_iter().all(|v| {
                            [z - 0.1, z + 10.]
                                .into_iter()
                                .all(|w| intersects(h, [u, v, w], 0., 0.))
                        })
                    })
            })
        {
            return Err(format!("invalid portal web {id}"));
        }
    }
    // The trigger must have a sightline through the permanent structure
    // to the last web, even on the mirrored side of the bend.
    let start = place.reveal_x;
    world.sweep_clear(
        [start, center(start)?, z + 1.],
        [end, 0., z + 1.],
        0.25,
        0.5,
    )
}

/// Radius of the pickup zone the host checks around the extraction spot
/// (game `incursion/native/extraction.rs`, `ZONE`).
const EXTRACTION_ZONE: f32 = 6.;
// Open air the held transport needs over the zone, and the court's
// candidate offsets from the exit point, nearest first.
const EXTRACTION_SKY: f32 = 30.;
const EXTRACTION_SPOTS: [[f32; 2]; 9] =
    [[2., 0.], [-2., 0.], [6., 0.], [2., 5.], [2., -5.], [-2., 5.], [-2., -5.], [6., 5.], [6., -5.]];

/// The run's finish line on the turning court: a level spot the player
/// can stand on, walked to from the exit and back, with a clear column
/// of air for the Pelican to hold over the whole zone.
fn extraction(world: &World<'_>, place: &Place) -> Result<Value, String> {
    let [ex, ey, _] = place.exit;
    let mut why = String::new();
    for [dx, dy] in EXTRACTION_SPOTS {
        let spot = |world: &World<'_>| -> Result<Value, String> {
            let (x, y) = (ex + dx, ey + dy);
            let z = world.z(x, y)?;
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::FRAC_PI_4;
                let rim = world.z(x + 3. * a.cos(), y + 3. * a.sin())?;
                if (rim - z).abs() > 0.5 {
                    return Err(format!("uneven pickup at {x},{y}"));
                }
            }
            world.clear([x, y, z], 1.5, 2.)?;
            world.clear([x, y, z + 2.], EXTRACTION_ZONE, EXTRACTION_SKY)?;
            let from = [ex, ey, world.z(ex, ey)?];
            let at = [x, y, z];
            let grade = if (dx, dy) == (0., 0.) {
                0.
            } else {
                world.walk_both_ways(&[from, at], ["extraction walk", "extraction return"])?
            };
            Ok(json!({"pickup":at, "zone":EXTRACTION_ZONE, "sky":EXTRACTION_SKY, "walk_grade_deg":grade}))
        };
        match spot(world) {
            Ok(found) => return Ok(found),
            Err(e) => why = e,
        }
    }
    Err(format!("no clear extraction spot on the turning court: {why}"))
}

pub(super) fn verify(place: &Place, alternative: &[Point]) -> Result<Value, String> {
    let mut world = World {
        cells: BTreeMap::new(),
        solids: Vec::new(),
        gate: Vec::new(),
    };
    let mut ids = BTreeSet::new();
    let mut spit = Vec::new();
    let island = place.instances.iter().any(|i| i.id.ends_with(".shoal:0"));
    let reservation = super::MAINLAND_PATCHES + if island { super::ISLAND_PATCHES_MAX } else { 0 };
    if place.patches.len() > reservation || place.instances.len() > INSTANCE_LIMIT {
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
        if place.gate.contains(&i.id) || place.webs.contains(&i.id) {
            world.gate.extend(&i.hulls);
        } else if i.id.ends_with(".causeway:0") {
            // The spit is driven on, so it supports rather than blocks.
            spit.extend(&i.hulls);
        } else {
            world.solids.extend(&i.hulls);
        }
    }
    let spans: Vec<_> = place.instances.iter().filter(|i| i.id.contains(".bridge.deck.")).flat_map(|i| &i.hulls).collect();
    let main = world.traverse(&place.waypoints, true, &spans)?;
    let alternate = world.traverse(alternative, true, &spans)?;
    let mut rooms = vec![];
    if !spans.is_empty() {
        if spans.len() != 3 { return Err("incomplete fortress bridge".into()); }
        let point = |back: f32, offset: f32| -> Result<Point,String> {
            let x = place.exit[0] - back;
            let [a,b] = place.waypoints.windows(2).find(|p| p[0][0] <= x && x <= p[1][0]).ok_or("missing room chord")?
                else { unreachable!() };
            let y = a[1] + (b[1]-a[1]) * (x-a[0])/(b[0]-a[0]);
            Ok([x, y - offset*y.signum(), super::BED])
        };
        // Door into the guardroom, protected flank behind both screens,
        // then the door below the last lintel onto the bridge.
        for (back, offset) in [(52.,0.),(52.,11.25),(48.,11.25),(40.,11.25),(32.,11.25),(28.,11.25),(28.,0.)] {
            rooms.push(point(back, offset)?);
        }
        world.walk_both_ways(&rooms, ["fortress ingress","fortress return"])?;
        for pair in rooms.windows(2) { world.sweep_clear(pair[0],pair[1],0.55,1.6)?; }
    }
    let mut return_drive = Vec::new();
    if !place.gate.is_empty() {
        check_webs(place, &world)?;
        // The temporary seal leaves with the adjoining terrain commit.
        // Sweep the permanent geometry through both mouths as well as the
        // five inner bays. A rib can miss every half-unit ground probe.
        return_drive.extend(place.waypoints.iter().rev().copied()
            .take_while(|p| p[0] >= place.exit[0] - 64.));
        if return_drive.len() != 17 || return_drive[0] != place.exit {
            return Err("incomplete connecting drive".into());
        }
        world.traverse(&return_drive, true, &spans)?;
        for pair in return_drive.windows(2) {
            world.sweep_clear(pair[0], pair[1], 1.5, 2.5)?;
        }
        // Check both entrances to each gallery and the walk behind its
        // sill. A player behind that lip can stand to see across it.
        for s in [-1., 1.].into_iter().filter(|_| place.route.is_none() &&
            (place.side_room.is_some() || place.instances.iter().any(|i| i.id.contains(".gallery.")))) {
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
    } else if !place.webs.is_empty() {
        return Err("unexpected portal webs at extraction".into());
    }
    // All walks must work before the exit opens.
    world.solids.extend_from_slice(&world.gate);
    if let Some(room) = &place.side_room {
        let shutter = place
            .instances
            .iter()
            .find(|i| i.id == room.shutter)
            .ok_or("missing side room shutter")?;
        if !shutter
            .hulls
            .iter()
            .any(|h| intersects(h, room.door, 0.55, 1.6))
        {
            return Err("unsealed side room".into());
        }
        let open = World {
            cells: world.cells.clone(),
            solids: place
                .instances
                .iter()
                .filter(|i| i.id != room.shutter)
                .flat_map(|i| &i.hulls)
                .collect(),
            gate: Vec::new(),
        };
        // Walk around the east side of the traffic frame's footing.
        let [x, y, z] = room.approach;
        let route = [
            [x + 5., 0., z],
            [x + 5., y, z],
            room.approach,
            room.door,
            room.cache,
        ];
        open.walk_both_ways(&route, ["side room entry", "side room return"])?;
        for pair in route.windows(2) {
            open.sweep_clear(pair[0], pair[1], 0.55, 1.6)?;
        }
    }
    let mut crown = None;
    let mut stores = None;
    let mut intel = None;
    let mut shortcut = None;
    let (escape, max_walk_grade_deg) = if let Some(route) = &place.route {
        let mut grade = 0f32;
        for (line, labels) in [
            (&route.outbound, ["approach", "reverse approach"]),
            (&route.back, ["return", "reverse return"]),
            (&route.intel, ["stores entry", "stores exit"]),
        ] {
            grade = grade.max(world.environment_walk(line, labels)?);
        }
        if !route.drive.is_empty() {
            // The slab can cover the upper strand at the dismount.
            let pier: Vec<_> = place.instances.iter()
                .filter(|i| i.id.ends_with(".pier:0"))
                .flat_map(|i| &i.hulls)
                .collect();
            world.traverse(&route.drive, true, &pier)?;
            for pair in route.drive.windows(2) {
                world.sweep_clear(pair[0], pair[1], 1.5, 2.5)?;
            }
        }
        intel = Some(route.intel.clone());
        (Some(route.back.clone()), Some(grade))
    } else if place.arrivals.is_empty() {
        let walk = world.crown_walk(&place.waypoints, alternative)?;
        let grade = world.walk_both_ways(&walk, ["crown to wash", "crown to ridge"])?;
        crown = Some(json!({"waypoints": walk, "max_grade_deg": grade}));
        (None, None)
    } else {
        let mut front = world.walk_both_ways(&place.to_deck, ["front ascent", "front descent"])?;
        let [dx, dy, top] = place.deck;
        if dy.abs() == 23. {
            let s = dy.signum();
            let path = [
                place.yard,
                [dx - 10.85, 3. * s, place.yard[2]],
                [dx - 10.85, 19.35 * s, top],
                [dx - 10.85, dy, top],
                place.deck,
            ];
            front =
                front.max(world.walk_both_ways(&path, ["dispatch ascent", "dispatch descent"])?);
            shortcut = Some(path);
        }
        let route = east_return(place);
        let east = world.walk_both_ways(&route, ["east descent", "east ascent"])?;
        let walk = stores_walk(place);
        world.walk_both_ways(&walk, ["stores entry", "stores exit"])?;
        for pair in walk.windows(2) {
            world.sweep_clear(pair[0], pair[1], 0.55, 1.6)?;
        }
        // The covered bypass and the direct aisle meet at both ends.
        world.sweep_clear(route[6], *walk.last().unwrap(), 0.55, 1.6)?;
        stores = Some(walk);
        // The stores check covers the rest of the walk. Sweep the two
        // connecting chords too, including the transition onto the slab.
        let direct = place.intel_route();
        world.walk_both_ways(&direct[..3], ["yard to stores", "stores to yard"])?;
        for pair in direct[..3].windows(2) {
            world.sweep_clear(pair[0], pair[1], 0.55, 1.6)?;
        }
        intel = Some(direct);
        (Some(route.to_vec()), Some(front.max(east)))
    };
    if !place.arrivals.is_empty() {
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
    let mut checks = json!({
        "fortress_walk": rooms,
        "bridge_spans": spans.len(),
        "seams": seams,
        "max_grade_deg": main.max(alternate),
        "max_walk_grade_deg": max_walk_grade_deg,
        "arrival_sites": place.arrivals.len(),
        "walking_markers": place.to_deck.len(),
        "crown_walk": crown,
        "east_return": escape,
        "vehicle_spur": place.route.as_ref().map(|r| &r.drive),
        "return_drive": return_drive,
        "stores_walk": stores,
        "intel_route": intel,
        "dispatch_walk": shortcut,
        "exit_sealed": !world.gate.is_empty(),
        "portal_webs": place.webs.len(),
    });
    if place.gate.is_empty() {
        checks["extraction"] = extraction(&world, place)?;
    }
    if let Some(shape) = place.shape
        && let Some(walk) = world.fork(place, alternative, shape[6] >= 128)?
    {
        checks["crosslink"] = walk;
    }
    if place.shape.is_some() && place.deck[1].abs() == 23. {
        checks["veranda_walk"] = world.veranda_walk(place)?;
    }
    if let Some(interior) = world.interior(place)? {
        checks["interior"] = interior;
    }
    if island || world.cells.keys().any(|p| !(-3..3).contains(&p[1])) {
        checks["sea_drive"] = sea::crossing(&world, place, &spit)?;
        checks["lookout_walk"] = sea::lookout(&world, place)?;
    }
    // A larger island holds a second encounter area; a peninsula's
    // causeway has a guard at its island end.
    if island && let Some(shape) = place.shape {
        if super::ground::island_sides(shape) >= 3 {
            let cover: Vec<_> = place
                .instances
                .iter()
                .filter(|i| i.id.ends_with(".island_camp:0"))
                .flat_map(|i| &i.hulls)
                .collect();
            checks["island_camp"] = sea::camp(&world, place, &cover)?;
        }
        if !spit.is_empty() {
            checks["causeway_guard"] = sea::causeway_guard(&world, place)?;
        }
    }
    // Every rock stands on the ground or a support and none cuts into
    // another structure (`footing`). Routes are judged first, so a moved
    // solid reports the route it blocks.
    if let Some(f) = footing::findings(place, &world).first() {
        return Err(format!("{} rock {}#{} by {:.2} at {:?}{}", f.kind, f.instance, f.hull, f.by, f.at,
            f.other.as_deref().map(|o| format!(" into {o}")).unwrap_or_default()));
    }
    checks["footing"] = json!({"seat":footing::SEAT,"cut":footing::CUT});
    Ok(checks)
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

/// Compare complete quantised ports, including the two copies of each
/// patch junction. Identical profiles alone do not prove adjacency.
pub fn seam(previous: &Place, next: &Place) -> Result<(), String> {
    let x = previous.exit[0];
    let east = edge(previous, true);
    if previous.gate.is_empty()
        || previous.waypoints.last() != Some(&previous.exit)
        || next.waypoints.first() != Some(&previous.exit)
        || next.alternative.first() != Some(&previous.exit)
        || previous.waypoints.iter().rev().nth(1) != Some(&[x - 4., 0., super::BED])
        || next.waypoints.get(1) != Some(&[x + 4., 0., super::BED])
        || next.alternative.get(1) != Some(&[x + 4., 0., super::BED])
        || next.entry[0] != x + 8.
        || east.len() != 6 * 65
        || east != edge(next, false)
    {
        return Err(format!("open or nonadjacent Incursion seam at {x}"));
    }
    Ok(())
}

#[derive(Default)]
struct Slot {
    candidates: Vec<neural::Candidate>,
    patches: usize,
    instances: usize,
    hulls: usize,
    west: Vec<u32>,
    east: Vec<u32>,
}

impl Slot {
    fn record(&mut self, place: &Place, layout: &super::Layout) -> Result<(), String> {
        let terminal = layout.index == super::MAX_INDEX;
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
        self.candidates.push(neural::Candidate::new(layout, place)?);
        self.patches = self.patches.max(place.patches.len());
        self.instances = self.instances.max(place.instances.len());
        self.hulls = self
            .hulls
            .max(place.instances.iter().map(|i| i.hulls.len()).sum());
        Ok(())
    }
}

fn sweep_slot(index: u32) -> Result<Slot, String> {
    use super::{Approach, Design, Exit, Kind, Layout, Scale, Side};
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
                            shape: None,
                            environment: None,
                            section: None,
                            biome: None,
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
                            .and_then(|p| slot.record(&p, &layout))
                            .map_err(|e| format!("slot {index} {:?}: {e}", layout.design))?;
                    }
                }
            }
        }
    }
    Ok(slot)
}

/// The slow, explicitly requested offline check. One worker per destination
/// bounds concurrency. Retain edge profiles and feature rows, never the meshes.
pub fn sweep(
    opening: &Place,
    preferences: neural::Preferences,
) -> Result<Value, String> {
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
    let designs = slots[0].candidates.len();
    let candidates: Vec<_> = slots.into_iter().flat_map(|s| s.candidates).collect();
    let checked = candidates.len();
    let neural = neural::train(candidates, preferences)?;
    Ok(
        json!({"sweep":{"slots":MAX_INDEX,"designs":designs,"checked":checked,
        "max_patches":patches,"max_instances":instances,"max_hulls":hulls,"joins":MAX_INDEX},
        "neural":neural}),
    )
}

#[cfg(test)]
mod tests {
    use super::super::{Design, MAX_INDEX, Scale, Side, build, canyon};
    use super::*;

    #[test]
    fn tunnel_closes_between_skylights_then_reveals_the_same_gate() {
        for side in [Side::North, Side::South] {
            let solve = |section| {
                build(
                    1,
                    &Design {
                        side,
                        shape: Some([128; 8]),
                        section: Some(section),
                        ..Design::default()
                    },
                )
                .unwrap()
            };
            let high = solve([0, 0, 128]);
            let low = solve([255, 255, 128]);
            let at = |p: &Place, back: usize| p.waypoints[p.waypoints.len() - 1 - back / 4];
            assert!((at(&high, 48)[1] - at(&low, 48)[1]).abs() > 5.);
            for back in (0..=32).step_by(4) {
                assert_eq!(at(&high, back), at(&low, back));
            }
            // The bay is sheared along its chord, so use the centre of
            // that chord for exact lateral and headroom measurements.
            let inside = |p: &Place, dy: f32, dz: f32| {
                let [x, y, z] = at(p, 32);
                let centre = (y + at(p, 40)[1]) / 2.;
                p.instances
                    .iter()
                    .flat_map(|i| &i.hulls)
                    .any(|h| intersects(h, [x - 4., centre + dy, z + dz], 0., 0.))
            };
            for (dy, dz) in [(0., 4.), (-5., 1.), (5., 1.)] {
                assert!(!inside(&high, dy, dz));
                assert!(inside(&low, dy, dz));
            }
            assert!(!inside(&low, 0., 3.5));
            assert_eq!(low.reveal_x, high.reveal_x);
            assert_eq!(low.webs, high.webs);
            for p in [&low, &high] {
                let back = p.waypoints.iter().rev().take(17).collect::<Vec<_>>();
                assert_eq!(p.report["checks"]["return_drive"], json!(back));
                let world = World {
                    cells: BTreeMap::new(),
                    solids: p
                        .instances
                        .iter()
                        .filter(|item| item.id.contains(".cut.") || item.id.contains(".vault."))
                        .flat_map(|item| &item.hulls)
                        .collect(),
                    gate: vec![],
                };
                let sight = |back| {
                    let mut eye = at(p, back);
                    let mut end = p.exit;
                    eye[2] += 1.;
                    end[2] += 1.;
                    world.sweep_clear(eye, end, 0.25, 0.5)
                };
                assert!(sight(64).is_err());
                sight(24).unwrap();
                let mut road: Vec<_> = p.waypoints.iter().rev().take(17).copied().collect();
                for _ in 0..2 {
                    for pair in road.windows(2) {
                        world.sweep_clear(pair[0], pair[1], 1.5, 2.5).unwrap();
                    }
                    road.reverse();
                }
            }
        }
    }

    #[test]
    fn every_web_seals_the_bore_independently_of_the_other_layers() {
        let mut place = canyon().unwrap();
        assert_eq!(place.reveal_x, 200.);
        assert_eq!(place.report["checks"]["portal_webs"], 3);
        for i in 0..3 {
            let id = format!("live.0.web.{i}:0");
            assert_eq!(place.webs[i], id);
            assert!(!place.gate.contains(&id));
            let n = place.instances.iter().position(|v| v.id == id).unwrap();
            let backing = place.instances[n].hulls.remove(0);
            let err = verify(&place, &place.alternative).unwrap_err();
            assert!(err.contains(&id), "{err}");
            place.instances[n].hulls.insert(0, backing);
        }
        place.webs.swap(0, 1);
        assert!(
            verify(&place, &place.alternative)
                .unwrap_err()
                .contains("portal web")
        );
    }

    #[test]
    fn open_passage_keeps_the_same_ground_and_a_clear_return_through_both_bends() {
        for side in [Side::North, Side::South] {
            let place = build(
                3,
                &Design {
                    side,
                    ..Design::default()
                },
            )
            .unwrap();
            let mut world = World {
                cells: place.patches.iter().map(|p| (p.at, p)).collect(),
                solids: place
                    .instances
                    .iter()
                    .filter(|i| !place.gate.contains(&i.id) && !place.webs.contains(&i.id))
                    .flat_map(|i| &i.hulls)
                    .collect(),
                gate: vec![],
            };
            let return_path: Vec<_> = place.waypoints.iter().rev().take(7).copied().collect();
            assert_eq!(return_path.last().unwrap()[0], place.reveal_x);
            world.path(&return_path, true).unwrap();
            for id in place.webs.iter().rev() {
                let web = place.instances.iter().find(|i| &i.id == id).unwrap();
                world.solids.extend(&web.hulls);
                assert!(
                    world
                        .path(&return_path, true)
                        .unwrap_err()
                        .contains("blocked route")
                );
                world.solids.truncate(world.solids.len() - web.hulls.len());
            }
        }
        let terminal = build(MAX_INDEX, &Design::default()).unwrap();
        assert!(terminal.gate.is_empty() && terminal.webs.is_empty());
        assert!(!terminal.instances.iter().any(|i| i.id.contains(".web.")));
    }

    #[test]
    fn crown_walk_follows_the_mesh_from_ridge_to_wash() {
        let mut place = canyon().unwrap();
        let alt: Vec<Point> = serde_json::from_value(place.report["alternative"].clone()).unwrap();
        let checks = &place.report["checks"];
        assert!(checks["max_grade_deg"].as_f64().unwrap() > 0.);
        assert_eq!(checks.get("max_walk_grade_deg"), Some(&Value::Null));
        let crown = &checks["crown_walk"];
        let walk: Vec<Point> = serde_json::from_value(crown["waypoints"].clone()).unwrap();
        assert_eq!(walk[0][..2], place.waypoints[17][..2]);
        assert_eq!(walk.last().unwrap()[..2], alt[26][..2]);
        assert!(walk.contains(&[73.5, 0., 5.5]));
        assert!(walk.contains(&[89., 0., 5.5]));
        let grade = crown["max_grade_deg"].as_f64().unwrap();
        assert!((13.0..14.0).contains(&grade));

        // Restore a step on both sides of the patch seam. The middle of
        // the cleft and both drives still clear, but the approach fails.
        let step = |place: &mut Place, delta: i16| {
            for (j, row) in [(-1, 64), (0, 0)] {
                let patch = place.patches.iter_mut().find(|p| p.at == [2, j]).unwrap();
                let sample = &mut patch.heights[row * 65 + 19]; // x = 73.5
                *sample = sample.checked_add_signed(delta).unwrap();
            }
        };
        step(&mut place, -256);
        let error = verify(&place, &alt).unwrap_err();
        assert!(error.contains("crown to wash: route grade"), "{error}");
        step(&mut place, 256);

        let foot = place
            .instances
            .iter_mut()
            .find(|i| i.id == "live.0.plinth:0")
            .unwrap();
        crate::director::site::place_on_chord(
            std::slice::from_mut(foot),
            [0., -5., 0.],
            [0.; 2],
        );
        let error = verify(&place, &alt).unwrap_err();
        assert!(error.contains("crown to wash: blocked route"), "{error}");
    }

    #[test]
    fn high_road_frames_then_hides_then_reveals_the_cleft() {
        let place = canyon().unwrap();
        let world = World {
            cells: place.patches.iter().map(|p| (p.at, p)).collect(),
            solids: place.instances.iter().flat_map(|i| &i.hulls).collect(),
            gate: vec![],
        };
        // The ray from `station` to the cleft (offset `offset`), carried on
        // to `far`: what first stands in it, ground or stone, if anything.
        let visible = |station: f32, offset: f32, far: f32| -> Result<(), String> {
            let &[x, y, _] = place.waypoints.iter().find(|p| p[0] == station).unwrap();
            let eye = world.z(x, y).unwrap() + 0.64;
            let centre = world.z(89., 0.).unwrap() + 11.7;
            // Continue past the far face, with overlapping probes along
            // the ray. Bound terrain by the highest corner of each cell.
            let end = (far - x) / (89. - x);
            let steps =
                ((89. - x).hypot(offset - y).hypot(centre - eye) * end * 8.).ceil() as usize;
            for i in 0..=steps {
                let t = end * i as f32 / steps as f32;
                let u = x + t * (89. - x);
                let v = y + t * (offset - y);
                let z = eye + t * (centre - eye);
                let a = (u * 2.).floor() * 0.5;
                let b = (v * 2.).floor() * 0.5;
                for p in [a, a + 0.5] {
                    for q in [b, b + 0.5] {
                        let ground = world.z(p, q).unwrap();
                        if ground >= z {
                            return Err(format!("ground {ground} at {p},{q} over the ray at {u},{v},{z} (eye {x},{y},{eye})"));
                        }
                    }
                }
                for instance in &place.instances {
                    if instance.hulls.iter().any(|h| intersects(h, [u, v, z - 0.125], 0.125, 0.25)) {
                        return Err(format!("{} at {u},{v},{z} (eye {x},{y},{eye})", instance.id));
                    }
                }
            }
            Ok(())
        };
        for offset in [-1., 0., 1.] {
            visible(56., offset, 100.).unwrap_or_else(|e| panic!("56 to the cleft at offset {offset}: {e}"));
        }
        // On the return, from the high road 18.6 wu north of the walk, the
        // split spire (`kit/forerunner/approach/spire.rs`) stands in the
        // cleft: the back corner of its north blade's lower fold crosses
        // the line to the cleft's centre, so the blade frames the cleft and
        // its south edge is what shows.
        visible(116., -1., 89.).unwrap_or_else(|e| panic!("116 to the cleft's south edge: {e}"));
        assert!(visible(116., 0., 89.).is_err(), "the spire's north blade frames the cleft from 116");
        // At the dismount the near stone hides even the centre.
        assert!(visible(68., 0., 89.).is_err());
    }

    #[test]
    fn stores_walk_reaches_a_screened_room_and_exits_onto_the_aisle() {
        use super::super::Kind;

        let mut routes = BTreeSet::new();
        for kind in [Kind::Freight, Kind::Shore, Kind::Landing] {
            for side in [Side::North, Side::South] {
                let mut place = build(
                    1,
                    &Design {
                        kind,
                        side,
                        ..Default::default()
                    },
                )
                .unwrap();
                let walk = stores_walk(&place);
                assert_eq!(place.report["checks"]["stores_walk"], json!(walk));
                assert!(walk.contains(&place.stores_point()));
                let direct = place.intel_route();
                assert_eq!(place.report["checks"]["intel_route"], json!(direct));
                assert_eq!(direct.first(), Some(&place.yard));
                assert_eq!(direct.last(), Some(&place.stores_point()));
                assert!(walk.starts_with(&direct[2..]));
                let y = place.deck[1];
                let [u, _, z] = place.stores_point();
                let panels = place
                    .instances
                    .iter_mut()
                    .find(|i| i.id.contains(".stores:"))
                    .unwrap();
                routes.insert(
                    walk.iter()
                        .map(|p| p[1].abs().to_bits())
                        .collect::<Vec<_>>(),
                );

                // Extend the solid partition screening the cache across
                // the west hatch. The direct aisle must still work.
                let mut obstruction = panels.clone();
                let screen = [u, y + 1.35 * y.signum(), z + 0.6];
                obstruction.hulls.retain(|h| intersects(h, screen, 0., 0.));
                assert_eq!(obstruction.hulls.len(), 1);
                crate::director::site::place_on_chord(
                    std::slice::from_mut(&mut obstruction),
                    [-2., 0., 0.],
                    [0.; 2],
                );
                panels.hulls.extend(obstruction.hulls);
                let error = verify(&place, &place.alternative).unwrap_err();
                assert!(error.contains("stores entry: blocked route"), "{error}");
            }
        }
        assert_eq!(routes.len(), 3);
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
            let direct = place.intel_route();
            assert_eq!(direct[1], route[8]);
            let distance = |points: &[Point]| {
                points
                    .windows(2)
                    .map(|p| {
                        let [x, y, z] = p[0];
                        (p[1][0] - x).hypot(p[1][1] - y).hypot(p[1][2] - z)
                    })
                    .sum::<f32>()
            };
            // The pickup remains downstairs even when dispatch is mirrored
            // or further from the road. Do not route it over the front flight.
            assert!(distance(&direct) < distance(&place.to_deck) * 2. / 3.);
            assert!(direct.iter().all(|p| p[2] <= place.yard[2] + 0.04));
            let walk = checks["max_walk_grade_deg"].as_f64().unwrap();
            let run = if scale == Scale::Compact {
                let stair: Vec<Point> =
                    serde_json::from_value(checks["dispatch_walk"].clone()).unwrap();
                assert_eq!(stair.first(), Some(&place.yard));
                assert_eq!(stair.last(), Some(&place.deck));
                assert!(distance(&stair) < distance(&place.to_deck) * 0.45);
                16.35
            } else {
                assert!(checks["dispatch_walk"].is_null());
                17.
            };
            assert!((walk - (3.5_f64 / run).atan().to_degrees()).abs() < 0.001);
            // Where the drives are steepest, sampled as `World::path` does:
            // the step and the point it ends at.
            let steepest = {
                let world = World {
                    cells: place.patches.iter().map(|p| (p.at, p)).collect(),
                    solids: vec![],
                    gate: vec![],
                };
                let mut worst = (0f32, [0f32; 2]);
                for line in [&place.waypoints[..], &alt[..]] {
                    for pair in line.windows(2) {
                        let [dx, dy] = [pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]];
                        let length = dx.hypot(dy);
                        let steps = (length * 2.).ceil().max(1.) as usize;
                        let mut last: Option<f32> = None;
                        for n in 0..=steps {
                            let t = n as f32 / steps as f32;
                            let (x, y) = (pair[0][0] + t * dx, pair[0][1] + t * dy);
                            let z = world.z(x, y).unwrap();
                            if let Some(old) = last {
                                let grade = (z - old).abs() * steps as f32 / length;
                                if grade > worst.0 {
                                    worst = (grade, [x, y]);
                                }
                            }
                            last = Some(z);
                        }
                    }
                }
                (worst.0.atan().to_degrees(), worst.1)
            };
            assert_eq!(
                checks["max_grade_deg"].as_f64(),
                Some(0.),
                "index {index} {scale:?}: steepest drive step {steepest:?}: {checks}"
            );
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

/// Rock standing clear of its support and rock cutting into another
/// structure on a solved place ([`footing`]).
#[cfg(test)]
pub fn footing_findings(place: &Place) -> Vec<footing::Finding> {
    let world = World {
        cells: place.patches.iter().map(|p| (p.at, p)).collect(),
        solids: Vec::new(),
        gate: Vec::new(),
    };
    footing::findings(place, &world)
}
