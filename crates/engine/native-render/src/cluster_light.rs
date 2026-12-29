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

/// The record index of geometry no cluster owns (a placement's instance):
/// open sky, no lights, written after the clusters' ([`ClusterSet::outdoor`]).
pub const OUTDOOR: u32 = 511;

/// The most clusters a set holds (the indices under [`OUTDOOR`]).
pub const MAX_CLUSTERS: usize = OUTDOOR as usize;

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
/// The share of a shut cluster's own lights' colour its ambient takes (the
/// light they bounce round the room), per light, faded out as the cluster
/// opens. A **Guess**, set on the lab against retail interiors.
pub const LIGHT_FILL: f32 = 0.06;
/// The most luminance the fill gives: a few bright lamps (Coagulation's
/// base lights are 1.19) never outshine the sky's own ambient.
pub const LIGHT_FILL_MAX: f32 = 0.08;
/// The sky view (`level_world::sky_view`) at which a cluster is as open as
/// a field: a canyon floor or a courtyard sees about half the sky and is
/// lit as outdoors. Openness is the sky view over this, to 1.
pub const SKY_VIEW_OPEN: f32 = 0.5;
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

/// The night's share of the look at one time of day, in the fields of
/// `day_cycle::NightLight` (lane 4's `night_light(hour, world)`): feed it
/// from there. Pure here; no night model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NightShare {
    /// 0 by day to 1 at full night.
    pub night: f32,
    /// The moonlight's colour times strength, times `night`.
    pub moon: [f32; 3],
    /// The night's `[up, down]` hemisphere targets at full night.
    pub sky_hemi: [[f32; 3]; 2],
    /// The fog's tint at full night.
    pub fog_tint: [f32; 3],
}

impl NightShare {
    fn mix(&self, day: [f32; 3], night: [f32; 3]) -> [f32; 3] {
        let t = finite(self.night, 0.0).clamp(0.0, 1.0);
        std::array::from_fn(|k| day[k] * (1.0 - t) + night[k] * t)
    }
}

/// The night's share now, for the frame's cluster constants: the
/// Halo-based night values (`day_cycle::night_light`, tunable in Studio)
/// at `sun_live`'s hour. `None` with no clock set (the sky's own day sun).
pub fn night_now() -> Option<NightShare> {
    let hour = crate::sun_live::time_now()?;
    let n = crate::day_cycle::night_light(hour, &crate::day_cycle::world());
    Some(NightShare { night: n.night, moon: n.moon, sky_hemi: n.sky_hemi, fog_tint: n.fog_tint })
}

impl SkyFollow {
    /// The day's inputs mixed towards the night's: the hemisphere and fog by
    /// the share of night. The moon is not added to `light`: the sun block
    /// carries the casting light (its direction, and its colour and strength
    /// through the stage's tint), so the record holds the authored sun and
    /// the shader scales it by whichever is up.
    pub fn with_night(mut self, n: &NightShare) -> Self {
        self.hemisphere = [n.mix(self.hemisphere[0], n.sky_hemi[0]), n.mix(self.hemisphere[1], n.sky_hemi[1])];
        self.fog_tint = n.mix(self.fog_tint, n.fog_tint);
        self
    }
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
    /// `upper` rgb with sky openness in `w`, `ground` rgb, `bounce` rgb with the light count in `w`,
    /// `sun` rgb, then per light a position and range and a colour, then the
    /// cluster's probe grid: origin and spacing, and its size in probes with
    /// its first atlas slice (zero for none, `level_world::gi_volume::Layout::records`).
    pub rows: [[f32; 4]; 14],
}

impl GpuCluster {
    /// The shared header's spare rows carry the change from the map's
    /// daylight. Use the true sun here even when the moon casts shadows.
    /// `strength` is what is left of the sun (`sun_live::scale`): the baked
    /// page has it whole, so a sun behind cloud leaves that page as a turned
    /// one does.
    pub fn set_daylight(&mut self, tint: [f32; 3], night: f32, suns: Option<([f32; 3], [f32; 3])>, strength: f32) {
        let departure = suns.map_or(0.0, |(tag, live)| {
            // Fade out baked directional shading over roughly 45 degrees.
            let dot = tag.iter().zip(live).map(|(a, b)| a * b).sum::<f32>();
            let t = ((1.0 - dot) / 0.3).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        });
        self.rows[2] = [tint[0], tint[1], tint[2], night];
        let dimmed = (1.0 - strength).abs().min(1.0);
        self.rows[3] = [departure.max(night).max(dimmed), dials::detail(), 0.0, 0.0];
    }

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

/// The record index the probe volume's header is stored at: after the
/// clusters' and the outdoor one (`shaders::psh::DYNAMIC_GI_HEADER`).
pub const GI_HEADER: usize = OUTDOOR as usize + 1;

/// The probe volume's header record
/// (`level_world::gi_volume`; the fields are `shaders::psh::DYNAMIC_GI_HEADER`'s):
/// `upper` the atlas size in probes (xyz) and 1 where a baked volume is
/// bound; `ground` the dials' gains (sun bounce, emissive, fill) and 1 where
/// `dynamic.gi` is on. `atlas` is `None` while no volume is bound or its
/// bake has not landed. Written each frame, so a dial edit lands at once.
pub fn gi_header(atlas: Option<[usize; 3]>) -> GpuCluster {
    let mut rows = [[0.0f32; 4]; 14];
    if let Some(a) = atlas {
        rows[0] = [a[0] as f32, a[1] as f32, a[2] as f32, 1.0];
    }
    rows[1] = [dials::gi_bounce(), 1.0, dials::gi_fill(), if dials::gi() > 0.5 { 1.0 } else { 0.0 }];
    GpuCluster { rows }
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

/// The ambient a cluster at `openness` takes from its own `lights`: their
/// colour times [`LIGHT_FILL`] each, at most [`LIGHT_FILL_MAX`] luminance,
/// none where the cluster is open (the sky's ambient carries it there).
pub fn light_fill<'a>(openness: f32, lights: impl Iterator<Item = &'a PlacedLight>) -> [f32; 3] {
    let shut = 1.0 - finite(openness, 0.0).clamp(0.0, 1.0);
    let mut sum = [0.0f32; 3];
    for l in lights {
        let c = clean(l.colour);
        for k in 0..3 {
            sum[k] += c[k];
        }
    }
    let fill = sum.map(|v| v * LIGHT_FILL);
    let luma = 0.2126 * fill[0] + 0.7152 * fill[1] + 0.0722 * fill[2];
    let cap = if luma > LIGHT_FILL_MAX { LIGHT_FILL_MAX / luma } else { 1.0 };
    fill.map(|v| v * cap * shut)
}

/// Live look dials on every record (`dynamic.ambient`, `dynamic.sun`,
/// `dynamic.sun_saturation`): scales on the sky's hemisphere and the sun,
/// and how much of the sky light's hue the sun keeps (1 all, 0 white at the
/// same luminance). Applied by `ProgramSet::cluster_writes` each frame.
pub mod dials {
    use std::sync::atomic::{AtomicU32, Ordering};

