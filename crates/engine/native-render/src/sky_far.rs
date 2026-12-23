//! The 3D sky's far models and far geometry
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "Far models and
//! geometry"): the registry between a preset's far list
//! ([`sky_light::far`]) and the render glue that loads and draws them.
//!
//! ```text
//!  preset.far --resolve_far--> sky_paint::resolve_preset --set_wanted(epoch, sky model)--> Registry
//!                                                                         |  wanted()
//!  game-render native_objects_glue/far.rs: load with the map  <-----------+
//!                                                                         |  items_for(sky model)
//!  far.rs: draw; native_objects_glue/sky.rs: the sky draw of that model <--+
//!  leaves out the parts hides_for(sky model, part) says
//! ```
//!
//! Far items are part of the level: their tags are in the map that runs
//! (Studio copies them into a map that lacks them, with their dependency
//! closure), the glue loads them with the map's other tags before the first
//! frame, and the painted parts they replace are left out whenever the
//! preset has the item. There is no loaded-yet state and no painted
//! fallback: a source the load cannot find is one named gap in the log.
//! The registry is cleared at each map load ([`clear`]) and keyed by the
//! map load and the sky model, so a sky draws its own items only.
//!
//! [`FarCache`] holds what one map load made, by the source's key, under a
//! byte budget counted from the buffers the load made (the glue makes one
//! per load and drops it with the load, so it never outlives the device or
//! the map it was made for). [`select_clusters`] picks a structure's
//! clusters to draw.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use sky_light::far::FarItem;

/// One far item in force: for the map load, and the sky model, whose
/// survey it was resolved against.
#[derive(Clone, Debug, PartialEq)]
struct Wanted {
    epoch: u64,
    model: u32,
    item: FarItem,
}

/// The far items in force, by the map load and the sky model they were
/// resolved for: one sky's far items never stand in another's.
#[derive(Debug, Default)]
pub struct Registry {
    items: Vec<Wanted>,
    said: HashSet<String>,
}

impl Registry {
    /// Puts `items` in force for sky model `model` of map load `epoch`
    /// (`sky_paint::map_loaded`); what an earlier map load put in force
    /// goes, and so does what an earlier resolution of this sky put.
    pub fn set_wanted(&mut self, epoch: u64, model: u32, items: Vec<FarItem>) {
        self.items.retain(|w| w.epoch == epoch && w.model != model);
        self.items.extend(items.into_iter().map(|item| Wanted { epoch, model, item }));
    }

    /// Drops every item (a map load).
    pub fn clear(&mut self) {
        self.items.clear();
        self.said.clear();
    }

    /// Every item in force for map load `epoch`, with its sky model: what
    /// the map's load reads.
    pub fn wanted(&self, epoch: u64) -> Vec<(u32, FarItem)> {
        self.items.iter().filter(|w| w.epoch == epoch).map(|w| (w.model, w.item.clone())).collect()
    }

    /// The items in force for sky model `model` of map load `epoch`.
    pub fn items(&self, epoch: u64, model: u32) -> Vec<FarItem> {
        self.items.iter().filter(|w| w.epoch == epoch && w.model == model).map(|w| w.item.clone()).collect()
    }

    /// Said once per reason: whether `line` is new.
    pub fn first_time(&mut self, line: &str) -> bool {
        self.said.insert(line.to_owned())
    }

    /// The painted part shaders the sky draw of `model` leaves out: every
    /// part any of its items replaces.
    pub fn hidden_parts(&self, epoch: u64, model: u32) -> Vec<String> {
        self.items(epoch, model).into_iter().flat_map(|i| i.replaces).collect()
    }

    /// Whether the painted part with shader `shader` is one an item of sky
    /// `model` replaces.
    pub fn hides(&self, epoch: u64, model: u32, shader: &str) -> bool {
        self.items.iter().any(|w| w.epoch == epoch && w.model == model && w.item.replaces_part(shader))
    }
}

static REGISTRY: Mutex<Option<Registry>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Registry) -> R) -> R {
    let mut guard = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(Registry::default))
}

/// [`Registry::set_wanted`] on the sky's registry (`sky_paint` calls it with
/// the preset's resolved list for the camera's sky model).
pub fn set_wanted(epoch: u64, model: u32, items: Vec<FarItem>) {
    with(|r| r.set_wanted(epoch, model, items));
}

/// [`Registry::clear`]: a map load.
pub fn clear() {
    with(Registry::clear);
}

