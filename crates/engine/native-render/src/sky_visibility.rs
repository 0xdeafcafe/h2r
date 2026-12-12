//! The sky's visibility without a bake
//! (docs/engine/native-render/lighting/dynamic-live-gi.md, "Before the
//! bounce exists"): Lighting Dynamic's live sky term where no live bounce
//! lights a page (the bounce file is still being baked, or the BSP has no
//! bundle of ours), so no baked lightmap page lights it and no interior
//! takes the sky through its walls or roof.
//!
//! | Step | Where |
//! |---|---|
//! | The static world from straight above: per cell, the highest surface's z | [`RoofField::of_world`], on the CPU at the BSP's load |
//! | The field on the GPU, one per device, bound by every arm program | [`registered`], [`SkyMap::publish`] |
//! | The arm's ambient: the open sky times the share of five taps that see it | `shaders::psh::SKY_VISIBILITY_WGSL` (`xps_sky_ambient`) |
//! | An object's ambient, the same term at its sample point | [`ambient_at`] (`game_render::relight`) |
//! | The sky term through the day: the atmosphere's open sky at the live sun over the authored one, to the night's floor | [`day_of`], [`note_day`] (`GpuWorld::sun_frame`, `GpuWorld::sky_frame`) |
//!
//! A height field sees only what is straight above: an overhang, a bridge
//! or a canopy roofs the ground under it whole, a cave mouth or a window
//! lets no sky in sideways, and a wall's footprint roofs the cell it stands
//! in (a soft dark band at its foot, as contact shadow gives). The
//! cascades still bring the sun through any opening; the live bounce, when
//! its file is installed, takes over with the sky seen along every ray.

use std::sync::{Arc, Mutex, RwLock};

use shaders::psh::SKY_VISIBILITY_BINDINGS;

/// The field's edge in cells: 4 MB on the GPU and the CPU.
pub const EDGE: u32 = 1024;
/// The open sky's light in page units at `gi.sky`'s default: a floor under
/// the open sky takes all of it, a wall half. A **Guess**, to be set on
/// the lab against the live bounce's sky term.
pub const OPEN_SKY: [f32; 3] = [0.28, 0.34, 0.45];
/// What a point no tap sees the sky from still takes of it, a share of the
/// open sky: a height field sees only straight up, so the underside of an
/// overhang, a cave mouth or a canopy's shade reads shut though the sky
/// reaches it sideways and by the rock's own bounce. Retail's shade there
/// is lit rock, not black. A **Guess**, set against Retail's overhang on
/// Coagulation; `xps_sky_open` carries the same number.
pub const OCCLUDED_SKY: f32 = 0.25;
/// The taps' distance from the point, world units: the soft edge at an
/// eave, a doorway or a wall's foot.
pub const TAP_RADIUS: f32 = 0.5;
/// The bias in cells: a surface is open where nothing stands more than
/// this over it (a slope within its cell, a floor's own top).
pub const BIAS_CELLS: f32 = 1.5;
/// A cell with no surface over it.
const OPEN: f32 = -1.0e30;
/// The block's bytes (`XpsSky`).
pub const BLOCK_BYTES: usize = 48;

/// The static world seen from straight above.
#[derive(Clone, Debug, PartialEq)]
pub struct RoofField {
    /// World x, y of cell (0, 0)'s corner.
    pub origin: [f32; 2],
    /// A cell's edge, world units.
    pub cell: f32,
    pub edge: u32,
    /// Per cell, row by row (x fastest): the highest surface's world z
    /// over it, `OPEN` where there is none.
    pub tops: Vec<f32>,
}

