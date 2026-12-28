//! Decals drawn natively, with no game: a `deca` tag's bitmap and engine
//! vertex shader 3's program read from the map, a mode's render state and
//! combiner, and the stage that draws them
//! (docs/engine/native-render/objects/native-decals.md).
//!
//! The running game gives the decals of its open view
//! (`game_render::native_decals_glue`); [`HostDecals`] draws a level's own,
//! built from its structure ([`placed`]).
//!
//! | Part of a draw | From |
//! |---|---|
//! | vertices, tint | the item's quad list (`decal::decode_packed`), its tint as vertex default `v10` (`decal_material::tint`) |
//! | state, combiner | the mode's material (`decal_material::material`), applied to a render state as the wrapper sets it |
//! | vertex program, inputs | engine vertex shader 3's first program in the map's `vrtx` tag, the register of semantic 3 |
//! | constants | the view's, at record (`program::frame_vertex`); a program reading any other register is refused |
//! | texture | the decal tag's bitmap image (the guest's rule `0x000144f0`), decoded from the map |

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use frame_scene::ViewSlot;
use frame_scene::decal::DecalVertex;
use frame_types::Slot;
use gfx::external::{ExternalAttachments, ExternalDraws, TargetCopy};
use gfx::state::{RenderState, TextureAddress, TextureFilter, TextureStageState};
use map::NativeMap;
use native_render::decal::{Mode, Vertex, decode_packed};
use native_render::decal_gpu::{
    ClipRect, DecalCache, DecalClip, PacketTarget, Prepared, ShaderSnapshot, StageExtras,
};
use native_render::decal_material;
use native_render::decal_scene;
use native_render::program::{self, ViewInputs};
use native_render::stage::{Stage, StageWork};
use shaders::psh::PixelShaderDef;
use shaders::vsh::VertexUniforms;
use tags_material::ShaderLibrary;

use crate::Target;
use crate::rasterizer_textures::{RASTERIZER_DATA, matg_rasterizer_bitmap};

pub mod placed;

/// The per-device caches of the decals' programs, pipelines and texture
/// groups, shared by every item.
pub type Caches = Arc<Mutex<HashMap<wgpu::Device, DecalCache>>>;

/// A stage-0 texture decoded from the map, every mip level of face 0, RGBA8.
pub struct DecalBitmap {
    key: u64,
    /// `(width, height, texels)` per level, level 0 first.
    levels: Vec<(u32, u32, Vec<u8>)>,
}

impl DecalBitmap {
    /// Image `image` of bitmap tag `bitmap`, decoded from `map`
    /// (`native_render::load::decode_image`): every mip level, RGBA8. `key`
    /// names it among the uploaded ones ([`texture_view`]).
    pub fn decode(
        map: &mut NativeMap,
        files: &mut assets::ResourceFiles,
        key: u64,
        bitmap: map::TagId,
        image: u32,
    ) -> Result<Self, &'static str> {
        let decoded = native_render::load::decode_image(map, files, bitmap, image as usize)
            .ok_or("bitmap_decode")?;
        let mut levels = vec![(decoded.width, decoded.height, decoded.rgba.clone())];
        let (mut w, mut h) = (decoded.width, decoded.height);
        for mip in &decoded.mips {
            (w, h) = ((w / 2).max(1), (h / 2).max(1));
            levels.push((w, h, mip.clone()));
        }
        Ok(Self { key, levels })
    }

    /// A copy whose texels (every level) `f` changed, its cache key salted
    /// by `salt` so the view made for it is its own.
    pub fn changed(&self, salt: u64, f: impl Fn(&mut [u8])) -> DecalBitmap {
        let levels = self
            .levels
            .iter()
            .map(|(w, h, texels)| {
                let mut texels = texels.clone();
                f(&mut texels);
                (*w, *h, texels)
            })
            .collect();
        DecalBitmap {
            key: self.key ^ salt.wrapping_add(1).wrapping_mul(0x9e37_79b9_7f4a_7c15),
            levels,
        }
    }

    /// Level 0's strongest texel (by alpha) as RGBA, 0 to 1.
    pub fn strongest(&self) -> [f32; 4] {
        let best = self.levels[0]
            .2
            .chunks_exact(4)
            .max_by_key(|p| p[3])
            .unwrap_or(&[0u8, 0, 0, 0][..]);
        std::array::from_fn(|i| f32::from(best[i]) / 255.0)
    }

    /// Level 0's width and height.
    pub fn size(&self) -> (u32, u32) {
        (self.levels[0].0, self.levels[0].1)
    }

    /// A new texture of it on `device`.
    pub fn upload(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
        let (w, h, _) = self.levels[0];
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("native decal bitmap"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: self.levels.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (level, (lw, lh, texels)) in self.levels.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    mip_level: level as u32,
                    ..texture.as_image_copy()
                },
                texels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * lw),
                    rows_per_image: Some(*lh),
                },
                wgpu::Extent3d {
                    width: *lw,
                    height: *lh,
                    depth_or_array_layers: 1,
                },
            );
        }
        texture.create_view(&Default::default())
    }
}

