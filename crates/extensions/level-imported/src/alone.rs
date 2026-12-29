//! An imported level's structure drawn with no game: a BSP read from its map
//! ([`Read`]), uploaded ([`Drawn`]) and drawn by its own stages in the frame's
//! light. The running game draws the same materials with the rest of its world
//! (`game_render::native_world_glue`).
//!
//! ```text
//!  Read::of ─> Drawn::new ─┬─> World         its solid parts, and the debug views
//!   (a thread)             ├─> Water         its own water
//!                          └─> SeenThrough   glass, sorted from the eye
//! ```

use std::collections::{HashMap, HashSet};
use std::io::{self, Seek};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use frame_scene::{FrameScene, NearbyCaster, RenderCamera, ViewKind};
use gfx::external::{ExternalAttachments, ExternalEncoded};
use h3_render::world::{H3Look, Reflections};
use h3_tags::shader::Map as Picture;
use level_packs::water_pack;
use map::{Map, TagId};
use native_render::frame_graph::nothing;
use native_render::gpu::{GpuWorld, PassStencil};
use native_render::layer_sort::transparent_order;
use native_render::level_world::{self, GameWorldDraw, Layer3Compiler, On};
use native_render::load::{self, LoadedWorld};
use native_render::nobake::AuthoredSun;
use native_render::passes::Pass;
use native_render::program::{ProgramSet, ViewInputs, split_lighting_clusters};
use native_render::stage_images::LayeredImages;
use native_render::water::Mode;
use native_render::world::{Aabb, Owner, World as Structure3d, keep_draws};
use native_render::{Stage, StageWork, debug_mode, layers_load, options, passes};
use tags::collision::Bsp;
use tags::geometry::{RawSource, TagView};
use tags::pathfinding::SBSP_COLLISION_FIELD;
use tags::structure::StructureRender;
use tags_material::H1Group;

use crate::halo3::{Halo3, InLevel, Pictures, SourceFog};
use crate::looks::Looks;
use crate::packs::Structure;

/// The leaves of a structure and the cluster each is in (`sbsp +0x2c`, stride
/// 8, the cluster first).
struct Leaves {
    bsp: Bsp,
    clusters: Vec<i16>,
}

impl Leaves {
    fn read(bytes: &[u8], base: u32) -> Option<Self> {
        let view = TagView::new(bytes, base);
        let records = view.block(bytes, SBSP_COLLISION_FIELD, Bsp::STRUCTURE_SIZE).ok()?;
        let at = records.first()?.as_ptr() as usize - bytes.as_ptr() as usize;
        let leaves = view.block(bytes, 0x2c, 8).ok()?;
        Some(Self {
            bsp: Bsp::decode_structure(bytes, base, at).ok()?,
            clusters: leaves.iter().map(|leaf| i16::from_le_bytes([leaf[0], leaf[1]])).collect(),
        })
    }

    /// The cluster `eye` is in; none outside the level.
    fn cluster(&self, eye: [f32; 3]) -> Option<u16> {
        let leaf = self.bsp.leaf_at(eye)? as usize;
        u16::try_from(*self.clusters.get(leaf)?).ok()
    }
}

/// A BSP with another game's materials, read from its map.
pub struct Read {
    pub index: usize,
    pub bsp: TagId,
    name: String,
    checksum: u32,
    world: Structure3d,
    halo3: Halo3,
    reflections: Reflections,
    level: InLevel,
    /// Its materials' names.
    names: HashMap<u16, String>,
    /// The pictures its solid parts are drawn with in the plain look.
    bases: HashMap<u16, u64>,
    water: Option<water_pack::Pack>,
    leaves: Option<Leaves>,
    sun: Option<AuthoredSun>,
    gaps: Vec<String>,
}

impl Pictures {
    /// The pictures of every structure of `map` its import wrote under `data`.
    pub fn of<R: io::Read + Seek>(map: &mut Map<R>, data: Option<&Path>) -> Result<Self, String> {
        let bsps = load::scenario_bsps(map).map_err(|e| e.to_string())?;
        let mut structures = Vec::new();
        for (index, &(bsp, _)) in bsps.iter().enumerate() {
            let shaders = load::bsp_shaders(map, bsp).map_err(|e| e.to_string())?;
            if !shaders.iter().any(|&shader| is_imported(map, shader)) {
                continue;
            }
            // One that does not read is told of when it is itself read.
            if let Ok(checksum) = StructureRender::read_checksum(map, bsp) {
                structures.push((index as u16, checksum));
            }
        }
        Ok(match data {
            Some(data) if !structures.is_empty() => Self::read(&map.header().name.clone(), &structures, data),
            _ => Self::default(),
        })
    }
}

