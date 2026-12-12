//! Lighting Dynamic's per-cluster constants
//! (docs/engine/native-render/lighting/dynamic-lighting.md): what the world
//! and object shaders' Dynamic lightmap stage reads in place of a lightmap
//! page (`shaders::psh::DYNAMIC_LIGHT_WGSL`).
//!
//! A cluster's record is a sky/ground hemisphere, a warm ground bounce, up
//! to [`MAX_LIGHTS`] of its placed or emissive lights, and the sun's colour.
//! The build has two parts so a day cycle costs a small upload and no
//! reload:
//!
//! | Part | Inputs | When |
//! |---|---|---|
//! | Fixed ([`ClusterSet::new`]) | each cluster's portal openness, its candidate lights | once, at load |
//! | Sky-following ([`ClusterSet::follow`]) | [`SkyFollow`]: the sun's or the moon's light, the hemisphere pair, the fog tint, the exposure | whenever they change (each frame is fine) |
//!
//! Nothing here assumes the sun is fixed: the sun's direction is the sun
//! block's (live) and the record holds only its colour times power. At
//! night the caller feeds the moon's light and the night hemisphere
//! (`day_cycle::night_light`); this module has no night model.
//!
//! The inputs are game-neutral plain values. A game's sky, fog and lights
//! convert to them in that game's own crate, and the portal openness comes
//! from the visibility graph (`scene-extract`'s portals): no tag struct and
//! no game is named here.

/// The most lights a cluster's record holds.
pub const MAX_LIGHTS: usize = 4;

/// The share of the open sky's ambient a shut cluster keeps before the
/// floor: the fog tint's hue, so a room under a sky takes the sky's colour.
const INDOOR_GAIN: f32 = 0.3;
/// How far a shut cluster's ambient is pulled to the fog tint (0 the sky's
/// own hue, 1 the fog's).
const INDOOR_FOG_PULL: f32 = 0.5;
/// A cluster's ambient never falls under this share of the sky's upper
/// hemisphere (a ceiling is lit rock, not black).
const FLOOR_SHARE: f32 = 0.12;
/// And never under this, per channel, whatever the sky says.
const FLOOR_ABS: f32 = 0.004;
/// The ground bounce's tint: warm, restrained.
const BOUNCE_TINT: [f32; 3] = [1.0, 0.82, 0.6];
/// The bounce's share of the light's colour on an open cluster.
const BOUNCE_GAIN: f32 = 0.12;

/// A light a cluster may take, in game-neutral terms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedLight {
    /// A stable id (the placement's index in the scenario, or the like):
    /// what overrides and Studio name a light by. Unique per map.
    pub id: u32,
    /// World position.
    pub position: [f32; 3],
    /// Linear colour times power, in page units.
    pub colour: [f32; 3],
    /// The distance at which its diffuse reaches zero.
    pub range: f32,
    /// Whether the light is baked-only: one the live light passes do not
    /// draw. A light they draw is never counted here (never twice).
    pub bake_only: bool,
}

impl PlacedLight {
    /// How much the light matters: luminance times range.
    fn strength(&self) -> f32 {
        let l = 0.2126 * self.colour[0] + 0.7152 * self.colour[1] + 0.0722 * self.colour[2];
        let s = l * self.range;
        if s.is_finite() { s.max(0.0) } else { 0.0 }
    }

    fn usable(&self) -> bool {
        self.bake_only
            && self.range.is_finite()
            && self.range > 0.0
            && self.position.iter().chain(&self.colour).all(|v| v.is_finite())
            && self.strength() > 0.0
    }
}

/// One cluster's fixed input.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClusterFixed {
    /// Daylight through the cluster's open portals, 0 (shut) to 1 (open
    /// to the sky): the portal graph's reach of the outside.
    pub openness: f32,
    /// Every light that may reach the cluster; the strongest
    /// [`MAX_LIGHTS`] bake-only ones are kept.
    pub lights: Vec<PlacedLight>,
    /// The cluster's axis bounds (min x, max x, min y, max y, min z,
    /// max z), for [`ClusterSet::at`]; `None` is never found by a point.
    pub bounds: Option<[f32; 6]>,
}

