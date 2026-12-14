//! Contrails, effect quads and billboards in the frame graph
//! (docs/engine/native-render/objects/native-particles.md, "Contrails and effect quads"). The
//! game pushes each as an item of its view's effects
//! ([`frame_scene::effect::EffectItem`]) when the guest would draw it;
//! each game view of the frame gets one stage in slot 9, beside the
//! particles: after the view's last stage before the sorted transparents.
//! A lens flare's reflections draw with the flare pass instead, after the
//! screen effects: a second stage, after the view's last stage up to the
//! end of its post passes. A stage draws its items in the order the guest
//! drew them, each as one strip of its own vertex bytes (a billboard's
//! made on the view's camera, [`ribbon_draw::billboard_vertices`],
//! [`crate::ribbon_draw`]) sampling its bitmap ([`crate::effect_bitmaps`])
//! on the scene's colour and depth, with the view's camera, inside its
//! viewport.
//!
//! A weather plate the guest's placement accepts
//! ([`weather_scene::placed`]) draws in the same stage, in its place among
//! the items, as a four-vertex strip of its own format
//! ([`PLATE_STRIDE`]): the three layers' bitmaps on one sheet, over the
//! scene where the scene is further than the sheet, faded in over the
//! scene's depth, which the stage records as the guest's target 3
//! ([`crate::fog_quad::DepthWords`]) before its pass
//! (docs/engine/native-render/objects/native-particles.md, "Weather").
//!
//! An item whose material has no pipeline (`ribbon_draw::check`), or whose
//! bitmap the game did not register, is logged once and draws nothing.

use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use frame_scene::effect::{BillboardPass, EffectItem, EffectMaterial};
use frame_scene::{FrameScene, RenderCamera, ViewKind};
use frame_types::{Slot, SlotAt};
use gfx::external::{ExternalAttachments, ExternalEncoded};
use wgpu::util::DeviceExt;

use crate::particle_set::{self, SpriteBitmap};
use crate::program::ViewInputs;
use crate::ribbon_draw::{self, PLATE_BLEND, PLATE_STRIDE, RIBBON_STRIDE, RibbonDraw};
use crate::weather_scene::{self, Placed};
use crate::stage::{FrameOp, Stage, StageWork};

use super::{Cameras, effects_anchors, guest_rect, last_stages, nothing, texel_viewport};

/// What a pipeline is made for: the formats, blend mode, stride and depth
/// test.
type Key = (wgpu::TextureFormat, wgpu::TextureFormat, i16, u32, bool);
/// A pipeline of one device, by its key.
type Pipeline = (Key, Arc<RibbonDraw>);

/// One device's pipelines and bitmap textures, kept across frames. A
/// bitmap is held here while a draw names it, so a pointer match is never
/// a different bitmap.
struct Held {
    device: wgpu::Device,
    pipelines: Vec<Pipeline>,
    textures: Vec<(Arc<SpriteBitmap>, wgpu::TextureView)>,
    /// By (clamp U, clamp V, point filter).
    samplers: Vec<((bool, bool, bool), wgpu::Sampler)>,
    /// The scene's depth as the guest's target 3, which a weather plate's
    /// fade reads.
    words: crate::fog_quad::DepthWords,
}

static DEVICES: Mutex<Vec<Arc<Mutex<Held>>>> = Mutex::new(Vec::new());

fn held_for(device: &wgpu::Device) -> Arc<Mutex<Held>> {
    let mut all = DEVICES.lock().unwrap_or_else(|e| e.into_inner());
    for slot in all.iter() {
        if slot.lock().unwrap_or_else(|e| e.into_inner()).device == *device {
            return Arc::clone(slot);
        }
    }
    let made = Arc::new(Mutex::new(Held {
        device: device.clone(),
        pipelines: Vec::new(),
        textures: Vec::new(),
        samplers: Vec::new(),
        words: Default::default(),
    }));
    all.push(Arc::clone(&made));
    made
}

impl Held {
    /// The pipeline for `key`; none (logged once) when it is refused.
    fn pipeline(&mut self, key: Key) -> Option<Arc<RibbonDraw>> {
        if let Some((_, p)) = self.pipelines.iter().find(|(k, _)| *k == key) {
            return Some(Arc::clone(p));
        }
        let (colour, depth, mode, stride, tested) = key;
        let made = match RibbonDraw::new(&self.device, colour, depth, mode, stride, tested) {
            Ok(made) => Arc::new(made),
            Err(cause) => {
                logging::error_once!(target: "native_render", "ribbons: blend mode {mode}, stride {stride}: {cause}; the item draws nothing");
                return None;
            }
        };
        self.pipelines.push((key, Arc::clone(&made)));
        Some(made)
    }