    /// The hemisphere's scale by default: set against Retail on Ivory
    /// Tower and Coagulation (lab 0101, 0103).
    pub const AMBIENT: f32 = 0.6;
    /// The sun's scale by default.
    pub const SUN: f32 = 1.0;
    /// The sun's saturation by default: the sky light's colour normalised
    /// by its luminance is far more saturated than Retail's sunlit faces,
    /// which are near white.
    pub const SUN_SATURATION: f32 = 0.3;

    /// `dynamic.gi` by default: the probe volume on.
    pub const GI: f32 = 1.0;
    /// `dynamic.gi.bounce` by default: a scale on the sun's bounce.
    pub const GI_BOUNCE: f32 = 1.0;
    /// `dynamic.gi.fill` by default: the share of a cluster's hemisphere and
    /// bounce kept where the volume does not see the sky.
    // Openness already attenuated the room. A probe with zero sky
    // visibility must not attenuate that indirect light a second time.
    pub const GI_FILL: f32 = 1.0;
    /// Maximum share of the map's original light on paged surfaces.
    pub const DETAIL: f32 = 0.94;
    static DETAIL_V: AtomicU32 = AtomicU32::new(DETAIL.to_bits());

    /// `dynamic.detail`, 0 for cluster lighting alone.
    pub fn set_detail(v: f32) {
        put(&DETAIL_V, v, 1.0)
    }
    pub fn detail() -> f32 {
        get(&DETAIL_V)
    }

    static GI_V: AtomicU32 = AtomicU32::new(0x3f80_0000);
    static GI_BOUNCE_V: AtomicU32 = AtomicU32::new(0x3f80_0000);
    static GI_FILL_V: AtomicU32 = AtomicU32::new(GI_FILL.to_bits());
    static AMBIENT_V: AtomicU32 = AtomicU32::new(0x3f19_999a);
    static SUN_V: AtomicU32 = AtomicU32::new(0x3f80_0000);
    static SAT_V: AtomicU32 = AtomicU32::new(0x3e99_999a);

    fn put(a: &AtomicU32, v: f32, hi: f32) {
        if v.is_finite() {
            a.store(v.clamp(0.0, hi).to_bits(), Ordering::Relaxed);
        }
    }
    fn get(a: &AtomicU32) -> f32 {
        f32::from_bits(a.load(Ordering::Relaxed))
    }

    /// `dynamic.gi`: above 0.5 the probe volume lights the clusters, else
    /// their hemisphere and bounce do.
    pub fn set_gi(v: f32) {
        put(&GI_V, v, 1.0)
    }
    /// `dynamic.gi.bounce`, 0 to 8.
    pub fn set_gi_bounce(v: f32) {
        put(&GI_BOUNCE_V, v, 8.0)
    }
    /// `dynamic.gi.fill`, 0 to 1.
    pub fn set_gi_fill(v: f32) {
        put(&GI_FILL_V, v, 1.0)
    }
    pub fn gi() -> f32 {
        get(&GI_V)
    }
    pub fn gi_bounce() -> f32 {
        get(&GI_BOUNCE_V)
    }
    pub fn gi_fill() -> f32 {
        get(&GI_FILL_V)
    }

    /// `dynamic.ambient`, 0 to 4.
    pub fn set_ambient(v: f32) {
        put(&AMBIENT_V, v, 4.0)
    }
    /// `dynamic.sun`, 0 to 4.
    pub fn set_sun(v: f32) {
        put(&SUN_V, v, 4.0)
    }
    /// `dynamic.sun_saturation`, 0 to 1.
    pub fn set_sun_saturation(v: f32) {
        put(&SAT_V, v, 1.0)
    }
    pub fn ambient() -> f32 {
        get(&AMBIENT_V)
    }
    pub fn sun() -> f32 {
        get(&SUN_V)
    }
    pub fn sun_saturation() -> f32 {
        get(&SAT_V)
    }

    /// `sky` under the dials: the hemisphere scaled, the sun scaled and
    /// pulled to white at its luminance by `1 - saturation`.
    pub fn apply(mut sky: super::SkyFollow) -> super::SkyFollow {
        let a = ambient();
        sky.hemisphere = sky.hemisphere.map(|h| h.map(|c| c * a));
        let l = sky.light;
        let luma = 0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2];
        let (s, k) = (sun_saturation(), sun());
        sky.light = l.map(|c| (luma + (c - luma) * s) * k);
        sky
    }
}

