//! The game's world from a map file with no guest
//! (docs/engine/native-render/world/level-world.md): the pieces of the
//! game's world load and world stage that a host with no game (Studio's
//! World view) runs too, so both draw one picture.
//!
//! | Piece | The game | A host with no game |
//! |---|---|---|
//! | A material's layer-3 program, compiled under [`program::bundle_scope`] | `native_world_glue::material_programs` | [`GameWorld::read`] |
//! | The sun the level's sky names (the no-bake path) | `native_world_glue::load_ready` | [`GameWorld::read`] |
//! | `ProgramSet`, `install_sky`, `attach_sun`, the sky's visibility field | `native_world_glue::load_ready` | [`GameWorld::upload`] |
//! | The world's packets, the sun frame and their pass | `WorldPass::record` | [`GameWorldDraw::encoded`], [`sun_frame`], [`encoded_world`] |
//!
//! Halo 1 and Halo 3 looks are the game crates' families and stay the
//! game's; a host with no game counts their materials as refused.

pub mod clusters;
pub mod gi_volume;
pub mod materials;
pub mod sky_view;
pub mod wall_light;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use map::{Map, TagId};
use tags_material::ShaderLibrary;

use crate::camera::RenderCamera;
use crate::gpu::{GpuWorld, Image, PassStencil, SunFrame, WorldSelection};
use crate::layers_load::Layer3Materials;
use crate::light_gpu::TextureDim;
use crate::look::{self, Stage};
use crate::program::{self, MaterialProgram, ProgramSet, ViewInputs};
use crate::stage_images::{LayeredImages, StageDecoder, StageImages, layered_dimension};
use crate::world::{LightmapKey, Owner, World};

/// Last generated terrain revision prepared by the native world pass.
pub fn section_stats() -> serde_json::Value {
    crate::frame_graph::bodies::section_stats()
}

/// What one layer-3 compile reads beside the map: the shader library, the
/// rasterizer data's engine textures 1 and 18, and each stage bitmap's
/// shape, read once.
pub struct Layer3Compiler {
    pub lib: ShaderLibrary,
    pub normalization: Option<TagId>,
    pub default_texture: Option<TagId>,
    dimensions: HashMap<(TagId, u32), Result<TextureDim, String>>,
}

/// One material's layer-3 program ([`Layer3Compiler::compile`]).
pub struct Compiled {
    pub program: MaterialProgram,
    /// A stage bitmap is palettized (bound through the stage palette).
    pub uses_palette: bool,
    /// Why its placements have no rigid program, when they have none.
    pub rigid_refused: Option<String>,
}

impl Layer3Compiler {
    pub fn read<R: std::io::Read + std::io::Seek>(map: &mut Map<R>) -> Result<Self, String> {
        let lib = ShaderLibrary::read(map).map_err(|e| format!("the shader tags do not read ({e})"))?;
        Ok(Self {
            normalization: lib.rasterizer_datum(tags_material::RASTERIZER_NORMALIZATION),
            default_texture: lib.rasterizer_datum(tags_material::RASTERIZER_DEFAULT),
            lib,
            dimensions: HashMap::new(),
        })
    }

