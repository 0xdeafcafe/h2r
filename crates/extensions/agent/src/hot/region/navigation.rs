//! Bind the active starter's native refs to the exact candidate collision
//! set. No wire field supplies a guest address, plane or sector number.
use super::{Changes, instances, patches};
use guest_layout::GuestMemory;
use pathfind::incursion::{self, Flight, Quad};
use serde::{Deserialize, Serialize};
use sim_collision::{
    hulls::Hull,
    layout,
    live_floor::{self, Floor, Snapshot, Source},
    patches::Set as Terrain,
};
use std::sync::{Arc, Mutex, Weak};
use tags::{
    collision::{BSP_STRIDES, Bsp},
    pathfinding::PathfindingData,
};

type Point = [f32; 3];
const EPS: f32 = 0.002;
const SEGMENT_BSP: u32 = 0x004e_0340;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    index: u8,
    y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Walk {
    pub index: u8,
    pub y: i32,
    pub generation: u64,
    pub surfaces: [u16; 5],
    pub sectors: [u16; 5],
    pub start: Point,
    pub deck: Point,
    pub below: Point,
    pub crew: Point,
    pub defender: Point,
}

// The physical publisher retires its snapshot on any standalone edit or
// map reset. A receipt must refer to the current allocation, even on reuse
// of identical geometry, slots and guest addresses.
static WALKS: Mutex<Option<(Weak<Snapshot>, Vec<Walk>)>> = Mutex::new(None);

fn current(epoch: u64) -> Vec<Walk> {
    let Some(snapshot) = live_floor::current().filter(|s| s.epoch == epoch) else {
        return Vec::new();
    };
    let held = WALKS.lock().unwrap_or_else(|e| e.into_inner());
    held.as_ref()
        .filter(|(key, _)| key.ptr_eq(&Arc::downgrade(&snapshot)))
        .map(|(_, walks)| walks.clone())
        .unwrap_or_default()
}

pub fn walk(map_epoch: u64, index: u8) -> Option<Walk> {
    current(map_epoch).into_iter().find(|w| w.index == index)
}