/// The sky's sun as a far model is lit by it: the way to the live sun, its
/// light at the eye through the air (`SkyTint::light`) and the sky's zenith
/// colour, the dome a far model's ambient comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkySun {
    pub to_sun: [f32; 3],
    pub light: [f32; 3],
    pub dome: [f32; 3],
}

/// The sun the sky's tint resolves with now (`sky_draw::live_tint`): the
/// one the dome, the bodies and the air are lit by. `None` when the sky
/// notes no sun (no live sky this frame).
#[cfg(feature = "gpu")]
pub fn sky_sun() -> Option<SkySun> {
    let tint = crate::sky_draw::live_tint()?;
    Some(SkySun { to_sun: tint.to_sun, light: tint.light, dome: tint.zenith })
}

/// The far items of the map load in force, each with the sky model it was
/// resolved for, whether the 3D sky is on or not: what the map's objects
/// load reads, so a far model is part of the level and is there whenever
/// the sky is chosen.
pub fn wanted() -> Vec<(u32, FarItem)> {
    let epoch = crate::sky_paint::map_loaded();
    with(|r| r.wanted(epoch))
}

/// [`Registry::wanted`] of map load `epoch` (tests read it for a load that
/// is not the one in force).
pub fn wanted_for(epoch: u64) -> Vec<(u32, FarItem)> {
    with(|r| r.wanted(epoch))
}

/// [`Registry::items`], whether the 3D sky is on or not.
pub fn items_of(epoch: u64, model: u32) -> Vec<FarItem> {
    with(|r| r.items(epoch, model))
}

/// [`Registry::hides`], whether the 3D sky is on or not.
pub fn hides_in(epoch: u64, model: u32, shader: &str) -> bool {
    with(|r| r.hides(epoch, model, shader))
}

/// The items sky model `model` draws under the 3D sky: with the original
/// sky nothing stands in the painted parts' place.
pub fn items_for(model: u32) -> Vec<FarItem> {
    if !crate::day_cycle::sky_3d() {
        return Vec::new();
    }
    let epoch = crate::sky_paint::map_loaded();
    with(|r| r.items(epoch, model))
}

/// [`Registry::first_time`].
pub fn first_time(line: &str) -> bool {
    with(|r| r.first_time(line))
}

/// [`Registry::hides`] for the painted part `shader` of sky model `model`
/// under the 3D sky.
pub fn hides_for(model: u32, shader: &str) -> bool {
    if !crate::day_cycle::sky_3d() {
        return false;
    }
    let epoch = crate::sky_paint::map_loaded();
    with(|r| r.hides(epoch, model, shader))
}

/// What a far load made, kept under a byte budget.
#[derive(Debug)]
pub struct FarCache<T> {
    entries: Vec<Entry<T>>,
    budget: u64,
    used: u64,
    tick: u64,
}

#[derive(Debug)]
struct Entry<T> {
    key: String,
    value: Arc<T>,
    bytes: u64,
    per_map: bool,
    last: u64,
}

/// Bytes a session's far models may hold on the GPU.
pub const MODEL_BUDGET: u64 = 256 << 20;

/// Bytes a map's far structure may hold on the GPU.
pub const STRUCTURE_BUDGET: u64 = 192 << 20;

impl<T> FarCache<T> {
    pub const fn new(budget: u64) -> Self {
        Self { entries: Vec::new(), budget, used: 0, tick: 0 }
    }

    /// The entry for `key`, marked used.
    pub fn get(&mut self, key: &str) -> Option<Arc<T>> {
        self.tick += 1;
        let tick = self.tick;
        let e = self.entries.iter_mut().find(|e| e.key == key)?;
        e.last = tick;
        Some(Arc::clone(&e.value))
    }

