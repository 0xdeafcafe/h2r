//! GPU particle systems in the frame graph (docs/engine/native-render/objects/native-particles.md,
//! "The frame graph's particle stage"). The sealed frame carries a [`Set`].
//! Each game view of the frame gets
//! one stage in slot 9 (the transparents and effects): at the effects'
//! place in its sorted list (`super::EffectsPlace`, after every entry of a
//! class below the effects'), or, for a view whose list has none, after
//! its last stage before the sorted transparents `0x0001e370` (the last of
//! its slots up to `AfterLights`, which spans slots 5 to 9). The
//! stage mirrors each system's births (`GpuParticles::mirror`) and draws
//! it with `ParticleDraw::w_buffered` on the scene's colour and depth,
//! with the view's camera, inside its viewport, sampling the system's
//! bitmap tag image. A system it cannot make is a gap, logged once by its
//! bitmap tag and cause; every outcome is counted ([`stats`],
//! `render.stats`' `effects.particles`).

use std::sync::{Arc, Mutex, Weak};

use frame_scene::RenderCamera;
use frame_types::{Slot, SlotAt};
use gfx::external::{ExternalAttachments, ExternalEncoded};
use wgpu::util::DeviceExt;

use crate::particle_compute::{Blend, DrawBinding, GpuParticles, ParticleCompute, ParticleDraw, Refused, soft_blend};
use crate::particle_set::{self, Set, SpriteBitmap};
use crate::particle_light::{self, Light, Smoke};
use crate::particle_system::{MAX_CAPACITY, args, early_depth};
use crate::snapshot_gpu::{ColourCopies, ColourCopy, can_copy};
use crate::program::ViewInputs;
use crate::stage::{Frame, FrameOp, Stage, StageWork};

use super::{Cameras, GUEST, effects_anchors, guest_rect, nothing, texel_viewport};


/// One device's kernels, pipelines and sprite textures, kept across
/// frames. A bitmap is held here while the set names it, so a pointer
/// match is never a different bitmap.
struct Held {
    device: wgpu::Device,
    compute: Arc<ParticleCompute>,
    sampler: wgpu::Sampler,
    /// By colour, depth, blend, lit and soft ([`ParticleDraw::w_buffered_soft`]).
    draws: Vec<(wgpu::TextureFormat, wgpu::TextureFormat, Blend, bool, bool, Arc<ParticleDraw>)>,
    sprites: Vec<(Arc<SpriteBitmap>, wgpu::TextureView)>,
    /// The frame copies a distortion system reads (engine texture 23): the
    /// colour as it was before the stage's pass.
    copies: ColourCopies,
    /// Systems made for earlier frames, reused (see [`Pooled`]), by view.
    pool: Vec<(u8, Arc<Mutex<Pooled>>)>,
    /// Counts encodes: a pooled system claimed in one is not claimed
    /// again by it.
    epoch: u64,
    /// The sun on blended particles and their smoke's shadow, made the
    /// first time a view draws them lit (`crate::particle_light`).
    smoke: Option<Smoke>,
}

/// A system's buffers, bind groups and draw binding, kept across frames:
/// a mirror's births are the whole system each frame, so only queue
/// writes change. One per view and system, so two views of one
/// submission never share the writes.
struct Pooled {
    /// The buffers' room: the births' count rounded up to a power of two.
    capacity: u32,
    /// The sprite table's bytes the buffers were made with.
    sprites: Vec<u8>,
    particles: GpuParticles,
    view: wgpu::Buffer,
    bitmap: Arc<SpriteBitmap>,
    /// Colour, depth, blend, lit and soft.
    formats: (wgpu::TextureFormat, wgpu::TextureFormat, Blend, bool, bool),
    draw: Arc<ParticleDraw>,
    binding: DrawBinding,
    /// The frame copy's texture the binding reads (a distortion draw's).
    frame: Option<wgpu::Texture>,
    /// The depth textures a soft draw's binding reads: the scene's and
    /// the surfaces'.
    depth: Option<(wgpu::Texture, wgpu::Texture)>,
    used: u64,
    /// The published set and the system in it this system mirrors, and
    /// whether its kernels have run for them. A mirror is its births
    /// evaluated, the same whichever view draws it, so the views of one set
    /// (the two eyes) share the system and the kernels run once.
    owner: Option<(Weak<Set>, usize)>,
    updated: bool,
}

impl Pooled {
    fn owned_by(&self, set: &Arc<Set>, system: usize) -> bool {
        self.owner.as_ref().is_some_and(|(s, i)| *i == system && std::ptr::eq(s.as_ptr(), Arc::as_ptr(set)))
    }

    /// Whether it mirrors a system of `set`, any one.
    fn of_set(&self, set: &Arc<Set>) -> bool {
        self.owner.as_ref().is_some_and(|(s, _)| std::ptr::eq(s.as_ptr(), Arc::as_ptr(set)))
    }
}

/// Encodes a pooled system may sit unclaimed before it is dropped.
const POOL_IDLE: u64 = 600;
/// The smallest room a system's buffers are made with.
const MIN_ROOM: u32 = 64;

static DEVICES: Mutex<Vec<Arc<Mutex<Held>>>> = Mutex::new(Vec::new());