    /// `shader`'s layer-3 pass at shader `level` compiled as the world
    /// draws it: the lit program (under [`program::bundle_scope`] the
    /// lightmap fetch takes the arm, `sun`; a pass whose fetch cannot be
    /// replaced keeps retail's), its streams, its animation kept, the rigid
    /// program for its placements when `placed`, and every stage image
    /// (each animated frame's too) decoded into `images`.
    #[allow(clippy::too_many_arguments)]
    pub fn compile<R: std::io::Read + std::io::Seek>(
        &mut self,
        map: &mut Map<R>,
        files: &mut assets::ResourceFiles,
        shader: TagId,
        level: u8,
        implementation: usize,
        placed: bool,
        sun: bool,
        layered: &mut LayeredImages,
        decoder: &mut StageDecoder,
        images: &mut StageImages,
    ) -> Result<Compiled, String> {
        let Self { lib, normalization, default_texture, dimensions } = self;
        let selection = tags_material::PassSelection { lod: level.into(), layer: look::LIGHTMAP_LAYER, pass: 0, implementation };
        let (pass, animation) = look::record_bsp_pass(lib, shader, selection, *normalization, *default_texture, true)?;
        let vrtx = map.tag(pass.look.vertex_shader).ok().and_then(|t| t.location).ok_or("vertex shader tag unavailable")?.address;
        let code = look::vertex_program(lib.metadata(), vrtx, look::WORLD_CLASSIFICATION).ok_or("no world-space vertex program")?;
        let mut dims = [None; 4];
        for (slot, stage) in dims.iter_mut().zip(pass.look.textures) {
            *slot = match stage {
                Stage::Bitmap { bitmap, image } => Some(
                    *dimensions
                        .entry((bitmap, image))
                        .or_insert_with(|| layered_dimension(map, files, bitmap, image, layered))
                        .as_ref()
                        .map_err(Clone::clone)?,
                ),
                Stage::Lightmap | Stage::Engine(crate::object_program::TEXACCUM_TEXTURE) => Some(TextureDim::D2),
                Stage::Empty => None,
                Stage::Engine(id) => return Err(format!("unbound engine texture {id}")),
                Stage::Host(h) => return Err(format!("a host stage in a tag's pass ({h:?})")),
            };
        }
        let required_streams =
            |lib: &ShaderLibrary, inputs, class| look::bsp_inputs(implementation, inputs, lib.metadata(), vrtx, class);
        // Layer 3's sections may draw both eyes in one multiview pass
        // (docs/engine/native-render/stereo-single-pass.md).
        let _stereo = program::stereo_scope();
        let mut p = program::compile_section_lit(&pass, &code, dims, sun)
            .or_else(|e| if sun { program::compile_section_lit(&pass, &code, dims, false) } else { Err(e) })?;
        p.inputs = required_streams(lib, p.inputs, look::WORLD_CLASSIFICATION)?;
        p.animation = animation;
        let mut rigid_refused = None;
        if placed {
            // Its placements: the pass with the rigid classification, or
            // they do not draw natively.
            let rigid = look::vertex_program(lib.metadata(), vrtx, look::RIGID_CLASSIFICATION)
                .ok_or_else(|| "no rigid vertex program".to_string())
                .and_then(|code| {
                    let lit = |sun| program::compile_section_rigid_lit(&pass.look, pass.state.alpha_test, &code, dims, sun);
                    let mut rigid = lit(sun).or_else(|e| if sun { lit(false) } else { Err(e) })?;
                    rigid.inputs = required_streams(lib, rigid.inputs, look::RIGID_CLASSIFICATION)?;
                    Ok(rigid)
                });
            match rigid {
                Ok(r) => p.rigid = Some(Box::new(r)),
                Err(why) => rigid_refused = Some(why),
            }
        }
        // The stages an animated bitmap frame reaches, with the images of
        // each: the world binds the one the frame picks
        // (`layer_pass::frame_image`) at each frame's clock.
        let frames = p.animation.as_ref().map_or([None; 4], |a| a.frame_counts());
        if crate::fog_gpu::frame_choices(frames).is_none() {
            return Err(format!(
                "animated frames over {frames:?} images wrap a slot with no image or make more than {} texture groups",
                crate::fog_gpu::MAX_FRAME_GROUPS,
            ));
        }
        if frames.iter().any(Option::is_some) && p.texaccum_stages().contains(&true) {
            return Err("animated frames on a pass that accumulates the texture target".into());
        }
        let mut uses_palette = false;
        for n in 0..p.stages.len() {
            let Stage::Bitmap { bitmap, image } = p.stages[n] else { continue };
            if p.dims[n].is_none() || layered.contains_key(&(bitmap, image)) {
                if let (Some(_), Some(_)) = (frames[n], p.dims[n]) {
                    return Err(format!("stage {n}'s animated frame reaches a bitmap that is not 2D"));
                }
                continue;
            }
            // A linear texture is addressed in texels on the guest path
            // (`tex_scale`); the programs take normalised coordinates.
            uses_palette |= decoder.decode(map, files, images, bitmap, image, n, true)?;
            // The stage binds the expansion through its own palette.
            p.stages[n] = Stage::Bitmap { bitmap, image: decoder.stage_key((bitmap, image), n).1 };
            // Every image the frame can select.
            for i in 0..frames[n].unwrap_or(0) {
                if layered.contains_key(&(bitmap, i)) {
                    return Err(format!("stage {n}'s animated frame reaches a bitmap that is not 2D"));
                }
                uses_palette |= decoder.decode(map, files, images, bitmap, i, n, true)?;
                p.frame_images[n].push(Stage::Bitmap { bitmap, image: decoder.stage_key((bitmap, i), n).1 });
            }
        }
        Ok(Compiled { program: p, uses_palette, rigid_refused })
    }
}

/// The sky tag a BSP is lit under: the BSP's own sky, else the scenario's
/// first that reads (the order [`sky_sun`] takes). `None` where none reads.
pub fn scenario_sky<R: std::io::Read + std::io::Seek>(level: &mut Map<R>, index: usize) -> Option<map::sky::Sky> {
    let tag = level.scenario()?.clone();
    let address = tag.location?.address;
    let bytes = level.read_tag_bytes(tag.id).ok()?;
    let view = tags::geometry::TagView::new(&bytes, address);
    let root = view.at(0, 0x218).ok()?;
    let skies: Vec<TagId> = view
        .block(root, 0x8, 8)
        .ok()?
        .into_iter()
        .map(|b| TagId(u32::from_le_bytes([b[4], b[5], b[6], b[7]])))
        .collect();
    let bsp_sky = view.block(root, 0x210, 0x44).ok().and_then(|refs| {
        let e = refs.get(index)?;
        (e[0x3c] & 1 != 0).then(|| usize::try_from(i16::from_le_bytes([e[0x40], e[0x41]])).ok()).flatten()
    });
    bsp_sky
        .into_iter()
        .chain(0..skies.len())
        .filter_map(|i| skies.get(i).copied().filter(|id| *id != TagId::NULL))
        .find_map(|id| map::sky::Sky::read_from_map(level, id).ok())
}