impl RoofField {
    /// The field over `min`..`max` (world x, y) of `edge` cells a side
    /// (square cells, the longer side's), raised by every triangle of
    /// `triangles`. `None` for an empty or broken extent.
    pub fn build(min: [f32; 2], max: [f32; 2], edge: u32, triangles: impl IntoIterator<Item = [[f32; 3]; 3]>) -> Option<Self> {
        let span = (max[0] - min[0]).max(max[1] - min[1]);
        if !(span.is_finite() && span > 0.0 && min.iter().all(|v| v.is_finite())) || edge == 0 {
            return None;
        }
        let mut field = Self { origin: min, cell: span / edge as f32, edge, tops: vec![OPEN; (edge as usize) * (edge as usize)] };
        for t in triangles {
            field.add(t);
        }
        Some(field)
    }

    /// The field of the BSP's static world: every draw's triangles (the
    /// parts the cascades draw too), over the world's bounds.
    pub fn of_world(world: &crate::world::World) -> Option<Self> {
        let bounds = world.bounds.as_ref()?;
        let at = |i: u32| world.vertices.get(i as usize).map(|v| v.position);
        let triangles = world.draws.iter().filter(|d| d.index_count > 0).flat_map(|d| {
            let first = d.first_index as usize;
            let end = (first + d.index_count as usize).min(world.indices.len());
            world.indices.get(first..end).unwrap_or(&[]).chunks_exact(3).filter_map(move |t| Some([at(t[0])?, at(t[1])?, at(t[2])?]))
        });
        Self::build([bounds.min[0], bounds.min[1]], [bounds.max[0], bounds.max[1]], EDGE, triangles)
    }

    /// The bias, world units.
    pub fn bias(&self) -> f32 {
        BIAS_CELLS * self.cell
    }

    fn raise(&mut self, x: f32, y: f32, z: f32) {
        let cx = ((x - self.origin[0]) / self.cell).floor();
        let cy = ((y - self.origin[1]) / self.cell).floor();
        let e = self.edge as f32;
        if !(cx >= 0.0 && cy >= 0.0 && cx < e && cy < e && z.is_finite()) {
            return;
        }
        let at = cy as usize * self.edge as usize + cx as usize;
        if self.tops[at] < z {
            self.tops[at] = z;
        }
    }

