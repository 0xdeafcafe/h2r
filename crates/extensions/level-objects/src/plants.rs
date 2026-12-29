//! A level's plants (its decorators) drawn with no game: those its
//! structures ship with, and those a person is laying, before any build has
//! put them in a structure (docs/engine/native-render/objects/native-plants-host.md).
//!
//! ```text
//!  sbsp +0x234 ── tags::decorators::PlantGrid::drawn ──┐
//!                        │ the light of the nearest     ├─> Laid: rows, quads
//!  plants given ─ tags::decorators::baked ─────────────┘        │
//!                                                                v
//!  DECR shaders ── native_render::decorators_load ─> passes ─> PlantPass
//! ```
//!
//! | Class kind | Drawn from | Vertex classification | Layers |
//! |---|---|---|---|
//! | model | the set's own mesh, five rows an instance | 1 | 3 |
//! | decal | a quad a plant, baked | 0 | 3, 15 |
//! | standing | a quad a plant, baked, that turns to the camera | 8 | 3, 15 |
//!
//! The game fades a plant out within 8, 16 or 24 units of the camera, by
//! its detail level. Here every plant is drawn at the first level and none
//! fades, so that what is laid is seen from where a level is edited.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use frame_scene::Row;
use frame_scene::decorator::{InstanceWords, REGISTERS, SetGeometry};
use frame_types::{RenderCamera, Slot};
use gfx::external::{ExternalAttachments, ExternalEncoded};
use map::{FourCC, NativeMap, TagId};
use native_render::cull::Frustum;
use native_render::decorators::{Batch, DECAL_LAYER, Material, Plan};
use native_render::decorators_gpu::{DecoratorTarget, DrawKey, MaterialGpu, bind, encode};
use native_render::decorators_load::{
    self, DecoratorProgram, decorator_look, load_set_geometry, stage_images,
};
use native_render::gpu::Image;
use native_render::look::{self, Stage as Sampled};
use native_render::object_streams::StreamFormats;
use native_render::pass_state::DepthOffset;
use native_render::program::ViewInputs;
use native_render::stage::{Stage, StageWork};
use native_render::stage_images::StagePalettes;
use native_render::world::Aabb;
use scene_extract::GuestRead;
use scene_extract::layout::decorators::{Constants, Permutation, constant, registers};
use tags::decorators::{
    Drawn, MetadataBytes, Places, Plant, PlantGrid, PlantKind, SetLook, baked, read_bsp,
    read_look_at,
};
use tags::geometry::{RawSource, TagView};
use timeline::host_clock::Instant;
use wgpu::util::DeviceExt;

use crate::{Opened, Raw, Seams, Target, object_lightmap, opened};

/// `scnr`: its decorator palette, a `DECR` reference an entry.
const PALETTE: usize = 0x378;
const PALETTE_SIZE: usize = 8;
const DECR: FourCC = FourCC(*b"DECR");
/// `DECR`: its shaders, the fade of its models, its classes and its models.
const SHADERS: u32 = 0;
const FADE: u32 = 8;
const CLASSES: u32 = 0x10;
const CLASS_SIZE: u32 = 0x14;
const VARIANTS: u32 = 0xc;
const VARIANT_SIZE: u32 = 0x28;
const MODELS: u32 = 0x18;
/// The most of any array of a set that is read: far over what a set has.
const MOST: u32 = 256;

/// The layer a decorator is drawn in with the opaque world.
const DECORATOR_LAYER: u8 = 3;
/// What the static constructor at start-up copies into the draw's angle
/// step (`Constants`' `ANGLE_STEP` is not in the executable's file).
const ANGLE_STEP: u32 = 0x0043_f17c;
/// The slope of a decal's polygon offset, negated by the draw.
const OFFSET_SLOPE: u32 = 0x0045_dc20;
/// `c[53]`: a plant shows as much as `y` less `x` for each unit it is away.
const NO_FADE: Row = [0.0, 1.0, 0.0, 1.0];

/// How long a pass is waited for before it is taken for one that fails.
const PATIENCE: Duration = Duration::from_secs(60);

/// One quad of the game's quad list as triangles.
const QUAD: [u16; 6] = [0, 1, 2, 0, 2, 3];
/// The most quads a mesh's 16-bit indices reach.
const MOST_QUADS: usize = (u16::MAX as usize + 1) / 4 - 1;

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the executable says of a plant's draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlantConstants {
    draw: Constants,
    offset: DepthOffset,
}

impl PlantConstants {
    /// The constants from the executable's image: `bytes_at(va, len)` gives
    /// its bytes at a virtual address.
    pub fn read(bytes_at: impl Fn(u32, usize) -> Option<Vec<u8>>) -> Result<Self, String> {
        struct Image<F>(F);
        impl<F: Fn(u32, usize) -> Option<Vec<u8>>> GuestRead for Image<F> {
            fn read_u32(&self, at: u32) -> Option<u32> {
                let at = if at == constant::ANGLE_STEP {
                    ANGLE_STEP
                } else {
                    at
                };
                Some(u32::from_le_bytes((self.0)(at, 4)?.try_into().ok()?))
            }
        }
        const UNREAD: &str = "the decorators' constants do not read from the executable";
        let image = Image(bytes_at);
        let draw = Constants::read(&image).ok_or(UNREAD)?;
        let slope = image.read_f32(OFFSET_SLOPE).ok_or(UNREAD)?;
        if draw.one != 1.0 || !slope.is_finite() {
            return Err("the executable's decorator constants are not the game's".into());
        }
        Ok(Self {
            draw,
            offset: DepthOffset {
                units: -1.0,
                slope: -slope,
            },
        })
    }
}