/// The sun BSP `index`'s sky names (dynamic-live-gi.md, "No bake"): the
/// sky the scenario's structure entry picks (`+0x40` when `+0x3c` bit 0 is
/// set, as the bake's `bsp_sky_lights` reads it), else the first of the
/// scenario's skies with one; its first light with parameters, turned above
/// the horizon, with its colour. `None` where no sky reads or names one.
pub fn sky_sun<R: std::io::Read + std::io::Seek>(level: &mut Map<R>, index: usize) -> Option<crate::nobake::AuthoredSun> {
    let tag = level.scenario()?.clone();
    let address = tag.location?.address;
    let bytes = level.read_tag_bytes(tag.id).ok()?;
    let view = tags::geometry::TagView::new(&bytes, address);
    let root = view.at(0, 0x218).ok()?;
    let skies: Vec<TagId> = view
        .block(root, 0x8, 8)
        .ok()?
        .into_iter()
        .map(|b| TagId(u32::from_le_bytes([b[4], b[5], b[6], b[7]])))
        .collect();
    let bsp_sky = view.block(root, 0x210, 0x44).ok().and_then(|refs| {
        let e = refs.get(index)?;
        (e[0x3c] & 1 != 0).then(|| usize::try_from(i16::from_le_bytes([e[0x40], e[0x41]])).ok()).flatten()
    });
    let order = bsp_sky.into_iter().chain(0..skies.len());
    for i in order {
        let Some(&id) = skies.get(i).filter(|id| **id != TagId::NULL) else { continue };
        let Ok(sky) = map::sky::Sky::read_from_map(level, id) else { continue };
        let sun = sky.lights.iter().find_map(|l| {
            let p = l.params.as_ref()?;
            let d = sky_light::sun::to_sun(l.yaw, l.pitch);
            let d = if d[2] < 0.0 { d.map(|c| -c) } else { d };
            crate::nobake::AuthoredSun::new(d, Some(p.color))
        });
        if sun.is_some() {
            return sun;
        }
    }
    None
}

/// The world's culled packets, the sun frame and their pass as one
/// stage's commands: the writes copied, the cascades drawn, the guest
/// cull's early dispatch and packets, then its late ones. `multiview` draws
/// both eyes of a two-layer target.
pub fn encoded_world(
    t: &gfx::external::ExternalAttachments,
    draws: gfx::external::ExternalDraws,
    late: Vec<gfx::RecordedDraw>,
    dispatch: Option<crate::cull_gpu::GuestDispatch>,
    scissor: gfx::ScissorRect,
    sun: Option<SunFrame>,
    multiview: Option<std::num::NonZeroU32>,
    live: Option<(RenderCamera, &[Arc<crate::bodies::InstanceGroup>])>,
) -> gfx::external::ExternalEncoded {
    let on = On { uploads: &t.uploads, device: &t.device, queue: &t.queue, color: &t.color, depth: &t.depth, depth_format: t.depth_format, size: t.size };
    let geometry = live.filter(|(_, groups)| !groups.is_empty()).map(|(camera, groups)| {
        assert!(multiview.is_none(), "live geometry takes each eye's lens");
        let batches = groups.iter().enumerate().filter_map(|(i, group)| {
            match crate::frame_graph::bodies::Batch::new(t, &group.set, Some((i, group))) {
                Ok(batch) => Some(batch),
                Err(why) => logging::gap!(None, "world: live group {i}: {why}"),
            }
        }).collect();
        LiveGeometry { camera, batches, format: t.color_format }
    });
    world_commands(&on, draws, late, dispatch, scissor, sun, multiview, geometry)
}

struct LiveGeometry {
    camera: RenderCamera,
    batches: Vec<crate::frame_graph::bodies::Batch>,
    format: wgpu::TextureFormat,
}

/// The attachments and upload arena a world's commands are made for.
pub struct On<'a> {
    pub uploads: &'a gfx::ring::SubmissionUploads,
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub color: &'a wgpu::TextureView,
    pub depth: &'a wgpu::TextureView,
    pub depth_format: wgpu::TextureFormat,
    pub size: (u32, u32),
}