    /// Raises the cells triangle `t` stands over: those whose centre its
    /// footprint holds, at its plane's height there, and those its edges
    /// cross, at the edge's height (a wall's footprint holds no centre).
    fn add(&mut self, t: [[f32; 3]; 3]) {
        if t.iter().flatten().any(|v| !v.is_finite()) {
            return;
        }
        let half = 0.5 * self.cell;
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let len = (b[0] - a[0]).hypot(b[1] - a[1]);
            let steps = ((len / half).ceil() as usize).clamp(1, 4 * self.edge as usize);
            for s in 0..=steps {
                let k = s as f32 / steps as f32;
                self.raise(a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k);
            }
        }
        let [p0, p1, p2] = t;
        let d = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p2[0] - p0[0]) * (p1[1] - p0[1]);
        if d.abs() < 1e-12 {
            return;
        }
        let cell = |v: f32, o: f32| ((v - o) / self.cell).floor().clamp(0.0, self.edge as f32 - 1.0) as u32;
        let (lo_x, hi_x) = (p0[0].min(p1[0]).min(p2[0]), p0[0].max(p1[0]).max(p2[0]));
        let (lo_y, hi_y) = (p0[1].min(p1[1]).min(p2[1]), p0[1].max(p1[1]).max(p2[1]));
        let (x0, x1) = (cell(lo_x, self.origin[0]), cell(hi_x, self.origin[0]));
        let (y0, y1) = (cell(lo_y, self.origin[1]), cell(hi_y, self.origin[1]));
        const EPS: f32 = -1e-4;
        for cy in y0..=y1 {
            let y = self.origin[1] + (cy as f32 + 0.5) * self.cell - p0[1];
            for cx in x0..=x1 {
                let x = self.origin[0] + (cx as f32 + 0.5) * self.cell - p0[0];
                let w1 = (x * (p2[1] - p0[1]) - (p2[0] - p0[0]) * y) / d;
                let w2 = ((p1[0] - p0[0]) * y - x * (p1[1] - p0[1])) / d;
                let w0 = 1.0 - w1 - w2;
                if w0 >= EPS && w1 >= EPS && w2 >= EPS {
                    let z = w0 * p0[2] + w1 * p1[2] + w2 * p2[2];
                    let at = cy as usize * self.edge as usize + cx as usize;
                    if self.tops[at] < z {
                        self.tops[at] = z;
                    }
                }
            }
        }
    }

    /// 1 where nothing stands more than the bias over `p`, else 0; open
    /// outside the field (`xps_sky_roof`).
    pub fn roof(&self, p: [f32; 3]) -> f32 {
        let cx = (p[0] - self.origin[0]) / self.cell;
        let cy = (p[1] - self.origin[1]) / self.cell;
        let e = self.edge as f32;
        if !(cx >= 0.0 && cy >= 0.0 && cx < e && cy < e) {
            return 1.0;
        }
        let top = self.tops[cy as usize * self.edge as usize + cx as usize];
        if p[2] >= top - self.bias() { 1.0 } else { 0.0 }
    }

    /// The share of the sky `p` sees on unit normal `n`: five taps, the
    /// point lifted off its surface by the bias and four on a cross
    /// [`TAP_RADIUS`] out (`xps_sky_open`).
    pub fn open(&self, p: [f32; 3], n: [f32; 3]) -> f32 {
        let b = self.bias();
        let q = [p[0] + n[0] * b, p[1] + n[1] * b, p[2] + n[2] * b];
        let r = TAP_RADIUS;
        let taps = [[0.0, 0.0], [r, 0.0], [-r, 0.0], [0.0, r], [0.0, -r]];
        let seen = 0.2 * taps.iter().map(|[x, y]| self.roof([q[0] + x, q[1] + y, q[2]])).sum::<f32>();
        OCCLUDED_SKY + (1.0 - OCCLUDED_SKY) * seen
    }

    /// The tops as the texture's `R32Uint` words.
    fn words(&self) -> Vec<u8> {
        self.tops.iter().flat_map(|t| t.to_bits().to_le_bytes()).collect()
    }
}

/// The open sky's light now: [`OPEN_SKY`] scaled by `gi.sky` over its
/// default, the dial the live bounce's sky term takes, and by the sky's
/// change with the time of day and the clouds ([`day`]): at night it falls
/// to the night's floor, as the live bounce's sky does.
pub fn sky_light() -> [f32; 3] {
    let k = crate::live_bounce::sky_strength() / level_packs::live_bounce::Knobs::default().sky;
    let day = day();
    std::array::from_fn(|c| OPEN_SKY[c] * k * day[c])
}

/// [`sky_light`] over [`OPEN_SKY`]: how far the open sky is from the
/// authored one now (`gi.sky`, the time of day, the clouds), a channel. The
/// per-cluster hemispheres ([`crate::cluster_light`]) are authored at
/// [`OPEN_SKY`]'s brightness and scaled by it each frame.
pub fn day_scale() -> [f32; 3] {
    let sky = sky_light();
    std::array::from_fn(|c| sky[c] / OPEN_SKY[c])
}

/// The sun a world with no sun of ours stands in for the sky's own
/// (dynamic-live-gi.md, "Before the bounce exists"): 50 degrees up. The
/// sky term is [`OPEN_SKY`] when the live sun stands there, which is where
/// it stands with no time of day set; the time moves the live sun from it
/// on the map's world (`sun_live::light`), and the sky term with it.
pub const STAND_IN_SUN: [f32; 3] = [0.642_787_6, 0.0, 0.766_044_4];