impl Read {
    /// Scenario BSP `index` of `map`, whose sections `raw` holds, with what its
    /// import wrote under the data folder `data` and the `pictures` of the
    /// level. None when every material of it is Halo 2's.
    pub fn of<R: io::Read + Seek>(map: &mut Map<R>, raw: &mut dyn RawSource, index: usize, data: Option<&Path>, pictures: &Pictures) -> Result<Option<Self>, String> {
        let said = |e: load::Error| e.to_string();
        let bsps = load::scenario_bsps(map).map_err(said)?;
        let &(bsp, _) = bsps.get(index).ok_or_else(|| format!("the scenario has no BSP {index}"))?;
        let shaders = load::bsp_shaders(map, bsp).map_err(said)?;
        if !shaders.iter().any(|&shader| is_imported(map, shader)) {
            return Ok(None);
        }
        let name = map.header().name.clone();
        let fog = SourceFog::read(map, &name);
        let wide = load::wide_geometry(map, raw, bsp).map_err(said)?;
        let loaded = load::load_world(map, raw, index, wide.as_ref()).map_err(said)?;
        let LoadedWorld { checksum, mut world, shaders, lightmap_bitmap, per_vertex_placements, failed_sections, cluster_atmospheres, .. } = loaded;
        let layer3 = layers_load::Layer3Materials::group(&mut world, &shaders, lightmap_bitmap.is_some(), &per_vertex_placements);
        let lib = Layer3Compiler::read(map)?.lib;

        let mut looks = Looks::default();
        let materials: HashSet<u16> = world.materials().into_iter().chain(world.transparent_materials()).collect();
        for &material in &materials {
            if let Some(&shader) = layer3.shaders.get(usize::from(material)) {
                looks.take(&lib, shader, material, &world, &|_| Ok(()));
            }
        }
        let named = |material: u16| {
            let tag = layer3.shaders.get(usize::from(material)).and_then(|&shader| map.tag(shader).ok());
            tag.and_then(|tag| tag.name.clone()).unwrap_or_else(|| format!("{material}"))
        };
        let mut gaps = left_out(&looks, &named);
        if failed_sections != 0 {
            gaps.push(format!("{failed_sections} of its sections do not read"));
        }
        let structure = Structure { map: &name, bsp: index as u16, checksum };
        let Looks { h3, parts, .. } = looks;
        let halo3 = Halo3::read_with(h3, fog, &structure, data, Some(pictures));
        gaps.extend(missing(&halo3, data, &named));
        let names = halo3.looks.keys().map(|&material| (material, named(material))).collect();

        let mut world = keep_draws(world, &|d| d.index_count > 0 && halo3.looks.contains_key(&d.material) && parts.contains(&(d.owner, d.part)));
        split_lighting_clusters(&mut world, |_| false);
        let reflections = halo3.split_reflections(&mut world);
        // It stands as long as the level is open, and was made by doubling.
        world.vertices.shrink_to_fit();
        world.program_vertices.shrink_to_fit();
        world.indices.shrink_to_fit();
        let base = |look: &H3Look| look.shader.layers.first().and_then(|layer| layer.maps[Picture::Base as usize]);
        let bases = halo3.looks.iter().filter_map(|(&material, look)| Some((material, base(look)?))).collect();
        let leaves = map.tag(bsp).ok().and_then(|tag| tag.location).and_then(|at| {
            let bytes = map.read_tag_bytes(bsp).ok()?;
            Leaves::read(&bytes, at.address)
        });
        Ok(Some(Self {
            index,
            bsp,
            checksum,
            level: halo3.level(&world, &cluster_atmospheres, &structure),
            water: data.and_then(|data| structure.water(data)),
            sun: level_world::sky_sun(map, index),
            name,
            world,
            halo3,
            reflections,
            names,
            bases,
            leaves,
            gaps,
        }))
    }
}

/// Whether the group of `shader` is one another game's crate draws.
fn is_imported<R: io::Read + Seek>(map: &Map<R>, shader: TagId) -> bool {
    let Ok(tag) = map.tag(shader) else { return false };
    H3Look::is_group(tag.group) || H1Group::from_fourcc(tag.group).is_some()
}

