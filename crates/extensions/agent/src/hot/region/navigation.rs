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

mod beach;
mod lookout;
mod road;
pub use beach::Beach;
pub use road::Join;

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
    /// Optional player equipment post at the top of the climb.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lookout_cache: Option<Point>,
    /// Separate offshore component at the foot of the climb.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub beach: Option<Beach>,
    /// The second offshore component, on a 96 or 128 wu island's plain.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camp: Option<Beach>,
}

// The physical publisher retires its snapshot on any standalone edit or
// map reset. A receipt must refer to the current allocation, even on reuse
// of identical geometry, slots and guest addresses.
#[derive(Default, Clone)]
struct Routes {
    walks: Vec<Walk>,
    joins: Vec<Join>,
}

static ROUTES: Mutex<Option<(Weak<Snapshot>, Routes)>> = Mutex::new(None);

fn current(epoch: u64) -> Routes {
    let Some(snapshot) = live_floor::current().filter(|s| s.epoch == epoch) else {
        return Routes::default();
    };
    let held = ROUTES.lock().unwrap_or_else(|e| e.into_inner());
    held.as_ref()
        .filter(|(key, _)| key.ptr_eq(&Arc::downgrade(&snapshot)))
        .map(|(_, routes)| routes.clone())
        .unwrap_or_default()
}

pub fn walk(map_epoch: u64, index: u8) -> Option<Walk> {
    current(map_epoch)
        .walks
        .into_iter()
        .find(|w| w.index == index)
}

pub fn joins(map_epoch: u64) -> Vec<Join> {
    current(map_epoch).joins
}

struct Loaded {
    bsp_index: i16,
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
        let bsp_index = g
            .u16(layout::BSP_INDEX)
            .map_err(|e| format!("reading BSP index: {e:?}"))? as i16;
        let mut root = [0; 0x148];
        read(structure, &mut root)?;
        if structure == 0
            || bsp == 0
            || bsp_index < 0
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
        Ok(Self {
            bsp_index,
            structure,
            bsp,
            pf,
        })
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
    sample(
        2,
        [(q[2][0][0] + q[2][1][0]) * 0.5, y, (bed + landing_z) * 0.5],
    )?;
    let deck = sample(3, [deck_x, y, landing_z])?;
    let below = sample(4, below)?;
    let [ramp, landing] = incursion::posts(&q);
    let crew = sample(2, ramp)?;
    let defender = sample(3, landing)?;
    for (i, point) in incursion::checked_posts(landing) {
        let post = sample(incursion::defender_surface(i), point)?;
        let from = if incursion::defender_surface(i) == 4 {
            below
        } else {
            crew
        };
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
            lookout_cache: lookout::post(req, &prefix, grids, hulls, names),
            beach: None,
            camp: None,
        },
        floors,
    ))
}

pub(super) struct Pending {
    loaded: Loaded,
    requests: Vec<(Request, Option<Walk>)>,
    previous_joins: Vec<Join>,
}

impl Pending {
    pub(super) fn read(
        g: &dyn GuestMemory,
        epoch: u64,
        changes: &Changes,
    ) -> Result<Option<Self>, String> {
        let Some(pending) = Self::prepare(g, changes, current(epoch))? else {
            return Ok(None);
        };
        let loaded = &pending.loaded;
        if live_floor::current().is_some_and(|s| {
            s.epoch == epoch && !s.active(loaded.bsp_index, loaded.structure, loaded.bsp)
        }) {
            return Err("live navigation belongs to a different active structure".into());
        }
        Ok(Some(pending))
    }

