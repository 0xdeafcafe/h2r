//! Objects' lit parts on the GPU, drawn with the game's own vertex
//! programs and pixel shaders ([`crate::object_program`]): per section
//! its vertex streams expanded once through each declaration a program
//! needs ([`crate::object_streams`]), each program uploaded once, and per
//! view changed vertex and pixel constants staged in the submission upload ring,
//! then ordered packets appended to the D3D render pass already open on the
//! game's targets (docs/engine/native-render/objects/native-objects.md, "Object programs").

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use gfx::external::ExternalDraws;
use gfx::compile::PendingPipeline;
use gfx::pipeline::{PipelineKey, ShaderId, ShaderProgram};
use gfx::{BoundGroup, RecordedDraw, ScissorRect};

use shaders::psh::PixelUniforms;
use shaders::vsh::VertexUniforms;
use wgpu::util::DeviceExt;

use crate::gpu::{Image, texture};
use crate::light_gpu::StaticLightTexture;

// The level atmosphere follows the ordinary pixel constants on object
// draws only. The shared bind group exposes both blocks to both stages.
const AIR_SIZE: usize = std::mem::size_of::<crate::surface_fog::Atmosphere>();
const OBJECT_PIXEL_SIZE: usize = PixelUniforms::SIZE + AIR_SIZE + 16;

fn object_source<'a>(device: &wgpu::Device, pass: &ObjectPass, wgsl: &'a str) -> Option<std::borrow::Cow<'a, str>> {
    let source = crate::stereo::single_pass::program_source(device, wgsl, pass.program.stereo_entry.as_deref());
    if !pass.surface_fog {
        return Some(source);
    }
    match crate::surface_fog::object_source(&source) {
        Ok(s) => Some(std::borrow::Cow::Owned(s)),
        Err(why) => {
            logging::warn_once!(target: "native_objects", "cannot build the scene object shader: {why}");
            None
        }
    }
}

/// The objects' uniforms group: the light passes' vertex and pixel blocks
/// (`light_gpu::uniforms_layout_entries`) and the stereo eye block, which
/// only a program's `vs_stereo` reads (docs/engine/native-render/stereo-single-pass.md).
fn uniforms_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let [vertex, mut pixel] = crate::light_gpu::uniforms_layout_entries();
    if let wgpu::BindingType::Buffer { min_binding_size, .. } = &mut pixel.ty {
        *min_binding_size = wgpu::BufferSize::new(OBJECT_PIXEL_SIZE as u64);
    }
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("native object uniforms"),
        entries: &[vertex, pixel, crate::stereo::single_pass::eye_layout_entry()],
    })
}
use crate::look::Stage;
use crate::object_lighting::ShaderValues;
use crate::object_program::{
    IMPLEMENTATIONS, ObjectInputs, ObjectPass, Row, animated_blocks, object_layer3_at, object_layer3_levels, object_pass_shaped, object_pixel_uniforms,
    object_vertex_uniforms,
};
#[cfg(test)]
use crate::object_program::object_layer_pass;
use crate::object_program::{object_layer_levels, object_layer_pass_in, object_layer_passes, texaccum_dimensions};
use scene_extract::layout::structure_lit::{COLOUR_STREAM, LIGHTING_STREAM, PACKED_COLOUR_STREAM};
use crate::object_streams::{Attribute, Element, SLOT, StreamData, StreamElement, StreamFormats, declaration, gather, registers};
use crate::object_state::{self, DrawState, EntryStates};
use crate::objects::{ItemDraw, ItemKey, ObjectFrame};
use frame_scene::{
    AuxDepth, Defaults, FrameScene, Instance, LayerItem, LayerOwner, LayerPass, Lighting, PartDraw, PartFlags, StructureParameters,
    Subparts,
};
use crate::program::{ViewInputs, bias_signed, frame_pixel, frame_vertex, sampler_descriptor};

/// Per-view light for a translated opaque body, sampled at issue time.
pub type LiveLighting<'a> = dyn Fn(frame_scene::InstanceKey) -> Option<frame_scene::Lighting> + 'a;

/// Shader state for the object-layer prefix. The hardware row is the drained device's;
/// material bank 1 register 0 is the source of a subsequent dirty upload
/// (shader context +0x1630, dirty mask +0x1734).
pub struct ObjectLayerEntry {
    pub states: EntryStates,
    pub c18: MaterialConstant18,
}

/// A guest prefix preserves the skipped draw's device state. A native
/// producer binds the resolved state on its own packet.
#[derive(Clone, Copy)]
pub enum LayerState {
    GuestPrefix,
    Native,
}

#[derive(Clone, Copy)]
pub struct MaterialConstant18 {
    device: [u32; 4],
    bank: Option<[u32; 4]>,
    dirty: Option<bool>,
    /// Bank 1 register 2, hardware `c[20]` (uploaded or pending upload:
    /// either way it is what the draw reads, `0x00018e80`), for a program
    /// that reads the row without its material declaring it
    /// ([`ObjectPass::inherits_c20`]). `None` when it does not read.
    row20: Option<[u32; 4]>,
    /// The device's `c[21..25]` at the entry (the shadow of
    /// `SetVertexShaderConstant1`, `0x003f71d0`), which a draw whose
    /// prologue uploads no structure block reads as they stand
    /// ([`with_device_structure_rows`]). `None` when it does not read.
    structure: Option<[[u32; 4]; 5]>,
}

impl MaterialConstant18 {
    pub fn new(device: Row, bank: Option<[u32; 4]>, dirty: Option<bool>) -> Self {
        Self { device: device.map(f32::to_bits), bank, dirty, row20: None, structure: None }
    }

    /// With the device's `c[21..25]`.
    pub fn with_structure_rows(self, structure: Option<[[u32; 4]; 5]>) -> Self {
        Self { structure, ..self }
    }

    /// With the bank's register 2 (`SETUP_CONTEXT + 0x1650`).
    pub fn with_row20(self, row20: Option<[u32; 4]>) -> Self {
        Self { row20, ..self }
    }

    /// A dirty upload differing from hardware needs the material binder
    /// even when the selected implementation has no binding for the row.
    fn unchanged_at_upload(self) -> bool {
        self.dirty == Some(false) || self.bank == Some(self.device)
    }

    /// The lanes of `c[18]` the pass's material writes
    /// (`ResolvedImplementation::vertex_constants`, `written`).
    fn written_lanes(compiled: &ObjectPass) -> u8 {
        Self::written_lanes_of(compiled, 18)
    }

    fn written_lanes_of(compiled: &ObjectPass, index: usize) -> u8 {
        compiled.implementation.vertex_constants.iter()
            .filter(|r| usize::from(r.index) == index)
            .fold(0, |lanes, r| lanes | (r.written & 0xf))
    }

    /// The bank's register 2 in `vertex`'s `c[20]` for a pass that reads
    /// it undeclared ([`ObjectPass::inherits_c20`]). Every layer takes it:
    /// the row is the bank's whatever the layer binds of `c[18]`.
    fn apply_c20(self, compiled: &ObjectPass, vertex: &mut VertexUniforms) -> Result<(), String> {
        if compiled.inherits_c20 {
            let row = self.row20.ok_or("an inherited c[20] needs the material bank's register 2, which does not read")?;
            vertex.constants[20] = row.map(f32::from_bits);
        }
        Ok(())
    }

    /// The bank's register 2 as read at the layer entry.
    pub fn row20(&self) -> Option<[u32; 4]> {
        self.row20
    }

    fn apply(self, compiled: &ObjectPass, vertex: &mut VertexUniforms) -> Result<(), String> {
        let writes = !compiled.inherits_c18 && crate::layer_pass::writes_material_c18(&compiled.implementation);
        // A pass that writes the row replaces any pending upload: the
        // binder puts its lanes into the bank's row and `0x00018e80`
        // uploads the whole row, so the lanes it does not write are the
        // bank's.
        if !writes && !self.unchanged_at_upload() {
            return Err("a pending c[18] upload requires the material binder".into());
        }
        self.apply_c20(compiled, vertex)?;
        if compiled.inherits_c18 {
            vertex.constants[18] = self.device.map(f32::from_bits);
        } else if writes {
            if compiled.implementation.dimension_bindings.iter().any(|c| {
                c.bank == 1 && c.reg == 0 && (1..=4).contains(&c.stage)
                    && (compiled.texaccum[usize::from(c.stage - 1)] || compiled.view[usize::from(c.stage - 1)] || compiled.scene_copy[usize::from(c.stage - 1)]
                        || compiled.camera[usize::from(c.stage - 1)])
            }) {
                return Err("a c[18] write needs the bound target's dimensions".into());
            }
            let bank = self.bank.ok_or("a c[18] write needs the material bank's row, which does not read")?;
            let lanes = Self::written_lanes(compiled);
            for (lane, word) in bank.iter().enumerate() {
                if lanes >> lane & 1 == 0 {
                    vertex.constants[18][lane] = f32::from_bits(*word);
                }
            }
        }
        Ok(())
    }

    /// The row after a draw whose vertex block is `drawn`: a pass that
    /// writes `c[18]` leaves its uploaded row in the bank and on the
    /// hardware, clean; any other leaves both as they were.
    pub fn after(self, compiled: &ObjectPass, drawn: &VertexUniforms) -> Self {
        // A pass that declares register 2 uploads its lanes of it: the
        // others stay as the bank held them.
        let lanes = Self::written_lanes_of(compiled, 20);
        let mut this = self;
        if lanes != 0 {
            this.row20 = self.row20.map(|prior| {
                let drawn = drawn.constants[20].map(f32::to_bits);
                std::array::from_fn(|lane| if lanes >> lane & 1 != 0 { drawn[lane] } else { prior[lane] })
            });
        }
        if compiled.inherits_c18 || !crate::layer_pass::writes_material_c18(&compiled.implementation) {
            return this;
        }
        let row = drawn.constants[18].map(f32::to_bits);
        Self { device: row, bank: Some(row), dirty: Some(false), row20: this.row20, structure: this.structure }
    }
}

/// One section's vertices through one declaration: per vertex, per
/// register in `registers` order, its guest bytes in a slot
/// ([`crate::object_streams::gather`]) of the guest format in `formats`,
/// which the vertex unit converts as the D3D path's fetch does
/// ([`vertex_fetch`]); and the section's index list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LitBufferInput {
    pub registers: Vec<u8>,
    pub formats: Vec<Attribute>,
    pub vertices: Vec<[u8; SLOT]>,
    pub indices: Vec<u32>,
}

/// One compiled implementation and the images of its sampled stages.
pub struct LitProgramInput {
    /// Mounted map supplying this program and its bitmaps, when different
    /// from the model's map. Tag datums are local to each cache.
    pub source_map: Option<&'static str>,
    pub pass: ObjectPass,
    pub images: [Option<Image>; 4],
    /// The stages whose bitmap is a cube or a volume, decoded whole
    /// ([`crate::stage_images::layered_dimension`]): bound as that shape,
    /// in place of an image in [`Self::images`].
    pub layered: [Option<crate::light_gpu::LayeredImage>; 4],
    /// Every image of a stage an animated bitmap frame reaches, in image
    /// order (empty for the others): a draw binds the one its frame
    /// selects ([`PlannedDraw::frames`]).
    pub frames: [Vec<Image>; 4],
    /// The same for a cube or volume stage an animated frame reaches: each
    /// of its bitmap's images whole, in image order, the shape the stage
    /// samples (`0x0001b0a0` binds the frame's image whatever its shape).
    pub layered_frames: [Vec<crate::light_gpu::LayeredImage>; 4],
    /// Stage textures already made from [`Self::images`] by a reader
    /// thread ([`LitModelInput::upload_textures`]): the image is gone from
    /// its slot and the texture stands in for it, adopted by the set
    /// ([`Shared::adopt`]) in place of a decode-and-upload on the loader.
    pub uploaded: [Option<wgpu::TextureView>; 4],
}

/// A value several threads make once between them, by key: the first asker
/// of a key makes it with no table lock held and any other asker of that
/// key blocks on that slot alone, then takes a clone of the same value.
struct MadeOnce<K, V> {
    slots: std::sync::Mutex<HashMap<K, Arc<std::sync::OnceLock<V>>>>,
}

impl<K, V> Default for MadeOnce<K, V> {
    fn default() -> Self {
        Self { slots: std::sync::Mutex::new(HashMap::new()) }
    }
}

impl<K: std::hash::Hash + Eq, V: Clone> MadeOnce<K, V> {
    /// The value of `key` and whether this ask made it.
    fn get_or_make(&self, key: K, make: impl FnOnce() -> V) -> (V, bool) {
        let slot = Arc::clone(self.slots.lock().unwrap_or_else(|e| e.into_inner()).entry(key).or_default());
        let mut made = false;
        let value = slot.get_or_init(|| {
            made = true;
            make()
        });
        (value.clone(), made)
    }
}

static TEXTURES_MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static TEXTURES_SHARED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The counters of [`StageTextures`], named as `render.scene` lists them:
/// stage textures the object load's readers made, and the asks that took
/// another reader's texture instead.
pub fn stage_texture_counters() -> impl Iterator<Item = (&'static str, u64)> {
    use std::sync::atomic::Ordering::Relaxed;
    [
        ("native_object_stage_texture_prepared", TEXTURES_MADE.load(Relaxed)),
        ("native_object_stage_texture_shared", TEXTURES_SHARED.load(Relaxed)),
    ]
    .into_iter()
}

/// The stage textures an object load's reader threads make once between
/// them, by stage image: [`LitModelInput::upload_textures`] makes each
/// (decode result biased for its signed channels, mips written) on the
/// reader that first reaches it, so the loader's upload takes a finished
/// view ([`LitProgramInput::uploaded`]) and does no per-image work.
#[derive(Default)]
pub struct StageTextures {
    table: MadeOnce<StageImage, wgpu::TextureView>,
}

impl LitProgramInput {
    /// Makes the texture of each stage image this program's upload would
    /// make itself (a 2D bitmap or lightmap stage the program samples
    /// from its own image), through `textures`, and drops the image.
    fn upload_textures(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, textures: &StageTextures) {
        use std::sync::atomic::Ordering::Relaxed;
        let p = &self.pass.program;
        for n in 0..4 {
            let sampled = p.dims[n].is_some()
                && !(self.pass.normalization[n] || self.pass.texaccum[n] || self.pass.view[n]
                    || self.pass.scene_copy[n] || self.pass.camera[n] || self.pass.weapon_screen[n]);
            if !sampled || self.layered[n].is_some() {
                continue;
            }
            let Some(key) = StageImage::of(p, n, self.source_map) else { continue };
            let Some(mut image) = self.images[n].take() else { continue };
            let signed = p.signed[n];
            let (view, made) = textures.table.get_or_make(key, || {
                bias_signed(&mut image, signed);
                texture(device, queue, &image, "native object program stage")
            });
            if made { TEXTURES_MADE.fetch_add(1, Relaxed) } else { TEXTURES_SHARED.fetch_add(1, Relaxed) };
            self.uploaded[n] = Some(view);
        }
    }
}

impl LitModelInput {
    /// Makes this model's stage textures on the calling thread
    /// ([`LitProgramInput::upload_textures`]). A model whose draw
    /// references are invalid is left for the upload to refuse.
    pub fn upload_textures(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, textures: &StageTextures) {
        if !self.valid_draw_references() {
            return;
        }
        for program in &mut self.programs {
            program.upload_textures(device, queue, textures);
        }
    }
}

/// The most images a stage with an animated frame preloads.
pub const MAX_FRAME_IMAGES: u32 = 256;

/// Every image of stage `k` (bitmap `bitmap`) of `compiled` when an
/// animated frame reaches it ([`crate::layer_pass::PassAnimation::frame_counts`]),
/// for the draw to pick from (`0x0001b0a0` binds the frame's image of the
/// bitmap); empty when none does.
fn frame_images(compiled: &ObjectPass, k: usize, bitmap: map::TagId, image: &mut dyn StageSource) -> Result<Vec<Image>, String> {
    let Some(count) = compiled.animation.as_ref().and_then(|a| a.frame_counts()[k]) else {
        return Ok(Vec::new());
    };
    if count == 0 {
        return Err(format!("stage {k}'s animated frame wraps a slot with no instance bitmap"));
    }
    if count > MAX_FRAME_IMAGES {
        return Err(format!("stage {k}'s animated frame wraps {count} images, above {MAX_FRAME_IMAGES}"));
    }
    (0..count)
        .map(|i| image.image(k, bitmap, i).ok_or_else(|| format!("stage {k}'s image {i} of its animated frame does not decode")))
        .collect()
}

/// Every image of the cube or volume stage `k` (bitmap `bitmap`) of
/// `compiled` when an animated frame reaches it, whole, for the draw to
/// pick from as [`frame_images`] does for a 2D stage; empty when none
/// does. Each image must have the shape the program samples.
fn layered_frame_images(
    compiled: &ObjectPass,
    k: usize,
    bitmap: map::TagId,
    image: &mut dyn StageSource,
) -> Result<Vec<crate::light_gpu::LayeredImage>, String> {
    let Some(count) = compiled.animation.as_ref().and_then(|a| a.frame_counts()[k]) else {
        return Ok(Vec::new());
    };
    if count == 0 {
        return Err(format!("stage {k}'s animated frame wraps a slot with no instance bitmap"));
    }
    if count > MAX_FRAME_IMAGES {
        return Err(format!("stage {k}'s animated frame wraps {count} images, above {MAX_FRAME_IMAGES}"));
    }
    let want = compiled.program.dims[k];
    (0..count)
        .map(|i| {
            let dim = image
                .dimension(bitmap, i)
                .map_err(|why| format!("stage {k}'s image {i} of its animated frame: {why}"))?;
            if Some(dim) != want {
                return Err(format!("stage {k}'s image {i} of its animated frame is {dim:?}, the stage samples {want:?}"));
            }
            image.layered(bitmap, i).ok_or_else(|| format!("stage {k}'s image {i} of its animated frame does not decode"))
        })
        .collect()
}

/// A stage's bitmap that does not decode, and why when the source says.
fn not_decoded(k: usize, bitmap: map::TagId, i: u32, image: &mut dyn StageSource) -> String {
    match image.refusal(bitmap, i) {
        Some(why) => format!("stage {k}'s bitmap does not decode ({why})"),
        None => format!("stage {k}'s bitmap does not decode"),
    }
}

/// Stage `k`'s image (image `i` of `bitmap`) for `compiled`, as its
/// program samples it: a cube or a volume whole into `layered`, a 2D
/// image into `images`; every image an animated frame reaches into
/// `frames` (2D) or `layered_frames` (cube, volume).
#[allow(clippy::too_many_arguments)]
fn bitmap_stage(
    compiled: &ObjectPass,
    k: usize,
    bitmap: map::TagId,
    i: u32,
    image: &mut dyn StageSource,
    images: &mut [Option<Image>; 4],
    layered: &mut [Option<crate::light_gpu::LayeredImage>; 4],
    frames: &mut [Vec<Image>; 4],
    layered_frames: &mut [Vec<crate::light_gpu::LayeredImage>; 4],
) -> Result<(), String> {
    if compiled.program.dims[k] != Some(shaders::psh::TextureDim::D2) {
        layered[k] = Some(image.layered(bitmap, i).ok_or_else(|| not_decoded(k, bitmap, i, image))?);
        layered_frames[k] = layered_frame_images(compiled, k, bitmap, image)?;
        return Ok(());
    }
    images[k] = Some(image.image(k, bitmap, i).ok_or_else(|| not_decoded(k, bitmap, i, image))?);
    frames[k] = frame_images(compiled, k, bitmap, image)?;
    Ok(())
}

/// One lit part of a model: its mode section and its index among the
/// section's parts (what a render record's key names, `objects::ItemKey`),
/// the section's decompression, the material's shader values, the index
/// range in its buffers, and per implementation index the program and
/// buffer it draws with.
#[derive(Clone, Debug, PartialEq)]
pub struct LitPart {
    pub section: u16,
    pub part: u8,
    /// The shader level whose layer-3 pass its programs compile: an item
    /// draws the level its `+0x15` names. A level whose pass is the lower
    /// level's has no part of its own ([`part_at`]).
    pub level: u8,
    pub decompression: [Row; 3],
    /// Its material's shader tag datum (diagnostics).
    pub shader_tag: u32,
    pub shader: ShaderValues,
    pub indices: Range<u32>,
    pub implementations: [Option<(usize, usize)>; IMPLEMENTATIONS],
    /// The programs and buffers a structure-lit record draws with: the
    /// implementations whose programs read the vertex colour or the
    /// lighting vector, compiled over the streams its draw adds, gathered
    /// per draw ([`LitObjects::fill_structure_lit`]). Empty where
    /// [`Self::implementations`] served: the section's own streams supply
    /// every register the program reads.
    pub structure_lit: [Option<(usize, usize)>; IMPLEMENTATIONS],
    /// How many implementations its layer-3 pass declares. A pass with one
    /// draws it whatever implementation the record picks, as the world
    /// layers' passes do ([`LitLayerPass::count`]).
    pub declared: usize,
    /// Its subparts' index ranges in the same buffers, when the part has
    /// subparts a record can choose ([`LitSubparts`]).
    pub subparts: Option<SubpartRanges>,
    /// A strip part's indices decoded as a list, in the same buffers:
    /// what the emitter draws for a record without bit 9
    /// ([`LitSection::listed`]). `None` for a list part.
    pub listed: Option<Range<u32>>,
}

/// A lit part's subparts in its buffers: the section's index of the
/// first, and each subpart's index range, in order. Each range holds the
/// subpart's triangles decoded alone, as the emitter draws a chosen
/// subpart (`frame_scene::Subparts`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubpartRanges {
    pub first: u16,
    pub ranges: Vec<Range<u32>>,
    /// A strip part's subparts as a record without bit 9 draws a choice
    /// of them ([`ListedRanges`]); `None` for a list part.
    pub listed: Option<ListedRanges>,
}

/// A strip part's subparts in its buffers as the emitter's list draw
/// reads them (`0x0004db68`): `indices` the section's indices from the
/// subparts' lowest to their highest, verbatim, and per subpart its first
/// index and count within them ([`ListedSubparts`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListedRanges {
    pub indices: Range<u32>,
    pub spans: Vec<(u32, u32)>,
}

impl SubpartRanges {
    fn chooses(&self, chosen: &Subparts) -> Result<(), String> {
        if chosen.first != self.first || usize::from(chosen.count) != self.ranges.len() {
            return Err(format!(
                "the record chooses subparts {}+{}, the part's are {}+{}",
                chosen.first, chosen.count, self.first, self.ranges.len()
            ));
        }
        Ok(())
    }

    /// The index ranges a record without bit 9 draws for `chosen` on a
    /// strip part, as the emitter's list loop `0x0004db68` does: the
    /// chosen subparts in order, a run of index-contiguous ones (each
    /// starting where the last ended) one `TRIANGLELIST` draw of its
    /// indices verbatim, so its `n / 3` whole triangles; a run with none
    /// draws nothing. An error when `chosen` is not over these subparts or
    /// the part has no list of them.
    pub fn drawn_as_list(&self, chosen: &Subparts) -> Result<Vec<Range<u32>>, String> {
        self.chooses(chosen)?;
        let listed = self.listed.as_ref().ok_or("the part's subparts have no list natively")?;
        if listed.spans.len() != self.ranges.len() {
            return Err("the part's listed subparts are not its subparts".into());
        }
        let base = listed.indices.start;
        let mut out: Vec<Range<u32>> = Vec::new();
        let mut flush = |(start, end): (u32, u32)| {
            let whole = (end - start) / 3 * 3;
            if whole > 0 {
                out.push(base + start..base + start + whole);
            }
        };
        let mut run: Option<(u32, u32)> = None;
        for n in chosen.drawn() {
            let (start, count) = listed.spans[usize::from(n)];
            run = match run {
                Some((first, end)) if start == end => Some((first, end + count)),
                Some(done) => {
                    flush(done);
                    Some((start, start + count))
                }
                None => Some((start, start + count)),
            };
        }
        if let Some(done) = run {
            flush(done);
        }
        if out.iter().any(|r| r.end > listed.indices.end) {
            return Err("the part's listed subparts lie outside their indices".into());
        }
        Ok(out)
    }

    /// The index ranges `chosen` draws, ascending, adjacent ones joined
    /// (one packet each), empty ones left out; an error when `chosen` is
    /// not over these subparts.
    pub fn drawn(&self, chosen: &Subparts) -> Result<Vec<Range<u32>>, String> {
        self.chooses(chosen)?;
        let mut out: Vec<Range<u32>> = Vec::new();
        for n in chosen.drawn() {
            let r = self.ranges[usize::from(n)].clone();
            if r.is_empty() {
                continue;
            }
            match out.last_mut() {
                Some(last) if last.end == r.start => last.end = r.end,
                _ => out.push(r),
            }
        }
        Ok(out)
    }
}

/// The world layers besides 3 whose passes an object item draws natively
/// from the scene (docs/engine/frame-scene/frame-scene.md, slice 4): 1, 5, 7, 8, 20,
/// the overlay layer 2 (`layer_pass::OVERLAY_LAYER`, the scene's and the
/// first person's) and 17 (`layer_pass::BLOOM_LAYER`), and from the sorted list's handlers the camouflage's 18 and 19
/// and the hologram's 21 (docs/engine/native-render/world/native-water-fog.md), and the geometry
/// answer's 15 (docs/graphics/retire-d3d-r2.md, "R2's answer"). In layer 5 an item whose model has
/// a PRT block draws its pass's PRT variant ([`LitLayerPass::prt`]) with
/// the stream and constants the geometry draw adds
/// (`frame_scene::PrtStream`).
pub const OBJECT_LAYERS: [u8; 11] = [
    1,
    PRT_LAYER,
    7,
    8,
    20,
    crate::layer_pass::OVERLAY_LAYER,
    crate::layer_pass::BLOOM_LAYER,
    CAMO_LAYER,
    CAMO_MODULATE_LAYER,
    HOLOGRAM_LAYER,
    crate::layers_load::TRANSPARENT_LAYER,
];

/// The vertex shaders a material's object passes read, which the load
/// reads a program of per section classification: layer 3 at every shader
/// level (an item draws the level its `+0x15` names) and the world layers
/// [`OBJECT_LAYERS`], at every level too.
pub fn object_vertex_shaders(material: &tags_material::Material) -> impl Iterator<Item = map::TagId> + '_ {
    material
        .layers
        .iter()
        .filter(|l| l.layer == crate::look::LIGHTMAP_LAYER || OBJECT_LAYERS.iter().any(|&o| usize::from(o) == l.layer))
        .flat_map(|l| &l.passes)
        .flat_map(|p| &p.implementations)
        .filter_map(|i| i.vertex_shader)
}

/// Active camouflage, the layer the sorted handler `0x00041cc0` draws its
/// records' camouflage passes in (`scene_extract::layout::world_layers::sorted_site`).
pub const CAMO_LAYER: u8 = 18;

/// The camouflage's second layer, which the same handler draws after 18
/// into render target 3 while its modulate state holds.
pub const CAMO_MODULATE_LAYER: u8 = 19;

/// The hologram, the layer the sorted handler `0x000423c0` draws its
/// records in, every item with the shader its record names.
pub const HOLOGRAM_LAYER: u8 = 21;

/// The layers whose passes a shader the game puts on a record in place of
/// its part's material draws ([`LitModelInput::append`] with
/// [`override_sections`]): the sorted handlers'.
pub const OVERRIDE_LAYERS: [u8; 3] = [CAMO_LAYER, CAMO_MODULATE_LAYER, HOLOGRAM_LAYER];

/// The world layer whose geometry draw adds an object's PRT stream
/// (`scene_extract::layout::prt`).
pub const PRT_LAYER: u8 = 5;

/// Most bytes a PRT draw's stream is read from guest memory.
pub const MAX_PRT_BYTES: usize = 16 << 20;

/// The PRT stream type the layer-5 variants compile for (10 bytes a
/// vertex, `0x00024490`): a draw whose stream is of another type draws
/// only when its format feeds the same registers the same way
/// ([`LitObjects::fill_prt`]).
pub const PRT_STREAM: u8 = scene_extract::layout::prt::SHORT_STREAM;

/// What a layer-5 PRT variant was compiled with: the vertex program's
/// input semantics and the section's stream formats (to build the
/// declaration again for the stream type a draw finds), the registers the
/// PRT stream feeds (ascending), every register supplied and their
/// fetches, and the highest constant from `c[68]` the program reads
/// directly.
#[derive(Clone, Debug, PartialEq)]
pub struct PrtInput {
    pub semantics: Vec<u16>,
    pub streams: Vec<Vec<StreamElement>>,
    pub registers: Vec<u8>,
    pub provided: u16,
    pub fetch: [shaders::vsh::InputFetch; 16],
    pub last_constant: Option<u8>,
}

/// A PRT draw's stream as the hook gathered it ([`LitObjects::fill_prt`]):
/// the registers of [`PrtInput::registers`], per vertex each in a
/// [`SLOT`], in `formats`.
#[derive(Clone, Debug, PartialEq)]
pub struct PrtVertices {
    pub formats: Vec<Attribute>,
    pub vertices: Arc<Vec<[u8; SLOT]>>,
}

/// The highest constant from `c[68]` below the section's decompression
/// (`c[170]` on, which the draw sets itself) that `program` reads
/// directly. Reads relative to `a0.x` (the node rows) are not bounded
/// here.
fn prt_constant_read(program: &shaders::vsh::Program) -> Option<u8> {
    let below = crate::program::TEXCOORD_DECOMPRESSION - 2;
    program
        .instructions
        .iter()
        .flat_map(|i| i.sources())
        .filter_map(|src| match src.reg {
            shaders::vsh::SrcReg::Const { index, relative: false }
                if index >= frame_scene::PRT_FIRST_CONSTANT && usize::from(index) < below =>
            {
                Some(index)
            }
            _ => None,
        })
        .max()
}

/// One pass of a lit part's world layer: how many implementations the
/// pass has (with one, every item draws it; otherwise the item's,
/// `crate::layer_pass::passes_of`), per implementation the program and
/// buffer it draws with, and those that draw nothing, having no vertex
/// program (`0x00016610`; bit `n`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LitLayerPass {
    pub count: usize,
    pub implementations: [Option<(usize, usize)>; IMPLEMENTATIONS],
    pub empty: u8,
    /// Layer 5: per implementation the PRT variant's program and buffer
    /// (`compile_layer_sections` with the PRT stream), which an item
    /// carrying a `frame_scene::PrtStream` draws.
    pub prt: [Option<(usize, usize)>; IMPLEMENTATIONS],
    /// Per implementation why it did not compile (`implementations`
    /// without a program), for the plan to name.
    pub refused: [Option<String>; IMPLEMENTATIONS],
    /// Per implementation why its PRT variant did not compile.
    pub prt_refused: [Option<String>; IMPLEMENTATIONS],
}

/// A lit part's passes of one world layer other than 3
/// ([`OBJECT_LAYERS`]): what [`LitPart`] holds for layer 3, per pass in
/// the order the layer draws them.
#[derive(Clone, Debug, PartialEq)]
pub struct LitLayerPart {
    pub layer: u8,
    /// The shader level its passes are of (an item's `+0x15`).
    pub level: u8,
    pub section: u16,
    pub part: u8,
    pub decompression: [Row; 3],
    /// Its material's shader tag datum.
    pub shader_tag: u32,
    pub shader: ShaderValues,
    pub indices: Range<u32>,
    pub subparts: Option<SubpartRanges>,
    /// [`LitPart::listed`].
    pub listed: Option<Range<u32>>,
    pub passes: Vec<LitLayerPass>,
}

/// What a planned draw's pipeline is at the start of this frame
/// ([`LitObjects::frame_pipeline_states`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PipelineState {
    /// Compiled before this frame: the draw can be issued.
    Ready,
    /// Requested and still compiling (or compiled during this frame).
    Warming,
    /// Its compile failed, or its model or variant is not there: it never
    /// becomes ready.
    Failed(&'static str),
}

/// Why an object item of a world layer keeps its D3D draw at the plan
/// ([`LitObjects::plan_layer_item`], [`plan_layer_part`]): a named cause,
/// counted `layer_plan_<layer>_refused_<name>`, with what it says.
#[derive(Clone, Debug, PartialEq)]
pub enum LayerPlanRefusal {
    /// Extraction's cause (`frame_scene::LayerItem::refusal`).
    Extraction(frame_scene::LayerObjectRefusal),
    /// Not an object's item, its model not uploaded or its rows not in
    /// the scene.
    Model(&'static str),
    /// The item's material's passes of the layer did not compile for the
    /// model ([`LitModelInput::layer_refused`]: the first reason).
    NotCompiled(String),
    /// The model holds no part of the layer for the item's section and
    /// part, and no compile reason was kept.
    NoPart,
    /// The part's passes in the layer are of another shader.
    Shader,
    /// The part's passes in the layer are of other levels.
    Level,
    /// The item's pass is past the part's passes.
    Pass,
    /// The item's implementation of its pass draws nothing (no vertex
    /// program).
    PassEmpty,
    /// The pass has no native implementation for the item (with the PRT
    /// stream, or without); the string is why that implementation did not
    /// compile (empty when nothing was recorded).
    Implementation(String),
    /// The implementation's vertex program reads registers the item's
    /// streams do not supply, so the stream setup answers 0 and the draw
    /// returns before drawing (`0x0001c8c0` returns whether every wanted
    /// register was supplied; `0x0004d5a3`..`0x0004d5a5` jump to the
    /// epilogue on 0). Retail draws nothing for the item: it is not a gap.
    /// A layer-5 `prt` program over a model with no PRT block is one.
    InputsUnsupplied(String),
    /// A PRT stream outside layer 5, or one the program does not take.
    Prt(String),
    /// The auxiliary state toggle, whose values the view does not hold.
    AuxDepth,
    /// The structure's parameter block, whose upload the draw was not
    /// given.
    StructureParameters,
    /// The inputs' defaults do not read.
    Defaults,
    /// The record's chosen subparts do not map onto the part's.
    Ranges(String),
    /// The pass's program is missing.
    Program,
    /// An animated constant's block does not sample.
    Animation(String),
    /// A constant does not compute: the item's own, the structure
    /// parameters' or the material's `c[18]`.
    Constants(String),
    /// The draw's state does not resolve over the device's.
    State(String),
}

impl LayerPlanRefusal {
    /// The cause's name, as `render.scene` counts it.
    pub fn name(&self) -> &'static str {
        match self {
            LayerPlanRefusal::Extraction(why) => why.name(),
            LayerPlanRefusal::Model(_) => "object_plan_model",
            LayerPlanRefusal::NotCompiled(_) => "object_plan_not_compiled",
            LayerPlanRefusal::NoPart => "object_plan_no_part",
            LayerPlanRefusal::Shader => "object_plan_shader",
            LayerPlanRefusal::Level => "object_plan_level",
            LayerPlanRefusal::Pass => "object_plan_pass",
            LayerPlanRefusal::PassEmpty => "object_plan_pass_empty",
            LayerPlanRefusal::Implementation(_) => "object_plan_implementation",
            LayerPlanRefusal::InputsUnsupplied(_) => "object_plan_inputs_unsupplied",
            LayerPlanRefusal::Prt(_) => "object_plan_prt",
            LayerPlanRefusal::AuxDepth => "object_plan_aux_depth",
            LayerPlanRefusal::StructureParameters => "object_plan_structure_parameters",
            LayerPlanRefusal::Defaults => "object_plan_defaults",
            LayerPlanRefusal::Ranges(_) => "object_plan_ranges",
            LayerPlanRefusal::Program => "object_plan_program",
            LayerPlanRefusal::Animation(_) => "object_plan_animation",
            LayerPlanRefusal::Constants(_) => "object_plan_constants",
            LayerPlanRefusal::State(_) => "object_plan_state",
        }
    }
}

impl LayerPlanRefusal {
    /// For [`Self::NotCompiled`], which kind of compile error it keeps, as
    /// `render.scene` counts it besides [`Self::name`]
    /// (`layer_plan_<layer>_refused_object_plan_not_compiled_<kind>`):
    /// `constant` (a live read of a constant the pass does not set),
    /// `input` (a vertex register the streams do not supply), `object_function`
    /// (an animated property an object function drives), `wave` (an engine
    /// wave table), `cube` (a stage that needs a cube texture), or `other`.
    pub fn detail(&self) -> Option<&'static str> {
        let LayerPlanRefusal::NotCompiled(why) = self else { return None };
        Some(if why.contains("which the object pass does not set") {
            "object_plan_not_compiled_constant"
        } else if why.contains("registers we do not supply") {
            "object_plan_not_compiled_input"
        } else if why.contains("object_animation") {
            "object_plan_not_compiled_object_function"
        } else if why.contains("wave: Wave") {
            "object_plan_not_compiled_wave"
        } else if why.contains("needs a Cube texture") {
            "object_plan_not_compiled_cube"
        } else {
            "object_plan_not_compiled_other"
        })
    }
}

impl std::fmt::Display for LayerPlanRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LayerPlanRefusal::Extraction(why) => f.write_str(why.name()),
            LayerPlanRefusal::Model(why) => f.write_str(why),
            LayerPlanRefusal::NotCompiled(why) => write!(f, "its material's passes of the layer did not compile: {why}"),
            LayerPlanRefusal::NoPart => f.write_str("its part draws nothing native in the layer"),
            LayerPlanRefusal::Shader => f.write_str("its part's passes in the layer are of another shader"),
            LayerPlanRefusal::Level => f.write_str("its part's passes in the layer are of other levels"),
            LayerPlanRefusal::Pass => f.write_str("its pass is past the part's passes"),
            LayerPlanRefusal::PassEmpty => f.write_str("its implementation of its pass draws nothing"),
            LayerPlanRefusal::Implementation(why) if why.is_empty() => f.write_str("its pass has no native implementation for it"),
            LayerPlanRefusal::Implementation(why) => write!(f, "its pass has no native implementation for it: {why}"),
            LayerPlanRefusal::InputsUnsupplied(why) => write!(f, "retail's stream setup supplies too few registers, so its draw returns: {why}"),
            LayerPlanRefusal::Prt(why) | LayerPlanRefusal::Ranges(why) | LayerPlanRefusal::Animation(why)
            | LayerPlanRefusal::Constants(why) | LayerPlanRefusal::State(why) => f.write_str(why),
            LayerPlanRefusal::AuxDepth => f.write_str("the auxiliary state toggle, whose values its view does not hold"),
            LayerPlanRefusal::StructureParameters => f.write_str("the structure's parameter block, whose upload the draw was not given"),
            LayerPlanRefusal::Defaults => f.write_str("the inputs' defaults do not read"),
            LayerPlanRefusal::Program => f.write_str("its program is missing"),
        }
    }
}

/// A model's lit parts, ready to upload: programs and buffers indexed by
/// [`LitPart::implementations`] and [`LitLayerPass::implementations`].
#[derive(Default)]
pub struct LitModelInput {
    pub programs: Vec<LitProgramInput>,
    pub buffers: Vec<LitBufferInput>,
    pub parts: Vec<LitPart>,
    /// The parts' passes of the world layers [`OBJECT_LAYERS`].
    pub layers: Vec<LitLayerPart>,
    /// Why a material's passes of a world layer did not compile, by layer
    /// and the material's shader tag: the first reason, which the plan
    /// names for an item of it ([`LayerPlanRefusal::NotCompiled`]).
    pub layer_refused: HashMap<(u8, u32), String>,
}

impl LitModelInput {
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.layers.is_empty()
    }

    /// Offer sources in upload order. The prewarm deduplicates across
    /// the whole load, before allocating a copy of the shader source.
    pub fn prewarm(&self, device: &wgpu::Device, prewarm: &mut crate::shader_cache::Prewarm) {
        if !self.valid_draw_references() || prewarm.workers() == 0 {
            return;
        }
        for p in &self.programs {
            if let Some(source) = object_source(device, &p.pass, &p.pass.program.wgsl) {
                prewarm.submit(source);
            }
        }
    }

    fn valid_draw_references(&self) -> bool {
        let valid = |mut slots: &mut dyn Iterator<Item = (usize, usize)>,
                     indices: &Range<u32>,
                     subparts: Option<&SubpartRanges>,
                     listed: Option<&Range<u32>>| {
            // `&mut dyn Iterator` is itself a sized iterator; `all` needs one.
            Iterator::all(&mut slots, |(program, buffer)| {
                let Some(buffer) = self.buffers.get(buffer) else { return false };
                let fits = |range: &Range<u32>| range.start <= range.end && range.end as usize <= buffer.indices.len();
                program < self.programs.len() && fits(indices)
                    && subparts.is_none_or(|subparts| {
                        subparts.ranges.iter().all(fits) && subparts.listed.as_ref().is_none_or(|l| fits(&l.indices))
                    })
                    && listed.is_none_or(fits)
            })
        };
        self.parts.iter().all(|part| {
            valid(
                &mut part.implementations.iter().chain(&part.structure_lit).flatten().copied(),
                &part.indices,
                part.subparts.as_ref(),
                part.listed.as_ref(),
            )
        }) && self.layers.iter().all(|part| {
            valid(
                &mut part.passes.iter().flat_map(|p| p.implementations.iter().chain(&p.prt).flatten().copied()),
                &part.indices,
                part.subparts.as_ref(),
                part.listed.as_ref(),
            )
        })
    }

    /// A shader override can gather the same section as the base material,
    /// and a refused implementation may leave an unreferenced buffer.
    /// Keep one copy of each distinct, reachable upload.
    fn compact_buffers(&mut self) {
        let slots = self.parts.iter_mut().flat_map(|p| p.implementations.iter_mut().chain(&mut p.structure_lit));
        let layers = self.layers.iter_mut().flat_map(|p| &mut p.passes)
            .flat_map(|p| p.implementations.iter_mut().chain(&mut p.prt));
        let mut canonical = HashMap::new();
        let mut sources = Vec::new();
        let mut remap = vec![None; self.buffers.len()];
        for (_, index) in slots.chain(layers).flatten() {
            let from = *index;
            *index = *remap[from].get_or_insert_with(|| {
                *canonical.entry(&self.buffers[from]).or_insert_with(|| {
                    sources.push(from);
                    sources.len() - 1
                })
            });
        }
        drop(canonical);
        self.buffers = sources.into_iter().map(|i| std::mem::take(&mut self.buffers[i])).collect();
    }

    /// Whether a program samples the texture accumulation target
    /// ([`crate::object_program::TEXACCUM_TEXTURE`]): a pass drawing the
    /// model then needs the level bound ([`LitObjects::draws`]).
    pub fn samples_texaccum(&self) -> bool {
        self.programs.iter().any(|p| p.pass.texaccum.contains(&true))
    }

    /// Moves `other`'s world-layer parts (with the programs and buffers
    /// they draw with) into this model's, their program and buffer indices
    /// moved past this model's. `other`'s layer-3 parts are left out: a
    /// shader put on a record in place of its part's material
    /// ([`override_sections`]) is drawn only in the layers it names.
    pub fn append(&mut self, other: LitModelInput) {
        let programs = self.programs.len();
        let LitModelInput { programs: their_programs, buffers: their_buffers, layers, layer_refused, .. } = other;
        for (key, why) in layer_refused {
            self.layer_refused.entry(key).or_insert(why);
        }
        // A buffer this model already holds is not kept twice: an override
        // gathers the same sections as the base, and the copy is dropped
        // here rather than when the upload compacts them
        // ([`Self::compact_buffers`]).
        let mut buffer_at = Vec::with_capacity(their_buffers.len());
        for buffer in their_buffers {
            let at = match self.buffers.iter().position(|held| *held == buffer) {
                Some(at) => at,
                None => {
                    self.buffers.push(buffer);
                    self.buffers.len() - 1
                }
            };
            buffer_at.push(at);
        }
        let moved = |slot: &mut Option<(usize, usize)>| {
            if let Some((p, b)) = slot {
                *p += programs;
                *b = buffer_at[*b];
            }
        };
        self.programs.extend(their_programs);
        for mut part in layers {
            for pass in &mut part.passes {
                pass.implementations.iter_mut().for_each(moved);
                pass.prt.iter_mut().for_each(moved);
            }
            self.layers.push(part);
        }
    }
}

/// The model-local material index [`override_sections`] gives every part.
pub const OVERRIDE_MATERIAL: u16 = u16::MAX;

/// `sections` with every drawn part's material [`OVERRIDE_MATERIAL`]: the
/// input to [`lit_model`] for a shader the game may put on any record of
/// the model in place of its part's material. The record producer
/// `0x0002cbf0` takes that shader as an argument (from the object render
/// at `0x001341d0`), and when it is not -1 stores it in the record's slot
/// of the table at `0x004c1228` (index byte at `0x004c0ed6 + record`, -1
/// for none; at most `0xc0` a frame, `[0x004c1528]`). The item build
/// `0x00044c90` hands it to `0x00041040`, which draws the item with it
/// instead of the part's own: always for the hologram's handler (its
/// last argument 1), and for the camouflage handler's records with `+0`
/// bit 15. Built with the materials map `{OVERRIDE_MATERIAL: shader}`,
/// its layer-3 compile refuses (the shader has no layer 3), and its
/// [`OVERRIDE_LAYERS`] passes compile over every part; the result goes
/// into the model's with [`LitModelInput::append`].
pub fn override_sections<'a>(sections: &[LitSection<'a>]) -> Vec<LitSection<'a>> {
    sections
        .iter()
        .map(|s| LitSection {
            index: s.index,
            geometry: s.geometry,
            influences: s.influences,
            decompression: s.decompression,
            streams: s.streams.clone(),
            vertex_count: s.vertex_count,
            parts: s.parts.iter().map(|(k, _, t)| (*k, OVERRIDE_MATERIAL, t.clone())).collect(),
            subparts: s.subparts.clone(),
            listed: s.listed.clone(),
        })
        .collect()
}

struct LitBuffer {
    layout_id: usize,
    /// The section's vertices the buffer holds (a PRT stream gathers as
    /// many, [`LitObjects::fill_prt`]).
    vertex_count: usize,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    registers: Vec<u8>,
    formats: Vec<Attribute>,
    /// The gathered PRT or structure-lit streams drawn with this buffer
    /// lately, on the GPU ([`HeldStreams`]).
    streams: HeldStreams,
}

/// The streams a buffer's PRT or structure-lit draws gathered
/// ([`LitObjects::fill_prt`], [`LitObjects::fill_structure_lit`]), kept
/// on the GPU between frames. The hook gathers a draw's stream every
/// frame, but its bytes are the section's own and repeat: a stream equal
/// byte for byte to one held draws from that one's buffer instead of
/// being staged in the submission's uploads again. A held buffer is never
/// written again; a new stream gets a buffer of its own, written ahead of
/// the submission, and the least recently drawn of [`HELD_STREAMS`] goes.
#[derive(Default)]
struct HeldStreams(Vec<(Arc<Vec<[u8; SLOT]>>, wgpu::Buffer, mem_watch::Gauge)>);

/// Streams held per buffer: a section drawn with two streams (two
/// placements' structure-lit colours) keeps both.
const HELD_STREAMS: usize = 2;

static HELD_STREAM_BYTES: mem_watch::Counter = mem_watch::Counter::new("native.object_held_stream_bytes");

impl HeldStreams {
    /// The buffer holding `vertices` (non-empty), written through
    /// `uploads` ahead of its submission when it is new.
    fn buffer(
        &mut self, device: &wgpu::Device, queue: &wgpu::Queue, uploads: &gfx::ring::SubmissionUploads,
        vertices: &Arc<Vec<[u8; SLOT]>>,
    ) -> wgpu::Buffer {
        if let Some(at) = self.0.iter().position(|(held, ..)| Arc::ptr_eq(held, vertices) || held == vertices) {
            let entry = self.0.remove(at);
            let buffer = entry.1.clone();
            self.0.push(entry);
            return buffer;
        }
        let bytes: &[u8] = bytemuck::cast_slice(vertices.as_slice());
        let buffer = gfx::churn::create_buffer(device, &wgpu::BufferDescriptor {
            label: Some("native object held stream"),
            size: bytes.len() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        uploads.write_front(device, queue, &buffer, 0, bytes);
        if self.0.len() == HELD_STREAMS {
            self.0.remove(0);
        }
        self.0.push((Arc::clone(vertices), buffer.clone(), HELD_STREAM_BYTES.track(bytes.len() as u64)));
        buffer
    }
}

type InheritedState = std::sync::Mutex<Option<(bool, EntryStates, DrawState)>>;

/// Attachment formats, buffer layout, state, the PRT stream's formats,
/// whether the draw tests the stipple, whether it draws both eyes in one
/// multiview pass (`crate::program::multiview_scope`), and whether it fades
/// by elevation (a sky's painted cloud layer, [`PlannedDraw::sky_fade`]).
type PipelineSlot = (wgpu::TextureFormat, wgpu::TextureFormat, usize, DrawState, Vec<Attribute>, bool, bool, bool, bool);

struct LitProgram {
    /// A program that marks its reflections binds the march's group
    /// ([`crate::frame_graph::reflections::bound`]): this is what it binds
    /// where no stage supplies one.
    march: Option<wgpu::BindGroup>,
    /// A program compiled with `PixelOptions::sun_receive` binds the sun's
    /// block, cascades and sampler at `SUN_RECEIVE_GROUP`
    /// ([`Shared::sun_group`]).
    /// With the cascade generation it was made at ([`crate::sun_world::Keyed`]).
    sun: Option<(u64, wgpu::BindGroup)>,
    source_map: Option<&'static str>,
    /// `pass.program.wgsl` is emptied once the module exists: this is the
    /// set's one copy of the source, for the stipple variant
    /// ([`LitObjects::pipeline`]).
    wgsl: Arc<str>,
    pass: ObjectPass,
    compiler: crate::pipelines::Pipelines,
    /// The module has the `vs_stereo` entry
    /// (`crate::stereo::single_pass::program_source`): the draw can take
    /// a multiview pipeline.
    stereo: bool,
    /// The stipple variant ([`crate::object_program::stipple_wgsl`]),
    /// compiled at a stippled draw's first request; `Some(None)` when it
    /// failed (the draw keeps its D3D call).
    stipple: Option<Option<crate::pipelines::Pipelines>>,
    /// The sky fade variant ([`crate::object_program::sky_fade_module`]),
    /// compiled at a fading draw's first request; `Some(None)` when it
    /// failed (the draw is left out, a gap logged once).
    sky_fade: Option<Option<crate::pipelines::Pipelines>>,
    /// The debug grey variant ([`crate::object_program::debug_grey_module`]),
    /// compiled at a grey draw's first request; `Some(None)` when it failed
    /// (the draw is refused).
    debug_grey: Option<Option<crate::pipelines::Pipelines>>,
    layout_entries: Vec<wgpu::BindGroupLayoutEntry>,
    textures_layout: wgpu::BindGroupLayout,
    /// The stages' views the program owns, and every stage's sampler.
    views: Vec<(usize, wgpu::TextureView)>,
    /// Each image's view of a stage an animated frame reaches
    /// ([`LitProgramInput::frames`]).
    frame_views: [Vec<wgpu::TextureView>; 4],
    /// Bind groups by the images the draws' frames chose, the most recent
    /// [`FRAME_GROUPS`].
    frame_groups: Vec<([Option<u32>; 4], Option<wgpu::BindGroup>)>,
    samplers: Vec<wgpu::Sampler>,
    /// The Texture Filtering clamp `samplers` were made under
    /// ([`object_samplers`]); a change of the row makes them again at the
    /// next draw ([`LitProgram::refilter`]).
    filtering: Option<u16>,
    /// Its stages' bind group, made once; `None` when a stage samples the
    /// texture accumulation target or the view's copy, whose group is
    /// cached by the live views it binds (the level's, the copy's) and the
    /// images its draws' animated frames chose ([`ACCUM_GROUPS`]).
    textures: Option<wgpu::BindGroup>,
    accum_groups: Vec<((EncodeViews, [Option<u32>; 4]), Option<wgpu::BindGroup>)>,
    /// Per attachment formats, buffer layout and state: the pipeline and
    /// the key its ordered packets describe themselves by.
    /// Keyed also by the PRT stream's formats (empty without one) and
    /// whether the draw tests the stipple.
    pipelines: HashMap<PipelineSlot, (PipelineKey, Arc<PendingPipeline>)>,
    inherited: InheritedState,
    _count: mem_watch::Gauge,
}

/// Whether a module's pixel half receives the live sun's shadow
/// (`shaders::psh::PixelOptions::sun_receive`): it declares the block at
/// `SUN_RECEIVE_GROUP`.
fn receives_sun_shadow(wgsl: &str) -> bool {
    wgsl.contains("@group(3) @binding(0) var<uniform> xps_sun")
}

/// The PRT stream's vertex layout `draw` binds with `program`: `Some(None)`
/// for a draw without one, `None` for one not gathered yet or gathered
/// for other registers.
fn prt_layout(program: &LitProgram, draw: &PlannedDraw) -> Option<Option<(Vec<u8>, Vec<Attribute>)>> {
    match &draw.prt {
        None => Some(None),
        Some((_, None)) => None,
        Some((_, Some(v))) => {
            let input = program.pass.prt.as_ref()?;
            (input.registers.len() == v.formats.len()).then(|| Some((input.registers.clone(), v.formats.clone())))
        }
    }
}

/// The shader id the objects' packets carry (diagnostics only: their
/// pipelines are built here, never looked up by it).
const OBJECT_PROGRAM: ShaderId = ShaderId(u32::MAX);

/// The samplers of `program`'s four stages under the Texture Filtering
/// row's `clamp` (docs/engine/native-render/post/graphics-options.md,
/// "Texture Filtering"): a plain fetch ([`crate::program::MaterialProgram::plain_fetch`])
/// takes the raised descriptor, every other stage the guest's own.
fn object_samplers(
    shared: &mut Shared,
    device: &wgpu::Device,
    program: &crate::program::MaterialProgram,
    clamp: Option<u16>,
) -> Vec<wgpu::Sampler> {
    (0..4)
        .map(|n| {
            let states = program.samplers[n].as_ref();
            let raised = clamp
                .filter(|_| program.plain_fetch(n))
                .zip(states)
                .and_then(|(clamp, s)| crate::program::raised_sampler_descriptor(s, clamp));
            shared.sampler(device, raised.unwrap_or_else(|| sampler_descriptor(states)))
        })
        .collect()
}

impl LitProgram {
    /// Makes the samplers and the texture group again when the Texture
    /// Filtering row's clamp is not the one they were made under.
    fn refilter(&mut self, shared: &mut Shared, device: &wgpu::Device, clamp: Option<u16>) {
        if clamp == self.filtering {
            return;
        }
        self.filtering = clamp;
        self.samplers = object_samplers(shared, device, &self.pass.program, clamp);
        self.frame_groups.clear();
        self.accum_groups.clear();
        if self.textures.is_some() {
            self.textures = gfx::program::validated_resource(device, || {
                texture_group(device, &self.textures_layout, &self.views, &[], &self.samplers)
            });
        }
    }
}

/// The bind group of `views` (and `extra`, the texture accumulation
/// level's stages) with their samplers.
fn texture_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    views: &[(usize, wgpu::TextureView)],
    extra: &[(usize, &wgpu::TextureView)],
    samplers: &[wgpu::Sampler],
) -> wgpu::BindGroup {
    let mut entries = Vec::new();
    for (n, view) in views.iter().map(|(n, v)| (*n, v)).chain(extra.iter().copied()) {
        entries.push(wgpu::BindGroupEntry { binding: 2 * n as u32, resource: wgpu::BindingResource::TextureView(view) });
        entries.push(wgpu::BindGroupEntry { binding: 2 * n as u32 + 1, resource: wgpu::BindingResource::Sampler(&samplers[n]) });
    }
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("native object program textures"), layout, entries: &entries })
}

/// The frame bind groups a program keeps ([`LitProgram::frame_groups`]).
const FRAME_GROUPS: usize = 8;

/// The bind groups a program sampling an engine target keeps
/// ([`LitProgram::accum_groups`]): both target copies, each at as many
/// animated frames as [`FRAME_GROUPS`].
const ACCUM_GROUPS: usize = 2 * FRAME_GROUPS;

/// `views` with stage `n`'s view replaced by `frame_views[n][i]` where
/// `frames[n]` is `Some(i)`, or `None` when one is missing.
fn framed_views(
    views: &[(usize, wgpu::TextureView)],
    frame_views: &[Vec<wgpu::TextureView>; 4],
    frames: &[Option<u32>; 4],
) -> Option<Vec<(usize, wgpu::TextureView)>> {
    views
        .iter()
        .map(|(n, view)| match frames[*n] {
            Some(i) => frame_views[*n].get(i as usize).map(|v| (*n, v.clone())),
            None => Some((*n, view.clone())),
        })
        .collect()
}

/// The texture accumulation level an encode binds: its view and its size
/// in guest texels (the coordinates the programs give are texels of it).
/// `layers` is the same picture as a `D2Array` view, the one the stages
/// that peek it as a layered stage (the accumulation level's, the view's
/// copy and the scene copy's; [`crate::object_program::ObjectPass::texaccum`]) bind: the
/// level's own layer, or the two layers of a stereo run's, each eye's.
#[derive(Clone, Copy)]
pub struct Texaccum<'a> {
    pub view: &'a wgpu::TextureView,
    pub layers: &'a wgpu::TextureView,
    pub guest_size: (u32, u32),
}

/// The views a program's per-encode group binds: the texture
/// accumulation level's, the view copy's, the scene copy's, the texture
/// camera's and the weapon screen's, each when it samples one.
type EncodeViews = (
    Option<wgpu::TextureView>, Option<wgpu::TextureView>, Option<wgpu::TextureView>, Option<wgpu::TextureView>, Option<wgpu::TextureView>,
);

struct LitModel {
    programs: Vec<LitProgram>,
    buffers: Vec<LitBuffer>,
    parts: Vec<LitPart>,
    part_index: HashMap<(u16, u8, u8), usize>,
    layers: Vec<LitLayerPart>,
    /// Layer, level, section, part and shader datum to its index in `layers`: a
    /// part draws its own material's passes, and in the sorted handlers'
    /// layers those of a shader the game puts on its record instead
    /// ([`OVERRIDE_LAYERS`]). Keyed by layer, level, section, part and
    /// shader tag.
    layer_index: HashMap<(u8, u8, u16, u8, u32), usize>,
    /// [`LitModelInput::layer_refused`].
    layer_refused: HashMap<(u8, u32), String>,
    _geometry_bytes: mem_watch::Gauge,
}

/// Every model's lit parts on the GPU.
pub struct LitObjects {
    uniforms_layout: wgpu::BindGroupLayout,
    models: HashMap<u32, LitModel>,
    /// The vector normalization cube, as the lights load it (engine
    /// texture 1).
    normalization: Option<wgpu::TextureView>,
    /// What the set's programs share ([`Shared`]).
    shared: Shared,
    /// The scratch copies of the bound colour the view stages sample, one
    /// per target copy (reference, display; [`LitObjects::view_copy`]).
    view_copies: crate::snapshot_gpu::ColourCopies,
    /// The scene copies ([`LitObjects::scene_copy`]): the view snapshots.
    snapshots: crate::snapshot_gpu::Snapshots,
    /// Whether the next draws take the live sun's shadow: the view's block
    /// holds this view's rows ([`LitObjects::set_sun_live`]).
    sun_live: bool,
    /// The planned object lighting already includes the current sky.
    fitted_ambient: bool,
    /// Whether the next draws draw the world debug views' flat grey
    /// ([`LitObjects::set_debug_grey`]).
    debug_grey: bool,
    /// The weapon screen copy the draws that follow bind at their engine
    /// texture 27 stages ([`LitObjects::set_weapon_screen`]).
    weapon_screen: Option<wgpu::TextureView>,
}

/// The size of the scene copy: [`crate::snapshot_gpu::extent`].
pub use crate::snapshot_gpu::extent as scene_copy_extent;

/// The scene copy of one sorted-handler call: the view snapshot
/// ([`crate::snapshot_gpu`]).
pub use crate::snapshot_gpu::ViewSnapshot as SceneCopy;

/// A copy of the bound colour for the stages that sample the view's own
/// target ([`LitObjects::view_copy`]): record `from` into `to` (`extent`)
/// before the pass that samples `view` (`layers` its `D2Array` view).
pub use crate::snapshot_gpu::ColourCopy as ViewCopy;

/// A stage image's identity within one set: the stage it is bound at,
/// what it samples (a bitmap's image, or `None` for the objects' lightmap
/// stage) and the channels stored biased. A set's uploads come from one
/// map load, which decodes equal keys to equal pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct StageImage {
    source_map: Option<&'static str>,
    stage: usize,
    bitmap: Option<(map::TagId, u32)>,
    signed: [bool; 4],
}

impl StageImage {
    fn of(program: &crate::program::MaterialProgram, stage: usize, source_map: Option<&'static str>) -> Option<Self> {
        let bitmap = match program.stages[stage] {
            Stage::Bitmap { bitmap, image } => Some((bitmap, image)),
            Stage::Lightmap => None,
            _ => return None,
        };
        Some(Self { source_map, stage, bitmap, signed: program.signed[stage] })
    }
}

/// How many GPU resources a set made for its programs. Equal programs
/// share theirs, so uploading a model whose programs and stage images the
/// set already holds leaves these unchanged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Created {
    pub shader_modules: u64,
    pub layouts: u64,
    pub samplers: u64,
    pub textures: u64,
}

/// The GPU resources of one set's programs, made once per distinct input.
/// A map's object materials repeat a few generated shaders, stage layouts
/// and samplers across models and implementations, and their passes bind
/// the same bitmaps; the loader uploads every object definition in the tag
/// index, so one of each per program came to thousands of modules,
/// layouts, samplers and textures (docs/engine/native-render/objects/native-objects.md,
/// "Shared program resources").
#[derive(Default)]
struct Shared {
    layouts: HashMap<Vec<wgpu::BindGroupLayoutEntry>, wgpu::BindGroupLayout>,
    /// Per WGSL and stage layout: the module, its pipeline layout and its
    /// table of pipelines.
    shaders: HashMap<(Arc<str>, Vec<wgpu::BindGroupLayoutEntry>), crate::pipelines::Pipelines>,
    /// Each distinct module source once: the programs sharing a module
    /// hold this copy ([`LitProgram::wgsl`]), not a copy of the string each.
    wgsls: std::collections::HashSet<Arc<str>>,
    wgsl_bytes: Option<mem_watch::Gauge>,
    /// Few distinct, and the descriptor does not hash.
    samplers: Vec<(wgpu::SamplerDescriptor<'static>, wgpu::Sampler)>,
    images: HashMap<StageImage, wgpu::TextureView>,
    /// The sun's receive group ([`Shared::sun_layout`], [`Shared::sun_group`]).
    sun_layout: Option<wgpu::BindGroupLayout>,
    sun_group: crate::sun_world::Keyed<wgpu::BindGroup>,
    created: Created,
}

impl Shared {
    /// The one copy of `wgsl` the set keeps.
    fn intern_wgsl(&mut self, wgsl: &str) -> Arc<str> {
        static WGSL: mem_watch::Counter = mem_watch::Counter::new("native.object_program_wgsl_bytes");
        if let Some(shared) = self.wgsls.get(wgsl) {
            return Arc::clone(shared);
        }
        let shared: Arc<str> = Arc::from(wgsl);
        let gauge = self.wgsl_bytes.get_or_insert_with(|| WGSL.track(0));
        gauge.set(gauge.get() + shared.len() as u64);
        self.wgsls.insert(Arc::clone(&shared));
        shared
    }

    fn layout(&mut self, device: &wgpu::Device, entries: &[wgpu::BindGroupLayoutEntry]) -> wgpu::BindGroupLayout {
        if let Some(layout) = self.layouts.get(entries) {
            return layout.clone();
        }
        self.created.layouts += 1;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("native object program textures"),
            entries,
        });
        self.layouts.insert(entries.to_vec(), layout.clone());
        layout
    }

    /// The layout of the group a program that receives the sun's shadow
    /// binds ([`crate::sun_world::SunShared::receive_layout_entries`]).
    fn sun_layout(&mut self, device: &wgpu::Device) -> wgpu::BindGroupLayout {
        self.sun_layout
            .get_or_insert_with(|| {
                device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("native object program sun"),
                    entries: &crate::sun_world::SunShared::receive_layout_entries(),
                })
            })
            .clone()
    }

    /// The device's sun block, cascades and sampler as that layout's
    /// group: the buffer the world stage writes each view
    /// ([`crate::gpu::GpuWorld::sun_frame`]).
    fn sun_group(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> (u64, wgpu::BindGroup) {
        let sun = crate::sun_world::shared(device, queue);
        self.sun_group_of(device, &sun)
    }

    /// The group over `sun`'s cascades, made again when the cascade
    /// generation is not the one it was made at.
    fn sun_group_of(&mut self, device: &wgpu::Device, sun: &crate::sun_world::SunShared) -> (u64, wgpu::BindGroup) {
        let layout = self.sun_layout(device);
        let group = self.sun_group.get(sun.generation, || {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("native object program sun"),
                layout: &layout,
                entries: &sun.receive_entries(),
            })
        });
        (sun.generation, group.clone())
    }

    fn sampler(&mut self, device: &wgpu::Device, descriptor: wgpu::SamplerDescriptor<'static>) -> wgpu::Sampler {
        if let Some((_, sampler)) = self.samplers.iter().find(|(d, _)| *d == descriptor) {
            return sampler.clone();
        }
        self.created.samplers += 1;
        let sampler = device.create_sampler(&descriptor);
        self.samplers.push((descriptor, sampler.clone()));
        sampler
    }

    /// The shader for `wgsl` over the set's uniforms and `textures`, or
    /// `None` when the device refuses it (not kept: nothing else differs
    /// on a retry).
    fn shader(
        &mut self,
        device: &wgpu::Device,
        wgsl: &str,
        uniforms: &wgpu::BindGroupLayout,
        textures: (&[wgpu::BindGroupLayoutEntry], &wgpu::BindGroupLayout),
    ) -> Option<crate::pipelines::Pipelines> {
        let key = (self.intern_wgsl(wgsl), textures.0.to_vec());
        if let Some(shader) = self.shaders.get(&key) {
            return Some(shader.clone());
        }
        self.created.shader_modules += 1;
        let module = crate::shader_cache::module(device, "native object program", wgsl)?;
        // A program that marks its reflections for the march binds its
        // group after the textures'.
        let march = wgsl.contains("xps_ssr_colour").then(|| crate::frame_graph::reflections::layout(device));
        // A program that receives the sun's shadow binds its group at 3,
        // with group 2 left empty where there is no march.
        let sun = receives_sun_shadow(wgsl).then(|| self.sun_layout(device));
        let mut groups = vec![Some(uniforms), Some(textures.1)];
        if march.is_some() || sun.is_some() {
            groups.push(march.as_ref());
        }
        if sun.is_some() {
            groups.push(sun.as_ref());
        }
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("native object program"),
            bind_group_layouts: &groups,
            immediate_size: 0,
        });
        let shader = ShaderProgram {
            module, layout, vs_entry: "vs_main".into(), fs_entry: "fs_main".into(),
        };
        let compiler = crate::pipelines::Pipelines::new(device, wgsl, shader, "native object program");
        self.shaders.insert(key, compiler.clone());
        Some(compiler)
    }

    /// The texture a reader made for stage `n` of `program`, or the one the
    /// set holds for an equal stage: equal keys decode to equal pixels, so
    /// the first kept stands for the rest.
    fn adopt(
        &mut self,
        program: &crate::program::MaterialProgram,
        n: usize,
        source_map: Option<&'static str>,
        view: wgpu::TextureView,
    ) -> wgpu::TextureView {
        let Some(key) = StageImage::of(program, n, source_map) else { return view };
        match self.images.entry(key) {
            std::collections::hash_map::Entry::Occupied(held) => held.get().clone(),
            std::collections::hash_map::Entry::Vacant(slot) => {
                self.created.textures += 1;
                slot.insert(view.clone());
                view
            }
        }
    }

    /// Stage `n`'s texture of `program` from `image`, or the one made
    /// from an equal stage before. A missing image gets a black texel of
    /// its own, never kept, so it cannot stand in for a later real one.
    fn image(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        program: &crate::program::MaterialProgram,
        n: usize,
        source_map: Option<&'static str>,
        image: Option<Image>,
    ) -> wgpu::TextureView {
        self.keyed_image(device, queue, program, n, StageImage::of(program, n, source_map), image)
    }

    /// Image `i` of stage `n`'s bitmap, for an animated frame
    /// ([`LitProgram::frame_views`]): kept as the stage's texture of that
    /// image would be.
    fn frame_image(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        program: &crate::program::MaterialProgram,
        n: usize,
        source_map: Option<&'static str>,
        i: u32,
        image: Image,
    ) -> wgpu::TextureView {
        let key = StageImage::of(program, n, source_map).map(|k| StageImage { bitmap: k.bitmap.map(|(b, _)| (b, i)), ..k });
        self.keyed_image(device, queue, program, n, key, Some(image))
    }

    fn keyed_image(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        program: &crate::program::MaterialProgram,
        n: usize,
        key: Option<StageImage>,
        image: Option<Image>,
    ) -> wgpu::TextureView {
        if let Some(view) = key.and_then(|k| self.images.get(&k)) {
            return view.clone();
        }
        let _timer = timeline::setup::Stage::ObjectUploadTextures.worker();
        let keep = image.is_some();
        let mut image = image.unwrap_or_else(|| Image::solid([0, 0, 0, 255]));
        bias_signed(&mut image, program.signed[n]);
        self.created.textures += 1;
        let view = texture(device, queue, &image, "native object program stage");
        if keep && let Some(key) = key {
            self.images.insert(key, view.clone());
        }
        view
    }

    /// Image `i` of stage `n`'s cube or volume bitmap, for an animated
    /// frame ([`LitProgram::frame_views`]): kept as the stage's texture of
    /// that image would be.
    #[allow(clippy::too_many_arguments)]
    fn layered_frame_image(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        program: &crate::program::MaterialProgram,
        n: usize,
        source_map: Option<&'static str>,
        i: u32,
        image: &crate::light_gpu::LayeredImage,
    ) -> wgpu::TextureView {
        let key = StageImage::of(program, n, source_map).map(|k| StageImage { bitmap: k.bitmap.map(|(b, _)| (b, i)), ..k });
        self.keyed_layered(device, queue, program, n, key, image)
    }

    /// Stage `n`'s cube or volume texture of `program` from `image`, or the
    /// one made from an equal stage before, its signed channels biased as
    /// the structure layers bias theirs ([`crate::program::layered_stage_texture`]).
    fn layered_image(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        program: &crate::program::MaterialProgram,
        n: usize,
        source_map: Option<&'static str>,
        image: &crate::light_gpu::LayeredImage,
    ) -> wgpu::TextureView {
        let key = StageImage::of(program, n, source_map);
        self.keyed_layered(device, queue, program, n, key, image)
    }

    fn keyed_layered(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        program: &crate::program::MaterialProgram,
        n: usize,
        key: Option<StageImage>,
        image: &crate::light_gpu::LayeredImage,
    ) -> wgpu::TextureView {
        if let Some(view) = key.and_then(|k| self.images.get(&k)) {
            return view.clone();
        }
        let _timer = timeline::setup::Stage::ObjectUploadTextures.worker();
        self.created.textures += 1;
        let view = crate::program::layered_stage_texture(device, queue, image, program.signed[n], "native object program stage");
        if let Some(key) = key {
            self.images.insert(key, view.clone());
        }
        view
    }
}

/// The view a stage of shape `dim` binds: the bind layout's entry for
/// its texture.
fn view_dimension(dim: shaders::psh::TextureDim) -> wgpu::TextureViewDimension {
    match dim {
        shaders::psh::TextureDim::Cube => wgpu::TextureViewDimension::Cube,
        shaders::psh::TextureDim::D3 => wgpu::TextureViewDimension::D3,
        shaders::psh::TextureDim::D2 => wgpu::TextureViewDimension::D2,
    }
}

/// One accepted item's draw, resolved at the hook ([`LitObjects::plan`]):
/// the part and implementation its record picked, the program and buffer
/// they draw with, the part's indices, its vertex and pixel blocks with
/// every per-object constant in (the view's put in at the encode), the
/// state resolved field by field, and whether it samples the texture
/// accumulation level.
#[derive(Clone, Debug)]
pub struct PlannedDraw {
    /// Optional model-local grid to surface transition, from zero to one.
    pub formation: Option<f32>,
    /// Salted handle of the object whose record supplied this draw.
    pub instance: frame_scene::InstanceKey,
    /// The part's index in the model's lit set.
    pub part: usize,
    /// The item's model section and the part's index in it
    /// (`ItemKey::section`, `ItemKey::part`): what the scene and
    /// `render.object` name the part by.
    pub key: (u16, u8),
    pub implementation: usize,
    pub program: usize,
    pub buffer: usize,
    /// The part's whole index range.
    pub indices: Range<u32>,
    /// What the draw issues: the whole part, or the subparts its record
    /// chose ([`SubpartRanges::drawn`]; none when it chose none).
    pub ranges: Vec<Range<u32>>,
    /// A part whose record toggles the auxiliary state
    /// (`frame_scene::PartFlags::AUX_DEPTH`): the view's rows and clip it
    /// draws with in place of the device's ([`with_aux_depth`]).
    pub aux_depth: Option<AuxDepth>,
    /// Range in the sealed scene's palette. A draw planned from independent
    /// geometry keeps the rows already in its vertex block.
    scene_rows: Range<u32>,
    /// The auxiliary rows this walk draws with in place of `aux_depth`:
    /// a display frame's, re-based onto its blended camera
    /// ([`PlannedDraw::set_aux_depth`]); `None` draws `aux_depth`.
    aux_shown: Option<AuxDepth>,
    pub vertex: VertexUniforms,
    pub pixel: PixelUniforms,
    pub state: DrawState,
    pub texaccum: bool,
    /// Whether it samples the view's own target: drawn only with a copy
    /// of the bound colour ([`LitObjects::draws_with_view`]).
    pub view: bool,
    /// Whether it samples the scene copy: drawn only with the downsample
    /// of the bound colour a sorted handler's call made
    /// ([`LitObjects::scene_copy`]).
    pub scene_copy: bool,
    /// Whether it samples the texture camera's picture: drawn only with
    /// target `0x12` ([`LitObjects::draws_with_view`]).
    pub camera: bool,
    /// Whether it samples the weapon screen copy (engine texture 27):
    /// drawn only with target `0x10` set ([`LitObjects::set_weapon_screen`]).
    pub weapon_screen: bool,
    pub default_final: bool,
    /// A layer-5 PRT variant's draw: where its stream is in guest memory
    /// (`frame_scene::PrtStream`), and, once the hook has gathered it
    /// ([`LitObjects::fill_prt`]), its vertices.
    pub prt: Option<(frame_scene::PrtStream, Option<PrtVertices>)>,
    /// Per stage, the image its animated frame selects at the draw's clock
    /// ([`animated_blocks`]); `None` binds the compiled image.
    pub frames: [Option<u32>; 4],
    /// The device's polygon stipple rows when it is on (a faded record,
    /// `0x00013800`): drawn with the program's stipple variant
    /// ([`crate::object_program::stipple_wgsl`]); `None` without.
    pub stipple: Option<[u32; 32]>,
    /// A sky's painted cloud layer crossfading with the volumetric clouds
    /// (docs/engine/native-render/post/clouds.md, "The painted clouds"):
    /// the sines of the band's low and high elevations, drawn with the
    /// program's sky fade variant
    /// ([`crate::object_program::sky_fade_module`]), the view's rays put in
    /// at the encode ([`shaders::psh::sky_fade_rows`]); `None` without.
    pub sky_fade: Option<[f32; 2]>,
}

impl PlannedDraw {
    /// The draw as [`crate::object_tap`] records it before the encode: its
    /// state and ranges, outcome `dropped` until the encode makes its packets.
    /// With the pass's `depth` format, the depth write and compare are the
    /// pipeline's own ([`draw_depth_stencil`]), what the encode builds the
    /// draw with; without one (a draw held before any encode), the plan's.
    pub fn tapped(&self, pass: &str, target: (u32, u32), depth: Option<wgpu::TextureFormat>) -> crate::object_tap::DrawTap {
        let s = &self.state;
        let (depth_write, depth_compare) = match depth.map(|format| draw_depth_stencil(s, format)) {
            Some(d) => (d.depth_write_enabled.unwrap_or(false), d.depth_compare.unwrap_or(wgpu::CompareFunction::Always)),
            None => (s.depth_write, s.depth_compare),
        };
        crate::object_tap::DrawTap {
            pass: pass.to_owned(),
            target,
            part: self.part,
            key: Some(self.key),
            implementation: self.implementation,
            program: self.program,
            buffer: self.buffer,
            outcome: "dropped".to_owned(),
            reason: Some("the encode did not reach it".to_owned()),
            packets: 0,
            ranges: self.ranges.iter().map(|r| (r.start, r.end - r.start)).collect(),
            base_vertex: 0,
            part_indices: (self.indices.start, self.indices.end - self.indices.start),
            palette: (self.scene_rows.start, self.scene_rows.end - self.scene_rows.start),
            cull: format!("{:?}", s.primitive.cull_mode),
            front_face: format!("{:?}", s.primitive.front_face),
            depth_write,
            depth_compare: format!("{depth_compare:?}"),
            blend: format!("{:?}", s.blend),
            alpha_test: s.alpha_test.is_some(),
            pixel_argb: None,
            fitted_light: None,
            ambient_fill: None,
            color_writes: s.color_writes.bits(),
            stencil: s.stencil.enable,
            stipple: self.stipple.is_some(),
        }
    }

    /// Draw with the auxiliary rows of the scene being drawn: of `swaps`
    /// (the sealed scene's rows, then the drawn scene's), the drawn rows
    /// of the pair whose sealed rows the draw was planned with; its own
    /// with none. A display frame re-bases a view's rows onto its blended
    /// camera (`frame_scene::blend`), and the draw copied the view's at
    /// the plan.
    pub fn set_aux_depth(&mut self, swaps: &[(AuxDepth, AuxDepth)]) {
        self.aux_shown = self.aux_depth.and_then(|a| swaps.iter().find(|(sealed, _)| *sealed == a).map(|(_, drawn)| *drawn));
    }

    /// The auxiliary rows the draw is drawn with ([`Self::set_aux_depth`]).
    pub fn drawn_aux_depth(&self) -> Option<&AuxDepth> {
        self.aux_shown.as_ref().or(self.aux_depth.as_ref())
    }

    /// Bind the pose of the scene being drawn, including the newest tick
    /// when a blend ends or the frame is captured again at 30 Hz.
    pub fn set_model_rows(&mut self, scene_rows: &[Row]) {
        let range = self.scene_rows.start as usize..self.scene_rows.end as usize;
        if !range.is_empty() {
            let rows = &scene_rows[range];
            let first = crate::program::MODEL_ROWS;
            self.vertex.constants[first..first + rows.len()].copy_from_slice(rows);
        }
    }
}

impl LitBufferInput {
    /// Vertex `v`'s register `k` (in `registers` order) as the vertex unit
    /// reads it (the CPU's decode, for tests).
    pub fn decoded(&self, v: usize, k: usize) -> [f32; 4] {
        self.formats[k].decode(&self.vertices[v * self.registers.len() + k])
    }
}

/// The vertex format and shader fetch a guest attribute is read with, as
/// the D3D path reads it with its default (GPU) fetch
/// (`gfx::repack::AttributeFetch::raw`, `gfx::guest_program`): the
/// guest bytes as they are, converted by the vertex unit. Converted on
/// the CPU instead, normalised shorts can round another way than the
/// GPU's conversion, and a depth-equal pass (the third pass of 03a's
/// rebar, over the depth its D3D pass wrote) fails where w differs in the
/// last bit, as the world's packed normals did.
pub fn vertex_fetch(a: Attribute) -> (wgpu::VertexFormat, shaders::vsh::InputFetch) {
    use shaders::vsh::InputFetch as I;
    use wgpu::VertexFormat as F;
    match a {
        Attribute::Float(1) => (F::Float32, I::Float),
        Attribute::Float(2) => (F::Float32x2, I::Float),
        Attribute::Float(3) => (F::Float32x3, I::Float),
        Attribute::Float(_) => (F::Float32x4, I::Float),
        Attribute::PByte(1) => (F::Unorm8, I::Float),
        Attribute::PByte(2) => (F::Unorm8x2, I::Float),
        Attribute::PByte(3) => (F::Unorm8x4, I::Xyz1),
        Attribute::PByte(_) => (F::Unorm8x4, I::Float),
        Attribute::Short(1) => (F::Sint16, I::Int),
        Attribute::Short(2) => (F::Sint16x2, I::Int),
        Attribute::Short(3) => (F::Sint16x4, I::IntXyz1),
        Attribute::Short(_) => (F::Sint16x4, I::Int),
        Attribute::NormShort(1) => (F::Snorm16, I::Float),
        Attribute::NormShort(2) => (F::Snorm16x2, I::Float),
        Attribute::NormShort(3) => (F::Snorm16x4, I::Xyz1),
        Attribute::NormShort(_) => (F::Snorm16x4, I::Float),
        Attribute::NormPacked3 => (F::Uint32, I::NormPacked3),
        Attribute::Colour => (F::Unorm8x4Bgra, I::Float),
    }
}

/// The shader fetch of each register `declaration` supplies
/// ([`vertex_fetch`]); the rest are floats.
pub fn input_fetch(declaration: &[Element]) -> [shaders::vsh::InputFetch; 16] {
    let mut out = [shaders::vsh::InputFetch::Float; 16];
    for e in declaration {
        if let Some(f) = out.get_mut(usize::from(e.register)) {
            *f = vertex_fetch(e.format).1;
        }
    }
    out
}

/// Match a live PRT attribute to the compiled register conversion. The
/// vertex buffer always has a full slot, so a native three-lane fetch
/// can supply W=1 even when the shader consumes all four lanes.
fn prt_padding(format: Attribute, expected: shaders::vsh::InputFetch) -> Result<&'static [u8], String> {
    use shaders::vsh::InputFetch as I;
    if vertex_fetch(format).1 == expected {
        return Ok(&[]);
    }
    match (format, expected) {
        (Attribute::PByte(3), I::Float) => Ok(&[u8::MAX]),
        (Attribute::NormShort(3), I::Float) => Ok(&[0xff, 0x7f]),
        (Attribute::Short(3), I::Int) => Ok(&[1, 0]),
        // The shader forces W to one, as does the narrower live format.
        (Attribute::Float(1..=3) | Attribute::PByte(1..=2) | Attribute::NormShort(1..=2), I::Xyz1)
        | (Attribute::Short(1..=2), I::IntXyz1) => Ok(&[]),
        _ => Err(format!("PRT attribute {format:?} cannot supply {expected:?}")),
    }
}

fn gather_prt(
    elements: &[Element], fetch: &[shaders::vsh::InputFetch; 16], bytes: &[u8], stride: usize, count: usize,
) -> Result<Vec<[u8; SLOT]>, String> {
    let mut vertices = gather(elements, &[Some(StreamData { bytes, stride })], count)?;
    for (column, element) in elements.iter().enumerate() {
        let padding = prt_padding(element.format, fetch[usize::from(element.register)])?;
        if !padding.is_empty() {
            let start = element.format.size();
            for slot in vertices.iter_mut().skip(column).step_by(elements.len()) {
                slot[start..start + padding.len()].copy_from_slice(padding);
            }
        }
    }
    Ok(vertices)
}

/// The vertex attributes of a buffer holding `registers` of `formats`,
/// each in a [`SLOT`].
pub fn attributes(registers: &[u8], formats: &[Attribute]) -> Vec<wgpu::VertexAttribute> {
    registers
        .iter()
        .zip(formats)
        .enumerate()
        .map(|(k, (&r, &f))| wgpu::VertexAttribute {
            format: vertex_fetch(f).0,
            offset: (SLOT * k) as u64,
            shader_location: u32::from(r),
        })
        .collect()
}

impl LitObjects {
    /// An empty draw set whose uniform bindings are compatible with models
    /// uploaded here. The loader keeps its private normalization cube.
    pub fn empty_with_layout(&self) -> Self {
        Self {
            uniforms_layout: self.uniforms_layout.clone(),
            models: HashMap::new(),
            normalization: None,
            shared: Shared::default(),
            view_copies: Default::default(),
            snapshots: Default::default(),
            sun_live: false,
            fitted_ambient: false,
            debug_grey: false,
            weapon_screen: None,
        }
    }

    /// Publish a completed upload into the draw set without creating GPU
    /// resources under the draw set's lock.
    pub fn move_model_into(&mut self, index: u32, target: &mut Self) -> bool {
        if self.uniforms_layout != target.uniforms_layout {
            return false;
        }
        let Some(model) = self.models.remove(&index) else { return false };
        target.models.insert(index, model);
        true
    }

    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            uniforms_layout: uniforms_layout(device),
            models: HashMap::new(),
            normalization: None,
            shared: Shared::default(),
            view_copies: Default::default(),
            snapshots: Default::default(),
            sun_live: false,
            fitted_ambient: false,
            debug_grey: false,
            weapon_screen: None,
        }
    }

    /// Whether the draws that follow draw the world debug views' flat grey
    /// ([`crate::debug_mode::objects_grey`]) in place of their programs'
    /// colour. The world's object passes set it before each run; it is
    /// false for any other caller (the UI's models draw as they are). A
    /// draw with auxiliary depth (the first person's) is left as it is
    /// whatever this says.
    pub fn set_debug_grey(&mut self, grey: bool) {
        self.debug_grey = grey;
    }

    fn draws_grey(&self, draw: &PlannedDraw) -> bool {
        self.debug_grey && draw.aux_depth.is_none()
    }

    /// Whether `draw` draws the grey variant: it is asked for
    /// ([`Self::draws_grey`]) and its program's variant compiled; one that
    /// did not keeps the program's own look.
    fn grey_ready(&self, model: u32, draw: &PlannedDraw) -> bool {
        self.draws_grey(draw)
            && self.models.get(&model).and_then(|m| m.programs.get(draw.program)).is_some_and(|p| matches!(p.debug_grey, Some(Some(_))))
    }

    /// Whether the draws that follow take the live sun's shadow
    /// (docs/engine/native-render/lighting/dynamic-lighting.md, slice 5): true in a game view
    /// whose world drew the sun's cascades and block
    /// ([`crate::gpu::GpuWorld::sun_frame`]) and in its opaque reflection
    /// replays, false outside Dynamic. A pass compiled with
    /// `PixelOptions::sun_receive` with the live sun off draws
    /// retail's colour: its share is zeroed per draw (`issued`).
    pub fn set_sun_live(&mut self, live: bool) {
        self.sun_live = live;
    }

    /// The weapon screen copy the draws that follow bind where they sample
    /// engine texture 27 ([`crate::object_program::WEAPON_SCREEN_TEXTURE`]):
    /// the frame graph's target `0x10` the first person's stages sample.
    /// A draw that samples it with none set is not drawn. Each stage that
    /// draws first-person passes sets it before its draws.
    pub fn set_weapon_screen(&mut self, view: Option<wgpu::TextureView>) {
        self.weapon_screen = view;
    }

    /// Use the planned sky fit for detail passes with an unwritten ambient
    /// weight. A second fit at draw time would repeat all the visibility rays.
    pub fn set_fitted_ambient(&mut self, fitted: bool) {
        self.fitted_ambient = fitted;
    }

    /// The GPU resources this set made for its programs so far.
    pub fn created(&self) -> Created {
        self.shared.created
    }

    /// Whether `color` (`size` texels) can be copied for the view stages:
    /// a single-sampled 2D texture of that size that allows copies from it,
    /// and in a stereo run (`program::drawing_multiview`) the two layers of
    /// the run's colour, whose copy is a two-layer one.
    pub fn can_copy_view(color: &wgpu::TextureView, size: (u32, u32)) -> bool {
        crate::snapshot_gpu::can_copy_layers(color, size, if crate::program::drawing_multiview() { 2 } else { 1 })
    }

    /// The copy of the bound colour `color` the view stages of this target
    /// copy sample: its scratch texture, kept per target copy and made
    /// again when the colour's extent or format changes, and the copy to
    /// record before the pass draws into the target. An attachment cannot
    /// be sampled as it is drawn into, so the stages read the target as
    /// the draws before the pass left it.
    pub fn view_copy(&mut self, device: &wgpu::Device, color: &wgpu::TextureView, copy: gfx::external::TargetCopy) -> ViewCopy {
        self.view_copies.take(device, color, copy)
    }

    /// The scene copy of one sorted-handler call: its scratch texture
    /// ([`scene_copy_extent`] of `guest` and the colour's own size), kept
    /// per target copy and made again when the extent or format changes,
    /// and the downsample to record ([`SceneCopy::record`]) before the
    /// handler's layers draw. Made once a call; every draw of its layers
    /// 18 and 21 binds it.
    pub fn scene_copy(
        &mut self, device: &wgpu::Device, color: &wgpu::TextureView, guest: (u32, u32), copy: gfx::external::TargetCopy,
    ) -> SceneCopy {
        self.snapshots.take(device, color, guest, copy)
    }

    /// The frame's structure target copy (`0x0003bea0`'s `0x000352e0`
    /// into the refraction target `0x16`): `color` downsampled into the
    /// target's own colour `to` ([`crate::snapshot_gpu::Snapshots::into_target`]),
    /// to record before the first draw that would make it.
    pub fn structure_copy(&self, color: &wgpu::TextureView, to: &wgpu::TextureView, format: wgpu::TextureFormat) -> SceneCopy {
        self.snapshots.into_target(color, to, format)
    }

    /// Uploads the normalization cube the programs' normalization stages
    /// sample, once.
    pub fn set_normalization(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, image: &StaticLightTexture) {
        if self.normalization.is_none() {
            self.normalization = Some(image.view(device, queue));
        }
    }

    /// Publish a model only when its geometry and every material program
    /// upload successfully. Failure keeps the previous entry, if present.
    /// The result belongs to this upload, even when the key was already used.
    pub fn add_model(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, index: u32, mut input: LitModelInput) -> bool {
        if !input.valid_draw_references() {
            return false;
        }
        input.compact_buffers();
        let mut layouts = HashMap::new();
        let buffers_timer = timeline::setup::Stage::ObjectUploadBuffers.worker();
        let buffers: Vec<_> = input
            .buffers
            .iter()
            .map(|b| LitBuffer {
                layout_id: {
                    let next = layouts.len();
                    *layouts.entry((b.registers.clone(), b.formats.clone())).or_insert(next)
                },
                vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("native object program vertices"),
                    contents: bytemuck::cast_slice(&b.vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                }),
                indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("native object program indices"),
                    contents: bytemuck::cast_slice(&b.indices),
                    usage: wgpu::BufferUsages::INDEX,
                }),
                vertex_count: if b.registers.is_empty() { 0 } else { b.vertices.len() / b.registers.len() },
                registers: b.registers.clone(),
                formats: b.formats.clone(),
                streams: HeldStreams::default(),
            })
            .collect();
        drop(buffers_timer);
        let Some(programs) = input.programs.into_iter().map(|p| self.program(device, queue, p)).collect::<Option<Vec<_>>>() else {
            return false;
        };
        let part_index = index_parts(&input.parts);
        let mut layer_index = HashMap::with_capacity(input.layers.len());
        for (i, p) in input.layers.iter().enumerate() {
            layer_index.entry((p.layer, p.level, p.section, p.part, p.shader_tag)).or_insert(i);
        }
        static GEOMETRY: mem_watch::Counter = mem_watch::Counter::new("native.object_geometry_buffer_bytes");
        let geometry_bytes = buffers.iter().map(|b| b.vertices.size() + b.indices.size()).sum();
        self.models.insert(index, LitModel {
            programs, buffers, parts: input.parts, part_index, layers: input.layers, layer_index,
            layer_refused: input.layer_refused,
            _geometry_bytes: GEOMETRY.track(geometry_bytes),
        });
        true
    }

    fn program(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, input: LitProgramInput) -> Option<LitProgram> {
        let LitProgramInput { source_map, mut pass, mut images, mut layered, frames, layered_frames, mut uploaded } = input;
        let p = &pass.program;
        let mut layout_entries = Vec::new();
        let mut views = Vec::new();
        let filtering = crate::options::texture_filtering_clamp();
        let samplers = object_samplers(&mut self.shared, device, p, filtering);
        for (n, d) in p.dims.iter().enumerate() {
            let Some(d) = d else {
                continue;
            };
            layout_entries.push(wgpu::BindGroupLayoutEntry {
                binding: 2 * n as u32,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    // The normalization cube, a cube or volume bitmap, or 2D;
                    // an array for a layered peek (the accumulation target,
                    // the scene copy).
                    view_dimension: crate::program::peek_dimension(&p.pixel_options, n, view_dimension(*d)),
                    multisampled: false,
                },
                count: None,
            });
            layout_entries.push(wgpu::BindGroupLayoutEntry {
                binding: 2 * n as u32 + 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            });
            if pass.normalization[n] {
                // Not biased, as the lights sample it.
                views.push((n, self.normalization.clone()?));
                continue;
            }
            if pass.texaccum[n] || pass.view[n] || pass.scene_copy[n] || pass.camera[n] || pass.weapon_screen[n] {
                // The pass's level or the view's copy, bound per encode.
                continue;
            }
            if let Some(view) = uploaded[n].take() {
                views.push((n, self.shared.adopt(p, n, source_map, view)));
                continue;
            }
            if let Some(image) = layered[n].take() {
                views.push((n, self.shared.layered_image(device, queue, p, n, source_map, &image)));
                continue;
            }
            // Checked at load: every sampled stage has its image.
            views.push((n, self.shared.image(device, queue, p, n, source_map, images[n].take())));
        }
        let mut frame_views: [Vec<wgpu::TextureView>; 4] = Default::default();
        for (n, list) in frames.into_iter().enumerate() {
            frame_views[n] = list
                .into_iter()
                .enumerate()
                .map(|(i, image)| self.shared.frame_image(device, queue, p, n, source_map, i as u32, image))
                .collect();
        }
        for (n, list) in layered_frames.into_iter().enumerate() {
            if list.is_empty() {
                continue;
            }
            frame_views[n] = list
                .iter()
                .enumerate()
                .map(|(i, image)| self.shared.layered_frame_image(device, queue, p, n, source_map, i as u32, image))
                .collect();
        }
        let textures_layout = self.shared.layout(device, &layout_entries);
        let modules_timer = timeline::setup::Stage::ObjectUploadModules.worker();
        let source = object_source(device, &pass, &p.wgsl)?;
        let stereo = p.stereo_entry.is_some() && crate::stereo::single_pass::multiview(device);
        let compiler = self.shared.shader(device, &source, &self.uniforms_layout, (&layout_entries, &textures_layout))?;
        drop(modules_timer);
        let wgsl = self.shared.intern_wgsl(&p.wgsl);
        let textures = if pass.texaccum.contains(&true) || pass.view.contains(&true) || pass.scene_copy.contains(&true) || pass.camera.contains(&true)
            || pass.weapon_screen.contains(&true)
        {
            None
        } else {
            Some(gfx::program::validated_resource(device, || {
                texture_group(device, &textures_layout, &views, &[], &samplers)
            })?)
        };
        // The module is made and the shared copy kept: a program per model,
        // material and pass would otherwise each own the whole source.
        let march = crate::frame_graph::reflections::marches(&pass.program).then(|| crate::frame_graph::reflections::no_march(device));
        let sun = receives_sun_shadow(&wgsl).then(|| self.shared.sun_group(device, queue));
        pass.program.wgsl = String::new();
        static PROGRAMS: mem_watch::Counter = mem_watch::Counter::new("native.object_programs");
        Some(LitProgram {
            _count: PROGRAMS.track(1),
            march, sun, source_map, wgsl, pass, compiler, stereo, stipple: None, sky_fade: None, debug_grey: None, layout_entries, textures_layout, views, frame_views, frame_groups: Vec::new(), samplers, filtering, textures,
            accum_groups: Vec::new(), pipelines: HashMap::new(), inherited: Default::default(),
        })
    }

    /// Each model's shader tag datums, over its layer-3 parts and its
    /// other layers' parts, ascending and each once, by model: what a live
    /// shader edit reloads (docs/apps/studio/realtime-edits.md, "The native
    /// refresh").
    pub fn model_shaders(&self) -> Vec<(u32, Vec<u32>)> {
        let mut out: Vec<(u32, Vec<u32>)> = self
            .models
            .iter()
            .map(|(&index, m)| {
                let local_layers = m.layers.iter().filter(|part| {
                    part.passes.iter().flat_map(|p| p.implementations.iter().flatten())
                        .next().is_none_or(|&(program, _)| m.programs[program].source_map.is_none())
                });
                let mut shaders: Vec<u32> =
                    m.parts.iter().map(|p| p.shader_tag).chain(local_layers.map(|p| p.shader_tag)).collect();
                shaders.sort_unstable();
                shaders.dedup();
                (index, shaders)
            })
            .collect();
        out.sort_unstable_by_key(|(index, _)| *index);
        out
    }

    /// Drop model `index`: its parts keep their D3D draws. A live edit
    /// whose model no longer uploads takes it out rather than draw the
    /// old geometry (docs/apps/studio/realtime-edits.md, "The native refresh").
    pub fn remove_model(&mut self, index: u32) -> bool {
        self.models.remove(&index).is_some()
    }

    /// Each stage texture made from image `image` of `bitmap`, once, with
    /// its stage and the channels stored biased there.
    fn image_textures(&self, bitmap: map::TagId, image: u32) -> Vec<(wgpu::Texture, usize, [bool; 4])> {
        let want = crate::look::Stage::Bitmap { bitmap, image };
        // `wgpu::Texture` hashes and compares by its id, not its interior state.
        #[allow(clippy::mutable_key_type)]
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        let mut models: Vec<_> = self.models.iter().collect();
        models.sort_by_key(|(k, _)| **k);
        for (_, m) in models {
            for program in m.programs.iter().filter(|p| p.source_map.is_none()) {
                let p = &program.pass.program;
                for (n, view) in &program.views {
                    // The normalization cube and cube or volume bitmaps are
                    // not rewritten: an edit's decode is 2D.
                    if program.pass.normalization[*n] || p.dims[*n] != Some(shaders::psh::TextureDim::D2) || p.stages.get(*n) != Some(&want) {
                        continue;
                    }
                    let t = view.texture().clone();
                    if seen.insert(t.clone()) {
                        out.push((t, *n, p.signed[*n]));
                    }
                }
                // An animated frame's images of the same bitmap.
                for (n, views) in program.frame_views.iter().enumerate() {
                    let same = matches!(p.stages.get(n), Some(crate::look::Stage::Bitmap { bitmap: b, .. }) if *b == bitmap);
                    let Some(view) = views.get(image as usize).filter(|_| same) else { continue };
                    let t = view.texture().clone();
                    if seen.insert(t.clone()) {
                        out.push((t, n, p.signed[n]));
                    }
                }
            }
        }
        out
    }

    /// The stages whose programs sample image `image` of `bitmap`,
    /// ascending, each once: what [`LitObjects::rewrite_image`] needs
    /// decoded.
    pub fn image_stages(&self, bitmap: map::TagId, image: u32) -> Vec<usize> {
        let mut stages: Vec<usize> = self.image_textures(bitmap, image).into_iter().map(|(_, n, _)| n).collect();
        stages.sort_unstable();
        stages.dedup();
        stages
    }

    /// Rewrite every stage texture made from image `image` of `bitmap` in
    /// place with `decoded` (by stage), biased for its signed channels as
    /// at upload. Every texture is checked before the first write; a size,
    /// level count or format change refuses them all
    /// (docs/apps/studio/realtime-edits.md, "The native refresh"). Returns how
    /// many textures were written.
    pub fn rewrite_image(
        &self,
        queue: &wgpu::Queue,
        bitmap: map::TagId,
        image: u32,
        decoded: &HashMap<usize, Image>,
    ) -> Result<usize, crate::gpu::ImageRefusal> {
        let mut writes = Vec::new();
        for (t, n, signed) in self.image_textures(bitmap, image) {
            let mut pixels = decoded.get(&n).ok_or(crate::gpu::ImageRefusal::NotDecoded)?.clone();
            bias_signed(&mut pixels, signed);
            crate::gpu::check_rewrite(&t, &pixels)?;
            writes.push((t, pixels));
        }
        for (t, pixels) in &writes {
            crate::gpu::rewrite_texture(queue, t, pixels)?;
        }
        Ok(writes.len())
    }

    /// Whether model `index` has lit parts.
    pub fn has(&self, index: u32) -> bool {
        self.models.contains_key(&index)
    }

    /// How many passes `part` of `section` in model `index` draws in
    /// world layer `layer` ([`OBJECT_LAYERS`]) at shader level `level`
    /// with `shader`: one layer item each (`frame_scene::LayerItem::pass`).
    /// `None` when the model holds none, which [`Self::plan_layer_item`]
    /// names.
    pub fn layer_pass_count(&self, index: u32, layer: u8, level: u8, section: u16, part: u8, shader: u32) -> Option<usize> {
        let m = self.models.get(&index)?;
        let at = *m.layer_index.get(&(layer, level, section, part, shader))?;
        m.layers.get(at).map(|p| p.passes.len())
    }

    /// Whether the uploaded model owns the exact geometry and material
    /// the accepted item requires. Dynamic targets and pipelines are
    /// validated separately when recording this draw.
    pub fn has_draw_assets(&self, model: u32, draw: &PlannedDraw) -> bool {
        self.models.get(&model).is_some_and(|m| {
            m.buffers.get(draw.buffer).is_some() && m.programs.get(draw.program).is_some()
        })
    }

    /// The draw of the item `key` (the part and implementation its record
    /// picked) of `frame` in model `index`, its record's node rows `rows`,
    /// over the render state the device held at the layer-3 call
    /// (`entry`): every per-object constant put in and every state field
    /// resolved ([`crate::object_state::resolve`]), only the view's own
    /// left for the encode ([`Self::draws`]: the view's constants and
    /// clip, and the texture accumulation level's size). An error says why
    /// the item keeps its D3D draw.
    pub fn plan(&self, index: u32, frame: &ObjectFrame, key: &ItemKey, rows: &[Row], entry: &EntryStates) -> Result<PlannedDraw, String> {
        self.plan_with_scene_state(index, frame, key, rows, entry, false)
    }

    /// [`Self::plan`] for a first-person item: the topology and subparts
    /// its record draws ([`ItemDraw::flags`], [`ItemDraw::subparts`]), as
    /// the scene's parts draw theirs ([`plan_item_part`]), an animated
    /// pass sampled at `time` (the render clock). A record toggling the
    /// auxiliary state draws with `aux`, what the toggle sets for the
    /// first person's view, and refuses without it. A record marking the
    /// stencil draws in mode 2 ([`marked`]). A record whose
    /// shader's prologue uploads the structure's parameter block
    /// (`frame_scene::PartFlags::STRUCTURE_PARAMETERS`) draws with
    /// `structure`, the upload, and refuses without it
    /// ([`with_structure_parameters`]).
    pub fn plan_item(
        &self, index: u32, frame: &ObjectFrame, item: &ItemDraw, entry: &EntryStates, time: Option<f64>,
        aux: Option<&AuxDepth>, structure: Option<&StructureParameters>,
    ) -> Result<PlannedDraw, String> {
        let structure = uploaded(item.flags, structure)?;
        let inputs = PartInputs { time, structure, ..item_inputs(frame, item, aux.is_some())? };
        let mut draw = self.plan_inputs(index, inputs, &item.key, &item.rows, entry, false)?;
        draw.aux_depth = toggled(item.flags, aux);
        marked(item.flags, &mut draw);
        Ok(draw)
    }

    pub fn plan_scene(&self, index: u32, frame: &ObjectFrame, key: &ItemKey, rows: &[Row], entry: &EntryStates) -> Result<PlannedDraw, String> {
        self.plan_with_scene_state(index, frame, key, rows, entry, true)
    }

    /// [`Self::plan_scene`] for a part of a view of the scene: the
    /// instance's lighting and defaults, the part's key and its rows, all
    /// as extraction copied them, an animated pass sampled at `time` (the
    /// render clock); a part whose shader's prologue uploads the
    /// structure's parameter block with `structure`, its view's
    /// ([`with_structure_parameters`]). `structure_lit`: the record is
    /// lit by the structure, so the item draws the implementation's
    /// structure-lit programs and the caller gathers their streams
    /// ([`Self::fill_structure_lit`]). `row20`: the material bank's
    /// register 2 at the draw, which a pass reading `c[20]` undeclared
    /// takes ([`Self::row20_after`] carries it from draw to draw).
    #[allow(clippy::too_many_arguments)]
    pub fn plan_part_of(
        &self, index: u32, scene: &FrameScene, instance: &Instance, part: &PartDraw, entry: &EntryStates,
        time: Option<f64>, structure: Option<&StructureParameters>, structure_lit: bool, row20: Option<[u32; 4]>,
    ) -> Result<PlannedDraw, String> {
        let structure = uploaded(part.flags, structure)?;
        let inputs = PartInputs {
            structure,
            structure_lit,
            instance: instance.key,
            lighting: instance.lighting.as_ref(),
            defaults: instance.defaults,
            subparts: part.subparts.as_ref(),
            strip: Some(part.flags.contains(PartFlags::STRIP)),
            time,
            row20,
            level: part.level,
        };
        let mut draw = self.plan_inputs(index, inputs, &part.key, scene.rows_of(part), entry, true)?;
        draw.scene_rows = part.rows.clone();
        Ok(draw)
    }

    fn plan_with_scene_state(
        &self, index: u32, frame: &ObjectFrame, key: &ItemKey, rows: &[Row], entry: &EntryStates,
        scene: bool,
    ) -> Result<PlannedDraw, String> {
        self.plan_inputs(index, PartInputs::of(frame), key, rows, entry, scene)
    }

    fn plan_inputs(
        &self, index: u32, inputs: PartInputs<'_>, key: &ItemKey, rows: &[Row], entry: &EntryStates, scene: bool,
    ) -> Result<PlannedDraw, String> {
        let m = self.models.get(&index).ok_or("its model is not uploaded")?;
        let part = part_at(&m.part_index, key.section, key.part, inputs.level);
        plan_indexed_part(&m.parts, part, &|program| m.programs.get(program).map(|p| (&p.pass, Some(&p.inherited))), inputs, key, rows, entry, scene)
    }

    /// The draws of an object item of world layer `layer` (one of
    /// [`OBJECT_LAYERS`]; `pass` its layer draw in `scene`, `item` the
    /// item) in model `index`: for the one pass of the layer the item
    /// names (`frame_scene::LayerItem::pass`) at its level (`level`), the
    /// implementation it draws for the item (its only
    /// one, or the item's), every per-object constant put in from the
    /// item's lighting, the draw's defaults and the item's rows, and its
    /// state resolved over the device at the layer call (`entry`,
    /// [`object_state::resolve_layer`]); a marked item's in stencil mode 2
    /// unless the layer draws with the stencil off; an item toggling the
    /// auxiliary state with the rows and clip its view holds
    /// (`frame_scene::View::aux_depth`, [`with_aux_depth`]). An error says
    /// why the item keeps its D3D draw: extraction's cause
    /// ([`LayerItem::refusal`]), a pass that draws nothing for it, the
    /// auxiliary state toggle when its view holds no values, a part or
    /// implementation that is not native, or an input or state that does
    /// not resolve.
    pub fn plan_layer_item(
        &self, index: u32, layer: u8, scene: &FrameScene, pass: &LayerPass, item: &LayerItem, entry: &ObjectLayerEntry,
    ) -> Result<Vec<PlannedDraw>, LayerPlanRefusal> {
        let rows = scene.rows.get(item.rows.start as usize..item.rows.end as usize)
            .ok_or(LayerPlanRefusal::Model("the item's rows are not in the scene"))?;
        let view = scene.view_of_pass(pass);
        let mut draws = self.plan_layer_record(index, layer, pass, item, rows, entry,
            view.and_then(|v| v.aux_depth.as_ref()), view.and_then(|v| v.structure_parameters.as_ref()), LayerState::GuestPrefix)?;
        // The display frame binds the item's blended pose
        // ([`PlannedDraw::set_model_rows`]), as its layer-3 part's.
        for draw in &mut draws {
            draw.scene_rows = item_scene_rows(item);
        }
        Ok(draws)
    }

    /// The material bank's register 2 after `draw`, planned for model
    /// `index`: a pass that declares `c[20]` leaves its written lanes
    /// there ([`MaterialConstant18::after`]), for the draws after it that
    /// read the row undeclared.
    pub fn row20_after(&self, index: u32, row20: Option<[u32; 4]>, draw: &PlannedDraw) -> Option<[u32; 4]> {
        let c = MaterialConstant18::new([0.0; 4], None, None).with_row20(row20);
        self.c18_after(index, c, std::slice::from_ref(draw)).row20()
    }

    /// The material `c[18]` row after `draws`, planned for model `index`:
    /// a pass that writes the row leaves it on the hardware and in the
    /// bank, which a later draw that inherits it reads
    /// ([`MaterialConstant18::after`]).
    pub fn c18_after(&self, index: u32, c18: MaterialConstant18, draws: &[PlannedDraw]) -> MaterialConstant18 {
        let Some(m) = self.models.get(&index) else { return c18 };
        draws.iter().fold(c18, |c18, d| match m.programs.get(d.program) {
            Some(p) => c18.after(&p.pass, &d.vertex),
            None => c18,
        })
    }

    /// Plan a producer-owned record before publishing its rows to the scene.
    #[allow(clippy::too_many_arguments)]
    pub fn plan_layer_record(
        &self, index: u32, layer: u8, pass: &LayerPass, item: &LayerItem, rows: &[Row], entry: &ObjectLayerEntry,
        aux: Option<&AuxDepth>, structure: Option<&StructureParameters>, state: LayerState,
    ) -> Result<Vec<PlannedDraw>, LayerPlanRefusal> {
        use LayerPlanRefusal as R;
        let LayerOwner::Object(instance) = item.owner else { return Err(R::Model("not an object's item")) };
        if let Some(why) = item.refusal {
            return Err(R::Extraction(why));
        }
        let m = self.models.get(&index).ok_or(R::Model("its model is not uploaded"))?;
        let at = m.layer_index.get(&(layer, item.level, item.key.section, item.key.part, item.key.shader)).copied();
        if at.is_none() {
            let same_part = |p: &&LitLayerPart| p.layer == layer && p.section == item.key.section && p.part == item.key.part;
            if m.layers.iter().filter(same_part).any(|p| p.level == item.level) {
                return Err(R::Shader);
            }
            // A level whose pass did not compile leaves the part with the
            // levels that did: name that cause, not the level.
            if let Some(why) = m.layer_refused.get(&(layer, item.key.shader)) {
                return Err(R::NotCompiled(format!("shader {:#010x}: {why}", item.key.shader)));
            }
            if m.layers.iter().any(|p| same_part(&p)) {
                return Err(R::Level);
            }
        }
        plan_layer_part_at_entry(
            &m.layers, at, &|program| m.programs.get(program).map(|p| &p.pass), instance, layer, rows, pass, item, &entry.states,
            Some(entry.c18), aux, structure, state,
        )
    }

    /// Gathers a layer-5 PRT draw's stream (planned with the item's
    /// `frame_scene::PrtStream`, [`plan_layer_part`]) from guest memory at
    /// the hook: the section's vertices from the stream's address, its
    /// stride apart (`read` the guest's bytes), through the declaration
    /// the stream setup builds for the stream's type (`formats`, read
    /// from guest memory). That declaration must supply the registers the
    /// PRT variant was compiled for, with a compatible shader input type
    /// and fourth component. A draw without a stream is left as it
    /// is.
    pub fn fill_prt(
        &self, index: u32, draw: &mut PlannedDraw, formats: &StreamFormats, read: &dyn Fn(u32, usize) -> Option<Vec<u8>>,
    ) -> Result<(), String> {
        let Some((stream, gathered)) = &mut draw.prt else { return Ok(()) };
        let model = self.models.get(&index).ok_or("its model is not uploaded")?;
        let input = model.programs.get(draw.program).and_then(|p| p.pass.prt.as_ref()).ok_or("its program has no PRT stream")?;
        let count = model.buffers.get(draw.buffer).ok_or("its buffer is missing")?.vertex_count;
        let mut all = input.streams.clone();
        all.push(formats.elements(stream.kind)?);
        let full = declaration(&input.semantics, &all);
        if registers(&full) != input.provided {
            return Err(format!("PRT stream type {:#x} feeds other registers than type {PRT_STREAM:#x}'s", stream.kind));
        }
        let prt: Vec<Element> = full
            .into_iter()
            .filter(|e| e.stream == input.streams.len())
            .map(|e| Element { stream: 0, ..e })
            .collect();
        if prt.iter().map(|e| e.register).ne(input.registers.iter().copied()) {
            return Err(format!("PRT stream type {:#x} feeds other registers than type {PRT_STREAM:#x}'s", stream.kind));
        }
        let stride = usize::from(stream.stride);
        let len = count.checked_mul(stride).filter(|&n| n <= MAX_PRT_BYTES).ok_or("its PRT stream is too large")?;
        let bytes = read(stream.data, len).filter(|b| b.len() == len).ok_or("its PRT stream does not read")?;
        let vertices = gather_prt(&prt, &input.fetch, &bytes, stride, count)?;
        *gathered = Some(PrtVertices { formats: prt.iter().map(|e| e.format).collect(), vertices: Arc::new(vertices) });
        Ok(())
    }

    /// Gathers the streams a structure-lit record's draw adds, for a draw
    /// planned with [`PartInputs::structure_lit`] whose program is the
    /// implementation's structure-lit one ([`LitPart::structure_lit`]):
    /// `streams` what the record's lightmap placement gives its section
    /// (`scene_extract::layout::structure_lit::streams`), `formats` the
    /// stream format table, `read` the guest's bytes. Each register the
    /// program reads from them is gathered from its stream as
    /// `0x0001c8c0` declares it: the lighting vector as type `0x30`, the
    /// colour as its own type, a `0x2f` stream's three bytes moved into
    /// the `D3DCOLOR` the program was compiled for (the vertex unit reads
    /// both as the same three bytes over 255 and an alpha of 1). The draw
    /// carries them as its gathered stream, which the encode binds beside
    /// the section's buffer. A draw whose program is the base one is left
    /// as it is; one whose program reads a stream the placement does not
    /// give is refused, as the game's stream setup fails for it and the
    /// draw skips the part (`0x0004d5a5`).
    pub fn fill_structure_lit(
        &self, index: u32, draw: &mut PlannedDraw, streams: scene_extract::layout::structure_lit::Streams,
        formats: &StreamFormats, read: &dyn Fn(u32, usize) -> Option<Vec<u8>>,
    ) -> Result<(), String> {
        let model = self.models.get(&index).ok_or("its model is not uploaded")?;
        let Some(input) = model.programs.get(draw.program).and_then(|p| p.pass.prt.as_ref()) else {
            return Ok(());
        };
        let count = model.buffers.get(draw.buffer).ok_or("its buffer is missing")?.vertex_count;
        let added = input.streams.len();
        let mut all = input.streams.clone();
        all.extend(structure_lit_streams(formats)?);
        let full = declaration(&input.semantics, &all);
        let extra: Vec<Element> = full.into_iter().filter(|e| e.stream >= added).collect();
        if extra.iter().map(|e| e.register).ne(input.registers.iter().copied()) {
            return Err("the structure-lit streams feed other registers than its program's".into());
        }
        let mut gathered: Vec<Vec<u8>> = Vec::with_capacity(2);
        for (n, (stream, name)) in [(streams.colour, "vertex colour"), (streams.lighting, "lighting vector")].into_iter().enumerate() {
            if !extra.iter().any(|e| e.stream == added + n) {
                gathered.push(Vec::new());
                continue;
            }
            let stream = stream.ok_or_else(|| format!("its program reads the {name}, which its lightmap placement does not give"))?;
            let stride = usize::from(stream.stride);
            let len = count.checked_mul(stride).filter(|&n| n <= MAX_PRT_BYTES).ok_or("its structure-lit stream is too large")?;
            let bytes = read(stream.data, len).filter(|b| b.len() == len).ok_or_else(|| format!("its {name} stream does not read"))?;
            let bytes = match (n, stream.kind, stride) {
                (0, COLOUR_STREAM, 4) | (1, LIGHTING_STREAM, 4) => bytes,
                // R, G, B in memory order into a `D3DCOLOR`'s B, G, R, A.
                (0, PACKED_COLOUR_STREAM, 3) => bytes.chunks_exact(3).flat_map(|b| [b[2], b[1], b[0], 0xff]).collect(),
                (_, kind, _) => return Err(format!("its {name} stream is type {kind:#x} with stride {stride}")),
            };
            gathered.push(bytes);
        }
        let mut data: Vec<Option<StreamData<'_>>> = vec![None; added];
        data.extend(gathered.iter().map(|b| (!b.is_empty()).then_some(StreamData { bytes: b, stride: 4 })));
        let vertices = gather(&extra, &data, count)?;
        draw.prt = Some((
            frame_scene::PrtStream { kind: LIGHTING_STREAM, stride: 4, data: 0, constants: Vec::new() },
            Some(PrtVertices { formats: extra.iter().map(|e| e.format).collect(), vertices: Arc::new(vertices) }),
        ));
        Ok(())
    }

    /// The vertices of the buffer a structure-lit draw of `key` at shader
    /// `level` in model `index` draws from: how many of each structure
    /// stream [`Self::fill_structure_lit`] gathers for it, so the frame
    /// step can take those bytes by value. `None` when the model or part is
    /// not uploaded or has no such implementation.
    pub fn structure_lit_vertices(&self, index: u32, key: &ItemKey, level: u8) -> Option<usize> {
        let m = self.models.get(&index)?;
        let p = m.parts.get(part_at(&m.part_index, key.section, key.part, level)?)?;
        let (_, buffer) = part_implementation(p, key.implementation, true).ok()?;
        Some(m.buffers.get(buffer)?.vertex_count)
    }

    pub fn planned_pass(&self, index: u32, draw: &PlannedDraw) -> Option<&ObjectPass> {
        Some(&self.models.get(&index)?.programs.get(draw.program)?.pass)
    }

    /// The blocks `d` (of model `index`) is issued with in `view`, and the
    /// texture accumulation level's size when it samples one: what
    /// [`Self::draws`] uploads. `None` when the model is gone or `d`
    /// samples the level and there is none.
    fn issued(
        &self, index: u32, d: &PlannedDraw, view: &ViewInputs, projection_factor: f32, texaccum: Option<Texaccum<'_>>,
        view_copy: Option<Texaccum<'_>>, scene_copy: Option<Texaccum<'_>>, camera: Option<Texaccum<'_>>,
    ) -> Option<(VertexUniforms, PixelUniforms)> {
        let pass = &self.models.get(&index)?.programs.get(d.program)?.pass;
        if (d.texaccum && texaccum.is_none()) || (d.view && view_copy.is_none()) || (d.scene_copy && scene_copy.is_none()) || (d.camera && camera.is_none())
            || (d.weapon_screen && self.weapon_screen.is_none())
        {
            return None;
        }
        let mut vertex = frame_vertex(&d.vertex, view);
        vertex.w_clamp = d.state.w_clamp;
        let mut pixel = frame_pixel(&d.pixel, view);
        if let Some(rows) = d.stipple {
            pixel.stipple = rows;
        }
        if let Some(band) = d.sky_fade {
            // The view's rays through its window (`c[0..4]` its clip rows,
            // `c[10..12]` its window) and the band, for `xps_sky_fade`.
            let c = &view.constants;
            let rows = c.get(..4).zip(c.get(10).zip(c.get(11))).and_then(|(clip, (scale, offset))| {
                shaders::psh::sky_fade_rows(clip, [scale[0], scale[1]], [offset[0], offset[1]], view.guest_size, view.size, band)
            });
            match rows {
                Some(rows) => pixel.bump_mat = rows,
                // Rows that do not invert: the band past the zenith, so the
                // layer draws whole.
                None => pixel.bump_mat = [[0.0, 0.0, 0.0, 2.0], [0.0, 0.0, 0.0, 3.0], [0.0, 0.0, 1.0, 0.0], [0.0; 4]],
            }
        }
        // The sun's block holds the view's rows: a draw under another
        // projection (the first person's aux depth) or in another view
        // takes no shadow.
        if !self.sun_live || d.aux_depth.is_some() {
            pixel.eye[3] = 0.0;
        }
        if self.fitted_ambient && d.aux_depth.is_none() && pass.program.pixel_options.fitted_ambient_weight {
            pixel.eye[3] = -pixel.eye[3].abs();
        }
        if let Some(aux) = d.drawn_aux_depth() {
            with_aux_depth(&mut vertex, &mut pixel, &aux_for_display(aux, view, projection_factor));
        }
        if let Some(t) = texaccum.filter(|_| d.texaccum) {
            texaccum_dimensions(&mut vertex, &pass.implementation, pass.texaccum, t.guest_size);
            texaccum_scale(&mut pixel, pass.texaccum, t.guest_size);
        }
        // The view's target is a linear render target as the level is:
        // its size where the resolver left 0 by 0, its coordinates texels.
        if let Some(t) = view_copy.filter(|_| d.view) {
            texaccum_dimensions(&mut vertex, &pass.implementation, pass.view, t.guest_size);
            texaccum_scale(&mut pixel, pass.view, t.guest_size);
        }
        // The scene copy's coordinates are texels of its guest size
        // (320 by 240), whatever the render scale makes of the texture.
        if let Some(t) = scene_copy.filter(|_| d.scene_copy) {
            texaccum_dimensions(&mut vertex, &pass.implementation, pass.scene_copy, t.guest_size);
            texaccum_scale(&mut pixel, pass.scene_copy, t.guest_size);
        }
        // The texture camera's target is a linear one as well: texels of
        // its guest size.
        if let Some(t) = camera.filter(|_| d.camera) {
            texaccum_dimensions(&mut vertex, &pass.implementation, pass.camera, t.guest_size);
            texaccum_scale(&mut pixel, pass.camera, t.guest_size);
        }
        Some((vertex, pixel))
    }

    /// The sections model `index`'s lit parts come from, each once
    /// (diagnostics).
    pub fn sections(&self, index: u32) -> Vec<u16> {
        let mut s: Vec<u16> = self.models.get(&index).map(|m| m.parts.iter().map(|p| p.section).collect()).unwrap_or_default();
        s.sort_unstable();
        s.dedup();
        s
    }

    /// Request each distinct variant before the guest surrenders a run. A
    /// change to the inherited state, target or vertex layout uses a new key.
    pub fn prewarm_draws(
        &mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat,
        draws: &[(u32, PlannedDraw)],
    ) -> bool {
        let mut ready = !draws.is_empty();
        for (model, draw) in draws {
            ready &= self.request_draw(device, color, depth, *model, draw)
                .is_some_and(|(pending, _)| pending.previous_frame().is_some_and(Option::is_some));
        }
        ready
    }

    /// Queue every requested variant. A completed compilation failure is
    /// distinct from a variant whose publication is still pending.
    pub fn frame_pipelines_ready(
        &mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat,
        draws: &[(u32, PlannedDraw)],
    ) -> Result<bool, &'static str> {
        let mut ready = true;
        for state in self.frame_pipeline_states(device, color, depth, draws) {
            match state {
                PipelineState::Ready => {}
                PipelineState::Warming => ready = false,
                PipelineState::Failed(why) => return Err(why),
            }
        }
        Ok(ready)
    }

    /// Each of `draws`' pipeline at the start of this frame, in order, every
    /// variant requested (queued once) whatever the others are: a caller
    /// holding a frame on one set asks for all its sets' variants at once,
    /// so they compile together rather than one set per queue round.
    pub fn frame_pipeline_states(
        &mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat,
        draws: &[(u32, PlannedDraw)],
    ) -> Vec<PipelineState> {
        draws.iter().map(|(model, draw)| match self.request_draw(device, color, depth, *model, draw) {
            None => PipelineState::Failed("model or shader variant unavailable"),
            Some((pipeline, _)) => match pipeline.previous_frame() {
                None => PipelineState::Warming,
                Some(None) => PipelineState::Failed("shader variant compilation failed"),
                Some(Some(_)) => PipelineState::Ready,
            },
        }).collect()
    }

    /// Each of `draws`' pipeline, built now: a variant not yet compiled is
    /// compiled on this thread (a variant a worker is on is waited for),
    /// so no draw is left warming. For what is part of a level and cannot
    /// wait a frame (the 3D sky's far models): the map's load calls it for
    /// the variants it plans, and a frame's plan finds them built.
    pub fn built_pipeline_states(
        &mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat,
        draws: &[(u32, PlannedDraw)],
    ) -> Vec<PipelineState> {
        draws.iter().map(|(model, draw)| match self.request_draw(device, color, depth, *model, draw) {
            None => PipelineState::Failed("model or shader variant unavailable"),
            Some((pipeline, _)) => match pipeline.get() {
                None => PipelineState::Failed("shader variant compilation failed"),
                Some(_) => PipelineState::Ready,
            },
        }).collect()
    }

    /// Bytes the models' vertex and index buffers hold on the GPU.
    pub fn geometry_bytes(&self) -> u64 {
        self.models.values().flat_map(|m| m.buffers.iter()).map(|b| b.vertices.size() + b.indices.size()).sum()
    }

    fn request_draw(
        &mut self, device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat,
        model: u32, draw: &PlannedDraw,
    ) -> Option<(&Arc<PendingPipeline>, bool)> {
        let wants_grey = self.draws_grey(draw);
        let model = self.models.get_mut(&model)?;
        let buffer = model.buffers.get(draw.buffer)?;
        let program = model.programs.get_mut(draw.program)?;
        let prt = prt_layout(program, draw)?;
        let multiview = crate::program::drawing_multiview();
        if multiview && !program.stereo {
            return None;
        }
        if wants_grey && program.debug_grey.is_none() {
            let compiled = match crate::object_program::debug_grey_module(&program.wgsl, &program.pass.program) {
                Ok(wgsl) => {
                    let stereo = program.pass.program.stereo_entry.as_deref();
                    let source = crate::stereo::single_pass::program_source(device, &wgsl, stereo);
                    let shader = self.shared.shader(device, &source, &self.uniforms_layout, (&program.layout_entries, &program.textures_layout));
                    if shader.is_none() {
                        logging::warn_once!(target: "native_objects", "an object program's debug grey variant does not compile; it keeps its own look in the debug views");
                    }
                    shader
                }
                Err(why) => {
                    logging::warn_once!(target: "native_objects", "an object program has no debug grey variant ({why}); it keeps its own look in the debug views");
                    None
                }
            };
            program.debug_grey = Some(compiled);
        }
        // A program with no grey variant keeps its look rather than leave
        // the run undrawn ([`Self::grey_ready`]).
        let grey = wants_grey && matches!(program.debug_grey, Some(Some(_)));
        let key = (
            color, depth, buffer.layout_id, draw.state.pipeline_state(), prt.as_ref().map(|(_, f)| f.clone()).unwrap_or_default(),
            draw.stipple.is_some(), multiview, draw.sky_fade.is_some(), grey,
        );
        if draw.stipple.is_some() && program.stipple.is_none() {
            let compiled = crate::object_program::stipple_module(&program.wgsl, &program.pass.program).ok().and_then(|wgsl| {
                let source = object_source(device, &program.pass, &wgsl)?;
                self.shared.shader(device, &source, &self.uniforms_layout, (&program.layout_entries, &program.textures_layout))
            });
            program.stipple = Some(compiled);
        }
        if draw.sky_fade.is_some() && program.sky_fade.is_none() {
            let compiled = match crate::object_program::sky_fade_module(&program.wgsl, &program.pass.program) {
                Ok(wgsl) => {
                    let stereo = program.pass.program.stereo_entry.as_deref();
                    let source = crate::stereo::single_pass::program_source(device, &wgsl, stereo);
                    self.shared.shader(device, &source, &self.uniforms_layout, (&program.layout_entries, &program.textures_layout))
                }
                Err(why) => {
                    logging::warn!(target: "native_objects", "a sky's painted cloud layer cannot fade by elevation: {why}; it draws nothing while the clouds crossfade");
                    None
                }
            };
            program.sky_fade = Some(compiled);
        }
        let (entry, resident) = match program.pipelines.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => (entry.into_mut(), true),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let mut vertex_buffers = vec![gfx::vertex::OwnedVertexBufferLayout {
                    stride: (SLOT * buffer.registers.len()) as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: attributes(&buffer.registers, &buffer.formats),
                }];
                if let Some((registers, formats)) = prt.filter(|(r, _)| !r.is_empty()) {
                    vertex_buffers.push(gfx::vertex::OwnedVertexBufferLayout {
                        stride: (SLOT * registers.len()) as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: attributes(&registers, &formats),
                    });
                }
                let descriptor = PipelineKey {
                    shader: OBJECT_PROGRAM,
                    vertex_buffers,
                    primitive: draw.state.primitive,
                    depth_stencil: Some(draw_depth_stencil(&draw.state, depth)),
                    color_target: wgpu::ColorTargetState {
                        format: color, blend: draw.state.blend, write_mask: draw.state.color_writes,
                    },
                    samples: 1,
                    multiview,
                };
                let compiler = if grey {
                    program.debug_grey.as_ref()?.as_ref()?
                } else if draw.sky_fade.is_some() {
                    program.sky_fade.as_ref()?.as_ref()?
                } else if draw.stipple.is_some() {
                    program.stipple.as_ref()?.as_ref()?
                } else {
                    &program.compiler
                };
                let pending = compiler.request(device, &descriptor);
                (entry.insert((descriptor, pending)), false)
            }
        };
        Some((&entry.1, resident))
    }

    /// Whether `draws` can be drawn for both eyes by one multiview pass
    /// (docs/engine/native-render/stereo-single-pass.md): every draw's
    /// program has its `vs_stereo` entry on this device, and no draw takes
    /// a per-eye input the eye block does not carry: the first person's
    /// auxiliary rows (`aux_depth`, the eye's own projection), the texture
    /// camera's picture, or a sky fade's rays (`sky_fade`, the eye's own
    /// window). The texture accumulation level, the view's copy and
    /// the scene copy are layered peeks ([`Texaccum::layers`]): the two layers
    /// of the run's copy, each eye's (a stage that makes no view copy, the
    /// objects', fails such a draw per eye as it does here).
    pub fn stereo_ready(&self, draws: &[(u32, PlannedDraw)]) -> bool {
        draws.iter().all(|(model, d)| {
            d.aux_depth.is_none()
                && !d.camera
                && !d.weapon_screen
                && d.sky_fade.is_none()
                && self.models.get(model).and_then(|m| m.programs.get(d.program)).is_some_and(|p| p.stereo)
        })
    }

    /// Ordered packets for `draws` (each with its model index, planned at
    /// the hook, [`Self::plan`]) on attachments of `color_format` and
    /// `depth_format`, `target_size` texels, the viewport the whole target
    /// as the programs expect. The backend appends them to the render pass
    /// already open on those attachments, as the D3D draws they replace
    /// would have been: no render pass, command buffer or bundle of their
    /// own. Pipelines and texture groups persist across frames; the only
    /// per-frame work is the constants' changed rows in the submission's
    /// resident uniform run. A draw sampling the texture accumulation
    /// target takes `texaccum`, its stages' coordinates in that level's
    /// guest texels. Refuses the whole run (the caller keeps every
    /// original) when any draw cannot be issued exactly.
    #[allow(clippy::too_many_arguments)]
    pub fn draws(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        uploads: &gfx::ring::SubmissionUploads,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        target_size: (u32, u32),
        view: &ViewInputs,
        projection_factor: f32,
        draws: &[(u32, PlannedDraw)],
        texaccum: Option<Texaccum<'_>>,
    ) -> Result<ExternalDraws, &'static str> {
        self.draws_with_view(
            device, queue, uploads, color_format, depth_format, target_size, view, projection_factor, draws, texaccum, None, None, None, None, None, false,
        )
    }

    /// [`Self::draws`] with `view_copy`, the copy of the bound colour a
    /// draw sampling the view's own target binds ([`Self::view_copy`]),
    /// its size the target's in guest pixels (the programs address it in
    /// texels, as the level), and `scene_copy`, the downsample a draw
    /// sampling engine texture 17 binds ([`Self::scene_copy`]), its guest
    /// size [`crate::object_program::SCENE_COPY_SIZE`]. Such a draw is
    /// refused without its copy. The object run supplies
    /// `atmosphere` for world fog or the scene or first-person sky scale.
    /// `live` samples a level-provided body light at issue time. It
    /// applies to lit opaque body draws in a view with sun cascades.
    #[allow(clippy::too_many_arguments)]
    pub fn draws_with_view(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        uploads: &gfx::ring::SubmissionUploads,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        target_size: (u32, u32),
        view: &ViewInputs,
        projection_factor: f32,
        draws: &[(u32, PlannedDraw)],
        texaccum: Option<Texaccum<'_>>,
        view_copy: Option<Texaccum<'_>>,
        scene_copy: Option<Texaccum<'_>>,
        camera: Option<Texaccum<'_>>,
        atmosphere: Option<crate::surface_fog::Atmosphere>,
        live: Option<&LiveLighting<'_>>,
        require_pipeline: bool,
    ) -> Result<ExternalDraws, &'static str> {
        let Some(armed) = crate::object_tap::armed() else {
            return self.draws_with_view_inner(device, queue, uploads, color_format, depth_format, target_size, view, projection_factor, draws, texaccum, view_copy, scene_copy, camera, atmosphere, live, require_pipeline, None);
        };
        // Keep the plan even if the pass fails. Only the issued uniforms
        // include the live light, which may replace the plan's colours.
        let label = crate::object_tap::pass_label();
        let mut records: Vec<_> = draws.iter().filter(|(_, d)| d.instance.0 == armed)
            .map(|(_, d)| d.tapped(&label, target_size, Some(depth_format))).collect();
        let made = self.draws_with_view_inner(device, queue, uploads, color_format, depth_format, target_size, view, projection_factor, draws, texaccum, view_copy, scene_copy, camera, atmosphere, live, require_pipeline, Some((armed, &mut records)));
        let start = crate::object_tap::len();
        for record in records {
            crate::object_tap::note(record);
        }
        match &made {
            Ok(_) => crate::object_tap::encoded_from(start),
            Err(why) => crate::object_tap::drop_from(start, why),
        }
        made
    }

    #[allow(clippy::too_many_arguments)]
    fn draws_with_view_inner(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        uploads: &gfx::ring::SubmissionUploads,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        target_size: (u32, u32),
        view: &ViewInputs,
        projection_factor: f32,
        draws: &[(u32, PlannedDraw)],
        texaccum: Option<Texaccum<'_>>,
        view_copy: Option<Texaccum<'_>>,
        scene_copy: Option<Texaccum<'_>>,
        camera: Option<Texaccum<'_>>,
        atmosphere: Option<crate::surface_fog::Atmosphere>,
        live: Option<&LiveLighting<'_>>,
        require_pipeline: bool,
        tap: Option<(u32, &mut [crate::object_tap::DrawTap])>,
    ) -> Result<ExternalDraws, &'static str> {
        if draws.is_empty() {
            return Err("no object draws");
        }
        // The weapon screen copy the caller set, held apart from `self`,
        // which the encode borrows.
        let weapon_screen = self.weapon_screen.clone();
        let mut issued: Vec<(&(u32, PlannedDraw), (VertexUniforms, PixelUniforms))> = Vec::with_capacity(draws.len());
        // Instances are planned part by part. Sample once per body run,
        // then update only the light inputs in the existing upload blocks.
        let mut last = None;
        for d in draws {
            let mut blocks = self.issued(d.0, &d.1, view, projection_factor, texaccum, view_copy, scene_copy, camera).ok_or("object draw inputs unavailable")?;
            if let Some(sample) = live {
                let draw = &d.1;
                let model = &self.models[&d.0];
                let pass = &model.programs[draw.program].pass;
                if self.sun_live && draw.aux_depth.is_none() && pass.program.pixel_options.sun_receive
                    && crate::object_program::reads_body_light(&pass.implementation)
                {
                    let part = &model.parts[draw.part];
                    if !part.structure_lit.contains(&Some((draw.program, draw.buffer))) {
                        if !matches!(&last, Some((key, _)) if *key == draw.instance) {
                            last = Some((draw.instance, sample(draw.instance)));
                        }
                        if let Some((_, Some(light))) = &last {
                            crate::object_program::bind_live_light(&pass.implementation, part.shader, light, &mut blocks.0, &mut blocks.1)
                                .map_err(|_| "object live light input unavailable")?;
                        }
                    }
                }
            }
            issued.push((d, blocks));
        }
        if let Some((armed, records)) = tap {
            for (record, (d, (_, pixel))) in records.iter_mut().zip(issued.iter().filter(|(d, _)| d.1.instance.0 == armed)) {
                let options = &self.models[&d.0].programs[d.1.program].pass.program.pixel_options;
                record.set_pixel(pixel, options.fitted_ambient_weight);
            }
        }
        // Whether each draw found its pipeline and texture group resident.
        let mut resident = Vec::with_capacity(issued.len());
        for ((model, draw), _) in &issued {
            let grey_draws = self.draws_grey(draw);
            let (pending, hit) = self.request_draw(device, color_format, depth_format, *model, draw)
                .ok_or("object pipeline unavailable")?;
            // A debug view's grey variant is made the frame it is first
            // asked for: the frame waits for it rather than refusing the run.
            let pipeline = if require_pipeline || grey_draws {
                pending.get().as_ref()
            } else {
                pending.try_get().and_then(Option::as_ref)
            };
            if pipeline.is_none() {
                return Err("object pipeline pending or invalid");
            }
            resident.push(hit);
        }
        let eyes = crate::stereo::single_pass::eye_buffer(device);
        let uniforms = uploads.resident_uniform_run_with(
            device, queue, &self.uniforms_layout, [VertexUniforms::SIZE, OBJECT_PIXEL_SIZE],
            issued.len(), Some((crate::stereo::single_pass::EYE_VIEWS_BINDING, &eyes)), |i, v, p| {
                let (planned, (vertex, pixel)) = &issued[i];
                vertex.write_bytes(v);
                let (base, tail) = p.split_at_mut(PixelUniforms::SIZE);
                pixel.write_bytes(base);
                // bind_live_light negates the direct share, including zero
                // when a fitted probe contributes only ambient light.
                let fitted = pixel.eye[3].is_sign_negative();
                let air = atmosphere.filter(|a| crate::surface_fog::for_projection(a, planned.1.drawn_aux_depth().is_some()))
                    .and_then(|a| crate::surface_fog::for_material(a, &self.models[&planned.0].programs[planned.1.program].pass, fitted))
                    .and_then(|a| crate::surface_fog::for_blend(a, planned.1.state.blend));
                let (fog, grid) = tail.split_at_mut(AIR_SIZE);
                fog.copy_from_slice(bytemuck::bytes_of(air.as_ref().unwrap_or(&crate::surface_fog::OFF)));
                let draw = &planned.1;
                let progress = draw.formation.filter(|_| draw.drawn_aux_depth().is_none()
                    && draw.state.blend.is_none_or(|b| b.color == wgpu::BlendComponent::REPLACE));
                grid.copy_from_slice(bytemuck::bytes_of(&[progress.unwrap_or(-1.), 0., 0., 0.]));
            },
        ).ok_or("object constants unavailable")?;
        let scissor = ScissorRect::full(target_size.0, target_size.1);
        let mut packets = Vec::with_capacity(issued.len());
        let mut discards = false;
        for (i, (planned, _)) in issued.iter().enumerate() {
            let (model, d) = (planned.0, &planned.1);
            let grey = self.grey_ready(model, d);
            let m = self.models.get_mut(&model).ok_or("object model unavailable")?;
            let b = &mut m.buffers[d.buffer];
            if d.ranges.iter().any(|r| r.is_empty() || u64::from(r.end) > b.indices.size() / 4) || b.vertices.size() == 0 {
                return Err("object index range unavailable");
            }
            let p = &mut m.programs[d.program];
            p.refilter(&mut self.shared, device, crate::options::texture_filtering_clamp());
            // The cascades were built or freed since the group was made.
            if let (Some((held, _)), Some(sun)) = (&p.sun, crate::sun_world::registered(device))
                && *held != sun.generation
            {
                p.sun = Some(self.shared.sun_group_of(device, &sun));
            }
            let prt_formats = d.prt.as_ref().and_then(|(_, v)| v.as_ref()).map(|v| v.formats.clone()).unwrap_or_default();
            let multiview = crate::program::drawing_multiview();
            let (described, pipeline) = p.pipelines.get(&(color_format, depth_format, b.layout_id, d.state.pipeline_state(), prt_formats, d.stipple.is_some(), multiview, d.sky_fade.is_some(), grey))
                .cloned().ok_or("object pipeline unavailable")?;
            let textures = match &p.textures {
                // An animated frame's draw: the images its frames chose.
                Some(_) if d.frames.iter().any(Option::is_some) => {
                    let slot = if let Some(at) = p.frame_groups.iter().position(|(key, _)| *key == d.frames) {
                        at
                    } else {
                        resident[i] = false;
                        let views = framed_views(&p.views, &p.frame_views, &d.frames)
                            .ok_or("object animated frame image unavailable")?;
                        let group = gfx::program::validated_resource(device, || {
                            texture_group(device, &p.textures_layout, &views, &[], &p.samplers)
                        });
                        if p.frame_groups.len() == FRAME_GROUPS { p.frame_groups.remove(0); }
                        p.frame_groups.push((d.frames, group));
                        p.frame_groups.len() - 1
                    };
                    p.frame_groups[slot].1.clone().ok_or("object texture group invalid")?
                }
                Some(textures) => textures.clone(),
                None => {
                    let accum = if p.pass.texaccum.contains(&true) {
                        Some(texaccum.as_ref().ok_or("object texture accumulation unavailable")?.layers)
                    } else {
                        None
                    };
                    let copy = if p.pass.view.contains(&true) {
                        Some(view_copy.as_ref().ok_or("object view copy unavailable")?.layers)
                    } else {
                        None
                    };
                    let scene = if p.pass.scene_copy.contains(&true) {
                        Some(scene_copy.as_ref().ok_or("object scene copy unavailable")?.layers)
                    } else {
                        None
                    };
                    let picture = if p.pass.camera.contains(&true) {
                        Some(camera.as_ref().ok_or("object texture camera unavailable")?.view)
                    } else {
                        None
                    };
                    let screen = if p.pass.weapon_screen.contains(&true) {
                        Some(weapon_screen.as_ref().ok_or("object weapon screen unavailable")?)
                    } else {
                        None
                    };
                    let key: (EncodeViews, [Option<u32>; 4]) =
                        ((accum.cloned(), copy.cloned(), scene.cloned(), picture.cloned(), screen.cloned()), d.frames);
                    let slot = if let Some(at) = p.accum_groups.iter().position(|(views, _)| *views == key) {
                        at
                    } else {
                        resident[i] = false;
                        // An animated frame's draw binds the images its
                        // frames chose beside the engine targets.
                        let views = if d.frames.iter().any(Option::is_some) {
                            framed_views(&p.views, &p.frame_views, &d.frames).ok_or("object animated frame image unavailable")?
                        } else {
                            p.views.clone()
                        };
                        let mut extra: Vec<(usize, &wgpu::TextureView)> = Vec::new();
                        for n in 0..4 {
                            if let (true, Some(v)) = (p.pass.texaccum[n], accum) {
                                extra.push((n, v));
                            } else if let (true, Some(v)) = (p.pass.view[n], copy) {
                                extra.push((n, v));
                            } else if let (true, Some(v)) = (p.pass.scene_copy[n], scene) {
                                extra.push((n, v));
                            } else if let (true, Some(v)) = (p.pass.camera[n], picture) {
                                extra.push((n, v));
                            } else if let (true, Some(v)) = (p.pass.weapon_screen[n], screen) {
                                extra.push((n, v));
                            }
                        }
                        let group = gfx::program::validated_resource(device, || {
                            texture_group(device, &p.textures_layout, &views, &extra, &p.samplers)
                        });
                        // Keep both target copies hot. A resized target or
                        // the oldest frame evicts the oldest group.
                        if p.accum_groups.len() == ACCUM_GROUPS { p.accum_groups.remove(0); }
                        p.accum_groups.push((key, group));
                        p.accum_groups.len() - 1
                    };
                    p.accum_groups[slot].1.clone().ok_or("object texture group invalid")?
                }
            };
            gfx::churn::native_cache(resident[i]);
            discards |= d.state.alpha_test.is_some() || d.stipple.is_some();
            let mut groups = vec![
                BoundGroup { index: 0, group: uniforms.group.clone(), offsets: uniforms.offsets(i).to_vec() },
                BoundGroup::new(1, textures),
            ];
            groups.extend(crate::frame_graph::reflections::bound(p.march.as_ref()));
            if let Some((_, sun)) = &p.sun {
                groups.push(BoundGroup::new(shaders::psh::SUN_RECEIVE_GROUP, sun.clone()));
            }
            // Carry the resolved reference, including a marked part's mode 2.
            let state = gfx::state::RenderState { stencil: d.state.stencil, ..Default::default() };
            // A PRT draw's stream, gathered at the hook: held on the GPU
            // while its bytes repeat ([`HeldStreams`]).
            let mut vertex_buffers = vec![(b.vertices.clone(), 0, b.vertices.size())];
            match &d.prt {
                Some((_, None)) => return Err("object PRT stream not gathered"),
                Some((_, Some(v))) if !v.vertices.is_empty() => {
                    let buffer = b.streams.buffer(device, queue, uploads, &v.vertices);
                    let size = buffer.size();
                    vertex_buffers.push((buffer, 0, size));
                }
                None | Some((_, Some(_))) => {}
            }
            // One packet per range: the whole part, or each run of the
            // subparts its record chose (none when it chose none).
            for r in &d.ranges {
                let count = r.end - r.start;
                packets.push(RecordedDraw::prepared_indexed(
                    &described,
                    pipeline.clone(),
                    vertex_buffers.clone(),
                    (b.indices.clone(), u64::from(r.start) * 4, u64::from(count) * 4),
                    count,
                    groups.clone(),
                    &state,
                    target_size,
                    scissor,
                ).with_blend_constant(d.state.blend_color()));
            }
        }
        // `ranges` counts the planned draws (one per planned draw),
        // however many packets their subparts take.
        Ok(ExternalDraws { ranges: issued.len(), packets, discards, writes: Vec::new() })
    }
}

/// `vertex` and `pixel` as the auxiliary state toggle leaves the device
/// for a part's draw (`0x00012d50` on): the view-projection rows `c[0..3]`
/// and the program clip range it sets, the clamp the device's.
pub fn with_aux_depth(vertex: &mut VertexUniforms, pixel: &mut PixelUniforms, aux: &AuxDepth) {
    vertex.constants[..4].copy_from_slice(&aux.rows);
    vertex.w_clip = Some(aux.clip);
    pixel.depth_range = aux.clip;
}

/// `aux` as it draws under `view_rows` (a view's `c[0..3]`): the toggle's
/// scale on the view's own rows, its clip range kept. The toggle scales
/// all sixteen entries by `k`, so the screen position is the view's and
/// only the W depth shrinks (the first person in front of the walls).
pub fn aux_in_view(aux: &AuxDepth, view_rows: &[Row]) -> AuxDepth {
    let rows = std::array::from_fn(|i| view_rows[i].map(|x| x * aux.scale));
    AuxDepth { rows, ..*aux }
}

/// A placed part uses this eye's projection with the sealed auxiliary depth range.
pub fn aux_at_eye(aux: &AuxDepth, view_rows: &[Row], eye_view: bool) -> Option<AuxDepth> {
    (eye_view && aux.at_hand && view_rows.len() >= 4).then(|| aux_in_view(aux, view_rows))
}

/// The auxiliary matrix replaces the view upload. Apply the display lens
/// to its rows once, except for a tracked hand using the eye's own lens.
pub fn aux_for_display(aux: &AuxDepth, view: &ViewInputs, projection_factor: f32) -> AuxDepth {
    aux_at_eye(aux, &view.constants[..4], view.eye_view).unwrap_or_else(|| {
        let mut drawn = *aux;
        gfx::guest_program::widen_projection_rows(&mut drawn.rows, projection_factor);
        drawn
    })
}

/// The depth and stencil a lit part's pipeline draws with on a
/// `depth_format` attachment: the draw's stencil
/// (`fog_gpu::layer_stencil`, off on a depth with no stencil aspect, as on
/// D3D).
fn draw_depth_stencil(state: &DrawState, depth_format: wgpu::TextureFormat) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: depth_format,
        depth_write_enabled: Some(state.depth_write),
        depth_compare: Some(state.depth_compare),
        stencil: crate::fog_gpu::layer_stencil(&state.stencil, depth_format),
        bias: wgpu::DepthBiasState::default(),
    }
}

/// [`LitObjects::plan`] over a model's `parts` and its programs' passes
/// (`pass_of`): exactly the part the item's key names (section and part),
/// with exactly the implementation its record picked, its item's shader
/// the part's; then its per-object blocks and its state.
pub fn plan_part<'a>(
    parts: &[LitPart],
    pass_of: &dyn Fn(usize) -> Option<&'a ObjectPass>,
    frame: &ObjectFrame,
    key: &ItemKey,
    rows: &[Row],
    entry: &EntryStates,
) -> Result<PlannedDraw, String> {
    let part = parts.iter().position(|p| p.section == key.section && p.part == key.part);
    plan_indexed_part(parts, part, &|i| pass_of(i).map(|p| (p, None)), PartInputs::of(frame), key, rows, entry, false)
}

/// [`LitObjects::plan_item`] over a model's `parts` and its programs'
/// passes (`pass_of`).
pub fn plan_item_part<'a>(
    parts: &[LitPart],
    pass_of: &dyn Fn(usize) -> Option<&'a ObjectPass>,
    frame: &ObjectFrame,
    item: &ItemDraw,
    entry: &EntryStates,
) -> Result<PlannedDraw, String> {
    plan_item_part_with(parts, pass_of, frame, item, entry, None)
}

/// [`plan_item_part`] with `aux`, what the auxiliary state toggle sets for
/// the item's view ([`LitObjects::plan_item`]).
pub fn plan_item_part_with<'a>(
    parts: &[LitPart],
    pass_of: &dyn Fn(usize) -> Option<&'a ObjectPass>,
    frame: &ObjectFrame,
    item: &ItemDraw,
    entry: &EntryStates,
    aux: Option<&AuxDepth>,
) -> Result<PlannedDraw, String> {
    let key = &item.key;
    let part = parts.iter().position(|p| p.section == key.section && p.part == key.part);
    let inputs = item_inputs(frame, item, aux.is_some())?;
    let mut draw = plan_indexed_part(parts, part, &|i| pass_of(i).map(|p| (p, None)), inputs, key, &item.rows, entry, false)?;
    draw.aux_depth = toggled(item.flags, aux);
    marked(item.flags, &mut draw);
    Ok(draw)
}

/// A record marking the stencil ([`PartFlags::STENCIL_MARK`]) draws in
/// stencil mode 2, as its prologue sets it (`object_state::mark`). The
/// caller checks what its epilogue leaves (mode 1) and leaves the mark
/// out inside the stencil-off bracket, as layer 3's walk does.
fn marked(flags: PartFlags, draw: &mut PlannedDraw) {
    if flags.contains(PartFlags::STENCIL_MARK) {
        object_state::mark(&mut draw.state);
    }
}

/// What a draw whose record has `flags` takes of the toggle's values
/// `aux`: all of them with [`PartFlags::AUX_DEPTH`], none without.
fn toggled(flags: PartFlags, aux: Option<&AuxDepth>) -> Option<AuxDepth> {
    aux.filter(|_| flags.contains(PartFlags::AUX_DEPTH)).copied()
}

/// The scene rows a layer item's draws rebind at the display frame
/// ([`PlannedDraw::set_model_rows`]): all of its own, a PRT item's only
/// below its stream's constants, which overwrite the rest (`c[68]` on).
fn item_scene_rows(item: &LayerItem) -> Range<u32> {
    let mut rows = item.rows.clone();
    if item.prt.is_some() {
        let below = (usize::from(frame_scene::PRT_FIRST_CONSTANT) - crate::program::MODEL_ROWS) as u32;
        rows.end = rows.end.min(rows.start + below);
    }
    rows
}

/// A first-person item's inputs: its frame's, and the topology and
/// subparts its record draws. One toggling the auxiliary state refuses
/// unless the toggle's values are given (`aux`).
fn item_inputs<'a>(frame: &'a ObjectFrame, item: &'a ItemDraw, aux: bool) -> Result<PartInputs<'a>, String> {
    if item.flags.contains(PartFlags::AUX_DEPTH) && !aux {
        return Err("the auxiliary state toggle, whose values the first-person draw was not given".into());
    }
    Ok(PartInputs { subparts: item.subparts.as_ref(), strip: Some(item.flags.contains(PartFlags::STRIP)), ..PartInputs::of(frame) })
}

/// [`LitObjects::plan_layer_item`] over a model's world-layer parts
/// (`layers`, `at` the index of the item's in layer `layer`) and its
/// programs' passes (`pass_of`), the item's rows `rows`: for the part's
/// pass the item names (its `+0x14`; the guest's list holds an item per
/// pass), the implementation it draws for the item, its blocks and its
/// state, from the part of the item's level (`+0x15`). In layer 1 with the stencil off the draws take stencil mode 0,
/// as the prologue sets it (`0x0004d640`); layers 5, 7, 8 and 20 draw
/// under the device's stencil. An item with a PRT stream (layer 5) draws
/// each pass's PRT variant ([`LitLayerPass::prt`]) with the stream's
/// constants from `c[68]` on, written after the item's own (the draw sets
/// them after its rows, `0x0004d269`), and refuses a program reading a
/// constant past them; its draws still need their stream gathered
/// ([`LitObjects::fill_prt`]).
#[allow(clippy::too_many_arguments)]
pub fn plan_layer_part<'a>(
    layers: &[LitLayerPart], at: Option<usize>,
    pass_of: &dyn Fn(usize) -> Option<&'a ObjectPass>,
    instance: frame_scene::InstanceKey, layer: u8, rows: &[Row], pass: &LayerPass, item: &LayerItem, entry: &EntryStates,
) -> Result<Vec<PlannedDraw>, LayerPlanRefusal> {
    plan_layer_part_at_entry(layers, at, pass_of, instance, layer, rows, pass, item, entry, None, None, None, LayerState::GuestPrefix)
}

/// Whether a draw of `compiled` in `layer` binds the material `c[18]` row
/// its layer entry carries ([`MaterialConstant18::apply`]). Layers 1 and
/// 17 bind it for every pass. Any other layer binds it for a pass that
/// reads the register without its material setting it
/// ([`ObjectPass::inherits_c18`]): hardware `c[18]` holds what the last
/// upload left there, as `0x00018e80` uploads only bank 1's dirty rows
/// (at `c[18 + i]`), so the draw reads the row the draws before it left
/// ([`LitObjects::c18_after`]), whichever layer drew them. A pass of
/// those layers that writes the row or does not read it takes its own
/// block.
fn binds_material_c18(layer: u8, compiled: &ObjectPass) -> bool {
    matches!(layer, 1 | crate::layer_pass::BLOOM_LAYER) || compiled.inherits_c18
}

#[allow(clippy::too_many_arguments)]
fn plan_layer_part_at_entry<'a>(
    layers: &[LitLayerPart], at: Option<usize>,
    pass_of: &dyn Fn(usize) -> Option<&'a ObjectPass>,
    instance: frame_scene::InstanceKey, layer: u8, rows: &[Row], pass: &LayerPass, item: &LayerItem, entry: &EntryStates,
    c18: Option<MaterialConstant18>, aux: Option<&AuxDepth>, structure: Option<&StructureParameters>, state: LayerState,
) -> Result<Vec<PlannedDraw>, LayerPlanRefusal> {
    use LayerPlanRefusal as R;
    if let Some(why) = item.refusal {
        return Err(R::Extraction(why));
    }
    // What an unflagged draw's program reads of c[21..25] is what the last
    // upload left: the frame's flagged draws all upload the one active
    // structure's block, so those are its rows, the same every frame. The
    // device shadow (`c18.structure`) is the guest's, rewritten by whatever
    // else last set the registers, and varies from frame to frame.
    let left = left_structure_rows(structure, c18.and_then(|c| c.structure));
    let structure = uploaded(item.flags, structure).map_err(|_| R::StructureParameters)?;
    if item.prt.is_some() && layer != PRT_LAYER {
        return Err(R::Prt(format!("a PRT stream in layer {layer}")));
    }
    // The prologue turns the toggle on for the item's draw and the
    // epilogue off (`0x0004d640`, `0x0004d720`), in every layer: the draw
    // takes the view's rows and clip on.
    let aux_depth = match (item.flags.contains(PartFlags::AUX_DEPTH), aux) {
        (false, _) => None,
        (true, Some(aux)) => Some(*aux),
        (true, None) => return Err(R::AuxDepth),
    };
    let key = &item.key;
    let at = at.ok_or(R::NoPart)?;
    let p = layers.get(at).ok_or(R::NoPart)?;
    if p.layer != layer || p.section != key.section || p.part != key.part {
        return Err(R::NoPart);
    }
    if p.shader_tag != key.shader {
        return Err(R::Shader);
    }
    let strip = Some(item.flags.contains(PartFlags::STRIP));
    let ranges = part_ranges(&p.indices, p.subparts.as_ref(), p.listed.as_ref(), strip, item.subparts.as_ref()).map_err(R::Ranges)?;
    let defaults = pass.inputs.defaults.ok_or(R::Defaults)?;
    let inputs = ObjectInputs { layer: Some(&pass.inputs), lighting: item.lighting.as_ref(), defaults: &defaults, shader: p.shader };
    let unstenciled;
    let entry = if layer == 1 && pass.stencil_off {
        let mut e = entry.clone();
        e.0.retain(|(r, _)| *r != gfx::state::RenderStateType::StencilEnable);
        e.0.push((gfx::state::RenderStateType::StencilEnable, 0));
        unstenciled = e;
        &unstenciled
    } else {
        entry
    };
    // The item draws one pass at one level, its `+0x14` and `+0x15`
    // (`0x00016b90`); the list's other items draw the layer's other
    // passes. Each level's passes are a part of their own.
    if p.level != item.level {
        return Err(R::Level);
    }
    let lp = p.passes.get(usize::from(item.pass)).ok_or(R::Pass)?;
    let mut out = Vec::with_capacity(1);
    {
        let implementation = if lp.count == 1 { 0 } else { key.implementation };
        if implementation < IMPLEMENTATIONS && lp.empty >> implementation & 1 != 0 {
            return Err(R::PassEmpty);
        }
        let slots = if item.prt.is_some() { &lp.prt } else { &lp.implementations };
        let (program, buffer) = slots.get(implementation).copied().flatten().ok_or_else(|| {
            let why = if item.prt.is_some() { &lp.prt_refused } else { &lp.refused };
            let why = why.get(implementation).cloned().flatten().unwrap_or_default();
            if unsupplied_inputs(&why) { R::InputsUnsupplied(why) } else { R::Implementation(why) }
        })?;
        let compiled = pass_of(program).ok_or(R::Program)?;
        let (vertex_base, pixel_base, frames) = animated_blocks(compiled, pass.inputs.time, item.lighting.as_ref()).map_err(R::Animation)?;
        let mut vertex = object_vertex_uniforms(&vertex_base, &compiled.implementation, &inputs, rows, p.decompression).map_err(R::Constants)?;
        // The row the entry carries from draw to draw
        // ([`LitObjects::c18_after`]), where the layer binds it
        // ([`binds_material_c18`]).
        if let Some(c18) = c18.filter(|_| binds_material_c18(layer, compiled)) {
            c18.apply(compiled, &mut vertex).map_err(R::Constants)?;
        } else if compiled.inherits_c18 {
            return Err(R::Constants("the inherited c[18] needs the draw's material state".into()));
        } else if compiled.inherits_c20 {
            // Any other layer: the bank's register 2 alone, `c[18]` is not
            // bound there.
            let c18 = c18.ok_or_else(|| R::Constants("the inherited c[20] needs the draw's material state".into()))?;
            c18.apply_c20(compiled, &mut vertex).map_err(R::Constants)?;
        }
        if let Some(prt) = &item.prt {
            let input = compiled.prt.as_ref().ok_or_else(|| R::Prt("its PRT variant has no PRT stream".into()))?;
            let first = usize::from(frame_scene::PRT_FIRST_CONSTANT);
            if let Some(c) = input.last_constant.filter(|&c| usize::from(c) >= first + prt.constants.len()) {
                return Err(R::Prt(format!("its program reads c[{c}], past the {} constants the PRT draw sets", prt.constants.len())));
            }
            let end = (first + prt.constants.len()).min(vertex.constants.len());
            vertex.constants[first..end].copy_from_slice(&prt.constants[..end - first]);
        }
        let mut pixel = object_pixel_uniforms(&pixel_base, &compiled.implementation, &inputs).map_err(R::Constants)?;
        with_device_structure_rows(compiled, structure, left, &mut vertex, &mut pixel).map_err(R::Constants)?;
        let alpha_test = compiled.program.state.as_ref().ok_or_else(|| R::State("its pass has no state".into()))?.alpha_test;
        let imp = &compiled.implementation;
        let mut states = std::borrow::Cow::Borrowed(&imp.render_states);
        if let Some(blend) = &compiled.blend_color {
            states.to_mut().push(blend.resolve(imp, entry, &pass.inputs, item.lighting.as_ref(), p.shader, state).map_err(R::State)?);
        }
        let mut state = object_state::resolve_layer(&states, entry, alpha_test).map_err(R::State)?;
        if item.flags.contains(PartFlags::STENCIL_MARK) && !pass.stencil_off {
            object_state::mark(&mut state);
        }
        out.push(PlannedDraw {
            formation: None,
            instance,
            scene_rows: 0..0,
            aux_shown: None,
            part: at,
            key: (key.section, key.part),
            implementation,
            program,
            buffer,
            indices: p.indices.clone(),
            ranges: ranges.clone(),
            aux_depth,
            vertex,
            pixel,
            state,
            texaccum: compiled.texaccum.contains(&true),
            view: compiled.view.contains(&true),
            scene_copy: compiled.scene_copy.contains(&true),
            camera: compiled.camera.contains(&true),
            weapon_screen: compiled.weapon_screen.contains(&true),
            default_final: compiled.default_final,
            prt: item.prt.clone().map(|s| (s, None)),
            frames,
            stipple: None,
            sky_fade: None,
        });
    }
    Ok(out)
}

/// What a part's per-object constants are made from: its object's
/// lighting copy and the inputs' defaults.
#[derive(Clone, Copy)]
struct PartInputs<'a> {
    instance: frame_scene::InstanceKey,
    lighting: Option<&'a Lighting>,
    defaults: Option<Defaults>,
    /// The subparts the item's record chose; `None`, the whole part.
    subparts: Option<&'a Subparts>,
    /// Whether the emitter draws the part as a strip
    /// (`frame_scene::PartFlags::STRIP`); `None`, in the part's own
    /// topology.
    strip: Option<bool>,
    /// The render clock an animated pass samples its constants at
    /// ([`animated_blocks`]); `None` refuses one.
    time: Option<f64>,
    /// What the part's prologue uploads from the structure's parameter
    /// block; `None` when it uploads nothing ([`uploaded`]).
    structure: Option<&'a StructureParameters>,
    /// The record is lit by its lightmap placement (its key word's bits
    /// 18..28 are not `0x7ff` and its implementation is not 2 or 3,
    /// `scene_extract::layout::structure_lit::adds_streams`): its draw adds
    /// the colour and lighting vector streams, so it draws the
    /// implementation's structure-lit program where it has one and the
    /// caller gathers them ([`LitObjects::fill_structure_lit`]).
    structure_lit: bool,
    /// The material bank's register 2, hardware `c[20]` at the draw
    /// (`MaterialConstant18::row20`), for a pass that reads it undeclared
    /// ([`ObjectPass::inherits_c20`]); `None` refuses one.
    row20: Option<[u32; 4]>,
    /// The shader level the item draws its layer-3 pass at
    /// ([`LitPart::level`]); a level the material has no distinct layer 3
    /// for draws the nearest lower one ([`part_at`]).
    level: u8,
}

impl<'a> PartInputs<'a> {
    fn of(frame: &'a ObjectFrame) -> Self {
        Self {
            instance: frame_scene::InstanceKey(frame.handle),
            lighting: frame.lighting.as_ref(),
            defaults: frame.defaults,
            subparts: None,
            strip: None,
            time: None,
            structure: None,
            structure_lit: false,
            row20: None,
            level: 0,
        }
    }
}

/// Whether the guest draw of an item with `flags` whose passes are
/// `passes` (`None`: a pass whose program is not known) makes the frame's
/// structure target copy: a shader with flag bit 0 before the copy
/// ([`PartFlags::TARGET_UNCOPIED`]) calls `0x0003bea0` for a program with
/// flag bit 20 ([`tags_material::ResolvedImplementation::copies_target`]),
/// which clears the shader cache and, with a structure parameter block,
/// copies and binds the structure's target. The world layers' glue draws
/// such an item ahead of every kept item and sets the frame's flag, with a
/// block making the copy before its draws ([`LitObjects::structure_copy`]);
/// one
/// whose programs lack the bit makes no call, and skipping its draw skips
/// nothing else (docs/engine/native-render/objects/native-objects.md, "Fade, the shader flag
/// and the item's argument").
pub fn makes_target_copy<'a>(flags: PartFlags, passes: impl IntoIterator<Item = Option<&'a ObjectPass>>) -> bool {
    flags.contains(PartFlags::SHADER_FLAG | PartFlags::TARGET_UNCOPIED)
        && passes.into_iter().any(|p| p.is_none_or(|p| p.implementation.copies_target))
}

/// What the prologue of a part with `flags` uploads: `structure` with
/// [`PartFlags::STRUCTURE_PARAMETERS`], refused when that is not given,
/// nothing without the flag.
fn uploaded(flags: PartFlags, structure: Option<&StructureParameters>) -> Result<Option<&StructureParameters>, String> {
    if !flags.contains(PartFlags::STRUCTURE_PARAMETERS) {
        return Ok(None);
    }
    structure
        .map(Some)
        .ok_or_else(|| "the structure's parameter block, whose upload the draw was not given".into())
}

/// The `c[21..25]` an unflagged draw finds: the active structure's block
/// when the frame has one (what every flagged draw uploads, so the same
/// each frame), else the device shadow's (`device`).
fn left_structure_rows(structure: Option<&StructureParameters>, device: Option<[[u32; 4]; 5]>) -> Option<[[u32; 4]; 5]> {
    structure.map(|p| p.constants).or(device)
}

/// The draw of a pass `compiled` whose prologue uploaded `structure`, the
/// active structure's parameter block (`0x0003c650`, `0x0003d000`;
/// `frame_scene::StructureParameters`): the rows of `c[21..25]` its
/// program reads and its pass does not set ([`ObjectPass::structure_reads`];
/// the pass's own rows are written after the prologue, so they stay), and
/// the bump matrices of stages 1 to 3 its pixel shader's bump stages take.
/// The fog colour the upload sets is the device's at the call, which the
/// host requires to hold it. Without an upload a program reading those
/// rows refuses: no other draw sets them.
pub fn with_structure_parameters(
    compiled: &ObjectPass, structure: Option<&StructureParameters>, vertex: &mut VertexUniforms, pixel: &mut PixelUniforms,
) -> Result<(), String> {
    with_device_structure_rows(compiled, structure, None, vertex, pixel)
}

/// [`with_structure_parameters`] for a draw whose prologue may upload
/// nothing (a shader without flag bit 0, or a structure without a
/// parameter block): the rows its program reads are then the device's,
/// what the last upload left (`device`, the shadow's `c[21..25]` at the
/// entry, [`MaterialConstant18::with_structure_rows`]). Without them such
/// a program refuses.
pub fn with_device_structure_rows(
    compiled: &ObjectPass, structure: Option<&StructureParameters>, device: Option<[[u32; 4]; 5]>,
    vertex: &mut VertexUniforms, pixel: &mut PixelUniforms,
) -> Result<(), String> {
    let first = StructureParameters::FIRST_CONSTANT;
    let Some(p) = structure else {
        if let Some(rows) = device {
            for (n, row) in rows.iter().enumerate() {
                if compiled.structure_reads >> n & 1 != 0 {
                    vertex.constants[first + n] = row.map(f32::from_bits);
                }
            }
            return Ok(());
        }
        if compiled.structure_reads != 0 {
            let read = (0..5usize).find(|n| compiled.structure_reads >> n & 1 != 0).unwrap_or(0);
            return Err(format!(
                "vertex program reads c[{}], which only a flagged shader's upload of the structure's parameter block sets",
                first + read
            ));
        }
        return Ok(());
    };
    for (n, row) in p.constants.iter().enumerate() {
        if compiled.structure_reads >> n & 1 != 0 {
            vertex.constants[first + n] = row.map(f32::from_bits);
        }
    }
    for stage in 1..4 {
        if let Some(m) = p.bump_matrix(stage) {
            pixel.bump_mat[stage] = m;
        }
    }
    Ok(())
}

/// The index ranges a part draws (`whole` its own topology's, `subparts`
/// its chosen subparts', `listed` a strip part's as a list) for a record
/// that draws it as a strip or not (`strip`, `None` in the part's own
/// topology) and chooses `chosen` of its subparts. The emitter `0x0004daa0`
/// draws a part as a strip only with bit 9 and the part's triangle-list
/// flag clear (`0x0004d5e2`), so a strip part whose record lacks bit 9
/// draws its indices as a list, and its chosen subparts as the list loop
/// `0x0004db68` joins them ([`SubpartRanges::drawn_as_list`]). A list
/// part draws as a list whatever the record says.
fn part_ranges(
    whole: &Range<u32>, subparts: Option<&SubpartRanges>, listed: Option<&Range<u32>>, strip: Option<bool>,
    chosen: Option<&Subparts>,
) -> Result<Vec<Range<u32>>, String> {
    let native = || subparts.ok_or("the record chooses subparts and the part has none natively");
    match (listed, strip, chosen) {
        (Some(_), Some(false), Some(chosen)) => native()?.drawn_as_list(chosen),
        (Some(listed), Some(false), None) => Ok(vec![listed.clone()]),
        (_, _, None) => Ok(vec![whole.clone()]),
        (_, _, Some(chosen)) => native()?.drawn(chosen),
    }
}

fn index_parts(parts: &[LitPart]) -> HashMap<(u16, u8, u8), usize> {
    let mut index = HashMap::with_capacity(parts.len());
    for (i, p) in parts.iter().enumerate() {
        index.entry((p.section, p.part, p.level)).or_insert(i);
    }
    index
}

/// The lit part an item at shader `level` draws: the part compiled for
/// that level, or, where the material's layer 3 at the level is the one of
/// a lower level (no part was made for it), the nearest lower level's.
fn part_at(index: &HashMap<(u16, u8, u8), usize>, section: u16, part: u8, level: u8) -> Option<usize> {
    (0..=level).rev().find_map(|l| index.get(&(section, part, l)).copied())
}

/// The program and buffer a part draws for the implementation its record
/// picked. A pass declaring one implementation draws it whatever the
/// record picks (the rule of the world layers, `layer_pass::passes_of`).
/// A structure-lit record draws the implementation's structure-lit
/// programs ([`LitPart::structure_lit`]) when their compile is what the
/// part has: the base's declaration leaves the lighting vector and colour
/// registers unsupplied, so a record that is not structure-lit has
/// nothing to draw (the game's own stream setup fails for it,
/// `0x0004d5a5`).
fn part_implementation(p: &LitPart, picked: usize, structure_lit: bool) -> Result<(usize, usize), String> {
    let variant = || {
        if !structure_lit {
            return None;
        }
        if p.declared == 1 { p.structure_lit.iter().flatten().next().copied() } else { p.structure_lit.get(picked).copied().flatten() }
    };
    let slot = variant().or_else(|| {
        if p.declared == 1 { p.implementations.iter().flatten().next().copied() } else { p.implementations.get(picked).copied().flatten() }
    });
    slot.ok_or_else(|| format!("the part has no implementation {picked} ({} declared)", p.declared))
}

fn plan_indexed_part<'a>(
    parts: &[LitPart], part: Option<usize>,
    pass_of: &dyn Fn(usize) -> Option<(&'a ObjectPass, Option<&'a InheritedState>)>,
    frame: PartInputs<'_>, key: &ItemKey, rows: &[Row], entry: &EntryStates, scene: bool,
) -> Result<PlannedDraw, String> {
    let part = part.ok_or_else(|| format!("section {} part {} is not a native part", key.section, key.part))?;
    let p = &parts[part];
    if p.shader_tag as u16 != key.shader as u16 || (scene && p.shader_tag != key.shader) {
        return Err(format!("the item names shader {:#010x}, the part's is {:#010x}", key.shader, p.shader_tag));
    }
    let (program, buffer) = part_implementation(p, key.implementation, frame.structure_lit)?;
    let (pass, inherited) = pass_of(program).ok_or("its program is missing")?;
    let ranges = part_ranges(&p.indices, p.subparts.as_ref(), p.listed.as_ref(), frame.strip, frame.subparts)?;
    let defaults = frame.defaults.ok_or("the inputs' defaults do not read")?;
    let inputs = ObjectInputs { layer: None, lighting: frame.lighting, defaults: &defaults, shader: p.shader };
    let (vertex_base, pixel_base, frames) = animated_blocks(pass, frame.time, frame.lighting)?;
    let mut vertex = object_vertex_uniforms(&vertex_base, &pass.implementation, &inputs, rows, p.decompression)?;
    let mut pixel = object_pixel_uniforms(&pixel_base, &pass.implementation, &inputs)?;
    with_structure_parameters(pass, frame.structure, &mut vertex, &mut pixel)?;
    if pass.inherits_c20 {
        // Hardware `c[20]` is the bank's register 2, which the material
        // leaves as it was (`0x00018e80` uploads only declared rows).
        let row = frame.row20.ok_or("an inherited c[20] needs the material bank's register 2, which does not read")?;
        vertex.constants[20] = row.map(f32::from_bits);
    }
    let compiled = pass.program.state.as_ref().ok_or("its pass has no state")?.alpha_test;
    let resolve = if scene { object_state::resolve_scene } else { object_state::resolve };
    let mut cached = inherited.map(|s| s.lock().unwrap_or_else(|e| e.into_inner()));
    let state = if let Some((_, _, state)) = cached.as_deref().and_then(Option::as_ref)
        .filter(|(was_scene, previous, _)| *was_scene == scene && previous == entry) {
        *state
    } else {
        let state = resolve(&pass.implementation.render_states, entry, compiled)?;
        if let Some(slot) = cached.as_deref_mut() { *slot = Some((scene, entry.clone(), state)); }
        state
    };
    Ok(PlannedDraw {
        formation: None,
        instance: frame.instance,
        scene_rows: 0..0,
        aux_shown: None,
        part,
        key: (key.section, key.part),
        implementation: key.implementation,
        program,
        buffer,
        indices: p.indices.clone(),
        ranges,
        aux_depth: None,
        vertex,
        pixel,
        state,
        texaccum: pass.texaccum.contains(&true),
        view: pass.view.contains(&true),
        scene_copy: pass.scene_copy.contains(&true),
        camera: pass.camera.contains(&true),
        weapon_screen: pass.weapon_screen.contains(&true),
        default_final: pass.default_final,
        // A structure-lit program's streams are gathered after the plan
        // ([`LitObjects::fill_structure_lit`]); the encode refuses the draw
        // before that.
        prt: pass.prt.as_ref().map(|_| (frame_scene::PrtStream { kind: LIGHTING_STREAM, stride: 4, data: 0, constants: Vec::new() }, None)),
        frames,
        stipple: None,
        sky_fade: None,
    })
}

/// The engine's textures the lit build may bind: whether the vector
/// normalization cube loads (engine texture 1), what an object's draw
/// samples for the lightmap ([`crate::object_program::OBJECT_LIGHTMAP`])
/// when it is uniform ([`uniform`]), whether the host binds the
/// texture accumulation target (engine texture 3) per pass, and whether
/// it binds a copy of the view's own target (engine texture 5,
/// [`crate::object_program::VIEW_TEXTURE`]) to a world layer's pass
/// ([`LitObjects::view_copy`]; layer 3's never sample it).
#[derive(Clone, Debug, Default)]
pub struct EngineStages {
    pub normalization: bool,
    pub lightmap: Option<Image>,
    pub texaccum: bool,
    pub view: bool,
    /// Whether the host binds the scene copy (engine texture 17,
    /// [`crate::object_program::SCENE_COPY_TEXTURE`]) to a sorted handler's
    /// layers 18 and 21 ([`LitObjects::scene_copy`]).
    pub scene_copy: bool,
    /// Whether the host binds the texture camera's picture (engine texture
    /// 18, target `0x12`, [`crate::object_program::CAMERA_TEXTURE`]) to layer
    /// 3's passes ([`LitObjects::draws_with_view`]).
    pub camera: bool,
    /// Whether the host binds the weapon screen copy (engine texture 27,
    /// target `0x10`, [`crate::object_program::WEAPON_SCREEN_TEXTURE`]): the
    /// first person's ([`LitObjects::set_weapon_screen`]).
    pub weapon_screen: bool,
    /// The model is a world object of a level whose cubes read the live
    /// probe (the app's game crates claim it, `game_render::live_cubes`): its layer-3
    /// cube reflections on its own bitmaps read the view's live probe at
    /// Reflections Planar and Full
    /// ([`crate::object_program::live_cubes_scope`]). False for the first
    /// person, which reads the probe by another rule
    /// (docs/engine/native-render/h1-live-reflections.md, "First person
    /// and the visor").
    pub live_cubes: bool,
}

/// Sets the coordinate scale of the stages in `stages` (those sampling
/// the texture accumulation target) to one over its guest size: the
/// game's programs address that linear target in texels, as the D3D path
/// samples a linear texture.
pub fn texaccum_scale(pixel: &mut PixelUniforms, stages: [bool; 4], guest_size: (u32, u32)) {
    for (n, on) in stages.into_iter().enumerate() {
        if on {
            pixel.tex_scale[n] = [1.0 / guest_size.0.max(1) as f32, 1.0 / guest_size.1.max(1) as f32, 1.0, 1.0];
        }
    }
}

/// Whether every texel of `image`, at every level, is the same: then it
/// samples the same wherever its coordinates fall, with any filter.
pub fn uniform(image: &Image) -> bool {
    let first = image.rgba.get(..4);
    first.is_some() && image.rgba.chunks_exact(4).chain(image.mips.iter().flat_map(|m| m.chunks_exact(4))).all(|t| Some(t) == first)
}

/// `why` with the registers the declaration leaves out named by semantic
/// (`object_streams::describe_unsupplied`) when it is a refused vertex
/// input; any other refusal as it is.
/// Whether a compile refusal is an input register no stream of the item
/// supplies (the register list [`name_unsupplied`] names), which the
/// retail draw skips. Not the structure-lit registers, which the record's
/// draw adds.
fn unsupplied_inputs(why: &str) -> bool {
    why.contains("registers we do not supply") && !why.contains("only a structure-lit record's draw adds these")
}

fn name_unsupplied(why: String, semantics: &[u16], supplied: u16) -> String {
    if !why.contains("registers we do not supply") {
        return why;
    }
    let named = crate::object_streams::describe_unsupplied(semantics, supplied);
    if named.is_empty() { why } else { format!("{why}: {named}") }
}

/// The formats of the streams a structure-lit record's draw adds after
/// the section's, in the order `0x0001c8c0` binds them: the vertex
/// colour (compiled as type `0x2e`'s `D3DCOLOR`; a `0x2f` stream's three
/// bytes are gathered into it, [`LitObjects::fill_structure_lit`]), then
/// the lighting vector (type `0x30`, which `0x0001c9e0` declares whatever
/// the header's own type).
fn structure_lit_streams(formats: &StreamFormats) -> Result<[Vec<StreamElement>; 2], String> {
    Ok([formats.elements(COLOUR_STREAM)?, formats.elements(LIGHTING_STREAM)?])
}

/// Whether a model record's layer-3 draw can draw implementation `n` of a
/// pass declaring `declared`. The record writer stores `0x0002d000`'s
/// class in the record word (`0x0002cf33`): for a record with a model it
/// is 1 (lit by its lightmap placement), 2 or 3; 0 is only a record
/// without a model (the BSP's instances) and 4 is never written. A pass
/// declaring one implementation draws it whatever the record picks
/// ([`part_implementation`]). An implementation it cannot draw that does
/// not build is not a gap, so it is neither logged nor required.
pub fn model_draws_implementation(n: usize, declared: usize) -> bool {
    declared == 1 || matches!(n, 1..=3)
}

/// Why an implementation did not build, given its compile over the
/// section's own streams (`base`) and over the streams a structure-lit
/// record's draw adds (`structure_lit`): when the base lacked only those
/// streams' registers, the structure-lit compile is the one a record
/// would draw, so its reason (a stage bitmap that does not decode, say)
/// is the one named.
fn implementation_reason(base: String, structure_lit: String) -> String {
    if base.contains("only a structure-lit record's draw adds these") { structure_lit } else { base }
}

/// Why no implementation of a level's pass built, as one line: the
/// reasons of the implementations a model record can draw
/// ([`model_draws_implementation`]), not implementation 0's, which only a
/// record without a model (a BSP instance) picks and whose lightmap
/// coordinate no object draw supplies; every reason when none is
/// drawable.
fn level_refusal(reasons: &[(usize, String)], declared: usize) -> String {
    let drawable: Vec<&str> =
        reasons.iter().filter(|(n, _)| model_draws_implementation(*n, declared)).map(|(_, e)| e.as_str()).collect();
    let named: Vec<&str> = if drawable.is_empty() { reasons.iter().map(|(_, e)| e.as_str()).collect() } else { drawable };
    if named.is_empty() { "no implementation".to_string() } else { named.join("; ") }
}

/// One mode section as the lit build reads it: its index (the render
/// record key's section), its classification inputs (`+0x18` geometry
/// classification, `+0x14` influences), its decompression rows, its
/// streams by descriptor slot (stream type, bytes), its vertex count, and
/// per drawn part its material and triangles.
#[derive(Clone)]
pub struct LitSection<'a> {
    pub index: u16,
    pub geometry: u16,
    pub influences: u8,
    pub decompression: [Row; 3],
    pub streams: Vec<Option<(u8, StreamData<'a>)>>,
    pub vertex_count: usize,
    /// Its drawn opaque parts: index among the section's parts (a record
    /// key's bits 0..3), material and triangles.
    pub parts: Vec<(u8, u16, Vec<[u16; 3]>)>,
    /// By part index, the subparts of the parts a record can draw a
    /// choice of; a part not here draws whole only.
    pub subparts: HashMap<u8, LitSubparts>,
    /// By part index, each drawn strip part's indices decoded as a list
    /// (`tags::geometry::list_triangles`): what the emitter draws for a
    /// record without bit 9 ([`LitPart::listed`]).
    pub listed: HashMap<u8, Vec<[u16; 3]>>,
}

/// A part's subparts as the emitter draws a chosen one
/// (`0x0004daa0`): the section's index of its first subpart, and each
/// subpart's triangles decoded alone (a strip part's subparts each their
/// own strip; a list part's whole triangles, so that consecutive ones
/// joined are the list the guest draws).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LitSubparts {
    pub first: u16,
    pub triangles: Vec<Vec<[u16; 3]>>,
    /// A strip part's subparts as a record without bit 9 draws a choice
    /// of them; `None` for a list part.
    pub listed: Option<ListedSubparts>,
}

/// A strip part's subparts as the emitter's list loop reads them for a
/// record without bit 9 (`0x0004db68`): it joins a run of
/// index-contiguous chosen subparts into one `TRIANGLELIST` draw of the
/// section's indices, so a triangle can span two subparts and a run's
/// last `n % 3` indices draw nothing. `indices` holds the section's
/// indices from the subparts' lowest to their highest, verbatim; `spans`
/// each subpart's first index (from the lowest) and count.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListedSubparts {
    pub indices: Vec<u16>,
    pub spans: Vec<(u32, u32)>,
}

/// The subparts of `part` (a section's part, over the section's `indices`
/// and `subparts`) as [`LitSubparts`]: each decoded alone in the part's
/// topology, and a strip part's also as the list draw reads them
/// ([`ListedSubparts`]). `None` when it has none, when one does not lie
/// in the indices, or when a
/// list part's subpart is not whole triangles (the guest joins
/// index-contiguous chosen subparts into one list, which would then cut
/// its triangles differently).
pub fn lit_subparts(
    indices: &[u16], subparts: &[tags::geometry::Subpart], part: &tags::geometry::Part,
) -> Option<LitSubparts> {
    let count = usize::from(part.subpart_count);
    if count == 0 {
        return None;
    }
    let first = usize::from(part.first_subpart);
    let list = part.is_triangle_list();
    let mut triangles = Vec::with_capacity(count);
    let mut spans = Vec::with_capacity(count);
    for sub in subparts.get(first..first + count)? {
        let start = usize::from(sub.first_index);
        let run = indices.get(start..start + usize::from(sub.index_count))?;
        if list && run.len() % 3 != 0 {
            return None;
        }
        triangles.push(if list { tags::geometry::list_triangles(run) } else { tags::geometry::strip_triangles(run) });
        spans.push((start, run.len()));
    }
    let listed = (!list).then(|| {
        let low = spans.iter().map(|&(start, _)| start).min().unwrap_or(0);
        let high = spans.iter().map(|&(start, n)| start + n).max().unwrap_or(low);
        ListedSubparts {
            indices: indices[low..high].to_vec(),
            spans: spans.iter().map(|&(start, n)| ((start - low) as u32, n as u32)).collect(),
        }
    });
    Some(LitSubparts { first: part.first_subpart, triangles, listed })
}

/// A strip `part`'s indices (over the section's `indices`) decoded as a
/// list, as the emitter draws them for a record without bit 9
/// ([`LitSection::listed`]): D3D's list of `n` indices is its `n / 3`
/// whole triangles. `None` for a list part, or one whose range does not
/// lie in the indices.
pub fn lit_listed(indices: &[u16], part: &tags::geometry::Part) -> Option<Vec<[u16; 3]>> {
    if part.is_triangle_list() {
        return None;
    }
    Some(tags::geometry::list_triangles(indices.get(part.index_range())?))
}

/// A material the lit build takes: resolved, its shader values, and its
/// instance's animated properties (`shad +0x3c`, what its passes'
/// animated constants read; [`crate::layer_pass::instance_properties`]).
pub struct LitMaterial {
    pub material: tags_material::Material,
    pub shader: ShaderValues,
    pub properties: Vec<tags::shader::AnimatedProperty>,
}

/// Resolve state bindings that use only the shader instance once, before
/// compiling its section variants. The effective writes stay on the pass
/// for the live device-state checks at the layer call.
fn instance_states<'a>(
    imp: &'a tags_material::ResolvedImplementation, inputs: &tags_material::EngineInputs,
) -> Result<std::borrow::Cow<'a, tags_material::ResolvedImplementation>, String> {
    if imp.engine_render_states.is_empty() && imp.engine_stage_states.is_empty() {
        return Ok(std::borrow::Cow::Borrowed(imp));
    }
    let states = crate::engine_states::apply_static(imp, inputs).map_err(|e| format!("engine states: {e:?}"))?;
    let mut resolved = imp.clone();
    resolved.render_states = states.render_states;
    resolved.stage_states = states.stage_states;
    resolved.engine_render_states.clear();
    resolved.engine_stage_states.clear();
    Ok(std::borrow::Cow::Owned(resolved))
}

/// The camouflage pass writes its blend colour from the object's engine inputs.
fn layer_instance_states<'a>(
    layer: u8, imp: &'a tags_material::ResolvedImplementation, inputs: &tags_material::EngineInputs,
) -> Result<(std::borrow::Cow<'a, tags_material::ResolvedImplementation>, Option<Arc<object_state::LayerBlendColor>>), String> {
    if layer != CAMO_LAYER || imp.engine_render_states.is_empty() {
        return Ok((instance_states(imp, inputs)?, None));
    }
    let mut remaining = imp.clone();
    let blend = object_state::LayerBlendColor::take(&mut remaining)?.map(Arc::new);
    let resolved = instance_states(&remaining, inputs)?.into_owned();
    Ok((std::borrow::Cow::Owned(resolved), blend))
}

/// What [`lit_model`] built: the input to upload, the materials taken,
/// those refused with the reason, and the implementations (bit `n`) every
/// taken material has (an object whose records draw another stays on D3D).
#[derive(Default)]
pub struct LitBuild {
    pub input: LitModelInput,
    pub taken: Vec<u16>,
    pub refused: Vec<(u16, String)>,
    /// Layer-3 implementations left out of a taken material: material,
    /// implementation and why.
    pub implementation_refused: Vec<(u16, usize, String)>,
    pub implementations: u8,
    /// The world layers' implementations ([`OBJECT_LAYERS`]) that did not
    /// compile: material, layer and why. Their items keep their D3D draws.
    pub layer_refused: Vec<(u16, u8, String)>,
}

/// The programs compiled for a list of sections: each distinct program
/// once, and per section its program's place in `programs` and its buffer.
/// Sections whose vertex program, semantics and streams are alike compile
/// to the same program, which they share.
#[derive(Default)]
struct SectionPrograms {
    programs: Vec<LitProgramInput>,
    slots: Vec<(usize, usize)>,
}

/// What a section's program is compiled from besides its material and
/// implementation: the vertex microcode, its input semantics and the
/// section's own streams.
type ProgramKey = (Vec<u8>, Vec<u16>, Vec<Vec<StreamElement>>);

/// What a `vrtx` gives a section: its program for the section's
/// classification and that classification's input semantics.
pub type VertexSource<'s> = dyn FnMut(map::TagId, u16, u8) -> Result<(Vec<u8>, Vec<u16>), String> + 's;

pub use crate::stage_images::StageSource;

/// Builds the lit parts of `sections` for `materials` (model-local
/// material -> what it draws with): per material, each implementation of
/// its layer-3 pass (the record picks one, `0x0004cc70`) compiled for
/// every section it is in, through the declaration the game would build
/// there (with `engine`'s textures for the stages that sample the
/// normalization cube or the lightmap, `engine.lightmap` being uniform),
/// and where the section's streams leave its inputs out, over the
/// streams a structure-lit record's draw adds ([`LitPart::structure_lit`]);
/// an implementation that fails anywhere is left out. A material
/// none of whose implementations compiles is refused, with the reasons;
/// one in no drawn section is neither taken nor refused. Each part
/// independently matches the implementation in its sorted dispatch.
pub fn lit_model(
    sections: &[LitSection<'_>],
    materials: &HashMap<u16, LitMaterial>,
    formats: &StreamFormats,
    engine: &EngineStages,
    vertex: &mut VertexSource<'_>,
    image: &mut dyn StageSource,
) -> LitBuild {
    // A Halo 1 level's models: layer 3's cube reflections read the probe.
    let _live_cubes = crate::object_program::live_cubes_scope(engine.live_cubes);
    let mut out = LitBuild { implementations: u8::MAX, ..LitBuild::default() };
    // (section, declaration) -> buffer.
    let mut buffers: HashMap<(u16, Vec<Element>), usize> = HashMap::new();
    let lists = section_lists(sections, |m| materials.contains_key(&m));
    let mut ids: Vec<u16> = materials.keys().copied().collect();
    ids.sort_unstable();
    // Layer 3 at every shader level the material has: an item draws the
    // level its `+0x15` names (`0x0001bf50`), and a level's pass can be
    // another pass altogether (the dervish's level 0 is `lightmap_env`
    // over layer 1's depth, its later levels `lightmap_tex_env_clamped`
    // writing their own). A level whose pass is the nearest lower level's
    // makes no part of its own ([`part_at`]).
    let mut work: Vec<(u16, usize)> = Vec::new();
    for &m in &ids {
        work.push((m, 0));
        let material = &materials[&m].material;
        let levels = object_layer3_levels(material);
        for (i, &level) in levels.iter().enumerate().filter(|&(_, &l)| l > 0) {
            let lower = levels[..i].last().and_then(|&l| object_layer3_at(material, l).ok());
            if object_layer3_at(material, level).ok().is_some_and(|p| Some(p) == lower) {
                continue;
            }
            work.push((m, level));
        }
    }
    for (m, level) in work {
        let lit = &materials[&m];
        // A shader a material look names compiles with its gains
        // (docs/engine/native-render/material-look.md).
        let _shine = crate::material_look::shine_scope(crate::material_look::shine_of(lit.material.shader));
        let pass = match object_layer3_at(&lit.material, level) {
            Ok(p) => p,
            Err(e) if level == 0 => {
                out.refused.push((m, e));
                continue;
            }
            Err(e) => {
                out.layer_refused.push((m, crate::look::LIGHTMAP_LAYER as u8, e));
                continue;
            }
        };
        // The material's parts: (section, part, index range, subparts,
        // the range as a list).
        let parts: Vec<MaterialPart<'_, '_>> = material_parts(sections, &lists, m);
        if parts.is_empty() {
            continue;
        }
        // Compiled once per section: its parts share the programs.
        let mut secs: Vec<&LitSection<'_>> = Vec::new();
        for (s, _, _, _, _) in &parts {
            if !secs.iter().any(|x| x.index == s.index) {
                secs.push(s);
            }
        }
        let mut per: Vec<[Option<(usize, usize)>; IMPLEMENTATIONS]> = (0..secs.len()).map(|_| Default::default()).collect();
        // The structure-lit programs ([`LitPart::structure_lit`]), where
        // the section's own streams leave an implementation's inputs out.
        let mut lit_per: Vec<[Option<(usize, usize)>; IMPLEMENTATIONS]> = (0..secs.len()).map(|_| Default::default()).collect();
        let mut mask = 0u8;
        let mut reasons = Vec::new();
        for imp in pass.implementations.iter().filter(|i| i.index < IMPLEMENTATIONS) {
            let n = imp.index;
            // Buffers made for an implementation that fails later stay
            // unused.
            // `structure_lit`: the streams a structure-lit record's draw
            // adds after the section's own (`0x0004d2e4`..`0x0004d362`,
            // `scene_extract::layout::structure_lit`), the vertex colour
            // (type `0x2e`, semantic 14) and the lighting vector (type
            // `0x30`, semantic 8), which the plan gathers per draw from the
            // record's lightmap placement
            // ([`LitObjects::fill_structure_lit`]). The buffer stays the
            // section's registers alone.
            let mut compile = |structure_lit: bool| -> Result<SectionPrograms, String> {
                let resolved = instance_states(imp, &lit.material.inputs)?;
                let imp = resolved.as_ref();
                let vs = imp.vertex_shader.ok_or_else(|| format!("implementation {n} has no vertex program"))?;
                let mut got = SectionPrograms::default();
                let mut made: HashMap<ProgramKey, usize> = HashMap::new();
                for s in &secs {
                    let own = s
                        .streams
                        .iter()
                        .map(|t| t.map_or(Ok(Vec::new()), |(kind, _)| formats.elements(kind)))
                        .collect::<Result<Vec<_>, _>>()?;
                    let mut streams = own.clone();
                    let data: Vec<Option<StreamData<'_>>> = s.streams.iter().map(|t| t.map(|(_, d)| d)).collect();
                    if structure_lit {
                        streams.extend(structure_lit_streams(formats)?);
                    }
                    let (microcode, semantics) = vertex(vs, s.geometry, s.influences).map_err(|e| format!("section {}: {e}", s.index))?;
                    let full = declaration(&semantics, &streams);
                    let decl: Vec<Element> = full.iter().filter(|e| e.stream < own.len()).cloned().collect();
                    // Sections of one classification compile to the same
                    // program: one copy serves them all.
                    let program_key = (microcode.clone(), semantics.clone(), own.clone());
                    let mut compiled = None;
                    if !made.contains_key(&program_key) {
                    let mut c = object_pass_shaped(pass.pass, imp, &lit.properties, &microcode, registers(&full), input_fetch(&full), engine.lightmap.is_some(), &mut |b, i| image.dimension(b, i))
                        .map_err(|e| format!("section {} implementation {n}: {}", s.index, name_unsupplied(e, &semantics, registers(&full))))?;
                    if structure_lit {
                        c.prt = Some(PrtInput {
                            semantics: semantics.clone(),
                            streams: own.clone(),
                            registers: full.iter().filter(|e| e.stream >= own.len()).map(|e| e.register).collect(),
                            provided: registers(&full),
                            fetch: input_fetch(&full),
                            last_constant: None,
                        });
                    }
                    compiled = Some(c);
                    }
                    let key = (s.index, decl);
                    let buffer = match buffers.get(&key) {
                        Some(&b) => b,
                        None => {
                            let vertices = gather(&key.1, &data, s.vertex_count).map_err(|e| format!("section {}: {e}", s.index))?;
                            out.input.buffers.push(LitBufferInput {
                                registers: key.1.iter().map(|e| e.register).collect(),
                                formats: key.1.iter().map(|e| e.format).collect(),
                                vertices,
                                indices: lists[&s.index].0.clone(),
                            });
                            buffers.insert(key, out.input.buffers.len() - 1);
                            out.input.buffers.len() - 1
                        }
                    };
                    let program = if let Some(&program) = made.get(&program_key) {
                        program
                    } else {
                        let compiled = compiled.expect("compiled when not made");
                        let mut images: [Option<Image>; 4] = Default::default();
                        let mut layered: [Option<crate::light_gpu::LayeredImage>; 4] = Default::default();
                        let mut frames: [Vec<Image>; 4] = Default::default();
                        let mut layered_frames: [Vec<crate::light_gpu::LayeredImage>; 4] = Default::default();
                        for (k, d) in compiled.program.dims.iter().enumerate() {
                            if d.is_none() {
                                continue;
                            }
                            if compiled.normalization[k] {
                                if !engine.normalization {
                                    return Err(format!("implementation {n} stage {k} samples the normalization cube, which does not load"));
                                }
                                continue;
                            }
                            if compiled.texaccum[k] {
                                if !engine.texaccum {
                                    return Err(format!("implementation {n} stage {k} samples the texture accumulation target, which the host does not bind"));
                                }
                                continue;
                            }
                            if compiled.view[k] {
                                return Err(format!("implementation {n} stage {k} samples the view's own target, which layer 3's draw does not copy"));
                            }
                            if compiled.scene_copy[k] {
                                return Err(format!("implementation {n} stage {k} samples the scene copy, which layer 3's draw does not make"));
                            }
                            if compiled.camera[k] {
                                if !engine.camera {
                                    return Err(format!("implementation {n} stage {k} samples the texture camera's picture, which the host does not bind"));
                                }
                                continue;
                            }
                            if compiled.weapon_screen[k] {
                                if !engine.weapon_screen {
                                    return Err(format!("implementation {n} stage {k} samples the weapon screen (target 0x10), which the host binds only in the first person"));
                                }
                                continue;
                            }
                            if compiled.program.stages[k] == Stage::Lightmap {
                                images[k] = engine.lightmap.clone();
                                continue;
                            }
                            let Stage::Bitmap { bitmap, image: i } = compiled.program.stages[k] else {
                                return Err(format!("implementation {n} stage {k} samples no bitmap"));
                            };
                            bitmap_stage(&compiled, k, bitmap, i, &mut *image, &mut images, &mut layered, &mut frames, &mut layered_frames)
                                .map_err(|e| format!("implementation {n} {e}"))?;
                        }
                        got.programs.push(LitProgramInput { source_map: None, pass: compiled, images, layered, frames, layered_frames, uploaded: Default::default() });
                        made.insert(program_key, got.programs.len() - 1);
                        got.programs.len() - 1
                    };
                    got.slots.push((program, buffer));
                }
                Ok(got)
            };
            match compile(false) {
                Ok(got) => {
                    mask |= 1 << n;
                    let base = out.input.programs.len();
                    out.input.programs.extend(got.programs);
                    for (slot, (program, buffer)) in per.iter_mut().zip(got.slots) {
                        slot[n] = Some((base + program, buffer));
                    }
                }
                // The base refused: an implementation whose programs read
                // the registers only a structure-lit record's draw supplies
                // compiles over the streams that draw adds, for the records
                // that are structure-lit. A record that is not draws
                // nothing with it, as the game's stream setup fails for it
                // (`0x0004d5a5`).
                Err(e) => match compile(true) {
                    Ok(got) => {
                        mask |= 1 << n;
                        let base = out.input.programs.len();
                        out.input.programs.extend(got.programs);
                        for (slot, (program, buffer)) in lit_per.iter_mut().zip(got.slots) {
                            slot[n] = Some((base + program, buffer));
                        }
                    }
                    Err(lit) => reasons.push((n, implementation_reason(e, lit))),
                },
            }
        }
        let declared = pass.implementations.len();
        for (n, e) in &reasons {
            if level == 0 && mask != 0 && model_draws_implementation(*n, declared) {
                out.implementation_refused.push((m, *n, e.clone()));
            }
        }
        if mask == 0 {
            let why = level_refusal(&reasons, declared);
            if level == 0 {
                out.refused.push((m, why));
                continue;
            }
            // A later level that compiled nothing still makes its parts,
            // with no program: an item at that level plans no draw and
            // says so, rather than drawing the lower level's pass.
            out.layer_refused.push((m, crate::look::LIGHTMAP_LAYER as u8, format!("level {level}: {why}")));
        }
        let mut by_section: Vec<[Option<(usize, usize)>; IMPLEMENTATIONS]> = Vec::with_capacity(secs.len());
        let mut lit_by_section: Vec<[Option<(usize, usize)>; IMPLEMENTATIONS]> = Vec::with_capacity(secs.len());
        for (slots, lit_slots) in per.into_iter().zip(lit_per) {
            by_section.push(slots);
            lit_by_section.push(lit_slots);
        }
        for (s, part, indices, subparts, listed) in parts {
            let k = secs.iter().position(|x| x.index == s.index).expect("listed above");
            let implementations = by_section[k];
            let structure_lit = lit_by_section[k];
            out.input.parts.push(LitPart {
                section: s.index,
                part,
                level: level as u8,
                decompression: s.decompression,
                shader_tag: lit.material.shader.0,
                shader: lit.shader,
                indices,
                implementations,
                structure_lit,
                declared: pass.implementations.len(),
                subparts,
                listed,
            });
        }
        // The material counts as taken by its first level; a later level
        // is another pass of the same material over the same parts.
        if level == 0 {
            out.taken.push(m);
            out.implementations &= mask;
        }
    }
    if out.taken.is_empty() {
        out.implementations = 0;
    }
    // The first reason each material's layer did not compile, for the
    // plan to name.
    for (m, layer, why) in &out.layer_refused {
        if let Some(lit) = materials.get(m) {
            out.input.layer_refused.entry((*layer, lit.material.shader.0)).or_insert_with(|| why.clone());
        }
    }
    compile_layers(sections, &lists, ids.into_iter().map(|m| (m, &materials[&m])),
        formats, engine, vertex, image, &mut buffers, &mut out);
    out
}

type Listed = (u16, u8, Range<u32>, Option<SubpartRanges>, Option<Range<u32>>);
type SectionLists = HashMap<u16, (Vec<u32>, Vec<Listed>)>;

fn section_lists(sections: &[LitSection<'_>], include: impl Fn(u16) -> bool) -> SectionLists {
    // Per section, its lit parts' triangles in one list: (material, part,
    // range, subpart ranges, the range as a list), one per part (a record
    // draws one part), each part's subparts and list after it.
    let mut lists = SectionLists::new();
    for s in sections {
        let mut list = Vec::new();
        let mut ranges = Vec::new();
        for (part, material, triangles) in &s.parts {
            if !include(*material) {
                continue;
            }
            let start = list.len() as u32;
            list.extend(triangles.iter().flatten().map(|&i| u32::from(i)));
            let whole = start..list.len() as u32;
            let subparts = s.subparts.get(part).map(|sub| {
                let ranges = sub
                    .triangles
                    .iter()
                    .map(|t| {
                        let start = list.len() as u32;
                        list.extend(t.iter().flatten().map(|&i| u32::from(i)));
                        start..list.len() as u32
                    })
                    .collect();
                // A strip part's subparts as the list draw reads them,
                // verbatim after their own triangles.
                let listed = sub.listed.as_ref().map(|l| {
                    let start = list.len() as u32;
                    list.extend(l.indices.iter().map(|&i| u32::from(i)));
                    ListedRanges { indices: start..list.len() as u32, spans: l.spans.clone() }
                });
                SubpartRanges { first: sub.first, ranges, listed }
            });
            let listed = s.listed.get(part).map(|t| {
                let start = list.len() as u32;
                list.extend(t.iter().flatten().map(|&i| u32::from(i)));
                start..list.len() as u32
            });
            ranges.push((*material, *part, whole, subparts, listed));
        }
        lists.insert(s.index, (list, ranges));
    }
    lists
}

/// Overrides all draw the same parts. Build their entire index list once
/// and gather each (section, declaration) once across the shaders. The
/// base can have a different index list, so it keeps its own buffers.
pub fn lit_overrides<'a>(
    sections: &[LitSection<'_>],
    overrides: impl IntoIterator<Item = &'a LitMaterial>,
    formats: &StreamFormats,
    engine: &EngineStages,
    vertex: &mut VertexSource<'_>,
    image: &mut dyn StageSource,
) -> LitModelInput {
    let _live_cubes = crate::object_program::live_cubes_scope(engine.live_cubes);
    let mut out = LitBuild::default();
    let lists = section_lists(sections, |m| m == OVERRIDE_MATERIAL);
    compile_layers(sections, &lists, overrides.into_iter().map(|lit| (OVERRIDE_MATERIAL, lit)),
        formats, engine, vertex, image, &mut HashMap::new(), &mut out);
    out.input
}

fn compile_layers<'a>(
    sections: &[LitSection<'_>],
    lists: &SectionLists,
    materials: impl Iterator<Item = (u16, &'a LitMaterial)>,
    formats: &StreamFormats,
    engine: &EngineStages,
    vertex: &mut VertexSource<'_>,
    image: &mut dyn StageSource,
    buffers: &mut HashMap<(u16, Vec<Element>), usize>,
    out: &mut LitBuild,
) {
    // The world layers besides 3: each pass's implementations compiled
    // per section as layer 3's are, over the same buffers, without the
    // lightmap's stream (the draw adds it only in layer 3).
    for (m, lit) in materials {
        let refused = out.layer_refused.len();
        let parts = material_parts(sections, lists, m);
        if parts.is_empty() {
            continue;
        }
        let mut secs: Vec<&LitSection<'_>> = Vec::new();
        for (s, _, _, _, _) in &parts {
            if !secs.iter().any(|x| x.index == s.index) {
                secs.push(s);
            }
        }
        for layer in OBJECT_LAYERS {
            // Every level: an item draws the level its `+0x15` names.
            for level in object_layer_levels(&lit.material, layer) {
                let Ok(passes) = object_layer_passes(&lit.material, layer, level) else { continue };
                let at = if level == 0 { String::new() } else { format!("level {level} ") };
                let mut per: Vec<Vec<LitLayerPass>> = secs.iter().map(|_| vec![LitLayerPass::default(); passes.len()]).collect();
                let mut drawn = false;
                for (k, pass) in passes.iter().enumerate() {
                    for slot in per.iter_mut() {
                        slot[k].count = pass.implementations.len();
                    }
                    for (n, imp) in pass.implementations.iter().enumerate().take(IMPLEMENTATIONS) {
                        if imp.vertex_shader.is_none() {
                            for slot in per.iter_mut() {
                                slot[k].empty |= 1 << n;
                            }
                            continue;
                        }
                        let (resolved, blend_color) = match layer_instance_states(layer, imp, &lit.material.inputs) {
                            Ok(resolved) => resolved,
                            Err(e) => {
                                out.layer_refused.push((m, layer, format!("{at}pass {k} implementation {n}: {e}")));
                                continue;
                            }
                        };
                        let imp = resolved.as_ref();
                        let index_list = |s: u16| lists[&s].0.clone();
                        let compiled = compile_layer_sections(
                            None, pass.pass, imp, &lit.properties, &secs, formats, engine, layer, &mut *vertex, &mut *image, buffers,
                            &mut out.input.buffers, &index_list, blend_color.clone(),
                        );
                        match compiled {
                            Ok(got) => {
                                let base = out.input.programs.len();
                                out.input.programs.extend(got.programs);
                                for (slot, (program, buffer)) in per.iter_mut().zip(got.slots) {
                                    slot[k].implementations[n] = Some((base + program, buffer));
                                }
                                drawn = true;
                            }
                            Err(e) => {
                                for slot in per.iter_mut() {
                                    slot[k].refused[n] = Some(e.clone());
                                }
                                out.layer_refused.push((m, layer, format!("{at}pass {k} implementation {n}: {e}")));
                            }
                        }
                        // Layer 5's variant for an object whose model has a PRT
                        // block: the same pass over the section's streams and
                        // the PRT stream ([`PrtInput`]).
                        if layer == PRT_LAYER {
                            let compiled = formats.elements(PRT_STREAM).and_then(|prt| {
                                compile_layer_sections(
                                    Some(prt.as_slice()), pass.pass, imp, &lit.properties, &secs, formats, engine, layer, &mut *vertex, &mut *image,
                                    buffers, &mut out.input.buffers, &index_list, None,
                                )
                            });
                            match compiled {
                                Ok(got) => {
                                    let base = out.input.programs.len();
                                    out.input.programs.extend(got.programs);
                                    for (slot, (program, buffer)) in per.iter_mut().zip(got.slots) {
                                        slot[k].prt[n] = Some((base + program, buffer));
                                    }
                                    drawn = true;
                                }
                                Err(e) => {
                                    for slot in per.iter_mut() {
                                        slot[k].prt_refused[n] = Some(e.clone());
                                    }
                                    out.layer_refused.push((m, layer, format!("{at}pass {k} implementation {n} with the PRT stream: {e}")));
                                }
                            }
                        }
                    }
                }
                if !drawn {
                    continue;
                }
                for (s, part, indices, subparts, listed) in &parts {
                    let k = secs.iter().position(|x| x.index == s.index).expect("listed above");
                    out.input.layers.push(LitLayerPart {
                        layer,
                        level: level as u8,
                        section: s.index,
                        part: *part,
                        decompression: s.decompression,
                        shader_tag: lit.material.shader.0,
                        shader: lit.shader,
                        indices: indices.clone(),
                        subparts: subparts.clone(),
                        listed: listed.clone(),
                        passes: per[k].clone(),
                    });
                }
            }
        }
        for (_, layer, why) in &out.layer_refused[refused..] {
            out.input.layer_refused.entry((*layer, lit.material.shader.0)).or_insert_with(|| why.clone());
        }
    }
}

/// A material's part in [`lit_model`]'s lists: its section, its index
/// among the section's parts, its index range, its subparts' and its range
/// as a list.
type MaterialPart<'s, 'a> = (&'s LitSection<'a>, u8, Range<u32>, Option<SubpartRanges>, Option<Range<u32>>);

/// Material `m`'s parts in `lists` (by section: the section's index list
/// and its parts' ranges), in `sections`' order.
fn material_parts<'s, 'a>(
    sections: &'s [LitSection<'a>],
    lists: &SectionLists,
    m: u16,
) -> Vec<MaterialPart<'s, 'a>> {
    sections
        .iter()
        .flat_map(|s| {
            lists[&s.index].1.iter().filter(move |r| r.0 == m).map(move |r| (s, r.1, r.2.clone(), r.3.clone(), r.4.clone()))
        })
        .collect()
}

/// One implementation of a world layer's pass (`pass` its tag)
/// compiled for every section in `secs` through the declaration the game
/// builds there ([`object_layer_pass`]), each section's buffer for that
/// declaration made once over `buffers` (its indices the section's list,
/// `index_list`), with its stages' images; the first failure, as the
/// reason the implementation is left out. A stage sampling the view's own
/// target compiles only for a sorted layer that copies it (bound per encode,
/// [`LitObjects::view_copy`]).
///
/// With `prt` (layer 5, the PRT stream's format), the declaration has the
/// PRT stream after the section's, as the stream setup `0x0001c8c0` adds
/// it: the buffer holds the section's registers only, and the program
/// carries the PRT stream's ([`PrtInput`]), which the draw gathers from
/// guest memory ([`LitObjects::fill_prt`]), and the highest PRT constant
/// it reads ([`prt_constant_read`]). Without it the program reads its
/// constants as an item without a PRT stream leaves them, as in the
/// other layers.
#[allow(clippy::too_many_arguments)]
fn compile_layer_sections(
    prt: Option<&[StreamElement]>,
    pass: map::TagId,
    imp: &tags_material::ResolvedImplementation,
    properties: &[tags::shader::AnimatedProperty],
    secs: &[&LitSection<'_>],
    formats: &StreamFormats,
    engine: &EngineStages,
    layer: u8,
    vertex: &mut VertexSource<'_>,
    image: &mut dyn StageSource,
    buffers: &mut HashMap<(u16, Vec<Element>), usize>,
    out: &mut Vec<LitBufferInput>,
    index_list: &dyn Fn(u16) -> Vec<u32>,
    blend_color: Option<Arc<crate::object_state::LayerBlendColor>>,
) -> Result<SectionPrograms, String> {
    let vs = imp.vertex_shader.ok_or("no vertex program")?;
    let mut got = SectionPrograms { programs: Vec::new(), slots: Vec::with_capacity(secs.len()) };
    let mut made: HashMap<ProgramKey, usize> = HashMap::new();
    for s in secs {
        let streams = s
            .streams
            .iter()
            .map(|t| t.map_or(Ok(Vec::new()), |(kind, _)| formats.elements(kind)))
            .collect::<Result<Vec<_>, _>>()?;
        let data: Vec<Option<StreamData<'_>>> = s.streams.iter().map(|t| t.map(|(_, d)| d)).collect();
        let (microcode, semantics) = vertex(vs, s.geometry, s.influences).map_err(|e| format!("section {}: {e}", s.index))?;
        let last_constant = match prt {
            Some(_) => {
                let program = shaders::vsh::Program::parse(&microcode).map_err(|e| format!("section {}: vertex program: {e:?}", s.index))?;
                prt_constant_read(&program)
            }
            None => None,
        };
        let mut all = streams.clone();
        if let Some(p) = prt {
            all.push(p.to_vec());
        }
        let full = declaration(&semantics, &all);
        let program_key = (microcode.clone(), semantics.clone(), streams.clone());
        let compiled = if made.contains_key(&program_key) {
            None
        } else {
        // A read of `c[18]` the pass does not set compiles in every layer:
        // the draw takes the row the layer's entry carries to it
        // ([`MaterialConstant18::apply`]), or is refused at the plan.
        let mut compiled = object_layer_pass_in(layer, pass, imp, properties, &microcode, registers(&full), input_fetch(&full), prt.is_some(), &mut |b, i| image.dimension(b, i))
            .map_err(|e| format!("section {}: {}", s.index, name_unsupplied(e, &semantics, registers(&full))))?;
        if prt.is_some() {
            compiled.prt = Some(PrtInput {
                semantics: semantics.clone(),
                streams: streams.clone(),
                registers: full.iter().filter(|e| e.stream == streams.len()).map(|e| e.register).collect(),
                provided: registers(&full),
                fetch: input_fetch(&full),
                last_constant,
            });
        }
        if blend_color.is_some() {
            compiled.blend_color = blend_color.clone();
        }
        Some(compiled)
        };
        let decl: Vec<Element> = full.into_iter().filter(|e| e.stream < streams.len()).collect();
        let key = (s.index, decl);
        let buffer = match buffers.get(&key) {
            Some(&b) => b,
            None => {
                let vertices = gather(&key.1, &data, s.vertex_count).map_err(|e| format!("section {}: {e}", s.index))?;
                out.push(LitBufferInput {
                    registers: key.1.iter().map(|e| e.register).collect(),
                    formats: key.1.iter().map(|e| e.format).collect(),
                    vertices,
                    indices: index_list(s.index),
                });
                buffers.insert(key, out.len() - 1);
                out.len() - 1
            }
        };
        let program = if let Some(&program) = made.get(&program_key) {
            program
        } else {
            let compiled = compiled.expect("compiled when not made");
            let mut images: [Option<Image>; 4] = Default::default();
            let mut layered: [Option<crate::light_gpu::LayeredImage>; 4] = Default::default();
            let mut frames: [Vec<Image>; 4] = Default::default();
            let mut layered_frames: [Vec<crate::light_gpu::LayeredImage>; 4] = Default::default();
            for (k, d) in compiled.program.dims.iter().enumerate() {
                if d.is_none() {
                    continue;
                }
                if compiled.normalization[k] {
                    if !engine.normalization {
                        return Err(format!("stage {k} samples the normalization cube, which does not load"));
                    }
                    continue;
                }
                if compiled.texaccum[k] {
                    if !engine.texaccum {
                        return Err(format!("stage {k} samples the texture accumulation target, which the host does not bind"));
                    }
                    continue;
                }
                if compiled.view[k] {
                    if !engine.view || !OVERRIDE_LAYERS.contains(&layer) {
                        return Err(format!("stage {k} samples the view's own target, which the host copies only for the sorted handlers' layers"));
                    }
                    continue;
                }
                if compiled.scene_copy[k] {
                    if !engine.scene_copy || !OVERRIDE_LAYERS.contains(&layer) {
                        return Err(format!("stage {k} samples the scene copy, which the host makes only for the sorted handlers' layers"));
                    }
                    continue;
                }
                if compiled.camera[k] {
                    if !engine.camera || layer != 3 {
                        return Err(format!("stage {k} samples the texture camera's picture, which the host binds only in layer 3"));
                    }
                    continue;
                }
                if compiled.weapon_screen[k] {
                    if !engine.weapon_screen {
                        return Err(format!("stage {k} samples the weapon screen (target 0x10), which the host binds only in the first person"));
                    }
                    continue;
                }
                let Stage::Bitmap { bitmap, image: i } = compiled.program.stages[k] else {
                    return Err(format!("stage {k} samples no bitmap"));
                };
                bitmap_stage(&compiled, k, bitmap, i, &mut *image, &mut images, &mut layered, &mut frames, &mut layered_frames)?;
            }
            got.programs.push(LitProgramInput { source_map: None, pass: compiled, images, layered, frames, layered_frames, uploaded: Default::default() });
            made.insert(program_key, got.programs.len() - 1);
            got.programs.len() - 1
        };
        got.slots.push((program, buffer));
    }
    Ok(got)
}

#[cfg(test)]
// The tests name one-range draws as literal lists of ranges.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;
    use crate::object_program::object_pass;

    #[test]
    fn a_value_asked_for_by_many_threads_is_made_once() {
        let table = Arc::new(MadeOnce::<u32, u32>::default());
        let makes = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let threads: Vec<_> = (0..8).map(|_| {
            let (table, makes) = (Arc::clone(&table), Arc::clone(&makes));
            std::thread::spawn(move || {
                let (value, made) = table.get_or_make(7, || {
                    makes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    99
                });
                (value, made)
            })
        }).collect();
        let results: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
        assert!(results.iter().all(|(value, _)| *value == 99), "every asker takes the one value");
        assert_eq!(results.iter().filter(|(_, made)| *made).count(), 1, "one asker made it");
        assert_eq!(makes.load(std::sync::atomic::Ordering::Relaxed), 1);
        let (other, made) = table.get_or_make(8, || 5);
        assert_eq!((other, made), (5, true), "another key is its own value");
    }

    /// A resident program is what a model holds thousands of: its inline
    /// size is what its table costs per entry (a rigid program the pass
    /// does not have is a pointer, not 3.4 KB).
    #[test]
    fn an_appended_model_does_not_keep_a_buffer_the_base_holds() {
        let buffer = |vertices: u8| LitBufferInput { registers: vec![0], formats: vec![Attribute::Float(4)], vertices: vec![[vertices; SLOT]; 3], indices: vec![0, 1, 2] };
        let part = |buffer: usize| LitLayerPart {
            layer: 18, level: 0, section: 0, part: 0, decompression: [[1.0; 4]; 3], shader_tag: 1, shader: ShaderValues::default(),
            indices: 0..3, subparts: None, listed: None,
            passes: vec![LitLayerPass { count: 1, implementations: { let mut i = [None; IMPLEMENTATIONS]; i[0] = Some((0, buffer)); i }, ..Default::default() }],
        };
        let mut base = LitModelInput { buffers: vec![buffer(1)], ..Default::default() };
        let theirs = LitModelInput { buffers: vec![buffer(2), buffer(1)], layers: vec![part(0), part(1)], ..Default::default() };
        base.append(theirs);
        assert_eq!(base.buffers.len(), 2, "the equal buffer is the base's");
        assert_eq!(base.layers[0].passes[0].implementations[0], Some((0, 1)));
        assert_eq!(base.layers[1].passes[0].implementations[0], Some((0, 0)));
    }

    #[test]
    fn a_program_entry_stays_small() {
        assert_eq!(std::mem::size_of::<Option<Box<crate::program::RigidProgram>>>(), 8);
        assert!(std::mem::size_of::<crate::program::MaterialProgram>() <= 6000, "{}", std::mem::size_of::<crate::program::MaterialProgram>());
        assert!(std::mem::size_of::<LitProgram>() <= 8000, "{}", std::mem::size_of::<LitProgram>());
    }

    #[test]
    fn sections_of_one_classification_share_their_programs_and_keep_their_buffers() {
        use crate::object_program::tests::{lit, rigid_program};
        let mut bytes = Vec::new();
        for k in 0..3 {
            for v in [k as f32, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 1.0] {
                bytes.extend(v.to_le_bytes());
            }
        }
        let section = |index: u16| LitSection {
            index,
            geometry: 0,
            influences: 0,
            decompression: [[1.0; 4]; 3],
            streams: vec![Some((1, StreamData { bytes: &bytes, stride: 32 }))],
            vertex_count: 3,
            parts: vec![(0, 0, vec![[0, 1, 2]])],
            subparts: HashMap::new(),
            listed: HashMap::new(),
        };
        let opaque = |index: usize| {
            let mut imp = lit();
            imp.index = index;
            imp.render_states = vec![state(RenderStateType::AlphaBlendEnable, 0), state(RenderStateType::ZWriteEnable, 1)];
            imp
        };
        let materials = HashMap::from([(0, LitMaterial { material: material(vec![opaque(0), opaque(1)]), shader: ShaderValues::default(), properties: Vec::new() })]);
        let mut vertex = |_: map::TagId, _: u16, _: u8| Ok::<_, String>((rigid_program(), vec![0u16, 3, 2]));
        let mut image = |_: usize, _: map::TagId, _: u32| -> Option<Image> { None };
        let sections = [section(0), section(1), section(2)];
        let build = lit_model(&sections, &materials, &formats(), &EngineStages::default(), &mut vertex, &mut image);
        assert_eq!(build.input.parts.len(), 3);
        assert_eq!(build.input.programs.len(), 2, "one program per implementation, not per section and implementation");
        assert_eq!(build.input.buffers.len(), 3, "each section keeps its own indices");
        for n in 0..2 {
            let programs: Vec<usize> = build.input.parts.iter().map(|p| p.implementations[n].unwrap().0).collect();
            assert!(programs.windows(2).all(|w| w[0] == w[1]), "implementation {n}: {programs:?}");
        }
        let buffers: std::collections::HashSet<usize> = build.input.parts.iter().map(|p| p.implementations[0].unwrap().1).collect();
        assert_eq!(buffers.len(), 3);
        // A section of another classification compiles on its own.
        let mut other = |_: map::TagId, geometry: u16, _: u8| Ok::<_, String>((rigid_program(), vec![0u16, 3, 2 + u16::from(geometry != 0)]));
        let mixed = [section(0), LitSection { geometry: 1, ..section(1) }];
        let build = lit_model(&mixed, &materials, &formats(), &EngineStages::default(), &mut other, &mut image);
        assert_eq!(build.input.programs.len(), 4, "{:?}", build.refused);
    }

    /// A model's program sources are its tags' alone: built again (a
    /// fresh load, the pass memo cleared) they are the same text, so the
    /// shader cache (`shader_cache::module`, keyed by the source) parses
    /// each once per map. Nothing per frame, per object or per record
    /// (the frame path's lighting records, their window) is in them.
    #[test]
    fn a_models_program_sources_are_the_same_on_every_load() {
        use crate::object_program::tests::{lit, rigid_program};
        let mut bytes = Vec::new();
        for k in 0..3 {
            for v in [k as f32, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 1.0] {
                bytes.extend(v.to_le_bytes());
            }
        }
        let section = |index: u16| LitSection {
            index,
            geometry: 0,
            influences: 0,
            decompression: [[1.0; 4]; 3],
            streams: vec![Some((1, StreamData { bytes: &bytes, stride: 32 }))],
            vertex_count: 3,
            parts: vec![(0, 0, vec![[0, 1, 2]])],
            subparts: HashMap::new(),
            listed: HashMap::new(),
        };
        let opaque = |index: usize| {
            let mut imp = lit();
            imp.index = index;
            imp.render_states = vec![state(RenderStateType::AlphaBlendEnable, 0), state(RenderStateType::ZWriteEnable, 1)];
            imp
        };
        let materials = HashMap::from([(0, LitMaterial { material: material(vec![opaque(0), opaque(1)]), shader: ShaderValues::default(), properties: Vec::new() })]);
        let sources = || {
            crate::object_program::clear_pass_memo();
            let mut vertex = |_: map::TagId, _: u16, _: u8| Ok::<_, String>((rigid_program(), vec![0u16, 3, 2]));
            let mut image = |_: usize, _: map::TagId, _: u32| -> Option<Image> { None };
            let sections = [section(0), section(1), section(2)];
            let build = lit_model(&sections, &materials, &formats(), &EngineStages::default(), &mut vertex, &mut image);
            build.input.programs.iter().map(|p| p.pass.program.wgsl.clone()).collect::<Vec<_>>()
        };
        let first = sources();
        assert_eq!(first.len(), 2, "one program per implementation");
        assert!(first.iter().all(|s| !s.is_empty()));
        assert_eq!(sources(), first, "a second load of the model makes the same sources");
    }

    #[test]
    fn programs_with_one_module_share_one_source_copy() {
        let mut shared = Shared::default();
        let first = shared.intern_wgsl("fn vs_main() {}");
        let again = shared.intern_wgsl(&String::from("fn vs_main() {}"));
        let other = shared.intern_wgsl("fn fs_main() {}");
        assert!(Arc::ptr_eq(&first, &again), "an equal source is one allocation");
        assert!(!Arc::ptr_eq(&first, &other));
        assert_eq!(shared.wgsl_bytes.as_ref().unwrap().get(), (first.len() + other.len()) as u64);
    }
    use crate::object_lighting::Lighting;
    use gfx::state::RenderStateType;

    /// A kept compile error counts by its kind besides `not_compiled`, so
    /// one read of `render.scene` splits a layer's refusals by cause.
    #[test]
    fn a_kept_compile_error_names_its_kind() {
        let kind = |why: &str| LayerPlanRefusal::NotCompiled(why.into()).detail();
        for (why, expected) in [
            ("pass 0 implementation 0: section 0: vertex program reads c[69], which the object pass does not set", "constant"),
            ("pass 0 implementation 0: section 1: vertex program reads registers we do not supply (0x0400)", "input"),
            ("pass 0 implementation 0: section 0: animated constants: object_animation: ObjectAnimation { property: 1 }", "object_function"),
            ("pass 0 implementation 0: section 0: animated constants: wave: Wave { property: 0, wave: 9 }", "wave"),
            ("pass 0 implementation 0: section 2: pixel shader: stage 3: dot_rflct_spec needs a Cube texture, bound D2", "cube"),
            ("no layer 21 at level 0", "other"),
        ] {
            assert_eq!(kind(why), Some(format!("object_plan_not_compiled_{expected}")).as_deref(), "{why}");
        }
        assert_eq!(LayerPlanRefusal::Shader.detail(), None);
    }

    /// A refused input names the registers the section's declaration
    /// leaves out by semantic, and still counts as `input`.
    #[test]
    fn a_refused_input_names_its_semantics() {
        // `lightmap_pervertex`, skinned: v7 and v8 the structure's streams.
        let semantics = [0, 1, 2, 3, 4, 5, 6, 8, 14];
        let why = name_unsupplied("vertex program reads registers we do not supply (0x0180)".into(), &semantics, 0x7f);
        assert_eq!(
            why,
            "vertex program reads registers we do not supply (0x0180): v7 lighting vector, v8 vertex colour: only a structure-lit record's draw adds these"
        );
        assert_eq!(LayerPlanRefusal::NotCompiled(why).detail(), Some("object_plan_not_compiled_input"));
        let other = "vertex program reads c[29], which the object pass does not set".to_string();
        assert_eq!(name_unsupplied(other.clone(), &semantics, 0x7f), other);
    }

    #[test]
    fn prt_layout_changes_preserve_the_fourth_component() {
        use shaders::vsh::InputFetch as I;
        for (format, expected, fourth) in [
            (Attribute::PByte(3), I::Float, &[255][..]),
            (Attribute::NormShort(3), I::Float, &[255, 127][..]),
            (Attribute::Short(3), I::Int, &[1, 0][..]),
        ] {
            assert_eq!(prt_padding(format, expected).unwrap(), fourth);
        }
        assert!(prt_padding(Attribute::Float(2), I::Xyz1).unwrap().is_empty());
        assert!(prt_padding(Attribute::Float(4), I::Xyz1).is_err());
        assert!(prt_padding(Attribute::Short(3), I::Float).is_err());
    }

    #[test]
    fn a_packed_prt_triple_supplies_w_without_reading_the_next_attribute() {
        use shaders::vsh::InputFetch;
        let elements = [
            Element { stream: 0, register: 8, offset: 0, format: Attribute::PByte(3) },
            Element { stream: 0, register: 9, offset: 3, format: Attribute::PByte(1) },
        ];
        let fetch = [InputFetch::Float; 16];
        let vertices = gather_prt(&elements, &fetch, &[1, 2, 3, 4, 5, 6, 7, 8], 4, 2).unwrap();
        assert_eq!(&vertices[0][..4], &[1, 2, 3, 255]);
        assert_eq!(vertices[1][0], 4);
        assert_eq!(&vertices[2][..4], &[5, 6, 7, 255]);
        assert_eq!(vertices[3][0], 8);
    }

    #[test]
    fn instance_driven_object_states_keep_their_effective_writes() {
        use tags::shader::ExternalBinding;
        let mut imp = crate::engine_states::tests::implementation(Vec::new(), 1);
        imp.input_reads.scalars = 1 << 21;
        imp.engine_render_states.push(ExternalBinding { bytes: [2, 1, 0, 21] });
        imp.engine_stage_states.push(ExternalBinding { bytes: [0, 0, 1, 21] });
        let mut inputs = tags_material::EngineInputs::default();
        inputs.scalars[21] = 3.0;
        let resolved = instance_states(&imp, &inputs).unwrap();
        assert_eq!(resolved.render_states.last(), Some(&state(RenderStateType::AlphaRef, 3)));
        assert_eq!(f32::from_bits(resolved.stage_states[0].mip_lod_bias), 3.0);
        assert!(resolved.engine_render_states.is_empty() && resolved.engine_stage_states.is_empty());
        imp.engine_render_states[0].bytes[3] = 3;
        assert!(instance_states(&imp, &inputs).is_err());
    }

    /// Synthetic stream formats: type 1 a 3-float position (semantic 0),
    /// a 2-float coordinate (semantic 3) and a 3-float normal (semantic 2);
    /// the lightmap stream's type a 2-float coordinate (semantic 7).
    fn formats() -> StreamFormats {
        let size = crate::object_streams::STREAM_FORMAT_SIZE;
        let mut t = vec![0u8; (usize::from(COLOUR_STREAM) + 1) * size];
        t[size..size + 8].copy_from_slice(&[1, 0, 2, 3, 1, 2, 2, 0xff]);
        let l = usize::from(COLOUR_STREAM) * size;
        t[l..l + 4].copy_from_slice(&[COLOUR_STREAM, 7, 1, 0xff]);
        StreamFormats::from_bytes(&t)
    }

    #[test]
    fn a_uniform_image_is_one_texel_everywhere() {
        let grey = Image::from_rgba(2, 1, vec![9, 9, 9, 255, 9, 9, 9, 255], vec![vec![9, 9, 9, 255]]);
        assert!(uniform(&grey));
        let mut mip = grey.clone();
        mip.edit_rgba(|_, levels| levels[0][0] = 10);
        assert!(!uniform(&mip), "a level below differs");
        let mut texel = grey.clone();
        texel.edit_rgba(|rgba, _| rgba[4] = 0);
        assert!(!uniform(&texel));
        assert!(!uniform(&Image::from_rgba(0, 0, Vec::new(), Vec::new())));
    }

    /// An implementation sampling the lightmap binds the object's (the
    /// globals' uniform default, which an object's draw binds). Its vertex
    /// colour (semantic 14) is the structure's, which only a structure-lit
    /// record's draw adds: the base refuses it and the structure-lit
    /// program takes it, over the section's own buffer (no stream is made
    /// up for it).
    #[test]
    fn an_implementation_sampling_the_lightmap_gets_the_objects_lightmap_and_the_structures_colour() {
        use crate::object_program::tests::{lit, rigid_program};
        let mut bytes = Vec::new();
        for k in 0..3 {
            for v in [k as f32, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 1.0] {
                bytes.extend(v.to_le_bytes());
            }
        }
        let section = LitSection {
            index: 0,
            geometry: 0,
            influences: 0,
            decompression: [[1.0; 4]; 3],
            streams: vec![Some((1, StreamData { bytes: &bytes, stride: 32 }))],
            vertex_count: 3,
            parts: vec![(0, 0, vec![[0, 1, 2]])],
            subparts: HashMap::new(),
            listed: HashMap::new(),
        };
        let mut imp = lit();
        imp.render_states = vec![state(RenderStateType::AlphaBlendEnable, 0), state(RenderStateType::ZWriteEnable, 1)];
        imp.textures[3] = Some(tags_material::StageTexture {
            source: tags_material::TextureSource::Lightmap,
            size: None,
            stage_size: None,
        });
        // The combiners sample t3 (PROJECT2D, 5 bits a stage): a stage the
        // shader does not sample has no texture to bind.
        imp.pixel_shader = shaders::PixelShaderDef { texture_modes: 1 << 15, ..Default::default() }.to_bytes();
        let mut materials = HashMap::new();
        materials.insert(0, LitMaterial { material: material(vec![imp]), shader: ShaderValues::default(), properties: Vec::new() });
        // v2 reads semantic 14 into the diffuse: the vertex colour.
        let mut vertex = |_: map::TagId, _: u16, _: u8| Ok::<_, String>((rigid_program(), vec![0u16, 3, 14]));
        let mut image = |_: usize, _: map::TagId, _: u32| -> Option<Image> { None };
        let grey = Image::solid([128, 128, 128, 255]);
        let without = lit_model(
            std::slice::from_ref(&section),
            &materials,
            &structure_formats(),
            &EngineStages::default(),
            &mut vertex,
            &mut image,
        );
        assert!(without.taken.is_empty());
        assert!(without.refused[0].1.contains("samples the lightmap"), "{:?}", without.refused);
        let engine = EngineStages { normalization: false, lightmap: Some(grey.clone()), texaccum: false, view: false, scene_copy: false, camera: false, weapon_screen: false, live_cubes: false };
        let with = lit_model(&[section], &materials, &structure_formats(), &engine, &mut vertex, &mut image);
        assert_eq!(with.taken, vec![0], "{:?}", with.refused);
        let p = &with.input.parts[0];
        assert!(p.implementations[0].is_none(), "no stream of the section gives the colour");
        let (program, buffer) = p.structure_lit[0].expect("the structure-lit program");
        assert_eq!(with.input.programs[program].images[3], Some(grey), "stage 3 binds the object's lightmap");
        assert_eq!(with.input.programs[program].pass.prt.as_ref().map(|v| v.registers.clone()), Some(vec![2]));
        let b = &with.input.buffers[buffer];
        assert_eq!(b.registers, vec![0, 1], "the section's registers alone");
        assert_eq!(b.decoded(1, 0), [1.0, 0.0, 0.0, 1.0], "vertex 1's position from the section");
    }

    #[test]
    fn an_implementation_sampling_the_texture_accumulation_target_needs_the_host_to_bind_it() {
        use crate::object_program::TEXACCUM_TEXTURE;
        use crate::object_program::tests::{lit, rigid_program};
        let mut bytes = Vec::new();
        for k in 0..3 {
            for v in [k as f32, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 1.0] {
                bytes.extend(v.to_le_bytes());
            }
        }
        let section = LitSection {
            index: 0,
            geometry: 0,
            influences: 0,
            decompression: [[1.0; 4]; 3],
            streams: vec![Some((1, StreamData { bytes: &bytes, stride: 32 }))],
            vertex_count: 3,
            parts: vec![(0, 0, vec![[0, 1, 2]])],
            subparts: HashMap::new(),
            listed: HashMap::new(),
        };
        let mut imp = lit();
        imp.render_states = vec![state(RenderStateType::AlphaBlendEnable, 0), state(RenderStateType::ZWriteEnable, 1)];
        imp.textures[2] = Some(tags_material::StageTexture {
            source: tags_material::TextureSource::Engine(TEXACCUM_TEXTURE),
            size: None,
            stage_size: None,
        });
        imp.pixel_shader = shaders::PixelShaderDef { texture_modes: 1 << 10, ..Default::default() }.to_bytes();
        let mut materials = HashMap::new();
        materials.insert(0, LitMaterial { material: material(vec![imp]), shader: ShaderValues::default(), properties: Vec::new() });
        let mut vertex = |_: map::TagId, _: u16, _: u8| Ok::<_, String>((rigid_program(), vec![0u16, 3, 2]));
        let mut image = |_: usize, _: map::TagId, _: u32| -> Option<Image> { None };
        let without = lit_model(
            std::slice::from_ref(&section),
            &materials,
            &formats(),
            &EngineStages::default(),
            &mut vertex,
            &mut image,
        );
        assert!(without.taken.is_empty());
        assert!(without.refused[0].1.contains("texture accumulation"), "{:?}", without.refused);
        let engine = EngineStages { texaccum: true, ..EngineStages::default() };
        let with = lit_model(&[section], &materials, &formats(), &engine, &mut vertex, &mut image);
        assert_eq!(with.taken, vec![0], "{:?}", with.refused);
        assert!(with.input.samples_texaccum());
        let pass = &with.input.programs[0].pass;
        assert_eq!(pass.texaccum, [false, false, true, false]);
        assert_eq!(with.input.programs[0].images[2], None, "no image: the pass's level is bound per encode");
        // Its coordinates are texels of the level.
        let mut pixel = pass.program.pixel;
        texaccum_scale(&mut pixel, pass.texaccum, (640, 480));
        assert_eq!(pixel.tex_scale[2], [1.0 / 640.0, 1.0 / 480.0, 1.0, 1.0]);
        assert_eq!(pixel.tex_scale[0], pass.program.pixel.tex_scale[0]);
    }

    /// Render state `t` set to `value`, at its slot in the game's table.
    fn state(t: RenderStateType, value: u32) -> tags::shader::RenderStateValue {
        let table = gfx::xdk::RenderStateTable::for_build(gfx::xdk::HALO2_BUILD);
        let slot = (0..=255u8)
            .find(|&s| RenderStateType::from_guest_index(&table, u32::from(s)) == Some(t))
            .expect("a slot");
        tags::shader::RenderStateValue { state: slot, value }
    }

    fn material(implementations: Vec<tags_material::ResolvedImplementation>) -> tags_material::Material {
        tags_material::Material {
            shader: map::TagId(0xe000_0010),
            template: map::TagId(0xe000_0011),
            inputs: Default::default(),
            layers: vec![tags_material::ResolvedLayer {
                lod: 0,
                layer: crate::look::LIGHTMAP_LAYER,
                passes: vec![tags_material::ResolvedPass {
                    index: 0,
                    pass: map::TagId(0xe000_0001),
                    implementations,
                }],
            }],
        }
    }

    #[test]
    fn a_lit_material_compiles_every_implementation_it_may_draw_over_one_shared_buffer() {
        use crate::object_program::tests::{lit, rigid_program};
        // Three vertices of 32 bytes: position (k, 0, 0), coordinate, normal.
        let mut bytes = Vec::new();
        for k in 0..3 {
            for v in [k as f32, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 1.0] {
                bytes.extend(v.to_le_bytes());
            }
        }
        let section = LitSection {
            index: 4,
            geometry: 0,
            influences: 0,
            decompression: [[1.0; 4]; 3],
            streams: vec![Some((1, StreamData { bytes: &bytes, stride: 32 }))],
            vertex_count: 3,
            parts: vec![(0, 5, vec![[2, 1, 0]]), (1, 0, vec![[0, 1, 2]]), (2, 3, vec![[0, 2, 1]]), (3, 1, vec![[1, 2, 0]])],
            // Part 2's subparts 7..10, the second empty, and as the list
            // draw reads them.
            subparts: HashMap::from([(
                2,
                LitSubparts {
                    first: 7,
                    triangles: vec![vec![[0, 2, 1]], Vec::new(), vec![[2, 1, 0]]],
                    listed: Some(ListedSubparts { indices: vec![0, 2, 1, 2, 1, 0], spans: vec![(0, 3), (3, 0), (3, 3)] }),
                },
            )]),
            listed: HashMap::new(),
        };
        // An opaque pass: no blending, depth written (both must be set).
        let opaque = |index: usize| {
            let mut imp = lit();
            imp.index = index;
            imp.render_states = vec![state(RenderStateType::AlphaBlendEnable, 0), state(RenderStateType::ZWriteEnable, 1)];
            imp
        };
        // One reading the time (scalar 2): never compiled.
        let timed = |index: usize| {
            let mut imp = opaque(index);
            imp.input_reads.scalars |= 1 << 2;
            imp
        };
        let lit_material = |imps| LitMaterial { material: material(imps), shader: ShaderValues::default(), properties: Vec::new() };
        let mut materials = HashMap::new();
        materials.insert(0, lit_material(vec![opaque(0), opaque(1)]));
        materials.insert(1, lit_material(vec![timed(0)]));
        // In no section: neither taken nor refused.
        materials.insert(2, lit_material(vec![opaque(0), opaque(1)]));
        // Implementation 1 does not compile: 0 alone.
        materials.insert(3, lit_material(vec![opaque(0), timed(1)]));
        let mut asked = Vec::new();
        let mut vertex = |vs: map::TagId, geometry: u16, influences: u8| {
            asked.push((vs, geometry, influences));
            Ok::<_, String>((rigid_program(), vec![0u16, 3, 2]))
        };
        let mut image = |_: usize, _: map::TagId, _: u32| -> Option<Image> { None };
        let LitBuild { input, taken, refused, implementations, .. } = lit_model(&[section], &materials, &formats(), &EngineStages::default(), &mut vertex, &mut image);
        assert_eq!(taken, vec![0, 3], "refused: {refused:?}");
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert_eq!(refused[0].0, 1);
        assert!(refused[0].1.contains("reads scalar input 2"), "{}", refused[0].1);
        assert_eq!(implementations, 0b01, "material 3 has implementation 0 alone");
        assert_eq!(input.programs.len(), 3);
        assert_eq!(input.buffers.len(), 1, "both implementations read v0..v2 the same way");
        let b = &input.buffers[0];
        assert_eq!(b.registers, vec![0, 1, 2]);
        assert_eq!(b.decoded(1, 0), [1.0, 0.0, 0.0, 1.0], "vertex 1's position");
        assert_eq!(b.decoded(1, 1), [0.5, 0.5, 0.0, 1.0]);
        assert_eq!(
            b.indices,
            vec![0, 1, 2, 0, 2, 1, 0, 2, 1, 2, 1, 0, 0, 2, 1, 2, 1, 0, 1, 2, 0],
            "material 5 is not lit here; part 2's subparts and their list follow it"
        );
        assert_eq!(input.parts.len(), 2);
        let p = &input.parts[0];
        assert_eq!((p.section, p.part, p.indices.clone()), (4, 1, 0..3));
        assert_eq!(p.implementations, [Some((0, 0)), Some((1, 0)), None, None, None]);
        assert_eq!(p.subparts, None);
        let p = &input.parts[1];
        assert_eq!((p.part, p.indices.clone()), (2, 3..6));
        assert_eq!(p.implementations, [Some((2, 0)), None, None, None, None]);
        let listed = ListedRanges { indices: 12..18, spans: vec![(0, 3), (3, 0), (3, 3)] };
        assert_eq!(p.subparts, Some(SubpartRanges { first: 7, ranges: vec![6..9, 9..9, 9..12], listed: Some(listed) }));
        assert!(input.programs.iter().all(|p| p.pass.program.inputs == 0b111));
        assert_eq!(asked[0], (map::TagId(0xe000_0002), 0, 0));
    }

    /// A stage source whose one bitmap is a cube (`fp_arms`' reflection).
    struct CubeSource {
        cube: map::TagId,
        flat_asks: usize,
    }

    impl StageSource for CubeSource {
        fn image(&mut self, _: usize, _: map::TagId, _: u32) -> Option<Image> {
            self.flat_asks += 1;
            None
        }

        fn dimension(&mut self, bitmap: map::TagId, _: u32) -> Result<shaders::psh::TextureDim, String> {
            Ok(if bitmap == self.cube { shaders::psh::TextureDim::Cube } else { shaders::psh::TextureDim::D2 })
        }

        fn layered(&mut self, bitmap: map::TagId, image: u32) -> Option<crate::light_gpu::LayeredImage> {
            (bitmap == self.cube && image == 0)
                .then(|| crate::light_gpu::LayeredImage::cube((0..6).map(|f| (f, 1, 1, vec![255, 128, 0, 255])).collect()))
                .flatten()
        }
    }

    /// A lit part whose stage samples a cube bitmap takes the cube whole
    /// in its program's layered images, never a 2D image of it, and its
    /// program samples a cube there; the GPU set binds it as one.
    #[test]
    fn a_cube_bitmap_stage_carries_its_cube_to_the_program() {
        use crate::object_program::tests::{cube_reflection, rigid_program};
        // A cube no other test's implementation names: the pass memo keys
        // on the implementation.
        let cube = map::TagId(0xe010_0c0b);
        let mut bytes = Vec::new();
        for k in 0..3 {
            for v in [k as f32, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 1.0] {
                bytes.extend(v.to_le_bytes());
            }
        }
        let section = LitSection {
            index: 0,
            geometry: 0,
            influences: 0,
            decompression: [[1.0; 4]; 3],
            streams: vec![Some((1, StreamData { bytes: &bytes, stride: 32 }))],
            vertex_count: 3,
            parts: vec![(0, 0, vec![[0, 1, 2]])],
            subparts: HashMap::new(),
            listed: HashMap::new(),
        };
        let mut imp = cube_reflection(cube);
        imp.render_states = vec![state(RenderStateType::AlphaBlendEnable, 0), state(RenderStateType::ZWriteEnable, 1)];
        let materials = HashMap::from([(
            0,
            LitMaterial { material: material(vec![imp]), shader: ShaderValues::default(), properties: Vec::new() },
        )]);
        let mut vertex = |_: map::TagId, _: u16, _: u8| Ok::<_, String>((rigid_program(), vec![0u16, 3, 2]));
        let mut source = CubeSource { cube, flat_asks: 0 };
        let LitBuild { input, taken, refused, .. } =
            lit_model(&[section], &materials, &formats(), &EngineStages::default(), &mut vertex, &mut source);
        assert_eq!(taken, vec![0], "refused: {refused:?}");
        let program = &input.programs[0];
        assert_eq!(program.pass.program.dims[0], Some(shaders::psh::TextureDim::Cube));
        assert!(program.layered[0].is_some(), "the cube rides with the program");
        assert_eq!(program.images[0], None);
        assert_eq!(source.flat_asks, 0, "no 2D decode of a cube");
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let mut set = LitObjects::new(&ctx.device);
        assert!(set.add_model(&ctx.device, &ctx.queue, 1, input), "the cube binds as a cube");
    }

    #[test]
    fn a_buffers_registers_are_slots_in_order_read_as_the_d3d_path_fetches_them() {
        let formats = [Attribute::NormShort(3), Attribute::Float(2), Attribute::NormPacked3];
        let a = attributes(&[0, 3, 9], &formats);
        let got: Vec<(u64, u32, wgpu::VertexFormat)> = a.iter().map(|x| (x.offset, x.shader_location, x.format)).collect();
        assert_eq!(
            got,
            vec![(0, 0, wgpu::VertexFormat::Snorm16x4), (16, 3, wgpu::VertexFormat::Float32x2), (32, 9, wgpu::VertexFormat::Uint32)]
        );
        let decl = [
            Element { register: 0, stream: 0, offset: 0, format: Attribute::NormShort(3) },
            Element { register: 3, stream: 0, offset: 8, format: Attribute::Float(2) },
            Element { register: 9, stream: 0, offset: 16, format: Attribute::NormPacked3 },
        ];
        let fetch = input_fetch(&decl);
        use shaders::vsh::InputFetch as I;
        assert_eq!((fetch[0], fetch[3], fetch[9], fetch[1]), (I::Xyz1, I::Float, I::NormPacked3, I::Float));
        // Every guest format, as the D3D path's raw fetch reads it.
        for code in 0..=17u8 {
            let f = Attribute::from_code(code).unwrap();
            let (format, _) = vertex_fetch(f);
            assert!(format.size() as usize <= SLOT, "{f:?}");
            assert!(format.size() as usize >= f.size(), "{f:?} reads its bytes");
        }
    }

    fn part(section: u16, part: u8, implementations: [Option<(usize, usize)>; IMPLEMENTATIONS]) -> LitPart {
        LitPart {
            section,
            part,
            level: 0,
            decompression: [[0.0; 4]; 3],
            shader_tag: 0xe5da_0465,
            shader: ShaderValues::default(),
            indices: u32::from(part) * 3..u32::from(part) * 3 + 3,
            implementations,
            structure_lit: [None; IMPLEMENTATIONS],
            declared: implementations.iter().flatten().count(),
            subparts: None,
            listed: None,
        }
    }

    /// A synthetic upload of the structure's parameter block: every word
    /// distinct.
    fn structure_upload() -> StructureParameters {
        let f = |v: f32| v.to_bits();
        StructureParameters {
            bump_env: std::array::from_fn(|s| std::array::from_fn(|n| f((10 * s + n) as f32 + 0.5))),
            constants: std::array::from_fn(|r| std::array::from_fn(|n| f((100 + 10 * r + n) as f32))),
            fog_colour: 0x0012_3456,
            scratch: [0; 13],
        }
    }

    /// The rows of `c[21..25]` a pass's program reads and the pass does not
    /// set take the upload's; the rest of the block keeps what the pass
    /// set. Stages 1 to 3 take the upload's bump matrices (`00`, `01`,
    /// `10`, `11` from states 22, 23, 25, 24). A program reading those
    /// rows refuses an item without the upload, and one reading none
    /// draws without it as before.
    #[test]
    fn a_flagged_shaders_draw_takes_the_structures_rows_and_bump_matrices() {
        let mut pass = equal_pass(0);
        let upload = structure_upload();
        let (mut vertex, mut pixel) = (VertexUniforms::default(), PixelUniforms::default());
        vertex.constants[22] = [-1.0; 4];
        let (before_v, before_p) = (vertex.clone(), pixel);
        assert!(with_structure_parameters(&pass, None, &mut vertex, &mut pixel).is_ok());
        assert_eq!((&vertex.constants[..], &pixel.bump_mat), (&before_v.constants[..], &before_p.bump_mat), "nothing to put in");
        pass.structure_reads = 0b10101;
        let e = with_structure_parameters(&pass, None, &mut vertex, &mut pixel).unwrap_err();
        assert!(e.contains("c[21]"), "{e}");
        with_structure_parameters(&pass, Some(&upload), &mut vertex, &mut pixel).unwrap();
        assert_eq!(vertex.constants[21], [100.0, 101.0, 102.0, 103.0]);
        assert_eq!(vertex.constants[22], [-1.0; 4], "a row the pass sets stays");
        assert_eq!(vertex.constants[23], [120.0, 121.0, 122.0, 123.0]);
        assert_eq!(vertex.constants[24], [0.0; 4], "a row the program does not read");
        assert_eq!(vertex.constants[25], [140.0, 141.0, 142.0, 143.0]);
        assert_eq!(pixel.bump_mat[0], before_p.bump_mat[0], "stage 0 takes none");
        assert_eq!(pixel.bump_mat[1], [0.5, 1.5, 3.5, 2.5]);
        assert_eq!(pixel.bump_mat[3], [20.5, 21.5, 23.5, 22.5]);
    }

    /// The rows an unflagged draw finds do not follow the device shadow,
    /// which differs from frame to frame: the same structure gives the same
    /// rows over two frames' shadows.
    #[test]
    fn an_unflagged_draw_finds_the_same_rows_whatever_the_shadow_holds() {
        let upload = StructureParameters { bump_env: [[0; 4]; 3], constants: [[7; 4]; 5], fog_colour: 0, scratch: [0; 13] };
        let (frame_a, frame_b) = (Some([[1; 4]; 5]), Some([[9; 4]; 5]));
        assert_eq!(left_structure_rows(Some(&upload), frame_a), left_structure_rows(Some(&upload), frame_b));
        assert_eq!(left_structure_rows(Some(&upload), frame_a), Some([[7; 4]; 5]));
        assert_eq!(left_structure_rows(None, frame_a), frame_a, "no block this frame: the shadow stands");
    }

    /// A draw whose prologue uploads no block (a shader without flag bit
    /// 0) reads the device's `c[21..25]` as the last upload left them:
    /// the rows its program reads take the device's, the pass's own rows
    /// stay, and the bump matrices are untouched.
    #[test]
    fn an_unflagged_draw_reads_the_devices_structure_rows() {
        let mut pass = equal_pass(0);
        pass.structure_reads = 0b11000;
        let device = [[1; 4], [2; 4], [3; 4], [0x3f80_0000; 4], [5; 4]];
        let (mut vertex, mut pixel) = (VertexUniforms::default(), PixelUniforms::default());
        let before = pixel.bump_mat;
        with_device_structure_rows(&pass, None, Some(device), &mut vertex, &mut pixel).unwrap();
        assert_eq!(vertex.constants[24], [1.0; 4], "c[24] is the device's");
        assert_eq!(vertex.constants[21], [0.0; 4], "a row the program does not read");
        assert_eq!(pixel.bump_mat, before);
        assert!(with_device_structure_rows(&pass, None, None, &mut vertex, &mut pixel).is_err(), "no shadow, no draw");
    }

    /// A stage an animated frame reaches preloads every image of its
    /// bitmap in order; the other stages none, also in a pass binding an
    /// engine target per encode (the hologram's scan lines beside the
    /// scene copy), whose groups the draw keys by its frames as well. No
    /// bitmap images or more than [`MAX_FRAME_IMAGES`] images refuse.
    #[test]
    fn an_animated_frames_stage_preloads_every_image_of_its_bitmap() {
        use crate::object_program::tests::frame_pass;
        let bitmap = map::TagId(0xe000_0040);
        let p = frame_pass(3);
        let mut asked = Vec::new();
        {
            let mut source = |k: usize, b: map::TagId, i: u32| {
                asked.push((k, b, i));
                Some(Image::solid([i as u8, 0, 0, 255]))
            };
            let got = frame_images(&p, 0, bitmap, &mut source).unwrap();
            assert_eq!(got, (0..3u8).map(|i| Image::solid([i, 0, 0, 255])).collect::<Vec<_>>());
            assert!(frame_images(&p, 1, bitmap, &mut source).unwrap().is_empty(), "no frame reaches stage 1");
        }
        assert_eq!(asked, [(0, bitmap, 0), (0, bitmap, 1), (0, bitmap, 2)]);
        let mut source = |_: usize, _: map::TagId, _: u32| Some(Image::solid([0; 4]));
        assert!(frame_images(&frame_pass(0), 0, bitmap, &mut source).unwrap_err().contains("no instance bitmap"));
        assert!(frame_images(&frame_pass(MAX_FRAME_IMAGES + 1), 0, bitmap, &mut source).unwrap_err().contains("above"));
        for engine in 0..3 {
            let mut bound = frame_pass(3);
            [&mut bound.texaccum, &mut bound.view, &mut bound.scene_copy][engine][1] = true;
            assert_eq!(frame_images(&bound, 0, bitmap, &mut source).unwrap().len(), 3, "engine target {engine}");
        }
        let mut missing = |_: usize, _: map::TagId, i: u32| (i != 1).then(|| Image::solid([0; 4]));
        assert!(frame_images(&p, 0, bitmap, &mut missing).unwrap_err().contains("image 1"));
    }

    /// A stage source whose one bitmap has `count` cube images, image
    /// `flat` (if any) 2D, each face of image `i` the colour `i`.
    struct CubeFrames {
        cube: map::TagId,
        count: u32,
        flat: Option<u32>,
    }

    impl StageSource for CubeFrames {
        fn image(&mut self, _: usize, _: map::TagId, _: u32) -> Option<Image> {
            None
        }

        fn dimension(&mut self, _: map::TagId, image: u32) -> Result<shaders::psh::TextureDim, String> {
            Ok(if self.flat == Some(image) { shaders::psh::TextureDim::D2 } else { shaders::psh::TextureDim::Cube })
        }

        fn layered(&mut self, bitmap: map::TagId, image: u32) -> Option<crate::light_gpu::LayeredImage> {
            (bitmap == self.cube && image < self.count)
                .then(|| crate::light_gpu::LayeredImage::cube((0..6).map(|f| (f, 1, 1, vec![image as u8, 0, 0, 255])).collect()))
                .flatten()
        }
    }

    /// A cube stage an animated frame reaches (the overshield's orb,
    /// `objects\powerups\over_shield\shaders\over_shield` stage 0) takes
    /// its stage image whole and every image of its bitmap whole for the
    /// frame to pick from, as `0x0001b0a0` binds the frame's image of any
    /// shape; an image of another shape, or one that does not decode,
    /// refuses by name.
    #[test]
    fn an_animated_frame_on_a_cube_stage_preloads_every_cube() {
        use crate::object_program::tests::frame_pass;
        let cube = map::TagId(0xe000_0041);
        let mut p = frame_pass(3);
        p.program.dims[0] = Some(shaders::psh::TextureDim::Cube);
        let mut images: [Option<Image>; 4] = Default::default();
        let mut layered: [Option<crate::light_gpu::LayeredImage>; 4] = Default::default();
        let mut frames: [Vec<Image>; 4] = Default::default();
        let mut layered_frames: [Vec<crate::light_gpu::LayeredImage>; 4] = Default::default();
        let mut source = CubeFrames { cube, count: 3, flat: None };
        bitmap_stage(&p, 0, cube, 0, &mut source, &mut images, &mut layered, &mut frames, &mut layered_frames).unwrap();
        assert!(layered[0].is_some(), "the stage's own image, whole");
        assert_eq!(images[0], None);
        assert!(frames[0].is_empty(), "no 2D frame images");
        let want: Vec<_> = (0..3).map(|i| source.layered(cube, i).unwrap()).collect();
        assert_eq!(layered_frames[0], want, "every cube, in image order");
        let mut short = CubeFrames { cube, count: 1, flat: None };
        let e = bitmap_stage(&p, 0, cube, 0, &mut short, &mut images, &mut layered, &mut frames, &mut layered_frames).unwrap_err();
        assert!(e.contains("image 1") && e.contains("does not decode"), "{e}");
        let mut mixed = CubeFrames { cube, count: 3, flat: Some(2) };
        let e = bitmap_stage(&p, 0, cube, 0, &mut mixed, &mut images, &mut layered, &mut frames, &mut layered_frames).unwrap_err();
        assert!(e.contains("image 2") && e.contains("D2"), "{e}");
    }

    /// A stage source that gives no image and says why.
    struct Refusing(Option<&'static str>);

    impl StageSource for Refusing {
        fn image(&mut self, _: usize, _: map::TagId, _: u32) -> Option<Image> {
            None
        }

        fn refusal(&mut self, _: map::TagId, _: u32) -> Option<String> {
            self.0.map(str::to_owned)
        }
    }

    /// A stage whose bitmap does not decode names the source's reason.
    #[test]
    fn a_stage_that_does_not_decode_says_why() {
        use crate::object_program::tests::frame_pass;
        let bitmap = map::TagId(0xe000_0042);
        let p = frame_pass(1);
        let mut images: [Option<Image>; 4] = Default::default();
        let mut layered: [Option<crate::light_gpu::LayeredImage>; 4] = Default::default();
        let mut frames: [Vec<Image>; 4] = Default::default();
        let mut layered_frames: [Vec<crate::light_gpu::LayeredImage>; 4] = Default::default();
        let mut said = Refusing(Some("stage 0 bitmap is palettized and no palette is bound at its stage"));
        let e = bitmap_stage(&p, 0, bitmap, 0, &mut said, &mut images, &mut layered, &mut frames, &mut layered_frames).unwrap_err();
        assert!(e.contains("stage 0's bitmap does not decode") && e.contains("palettized"), "{e}");
        let mut silent = Refusing(None);
        let e = bitmap_stage(&p, 0, bitmap, 0, &mut silent, &mut images, &mut layered, &mut frames, &mut layered_frames).unwrap_err();
        assert_eq!(e, "stage 0's bitmap does not decode");
    }

    /// An opaque implementation `index` of the lit fixture, setting depth
    /// Equal with no writes and leaving the rest (cull, winding, colour
    /// writes) to the device.
    fn equal_pass(index: usize) -> ObjectPass {
        use crate::object_program::tests::{lit, rigid_program};
        let mut imp = lit();
        imp.index = index;
        imp.render_states = vec![
            state(RenderStateType::AlphaBlendEnable, 0),
            state(RenderStateType::ZWriteEnable, 0),
            state(RenderStateType::ZFunc, gfx::state::CompareFunc::Equal.xbox_value()),
        ];
        object_pass(map::TagId(0xe000_0001), &imp, &[], &rigid_program(), crate::program::INPUT_MASK, [shaders::vsh::InputFetch::Float; 16], true)
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// A flagged item before the frame's structure target copy keeps its
    /// guest draw only where a pass's program has flag bit 20, which makes
    /// its draw call `0x0003bea0`.
    #[test]
    fn a_flagged_item_before_the_target_copy_keeps_its_draw_only_where_a_program_makes_it() {
        let plain = equal_pass(0);
        let mut copying = equal_pass(0);
        copying.implementation.copies_target = true;
        let pending = PartFlags::SHADER_FLAG | PartFlags::TARGET_UNCOPIED;
        assert!(makes_target_copy(pending, [Some(&plain), Some(&copying)]), "the second pass's program has the bit");
        assert!(!makes_target_copy(pending, [Some(&plain), Some(&plain)]), "no program with the bit");
        assert!(makes_target_copy(pending, [Some(&plain), None]), "a pass whose program is not known");
        assert!(!makes_target_copy(PartFlags::SHADER_FLAG, [Some(&copying)]), "the frame's copy made");
        assert!(!makes_target_copy(PartFlags::TARGET_UNCOPIED, [Some(&copying)]), "no shader flag, no call");
        assert!(!makes_target_copy(pending | PartFlags::STRUCTURE_PARAMETERS, [Some(&plain)]), "an upload is not a copy");
    }

    /// A scene part's level (`frame_scene::PartDraw::level`, set by
    /// `push_part_at_level`) picks the layer-3 program the planned draw
    /// takes: level 0 the one over layer 1's depth (EQUAL, no write), level 1
    /// the one writing its own, and a level with no part of its own the
    /// nearest lower level's.
    #[test]
    fn a_scene_parts_level_picks_the_program_its_planned_draw_takes() {
        use frame_scene::{InstanceInput, InstanceKey, NodeMatrix, PartFlags, RenderCamera, SceneBuilder, SceneId, Stamp, ViewKey, ViewKind};
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let equal = equal_pass(0);
        let mut writing = equal_pass(0);
        writing.implementation.render_states = vec![
            state(RenderStateType::AlphaBlendEnable, 0),
            state(RenderStateType::ZWriteEnable, 1),
        ];
        let registers: Vec<_> = (0u8..16).filter(|i| equal.program.inputs & (1u16 << i) != 0).collect();
        let buffer = LitBufferInput {
            vertices: vec![[0; SLOT]; 3 * registers.len()],
            formats: vec![Attribute::Float(4); registers.len()],
            registers, indices: vec![0, 1, 2],
        };
        let program = |pass| LitProgramInput { source_map: None, pass, images: Default::default(), layered: Default::default(), frames: Default::default(), layered_frames: Default::default(), uploaded: Default::default() };
        let at = |level, program| LitPart { level, ..part(0, 0, [Some((program, 0)), None, None, None, None]) };
        let mut objects = LitObjects::new(&ctx.device);
        assert!(objects.add_model(&ctx.device, &ctx.queue, 7, LitModelInput {
            layer_refused: Default::default(),
            programs: vec![program(equal), program(writing)],
            buffers: vec![buffer],
            parts: vec![at(0, 0), at(1, 1)],
            layers: Vec::new(),
        }));
        let mut b = SceneBuilder::default();
        b.begin(SceneId { map_epoch: 1, frame: 1, tick: 1 });
        let camera = RenderCamera {
            position: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], fov: 1.0,
            projection_xy: None, viewport: [0, 0, 640, 480], near: 0.1, far: 100.0,
        };
        b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera).unwrap();
        let nodes = [NodeMatrix::IDENTITY];
        let f = frame();
        let i = b.push_instance(InstanceInput {
            key: InstanceKey(1), definition: 2, model: 7, nodes: &nodes, sphere: f.sphere, lighting: f.lighting, defaults: f.defaults,
        }).unwrap();
        let k = key(0, 0, 0);
        for (slot, level) in [0u8, 1, 2].into_iter().enumerate() {
            b.push_part_at_level(i, slot as u32, k, 3, PartFlags::NONE, None, None, level, &[[0.0; 4]; 3]).unwrap();
        }
        let scene = b.seal(Stamp::default()).unwrap();
        let drawn = |n: usize| {
            let draw = objects.plan_part_of(7, &scene, &scene.instances[0], &scene.parts[n], &entry(), None, None, false, None).unwrap();
            (draw.program, draw.state.depth_write, draw.state.depth_compare)
        };
        assert_eq!(drawn(0), (0, false, wgpu::CompareFunction::Equal), "level 0");
        assert_eq!(drawn(1), (1, true, wgpu::CompareFunction::LessEqual), "level 1");
        assert_eq!(drawn(2), (1, true, wgpu::CompareFunction::LessEqual), "level 2 has no part: level 1's");
    }

    /// The device at the layer-3 call: W-buffered, LessEqual written,
    /// `CULL_CW`, nothing else on.
    fn entry() -> EntryStates {
        use gfx::state::{CompareFunc, CullMode, DepthBufferMode, FillMode, FrontFace};
        EntryStates::read(|t| {
            Some(match t {
                RenderStateType::ZEnable => DepthBufferMode::W.xbox_value(),
                RenderStateType::ZFunc => CompareFunc::LessEqual.xbox_value(),
                RenderStateType::ZWriteEnable => 1,
                RenderStateType::ColorWriteEnable => 0x0101_0101,
                RenderStateType::CullMode => CullMode::Cw.xbox_value(),
                RenderStateType::FrontFace => FrontFace::Cw.xbox_value(),
                RenderStateType::FillMode | RenderStateType::BackFillMode => FillMode::Solid.xbox_value(),
                _ => 0,
            })
        })
    }

    fn frame() -> ObjectFrame {
        ObjectFrame {
            handle: 1,
            definition: 2,
            nodes: Vec::new(),
            sphere: ([0.0; 3], 1.0),
            lighting: Some(Lighting { words: [0u32; 30], root: Some(0), functions: Default::default() }),
            defaults: Some(Default::default()),
        }
    }

    #[test]
    fn model_index_matches_the_first_part_in_each_section_and_is_rebuilt_per_model() {
        let p = |section, number| part(section, number, [None; IMPLEMENTATIONS]);
        let index = index_parts(&[p(0, 2), p(1, 2), p(0, 2)]);
        assert_eq!(index.get(&(0, 2, 0)), Some(&0));
        assert_eq!(index.get(&(1, 2, 0)), Some(&1));
        let replacement = index_parts(&[p(1, 2)]);
        assert_eq!(replacement.get(&(1, 2, 0)), Some(&0));
        assert!(!replacement.contains_key(&(0, 2, 0)));
    }

    /// An item draws its own shader level's layer-3 part; a level with none
    /// of its own (the same pass as a lower level's) draws the nearest lower.
    #[test]
    fn an_item_draws_the_part_of_its_own_level_or_the_nearest_lower() {
        let at = |level| LitPart { level, ..part(0, 2, [None; IMPLEMENTATIONS]) };
        let index = index_parts(&[at(0), at(1), at(3)]);
        assert_eq!(part_at(&index, 0, 2, 0), Some(0));
        assert_eq!(part_at(&index, 0, 2, 1), Some(1));
        assert_eq!(part_at(&index, 0, 2, 2), Some(1), "level 2 is level 1's pass");
        assert_eq!(part_at(&index, 0, 2, 5), Some(2));
        assert_eq!(part_at(&index, 1, 2, 1), None, "another part");
    }

    fn key(section: u16, part: u8, implementation: usize) -> ItemKey {
        ItemKey { record: 9, shader: 0xe5da_0465, section, part, implementation }
    }

    /// A pass declaring one implementation draws it whichever the record
    /// picks; a pass declaring several refuses one it did not build.
    #[test]
    fn a_pass_with_one_implementation_draws_it_whichever_the_record_picks() {
        let sole = part(4, 0, [Some((3, 5)), None, None, None, None]);
        assert_eq!(part_implementation(&sole, 1, false), Ok((3, 5)));
        let mut two = part(4, 0, [Some((3, 5)), None, None, None, None]);
        two.declared = 2;
        assert_eq!(part_implementation(&two, 0, false), Ok((3, 5)));
        let why = part_implementation(&two, 1, false).unwrap_err();
        assert!(why.contains("no implementation 1") && why.contains("2 declared"), "{why}");
    }

    #[test]
    fn an_item_draws_exactly_the_part_and_implementation_its_record_picked() {
        let passes = [equal_pass(0), equal_pass(1), equal_pass(2)];
        let pass_of = |i: usize| passes.get(i);
        // Section 4: part 0 with implementations 0 and 1, part 1 with 2;
        // section 7: part 0 with 0.
        let parts = [
            part(4, 0, [Some((0, 0)), Some((1, 0)), None, None, None]),
            part(4, 1, [None, None, Some((2, 1)), None, None]),
            part(7, 0, [Some((0, 2)), None, None, None, None]),
        ];
        let rows = [[1.0f32; 4]; 3];
        let f = frame();
        let d = plan_part(&parts, &pass_of, &f, &key(4, 1, 2), &rows, &entry()).unwrap();
        assert_eq!((d.part, d.implementation, d.program, d.buffer, d.indices.clone()), (1, 2, 2, 1, 3..6), "part 1 only, not its section's part 0");
        assert_eq!(d.vertex.constants[50], [1.0; 4], "its record's rows");
        let d = plan_part(&parts, &pass_of, &f, &key(4, 0, 1), &rows, &entry()).unwrap();
        assert_eq!((d.part, d.program), (0, 1));
        let refused = |k: ItemKey| plan_part(&parts, &pass_of, &f, &k, &rows, &entry()).unwrap_err();
        assert!(refused(key(4, 0, 2)).contains("no implementation 2"));
        assert!(refused(key(4, 2, 0)).contains("not a native part"));
        assert!(refused(key(5, 0, 0)).contains("not a native part"));
        assert!(refused(ItemKey { shader: 0xe000_0010, ..key(4, 0, 0) }).contains("shader"));
    }

    #[test]
    fn the_display_pose_reaches_the_vertex_constants_on_every_draw() {
        let pass = equal_pass(0);
        let parts = [part(4, 0, [Some((0, 0)), None, None, None, None])];
        let mut rows = [[0.0; 4]; 6];
        rows[3..].copy_from_slice(&[[1.0, 0.0, 0.0, 1.5], [0.0, 1.0, 0.0, 2.0], [0.0, 0.0, 1.0, 1.25]]);
        let mut draw = plan_part(&parts, &|_| Some(&pass), &frame(), &key(4, 0, 0), &rows[3..], &entry()).unwrap();
        draw.scene_rows = 3..6;
        let first = crate::program::MODEL_ROWS;
        let before = draw.vertex.constants;
        // A blend drawn from the newer tick's plan, then that same tick
        // shown at 30 Hz or captured: both draws use their own pose.
        for z in [1.0625, 1.125, 1.1875, 1.25] {
            rows[5][3] = z;
            draw.set_model_rows(&rows);
            assert_eq!(draw.vertex.constants[first + 2][3], z);
            assert_eq!(&draw.vertex.constants[..first], &before[..first]);
            assert_eq!(&draw.vertex.constants[first + 3..], &before[first + 3..]);
        }
    }

    #[test]
    fn a_display_frame_draws_the_views_rebased_aux_rows_and_the_next_draw_its_own() {
        let pass = equal_pass(0);
        let parts = [part(4, 0, [Some((0, 0)), None, None, None, None])];
        let rows = [[1.0f32; 4]; 3];
        let mut draw = plan_part(&parts, &|_| Some(&pass), &frame(), &key(4, 0, 0), &rows, &entry()).unwrap();
        let aux = |w: f32| AuxDepth { at_hand: false, scale: 0.15, rows: [[w; 4]; 4], clip: [1.0, 2.0], rest_rows: [[w; 4]; 4], rest_clip: [1.0, 2.0] };
        let (sealed, drawn, other) = (aux(1.0), aux(2.0), aux(3.0));
        draw.aux_depth = Some(sealed);
        // The display frame's: the pair whose sealed rows the plan copied.
        draw.set_aux_depth(&[(other, aux(4.0)), (sealed, drawn)]);
        assert_eq!(draw.drawn_aux_depth(), Some(&drawn));
        // The same frame drawn as it is, then a blend whose views hold
        // other rows: its own.
        draw.set_aux_depth(&[]);
        assert_eq!(draw.drawn_aux_depth(), Some(&sealed));
        draw.set_aux_depth(&[(other, drawn)]);
        assert_eq!(draw.drawn_aux_depth(), Some(&sealed));
        // A draw that does not toggle the state takes none.
        draw.aux_depth = None;
        draw.set_aux_depth(&[(sealed, drawn)]);
        assert_eq!(draw.drawn_aux_depth(), None);
    }

    /// A first-person item draws the topology and subparts its record
    /// picks, as a scene part does; a marked record draws in stencil mode
    /// 2, and an aux-depth one refuses without the toggle's values.
    #[test]
    fn a_first_person_item_draws_the_topology_and_subparts_its_record_picks() {
        let passes = [equal_pass(0)];
        let pass_of = |i: usize| passes.get(i);
        let mut strip = part(4, 0, [Some((0, 0)), None, None, None, None]);
        strip.indices = 0..9;
        strip.listed = Some(9..12);
        strip.subparts = Some(SubpartRanges { first: 0, ranges: vec![12..15, 15..18], listed: None });
        let parts = [strip];
        let f = frame();
        let item = |flags, subparts| ItemDraw { index: 0, object: 0, key: key(4, 0, 0), rows: vec![[1.0f32; 4]; 3], flags, subparts };
        let plan = |item: &ItemDraw| plan_item_part(&parts, &pass_of, &f, item, &entry());
        assert_eq!(plan(&item(PartFlags::STRIP, None)).unwrap().ranges, [0..9], "a strip");
        assert_eq!(plan(&item(PartFlags::NONE, None)).unwrap().ranges, [9..12], "without bit 9, a list");
        let chosen = Subparts { first: 0, count: 2, visible: vec![0b10] };
        let flagged = PartFlags::STRIP | PartFlags::SUBPARTS;
        assert_eq!(plan(&item(flagged, Some(chosen))).unwrap().ranges, [15..18], "its chosen subpart");
        let marked = plan(&item(PartFlags::STRIP | PartFlags::STENCIL_MARK, None)).unwrap();
        assert_eq!((marked.ranges.clone(), marked.state.stencil), (vec![0..9], object_state::structure_stencil(object_state::STENCIL_MARK_REFERENCE)));
        assert!(!plan(&item(PartFlags::STRIP, None)).unwrap().state.stencil.enable, "unmarked, the device's: off");
        assert!(plan(&item(PartFlags::STRIP | PartFlags::AUX_DEPTH, None)).unwrap_err().contains("auxiliary"));
        // Given the toggle's values for its view, an aux-depth record draws
        // with them; a record without bit 11 takes none.
        let aux = AuxDepth {
            at_hand: false,
            scale: 0.5,
            rows: [[9.0; 4], [8.0; 4], [7.0; 4], [6.0; 4]],
            clip: [1.0, 900.0],
            rest_rows: [[0.0; 4], [1.0; 4], [2.0; 4], [3.0; 4]],
            rest_clip: [2.0, 900.0],
        };
        let given = |item: &ItemDraw| plan_item_part_with(&parts, &pass_of, &f, item, &entry(), Some(&aux));
        let d = given(&item(PartFlags::STRIP | PartFlags::AUX_DEPTH, None)).unwrap();
        assert_eq!((d.ranges.clone(), d.aux_depth), (vec![0..9], Some(aux)), "the strip, with the toggle on");
        assert_eq!(given(&item(PartFlags::STRIP, None)).unwrap().aux_depth, None);
        let both = given(&item(PartFlags::STRIP | PartFlags::AUX_DEPTH | PartFlags::STENCIL_MARK, None)).unwrap();
        assert_eq!((both.aux_depth, both.state.stencil.reference), (Some(aux), object_state::STENCIL_MARK_REFERENCE), "toggled and marked");
    }

    #[test]
    fn a_parts_subparts_decode_alone_in_its_topology() {
        use tags::geometry::{PART_FLAG_TRIANGLE_LIST, Part, Subpart};
        let part = |flags, first_subpart, subpart_count| Part {
            kind: 1, flags, material: 0, first_index: 0, index_count: 9, first_subpart, subpart_count, raw: Vec::new(),
        };
        let sub = |first_index, index_count| Subpart { first_index, index_count, unknown_4: 0xffff, part: 0 };
        let indices = [0u16, 1, 2, 3, 4, 5, 6, 7, 8];
        let subparts = [sub(0, 0), sub(0, 5), sub(5, 4)];
        // A strip part: each subpart its own strip, winding restarting.
        let strip = lit_subparts(&indices, &subparts, &part(0, 1, 2)).unwrap();
        assert_eq!(strip.first, 1);
        assert_eq!(strip.triangles, [vec![[0, 1, 2], [1, 3, 2], [2, 3, 4]], vec![[5, 6, 7], [6, 8, 7]]]);
        // And as the list draw reads them: the indices they span, verbatim.
        let listed = strip.listed.unwrap();
        assert_eq!((listed.indices, listed.spans), (indices.to_vec(), vec![(0, 5), (5, 4)]));
        let later = lit_subparts(&indices, &[sub(6, 2), sub(2, 3)], &part(0, 0, 2)).unwrap().listed.unwrap();
        assert_eq!((later.indices, later.spans), (vec![2, 3, 4, 5, 6, 7], vec![(4, 2), (0, 3)]), "from the lowest");
        // A list part's subparts must be whole triangles.
        let whole = [sub(0, 3), sub(3, 6)];
        let list = lit_subparts(&indices, &whole, &part(PART_FLAG_TRIANGLE_LIST, 0, 2)).unwrap();
        assert_eq!(list.triangles, [vec![[0, 1, 2]], vec![[3, 4, 5], [6, 7, 8]]]);
        assert_eq!(list.listed, None, "a list part draws its own");
        assert!(lit_subparts(&indices, &subparts, &part(PART_FLAG_TRIANGLE_LIST, 1, 2)).is_none());
        // None, too many, or outside the indices.
        assert!(lit_subparts(&indices, &subparts, &part(0, 0, 0)).is_none());
        assert!(lit_subparts(&indices, &subparts, &part(0, 0, 65)).is_none());
        assert!(lit_subparts(&indices, &subparts, &part(0, 2, 2)).is_none());
        assert!(lit_subparts(&indices, &[sub(7, 4)], &part(0, 0, 1)).is_none());
    }

    /// A strip part whose record lacks bit 9 draws its indices as a list
    /// (`0x0004d5e2`): its whole triangles, a partial one dropped.
    #[test]
    fn a_strip_part_decodes_as_the_list_a_record_without_bit_9_draws() {
        use tags::geometry::{PART_FLAG_TRIANGLE_LIST, Part};
        let part = |flags, first_index, index_count| Part {
            kind: 1, flags, material: 0, first_index, index_count, first_subpart: 0, subpart_count: 0, raw: Vec::new(),
        };
        let indices = [9u16, 0, 1, 2, 3, 4, 5, 3, 3];
        assert_eq!(lit_listed(&indices, &part(0, 1, 8)), Some(vec![[0, 1, 2], [3, 4, 5]]));
        assert_eq!(lit_listed(&indices, &part(0, 1, 7)), Some(vec![[0, 1, 2], [3, 4, 5]]), "a partial triangle draws nothing");
        assert_eq!(lit_listed(&indices, &part(0, 3, 6)), Some(vec![[2, 3, 4]]), "a degenerate triangle dropped");
        assert_eq!(lit_listed(&indices, &part(PART_FLAG_TRIANGLE_LIST, 0, 9)), None, "a list part");
        assert_eq!(lit_listed(&indices, &part(0, 4, 9)), None, "outside the indices");
    }

    /// The ranges a part draws by the record's topology: a strip part
    /// drawn as a list takes its listed range, and its chosen subparts'
    /// listed runs; a list part and a strip drawn as a strip their own.
    #[test]
    fn a_part_draws_the_ranges_of_the_topology_its_record_picks() {
        let listed = ListedRanges { indices: 30..39, spans: vec![(0, 5), (5, 4)] };
        let subparts = SubpartRanges { first: 2, ranges: vec![10..13, 13..19], listed: Some(listed) };
        let chosen = Subparts { first: 2, count: 2, visible: vec![0b10] };
        let strip = |strip, chosen: Option<&Subparts>| part_ranges(&(0..9), Some(&subparts), Some(&(20..26)), strip, chosen);
        assert_eq!(strip(Some(true), None), Ok(vec![0..9]));
        assert_eq!(strip(Some(true), Some(&chosen)), Ok(vec![13..19]));
        assert_eq!(strip(None, None), Ok(vec![0..9]), "in its own topology");
        assert_eq!(strip(Some(false), None), Ok(vec![20..26]), "as a list");
        assert_eq!(strip(Some(false), Some(&chosen)), Ok(vec![35..38]), "its chosen subpart's whole triangles");
        let both = Subparts { visible: vec![0b11], ..chosen.clone() };
        assert_eq!(strip(Some(false), Some(&both)), Ok(vec![30..39]), "two index-contiguous subparts, one list");
        let unlisted = SubpartRanges { listed: None, ..subparts.clone() };
        let refused = part_ranges(&(0..9), Some(&unlisted), Some(&(20..26)), Some(false), Some(&chosen));
        assert!(refused.unwrap_err().contains("no list"));
        let list = |strip| part_ranges(&(0..9), None, None, strip, None);
        assert_eq!((list(Some(false)), list(None)), (Ok(vec![0..9]), Ok(vec![0..9])));
    }

    /// The emitter's list loop `0x0004db68` (`h2 disasm`), over a part's
    /// own subparts: per visible subpart in order, a run grows while the
    /// next starts one past the run's last index (`ebx + 1`), and each run
    /// is one `TRIANGLELIST` draw of its `ebx - esi + 1` indices, its
    /// `n / 3` triangles.
    fn guest_list_loop(indices: &[u16], subparts: &[tags::geometry::Subpart], visible: u64) -> Vec<[u16; 3]> {
        let mut out = Vec::new();
        let mut draw = |esi: i64, ebx: i64| {
            let run = &indices[esi as usize..(ebx + 1) as usize];
            out.extend(run.chunks_exact(3).map(|t| [t[0], t[1], t[2]]));
        };
        let (mut esi, mut ebx) = (-1i64, -1i64);
        for (n, sub) in subparts.iter().enumerate() {
            if visible >> n & 1 == 0 {
                continue;
            }
            let (first, count) = (i64::from(sub.first_index), i64::from(sub.index_count));
            if esi == -1 {
                (esi, ebx) = (first, first + count - 1);
            } else if first == ebx + 1 {
                ebx = first + count - 1;
            } else {
                draw(esi, ebx);
                (esi, ebx) = (first, first + count - 1);
            }
        }
        if esi != -1 {
            draw(esi, ebx);
        }
        out
    }

    /// A strip part's chosen subparts drawn by a record without bit 9:
    /// every choice gives the triangles the guest's list loop draws, a
    /// triangle spanning two joined subparts and a run's partial one left
    /// out, through the part's listed indices in the buffer.
    #[test]
    fn a_strip_parts_chosen_subparts_draw_the_triangles_the_list_loop_draws() {
        use tags::geometry::{Part, Subpart};
        let sub = |first_index, index_count| Subpart { first_index, index_count, unknown_4: 0xffff, part: 0 };
        // 0 and 1 contiguous (5 and 4 indices: a triangle spans them), 2
        // after a gap, 3 empty and contiguous with 2, 4 contiguous with 3.
        let subparts = [sub(1, 5), sub(6, 4), sub(11, 4), sub(15, 0), sub(15, 3)];
        let indices: Vec<u16> = (0..18).map(|i| 100 + i).collect();
        let part = Part {
            kind: 1, flags: 0, material: 0, first_index: 1, index_count: 17, first_subpart: 0, subpart_count: 5, raw: Vec::new(),
        };
        let lit = lit_subparts(&indices, &subparts, &part).unwrap();
        let listed = lit.listed.clone().unwrap();
        // The buffer as the lit build lays it out: other indices first.
        let base = 7u32;
        let mut buffer: Vec<u16> = vec![0; base as usize];
        buffer.extend(&listed.indices);
        let ranges = SubpartRanges {
            first: 0,
            ranges: vec![0..0; 5],
            listed: Some(ListedRanges { indices: base..buffer.len() as u32, spans: listed.spans }),
        };
        for visible in 0..32u64 {
            let chosen = Subparts { first: 0, count: 5, visible: vec![visible] };
            let drawn = ranges.drawn_as_list(&chosen).unwrap();
            let native: Vec<[u16; 3]> = drawn
                .iter()
                .flat_map(|r| buffer[r.start as usize..r.end as usize].chunks_exact(3).map(|t| [t[0], t[1], t[2]]))
                .collect();
            assert_eq!(native, guest_list_loop(&indices, &subparts, visible), "visible {visible:#07b}");
            assert!(drawn.iter().all(|r| r.len() % 3 == 0 && !r.is_empty()));
        }
        assert!(ranges.drawn_as_list(&Subparts { first: 1, count: 5, visible: vec![1] }).is_err(), "another part's subparts");
    }

    #[test]
    fn an_auxiliary_depth_draw_takes_the_toggles_rows_and_clip_and_nothing_else() {
        let base = VertexUniforms::default();
        let view = ViewInputs {
            constants: std::array::from_fn(|i| [i as f32; 4]),
            guest_size: (640, 480),
            size: (640, 480),
            z_scale: 1000.0,
            eye_view: false,
            w_clip: Some(([2.0, 900.0], true)),
        };
        let mut vertex = frame_vertex(&base, &view);
        let mut pixel = frame_pixel(&PixelUniforms::default(), &view);
        let (before_v, before_p) = (vertex.clone(), pixel);
        let aux = AuxDepth {
            at_hand: false,
            scale: 0.5,
            rows: [[9.0; 4], [8.0; 4], [7.0; 4], [6.0; 4]],
            clip: [1.0, 900.0],
            rest_rows: [[0.0; 4], [1.0; 4], [2.0; 4], [3.0; 4]],
            rest_clip: [2.0, 900.0],
        };
        with_aux_depth(&mut vertex, &mut pixel, &aux);
        assert_eq!(vertex.constants[..4], aux.rows);
        assert_eq!(vertex.constants[4..], before_v.constants[4..], "the view's other constants");
        assert_eq!((vertex.w_clip, vertex.w_clamp), (Some([1.0, 900.0]), true));
        assert_eq!(pixel.depth_range, [1.0, 900.0]);
        assert_eq!(pixel.depth, before_p.depth, "the W-buffer's scale is the view's");
    }

    /// The gun at the hand, from a known hand pose to the eye's screen. The
    /// hand aims level ahead, then 30 degrees down, then 30 degrees left;
    /// hand aim turns the retail camera with it, the eye stays level. The
    /// retail weapon root (in the retail camera's frame) is moved to the
    /// hand by `X = W * R^-1` and its barrel tip projected through the
    /// draw's rows: under the eye's ([`aux_at_eye`]) the tip goes down, then
    /// left, with the hand; under the guest's rows (the retail camera's)
    /// it goes the other way, the bug the eye's rows fix.
    #[test]
    fn the_gun_at_the_hand_moves_on_the_eyes_screen_with_the_hand() {
        use frame_scene::{NodeMatrix, RenderCamera};
        use crate::hand_pose::{GunHand, camera_frame, gun_transform};
        let camera = |forward: [f32; 3]| RenderCamera {
            position: [10.0, 20.0, 3.0],
            forward,
            up: [0.0, 0.0, 1.0],
            fov: 1.2,
            projection_xy: None,
            viewport: [0, 0, 640, 480],
            near: 0.0625,
            far: 512.0,
        };
        let aim = |yaw: f32, pitch: f32| {
            let (y, p) = (yaw.to_radians(), pitch.to_radians());
            [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()]
        };
        // The eye: level, ahead (+x), at the retail camera.
        let eye = camera(aim(0.0, 0.0));
        let eye_rows = crate::program::ViewInputs::from_camera(&eye, (640, 480)).constants;
        // Where the barrel tip lands on screen, `(x, y)` in NDC, under the
        // eye's rows (`at_eye`) or the guest's (the retail camera's).
        let tip = |yaw: f32, pitch: f32, at_eye: bool| -> [f32; 2] {
            let retail = camera(aim(yaw, pitch));
            let frame = camera_frame(&retail).unwrap();
            // The retail weapon root: ahead, right and below the retail eye,
            // barrel along the camera.
            let root = NodeMatrix { position: frame.point([0.13, -0.05, -0.06]), ..frame };
            let hand = GunHand { offset: [0.15, -0.06, -0.1], forward: retail.forward, up: frame.up };
            let x = gun_transform(&retail, &hand, Some(&root)).unwrap();
            let p = x.point(root.point([0.3, 0.0, 0.0]));
            let guest = crate::program::ViewInputs::from_camera(&retail, (640, 480)).constants;
            let k = 0.125;
            let aux = AuxDepth {
                at_hand: false,
                scale: k,
                rows: std::array::from_fn(|i| guest[i].map(|v| v * k)),
                clip: [0.5 * k, 16_777_215.0],
                rest_rows: std::array::from_fn(|i| guest[i]),
                rest_clip: [0.5, 16_777_215.0],
            };
            let drawn = aux_at_eye(&AuxDepth { at_hand: true, ..aux }, &eye_rows[..4], at_eye).unwrap_or(aux);
            let dot = |r: [f32; 4]| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3];
            let w = dot(drawn.rows[3]);
            assert!(w > 0.0, "the tip is ahead of the view");
            [dot(drawn.rows[0]) / w, dot(drawn.rows[1]) / w]
        };
        let ahead = tip(0.0, 0.0, true);
        let down = tip(0.0, -30.0, true);
        let left = tip(30.0, 0.0, true);
        assert!(down[1] < ahead[1] - 0.2, "aimed down, the tip goes down: {ahead:?} -> {down:?}");
        assert!((down[0] - ahead[0]).abs() < 0.05, "and not sideways: {ahead:?} -> {down:?}");
        assert!(left[0] < ahead[0] - 0.2, "aimed left, the tip goes left: {ahead:?} -> {left:?}");
        // The retail camera's rows turn the placed gun back by the hand.
        assert!(tip(0.0, -30.0, false)[1] > tip(0.0, 0.0, false)[1], "the guest's rows: aimed down, up");
        assert!(tip(30.0, 0.0, false)[0] > tip(0.0, 0.0, false)[0], "the guest's rows: aimed left, right");
        // Outside an eye walk, or with the gun not at the hand, the guest's rows.
        let aux = AuxDepth { at_hand: false, scale: 0.5, rows: [[1.0; 4]; 4], clip: [1.0, 2.0], rest_rows: [[2.0; 4]; 4], rest_clip: [2.0, 2.0] };
        assert_eq!(aux_at_eye(&AuxDepth { at_hand: true, ..aux }, &eye_rows[..4], false), None);
        assert_eq!(aux_at_eye(&AuxDepth { at_hand: false, ..aux }, &eye_rows[..4], true), None);
        let on = aux_at_eye(&AuxDepth { at_hand: true, ..aux }, &eye_rows[..4], true).unwrap();
        assert_eq!((on.rows[0], on.clip), (eye_rows[0].map(|v| v * 0.5), aux.clip), "the toggle's scale on the eye's rows, its clip kept");
    }

    /// An additive implementation `index` of the lit fixture (One, One,
    /// no depth writes), as a world layer's pass compiles it.
    fn additive(index: usize) -> tags_material::ResolvedImplementation {
        use crate::object_program::tests::lit;
        let mut imp = lit();
        imp.index = index;
        imp.render_states = vec![
            state(RenderStateType::AlphaBlendEnable, 1),
            state(RenderStateType::SrcBlend, gfx::state::BlendFactor::One.xbox_value()),
            state(RenderStateType::DestBlend, gfx::state::BlendFactor::One.xbox_value()),
            state(RenderStateType::ZWriteEnable, 0),
        ];
        imp
    }

    /// The programs the load reads cover layer 3 at every shader level, not
    /// only the first: an item at level 1 compiles that level's passes.
    #[test]
    fn the_vertex_shaders_read_cover_every_levels_layer_3() {
        use crate::object_program::tests::lit;
        use tags_material::{ResolvedLayer, ResolvedPass};
        let layer = |lod, layer, vs| {
            let mut imp = lit();
            imp.vertex_shader = Some(map::TagId(vs));
            ResolvedLayer { lod, layer, passes: vec![ResolvedPass { index: 0, pass: map::TagId(1), implementations: vec![imp] }] }
        };
        let material = tags_material::Material {
            shader: map::TagId(2), template: map::TagId(3), inputs: Default::default(),
            layers: vec![layer(0, 3, 0xe000_0100), layer(1, 3, 0xe000_0101), layer(2, 3, 0xe000_0102), layer(1, 16, 0xe000_0199)],
        };
        let read: Vec<u32> = object_vertex_shaders(&material).map(|t| t.0).collect();
        assert_eq!(read, [0xe000_0100, 0xe000_0101, 0xe000_0102], "layer 16 is not an object layer");
    }

    /// An item draws the layer-3 pass of its own shader level: a level
    /// whose pass differs gets a part of its own over the same buffer, a
    /// level with the lower level's pass gets none and draws that one.
    #[test]
    fn layer_3_compiles_a_part_for_each_level_whose_pass_differs() {
        use crate::object_program::tests::{lit, rigid_program};
        use tags_material::{ResolvedLayer, ResolvedPass};
        let mut bytes = Vec::new();
        for k in 0..3 {
            for v in [k as f32, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 1.0] {
                bytes.extend(v.to_le_bytes());
            }
        }
        let section = LitSection {
            index: 4,
            geometry: 0,
            influences: 0,
            decompression: [[1.0; 4]; 3],
            streams: vec![Some((1, StreamData { bytes: &bytes, stride: 32 }))],
            vertex_count: 3,
            parts: vec![(0, 0, vec![[0, 1, 2]])],
            subparts: HashMap::new(),
            listed: HashMap::new(),
        };
        // Level 0 draws over layer 1's depth (EQUAL, no write); the later
        // levels write their own.
        let mut over = lit();
        over.render_states = vec![
            state(RenderStateType::AlphaBlendEnable, 0),
            state(RenderStateType::ZWriteEnable, 0),
            state(RenderStateType::ZFunc, gfx::state::CompareFunc::Equal.xbox_value()),
        ];
        let mut own = lit();
        own.render_states = vec![state(RenderStateType::AlphaBlendEnable, 0), state(RenderStateType::ZWriteEnable, 1)];
        let pass = |imp| ResolvedPass { index: 0, pass: map::TagId(0xe000_0001), implementations: vec![imp] };
        let layer3 = |lod, imp| ResolvedLayer { lod, layer: crate::look::LIGHTMAP_LAYER, passes: vec![pass(imp)] };
        let material = tags_material::Material {
            shader: map::TagId(0xe000_0010),
            template: map::TagId(0xe000_0011),
            inputs: Default::default(),
            layers: vec![layer3(0, over), layer3(1, own.clone()), layer3(2, own)],
        };
        let mut materials = HashMap::new();
        materials.insert(0, LitMaterial { material, shader: ShaderValues::default(), properties: Vec::new() });
        let mut vertex = |_: map::TagId, _: u16, _: u8| Ok::<_, String>((rigid_program(), vec![0u16, 3, 2]));
        let mut image = |_: usize, _: map::TagId, _: u32| -> Option<Image> { None };
        let build = lit_model(&[section], &materials, &formats(), &EngineStages::default(), &mut vertex, &mut image);
        assert_eq!(build.taken, vec![0], "{:?}", build.refused);
        let levels: Vec<u8> = build.input.parts.iter().map(|p| p.level).collect();
        assert_eq!(levels, [0, 1], "level 2's pass is level 1's, so it makes no part");
        let state_of = |p: &LitPart| {
            let program = p.implementations[0].expect("compiled").0;
            let s = build.input.programs[program].pass.program.state.as_ref().expect("a state");
            (s.depth_write, s.depth_compare)
        };
        assert_eq!(state_of(&build.input.parts[0]), (false, wgpu::CompareFunction::Equal));
        assert_eq!(state_of(&build.input.parts[1]), (true, wgpu::CompareFunction::LessEqual));
        let buffer = |p: &LitPart| p.implementations[0].unwrap().1;
        assert_eq!(buffer(&build.input.parts[0]), buffer(&build.input.parts[1]), "the same section buffer");
        let index = index_parts(&build.input.parts);
        assert_eq!(part_at(&index, 4, 0, 2), Some(1), "an item at level 2 draws level 1's");
    }

    #[test]
    fn a_materials_world_layer_passes_compile_over_its_layer_3_buffers() {
        use crate::object_program::tests::{lit, rigid_program};
        use tags_material::{ResolvedLayer, ResolvedPass, StageTexture, TextureSource};
        let mut bytes = Vec::new();
        for k in 0..3 {
            for v in [k as f32, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 1.0] {
                bytes.extend(v.to_le_bytes());
            }
        }
        let section = LitSection {
            index: 4,
            geometry: 0,
            influences: 0,
            decompression: [[1.0; 4]; 3],
            streams: vec![Some((1, StreamData { bytes: &bytes, stride: 32 }))],
            vertex_count: 3,
            parts: vec![(0, 0, vec![[0, 1, 2]])],
            subparts: HashMap::new(),
            listed: HashMap::new(),
        };
        let mut opaque = lit();
        opaque.render_states = vec![state(RenderStateType::AlphaBlendEnable, 0), state(RenderStateType::ZWriteEnable, 1)];
        // Implementation 1 of layer 7's first pass has no vertex program:
        // it draws nothing.
        let mut nothing = additive(1);
        nothing.vertex_shader = None;
        // Layer 8's samples the lightmap, which the draw binds only in
        // layer 3.
        let mut lightmapped = additive(0);
        lightmapped.textures[3] = Some(StageTexture { source: TextureSource::Lightmap, size: None, stage_size: None });
        lightmapped.pixel_shader = shaders::PixelShaderDef { texture_modes: 1 << 15, ..Default::default() }.to_bytes();
        let pass = |index: usize, implementations| ResolvedPass { index, pass: map::TagId(0xe000_0001), implementations };
        let material = tags_material::Material {
            shader: map::TagId(0xe000_0010),
            template: map::TagId(0xe000_0011),
            inputs: Default::default(),
            layers: vec![
                ResolvedLayer { lod: 0, layer: crate::look::LIGHTMAP_LAYER, passes: vec![pass(0, vec![opaque])] },
                ResolvedLayer { lod: 0, layer: 7, passes: vec![pass(0, vec![additive(0), nothing]), pass(1, vec![additive(0)])] },
                ResolvedLayer { lod: 0, layer: 8, passes: vec![pass(0, vec![lightmapped])] },
                // Level 1's layer 7, which an item at level 1 draws.
                ResolvedLayer { lod: 1, layer: 7, passes: vec![pass(0, vec![additive(0)])] },
            ],
        };
        let mut materials = HashMap::new();
        materials.insert(0, LitMaterial { material, shader: ShaderValues::default(), properties: Vec::new() });
        let mut vertex = |_: map::TagId, _: u16, _: u8| Ok::<_, String>((rigid_program(), vec![0u16, 3, 2]));
        let mut image = |_: usize, _: map::TagId, _: u32| -> Option<Image> { None };
        let build = lit_model(&[section], &materials, &formats(), &EngineStages::default(), &mut vertex, &mut image);
        assert_eq!(build.taken, vec![0], "{:?}", build.refused);
        assert_eq!(build.input.layers.len(), 2, "layer 7's part at each level; layer 8's does not compile");
        let far = &build.input.layers[1];
        assert_eq!((far.layer, far.level, far.section, far.part, far.passes.len()), (7, 1, 4, 0, 1), "level 1's own part");
        assert_eq!(far.passes[0].implementations[0], Some((3, 0)), "compiled after level 0's, over the same buffer");
        let p = &build.input.layers[0];
        assert_eq!((p.layer, p.level, p.section, p.part, p.indices.clone(), p.shader_tag), (7, 0, 4, 0, 0..3, 0xe000_0010));
        assert_eq!(p.passes.len(), 2, "each pass of the layer, in order");
        assert_eq!((p.passes[0].count, p.passes[0].empty), (2, 0b10));
        assert_eq!(p.passes[0].implementations[..2], [Some((1, 0)), None], "after layer 3's program, over its buffer");
        assert_eq!((p.passes[1].count, p.passes[1].implementations[0]), (1, Some((2, 0))));
        assert_eq!(build.input.buffers.len(), 1, "the same declaration: one buffer");
        assert!(build.input.programs[1].pass.program.state.as_ref().unwrap().blend.is_some(), "its blend kept");
        let overlay = &build.input.programs[1].pass;
        assert!(overlay.surface_fog);
        let source = crate::surface_fog::object_source(&overlay.program.wgsl).unwrap();
        shaders::validate(&source).unwrap();
        let body = crate::surface_fog::object_source(&build.input.programs[0].pass.program.wgsl).unwrap();
        assert!(body.contains("out.model_point = "));
        assert!(body.contains("object_form(r.color.rgb, v.model_point, xps.formation.x)"));
        shaders::validate(&body).unwrap();
        assert!(build.input.programs[0].pass.program.state.as_ref().unwrap().blend.is_none());
        assert_eq!(build.layer_refused.len(), 1, "{:?}", build.layer_refused);
        let (m, layer, why) = &build.layer_refused[0];
        assert_eq!((*m, *layer), (0, 8));
        assert!(why.contains("only in layer 3"), "{why}");
        assert!(build.input.valid_draw_references());
    }

    #[test]
    fn a_material_with_only_overlay_parts_compiles_without_a_base_pass() {
        use crate::object_program::tests::{lit, rigid_program};
        use tags_material::{ResolvedLayer, ResolvedPass};
        let mut bytes = Vec::new();
        for k in 0..3 {
            for v in [k as f32, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 1.0] {
                bytes.extend(v.to_le_bytes());
            }
        }
        let section = LitSection {
            index: 1,
            geometry: 0,
            influences: 0,
            decompression: [[1.0; 4]; 3],
            streams: vec![Some((1, StreamData { bytes: &bytes, stride: 32 }))],
            vertex_count: 3,
            parts: vec![(0, 0, vec![[0, 1, 2]])],
            subparts: HashMap::new(),
            listed: HashMap::new(),
        };
        // The destination times the source: DestColor, Zero.
        let mut multiply = lit();
        multiply.render_states = vec![
            state(RenderStateType::AlphaBlendEnable, 1),
            state(RenderStateType::SrcBlend, gfx::state::BlendFactor::DestColor.xbox_value()),
            state(RenderStateType::DestBlend, gfx::state::BlendFactor::Zero.xbox_value()),
            state(RenderStateType::ZWriteEnable, 0),
        ];
        let pass = |implementations| ResolvedPass { index: 0, pass: map::TagId(0xe000_0001), implementations };
        let material = tags_material::Material {
            shader: map::TagId(0xe000_0020),
            template: map::TagId(0xe000_0021),
            inputs: Default::default(),
            layers: vec![
                ResolvedLayer { lod: 0, layer: usize::from(crate::layer_pass::OVERLAY_LAYER), passes: vec![pass(vec![multiply])] },
            ],
        };
        assert!(OBJECT_LAYERS.contains(&crate::layer_pass::OVERLAY_LAYER));
        let mut materials = HashMap::new();
        materials.insert(0, LitMaterial { material, shader: ShaderValues::default(), properties: Vec::new() });
        let mut vertex = |_: map::TagId, _: u16, _: u8| Ok::<_, String>((rigid_program(), vec![0u16, 3, 2]));
        let mut image = |_: usize, _: map::TagId, _: u32| -> Option<Image> { None };
        let build = lit_model(&[section], &materials, &formats(), &EngineStages::default(), &mut vertex, &mut image);
        assert!(build.input.parts.is_empty());
        assert!(!build.input.is_empty());
        assert!(build.layer_refused.is_empty(), "{:?}", build.layer_refused);
        assert_eq!(build.input.layers.len(), 1, "layer 2's part");
        let p = &build.input.layers[0];
        assert_eq!((p.layer, p.section, p.part, p.shader_tag), (crate::layer_pass::OVERLAY_LAYER, 1, 0, 0xe000_0020));
        let (program, buffer) = p.passes[0].implementations[0].expect("compiled");
        assert_eq!((program, buffer), (0, 0));
        assert!(build.input.programs[program].pass.program.state.as_ref().unwrap().blend.is_some(), "its blend kept");
        assert!(build.input.valid_draw_references());
    }

    #[test]
    fn a_camouflage_pass_binds_the_scene_copy_in_the_sorted_handlers_layers_only() {
        use crate::object_program::SCENE_COPY_TEXTURE;
        use crate::object_program::tests::rigid_program;
        use tags_material::{ResolvedLayer, ResolvedPass, StageTexture, TextureSource};
        let mut bytes = Vec::new();
        for k in 0..3 {
            for v in [k as f32, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 1.0] {
                bytes.extend(v.to_le_bytes());
            }
        }
        let section = LitSection {
            index: 4,
            geometry: 0,
            influences: 0,
            decompression: [[1.0; 4]; 3],
            streams: vec![Some((1, StreamData { bytes: &bytes, stride: 32 }))],
            vertex_count: 3,
            parts: vec![(0, 0, vec![[0, 1, 2]])],
            subparts: HashMap::new(),
            listed: HashMap::new(),
        };
        let mut vertex = |_: map::TagId, _: u16, _: u8| Ok::<_, String>((rigid_program(), vec![0u16, 3, 2]));
        let mut image = |_: usize, _: map::TagId, _: u32| -> Option<Image> { None };
        let engine = EngineStages { scene_copy: true, ..EngineStages::default() };
        let mut camo = additive(0);
        camo.textures[1] = Some(StageTexture { source: TextureSource::Engine(SCENE_COPY_TEXTURE), size: None, stage_size: None });
        camo.pixel_shader = shaders::PixelShaderDef { texture_modes: 1 << 5, ..Default::default() }.to_bytes();
        let pass = |implementations| ResolvedPass { index: 0, pass: map::TagId(0xe000_0001), implementations };
        let shader = map::TagId(0xe000_0020);
        let camouflage = tags_material::Material {
            shader,
            template: map::TagId(0xe000_0021),
            inputs: Default::default(),
            layers: vec![
                ResolvedLayer { lod: 0, layer: usize::from(CAMO_LAYER), passes: vec![pass(vec![camo.clone()])] },
                ResolvedLayer { lod: 0, layer: usize::from(HOLOGRAM_LAYER), passes: vec![pass(vec![camo.clone()])] },
                ResolvedLayer { lod: 0, layer: 7, passes: vec![pass(vec![camo])] },
            ],
        };
        let overrides = HashMap::from([(OVERRIDE_MATERIAL, LitMaterial { material: camouflage, shader: ShaderValues::default(), properties: Vec::new() })]);
        let sections = override_sections(std::slice::from_ref(&section));
        let built = lit_model(&sections, &overrides, &formats(), &engine, &mut vertex, &mut image);
        let mut layers: Vec<u8> = built.input.layers.iter().map(|p| p.layer).collect();
        layers.sort_unstable();
        assert_eq!(layers, [CAMO_LAYER, HOLOGRAM_LAYER], "{:?}", built.layer_refused);
        let program = built.input.layers[0].passes[0].implementations[0].unwrap().0;
        let compiled = &built.input.programs[program];
        assert_eq!(compiled.pass.scene_copy, [false, true, false, false]);
        assert_eq!(compiled.pass.view, [false; 4]);
        assert_eq!(compiled.images[1], None, "the copy is bound per encode");
        assert_eq!(built.layer_refused.len(), 1, "{:?}", built.layer_refused);
        assert_eq!(built.layer_refused[0].1, 7);
        assert!(built.layer_refused[0].2.contains("scene copy"), "{}", built.layer_refused[0].2);
        // Without the host's copy the layers stay on D3D.
        let without = lit_model(&sections, &overrides, &formats(), &EngineStages::default(), &mut vertex, &mut image);
        assert!(without.input.layers.is_empty());
    }

    #[test]
    fn the_scene_copy_is_made_once_a_call_at_the_scaled_size() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let mut lit = LitObjects::new(&ctx.device);
        let color = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("color"),
            size: wgpu::Extent3d { width: 1280, height: 960, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let color = color.create_view(&Default::default());
        let first = lit.scene_copy(&ctx.device, &color, (640, 480), gfx::external::TargetCopy::Reference);
        assert_eq!(first.extent, (640, 480));
        assert_eq!((first.view.texture().width(), first.view.texture().height()), (640, 480));
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        first.record(&ctx.device, &mut encoder);
        ctx.queue.submit([encoder.finish()]);
        // A different render scale makes the copy again at its size.
        let other = lit.scene_copy(&ctx.device, &color, (1280, 960), gfx::external::TargetCopy::Reference);
        assert_eq!((other.view.texture().width(), other.view.texture().height()), (320, 240));
    }

    #[test]
    fn an_override_shaders_camouflage_passes_compile_over_every_part_after_the_models_own() {
        use crate::object_program::VIEW_TEXTURE;
        use crate::object_program::tests::{lit, rigid_program};
        use tags_material::{ResolvedLayer, ResolvedPass, StageTexture, TextureSource};
        let mut bytes = Vec::new();
        for k in 0..3 {
            for v in [k as f32, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 1.0] {
                bytes.extend(v.to_le_bytes());
            }
        }
        let section = LitSection {
            index: 4,
            geometry: 0,
            influences: 0,
            decompression: [[1.0; 4]; 3],
            streams: vec![Some((1, StreamData { bytes: &bytes, stride: 32 }))],
            vertex_count: 3,
            parts: vec![(0, 0, vec![[0, 1, 2]]), (1, 0, vec![[2, 1, 0]])],
            subparts: HashMap::new(),
            listed: HashMap::new(),
        };
        // The parts' own material: layer 3 only.
        let mut opaque = lit();
        opaque.render_states = vec![state(RenderStateType::AlphaBlendEnable, 0), state(RenderStateType::ZWriteEnable, 1)];
        let mut materials = HashMap::new();
        materials.insert(0, LitMaterial { material: material(vec![opaque]), shader: ShaderValues::default(), properties: Vec::new() });
        let mut vertex = |_: map::TagId, _: u16, _: u8| Ok::<_, String>((rigid_program(), vec![0u16, 3, 2]));
        let mut image = |_: usize, _: map::TagId, _: u32| -> Option<Image> { None };
        let engine = EngineStages { view: true, ..EngineStages::default() };
        let mut model = lit_model(std::slice::from_ref(&section), &materials, &formats(), &engine, &mut vertex, &mut image);
        assert_eq!(model.taken, vec![0], "{:?}", model.refused);
        // A camouflage shader: one additive pass sampling the view at
        // stage 1, in layers 18, 19 and 21 and again in layer 7.
        let mut camo = additive(0);
        camo.textures[1] = Some(StageTexture { source: TextureSource::Engine(VIEW_TEXTURE), size: None, stage_size: None });
        camo.pixel_shader = shaders::PixelShaderDef { texture_modes: 1 << 5, ..Default::default() }.to_bytes();
        let pass = |implementations| ResolvedPass { index: 0, pass: map::TagId(0xe000_0001), implementations };
        let shader = map::TagId(0xe000_0020);
        let mut driven = camo.clone();
        driven.render_states.push(state(RenderStateType::BlendColor, 0x6d12_3456));
        driven.engine_render_states.push(tags::shader::ExternalBinding { bytes: [1, 0, 0, 40] });
        let camouflage = tags_material::Material {
            shader,
            template: map::TagId(0xe000_0021),
            inputs: Default::default(),
            layers: vec![
                ResolvedLayer { lod: 0, layer: usize::from(CAMO_LAYER), passes: vec![pass(vec![driven])] },
                ResolvedLayer { lod: 0, layer: usize::from(CAMO_MODULATE_LAYER), passes: vec![pass(vec![camo.clone()])] },
                ResolvedLayer { lod: 0, layer: usize::from(HOLOGRAM_LAYER), passes: vec![pass(vec![camo.clone()])] },
                ResolvedLayer { lod: 0, layer: 7, passes: vec![pass(vec![camo])] },
            ],
        };
        let overrides = HashMap::from([(OVERRIDE_MATERIAL, LitMaterial { material: camouflage, shader: ShaderValues::default(), properties: Vec::new() })]);
        let sections = override_sections(std::slice::from_ref(&section));
        assert!(sections[0].parts.iter().all(|(_, m, _)| *m == OVERRIDE_MATERIAL));
        let built = lit_model(&sections, &overrides, &formats(), &engine, &mut vertex, &mut image);
        assert!(built.taken.is_empty(), "it has no layer 3");
        let first = &overrides[&OVERRIDE_MATERIAL];
        let mut other = LitMaterial { material: first.material.clone(), shader: first.shader, properties: Vec::new() };
        other.material.shader = map::TagId(shader.0 + 1);
        let batch = lit_overrides(&sections, [first, &other], &formats(), &engine, &mut vertex, &mut image);
        assert_eq!(batch.buffers.len(), built.input.buffers.len(), "one gather per declaration");
        assert_eq!(batch.layers.len(), 2 * built.input.layers.len());
        assert!(batch.valid_draw_references());
        for id in [shader.0, other.material.shader.0] {
            assert_eq!(batch.layers.iter().filter(|p| p.shader_tag == id).count(), 6);
            assert_eq!(batch.layer_refused[&(7, id)], built.input.layer_refused[&(7, shader.0)]);
        }

        assert_eq!(built.input.layers.len(), 6, "layers 18, 19 and 21 over both parts");
        assert!(built.input.layers.iter().all(|p| p.shader_tag == shader.0));
        for layer in OVERRIDE_LAYERS {
            let parts: Vec<u8> = built.input.layers.iter().filter(|p| p.layer == layer).map(|p| p.part).collect();
            assert_eq!(parts, [0, 1], "layer {layer}");
        }
        let refused: Vec<(u8, &str)> = built.layer_refused.iter().map(|(_, l, why)| (*l, why.as_str())).collect();
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert_eq!(refused[0].0, 7, "the view is copied only for the sorted handlers' layers");
        assert!(refused[0].1.contains("view's own target"), "{}", refused[0].1);
        let camo_program = built.input.layers[0].passes[0].implementations[0].unwrap().0;
        assert_eq!(built.input.programs[camo_program].pass.view, [false, true, false, false]);
        assert_eq!(built.input.programs[camo_program].images[1], None, "the copy is bound per encode");
        // The layer-18 packet uses the object's root value for RGB over
        // the pass's static alpha. A skipped, unrestored write must
        // leave the same raw word as the device already holds.
        let instance = frame_scene::InstanceKey(7);
        let item = LayerItem {
            slot: 0, key: ItemKey { shader: shader.0, ..key(4, 0, 0) }, level: 0, pass: 0, owner: LayerOwner::Object(instance),
            model: 1, rows: 0..3, lighting: Some(Lighting { words: [0; 30], root: Some(0.5f32.to_bits()), functions: Default::default() }),
            flags: PartFlags::NONE, subparts: None, refusal: None, prt: None,
        };
        let layer_pass = LayerPass {
            layer: CAMO_LAYER, stencil_off: false, texaccum: false, items: 0..1, remainder: 0,
            inputs: frame_scene::LayerInputs { defaults: Some(Default::default()), ..Default::default() },
        };
        let plan = |held, ownership| {
            let mut entry = entry();
            for (field, value) in &mut entry.0 {
                match field {
                    RenderStateType::BlendColor => *value = held,
                    RenderStateType::BlendOp => *value = gfx::state::BlendOp::Add.xbox_value(),
                    _ => {}
                }
            }
            plan_layer_part_at_entry(&built.input.layers, Some(0), &|i| Some(&built.input.programs.get(i)?.pass),
                instance, CAMO_LAYER, &[[1.0; 4]; 3], &layer_pass, &item, &entry, None, None, None, ownership)
        };
        let draw = &plan(0x6d80_8080, LayerState::GuestPrefix).unwrap()[0];
        assert_eq!(draw.state.blend_color(), wgpu::Color { r: 128.0 / 255.0, g: 128.0 / 255.0, b: 128.0 / 255.0, a: 109.0 / 255.0 });
        assert!(plan(0x6d00_0000, LayerState::GuestPrefix).unwrap_err().to_string().contains("BLENDCOLOR would leave"));
        assert_eq!(plan(0x6d00_0000, LayerState::Native).unwrap()[0].state.blend_color(), draw.state.blend_color());
        let (programs, buffers) = (model.input.programs.len(), model.input.buffers.len());
        let own_parts = model.input.parts.len();
        assert_eq!(own_parts, 2, "both parts draw the model's own layer 3");
        let theirs = built.input.layers[0].passes[0].implementations[0].unwrap();
        // The override gathers the model's own section: its buffer is the
        // model's, not a second copy.
        let held = model.input.buffers.iter().position(|b| *b == built.input.buffers[theirs.1]);
        model.input.append(built.input);
        assert_eq!(model.input.layers.len(), 6);
        assert_eq!(model.input.parts.len(), own_parts, "the model's layer-3 parts alone");
        assert_eq!(
            model.input.layers[0].passes[0].implementations[0],
            Some((theirs.0 + programs, held.unwrap_or(theirs.1 + buffers))),
            "moved past the model's programs, onto the model's buffer"
        );
        assert!(held.is_none() || model.input.buffers.len() <= buffers + 1);
        assert!(model.input.valid_draw_references());
        // Without the host's copy the camouflage pass does not compile.
        let without = lit_model(&sections, &overrides, &formats(), &EngineStages::default(), &mut vertex, &mut image);
        assert!(without.input.layers.is_empty());
        assert!(without.layer_refused.iter().any(|(_, l, _)| *l == CAMO_LAYER));
        assert!(without.layer_refused.iter().any(|(_, l, _)| *l == CAMO_MODULATE_LAYER));
        assert!(without.layer_refused.iter().any(|(_, l, _)| *l == HOLOGRAM_LAYER));
    }

    /// [`formats`] with a PRT stream record: semantic 2 (the normal) as
    /// three normalised shorts, then four bytes skipped (10 a vertex).
    fn prt_formats() -> StreamFormats {
        let size = crate::object_streams::STREAM_FORMAT_SIZE;
        let base = formats();
        let mut t = vec![0u8; (usize::from(PRT_STREAM) + 1) * size];
        t[size..size + 8].copy_from_slice(&[1, 0, 2, 3, 1, 2, 2, 0xff]);
        let l = usize::from(COLOUR_STREAM) * size;
        t[l..l + 4].copy_from_slice(&[COLOUR_STREAM, 7, 1, 0xff]);
        let p = usize::from(PRT_STREAM) * size;
        t[p..p + 6].copy_from_slice(&[PRT_STREAM, 2, 14, 0xfe, 4, 0xff]);
        let f = StreamFormats::from_bytes(&t);
        assert_eq!(f.elements(1), base.elements(1));
        f
    }

    #[test]
    fn layer_5_compiles_a_prt_variant_whose_stream_feeds_its_registers() {
        use crate::object_program::tests::rigid_program;
        use tags_material::{ResolvedLayer, ResolvedPass};
        let mut bytes = Vec::new();
        for k in 0..3 {
            for v in [k as f32, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 1.0] {
                bytes.extend(v.to_le_bytes());
            }
        }
        let section = LitSection {
            index: 4,
            geometry: 0,
            influences: 0,
            decompression: [[1.0; 4]; 3],
            streams: vec![Some((1, StreamData { bytes: &bytes, stride: 32 }))],
            vertex_count: 3,
            parts: vec![(0, 0, vec![[0, 1, 2]])],
            subparts: HashMap::new(),
            listed: HashMap::new(),
        };
        let mut opaque = crate::object_program::tests::lit();
        opaque.render_states = vec![state(RenderStateType::AlphaBlendEnable, 0), state(RenderStateType::ZWriteEnable, 1)];
        let pass = |implementations| ResolvedPass { index: 0, pass: map::TagId(0xe000_0001), implementations };
        let material = tags_material::Material {
            shader: map::TagId(0xe000_0010),
            template: map::TagId(0xe000_0011),
            inputs: Default::default(),
            layers: vec![
                ResolvedLayer { lod: 0, layer: crate::look::LIGHTMAP_LAYER, passes: vec![pass(vec![opaque])] },
                ResolvedLayer { lod: 0, layer: usize::from(PRT_LAYER), passes: vec![pass(vec![additive(0)])] },
            ],
        };
        let mut materials = HashMap::new();
        materials.insert(0, LitMaterial { material, shader: ShaderValues::default(), properties: Vec::new() });
        let mut vertex = |_: map::TagId, _: u16, _: u8| Ok::<_, String>((rigid_program(), vec![0u16, 3, 2]));
        let mut image = |_: usize, _: map::TagId, _: u32| -> Option<Image> { None };
        let build = lit_model(std::slice::from_ref(&section), &materials, &prt_formats(), &EngineStages::default(), &mut vertex, &mut image);
        assert!(build.layer_refused.is_empty(), "{:?}", build.layer_refused);
        let p = &build.input.layers[0];
        assert_eq!(p.layer, PRT_LAYER);
        assert_eq!(p.passes[0].implementations[0], Some((1, 0)), "the plain variant over layer 3's buffer");
        assert_eq!(p.passes[0].prt[0], Some((2, 1)), "the PRT variant over the section's registers only");
        assert_eq!(build.input.buffers[1].registers, [0, 1], "the PRT stream feeds v2");
        let prt = build.input.programs[2].pass.prt.as_ref().expect("the PRT variant's stream");
        assert_eq!(prt.registers, [2]);
        assert_eq!(prt.provided & 0b111, 0b111);
        assert_eq!(prt.last_constant, None);
        assert!(build.input.programs[1].pass.prt.is_none());
        assert!(build.input.valid_draw_references());
        // Without a PRT record the plain variant still compiles; the PRT
        // one is named.
        let build = lit_model(&[section], &materials, &formats(), &EngineStages::default(), &mut vertex, &mut image);
        assert_eq!(build.input.layers[0].passes[0].prt[0], None);
        assert!(build.layer_refused.iter().any(|(_, l, why)| *l == PRT_LAYER && why.contains("PRT")), "{:?}", build.layer_refused);
    }

    #[test]
    fn a_prt_item_draws_its_passes_prt_variant_with_its_constants() {
        use crate::object_program::tests::rigid_program;
        use frame_scene::{InstanceKey, LayerInputs, PrtStream};
        let plain = object_layer_pass(map::TagId(0xe000_0001), &additive(0), &[], &rigid_program(), crate::program::INPUT_MASK, [shaders::vsh::InputFetch::Float; 16])
            .unwrap_or_else(|e| panic!("{e}"));
        let mut with_prt = plain.clone();
        with_prt.prt = Some(PrtInput {
            semantics: vec![0, 3, 2],
            streams: vec![],
            registers: vec![2],
            provided: crate::program::INPUT_MASK,
            fetch: [shaders::vsh::InputFetch::Float; 16],
            last_constant: Some(70),
        });
        let passes = [plain, with_prt];
        let pass_of = |i: usize| passes.get(i);
        let layers = [LitLayerPart {
            layer: PRT_LAYER,
            level: 0,
            section: 4,
            part: 0,
            decompression: [[0.0; 4]; 3],
            shader_tag: 0xe5da_0465,
            shader: ShaderValues::default(),
            indices: 0..3,
            subparts: None,
            listed: None,
            passes: vec![LitLayerPass {
                count: 1,
                implementations: [Some((0, 0)), None, None, None, None],
                empty: 0,
                prt: [Some((1, 1)), None, None, None, None],
                ..Default::default()
            }],
        }];
        let pass = LayerPass {
            layer: PRT_LAYER,
            stencil_off: false,
            texaccum: false,
            items: 0..1,
            remainder: 0,
            inputs: LayerInputs { defaults: Some(Defaults::default()), ..LayerInputs::default() },
        };
        let constants: Vec<[f32; 4]> = (0..3).map(|n| [n as f32 + 1.0; 4]).collect();
        let stream = PrtStream { kind: PRT_STREAM, stride: 10, data: 0x8000_1000, constants };
        let item = LayerItem {
            slot: 3,
            key: key(4, 0, 0),
            level: 0, pass: 0, owner: LayerOwner::Object(InstanceKey(1)),
            model: 0xe100_0001,
            rows: 0..3,
            lighting: Some(Lighting { words: [0u32; 30], root: Some(0), functions: Default::default() }),
            flags: PartFlags::NONE,
            subparts: None,
            refusal: None,
            prt: Some(stream.clone()),
        };
        let rows = [[1.0f32; 4]; 3];
        // The device's blend op reads (the additive pass inherits it).
        let mut e = entry();
        e.0.retain(|(t, _)| *t != RenderStateType::BlendOp);
        e.0.push((RenderStateType::BlendOp, 0x8006));
        let plan = |item: &LayerItem| plan_layer_part(&layers, Some(0), &pass_of, InstanceKey(1), PRT_LAYER, &rows, &pass, item, &e);
        let d = plan(&item).unwrap();
        assert_eq!((d[0].program, d[0].buffer), (1, 1), "the PRT variant");
        assert_eq!(d[0].vertex.constants[68..71], [[1.0; 4], [2.0; 4], [3.0; 4]]);
        assert_eq!(d[0].prt, Some((stream.clone(), None)), "its stream still to gather");
        let plain = LayerItem { prt: None, ..item.clone() };
        assert_eq!(plan(&plain).unwrap()[0].program, 0, "without a stream, the plain variant");
        // The program reads c[70]: two constants do not reach it.
        let short = LayerItem { prt: Some(PrtStream { constants: vec![[0.0; 4]; 2], ..stream }), ..item };
        assert!(plan(&short).unwrap_err().to_string().contains("c[70]"));
    }

    /// A gathered stream equal to one held draws from the held buffer: no
    /// staged bytes, no queue write and no buffer the next frame. A new
    /// stream gets a new buffer written ahead of its submission, and the
    /// least recently drawn of [`HELD_STREAMS`] goes.
    #[test]
    fn a_repeated_gathered_stream_is_drawn_from_its_held_buffer() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let pool = gfx::ring::UploadPool::default();
        let stream = |tag: u8| Arc::new((0..48u8).map(|v| [v ^ tag; SLOT]).collect::<Vec<_>>());
        let mut held = HeldStreams::default();
        let frame = |held: &mut HeldStreams, vertices: &Arc<Vec<[u8; SLOT]>>| {
            let arena = pool.begin();
            let before = gfx::churn::snapshot();
            let buffer = held.buffer(&ctx.device, &ctx.queue, &arena, vertices);
            arena.flush(&ctx.queue);
            ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            (buffer, gfx::churn::snapshot() - before)
        };
        // The arena's own ring, made once and pooled.
        pool.begin().stage(&ctx.device, &ctx.queue, &[0; 4]);
        let (a, spent) = frame(&mut held, &stream(1));
        assert_eq!((spent.buffers_created, spent.queue_writes), (1, 1), "a new stream: its buffer, written once");
        assert_eq!(a.size(), 48 * SLOT as u64);
        // The next frame's gather is a new Vec with the same bytes.
        let (again, spent) = frame(&mut held, &stream(1));
        assert_eq!(again, a, "the held buffer");
        assert_eq!((spent.buffers_created, spent.queue_writes), (0, 0), "nothing staged, nothing written");
        let (b, _) = frame(&mut held, &stream(2));
        assert_ne!(b, a);
        assert_eq!(frame(&mut held, &stream(1)).0, a, "two streams held side by side");
        // A third evicts the least recently drawn (stream 2).
        let (c, _) = frame(&mut held, &stream(3));
        assert_ne!(c, b);
        assert_eq!(frame(&mut held, &stream(1)).0, a);
        let (b2, spent) = frame(&mut held, &stream(2));
        assert_ne!(b2, b, "stream 2 went: a buffer of its own again");
        assert_eq!(spent.buffers_created, 1);
    }

    /// [`formats`]' type 1 with the streams a structure-lit record's draw
    /// adds, as the disc's table holds them (`0x0043f408`): `0x2e` the
    /// vertex colour (semantic 14, a `D3DCOLOR`), `0x30` the lighting
    /// vector (semantic 8, a normalised 11:11:10 triple).
    fn structure_formats() -> StreamFormats {
        let size = crate::object_streams::STREAM_FORMAT_SIZE;
        let mut t = vec![0u8; (usize::from(LIGHTING_STREAM) + 1) * size];
        t[size..size + 8].copy_from_slice(&[1, 0, 2, 3, 1, 2, 2, 0xff]);
        let l = usize::from(COLOUR_STREAM) * size;
        t[l..l + 4].copy_from_slice(&[COLOUR_STREAM, 14, 17, 0xff]);
        let v = usize::from(LIGHTING_STREAM) * size;
        t[v..v + 4].copy_from_slice(&[LIGHTING_STREAM, 8, 16, 0xff]);
        StreamFormats::from_bytes(&t)
    }

    /// Shaped like a `lightmap_pervertex` rigid program: the position and
    /// the coordinate from the section's own streams, the vertex colour
    /// (`v2`) and the lighting vector (`v3`) into the diffuse.
    fn structure_lit_program() -> Vec<u8> {
        use shaders::vsh::encode::{Inst, Operand as O, program};
        use shaders::vsh::{MacOp, OutReg};
        let r = |n| O::r(n);
        program(&[
            Inst::mac(MacOp::Mul, Some(O::v(0)), Some(O::c(170)), None).to_temp(0, 0xf),
            Inst::mac(MacOp::Add, Some(r(0)), None, Some(O::c(171))).to_temp(0, 0xf),
            Inst::mac(MacOp::Dp4, Some(r(0)), Some(O::c(50)), None).to_temp(1, 8),
            Inst::mac(MacOp::Dp4, Some(r(0)), Some(O::c(51)), None).to_temp(1, 4),
            Inst::mac(MacOp::Dp4, Some(r(0)), Some(O::c(52)), None).to_temp(1, 2),
            Inst::mac(MacOp::Mov, Some(O::c(170)), None, None).to_temp(1, 1),
            Inst::mac(MacOp::Dp4, Some(r(1)), Some(O::c(0)), None).to_out(false, OutReg::Pos, 8),
            Inst::mac(MacOp::Dp4, Some(r(1)), Some(O::c(1)), None).to_out(false, OutReg::Pos, 4),
            Inst::mac(MacOp::Dp4, Some(r(1)), Some(O::c(2)), None).to_out(false, OutReg::Pos, 2),
            Inst::mac(MacOp::Dp4, Some(r(1)), Some(O::c(3)), None).to_out(false, OutReg::Pos, 1),
            Inst::mac(MacOp::Mad, Some(O::v(1)), Some(O::c(172).swz("xyxy")), Some(O::c(172).swz("zwzw")))
                .to_out(false, OutReg::T(0), 0xf),
            Inst::mac(MacOp::Mov, Some(O::v(2)), None, None).to_temp(2, 0xf),
            Inst::mac(MacOp::Mad, Some(O::v(3)), Some(O::c(18)), Some(r(2))).to_out(false, OutReg::D0, 0xf),
        ])
    }

    /// A layer-3 material whose one implementation's program is
    /// [`structure_lit_program`] with `semantics`, over one section of
    /// three vertices.
    fn structure_lit_build(semantics: Vec<u16>) -> LitBuild {
        use crate::object_program::tests::lit;
        let mut bytes = Vec::new();
        for k in 0..3 {
            for v in [k as f32, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 1.0] {
                bytes.extend(v.to_le_bytes());
            }
        }
        let section = LitSection {
            index: 4,
            geometry: 0,
            influences: 0,
            decompression: [[1.0; 4]; 3],
            streams: vec![Some((1, StreamData { bytes: &bytes, stride: 32 }))],
            vertex_count: 3,
            parts: vec![(0, 0, vec![[0, 1, 2]])],
            subparts: HashMap::new(),
            listed: HashMap::new(),
        };
        let mut opaque = lit();
        opaque.index = 1;
        opaque.render_states = vec![state(RenderStateType::AlphaBlendEnable, 0), state(RenderStateType::ZWriteEnable, 1)];
        let mut materials = HashMap::new();
        materials.insert(0, LitMaterial { material: material(vec![opaque]), shader: ShaderValues::default(), properties: Vec::new() });
        let code = structure_lit_program();
        let mut vertex = |_: map::TagId, _: u16, _: u8| Ok::<_, String>((code.clone(), semantics.clone()));
        let mut image = |_: usize, _: map::TagId, _: u32| -> Option<Image> { None };
        lit_model(std::slice::from_ref(&section), &materials, &structure_formats(), &EngineStages::default(), &mut vertex, &mut image)
    }

    /// A classification reading the vertex colour and the lighting vector
    /// (`lightmap_pervertex`: semantics 14 and 8, which only a
    /// structure-lit record's draw gives) builds over the streams that draw
    /// adds: the part keeps the implementation for structure-lit records
    /// alone, its program naming the added registers, over the section's
    /// own buffer. A per-pixel classification (semantic 9, the lightmap
    /// coordinate, which no stream of a model draw gives) stays refused, as
    /// the game's stream setup fails for it.
    #[test]
    fn layer_3_compiles_a_structure_lit_program_over_the_streams_the_draw_adds() {
        let build = structure_lit_build(vec![0, 3, 14, 8]);
        assert_eq!(build.taken, vec![0], "{:?}", build.refused);
        assert!(build.implementation_refused.is_empty(), "{:?}", build.implementation_refused);
        let p = &build.input.parts[0];
        assert!(p.implementations[1].is_none(), "the section's own streams leave v2 and v3 unsupplied");
        let (program, buffer) = p.structure_lit[1].expect("the structure-lit program");
        assert_eq!(buffer, 0, "over the section's own buffer");
        assert_eq!(build.input.buffers[0].registers, [0, 1], "the section's registers alone");
        let variant = build.input.programs[program].pass.prt.as_ref().expect("the added registers");
        assert_eq!(variant.registers, [2, 3], "the colour and the lighting vector, by register");
        assert_eq!(variant.provided & 0b1111, 0b1111);
        assert_eq!(variant.last_constant, None);
        assert!(build.input.valid_draw_references());
        let build = structure_lit_build(vec![0, 3, 14, 9]);
        assert_eq!(build.refused.len(), 1, "{:?}", build.refused);
        assert!(build.refused[0].1.contains("lightmap coordinate"), "{}", build.refused[0].1);
    }

    /// Only the structure-lit record draws the structure-lit program; a
    /// record that is not has no implementation to draw, as the game's
    /// stream setup fails for it.
    #[test]
    fn a_structure_lit_record_picks_the_structure_lit_program() {
        let mut p = part(4, 0, [None, None, Some((5, 0)), None, None]);
        p.declared = 3;
        p.structure_lit[1] = Some((6, 0));
        assert_eq!(part_implementation(&p, 1, true), Ok((6, 0)));
        assert!(part_implementation(&p, 1, false).unwrap_err().contains("no implementation 1"));
        assert_eq!(part_implementation(&p, 2, true), Ok((5, 0)), "a base program serves either");
        assert_eq!(part_implementation(&p, 2, false), Ok((5, 0)));
    }

    /// The streams a structure-lit draw gathers, by register as the
    /// program reads them: the colour's `D3DCOLOR`s (a `0x2f` stream's three
    /// bytes moved into one), the lighting vector's packed words, each from
    /// the address its placement gives. A stream the program reads that the
    /// placement does not give, one that does not read and one of another
    /// type refuse the draw by name.
    #[test]
    fn a_structure_lit_draw_gathers_its_placements_streams() {
        use scene_extract::layout::structure_lit::{Stream, Streams};
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let built = structure_lit_build(vec![0, 3, 14, 8]);
        let pass_of = |i: usize| built.input.programs.get(i).map(|p| (&p.pass, None));
        let frame = frame();
        let inputs = PartInputs { structure_lit: true, ..PartInputs::of(&frame) };
        let item = ItemKey { shader: 0xe000_0010, ..key(4, 0, 1) };
        let mut draw = plan_indexed_part(&built.input.parts, Some(0), &pass_of, inputs, &item, &[[1.0; 4]; 3], &entry(), false).unwrap();
        assert_eq!(Some((draw.program, draw.buffer)), built.input.parts[0].structure_lit[1]);
        let mut objects = LitObjects::new(&ctx.device);
        assert!(objects.add_model(&ctx.device, &ctx.queue, 7, built.input));
        let mut ram: HashMap<u32, u8> = HashMap::new();
        let mut put = |at: u32, bytes: &[u8]| {
            for (k, b) in bytes.iter().enumerate() {
                ram.insert(at + k as u32, *b);
            }
        };
        let lighting_at = 0x8000_1000;
        let words = [0x1234_5678u32, 0x0fed_cba9, 0x7654_3210];
        for (n, w) in words.iter().enumerate() {
            put(lighting_at + 4 * n as u32, &w.to_le_bytes());
        }
        let colour_at = 0x8000_2000;
        put(colour_at, &[10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120]);
        let packed_at = 0x8000_3000;
        put(packed_at, &[1, 2, 3, 4, 5, 6, 7, 8, 9]);
        let read = |at: u32, len: usize| -> Option<Vec<u8>> { (0..len).map(|k| ram.get(&(at + k as u32)).copied()).collect() };
        let formats = structure_formats();
        let lighting = Some(Stream { kind: LIGHTING_STREAM, stride: 4, data: lighting_at });
        let colour = Some(Stream { kind: COLOUR_STREAM, stride: 4, data: colour_at });
        objects.fill_structure_lit(7, &mut draw, Streams { colour, lighting }, &formats, &read).unwrap();
        let (_, gathered) = draw.prt.as_ref().expect("the gathered streams");
        let gathered = gathered.as_ref().expect("gathered");
        assert_eq!(gathered.formats, [Attribute::Colour, Attribute::NormPacked3]);
        assert_eq!(gathered.vertices.len(), 6, "two registers, three vertices");
        assert_eq!(&gathered.vertices[0][..4], &[10, 20, 30, 40], "v2, the colour's D3DCOLOR");
        assert_eq!(&gathered.vertices[2][..4], &[50, 60, 70, 80]);
        assert_eq!(&gathered.vertices[1][..4], &words[0].to_le_bytes(), "v3, the lighting vector's word");
        assert_eq!(&gathered.vertices[5][..4], &words[2].to_le_bytes());
        let mut packed = draw.clone();
        let three = Some(Stream { kind: PACKED_COLOUR_STREAM, stride: 3, data: packed_at });
        objects.fill_structure_lit(7, &mut packed, Streams { colour: three, lighting }, &formats, &read).unwrap();
        let gathered = packed.prt.as_ref().and_then(|(_, v)| v.as_ref()).unwrap();
        assert_eq!(&gathered.vertices[0][..4], &[3, 2, 1, 255], "R, G, B as a D3DCOLOR's B, G, R, A");
        assert_eq!(&gathered.vertices[2][..4], &[6, 5, 4, 255]);
        let mut missing = draw.clone();
        let why = objects.fill_structure_lit(7, &mut missing, Streams { colour: None, lighting }, &formats, &read).unwrap_err();
        assert!(why.contains("vertex colour"), "{why}");
        let unread = Some(Stream { kind: LIGHTING_STREAM, stride: 4, data: 0x9000_0000 });
        let why = objects.fill_structure_lit(7, &mut missing, Streams { colour, lighting: unread }, &formats, &read).unwrap_err();
        assert!(why.contains("does not read"), "{why}");
        let other = Some(Stream { kind: 0x1f, stride: 4, data: colour_at });
        let why = objects.fill_structure_lit(7, &mut missing, Streams { colour: other, lighting }, &formats, &read).unwrap_err();
        assert!(why.contains("0x1f"), "{why}");
    }

    /// A model record's layer-3 draw picks 1, 2 or 3 (`0x0002d000`); a
    /// pass with one implementation draws it for any.
    #[test]
    fn a_model_record_draws_implementations_1_to_3_or_a_passs_only_one() {
        assert!(!model_draws_implementation(0, 5) && !model_draws_implementation(4, 5));
        assert!((1..=3).all(|n| model_draws_implementation(n, 5)));
        assert!(model_draws_implementation(0, 1));
    }

    /// A level whose implementations all fail names what stops the ones a
    /// model record draws: implementation 1's structure-lit compile (its
    /// palettized bump stage), not the vertex colour its base compile
    /// lacked; implementation 0 (a BSP instance's, reading the lightmap
    /// coordinate) is left out.
    #[test]
    fn a_refused_level_names_the_drawable_implementations_real_reason() {
        let lit_only = |r: &str| format!("vertex program reads registers we do not supply (0x00c0): v6 lighting vector, v7 {r}: only a structure-lit record's draw adds these");
        let stage = "implementation 1 stage 2's bitmap does not decode (stage 2 bitmap is palettized and no palette is bound at its stage)";
        assert_eq!(implementation_reason(lit_only("vertex colour"), stage.into()), stage);
        let other = "implementation 2 has no vertex program".to_string();
        assert_eq!(implementation_reason(other.clone(), stage.into()), other);
        let reasons = vec![(0, lit_only("lightmap coordinate")), (1, stage.to_string()), (2, other.clone())];
        assert_eq!(level_refusal(&reasons, 4), format!("{stage}; {other}"));
        assert_eq!(level_refusal(&reasons[..1], 4), lit_only("lightmap coordinate"), "none drawable: every reason");
        assert_eq!(level_refusal(&[], 4), "no implementation");
    }

    #[test]
    fn every_layer_reads_the_material_register_left_on_the_device() {
        use crate::object_program::tests::rigid_program;
        use frame_scene::{InstanceKey, LayerInputs};
        let mut imp = additive(0);
        imp.vertex_constants.retain(|r| r.index != 18);
        imp.vector_bindings.clear();
        imp.scalar_bindings.clear();
        imp.input_reads = Default::default();
        let compiled = object_layer_pass(map::TagId(1), &imp, &[], &rigid_program(),
            crate::program::INPUT_MASK, [shaders::vsh::InputFetch::Float; 16]).unwrap();
        assert!(compiled.inherits_c18);
        let instance = InstanceKey(3);
        let item = LayerItem {
            slot: 0, key: key(4, 0, 0), level: 0, pass: 0, owner: LayerOwner::Object(instance), model: 1, rows: 0..3,
            lighting: None, flags: PartFlags::NONE, subparts: None, refusal: None, prt: None,
        };
        let mut states = entry();
        states.0.retain(|(t, _)| *t != RenderStateType::BlendOp);
        states.0.push((RenderStateType::BlendOp, 0x8006));
        let device: Row = [-0.0, -4.0, 2.5, 0.75];
        let stale_bank = Some([0; 4]);
        // Every layer the scene plans, 7 with them (a warthog part's
        // layer-7 pass reads the row unset).
        for layer in crate::layer_pass::planned_layers() {
            let parts = [LitLayerPart {
                layer, level: 0, section: 4, part: 0, shader_tag: item.key.shader, shader: Default::default(),
                decompression: [[0.0; 4]; 3], indices: 0..3, subparts: None, listed: None,
                passes: vec![LitLayerPass { count: 1, implementations: [Some((0, 0)), None, None, None, None], ..Default::default() }],
            }];
            let pass = LayerPass {
                layer, stencil_off: false, texaccum: false, items: 0..1, remainder: 0,
                inputs: LayerInputs { defaults: Some(Defaults::default()), ..Default::default() },
            };
            let plan = |dirty| plan_layer_part_at_entry(&parts, Some(0), &|_| Some(&compiled), instance,
                layer, &[[0.0; 4]; 3], &pass, &item, &states, Some(MaterialConstant18::new(device, stale_bank, dirty)), None, None, LayerState::GuestPrefix);
            assert_eq!(plan(Some(false)).unwrap()[0].vertex.constants[18].map(f32::to_bits), device.map(f32::to_bits));
            assert!(plan(Some(true)).unwrap_err().to_string().contains("pending c[18] upload"));
            assert!(plan(None).is_err());
            // No material state at all: refused by name, not drawn with a
            // zero row.
            let bare = plan_layer_part_at_entry(&parts, Some(0), &|_| Some(&compiled), instance,
                layer, &[[0.0; 4]; 3], &pass, &item, &states, None, None, None, LayerState::GuestPrefix);
            assert!(bare.unwrap_err().to_string().contains("inherited c[18]"), "layer {layer}");
        }
    }

    /// Only layers 1 and 17 bind the carried row for a pass that writes
    /// `c[18]`; every layer binds it for a pass that reads it unset.
    #[test]
    fn a_layer_binds_the_carried_row_for_a_pass_that_reads_it_unset() {
        use crate::object_program::tests::rigid_program;
        let writer = object_layer_pass(map::TagId(1), &additive(0), &[], &rigid_program(),
            crate::program::INPUT_MASK, [shaders::vsh::InputFetch::Float; 16]).unwrap();
        assert!(!writer.inherits_c18);
        let reader = ObjectPass { inherits_c18: true, ..object_layer_pass(map::TagId(1), &additive(0), &[], &rigid_program(),
            crate::program::INPUT_MASK, [shaders::vsh::InputFetch::Float; 16]).unwrap() };
        for layer in OBJECT_LAYERS {
            assert!(binds_material_c18(layer, &reader), "layer {layer}");
            assert_eq!(binds_material_c18(layer, &writer), matches!(layer, 1 | 17), "layer {layer}");
        }
    }

    #[test]
    fn an_undeclared_c20_read_is_the_material_banks_register_2() {
        use crate::object_program::tests::{lit, rigid_program};
        let compiled = ObjectPass { inherits_c20: true, ..object_layer_pass(map::TagId(1), &lit(), &[], &rigid_program(),
            crate::program::INPUT_MASK, [shaders::vsh::InputFetch::Float; 16]).unwrap() };
        let row20: Row = [1.0, 2.0, 3.0, 4.0];
        let mut vertex = compiled.program.vertex.clone();
        // `lit` writes `c[18].xyz`: the binder fills the row's other lane
        // from the bank, so the bank's row reads.
        let bank = Some([0.0f32; 4].map(f32::to_bits));
        let c = MaterialConstant18::new([0.0; 4], bank, Some(false)).with_row20(Some(row20.map(f32::to_bits)));
        c.apply(&compiled, &mut vertex).unwrap();
        assert_eq!(vertex.constants[20], row20);
        let unread = MaterialConstant18::new([0.0; 4], bank, Some(false));
        assert!(unread.apply(&compiled, &mut compiled.program.vertex.clone()).unwrap_err().contains("c[20]"));
    }

    #[test]
    fn an_undeclared_c20_read_is_the_banks_register_2_in_every_layer() {
        use crate::object_program::tests::{lit, rigid_program};
        let compiled = ObjectPass { inherits_c20: true, ..object_layer_pass(map::TagId(1), &lit(), &[], &rigid_program(),
            crate::program::INPUT_MASK, [shaders::vsh::InputFetch::Float; 16]).unwrap() };
        let row20: Row = [5.0, 6.0, 7.0, 8.0];
        let c = MaterialConstant18::new([0.0; 4], None, None).with_row20(Some(row20.map(f32::to_bits)));
        assert_eq!(c.row20(), Some(row20.map(f32::to_bits)));
        // A pending c[18] upload does not stop a c[20]-only read.
        let mut vertex = compiled.program.vertex.clone();
        c.apply_c20(&compiled, &mut vertex).unwrap();
        assert_eq!(vertex.constants[20], row20);
        assert!(MaterialConstant18::new([0.0; 4], None, None).apply_c20(&compiled, &mut vertex).is_err());
    }

    /// A layer-3 part whose pass reads `c[20]` undeclared draws with the
    /// bank's register 2 it is given (`PartInputs::row20`), and refuses
    /// by name without one.
    #[test]
    fn a_layer_3_part_reading_an_undeclared_c20_takes_the_row_it_is_given() {
        let passes = [ObjectPass { inherits_c20: true, ..equal_pass(0) }];
        let pass_of = |i: usize| passes.get(i).map(|p| (p, None::<&InheritedState>));
        let parts = [part(4, 0, [Some((0, 0)), None, None, None, None])];
        let f = frame();
        let rows = [[1.0f32; 4]; 3];
        let row20: Row = [1.0, 2.0, 3.0, 4.0];
        let inputs = PartInputs { row20: Some(row20.map(f32::to_bits)), ..PartInputs::of(&f) };
        let d = plan_indexed_part(&parts, Some(0), &pass_of, inputs, &key(4, 0, 0), &rows, &entry(), false).unwrap();
        assert_eq!(d.vertex.constants[20], row20);
        let e = plan_indexed_part(&parts, Some(0), &pass_of, PartInputs::of(&f), &key(4, 0, 0), &rows, &entry(), false)
            .unwrap_err();
        assert!(e.contains("inherited c[20]"), "{e}");
    }

    #[test]
    fn a_bound_material_row_can_only_be_skipped_if_hardware_and_bank_already_match() {
        use crate::object_program::tests::rigid_program;
        let mut writer = object_layer_pass(map::TagId(1), &additive(0), &[], &rigid_program(),
            crate::program::INPUT_MASK, [shaders::vsh::InputFetch::Float; 16]).unwrap();
        assert!(!writer.inherits_c18);
        let mut vertex = writer.program.vertex.clone();
        vertex.constants[18] = [-0.0, 0.0, 3.0, 9.0];
        let hardware = vertex.constants[18];
        let bank = hardware.map(f32::to_bits);
        assert!(MaterialConstant18::new(hardware, Some(bank), Some(true)).apply(&writer, &mut vertex).is_ok());
        let mut other = bank;
        other[0] = 0;
        // A writer replaces whatever the bank and hardware held: its
        // row is the one uploaded, and the bank and hardware become it.
        let mut drawn = vertex.clone();
        assert!(MaterialConstant18::new(hardware, Some(other), Some(true)).apply(&writer, &mut drawn).is_ok());
        assert_eq!(drawn.constants[18], vertex.constants[18]);
        let left = MaterialConstant18::new([9.0; 4], Some(other), Some(true)).after(&writer, &drawn);
        assert_eq!((left.device, left.bank, left.dirty), (bank, Some(bank), Some(false)));
        // The lanes the material does not write are the bank's.
        let mut partial = writer.clone();
        partial.implementation.vertex_constants.iter_mut().filter(|r| r.index == 18).for_each(|r| r.written = 0b0101);
        let mut drawn = vertex.clone();
        drawn.constants[18] = [1.0, 2.0, 3.0, 4.0];
        let bank_row = [7.0f32, 8.0, 9.0, 10.0].map(f32::to_bits);
        assert!(MaterialConstant18::new([0.0; 4], Some(bank_row), Some(true)).apply(&partial, &mut drawn).is_ok());
        assert_eq!(drawn.constants[18], [1.0, 8.0, 3.0, 10.0]);
        // A pass that does not write the row still refuses a pending upload.
        let mut reader = writer.clone();
        reader.implementation.vertex_constants.retain(|r| r.index != 18);
        assert!(MaterialConstant18::new(hardware, Some(other), Some(true)).apply(&reader, &mut drawn).is_err());

        writer.implementation.dimension_bindings.push(tags_material::EngineVertexConstant {
            bank: 1, reg: 0, mode: 9, stage: 2, source: 0,
        });
        writer.texaccum[1] = true;
        let held = MaterialConstant18::new(hardware, Some(bank), Some(false));
        assert!(held.apply(&writer, &mut vertex).unwrap_err().contains("bound target"));
        writer.texaccum[1] = false;
        assert!(held.apply(&writer, &mut vertex).is_ok());
    }

    #[test]
    fn layer_19_binds_the_views_fog_coefficients_to_its_object() {
        use crate::object_lighting::{DEFAULT_COLOUR, DEFAULT_VECTOR};
        use crate::object_program::tests::{lit, rigid_program};
        use frame_scene::InstanceKey;
        use scene_extract::{layout::layer_inputs, testing::Mem};
        use tags_material::{InputReads, VectorBinding, VectorTarget};

        let mut imp = lit();
        imp.input_reads = InputReads { vectors: 1 << 41, scalars: 1 << 39, ints: 0 };
        imp.vector_bindings = vec![
            VectorBinding { source: 41, target: VectorTarget::Vertex { bank: 1, reg: 0, components: 7 } },
            VectorBinding { source: 41, target: VectorTarget::Pixel {
                c1: false, slot: 0, mask: 0x00ff_ffff, half: false, transform: 0,
            } },
        ];
        imp.scalar_bindings = vec![
            VectorBinding { source: 39, target: VectorTarget::Vertex { bank: 1, reg: 0, components: 8 } },
        ];
        let compiled = object_layer_pass(map::TagId(1), &imp, &[], &rigid_program(), crate::program::INPUT_MASK,
            [shaders::vsh::InputFetch::Float; 16]).unwrap();
        let key = key(1, 0, 0);
        let instance = InstanceKey(2);
        let layers = [LitLayerPart {
            layer: 19, level: 0, section: key.section, part: key.part, shader_tag: key.shader,
            shader: Default::default(), decompression: [[0.0; 4]; 3], indices: 0..3, subparts: None, listed: None,
            passes: vec![LitLayerPass {
                count: 1, implementations: [Some((0, 0)), None, None, None, None], ..Default::default()
            }],
        }];
        let item = LayerItem {
            slot: 0, key, level: 0, pass: 0, owner: LayerOwner::Object(instance), model: 1, rows: 0..3,
            lighting: None, flags: PartFlags::NONE, subparts: None, refusal: None, prt: None,
        };
        let plan = |mem: &Mem| {
            let pass = LayerPass {
                layer: 19, stencil_off: false, texaccum: false, items: 0..1, remainder: 0,
                inputs: layer_inputs::read(mem),
            };
            plan_layer_part(&layers, Some(0), &|_| Some(&compiled), instance, 19, &[[1.0; 4]; 3], &pass, &item, &entry())
        };
        let mut mem = Mem::default();
        mem.w(DEFAULT_VECTOR, 0x1000);
        mem.w(DEFAULT_COLOUR, 0x2000);
        for lane in 0..3 {
            mem.f(0x1004 + lane * 4, 0.75);
            mem.f(0x2000 + lane * 4, 0.0);
        }
        mem.w(layer_inputs::FOG_PLANE, 0);
        mem.f(layer_inputs::ONE, 1.0);
        mem.f(layer_inputs::FOG_NEAR, 2.0);
        mem.f(layer_inputs::FOG_FAR, 6.0);
        for (lane, value) in [-1.0, -2.0, -4.0].into_iter().enumerate() {
            mem.f(layer_inputs::FOG_VECTOR + lane as u32 * 4, value);
        }
        let d = &plan(&mem).unwrap()[0];
        assert_eq!(d.vertex.constants[18], [0.25, 0.5, 1.0, -0.5]);
        assert_eq!(crate::light_look::repack(d.pixel.c0[0]) & 0x00ff_ffff, 0x0040_80ff);
        let mut draw = d.tapped("objects:view0:opaque", (640, 480), None);
        assert!(draw.pixel_argb.is_none());
        draw.set_pixel(&d.pixel, false);
        assert_eq!(draw.ambient_fill, Some(false));
        let mut fitted = d.pixel;
        fitted.eye[3] = -0.0;
        draw.set_pixel(&fitted, true);
        assert_eq!(draw.fitted_light, Some(true));
        assert_eq!(draw.ambient_fill, Some(true));
        let [c0, c1] = draw.pixel_argb.unwrap();
        assert_eq!(c0[0] & 0x00ff_ffff, 0x0040_80ff);
        assert_eq!(c1, d.pixel.c1.map(crate::light_look::repack));

        mem.0.remove(&layer_inputs::FOG_VECTOR);
        assert!(plan(&mem).unwrap_err().to_string().contains("view vector 41"));
        mem.w(layer_inputs::FOG_PLANE, u32::MAX);
        assert_eq!(plan(&mem).unwrap()[0].vertex.constants[18], [0.75, 0.75, 0.75, 0.0]);
    }

    #[test]
    fn a_world_layers_object_item_draws_each_pass_with_the_implementation_it_picks() {
        use crate::object_program::tests::rigid_program;
        use frame_scene::{InstanceKey, LayerInputs, LayerObjectRefusal};
        let compile = |index| {
            object_layer_pass(map::TagId(0xe000_0001), &additive(index), &[], &rigid_program(), crate::program::INPUT_MASK, [shaders::vsh::InputFetch::Float; 16])
                .unwrap_or_else(|e| panic!("{e}"))
        };
        let passes = [compile(0), compile(1)];
        let pass_of = |i: usize| passes.get(i);
        let part = |layer: u8| LitLayerPart {
            layer,
            level: 0,
            section: 4,
            part: 0,
            decompression: [[0.0; 4]; 3],
            shader_tag: 0xe5da_0465,
            shader: ShaderValues::default(),
            indices: 0..3,
            subparts: None,
            listed: None,
            passes: vec![
                // One implementation: every item draws it.
                LitLayerPass { count: 1, implementations: [Some((0, 0)), None, None, None, None], empty: 0, prt: [None; IMPLEMENTATIONS], ..Default::default() },
                // The item's: 0 or 1; 2 draws nothing.
                LitLayerPass { count: 3, implementations: [Some((0, 0)), Some((1, 0)), None, None, None], empty: 0b100, prt: [None; IMPLEMENTATIONS],
                    refused: [None, None, None, Some("vertex program reads registers we do not supply (0x0060): v5, v6".into()), Some("stage 0 samples no bitmap".into())],
                    ..Default::default()
                },
            ],
        };
        let layers = [part(7), part(8)];
        let layer_pass = |layer: u8, stencil_off: bool| LayerPass {
            layer,
            stencil_off,
            texaccum: false,
            items: 0..1,
            remainder: 0,
            inputs: LayerInputs { defaults: Some(Defaults::default()), ..LayerInputs::default() },
        };
        let at = |pass: u8, implementation: usize| LayerItem {
            slot: 3,
            key: key(4, 0, implementation),
            level: 0,
            pass,
            owner: LayerOwner::Object(InstanceKey(1)),
            model: 0xe100_0001,
            rows: 0..3,
            lighting: Some(Lighting { words: [0u32; 30], root: Some(0), functions: Default::default() }),
            flags: PartFlags::NONE,
            subparts: None,
            refusal: None,
            prt: None,
        };
        let item = |implementation: usize| at(0, implementation);
        let rows = [[1.0f32; 4]; 3];
        // The device's blend op reads (the passes inherit it).
        let mut e = entry();
        e.0.retain(|(t, _)| *t != RenderStateType::BlendOp);
        e.0.push((RenderStateType::BlendOp, 0x8006));
        let plan = |at: Option<usize>, layer: u8, pass: &LayerPass, item: &LayerItem, e: &EntryStates| {
            plan_layer_part(&layers, at, &pass_of, InstanceKey(1), layer, &rows, pass, item, e)
        };
        let seven = layer_pass(7, false);
        // Each item draws its own pass (`+0x14`) only: the list holds an
        // item for each, so pass 0's does not draw pass 1 again.
        let drawn = |d: &[PlannedDraw]| d.iter().map(|d| (d.implementation, d.program)).collect::<Vec<_>>();
        let d = plan(Some(0), 7, &seven, &item(1), &e).unwrap();
        assert_eq!(drawn(&d), [(0, 0)], "pass 0's only implementation, and not pass 1");
        assert!(d.iter().all(|d| d.state.blend.is_some() && !d.state.depth_write && d.ranges == std::slice::from_ref(&(0..3))));
        assert_eq!(d[0].vertex.constants[50], [1.0; 4], "its record's rows");
        // The display frame rebinds the item's own scene rows, as layer
        // 3's parts' (layer 3's `Equal` passes test layer 1's depth); a
        // PRT item's only below its stream's constants at `c[68]`.
        let mut d = d;
        d[0].scene_rows = item_scene_rows(&LayerItem { rows: 6..9, ..item(1) });
        let mut scene = vec![[0.0f32; 4]; 9];
        scene[6] = [2.0; 4];
        d[0].set_model_rows(&scene);
        assert_eq!(d[0].vertex.constants[50], [2.0; 4], "the display frame's pose");
        let prt = frame_scene::PrtStream { kind: 0x39, stride: 10, data: 0, constants: Vec::new() };
        assert_eq!(item_scene_rows(&LayerItem { rows: 6..90, prt: Some(prt), ..item(1) }), 6..24);
        assert_eq!(drawn(&plan(Some(0), 7, &seven, &at(1, 1), &e).unwrap()), [(1, 1)], "pass 1 alone, the item's implementation");
        assert_eq!(drawn(&plan(Some(0), 7, &seven, &at(1, 0), &e).unwrap()), [(0, 0)]);
        assert_eq!(drawn(&plan(Some(0), 7, &seven, &item(2), &e).unwrap()), [(0, 0)], "pass 0 has one implementation");
        assert_eq!(plan(Some(0), 7, &seven, &at(1, 2), &e).unwrap_err(), LayerPlanRefusal::PassEmpty, "implementation 2 of the second pass");
        assert_eq!(
            plan(Some(0), 7, &seven, &at(1, 3), &e).unwrap_err(),
            LayerPlanRefusal::InputsUnsupplied("vertex program reads registers we do not supply (0x0060): v5, v6".into()),
            "retail's stream setup supplies too few registers: its draw returns"
        );
        assert_eq!(
            plan(Some(0), 7, &seven, &at(1, 4), &e).unwrap_err(),
            LayerPlanRefusal::Implementation("stage 0 samples no bitmap".into()),
            "any other compile refusal is named"
        );
        assert_eq!(plan(Some(0), 7, &seven, &at(2, 0), &e).unwrap_err(), LayerPlanRefusal::Pass, "past the layer's passes");
        let far = LayerItem { level: 1, ..item(0) };
        assert_eq!(plan(Some(0), 7, &seven, &far, &e).unwrap_err(), LayerPlanRefusal::Level, "level 0's part");
        let far_part = [LitLayerPart { level: 1, ..part(7) }];
        let d = plan_layer_part(&far_part, Some(0), &pass_of, InstanceKey(1), 7, &rows, &seven, &LayerItem { pass: 1, ..far.clone() }, &e).unwrap();
        assert_eq!(drawn(&d), [(0, 0)], "level 1's part draws the item's pass at its level");
        assert_eq!(plan(None, 7, &seven, &item(0), &e).unwrap_err(), LayerPlanRefusal::NoPart);
        assert_eq!(plan(Some(1), 7, &seven, &item(0), &e).unwrap_err(), LayerPlanRefusal::NoPart, "layer 8's part");
        let other = LayerItem { key: ItemKey { shader: 0xe000_0010, ..key(4, 0, 0) }, ..item(0) };
        assert_eq!(plan(Some(0), 7, &seven, &other, &e).unwrap_err(), LayerPlanRefusal::Shader);
        let refused = LayerItem { refusal: Some(LayerObjectRefusal::ShaderFlag), ..item(0) };
        assert_eq!(plan(Some(0), 7, &seven, &refused, &e).unwrap_err(), LayerPlanRefusal::Extraction(LayerObjectRefusal::ShaderFlag), "extraction's cause");
        // A faded record's and a flagged shader's item (the case the scene
        // carries) plan as any other: the stipple is the host's to check,
        // and the prologue uploads nothing.
        let plain = plan(Some(0), 7, &seven, &item(1), &e).unwrap();
        for flags in [PartFlags::FADE, PartFlags::SHADER_FLAG, PartFlags::FADE | PartFlags::SHADER_FLAG] {
            let marked = LayerItem { flags, ..item(1) };
            let d = plan(Some(0), 7, &seven, &marked, &e).unwrap();
            assert_eq!(d.len(), plain.len(), "{flags:?}");
            for (d, p) in d.iter().zip(&plain) {
                assert_eq!((d.implementation, d.program, &d.ranges), (p.implementation, p.program, &p.ranges), "{flags:?}");
                assert_eq!(d.vertex.constants, p.vertex.constants, "{flags:?}: the same constants");
                assert_eq!(d.state, p.state, "{flags:?}: the same state");
            }
        }
        // A flagged shader whose prologue uploads the structure's
        // parameter block: refused without the view's upload; with it,
        // planned as the plain item, its passes' bump matrices of stages
        // 1 to 3 the upload's (these programs read no row of c[21..25]).
        let uploading = LayerItem { flags: PartFlags::SHADER_FLAG | PartFlags::STRUCTURE_PARAMETERS, ..item(1) };
        assert_eq!(plan(Some(0), 7, &seven, &uploading, &e).unwrap_err(), LayerPlanRefusal::StructureParameters);
        let upload = structure_upload();
        let d = plan_layer_part_at_entry(&layers, Some(0), &pass_of, InstanceKey(1), 7, &rows, &seven, &uploading, &e, None, None, Some(&upload), LayerState::GuestPrefix)
            .unwrap();
        assert_eq!(d.len(), plain.len());
        for (d, p) in d.iter().zip(&plain) {
            assert_eq!((d.implementation, d.program, &d.ranges, &d.state), (p.implementation, p.program, &p.ranges, &p.state));
            assert_eq!(d.vertex.constants, p.vertex.constants, "no row of c[21..25] read");
            assert_eq!(d.pixel.bump_mat[0], p.pixel.bump_mat[0]);
            for stage in 1..4 {
                assert_eq!(Some(d.pixel.bump_mat[stage]), upload.bump_matrix(stage), "stage {stage}");
            }
        }
        let prt = frame_scene::PrtStream { kind: 0x39, stride: 10, data: 0x8000_0000, constants: vec![[0.0; 4]; 2] };
        let streamed = LayerItem { prt: Some(prt), ..item(0) };
        assert!(plan(Some(0), 7, &seven, &streamed, &e).unwrap_err().to_string().contains("PRT stream"));
        let aux = LayerItem { flags: PartFlags::AUX_DEPTH, ..item(0) };
        assert_eq!(plan(Some(0), 7, &seven, &aux, &e).unwrap_err(), LayerPlanRefusal::AuxDepth, "without the view's values");
        // With them, every pass draws with the toggle's rows and clip on,
        // and an item that does not toggle takes none.
        let toggle = AuxDepth {
            at_hand: false,
            scale: 0.5,
            rows: [[9.0; 4], [8.0; 4], [7.0; 4], [6.0; 4]],
            clip: [1.0, 900.0],
            rest_rows: [[0.0; 4], [1.0; 4], [2.0; 4], [3.0; 4]],
            rest_clip: [2.0, 900.0],
        };
        let with_view = |item: &LayerItem| {
            plan_layer_part_at_entry(&layers, Some(0), &pass_of, InstanceKey(1), 7, &rows, &seven, item, &e, None, Some(&toggle), None, LayerState::GuestPrefix)
        };
        let d = with_view(&aux).unwrap();
        assert_eq!(d.len(), 1);
        assert!(d.iter().all(|d| d.aux_depth == Some(toggle)), "the pass toggles");
        assert!(with_view(&item(0)).unwrap().iter().all(|d| d.aux_depth.is_none()), "a plain item draws with the device's");
        let no_defaults = LayerPass { inputs: LayerInputs::default(), ..layer_pass(7, false) };
        assert_eq!(plan(Some(0), 7, &no_defaults, &item(0), &e).unwrap_err(), LayerPlanRefusal::Defaults);
        // A marked item draws in mode 2 unless the stencil is off.
        let marked = LayerItem { flags: PartFlags::STENCIL_MARK, ..item(0) };
        let d = plan(Some(0), 7, &seven, &marked, &e).unwrap();
        assert!(d.iter().all(|d| d.state.stencil.reference == object_state::STENCIL_MARK_REFERENCE));
        let d = plan(Some(0), 7, &layer_pass(7, true), &marked, &e).unwrap();
        assert!(d.iter().all(|d| !d.state.stencil.enable));
        // With the stencil on at the call and its fields unread, layer 7
        // inherits it and is refused; layer 1 with the stencil off draws
        // in mode 0, as the prologue sets it.
        let mut stenciled = e.clone();
        stenciled.0.retain(|(t, _)| *t != RenderStateType::StencilEnable);
        stenciled.0.push((RenderStateType::StencilEnable, 1));
        assert!(plan(Some(0), 7, &seven, &item(0), &stenciled).is_err());
        let layer_1 = [part(1)];
        let d = plan_layer_part(&layer_1, Some(0), &pass_of, InstanceKey(1), 1, &rows, &layer_pass(1, true), &item(0), &stenciled).unwrap();
        assert!(d.iter().all(|d| !d.state.stencil.enable));
    }

    #[test]
    fn chosen_subparts_draw_their_ranges_joined_where_adjacent() {
        let sub = SubpartRanges { first: 4, ranges: vec![10..13, 13..19, 19..19, 19..22, 22..28], listed: None };
        let chosen = |visible: u64| Subparts { first: 4, count: 5, visible: vec![visible] };
        assert_eq!(
            sub.drawn(&chosen(0b1_1111)).unwrap().as_slice(),
            std::slice::from_ref(&(10..28)),
            "all, as one run"
        );
        assert_eq!(sub.drawn(&chosen(0b1_1001)).unwrap(), [10..13, 19..28], "the empty one joins its neighbours");
        assert_eq!(
            sub.drawn(&chosen(0b0_0010)).unwrap().as_slice(),
            std::slice::from_ref(&(13..19))
        );
        assert!(sub.drawn(&chosen(0)).unwrap().is_empty(), "none chosen: nothing drawn");
        assert!(sub.drawn(&Subparts { first: 5, ..chosen(1) }).is_err(), "another part's subparts");
        assert!(sub.drawn(&Subparts { count: 4, ..chosen(1) }).is_err());
    }

    /// A part of 100 subparts, past the 64 one mask word holds: the lit
    /// model keeps every one, and an item choosing some past the first 64
    /// draws each of them.
    #[test]
    fn a_part_of_a_hundred_subparts_draws_every_one_its_record_chose() {
        use tags::geometry::{Part, Subpart};
        let subparts: Vec<Subpart> =
            (0..100u16).map(|n| Subpart { first_index: 3 * n, index_count: 3, unknown_4: 0xffff, part: 0 }).collect();
        let indices: Vec<u16> = (0..300).collect();
        let tag_part = Part {
            kind: 0,
            flags: tags::geometry::PART_FLAG_TRIANGLE_LIST,
            material: 0,
            first_index: 0,
            index_count: 300,
            first_subpart: 0,
            subpart_count: 100,
            raw: Vec::new(),
        };
        let lit = lit_subparts(&indices, &subparts, &tag_part).expect("every subpart kept");
        assert_eq!(lit.triangles.len(), 100);
        let sub = SubpartRanges { first: 0, ranges: (0..100u32).map(|n| 3 * n..3 * n + 3).collect(), listed: None };
        let chosen = Subparts::of(0, 100, [1, 2, 64, 70, 99]);
        assert_eq!(sub.drawn(&chosen).unwrap(), [3..9, 192..195, 210..213, 297..300]);
        // Planned through an item, the same.
        let passes = [equal_pass(0)];
        let pass_of = |i: usize| passes.get(i).map(|p| (p, None::<&InheritedState>));
        let mut with = part(4, 0, [Some((0, 0)), None, None, None, None]);
        with.subparts = Some(sub);
        let parts = [with];
        let f = frame();
        let rows = [[1.0f32; 4]; 3];
        let inputs = PartInputs { subparts: Some(&chosen), ..PartInputs::of(&f) };
        let planned = plan_indexed_part(&parts, Some(0), &pass_of, inputs, &key(4, 0, 0), &rows, &entry(), true).unwrap();
        assert_eq!(planned.ranges, [3..9, 192..195, 210..213, 297..300]);
    }

    #[test]
    fn an_item_choosing_subparts_draws_them_and_otherwise_the_whole_part() {
        let passes = [equal_pass(0)];
        let pass_of = |i: usize| passes.get(i).map(|p| (p, None::<&InheritedState>));
        let mut with = part(4, 1, [Some((0, 0)), None, None, None, None]);
        with.subparts = Some(SubpartRanges { first: 2, ranges: vec![6..9, 9..12], listed: None });
        let without = part(4, 0, [Some((0, 0)), None, None, None, None]);
        let parts = [without, with];
        let f = frame();
        let rows = [[1.0f32; 4]; 3];
        let plan = |part: usize, subparts: Option<Subparts>| {
            let inputs = PartInputs { subparts: subparts.as_ref(), ..PartInputs::of(&f) };
            plan_indexed_part(&parts, Some(part), &pass_of, inputs, &key(4, part as u8, 0), &rows, &entry(), true)
        };
        let whole = plan(1, None).unwrap();
        assert_eq!(whole.instance, frame_scene::InstanceKey(f.handle));
        assert_eq!(whole.indices, 3..6);
        assert_eq!(whole.ranges.as_slice(), std::slice::from_ref(&whole.indices));
        let chosen = plan(1, Some(Subparts { first: 2, count: 2, visible: vec![0b10] })).unwrap();
        assert_eq!(chosen.indices, 3..6);
        assert_eq!(chosen.ranges.as_slice(), std::slice::from_ref(&(9..12)));
        let refused = plan(0, Some(Subparts { first: 0, count: 1, visible: vec![1] })).unwrap_err();
        assert!(refused.contains("subparts"), "{refused}");
    }

    #[test]
    fn model_upload_checks_all_geometry_and_material_references() {
        let mut input = LitModelInput {
            layer_refused: Default::default(),
            parts: vec![part(0, 0, [Some((0, 0)), None, None, None, None])],
            programs: vec![LitProgramInput { source_map: None, pass: equal_pass(0), images: Default::default(), layered: Default::default(), frames: Default::default(), layered_frames: Default::default(), uploaded: Default::default() }],
            buffers: vec![LitBufferInput { indices: vec![0, 1, 2], ..Default::default() }],
            layers: Vec::new(),
        };
        assert!(input.valid_draw_references());
        input.parts[0].implementations[0] = Some((0, 1));
        assert!(!input.valid_draw_references());
        input.parts[0].implementations[0] = Some((1, 0));
        assert!(!input.valid_draw_references());
        input.parts[0].implementations[0] = Some((0, 0));
        input.parts[0].subparts = Some(SubpartRanges { first: 0, ranges: std::iter::once(1..4).collect(), listed: None });
        assert!(!input.valid_draw_references());
        input.parts[0].subparts = None;
        input.parts[0].indices = 2..4;
        assert!(!input.valid_draw_references());
    }

    #[test]
    fn duplicate_geometry_uploads_share_a_buffer_and_unused_buffers_drop() {
        let geometry = LitBufferInput { indices: vec![0, 1, 2], ..Default::default() };
        let unused = LitBufferInput { indices: vec![2, 1, 0], ..Default::default() };
        let mut input = LitModelInput {
            layer_refused: Default::default(),
            parts: vec![part(0, 0, [Some((0, 0)), Some((0, 2)), None, None, None])],
            programs: vec![LitProgramInput { source_map: None, pass: equal_pass(0), images: Default::default(), layered: Default::default(), frames: Default::default(), layered_frames: Default::default(), uploaded: Default::default() }],
            buffers: vec![geometry.clone(), unused, geometry],
            layers: Vec::new(),
        };
        assert!(input.valid_draw_references());
        input.compact_buffers();
        assert!(input.valid_draw_references());
        assert_eq!(input.buffers.len(), 1);
        assert_eq!(input.parts[0].implementations[..2], [Some((0, 0)); 2]);
    }

    /// The map loader uploads every object definition in the tag index:
    /// programs equal across models and implementations must share their
    /// module, layout, samplers and stage textures, or a map's load makes
    /// thousands of each (lab 0076, Ascension: 9k textures, 12k samplers,
    /// 3.6k modules and layouts).
    #[test]
    fn equal_programs_share_their_gpu_resources_across_models() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let mut objects = LitObjects::new(&ctx.device);
        let bitmap = |n: u32| Stage::Bitmap { bitmap: map::TagId(0xe000_0100 + n), image: 0 };
        // Stage 0 samples `stage`: the layout binds it, which the module
        // need not read.
        let program = |stage: Stage, image: Option<Image>| {
            let mut pass = equal_pass(0);
            pass.program.dims[0] = Some(shaders::psh::TextureDim::D2);
            pass.program.stages[0] = stage;
            LitProgramInput { source_map: None, pass, images: [image, None, None, None], layered: Default::default(), frames: Default::default(), layered_frames: Default::default(), uploaded: Default::default() }
        };
        let solid = || Some(Image::solid([200, 100, 50, 255]));
        let model = |programs: Vec<LitProgramInput>| {
            let pass = equal_pass(0);
            let registers: Vec<_> = (0u8..16).filter(|i| pass.program.inputs & (1u16 << i) != 0).collect();
            LitModelInput {
                layer_refused: Default::default(),
                parts: vec![part(0, 0, [Some((0, 0)), None, None, None, None])],
                buffers: vec![LitBufferInput {
                    vertices: vec![[0; SLOT]; 3 * registers.len()],
                    formats: vec![Attribute::Float(4); registers.len()],
                    registers,
                    indices: vec![0, 1, 2],
                }],
                programs,
                layers: Vec::new(),
            }
        };
        let (device, queue) = (&ctx.device, &ctx.queue);
        assert!(objects.add_model(device, queue, 1, model(vec![program(bitmap(0), solid()), program(bitmap(0), solid())])));
        let first = objects.created();
        assert_eq!((first.shader_modules, first.layouts, first.textures), (1, 1, 1), "one model's two equal programs share: {first:?}");
        for index in 2..40 {
            assert!(objects.add_model(device, queue, index, model(vec![program(bitmap(0), solid())])));
        }
        assert_eq!(objects.created(), first, "equal programs of other models make nothing");
        let texture = |objects: &LitObjects, index: u32| objects.models[&index].programs[0].views[0].1.texture().clone();
        assert_eq!(texture(&objects, 1), texture(&objects, 39));
        assert_eq!(objects.image_stages(map::TagId(0xe000_0100), 0), vec![0]);

        // Another bitmap is another texture, and only that.
        assert!(objects.add_model(device, queue, 40, model(vec![program(bitmap(1), solid())])));
        assert_eq!(objects.created(), Created { textures: first.textures + 1, ..first });
        assert_ne!(texture(&objects, 1), texture(&objects, 40));

        // A missing image's black texel is never kept for its stage: the
        // real image after it gets a texture of its own, which is.
        assert!(objects.add_model(device, queue, 41, model(vec![program(bitmap(2), None)])));
        assert!(objects.add_model(device, queue, 42, model(vec![program(bitmap(2), solid())])));
        assert!(objects.add_model(device, queue, 43, model(vec![program(bitmap(2), solid())])));
        assert_eq!(objects.created().textures, first.textures + 3);
        assert_ne!(texture(&objects, 41), texture(&objects, 42));
        assert_eq!(texture(&objects, 42), texture(&objects, 43));

        // Equal tag datums identify different bitmaps across mounted maps.
        // Only the current map's pixels participate in a live edit.
        let donor = || {
            let mut p = program(bitmap(0), Some(Image::solid([1, 2, 3, 255])));
            p.source_map = Some("donor");
            p
        };
        assert!(objects.add_model(device, queue, 44, model(vec![donor()])));
        assert!(objects.add_model(device, queue, 45, model(vec![donor()])));
        assert_ne!(texture(&objects, 1), texture(&objects, 44));
        assert_eq!(texture(&objects, 44), texture(&objects, 45));
        let local_textures = objects.image_textures(map::TagId(0xe000_0100), 0);
        assert_eq!(local_textures.len(), 1);
        assert_eq!(local_textures[0].0, texture(&objects, 1));

        // A staging set made for a refresh shares nothing with the draw
        // set: an edited model's images upload again.
        let mut staging = objects.empty_with_layout();
        assert!(staging.add_model(device, queue, 1, model(vec![program(bitmap(0), solid())])));
        assert_eq!(staging.created().textures, 1);
        assert!(staging.move_model_into(1, &mut objects));
        assert_ne!(texture(&objects, 1), texture(&objects, 2));
    }

    #[test]
    fn object_draws_reuse_their_pipeline_and_bindings_across_swaps_and_poses() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let mut objects = LitObjects::new(&ctx.device);
        let pass = equal_pass(0);
        let registers: Vec<_> = (0u8..16).filter(|i| pass.program.inputs & (1u16 << i) != 0).collect();
        let buffer = LitBufferInput {
            vertices: vec![[0; SLOT]; 3 * registers.len()],
            formats: vec![Attribute::Float(4); registers.len()],
            registers, indices: vec![0, 1, 2],
        };
        objects.add_model(&ctx.device, &ctx.queue, 7, LitModelInput {
            layer_refused: Default::default(),
            programs: vec![LitProgramInput { source_map: None, pass, images: Default::default(), layered: Default::default(), frames: Default::default(), layered_frames: Default::default(), uploaded: Default::default() }],
            buffers: vec![buffer],
            parts: vec![part(0, 0, [Some((0, 0)), None, None, None, None])],
            layers: Vec::new(),
        });
        let invalid = LitModelInput {
            layer_refused: Default::default(),
            parts: vec![part(0, 0, [Some((0, 0)), None, None, None, None])],
            ..Default::default()
        };
        assert!(!objects.add_model(&ctx.device, &ctx.queue, 7, invalid), "failed replacement reports its own result");
        let mut requested = objects.plan(7, &frame(), &key(0, 0, 0), &[[1.0; 4]; 3], &entry()).unwrap();
        assert!(objects.has_draw_assets(7, &requested));
        assert!(!objects.has_draw_assets(8, &requested));
        requested.buffer = 1;
        assert!(!objects.has_draw_assets(7, &requested));
        requested.buffer = 0;
        requested.program = 1;
        assert!(!objects.has_draw_assets(7, &requested));
        let pool = gfx::ring::UploadPool::default();
        let view = ViewInputs { constants: Default::default(), guest_size: (16, 16), size: (16, 16),
            z_scale: 1.0, eye_view: false, w_clip: None };
        let mut record = |translate| {
            let arena = pool.begin();
            let rows = [[translate; 4]; 3];
            let draw = objects.plan(7, &frame(), &key(0, 0, 0), &rows, &entry()).unwrap();
            let color = wgpu::TextureFormat::Rgba8Unorm;
            let depth = wgpu::TextureFormat::Depth24PlusStencil8;
            let pending = objects.request_draw(&ctx.device, color, depth, 7, &draw).unwrap().0;
            assert!(pending.get().is_some());
            timeline::frame();
            assert!(objects.prewarm_draws(&ctx.device, color, depth, &[(7, draw.clone())]));
            let packets = objects.draws(&ctx.device, &ctx.queue, &arena, wgpu::TextureFormat::Rgba8Unorm,
                wgpu::TextureFormat::Depth24PlusStencil8, view.size, &view, 1.0, &[(7, draw)], None).unwrap();
            arena.flush(&ctx.queue);
            ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            assert_eq!((packets.ranges, packets.packets.len()), (1, 1));
            assert!(packets.packets[0].pipeline_valid());
            assert!(!packets.packets[0].starts_pass(), "appended to the open pass");
            objects.models[&7].programs[0].pipelines.len()
        };
        assert_eq!(record(0.5), 1);
        let before = gfx::churn::snapshot();
        assert_eq!(record(0.5), 1, "the same pipeline on the next swap");
        assert_eq!((gfx::churn::snapshot() - before).queue_writes, 0);
        assert_eq!(record(1.5), 1, "and for a new pose");
        let total = gfx::churn::snapshot() - before;
        assert_eq!((total.buffers_created, total.queue_writes), (0, 1));
        // A faded record's draw, the device's stipple on: the program's
        // stipple variant, a pipeline of its own, the rows in its pixel
        // block.
        let arena = pool.begin();
        let mut faded = objects.plan(7, &frame(), &key(0, 0, 0), &[[0.5; 4]; 3], &entry()).unwrap();
        faded.stipple = Some([0x5555_aaaa; 32]);
        let (_, pixel) = objects.issued(7, &faded, &view, 1.0, None, None, None, None).unwrap();
        assert_eq!(pixel.stipple, [0x5555_aaaa; 32]);
        assert_eq!(pixel.stipple_scale, PixelUniforms::stipple_grid(view.guest_size, view.size));
        let (color, depth) = (wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Depth24PlusStencil8);
        assert!(objects.request_draw(&ctx.device, color, depth, 7, &faded).unwrap().0.get().is_some());
        timeline::frame();
        let packets = objects.draws(&ctx.device, &ctx.queue, &arena, color, depth, view.size, &view, 1.0, &[(7, faded)], None).unwrap();
        arena.flush(&ctx.queue);
        ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        assert!(packets.packets[0].pipeline_valid());
        assert_eq!(objects.models[&7].programs[0].pipelines.len(), 2, "the stipple variant's pipeline beside the plain one");
        assert!(matches!(objects.models[&7].programs[0].stipple, Some(Some(_))));
    }

    #[test]
    fn an_items_draw_resolves_every_per_object_input_and_state_field_or_is_refused() {
        let passes = [equal_pass(0)];
        let pass_of = |i: usize| passes.get(i);
        let parts = [part(4, 0, [Some((0, 0)), None, None, None, None])];
        let rows = [[1.0f32; 4]; 3];
        let d = plan_part(&parts, &pass_of, &frame(), &key(4, 0, 0), &rows, &entry()).unwrap();
        assert_eq!((d.state.depth_compare, d.state.depth_write), (wgpu::CompareFunction::Equal, false), "its own");
        assert!(d.state.primitive.cull_mode.is_some(), "the device's cull, not none");
        // Lighting the implementation reads, absent: refused, not drawn
        // with zeros.
        let dark = ObjectFrame { lighting: None, ..frame() };
        assert!(plan_part(&parts, &pass_of, &dark, &key(4, 0, 0), &rows, &entry()).unwrap_err().contains("lighting"));
        let no_defaults = ObjectFrame { defaults: None, ..frame() };
        assert!(plan_part(&parts, &pass_of, &no_defaults, &key(4, 0, 0), &rows, &entry()).unwrap_err().contains("defaults"));
        // A state field the device's array does not give.
        let mut unread = entry();
        unread.0.retain(|(t, _)| *t != RenderStateType::FrontFace);
        assert!(plan_part(&parts, &pass_of, &frame(), &key(4, 0, 0), &rows, &unread).unwrap_err().contains("FrontFace"));
        // The stencil on at the layer-3 call: drawn under the device's
        // state when every field reads, refused naming the one that does
        // not.
        use gfx::state::{CompareFunc, StencilOp};
        let mut stencil = entry();
        let mode_1 = [
            (RenderStateType::StencilEnable, 1),
            (RenderStateType::StencilFunc, CompareFunc::Always.xbox_value()),
            (RenderStateType::StencilMask, 0xff),
            (RenderStateType::StencilWriteMask, 0xff),
            (RenderStateType::StencilFail, StencilOp::Keep.xbox_value()),
            (RenderStateType::StencilZFail, StencilOp::Keep.xbox_value()),
            (RenderStateType::StencilPass, StencilOp::Replace.xbox_value()),
        ];
        stencil.0.retain(|(t, _)| !mode_1.iter().any(|(m, _)| m == t));
        stencil.0.extend(mode_1);
        let d = plan_part(&parts, &pass_of, &frame(), &key(4, 0, 0), &rows, &stencil).unwrap();
        assert_eq!(d.state.stencil, object_state::structure_stencil(0));
        stencil.0.retain(|(t, _)| *t != RenderStateType::StencilFunc);
        assert!(plan_part(&parts, &pass_of, &frame(), &key(4, 0, 0), &rows, &stencil).unwrap_err().contains("StencilFunc"));
    }
}
