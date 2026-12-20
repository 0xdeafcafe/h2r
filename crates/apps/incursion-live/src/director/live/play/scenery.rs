//! Optional native scenery on committed terrain. Like the ground, each
//! clump stays on the return route until the Director stops. A timeout
//! here must never poison the encounter and publication socket.
use super::{GameLink, Place, Run, Shared, driver, json};
use crate::director::obs::ClientLink;
use crate::director::obs::Game;
use agent_proto::{Kind, ObjectId};
use std::time::Duration;

const TREE_LIMIT: usize = 10;
/// A Delta place is a forest: the ancient trees, leafy trees and bushes
/// stand close, so it spends more live objects on plants.
const DELTA_LIMIT: usize = 36;

fn delta(place: &Place) -> bool {
    place.report["design"]["biome"] == "delta"
}

fn limit(place: &Place) -> usize {
    if delta(place) { DELTA_LIMIT } else { TREE_LIMIT }
}

fn available(tags: &serde_json::Value) -> Result<Vec<String>, String> {
    let rows = tags["tags"].as_array().ok_or("missing scenery catalogue")?;
    let template = starter_map::Template::named("incursion").map_err(|e| e.to_string())?;
    // Kept from the base, then taken from other maps (the Delta biome's).
    let imported = template.multiplayer.import.iter().flat_map(|donor| donor.tags.iter().cloned());
    let names: Vec<_> = template
        .multiplayer
        .keep
        .clone()
        .into_iter()
        .chain(imported)
        .filter(|tag| {
            tag.strip_prefix("scen:").is_some_and(|path| {
                path.starts_with(r"scenarios\objects\nature\")
                    && rows.iter().any(|row| row["name"] == path)
            })
        })
        .collect();
    if names.is_empty() {
        return Err("no native tree tags in this map".into());
    }
    Ok(names)
}

pub(super) struct Grove {
    link: ClientLink,
    names: Vec<String>,
    owned: Vec<ObjectId>,
}

impl Grove {
    pub(super) fn connect(endpoint: &Game, shared: &Shared) -> Option<Self> {
        let open = || -> Result<Self, String> {
            let (mut link, _) = ClientLink::incursion(endpoint, Duration::from_secs(1))?;
            link.discover()?;
            for method in ["edit.map", "edit.tags", "sim.spawn", "world.object.delete"] {
                if !link.has(method) {
                    return Err(format!("missing {method}"));
                }
            }
            // Every plant and boulder: trees, bushes and the granite the
            // Delta dressing and the retail placements use.
            let tags = link.call("edit.tags", json!({"group":"scen","name":r"objects\nature\","limit":400}))?;
            let names = available(&tags)?;
            Ok(Self {
                link,
                names,
                owned: Vec::new(),
            })
        };
        open()
            .inspect_err(|error| {
                shared
                    .lock()
                    .unwrap()
                    .record(json!({"kind":"scenery_unavailable","error":error}));
            })
            .ok()
    }

    pub(super) fn clear(mut self, shared: &Shared, epoch: u64, endpoint: &Game) {
        // The socket may have expired after a partial planting. A fresh
        // connection can still retire previously acknowledged objects.
        if self.names.is_empty()
            && !self.owned.is_empty()
            && let Ok((link, _)) = ClientLink::incursion(endpoint, Duration::from_secs(1))
        {
            self.link = link;
        }
        let mut errors = Vec::new();
        for object in self.owned {
            let id = object.to_string();
            if let Err(error) = self
                .link
                .call("world.object.delete", json!({"id":id,"epoch":epoch}))
            {
                errors.push(json!({"id":id,"error":error}));
            }
        }
        shared
            .lock()
            .unwrap()
            .record(json!({"kind":"scenery_cleanup","errors":errors}));
    }
}

impl Run {
    pub(super) fn plant(&mut self, shared: &Shared) {
        let Some(grove) = &mut self.scenery else {
            return;
        };
        if grove.names.is_empty() {
            return;
        }
        let index = self.index;
        let mut placed = Vec::new();
        let mut error = None;
        let seed = self.place.report["design"]["shape"][5]
            .as_u64()
            .unwrap_or_default() as usize;
        for (tag, pos) in planting(&self.place, seed, &grove.names) {
            if !shared.lock().unwrap().active() {
                break;
            }
            let name = &grove.names[tag];
            let yaw = (pos[0] * 37. + pos[1] * 13.).rem_euclid(360.);
            match spawn(&mut grove.link, self.epoch, name, pos, yaw) {
                Ok(id) => {
                    grove.owned.push(id);
                    placed.push(json!({"id":id.to_string(),"name":name,"pos":pos}));
                    if driver::epoch(&mut grove.link).ok() != Some(self.epoch) {
                        error = Some("lost scenery epoch after spawn".into());
                        grove.names.clear();
                        break;
                    }
                }
                Err(reason) => {
                    // A lost spawn reply is ambiguous. Never retry a tree
                    // or guess the handle of a nearby object to delete.
                    error = Some(reason);
                    grove.names.clear();
                    break;
                }
            }
        }
        shared
            .lock()
            .unwrap()
            .record(json!({"kind":"scenery","index":index,"placed":placed,"error":error}));
    }
}

fn spawn(
    link: &mut dyn GameLink,
    epoch: u64,
    name: &str,
    pos: [f32; 3],
    yaw: f32,
) -> Result<ObjectId, String> {
    // sim.spawn has no epoch field. As for ensure_ride, check the private
    // game immediately before and after the write. Delete pins the epoch.
    if driver::epoch(link)? != epoch {
        return Err("scenery epoch changed".into());
    }
    let reply = link.call("sim.spawn", json!({"tag":name,"pos":pos,"yaw":yaw}))?;
    let key = reply["object"]
        .as_str()
        .and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok())
        .filter(|&v| v != u32::MAX)
        .ok_or("missing scenery handle")?;
    Ok(ObjectId {
        kind: Kind::Scenery,
        key,
    })
}

// The open bend has a bench on the station side. Use the same clearance
// checks and live object budget as the approach. A shelf that cannot seat
// a group leaves all ten places available for the approach.
fn bend_clump(place: &Place, seed: usize) -> Vec<[f32; 3]> {
    let design = &place.report["design"];
    if place.gate.is_empty() || design["exit"] != "pass"
        || (design["environment"].is_null() && place.report["opening"].is_null()) {
        return Vec::new();
    }
    let side = if design["side"] == "north" { 1 } else { -1 };
    let bend = place.exit[0] as i32 - 39 + (seed % 7) as i32;
    let mut group: Vec<_> = [(0, 29), (-4, 34), (4, 35), (6, 30)]
        .into_iter()
        .filter_map(|(dx, v)| seat(place, bend + dx, side * v))
        .take(3)
        .collect();
    if group.len() < 2 {
        group.clear();
    }
    group
}

// Studio briefs bfe84520e83a and 6bdfd9ea182e, article guidance only.
// The narrow shelf behind the western tooth steps down to the far shore.
// Keep both crowns west of the saddle and behind the firing bay. Leave
// the crest bare and give both slots back if the shelf runs out. On a
// larger island the camp trail climbs that shelf, so both crowns stand
// on the plain north of the lookout's cove instead, west of the drive.
fn island_clump(place: &Place, origin: i32, seed: usize) -> Option<[[f32; 3]; 2]> {
    use agent_proto::hot::{ISLAND_U, ISLAND_V};
    if place.report["design"]["environment"] != "island" {
        return None;
    }
    let cx = origin + ISLAND_U as i32;
    let cy = ISLAND_V as i32;
    let side = place.deck[1].signum() as i32;
    let pick = |mut sites: [(i32, i32); 3]| {
        sites.rotate_left(seed % 3);
        sites
            .into_iter()
            .find_map(|(u, v)| seat(place, cx + u, side * (cy + v)).filter(|p| p[2] >= 1.8))
    };
    if place.report["checks"]["island_camp"].is_object() {
        return Some([
            pick([(-5, 41), (-6, 41), (-7, 41)])?,
            pick([(-5, 47), (-6, 47), (-6, 46)])?,
        ]);
    }
    Some([
        pick([(-5, 17), (-6, 18), (-5, 18)])?,
        pick([(-9, 23), (-8, 23), (-8, 24)])?,
    ])
}

// Keep the low sapling beside the gallery's solid end and the taller
// alder against the west reef. These are separate pockets, outside both
// equipment pads. Leave an unsuitable pocket bare. Never substitute a
// tall cedar in front of the lookout if the sapling tag is unavailable.
fn planting(place: &Place, seed: usize, names: &[String]) -> Vec<(usize, [f32; 3])> {
    use agent_proto::hot::{ISLAND_U, ISLAND_V};

    if names.is_empty() {
        return Vec::new();
    }
    if let Some(dressed) = retail(place, names) {
        return dressed;
    }
    let mut trees: Vec<_> = clump(place, seed)
        .into_iter()
        .enumerate()
        .map(|(i, pos)| (species(place, pos, names, seed + i), pos))
        .collect();
    if place.report["design"]["environment"] == "island"
        && let Some(start) = place.waypoints.first()
    {
        let x = start[0] as i32 + ISLAND_U as i32;
        let side = place.deck[1].signum() as i32;
        let mut pockets = Vec::new();
        for (role, sites) in [
            (r"\redalder_saplingm", [(16, 2), (17, 1), (17, 2)]),
            (r"\redalder_s", [(-19, -3), (-18, -3), (-18, -2)]),
        ] {
            if let Some(tag) = names.iter().position(|name| name.ends_with(role))
                && let Some(pos) = sites.into_iter().find_map(|(u, v)| {
                    seat_on(place, x + u, side * (ISLAND_V as i32 + v), 192)
                })
            {
                pockets.push((tag, pos));
            }
        }
        // The bend, back ridge and mainland pairs take at most seven
        // slots. Spend only the last two approach slots on the landing.
        trees.truncate(limit(place) - pockets.len());
        trees.extend(pockets);
    }
    if delta(place) {
        let rocks = boulders(place, seed, names, &trees);
        trees.extend(rocks);
    }
    trees
}

// A destination on retail ground carries its own dressing, placed by the
// retail placement model (`retail_ground` objects in its report): plant
// those the map has, clear of every hull, in place of the clumps.
fn retail(place: &Place, names: &[String]) -> Option<Vec<(usize, [f32; 3])>> {
    let objects = place.report["retail_ground"]["objects"].as_array().filter(|o| !o.is_empty())?;
    Some(
        objects
            .iter()
            .filter_map(|o| {
                let tag = names.iter().position(|n| o["tag"] == n.as_str())?;
                let p = o["pos"].as_array()?;
                let [x, y, z] = [0, 1, 2].map(|i| p.get(i).and_then(|v| v.as_f64()).unwrap_or(f64::NAN) as f32);
                (z.is_finite() && !under_hull(place, x, y, z)).then_some((tag, [x, y, z]))
            })
            .collect(),
    )
}

// Delta Halo's granite lies about in every size: giant boulders at
// cliff feet, large and medium ones on the banks, small ones among the
// groves, each sunk a third of a unit so it grows out of the moss. Keep
// them off the road and the deck walk (AI paths do not know them) and
// clear of trees and each other.
fn boulders(place: &Place, seed: usize, names: &[String], trees: &[(usize, [f32; 3])]) -> Vec<(usize, [f32; 3])> {
    const LIMIT: usize = 16;
    let Some(first) = place.waypoints.first() else { return Vec::new() };
    let origin = first[0] as i32;
    let size = |s: &str| names.iter().position(|n| n.ends_with(s));
    let mut out: Vec<(usize, [f32; 3])> = Vec::new();
    for i in 0..40usize {
        let along = 12 + ((i * 7 + seed) % 40) as i32 * 5;
        let across = [44, 30, 52, 22, 38, 58, 26, 48][(i + seed) % 8] * if i % 2 == 0 { 1 } else { -1 };
        let Some(pos) = seat(place, origin + along, across) else { continue };
        if place.waypoints.iter().chain(&place.to_deck).any(|p| (p[0] - pos[0]).hypot(p[1] - pos[1]) < 13.)
            || trees.iter().any(|(_, t)| (t[0] - pos[0]).hypot(t[1] - pos[1]) < 4.)
            || out.iter().any(|(_, b)| (b[0] - pos[0]).hypot(b[1] - pos[1]) < 9.)
        {
            continue;
        }
        let over = overlook(place, pos);
        let wanted: &[&str] = if over > 7. {
            &[r"\boulder_granite_giant", r"\boulder_granite_large"]
        } else if over > 3. {
            &[r"\boulder_granite_large", r"\boulder_granite_medium"]
        } else if i % 2 == 0 {
            &[r"\boulder_granite_medium", r"\boulder_granite_small"]
        } else {
            &[r"\boulder_granite_small"]
        };
        let Some(tag) = wanted.iter().find_map(|s| size(s)) else { continue };
        out.push((tag, [pos[0], pos[1], pos[2] - 0.3]));
        if out.len() == LIMIT {
            break;
        }
    }
    out
}

// Scale each tree against the ground that stands over it: a mature cedar
// under a cliff, a young alder below a bank, and saplings or alders in the
// open, so no sapling stands like a toy at a cliff foot (articles
// forerunner-terrain, "mix three plant sizes", and valley-landmarks; no
// approved reference card covers trees). A size the map lacks gives way to
// the next, then to the old round robin.
fn species(place: &Place, pos: [f32; 3], names: &[String], turn: usize) -> usize {
    const CEDAR: &str = r"\redcedar_m";
    const ALDER: &str = r"\redalder_s";
    const SAPLING: &str = r"\redalder_saplingm";
    let over = overlook(place, pos);
    if delta(place) {
        // Delta Halo: the giant and angkor trees root at cliff feet, large
        // ancient and leafy trees below banks, and the open ground mixes
        // medium trees with leafy trees and bushes.
        let wanted: &[&str] = if over > 7. {
            if turn % 2 == 0 { &[r"\tree_ancient_giant", r"\tree_ancient_angkor"] } else { &[r"\tree_ancient_angkor", r"\tree_ancient_giant"] }
        } else if over > 3. {
            if turn % 2 == 0 { &[r"\tree_ancient_large", r"\tree_leafy_large"] } else { &[r"\tree_leafy_large", r"\tree_ancient_large"] }
        } else {
            const OPEN: [&str; 4] = [r"\tree_ancient_medium", r"\tree_bush", r"\tree_leafy_small", r"\bush_beach_a"];
            &OPEN[turn % OPEN.len()..turn % OPEN.len() + 1]
        };
        if let Some(found) = wanted.iter().find_map(|size| names.iter().position(|name| name.ends_with(size))) {
            return found;
        }
    }
    let wanted = if over > 7. {
        [CEDAR, ALDER]
    } else if over > 3. {
        [ALDER, CEDAR]
    } else if turn % 2 == 0 {
        [SAPLING, ALDER]
    } else {
        [ALDER, SAPLING]
    };
    wanted
        .into_iter()
        .find_map(|size| names.iter().position(|name| name.ends_with(size)))
        .unwrap_or_else(|| {
            // Never a boulder for a tree.
            let plants: Vec<usize> = (0..names.len()).filter(|&i| !names[i].contains(r"\boulders\")).collect();
            plants.get(turn % plants.len().max(1)).copied().unwrap_or(turn % names.len())
        })
}

// How far the highest ground within twelve units rises above a root.
fn overlook(place: &Place, [x, y, z]: [f32; 3]) -> f32 {
    let mut top = z;
    for reach in [4., 8., 12.] {
        for k in 0..16 {
            let (sin, cos) = (k as f32 * std::f32::consts::TAU / 16.).sin_cos();
            let (u, v) = ((2. * (x + reach * cos)).round() as i32, (2. * (y + reach * sin)).round() as i32);
            if let Some(p) = place.patches.iter().find(|p| p.at == [u.div_euclid(64), v.div_euclid(64)]) {
                top = top.max(p.z(u.rem_euclid(64) as usize, v.rem_euclid(64) as usize));
            }
        }
    }
    top - z
}

// On both coasts the bluff shelters a grass strip just inland of the
// sand. The outer crown ends at u=83, a unit short of the swept dune
// approach. If either root would sit on scree, leave the strip bare.
fn mainland_clump(place: &Place, origin: i32) -> Option<[[f32; 3]; 2]> {
    place.route.as_ref().filter(|r| !r.drive.is_empty())?;
    let side = place.deck[1].signum() as i32;
    let grass = |u, v| seat_on(place, origin + u, side * v, 192);
    Some([grass(70, 20)?, grass(79, 21)?])
}

// Work directly on the committed half-unit grid. Exclude both roads,
// the entire native ramp and stores footprint, and the port throats.
// Spread small groves along the approach. Try both banks before
// returning to the same slope. Each tree costs a live object and an RPC.
fn clump(place: &Place, seed: usize) -> Vec<[f32; 3]> {
    let Some(first) = place.waypoints.first() else {
        return Vec::new();
    };
    let origin = first[0] as i32;
    let opening = origin == 0;
    let mut group = Vec::new();
    let preferred = if place.deck[1] > 0. { -1 } else { 1 };
    let mut trees = bend_clump(place, seed);
    if let Some(pair) = island_clump(place, origin, seed) {
        trees.extend(pair);
    }
    if let Some(pair) = mainland_clump(place, origin) {
        trees.extend(pair);
    }
    // Delta Halo grounds are overgrown: tighter groves, more of them.
    let dense = delta(place);
    let (gap, shape): (f32, &[(i32, i32)]) = if dense {
        (9., &[(0, 0), (5, 2), (-3, 5), (3, -4), (-5, -2), (7, -3)])
    } else {
        (18., &[(0, 0), (5, 2), (-3, 5), (3, -4)])
    };
    let mut stations: Vec<i32> = if dense {
        (0..28).map(|i| 16 + ((i * 11) % 28) * 8).collect()
    } else {
        vec![33, 49, 65, 81, 41, 73, 25, 57, 89]
    };
    let shift = seed % stations.len();
    stations.rotate_left(shift);
    // The dry banks above a beach can be almost entirely occupied by the
    // headland. Look beyond the high fork for the remaining small groves.
    let additional = [107, 121, 137, 95, 113, 143].into_iter().filter(|_| opening);
    for (i, along) in stations.into_iter().chain(additional).enumerate() {
        let bank = if i % 2 == 0 { preferred } else { -preferred };
        for side in [bank, -bank] {
            for across in [39, 49, 55, 27, 21, 33, 45, 59, 15, 25, 37] {
                if trees.iter().any(|p| {
                    (p[0] - (origin + along) as f32).hypot(p[1] - (side * across) as f32) < gap
                }) {
                    continue;
                }
                group.clear();
                for &(dx, dy) in shape {
                    let x = origin + along + dx;
                    let y = side * (across + dy);
                    if !opening && x >= origin + 56 && side != preferred {
                        continue;
                    }
                    if let Some(pos) = seat(place, x, y) {
                        group.push(pos);
                    }
                }
                if group.len() >= 2 {
                    trees.extend(group.drain(..).take(limit(place) - trees.len()));
                    if trees.len() == limit(place) {
                        return trees;
                    }
                    break;
                }
            }
        }
    }
    trees
}

// A lookout needs level footing and a view back down the approach.
// The supply stack sits nearer the base, clear of the return drive.
pub(super) fn outpost(place: &Place) -> serde_json::Value {
    let [x, y, _] = place.deck;
    let bank = y.signum() as i32;
    let site = |back: i32, across: i32| seat(place, x as i32 - back, bank * across);
    let supply = [29, 34, 24, 39, 44, 18, 51].into_iter().find_map(|back| {
        [12, 16, 20, 25, 30].into_iter().find_map(|inset| {
            let across = y.abs() as i32 - inset;
            let a = site(back, across)?;
            let b = site(back - 2, across + 1)?;
            (a[2].min(b[2]) >= 1. && (a[2] - b[2]).abs() < 0.32).then_some([a,b])
        })
    });
    let mut lookout = None;
    // On either coast try the shoulder between launch and pier. The
    // usual 78 and 86 unit setbacks fall inside the graded beach drive.
    let coast = place.route.as_ref().is_some_and(|r| !r.drive.is_empty());
    let setbacks: &[i32] = if coast {
        &[71, 69, 61, 56]
    } else {
        &[69, 78, 61, 86, 56]
    };
    for &back in setbacks {
        for across in [23, 29, 19, 37, 43, 13] {
            let Some([a,b,z]) = site(back, across) else { continue };
            if z < 3. || ![(-2,0),(2,0),(0,2),(0,-2)].into_iter().all(|(u,v)|
                site(back+u,across+v).is_some_and(|p| (p[2]-z).abs() < 0.28)) { continue }
            let eye = [a,b,z+3.4];
            let Some(road) = place.waypoints.iter().rev().find(|p| p[0] < a - 19.) else { continue };
            let target = [road[0],road[1],road[2]+1.];
            if place.instances.iter().flat_map(|i| &i.hulls).any(|h|
                pathfind::incursion::intersects(&h.planes, eye, target, 0., 0.1, 0.1)) { continue }
            if (1..16).any(|i| {
                let t = i as f32 / 16.;
                let [u,v,w] = std::array::from_fn(|k| eye[k] + t*(target[k]-eye[k]));
                let (u,v) = ((2.*u).round() as i32, (2.*v).round() as i32);
                place.patches.iter().find(|p| p.at == [u.div_euclid(64),v.div_euclid(64)])
                    .is_none_or(|p| p.z(u.rem_euclid(64) as usize,v.rem_euclid(64) as usize) >= w)
            }) { continue }
            if lookout.is_none_or(|p: [f32;3]| p[2] < z) { lookout = Some([a,b,z]); }
        }
    }
    json!({"lookout":lookout, "supply":supply})
}

// These props spawn after the geometry sweeps. Reserve the full launch
// and the continuous pier, return and stores paths, including the long
// stretches between markers. Only the two coasts have a pier drive.
fn coastal_route(place: &Place, x: f32, y: f32) -> bool {
    let Some(route) = place.route.as_ref().filter(|r| !r.drive.is_empty()) else {
        return false;
    };
    let [lo, hi] = super::place::COAST_LAUNCH;
    let along = x - place.waypoints[0][0];
    if (lo..=hi).contains(&along)
        && (0. ..=agent_proto::hot::COAST_BOUNDS[3]).contains(&(y * place.deck[1].signum()))
    {
        return true;
    }
    [&route.drive, &route.outbound, &route.back, &route.intel]
        .into_iter()
        .flat_map(|path| path.windows(2))
        .any(|pair| {
            let [a, b, _] = pair[0];
            let (dx, dy) = (pair[1][0] - a, pair[1][1] - b);
            let len2 = dx * dx + dy * dy;
            let t = (((x - a) * dx + (y - b) * dy) / len2.max(f32::EPSILON)).clamp(0., 1.);
            (x - a - t * dx).hypot(y - b - t * dy) < 4.
        })
}

// Same cylinder test as place/check.rs, with space for a canopy.
fn under_hull(place: &Place, x: f32, y: f32, z: f32) -> bool {
    place.instances.iter().flat_map(|i| &i.hulls).any(|h| {
        h.planes
            .iter()
            .all(|&[a, b, c, d]| a * x + b * y + c * z + c.min(0.) * 12. <= d + 4. * a.hypot(b))
    })
}

fn seat(place: &Place, x: i32, y: i32) -> Option<[f32; 3]> {
    seat_on(place, x, y, 0)
}

fn seat_on(place: &Place, x: i32, y: i32, min_grass: u8) -> Option<[f32; 3]> {
    if coastal_route(place, x as f32, y as f32) {
        return None;
    }
    let at = [x.div_euclid(32), y.div_euclid(32)];
    let patch = place.patches.iter().find(|p| p.at == at)?;
    let c = x.rem_euclid(32) as usize * 2;
    let r = y.rem_euclid(32) as usize * 2;
    if c == 0 || r == 0 {
        return None;
    }
    let z = patch.z(c, r);
    // Delta Halo's trees cling to banks; elsewhere roots need level ground.
    let slope = if delta(place) { 0.45 } else { 0.26 };
    if !(1. ..=16.).contains(&z) {
        return None;
    }
    for row in r - 1..=r + 1 {
        for col in c - 1..=c + 1 {
            let bit = row * 64 + col;
            // The first channel of every generated ground tile is grass.
            if patch.holes[bit / 8] & (1 << (bit % 8)) != 0
                || (patch.z(col, row) - z).abs() > slope
                || (min_grass > 0 && *patch.weights.get(bit * 4)? < min_grass)
            {
                return None;
            }
        }
    }
    let (x, y) = (x as f32, y as f32);
    if place
        .waypoints
        .iter()
        .chain(&place.alternative)
        .chain(&place.to_deck)
        .any(|p| (p[0] - x).hypot(p[1] - y) < 10.)
    {
        return None;
    }
    if under_hull(place, x, y, z) {
        return None;
    }
    Some([x, y, z - 0.05])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn retail_dressing_plants_known_tags_clear_of_hulls_in_place_of_clumps() {
        use super::super::place::{Biome, Design, build};
        let mut place = build(1, &Design { biome: Some(Biome::Delta), ..Default::default() }).unwrap();
        let names = vec!["scen:a".to_owned(), "scen:b".to_owned()];
        // A point inside a hull: the mean of its face corners.
        let inside = place
            .instances
            .iter()
            .flat_map(|i| &i.hulls)
            .find_map(|hull| {
                let corners: Vec<[f32; 3]> = hull.faces.iter().flat_map(|f| f.ring.iter().copied()).collect();
                let at = [0, 1, 2].map(|k| corners.iter().map(|c| c[k]).sum::<f32>() / corners.len().max(1) as f32);
                under_hull(&place, at[0], at[1], at[2]).then_some(at)
            })
            .unwrap();
        let open = (0..400).map(|i| [250. + (i % 20) as f32 * 8., -76. + (i / 20) as f32 * 8., 6.]).find(|p| !under_hull(&place, p[0], p[1], p[2])).unwrap();
        place.report["retail_ground"] = json!({"objects": [
            {"tag": "scen:b", "pos": open, "yaw": 1.0},
            {"tag": "scen:unknown", "pos": [301.0, 61.0, 9.0], "yaw": 0.0},
            {"tag": "scen:a", "pos": inside, "yaw": 0.0},
        ]});
        assert_eq!(planting(&place, 0, &names), vec![(1, open)]);
    }

    #[test]
    fn only_a_tree_kept_and_loaded_can_be_planted() {
        let alder = r"scenarios\objects\nature\trees\tree_redalder\redalder_s\redalder_s";
        let tags =
            json!({"tags":[{"name":alder},{"name":r"scenarios\objects\nature\trees\other"}]});
        assert_eq!(available(&tags).unwrap(), [format!("scen:{alder}")]);
        assert!(available(&json!({"tags":[]})).is_err());
    }

    #[test]
    fn beach_opening_plants_the_return_bend_and_the_approach() {
        use super::super::place::{Design, Exit, Kind, Scale, opening};
        let beach = opening(Design {
            shape: Some([184, 95, 45, 161, 110, 105, 40, 71]),
            kind: Kind::Landing,
            exit: Exit::Pass,
            scale: Scale::Wide,
            ..Default::default()
        }).unwrap();
        let trees = clump(&beach, 105);
        assert!(trees.iter().any(|p| p[0] > 170.));
        assert!(trees.iter().any(|p| p[0] < 145.));
        assert!((4..=10).contains(&trees.len()), "{trees:?}");
    }

    #[test]
    fn open_bend_shares_the_tree_budget_and_keeps_the_road_clear() {
        use super::super::place::{Design, Environment, Exit, Kind, Side, build};
        for (environment, kind, side) in [
            (Environment::Island, Kind::Shore, Side::North),
            (Environment::Gorge, Kind::Freight, Side::South),
            (Environment::Ridge, Kind::Landing, Side::North),
        ] {
            let design = Design {
                environment: Some(environment),
                kind,
                side,
                shape: Some([128; 8]),
                exit: Exit::Pass,
                ..Default::default()
            };
            let mut place = build(1, &design).unwrap();
            let planted = clump(&place, 128);
            assert!(planted.len() <= 10);
            let bend = bend_clump(&place, 128);
            assert!((2..=3).contains(&bend.len()), "{design:?}");
            assert!(planted.starts_with(&bend));
            for [x, y, _] in bend {
                assert!(y * place.deck[1] > 0.);
                assert!(place.waypoints.iter().all(|p| (p[0] - x).hypot(p[1] - y) >= 10.));
            }
            place.report["design"]["exit"] = json!("tunnel");
            assert!(bend_clump(&place, 128).is_empty());
            place.report["design"]["exit"] = json!("pass");
            place.gate.clear();
            assert!(bend_clump(&place, 128).is_empty());
        }
    }

    #[test]
    fn island_pair_seats_behind_the_ridge_and_shares_the_mainland_budget() {
        use super::super::place::{Design, Environment, Exit, Kind, Side, build};
        use agent_proto::hot::{ISLAND_U, ISLAND_V};
        for side in [Side::North, Side::South] {
            let design = Design {
                environment: Some(Environment::Island),
                kind: Kind::Shore,
                side,
                shape: Some([128; 8]),
                exit: Exit::Pass,
                ..Default::default()
            };
            let mut place = build(2, &design).unwrap();
            let origin = place.waypoints[0][0];
            let trees = clump(&place, 128);
            assert_eq!(trees, clump(&place, 128));
            assert!(trees.len() <= 10 && trees.iter().any(|p| p[1].abs() < 96.));
            let pair: Vec<_> = trees.iter().copied().filter(|p| p[1].abs() > 96.).collect();
            assert_eq!(pair.len(), 2);
            assert!((pair[0][0] - pair[1][0]).hypot(pair[0][1] - pair[1][1]) >= 5.);
            let patch_at = |x: f32, y: f32| [(x as i32).div_euclid(32), (y as i32).div_euclid(32)];
            for &[x, y, z] in &pair {
                // A four-unit canopy stays west of the wheel track and
                // behind the lookout, the beach posts and both dismounts.
                assert!(x + 4. < origin + ISLAND_U);
                assert!(y * place.deck[1].signum() - 4. > ISLAND_V + 12.);
                let at = patch_at(x, y);
                let patch = place.patches.iter().find(|p| p.at == at).unwrap();
                let c = x.rem_euclid(32.) as usize * 2;
                let r = y.rem_euclid(32.) as usize * 2;
                assert!(z >= 1.8 && z == patch.z(c, r) - 0.05);
                let foot = [x, y, patch.z(c, r)];
                assert!(place.instances.iter().flat_map(|i| &i.hulls).all(|h| {
                    !pathfind::incursion::intersects(&h.planes, foot, foot, 0., 12., 4.)
                }));
            }
            // On a larger island no canopy stands over the camp trail.
            let trail: Vec<[f32; 3]> =
                serde_json::from_value(place.report["checks"]["island_camp"]["trail"]["waypoints"].clone())
                    .unwrap_or_default();
            // Shape byte 3 of 128 makes a 3-patch island, which has a camp.
            assert!(trail.len() > 2);
            for w in trail.windows(2) {
                let ([a, b, _], [c, d, _]) = (w[0], w[1]);
                for &[x, y, _] in &pair {
                    let t = (((x - a) * (c - a) + (y - b) * (d - b)) / (c - a).hypot(d - b).powi(2)).clamp(0., 1.);
                    let gap = (x - a - t * (c - a)).hypot(y - b - t * (d - b));
                    assert!(gap > 5., "tree at {x},{y} over the camp trail");
                }
            }
            // Remove just the near row of seats. A valid far seat on
            // its own must give both slots back to the mainland.
            let at = patch_at(pair[0][0], pair[0][1]);
            let patch = place.patches.iter_mut().find(|p| p.at == at).unwrap();
            // The near row is v 17 and 18 behind the tooth, or v 41 on the
            // plain of a larger island beyond the camp trail.
            let near = pair[0][1].abs() - ISLAND_V;
            let rows = if near > 30. { 41..=41 } else { 17..=18 };
            for v in rows {
                let row = (place.deck[1].signum() * v as f32).rem_euclid(32.) as usize * 2;
                patch.holes[row * 8..row * 8 + 8].fill(255);
            }
            assert!(seat(&place, pair[1][0] as i32, pair[1][1] as i32).is_some());
            assert!(clump(&place, 128).iter().all(|p| p[1].abs() < 96.));
        }
    }

    #[test]
    fn island_landing_alder_and_sapling_frame_the_drive_inside_the_tree_budget() {
        use super::super::place::{Design, Environment, Exit, Kind, Side, build};
        use agent_proto::hot::{ISLAND_U, ISLAND_V};
        let names = available(&json!({"tags":[
            {"name":r"scenarios\objects\nature\trees\tree_redalder\redalder_s\redalder_s"},
            {"name":r"scenarios\objects\nature\trees\tree_redalder\redalder_saplingm\redalder_saplingm"}
        ]})).unwrap();
        for side in [Side::North, Side::South] {
            let mut place = build(2, &Design {
                environment: Some(Environment::Island),
                kind: Kind::Shore,
                side,
                shape: Some([128; 8]),
                exit: Exit::Pass,
                ..Default::default()
            }).unwrap();
            let origin = place.waypoints[0][0];
            let centre = origin + ISLAND_U;
            let sign = place.deck[1].signum();
            let plan = planting(&place, 128, &names);
            assert_eq!(plan, planting(&place, 128, &names));
            assert!(plan.len() <= 10);
            let positions: Vec<_> = plan.iter().map(|&(_, p)| p).collect();
            let original = clump(&place, 128);
            assert!(positions.starts_with(&original[..original.len().min(8)]));
            let landing = &plan[plan.len() - 2..];
            for (&(tag, p), (role, u, v)) in landing.iter().zip([
                (r"\redalder_saplingm", 16., 2.),
                (r"\redalder_s", -19., -3.),
            ]) {
                assert!(names[tag].ends_with(role));
                let [x, y, _] = p;
                assert_eq!([x, y], [centre + u, sign * (ISLAND_V + v)]);
                assert_eq!(seat_on(&place, x as i32, y as i32, 192), Some(p));
                // The four-unit canopy clears the radius-two equipment
                // pad and stays outside every lateral extremum of the
                // switchback, the patrol and the driver's turning circle.
                assert!((u.abs() - 12.).hypot(v + 4.) > 6.);
                assert!(u.abs() - 4. > 6.);
                for post in agent_proto::hot::lookout_path(origin, sign) {
                    assert!((x - post[0]).abs() > 5.5);
                }
            }

            let east = landing[0].1;
            let west = landing[1].1;
            let without = |place: &Place, names: &[String]| {
                let plan = planting(place, 128, names);
                assert!(!plan.iter().any(|&(_, p)| p == east));
                assert!(plan.iter().any(|&(_, p)| p == west));
            };
            let alder: Vec<_> = names
                .iter()
                .filter(|n| n.ends_with(r"\redalder_s"))
                .cloned()
                .collect();
            without(&place, &alder);
            // Same terrain and collision, but no grass on the east shelf.
            let at = [(east[0] as i32).div_euclid(32), (east[1] as i32).div_euclid(32)];
            let patch = place.patches.iter_mut().find(|p| p.at == at).unwrap();
            for weights in patch.weights.chunks_exact_mut(4) {
                weights.copy_from_slice(&[0, 255, 0, 0]);
            }
            without(&place, &names);
        }
    }

    #[test]
    fn mainland_pair_sits_on_grass_clear_of_the_dune_and_shares_the_tree_budget() {
        use super::super::place::{Design, Environment, Exit, Kind, Side, build};
        for (index, environment) in [(2, Environment::Island), (3, Environment::Seafront)] {
            for side in [Side::North, Side::South] {
                let design = Design {
                    environment: Some(environment),
                    kind: Kind::Shore,
                    side,
                    shape: Some([128; 8]),
                    exit: Exit::Pass,
                    ..Default::default()
                };
                let mut place = build(index, &design).unwrap();
                let origin = place.waypoints[0][0] as i32;
                let sign = place.deck[1].signum() as i32;
                let pair = mainland_clump(&place, origin).unwrap();
                let trees = clump(&place, 128);
                assert!(trees.len() <= 10 && trees.windows(2).any(|p| p == pair));
                assert!(trees.starts_with(&bend_clump(&place, 128)));
                if environment == Environment::Island {
                    let island = island_clump(&place, origin, 128).unwrap();
                    assert!(trees.windows(2).any(|p| p == island));
                }
                for (p, (u, v)) in pair.into_iter().zip([(70, 20), (79, 21)]) {
                    assert_eq!(Some(p), seat(&place, origin + u, sign * v));
                    // The jump starts west of the launch. Keep the four-unit
                    // canopy outside even the near wheel at full clearance.
                    assert!(p[0] + 4. < origin as f32 + 85.5 - 1.5);
                    assert!(p[1].abs() + 4. < 32.);
                }

                // Change only a neighbouring cell to stone. Both seats
                // remain level and free of collision, but neither tree
                // should be planted on its own or migrate onto the sand.
                let [x, y, _] = pair[1];
                let (x, y) = (x as i32, y as i32);
                let at = [x.div_euclid(32), y.div_euclid(32)];
                let patch = place.patches.iter_mut().find(|p| p.at == at).unwrap();
                let col = x.rem_euclid(32) as usize * 2 + 1;
                let row = y.rem_euclid(32) as usize * 2;
                let start = 4 * (row * 64 + col);
                patch.weights[start..start + 4].copy_from_slice(&[0, 255, 0, 0]);
                assert_eq!(seat(&place, x, y), Some(pair[1]));
                assert!(mainland_clump(&place, origin).is_none());
                assert!(clump(&place, 128).iter().all(|p| !pair.contains(p)));
            }
        }
    }

    #[test]
    fn coastal_outpost_keeps_the_launch_and_stores_approach_open_on_both_banks() {
        use super::super::place::{Design, Environment, Kind, Side, build};
        for environment in [Environment::Island, Environment::Seafront] {
            for side in [Side::North, Side::South] {
                let design = Design {
                    environment: Some(environment),
                    kind: Kind::Shore,
                    side,
                    shape: Some([128; 8]),
                    ..Default::default()
                };
                let mut place = build(1, &design).unwrap();
                let origin = place.waypoints[0][0] as i32;
                let sign = place.deck[1].signum() as i32;
                let position = |u, v| (origin + u, sign * v);
                // Both old tower setbacks, the middle of the long stores
                // walk and the old second supply crate one step inland.
                for (u, v) in [(102, 13), (94, 19), (151, 48), (153, 45)] {
                    let (x, y) = position(u, v);
                    assert!(seat(&place, x, y).is_none());
                }
                assert!(!coastal_route(
                    &place,
                    (origin + 102) as f32,
                    (-13 * sign) as f32
                ));
                let plan = outpost(&place);
                let [x, y, _]: [f32; 3] = serde_json::from_value(plan["lookout"].clone()).unwrap();
                assert!(
                    x - origin as f32 >= 109. && y * place.deck[1] > 0.,
                    "{plan}"
                );
                let supplies: [[f32; 3]; 2] =
                    serde_json::from_value(plan["supply"].clone()).unwrap();
                for [_, y, _] in supplies {
                    assert!((y.abs() - 48.).abs() >= 4., "{plan}");
                }
                // These two sites pass the generic terrain, canopy and
                // highway tests. Their exclusion comes from the coast.
                place.route = None;
                for (u, v) in [(102, 13), (153, 45)] {
                    let (x, y) = position(u, v);
                    assert!(seat(&place, x, y).is_some(), "{design:?} at {x},{y}");
                }
            }
        }
    }

    #[test]
    fn the_quantised_margin_needs_dry_unbroken_ground_away_from_routes() {
        let mut place = super::super::place::canyon().unwrap();
        place.instances.clear();
        for p in &mut place.patches {
            p.z0 = 2048;
            p.heights.fill(0);
        }
        let trees = clump(&place, 0);
        assert_eq!(trees.len(), 10);
        assert!(trees.iter().any(|p| p[1] < 0.));
        assert!(trees.iter().any(|p| p[1] > 0.));
        for (i, p) in trees.iter().enumerate() {
            assert!(trees[..i].iter().all(|q| (q[0] - p[0]).hypot(q[1] - p[1]) >= 4.));
        }
        assert_eq!(trees, clump(&place, 0));
        assert_ne!(trees, clump(&place, 1));
        assert!(trees.iter().all(|p| p[2] == 3.95));
        assert!(seat(&place, 33, 1).is_none());
        for p in &mut place.patches {
            p.holes.fill(255);
        }
        assert!(clump(&place, 0).is_empty());
        for p in &mut place.patches {
            p.holes.fill(0);
            p.z0 = -512;
        }
        assert!(clump(&place, 0).is_empty());
    }

    #[test]
    fn stale_maps_never_spawn_and_deletion_uses_the_salted_scenery_id() {
        struct Game(usize);
        impl GameLink for Game {
            fn has(&self, _: &str) -> bool {
                true
            }
            fn call(&mut self, method: &str, _: Value) -> Result<Value, String> {
                match method {
                    "edit.map" => Ok(
                        json!({"name":"incursion","session":{"kind":"local","writes":true},
                        "epoch":7,"at":{"phase":"gameplay"}}),
                    ),
                    "sim.spawn" => {
                        self.0 += 1;
                        Ok(json!({"object":"0xe2340012"}))
                    }
                    _ => panic!("unexpected {method}"),
                }
            }
        }
        let mut game = Game(0);
        assert!(spawn(&mut game, 6, "scen:tree", [0.; 3], 0.).is_err());
        assert_eq!(game.0, 0);
        let id = spawn(&mut game, 7, "scen:tree", [0.; 3], 0.).unwrap();
        assert_eq!(id.to_string(), "scenery.e2340012");
        assert_eq!(game.0, 1);
    }

    #[test]
    fn trees_scale_with_the_ground_over_them() {
        use super::super::place::{Design, Environment, Exit, Kind, Side, build};
        let names = available(&json!({"tags":[
            {"name":r"scenarios\objects\nature\trees\tree_redcedar\redcedar_m\redcedar_m"},
            {"name":r"scenarios\objects\nature\trees\tree_redalder\redalder_s\redalder_s"},
            {"name":r"scenarios\objects\nature\trees\tree_redalder\redalder_saplingm\redalder_saplingm"}
        ]})).unwrap();
        let mut sizes = std::collections::BTreeSet::new();
        for (index, environment) in [(2, Environment::Ridge), (3, Environment::Seafront), (4, Environment::Gorge)] {
            let place = build(index, &Design {
                environment: Some(environment),
                kind: match environment {
                    Environment::Seafront => Kind::Shore,
                    Environment::Gorge => Kind::Freight,
                    _ => Kind::Landing,
                },
                side: Side::North,
                shape: Some([128; 8]),
                exit: Exit::Pass,
                ..Default::default()
            }).unwrap();
            for (i, pos) in clump(&place, 128).into_iter().enumerate() {
                let over = overlook(&place, pos);
                let name = &names[species(&place, pos, &names, 128 + i)];
                sizes.insert(name.clone());
                if over > 7. {
                    assert!(name.ends_with(r"\redcedar_m"), "{environment:?} {pos:?}: {over}");
                } else if over > 3. {
                    assert!(!name.ends_with(r"\redalder_saplingm"), "{environment:?} {pos:?}: {over}");
                }
            }
        }
        assert!(sizes.len() >= 2, "{sizes:?}");
    }
}