    /// The bitmap's texture, uploaded the first time.
    fn texture(&mut self, queue: &wgpu::Queue, bitmap: &Arc<SpriteBitmap>) -> wgpu::TextureView {
        if let Some((_, view)) = self.textures.iter().find(|(b, _)| Arc::ptr_eq(b, bitmap)) {
            return view.clone();
        }
        let view = crate::gpu::texture(&self.device, queue, &bitmap.image, "effect bitmap");
        self.textures.push((Arc::clone(bitmap), view.clone()));
        view
    }

    fn sampler(&mut self, material: &EffectMaterial) -> wgpu::Sampler {
        let key = (material.map_flags & 2 != 0, material.map_flags & 4 != 0, material.map_flags & 1 != 0);
        if let Some((_, s)) = self.samplers.iter().find(|(k, _)| *k == key) {
            return s.clone();
        }
        let made = ribbon_draw::sampler(&self.device, material);
        self.samplers.push((key, made.clone()));
        made
    }
}

/// The slots before a view's sorted transparents: its stage follows the
/// last stage in them.
fn before_transparents(slot: Slot) -> bool {
    matches!(slot, Slot::Opaque | Slot::AfterOpaque | Slot::AfterLights)
}

/// The slots up to the end of a view's post passes: its late stage (the
/// flare pass's reflections) follows the last stage in them.
fn through_post(slot: Slot) -> bool {
    before_transparents(slot) || slot == Slot::Transparents
}

/// What an item draws.
struct Drawn<'a> {
    /// Its vertex bytes and their stride.
    bytes: Cow<'a, [u8]>,
    stride: u32,
    material: &'a EffectMaterial,
    depth_tested: bool,
    /// The flare pass's combiner, with its register 8.
    flare: Option<f32>,
}

/// Whether `item` draws with the flare pass (a lens flare's reflection).
fn late(item: &EffectItem) -> bool {
    matches!(item, EffectItem::Billboard(b) if matches!(b.pass, BillboardPass::Reflection { .. }))
}

/// Whether the stage draws `item`: a contrail, effect quad or billboard,
/// or a weather plate the guest places for `camera`'s clip range while
/// `pass.weather` is on ([`shown`]).
fn draws(item: &EffectItem, camera: &RenderCamera) -> bool {
    shown(item, crate::passes::drawn(crate::passes::Pass::Weather))
        && match item {
            EffectItem::WeatherPlate(p) => weather_scene::placed(p, camera.near, camera.far).is_some(),
            _ => matches!(item, EffectItem::Ribbon(_) | EffectItem::Quad(_) | EffectItem::Billboard(_)),
        }
}

/// Whether `item` is left in by the toggles: a weather plate only while
/// `weather` (`pass.weather`) is on; every other item always.
fn shown(item: &EffectItem, weather: bool) -> bool {
    weather || !matches!(item, EffectItem::WeatherPlate(_))
}

/// What `item` draws, a billboard's corners on `camera`'s axes.
fn drawn<'a>(item: &'a EffectItem, camera: &RenderCamera) -> Option<Drawn<'a>> {
    let plain = |bytes: &'a [u8], stride: u32, material: &'a EffectMaterial| Drawn {
        bytes: Cow::Borrowed(bytes),
        stride,
        material,
        depth_tested: true,
        flare: None,
    };
    match item {
        EffectItem::Ribbon(r) => Some(plain(&r.vertices, r.stride, &r.material)),
        EffectItem::Quad(q) => Some(plain(&q.vertices, q.stride, &q.material)),
        EffectItem::Billboard(b) => {
            let v = particle_set::view(camera);
            let axis = |a: [f32; 4]| [a[0], a[1], a[2]];
            Some(Drawn {
                bytes: Cow::Owned(ribbon_draw::billboard_vertices(b, axis(v.right), axis(v.up))),
                stride: RIBBON_STRIDE,
                material: &b.material,
                depth_tested: b.depth_tested && (!matches!(b.pass, BillboardPass::Reflection { .. }) || crate::flare_debug::tested()),
                flare: match b.pass {
                    BillboardPass::Reflection { secondary } => Some(secondary),
                    BillboardPass::LightVolume => None,
                },
            })
        }
        EffectItem::Particle(_) | EffectItem::WeatherPlate(_) => None,
    }
}