/// One variant of a class, as its plants are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Variant {
    shader: TagId,
    permutation: Permutation,
}

/// The parts of a `DECR` tag a draw reads.
#[derive(Debug, Default, PartialEq)]
struct Parts {
    fade: [f32; 2],
    /// A class's variants; one that names no shader is `None`.
    classes: Vec<(u8, Vec<Option<Variant>>)>,
    /// Each model's indices in the set's index buffer.
    models: Vec<Range<u32>>,
}

impl Parts {
    fn read(address: u32, word: &dyn Fn(u32) -> Option<u32>) -> Option<Self> {
        let at = |base: u32, offset: u32| word(base.wrapping_add(offset));
        let float = |base, offset| at(base, offset).map(f32::from_bits);
        let array = |base, offset| -> Option<(u32, u32)> {
            let count = at(base, offset)?;
            (count <= MOST).then_some((count, at(base, offset + 4)?))
        };
        let (count, shaders) = array(address, SHADERS)?;
        let shaders = (0..count)
            .map(|i| at(shaders, i * 8 + 4).map(TagId))
            .collect::<Option<Vec<_>>>()?;
        let (count, classes) = array(address, CLASSES)?;
        let classes = (0..count)
            .map(|c| {
                let class = classes.wrapping_add(c * CLASS_SIZE);
                let kind = at(class, 4)? as u8;
                let (count, variants) = array(class, VARIANTS)?;
                let variants = (0..count).map(|v| {
                    let v = variants.wrapping_add(v * VARIANT_SIZE);
                    let shader = shaders.get(usize::from(at(v, 4)? as u8)).copied();
                    let flags = at(v, 8)?;
                    let permutation = Permutation {
                        flags: flags as u16,
                        model: (flags >> 16) as u8,
                        scale: [float(v, 0xc)?, float(v, 0x10)?],
                        tints: [at(v, 0x14)?, at(v, 0x18)?],
                        weights: [float(v, 0x1c)?, float(v, 0x20)?],
                    };
                    let shader = shader.filter(|s| *s != TagId::NULL);
                    Some(shader.map(|shader| Variant {
                        shader,
                        permutation,
                    }))
                });
                Some((kind, variants.collect::<Option<Vec<_>>>()?))
            })
            .collect::<Option<Vec<_>>>()?;
        let (count, models) = array(address, MODELS)?;
        let models = (0..count)
            .map(|i| {
                let run = at(models, i * 8 + 4)?;
                let (first, count) = (run & 0xffff, run >> 16);
                Some(first..first + count)
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            fade: [float(address, FADE)?, float(address, FADE + 4)?],
            classes,
            models,
        })
    }

    fn kind(&self, class: u8) -> Option<PlantKind> {
        let (kind, _) = self.classes.get(usize::from(class))?;
        Some(PlantKind::of(*kind))
    }

    fn variant(&self, class: u8, variant: u8) -> Option<&Variant> {
        let (_, variants) = self.classes.get(usize::from(class))?;
        variants.get(usize::from(variant))?.as_ref()
    }
}

/// A decorator set of the map.
struct Set {
    name: String,
    parts: Parts,
    look: Result<SetLook, String>,
}

/// The kinds that draw, by the place of each one's materials.
const KINDS: [PlantKind; 3] = [PlantKind::Model, PlantKind::Decal, PlantKind::Standing];

fn place_of(kind: PlantKind) -> Option<usize> {
    KINDS.iter().position(|k| *k == kind)
}

/// The classification of a kind's vertex program, and its layers in the
/// order they draw.
fn drawn_as(kind: PlantKind) -> (u32, &'static [u8]) {
    match kind {
        PlantKind::Decal => (0, &[DECORATOR_LAYER, DECAL_LAYER]),
        PlantKind::Standing => (8, &[DECORATOR_LAYER, DECAL_LAYER]),
        PlantKind::Model | PlantKind::Other(_) => (1, &[DECORATOR_LAYER]),
    }
}

/// One pass of a shader, on the device.
struct Pass {
    material: Material,
    /// What is behind it shows through, so its quads draw far to near.
    blends: bool,
    /// How it reads a vertex. Its text is dropped: the device has it.
    program: DecoratorProgram,
}

type Materials = Arc<Mutex<HashMap<Material, MaterialGpu>>>;

/// The passes of one kind, by set (0 for a quad, whose vertices are not
/// the set's) and shader.
#[derive(Default)]
struct Kind {
    gpu: Materials,
    passes: HashMap<(u32, u32), Vec<Pass>>,
}

/// A group's bound.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sphere {
    centre: [f32; 3],
    radius: f32,
}

impl Sphere {
    fn of(drawn: &Drawn, reach: f32) -> Self {
        Self {
            centre: drawn.centre,
            radius: drawn.radius + reach,
        }
    }

    fn is_seen(&self, frustum: &Frustum) -> bool {
        frustum.may_see(&Aabb {
            min: self.centre.map(|v| v - self.radius),
            max: self.centre.map(|v| v + self.radius),
        })
    }
}