/// Decoded bitmaps, and their GPU copies, held before a cache is cleared.
pub const BITMAP_LIMIT: usize = 256;

/// The GPU copies of decoded bitmaps, by device and key; cleared when it
/// grows past [`BITMAP_LIMIT`].
type Views = HashMap<(wgpu::Device, u64), wgpu::TextureView>;
static VIEWS: Mutex<Option<Views>> = Mutex::new(None);

#[allow(clippy::mutable_key_type)] // wgpu's Device is a handle; it hashes by identity
pub fn texture_view(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    b: &DecalBitmap,
) -> wgpu::TextureView {
    let mut views = VIEWS.lock().unwrap_or_else(|e| e.into_inner());
    let views = views.get_or_insert_with(HashMap::new);
    if let Some(v) = views.get(&(device.clone(), b.key)) {
        return v.clone();
    }
    let view = b.upload(device, queue);
    if views.len() >= BITMAP_LIMIT {
        views.clear();
    }
    views.insert((device.clone(), b.key), view.clone());
    view
}

/// What the engine's vertex shader 3 takes of a draw, from the map: the
/// program and the vertex registers it is fed.
#[derive(Clone)]
pub struct Program {
    /// The `vrtx` tag's program 0 (`'x' 0x20` microcode).
    microcode: Vec<u8>,
    /// Register 0 (the position) and the one of semantic [`PACKED_SEMANTIC`].
    provided_inputs: u16,
}

/// The semantic the decal vertex's packed word is declared with
/// (`0x0043f7b9`, docs/engine/native-render/objects/native-decals.md, "Geometry and
/// programs").
const PACKED_SEMANTIC: u16 = 3;
/// The globals' rasterizer data ([`RASTERIZER_DATA`]): the element's `+0x5c`
/// is the engine vertex shader table (8-byte elements, the `vrtx` datum at
/// `+4`) and `+0x64` the default bitmap.
const VERTEX_TABLE: u32 = 0x5c;
const DEFAULT_BITMAP: u32 = 0x64;
/// The decal tag's bitmap reference (`0x6c + 0x20`, as
/// `0x00044040` reads it); a bitmap tag's image count
/// (`+0x44`), images (`+0x48`, 0x74 bytes each) and an image's kind word
/// (`+8`, its high half 0 for 2D).
const DECAL_BITMAP: u32 = 0x8c;
const IMAGE_COUNT: u32 = 0x44;
const IMAGES: u32 = 0x48;
const IMAGE_SIZE: u32 = 0x74;
const IMAGE_KIND: u32 = 8;

