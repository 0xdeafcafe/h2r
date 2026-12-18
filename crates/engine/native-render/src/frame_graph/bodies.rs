//! Live geometry and Forge monitors in the frame graph (docs/game/
//! forge-monitor-appearance.md, ML4). The game publishes a [`Set`]
//! ([`crate::bodies::publish`]); each game view of the frame gets one
//! stage after its last stage, with the markers' place
//! (after the transparents and the post passes, before the overlay). The
//! stage skins each body's model at its pose and draws it on the scene's
//! colour and depth with the view's view-projection, against the guest's
//! W-buffer (`model_gpu`, the D24 rule), inside the view's viewport.

use std::sync::{Arc, Mutex};

use frame_scene::RenderCamera;
use frame_types::{Slot, SlotAt};
use gfx::external::{ExternalAttachments, ExternalEncoded};

use super::{Cameras, guest_rect, last_stages, nothing, texel_viewport};
use crate::bodies::{self, BodyModel, Set};
use crate::gpu::{DepthRule, PassViewport};
use crate::instances::ObjectInput;
use crate::model::NodeMatrix;
use crate::model_gpu::GpuModels;
use crate::program::ViewInputs;
use crate::stage::{FrameOp, Stage, StageWork};

mod sections;
pub(crate) use sections::{release_sections, section_stats};

/// One device's uploaded models, kept across frames. The published
/// `BodyModel`s are held here as long as the device is, so a pointer match
/// is never a different model.
pub(crate) struct Uploaded {
    device: wgpu::Device,
    pub(crate) gpu: GpuModels,
    models: Vec<(Arc<BodyModel>, u32)>,
    /// The live instances' change count the models were uploaded for.
    rev: u64,
    /// The change count of the light a vertex each model was last given
    /// (`bodies::ModelLight::rev`), by GPU index.
    lights: Vec<(u32, u64)>,
    residency: sections::Residency,
    sections: Arc<Vec<Placed>>,
    refused: Option<u64>,
}

/// Terrain keeps its slot when an ordinary group appears or disappears.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stream { Monitor, Instances(usize), Terrain }

static DEVICES: Mutex<Vec<(Stream, Arc<Mutex<Uploaded>>)>> = Mutex::new(Vec::new());

fn uploaded_for(device: &wgpu::Device, queue: &wgpu::Queue, group: Stream) -> Arc<Mutex<Uploaded>> {
    let mut all = DEVICES.lock().unwrap_or_else(|e| e.into_inner());
    for (key, slot) in all.iter() {
        if *key == group && slot.lock().unwrap_or_else(|e| e.into_inner()).device == *device {
            return Arc::clone(slot);
        }
    }
    let made = Arc::new(Mutex::new(Uploaded {
        device: device.clone(),
        gpu: GpuModels::new(device, queue),
        models: Vec::new(),
        rev: 0,
        lights: Vec::new(),
        residency: Default::default(),
        sections: Default::default(),
        refused: None,
    }));
    all.push((group, Arc::clone(&made)));
    made
}

impl Uploaded {
    /// The GPU index of `model`, uploading it the first time.
    fn index_of(&mut self, queue: &wgpu::Queue, model: &Arc<BodyModel>) -> u32 {
        if let Some((_, index)) = self.models.iter().find(|(m, _)| Arc::ptr_eq(m, model)) {
            return *index;
        }
        let bases = &model.bases;
        let index = self.gpu.add_layered_model(&self.device, queue, model.model.clone(), &model.terrain_layers, &model.details, &mut |material| {
            bases.iter().find(|(m, _)| *m == material).map(|(_, image)| image.clone())
        });
        if !model.parts.is_empty() {
            self.gpu.set_part_boxes(index, model.parts.clone());
        }
        self.models.push((Arc::clone(model), index));
        index
    }

    /// Gives GPU model `index` the light a vertex `light`, unless it holds
    /// that change of it already.
    fn light(&mut self, index: u32, light: &bodies::ModelLight, formation: &bodies::Formation) {
        if self.lights.iter().any(|&(i, rev)| i == index && rev == light.rev) {
            return;
        }
        if self.gpu.set_vertex_light(&self.device, index, &formation.tagged(light)) {
            self.lights.retain(|&(i, _)| i != index);
            self.lights.push((index, light.rev));
        }
    }
}