/// How many items of `scene`'s view `index` the stage of `late` (the
/// flare pass's, or slot 9's) draws.
fn count(scene: &FrameScene, index: usize, late_stage: bool, camera: &RenderCamera) -> usize {
    scene.views[index].effects.items().iter().filter(|i| draws(i, camera) && late(i) == late_stage).count()
}

/// The ribbon stages of each game view with a contrail, effect quad or
/// billboard, by the index of the op each follows.
pub(crate) fn plan(ops: &[FrameOp], cameras: &Cameras, scene: &Arc<FrameScene>) -> Vec<(usize, SlotAt, Box<dyn Stage>)> {
    [(false, Slot::AfterLights), (true, Slot::Transparents)]
        .into_iter()
        .flat_map(|(late_stage, slot)| {
            stages(scene, ops, cameras, late_stage)
                .into_iter()
                .map(move |(i, view, stage)| {
                    // An early stage at the sorted list's effects place takes the
                    // transparents' slot ([`super::effects_anchors`]).
                    let placed = matches!(ops.get(i), Some(FrameOp::Stage { stage: s, .. }) if s.effects_place());
                    let slot = if placed { Slot::Transparents } else { slot };
                    (i, SlotAt { slot, view }, Box::new(stage) as Box<dyn Stage>)
                })
        })
        .collect()
}

fn stages(scene: &Arc<FrameScene>, ops: &[FrameOp], cameras: &Cameras, late_stage: bool) -> Vec<(usize, u8, RibbonStage)> {
    let mut out = Vec::new();
    // The early stage goes with the particles, at the view's effects place
    // when its sorted list has one; the late one after the post passes.
    let anchors: Vec<(usize, u8)> = if late_stage {
        last_stages(ops, through_post)
    } else {
        effects_anchors(ops, before_transparents).into_iter().map(|(i, view, _)| (i, view)).collect()
    };
    for (i, view) in anchors {
        let Some(index) = scene.views.iter().position(|v| v.key.kind == ViewKind::Game && v.key.view == view) else {
            continue;
        };
        let Some(camera) = cameras.get(view) else { continue };
        if count(scene, index, late_stage, &camera) == 0 {
            continue;
        }
        let Some(rect) = guest_rect(&camera) else { continue };
        out.push((i, view, RibbonStage { scene: Arc::clone(scene), index, camera, rect, late: late_stage }));
    }
    out
}

/// One view's contrails, effect quads and light volumes, or its lens
/// flares' reflections.
struct RibbonStage {
    scene: Arc<FrameScene>,
    /// The view's index in the scene.
    index: usize,
    camera: RenderCamera,
    rect: (u32, u32, u32, u32),
    /// The flare pass's stage: the reflections.
    late: bool,
}

impl Stage for RibbonStage {
    fn name(&self) -> &'static str {
        "ribbons"
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        StageWork::Encoded(self.encode_on(t))
    }
}

/// One stage's draw uniforms and vertex strips, each kind packed into one
/// buffer made once per record: the items' ranges in place of a uniform
/// and a vertex buffer of their own. Each range starts where its kind
/// must ([`Pack::uniform`], [`Pack::strip`]); the bytes are the items' own,
/// so the draws read what they did from buffers of their own.
#[derive(Default)]
struct Pack {
    uniforms: Vec<u8>,
    strips: Vec<u8>,
}

/// Where a vertex buffer's range may start (`wgpu::VERTEX_ALIGNMENT`).
const STRIP_ALIGN: usize = wgpu::VERTEX_ALIGNMENT as usize;

/// A packed range: its start and length in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Packed {
    at: u64,
    len: u64,
}

impl Pack {
    fn push(into: &mut Vec<u8>, bytes: &[u8], align: usize) -> Packed {
        into.resize(into.len().next_multiple_of(align), 0);
        let at = into.len() as u64;
        into.extend_from_slice(bytes);
        Packed { at, len: bytes.len() as u64 }
    }

    /// A draw uniform, at a multiple of `align` (the device's
    /// `min_uniform_buffer_offset_alignment`).
    fn uniform(&mut self, bytes: &[u8], align: u32) -> Packed {
        Self::push(&mut self.uniforms, bytes, align.max(1) as usize)
    }