fn word(library: &ShaderLibrary, address: u32) -> Option<u32> {
    let bytes = library.metadata().bytes(address, 4).ok()?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// The address of the tag `datum` names, by its index when the salt is a
/// running game's.
fn tag_address(map: &NativeMap, datum: u32) -> Option<u32> {
    let tag = map.tag(map::TagId(datum)).ok().or_else(|| {
        map.tags()
            .iter()
            .find(|tag| tag.id.0 & 0xffff == datum & 0xffff)
    })?;
    tag.location.as_ref().map(|l| l.address)
}

/// A map's decal data, made once per map load.
pub struct MapData {
    library: ShaderLibrary,
    /// The globals tag's address.
    matg: u32,
    program: Program,
    /// The image of each (decal tag, selector): `(bitmap datum, image)`,
    /// or why it is not drawn.
    images: HashMap<(u32, i8), Result<(u32, u32), &'static str>>,
}

impl MapData {
    /// Reads the shader library, the globals and engine vertex shader 3's
    /// program from `map`. `Err` names what does not load or what the
    /// program reads that nothing gives.
    pub fn load(map: &mut NativeMap) -> Result<Self, String> {
        let library = ShaderLibrary::read(map)
            .map_err(|e| format!("the shader library did not read ({e})"))?;
        let matg = map
            .tags()
            .iter()
            .find(|t| t.group.0 == *b"matg")
            .and_then(|t| t.location.as_ref().map(|l| l.address))
            .ok_or("the map has no globals tag")?;
        let vrtx = (|| {
            (word(&library, matg.wrapping_add(RASTERIZER_DATA))? > 0).then_some(())?;
            let element = word(&library, matg.wrapping_add(RASTERIZER_DATA + 4))?;
            let table = word(&library, element.wrapping_add(VERTEX_TABLE))?;
            word(
                &library,
                table.wrapping_add(decal_material::VERTEX_SLOT * 8 + 4),
            )
        })()
        .ok_or("the globals' rasterizer data names no engine vertex shader 3")?;
        let address = tag_address(map, vrtx).ok_or("engine vertex shader 3 has no tag address")?;
        let meta = library.metadata();
        let microcode =
            native_render::look::vertex_program(meta, address, 0).ok_or("it has no program 0")?;
        let semantics = native_render::look::vertex_semantics(meta, address, 0)
            .ok_or("its program 0 names no input semantics")?;
        let packed = semantics
            .iter()
            .position(|&s| s == PACKED_SEMANTIC)
            .filter(|&r| (1..16).contains(&r))
            .ok_or("its program 0 reads no register of the packed semantic")?;
        let parsed = shaders::vsh::Program::parse(&microcode)
            .map_err(|e| format!("vertex program: {e:?}"))?;
        // The game view gives the whole of `c[0..17]`
        // ([`program::GAME_VIEW_GIVEN`]); a relative read based in it
        // is refused, named.
        program::ViewGiven::game_view("decals").check(&parsed)?;
        if let Some(c) = program::constants_read(&parsed)?
            .into_iter()
            .find(|&c| usize::from(c) >= program::VIEW_CONSTANTS)
        {
            return Err(format!(
                "vertex program reads c[{c}], past the constants the view gives"
            ));
        }
        Ok(Self {
            library,
            matg,
            program: Program {
                microcode,
                provided_inputs: 1 | 1 << packed,
            },
            images: HashMap::new(),
        })
    }

    pub fn library(&self) -> &ShaderLibrary {
        &self.library
    }

    pub fn program(&self) -> &Program {
        &self.program
    }

    /// The image `decal`'s `selector` names: `(bitmap datum, image index)`,
    /// or why it is not drawn.
    pub fn image(
        &mut self,
        map: &NativeMap,
        decal: u32,
        selector: i8,
    ) -> Result<(u32, u32), &'static str> {
        if let Some(found) = self.images.get(&(decal, selector)) {
            return *found;
        }
        let found = self.find_image(map, decal, selector);
        self.images.insert((decal, selector), found);
        found
    }

    /// The guest's rule (`0x000144f0`) over the map's tags: the
    /// decal tag's bitmap, its image `selector` modulo the image count
    /// where that image is 2D, else image 1 of the rasterizer's default
    /// bitmap.
    fn find_image(
        &self,
        map: &NativeMap,
        decal: u32,
        selector: i8,
    ) -> Result<(u32, u32), &'static str> {
        const UNREAD: &str = "texture_unread";
        let w = |a: u32| word(&self.library, a).ok_or(UNREAD);
        let bitmap = w(tag_address(map, decal)
            .ok_or(UNREAD)?
            .wrapping_add(DECAL_BITMAP))?;
        if bitmap != u32::MAX {
            let tag = tag_address(map, bitmap).ok_or(UNREAD)?;
            let images = w(tag.wrapping_add(IMAGE_COUNT))? as i32;
            if images > 0 {
                // `idiv`: the remainder takes the selector's sign; a
                // negative one is an image the guest reads at address 0.
                let index = i32::from(selector) % images;
                if index < 0 {
                    return Err("texture_image");
                }
                let at = w(tag.wrapping_add(IMAGES))?.wrapping_add(index as u32 * IMAGE_SIZE);
                if w(at.wrapping_add(IMAGE_KIND))? >> 16 == 0 {
                    return Ok((bitmap, index as u32));
                }
            }
        }
        let default = matg_rasterizer_bitmap(self.library.metadata(), self.matg, DEFAULT_BITMAP)
            .ok_or("texture_unbound")?;
        let tag = tag_address(map, default.0).ok_or(UNREAD)?;
        if w(tag.wrapping_add(IMAGE_COUNT))? as i32 <= 1 {
            return Err("texture_unbound");
        }
        Ok((default.0, 1))
    }
}