/// The open sky's change, a channel, for the live (true) sun towards
/// `to_sun` over the sun the world was lit for (`authored`): the
/// atmosphere's open floor (`level_packs::live_bounce::sky_scale` of
/// `atmosphere::shape`), dimmed by the clouds, never under the night's
/// floor. 1 where the two suns are one and no cloud dims it.
pub fn day_of(to_sun: [f32; 3], authored: [f32; 3]) -> [f32; 3] {
    use level_packs::live_bounce::{sky_scale, sky_word};
    let shape = crate::atmosphere::shape(to_sun, authored);
    sky_scale(Some(&shape), sky_word([0.0, 0.0, 1.0], 1.0)).map(|v| if v.is_finite() { v.max(0.0) } else { 1.0 })
}

/// The sky's change the frames note ([`note_day`]); 1 until one does.
static DAY: Mutex<[f32; 3]> = Mutex::new([1.0; 3]);

/// Notes the sky's change for this frame ([`day_of`]): the sky term's
/// block ([`SkyMap::sky_write`]) and the objects' ([`ambient_at`]) take it.
pub fn note_day(scale: [f32; 3]) {
    *DAY.lock().unwrap_or_else(|e| e.into_inner()) = scale;
}

/// The sky's change last noted.
pub fn day() -> [f32; 3] {
    *DAY.lock().unwrap_or_else(|e| e.into_inner())
}

/// The block's bytes (`XpsSky`): the field's placement, whether one is
/// bound, the taps and the bias, and the open sky's light.
pub fn block_bytes(field: Option<&RoofField>, sky: [f32; 3]) -> [u8; BLOCK_BYTES] {
    let rows: [[f32; 4]; 3] = match field {
        Some(f) => {
            let s = 1.0 / f.cell;
            [[s, s, -f.origin[0] * s, -f.origin[1] * s], [f.edge as f32, 1.0, TAP_RADIUS, f.bias()], [sky[0], sky[1], sky[2], 0.0]]
        }
        None => [[0.0; 4], [0.0; 4], [sky[0], sky[1], sky[2], 0.0]],
    };
    let mut out = [0; BLOCK_BYTES];
    for (i, v) in rows.iter().flatten().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

/// The field on one device: the texture every arm program binds and its
/// block, rewritten in place for each BSP ([`Self::publish`]).
pub struct SkyMap {
    texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub block: wgpu::Buffer,
}

impl SkyMap {
    fn new(device: &wgpu::Device) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sky visibility field"),
            size: wgpu::Extent3d { width: EDGE, height: EDGE, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        // No field bound: the sky is shut until a BSP publishes one.
        let block = gfx::churn::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("sky visibility block"),
                contents: &block_bytes(None, OPEN_SKY),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            },
        );
        Self { texture, view, block }
    }

    /// The group entries at [`SKY_VISIBILITY_BINDINGS`].
    pub fn entries(&self) -> [wgpu::BindGroupEntry<'_>; 2] {
        let [map, block] = SKY_VISIBILITY_BINDINGS;
        [
            wgpu::BindGroupEntry { binding: map, resource: wgpu::BindingResource::TextureView(&self.view) },
            wgpu::BindGroupEntry { binding: block, resource: self.block.as_entire_binding() },
        ]
    }

    /// Makes `field` the one the arm and the objects read (`None`: none,
    /// the sky shut), with the open sky's light now. A field of another
    /// edge is refused and none is bound.
    pub fn publish(&self, queue: &wgpu::Queue, field: Option<Arc<RoofField>>) {
        let field = field.filter(|f| f.edge == EDGE && f.tops.len() == (EDGE * EDGE) as usize);
        if let Some(f) = &field {
            let bytes = f.words();
            gfx::churn::upload_bytes(bytes.len());
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &self.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &bytes,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * EDGE), rows_per_image: Some(EDGE) },
                wgpu::Extent3d { width: EDGE, height: EDGE, depth_or_array_layers: 1 },
            );
        }
        queue.write_buffer(&self.block, 0, &block_bytes(field.as_deref(), sky_light()));
        *FIELD.write().unwrap_or_else(|e| e.into_inner()) = field;
    }

    /// The write of the open sky's light now (the block's last row), for a
    /// frame's writes: `gi.sky` moves it live.
    pub fn sky_write(&self) -> (wgpu::Buffer, u64, Vec<u8>) {
        let sky = sky_light();
        (self.block.clone(), 32, [sky[0], sky[1], sky[2], 0.0].iter().flat_map(|f| f.to_le_bytes()).collect())
    }
}