/// A group of model plants: the key of their passes, the model's indices
/// and which rows of their own list they are.
#[derive(Clone, Debug, PartialEq)]
struct ModelGroup {
    key: (u32, u32),
    indices: Range<u32>,
    rows: Range<usize>,
    sphere: Sphere,
}

/// Quads one pass draws from one buffer.
struct Mesh {
    material: Material,
    blends: bool,
    vertices: wgpu::Buffer,
    /// Each group's quads.
    groups: Vec<(Range<u32>, Sphere)>,
}

/// Plants on the device.
#[derive(Default)]
struct Laid {
    models: Vec<ModelGroup>,
    rows: Vec<[Row; REGISTERS]>,
    /// Decals and standing plants.
    quads: [Vec<Mesh>; 2],
}

/// Plants given, by the name of their set and whether they are the stroke
/// in hand. A key's plants are laid again only when its list is another.
pub type Given = BTreeMap<(String, bool), Arc<Vec<Plant>>>;

/// The plants a level may have been built with, by the name of their set:
/// those its author's document had when it opened.
pub type Built = BTreeMap<String, Arc<Vec<Plant>>>;

/// A level's plants on the device.
pub struct HostPlants {
    constants: PlantConstants,
    target: Target,
    sets: Vec<Set>,
    kinds: [Kind; 3],
    /// Every mesh's indices.
    indices: wgpu::Buffer,
    /// The structures' own plants, whose light a new one takes.
    grids: Vec<PlantGrid>,
    /// Each group of theirs, with its set's place in `sets`.
    own: Vec<(usize, Drawn)>,
    /// `own` without the plants of `built`.
    shipped: Laid,
    built: Built,
    given: BTreeMap<(String, bool), (Arc<Vec<Plant>>, Result<Laid, String>)>,
    /// What the load left out, each named.
    gaps: Vec<String>,
    /// A pass of the last frame was still compiling.
    waiting: Arc<AtomicBool>,
    /// When what is drawn last changed.
    changed: Instant,
}

/// The raw blocks of grids whose records have all been read.
struct AllRead;

impl RawSource for AllRead {
    fn read_raw(&mut self, pointer: map::RawPointer, _: u32) -> tags::Result<Vec<u8>> {
        Err(tags::Error::MissingResource(pointer.file))
    }
}

/// The game's own device state at the draw: no stencil, and the cull a pass
/// that sets none inherits.
fn draw_key() -> DrawKey {
    DrawKey {
        cull: Some((None, wgpu::FrontFace::Ccw)),
        ..DrawKey::default()
    }
}

/// The scenario's decorator palette: a `DECR` datum an entry.
fn palette(map: &mut NativeMap) -> Result<Vec<u32>, String> {
    let scenario = map.scenario().ok_or("the map has no scenario")?.clone();
    let location = scenario.location.ok_or("the scenario has no payload")?;
    let bytes = map.read_tag_bytes(scenario.id).map_err(|e| e.to_string())?;
    let view = TagView::new(&bytes, location.address);
    let entries = view
        .at(0, PALETTE + PALETTE_SIZE)
        .and_then(|root| view.block(root, PALETTE, PALETTE_SIZE))
        .map_err(|e| e.to_string())?;
    let datum = |e: &&[u8]| u32::from_le_bytes([e[4], e[5], e[6], e[7]]);
    Ok(entries.iter().map(datum).collect())
}

/// Reads the sets of a map.
fn sets(o: &Opened, gaps: &mut Vec<String>) -> (Vec<Set>, HashMap<u32, usize>) {
    let meta = o.lib.metadata();
    let bytes = |at: u32, len: usize| meta.bytes(at, len).ok().map(<[u8]>::to_vec);
    let word = |at: u32| Some(u32::from_le_bytes(bytes(at, 4)?.try_into().ok()?));
    let tag = |id: TagId| {
        let tag = o.map.tag(id).ok()?;
        Some((tag.group, tag.location.as_ref()?.address))
    };
    let (mut out, mut by_datum) = (Vec::new(), HashMap::new());
    for tag_of in o.map.tags().iter().filter(|t| t.group == DECR) {
        let name = tag_of.name.clone().unwrap_or_default();
        let address = tag_of.location.as_ref().map(|l| l.address);
        let Some((address, parts)) =
            address.and_then(|address| Some((address, Parts::read(address, &word)?)))
        else {
            gaps.push(format!("{name}: the set does not read"));
            continue;
        };
        let look =
            read_look_at(address, &bytes as &MetadataBytes<'_>, &tag).map_err(|e| e.to_string());
        by_datum.insert(tag_of.id.0, out.len());
        out.push(Set { name, parts, look });
    }
    (out, by_datum)
}

/// Makes the passes of the sets' shaders.
struct Loader<'a> {
    o: Opened,
    constants: PlantConstants,
    formats: StreamFormats,
    target: &'a Target,
    queue: &'a wgpu::Queue,
    /// The uniform lightmap a decorator samples, read when one first does.
    lightmap: Option<Result<Image, String>>,
}