/// The combiner and render state `0x00043a40` sets for `mode`: the
/// states the wrapper leaves the device in (RGB colour writes, alpha test
/// off, mode-specific cull and depth, no stencil, no bias) then the mode's
/// material states in the order it sets them. `offset` is `[0x0045e48c]`.
fn mode_state(mode: Mode, offset: u32) -> Result<(RenderState, PixelShaderDef), &'static str> {
    use gfx::state::CullMode;
    use native_render::contrail_material::state as device_state;
    let table = gfx::xdk::RenderStateTable::halo2();
    let material = decal_material::material(mode, offset);
    let (cull, zenable) = if mode == Mode::Opaque {
        (CullMode::None, 0)
    } else {
        (CullMode::Ccw, 2)
    };
    let device = [
        (device_state::COLOR_WRITE, 0x0001_0101),
        (device_state::ALPHA_TEST, 0),
        (device_state::STENCIL_ENABLE, 0),
        (device_state::CULL, cull.xbox_value()),
        (device_state::ZENABLE, zenable),
        (device_state::ZBIAS, 0),
    ];
    let mut render = RenderState::default();
    for (index, value) in device.into_iter().chain(material.states.iter().copied()) {
        render
            .set_guest(table, u32::from(index), value)
            .map_err(|_| "render_state")?;
    }
    let mut combiner = PixelShaderDef::from_words(&material.combiner);
    // Every mode's definition has a final combiner.
    combiner.explicit_final = true;
    Ok((render, combiner))
}

/// Stage 0 as the decal callback binds it: a 2D bitmap with its mip chain,
/// filtered, clamped (the vertex program's coordinates lie in `[0, 1]`).
fn stage_states() -> [TextureStageState; 4] {
    let mut stages: [TextureStageState; 4] =
        std::array::from_fn(|n| TextureStageState::default_for_stage(n as u32));
    let s = &mut stages[0];
    s.mag_filter = TextureFilter::Linear;
    s.min_filter = TextureFilter::Linear;
    s.mip_filter = TextureFilter::Linear;
    s.address_u = TextureAddress::Clamp;
    s.address_v = TextureAddress::Clamp;
    stages
}

/// Halo 2's decal vertices from the scene's: float3 position, then the
/// `NORMPACKED3` word ([`decode_packed`]).
pub fn vertices_of(vertices: &[DecalVertex]) -> Vec<Vertex> {
    vertices
        .iter()
        .map(|v| Vertex {
            position: v.position(),
            diffuse: decode_packed(v.packed.to_le_bytes()),
        })
        .collect()
}

/// The view's window as the draws' one clip, in guest pixels.
pub fn window(viewport: [i16; 4]) -> ClipRect {
    let [top, left, bottom, right] = viewport.map(i32::from);
    ClipRect {
        x: left.max(0) as u32,
        y: top.max(0) as u32,
        width: (right - left).max(0) as u32,
        height: (bottom - top).max(0) as u32,
    }
}

