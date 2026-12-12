//! Ambient Occlusion: Contact in the frame graph (docs/graphics/
//! graphics-options.md, "Ambient Occlusion"). Each game view with an
//! object in it gets one stage after its base layers: the last stage of
//! layers 3 to 5 in its opaque slot that precedes its first stage of layer
//! 7 or above ([`Stage::layer`]). The additive layers 7 and 8 and the
//! dynamic lights draw after it, so the shade never darkens them. The
//! stage is [`crate::contact_ao`]; its GPU time is the stage's own entry
//! in `render.frame`.

use std::sync::{Arc, Mutex};

use frame_scene::FrameScene;
use frame_types::{Slot, SlotAt};
use gfx::external::{ExternalAttachments, ExternalEncoded};

use super::{Cameras, guest_rect, nothing, texel_viewport};
use crate::contact_ao::{ContactAo, ContactView, PASSES, Pipes};
use crate::program::ViewInputs;
use crate::stage::{FrameOp, Stage, StageWork};

/// The stage's name, which `render.frame` reports its GPU time under.
pub const NAME: &str = "contact occlusion";

/// For each game view, the index of the op its occlusion follows and the
/// view: the last stage of layers 3 to 5 in its opaque slot before its
/// first stage of layer 7 or above. A view with no such stage has none.
pub(crate) fn anchors(ops: &[FrameOp]) -> Vec<(usize, u8)> {
    // View, the anchor so far, whether a layer from 7 up has been met.
    let mut views: Vec<(u8, Option<usize>, bool)> = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let FrameOp::Stage { slot, stage } = op else { continue };
        if slot.slot != Slot::Opaque {
            continue;
        }
        let Some(layer) = stage.layer() else { continue };
        let at = match views.iter().position(|(v, _, _)| *v == slot.view) {
            Some(at) => at,
            None => {
                views.push((slot.view, None, false));
                views.len() - 1
            }
        };
        let (_, anchor, closed) = &mut views[at];
        if *closed {
            continue;
        }
        match layer {
            3..=5 => *anchor = Some(i),
            7.. => *closed = true,
            _ => {}
        }
    }
    views.into_iter().filter_map(|(view, anchor, _)| anchor.map(|i| (i, view))).collect()
}

/// The occlusion stage of each game view that has a base layer and an
/// object, by the index of the op it follows, darkening at `strength`
/// (`glamour::contact_strength`).
pub(crate) fn plan(
    ops: &[FrameOp],
    cameras: &Cameras,
    scene: &Arc<FrameScene>,
    pipes: Option<&Arc<Pipes>>,
    strength: f32,
) -> Vec<(usize, SlotAt, Box<dyn Stage>)> {
    let mut out: Vec<(usize, SlotAt, Box<dyn Stage>)> = Vec::new();
    for (index, view) in anchors(ops) {
        let Some(v) = scene.views.iter().find(|v| v.key.kind == frame_scene::ViewKind::Game && v.key.view == view) else {
            continue;
        };
        let Some(camera) = cameras.get(view) else { continue };
        let Some(rect) = guest_rect(&camera) else { continue };
        let contact = ContactView { strength, ..ContactView::new(&camera, scene.instances_of(v).iter().map(|i| i.sphere)) };
        if contact.spheres.is_empty() {
            continue;
        }
        out.push((
            index,
            SlotAt { slot: Slot::Opaque, view },
            Box::new(ContactStage { view: contact, rect, pipes: pipes.cloned() }),
        ));
    }
    out
}

/// Each device's pipelines and half target, kept across frames.
static SHARED: Mutex<Vec<(wgpu::Device, Arc<Mutex<ContactAo>>)>> = Mutex::new(Vec::new());

fn shared_for(device: &wgpu::Device) -> Arc<Mutex<ContactAo>> {
    let mut all = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, ao)) = all.iter().find(|(d, _)| d == device) {
        return Arc::clone(ao);
    }
    let made = Arc::new(Mutex::new(ContactAo::default()));
    all.push((device.clone(), Arc::clone(&made)));
    made
}