impl Loader<'_> {
    /// The mesh of the set `id`'s models.
    fn models(&mut self, id: TagId) -> Result<SetGeometry, String> {
        let tag = self.o.map.tag(id).map_err(|e| e.to_string())?;
        let address = tag
            .location
            .as_ref()
            .ok_or("the set has no tag data")?
            .address;
        let bytes = self.o.map.read_tag_bytes(id).map_err(|e| e.to_string())?;
        load_set_geometry(&TagView::new(&bytes, address), &mut self.o.raw)
            .map_err(|e| e.to_string())
    }

    /// Every pass that draws `shader`'s plants of `kind`, `set` what its
    /// vertices are.
    fn passes(
        &mut self,
        kind: PlantKind,
        (set, shader): (u32, u32),
        mesh: &SetGeometry,
        gpu: &mut HashMap<Material, MaterialGpu>,
    ) -> Result<Vec<Pass>, String> {
        let o = &mut self.o;
        let (classification, layers) = drawn_as(kind);
        let stream = self.formats.elements(mesh.stream_type)?;
        let material = o
            .lib
            .material(TagId(shader), None)
            .map_err(|e| format!("its shader: {e}"))?;
        let mut out = Vec::new();
        for &layer in layers {
            let list = material
                .layers
                .iter()
                .find(|l| l.lod == 0 && l.layer == usize::from(layer));
            for pass in 0..list.map_or(0, |l| l.passes.len()) {
                let pass = u8::try_from(pass).map_err(|_| "the shader has too many passes")?;
                let mut program = |vrtx: TagId| {
                    let meta = o.lib.metadata();
                    let address = o.map.tag(vrtx).ok()?.location.as_ref()?.address;
                    Some((
                        look::vertex_program(meta, address, classification)?,
                        look::vertex_semantics(meta, address, classification)?,
                    ))
                };
                let mut look = decorator_look(&material, 0, layer, pass, &mut program)?;
                for n in 0..look.look.textures.len() {
                    let Sampled::Bitmap { bitmap, image } = look.look.textures[n] else {
                        continue;
                    };
                    let files = &mut o.raw.0;
                    o.decoder
                        .decode(&mut o.map, files, &mut o.images, bitmap, image, n, true)?;
                    // The stage binds the expansion through its own palette.
                    let image = o.decoder.stage_key((bitmap, image), n).1;
                    look.look.textures[n] = Sampled::Bitmap { bitmap, image };
                }
                let samples_light = look.look.textures.contains(&Sampled::Lightmap);
                if samples_light && self.lightmap.is_none() {
                    self.lightmap = Some(object_lightmap(o));
                }
                let lightmap = match &self.lightmap {
                    Some(Err(why)) if samples_light => return Err(why.clone()),
                    Some(Ok(image)) => Some(image),
                    _ => None,
                };
                let program = match kind {
                    PlantKind::Model => decorators_load::compile(&look, &stream)?,
                    _ => {
                        if kind == PlantKind::Decal {
                            look.state.depth_offset = Some(self.constants.offset);
                        }
                        decorators_load::compile_decal(&look, &stream)?
                    }
                };
                let images = {
                    let of = |bitmap, image| o.images.get(&(bitmap, image)).cloned();
                    stage_images(&program, &of, lightmap)?
                };
                let buffers = decorators_load::buffers(&program, mesh)?;
                let blends = program.state.blend.is_some();
                let mut kept = program.clone();
                kept.wgsl = String::new();
                let (device, colour, depth) = self.target;
                let mut made = match kind {
                    PlantKind::Model => {
                        MaterialGpu::new(device, self.queue, program, &buffers, &images)
                    }
                    _ => MaterialGpu::new_decal(device, self.queue, program, &buffers, &images),
                }?;
                // Asked for here, so that the first frame need not wait.
                made.pipeline_ready(device, *colour, *depth, draw_key());
                let material = Material {
                    set,
                    shader,
                    variant: 0,
                    pass,
                    layer,
                };
                gpu.insert(material, made);
                out.push(Pass {
                    material,
                    blends,
                    program: kept,
                });
            }
        }
        if out.is_empty() {
            return Err("its shader has no pass a decorator draws".into());
        }
        Ok(out)
    }

    /// The passes of every shader the sets name.
    fn kinds(&mut self, sets: &[(Set, TagId)], gaps: &mut Vec<String>) -> [Kind; 3] {
        let mut out: [Kind; 3] = Default::default();
        for (index, (set, id)) in sets.iter().enumerate() {
            let mut models = None;
            let classes = set.parts.classes.iter();
            let used =
                classes.flat_map(|(kind, v)| v.iter().flatten().map(move |v| (*kind, v.shader)));
            for (kind, shader) in used {
                let kind = PlantKind::of(kind);
                let Some(place) = place_of(kind) else {
                    continue;
                };
                let of = if place == 0 { index as u32 + 1 } else { 0 };
                let key = (of, shader.0);
                if out[place].passes.contains_key(&key) {
                    continue;
                }
                let made = match kind.stream() {
                    Some((stream_type, stride)) => Ok(SetGeometry {
                        stream_type,
                        stride,
                        vertices: vec![0; 4 * usize::from(stride)],
                        indices: QUAD.to_vec(),
                    }),
                    None => models.get_or_insert_with(|| self.models(*id)).clone(),
                };
                let gpu = Arc::clone(&out[place].gpu);
                let made = made.and_then(|mesh| self.passes(kind, key, &mesh, &mut lock(&gpu)));
                let passes = made.unwrap_or_else(|why| {
                    gaps.push(format!("{}: {why}", set.name));
                    Vec::new()
                });
                out[place].passes.insert(key, passes);
            }
        }
        out
    }
}