    /// A strip's vertex bytes.
    fn strip(&mut self, bytes: &[u8]) -> Packed {
        Self::push(&mut self.strips, bytes, STRIP_ALIGN)
    }

    /// The two buffers; `None` for a kind with nothing in it.
    fn buffers(&self, device: &wgpu::Device) -> (Option<wgpu::Buffer>, Option<wgpu::Buffer>) {
        let make = |label, contents: &[u8], usage| {
            (!contents.is_empty()).then(|| device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage }))
        };
        (
            make("ribbon draws", &self.uniforms, wgpu::BufferUsages::UNIFORM),
            make("ribbon vertices", &self.strips, wgpu::BufferUsages::VERTEX),
        )
    }
}

/// A packed range of `buffer` as a binding.
fn binding(buffer: &wgpu::Buffer, r: Packed) -> wgpu::BufferBinding<'_> {
    wgpu::BufferBinding { buffer, offset: r.at, size: std::num::NonZeroU64::new(r.len) }
}

/// What an item binds besides its packed uniform.
enum Sampled {
    Strip { texture: wgpu::TextureView, sampler: wgpu::Sampler },
    Plate { layers: [wgpu::TextureView; 3], sampler: wgpu::Sampler },
}

/// One item with its ranges in the stage's [`Pack`], before the buffers
/// are made.
struct Item {
    pipeline: Arc<RibbonDraw>,
    sampled: Sampled,
    uniform: Packed,
    strip: Packed,
    count: u32,
}

/// What an item binds once the stage records: a strip's group, or a
/// plate's bindings, whose group takes the depth words recorded then.
enum Bound {
    Group(wgpu::BindGroup),
    Plate { layers: [wgpu::TextureView; 3], sampler: wgpu::Sampler, uniform: Packed },
}

/// One item ready to draw.
struct Ready {
    pipeline: Arc<RibbonDraw>,
    bound: Bound,
    strip: Packed,
    count: u32,
}

/// The plate's strip, textures and uniform. A layer's bitmap the game did
/// not register logs once and draws no plate.
fn plate_item(
    held: &mut Held,
    target: &ExternalAttachments,
    pack: &mut Pack,
    used: &mut Vec<Arc<SpriteBitmap>>,
    bitmaps: [u32; 3],
    placed: &Placed,
    viewport: [f32; 4],
) -> Option<Item> {
    let mut layers = Vec::with_capacity(3);
    for datum in bitmaps {
        let Some(bitmap) = crate::effect_bitmaps::get(datum, 0) else {
            logging::error_once!(target: "native_render", "weather plate: bitmap {datum:#x} was not registered by the game; the plate draws nothing");
            return None;
        };
        layers.push(held.texture(&target.queue, &bitmap));
        used.push(bitmap);
    }
    // Stages 0 to 2 wrap and filter linearly (the sheet scrolls).
    let sampler = held.sampler(&EffectMaterial { bitmap: 0, image: 0, blend: PLATE_BLEND, flags: 0, map_flags: 0 });
    let pipeline = held.pipeline((target.color_format, target.depth_format, PLATE_BLEND, PLATE_STRIDE, true))?;
    if !placed.finite {
        logging::error_once!(target: "native_render", "weather plate: a layer's coordinates or scroll are not finite; that axis draws at 0");
    }
    let uniform = ribbon_draw::plate_uniform(placed, viewport);
    let align = target.device.limits().min_uniform_buffer_offset_alignment;
    let layers: [wgpu::TextureView; 3] = layers.try_into().ok()?;
    Some(Item {
        pipeline,
        sampled: Sampled::Plate { layers, sampler },
        uniform: pack.uniform(bytemuck::cast_slice(&uniform), align),
        strip: pack.strip(&placed.vertices),
        count: 4,
    })
}