/// The clusters' constants: the fixed part kept from the load, and the
/// records the sky-following part last filled.
#[derive(Clone, Debug)]
pub struct ClusterSet {
    fixed: Vec<Fixed>,
    records: Vec<GpuCluster>,
    /// Each cluster's probe grid rows, where it has one ([`Self::set_boxes`]).
    boxes: Vec<Option<[[f32; 4]; 2]>>,
    /// Diffuse wall light at the authored sun, where the level provides it.
    wall_light: Vec<Option<[f32; 3]>>,
    last: Option<(SkyFollow, [f32; 3], f32)>,
    overrides: std::collections::BTreeMap<usize, ClusterOverride>,
    outdoor: GpuCluster,
    generation: u64,
    override_generation: u64,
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
        let mut fixed = fixed;
        fixed.truncate(MAX_CLUSTERS);
        let mut set = Self {
            records: vec![GpuCluster::default(); fixed.len()],
            boxes: vec![None; fixed.len()],
            fixed,
            wall_light: Vec::new(),
            last: None,
            overrides: Default::default(),
            outdoor: GpuCluster::default(),
            generation: 0,
            override_generation: 0,
        };
        set.fill(&SkyFollow::default(), [1.0; 3], 0.0);
        set.last = None;
        set
    }

    pub(crate) fn set_wall_light(&mut self, light: Vec<Option<[f32; 3]>>) {
        self.wall_light = light;
        self.last = None;
    }

    fn fill(&mut self, sky: &SkyFollow, tint: [f32; 3], night: f32) {
        let exposure = finite(sky.exposure, 1.0).max(0.0);
        let sun = clean(sky.light).map(|v| v * exposure);
        {
            let (up, down) = ambient(1.0, sky);
            let b = bounce(1.0, sky);
            let mut rows = [[0.0f32; 4]; 14];
            rows[0] = [up[0], up[1], up[2], 1.0];
            rows[1] = [down[0], down[1], down[2], 0.0];
            rows[2] = [b[0], b[1], b[2], 0.0];
            rows[3] = [sun[0], sun[1], sun[2], 0.0];
            self.outdoor.rows = rows;
        }
        for (i, (rec, f)) in self.records.iter_mut().zip(&self.fixed).enumerate() {
            let ov = self.overrides.get(&i);
            let (mut up, mut down) = ambient(f.openness, sky);
            if let Some([u, d]) = ov.and_then(|o| o.hemi) {
                let floor: [f32; 3] = std::array::from_fn(|k| FLOOR_ABS.max(FLOOR_SHARE * clean(sky.hemisphere[0])[k] * exposure));
                up = std::array::from_fn(|k| clean(u)[k].max(floor[k]));
                down = std::array::from_fn(|k| clean(d)[k].max(floor[k] * 0.5));
            }
            let scale = ov.and_then(|o| o.bounce).map_or(1.0, |s| finite(s, 1.0).clamp(0.0, MAX_BOUNCE_SCALE));
            let mut b = bounce(f.openness, sky).map(|v| v * scale);
            let lights = Self::record_lights(f, ov);
            if ov.and_then(|o| o.hemi).is_none() {
                let fill = light_fill(f.openness, lights.iter().map(|(l, _)| l));
                up = std::array::from_fn(|k| up[k] + fill[k]);
                down = std::array::from_fn(|k| down[k] + fill[k] * 0.5);
                // The wall estimate includes the room's diffuse bounce and
                // lamp fill. Keep direct lights, probe detail and the live
                // sun separate. Fade back to the night model at dusk.
                if let Some(Some(wall)) = self.wall_light.get(i) {
                    let mix = |h: [f32; 3]| std::array::from_fn(|k| {
                        wall[k] * tint[k] * exposure * (1.0 - night) + h[k] * night
                    });
                    up = mix(up);
                    down = mix(down);
                    b = b.map(|v| v * night);
                }
            }
            let mut rows = [[0.0f32; 4]; 14];
            rows[0] = [up[0], up[1], up[2], f.openness];
            rows[1] = [down[0], down[1], down[2], 0.0];
            rows[2] = [b[0], b[1], b[2], lights.len() as f32];
            rows[3] = [sun[0], sun[1], sun[2], 0.0];
            for (i, (l, _)) in lights.iter().enumerate() {
                rows[4 + 2 * i] = [l.position[0], l.position[1], l.position[2], l.range];
                rows[5 + 2 * i] = [l.colour[0], l.colour[1], l.colour[2], 0.0];
            }
            if let Some(Some(b)) = self.boxes.get(i) {
                rows[12] = b[0];
                rows[13] = b[1];
            }
            rec.rows = rows;
        }
    }

    /// Gives clusters their probe grids' rows (`Layout::records`: cluster
    /// index, origin and spacing, size and first atlas slice); a cluster
    /// named by none has no grid and keeps the hemisphere. Uploads at the
    /// next [`Self::follow`].
    pub fn set_boxes(&mut self, boxes: &[(u32, [[f32; 4]; 2])]) {
        self.boxes = vec![None; self.fixed.len()];
        for (c, rows) in boxes {
            if let Some(slot) = self.boxes.get_mut(*c as usize) {
                *slot = Some(*rows);
            }
        }
        self.last = None;
        self.generation += 1;
    }

    /// The clusters under `openness` (shut or part covered) with their
    /// bounds: the ones that get a probe grid.
    pub fn interiors(&self, openness: f32) -> Vec<(u32, [f32; 6])> {
        self.fixed
            .iter()
            .enumerate()
            .filter(|(_, f)| f.openness < openness)
            .filter_map(|(i, f)| f.bounds.map(|b| (i as u32, b)))
            .collect()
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
        self.overrides_changed();
    }

    /// Clears cluster `cluster`'s override.
    pub fn clear_cluster_override(&mut self, cluster: usize) {
        if self.overrides.remove(&cluster).is_some() {
            self.last = None;
            self.overrides_changed();
        }
    }

    /// Clears every override.
    pub fn clear_overrides(&mut self) {
        if !self.overrides.is_empty() {
            self.overrides.clear();
            self.last = None;
            self.overrides_changed();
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
        self.overrides_changed();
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
        self.follow_tinted(sky, [1.0; 3], 0.0)
    }

    pub(crate) fn follow_tinted(&mut self, sky: &SkyFollow, tint: [f32; 3], night: f32) -> bool {
        let key = (*sky, tint, night);
        if self.last == Some(key) {
            return false;
        }
        self.fill(sky, tint, night);
        self.last = Some(key);
        self.generation += 1;
        true
    }

    fn overrides_changed(&mut self) {
        self.generation += 1;
        self.override_generation += 1;
    }

    /// Revision for conditional override writes. Following a moving sky
    /// updates the GPU records without changing any authored overrides.
    pub fn override_generation(&self) -> u64 {
        self.override_generation
    }

    /// The revision: bumped by every [`Self::follow`] that changed a record
    /// and every override set, cleared or applied, so a tool can tell its
    /// view is stale.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The record of geometry no cluster owns ([`OUTDOOR`]).
    pub fn outdoor(&self) -> &GpuCluster {
        &self.outdoor
    }

    /// The records, indexed by cluster.
    pub fn records(&self) -> &[GpuCluster] {
        &self.records
    }

    /// The records as the storage buffer's bytes.
    pub fn bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.records)
    }

    /// Every light some cluster may take, once each (by [`PlacedLight::id`]),
    /// strongest first: the level's baked lights as its source counted them,
    /// which the probe volume's rays bounce.
    pub fn lights(&self) -> Vec<PlacedLight> {
        let mut seen = std::collections::HashSet::new();
        let mut all: Vec<PlacedLight> = self.fixed.iter().flat_map(|f| f.candidates.iter().copied()).filter(|l| seen.insert(l.id)).collect();
        all.sort_by(|a, b| b.strength().total_cmp(&a.strength()).then(a.id.cmp(&b.id)));
        all
    }
}