impl HostPlants {
    /// Reads the plants of every structure of `map`, and makes nothing of them:
    /// a host whose reads may come up short does this first.
    pub fn touch(mut map: NativeMap, files: assets::ResourceFiles) -> Result<(), String> {
        let mut raw = Raw(files);
        let bsps = native_render::load::scenario_bsps(&mut map).map_err(|e| e.to_string())?;
        for (bsp, _) in bsps {
            let Some(address) = map.tag(bsp).ok().and_then(|tag| Some(tag.location.as_ref()?.address)) else { continue };
            let Ok(bytes) = read_bsp(&mut map, bsp) else { continue };
            if let Ok(Some(mut grid)) = PlantGrid::read(&TagView::new(&bytes, address)) {
                grid.touch(&mut raw);
            }
        }
        Ok(())
    }

    /// Reads every decorator set of `map` and the plants its structures
    /// ship with, and compiles what draws them for `target`. `files` are
    /// the map's resource files, `palettes` the stage palettes the scene
    /// binds and `formats` the game's stream formats. What of them does not
    /// draw is among [`Self::gaps`].
    pub fn load(
        map: NativeMap,
        files: assets::ResourceFiles,
        palettes: StagePalettes,
        formats: Option<StreamFormats>,
        constants: PlantConstants,
        target: &Target,
        queue: &wgpu::Queue,
    ) -> Result<Self, String> {
        let formats = formats.ok_or("the stream formats do not read from the executable")?;
        let o = opened(
            map,
            files,
            palettes,
            Some(formats.clone()),
            false,
            Seams::ALONE,
        )
        .map_err(|e| e.to_string())?;
        let mut gaps = Vec::new();
        let (sets, by_datum) = sets(&o, &mut gaps);
        let mut datums = vec![TagId::NULL; sets.len()];
        for (datum, at) in &by_datum {
            datums[*at] = TagId(*datum);
        }
        let mut loader = Loader {
            o,
            constants,
            formats,
            target,
            queue,
            lightmap: None,
        };
        let sets: Vec<_> = sets.into_iter().zip(datums).collect();
        let kinds = loader.kinds(&sets, &mut gaps);
        let mut o = loader.o;
        let sets: Vec<Set> = sets.into_iter().map(|(set, _)| set).collect();

        let palette: Vec<Option<usize>> = palette(&mut o.map)?
            .iter()
            .map(|datum| by_datum.get(datum).copied())
            .collect();
        let set_of = |set: i8| *palette.get(usize::try_from(set).ok()?)?;
        let kind = |set: i8, class: u8| sets[set_of(set)?].parts.kind(class);
        let (mut grids, mut drawn) = (Vec::new(), Vec::new());
        let bsps = native_render::load::scenario_bsps(&mut o.map).map_err(|e| e.to_string())?;
        for (index, (bsp, _)) in bsps.into_iter().enumerate() {
            let mut structure = || -> Result<(), String> {
                let text = |e: tags::Error| e.to_string();
                let address = o.map.tag(bsp).map_err(|e| e.to_string())?;
                let address = address
                    .location
                    .as_ref()
                    .ok_or("it has no payload")?
                    .address;
                let bytes = read_bsp(&mut o.map, bsp).map_err(text)?;
                let Some(mut grid) =
                    PlantGrid::read(&TagView::new(&bytes, address)).map_err(text)?
                else {
                    return Ok(());
                };
                // Every record, for the light a new plant takes.
                grid.positions(&mut o.raw).map_err(text)?;
                let own = grid.drawn(&kind, &mut o.raw).map_err(text)?;
                drawn.extend(own.into_iter().filter_map(|d| Some((set_of(d.set)?, d))));
                grids.push(grid);
                Ok(())
            };
            if let Err(why) = structure() {
                gaps.push(format!("BSP {index}: {why}"));
            }
        }
        let indices: Vec<u8> = (0..MOST_QUADS)
            .flat_map(|q| QUAD.map(|i| (q * 4) as u16 + i))
            .flat_map(u16::to_le_bytes)
            .collect();
        let indices = target
            .0
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("plants: indices"),
                contents: &indices,
                usage: wgpu::BufferUsages::INDEX,
            });
        let mut out = Self {
            constants,
            target: target.clone(),
            sets,
            kinds,
            indices,
            grids,
            own: drawn,
            shipped: Laid::default(),
            built: Built::new(),
            given: BTreeMap::new(),
            gaps,
            waiting: Arc::default(),
            changed: Instant::now(),
        };
        out.shipped = out.lay(&out.own)?;
        // Flush the queued texture writes before anything draws.
        queue.submit([]);
        Ok(out)
    }

    /// Draws `plants` besides the level's own, in place of those given
    /// before. Only the lists that changed are laid again.
    pub fn set_plants(&mut self, plants: &Given) {
        self.given.retain(|key, _| plants.contains_key(key));
        for (key, list) in plants {
            if let Some((had, _)) = self.given.get(key)
                && Arc::ptr_eq(had, list)
            {
                continue;
            }
            let laid = self.bake(&key.0, list);
            self.changed = Instant::now();
            self.given.insert(key.clone(), (Arc::clone(list), laid));
        }
    }

    /// Leaves the level's own plants out where `built` has one of the same
    /// set: the level was built with them, and whoever gives them to
    /// [`Self::set_plants`] draws them, or has taken them off since.
    pub fn set_built(&mut self, built: &Built) {
        let is_same = self.built.len() == built.len()
            && self
                .built
                .iter()
                .zip(built)
                .all(|((a, had), (b, now))| a == b && Arc::ptr_eq(had, now));
        if is_same {
            return;
        }
        self.built.clone_from(built);
        let places: HashMap<usize, Places> = built
            .iter()
            .filter_map(|(name, plants)| {
                let places = plants.iter().map(|p| p.position).collect();
                Some((self.set_named(name)?, places))
            })
            .collect();
        match self.lay(&without(&self.own, &places)) {
            Ok(laid) => self.shipped = laid,
            Err(why) => self
                .gaps
                .push(format!("the plants the level was built with: {why}")),
        }
        self.changed = Instant::now();
    }

    fn set_named(&self, name: &str) -> Option<usize> {
        let mut sets = self.sets.iter();
        sets.position(|s| s.name.eq_ignore_ascii_case(name))
    }

    fn bake(&mut self, name: &str, plants: &[Plant]) -> Result<Laid, String> {
        let at = self
            .set_named(name)
            .ok_or("the open level does not have the set")?;
        let look = self.sets[at].look.as_ref().map_err(Clone::clone)?;
        let drawn = baked(0, look, plants, &mut self.grids, &mut AllRead);
        let drawn = drawn.map_err(|e| e.to_string())?;
        let drawn: Vec<_> = drawn.into_iter().map(|d| (at, d)).collect();
        self.lay(&drawn)
    }

    /// Puts groups on the device, each of the set at its first.
    fn lay(&self, drawn: &[(usize, Drawn)]) -> Result<Laid, String> {
        let mut out = Laid::default();
        // The quads of a shader, one after another, by kind and shader.
        let mut quads: BTreeMap<(usize, u32), Vec<&(usize, Drawn)>> = BTreeMap::new();
        for group in drawn {
            let (at, d) = group;
            let parts = &self.sets[*at].parts;
            let Some(place) = parts.kind(d.class).and_then(place_of) else {
                continue;
            };
            let Some(variant) = parts.variant(d.class, d.variant) else {
                continue;
            };
            if place > 0 {
                quads
                    .entry((place, variant.shader.0))
                    .or_default()
                    .push(group);
                continue;
            }
            let p = &variant.permutation;
            let Some(indices) = parts.models.get(usize::from(p.model)) else {
                continue;
            };
            if indices.is_empty() {
                continue;
            }
            let from = out.rows.len();
            let words = d.instances.chunks_exact(Drawn::INSTANCE);
            out.rows.extend(
                words
                    .filter_map(InstanceWords::decode)
                    .map(|i| registers(&self.constants.draw, parts.fade, d.corner, p, &i)),
            );
            out.models.push(ModelGroup {
                key: (*at as u32 + 1, variant.shader.0),
                indices: indices.clone(),
                rows: from..out.rows.len(),
                sphere: Sphere::of(d, reach_of(p)),
            });
        }
        // Neighbours in the list are drawn as one where they can be.
        out.models
            .sort_by_key(|g| (g.key, g.indices.start, g.indices.end));
        for ((place, shader), groups) in quads {
            let Some(passes) = self.kinds[place].passes.get(&(0, shader)) else {
                continue;
            };
            for run in runs(&groups, |(_, d)| d.count()) {
                for pass in passes {
                    let mesh = self.mesh(KINDS[place], pass, &groups[run.clone()])?;
                    out.quads[place - 1].push(mesh);
                }
            }
        }
        Ok(out)
    }

    /// The quads of `groups` as `pass` reads them.
    fn mesh(
        &self,
        kind: PlantKind,
        pass: &Pass,
        groups: &[&(usize, Drawn)],
    ) -> Result<Mesh, String> {
        let (stream_type, stride) = kind.stream().ok_or("a model has no quads")?;
        let mut vertices = Vec::new();
        let mut at = 0;
        let mut out = Vec::with_capacity(groups.len());
        for (set, d) in groups {
            vertices.extend_from_slice(&d.vertices);
            let to = at + d.count() as u32;
            let variant = self.sets[*set].parts.variant(d.class, d.variant);
            let reach = variant.map_or(0.0, |v| reach_of(&v.permutation));
            out.push((at..to, Sphere::of(d, reach)));
            at = to;
        }
        let geometry = SetGeometry {
            stream_type,
            stride,
            vertices,
            indices: Vec::new(),
        };
        let read = decorators_load::buffers(&pass.program, &geometry)?;
        let vertices = self
            .target
            .0
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("plants: quads"),
                contents: read.vertices.as_flattened(),
                usage: wgpu::BufferUsages::VERTEX,
            });
        Ok(Mesh {
            material: pass.material,
            blends: pass.blends,
            vertices,
            groups: out,
        })
    }

    /// The stages that draw what `camera` sees of them, each with its slot:
    /// the models with the opaque world, then the decals and the standing
    /// plants over everything else the level has.
    pub fn stages(&mut self, camera: &RenderCamera) -> Vec<(Slot, Box<dyn Stage>)> {
        self.waiting.store(false, Ordering::Relaxed);
        let frustum = Frustum::sides(&camera.view_projection());
        let given = self
            .given
            .values()
            .filter_map(|(_, laid)| laid.as_ref().ok());
        let all: Vec<&Laid> = std::iter::once(&self.shipped).chain(given).collect();
        let mut out: Vec<(Slot, Box<dyn Stage>)> = Vec::new();
        let mut push = |slot, name, kind: usize, plan: Plan, streams, indices| {
            if !plan.batches.is_empty() {
                let pass = PlantPass {
                    name,
                    gpu: Arc::clone(&self.kinds[kind].gpu),
                    plan: Arc::new(plan),
                    streams,
                    indices,
                    waiting: Arc::clone(&self.waiting),
                };
                out.push((slot, Box::new(pass)));
            }
        };

        let mut plan = Plan::default();
        for laid in &all {
            let seen = laid.models.iter().filter(|g| g.sphere.is_seen(&frustum));
            for (group, instances) in joined(seen, &laid.rows, &mut plan.instances) {
                let passes = self.kinds[0].passes.get(&group.key);
                for pass in passes.into_iter().flatten() {
                    plan.batches.push(Batch {
                        material: pass.material,
                        lod_constant: NO_FADE,
                        first_index: group.indices.start,
                        index_count: group.indices.len() as u32,
                        instances: instances.clone(),
                    });
                }
            }
        }
        push(Slot::Opaque, "plants: models", 0, plan, Vec::new(), None);

        for (kind, name) in [(1, "plants: decals"), (2, "plants: standing")] {
            let meshes: Vec<&Mesh> = all.iter().flat_map(|l| &l.quads[kind - 1]).collect();
            let groups: Vec<_> = meshes
                .iter()
                .map(|m| (m.blends, m.groups.as_slice()))
                .collect();
            let (mut plan, mut streams) = (Plan::default(), Vec::new());
            let seen = |s: &Sphere| s.is_seen(&frustum);
            for (mesh, quads) in in_order(&groups, camera.position, &seen) {
                plan.batches.push(Batch {
                    material: meshes[mesh].material,
                    lod_constant: NO_FADE,
                    first_index: quads.start * QUAD.len() as u32,
                    index_count: quads.len() as u32 * QUAD.len() as u32,
                    instances: 0..1,
                });
                streams.push(meshes[mesh].vertices.clone());
            }
            let indices = Some(self.indices.clone());
            push(Slot::Transparents, name, kind, plan, streams, indices);
        }
        out
    }

    /// The last frame left plants out for a pass still compiling: a later
    /// one draws more. A pass that never comes is given up on.
    pub fn is_compiling(&self) -> bool {
        self.waiting.load(Ordering::Relaxed) && self.changed.elapsed() < PATIENCE
    }

    /// The sets of the plants given that are drawn, by name: nothing need
    /// stand in for theirs.
    pub fn drawn(&self) -> Vec<String> {
        let given = self.given.iter().filter(|(_, (_, laid))| laid.is_ok());
        let mut names: Vec<String> = given.map(|((name, _), _)| name.clone()).collect();
        names.dedup();
        names
    }

    /// What of the plants is not drawn, each named.
    pub fn gaps(&self) -> Vec<String> {
        let given = self
            .given
            .iter()
            .filter_map(|((name, _), (_, laid))| Some(format!("{name}: {}", laid.as_ref().err()?)));
        self.gaps.iter().cloned().chain(given).collect()
    }
}