struct Loaded {
    structure: u32,
    bsp: u32,
    pf: PathfindingData,
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

impl Loaded {
    fn read(g: &dyn GuestMemory) -> Result<Self, String> {
        let read = |addr, buf: &mut [u8]| {
            g.read(addr, buf)
                .map_err(|e| format!("reading flight data: {e:?}"))
        };
        let get = |addr| {
            g.u32(addr)
                .map_err(|e| format!("reading active BSP: {e:?}"))
        };
        let structure = get(layout::ACTIVE_STRUCTURE)?;
        let bsp = get(SEGMENT_BSP)?;
        let mut root = [0; 0x148];
        read(structure, &mut root)?;
        if structure == 0
            || bsp == 0
            || g.u16(layout::BSP_INDEX).ok() != Some(0)
            || word(&root, 0x14) != 1
            || word(&root, 0x18) != bsp
            || word(&root, 0xc4) != 1
            || word(&root, 0x140) != 0
        {
            return Err("expected active Incursion structure and Open navigation".into());
        }

        // Rebase the eight checked arrays into a small bounded payload for
        // the normal decoder. Nothing here writes into the active map.
        const BASE: u32 = 0x1000;
        let mut bytes = vec![0; Bsp::STRUCTURE_SIZE];
        read(bsp, &mut bytes)?;
        for (i, stride) in BSP_STRIDES.into_iter().enumerate() {
            let at = i * 8;
            let n = word(&bytes, at) as usize;
            if n == 0 {
                continue;
            }
            let ptr = word(&bytes, at + 4);
            if n > 4096 || ptr == 0 {
                return Err("unexpected Incursion collision block".into());
            }
            let start = bytes.len();
            bytes.resize(start + n * stride, 0);
            read(ptr, &mut bytes[start..])?;
            bytes[at + 4..at + 8].copy_from_slice(&(BASE + start as u32).to_le_bytes());
        }
        let collision = Bsp::decode_structure(&bytes, BASE, 0).map_err(|e| e.to_string())?;
        let pf = incursion::tables(&collision, word(&root, 8))?;
        // Compare every generated child against the *loaded* pathfinding
        // element. In particular a perfectly valid severed link must fail.
        let expected = pathfind::build::element(&pf)?;
        let mut loaded = [0; PathfindingData::SIZE];
        read(word(&root, 0xc8), &mut loaded)?;
        for f in expected.fixups {
            let map::build::FixupKind::Block { count, child } = f.kind else {
                return Err("unexpected native flight fixup".into());
            };
            let at = f.offset as usize;
            if word(&loaded, at) != count {
                return Err("wrong native flight block count".into());
            }
            let mut rows = vec![0; child.bytes.len()];
            read(word(&loaded, at + 4), &mut rows)?;
            if rows != child.bytes {
                return Err(format!(
                    "native flight block {at:#x} differs from collision"
                ));
            }
            loaded[at..at + 8].fill(0);
        }
        if loaded.as_slice() != expected.bytes {
            return Err("unexpected native flight header".into());
        }
        Ok(Self { structure, bsp, pf })
    }
}

fn top(hull: &Hull, q: &Quad) -> Option<[f32; 4]> {
    let distance = |[a, b, c, d]: [f32; 4], [x, y, z]: Point| a * x + b * y + c * z - d;
    if hull.planes.len() < 4
        || !hull
            .planes
            .iter()
            .all(|&p| q.iter().all(|&v| distance(p, v) <= EPS))
    {
        return None;
    }
    hull.planes
        .iter()
        .copied()
        .find(|&p| p[2] > 0.7 && q.iter().all(|&v| distance(p, v).abs() <= EPS))
}

fn foundation(grids: &Terrain, start: Point, end: Point) -> Result<(), String> {
    for i in (start[0] * 2.).floor() as i32..(end[0] * 2.).ceil() as i32 {
        for j in (start[1] * 2.).floor() as i32..(end[1] * 2.).ceil() as i32 {
            let at = [i.div_euclid(64), j.div_euclid(64)];
            let grid = grids
                .slot_at(at)
                .and_then(|s| grids.grid(s))
                .ok_or("missing flight patch")?;
            let (c, r) = (i.rem_euclid(64) as usize, j.rem_euclid(64) as usize);
            if grid.hole(c, r)
                || grid
                    .triangles(c, r)
                    .iter()
                    .flatten()
                    .any(|v| v[2] != start[2])
            {
                return Err(format!("broken flight foundation at {at:?} cell {c},{r}"));
            }
        }
    }
    Ok(())
}

fn bind(
    req: Request,
    flight: Flight,
    grids: &Terrain,
    hulls: &[Hull],
    names: &[&str],
) -> Result<(Walk, Vec<Floor>), String> {
    let q = flight.quads;
    foundation(grids, q[0][0], q[4][2])?;
    let y = req.y as f32;
    let centre = |[x, _, z]: Point| [x, y, z];
    let bed = q[0][0][2];
    let landing_z = q[3][0][2];
    let deck_x = q[3][1][0] - 1.;
    let below = [deck_x, y, q[4][0][2]];
    let mut floors: Vec<_> = (0..5)
        .map(|i| Floor {
            surface: flight.surfaces[i],
            quad: q[i],
            faces: Vec::new(),
        })
        .collect();
    for f in &mut floors[..2] {
        let at = [f.quad[0][0], y].map(|n| (n / 32.).floor() as i32);
        f.faces.push((Source::Patch(at), [0., 0., 1., bed]));
    }
    let prefix = format!("live.{}.", req.index);
    for (i, h) in hulls.iter().enumerate() {
        if incursion::blocks_walk(&h.planes, centre(q[4][0]), centre(q[4][1]))
            || q[..4]
                .iter()
                .any(|f| incursion::blocks_walk(&h.planes, centre(f[0]), centre(f[1])))
        {
            return Err(format!("{} blocks flight clearance", names[i]));
        }
        let Some(name) = names[i].strip_prefix(&prefix) else {
            continue;
        };
        let source = Source::Hull(i);
        match name {
            "walk:0" | "walk:1" | "stores_floor:0" => {
                let k = match name {
                    "walk:0" => 2,
                    "walk:1" => 3,
                    _ => 4,
                };
                if let Some(plane) = top(h, &q[k]) {
                    floors[k].faces.push((source, plane));
                }
            }
            _ => {}
        }
    }
    if floors[2..].iter().any(|f| f.faces.is_empty()) {
        return Err("missing native ramp, dispatch or stores face".into());
    }
    // Only the authored paint and control plate can stand in for their
    // supporting floor. Both must still win the real nearest-hit test.
    for (i, h) in hulls.iter().enumerate() {
        let Some(name) = names[i].strip_prefix(&prefix) else {
            continue;
        };
        let (range, z) = if name.starts_with("crossing:") {
            (0..2, bed + 0.051)
        } else if name.starts_with("control_port:") {
            (3..4, landing_z + 0.018)
        } else {
            continue;
        };
        for &plane in &h.planes {
            if plane[2] > 0.9999 && (plane[3] - z).abs() <= EPS {
                for k in range.clone() {
                    floors[k].faces.push((Source::Hull(i), plane));
                }
            }
        }
    }
    let sample = |k: usize, [x, y, z]: Point| -> Result<Point, String> {
        let hit = live_floor::nearest(Some(hulls), Some(grids), [x, y, z + 0.5], [0., 0., -4.], 1.)
            .ok_or("missing floor hit")?;
        let point = [x, y, z + 0.5 - 4. * hit.1.fraction];
        if !floors[k].matches(hit, point) {
            return Err(format!("unbound flight hit at {point:?}"));
        }
        Ok(point)
    };
    let start = sample(0, [q[0][0][0] + 1., y, bed])?;
    sample(1, [q[1][0][0] + 1., y, bed])?;
    sample(2, [(q[2][0][0] + q[2][1][0]) * 0.5, y, (bed + landing_z) * 0.5])?;
    let deck = sample(3, [deck_x, y, landing_z])?;
    let below = sample(4, below)?;
    let [ramp, landing] = incursion::posts(&q);
    let crew = sample(2, ramp)?;
    let defender = sample(3, landing)?;
    for (i, point) in incursion::checked_posts(landing) {
        let post = sample(incursion::defender_surface(i), point)?;
        let from = if incursion::defender_surface(i) == 4 { below } else { crew };
        if hulls
            .iter()
            .any(|h| incursion::obscures_posts(&h.planes, [from, post]))
        {
            return Err("blocked native post sightline".into());
        }
    }
    Ok((
        Walk {
            index: req.index,
            y: req.y,
            generation: 0,
            surfaces: flight.surfaces,
            sectors: flight.sectors,
            start,
            deck,
            below,
            crew,
            defender,
        },
        floors,
    ))
}

fn web(changes: &Changes) -> Option<&str> {
    let [id] = changes.remove_instances.as_slice() else {
        return None;
    };
    (changes.walk.is_none()
        && changes.instances.is_empty()
        && changes.patches.is_empty()
        && changes.remove_patches.is_empty()
        && ((0..4).any(|p| (0..3).any(|i| id == &format!("live.{p}.web.{i}:0")))
            || (1..=4).any(|p| id == &format!("live.{p}.shutter:0"))))
    .then_some(id.as_str())
}

pub(super) struct Pending {
    loaded: Loaded,
    requests: Vec<(Request, Option<Walk>)>,
}

impl Pending {
    pub(super) fn read(
        g: &dyn GuestMemory,
        epoch: u64,
        changes: &Changes,
    ) -> Result<Option<Self>, String> {
        let mut requests = Vec::new();
        if let Some(req) = changes.walk {
            // Validate the request even if a previous solve already left a
            // floor here. Every new binding needs its own published input.
            let q = incursion::quads(req.index, req.y)?;
            let index = req.index;
            for x in (q[0][0][0] as i32 / 32)..=(q[3][1][0] as i32 / 32) {
                let y = req.y.div_euclid(32);
                let id = format!("live.{index}.ground.{x}.{y}");
                if !changes
                    .patches
                    .iter()
                    .any(|p| p.id == id && p.solid && p.grid.at == [x, y])
                {
                    return Err(format!("walk requires solid {id}"));
                }
            }
            for part in ["walk:0", "walk:1", "stores_floor:0"] {
                let id = format!("live.{index}.{part}");
                if !changes.instances.iter().any(|i| i.id == id) {
                    return Err(format!("walk requires {id}"));
                }
            }
            requests.push((req, None));
        }
        // Only a checked flight or a single portal or shutter cut carries
        // earlier generations forward. Rebuild the hull indices in either
        // case. Any other geometry transaction retires the bindings.
        if changes.walk.is_some() || web(changes).is_some() {
            for w in current(epoch) {
                if changes.walk.is_some_and(|r| r.index == w.index) {
                    continue;
                }
                requests.push((
                    Request {
                        index: w.index,
                        y: w.y,
                    },
                    Some(w),
                ));
            }
        }
        if requests.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self {
            loaded: Loaded::read(g)?,
            requests,
        }))
    }

    pub(super) fn check(
        self,
        ground: &patches::Set,
        built: &instances::Set,
    ) -> Result<Prepared, String> {
        let grids = Terrain::new().with(&patches::collision_grids(ground));
        let hulls = instances::collision_hulls(built);
        let names: Vec<_> = built
            .iter()
            .flat_map(|i| {
                i.hulls
                    .iter()
                    .filter(|h| !h.planes.is_empty())
                    .map(move |_| i.id.as_str())
            })
            .collect();
        let mut prepared = Prepared {
            structure: self.loaded.structure,
            bsp: self.loaded.bsp,
            walks: Vec::new(),
            floors: Vec::new(),
        };
        for (req, previous) in self.requests {
            let flight = incursion::flight(&self.loaded.pf, req.index, req.y)?;
            let (mut walk, floors) = bind(req, flight, &grids, &hulls, &names)?;
            if let Some(old) = previous {
                walk.generation = old.generation;
                if walk != old {
                    return Err("existing native flight changed during region commit".into());
                }
            }
            prepared.floors.extend(floors);
            prepared.walks.push(walk);
        }
        Ok(prepared)
    }
}