    fn prepare(
        g: &dyn GuestMemory,
        changes: &Changes,
        routes: Routes,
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
        // A section can arrive in multiple edits. Remeasure every surviving
        // strip, including after unrelated insertions which renumber hulls.
        for w in routes.walks {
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
        if requests.is_empty() && routes.joins.is_empty() {
            // Ordinary traversal has no Open kit. Only look for its tables
            // when adding generated terrain or exposing a passage.
            if !road::candidate(changes) {
                return Ok(None);
            }
            let read = |at| g.u32(at).map_err(|e| format!("reading active BSP: {e:?}"));
            let structure = read(layout::ACTIVE_STRUCTURE)?;
            if structure == 0 || read(structure.checked_add(0xc4).ok_or("bad active BSP")?)? == 0 {
                return Ok(None);
            }
        }
        let loaded = Loaded::read(g)?;
        Ok(Some(Self {
            loaded,
            requests,
            previous_joins: routes.joins,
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
            bsp_index: self.loaded.bsp_index,
            structure: self.loaded.structure,
            bsp: self.loaded.bsp,
            walks: Vec::new(),
            joins: Vec::new(),
            floors: Vec::new(),
        };
        for (req, previous) in self.requests {
            if previous.is_some() && !road::resident(ground, req.index) {
                // Whole-section retirement. A partial cut must still pass
                // all support checks and cannot discard a live generation.
                continue;
            }
            let flight = incursion::flight(&self.loaded.pf, req.index, req.y)?;
            let (mut walk, floors) = bind(req, flight, &grids, &hulls, &names)?;
            prepared.floors.extend(floors);
            if let Some((patrol, saddle)) = beach::bind(
                req,
                walk.lookout_cache,
                &self.loaded.pf,
                ground,
                &grids,
                &hulls,
                &names,
            )? {
                walk.beach = Some(patrol);
                prepared.floors.extend(saddle);
                if let Some((camp, floors)) =
                    beach::camp(req, &self.loaded.pf, ground, &grids, &hulls)?
                {
                    walk.camp = Some(camp);
                    prepared.floors.extend(floors);
                }
            }
            if let Some(old) = previous {
                walk.generation = old.generation;
                if walk != old {
                    return Err("existing native flight changed during region commit".into());
                }
            }
            prepared.walks.push(walk);
        }
        for index in 1..=incursion::JOINS {
            let old = self.previous_joins.iter().any(|j| j.index == index);
            if let Some((join, floors)) = road::bind(
                index,
                old,
                &self.loaded,
                ground,
                built,
                &grids,
                &hulls,
                &names,
            )? {
                prepared.floors.extend(floors);
                prepared.joins.push(join);
            }
        }
        Ok(prepared)
    }
}

pub(super) struct Prepared {
    bsp_index: i16,
    structure: u32,
    bsp: u32,
    walks: Vec<Walk>,
    joins: Vec<Join>,
    floors: Vec<Floor>,
}

impl Prepared {
    pub(super) fn joins(&self) -> &[Join] {
        &self.joins
    }

    // Only the exact, remeasured walks in Pending::check keep a generation.
    // A replacement for the same site gets its new nonce at publication.
    pub(super) fn retains_walk(&self) -> bool {
        self.walks.iter().any(|w| w.generation != 0)
    }
}

pub(super) fn publish(prepared: Option<Prepared>, epoch: u64, nonce: u64) -> Option<Walk> {
    let mut held = ROUTES.lock().unwrap_or_else(|e| e.into_inner());
    *held = None;
    let Some(mut prepared) = prepared else {
        live_floor::publish(epoch, -1, 0, 0, Vec::new());
        return None;
    };
    let snapshot = live_floor::publish(
        epoch,
        prepared.bsp_index,
        prepared.structure,
        prepared.bsp,
        prepared.floors,
    )?;
    let result = prepared
        .walks
        .iter_mut()
        .find(|w| w.generation == 0)
        .map(|w| {
            w.generation = nonce;
            *w
        });
    *held = Some((
        Arc::downgrade(&snapshot),
        Routes {
            walks: prepared.walks,
            joins: prepared.joins,
        },
    ));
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
                        Arc::new(
                            Grid::new(at, (bed * 512.) as i32, vec![0; 65 * 65], [0; 64]).unwrap(),
                        )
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
        let mut prepared = Prepared {
            bsp_index: 0,
            structure: 0,
            bsp: 0,
            walks: vec![after],
            joins: vec![],
            floors: vec![],
        };
        assert!(!prepared.retains_walk());
        prepared.walks.push(Walk {
            generation: 11,
            ..before
        });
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
        assert!(
            bind(req, flight, &ground, &plated, &names)
                .unwrap_err()
                .contains("unbound flight hit")
        );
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

    fn ground(index: u8, at: [i32; 2], bed: i32) -> patches::Patch {
        let [x, y] = at;
        patches::Patch {
            id: format!("live.{index}.ground.{x}.{y}"),
            grid: Arc::new(Grid::new(at, bed * 512, vec![0; 65 * 65], [0; 64]).unwrap()),
            materials: vec!["dev".into()],
            weights: None,
            solid: true,
            reveal: 1.,
        }
    }

    fn component(name: &str, body: Hull) -> instances::Instance {
        instances::Instance {
            id: name.into(),
            light: "quick".into(),
            hulls: vec![instances::Hull {
                faces: Vec::new(),
                planes: body.planes,
            }],
        }
    }

    fn saddle(req: Request) -> [patches::Patch; 2] {
        incursion::beach_quads(req.index, req.y).unwrap().map(|q| {
            let [x, y, z] = q[0];
            let at = [x, y].map(|v| (v / 32.).floor() as i32);
            let mut patch = ground(req.index, at, 0);
            Arc::make_mut(&mut patch.grid).z0 = (z * 512.) as i32;
            patch
        })
    }

    #[test]
    fn native_beach_binds_only_the_two_offshore_sectors_on_both_banks() {
        use bots::nav::{Build, NavMesh};
        let pf = Loaded::read(&loaded().0).unwrap().pf;
        let mesh = NavMesh::from_pathfinding(&pf, &Build::default());
        for index in 1..=4 {
            for y in incursion::BEACH_OFFSETS {
                let req = Request { index, y };
                let mut terrain = patches::Set::default();
                terrain.put_all(saddle(req).into()).unwrap();
                let grids = Terrain::new().with(&patches::collision_grids(&terrain));
                let origin = 224. + 256. * f32::from(index - 1);
                let cache = agent_proto::hot::lookout_path(origin, y.signum() as f32)[12];
                let bind = |post| beach::bind(req, post, &pf, &terrain, &grids, &[], &[]).unwrap();
                assert!(bind(None).is_none());
                let (beach, floors) = bind(Some(cache)).unwrap();
                assert_eq!(beach.posts, incursion::beach_posts(index, y).unwrap());
                let [west, east] = beach.sectors.map(u32::from);
                assert!(mesh.corridor(west, east).is_some());
                assert!(mesh.corridor(east, west).is_some());
                let mainland = incursion::flight(&pf, index, y).unwrap();
                let land = u32::from(mainland.sectors[0]);
                assert!(mesh.corridor(land, west).is_none());
                assert!(mesh.corridor(east, land).is_none());
                let [cx, _, z] = floors[1].quad[0];
                let seam = [cx, beach.posts[0][1], z];
                for (i, p) in beach.posts.into_iter().chain([seam]).enumerate() {
                    let hit = live_floor::nearest(
                        None,
                        Some(&grids),
                        [p[0], p[1], z + 0.5],
                        [0., 0., -1.],
                        1.,
                    )
                    .unwrap();
                    let floor = floors.iter().find(|f| f.matches(hit, p)).unwrap();
                    if i < beach.posts.len() {
                        assert_eq!(floor.surface, beach.surfaces[i % 2]);
                        assert_eq!(mesh.locate(p, 0.25), Some(u32::from(beach.sectors[i % 2])));
                    }
                }
            }
        }
    }

    #[test]
    fn native_beach_rejects_partial_support_and_obstacles_between_posts() {
        let req = Request { index: 2, y: 56 };
        let pf = Loaded::read(&loaded().0).unwrap().pf;
        let cache = Some(agent_proto::hot::lookout_path(480., 1.)[12]);
        let bind = |patches: Vec<patches::Patch>, hulls: &[Hull]| {
            let mut terrain = patches::Set::default();
            terrain.put_all(patches).unwrap();
            let grids = Terrain::new().with(&patches::collision_grids(&terrain));
            beach::bind(req, cache, &pf, &terrain, &grids, hulls, &[]).unwrap()
        };
        let [west, _] = saddle(req);
        assert!(bind(vec![west], &[]).is_none());
        let mut wrong_slot = saddle(req);
        wrong_slot[1].id = "live.1.ground.19.11".into();
        assert!(bind(wrong_slot.into(), &[]).is_none());
        let mut hole = saddle(req);
        Arc::make_mut(&mut hole[0].grid).holes[53] = 1 << 53;
        assert!(bind(hole.into(), &[]).is_none());
        let mut bump = saddle(req);
        let grid = Arc::make_mut(&mut bump[1].grid);
        grid.heights[57 * 65 + 1] = 1;
        grid.max = 1;
        assert!(bind(bump.into(), &[]).is_none());
        // A thin ledge touching the outer corner and a flush plate at the
        // portal each miss every post. Neither may steal a terrain hit.
        for body in [
            floor_slab(377.51, 602.51, 602.52, 4.5, 4.5),
            floor_slab(381., 607.99, 608.01, 2.5, 2.5),
        ] {
            assert!(bind(saddle(req).into(), &[body]).is_none());
        }
        let clear = floor_slab(381., 607.99, 608.01, 4.6, 4.6);
        assert!(bind(saddle(req).into(), &[clear]).is_some());
    }

    fn camp_floor(req: Request) -> [patches::Patch; 2] {
        incursion::camp_quads(req.index, req.y).unwrap().map(|q| {
            let [x, y, z] = q[0];
            let at = [x, y].map(|v| (v / 32.).floor() as i32);
            let mut patch = ground(req.index, at, 0);
            Arc::make_mut(&mut patch.grid).z0 = (z * 512.) as i32;
            patch
        })
    }

    #[test]
    fn native_camp_binds_its_own_two_sectors_and_needs_the_island_ground() {
        use bots::nav::{Build, NavMesh};
        let pf = Loaded::read(&loaded().0).unwrap().pf;
        let mesh = NavMesh::from_pathfinding(&pf, &Build::default());
        for index in 1..=4 {
            for y in incursion::BEACH_OFFSETS {
                let req = Request { index, y };
                let bind = |patches: Vec<patches::Patch>, hulls: &[Hull]| {
                    let mut terrain = patches::Set::default();
                    terrain.put_all(patches).unwrap();
                    let grids = Terrain::new().with(&patches::collision_grids(&terrain));
                    beach::camp(req, &pf, &terrain, &grids, hulls).unwrap()
                };
                // A 64 wu island has no patches at the camp.
                assert!(bind(saddle(req).into(), &[]).is_none());
                let (camp, floors) = bind(camp_floor(req).into(), &[]).unwrap();
                assert_eq!(camp.posts, incursion::camp_posts(index, y).unwrap());
                assert!(!camp.causeway);
                let [west, east] = camp.sectors.map(u32::from);
                assert!(mesh.corridor(west, east).is_some());
                let beach = incursion::beach(&pf, index, y).unwrap();
                assert!(mesh.corridor(west, u32::from(beach.sectors[1])).is_none());
                for (i, p) in camp.posts.into_iter().enumerate() {
                    assert_eq!(mesh.locate(p, 0.25), Some(u32::from(camp.sectors[i % 2])));
                    assert_eq!(floors[i % 2].surface, camp.surfaces[i % 2]);
                }
                // A crate on the floor between the guards refuses it.
                let [a, b] = [camp.posts[0], camp.posts[1]];
                let [x, py] = [0.5 * (a[0] + b[0]), a[1]];
                let crate_top = floor_slab(py, x - 0.5, x + 0.5, 3.5, 3.5);
                assert!(bind(camp_floor(req).into(), &[crate_top]).is_none());
            }
        }
    }

    #[test]
    fn a_peninsula_marks_its_beach_for_the_crossing_guard() {
        let req = Request { index: 3, y: -56 };
        let pf = Loaded::read(&loaded().0).unwrap().pf;
        let mut terrain = patches::Set::default();
        terrain.put_all(saddle(req).into()).unwrap();
        let grids = Terrain::new().with(&patches::collision_grids(&terrain));
        let cache = Some(agent_proto::hot::lookout_path(736., -1.)[12]);
        let bind = |names: &[&str]| beach::bind(req, cache, &pf, &terrain, &grids, &[], names);
        assert!(!bind(&[]).unwrap().unwrap().0.causeway);
        // Another destination's spit does not count.
        assert!(!bind(&["live.2.causeway:0"]).unwrap().unwrap().0.causeway);
        assert!(bind(&["live.3.causeway:0"]).unwrap().unwrap().0.causeway);
    }

    fn update() -> Changes {
        serde_json::from_value::<super::super::Wire>(json!({"remove_instances":["live.0.web.2:0"]}))
            .unwrap()
            .check()
            .unwrap()
    }

    #[test]
    fn road_candidates_ignore_unrelated_publications_and_require_a_navigation_kit() {
        let mut changes = update();
        changes.remove_instances[0] = "live.0.web.unrelated:0".into();
        changes.patches.push(ground(0, [5, -1], 4));
        changes.patches.push(ground(2, [7, 0], 4));
        let mut guest = FakeGuest::new();
        assert!(!road::candidate(&changes));
        assert!(
            Pending::prepare(&guest, &changes, Routes::default())
                .unwrap()
                .is_none()
        );
        changes.patches.push(ground(1, [7, 0], 4));
        assert!(road::candidate(&changes));
        guest
            .put_u32(layout::ACTIVE_STRUCTURE, 0x10000)
            .put_u32(0x10000 + 0xc4, 0);
        assert!(
            Pending::prepare(&guest, &changes, Routes::default())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn native_road_join_waits_for_the_web_and_checks_both_level_and_bridge_hits() {
        let (mut guest, _) = loaded();
        guest.put_u16(layout::BSP_INDEX, 3);
        let mut built = instances::Set::default();
        let mut terrain = patches::Set::default();
        terrain
            .put_all(vec![ground(0, [6, -1], 4), ground(0, [6, 0], 4)])
            .unwrap();
        let prepare = |before: Vec<Join>| {
            Pending::prepare(
                &guest,
                &update(),
                Routes {
                    walks: vec![],
                    joins: before,
                },
            )
            .unwrap()
            .unwrap()
        };
        assert!(
            prepare(vec![])
                .check(&terrain, &built)
                .unwrap()
                .joins()
                .is_empty()
        );
        terrain
            .put_all(vec![ground(1, [7, -1], 4), ground(1, [7, 0], 4)])
            .unwrap();
        built
            .put(component(
                "live.0.web.2:0",
                floor_slab(0., 221., 221.1, 5., 5.),
            ))
            .unwrap();
        assert!(
            prepare(vec![])
                .check(&terrain, &built)
                .unwrap()
                .joins()
                .is_empty()
        );
        built.remove("live.0.web.2:0");
        let open = prepare(vec![]).check(&terrain, &built).unwrap();
        let [join] = open.joins() else {
            panic!("expected exactly one road join")
        };
        assert_eq!(join.bsp_index, 3);
        assert_eq!(join.seam, [224., 0., 4.]);
        assert_eq!(join.west, [220., 0., 4.]);
        assert_eq!(join.east, [228., 0., 4.]);
        assert_ne!(join.sectors[0], join.sectors[1]);
        // Route from the measured hits on the complete native tables. The
        // path must take the actual walk portal, with no synthetic jump.
        use bots::nav::{Build, Kind, NavMesh};
        let mesh = NavMesh::from_pathfinding(&Loaded::read(&guest).unwrap().pf, &Build::default());
        let [w, e] = join.sectors.map(u32::from);
        for (from, to, start, end) in [(w, e, join.west, join.east), (e, w, join.east, join.west)] {
            assert_eq!(mesh.locate(start, 0.25), Some(from));
            assert_eq!(mesh.locate(end, 0.25), Some(to));
            let route = mesh.corridor(from, to).expect("reachable road join");
            let [id] = route.as_slice() else {
                panic!("expected one portal between {from} and {to}, got {route:?}");
            };
            let edge = &mesh.edges[*id as usize];
            assert_eq!((edge.from, edge.to, edge.kind), (from, to, Kind::Walk));
            assert!(mesh.path(start, end).is_some());
        }
        let check = |terrain: &patches::Set, built: &instances::Set| {
            prepare(vec![*join]).check(terrain, built)
        };
        let mut missing = terrain.clone();
        missing.remove("live.1.ground.7.-1");
        assert!(check(&missing, &built).is_err());
        let mut partial = built.clone();
        partial
            .put(component("unrelated", floor_slab(0., 221., 221.1, 5., 5.)))
            .unwrap();
        assert!(
            prepare(vec![])
                .check(&missing, &partial)
                .unwrap()
                .joins()
                .is_empty()
        );
        terrain
            .put_all(vec![ground(0, [6, -1], -7), ground(0, [6, 0], -7)])
            .unwrap();
        assert!(check(&terrain, &built).is_err());
        built
            .put(component(
                "live.0.bridge.deck.7:0",
                floor_slab(0., 216., 224., 4., 4.),
            ))
            .unwrap();
        let bridge = check(&terrain, &built).unwrap();
        assert_eq!(open.joins(), bridge.joins());
        let grids = Terrain::new().with(&patches::collision_grids(&terrain));
        let hulls = instances::collision_hulls(&built);
        for (i, p) in [join.west, join.east].into_iter().enumerate() {
            let hit = live_floor::nearest(
                Some(&hulls),
                Some(&grids),
                [p[0], 0., 4.5],
                [0., 0., -1.],
                1.,
            )
            .unwrap();
            assert_eq!(matches!(hit.0, Source::Hull(_)), i == 0);
            let floor = bridge.floors.iter().find(|f| f.matches(hit, p)).unwrap();
            assert_eq!(floor.surface, join.surfaces[i]);
        }
        // A thin ledge between all the samples must still block the swap.
        built
            .put(component(
                "unrelated",
                floor_slab(0., 225.15, 225.17, 4.05, 4.05),
            ))
            .unwrap();
        assert!(check(&terrain, &built).is_err());
        guest.put_u16(layout::BSP_INDEX, u16::MAX);
        assert!(Loaded::read(&guest).is_err());
    }

    #[test]
    fn fortress_approach_ties_bind_on_both_bends_at_every_road_join() {
        // Studio Layout::bend, fortress::fortress and place_on_chord.
        // Recreate the two sheared trapezoids in world coordinates, not
        // the wider rectangular footprint of a straight road.
        let deck = |x: f32, back: f32, side: f32| {
            let bend = |offset: f32| {
                let t = ((offset - 4.) / 28.).clamp(0., 1.);
                side * 14. * t * t * (3. - 2. * t)
            };
            let y = bend(back);
            let slope = (bend(back - 8.) - y) / 8.;
            let origin = x - back;
            let mut planes = vec![
                [-1., 0., 0., -origin],
                [1., 0., 0., origin + 8.],
                [0., 0., 1., 4.],
                [0., 0., -1., -3.25],
            ];
            for b in [-0.75, 0.75] {
                let a = -slope * b;
                let d = 0.75 * 5. + a * origin + b * y - 0.9 * 4.;
                let n = a.hypot(b).hypot(0.9);
                planes.push([a, b, -0.9, d].map(|v| v / n));
            }
            Hull { planes }
        };
        let (guest, _) = loaded();
        for index in 1..=incursion::JOINS {
            let west = index - 1;
            let x = incursion::join_quads(index).unwrap()[1][0][0];
            let col = x as i32 / 32;
            let mut ground_set = patches::Set::default();
            for row in [-1, 0] {
                ground_set
                    .put_all(vec![
                        ground(west, [col - 1, row], -7),
                        ground(index, [col, row], 4),
                    ])
                    .unwrap();
            }
            for side in [-1., 1.] {
                let mut built = instances::Set::default();
                let check = |built: &instances::Set| {
                    Pending::prepare(&guest, &update(), Routes::default())
                        .unwrap()
                        .unwrap()
                        .check(&ground_set, built)
                };
                built
                    .put(component(
                        &format!("live.{west}.bridge.deck.6:0"),
                        deck(x, 16., side),
                    ))
                    .unwrap();
                assert!(
                    check(&built).is_err(),
                    "approach alone cannot support the strip"
                );
                built
                    .put(component(
                        &format!("live.{west}.bridge.deck.7:0"),
                        deck(x, 8., side),
                    ))
                    .unwrap();
                let prepared = check(&built).unwrap();
                let [join] = prepared.joins() else {
                    panic!("expected exactly one open join")
                };
                assert_eq!(join.index, index);
                let hulls = instances::collision_hulls(&built);
                for (u, source) in [(x - 8., 0), (x, 1)] {
                    let hit =
                        live_floor::nearest(Some(&hulls), None, [u, 0., 4.5], [0., 0., -1.], 1.)
                            .unwrap();
                    assert_eq!(hit.0, Source::Hull(source));
                    assert!(prepared.floors[0].matches(hit, [u, 0., 4.]));
                }
            }
        }
    }

    #[test]
    fn incremental_geometry_preserves_checked_generations_and_rejects_partial_loss() {
        let (guest, _) = loaded();
        let mut terrain = patches::Set::default();
        let cells = (8..=10).map(|x| ground(1, [x, 0], 4)).collect::<Vec<_>>();
        let mut built = instances::Set::default();
        let parts = vec![
            component("live.1.walk:0", slab(292., 328., 4., 7.5)),
            component("live.1.walk:1", slab(328., 350., 7.5, 7.5)),
            component("live.1.stores_floor:0", slab(330., 350., 4.03, 4.03)),
        ];
        terrain.put_all(cells.clone()).unwrap();
        for part in &parts {
            built.put(part.clone()).unwrap();
        }
        let first = Changes {
            walk: Some(Request { index: 1, y: 23 }),
            patches: cells,
            instances: parts,
            remove_instances: vec![],
            remove_patches: vec![],
        };
        let initial = Pending::prepare(&guest, &first, Routes::default())
            .unwrap()
            .unwrap()
            .check(&terrain, &built)
            .unwrap();
        let old = Walk {
            generation: 51,
            ..initial.walks[0]
        };
        let mut delta = update();
        delta
            .instances
            .push(component("a.new.section", slab(73., 74., 4., 4.)));
        built.put(delta.instances[0].clone()).unwrap();
        let recheck = |previous: Walk, terrain: &patches::Set, built: &instances::Set| {
            Pending::prepare(
                &guest,
                &delta,
                Routes {
                    walks: vec![previous],
                    joins: vec![],
                },
            )
            .unwrap()
            .unwrap()
            .check(terrain, built)
        };
        let after = recheck(old, &terrain, &built).unwrap();
        assert!(after.retains_walk());
        assert_eq!(after.walks, [old]);
        assert_ne!(initial.floors[2].faces, after.floors[2].faces);
        // Isolate a stale patrol receipt: identical mainland and cache
        // values must not grandfather an unmeasured surface pair.
        let strip = incursion::beach(&Loaded::read(&guest).unwrap().pf, 1, 56).unwrap();
        let stale = Walk {
            beach: Some(Beach {
                surfaces: strip.surfaces,
                sectors: strip.sectors,
                posts: strip.posts,
                causeway: false,
            }),
            ..old
        };
        assert!(recheck(stale, &terrain, &built).is_err());
        built.remove("live.1.walk:0");
        assert!(recheck(old, &terrain, &built).is_err());
        terrain.clear();
        assert!(recheck(old, &terrain, &built).unwrap().walks.is_empty());
    }
}