/// `own` without the plants of each set that stand at its `places`.
fn without(own: &[(usize, Drawn)], places: &HashMap<usize, Places>) -> Vec<(usize, Drawn)> {
    own.iter()
        .map(|(set, d)| match places.get(set) {
            Some(places) => (*set, d.without(places)),
            None => (*set, d.clone()),
        })
        .filter(|(_, d)| d.count() > 0)
        .collect()
}

/// How far a plant may reach from where it stands: a quad or a model of a
/// few units at its size.
fn reach_of(p: &Permutation) -> f32 {
    2.0 * p.scale[0].abs().max(p.scale[1].abs()).max(1.0)
}

/// Neighbours of `of` whose quads fit one mesh together.
fn runs<T>(of: &[T], quads: impl Fn(&T) -> usize) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut held = 0;
    for (i, group) in of.iter().enumerate() {
        let n = quads(group);
        match out.last_mut() {
            Some(run) if held + n <= MOST_QUADS => {
                run.end = i + 1;
                held += n;
            }
            _ => {
                out.push(i..i + 1);
                held = n;
            }
        }
    }
    out
}

/// Copies the rows of the groups that are seen, one after another, and
/// joins neighbours of one model: a group of each and its rows' new place.
fn joined<'a>(
    seen: impl Iterator<Item = &'a ModelGroup>,
    rows: &[[Row; REGISTERS]],
    into: &mut Vec<[Row; REGISTERS]>,
) -> Vec<(&'a ModelGroup, Range<u32>)> {
    let mut out: Vec<(&ModelGroup, Range<u32>)> = Vec::new();
    for group in seen {
        let from = into.len() as u32;
        into.extend_from_slice(&rows[group.rows.clone()]);
        let to = into.len() as u32;
        match out.last_mut() {
            Some((last, run)) if last.key == group.key && last.indices == group.indices => {
                run.end = to;
            }
            _ => out.push((group, from..to)),
        }
    }
    out
}