/// The stage's counts since the start: game views given a stage
/// (`views`) and those passed by for a camera with no viewport
/// (`no_camera`); systems drawn, and systems not made, by cause
/// (`capacity`, `sprites`: `GpuParticles::new`'s refusals).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StageStats {
    pub views: u64,
    pub no_camera: u64,
    pub drawn: u64,
    pub capacity: u64,
    pub sprites: u64,
    /// Systems made (buffers and bind groups created) and systems reused
    /// from an earlier frame.
    pub made: u64,
    pub reused: u64,
    /// CPU microseconds the stage spent choosing and making its systems
    /// (`record`), and recording their commands (`commands`).
    pub record_us: u64,
    pub commands_us: u64,
    /// Compute passes recorded: one a set, whatever its systems and views.
    pub compute_passes: u64,
    /// Systems whose kernels a view did not run, the set's earlier view
    /// having mirrored them already.
    pub shared: u64,
}

static STATS: Mutex<StageStats> = Mutex::new(StageStats {
    views: 0,
    no_camera: 0,
    drawn: 0,
    capacity: 0,
    sprites: 0,
    made: 0,
    reused: 0,
    record_us: 0,
    commands_us: 0,
    compute_passes: 0,
    shared: 0,
});

fn note(f: impl FnOnce(&mut StageStats)) {
    f(&mut STATS.lock().unwrap_or_else(|e| e.into_inner()));
}

/// The stage's counts since the start (`render.stats`).
pub fn stats() -> StageStats {
    *STATS.lock().unwrap_or_else(|e| e.into_inner())
}

fn held_for(device: &wgpu::Device) -> Arc<Mutex<Held>> {
    let mut all = DEVICES.lock().unwrap_or_else(|e| e.into_inner());
    for slot in all.iter() {
        if slot.lock().unwrap_or_else(|e| e.into_inner()).device == *device {
            return Arc::clone(slot);
        }
    }
    let made = Arc::new(Mutex::new(Held {
        device: device.clone(),
        compute: Arc::new(ParticleCompute::new(device)),
        sampler: device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("particle sprites"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        }),
        draws: Vec::new(),
        sprites: Vec::new(),
        copies: ColourCopies::default(),
        pool: Vec::new(),
        epoch: 0,
        smoke: None,
    }));
    all.push(Arc::clone(&made));
    made
}

impl Held {
    fn draw(&mut self, colour: wgpu::TextureFormat, depth: wgpu::TextureFormat, blend: Blend, lit: bool, soft: bool) -> Arc<ParticleDraw> {
        if let Some((.., d)) =
            self.draws.iter().find(|(c, z, b, l, s, _)| *c == colour && *z == depth && *b == blend && *l == lit && *s == soft)
        {
            return Arc::clone(d);
        }
        let made = Arc::new(ParticleDraw::w_buffered_soft(&self.device, colour, depth, blend, lit, soft));
        self.draws.push((colour, depth, blend, lit, soft, Arc::clone(&made)));
        made
    }

    /// The bitmap's texture, uploaded the first time.
    fn sprite(&mut self, queue: &wgpu::Queue, bitmap: &Arc<SpriteBitmap>) -> wgpu::TextureView {
        if let Some((_, view)) = self.sprites.iter().find(|(b, _)| Arc::ptr_eq(b, bitmap)) {
            return view.clone();
        }
        let view = crate::gpu::texture(&self.device, queue, &bitmap.image, "particle sprite");
        self.sprites.push((Arc::clone(bitmap), view.clone()));
        view
    }
}

/// The slots before a view's sorted transparents: without an effects
/// place, its particle stage follows the last stage in them.
fn before_transparents(slot: Slot) -> bool {
    matches!(slot, Slot::Opaque | Slot::AfterOpaque | Slot::AfterLights)
}

/// Smoke keeps the opaque depth under it. Only a single full view can
/// use the whole-target contact pass with this camera's lens.
pub(super) fn contact_view(set: &Set, cameras: &Cameras) -> Option<u8> {
    let [(view, camera)] = cameras.views.as_slice() else { return None };
    let (w, h) = super::GUEST;
    if guest_rect(camera)? != (0, 0, w, h) {
        return None;
    }
    set.systems.iter().any(|s| {
        !s.births.is_empty() && s.first_person.is_none_or(|v| v == *view) && particle_light::lit_blend(s.blend)
    }).then_some(*view)
}

/// The particle stage of each game view, by the index of the op it
/// follows, from the set that sealed with this frame.
pub(crate) fn plan(frame: &Frame, cameras: &Cameras) -> Vec<(usize, SlotAt, Box<dyn Stage>)> {
    let Some(set) = &frame.particles else {
        return Vec::new();
    };
    stages(set, &frame.ops, cameras)
        .into_iter()
        .map(|(i, at, stage)| (i, at, Box::new(stage) as Box<dyn Stage>))
        .collect()
}

/// Each view's stage for `set`, by the index of the op it follows: the
/// view's effects place in its sorted list, else its last stage before
/// the sorted transparents ([`super::effects_anchors`]).
fn stages(set: &Arc<Set>, ops: &[FrameOp], cameras: &Cameras) -> Vec<(usize, SlotAt, ParticleStage)> {
    if !set.draws() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (i, view, slot) in effects_anchors(ops, before_transparents) {
        let Some((camera, rect)) = cameras.get(view).and_then(|c| guest_rect(&c).map(|r| (c, r))) else {
            note(|s| s.no_camera += 1);
            continue;
        };
        note(|s| s.views += 1);
        // The transparent surfaces the view's list drew before its effects
        // place (none at another anchor).
        let surfaces = match &ops[i] {
            FrameOp::Stage { stage, .. } => stage.surfaces(),
            _ => None,
        };
        out.push((i, SlotAt { slot, view }, ParticleStage { set: Arc::clone(set), camera, sealed: cameras.sealed(view), rect, view, surfaces }));
    }
    out
}