/// The sky-following inputs, which change with the time of day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyFollow {
    /// The sun's colour times power by day, the moon's by night
    /// (`day_cycle::light_of`, `night_light`). Its direction is the sun
    /// block's.
    pub light: [f32; 3],
    /// The open sky's upper and lower hemisphere colours.
    pub hemisphere: [[f32; 3]; 2],
    /// The fog's tint, which a shut cluster's ambient leans towards.
    pub fog_tint: [f32; 3],
    /// A global scale on every sky term (1 is unchanged).
    pub exposure: f32,
}

impl Default for SkyFollow {
    fn default() -> Self {
        Self { light: [0.0; 3], hemisphere: [[0.0; 3]; 2], fog_tint: [0.0; 3], exposure: 1.0 }
    }
}

/// One cluster's record as the storage buffer holds it
/// (`DYNAMIC_CLUSTER_STRIDE` bytes, `XpsDynCluster`).
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct GpuCluster {
    /// `upper` rgb, `ground` rgb, `bounce` rgb with the light count in `w`,
    /// `sun` rgb, then per light a position and range and a colour.
    pub rows: [[f32; 4]; 12],
}

impl GpuCluster {
    /// The hemisphere's upper colour.
    pub fn upper(&self) -> [f32; 3] {
        [self.rows[0][0], self.rows[0][1], self.rows[0][2]]
    }
    /// The hemisphere's lower colour.
    pub fn ground(&self) -> [f32; 3] {
        [self.rows[1][0], self.rows[1][1], self.rows[1][2]]
    }
    /// The warm bounce.
    pub fn bounce(&self) -> [f32; 3] {
        [self.rows[2][0], self.rows[2][1], self.rows[2][2]]
    }
    /// The sun's (or moon's) colour times power.
    pub fn sun(&self) -> [f32; 3] {
        [self.rows[3][0], self.rows[3][1], self.rows[3][2]]
    }
    /// The number of lights held.
    pub fn light_count(&self) -> usize {
        self.rows[2][3] as usize
    }
    /// Light `i`: position, range and colour.
    pub fn light(&self, i: usize) -> ([f32; 3], f32, [f32; 3]) {
        let p = self.rows[4 + 2 * i];
        let c = self.rows[5 + 2 * i];
        ([p[0], p[1], p[2]], p[3], [c[0], c[1], c[2]])
    }
}

/// What the load fixed about one cluster.
#[derive(Clone, Debug, PartialEq)]
struct Fixed {
    openness: f32,
    bounds: Option<[f32; 6]>,
    /// Every usable light, strongest first.
    candidates: Vec<PlacedLight>,
    /// The first [`MAX_LIGHTS`] of `candidates` by default.
    chosen: Vec<PlacedLight>,
}

/// Why a light is in a cluster's record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Why {
    /// One of the cluster's strongest bake-only lights.
    Strongest,
    /// Named by the cluster's [`ClusterOverride::lights`].
    Override,
}

/// One light of a cluster's record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightPick {
    /// The light's stable id ([`PlacedLight::id`]).
    pub id: u32,
    /// Luminance times range (page units times world units).
    pub strength: f32,
    /// Why it was picked.
    pub why: Why,
}

/// What a cluster's record is now (the runtime getter,
/// [`ClusterSet::info`] and [`ClusterSet::info_at`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ClusterInfo {
    /// The cluster's index in the buffer.
    pub index: usize,
    /// Portal openness, 0 shut to 1 open to the sky.
    pub openness: f32,
    /// The hemisphere's upper colour, linear page units.
    pub upper: [f32; 3],
    /// The hemisphere's lower colour.
    pub ground: [f32; 3],
    /// The bounce's colour (its scale, if overridden, is in).
    pub bounce: [f32; 3],
    /// The lights in the record, in order.
    pub lights: Vec<LightPick>,
    /// Lights the cluster could take but the record does not hold.
    pub spare: Vec<LightPick>,
    /// Whether an override is applied.
    pub overridden: bool,
}