/// The materials and the parts of `looks` that do not draw here, each by the
/// name `named` gives its material.
fn left_out(looks: &Looks, named: &dyn Fn(u16) -> String) -> Vec<String> {
    let refused = looks.refused.iter().flat_map(|(why, materials)| materials.iter().map(move |&m| (m, why.clone())));
    let ours = looks.h1.iter().map(|(&m, look)| (m, format!("a halo 1 {}, which only the running game draws", look.group.name())));
    let whole = refused.chain(ours).map(|(m, why)| format!("material {} is not drawn: {why}", named(m)));
    let some = looks.left.iter().filter(|l| !looks.h1.contains_key(&l.material));
    let some = some.map(|l| format!("material {} leaves {} parts undrawn: {}", named(l.material), l.parts, l.why));
    let mut lines: Vec<String> = whole.chain(some).collect();
    lines.sort_unstable();
    lines
}

/// What the import should have written for `halo3` and `data` does not have,
/// and what stands in for it.
fn missing(halo3: &Halo3, data: Option<&Path>, named: &dyn Fn(u16) -> String) -> Vec<String> {
    if halo3.is_empty() {
        return Vec::new();
    }
    let Some(data) = data else {
        return vec!["no data folder was given, where its imported light, pictures and water are: it is drawn in plain light with stand-in pictures and no water".to_owned()];
    };
    let mut lines = Vec::new();
    if halo3.light.is_none() {
        lines.push(format!("its imported light is not in {}: it is drawn in plain light", data.join(level_packs::lightmap_bundle::DIRECTORY).display()));
    }
    let Some(pack) = &halo3.textures else {
        lines.push(format!("its imported pictures are not in {}: its materials are drawn with stand-ins", data.join(level_packs::texture_pack::DIRECTORY).display()));
        return lines;
    };
    let mut blank: Vec<String> = halo3.looks.iter()
        .filter(|(_, look)| look.shader.map_keys().any(|key| pack.get(key).is_none()))
        .map(|(&material, _)| named(material))
        .collect();
    if !blank.is_empty() {
        blank.sort_unstable();
        lines.push(format!("the imported pictures lack some of {} materials, which are drawn with stand-ins: {}", blank.len(), blank.join(", ")));
    }
    lines
}

/// A [`Read`] on a device.
pub struct Drawn {
    pub index: usize,
    pub bsp: TagId,
    pub checksum: u32,
    gpu: GpuWorld,
    parts: Vec<(Owner, u32)>,
    seen_through: Vec<((Owner, u32), Aabb)>,
    has_water: bool,
    level: InLevel,
    leaves: Option<Leaves>,
    names: HashMap<u16, String>,
    gaps: Vec<String>,
    /// What the last frame could not draw, and why.
    refused: Vec<String>,
}

impl Drawn {
    pub fn new(read: Read, device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let Read { index, bsp, name, checksum, world, mut halo3, reflections, level, names, bases, water, leaves, sun, gaps } = read;
        let mut set = ProgramSet::with_layered(device, queue, &world, HashMap::new(), &mut |_| None, &mut |_| None, &LayeredImages::new());
        let cutouts = halo3.sun_cutouts();
        let see_through: HashSet<_> = halo3.transparents(&world).into_iter().collect();
        let air = halo3.install(&mut set, (device, queue), &world, &reflections, Some(&level));
        let structure = Structure { map: &name, bsp: index as u16, checksum };
        if let Some(pack) = &water {
            logging::info!(target: "native_world", "{} BSP {}: its own water, {} surfaces", structure.map, structure.bsp, pack.surfaces.len());
            h3_render::water::install(&mut set, device, queue, pack, halo3.textures.as_deref(), halo3.light.as_deref(), &air);
        }
        level_world::install_light(&mut set, device, queue, &world, None, None, || sun);
        let parts = world.draws.iter().map(|d| (d.owner, d.part)).collect();
        let bounded = world.transparents.iter().map(|t| ((t.owner, t.part), t.bounds));
        let seen_through = bounded.filter(|(part, _)| see_through.contains(part)).collect();
        // The plain looks draw each part with its material's base picture.
        let (pack, bc) = (halo3.textures.as_deref(), h3_render::world::takes_bc(device));
        let mut base = |material: u16| h3_render::world::pack_image(pack?, *bases.get(&material)?, bc).map(|(image, _)| image);
        let mut gpu = GpuWorld::with_programs_and_debug_maps(device, queue, world, set, &mut base, &mut |_| None, &cutouts);
        gpu.attach_sun(device, queue, &cutouts);
        Self { index, bsp, checksum, has_water: gpu.level_water().is_some(), gpu, parts, seen_through, level, leaves, names, gaps, refused: Vec::new() }
    }

