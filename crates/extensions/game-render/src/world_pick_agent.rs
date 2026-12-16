//! `world.pick`'s source (docs/extensions/agent/agent-api-render-checks.md,
//! "world.pick"): the one thing under a point of a view, as a pick record
//! with its pick ID (`agent_proto_render::PickId`), and what is behind it.
//!
//! It is `render.pick` with `transparents` (the drawn world's triangles and
//! the objects' spheres, `crate::render_pick`), each structure part named
//! water when the water renderer draws it
//! (`render_bridge::native_world::water_parts`), then the guest's active
//! lights and the lens flares whose point is within `radius` window pixels
//! of the point (`crate::lights_agent::picked_lights`,
//! `crate::render_flares`), and the last sealed frame's decal quads. Effects
//! and particles are not picked. Everything is read on the call: an unasked
//! frame pays nothing.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use agent_proto_render::{
    PICK_RADIUS, PickRecord, RenderFlaresParams, RenderPickParams, WorldPick, WorldPickParams, compose_picks,
    near_pick_ray, pick_kind,
};
use guest_layout::GuestMemory;
use native_render::world::Owner;

/// Structure and object hits asked of `render.pick`.
const LIMIT: usize = 8;

/// The loaded map's tag names by tag index (a stripped map has none),
/// read once for each map and map load: `render.pick`, `render.flares` and
/// `world.pick` name tags with it, and a hover asks every frame.
pub fn tag_names(map: &str) -> Arc<HashMap<u32, String>> {
    static CACHE: Mutex<Option<(String, u64, Arc<HashMap<u32, String>>)>> = Mutex::new(None);
    let generation = render_bridge::native_map_work::generation();
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((name, at, names)) = cache.as_ref()
        && name == map
        && *at == generation
    {
        return Arc::clone(names);
    }
    let names: Arc<HashMap<u32, String>> = Arc::new(match crate::native_map::open(map) {
        Ok((map, _files)) => map.tags().iter().filter_map(|t| Some((t.id.0 & 0xffff, t.name.clone()?))).collect(),
        Err(_) => HashMap::new(),
    });
    *cache = Some((map.to_owned(), generation, Arc::clone(&names)));
    names
}

/// The angle `radius` window pixels make at the view's camera, at the
/// point `ndc`: the angle between the ray there and the ray `radius`
/// pixels above it.
fn pixel_angle(p: &WorldPickParams, window: [u32; 2], radius: f32) -> Option<f32> {
    let scene = render_bridge::scene_step::last()?;
    let index = crate::render_pick::view_index(&scene, p.view.as_deref()).ok()?;
    let camera = crate::render_pick::display_lens(scene.views[index].camera);
    let ndc = crate::render_pick::ndc_of(&render_params(p), window).ok()?;
    let step = 2.0 * radius / window[1].max(1) as f32;
    let (_, a) = camera.ray(ndc);
    let (_, b) = camera.ray([ndc[0], ndc[1] + step]);
    let cos = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0);
    Some(cos.acos())
}

fn render_params(p: &WorldPickParams) -> RenderPickParams {
    RenderPickParams {
        x: p.x,
        y: p.y,
        unit: p.unit.clone(),
        view: p.view.clone(),
        limit: Some(LIMIT),
        lights: false,
        transparents: true,
    }
}

fn owner(cluster: Option<u16>, instance: Option<u16>) -> Option<Owner> {
    match (cluster, instance) {
        (Some(c), _) => Some(Owner::Cluster(c.into())),
        (None, Some(i)) => Some(Owner::Instance(i.into())),
        (None, None) => None,
    }
}