/// One view's particle systems.
struct ParticleStage {
    set: Arc<Set>,
    /// The camera drawn: a made frame's blend, a head look.
    camera: RenderCamera,
    /// The camera the view was sealed with, which the first-person
    /// systems' births were placed from.
    sealed: Option<RenderCamera>,
    rect: (u32, u32, u32, u32),
    view: u8,
    /// The transparent surfaces drawn before the view's effects place
    /// ([`crate::surface_depth`]), which hide the soft draws on the
    /// camera's side of them.
    surfaces: Option<Arc<dyn crate::surface_depth::SurfaceSource>>,
}

impl Stage for ParticleStage {
    fn name(&self) -> &'static str {
        "particles"
    }

    fn pass(&self) -> Option<crate::passes::Pass> {
        Some(crate::passes::Pass::Particles)
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let began = timeline::host_clock::Instant::now();
        let work = StageWork::Encoded(self.encode_on(t).unwrap_or_else(|_| nothing()));
        note(|s| s.record_us += began.elapsed().as_micros() as u64);
        work
    }
}

/// One system ready to draw: its pooled buffers and bindings, and its
/// place in the set (its births are staged when the commands record).
struct Drawn {
    pooled: Arc<Mutex<Pooled>>,
    system: usize,
    /// Drawn with the first-person camera ([`particle_set::first_person_camera`]).
    first_person: bool,
    /// Its sprite texture, which its smoke's splat samples.
    texture: wgpu::TextureView,
    /// Its own view bytes, the view's with the system's origin
    /// (`View::origin`), where the surfaces' side test reads it: a world
    /// system the walk gave an origin, under a drawn surface pass.
    own_view: Option<Vec<u8>>,
}

/// The systems in draw order as runs of the same kind: `(kind, count)`, the
/// kind whether a system reads the frame (and whether it draws soft). Each
/// run of frame readers begins with a fresh frame copy, so the systems
/// drawn before it are in what it reads; each run is a pass of its own, so a
/// soft run holds the depth attachment read-only.
fn runs<K: Copy + PartialEq>(kinds: &[K]) -> Vec<(K, usize)> {
    let mut out: Vec<(K, usize)> = Vec::new();
    for &r in kinds {
        match out.last_mut() {
            Some((k, n)) if *k == r => *n += 1,
            _ => out.push((r, 1)),
        }
    }
    out
}

/// Whether a system of `blend` draws: `pass.particles.distortion` skips the
/// distortion ones ([`crate::passes`]).
pub fn drawn_by_toggle(blend: Blend) -> bool {
    blend != Blend::Distortion || crate::passes::drawn(crate::passes::Pass::ParticleDistortion)
}

#[cfg(test)]
mod toggle_tests {
    use super::*;
    use crate::passes::{self, Pass};

    #[test]
    fn the_particle_toggles_name_the_stage_and_skip_only_distortion() {
        assert_eq!(Pass::Particles.toggle(), "pass.particles");
        assert_eq!(Pass::ParticleDistortion.toggle(), "pass.particles.distortion");
        assert!(Blend::ALL.into_iter().all(drawn_by_toggle), "on by default");
        passes::set_drawn(Pass::ParticleDistortion, false);
        for blend in Blend::ALL {
            assert_eq!(drawn_by_toggle(blend), blend != Blend::Distortion, "{blend:?}");
        }
        passes::set_drawn(Pass::ParticleDistortion, true);
        assert!(drawn_by_toggle(Blend::Distortion));
    }
}

impl ParticleStage {
    /// Whether this view draws `system`: the world's go in every view, a
    /// first-person weapon's only in the view it belongs to.
    fn owns(&self, system: &particle_set::System) -> bool {
        system.first_person.is_none_or(|v| v == self.view)
    }