/// Both passes use the frame graph's colour format. The pair is pinned
/// across both stereo eyes and their scope walks.
pub(super) fn frame_override(device: &wgpu::Device) -> Option<Arc<Pipes>> {
    let ao = shared_for(device);
    let mut ao = ao.lock().unwrap_or_else(|e| e.into_inner());
    ao.frame_override(device, super::targets::COLOUR_FORMAT)
}

/// One view's occlusion.
struct ContactStage {
    view: ContactView,
    /// The view's rectangle in the game's pixels.
    rect: (u32, u32, u32, u32),
    pipes: Option<Arc<Pipes>>,
}

impl Stage for ContactStage {
    fn name(&self) -> &'static str {
        NAME
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let rect = texel_viewport(self.rect, t.size);
        let ao = shared_for(&t.device);
        let mut ao = ao.lock().unwrap_or_else(|e| e.into_inner());
        let Some(commands) = ao.encode_with(
            &t.device,
            &t.queue,
            &t.uploads,
            &t.color,
            t.color_format,
            &t.depth,
            t.size,
            rect,
            &self.view,
            self.pipes.as_deref(),
        ) else {
            return StageWork::Encoded(nothing());
        };
        StageWork::Encoded(ExternalEncoded { ranges: 0, draws: PASSES, passes: PASSES, commands })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Layered(Option<u8>);
    impl Stage for Layered {
        fn name(&self) -> &'static str {
            "layered"
        }
        fn layer(&self) -> Option<u8> {
            self.0
        }
        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unimplemented!("test: record")
        }
    }

    fn stage(slot: Slot, view: u8, layer: Option<u8>) -> FrameOp {
        FrameOp::Stage { slot: SlotAt { slot, view }, stage: Box::new(Layered(layer)) }
    }

    #[test]
    fn the_occlusion_follows_the_last_base_layer_before_the_first_additive_one() {
        let ops = vec![
            stage(Slot::Opaque, 0, Some(1)),
            stage(Slot::Opaque, 0, Some(3)),
            stage(Slot::Opaque, 0, Some(3)),
            stage(Slot::Opaque, 0, None),
            stage(Slot::Opaque, 0, Some(5)),
            stage(Slot::Opaque, 0, Some(8)),
            stage(Slot::Opaque, 0, Some(5)),
            stage(Slot::Opaque, 0, Some(7)),
            stage(Slot::Opaque, 1, Some(3)),
            stage(Slot::AfterLights, 1, Some(5)),
            stage(Slot::Opaque, 2, Some(1)),
            stage(Slot::Opaque, 3, Some(7)),
        ];
        assert_eq!(anchors(&ops), [(4, 0), (8, 1)], "layer 8 closes view 0; views with no layer 3 to 5 have none");
        assert!(anchors(&[]).is_empty());
    }

    /// An invented base layer: a flat grey over the frame and the depth of
    /// the box on its plane (`contact_ao::tests`), as layer 3.
    struct Base {
        grey: f32,
        depth: Arc<Vec<f32>>,
    }

    /// An invented additive layer: a flat `grey` added to the frame, as
    /// layer 8.
    struct Additive {
        grey: f32,
    }

    const FULLSCREEN: &str = "@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {\n\
        let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));\n\
        return vec4f(p * 2.0 - 1.0, 0.0, 1.0);\n}\n";

    impl Stage for Base {
        fn name(&self) -> &'static str {
            "base"
        }
        fn layer(&self) -> Option<u8> {
            Some(3)
        }
        fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            use wgpu::util::DeviceExt;
            let (device, colour, depth) = (t.device.clone(), t.color.clone(), t.depth.clone());
            let source = format!(
                "struct Out {{ @location(0) c: vec4f, @builtin(frag_depth) d: f32 }}\n\
                 @group(0) @binding(0) var<storage, read> values: array<f32>;\n{FULLSCREEN}\
                 @fragment fn fs(@builtin(position) p: vec4f) -> Out {{\n\
                   return Out(vec4f({g:?}, {g:?}, {g:?}, 1.0), values[u32(p.y) * 640u + u32(p.x)]);\n}}",
                g = self.grey
            );
            let values = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("base depth"),
                contents: bytemuck::cast_slice(&self.depth[..]),
                usage: wgpu::BufferUsages::STORAGE,
            });
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("base"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("base"),
                layout: None,
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(t.color_format.into())],
                }),
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: t.depth_format,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("base"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: values.as_entire_binding() }],
            });
            StageWork::Encoded(ExternalEncoded {
                ranges: 0,
                draws: 1,
                passes: 1,
                commands: Box::new(move |encoder| {
                    let _keep = &values;
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("base"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &colour,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &depth,
                            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                            stencil_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                        }),
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_pipeline(&pipeline);
                    pass.set_bind_group(0, &group, &[]);
                    pass.draw(0..3, 0..1);
                }),
            })
        }
    }

    impl Stage for Additive {
        fn name(&self) -> &'static str {
            "additive"
        }
        fn layer(&self) -> Option<u8> {
            Some(8)
        }
        fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            let (device, colour) = (t.device.clone(), t.color.clone());
            let source = format!(
                "{FULLSCREEN}@fragment fn fs() -> @location(0) vec4f {{ return vec4f({g:?}, {g:?}, {g:?}, 0.0); }}",
                g = self.grey
            );
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("additive"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let add = wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            };
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("additive"),
                layout: None,
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: t.color_format,
                        blend: Some(wgpu::BlendState { color: add, alpha: add }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
            StageWork::Encoded(ExternalEncoded {
                ranges: 0,
                draws: 1,
                passes: 1,
                commands: Box::new(move |encoder| {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("additive"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &colour,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_pipeline(&pipeline);
                    pass.draw(0..3, 0..1);
                }),
            })
        }
    }

    /// One frame: the box on its plane as the base layer, the additive
    /// layer after it, and the box's sphere as the one object.
    fn frame(grey: f32, additive: f32) -> crate::stage::Frame {
        use crate::contact_ao::tests::{SPHERE, camera, depth_values};
        use frame_scene::{InstanceInput, InstanceKey, NodeMatrix, SceneBuilder, SceneId, Stamp, ViewKey, ViewKind};
        let c = camera();
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, c).unwrap();
        b.push_instance(InstanceInput {
            key: InstanceKey(1),
            definition: 1,
            model: 1,
            nodes: &[NodeMatrix::IDENTITY],
            sphere: SPHERE,
            lighting: None,
            defaults: None,
        })
        .unwrap();
        let scene = b.seal(Stamp::default()).expect("a scene");
        let at = SlotAt { slot: Slot::Opaque, view: 0 };
        crate::stage::Frame {
            scene,
            ops: vec![
                FrameOp::Stage { slot: at, stage: Box::new(Base { grey, depth: Arc::new(depth_values(&c)) }) },
                FrameOp::Stage { slot: at, stage: Box::new(Additive { grey: additive }) },
            ],
            present: gfx::present_camera::Present::Guest { image: None, reference: false },
            readback: None,
            observe: None,
            projection_factor: None,
            particles: None,
        }
    }

    /// Contact darkens the base layers' light at the box's foot and leaves
    /// a bare corner of the level alone; the additive layer drawn after it
    /// is unchanged. With Retail's row nothing is drawn.
    #[test]
    fn contact_darkens_the_foot_leaves_a_bare_corner_and_spares_the_additive_layer() {
        use crate::contact_ao::tests::{SIZE, camera};
        use crate::options::{AmbientOcclusion, RenderOptions};
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("no wgpu adapter; skipping");
            return;
        };
        let mut renderer = crate::renderer::Renderer::new(ctx, SIZE);
        let on = RenderOptions { ambient_occlusion: AmbientOcclusion::Contact, ..Default::default() };
        let off = RenderOptions::default();

        let c = camera();
        let pixel = |p: [f32; 3]| {
            let clip = frame_scene::transform(&c.view_projection(), [p[0], p[1], p[2], 1.0]);
            let x = ((clip[0] / clip[3] + 1.0) * 0.5 * SIZE.0 as f32) as usize;
            let y = ((1.0 - clip[1] / clip[3]) * 0.5 * SIZE.1 as f32) as usize;
            (y * SIZE.0 as usize + x) * 4
        };
        // A point of the plane a little in front of the box, and one in a
        // far corner of the level, beyond the box's reach.
        let (foot, corner) = (pixel([-0.6, 0.0, 0.0]), pixel([2.0, 1.5, 0.0]));

        let lit_off = renderer.capture_frame_with(&mut frame(0.5, 0.2), SIZE, off);
        let lit_on = renderer.capture_frame_with(&mut frame(0.5, 0.2), SIZE, on);
        assert_eq!(lit_off.report.stages + 1, lit_on.report.stages, "Contact adds its stage; Retail has none");
        assert_eq!(lit_off.scene_hash, lit_on.scene_hash, "the scene does not know the row");
        assert_eq!(lit_off.rgba[corner..corner + 4], lit_on.rgba[corner..corner + 4], "a bare corner is untouched");
        assert!(
            lit_on.rgba[foot] + 12 < lit_off.rgba[foot],
            "the foot darkens: {} against {}",
            lit_on.rgba[foot],
            lit_off.rgba[foot]
        );

        // With a black base only the additive layer lights the frame: it is
        // the same with the row on and off, the foot included, so the layer
        // was not darkened.
        let dark_off = renderer.capture_frame_with(&mut frame(0.0, 0.2), SIZE, off);
        let dark_on = renderer.capture_frame_with(&mut frame(0.0, 0.2), SIZE, on);
        assert_eq!(dark_on.rgba, dark_off.rgba, "an additive layer drawn after the occlusion is not darkened");
        assert!(dark_on.rgba[foot] >= 50, "the additive layer is there at the foot: {}", dark_on.rgba[foot]);
    }

    /// An invented overlay draw: `colour` alpha-blended over the frame, in
    /// `scissor` when given. The guest's fade (`0x00040890`) and its
    /// letterbox bars are such draws of the overlay slot.
    struct Wash {
        colour: [f32; 4],
        scissor: Option<(u32, u32, u32, u32)>,
    }

    impl Stage for Wash {
        fn name(&self) -> &'static str {
            "wash"
        }
        fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            let (device, colour) = (t.device.clone(), t.color.clone());
            let [r, g, b, a] = self.colour;
            let source = format!(
                "{FULLSCREEN}@fragment fn fs() -> @location(0) vec4f {{ return vec4f({r:?}, {g:?}, {b:?}, {a:?}); }}"
            );
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("wash"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("wash"),
                layout: None,
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: t.color_format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
            let scissor = self.scissor;
            StageWork::Encoded(ExternalEncoded {
                ranges: 0,
                draws: 1,
                passes: 1,
                commands: Box::new(move |encoder| {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("wash"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &colour,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    if let Some((x, y, w, h)) = scissor {
                        pass.set_scissor_rect(x, y, w, h);
                    }
                    pass.set_pipeline(&pipeline);
                    pass.draw(0..3, 0..1);
                }),
            })
        }
    }

    /// The frame of [`frame`] with the overlay's fade and its two letterbox
    /// bars (the top and bottom 60 rows of 480) after it.
    fn frame_with_fade(grey: f32, fade: [f32; 4]) -> crate::stage::Frame {
        let mut f = frame(grey, 0.0);
        let at = SlotAt { slot: Slot::Overlay, view: 0 };
        let bar = |y: u32| FrameOp::Stage {
            slot: at,
            stage: Box::new(Wash { colour: [0.0, 0.0, 0.0, 1.0], scissor: Some((0, y, 640, 60)) }),
        };
        f.ops.push(FrameOp::Stage { slot: at, stage: Box::new(Wash { colour: fade, scissor: None }) });
        f.ops.push(bar(0));
        f.ops.push(bar(420));
        f
    }

    /// Graphics settings change quality, never what a scene shows
    /// (docs/engine/sim-bridge/sim-render-split.md): the overlay's fade, its
    /// letterbox bars and the scene's exposure come out the same at Retail
    /// and with every row at its richest. Only the box's foot (Contact)
    /// may differ, and only darker.
    #[test]
    fn the_fade_the_bars_and_the_exposure_are_the_same_under_every_row() {
        use crate::contact_ao::tests::{SIZE, camera};
        use crate::lighting::Lighting;
        use crate::options::{AmbientOcclusion, AntiAliasing, Reflections, RenderOptions, Shadows, TextureFiltering};
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("no wgpu adapter; skipping");
            return;
        };
        let mut renderer = crate::renderer::Renderer::new(ctx, SIZE);
        let retail = RenderOptions::default();
        let max = RenderOptions {
            lighting: Lighting::Dynamic,
            shadows: Shadows::Ultra,
            reflections: Reflections::Full,
            anti_aliasing: AntiAliasing::Edge,
            texture_filtering: TextureFiltering::X16,
            ambient_occlusion: AmbientOcclusion::Contact,
            glamour: crate::options::Glamour::Off,
            clouds: crate::options::Clouds::Off,
            sun_glare: crate::options::SunGlare::Off,
            lightmap_filtering: crate::options::LightmapFiltering::Retail,
            lightmaps: crate::options::Lightmaps::Retail,
            sharpen: crate::options::Sharpen::Off,
        };
        let c = camera();
        let pixel = |p: [f32; 3]| {
            let clip = frame_scene::transform(&c.view_projection(), [p[0], p[1], p[2], 1.0]);
            let x = ((clip[0] / clip[3] + 1.0) * 0.5 * SIZE.0 as f32) as usize;
            let y = ((1.0 - clip[1] / clip[3]) * 0.5 * SIZE.1 as f32) as usize;
            (y * SIZE.0 as usize + x) * 4
        };
        let (foot, corner) = (pixel([-0.6, 0.0, 0.0]), pixel([2.0, 1.5, 0.0]));
        let fade = [1.0, 1.0, 1.0, 0.7];
        let a = renderer.capture_frame_with(&mut frame_with_fade(0.5, fade), SIZE, retail);
        let b = renderer.capture_frame_with(&mut frame_with_fade(0.5, fade), SIZE, max);
        assert_eq!(a.scene_hash, b.scene_hash, "the scene does not know the rows");
        // The fade: a bare corner of the level is the base washed by the
        // fade's alpha, the same under both and well above the bare base.
        assert_eq!(a.rgba[corner..corner + 4], b.rgba[corner..corner + 4], "the fade at a bare corner");
        assert!(a.rgba[corner] > 200, "the fade is drawn: {}", a.rgba[corner]);
        // The viewport: the bars are whole, black and as tall as the guest's.
        let row = |img: &crate::frame_graph::CapturedFrame, y: usize| {
            img.rgba[y * SIZE.0 as usize * 4..(y + 1) * SIZE.0 as usize * 4].to_vec()
        };
        for y in [0usize, 30, 59, 420, 450, 479] {
            assert_eq!(row(&a, y), row(&b, y), "bar row {y}");
            assert!(row(&b, y).chunks(4).all(|p| p[..3] == [0, 0, 0]), "bar row {y} is black");
        }
        // The exposure: the fade's wash is no weaker at the foot, where
        // Contact only darkens the base.
        assert!(b.rgba[foot] <= a.rgba[foot], "the foot never brightens: {} against {}", b.rgba[foot], a.rgba[foot]);
    }
}