/// The nearest hit of the ray in the last sealed frame's decal quads.
fn decals(origin: [f32; 3], dir: [f32; 3], names: &HashMap<u32, String>) -> Vec<PickRecord> {
    let Some(scene) = render_bridge::scene_step::last() else {
        return Vec::new();
    };
    let mut best: HashMap<u16, PickRecord> = HashMap::new();
    for d in &scene.decals {
        let Some(vertices) = scene.decal_vertices.get(d.vertices.start as usize..d.vertices.end as usize) else {
            continue;
        };
        for quad in vertices.chunks_exact(4) {
            let p: [[f32; 3]; 4] = std::array::from_fn(|k| quad[k].position());
            let hit = [[p[0], p[1], p[2]], [p[0], p[2], p[3]]]
                .into_iter()
                .filter_map(|t| native_render::world_pick::ray_triangle(origin, dir, t))
                .min_by(f32::total_cmp);
            let Some(distance) = hit else { continue };
            if best.get(&d.record).is_some_and(|r| r.distance <= distance) {
                continue;
            }
            let point = std::array::from_fn(|k| origin[k] + dir[k] * distance);
            let bitmap = names.get(&(d.bitmap & 0xffff)).cloned();
            best.insert(d.record, PickRecord::decal(d.record, d.cluster, bitmap, point, distance));
        }
    }
    best.into_values().collect()
}

/// `world.pick` at `p`, read with the guest's memory.
pub fn answer(m: &mut dyn GuestMemory, p: &WorldPickParams) -> Result<WorldPick, String> {
    let radius = p.radius.unwrap_or(PICK_RADIUS);
    let pick = crate::render_pick::source(m, &render_params(p))?;
    let mut notes = pick.notes.clone();
    let water: HashSet<(Owner, u32)> = render_bridge::native_world::water_parts(m).into_iter().collect();
    let is_water = |cluster, instance, part: Option<u32>| {
        owner(cluster, instance).zip(part).is_some_and(|key| water.contains(&key))
    };
    let bsp = pick.hits.iter().find_map(|h| h.bsp).unwrap_or(0);
    let transparents = pick.transparents.clone().unwrap_or_default();
    let mut records: Vec<PickRecord> = pick
        .hits
        .iter()
        .filter_map(|h| PickRecord::from_hit(h, h.kind == pick_kind::STRUCTURE && is_water(h.cluster, h.instance, h.part)))
        .map(|mut r| {
            // The structure pick meets transparent parts too: one the
            // transparents list names does not hide what is behind it.
            if r.part.is_some() && transparents.iter().any(|t| (t.cluster, t.instance, Some(t.part)) == (r.cluster, r.instance, r.part)) {
                r.transparent = true;
            }
            r
        })
        .collect();
    let seen: HashSet<(Option<u16>, Option<u16>, Option<u32>)> =
        records.iter().map(|r| (r.cluster, r.instance, r.part)).collect();
    for t in &transparents {
        if seen.contains(&(t.cluster, t.instance, Some(t.part))) {
            continue;
        }
        records.extend(PickRecord::from_transparent(t, bsp, is_water(t.cluster, t.instance, Some(t.part))));
    }
    let names = crate::health::loaded_map_name(m).ok().map(|map| tag_names(&map)).unwrap_or_default();
    match pixel_angle(p, pick.window, radius) {
        Some(angle) => {
            for l in crate::lights_agent::picked_lights(&*m, &|i| names.get(&i).cloned()) {
                if let Some(d) = near_pick_ray(pick.origin, pick.direction, l.position, angle) {
                    records.push(PickRecord::light(&l, d));
                }
            }
            match crate::render_flares::source(m, &RenderFlaresParams::default()) {
                Ok(flares) => {
                    let mut at = Vec::new();
                    for e in flares.entries.iter().filter(|e| e.active) {
                        // One entry for each view registers the same lens.
                        if at.contains(&(e.lens.clone(), e.position.map(f32::to_bits))) {
                            continue;
                        }
                        if let Some(d) = near_pick_ray(pick.origin, pick.direction, e.position, angle) {
                            at.push((e.lens.clone(), e.position.map(f32::to_bits)));
                            records.push(PickRecord::flare(e.index, e.view, e.lens.clone(), e.position, d));
                        }
                    }
                }
                Err(why) => notes.push(format!("lens flares not tested: {why}")),
            }
        }
        None => notes.push("lights and lens flares not tested: no sealed view to measure the radius in".into()),
    }
    records.extend(decals(pick.origin, pick.direction, &names));
    let (hit, under) = compose_picks(records, bsp);
    Ok(WorldPick {
        frame: pick.frame,
        view: pick.view,
        window: pick.window,
        origin: pick.origin,
        direction: pick.direction,
        hit,
        under,
        notes,
    })
}