/// The slot of the frame a view slot's ops are pushed in: the carried
/// slot whose span holds it.
pub fn carried(slot: ViewSlot) -> Slot {
    Slot::ALL
        .into_iter()
        .find(|s| ViewSlot::carried(*s).contains(&slot.pass()))
        .expect("every decal slot is in a carried slot")
}

/// What every draw of a mode shares.
pub struct ModeDraws {
    mode: Mode,
    render: RenderState,
    combiner: PixelShaderDef,
}

impl ModeDraws {
    /// `offset` is the polygon offset constant
    /// (`decal_material::OFFSET_CONSTANT_ADDRESS`).
    pub fn new(mode: Mode, offset: u32) -> Result<Self, &'static str> {
        let (render, combiner) = mode_state(mode, offset)?;
        Ok(Self {
            mode,
            render,
            combiner,
        })
    }

    /// One item: its quads and its tint, clipped to `clip`.
    pub fn draw(
        &self,
        program: &Program,
        vertices: Vec<Vertex>,
        colour: u32,
        texture: Texture,
        clip: ClipRect,
    ) -> Draw {
        let mut vertex = VertexUniforms {
            ui_transform: gfx::external::UiFit::IDENTITY.transform,
            ..Default::default()
        };
        vertex.defaults[10] = decal_material::tint(colour);
        let shader = ShaderSnapshot {
            render: self.render,
            stages: stage_states(),
            extras: [StageExtras::default(); 4],
            combiner: self.combiner.clone(),
            microcode: program.microcode.clone(),
            provided_inputs: program.provided_inputs,
            two_sided_lighting: false,
            stipple: None,
            vertex,
            w_buffered: true,
            integer_depth: true,
            tex_scale: None,
        };
        Draw {
            prepared: Prepared {
                mode: self.mode,
                vertices,
                shader,
                clips: vec![clip],
                reference: None,
            },
            texture,
        }
    }
}

/// A draw's stage-0 texture.
#[derive(Clone)]
pub enum Texture {
    /// Uploaded when it is first drawn, and found again by its key
    /// ([`texture_view`]).
    Bitmap(Arc<DecalBitmap>),
    /// On the device already.
    View(wgpu::TextureView),
}

/// One item as a draw: its prepared shader and its own texture.
pub struct Draw {
    prepared: Prepared,
    texture: Texture,
}

/// One mode's draws of a view, in the guest's order.
pub struct DecalPass {
    pub draws: Arc<Mutex<Vec<Draw>>>,
    pub caches: Caches,
    /// The frame of the draws: the cache keeps a texture group only
    /// while draws of recent frames use it.
    pub frame: u64,
    /// The draws are clipped to the whole view, whatever their own clip.
    pub whole: bool,
}