/// A hand edit of one cluster's record, applied at the next
/// [`ClusterSet::follow`] (the next frame). `None` leaves a part as built.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ClusterOverride {
    /// `[upper, lower]` hemisphere colours, linear page units, 0 and up
    /// (usually under 2): used as they are, in place of the sky's and the
    /// openness's, whatever the time of day. The ceiling's floor still holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hemi: Option<[[f32; 3]; 2]>,
    /// A scale on the bounce, 0 (none) to [`MAX_BOUNCE_SCALE`]; 1 is as built.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounce: Option<f32>,
    /// The lights the record holds, by [`PlacedLight::id`], at most
    /// [`MAX_LIGHTS`], in order; an id the cluster has no candidate for
    /// is dropped. An empty list holds none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lights: Option<Vec<u32>>,
}

/// The largest [`ClusterOverride::bounce`].
pub const MAX_BOUNCE_SCALE: f32 = 4.0;

/// A map's overrides as a store keeps them: the clusters edited and
/// their edits, by cluster index. Studio owns where it is saved.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct OverrideFile {
    /// The map's name, so a store never applies one map's edits to another.
    pub map: String,
    /// Cluster index and its edit, ascending by index.
    pub clusters: Vec<(u32, ClusterOverride)>,
}

fn finite(v: f32, or: f32) -> f32 {
    if v.is_finite() { v } else { or }
}

fn clean(c: [f32; 3]) -> [f32; 3] {
    c.map(|v| finite(v, 0.0).max(0.0))
}

/// The cluster's ambient for `sky` at `openness`: the (upper, lower)
/// hemispheres. Never zero: shut or open, by day or night.
pub fn ambient(openness: f32, sky: &SkyFollow) -> ([f32; 3], [f32; 3]) {
    let open = finite(openness, 0.0).clamp(0.0, 1.0);
    let exposure = finite(sky.exposure, 1.0).max(0.0);
    let up = clean(sky.hemisphere[0]);
    let down = clean(sky.hemisphere[1]);
    let fog = clean(sky.fog_tint);
    let shut = |h: [f32; 3]| -> [f32; 3] {
        std::array::from_fn(|i| (h[i] + (fog[i] - h[i]) * INDOOR_FOG_PULL) * INDOOR_GAIN)
    };
    let (su, sd) = (shut(up), shut(down));
    let up_o: [f32; 3] = std::array::from_fn(|i| (su[i] + (up[i] - su[i]) * open) * exposure);
    let down_o: [f32; 3] = std::array::from_fn(|i| (sd[i] + (down[i] - sd[i]) * open) * exposure);
    // The floor follows the sky's hue, and is never absolute zero.
    let floor: [f32; 3] = std::array::from_fn(|i| (FLOOR_SHARE * up[i] * exposure).max(FLOOR_ABS));
    (
        std::array::from_fn(|i| up_o[i].max(floor[i])),
        std::array::from_fn(|i| down_o[i].max(floor[i] * 0.5)),
    )
}

/// The warm ground bounce of `light` on a cluster at `openness`.
pub fn bounce(openness: f32, sky: &SkyFollow) -> [f32; 3] {
    let open = finite(openness, 0.0).clamp(0.0, 1.0);
    let exposure = finite(sky.exposure, 1.0).max(0.0);
    let l = clean(sky.light);
    std::array::from_fn(|i| l[i] * BOUNCE_TINT[i] * BOUNCE_GAIN * open * exposure)
}

/// The clusters' constants: the fixed part kept from the load, and the
/// records the sky-following part last filled.
#[derive(Clone, Debug)]
pub struct ClusterSet {
    fixed: Vec<Fixed>,
    records: Vec<GpuCluster>,
    last: Option<SkyFollow>,
    overrides: std::collections::BTreeMap<usize, ClusterOverride>,
}

impl ClusterSet {
    /// The fixed part: each cluster's openness and its [`MAX_LIGHTS`]
    /// strongest bake-only lights, strongest first (ties by input order).
    /// The records hold the lights and no sky until [`Self::follow`].
    pub fn new(clusters: &[ClusterFixed]) -> Self {
        let fixed: Vec<Fixed> = clusters
            .iter()
            .map(|c| {
                let mut lights: Vec<(usize, PlacedLight)> = c.lights.iter().copied().enumerate().filter(|(_, l)| l.usable()).collect();
                lights.sort_by(|a, b| b.1.strength().total_cmp(&a.1.strength()).then(a.0.cmp(&b.0)));
                let candidates: Vec<PlacedLight> = lights.into_iter().map(|(_, l)| l).collect();
                Fixed {
                    openness: finite(c.openness, 0.0).clamp(0.0, 1.0),
                    bounds: c.bounds,
                    chosen: candidates.iter().copied().take(MAX_LIGHTS).collect(),
                    candidates,
                }
            })
            .collect();
        let mut set = Self { records: vec![GpuCluster::default(); fixed.len()], fixed, last: None, overrides: Default::default() };
        set.fill(&SkyFollow::default());
        set.last = None;
        set
    }