impl RibbonStage {
    fn encode_on(&self, target: &ExternalAttachments) -> ExternalEncoded {
        let viewport = texel_viewport(self.rect, target.size);
        let device = &target.device;
        let align = device.limits().min_uniform_buffer_offset_alignment;
        let slot = held_for(device);
        let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
        let mut items = Vec::new();
        let mut pack = Pack::default();
        let mut used: Vec<Arc<SpriteBitmap>> = Vec::new();
        let weather = crate::passes::drawn(crate::passes::Pass::Weather);
        for item in self.scene.views[self.index].effects.items().iter().filter(|i| late(i) == self.late && shown(i, weather)) {
            if let EffectItem::WeatherPlate(p) = item {
                let Some(placed) = weather_scene::placed(p, self.camera.near, self.camera.far) else { continue };
                items.extend(plate_item(&mut held, target, &mut pack, &mut used, p.bitmaps, &placed, viewport));
                continue;
            }
            let Some(Drawn { bytes, stride, material, depth_tested, flare }) = drawn(item, &self.camera) else { continue };
            match ribbon_draw::refused(material, stride, bytes.len()) {
                None => {}
                Some("too_few_vertices") => continue,
                Some("stride") => {
                    logging::error_once!(target: "native_render", "ribbons: {} vertex bytes at stride {stride}; the item draws nothing", bytes.len());
                    continue;
                }
                Some(cause) => {
                    logging::error_once!(
                        target: "native_render",
                        "ribbons: bitmap {:#x}, blend mode {}, flags {:#x}: {cause}; the item draws nothing",
                        material.bitmap,
                        material.blend,
                        material.flags
                    );
                    continue;
                }
            }
            let vertices = (bytes.len() / stride as usize) as u32;
            let Some(bitmap) = crate::effect_bitmaps::get(material.bitmap, material.image) else {
                logging::error_once!(
                    target: "native_render",
                    "ribbons: bitmap {:#x} image {} was not registered by the game; the item draws nothing",
                    material.bitmap,
                    material.image
                );
                continue;
            };
            let Some(pipeline) = held.pipeline((target.color_format, target.depth_format, material.blend, stride, depth_tested)) else {
                continue;
            };
            let texture = held.texture(&target.queue, &bitmap);
            let sampler = held.sampler(material);
            used.push(bitmap);
            items.push(Item {
                pipeline,
                sampled: Sampled::Strip { texture, sampler },
                uniform: pack.uniform(bytemuck::bytes_of(&ribbon_draw::draw_uniform(material, flare)), align),
                strip: pack.strip(&bytes[..]),
                count: vertices,
            });
        }
        held.textures.retain(|(b, _)| used.iter().any(|u| Arc::ptr_eq(u, b)));
        drop(held);
        let (Some(uniforms), Some(strips)) = pack.buffers(device) else {
            return nothing();
        };
        let view = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ribbon view"),
            contents: particle_set::view(&self.camera).as_bytes(),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let ready: Vec<Ready> = items
            .into_iter()
            .map(|item| {
                let bound = match item.sampled {
                    Sampled::Strip { texture, sampler } => {
                        Bound::Group(item.pipeline.bind(device, &view, binding(&uniforms, item.uniform), &texture, &sampler))
                    }
                    Sampled::Plate { layers, sampler } => Bound::Plate { layers, sampler, uniform: item.uniform },
                };
                Ready { pipeline: item.pipeline, bound, strip: item.strip, count: item.count }
            })
            .collect();
        let draws = ready.len();
        let plates = ready.iter().any(|r| matches!(r.bound, Bound::Plate { .. }));
        let (colour, depth) = (target.color.clone(), target.depth.clone());
        let stencil = target.depth_format.has_stencil_aspect();
        let device = device.clone();
        ExternalEncoded {
            ranges: draws,
            draws: draws + usize::from(plates),
            passes: 1 + usize::from(plates),
            commands: Box::new(move |encoder| {
                // A plate's fade reads the scene's depth as target 3: its
                // words, recorded before the pass that tests against it.
                let words = if plates {
                    let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
                    match held.words.record(&device, encoder, &depth) {
                        Ok(words) => Some(words),
                        Err(cause) => {
                            logging::error_once!(target: "native_render", "weather plate: scene depth words: {cause}; the plate draws nothing");
                            None
                        }
                    }
                } else {
                    None
                };
                let groups: Vec<Option<wgpu::BindGroup>> = ready
                    .iter()
                    .map(|r| match &r.bound {
                        Bound::Group(_) => None,
                        Bound::Plate { layers, sampler, uniform } => words.as_ref().map(|words| {
                            let draw = binding(&uniforms, *uniform);
                            r.pipeline.bind_plate(&device, &view, draw, [&layers[0], &layers[1], &layers[2]], sampler, words)
                        }),
                    })
                    .collect();
                fn kept<V>() -> wgpu::Operations<V> {
                    wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }
                }
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("ribbons"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &colour,
                        depth_slice: None,
                        resolve_target: None,
                        ops: kept(),
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth,
                        depth_ops: Some(kept()),
                        stencil_ops: stencil.then(kept::<u32>),
                    }),
                    timestamp_writes: gfx::timing::pass_stamps("ribbons").render(),
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                let [x, y, w, h] = viewport;
                pass.set_viewport(x, y, w, h, 0.0, 1.0);
                for (r, plate) in ready.iter().zip(&groups) {
                    let group = match (&r.bound, plate) {
                        (Bound::Group(g), _) => g,
                        (Bound::Plate { .. }, Some(g)) => g,
                        (Bound::Plate { .. }, None) => continue,
                    };
                    r.pipeline.draw(&mut pass, group, strips.slice(r.strip.at..r.strip.at + r.strip.len), r.count);
                }
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_scene::effect::{Billboard, EffectQuad, ParticleQuad, REGISTERS, Ribbon};
    use frame_scene::{SceneBuilder, SceneId, Stamp, ViewKey};

    struct Named;
    impl Stage for Named {
        fn name(&self) -> &'static str {
            "named"
        }
        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unimplemented!("test: record")
        }
    }