impl Stage for DecalPass {
    fn name(&self) -> &'static str {
        "decals"
    }

    /// Both eyes in one multiview pass (docs/engine/native-render/stereo-single-pass.md)
    /// when every item's program has its `vs_stereo` entry: a decal
    /// samples only its own bitmap, so the eyes differ in the view
    /// registers the eye block carries.
    fn stereo(
        &mut self,
        device: &wgpu::Device,
        _formats: (wgpu::TextureFormat, wgpu::TextureFormat),
        _lighting: native_render::lighting::Lighting,
        _sharp_shadows: bool,
    ) -> bool {
        let draws = self.draws.lock().unwrap_or_else(|e| e.into_inner());
        if draws.is_empty() || !native_render::stereo::single_pass::multiview(device) {
            return false;
        }
        let mut caches = self.caches.lock().unwrap_or_else(|e| e.into_inner());
        let cache = caches.entry(device.clone()).or_default();
        draws
            .iter()
            .all(|draw| cache.stereo_ready(device, &draw.prepared.shader))
    }

    /// [`Self::record`] for both eyes: the same packets, drawn by the
    /// multiview pipelines in the pass the frame graph opens on the
    /// two-layer targets.
    fn record_stereo(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        let _multiview = native_render::program::multiview_scope();
        self.record(t, view)
    }

    /// The items' packets appended to the pass open on these attachments,
    /// from the cache's program and pipeline.
    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        let Some((range, clamp)) = view.w_clip else {
            panic!("decals: a view that is not W-buffered");
        };
        let clip = DecalClip {
            range,
            clamp,
            w_buffered: Some(true),
        };
        let mut caches = self.caches.lock().unwrap_or_else(|e| e.into_inner());
        let cache = caches.entry(t.device.clone()).or_default();
        cache.begin_frame(self.frame);
        let (mut packets, mut discards) = (Vec::new(), false);
        for draw in &mut *self.draws.lock().unwrap_or_else(|e| e.into_inner()) {
            if self.whole {
                let (width, height) = view.guest_size;
                draw.prepared.clips = vec![ClipRect {
                    x: 0,
                    y: 0,
                    width,
                    height,
                }];
            }
            // The view's constants, over the item's tint default.
            draw.prepared.shader.vertex = program::frame_vertex(&draw.prepared.shader.vertex, view);
            let own = match &draw.texture {
                Texture::Bitmap(bitmap) => texture_view(&t.device, &t.queue, bitmap),
                Texture::View(view) => view.clone(),
            };
            let target = PacketTarget {
                color_format: t.color_format,
                depth_format: t.depth_format,
                guest_size: view.guest_size,
                size: t.size,
                z_scale: view.z_scale,
                stage0: Some(&own),
                copy: TargetCopy::Display,
            };
            match cache.draws(
                &t.device,
                &t.queue,
                &t.uploads,
                &draw.prepared,
                clip,
                &target,
            ) {
                Ok(Some((more, d))) => {
                    packets.extend(more);
                    discards |= d;
                }
                Ok(None) => {}
                Err(why) => panic!("decals: {why}"),
            }
        }
        StageWork::Draws(ExternalDraws {
            ranges: 1,
            packets,
            discards,
            writes: Vec::new(),
        })
    }
}

struct DrawGroup {
    bsp: usize,
    slot: Slot,
    draws: Arc<Mutex<Vec<Draw>>>,
}

/// A level's own decals, on the device, grouped by structure and mode in draw order.
pub struct HostDecals {
    groups: Vec<DrawGroup>,
    shown: Vec<usize>,
    caches: Caches,
    frame: u64,
    gaps: Vec<String>,
}

/// The most quads one draw takes of neighbours that share everything else.
const JOINED_QUADS: usize = 4096;

impl HostDecals {
    /// Reads the tags that [`Self::load`] walks, and makes nothing of them: a
    /// host whose reads may come up short does this first.
    pub fn touch(map: &mut NativeMap) -> Result<(), String> {
        let data = MapData::load(map)?;
        placed::touch(map, data.library())
    }