/// The layout entries an arm program adds for the field and its block.
pub fn arm_layout_entries() -> [wgpu::BindGroupLayoutEntry; 2] {
    let [map, block] = SKY_VISIBILITY_BINDINGS;
    [
        wgpu::BindGroupLayoutEntry {
            binding: map,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Uint,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: block,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: std::num::NonZeroU64::new(BLOCK_BYTES as u64),
            },
            count: None,
        },
    ]
}

static REGISTERED: Mutex<Vec<(wgpu::Device, Arc<SkyMap>)>> = Mutex::new(Vec::new());

/// The CPU copy of the published field, for the objects ([`ambient_at`]).
static FIELD: RwLock<Option<Arc<RoofField>>> = RwLock::new(None);

/// `device`'s one field, made at the first call with none bound.
pub fn registered(device: &wgpu::Device) -> Arc<SkyMap> {
    let mut all = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, m)) = all.iter().find(|(d, _)| d == device) {
        return Arc::clone(m);
    }
    let m = Arc::new(SkyMap::new(device));
    all.push((device.clone(), Arc::clone(&m)));
    m
}

/// The sky term an object at `p` takes, on the flat normal (straight up),
/// in page units: the open sky's light times the share of the published
/// field's taps that see the sky. `None` with no field published.
pub fn ambient_at(p: [f32; 3]) -> Option<[f32; 3]> {
    let field = FIELD.read().unwrap_or_else(|e| e.into_inner()).clone()?;
    let open = field.open(p, [0.0, 0.0, 1.0]);
    Some(sky_light().map(|c| c * open))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 10 x 10 unit room (floor at z 0, roof at z 3) in a 40 x 40 field
    /// whose ground (z 0) is open: the floor inside sees no sky, the
    /// ground outside all of it, and the taps soften the doorway's edge.
    fn room() -> RoofField {
        let quad = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| [[a, b, c], [a, c, d]];
        let mut tris = Vec::new();
        tris.extend(quad([-20.0, -20.0, 0.0], [20.0, -20.0, 0.0], [20.0, 20.0, 0.0], [-20.0, 20.0, 0.0]));
        tris.extend(quad([0.0, 0.0, 3.0], [10.0, 0.0, 3.0], [10.0, 10.0, 3.0], [0.0, 10.0, 3.0]));
        RoofField::build([-20.0, -20.0], [20.0, 20.0], 160, tris).expect("a field")
    }

    #[test]
    fn a_roof_shuts_the_sky_and_the_open_ground_sees_it() {
        let f = room();
        assert_eq!(f.cell, 0.25);
        let up = [0.0, 0.0, 1.0];
        assert_eq!(f.open([5.0, 5.0, 0.0], up), OCCLUDED_SKY, "the floor under the roof keeps the occluded share, not black");
        assert_eq!(f.open([-10.0, -10.0, 0.0], up), 1.0, "the open ground");
        assert_eq!(f.open([5.0, 5.0, 3.0], up), 1.0, "the roof's own top");
        // At the roof's edge some taps see the sky.
        let edge = f.open([10.1, 5.0, 0.0], up);
        assert!(edge > OCCLUDED_SKY && edge < 1.0, "{edge}");
        assert_eq!(f.open([100.0, 0.0, -5.0], up), 1.0, "outside the field: open");
    }

    /// A wall (a vertical quad, no footprint) roofs the cells along its
    /// foot only: a step away the ground is open.
    #[test]
    fn a_wall_roofs_its_own_line_only() {
        let wall = [[[0.0, -5.0, 0.0], [0.0, 5.0, 0.0], [0.0, 5.0, 4.0]], [[0.0, -5.0, 0.0], [0.0, 5.0, 4.0], [0.0, -5.0, 4.0]]];
        let f = RoofField::build([-10.0, -10.0], [10.0, 10.0], 80, wall).expect("a field");
        let up = [0.0, 0.0, 1.0];
        assert_eq!(f.roof([0.05, 0.0, 0.0]), 0.0, "the wall's own cell");
        assert_eq!(f.open([2.0, 0.0, 0.0], up), 1.0, "two units out");
        assert!(f.open([0.3, 0.0, 0.0], [1.0, 0.0, 0.0]) < 1.0, "the wall's foot is a little shut");
    }

    /// The sky term follows the time of day: the open sky at the
    /// authored sun, dimmer at dusk, and at night no more than the
    /// night's floor; the stand-in sun is a unit vector 50 degrees up.
    #[test]
    fn the_sky_term_falls_to_the_floor_at_night() {
        let len = STAND_IN_SUN.iter().map(|v| v * v).sum::<f32>().sqrt();
        assert!((len - 1.0).abs() < 1e-5);
        assert!((STAND_IN_SUN[2].asin().to_degrees() - 50.0).abs() < 1e-3);
        let up = |deg: f32| [deg.to_radians().cos(), 0.0, deg.to_radians().sin()];
        let lum = |v: [f32; 3]| 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
        let noon = day_of(STAND_IN_SUN, STAND_IN_SUN);
        assert!(noon.iter().all(|v| (v - 1.0).abs() < 0.05), "the authored sun keeps the open sky: {noon:?}");
        let dusk = lum(day_of(up(4.0), STAND_IN_SUN));
        let night = lum(day_of(up(-30.0), STAND_IN_SUN));
        assert!(dusk < 1.0 && dusk > night, "dusk {dusk}, night {night}");
        assert!(night > 0.0 && night < 0.1, "a night is dark but its shade reads: {night}");
        note_day([0.5; 3]);
        let k = crate::live_bounce::sky_strength() / level_packs::live_bounce::Knobs::default().sky;
        assert!((sky_light()[0] - OPEN_SKY[0] * k * 0.5).abs() < 1e-6);
        note_day([1.0; 3]);
    }

    #[test]
    fn a_broken_extent_makes_no_field() {
        assert!(RoofField::build([0.0, 0.0], [0.0, 0.0], 16, []).is_none());
        assert!(RoofField::build([f32::NAN, 0.0], [1.0, 1.0], 16, []).is_none());
        assert!(RoofField::build([0.0, 0.0], [1.0, 1.0], 0, []).is_none());
    }

    /// The block places the field (world x, y to cells), binds it, and
    /// carries the taps, the bias and the sky; with none the sky is shut.
    #[test]
    fn the_block_places_the_field() {
        let f = room();
        let b = block_bytes(Some(&f), [0.1, 0.2, 0.3]);
        let v = |i: usize| f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
        assert_eq!([v(0), v(1), v(2), v(3)], [4.0, 4.0, 80.0, 80.0]);
        assert_eq!([v(4), v(5), v(6), v(7)], [160.0, 1.0, TAP_RADIUS, 1.5 * 0.25]);
        assert_eq!([v(8), v(9), v(10)], [0.1, 0.2, 0.3]);
        let none = block_bytes(None, [0.1, 0.2, 0.3]);
        assert_eq!(f32::from_le_bytes(none[20..24].try_into().unwrap()), 0.0, "info.y 0: no field, the sky shut");
        // A cell's word is its top's bits.
        assert_eq!(f.words().len(), 4 * 160 * 160);
    }
}