/// The draw block a batch binds beside the cluster buffer
/// (`XpsDynDraw`): the cluster's index and whether the light is written
/// to the power 1 / 2.2.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DrawBlock {
    /// The sky group bound a stand-in because this batch has no decoded page.
    pub missing_page: bool,
    /// The cluster's index in the buffer.
    pub cluster: u32,
    /// 1 where the page's units are gamma 2.2.
    pub gamma: bool,
    /// Whether Dynamic's stage draws (`w`): off, a branch program draws
    /// the bundle's arm.
    pub on: bool,
}

impl DrawBlock {
    /// The block's size in bytes.
    pub const SIZE: usize = 16;

    /// The block of a batch Dynamic's stage draws, in cluster `cluster`.
    pub fn dynamic(cluster: u32, gamma: bool) -> Self {
        Self { cluster, gamma, on: true, missing_page: false }
    }

    /// The uniform bytes in WGSL member order.
    pub fn to_bytes(&self) -> [u8; Self::SIZE] {
        let v = [self.cluster as f32, f32::from(self.gamma), f32::from(self.missing_page), f32::from(self.on)];
        let mut out = [0u8; Self::SIZE];
        for (o, f) in out.chunks_exact_mut(4).zip(v) {
            o.copy_from_slice(&f.to_le_bytes());
        }
        out
    }
}


// ---------------------------------------------------------------------
// The seam: a game says how its level becomes cluster inputs.
// ---------------------------------------------------------------------

/// One cluster's geometry as a level's loader knows it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClusterGeom {
    /// Axis bounds (min x, max x, min y, max y, min z, max z).
    pub bounds: Option<[f32; 6]>,
    /// Whether the cluster sees the sky (its sky selector names one). A
    /// retail BSP names one for nearly every cluster, interiors too: a
    /// fallback for a level with no [`Self::sky_view`].
    pub sees_sky: bool,
    /// The share of the sky the cluster's surfaces see, measured from the
    /// level's geometry (`level_world::sky_view::measure`); `None` where
    /// nothing was measured.
    pub sky_view: Option<f32>,
}

/// A level's authored sky, in page units: what the day's hemisphere, fog
/// and sun are before the time of day moves them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AuthoredSky {
    /// `[upper, lower]` hemisphere colours.
    pub hemisphere: [[f32; 3]; 2],
    /// The fog's tint.
    pub fog_tint: [f32; 3],
    /// The sun's colour times power.
    pub sun: [f32; 3],
}

/// What a game's source is given about a loaded level. Plain values: no tag
/// struct, no game.
#[derive(Clone, Debug, Default)]
pub struct LevelFacts<'a> {
    /// The map's name.
    pub map: &'a str,
    /// The word a level's converter wrote at its lightmap root's marker
    /// slot, which a game's source claims its levels by; `None` for a
    /// level that carries none.
    pub marker: Option<u32>,
    pub clusters: &'a [ClusterGeom],
    /// Each portal's two cluster indices.
    pub portals: &'a [[u16; 2]],
    /// The placed lights the level's loader found (any kind; the source
    /// keeps what it counts).
    pub lights: &'a [PlacedLight],
    pub sky: AuthoredSky,
}

/// What a source builds: the fixed inputs and the authored sky the day
/// cycle follows from.
#[derive(Clone, Debug)]
pub struct ClusterInputs {
    pub clusters: Vec<ClusterFixed>,
    pub day: SkyFollow,
}

/// How far a portal carries the open sky's light: each portal between a
/// cluster and the sky keeps this share.
pub const PORTAL_CARRY: f32 = 0.5;