    /// Builds the decals `map`'s structures place, uploads their textures
    /// from `files` and compiles their programs for `target`. `offset` is
    /// the word at `decal_material::OFFSET_CONSTANT_ADDRESS`. `Err` when no
    /// decal of the map can draw; what is missing of the others is among
    /// [`Self::gaps`].
    pub fn load(
        mut map: NativeMap,
        mut files: assets::ResourceFiles,
        offset: u32,
        target: &Target,
        queue: &wgpu::Queue,
    ) -> Result<Self, String> {
        let mut data =
            MapData::load(&mut map).map_err(|why| format!("engine vertex shader 3: {why}"))?;
        let placed = placed::build(&mut map, data.library())?;
        let mut gaps = placed.gaps;
        let device = &target.0;
        let program = data.program().clone();
        let mut textures: HashMap<(u32, u32), Result<wgpu::TextureView, &'static str>> =
            HashMap::new();
        let mut left_out: HashMap<&'static str, usize> = HashMap::new();
        let mut groups = Vec::new();
        for view in &placed.scene.views {
            for group in decal_scene::groups(&placed.scene, view) {
                let mode = ModeDraws::new(group.mode, offset)
                    .map_err(|why| format!("the {:?} material: {why}", group.mode))?;
                let mut draws: Vec<Draw> = Vec::new();
                let mut last = None;
                for item in group.items {
                    let texture = data.image(&map, item.bitmap, item.image).and_then(|image| {
                        let view = match textures.entry(image) {
                            Entry::Occupied(found) => found.into_mut(),
                            Entry::Vacant(new) => {
                                let mut key = std::hash::DefaultHasher::new();
                                image.hash(&mut key);
                                let (bitmap, index) = image;
                                let bitmap = map::TagId(bitmap);
                                new.insert(
                                    DecalBitmap::decode(
                                        &mut map,
                                        &mut files,
                                        key.finish(),
                                        bitmap,
                                        index,
                                    )
                                    .map(|bitmap| bitmap.upload(device, queue)),
                                )
                            }
                        };
                        Ok((image, view.clone()?))
                    });
                    let (image, view) = match texture {
                        Ok(texture) => texture,
                        Err(why) => {
                            *left_out.entry(why).or_default() += 1;
                            continue;
                        }
                    };
                    let vertices = vertices_of(placed.scene.decal_vertices_of(item));
                    let same = Some((image, item.colour));
                    match draws.last_mut() {
                        Some(draw)
                            if same == last && draw.prepared.vertices.len() < 4 * JOINED_QUADS =>
                        {
                            draw.prepared.vertices.extend(vertices);
                        }
                        _ => draws.push(mode.draw(
                            &program,
                            vertices,
                            item.colour,
                            Texture::View(view),
                            ClipRect::default(),
                        )),
                    }
                    last = same;
                }
                if !draws.is_empty() {
                    groups.push(DrawGroup {
                        bsp: usize::from(view.key.view),
                        slot: carried(group.slot),
                        draws: Arc::new(Mutex::new(draws)),
                    });
                }
            }
        }
        gaps.extend(
            left_out
                .into_iter()
                .map(|(why, n)| format!("{n} have no texture ({why})")),
        );
        // Flush the queued texture writes before anything draws.
        queue.submit([]);
        let host = Self {
            groups,
            shown: Vec::new(),
            caches: Caches::default(),
            frame: 0,
            gaps,
        };
        host.compile(target, queue)?;
        Ok(host)
    }

    /// Makes each mode's program and pipeline, which the first draw would
    /// otherwise wait for.
    fn compile(&self, target: &Target, queue: &wgpu::Queue) -> Result<(), String> {
        let (device, color_format, depth_format) = target;
        let uploads = gfx::ring::UploadPool::default().begin();
        let mut caches = self.caches.lock().unwrap_or_else(|e| e.into_inner());
        let cache = caches.entry(device.clone()).or_default();
        let size = (640, 480);
        let clip = DecalClip {
            range: [0.0, native_render::camera::D24_SCALE],
            clamp: false,
            w_buffered: Some(true),
        };
        for group in &self.groups {
            let draws = group.draws.lock().unwrap_or_else(|e| e.into_inner());
            let Some(Draw {
                prepared,
                texture: Texture::View(view),
            }) = draws.first()
            else {
                continue;
            };
            let mut quad = prepared.clone();
            quad.vertices.truncate(4);
            quad.clips = vec![ClipRect {
                x: 0,
                y: 0,
                width: size.0,
                height: size.1,
            }];
            let packet = PacketTarget {
                color_format: *color_format,
                depth_format: *depth_format,
                guest_size: size,
                size,
                z_scale: native_render::camera::D24_SCALE,
                stage0: Some(view),
                copy: TargetCopy::Display,
            };
            cache
                .draws(device, queue, &uploads, &quad, clip, &packet)
                .map_err(|why| format!("the {:?} program: {why}", prepared.mode))?;
        }
        Ok(())
    }

    /// Limit the next draws to these scenario BSPs, or show all for an empty slice.
    pub fn show_bsps(&mut self, bsps: &[usize]) {
        self.shown.clear();
        self.shown.extend_from_slice(bsps);
    }

    /// The stages that draw them over the whole of a frame's view, each with
    /// its slot.
    pub fn stages(&mut self) -> Vec<(Slot, Box<dyn Stage>)> {
        self.frame += 1;
        self.groups
            .iter()
            .filter(|group| self.shown.is_empty() || self.shown.contains(&group.bsp))
            .map(|group| {
                let pass = DecalPass {
                    draws: Arc::clone(&group.draws),
                    caches: Arc::clone(&self.caches),
                    frame: self.frame,
                    whole: true,
                };
                (group.slot, Box::new(pass) as Box<dyn Stage>)
            })
            .collect()
    }