    fn encode_on(&self, target: &ExternalAttachments) -> Result<ExternalEncoded, &'static str> {
        let viewport = texel_viewport(self.rect, target.size);
        let device = &target.device;
        let uniform = |camera: &RenderCamera| {
            let mut v = particle_set::view(camera);
            // Target texels to a guest pixel: what the distortion draw's bump
            // offset (guest pixels) scales by.
            v.eye[3] = target.size.0 as f32 / GUEST.0 as f32;
            v
        };
        let mut view_uniform = uniform(&self.camera);
        // The first-person weapon's systems ride with the gun: their births
        // are in the sealed camera's world, drawn with its pose under the
        // lens drawn.
        let first_person_uniform = uniform(&particle_set::first_person_camera(
            self.sealed.as_ref().unwrap_or(&self.camera),
            &self.camera,
            crate::hand_pose::gun_inverse().as_ref(),
        ));
        let slot = held_for(device);
        let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
        held.epoch += 1;
        let epoch = held.epoch;
        held.pool.retain(|(_, p)| epoch - p.lock().unwrap_or_else(|e| e.into_inner()).used < POOL_IDLE);
        held.sprites
            .retain(|(b, _)| self.set.systems.iter().any(|s| Arc::ptr_eq(&s.bitmap, b)));
        let compute = Arc::clone(&held.compute);
        // The sun on blended particles: under Dynamic with `particle.sun`
        // over 0 and the cascades drawn; otherwise every draw is retail's
        // program (particle_light.rs).
        let share = particle_light::share_for(target.lighting, particle_light::sun());
        let sun = (share > 0.0 && crate::sun_world::cascades_live()).then(|| crate::sun_world::registered(device)).flatten();
        // The smoke and the pooled systems' groups hold the cascades they were
        // made over: the array built or freed since, they are made again.
        let generation = crate::sun_world::registered(device).map(|s| s.generation);
        if held.smoke.as_ref().is_some_and(|s| Some(s.resources.sun.generation) != generation) {
            held.smoke = None;
            held.pool.clear();
        }
        if let Some(sun) = &sun
            && held.smoke.is_none()
        {
            held.smoke = Some(Smoke::new(device, sun.clone()));
        }
        let lit_on = sun.is_some();
        let lit_resources = held.smoke.as_ref().filter(|_| lit_on).map(|s| s.resources.clone());
        // The frame copy, taken when a system that reads it will draw: the
        // target must allow a texture copy, else those systems are a gap.
        let wants_frame = self.set.systems.iter().any(|s| !s.births.is_empty() && s.blend.plan().frame());
        let frame: Option<ColourCopy> = (wants_frame && can_copy(&target.color, target.size))
            .then(|| held.copies.take(device, &target.color, target.copy));
        // Soft Particles On: the soft draws read the scene's depth through a
        // depth-only view of the pass's own depth attachment, which their
        // passes hold read-only. No copy is made.
        let scene_depth = (crate::options::soft_particles() && target.depth_format.has_depth_aspect()).then(|| {
            target.depth.texture().create_view(&wgpu::TextureViewDescriptor {
                label: Some("particle soft depth"),
                aspect: wgpu::TextureAspect::DepthOnly,
                ..Default::default()
            })
        });
        // The view's transparent surfaces (glass, which writes no depth),
        // drawn into their own depth ahead of the soft draws, which read it
        // beside the scene's (`crate::surface_depth`). Soft Particles Off
        // draws the retail test and reads neither.
        let surfaces = self.surfaces.as_ref().filter(|_| scene_depth.is_some());
        crate::surface_depth::publish(self.view, surfaces);
        let surface_pass = surfaces
            .and_then(|s| s.surfaces())
            .filter(|s| !s.ranges.is_empty())
            .map(|s| crate::surface_depth::SurfacePass::new(device, self.view, target.size, s));
        view_uniform.viewport = viewport;
        if surface_pass.is_some() {
            view_uniform.depth[3] = (view_uniform.depth[3] as u32 | crate::particle_system::depth::SURFACES) as f32;
        }
        let mut drawn = Vec::new();
        for (index, system) in self.set.systems.iter().enumerate() {
            if system.births.is_empty() || !drawn_by_toggle(system.blend) || !self.owns(system) {
                continue;
            }
            let reads_frame = system.blend.plan().frame();
            if reads_frame && frame.is_none() {
                logging::gap!(
                    (),
                    "particle stage: the distortion system of bitmap {:#010x} is not drawn: the target cannot be copied",
                    system.bitmap.tag
                );
                continue;
            }
            let frame_view = frame.as_ref().filter(|_| reads_frame).map(|c| &c.view);
            let births = system.births.len().min(MAX_CAPACITY as usize) as u32;
            let room = births.next_power_of_two().clamp(MIN_ROOM, MAX_CAPACITY);
            let sprites: &[u8] = bytemuck::cast_slice(&system.sprites);
            let lit = lit_on && particle_light::lit_blend(system.blend);
            let soft = scene_depth.is_some() && soft_blend(system.blend);
            let formats = (target.color_format, target.depth_format, system.blend, lit, soft);
            let texture = held.sprite(&target.queue, &system.bitmap);
            let draw = held.draw(formats.0, formats.1, formats.2, formats.3, formats.4);
            // A soft draw reads the scene's depth and the surfaces'; with no
            // surfaces drawn, the scene's stands at 18, unread.
            let depth_view = scene_depth
                .as_ref()
                .filter(|_| draw.soft())
                .map(|d| (d, surface_pass.as_ref().map_or(d, |p| &p.target)));
            // A system of this view no other system has claimed in this
            // encode, made with this room and sprite table.
            // The same system of this set an earlier view of it (the other eye)
            // claimed is preferred: its kernels have run.
            let fits = |g: &Pooled| g.used != epoch && g.capacity == room && g.sprites == sprites;
            let found = held
                .pool
                .iter()
                .filter(|(v, _)| *v == self.view)
                .map(|(_, p)| p)
                .find(|p| {
                    let g = p.lock().unwrap_or_else(|e| e.into_inner());
                    fits(&g) && g.owned_by(&self.set, index)
                })
                .or_else(|| {
                    held.pool.iter().filter(|(v, _)| *v == self.view).map(|(_, p)| p).find(|p| {
                        let g = p.lock().unwrap_or_else(|e| e.into_inner());
                        fits(&g) && !g.of_set(&self.set)
                    })
                });
            let pooled = if let Some(p) = found {
                let p = Arc::clone(p);
                {
                    let mut g = p.lock().unwrap_or_else(|e| e.into_inner());
                    g.used = epoch;
                    if !g.owned_by(&self.set, index) {
                        g.owner = Some((Arc::downgrade(&self.set), index));
                        g.updated = false;
                    }
                    let frame_texture = frame_view.map(|v| v.texture().clone());
                    let depth_texture = depth_view.map(|(a, b)| (a.texture().clone(), b.texture().clone()));
                    if !Arc::ptr_eq(&g.bitmap, &system.bitmap)
                        || g.formats != formats
                        || g.frame != frame_texture
                        || g.depth != depth_texture
                    {
                        g.binding = draw.bind_soft(
                            device,
                            &g.particles,
                            &g.view,
                            &texture,
                            &held.sampler,
                            frame_view,
                            lit_resources.as_ref(),
                            depth_view,
                        );
                        g.bitmap = Arc::clone(&system.bitmap);
                        g.formats = formats;
                        g.draw = draw;
                        g.frame = frame_texture;
                        g.depth = depth_texture;
                    }
                }
                note(|s| s.reused += 1);
                p
            } else {
                let particles = match GpuParticles::new(device, &compute, &system.definition, &system.sprites, room) {
                    Ok(p) => p,
                    Err(why) => {
                        let tag = system.bitmap.tag;
                        match why {
                            Refused::Capacity => note(|s| s.capacity += 1),
                            Refused::Sprites => note(|s| s.sprites += 1),
                        }
                        logging::gap!((), "particle stage: the system of bitmap {tag:#010x} is not made: {why:?}");
                        continue;
                    }
                };
                let view = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("particle view"),
                    contents: view_uniform.as_bytes(),
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                });
                let binding = draw.bind_soft(
                    device,
                    &particles,
                    &view,
                    &texture,
                    &held.sampler,
                    frame_view,
                    lit_resources.as_ref(),
                    depth_view,
                );
                let p = Arc::new(Mutex::new(Pooled {
                    capacity: room,
                    sprites: sprites.to_vec(),
                    particles,
                    view,
                    bitmap: Arc::clone(&system.bitmap),
                    formats,
                    draw,
                    binding,
                    frame: frame_view.map(|v| v.texture().clone()),
                    depth: depth_view.map(|(a, b)| (a.texture().clone(), b.texture().clone())),
                    used: epoch,
                    owner: Some((Arc::downgrade(&self.set), index)),
                    updated: false,
                }));
                held.pool.push((self.view, Arc::clone(&p)));
                note(|s| s.made += 1);
                p
            };
            note(|s| s.drawn += 1);
            // The side of the surfaces the whole system is on is read at its
            // origin (`crate::surface_depth`); one with none tests each
            // particle's centre, through the view's own bytes.
            let own_view = system.born.filter(|_| surface_pass.is_some() && system.first_person.is_none()).map(|b| {
                let mut v = view_uniform;
                v.origin = [b[0], b[1], b[2], 1.0];
                v.as_bytes().to_vec()
            });
            drawn.push(Drawn { pooled, system: index, first_person: system.first_person.is_some(), texture, own_view });
        }
        // The smoke's shadow: the world's blended systems splatted from the
        // sun, then the scene under them shaded, before any particle draws.
        let gain = particle_light::shadow();
        let casts = lit_on
            && gain > 0.0
            && target.depth_format.has_depth_aspect()
            && drawn.iter().any(|d| !d.first_person && particle_light::lit_blend(self.set.systems[d.system].blend));
        let smoke = if lit_on {
            let sampler = held.sampler.clone();
            held.smoke.as_mut().map(|s| {
                // The kept group of this format and depth; its view block
                // is written in draw order below.
                let shade = casts.then(|| {
                    s.kept_shade(device, target.color_format, target.depth.texture(), &sampler, view_uniform.as_bytes().len() as u64)
                });
                (s.clone(), shade, sampler)
            })
        } else {
            None
        };
        let light_bytes = Light::new(self.camera.position, viewport, share, gain, casts).as_bytes().to_vec();
        drop(held);
        if drawn.is_empty() {
            return Err("particle stage has no system it can draw");
        }
        let ranges = drawn.len();
        let set = Arc::clone(&self.set);
        let view_bytes = view_uniform.as_bytes().to_vec();
        let first_person_bytes = first_person_uniform.as_bytes().to_vec();
        let (queue, device, arena) = (target.queue.clone(), target.device.clone(), target.uploads.clone());
        let (colour, depth) = (target.color.clone(), target.depth.clone());
        let stencil = target.depth_format.has_stencil_aspect();
        // Only a copy a drawn system reads is recorded.
        let frame = frame.filter(|_| {
            drawn.iter().any(|d| self.set.systems[d.system].blend.plan().frame())
        });
        let surface_draws = surface_pass.as_ref().map_or(0, |p| p.draws());
        Ok(ExternalEncoded {
            ranges,
            draws: ranges + surface_draws,
            passes: 1 + usize::from(surface_draws > 0),
            commands: Box::new(move |encoder| {
                let began = timeline::host_clock::Instant::now();
                // Each system's view, definition, step and births are
                // staged in the submission's upload arena (its one queue
                // write) and copied here, in encoder order, ahead of the
                // kernels and the draw: this view's pooled systems are its
                // own. The view's bytes are staged once for all of them.
                let mut uploads = gfx::ring::EncoderUploads { arena: &arena, device: &device, queue: &queue, encoder };
                let (view_src, view_at) = arena.stage(&device, &queue, &view_bytes);
                let first_person = drawn
                    .iter()
                    .any(|d| d.first_person)
                    .then(|| arena.stage(&device, &queue, &first_person_bytes));
                if let Some((s, shade, _)) = &smoke {
                    let (src, at) = arena.stage(&device, &queue, &light_bytes);
                    uploads.copy(&src, at, &s.resources.light, 0, light_bytes.len() as u64);
                    if let Some((_, _, shade_view)) = shade {
                        uploads.copy(&view_src, view_at, shade_view, 0, view_bytes.len() as u64);
                    }
                }
                // The surfaces' pass reads the view as the soft draws do.
                if let Some(p) = &surface_pass {
                    uploads.copy(&view_src, view_at, p.uniform(), 0, view_bytes.len() as u64);
                }
                let mut guards: Vec<_> = drawn.iter().map(|d| d.pooled.lock().unwrap_or_else(|e| e.into_inner())).collect();
                let mut fresh = Vec::new();
                for (n, (g, d)) in guards.iter_mut().zip(&drawn).enumerate() {
                    let system = &set.systems[d.system];
                    let own = d.own_view.as_ref().map(|bytes| arena.stage(&device, &queue, bytes));
                    let (src, at) = match (&first_person, d.first_person, &own) {
                        (_, _, Some((src, at))) => (src, *at),
                        (Some((src, at)), true, _) => (src, *at),
                        _ => (&view_src, view_at),
                    };
                    uploads.copy(src, at, &g.view, 0, view_bytes.len() as u64);
                    // Another view of this set already mirrored the system:
                    // its particles are in the buffers, this view draws them.
                    if g.updated {
                        note(|s| s.shared += 1);
                        continue;
                    }
                    g.updated = true;
                    fresh.push(n);
                    g.particles.set_definition_staged(&mut uploads, &system.definition);
                    g.particles.emit(&system.births);
                    g.particles.stage_mirror(&mut uploads);
                }
                // Every system's kernels in one compute pass, after all the
                // copies: a copy between two systems' kernels would end the
                // pass and begin another a system.
                if !fresh.is_empty() {
                    let recorded = GpuParticles::dispatch_all(
                        guards.iter_mut().enumerate().filter(|(n, _)| fresh.contains(n)).map(|(_, g)| &mut g.particles),
                        &compute,
                        uploads.encoder,
                    );
                    note(|s| s.compute_passes += u64::from(recorded.passes));
                }
                let encoder = uploads.encoder;
                // The surfaces' depth, before any draw reads it.
                if let Some(p) = &surface_pass {
                    p.record(encoder, viewport);
                }
                // The smoke's opacity map from the systems' particles as the
                // kernels left them, then the scene under it shaded.
                if let Some((s, Some((shade, shade_group, _)), sampler)) = &smoke {
                    let groups: Vec<_> = guards
                        .iter()
                        .zip(&drawn)
                        .filter(|(_, d)| !d.first_person && particle_light::lit_blend(set.systems[d.system].blend))
                        .map(|(g, d)| (s.kept_splat_group(&device, g.particles.particles(), &d.texture, sampler), g))
                        .collect();
                    {
                        let mut pass = s.begin(encoder);
                        pass.set_pipeline(s.splat());
                        for (group, g) in &groups {
                            pass.set_bind_group(0, group, &[]);
                            pass.draw_indirect(g.particles.indirect(), args::DRAW);
                        }
                    }
                    let [x, y, w, h] = viewport;
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("particle smoke shade"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &colour,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: gfx::timing::pass_stamps("particle smoke shade").render(),
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_viewport(x, y, w, h, 0.0, 1.0);
                    pass.set_pipeline(shade);
                    pass.set_bind_group(0, shade_group, &[]);
                    pass.draw(0..3, 0..1);
                }
                // An attachment cannot be sampled as it is drawn into: a
                // distortion system reads a copy of the colour as it is when
                // its run of systems starts, so the pass ends and the copy is
                // recorded before each such run, and the systems drawn
                // earlier (the glow it bends) are in it.
                fn kept<V>() -> wgpu::Operations<V> {
                    wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }
                }
                // A soft draw samples the depth attachment, so its run's pass
                // holds the attachment read-only; a run that writes depth
                // (`particle_alphatest`, never soft) holds it writable. The
                // runs split where either changes.
                let [x, y, w, h] = viewport;
                let kinds: Vec<(bool, bool)> = drawn
                    .iter()
                    .zip(&guards)
                    .map(|(d, g)| (set.systems[d.system].blend.plan().frame(), g.draw.soft()))
                    .collect();
                let mut at = 0;
                for ((reads, soft), run) in runs(&kinds) {
                    if reads {
                        if let Some(copy) = &frame {
                            copy.record(encoder);
                        }
                    }
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("particles"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &colour,
                            depth_slice: None,
                            resolve_target: None,
                            ops: kept(),
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &depth,
                            depth_ops: (!soft).then(kept::<f32>),
                            stencil_ops: (stencil && !soft).then(kept::<u32>),
                        }),
                        timestamp_writes: gfx::timing::pass_stamps("particles").render(),
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_viewport(x, y, w, h, 0.0, 1.0);
                    for (g, d) in guards[at..at + run].iter().zip(&drawn[at..at + run]) {
                        let system = &set.systems[d.system];
                        let view = if d.first_person { &first_person_uniform } else { &view_uniform };
                        let early = early_depth(system.blend, system.definition.look.orientation, view);
                        g.draw.draw_with(&mut pass, &g.particles, &g.binding, early);
                    }
                    at += run;
                }
                note(|s| s.commands_us += began.elapsed().as_micros() as u64);
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_distortion_run_gets_its_own_pass_after_the_systems_it_bends() {
        // glow, glow, distortion, distortion, glow: the frame is copied
        // after the two glows, not before the pass, so the glow is in it.
        assert_eq!(runs(&[false, false, true, true, false]), vec![(false, 2), (true, 2), (false, 1)]);
        assert_eq!(runs(&[true]), vec![(true, 1)]);
        assert!(runs::<bool>(&[]).is_empty());
    }

    /// A soft system and one that writes depth never share a pass: the
    /// soft one's holds the depth attachment read-only.
    #[test]
    fn soft_and_depth_writing_systems_draw_in_passes_of_their_own() {
        let kinds = [(false, true), (false, true), (false, false), (true, true)];
        assert_eq!(runs(&kinds), vec![((false, true), 2), ((false, false), 1), ((true, true), 1)]);
        assert!(Blend::ALL.into_iter().filter(|b| !soft_blend(*b)).eq([Blend::AlphaTest]), "only the depth writer is hard");
    }

    /// Every blend that draws soft has a soft entry for its fragment, lit or
    /// not; the depth writer has none.
    #[test]
    fn every_soft_blend_has_its_soft_entry() {
        use crate::particle_compute::soft_fragment;
        for blend in Blend::ALL {
            let plain = blend.plan().fragments[0];
            let lit = crate::particle_light::lit_fragment(plain);
            assert_eq!(soft_fragment(plain).is_some(), soft_blend(blend), "{blend:?}");
            assert_eq!(soft_fragment(lit).is_some(), soft_blend(blend), "{blend:?} lit");
            if let Some(entry) = soft_fragment(lit) {
                assert!(entry.starts_with(lit) && entry.ends_with("_soft"), "{entry}");
                assert!(include_str!("../particle_draw.wgsl").contains(&format!("fn {entry}(")), "{entry} is in the shader");
            }
        }
    }

    use crate::gpu::Image;
    use crate::particle_set::System;
    use crate::particle_system::Spawn;
    use frame_scene::{SceneBuilder, SceneId, Stamp, ViewKey, ViewKind};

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

    /// The cameras of game views 0 and 1.
    fn cameras() -> Cameras {
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        for view in [0, 1] {
            b.open_view(ViewKey { kind: ViewKind::Game, player: view, view }, camera()).unwrap();
        }
        Cameras::of(&b.seal(Stamp::default()).unwrap(), None)
    }

    /// Two views, each through its slots to the overlay.
    fn ops() -> Vec<FrameOp> {
        vec![
            op(Slot::Outside, 0),
            op(Slot::Opaque, 0),
            op(Slot::AfterLights, 0),
            op(Slot::Transparents, 0),
            op(Slot::AfterPost, 0),
            op(Slot::Opaque, 1),
            op(Slot::AfterOpaque, 1),
            op(Slot::AfterLights, 1),
            op(Slot::Transparents, 1),
            op(Slot::Overlay, 1),
        ]
    }

    fn system(bitmap: &Arc<SpriteBitmap>, births: usize) -> System {
        System {
            origin: Default::default(),
            bitmap: Arc::clone(bitmap),
            definition: bytemuck::Zeroable::zeroed(),
            sprites: vec![],
            blend: Blend::Alpha,
            births: vec![Spawn { position: [8.0, 0.0, 0.0], lifetime: 1.0, ..Default::default() }; births],
            first_person: None,
            born: None,
        }
    }

    fn bitmap(tag: u32) -> Arc<SpriteBitmap> {
        Arc::new(SpriteBitmap { tag, image: Image::solid([255, 128, 0, 255]) })
    }

    #[test]
    fn only_a_full_view_with_its_own_blended_sprites_takes_contact_early() {
        let mut cameras = cameras();
        let mut set = Set { systems: vec![system(&bitmap(1), 1)] };
        assert_eq!(contact_view(&set, &cameras), None);
        cameras.views.truncate(1);
        assert_eq!(contact_view(&set, &cameras), Some(0));
        set.systems[0].first_person = Some(1);
        assert_eq!(contact_view(&set, &cameras), None);
        set.systems[0].first_person = Some(0);
        for blend in Blend::ALL {
            set.systems[0].blend = blend;
            let smoke = matches!(blend, Blend::Alpha | Blend::MultiplyAdd | Blend::AlphaTint);
            assert_eq!(contact_view(&set, &cameras), smoke.then_some(0));
        }
        set.systems[0].blend = Blend::Alpha;
        cameras.views[0].1.viewport = [0, 0, 240, 640];
        assert_eq!(contact_view(&set, &cameras), None);
        cameras.views[0].1 = camera();
        set.systems[0].births.clear();
        assert_eq!(contact_view(&set, &cameras), None);
    }

    #[test]
    fn a_published_system_draws_once_a_view_before_its_sorted_transparents() {
        let sprite = bitmap(0xe5a0_0010);
        let set = Arc::new(Set { systems: vec![system(&sprite, 3)] });
        let placed = stages(&set, &ops(), &cameras());
        let at: Vec<(usize, SlotAt)> = placed.iter().map(|(i, at, _)| (*i, *at)).collect();
        let after_lights = |view| SlotAt { slot: Slot::AfterLights, view };
        assert_eq!(at, [(2, after_lights(0)), (7, after_lights(1))]);
        for (_, _, p) in &placed {
            assert_eq!(p.rect, (0, 0, 640, 480));
            assert!(Arc::ptr_eq(&p.set.systems[0].bitmap, &sprite), "the system's own bitmap");
        }
    }

    /// A view whose sorted list has an effects place draws its particles
    /// there, in the transparents' slot, after the list's lower classes
    /// (a Halo 3 glass panel among them); a view without one keeps its
    /// last stage before the sorted transparents.
    #[test]
    fn a_view_with_an_effects_place_draws_its_particles_there() {
        let mut ops = ops();
        // View 0: glass (op 3), the place (op 4), a class-3 part (op 5).
        ops.insert(4, FrameOp::Stage { slot: SlotAt { slot: Slot::Transparents, view: 0 }, stage: Box::new(super::super::EffectsPlace::default()) });
        ops.insert(5, op(Slot::Transparents, 0));
        let set = Arc::new(Set { systems: vec![system(&bitmap(1), 1)] });
        let at: Vec<(usize, SlotAt)> = stages(&set, &ops, &cameras()).iter().map(|(i, at, _)| (*i, *at)).collect();
        assert_eq!(
            at,
            [(4, SlotAt { slot: Slot::Transparents, view: 0 }), (9, SlotAt { slot: Slot::AfterLights, view: 1 })]
        );
    }

    #[test]
    fn no_system_no_stage() {
        let (ops, cameras) = (ops(), cameras());
        assert!(stages(&Arc::new(Set::default()), &ops, &cameras).is_empty(), "no system");
        let empty = Arc::new(Set { systems: vec![system(&bitmap(1), 0)] });
        assert!(stages(&empty, &ops, &cameras).is_empty(), "a system with no birth");
        let set = Arc::new(Set { systems: vec![system(&bitmap(1), 1)] });
        let menu = vec![op(Slot::Outside, 0), op(Slot::Overlay, 0)];
        assert!(stages(&set, &menu, &cameras).is_empty(), "no game view");
    }

    #[test]
    fn a_frame_keeps_its_particle_stages_when_a_newer_frame_is_empty() {
        let frame = |particles| Frame {
            scene: Arc::new(frame_scene::FrameScene::default()),
            ops: ops(),
            present: gfx::present_camera::Present::Guest { image: None, reference: false },
            particles,
            readback: None,
            observe: None,
            projection_factor: None,
        };
        let first = frame(particle_set::publish(Some(Set { systems: vec![system(&bitmap(1), 1)] })));
        let second = frame(particle_set::publish(None));

        let cameras = cameras();
        assert!(plan(&second, &cameras).is_empty());
        assert_eq!(plan(&first, &cameras).len(), 2);
        assert_eq!(plan(&first, &cameras).len(), 2, "another draw uses the same set");
    }

    #[test]
    fn the_stage_plans_each_blend_as_its_template_pass_sets_it() {
        use crate::particle_compute::Program;
        use wgpu::{BlendFactor as F, ColorWrites as W};
        let sprite = bitmap(2);
        let systems = Blend::ALL.into_iter().map(|blend| System { blend, ..system(&sprite, 1) }).collect();
        let placed = stages(&Arc::new(Set { systems }), &ops(), &cameras());
        assert_eq!(placed.len(), 2);
        // (blend, SRCBLEND and DESTBLEND (none unblended), COLORWRITEENABLE,
        // program, ALPHAREF of the alpha test, ZWRITEENABLE, the W-buffered
        // entry), from each pass's implementation 0.
        let want = [
            (Blend::Alpha, Some((F::SrcAlpha, F::OneMinusSrcAlpha)), W::COLOR, Program::Plain, Some(1), false, "fs_w_tested"),
            (Blend::Additive, Some((F::SrcAlpha, F::One)), W::COLOR, Program::Plain, None, false, "fs_w"),
            (
                Blend::MultiplyAdd,
                Some((F::One, F::OneMinusSrcAlpha)),
                W::COLOR,
                Program::ColourAlpha,
                Some(1),
                false,
                "fs_w_colour_alpha_tested",
            ),
            (Blend::Glass, Some((F::One, F::OneMinusSrcAlpha)), W::ALL, Program::OwnAlpha, None, false, "fs_w_own_alpha"),
            (Blend::AdditiveTint, Some((F::SrcAlpha, F::One)), W::COLOR, Program::TintMix, None, false, "fs_w_additive_tint"),
            (Blend::AlphaTest, None, W::COLOR, Program::OwnAlpha, Some(0), true, "fs_w_own_alpha_tested_zero"),
            (Blend::AlphaTint, Some((F::SrcAlpha, F::OneMinusSrcAlpha)), W::COLOR, Program::TintMix, Some(1), false, "fs_w_tint_tested"),
            (Blend::Distortion, Some((F::SrcAlpha, F::OneMinusSrcAlpha)), W::COLOR, Program::Distortion, Some(0), false, "fs_w_distortion"),
        ];
        for (_, _, p) in &placed {
            let blends: Vec<Blend> = p.set.systems.iter().map(|s| s.blend).collect();
            assert_eq!(blends, Blend::ALL, "each system keeps its blend");
        }
        assert_eq!(want.map(|w| w.0), Blend::ALL, "every blend checked");
        for (blend, factors, mask, program, test, depth_write, entry) in want {
            let plan = blend.plan();
            let got = plan.blend.map(|b| {
                assert_eq!(b.color, b.alpha, "{blend:?}: colour and alpha blend alike");
                assert_eq!(b.color.operation, wgpu::BlendOperation::Add, "{blend:?}");
                (b.color.src_factor, b.color.dst_factor)
            });
            assert_eq!(got, factors, "{blend:?}");
            assert_eq!(
                (plan.write_mask, plan.program, plan.alpha_test, plan.depth_write),
                (mask, program, test, depth_write),
                "{blend:?}"
            );
            assert_eq!(plan.fragments[1], entry, "{blend:?}: the stage's draw is W-buffered");
            assert_eq!(plan.fragments[0], entry.replacen("fs_w", "fs", 1), "{blend:?}");
        }
    }
}