/// [`encoded_world`] on any attachments: a host that owns its encoder
/// runs the commands at once.
fn world_commands(
    t: &On<'_>,
    draws: gfx::external::ExternalDraws,
    late: Vec<gfx::RecordedDraw>,
    dispatch: Option<crate::cull_gpu::GuestDispatch>,
    scissor: gfx::ScissorRect,
    sun: Option<SunFrame>,
    multiview: Option<std::num::NonZeroU32>,
    geometry: Option<LiveGeometry>,
) -> gfx::external::ExternalEncoded {
    let writes: Vec<_> = draws
        .writes
        .iter()
        .map(|(dst, offset, bytes)| (t.uploads.stage(t.device, t.queue, bytes), dst.clone(), *offset, bytes.len() as u64))
        .collect();
    let (color, depth) = (t.color.clone(), t.depth.clone());
    let has_stencil = t.depth_format.has_stencil_aspect();
    let size = t.size;
    let extra: usize = geometry.iter().flat_map(|g| &g.batches).map(|b| b.len()).sum();
    let ranges = draws.ranges + extra;
    let clipped = |packets: Vec<gfx::RecordedDraw>| packets.into_iter().map(|p| p.with_scissor(scissor, size)).collect::<Vec<_>>();
    let packets = clipped(draws.packets);
    let late = dispatch.as_ref().is_some_and(crate::cull_gpu::GuestDispatch::has_late).then(|| clipped(late));
    let count = extra + packets.len() + late.as_ref().map_or(0, Vec::len) + sun.as_ref().map_or(0, SunFrame::draws);
    let passes = 1 + usize::from(late.is_some()) + sun.as_ref().map_or(0, SunFrame::passes);
    let live = geometry.map(|g| (g, t.device.clone(), t.queue.clone(), t.uploads.clone(), t.depth_format));
    let draw = move |encoder: &mut wgpu::CommandEncoder, packets: &[gfx::RecordedDraw], early: bool| {
        // Upload before opening the pass. Each group owns a distinct slot.
        let groups = live.as_ref().filter(|_| early).map(|(g, device, queue, arena, depth)| {
            let held: Vec<_> = g.batches.iter().map(|b| b.prepare(device, queue, arena, encoder, &g.camera)).collect();
            (held, device, g.format, *depth)
        });
        fn keep<T>() -> wgpu::Operations<T> {
            wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("native world culled"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &color, depth_slice: None, resolve_target: None, ops: keep() })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth,
                depth_ops: Some(keep()),
                stencil_ops: has_stencil.then(keep),
            }),
            timestamp_writes: gfx::timing::pass_stamps("native world culled").render(),
            occlusion_query_set: None,
            multiview_mask: multiview,
        });
        pass.set_viewport(0.0, 0.0, size.0 as f32, size.1 as f32, 0.0, 1.0);
        // Checked when the packets were made: every pipeline bound, none
        // counted.
        let _ = gfx::renderer::encode_in_pass(&mut pass, packets);
        if let Some((groups, device, format, depth)) = groups {
            // Replace the last BSP packet's scissor with the whole view.
            pass.set_scissor_rect(scissor.x, scissor.y, scissor.width, scissor.height);
            let viewport = crate::gpu::PassViewport { x: scissor.x as f32, y: scissor.y as f32,
                width: scissor.width as f32, height: scissor.height as f32 };
            for mut group in groups {
                group.gpu.encode_in_pass(device, &mut pass, format, depth, viewport);
            }
        }
    };
    let commands = move |encoder: &mut wgpu::CommandEncoder| {
        for ((src, at), dst, offset, len) in &writes {
            encoder.copy_buffer_to_buffer(src, *at, dst, *offset, *len);
        }
        if let Some(sun) = &sun {
            sun.record(encoder);
        }
        if let Some(dispatch) = &dispatch {
            dispatch.record(encoder);
        }
        draw(encoder, &packets, true);
        if let (Some(late), Some(dispatch)) = (&late, &dispatch) {
            dispatch.record_late(encoder);
            draw(encoder, late, false);
        }
    };
    gfx::external::ExternalEncoded { ranges, draws: count, passes, commands: Box::new(commands) }
}

/// The Lighting row's sun for one view, as the game's world stage takes
/// it: under Dynamic the cascades and block (fitted to `camera`), and with
/// no sun of ours the live sky term noted; under the other values only the
/// world's sun direction is noted.
pub fn sun_frame(
    gpu: &GpuWorld,
    (device, queue, lighting): (&wgpu::Device, &wgpu::Queue, crate::lighting::Lighting),
    view: &ViewInputs,
    camera: &RenderCamera,
    casters: impl FnOnce(&mut Vec<crate::sun_tiles_gpu::BufferWrite>) -> Vec<crate::sun_tiles_gpu::SunMesh>,
    lights: &[crate::local_shadows::Candidate],
) -> Option<SunFrame> {
    if lighting != crate::lighting::Lighting::Dynamic {
        // No sun shadow is drawn: its coverage is no one's.
        crate::sun_world::clear_coverage();
        gpu.note_sun();
        return None;
    }
    let frame = gpu.sun_frame(view, camera, casters, lights);
    gpu.volume_frame(device, queue);
    crate::sun_world::set_cascades_live(frame.is_some());
    if frame.is_none() {
        crate::local_shadows::withdraw(device);
        // No sun of ours: the live sky term still follows the time of day,
        // to the night's floor.
        if !gpu.has_sun() {
            gpu.sky_frame(device, queue);
        } else {
            // A sun the cascades do not cast (none built yet, or the
            // world's is the sky's alone): the frame still notes it, so the
            // flares, the shafts and `render.sun` follow the live one.
            gpu.note_sun();
            crate::atmosphere::note_live_tint();
        }
    }
    frame
}

/// The world's debug view (`debug_mode::current`, when it replaces the
/// programs: flat, lightmap, normals, depth, ...) on `color` and `depth`:
/// the fixed pass (`world.wgsl`) over every batch with each batch's base
/// map and lightmap page, at the camera, against the W depth the
/// programs write. `Err` when the mode is
/// `lit` (the programs draw: [`GameWorldDraw`]) or the world has no debug
/// maps (`GpuWorld::has_debug_maps`; [`GameWorld::upload_with_debug_maps`]),
/// with nothing recorded.
pub fn encode_debug(
    gpu: &mut GpuWorld,
    uploads: &mut gfx::ring::EncoderUploads<'_>,
    camera: &RenderCamera,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    formats: (wgpu::TextureFormat, wgpu::TextureFormat),
    size: (u32, u32),
) -> Result<(), String> {
    let mode = crate::debug_mode::current();
    if !mode.replaces_programs() {
        return Err(format!("{} is the programs' picture, not a debug view", mode.name()));
    }
    if !gpu.has_debug_maps() {
        return Err("the world was uploaded without the debug views' base maps".to_owned());
    }
    let viewport = crate::gpu::PassViewport { x: 0.0, y: 0.0, width: size.0 as f32, height: size.1 as f32 };
    gpu.prepare(uploads, camera, viewport, crate::gpu::DepthRule::D24);
    let device = uploads.device;
    gpu.encode(device, &mut *uploads.encoder, color, formats.0, depth, formats.1, viewport, size);
    Ok(())
}