    /// What of the level's decals is not drawn, each named.
    pub fn gaps(&self) -> &[String] {
        &self.gaps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decal_bsp_subsets_keep_draw_order_and_restore_all_groups() {
        let group = |bsp, slot| DrawGroup {
            bsp,
            slot,
            draws: Arc::new(Mutex::new(Vec::new())),
        };
        let mut decals = HostDecals {
            groups: vec![
                group(1, Slot::Opaque),
                group(1, Slot::AfterLights),
                group(4, Slot::Opaque),
            ],
            shown: Vec::new(),
            caches: Caches::default(),
            frame: 0,
            gaps: Vec::new(),
        };
        decals.show_bsps(&[4]);
        assert_eq!(decals.stages().len(), 1);
        decals.show_bsps(&[1]);
        let slots: Vec<_> = decals.stages().into_iter().map(|(slot, _)| slot).collect();
        assert_eq!(slots, [Slot::Opaque, Slot::AfterLights]);
        decals.show_bsps(&[0]);
        assert!(decals.stages().is_empty());
        decals.show_bsps(&[]);
        assert_eq!(decals.stages().len(), 3);
    }

    #[test]
    fn each_decal_slot_is_pushed_in_the_carried_slot_that_spans_it() {
        assert_eq!(carried(ViewSlot::DecalsMode0), Slot::Opaque);
        assert_eq!(carried(ViewSlot::DecalsMode1), Slot::AfterLights);
        for mode in 2..=7 {
            assert_eq!(carried(ViewSlot::DecalsLate(mode)), Slot::AfterLights);
        }
    }

    #[test]
    fn every_modes_state_is_the_one_the_stage_admits() {
        for n in 0..Mode::COUNT as i16 {
            let mode = Mode::from_guest(n).unwrap();
            let (render, combiner) = mode_state(mode, 0x3f80_0000).unwrap();
            let cull = if mode == Mode::Opaque {
                gfx::state::CullMode::None
            } else {
                gfx::state::CullMode::Ccw
            };
            assert_eq!(render.cull_mode, cull);
            native_render::decal_gpu::check_state(mode, &render, &[StageExtras::default(); 4])
                .unwrap();
            assert!(combiner.explicit_final);
        }
    }

    /// The depth state `0x00043a40` leaves at the draw: modes 0 to 5 test
    /// W `LESSEQUAL` with the retail offset (`[0x0045e48c]` = -200.0, slope
    /// 0) and write no depth, so a decal never hides the next one on the
    /// same ground; mode 6 neither tests nor offsets.
    #[test]
    fn decals_test_the_depth_with_the_retail_offset_and_do_not_write_it() {
        use gfx::state::{CompareFunc, DepthBufferMode};
        let retail_offset = (-200.0f32).to_bits();
        for n in 0..Mode::COUNT as i16 {
            let mode = Mode::from_guest(n).unwrap();
            let (render, _) = mode_state(mode, retail_offset).unwrap();
            if mode == Mode::Opaque {
                assert_eq!(render.depth_mode, DepthBufferMode::Disabled);
                assert!(!render.solid_offset_enable);
                continue;
            }
            assert_eq!(render.depth_mode, DepthBufferMode::W, "{mode:?}");
            assert_eq!(render.depth_func, CompareFunc::LessEqual, "{mode:?}");
            assert!(!render.depth_write, "{mode:?} writes no depth");
            assert!(render.solid_offset_enable, "{mode:?}");
            assert_eq!(
                (render.depth_bias, render.depth_bias_slope_scale),
                (-200.0, 0.0),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn a_window_is_the_cameras_viewport_as_a_rectangle() {
        assert_eq!(
            window([10, 20, 110, 220]),
            ClipRect {
                x: 20,
                y: 10,
                width: 200,
                height: 100
            }
        );
    }
}