pub(super) struct Prepared {
    structure: u32,
    bsp: u32,
    walks: Vec<Walk>,
    floors: Vec<Floor>,
}

impl Prepared {
    // Only the exact, remeasured walks in Pending::check keep a generation.
    // A replacement for the same site gets its new nonce at publication.
    pub(super) fn retains_walk(&self) -> bool {
        self.walks.iter().any(|w| w.generation != 0)
    }
}

pub(super) fn publish(prepared: Option<Prepared>, epoch: u64, nonce: u64) -> Option<Walk> {
    let mut held = WALKS.lock().unwrap_or_else(|e| e.into_inner());
    *held = None;
    let Some(mut prepared) = prepared else {
        live_floor::publish(epoch, 0, 0, Vec::new());
        return None;
    };
    let snapshot = live_floor::publish(epoch, prepared.structure, prepared.bsp, prepared.floors)?;
    let result = prepared
        .walks
        .iter_mut()
        .find(|w| w.generation == 0)
        .map(|w| {
            w.generation = nonce;
            *w
        });
    *held = Some((Arc::downgrade(&snapshot), prepared.walks));
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use serde_json::json;
    use sim_collision::patches::Grid;

    fn loaded() -> (FakeGuest, u32) {
        let mut bsp = Bsp::default();
        pathfind::corridor::append_quads(
            &mut bsp,
            &[[[0., 0., 0.], [2., 0., 0.], [2., 2., 0.], [0., 2., 0.]]],
            0,
        )
        .unwrap();
        incursion::append(&mut bsp).unwrap();
        let pf = incursion::tables(&bsp, 17).unwrap();
        let block = pathfind::build::element(&pf).unwrap();
        let mut guest = FakeGuest::new();
        let (root, collision, nav) = (0x10000, 0x20000, 0x30000);
        guest
            .put_u16(layout::BSP_INDEX, 0)
            .put_u32(layout::ACTIVE_STRUCTURE, root)
            .put_u32(SEGMENT_BSP, collision)
            .put_u32(root + 8, 17)
            .put_u32(root + 0x14, 1)
            .put_u32(root + 0x18, collision)
            .put_u32(root + 0xc4, 1)
            .put_u32(root + 0xc8, nav)
            .put(collision, &bsp.encode_blocks(collision))
            .put(nav, &block.bytes);
        let mut next = nav + 0x100;
        let mut links = 0;
        for f in block.fixups {
            let map::build::FixupKind::Block { count, child } = f.kind else {
                panic!("expected data block");
            };
            guest
                .put_u32(nav + f.offset, count)
                .put_u32(nav + f.offset + 4, next)
                .put(next, &child.bytes);
            if f.offset == 8 {
                links = next;
            }
            next += child.bytes.len() as u32;
        }
        (guest, links)
    }

    #[test]
    fn loaded_link_and_surface_are_required() {
        let (mut guest, links) = loaded();
        let loaded = Loaded::read(&guest).unwrap();
        let portal = loaded
            .pf
            .links
            .iter()
            .position(|l| l.right_sector != u16::MAX)
            .unwrap();
        guest.put_u16(links + 16 * portal as u32 + 14, u16::MAX);
        assert!(Loaded::read(&guest).is_err());
        guest.put_u16(
            links + 16 * portal as u32 + 14,
            loaded.pf.links[portal].right_sector,
        );
        let surfaces = guest.u32(loaded.bsp + 0x2c).unwrap();
        guest.put_u8(surfaces + 8 + 4, 1);
        assert!(Loaded::read(&guest).is_err());
    }

    fn slab(x: f32, end: f32, z: f32, top: f32) -> Hull {
        floor_slab(23., x, end, z, top)
    }

    fn floor_slab(y: f32, x: f32, end: f32, z: f32, top: f32) -> Hull {
        let slope = (top - z) / (end - x);
        let n = slope.hypot(1.);
        Hull {
            planes: vec![
                [-1., 0., 0., -x],
                [1., 0., 0., end],
                [0., -1., 0., 1. - y],
                [0., 1., 0., 1. + y],
                [-slope / n, 0., 1. / n, (z - slope * x) / n],
                [slope / n, 0., -1. / n, (-z + slope * x + 0.3) / n],
            ],
        }
    }

    #[test]
    fn every_profile_binds_its_own_patch_seam_ramp_and_both_storeys() {
        let pf = Loaded::read(&loaded().0).unwrap().pf;
        for index in 1..=4 {
            for offset in incursion::OFFSETS {
                let req = Request { index, y: offset };
                let flight = incursion::flight(&pf, index, offset).unwrap();
                let (turn, bed, rise) = incursion::profile(offset).unwrap();
                let x = 224. + 256. * f32::from(index - 1) + turn;
                let y = offset as f32;
                let top = bed + rise;
                let cells = (x as i32 / 32..=(x as i32 + 60) / 32)
                    .map(|column| {
                        let at = [column, offset.div_euclid(32)];
                        Arc::new(Grid::new(at, (bed * 512.) as i32, vec![0; 65 * 65], [0; 64]).unwrap())
                    })
                    .collect::<Vec<_>>();
                let ground = Terrain::new().with(&cells);
                let hulls = [
                    floor_slab(y, x + 6., x + 42., bed, top),
                    floor_slab(y, x + 42., x + 64., top, top),
                    floor_slab(y, x + 46., x + 64., bed + 0.03, bed + 0.03),
                ];
                let names = ["walk:0", "walk:1", "stores_floor:0"]
                    .map(|part| format!("live.{index}.{part}"));
                let names = names.each_ref().map(String::as_str);
                let (walk, _) = bind(req, flight, &ground, &hulls, &names)
                    .unwrap_or_else(|e| panic!("slot {index}, offset {offset}: {e}"));
                assert_eq!(walk.start, [x + 1., y, bed]);
                assert_eq!(walk.deck, [x + 54., y, top]);
                assert_eq!(walk.defender, [x + 52., y, top]);
                assert!((walk.below[2] - bed - 0.03).abs() < EPS);
                assert!((walk.crew[2] - top + 0.4375).abs() < EPS);
            }
        }
    }

    #[test]
    fn actual_winners_bind_both_storeys_and_reindex_after_web_removal() {
        let req = Request { index: 1, y: 23 };
        let pf = Loaded::read(&loaded().0).unwrap().pf;
        let flight = incursion::flight(&pf, 1, 23).unwrap();
        let cells = (8..=10)
            .map(|x| Arc::new(Grid::new([x, 0], 2048, vec![0; 65 * 65], [0; 64]).unwrap()))
            .collect::<Vec<_>>();
        let ground = Terrain::new().with(&cells);
        let hulls = [
            slab(213., 215., 5., 5.),
            slab(286., 292., 4.051, 4.051),
            slab(292., 328., 4., 7.5),
            slab(328., 350., 7.5, 7.5),
            slab(330., 350., 4.03, 4.03),
            slab(339., 342., 7.518, 7.518),
        ];
        let names = [
            "live.0.web.0:0",
            "live.1.crossing:0",
            "live.1.walk:0",
            "live.1.walk:1",
            "live.1.stores_floor:0",
            "live.1.control_port:0",
        ];
        let (before, old) = bind(req, flight, &ground, &hulls, &names).unwrap();
        let (after, floors) = bind(req, flight, &ground, &hulls[1..], &names[1..]).unwrap();
        assert_eq!(before, after);
        let mut prepared = Prepared { structure: 0, bsp: 0, walks: vec![after], floors: vec![] };
        assert!(!prepared.retains_walk());
        prepared.walks.push(Walk { generation: 11, ..before });
        assert!(prepared.retains_walk());
        assert!((after.start[2] - 4.051).abs() < EPS && (after.deck[2] - 7.518).abs() < EPS);
        assert!((after.below[2] - 4.03).abs() < EPS);
        assert_eq!(after.crew[..2], [323.5, 23.]);
        assert!((after.crew[2] - 7.0625).abs() < EPS);
        assert_eq!(after.defender, [338., 23., 7.5]);
        assert!(
            hulls
                .iter()
                .any(|h| incursion::obscures_posts(&h.planes, [after.start, after.deck]))
        );
        // A thin unbound plate can pass walking clearance but cannot
        // replace a measured post on the ramp.
        let mut plated = hulls.clone();
        plated[0] = slab(323.4, 323.6, 7.1, 7.1);
        assert!(
            bind(req, flight, &ground, &plated, &names)
                .unwrap_err()
                .contains("unbound flight hit")
        );
        plated[0] = slab(331.9, 332.1, 7.55, 7.55);
        assert!(
            bind(req, flight, &ground, &plated, &names)
                .unwrap_err()
                .contains("unbound flight hit")
        );
        plated[0] = slab(344.9, 345.1, 4.08, 4.08);
        assert!(bind(req, flight, &ground, &plated, &names).unwrap_err().contains("unbound flight hit"));
        let hit = live_floor::nearest(
            Some(&hulls[1..]),
            Some(&ground),
            [287., 23., 4.5],
            [0., 0., -4.],
            1.,
        )
        .unwrap();
        assert!(floors[0].matches(hit, after.start));
        assert!(!old[0].matches(hit, after.start));
        assert!(!floors[0].matches(hit, [287., 24., 4.051]));
        assert!(!floors[1].matches(hit, after.start));
        assert!(
            bind(
                req,
                flight,
                &Terrain::new().with(&cells[1..]),
                &hulls,
                &names
            )
            .is_err()
        );
        let mut blocked = hulls.clone();
        blocked[0] = slab(311., 312., 6.5, 6.5);
        assert!(bind(req, flight, &ground, &blocked, &names).is_err());
        let mut missing = names;
        missing[2] = "live.1.unrelated:0";
        assert!(bind(req, flight, &ground, &hulls, &missing).is_err());
    }

    #[test]
    fn only_a_pure_known_portal_or_shutter_delta_qualifies_for_rebinding() {
        let edit = |v| {
            serde_json::from_value::<super::super::Wire>(v)
                .unwrap()
                .check()
                .unwrap()
        };
        for p in 0..4 {
            for i in 0..3 {
                let id = format!("live.{p}.web.{i}:0");
                let changes = edit(json!({"remove_instances":[id]}));
                assert_eq!(web(&changes), Some(id.as_str()));
            }
        }
        for i in 1..=4 {
            let id = format!("live.{i}.shutter:0");
            let changes = edit(json!({"remove_instances":[id]}));
            assert_eq!(web(&changes), Some(id.as_str()));
        }
        for v in [
            json!({"remove_instances":["live.0.shutter:0"]}),
            json!({"remove_instances":["live.1.shutter:0","live.1.walk:0"]}),
            json!({"remove_instances":["live.2.walk:0"]}),
            json!({"remove_instances":["live.2.web.3:0"]}),
            json!({"remove_instances":["live.2.web.0:0"],"remove_patches":["ground"]}),
        ] {
            assert_eq!(web(&edit(v)), None);
        }
    }
}