/// The world as the game builds it, read from the map with no guest: the
/// layer-3 materials grouped by lighting implementation, each H2
/// material's lit program, the parts that draw them and why the rest do
/// not, with the images, pages and sky sun the upload binds.
pub struct GameWorld {
    /// Per-cluster lighting from the map. The bound sun is selected at upload.
    pub clusters: crate::cluster_light::ClusterInputs,
    /// The irradiance probe volume of the structure ([`gi_volume`]); `None`
    /// for a world with no structure triangle.
    pub volume: Option<Arc<gi_volume::GiVolume>>,
    /// The drawn parts only, its batches over them; the loaded world's
    /// vertices and indices (the layers' sets draw from the same buffers).
    pub world: World,
    pub programs: HashMap<u16, MaterialProgram>,
    pub images: StageImages,
    pub layered: LayeredImages,
    pub pages: HashMap<LightmapKey, Image>,
    /// The sun the level's sky names ([`sky_sun`]).
    pub sky_sun: Option<crate::nobake::AuthoredSun>,
    /// Why a material or part does not draw, with how many.
    pub refused: BTreeMap<String, usize>,
    /// The parts that draw, in world order.
    pub parts: Vec<(Owner, u32)>,
    /// The alpha tests the cascades draw the structure's parts with when
    /// no bake of ours binds (`crate::cutouts::world_cutouts`); a bundle's
    /// sun map keeps the parts solid, as in the game.
    pub cutouts: HashMap<u16, Arc<crate::sun_casters::Cutout>>,
    /// The alpha tests the debug views' fixed pass keeps the holes of
    /// (`crate::cutouts::world_layer3_cutouts`), as the game's view does.
    pub layer3_cutouts: HashMap<u16, Arc<crate::sun_casters::Cutout>>,
    /// The tag name of each drawn material's shader, which names a
    /// material in `refused` (a Dynamic gap names its shader).
    pub shader_names: HashMap<u16, String>,
}

impl std::fmt::Debug for GameWorld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GameWorld")
            .field("draws", &self.world.draws.len())
            .field("programs", &self.programs.len())
            .field("sky_sun", &self.sky_sun.is_some())
            .field("refused", &self.refused)
            .finish_non_exhaustive()
    }
}