    /// Keeps `value` of `bytes` under `key` (`per_map`: freed with the map,
    /// else kept for the session), leaving out the least recently used
    /// entries nothing else holds to make room. The value comes back, or
    /// why it was refused: bigger than the budget, or the budget held by
    /// entries still in use.
    pub fn insert(&mut self, key: &str, value: T, bytes: u64, per_map: bool) -> Result<Arc<T>, String> {
        if bytes > self.budget {
            return Err(format!("{key} is {} MiB, over the {} MiB budget", bytes >> 20, self.budget >> 20));
        }
        if let Some(i) = self.entries.iter().position(|e| e.key == key) {
            self.used -= self.entries.remove(i).bytes;
        }
        while self.used + bytes > self.budget {
            let free = self.entries.iter().enumerate().filter(|(_, e)| Arc::strong_count(&e.value) == 1).min_by_key(|(_, e)| e.last).map(|(i, _)| i);
            let Some(i) = free else {
                return Err(format!("{key} needs {} MiB and the {} MiB budget is held by far items in use", bytes >> 20, self.budget >> 20));
            };
            self.used -= self.entries.remove(i).bytes;
        }
        self.tick += 1;
        let value = Arc::new(value);
        self.entries.push(Entry { key: key.to_owned(), value: Arc::clone(&value), bytes, per_map, last: self.tick });
        self.used += bytes;
        Ok(value)
    }

    /// Frees what belongs to the map that ended; bytes freed.
    pub fn free_map(&mut self) -> u64 {
        let before = self.used;
        self.entries.retain(|e| !e.per_map);
        self.used = self.entries.iter().map(|e| e.bytes).sum();
        before - self.used
    }

    /// Frees everything.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.used = 0;
    }

    pub fn used(&self) -> u64 {
        self.used
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// World units in a kilometre (a world unit is ten feet).
pub const WORLD_UNITS_PER_KM: f32 = 1000.0 / 3.048;

/// How far in a far item stands, as a share of the view's far plane: the
/// item is brought in along its line of sight and shrunk by as much, so it
/// subtends the same angle but stays inside the depth range (it then hides
/// behind nearer level geometry and sorts against itself).
pub const NEAR_FRACTION: f32 = 0.45;

/// Where a far item is drawn: its matrix (scale, axes, position) in world
/// units about the eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FarPose {
    pub scale: f32,
    pub forward: [f32; 3],
    pub left: [f32; 3],
    pub up: [f32; 3],
    pub position: [f32; 3],
    /// How far its centre is drawn from the eye.
    pub distance: f32,
    /// How far it truly stands: the authored distance, before the draw is
    /// brought inside the layer's depth range.
    pub optical: f32,
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit3(v: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot3(v, v).sqrt();
    (l > 1e-6).then(|| v.map(|c| c / l))
}

/// `v` turned `angle` radians about the unit `axis`.
fn turn(v: [f32; 3], axis: [f32; 3], angle: f32) -> [f32; 3] {
    let (s, c) = angle.sin_cos();
    let (k, d) = (cross(axis, v), dot3(axis, v) * (1.0 - c));
    [0, 1, 2].map(|i| v[i] * c + k[i] * s + axis[i] * d)
}

/// The pose of `item` for an eye at `eye` and a view `far_plane` (world
/// units) deep, for a source whose bounding sphere is `centre`, `radius` (in
/// the source's own units): standing in its direction, broadside to it with
/// up up, rolled by its roll, the sphere's centre on the line of sight.
/// Its true distance is its `distance_km`, or the one at which the sphere
/// subtends the painted size; it is drawn [`NEAR_FRACTION`] of the far
/// plane out at most, shrunk in proportion. `None` for a source with no
/// size or a view with no depth.
pub fn pose(item: &FarItem, eye: [f32; 3], far_plane: f32, centre: [f32; 3], radius: f32) -> Option<FarPose> {
    use sky_light::far::FarDistance;
    if !(radius.is_finite() && radius > 0.0 && far_plane.is_finite() && far_plane > 0.0 && item.scale > 0.0) {
        return None;
    }
    let real = match item.distance {
        FarDistance::Km(km) => km * WORLD_UNITS_PER_KM,
        // A sphere of radius R at distance d subtends the angular radius
        // asin(R / d), not atan: the tangent cone of a sphere.
        FarDistance::Subtends(angle) => radius * item.scale / angle.sin().max(1e-6),
    };
    // An eye on or inside the sphere has no far item to see: refused, so
    // the sphere is wholly in front of the eye (and, drawn at most
    // [`NEAR_FRACTION`] of the far plane out at an angle under 60 degrees,
    // wholly inside the depth range: its far side is under 0.84 and its
    // near side over 0.06 of the far plane).
    if !(real.is_finite() && real > radius * item.scale * 1.02) {
        return None;
    }
    let shrink = (NEAR_FRACTION * far_plane / real).min(1.0);
    let (scale, distance) = (item.scale * shrink, real * shrink);
    let dir = item.direction();
    let side = unit3(cross([0.0, 0.0, 1.0], dir)).unwrap_or([1.0, 0.0, 0.0]);
    let roll = item.roll.to_radians();
    let forward = turn(side, dir, roll);
    let up = turn([0.0, 0.0, 1.0], dir, roll);
    let left = cross(up, forward);
    let target = [0, 1, 2].map(|i| eye[i] + dir[i] * distance);
    let position = [0, 1, 2].map(|i| target[i] - (forward[i] * centre[0] + left[i] * centre[1] + up[i] * centre[2]) * scale);
    Some(FarPose { scale, forward, left, up, position, distance, optical: real })
}

/// A structure cluster's bounding sphere, in the view's space (metres, the
/// eye at the origin, after the far placement).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClusterBound {
    pub id: u16,
    pub centre: [f32; 3],
    pub radius: f32,
    pub triangles: u32,
}