/// The quads to draw, each a mesh and a run of its quads: first those of
/// the meshes nothing shows through, in their own order, then the others
/// from the furthest group to the nearest. Neighbours are joined.
fn in_order(
    meshes: &[(bool, &[(Range<u32>, Sphere)])],
    eye: [f32; 3],
    seen: &dyn Fn(&Sphere) -> bool,
) -> Vec<(usize, Range<u32>)> {
    let away = |s: &Sphere| -> f32 { (0..3).map(|i| (s.centre[i] - eye[i]).powi(2)).sum() };
    let mut all: Vec<(bool, f32, usize, &Range<u32>)> = Vec::new();
    for (mesh, (blends, groups)) in meshes.iter().enumerate() {
        for (quads, sphere) in groups.iter().filter(|(_, s)| seen(s)) {
            let far = if *blends { away(sphere) } else { 0.0 };
            all.push((*blends, far, mesh, quads));
        }
    }
    // A stable sort: the passes of one group stay in theirs.
    all.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
    let mut out: Vec<(usize, Range<u32>)> = Vec::new();
    for (_, _, mesh, quads) in all {
        match out.last_mut() {
            Some((last, run)) if *last == mesh && run.end == quads.start => run.end = quads.end,
            _ => out.push((mesh, quads.clone())),
        }
    }
    out
}