impl GameWorld {
    /// BSP `index`'s world (`world`, `shaders`, `per_vertex` as
    /// `load::load_world` gave them) with its decoded `pages`: every
    /// material of the world compiled at level 0 as the game compiles it
    /// ([`Layer3Compiler::compile`] under [`program::bundle_scope`]), and
    /// each part kept when it supplies what its program reads and its page
    /// decoded (`program::part_fit`).
    #[allow(clippy::too_many_arguments)]
    pub fn read<R: std::io::Read + std::io::Seek>(
        map: &mut Map<R>,
        files: &mut assets::ResourceFiles,
        index: usize,
        mut world: World,
        shaders: &[TagId],
        lit: bool,
        per_vertex: &[bool],
        pages: HashMap<LightmapKey, Image>,
        decoder: &mut StageDecoder,
    ) -> Self {
        let layer3 = Layer3Materials::group(&mut world, shaders, lit, per_vertex);
        // The alpha tests the cascades draw the structure's parts with on
        // the no-bake path (`crate::cutouts::world_cutouts`, the game's
        // load's), read over the grouped world as the game reads them.
        let cutouts = crate::cutouts::world_cutouts(map, files, decoder, &layer3.shaders, &world);
        let layer3_cutouts = crate::cutouts::world_layer3_cutouts(map, files, decoder, &layer3.shaders, &world);
        let mut refused = BTreeMap::<String, usize>::new();
        let mut programs = HashMap::new();
        let mut images = StageImages::new();
        let mut layered = LayeredImages::new();
        let placed: HashSet<u16> =
            world.draws.iter().filter(|d| matches!(d.owner, Owner::Instance(_))).map(|d| d.material).collect();
        let compiler = Layer3Compiler::read(map);
        let mut compiler = match compiler {
            Ok(c) => Some(c),
            Err(why) => {
                refused.insert(why, world.materials().len());
                None
            }
        };
        let page_ready = |k: LightmapKey| {
            if pages.contains_key(&k) { Ok(()) } else { Err("a part's lightmap page does not decode".to_owned()) }
        };
        let mut parts = HashSet::new();
        // The lit passes put the arm at their lightmap stage: the bundle's
        // light, or under Lighting Dynamic with none the live sky term
        // (`ProgramSet::install_sky`); the same program draws the retail
        // page under the other values.
        let _bundle = program::bundle_scope();
        for m in world.materials() {
            let Some(c) = compiler.as_mut() else { break };
            let Some(&shader) = layer3.shaders.get(usize::from(m)).filter(|_| m != u16::MAX) else {
                *refused.entry("no layer 3 material slot".into()).or_default() += 1;
                continue;
            };
            // A template with no layer-3 pass draws nothing there in retail.
            if let Ok(instance) = c.lib.shader(shader)
                && let Ok(template) = c.lib.template(instance.template.id)
                && let Ok(compiled) = template.compiled()
                && compiled.lods.first().is_some_and(|lod| lod.layer_mask & (1 << look::LIGHTMAP_LAYER) == 0)
            {
                continue;
            }
            let implementation = layer3.implementations[usize::from(m)];
            let compiled = c.compile(map, files, shader, 0, implementation, placed.contains(&m), true, &mut layered, decoder, &mut images);
            let p = match compiled {
                Ok(c) => {
                    if let Some(why) = c.rigid_refused {
                        *refused.entry(format!("placements: {why}")).or_default() += 1;
                    }
                    c.program
                }
                Err(why) => {
                    *refused.entry(why).or_default() += 1;
                    continue;
                }
            };
            let mut any = false;
            for d in world.draws.iter().filter(|d| d.material == m) {
                let inputs = match d.owner {
                    Owner::Cluster(_) => Ok(p.inputs),
                    Owner::Instance(i) if world.rows(i).is_none() => Err("placement rows unavailable".to_owned()),
                    Owner::Instance(_) => {
                        p.rigid.as_ref().map(|r| r.inputs).ok_or_else(|| "rigid vertex program unavailable".to_owned())
                    }
                };
                match inputs.and_then(|inputs| program::part_fit(d, inputs, &p, &page_ready)) {
                    Ok(()) => {
                        parts.insert((d.owner, d.part));
                        any = true;
                    }
                    Err(why) => *refused.entry(why).or_default() += 1,
                }
            }
            if any {
                programs.insert(m, p);
            }
        }
        let mut world = crate::world::keep_draws(world, &|d| parts.contains(&(d.owner, d.part)));
        program::split_lighting_clusters(&mut world, |m| programs.contains_key(&m));
        let parts = world.draws.iter().map(|d| (d.owner, d.part)).collect();
        let sky_sun = sky_sun(map, index);
        let name = map.header().name.clone();
        let clusters = crate::load::scenario_bsps(map)
            .map_err(|e| e.to_string())
            .and_then(|bsps| bsps.get(index).copied().ok_or_else(|| format!("missing BSP {index}")))
            .and_then(|(bsp, _)| clusters::read(map, &world, &name, bsp, index, None, [0.0; 3]))
            .map(|(_, inputs)| inputs)
            .unwrap_or_else(|why| {
                refused.insert(format!("Dynamic uses open sky for the level ({why})"), 1);
                clusters::open(&world, [0.0; 3])
            });
        // The probe volume: each material's bounce colour and glow, the
        // baked lights, and the sky's sun (the stand-in's with none), traced
        // from the structure alone.
        let set = crate::cluster_light::ClusterSet::new(&clusters.clusters);
        let (lights, interiors) = (set.lights(), set.interiors(gi_volume::INTERIOR_OPENNESS));
        let to_sun = sky_sun.as_ref().map_or(crate::sky_visibility::STAND_IN_SUN, |s| s.to_sun);
        let volume = gi_volume::for_level(map, files, &world, &layer3.shaders, interiors, lights, to_sun, true).map(Arc::new);
        // The lit surfaces Dynamic cannot reach, each named: a per-vertex lit
        // placement's pass reads its baked vertex colour, with no arm
        // (dynamic-cluster-light.md, "Gaps").
        let mut shader_names = HashMap::new();
        for &m in programs.keys() {
            if let Some(name) = layer3.shaders.get(usize::from(m)).and_then(|&s| map.tag(s).ok().and_then(|t| t.name.clone())) {
                shader_names.insert(m, name);
            }
        }
        for m in vertex_lit_materials(&layer3.implementations, programs.keys().copied()) {
            let name = shader_names.get(&m).cloned().unwrap_or_else(|| format!("material {m}"));
            refused.insert(format!("Dynamic gap: {name} (a per-vertex lit placement reads its baked vertex colour; no Dynamic arm)"), 1);
        }
        Self { world, programs, images, layered, pages, sky_sun, clusters, volume, refused, parts, cutouts, layer3_cutouts, shader_names }
    }

    /// Uploads the world as the game's load does: the programs as a
    /// [`ProgramSet`], its light ([`install_light`]: our bake's bundle
    /// when `bake` is given and binds, else Dynamic's sky groups with the
    /// sky's sun), and the cascades' world ([`GpuWorld::attach_sun`], solid
    /// casters). Returns the world and what its light could not take, by
    /// cause.
    pub fn upload(&self, device: &wgpu::Device, queue: &wgpu::Queue, bake: Option<&Baked>) -> (GpuWorld, BTreeMap<String, usize>) {
        self.upload_maps(device, queue, bake, None)
    }

    /// [`Self::upload`] with the fixed pass's base maps and lightmap pages
    /// bound too (`base_map` by material, the load's pages), so the world's
    /// debug views draw ([`encode_debug`]; `GpuWorld::with_programs_and_debug_maps`).
    pub fn upload_with_debug_maps(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bake: Option<&Baked>,
        base_map: &mut dyn FnMut(u16) -> Option<Image>,
    ) -> (GpuWorld, BTreeMap<String, usize>) {
        self.upload_maps(device, queue, bake, Some(base_map))
    }