    fn fill(&mut self, sky: &SkyFollow) {
        let exposure = finite(sky.exposure, 1.0).max(0.0);
        let sun = clean(sky.light).map(|v| v * exposure);
        for (i, (rec, f)) in self.records.iter_mut().zip(&self.fixed).enumerate() {
            let ov = self.overrides.get(&i);
            let (mut up, mut down) = ambient(f.openness, sky);
            if let Some([u, d]) = ov.and_then(|o| o.hemi) {
                let floor: [f32; 3] = std::array::from_fn(|k| FLOOR_ABS.max(FLOOR_SHARE * clean(sky.hemisphere[0])[k] * exposure));
                up = std::array::from_fn(|k| clean(u)[k].max(floor[k]));
                down = std::array::from_fn(|k| clean(d)[k].max(floor[k] * 0.5));
            }
            let scale = ov.and_then(|o| o.bounce).map_or(1.0, |s| finite(s, 1.0).clamp(0.0, MAX_BOUNCE_SCALE));
            let b = bounce(f.openness, sky).map(|v| v * scale);
            let lights = Self::record_lights(f, ov);
            let mut rows = [[0.0f32; 4]; 12];
            rows[0] = [up[0], up[1], up[2], 0.0];
            rows[1] = [down[0], down[1], down[2], 0.0];
            rows[2] = [b[0], b[1], b[2], lights.len() as f32];
            rows[3] = [sun[0], sun[1], sun[2], 0.0];
            for (i, (l, _)) in lights.iter().enumerate() {
                rows[4 + 2 * i] = [l.position[0], l.position[1], l.position[2], l.range];
                rows[5 + 2 * i] = [l.colour[0], l.colour[1], l.colour[2], 0.0];
            }
            rec.rows = rows;
        }
    }

    /// The lights a record holds under `ov`, with why.
    fn record_lights(f: &Fixed, ov: Option<&ClusterOverride>) -> Vec<(PlacedLight, Why)> {
        match ov.and_then(|o| o.lights.as_ref()) {
            Some(ids) => ids
                .iter()
                .filter_map(|id| f.candidates.iter().find(|l| l.id == *id))
                .take(MAX_LIGHTS)
                .map(|l| (*l, Why::Override))
                .collect(),
            None => f.chosen.iter().map(|l| (*l, Why::Strongest)).collect(),
        }
    }

    /// Overrides cluster `cluster`'s record, from the next
    /// [`Self::follow`]. A cluster out of range is ignored. An override
    /// with nothing set clears it.
    pub fn set_cluster_override(&mut self, cluster: usize, ov: ClusterOverride) {
        if cluster >= self.fixed.len() {
            return;
        }
        if ov == ClusterOverride::default() {
            self.overrides.remove(&cluster);
        } else {
            self.overrides.insert(cluster, ov);
        }
        self.last = None;
    }

    /// Clears cluster `cluster`'s override.
    pub fn clear_cluster_override(&mut self, cluster: usize) {
        if self.overrides.remove(&cluster).is_some() {
            self.last = None;
        }
    }

    /// Clears every override.
    pub fn clear_overrides(&mut self) {
        if !self.overrides.is_empty() {
            self.overrides.clear();
            self.last = None;
        }
    }

    /// The overrides in force, for a store to keep.
    pub fn overrides_file(&self, map: &str) -> OverrideFile {
        OverrideFile { map: map.to_string(), clusters: self.overrides.iter().map(|(i, o)| (*i as u32, o.clone())).collect() }
    }

    /// Applies a stored file when it is `map`'s, replacing the overrides in
    /// force; returns whether it was applied. Clusters out of range are dropped.
    pub fn apply_overrides_file(&mut self, map: &str, file: &OverrideFile) -> bool {
        if file.map != map {
            return false;
        }
        self.overrides = file.clusters.iter().filter(|(i, _)| (*i as usize) < self.fixed.len()).map(|(i, o)| (*i as usize, o.clone())).collect();
        self.last = None;
        true
    }