/// Triangles a far structure draws at detail drop `lod` (0 to 4): a
/// quarter as many a level; far out a city's windows are a pixel.
pub fn triangle_budget(lod: u8) -> u32 {
    const FULL: u32 = 1_200_000;
    FULL >> (2 * u32::from(lod.min(4)))
}

/// The clusters of a far structure to draw: those in `only` (all when
/// `None`), whose sphere is in the cone of `half_fov` radians about the unit
/// `forward` (the view's, widened by the sphere's own angle), nearest first
/// while their triangles fit [`triangle_budget`]`(lod)`. A cluster that
/// does not fit is skipped and a smaller one behind it may still draw.
pub fn select_clusters(bounds: &[ClusterBound], only: Option<&[u16]>, forward: [f32; 3], half_fov: f32, lod: u8) -> Vec<u16> {
    let mut seen: Vec<(f32, &ClusterBound)> = bounds
        .iter()
        .filter(|b| only.is_none_or(|o| o.contains(&b.id)))
        .filter_map(|b| {
            let d = (b.centre[0] * b.centre[0] + b.centre[1] * b.centre[1] + b.centre[2] * b.centre[2]).sqrt();
            if d <= b.radius {
                return Some((d, b));
            }
            let cos = (b.centre[0] * forward[0] + b.centre[1] * forward[1] + b.centre[2] * forward[2]) / d;
            let angle = cos.clamp(-1.0, 1.0).acos();
            let widen = (b.radius / d).clamp(0.0, 1.0).asin();
            (angle <= half_fov + widen).then_some((d, b))
        })
        .collect();
    seen.sort_by(|a, b| a.0.total_cmp(&b.0));
    let budget = triangle_budget(lod);
    let mut used = 0u32;
    let mut out = Vec::new();
    for (_, b) in seen {
        if used.saturating_add(b.triangles) <= budget {
            used += b.triangles;
            out.push(b.id);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use sky_light::far::{FarDistance, FarKind};

    fn item(index: usize, replaces: &str) -> FarItem {
        FarItem {
            index,
            kind: FarKind::Model { path: format!("m{index}"), map: "05a_deltaapproach".into() },
            replaces: vec![replaces.into()],
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            distance: FarDistance::Km(10.0),
            scale: 1.0,
            lod: 0,
            anchors: None,
        }
    }

    const CARRIER: &str = r"scenarios\skies\solo\deltatemple\shaders\capital_ship";

    /// The painted parts an item replaces are hidden whenever the preset
    /// has the item: nothing is asked of a load. They are those of the sky
    /// model and the map load the item was resolved for, by the part's whole
    /// name.
    #[test]
    fn the_replaced_parts_are_hidden_for_the_sky_and_map_the_items_were_resolved_for() {
        let mut r = Registry::default();
        assert!(r.hidden_parts(1, 7).is_empty() && !r.hides(1, 7, CARRIER));
        r.set_wanted(1, 7, vec![item(0, CARRIER), item(1, r"sky\shaders\bridge")]);
        assert_eq!(r.hidden_parts(1, 7), [CARRIER, r"sky\shaders\bridge"]);
        assert!(r.hides(1, 7, r"Scenarios\Skies\Solo\DeltaTemple\Shaders\Capital_Ship") && r.hides(1, 7, r"sky\shaders\bridge") && !r.hides(1, 7, "dome"));
        assert!(!r.hides(1, 7, r"other\shaders\capital_ship"), "a part of another path with the same last segment is another part");
        assert!(!r.hides(1, 8, CARRIER), "another sky model of the map has its own items");
        assert!(!r.hides(2, 7, CARRIER), "another map load has none");
        assert_eq!((r.items(1, 7).len(), r.wanted(1).len()), (2, 2));
        // The same sky resolved again replaces its items; another's stay.
        r.set_wanted(1, 8, vec![item(0, "x")]);
        r.set_wanted(1, 7, vec![item(0, CARRIER)]);
        assert_eq!((r.items(1, 7).len(), r.items(1, 8).len(), r.wanted(1).len()), (1, 1, 2));
        // A later map load's first resolution drops the earlier load's.
        r.set_wanted(2, 7, vec![item(0, CARRIER)]);
        assert!(r.wanted(1).is_empty() && r.wanted(2).len() == 1);
        // A map load takes them all away.
        r.clear();
        assert!(r.hidden_parts(2, 7).is_empty() && r.items(2, 7).is_empty());
    }

    #[test]
    fn a_reason_is_said_once() {
        let mut r = Registry::default();
        assert!(r.first_time("far model: map missing") && !r.first_time("far model: map missing"));
        r.clear();
        assert!(r.first_time("far model: map missing"), "a new map says it again");
    }

    #[test]
    fn the_cache_holds_a_budget_and_frees_the_maps_own() {
        let mut c: FarCache<Vec<u8>> = FarCache::new(100);
        let ship = c.insert("ship", vec![1], 60, false).unwrap();
        let city = c.insert("city", vec![2], 30, true).unwrap();
        assert_eq!((c.used(), c.len()), (90, 2));
        assert_eq!(*c.get("ship").unwrap(), [1]);
        // Both are in use (held here): another does not fit.
        assert!(c.insert("moon", vec![3], 40, false).is_err());
        assert!(c.insert("huge", vec![4], 200, false).unwrap_err().contains("budget"));
        // Let the city go: it is the least recently used of those free.
        drop(city);
        c.get("ship");
        let moon = c.insert("moon", vec![3], 40, false).unwrap();
        assert!(c.get("city").is_none() && c.get("moon").is_some());
        assert_eq!(c.used(), 100);
        // Free the map's own: the session's stay.
        let _ = c.insert("district", vec![5], 0, true).unwrap();
        assert_eq!(c.free_map(), 0);
        assert!(c.get("district").is_none() && c.get("ship").is_some());
        drop((ship, moon));
        c.clear();
        assert!(c.is_empty() && c.used() == 0);
    }

    #[test]
    fn a_map_change_frees_what_the_map_loaded() {
        let mut c: FarCache<Vec<u8>> = FarCache::new(1 << 20);
        c.insert("structure:a", vec![0; 8], 4096, true).unwrap();
        c.insert("model:b", vec![0; 8], 8192, false).unwrap();
        assert_eq!(c.free_map(), 4096);
        assert_eq!((c.len(), c.used()), (1, 8192));
    }

    /// A far item is brought in and shrunk along its line of sight: the
    /// angle its sphere subtends is the one asked for, the sphere's centre
    /// stands on the line, and it stays inside the depth range.
    #[test]
    fn a_far_pose_keeps_its_angle_and_its_line() {
        let mut it = item(0, CARRIER);
        it.yaw = 30.0;
        it.pitch = 20.0;
        it.distance = FarDistance::Subtends(5.0f32.to_radians());
        let (centre, radius, far_plane, eye) = ([4.0, 0.0, 1.0], 100.0, 1000.0, [10.0, 20.0, 30.0]);
        let p = pose(&it, eye, far_plane, centre, radius).unwrap();
        assert!(p.distance <= NEAR_FRACTION * far_plane + 1e-3, "{}", p.distance);
        // A sphere subtends asin(R / d); 30 degrees asked for is 30 degrees
        // (the tangent formula gave about 35).
        let angle = (radius * p.scale / p.distance).asin();
        assert!((angle - 5.0f32.to_radians()).abs() < 1e-4, "{angle}");
        let mut wide = it.clone();
        wide.distance = FarDistance::Subtends(30.0f32.to_radians());
        let w = pose(&wide, eye, 1.0e9, centre, radius).unwrap();
        assert!(((radius * w.scale / w.distance).asin() - 30.0f32.to_radians()).abs() < 1e-4);
        // The sphere is wholly in front of the eye and inside the depth range.
        let sphere = radius * p.scale;
        assert!(p.distance - sphere > 0.0 && p.distance + sphere < far_plane, "{} {}", p.distance, sphere);
        // An eye inside the sphere (a distance in km shorter than its radius)
        // has nothing to draw.
        let mut inside = it.clone();
        inside.distance = FarDistance::Km(0.01);
        assert!(pose(&inside, eye, far_plane, centre, 1000.0).is_none());
        // The sphere's centre in the world: position + axes * centre * scale.
        let at = [0, 1, 2].map(|i| p.position[i] + (p.forward[i] * centre[0] + p.left[i] * centre[1] + p.up[i] * centre[2]) * p.scale);
        let d = it.direction();
        for i in 0..3 {
            assert!((at[i] - (eye[i] + d[i] * p.distance)).abs() < 1e-2, "{at:?}");
        }
        // Orthonormal axes, up up, broadside to the line.
        assert!((dot3(p.forward, p.up)).abs() < 1e-5 && (dot3(p.forward, d)).abs() < 1e-5);
        assert!((dot3(cross(p.forward, p.left), p.up) - 1.0).abs() < 1e-5);
        // A nearby item is not pushed out: 2 km is about 656 world units.
        let mut near = item(1, "x");
        near.distance = FarDistance::Km(0.5);
        near.scale = 2.0;
        let q = pose(&near, [0.0; 3], 3000.0, [0.0; 3], 10.0).unwrap();
        assert!((q.distance - 0.5 * WORLD_UNITS_PER_KM).abs() < 1e-2 && q.scale == 2.0);
        // The true optical distance is the authored one, whatever the
        // projection's was brought to: it is never the shrunk one.
        assert!((q.optical - 0.5 * WORLD_UNITS_PER_KM).abs() < 1e-2);
        assert!(p.optical > p.distance && (p.optical - radius / 5.0f32.to_radians().sin()).abs() < 1e-1, "{} {}", p.optical, p.distance);
        // Roll turns the item about the line of sight.
        let mut rolled = it.clone();
        rolled.roll = 90.0;
        let r = pose(&rolled, eye, far_plane, centre, radius).unwrap();
        assert!(dot3(r.forward, p.forward).abs() < 1e-4 && (dot3(r.up, d) - dot3(p.up, d)).abs() < 1e-5);
        // Nothing to draw: no size, no depth.
        assert!(pose(&it, eye, far_plane, centre, 0.0).is_none() && pose(&it, eye, 0.0, centre, radius).is_none());
    }

    fn bound(id: u16, centre: [f32; 3], radius: f32, triangles: u32) -> ClusterBound {
        ClusterBound { id, centre, radius, triangles }
    }

    #[test]
    fn a_structures_clusters_are_those_in_view_nearest_first_within_the_budget() {
        let forward = [1.0, 0.0, 0.0];
        let fov = 0.5;
        let bounds = [
            bound(1, [3000.0, 0.0, 0.0], 100.0, 1000),
            bound(2, [2000.0, 100.0, 0.0], 100.0, 1000),
            bound(3, [-2000.0, 0.0, 0.0], 100.0, 1000),
            bound(4, [3000.0, 2000.0, 0.0], 100.0, 1000),
            bound(5, [1000.0, 0.0, 0.0], 100.0, 1000),
        ];
        assert_eq!(select_clusters(&bounds, None, forward, fov, 0), [5, 2, 1], "behind and well off to the side are left out");
        assert_eq!(select_clusters(&bounds, Some(&[1, 3]), forward, fov, 0), [1], "only those the item names");
        // The eye inside a cluster's sphere sees it whatever way it faces.
        assert_eq!(select_clusters(&[bound(9, [0.0, 0.0, 10.0], 50.0, 10)], None, [-1.0, 0.0, 0.0], 0.1, 0), [9]);
        // The budget cuts the farthest, and a smaller one behind still fits.
        let big = [bound(1, [100.0, 0.0, 0.0], 10.0, triangle_budget(2) - 5), bound(2, [200.0, 0.0, 0.0], 10.0, 100), bound(3, [300.0, 0.0, 0.0], 10.0, 4)];
        assert_eq!(select_clusters(&big, None, forward, fov, 2), [1, 3]);
        assert!(triangle_budget(0) > triangle_budget(2) && triangle_budget(2) > triangle_budget(4) && triangle_budget(4) > 0);
        assert_eq!(triangle_budget(9), triangle_budget(4));
    }
}