    fn upload_maps(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bake: Option<&Baked>,
        base_map: Option<&mut dyn FnMut(u16) -> Option<Image>>,
    ) -> (GpuWorld, BTreeMap<String, usize>) {
        let mut refused = BTreeMap::new();
        let stage_bitmap = |s: Stage| match s {
            Stage::Bitmap { bitmap, image } => self.images.get(&(bitmap, image)).cloned(),
            _ => None,
        };
        let mut set = ProgramSet::with_layered(
            device,
            queue,
            &self.world,
            self.programs.clone(),
            &mut |s| stage_bitmap(s),
            &mut |k| self.pages.get(&k).cloned(),
            &self.layered,
        );
        if !self.programs.is_empty() {
            let unread = self.world.lightmap_keys().into_iter().filter(|k| !self.pages.contains_key(k)).count();
            let unread = (unread > 0).then(|| format!("{unread} lightmap pages did not decode"));
            let light = install_light(&mut set, device, queue, &self.world, bake, unread.as_deref(), || self.sky_sun);
            let mut day = self.clusters.day;
            day.light = light.cluster_sun(bake);
            let mut records = crate::cluster_light::ClusterSet::new(&self.clusters.clusters);
            wall_light::install(&mut records, &self.world, &self.pages);
            set.install_clusters(device, Arc::new(std::sync::Mutex::new(records)), day);
            if let Some(volume) = &self.volume {
                set.install_volume(device, queue, Arc::clone(volume));
            }
            if let Some(Err(why)) = &light.bundle {
                refused.insert(format!("our bake is refused, the no-bake path draws ({why})"), 1);
            }
            match light.sky {
                None | Some(Ok(0)) => {}
                Some(Ok(_)) => {
                    // Each lit surface off Dynamic, by its shader's name.
                    for (m, why) in set.sky_gaps() {
                        let name = self.shader_names.get(&m).cloned().unwrap_or_else(|| format!("material {m}"));
                        refused.insert(format!("Dynamic gap: {name} ({why}); retail's page draws"), 1);
                    }
                }
                Some(Err(why)) => {
                    refused.insert(format!("Dynamic: {why}"), 1);
                }
            }
        }
        let mut gpu = match base_map {
            None => GpuWorld::with_programs(device, queue, self.world.clone(), set),
            Some(base_map) => GpuWorld::with_programs_and_debug_maps(
                device, queue, self.world.clone(), set, base_map, &mut |k| self.pages.get(&k).cloned(), &self.layer3_cutouts,
            ),
        };
        // The cascades' casters as the game's load gives them: the
        // structure's alpha tests with no bundle of ours, solid with one.
        let none = HashMap::new();
        gpu.attach_sun(device, queue, if bake.is_some() { &none } else { &self.cutouts });
        (gpu, refused)
    }
}

/// Our bake of a BSP as the world binds it
/// (docs/engine/native-render/lighting/gpu-lightmaps.md, "Install"): the
/// bundle the loader took (`level_light::relight::level_bake`).
#[derive(Clone)]
pub struct Baked {
    pub bundle: Arc<level_packs::lightmap_bundle::Bundle>,
    /// The bundle's file (`level_light::relight::Chosen::path`): the program
    /// set keeps it and the bundle's state hash, not the bundle, and reads
    /// the baked layers 1 to 5 from it when a Lighting value that reads them
    /// draws ([`ProgramSet::install_bundle_kept`]). `None` holds them always.
    pub path: Option<std::path::PathBuf>,
}

impl std::fmt::Debug for Baked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Baked")
            .field("state", &self.bundle.manifest.state_hash.to_string())
            .finish()
    }
}

/// What [`install_light`] bound.
#[derive(Debug)]
pub struct LightInstalled {
    /// Our bundle's install, when there was one to bind.
    pub bundle: Option<Result<(), String>>,
    /// The no-bake path's sky groups (`ProgramSet::install_sky`), when no
    /// bundle bound: the lightmap batches that cannot draw the sky term.
    pub sky: Option<Result<usize, String>>,
    /// The sky's sun the no-bake path took.
    pub sky_sun: Option<crate::nobake::AuthoredSun>,
}

impl LightInstalled {
    /// Follow the sun of the installed groups. A refused bundle cannot
    /// supply the colour of the sun that the sky groups point at.
    pub fn cluster_sun(&self, bake: Option<&Baked>) -> [f32; 3] {
        match &self.bundle {
            Some(Ok(())) => bake.and_then(|b| b.bundle.manifest.suns.first()).map(|s| s.colour),
            _ => self.sky_sun.map(|s| s.k(crate::nobake::sun_strength())),
        }
        .unwrap_or([0.0; 3])
    }
}