    /// What cluster `index`'s record is.
    pub fn info(&self, index: usize) -> Option<ClusterInfo> {
        let f = self.fixed.get(index)?;
        let rec = self.records.get(index)?;
        let ov = self.overrides.get(&index);
        let pick = |l: &PlacedLight, why| LightPick { id: l.id, strength: l.strength(), why };
        let held = Self::record_lights(f, ov);
        let spare = f.candidates.iter().filter(|l| !held.iter().any(|(h, _)| h.id == l.id)).map(|l| pick(l, Why::Strongest)).collect();
        Some(ClusterInfo {
            index,
            openness: f.openness,
            upper: rec.upper(),
            ground: rec.ground(),
            bounce: rec.bounce(),
            lights: held.iter().map(|(l, why)| pick(l, *why)).collect(),
            spare,
            overridden: ov.is_some(),
        })
    }

    /// The clusters whose bounds hold the world point `p`, ascending.
    pub fn at(&self, p: [f32; 3]) -> Vec<usize> {
        self.fixed
            .iter()
            .enumerate()
            .filter(|(_, f)| f.bounds.is_some_and(|b| (0..3).all(|a| p[a] >= b[2 * a] && p[a] <= b[2 * a + 1])))
            .map(|(i, _)| i)
            .collect()
    }

    /// [`Self::info`] of each cluster at `p` (the camera's position, or any
    /// point).
    pub fn info_at(&self, p: [f32; 3]) -> Vec<ClusterInfo> {
        self.at(p).into_iter().filter_map(|i| self.info(i)).collect()
    }

    /// The sky-following part: rewrites the ambient, bounce and sun of
    /// every record from `sky`. The fixed part is untouched. Returns
    /// whether the records changed (an unchanged `sky` is a no-op), that
    /// is, whether to upload again.
    pub fn follow(&mut self, sky: &SkyFollow) -> bool {
        if self.last.as_ref() == Some(sky) {
            return false;
        }
        self.fill(sky);
        self.last = Some(*sky);
        true
    }

    /// The records, indexed by cluster.
    pub fn records(&self) -> &[GpuCluster] {
        &self.records
    }

    /// The records as the storage buffer's bytes.
    pub fn bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.records)
    }
}

/// The draw block a batch binds beside the cluster buffer
/// (`XpsDynDraw`): the cluster's index and whether the light is written
/// to the power 1 / 2.2.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DrawBlock {
    /// The cluster's index in the buffer.
    pub cluster: u32,
    /// 1 where the page's units are gamma 2.2.
    pub gamma: bool,
}

impl DrawBlock {
    /// The block's size in bytes.
    pub const SIZE: usize = 16;

    /// The uniform bytes in WGSL member order.
    pub fn to_bytes(&self) -> [u8; Self::SIZE] {
        let v = [self.cluster as f32, if self.gamma { 1.0 } else { 0.0 }, 0.0, 0.0];
        let mut out = [0u8; Self::SIZE];
        for (o, f) in out.chunks_exact_mut(4).zip(v) {
            o.copy_from_slice(&f.to_le_bytes());
        }
        out
    }
}

#[cfg(feature = "gpu")]
pub use gpu::{CAPACITY, ClusterBuffer, Shared, layout_entries, registered};

#[cfg(feature = "gpu")]
mod gpu {
    use super::{ClusterSet, DrawBlock};
    use shaders::psh::DYNAMIC_LIGHT_BINDINGS;