    /// Makes the programs its solid parts need on targets of these formats,
    /// before a frame waits for them.
    pub fn compile(&mut self, device: &wgpu::Device, colour: wgpu::TextureFormat, depth: wgpu::TextureFormat) {
        self.gpu.set_stencil(stencil(depth));
        if let Some(selection) = self.gpu.select_unculled(&self.parts) {
            self.gpu.prewarm_world(device, colour, depth, &selection);
        }
    }

    /// Whether anything of it draws.
    pub fn draws(&self) -> bool {
        !self.parts.is_empty() || !self.seen_through.is_empty() || self.has_water
    }

    pub fn has_water(&self) -> bool {
        self.has_water
    }

    /// Whether `eye` is inside it.
    pub fn holds(&self, eye: [f32; 3]) -> bool {
        self.leaves.as_ref().is_some_and(|leaves| leaves.cluster(eye).is_some())
    }

    /// What of it is not drawn, or drawn with something standing in, each with
    /// the BSP it is of.
    pub fn gaps(&self) -> impl Iterator<Item = String> + '_ {
        self.gaps.iter().chain(&self.refused).map(|gap| format!("BSP {}: {gap}", self.index))
    }

    /// Has what is drawn from here on, its own materials and the objects', in
    /// this BSP's light and air for a view from `eye`.
    pub fn show(&self, eye: [f32; 3]) {
        self.level.show();
        let cluster = self.leaves.as_ref().and_then(|leaves| leaves.cluster(eye));
        h3_render::camera_atmosphere::set_camera_cluster(cluster);
    }

    fn solid(&mut self, t: &ExternalAttachments, view: &ViewInputs, seen: &World) -> ExternalEncoded {
        self.refused.clear();
        if self.parts.is_empty() {
            return nothing();
        }
        self.show(seen.camera.position);
        let draw = GameWorldDraw {
            parts: &self.parts,
            camera: &seen.camera,
            stencil: stencil(t.depth_format),
            time: Some(seen.time),
            casters: (seen.casters.0, &seen.casters.1),
        };
        let on = On { uploads: &t.uploads, device: &t.device, queue: &t.queue, color: &t.color, depth: &t.depth, depth_format: t.depth_format, size: t.size };
        match draw.encoded(&mut self.gpu, &on, (t.color_format, t.depth_format), t.lighting, view, None) {
            Ok(drawn) => {
                let names = &self.names;
                let left_out = drawn.dropped.iter().map(|(material, why, parts)| {
                    let name = names.get(material).map_or("with no name", String::as_str);
                    format!("material {name} is not drawn, and with it {parts} parts: {why}")
                });
                self.refused.extend(left_out);
                drawn.encoded
            }
            Err(why) => {
                self.refused.push(format!("its structure draws nothing: {why}"));
                nothing()
            }
        }
    }

    fn plain(&mut self, on: &PlainOn, encoder: &mut wgpu::CommandEncoder, camera: &RenderCamera) {
        let arena = on.pool.begin();
        let mut uploads = gfx::ring::EncoderUploads { arena: &arena, device: &on.device, queue: &on.queue, encoder };
        let drawn = level_world::encode_debug(&mut self.gpu, &mut uploads, camera, &on.color, &on.depth, on.formats, on.size);
        self.refused = drawn.err().map(|why| format!("the plain look draws nothing of it: {why}")).into_iter().collect();
        // They go ahead of the frame's encoder, which is submitted later.
        on.queue.submit(arena.upload_commands(&on.queue));
        on.queue.on_submitted_work_done(move || drop(arena));
    }

    fn glass(&mut self, t: &ExternalAttachments, view: &ViewInputs, camera: &RenderCamera) -> ExternalEncoded {
        let key = |(_, bounds): &((Owner, u32), Aabb)| h3_render::world::sort_key(bounds, camera.position, camera.forward);
        let keys: Vec<_> = self.seen_through.iter().map(key).collect();
        let order = transparent_order(&keys, camera.position);
        let parts: Vec<_> = order.into_iter().map(|at| self.seen_through[at].0).collect();
        let made = h3_render::world::transparents(&mut self.gpu, &t.device, t.color_format, t.depth_format, view, &parts);
        let Some(glass) = made else { return nothing() };
        let (draws, commands) = glass.encode(&t.device, &t.queue, &t.uploads, &t.color, &t.depth, t.depth_format.has_stencil_aspect(), t.window);
        ExternalEncoded { ranges: 0, draws, passes: usize::from(draws > 0), commands }
    }
}