/// The drawn materials (`drawn`) whose layer-3 pass is the per-vertex lit
/// implementation (`layers_load::Layer3Materials`, implementation 1): they
/// read the placement's baked vertex colour, not a lightmap stage, so
/// Dynamic's arm has nothing to replace and they are its gaps
/// (dynamic-cluster-light.md, "Gaps"). Ascending.
pub fn vertex_lit_materials(implementations: &[usize], drawn: impl IntoIterator<Item = u16>) -> Vec<u16> {
    let mut out: Vec<u16> = drawn.into_iter().filter(|&m| implementations.get(usize::from(m)) == Some(&1)).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Binds a world's light as the game's world load does, for every host:
/// our `bake` (`ProgramSet::install_bundle` with its first sun; refused
/// while `unread_pages` says pages did not decode), else the no-bake
/// path's sky groups with the sun the level's sky names (`sky_sun`, read
/// only then; dynamic-live-gi.md, "No bake").
pub fn install_light(
    set: &mut ProgramSet,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    world: &World,
    bake: Option<&Baked>,
    unread_pages: Option<&str>,
    sky_sun: impl FnOnce() -> Option<crate::nobake::AuthoredSun>,
) -> LightInstalled {
    let bundle = bake.map(|b| match unread_pages {
        Some(why) => Err(why.to_owned()),
        None => {
            let sun = b.bundle.manifest.suns.first();
            set.install_bundle_kept(device, queue, world, &b.bundle, b.path.as_deref(), sun.map_or([0.0; 3], |s| s.colour), sun.map(|s| s.direction))
                .map_err(str::to_owned)
        }
    });
    if matches!(bundle, Some(Ok(()))) {
        return LightInstalled { bundle, sky: None, sky_sun: None };
    }
    let sun = sky_sun();
    let sky = set.install_sky(device, queue, world, sun).map_err(str::to_owned);
    LightInstalled { bundle, sky: Some(sky), sky_sun: sun }
}

/// One view's draw of a [`GameWorld`]'s upload, as the game's world stage
/// records it: the parts selected at the material clock, the packets under
/// the Lighting row (`t.lighting`), the sun frame, all in one pass loading
/// and keeping the attachments. `accumulation` is the layer-1 target the
/// texture-accumulating passes sample.
pub struct GameWorldDraw<'a> {
    pub parts: &'a [(Owner, u32)],
    pub camera: &'a RenderCamera,
    pub stencil: PassStencil,
    pub time: Option<f64>,
    /// The view's object shadow casters under Dynamic, as the game's world
    /// stage takes its scene's (`Stage::set_casters`), and the map epoch
    /// their caster models are offered for (`sun_casters::set_models`):
    /// the cascades skin them (`sun_world::caster_meshes`).
    pub casters: (u64, &'a [frame_scene::NearbyCaster]),
}

/// A [`GameWorldDraw`]'s commands and the materials left out of them.
pub struct GameWorldEncoded {
    pub encoded: gfx::external::ExternalEncoded,
    /// The materials that cannot draw on these attachments, each with why
    /// and how many of the draw's parts it held: their parts are left out,
    /// the rest of the world draws ([`GpuWorld::unready_materials`]).
    pub dropped: Vec<(u16, String, usize)>,
}

impl GameWorldDraw<'_> {
    /// The draw's commands on `on` under `lighting`, or why it draws
    /// nothing. `request` is the view's constants (the graph's, or the
    /// host's for its own frame). A material that cannot draw here (its
    /// program did not upload, its pipeline is refused) leaves out its
    /// own parts, logged once as a gap, and the rest draw.
    pub fn encoded(
        &self,
        gpu: &mut GpuWorld,
        on: &On<'_>,
        formats: (wgpu::TextureFormat, wgpu::TextureFormat),
        lighting: crate::lighting::Lighting,
        request: &ViewInputs,
        accumulation: Option<(&wgpu::TextureView, (u32, u32))>,
    ) -> Result<GameWorldEncoded, String> {
        let (color_format, depth_format) = formats;
        gpu.set_inherited_cull(program::InheritedCull { device: None, placements: true, clusters: true, turned: false, replay: false });
        gpu.set_stencil(self.stencil.clone());
        let mut selection: WorldSelection = gpu.select_unculled(self.parts).ok_or("a part has no resident draw")?;
        let unready = gpu.unready_materials(on.device, color_format, depth_format, &selection);
        let mut dropped = Vec::new();
        if !unready.is_empty() {
            let kept = gpu.without_materials(self.parts, &unready);
            for (material, why) in unready {
                let parts = self.parts.iter().filter(|&&p| gpu.part_material(p) == Some(material)).count();
                logging::gap!((), "layer 3: material {material} draws none of its {parts} parts: {why}");
                dropped.push((material, why, parts));
            }
            if kept.is_empty() {
                let (material, why, _) = &dropped[0];
                return Err(format!("no material can draw; material {material}'s pipeline: {why}"));
            }
            selection = gpu.select_unculled(&kept).ok_or("a part has no resident draw")?;
        }
        if let Some((_, size)) = accumulation {
            gpu.select_accumulation_size(&mut selection, Some(size));
        }
        gpu.animate_selection(&mut selection, self.time).map_err(|n| format!("{n} materials' animation does not sample"))?;
        if let Some(why) = gpu.prepare_refusal(on.device, color_format, depth_format, &selection) {
            return Err(why);
        }
        let view = ViewInputs { size: on.size, ..*request };
        let mut draws = gpu
            .selection_draws_bound(color_format, depth_format, on.size, &selection, &view, lighting,
                accumulation.map(|(v, _)| (on.device, v)))
            .map_err(str::to_owned)?;
        let (epoch, casters) = self.casters;
        let meshes = |writes: &mut Vec<crate::sun_tiles_gpu::BufferWrite>| {
            crate::sun_world::caster_meshes(on.device, epoch, 0, casters, writes)
        };
        let sun = sun_frame(gpu, (on.device, on.queue, lighting), &view, self.camera, meshes, &[]);
        // The sun frame's writes (the block the programs read: the
        // cascades, the sun's colour and strength, the no-bake sky gain; the
        // cascades' depth rows, the sky term, the clusters and atmosphere)
        // run ahead of the packets, as the game's world stage
        // puts them (`native_world_glue::WorldPass::record`). Without them
        // the block stays as made and Dynamic draws no sun.
        if let Some(sun) = &sun {
            draws.writes.extend(sun.writes.iter().cloned());
        }
        let scissor = gfx::ScissorRect { x: 0, y: 0, width: on.size.0, height: on.size.1 };
        Ok(GameWorldEncoded { encoded: world_commands(on, draws, Vec::new(), None, scissor, sun, None, None), dropped })
    }
}