    fn op(slot: Slot, view: u8) -> FrameOp {
        FrameOp::Stage { slot: SlotAt { slot, view }, stage: Box::new(Named) }
    }

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 70f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        }
    }

    const MATERIAL: EffectMaterial = EffectMaterial { bitmap: 0xe000_0002, image: 0, blend: 0, flags: 0, map_flags: 0 };

    fn ribbon() -> EffectItem {
        EffectItem::Ribbon(Ribbon { effect: 1, vertices: vec![0; 24 * 4], stride: 24, material: MATERIAL })
    }

    /// Views 0 and 1 of one scene; view 0 has `items`.
    fn scene(items: Vec<EffectItem>) -> Arc<FrameScene> {
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        for view in [0, 1] {
            b.open_view(ViewKey { kind: ViewKind::Game, player: view, view }, camera()).unwrap();
            if view == 0 {
                for item in &items {
                    b.push_effect(item.clone()).unwrap();
                }
            }
        }
        b.seal(Stamp::default()).unwrap()
    }

    fn ops() -> Vec<FrameOp> {
        vec![
            op(Slot::Opaque, 0),
            op(Slot::AfterLights, 0),
            op(Slot::Transparents, 0),
            op(Slot::Opaque, 1),
            op(Slot::AfterLights, 1),
            op(Slot::Transparents, 1),
        ]
    }

    #[test]
    fn a_view_with_a_contrail_or_effect_quad_gets_one_stage_before_its_transparents() {
        let quad = EffectItem::Quad(EffectQuad { effect: 2, vertices: vec![0; 80], stride: 20, material: MATERIAL });
        let s = scene(vec![ribbon(), quad]);
        let cameras = Cameras::of(&s, None);
        let placed = stages(&s, &ops(), &cameras, false);
        let at: Vec<(usize, u8)> = placed.iter().map(|(i, v, _)| (*i, *v)).collect();
        assert_eq!(at, [(1, 0)], "view 1 has none");
        assert_eq!(count(&s, 0, false, &camera()), 2);
        assert_eq!(placed[0].2.rect, (0, 0, 640, 480));
        assert!(stages(&s, &ops(), &cameras, true).is_empty(), "no reflection, no flare-pass stage");
    }

    fn billboard(pass: BillboardPass) -> EffectItem {
        EffectItem::Billboard(Billboard {
            position: [8.0, 0.0, 0.0],
            extent: [1.0, 1.0],
            turn: [1.0, 0.0],
            colour: u32::MAX,
            depth_tested: false,
            pass,
            material: EffectMaterial { blend: 3, ..MATERIAL },
        })
    }

    #[test]
    fn light_volumes_draw_in_slot_9_and_reflections_with_the_flare_pass() {
        let s = scene(vec![billboard(BillboardPass::LightVolume), billboard(BillboardPass::Reflection { secondary: 0.5 })]);
        let cameras = Cameras::of(&s, None);
        let early: Vec<(usize, u8)> = stages(&s, &ops(), &cameras, false).iter().map(|(i, v, _)| (*i, *v)).collect();
        let late: Vec<(usize, u8)> = stages(&s, &ops(), &cameras, true).iter().map(|(i, v, _)| (*i, *v)).collect();
        assert_eq!(early, [(1, 0)]);
        assert_eq!(late, [(2, 0)], "after the view's post passes");
        assert_eq!((count(&s, 0, false, &camera()), count(&s, 0, true, &camera())), (1, 1));
        let item = &s.views[0].effects.items()[1];
        let d = drawn(item, &camera()).unwrap();
        assert_eq!((d.stride, d.bytes.len(), d.depth_tested, d.flare), (RIBBON_STRIDE, 96, false, Some(0.5)));
    }

    fn plate(extent: [f32; 2]) -> EffectItem {
        EffectItem::WeatherPlate(frame_scene::effect::WeatherPlate {
            element: 0,
            player: 0,
            window: [0, 0, 640, 480],
            bitmaps: [0xe600_0001, 0xe600_0002, 0xe600_0003],
            layer_scale: [1.0; 3],
            scroll: [[0.25, 0.5]; 3],
            extent,
            size: [1.0; 3],
            tint: [1.0; 3],
            fill: [0.0; 3],
            scale: 1.0,
            limit: 0.0,
        })
    }

    #[test]
    fn a_placed_weather_plate_is_a_draw_in_the_sealed_frame_and_a_refused_one_is_not() {
        let s = scene(vec![plate([1.0, 4.0])]);
        let cameras = Cameras::of(&s, None);
        let early: Vec<(usize, u8)> = stages(&s, &ops(), &cameras, false).iter().map(|(i, v, _)| (*i, *v)).collect();
        assert_eq!(early, [(1, 0)], "slot 9, after the view's last stage before the transparents");
        assert_eq!(count(&s, 0, false, &camera()), 1);
        assert_eq!(count(&s, 0, true, &camera()), 0, "not with the flare pass");
        let item = &s.views[0].effects.items()[0];
        assert!(draws(item, &camera()));
        let refused = scene(vec![plate([4.0, 1.0])]);
        assert!(stages(&refused, &ops(), &Cameras::of(&refused, None), false).is_empty());
    }

    /// `pass.weather` off leaves a plate out and every other item in
    /// (lab job 0063's Delta Halo step: the plate is the one item of the
    /// stage no other pass toggle reaches).
    #[test]
    fn the_weather_toggle_leaves_out_only_the_plates() {
        assert_eq!(crate::passes::Pass::Weather.toggle(), "pass.weather");
        let s = scene(vec![plate([1.0, 4.0])]);
        let item = &s.views[0].effects.items()[0];
        assert!(shown(item, true));
        assert!(!shown(item, false), "off: the plate is skipped");
        let other = scene(vec![ribbon(), billboard(BillboardPass::LightVolume)]);
        assert!(other.views[0].effects.items().iter().all(|i| shown(i, false)), "the other items still draw");
    }

    #[test]
    fn a_stage_packs_each_items_bytes_at_an_aligned_range_of_its_own() {
        let mut pack = Pack::default();
        let a = pack.uniform(&[1; 40], 256);
        let b = pack.uniform(&[2; 52], 256);
        let s = pack.strip(&[3; 6]);
        let t = pack.strip(&[4; 48]);
        assert_eq!((a, b), (Packed { at: 0, len: 40 }, Packed { at: 256, len: 52 }));
        assert_eq!((s, t), (Packed { at: 0, len: 6 }, Packed { at: 8, len: 48 }), "a strip starts on a vertex buffer offset");
        let bytes = |v: &[u8], r: Packed| v[r.at as usize..(r.at + r.len) as usize].to_vec();
        assert_eq!(bytes(&pack.uniforms, a), [1; 40]);
        assert_eq!(bytes(&pack.uniforms, b), [2; 52]);
        assert_eq!(bytes(&pack.strips, s), [3; 6]);
        assert_eq!(bytes(&pack.strips, t), [4; 48]);
    }

    #[test]
    fn particles_alone_and_empty_views_get_no_stage() {
        let particle = EffectItem::Particle(ParticleQuad { system: 1, particle: 0, registers: [None; REGISTERS] });
        let s = scene(vec![particle]);
        let cameras = Cameras::of(&s, None);
        assert!(stages(&s, &ops(), &cameras, false).is_empty());
        let menu = vec![op(Slot::Outside, 0), op(Slot::Overlay, 0)];
        let s = scene(vec![ribbon()]);
        assert!(stages(&s, &menu, &Cameras::of(&s, None), false).is_empty(), "no game view stage to follow");
    }
}