/// The body stage of each game view, by the index of the op it follows,
/// from the set the game last published. Empty when there is none.
pub(crate) fn plan(ops: &[FrameOp], cameras: &Cameras) -> Vec<(usize, SlotAt, Box<dyn Stage>)> {
    let mut out = Vec::new();
    // Glazing sees the finished opaque world, including moving actors.
    // Keep the exact model and light stream that the opaque batch uses.
    for (index, group) in bodies::published_instances().into_iter().enumerate() {
        if group.glazing.is_none() { continue; }
        for (i, view, slot) in super::effects_anchors(ops, super::sky_stage::before_transparents) {
            let Some(camera) = cameras.get(view) else { continue };
            let Some(rect) = guest_rect(&camera) else { continue };
            let stage = BodyStage { source: Source::Glazing(index, Arc::clone(&group)), camera, rect };
            out.push((i, SlotAt { slot, view }, Box::new(stage) as Box<dyn Stage>));
        }
    }
    let Some(set) = bodies::published() else { return out };
    for (i, view) in last_stages(ops, Slot::in_game_view) {
        let Some(camera) = cameras.get(view) else { continue };
        let Some(rect) = guest_rect(&camera) else { continue };
        let stage = BodyStage { source: Source::Monitor(Arc::clone(&set)), camera, rect };
        out.push((i, SlotAt { slot: Slot::AfterPost, view }, Box::new(stage) as Box<dyn Stage>));
    }
    out
}

enum Source {
    Monitor(Arc<Set>),
    Glazing(usize, Arc<bodies::InstanceGroup>),
    Probe(usize, Arc<bodies::InstanceGroup>),
}

/// Replay the opaque portion into the whole cube face. The source group
/// and index are those used by the world pass, so uploads stay shared.
pub(super) fn probe_group(index: usize, group: &Arc<bodies::InstanceGroup>, camera: RenderCamera) -> impl Stage {
    BodyStage {
        source: Source::Probe(index, Arc::clone(group)),
        camera,
        rect: (0, 0, super::GUEST.0, super::GUEST.1),
    }
}

struct BodyStage {
    source: Source,
    camera: RenderCamera,
    rect: (u32, u32, u32, u32),
}

impl Stage for BodyStage {
    fn name(&self) -> &'static str {
        match self.source {
            Source::Monitor(_) => "bodies",
            Source::Glazing(..) => "live glazing",
            Source::Probe(..) => "live terrain and structures",
        }
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        StageWork::Encoded(self.encode_on(t).unwrap_or_else(|_| nothing()))
    }

    fn record_mirrored(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        self.record(t, view)
    }
}

/// One body ready to draw: its GPU model, its nodes at the pose.
#[derive(Clone)]
struct Placed {
    model: u32,
    nodes: Vec<NodeMatrix>,
    sphere: ([f32; 3], f32),
    highlight: [u8; 4],
    visible: Option<bodies::SectionVisibility>,
}

impl BodyStage {
    fn encode_on(&self, target: &ExternalAttachments) -> Result<ExternalEncoded, &'static str> {
        let [x, y, width, height] = texel_viewport(self.rect, target.size);
        let viewport = PassViewport { x, y, width, height };
        let batch = match &self.source {
            Source::Monitor(set) => Batch::new(target, set, None)?,
            Source::Probe(index, group) => Batch::new(target, &group.set, Some((*index, group)))?,
            Source::Glazing(index, group) => {
                let mut batch = Batch::new(target, &group.set, Some((*index, group)))?;
                batch.glazing = true;
                batch
            }
        };
        let ranges = batch.placed.len();
        let camera = self.camera;
        let probe = matches!(self.source, Source::Probe(..));
        let (device, queue) = (target.device.clone(), target.queue.clone());
        let arena = target.uploads.clone();
        let (colour, depth) = (target.color.clone(), target.depth.clone());
        let (colour_format, depth_format) = (target.color_format, target.depth_format);
        Ok(ExternalEncoded {
            ranges,
            draws: ranges,
            passes: 1,
            commands: Box::new(move |encoder| {
                let mut held = batch.prepare_view(&device, &queue, &arena, encoder, &camera, probe);
                held.gpu.encode(
                    &device,
                    encoder,
                    &colour,
                    colour_format,
                    &depth,
                    depth_format,
                    viewport,
                );
            }),
        })
    }
}

/// Live groups share the upload of their world pass and their glazing.
/// Hold each group's draw list until the pass consumes it.
pub(crate) struct Batch {
    slot: Arc<Mutex<Uploaded>>,
    placed: Arc<Vec<Placed>>,
    pane: Option<u16>,
    glazing: bool,
}

impl Batch {
    pub(crate) fn len(&self) -> usize { self.placed.len() }