    /// The layout entries a program with `dynamic_light` adds to its texture group.
    pub fn layout_entries() -> [wgpu::BindGroupLayoutEntry; 2] {
        let [block, clusters] = DYNAMIC_LIGHT_BINDINGS;
        [
            wgpu::BindGroupLayoutEntry {
                binding: block,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: std::num::NonZeroU64::new(DrawBlock::SIZE as u64),
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: clusters,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: std::num::NonZeroU64::new(shaders::psh::DYNAMIC_CLUSTER_STRIDE as u64),
                },
                count: None,
            },
        ]
    }

    /// The records the device's shared buffer holds at most (a BSP's
    /// cluster index is nine bits).
    pub const CAPACITY: usize = 512;

    /// What every Dynamic program of a device binds: the cluster buffer
    /// and a draw block (cluster 0) for a batch that names no cluster of
    /// its own.
    #[derive(Debug)]
    pub struct Shared {
        pub clusters: ClusterBuffer,
        pub draw: wgpu::Buffer,
    }

    static REGISTERED: std::sync::Mutex<Vec<(wgpu::Device, std::sync::Arc<Shared>)>> = std::sync::Mutex::new(Vec::new());

    /// The device's shared resources, made at the first ask (one for
    /// every reader, so groups made earlier keep them). The records are
    /// written by [`ClusterBuffer::write`].
    pub fn registered(device: &wgpu::Device) -> std::sync::Arc<Shared> {
        let mut all = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, s)) = all.iter().find(|(d, _)| d == device) {
            return std::sync::Arc::clone(s);
        }
        let clusters = ClusterBuffer::empty(device, (CAPACITY * shaders::psh::DYNAMIC_CLUSTER_STRIDE) as u64);
        let draw = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("dynamic draw block"),
            size: DrawBlock::SIZE as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shared = std::sync::Arc::new(Shared { clusters, draw });
        all.push((device.clone(), std::sync::Arc::clone(&shared)));
        shared
    }

    /// The one storage buffer of cluster records.
    #[derive(Clone, Debug)]
    pub struct ClusterBuffer {
        buffer: wgpu::Buffer,
    }

    impl ClusterBuffer {
        /// A buffer holding `set`'s records (at least one record, so a
        /// map with no cluster still binds).
        pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, set: &ClusterSet) -> Self {
            let size = set.bytes().len().max(shaders::psh::DYNAMIC_CLUSTER_STRIDE) as u64;
            let this = Self::empty(device, size);
            this.write(queue, set);
            this
        }

        fn empty(device: &wgpu::Device, size: u64) -> Self {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("dynamic cluster lights"),
                size,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            Self { buffer }
        }

        /// Uploads the records again, after [`ClusterSet::follow`] says
        /// they changed. A set larger than the buffer is cut to it.
        pub fn write(&self, queue: &wgpu::Queue, set: &ClusterSet) {
            let bytes = set.bytes();
            let n = bytes.len().min(self.buffer.size() as usize);
            queue.write_buffer(&self.buffer, 0, &bytes[..n]);
        }

        /// The group entry at the cluster binding, and the draw block's
        /// from `block`.
        pub fn entries<'a>(&'a self, block: &'a wgpu::Buffer) -> [wgpu::BindGroupEntry<'a>; 2] {
            let [b, c] = DYNAMIC_LIGHT_BINDINGS;
            [
                wgpu::BindGroupEntry { binding: b, resource: block.as_entire_binding() },
                wgpu::BindGroupEntry { binding: c, resource: self.buffer.as_entire_binding() },
            ]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(x: f32, colour: [f32; 3], range: f32, bake_only: bool) -> PlacedLight {
        PlacedLight { id: x as u32 + 1, position: [x, 0.0, 1.0], colour, range, bake_only }
    }

    fn day() -> SkyFollow {
        SkyFollow { light: [3.0, 2.8, 2.4], hemisphere: [[0.5, 0.7, 1.0], [0.3, 0.28, 0.25]], fog_tint: [0.6, 0.7, 0.8], exposure: 1.0 }
    }

    fn night() -> SkyFollow {
        SkyFollow { light: [0.05, 0.06, 0.1], hemisphere: [[0.01, 0.015, 0.03], [0.004, 0.004, 0.006]], fog_tint: [0.01, 0.012, 0.02], exposure: 1.0 }
    }

    #[test]
    fn ceilings_are_never_zero_shut_open_day_or_night() {
        for sky in [day(), night(), SkyFollow::default()] {
            for open in [0.0, 0.3, 1.0, -2.0, f32::NAN] {
                let (up, down) = ambient(open, &sky);
                for c in up.iter().chain(&down) {
                    assert!(*c > 0.0 && c.is_finite(), "open {open}: {up:?} {down:?}");
                }
            }
        }
    }

    #[test]
    fn a_shut_cluster_is_dimmer_than_an_open_one_but_keeps_the_skys_hue() {
        let (shut, _) = ambient(0.0, &day());
        let (open, _) = ambient(1.0, &day());
        assert!(shut.iter().sum::<f32>() < open.iter().sum::<f32>());
        // Blue sky: blue leads red in both.
        assert!(shut[2] > shut[0] && open[2] > open[0]);
    }

    #[test]
    fn an_indoor_cluster_with_no_portal_gets_its_lights() {
        let lamp = light(1.0, [4.0, 3.0, 2.0], 8.0, true);
        let set = ClusterSet::new(&[ClusterFixed { openness: 0.0, lights: vec![lamp], bounds: None }]);
        let rec = &set.records()[0];
        assert_eq!(rec.light_count(), 1);
        assert_eq!(rec.light(0), ([1.0, 0.0, 1.0], 8.0, [4.0, 3.0, 2.0]));
        // And no bounce from a sky it cannot see.
        let mut set = set;
        set.follow(&day());
        assert_eq!(set.records()[0].bounce(), [0.0; 3]);
        assert_eq!(set.records()[0].light_count(), 1);
    }

    #[test]
    fn the_four_strongest_bake_only_lights_are_kept_and_live_ones_never_counted() {
        let mut lights: Vec<PlacedLight> = (0..6).map(|i| light(i as f32, [1.0 + i as f32, 1.0, 1.0], 5.0, true)).collect();
        lights.push(light(99.0, [100.0, 100.0, 100.0], 50.0, false));
        lights.push(light(98.0, [f32::NAN, 1.0, 1.0], 5.0, true));
        lights.push(light(97.0, [1.0, 1.0, 1.0], 0.0, true));
        let set = ClusterSet::new(&[ClusterFixed { openness: 0.5, lights, bounds: None }]);
        let rec = &set.records()[0];
        assert_eq!(rec.light_count(), MAX_LIGHTS);
        let xs: Vec<f32> = (0..MAX_LIGHTS).map(|i| rec.light(i).0[0]).collect();
        assert_eq!(xs, vec![5.0, 4.0, 3.0, 2.0], "strongest first; the live light is not one of them");
    }

    #[test]
    fn hue_follows_the_sky() {
        let warm = SkyFollow { hemisphere: [[1.0, 0.6, 0.3], [0.4, 0.3, 0.2]], fog_tint: [0.9, 0.6, 0.4], light: [3.0, 2.0, 1.2], ..day() };
        let cool = day();
        for open in [0.0, 1.0] {
            let (w, _) = ambient(open, &warm);
            let (c, _) = ambient(open, &cool);
            assert!(w[0] / w[2] > 1.0 && c[0] / c[2] < 1.0, "open {open}: warm {w:?} cool {c:?}");
        }
        assert!(bounce(1.0, &warm)[0] > bounce(1.0, &warm)[2], "the bounce is warm");
    }

    #[test]
    fn changing_the_sun_or_sky_changes_the_uploaded_ambient_without_a_reload() {
        let mut set = ClusterSet::new(&[
            ClusterFixed { openness: 1.0, lights: vec![light(0.0, [2.0; 3], 6.0, true)], bounds: None },
            ClusterFixed { openness: 0.0, lights: vec![], bounds: None },
        ]);
        assert!(set.follow(&day()));
        let noon = set.records().to_vec();
        assert!(!set.follow(&day()), "unchanged inputs upload nothing");
        // Dusk: a lower, redder sun and a dimmer hemisphere.
        let dusk = SkyFollow { light: [1.6, 0.7, 0.3], hemisphere: [[0.25, 0.2, 0.3], [0.12, 0.08, 0.07]], ..day() };
        assert!(set.follow(&dusk));
        for (a, b) in noon.iter().zip(set.records()) {
            assert_ne!(a.upper(), b.upper());
            assert_ne!(a.sun(), b.sun());
            // The fixed part stays.
            assert_eq!(a.light_count(), b.light_count());
            assert_eq!(a.light(0), b.light(0));
        }
        assert_ne!(noon[0].bounce(), set.records()[0].bounce());
        // Night, from the night light.
        assert!(set.follow(&night()));
        assert!(set.records()[0].upper().iter().all(|c| *c > 0.0));
        assert!(set.records()[0].upper()[2] < noon[0].upper()[2]);
        // The sun's direction is not here: the record's size is fixed.
        assert_eq!(std::mem::size_of::<GpuCluster>(), 192);
        assert_eq!(set.bytes().len(), 2 * 192);
    }

    #[test]
    fn exposure_scales_the_sky_terms() {
        let mut set = ClusterSet::new(&[ClusterFixed { openness: 1.0, lights: vec![], bounds: None }]);
        set.follow(&day());
        let a = set.records()[0];
        set.follow(&SkyFollow { exposure: 2.0, ..day() });
        let b = set.records()[0];
        assert!((b.sun()[0] - 2.0 * a.sun()[0]).abs() < 1e-5);
        assert!((b.upper()[2] - 2.0 * a.upper()[2]).abs() < 1e-5);
    }

    #[test]
    fn the_draw_block_holds_the_cluster() {
        let b = DrawBlock { cluster: 7, gamma: true }.to_bytes();
        assert_eq!(f32::from_le_bytes(b[0..4].try_into().unwrap()), 7.0);
        assert_eq!(f32::from_le_bytes(b[4..8].try_into().unwrap()), 1.0);
    }

    #[test]
    fn the_getter_reports_clusters_at_a_point_with_why_each_light_was_picked() {
        let lights: Vec<PlacedLight> = (0..6).map(|i| light(i as f32, [1.0 + i as f32, 1.0, 1.0], 5.0, true)).collect();
        let mut set = ClusterSet::new(&[
            ClusterFixed { openness: 0.2, lights, bounds: Some([0.0, 10.0, 0.0, 10.0, 0.0, 5.0]) },
            ClusterFixed { openness: 1.0, lights: vec![], bounds: Some([10.0, 20.0, 0.0, 10.0, 0.0, 5.0]) },
        ]);
        set.follow(&day());
        assert_eq!(set.at([1.0, 1.0, 1.0]), vec![0]);
        assert_eq!(set.at([10.0, 1.0, 1.0]), vec![0, 1], "a shared face is in both");
        assert!(set.at([50.0, 0.0, 0.0]).is_empty());
        let info = &set.info_at([1.0, 1.0, 1.0])[0];
        assert_eq!((info.index, info.openness, info.overridden), (0, 0.2, false));
        assert_eq!(info.lights.len(), MAX_LIGHTS);
        assert!(info.lights.iter().all(|l| l.why == Why::Strongest));
        assert_eq!(info.spare.len(), 2);
        assert_eq!(info.upper, set.records()[0].upper());
    }

    #[test]
    fn an_override_applies_at_the_next_follow_and_clears() {
        let lights: Vec<PlacedLight> = (0..6).map(|i| light(i as f32, [1.0 + i as f32, 1.0, 1.0], 5.0, true)).collect();
        let mut set = ClusterSet::new(&[ClusterFixed { openness: 1.0, lights, bounds: None }]);
        set.follow(&day());
        let built = set.records()[0];
        set.set_cluster_override(0, ClusterOverride { hemi: Some([[0.9, 0.1, 0.1], [0.2, 0.0, 0.0]]), bounce: Some(0.0), lights: Some(vec![1, 99, 3]) });
        assert_eq!(set.records()[0], built, "not before the next frame");
        assert!(set.follow(&day()), "the same sky still rewrites after an override");
        let rec = set.records()[0];
        assert_eq!(rec.upper(), [0.9, 0.1, 0.1]);
        assert_eq!(rec.bounce(), [0.0; 3]);
        assert_eq!(rec.light_count(), 2, "the id with no candidate is dropped");
        assert_eq!(rec.light(1).0[0], 2.0);
        let info = set.info(0).unwrap();
        assert!(info.overridden && info.lights.iter().all(|l| l.why == Why::Override));
        // Saved and restored per map.
        let file = set.overrides_file("a10");
        let json = serde_json::to_string(&file).unwrap();
        let back: OverrideFile = serde_json::from_str(&json).unwrap();
        assert_eq!(back, file);
        set.clear_overrides();
        assert!(!set.apply_overrides_file("a30", &back), "another map's file is refused");
        assert!(set.apply_overrides_file("a10", &back));
        assert!(set.follow(&day()));
        assert_eq!(set.records()[0].upper(), [0.9, 0.1, 0.1]);
        set.clear_cluster_override(0);
        assert!(set.follow(&day()));
        assert_eq!(set.records()[0], built);
    }
}