/// The attachments a debug view draws on, held until its commands run.
struct PlainOn {
    pool: gfx::ring::UploadPool,
    device: wgpu::Device,
    queue: wgpu::Queue,
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    formats: (wgpu::TextureFormat, wgpu::TextureFormat),
    size: (u32, u32),
}

impl PlainOn {
    fn of(t: &ExternalAttachments, pool: &gfx::ring::UploadPool) -> Self {
        Self {
            pool: pool.clone(),
            device: t.device.clone(),
            queue: t.queue.clone(),
            color: t.color.clone(),
            depth: t.depth.clone(),
            formats: (t.color_format, t.depth_format),
            size: t.size,
        }
    }
}

/// The stencil the game draws its structure with.
fn stencil(depth: wgpu::TextureFormat) -> PassStencil {
    PassStencil::from_device(&native_render::object_state::structure_stencil(0), depth)
}

/// The BSPs of a level, which its stages share.
pub type Shared = Arc<Mutex<Vec<Drawn>>>;

/// The BSPs behind `seen`, whatever became of who had them last.
pub fn lock(seen: &Shared) -> MutexGuard<'_, Vec<Drawn>> {
    seen.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The solid parts of BSP `at` of `seen` for one view, at `time` of the
/// materials' clock; in a debug view, that view of them.
pub struct World {
    pub seen: Shared,
    pub at: usize,
    pub camera: RenderCamera,
    pub time: f64,
    /// The frame's objects that shade it, and the map's epoch they are of.
    pub casters: (u64, Vec<NearbyCaster>),
    pub pool: gfx::ring::UploadPool,
}

impl Stage for World {
    fn name(&self) -> &'static str {
        "imported world"
    }

    fn set_casters(&mut self, scene: &FrameScene, shadows: options::Shadows) {
        let is_game = |view: u32| scene.views.get(view as usize).is_some_and(|v| v.key.kind == ViewKind::Game);
        let near = scene.nearby_casters.iter().filter(|(view, _)| shadows != options::Shadows::Off && is_game(*view as u32));
        self.casters = (scene.id.map_epoch, near.map(|(_, caster)| caster.clone()).collect());
    }

    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        if !debug_mode::current().replaces_programs() {
            let mut bsps = lock(&self.seen);
            return StageWork::Encoded(bsps.get_mut(self.at).map_or_else(nothing, |bsp| bsp.solid(t, view, self)));
        }
        let (seen, at, camera, on) = (Arc::clone(&self.seen), self.at, self.camera, PlainOn::of(t, &self.pool));
        let commands = move |encoder: &mut wgpu::CommandEncoder| {
            if let Some(bsp) = lock(&seen).get_mut(at) {
                bsp.plain(&on, encoder, &camera);
            }
        };
        StageWork::Encoded(ExternalEncoded { ranges: 1, draws: 1, passes: 1, commands: Box::new(commands) })
    }
}

/// The water of BSP `at` of `seen`, its waves at `time`.
pub struct Water {
    pub seen: Shared,
    pub at: usize,
    pub time: f32,
}

impl Stage for Water {
    fn name(&self) -> &'static str {
        "imported water"
    }

    fn pass(&self) -> Option<Pass> {
        Some(Pass::Water)
    }

    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        if !passes::drawn(Pass::Water) {
            return StageWork::Encoded(nothing());
        }
        let bsps = lock(&self.seen);
        // It reflects by its own settings whatever the player's graphics are,
        // and a view from under it is not fogged: what lies on a sea's bed is
        // worked on from there.
        let mode = Mode::Retail;
        let drawn = bsps.get(self.at).and_then(|bsp| h3_render::water::draw(&bsp.gpu, t, view, self.time, mode, false, &|_| true));
        StageWork::Encoded(drawn.map_or_else(nothing, |(draws, commands)| ExternalEncoded { ranges: 0, draws, passes: 1, commands }))
    }
}

/// The see-through parts of BSP `at` of `seen` from `camera`, the farthest
/// first.
pub struct SeenThrough {
    pub seen: Shared,
    pub at: usize,
    pub camera: RenderCamera,
}

impl Stage for SeenThrough {
    fn name(&self) -> &'static str {
        "imported glass"
    }

    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        let mut bsps = lock(&self.seen);
        StageWork::Encoded(bsps.get_mut(self.at).map_or_else(nothing, |bsp| bsp.glass(t, view, &self.camera)))
    }
}