    pub(crate) fn new(target: &ExternalAttachments, set: &Set, instances: Option<(usize, &bodies::InstanceGroup)>) -> Result<Self, &'static str> {
        let stream = match instances {
            Some((_, group)) if !group.sections.is_empty() => Stream::Terrain,
            Some((index, _)) => Stream::Instances(index),
            None => Stream::Monitor,
        };
        let slot = uploaded_for(&target.device, &target.queue, stream);
        let mut placed = Vec::new();
        {
            let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, group)) = &instances {
                if stream == Stream::Terrain {
                    if !held.place_sections(&target.queue, group) {
                        if held.sections.is_empty() {
                            return Err("terrain section upload refused");
                        }
                        return Ok(Self { slot: Arc::clone(&slot), placed: Arc::clone(&held.sections), pane: None, glazing: false });
                    }
                } else if held.rev != group.rev {
                    // The instances changed: this device's old models go,
                    // so edits do not pile up in the GPU's memory.
                    held.gpu = GpuModels::new(&target.device, &target.queue);
                    held.models.clear();
                    held.lights.clear();
                    held.rev = group.rev;
                }
                held.gpu.lighting = group.lighting;
                held.gpu.terrain_frequency = group.terrain_frequency;
                held.gpu.built = group.built;
                held.gpu.lamp = group.lamp;
                held.gpu.fixtures = Arc::clone(&group.fixtures);
                held.gpu.formation = [group.formation.front, group.formation.strength, group.formation.reveal, group.formation.shape];
                held.gpu.depth_offset = group.depth_offset;
                // A model's light moves without its mesh: only the light's
                // buffer is made again.
                for light in &group.lights {
                    if let Some(model) = set.models.get(light.model) {
                        let index = if stream == Stream::Terrain {
                            held.sections[light.model].model
                        } else {
                            held.index_of(&target.queue, model)
                        };
                        held.light(index, light, &group.formation);
                    }
                }
                if stream == Stream::Terrain {
                    return Ok(Self { slot: Arc::clone(&slot), placed: Arc::clone(&held.sections), pane: None, glazing: false });
                }
            }
            for body in &set.bodies {
                let Some(model) = set.models.get(body.model) else {
                    continue;
                };
                let Some(nodes) = bodies::nodes(&model.model, body) else {
                    continue;
                };
                placed.push(Placed {
                    model: held.index_of(&target.queue, model),
                    nodes,
                    sphere: body.sphere,
                    highlight: body.highlight,
                    visible: None,
                });
            }
        }
        if placed.is_empty() {
            return Err("body stage has no body it can place");
        }
        Ok(Self { slot, placed: Arc::new(placed), pane: instances.and_then(|(_, g)| g.glazing), glazing: false })
    }

    pub(crate) fn prepare(&self, device: &wgpu::Device, queue: &wgpu::Queue,
        arena: &gfx::ring::SubmissionUploads, encoder: &mut wgpu::CommandEncoder,
        camera: &RenderCamera) -> std::sync::MutexGuard<'_, Uploaded> {
        self.prepare_view(device, queue, arena, encoder, camera, false)
    }

    fn prepare_view(&self, device: &wgpu::Device, queue: &wgpu::Queue,
        arena: &gfx::ring::SubmissionUploads, encoder: &mut wgpu::CommandEncoder,
        camera: &RenderCamera, probe: bool) -> std::sync::MutexGuard<'_, Uploaded> {
        let mut held = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        let terrain = !held.models.is_empty() && held.gpu.terrain_frequency.is_some();
        let frustum = terrain.then(|| {
            let lens = if probe { *camera } else { crate::immersive::cull_camera_for(*camera) };
            crate::cull::Frustum::from_view_projection(&lens.view_projection())
        });
        let objects: Vec<_> = self.placed.iter().filter(|p| {
            p.visible.as_ref().zip(frustum.as_ref()).is_none_or(|(visible, f)| visible(f, p.nodes[0].position))
        }).map(|p| ObjectInput {
            model: p.model, nodes: &p.nodes, sphere: p.sphere, highlight: p.highlight,
        }).collect();
        let mut uploads = gfx::ring::EncoderUploads { arena, device, queue, encoder };
        held.gpu.glazing = self.glazing;
        held.gpu.pane = self.pane;
        let residency = held.residency;
        let published = held.models.len();
        let frame = held.gpu.prepare(device, &mut uploads, camera, DepthRule::D24, &objects);
        // A face must not overwrite the visible count of the player's view.
        if terrain && !probe {
            residency.report(published, frame);
        }
        held
    }
}