/// Daylight in each cluster through the portals: a cluster that sees the sky
/// is 1, and each portal away from one keeps [`PORTAL_CARRY`] of its
/// neighbour's, so a doorway blends and a room behind two doors is dim. A
/// cluster no portal reaches the sky from is 0. `clusters` is the count.
pub fn portal_openness(clusters: usize, portals: &[[u16; 2]], sees_sky: &[bool]) -> Vec<f32> {
    let mut open: Vec<f32> = (0..clusters).map(|i| if sees_sky.get(i).copied().unwrap_or(false) { 1.0 } else { 0.0 }).collect();
    // Relax until nothing improves (shortest portal path wins); bounded by
    // the cluster count.
    for _ in 0..clusters.max(1) {
        let mut changed = false;
        for p in portals {
            let (a, b) = (usize::from(p[0]), usize::from(p[1]));
            if a >= clusters || b >= clusters {
                continue;
            }
            let (oa, ob) = (open[a], open[b]);
            if oa * PORTAL_CARRY > ob + 1e-6 {
                open[b] = oa * PORTAL_CARRY;
                changed = true;
            }
            if ob * PORTAL_CARRY > open[a] + 1e-6 {
                open[a] = ob * PORTAL_CARRY;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    open
}

/// Portals taken from the clusters' bounds where a level's loader has none:
/// two clusters whose boxes touch or overlap (within `gap` world units).
pub fn portals_from_bounds(clusters: &[ClusterGeom], gap: f32) -> Vec<[u16; 2]> {
    let mut out = Vec::new();
    for i in 0..clusters.len() {
        for j in (i + 1)..clusters.len() {
            let (Some(a), Some(b)) = (clusters[i].bounds, clusters[j].bounds) else { continue };
            if (0..3).all(|k| a[2 * k] <= b[2 * k + 1] + gap && b[2 * k] <= a[2 * k + 1] + gap)
                && let (Ok(i), Ok(j)) = (u16::try_from(i), u16::try_from(j))
            {
                out.push([i, j]);
            }
        }
    }
    out
}

/// The distance from `p` to the box `b` (0 inside).
fn box_distance(b: [f32; 6], p: [f32; 3]) -> f32 {
    (0..3).map(|k| (b[2 * k] - p[k]).max(p[k] - b[2 * k + 1]).max(0.0).powi(2)).sum::<f32>().sqrt()
}

/// A game's way from a loaded level to cluster inputs
/// (docs/dev/multi-game.md, "Seams"): the engine names no game. A source
/// claims levels by what their converter wrote ([`LevelFacts::marker`]);
/// the one that claims none is the fallback ([`register`]).
pub trait ClusterSource: Send + Sync {
    /// Who builds, for the log.
    fn name(&self) -> &'static str;
    /// Whether this source's game made the level.
    fn claims(&self, facts: &LevelFacts<'_>) -> bool;
    /// The lights this source counts, among the facts'. The default keeps
    /// the baked ones, as the loader marked them.
    fn lights(&self, facts: &LevelFacts<'_>) -> Vec<PlacedLight> {
        facts.lights.iter().copied().filter(|l| l.bake_only).collect()
    }
    /// The day's inputs from the level's authored sky; the default takes
    /// them as they are.
    fn day(&self, facts: &LevelFacts<'_>) -> SkyFollow {
        SkyFollow { light: facts.sky.sun, hemisphere: facts.sky.hemisphere, fog_tint: facts.sky.fog_tint, exposure: 1.0 }
    }
    /// Each cluster's fixed input: its openness (the measured sky view
    /// where there is one, else the sky selectors through the portals), and
    /// every light whose reach touches its bounds.
    fn clusters(&self, facts: &LevelFacts<'_>) -> Vec<ClusterFixed> {
        let n = facts.clusters.len();
        let sky: Vec<bool> = facts.clusters.iter().map(|c| c.sees_sky).collect();
        let derived;
        let portals = if facts.portals.is_empty() {
            derived = portals_from_bounds(facts.clusters, 1.0);
            &derived[..]
        } else {
            facts.portals
        };
        let open = portal_openness(n, portals, &sky);
        let lights = self.lights(facts);
        facts
            .clusters
            .iter()
            .zip(open)
            .map(|(g, openness)| ClusterFixed {
                openness: g.sky_view.filter(|v| v.is_finite()).map_or(openness, |v| (v / SKY_VIEW_OPEN).clamp(0.0, 1.0)),
                bounds: g.bounds,
                lights: g
                    .bounds
                    .map(|b| lights.iter().copied().filter(|l| box_distance(b, l.position) < l.range).collect())
                    .unwrap_or_default(),
            })
            .collect()
    }
    /// Both, as the glue installs them.
    fn build(&self, facts: &LevelFacts<'_>) -> ClusterInputs {
        ClusterInputs { clusters: self.clusters(facts), day: self.day(facts) }
    }
}

/// The source that claims every level and changes nothing: what a level no
/// game's source claims is built with.
pub struct Neutral;

impl ClusterSource for Neutral {
    fn name(&self) -> &'static str {
        "neutral"
    }
    fn claims(&self, _: &LevelFacts<'_>) -> bool {
        true
    }
}

static SOURCES: std::sync::RwLock<Vec<Box<dyn ClusterSource>>> = std::sync::RwLock::new(Vec::new());

/// Adds a game's source to those [`inputs_for`] asks. Each game's
/// `register()` calls this once at startup.
pub fn register(source: Box<dyn ClusterSource>) {
    SOURCES.write().unwrap_or_else(|e| e.into_inner()).push(source);
}

/// The inputs of the first registered source that claims the level (else
/// [`Neutral`]), and its name.
pub fn inputs_for(facts: &LevelFacts<'_>) -> (&'static str, ClusterInputs) {
    let all = SOURCES.read().unwrap_or_else(|e| e.into_inner());
    match all.iter().find(|s| s.claims(facts)) {
        Some(s) => (s.name(), s.build(facts)),
        None => (Neutral.name(), Neutral.build(facts)),
    }
}

impl ClusterSet {
    /// A set from `inputs`, followed to the day's sky at once.
    pub fn from_inputs(inputs: &ClusterInputs) -> Self {
        let mut set = Self::new(&inputs.clusters);
        set.follow(&inputs.day);
        set
    }
}

/// The set the active world draws with, shared with tooling: owned by the
/// world's load, read by Studio ([`ClusterSet::generation`] says if stale).
pub type SharedClusters = std::sync::Arc<std::sync::Mutex<ClusterSet>>;
#[cfg(feature = "gpu")]
pub use gpu::{CAPACITY, ClusterBuffer, Shared, branch_layout_entries, draw_buffer, layout_entries, registered, volume_generation};

#[cfg(feature = "gpu")]
mod gpu {
    use super::{ClusterSet, DrawBlock};
    use shaders::psh::DYNAMIC_LIGHT_BINDINGS;

    /// The layout entries a branch program (`dynamic_branch`) adds: the draw
    /// block (29), the cluster constants (28) and the probe volume's
    /// texture and sampler.
    pub fn branch_layout_entries() -> [wgpu::BindGroupLayoutEntry; 4] {
        let [draw, clusters] = shaders::psh::DYNAMIC_BRANCH_BINDINGS;
        let [block, storage, tex, smp] = layout_entries();
        [wgpu::BindGroupLayoutEntry { binding: draw, ..block }, wgpu::BindGroupLayoutEntry { binding: clusters, ..storage }, tex, smp]
    }

    /// A draw block's buffer.
    pub fn draw_buffer(device: &wgpu::Device, block: DrawBlock) -> wgpu::Buffer {
        use wgpu::util::DeviceExt;
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("dynamic draw block"),
            contents: &block.to_bytes(),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        })
    }

    /// The layout entries a program with `dynamic_light` adds to its texture
    /// group: the draw block, the cluster constants, and the probe volume's
    /// texture and sampler.
    pub fn layout_entries() -> [wgpu::BindGroupLayoutEntry; 4] {
        let [block, clusters] = DYNAMIC_LIGHT_BINDINGS;
        let [tex, smp] = crate::level_world::gi_volume::GiGpu::layout_entries();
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
            tex,
            smp,
        ]
    }

    /// The records the device's shared buffer holds at most (a BSP's
    /// cluster index is nine bits), and after them the probe volume's
    /// header ([`super::GI_HEADER`]).
    pub const CAPACITY: usize = super::GI_HEADER + 1;

    /// Bumped each time a device's probe volume is replaced
    /// ([`Shared::set_volume`]): the groups that bound the old one bind again
    /// (`ProgramSet::refilter`).
    static VOLUME_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// The probe volume's generation.
    pub fn volume_generation() -> u64 {
        VOLUME_GENERATION.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// What every Dynamic program of a device binds: the cluster buffer
    /// and a draw block (cluster 0) for a batch that names no cluster of
    /// its own.
    #[derive(Debug)]
    pub struct Shared {
        pub clusters: ClusterBuffer,
        pub draw: wgpu::Buffer,
        volume: std::sync::Mutex<std::sync::Arc<crate::level_world::gi_volume::GiGpu>>,
    }

    impl Shared {
        /// The probe volume's texture the groups bind: a one-probe zero
        /// volume (the header says none is bound) until a level installs one.
        pub fn volume(&self) -> std::sync::Arc<crate::level_world::gi_volume::GiGpu> {
            std::sync::Arc::clone(&self.volume.lock().unwrap_or_else(|e| e.into_inner()))
        }

        /// Replaces the probe volume's texture. Groups made before bind the
        /// old one until they bind again ([`volume_generation`]).
        pub fn set_volume(&self, volume: crate::level_world::gi_volume::GiGpu) {
            *self.volume.lock().unwrap_or_else(|e| e.into_inner()) = std::sync::Arc::new(volume);
            VOLUME_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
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
        let blank = crate::level_world::gi_volume::GiGpu::new(device, [crate::level_world::gi_volume::SLOTS, 1, 1]);
        let shared = std::sync::Arc::new(Shared { clusters, draw, volume: std::sync::Mutex::new(std::sync::Arc::new(blank)) });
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
            let at = (super::OUTDOOR as usize * shaders::psh::DYNAMIC_CLUSTER_STRIDE) as u64;
            if at + shaders::psh::DYNAMIC_CLUSTER_STRIDE as u64 <= self.buffer.size() {
                queue.write_buffer(&self.buffer, at, bytemuck::bytes_of(set.outdoor()));
            }
        }

        /// A branch program's entries ([`shaders::psh::DYNAMIC_BRANCH_BINDINGS`])
        /// and the probe volume `gi`'s.
        pub fn branch_entries<'a>(&'a self, block: &'a wgpu::Buffer, gi: &'a crate::level_world::gi_volume::GiGpu) -> [wgpu::BindGroupEntry<'a>; 4] {
            let [b, c] = shaders::psh::DYNAMIC_BRANCH_BINDINGS;
            let [tex, smp] = gi.entries();
            [
                wgpu::BindGroupEntry { binding: b, resource: block.as_entire_binding() },
                wgpu::BindGroupEntry { binding: c, resource: self.buffer.as_entire_binding() },
                tex,
                smp,
            ]
        }

        /// The write of the probe volume's header record.
        pub fn header_write(&self, header: &super::GpuCluster) -> (wgpu::Buffer, u64, Vec<u8>) {
            let at = (super::GI_HEADER * shaders::psh::DYNAMIC_CLUSTER_STRIDE) as u64;
            (self.buffer.clone(), at, bytemuck::bytes_of(header).to_vec())
        }

        /// The buffer's writes for `set`: the records and the outdoor one.
        pub fn writes(&self, set: &ClusterSet) -> Vec<(wgpu::Buffer, u64, Vec<u8>)> {
            let bytes = set.bytes();
            let n = bytes.len().min(self.buffer.size() as usize);
            let at = (super::OUTDOOR as usize * shaders::psh::DYNAMIC_CLUSTER_STRIDE) as u64;
            vec![
                (self.buffer.clone(), 0, bytes[..n].to_vec()),
                (self.buffer.clone(), at, bytemuck::bytes_of(set.outdoor()).to_vec()),
            ]
        }

        /// The group entry at the cluster binding, the draw block's from
        /// `block`, and the probe volume `gi`'s.
        pub fn entries<'a>(&'a self, block: &'a wgpu::Buffer, gi: &'a crate::level_world::gi_volume::GiGpu) -> [wgpu::BindGroupEntry<'a>; 4] {
            let [b, c] = DYNAMIC_LIGHT_BINDINGS;
            let [tex, smp] = gi.entries();
            [
                wgpu::BindGroupEntry { binding: b, resource: block.as_entire_binding() },
                wgpu::BindGroupEntry { binding: c, resource: self.buffer.as_entire_binding() },
                tex,
                smp,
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
        assert_eq!(std::mem::size_of::<GpuCluster>(), 224);
        assert_eq!(set.bytes().len(), 2 * 224);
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
    fn a_shaded_wall_keeps_its_daylight_when_the_probes_arrive_and_follows_the_sky() {
        let mut set = ClusterSet::new(&[ClusterFixed::default(), ClusterFixed::default()]);
        let sky = SkyFollow { hemisphere: [[0.2; 3], [0.1; 3]], ..Default::default() };
        let wall = [0.08, 0.09, 0.14];
        set.set_wall_light(vec![Some(wall)]);
        set.follow(&sky);
        let fallback = set.records()[1];
        let fill = gi_header(Some([1; 3])).rows[1][2];
        assert_eq!(set.records()[0].upper().map(|v| v * fill), wall);
        assert_eq!(set.records()[0].ground(), wall);
        assert!(set.follow_tinted(&sky, [0.5; 3], 0.0));
        assert_eq!(set.records()[0].upper(), wall.map(|v| v * 0.5));
        assert_eq!(set.records()[1], fallback);
        assert!(set.follow_tinted(&sky, [0.5; 3], 1.0));
        assert_eq!(set.records()[0], fallback);
    }

    #[test]
    fn the_probe_volumes_header_holds_the_lattice_and_the_dials() {
        let h = gi_header(Some([10, 20, 30]));
        assert_eq!(h.rows[0], [10.0, 20.0, 30.0, 1.0]);
        assert_eq!(h.rows[1], [dials::GI_BOUNCE, 1.0, dials::GI_FILL, 1.0], "the dials' defaults, on");
        let none = gi_header(None);
        assert_eq!(none.rows[0][3], 0.0, "no volume bound");
        assert_eq!(GI_HEADER, OUTDOOR as usize + 1, "after the outdoor record");
        #[cfg(feature = "gpu")]
        assert_eq!(GI_HEADER, shaders::psh::DYNAMIC_GI_HEADER, "where the stage reads it");
    }

    #[test]
    fn the_authored_sun_keeps_detail_and_a_turned_sun_relights_open_faces() {
        let mut header = gi_header(None);
        let tag = [1.0, 0.0, 0.0];
        header.set_daylight([1.0; 3], 0.0, Some((tag, tag)), 1.0);
        assert_eq!(header.rows[2], [1.0, 1.0, 1.0, 0.0]);
        assert_eq!(header.rows[3][0], 0.0);
        header.set_daylight([1.0; 3], 0.0, Some((tag, tag)), 0.25);
        assert_eq!(header.rows[3][0], 0.75, "a storm leaves a quarter of the sun, and of the page that has it");
        header.set_daylight([1.0; 3], 0.0, Some((tag, [0.0, 1.0, 0.0])), 1.0);
        assert_eq!(header.rows[3][0], 1.0);
        header.set_daylight([0.03; 3], 1.0, None, 1.0);
        assert_eq!(header.rows[3][0], 1.0, "night without a directional sun");
    }

    #[test]
    fn a_clusters_record_holds_its_probe_grid_rows_and_interiors_are_the_shut_ones() {
        let mut set = ClusterSet::new(&[
            ClusterFixed { openness: 0.1, lights: vec![], bounds: Some([0.0, 8.0, 0.0, 6.0, 0.0, 3.0]) },
            ClusterFixed { openness: 0.9, lights: vec![], bounds: Some([8.0, 20.0, 0.0, 6.0, 0.0, 3.0]) },
            ClusterFixed { openness: 0.2, lights: vec![], bounds: None },
        ]);
        assert_eq!(set.interiors(0.8), vec![(0, [0.0, 8.0, 0.0, 6.0, 0.0, 3.0])], "open and unbounded clusters have none");
        let rows = [[1.0, 2.0, 3.0, 0.4], [20.0, 15.0, 8.0, 6.0]];
        set.set_boxes(&[(0, rows)]);
        assert!(set.follow(&day()));
        assert_eq!(set.records()[0].rows[12..], rows[..]);
        assert_eq!(set.records()[0].rows[0][3], 0.1);
        assert_eq!(set.outdoor().rows[0][3], 1.0);
        assert_eq!(set.records()[1].rows[13], [0.0; 4], "no grid: zero");
        assert_eq!(set.outdoor().rows[13], [0.0; 4]);
        assert!(!set.follow(&day()));
    }

    #[test]
    fn the_set_lists_each_light_its_clusters_may_take_once() {
        let a = light(1.0, [1.0; 3], 5.0, true);
        let b = light(2.0, [4.0; 3], 5.0, true);
        let set = ClusterSet::new(&[
            ClusterFixed { openness: 0.0, lights: vec![a, b], bounds: None },
            ClusterFixed { openness: 0.0, lights: vec![a], bounds: None },
        ]);
        let ids: Vec<u32> = set.lights().iter().map(|l| l.id).collect();
        assert_eq!(ids, vec![b.id, a.id], "once each, strongest first");
    }

    #[test]
    fn the_draw_block_holds_the_cluster() {
        let b = DrawBlock::dynamic(7, true).to_bytes();
        assert_eq!(f32::from_le_bytes(b[0..4].try_into().unwrap()), 7.0);
        assert_eq!(f32::from_le_bytes(b[4..8].try_into().unwrap()), 1.0);
        assert_eq!(&b[8..12], &0.0f32.to_le_bytes());
        let missing = DrawBlock { missing_page: true, ..DrawBlock::dynamic(7, true) };
        assert_eq!(&missing.to_bytes()[8..12], &1.0f32.to_le_bytes());
        assert_eq!(f32::from_le_bytes(b[12..16].try_into().unwrap()), 1.0, "on");
        assert_eq!(DrawBlock::default().to_bytes()[12..16], 0.0f32.to_le_bytes(), "off by default");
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
        // Only blue falls below the ceiling floor (12% of the daytime sky).
        assert_eq!(rec.upper(), [0.9, 0.1, 0.12]);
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
        assert_eq!(set.records()[0], rec, "restoring the file restores the entire record");
        set.clear_cluster_override(0);
        assert!(set.follow(&day()));
        assert_eq!(set.records()[0], built);
    }

    #[test]
    fn generation_counts_changes_for_tools() {
        let mut set = ClusterSet::new(&[ClusterFixed { openness: 1.0, lights: vec![], bounds: None }]);
        assert_eq!(set.generation(), 0);
        assert!(set.follow(&day()));
        assert_eq!(set.generation(), 1);
        assert!(!set.follow(&day()));
        assert_eq!(set.generation(), 1, "an unchanged sky is no revision");
        assert_eq!(set.override_generation(), 0);
        set.set_cluster_override(0, ClusterOverride { bounce: Some(2.0), ..Default::default() });
        assert_eq!(set.generation(), 2);
        set.clear_cluster_override(0);
        assert_eq!(set.generation(), 3);
        set.clear_cluster_override(0);
        assert_eq!(set.generation(), 3, "clearing nothing is no revision");
        assert_eq!(set.override_generation(), 2);
        let file = set.overrides_file("map");
        assert!(!set.apply_overrides_file("other", &file));
        assert_eq!(set.override_generation(), 2);
        assert!(set.apply_overrides_file("map", &file));
        assert_eq!(set.override_generation(), 3);
    }

    #[test]
    fn night_mixes_the_hemisphere_and_adds_the_moon() {
        let n = NightShare { night: 1.0, moon: [0.1, 0.12, 0.2], sky_hemi: night().hemisphere, fog_tint: night().fog_tint };
        let full = SkyFollow { light: [0.0; 3], ..day() }.with_night(&n);
        assert_eq!(full.hemisphere, night().hemisphere);
        assert_eq!(full.light, [0.0; 3], "the sun block carries the moon");
        let by_day = day().with_night(&NightShare { night: 0.0, moon: [0.0; 3], ..n });
        assert_eq!(by_day, day());
        let half = day().with_night(&NightShare { night: 0.5, ..n });
        assert!(half.hemisphere[0][2] < day().hemisphere[0][2] && half.hemisphere[0][2] > night().hemisphere[0][2]);
        let mut set = ClusterSet::new(&[ClusterFixed { openness: 1.0, lights: vec![], bounds: None }]);
        set.follow(&day());
        let noon = set.records()[0].upper();
        set.follow(&full);
        assert!(set.records()[0].upper()[2] < noon[2]);
        assert!(set.outdoor().upper().iter().all(|c| *c > 0.0), "the outdoor record follows too");
    }

    #[test]
    fn a_measured_sky_view_sets_the_openness_over_the_sky_selector() {
        let facts_clusters = [
            ClusterGeom { sky_view: Some(0.02), ..geom([0.0, 1.0, 0.0, 1.0, 0.0, 1.0], true) },
            ClusterGeom { sky_view: Some(0.25), ..geom([5.0, 6.0, 0.0, 1.0, 0.0, 1.0], true) },
            ClusterGeom { sky_view: Some(0.7), ..geom([9.0, 10.0, 0.0, 1.0, 0.0, 1.0], false) },
            geom([20.0, 21.0, 0.0, 1.0, 0.0, 1.0], true),
        ];
        let facts = LevelFacts { clusters: &facts_clusters, ..Default::default() };
        let open: Vec<f32> = Neutral.clusters(&facts).iter().map(|c| c.openness).collect();
        assert!(open[0] < 0.05, "a room with a sky selector but no sky in view is shut: {open:?}");
        assert!((open[1] - 0.5).abs() < 1e-5, "a quarter of the sky is half open: {open:?}");
        assert_eq!(open[2], 1.0, "half the sky or more is open: {open:?}");
        assert_eq!(open[3], 1.0, "unmeasured: the sky selector");
    }

    #[test]
    fn a_shut_cluster_takes_a_fill_from_its_own_lights() {
        let lamp = PlacedLight { id: 0, position: [0.5; 3], colour: [1.0, 0.5, 0.2], range: 4.0, bake_only: true };
        let shut = ClusterSet::from_inputs(&ClusterInputs {
            clusters: vec![
                ClusterFixed { openness: 0.0, lights: vec![lamp], bounds: None },
                ClusterFixed { openness: 0.0, lights: vec![], bounds: None },
                ClusterFixed { openness: 1.0, lights: vec![lamp], bounds: None },
            ],
            day: day(),
        });
        let [lit, dark, open] = [0, 1, 2].map(|i| shut.records()[i].upper());
        assert!(lit[0] > dark[0] && lit[0] - dark[0] > lit[2] - dark[2], "the fill is the lamp's warm colour: {lit:?} {dark:?}");
        let bare = ClusterSet::from_inputs(&ClusterInputs { clusters: vec![ClusterFixed { openness: 1.0, lights: vec![], bounds: None }], day: day() });
        assert_eq!(open, bare.records()[0].upper(), "an open cluster takes no fill");
    }

    #[test]
    fn the_fill_of_bright_lamps_is_capped() {
        let lamp = PlacedLight { id: 0, position: [0.0; 3], colour: [1.19, 0.79, 0.82], range: 2.0, bake_only: true };
        let f = light_fill(0.0, [lamp; 4].iter());
        let luma = 0.2126 * f[0] + 0.7152 * f[1] + 0.0722 * f[2];
        assert!((luma - LIGHT_FILL_MAX).abs() < 1e-5, "{f:?}");
        assert!(f[0] > f[1], "the cap keeps the lamps' hue: {f:?}");
        let dim = PlacedLight { colour: [0.3; 3], ..lamp };
        let d = light_fill(0.0, [dim].iter());
        assert!((d[0] - 0.3 * LIGHT_FILL).abs() < 1e-6, "a dim lamp is under the cap: {d:?}");
    }

    #[test]
    fn the_dials_scale_the_sky_and_whiten_the_sun() {
        let sky = SkyFollow { light: [1.0, 0.9, 0.3], ..day() };
        assert_eq!(f32::from_bits(0x3f19_999a), dials::AMBIENT);
        assert_eq!(f32::from_bits(0x3e99_999a), dials::SUN_SATURATION);
        dials::set_ambient(1.0);
        dials::set_sun(1.0);
        dials::set_sun_saturation(1.0);
        assert_eq!(dials::apply(sky), sky, "ones change nothing");
        dials::set_ambient(0.5);
        dials::set_sun(0.5);
        dials::set_sun_saturation(0.0);
        let d = dials::apply(sky);
        dials::set_ambient(dials::AMBIENT);
        dials::set_sun(dials::SUN);
        dials::set_sun_saturation(dials::SUN_SATURATION);
        assert!((d.hemisphere[0][0] - sky.hemisphere[0][0] * 0.5).abs() < 1e-6);
        assert!((d.light[0] - d.light[2]).abs() < 1e-6, "a white sun: {:?}", d.light);
        let luma = 0.2126 + 0.7152 * 0.9 + 0.0722 * 0.3;
        assert!((d.light[1] - luma * 0.5).abs() < 1e-5, "at the sun's luminance, halved: {:?}", d.light);
    }

    fn geom(b: [f32; 6], sky: bool) -> ClusterGeom {
        ClusterGeom { bounds: Some(b), sees_sky: sky, sky_view: None }
    }

    #[test]
    fn portal_openness_blends_from_the_sky_and_never_invents_light() {
        // 0 outdoors - 1 doorway room - 2 inner room, 3 sealed.
        let open = portal_openness(4, &[[0, 1], [1, 2]], &[true, false, false, false]);
        assert_eq!(open, vec![1.0, PORTAL_CARRY, PORTAL_CARRY * PORTAL_CARRY, 0.0]);
        // A closer route wins whichever way the portal is listed.
        let open = portal_openness(3, &[[2, 1], [1, 0], [2, 0]], &[true, false, false]);
        assert_eq!(open[2], PORTAL_CARRY);
    }

    #[test]
    fn a_source_gives_each_cluster_its_lights_by_reach_and_follows_the_sky() {
        let clusters = [
            geom([0.0, 10.0, 0.0, 10.0, 0.0, 5.0], true),
            geom([10.0, 20.0, 0.0, 10.0, 0.0, 5.0], false),
            geom([100.0, 110.0, 0.0, 10.0, 0.0, 5.0], false),
        ];
        let lamp = PlacedLight { id: 7, position: [14.0, 5.0, 2.0], colour: [3.0, 2.0, 1.0], range: 8.0, bake_only: true };
        let live = PlacedLight { id: 8, bake_only: false, ..lamp };
        let facts = LevelFacts {
            map: "t",
            marker: None,
            clusters: &clusters,
            portals: &[],
            lights: &[lamp, live],
            sky: AuthoredSky { hemisphere: day().hemisphere, fog_tint: day().fog_tint, sun: day().light },
        };
        let inputs = Neutral.build(&facts);
        assert_eq!(inputs.clusters[0].openness, 1.0);
        assert_eq!(inputs.clusters[1].openness, PORTAL_CARRY, "bounds touch: a portal");
        assert_eq!(inputs.clusters[2].openness, 0.0, "far away: shut");
        assert_eq!(inputs.clusters[1].lights.len(), 1, "inside its reach, bake-only only");
        assert_eq!(inputs.clusters[2].lights.len(), 0);
        assert_eq!(inputs.clusters[0].lights.len(), 1, "a light reaches the next cluster over the boundary");
        let set = ClusterSet::from_inputs(&inputs);
        assert!(set.records()[0].upper()[2] > set.records()[1].upper()[2]);
        assert!(set.records()[2].upper().iter().all(|c| *c > 0.0), "the sealed cluster is never black");
        assert_eq!(set.generation(), 1);
    }

    #[test]
    fn a_registered_source_claims_by_its_marker() {
        struct Marked;
        impl ClusterSource for Marked {
            fn name(&self) -> &'static str {
                "marked"
            }
            fn claims(&self, f: &LevelFacts<'_>) -> bool {
                f.marker == Some(0x6d6c_3168)
            }
        }
        register(Box::new(Marked));
        let marked = LevelFacts { marker: Some(0x6d6c_3168), ..Default::default() };
        assert_eq!(inputs_for(&marked).0, "marked");
        assert_eq!(inputs_for(&LevelFacts::default()).0, "neutral");
    }
}