/// One kind's plants in a view.
struct PlantPass {
    name: &'static str,
    gpu: Materials,
    plan: Arc<Plan>,
    /// Each batch's vertices, for quads; a model's are its material's.
    streams: Vec<wgpu::Buffer>,
    indices: Option<wgpu::Buffer>,
    waiting: Arc<AtomicBool>,
}

impl PlantPass {
    fn encoded(
        &self,
        t: &ExternalAttachments,
        view: &ViewInputs,
    ) -> Result<ExternalEncoded, &'static str> {
        let key = draw_key();
        let mut gpu = lock(&self.gpu);
        let mut ready: HashMap<Material, bool> = HashMap::new();
        for batch in &self.plan.batches {
            ready.entry(batch.material).or_insert_with(|| {
                gpu.get_mut(&batch.material).is_some_and(|m| {
                    m.pipeline_ready(&t.device, t.color_format, t.depth_format, key)
                })
            });
        }
        let (mut plan, mut streams) = (Arc::clone(&self.plan), self.streams.clone());
        if ready.values().any(|ready| !ready) {
            self.waiting.store(true, Ordering::Relaxed);
            let drawn: Vec<bool> = plan.batches.iter().map(|b| ready[&b.material]).collect();
            let mut keep = drawn.iter();
            streams.retain(|_| *keep.next().unwrap_or(&false));
            let mut keep = drawn.iter();
            Arc::make_mut(&mut plan)
                .batches
                .retain(|_| *keep.next().unwrap_or(&false));
        }
        // A quad's material was made with one quad to hold its place: it is
        // bound with that, then given the vertices it draws.
        let mut place = Plan::default();
        if self.indices.is_some() {
            place.batches = plan.batches.clone();
            for batch in &mut place.batches {
                (batch.first_index, batch.index_count) = (0, QUAD.len() as u32);
            }
        }
        let to_bind = if self.indices.is_some() {
            &place
        } else {
            &*plan
        };
        let mut bound = bind(
            &t.device,
            &t.queue,
            &t.uploads,
            &mut gpu,
            to_bind,
            view,
            t.color_format,
            t.depth_format,
            key,
        )?;
        drop(gpu);
        if let Some(indices) = &self.indices {
            for (bound, vertices) in bound.iter_mut().zip(streams) {
                bound.streams = vec![(vertices, 0)];
                bound.indices = indices.clone();
            }
        }
        let (device, queue, uploads) = (t.device.clone(), t.queue.clone(), t.uploads.clone());
        let (color, depth, size) = (t.color.clone(), t.depth.clone(), t.size);
        let stencil = t.depth_format.has_stencil_aspect();
        let draws = plan.batches.len();
        Ok(ExternalEncoded {
            ranges: draws,
            draws,
            passes: usize::from(draws > 0),
            commands: Box::new(move |encoder| {
                let target = DecoratorTarget {
                    color: &color,
                    depth: &depth,
                    stencil,
                    stencil_reference: 0,
                    size,
                    viewport: [0.0, 0.0, size.0 as f32, size.1 as f32],
                };
                let done = encode(
                    &device, &queue, &uploads, encoder, &target, &plan, &bound, None,
                );
                if let Err(why) = done {
                    logging::error_once!(target: "native_decorators", "plants: encode: {why}; none is drawn");
                }
            }),
        })
    }
}

impl Stage for PlantPass {
    fn name(&self) -> &'static str {
        self.name
    }

    fn pass(&self) -> Option<native_render::passes::Pass> {
        Some(native_render::passes::Pass::Decorators)
    }

    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        StageWork::Encoded(self.encoded(t, view).unwrap_or_else(|why| {
            logging::error_once!(target: "native_decorators", "{}: {why}; none is drawn", self.name);
            ExternalEncoded {
                ranges: 0,
                draws: 0,
                passes: 0,
                commands: Box::new(|_| {}),
            }
        }))
    }
}

#[cfg(test)]
mod tests;
