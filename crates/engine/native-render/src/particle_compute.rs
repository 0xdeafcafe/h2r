//! GPU particle systems: emission, update, compaction and the draw, all
//! over GPU-resident buffers (docs/engine/native-render/objects/native-particles.md, "GPU
//! particle systems"). The records are [`crate::particle_system`]'s.
//!
//! A frame is [`GpuParticles::emit`] (births staged for the next update),
//! [`GpuParticles::update`] (three compute dispatches, the first and
//! last indirect) and [`ParticleDraw::draw`] (one `draw_indirect`). The
//! CPU never reads a count or writes a vertex: the update's last
//! workgroup writes the draw's instance count and the next update's
//! dispatch size. Survivors keep their order, births follow them, so the
//! draw order is stable from frame to frame.
//!
//! Particles are visual only. Nothing here touches the sim arena or its
//! hash; a system's state lives in its own buffers and dies with them.

use wgpu::util::DeviceExt;

use crate::particle_system::{
    Counts, Definition, MAX_CAPACITY, Particle, Spawn, Sprite, Step, WORKGROUP, args,
};

const COMMON: &str = include_str!("particle_common.wgsl");

fn module(device: &wgpu::Device, label: &str, body: &str) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(format!("{COMMON}\n{body}").into()),
    })
}

/// The draw module (particle_draw.wgsl after the common structs and the
/// sun's lookup, `crate::particle_light::sun_wgsl`): the particle draw's
/// entry points, the lit ones and the smoke's, and the strip draw's
/// (`crate::ribbon_draw`). A pipeline's layout holds only the bindings its
/// entries read, so the sun's are in the lit draws' alone.
pub(crate) fn draw_module(device: &wgpu::Device, label: &str) -> wgpu::ShaderModule {
    let body = format!("{}\n{}", crate::particle_light::sun_wgsl(), include_str!("particle_draw.wgsl"));
    module(device, label, &body)
}

/// The three update kernels and the mirror's one, shared by every system
/// on a device.
pub struct ParticleCompute {
    update: wgpu::ComputePipeline,
    offsets: wgpu::ComputePipeline,
    scatter: wgpu::ComputePipeline,
    mirror: wgpu::ComputePipeline,
}

impl ParticleCompute {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = module(device, "particle compute", include_str!("particle_compute.wgsl"));
        let pipeline = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Self {
            update: pipeline("update"),
            offsets: pipeline("offsets"),
            scatter: pipeline("scatter"),
            mirror: pipeline("mirror"),
        }
    }
}

/// Why a system was not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Zero, or above [`MAX_CAPACITY`].
    Capacity,
    /// `frames * sequences` is more than the sprites given.
    Sprites,
}

/// One particle system's buffers. Two particle buffers swap each update:
/// the update reads one, the scatter writes the other, the draw reads it.
pub struct GpuParticles {
    capacity: u32,
    particles: [wgpu::Buffer; 2],
    state: wgpu::Buffer,
    args: wgpu::Buffer,
    spawns: wgpu::Buffer,
    definition: wgpu::Buffer,
    step: wgpu::Buffer,
    /// `[from]`: update and scatter reading `particles[from]`.
    update: [wgpu::BindGroup; 2],
    offsets: wgpu::BindGroup,
    scatter: [wgpu::BindGroup; 2],
    /// `[from]`: the mirror writing `particles[1 - from]`.
    mirror: [wgpu::BindGroup; 2],
    /// The births of a staged mirror step, for the next dispatch: a mirror
    /// is one kernel sized for them, not the update's three.
    mirroring: Option<u32>,
    /// The kernels the last dispatch recorded.
    kernels: u32,
    /// The buffer holding the current particles.
    current: usize,
    pending: Vec<Spawn>,
}

impl GpuParticles {
    pub fn new(
        device: &wgpu::Device,
        compute: &ParticleCompute,
        definition: &Definition,
        sprites: &[Sprite],
        capacity: u32,
    ) -> Result<Self, Refused> {
        if capacity == 0 || capacity > MAX_CAPACITY {
            return Err(Refused::Capacity);
        }
        if (definition.frames as usize) * (definition.sequences as usize) > sprites.len() {
            return Err(Refused::Sprites);
        }
        let storage = wgpu::BufferUsages::STORAGE;
        let buffer = |label, size: u64, usage| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
        };
        let bytes = u64::from(capacity) * size_of::<Particle>() as u64;
        let particles = [0, 1].map(|_| buffer("particles", bytes, storage | wgpu::BufferUsages::COPY_SRC));
        let scan = buffer("particle scan", u64::from(capacity) * 4, storage);
        let blocks = buffer("particle blocks", u64::from(WORKGROUP) * 4, storage);
        let state = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("particle counts"),
            contents: bytemuck::bytes_of(&Counts::default()),
            usage: storage | wgpu::BufferUsages::COPY_SRC,
        });
        // Nothing to update or draw until the first births.
        let mut initial = [0u32; 12];
        initial[1..3].copy_from_slice(&[1, 1]);
        initial[5..7].copy_from_slice(&[1, 1]);
        initial[8] = 6;
        let args = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("particle indirect"),
            contents: bytemuck::cast_slice(&initial),
            usage: storage | wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_SRC,
        });
        let spawns = buffer(
            "particle spawns",
            u64::from(capacity) * size_of::<Spawn>() as u64,
            storage | wgpu::BufferUsages::COPY_DST,
        );
        let definition_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("particle definition"),
            contents: bytemuck::bytes_of(definition),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        // A binding is never empty.
        let placeholder = [Sprite { window: [0.0, 1.0, 0.0, 1.0], registration: [0.5; 2], _pad: [0.0; 2] }];
        let sprites = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("particle sprites"),
            contents: bytemuck::cast_slice(if sprites.is_empty() { &placeholder } else { sprites }),
            usage: storage,
        });
        let step = buffer(
            "particle step",
            size_of::<Step>() as u64,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        );

        let group = |pipeline: &wgpu::ComputePipeline, entries: &[(u32, &wgpu::Buffer)]| {
            let entries: Vec<_> = entries
                .iter()
                .map(|&(binding, b)| wgpu::BindGroupEntry { binding, resource: b.as_entire_binding() })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("particle update"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            })
        };
        let update = [0, 1].map(|from: usize| {
            group(
                &compute.update,
                &[
                    (0, &particles[from]),
                    (2, &scan),
                    (3, &blocks),
                    (4, &state),
                    (7, &definition_buffer),
                    (8, &sprites),
                    (9, &step),
                ],
            )
        });
        let offsets = group(&compute.offsets, &[(3, &blocks), (4, &state), (5, &args), (9, &step)]);
        let scatter = [0, 1].map(|from: usize| {
            group(
                &compute.scatter,
                &[
                    (0, &particles[from]),
                    (1, &particles[1 - from]),
                    (2, &scan),
                    (3, &blocks),
                    (4, &state),
                    (6, &spawns),
                    (7, &definition_buffer),
                    (8, &sprites),
                ],
            )
        });
        let mirror = [0, 1].map(|from: usize| {
            group(
                &compute.mirror,
                &[
                    (1, &particles[1 - from]),
                    (4, &state),
                    (5, &args),
                    (6, &spawns),
                    (7, &definition_buffer),
                    (8, &sprites),
                    (9, &step),
                ],
            )
        });
        Ok(Self {
            capacity,
            particles,
            state,
            args,
            spawns,
            definition: definition_buffer,
            step,
            update,
            offsets,
            scatter,
            mirror,
            mirroring: None,
            kernels: 0,
            current: 0,
            pending: Vec::new(),
        })
    }

    pub fn capacity(&self) -> u32 {
        self.capacity
    }

    /// Stage births for the next [`Self::update`]. Births beyond the
    /// capacity, or beyond the room the survivors leave, are dropped there.
    pub fn emit(&mut self, spawns: &[Spawn]) {
        let room = self.capacity as usize - self.pending.len().min(self.capacity as usize);
        self.pending.extend_from_slice(&spawns[..spawns.len().min(room)]);
    }

    /// Replace the definition from the next update on.
    pub fn set_definition(&self, queue: &wgpu::Queue, definition: &Definition) {
        gfx::churn::queue_write();
        queue.write_buffer(&self.definition, 0, bytemuck::bytes_of(definition));
    }

    /// [`Self::set_definition`] through a submission's upload arena: the
    /// bytes join its one staged write and are copied here in encoder
    /// order, with no queue write of their own.
    pub fn set_definition_staged(&self, uploads: &mut gfx::ring::EncoderUploads<'_>, definition: &Definition) {
        uploads.write(&self.definition, 0, bytemuck::bytes_of(definition));
    }

    /// One step of `dt` seconds: age, kill, integrate and evaluate, compact,
    /// then the staged births. The step and births go through the queue,
    /// so one update per submission: a second would overwrite them.
    pub fn update(&mut self, compute: &ParticleCompute, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, dt: f32) {
        self.record(compute, queue, encoder, dt, 0);
    }

    /// The staged births become the whole system: no particle survives,
    /// and each birth is evaluated at its own [`Spawn::age`], not aged. A
    /// mirror of particles another simulation owns (the guest's), drawn
    /// as they are this frame (docs/graphics/retire-d3d-r2.md, "R2's
    /// particle mirror"). One per submission, as [`Self::update`].
    pub fn mirror(&mut self, compute: &ParticleCompute, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder) {
        self.record(compute, queue, encoder, 0.0, 1);
    }

    /// [`Self::mirror`] with the step and births staged in a submission's
    /// upload arena and copied in encoder order, ahead of the kernels: no
    /// queue write per system (docs/engine/native-render/objects/native-particles.md,
    /// "The frame graph's particle stage").
    pub fn mirror_staged(&mut self, compute: &ParticleCompute, uploads: &mut gfx::ring::EncoderUploads<'_>) {
        self.stage_mirror(uploads);
        self.dispatch(compute, uploads.encoder);
    }

    /// [`Self::mirror_staged`]'s copies alone: the step and births staged
    /// in encoder order, and no kernel recorded; the next dispatch is the
    /// mirror kernel alone, sized for the births. The frame graph stages
    /// every system of a view first, then runs the kernels of all of them
    /// in one pass with [`Self::dispatch_all`]: a copy between two systems'
    /// kernels ends the compute pass (a blit encoder on Metal), and on a
    /// tile GPU each compute pass has a fixed cost; a pass per system was
    /// most of the particle stage's GPU time
    /// (docs/engine/native-render/notes/2026-12-03-gpu-stage-times.md).
    pub fn stage_mirror(&mut self, uploads: &mut gfx::ring::EncoderUploads<'_>) {
        let step = self.step_for(0.0, 1);
        self.mirroring = Some(step.spawns);
        uploads.write(&self.step, 0, bytemuck::bytes_of(&step));
        if !self.pending.is_empty() {
            uploads.write(&self.spawns, 0, bytemuck::cast_slice(&self.pending));
            self.pending.clear();
        }
    }

    /// The kernels of every system, in one compute pass, in the order given:
    /// each system's dispatches are the ones [`Self::mirror_staged`]
    /// records (a staged mirror's one kernel), and the systems share no
    /// buffer, so they need no barrier between them. Returns what was
    /// recorded.
    pub fn dispatch_all<'a>(
        systems: impl IntoIterator<Item = &'a mut GpuParticles>,
        compute: &ParticleCompute,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Recorded {
        let mut recorded = Recorded::default();
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("particle update"), timestamp_writes: gfx::timing::pass_stamps("particle update").compute() });
        recorded.passes = 1;
        for system in systems {
            recorded.dispatches += system.dispatch_in(compute, &mut pass);
        }
        recorded
    }

    fn step_for(&self, dt: f32, mirror: u32) -> Step {
        Step { dt, spawns: self.pending.len() as u32, capacity: self.capacity, mirror }
    }

    fn record(&mut self, compute: &ParticleCompute, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, dt: f32, mirror: u32) {
        let step = self.step_for(dt, mirror);
        self.mirroring = (mirror != 0).then_some(step.spawns);
        gfx::churn::queue_write();
        queue.write_buffer(&self.step, 0, bytemuck::bytes_of(&step));
        if !self.pending.is_empty() {
            gfx::churn::queue_write();
            queue.write_buffer(&self.spawns, 0, bytemuck::cast_slice(&self.pending));
            self.pending.clear();
        }
        self.dispatch(compute, encoder);
    }

    fn dispatch(&mut self, compute: &ParticleCompute, encoder: &mut wgpu::CommandEncoder) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("particle update"), timestamp_writes: gfx::timing::pass_stamps("particle update").compute() });
        self.dispatch_in(compute, &mut pass);
    }

    /// The step's kernels, recorded into `pass`: update, offsets, scatter;
    /// or for a mirror step the mirror kernel alone, dispatched for its
    /// births (at least one workgroup, which writes the count and the
    /// draw's arguments). Each dispatch is its own usage scope and a pass
    /// runs its dispatches in order, so the scatter's indirect read follows
    /// the offsets kernel's write, and another system's kernels in the same
    /// pass touch none of this one's buffers. On Metal a pass's dispatches
    /// run one after another, so a mirror's one kernel in place of three
    /// is most of a heavy frame's particle stage
    /// (docs/engine/native-render/objects/native-particles.md, "The frame graph's particle stage").
    /// Returns the kernels recorded, as [`Self::kernels`] then reports.
    pub fn dispatch_in(&mut self, compute: &ParticleCompute, pass: &mut wgpu::ComputePass<'_>) -> u32 {
        let from = self.current;
        if let Some(births) = self.mirroring.take() {
            let n = births.min(self.capacity);
            pass.set_pipeline(&compute.mirror);
            pass.set_bind_group(0, &self.mirror[from], &[]);
            pass.dispatch_workgroups(n.div_ceil(WORKGROUP).max(1), 1, 1);
            self.kernels = 1;
            self.current = 1 - from;
            return 1;
        }
        self.kernels = 3;
        pass.set_pipeline(&compute.update);
        pass.set_bind_group(0, &self.update[from], &[]);
        pass.dispatch_workgroups_indirect(&self.args, args::UPDATE);
        pass.set_pipeline(&compute.offsets);
        pass.set_bind_group(0, &self.offsets, &[]);
        pass.dispatch_workgroups(1, 1, 1);
        pass.set_pipeline(&compute.scatter);
        pass.set_bind_group(0, &self.scatter[from], &[]);
        pass.dispatch_workgroups_indirect(&self.args, args::SCATTER);
        self.current = 1 - from;
        3
    }

    /// The kernels the last dispatch recorded: 1 for a mirror, 3 for an
    /// update.
    pub fn kernels(&self) -> u32 {
        self.kernels
    }

    /// The current particles, `capacity` records of which the first
    /// [`Counts::count`] are live.
    pub fn particles(&self) -> &wgpu::Buffer {
        &self.particles[self.current]
    }

    /// The counters ([`Counts`]).
    pub fn counts(&self) -> &wgpu::Buffer {
        &self.state
    }

    /// The indirect arguments; the draw's are at [`args::DRAW`].
    pub fn indirect(&self) -> &wgpu::Buffer {
        &self.args
    }

    fn current(&self) -> usize {
        self.current
    }
}

/// What [`GpuParticles::dispatch_all`] recorded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recorded {
    /// Compute passes begun.
    pub passes: u32,
    /// Compute dispatches.
    pub dispatches: u32,
}

/// How a system's particles blend into the target: one a particle shader
/// template whose pass the draw matches exactly (docs/engine/native-render/objects/native-particles.md,
/// "Templates"). Each is that pass's implementation 0 (vertex shader
/// `particle`): its pixel program, render states and colour mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Blend {
    /// `particle_alpha_blend` (`effect_shader_alphablend`): `SRCALPHA`,
    /// `INVSRCALPHA`, alpha test greater than 1.
    Alpha,
    /// `particle_additive` (`effect_shader_additive`): `SRCALPHA`, `ONE`.
    Additive,
    /// `particle_alpha_multiply_add` (`effect_shader_alpha_multiply_add`):
    /// the final combiner's colour times the vertex colour's alpha, then
    /// `ONE`, `INVSRCALPHA`, alpha test greater than 1.
    MultiplyAdd,
    /// `particle_alpha_test_no_lighting_fixed_for_glass`
    /// (`particle_alphatest_fixed_for_glass`): the colour times its own
    /// alpha, then `ONE`, `INVSRCALPHA`, alpha written too.
    Glass,
    /// `particle_additive_tint` (`effect_shader_additive_tint`): the
    /// sprite's fourth power blended to the sprite by the colour, mixed
    /// with the sprite times the colour by the `prt3`'s colour 0 alpha
    /// (`Look::tint_mix`, the final combiner's `c0.a`), alpha the
    /// sprite's times the colour's; then `SRCALPHA`, `ONE`.
    AdditiveTint,
    /// `particle_alpha_test_no_lighting` (`particle_alphatest`): the
    /// colour times its own alpha, written unblended (`ALPHABLENDENABLE`
    /// 0), RGB, alpha test greater than 0, depth written. The pass sets no
    /// `ALPHAREF`; every disc pass that sets one restores it to 0
    /// (docs/engine/native-render/objects/native-particles.md, "Templates"). Its
    /// `SAMPLEALPHA` (`0x110`) acts only on a multisampled target.
    AlphaTest,
    /// `particle_alpha_blend_tint` (`effect_shader_alphablend_tint`):
    /// [`Blend::AdditiveTint`]'s four stages with the final combiner `r0`
    /// alone (`tint_mix` 0), then `SRCALPHA`, `INVSRCALPHA`, alpha test
    /// greater than 1.
    AlphaTint,
    /// `particle_alpha_blend_distortion` (`effect_shader_alphablend_distortion`):
    /// the frame (engine texture 23) read at the corner's screen pixel
    /// offset by the pass's bump matrix times the sprite's `rg`
    /// (`Look::bump`), times the colour, alpha the colour's; then
    /// `SRCALPHA`, `INVSRCALPHA`, alpha test greater than 0.
    Distortion,
}

/// What the final combiner does to the sprite times the colour (`s`):
/// the pixel programs differ only there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    /// `rgb = s.rgb`, `a = s.a`.
    Plain,
    /// `rgb = s.rgb * colour.a` (`t0.rgb * v1.a`), `a = s.a`.
    ColourAlpha,
    /// `rgb = s.rgb * s.a` (`r0.rgb * r0.a`), `a = s.a`.
    OwnAlpha,
    /// `particle_additive_tint`'s four stages and final combiner: with
    /// `t` the sprite and `v` the colour, `rgb = c0.a (t v) + (1 - c0.a)
    /// ((1 - v) t^4 + v t)`, `a = t.a v.a`.
    TintMix,
    /// `particle_alpha_blend_distortion`'s bump-mapped frame read, `rgb =
    /// frame.rgb v.rgb`, `a = v.a` ([`DrawPlan::frame`]).
    Distortion,
}

/// A blend's pipeline: D3D's `SRCBLEND`/`DESTBLEND`/`BLENDOP` on colour
/// and alpha alike (none with `ALPHABLENDENABLE` 0), `COLORWRITEENABLE`,
/// the program, `ALPHATESTENABLE` with its `ALPHAREF` (`ALPHAFUNC`
/// greater) and `ZWRITEENABLE`. Every one has `CULLMODE` none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawPlan {
    pub blend: Option<wgpu::BlendState>,
    pub write_mask: wgpu::ColorWrites,
    pub program: Program,
    /// The `ALPHAREF` the fragment tests greater than, or no test.
    pub alpha_test: Option<u8>,
    pub depth_write: bool,
    /// The fragment entry points (particle_draw.wgsl): `[fs, fs_w]`, the
    /// W-buffered one second.
    pub fragments: [&'static str; 2],
}

impl DrawPlan {
    /// The draw reads the frame as it was before the pass (the frame copy
    /// at binding 9): the distortion pass's.
    pub fn frame(&self) -> bool {
        self.program == Program::Distortion
    }
}

impl Blend {
    pub const ALL: [Blend; 8] = [
        Blend::Alpha,
        Blend::Additive,
        Blend::MultiplyAdd,
        Blend::Glass,
        Blend::AdditiveTint,
        Blend::AlphaTest,
        Blend::AlphaTint,
        Blend::Distortion,
    ];

    /// The pipeline the draw builds for this blend.
    pub fn plan(self) -> DrawPlan {
        use wgpu::{BlendFactor as F, ColorWrites as W};
        let add = |src_factor, dst_factor| {
            let c = wgpu::BlendComponent { src_factor, dst_factor, operation: wgpu::BlendOperation::Add };
            Some(wgpu::BlendState { color: c, alpha: c })
        };
        let (blend, write_mask, program, alpha_test, depth_write, fragments) = match self {
            Blend::Alpha => {
                (add(F::SrcAlpha, F::OneMinusSrcAlpha), W::COLOR, Program::Plain, Some(1), false, ["fs_tested", "fs_w_tested"])
            }
            Blend::Additive => (add(F::SrcAlpha, F::One), W::COLOR, Program::Plain, None, false, ["fs", "fs_w"]),
            Blend::MultiplyAdd => (
                add(F::One, F::OneMinusSrcAlpha),
                W::COLOR,
                Program::ColourAlpha,
                Some(1),
                false,
                ["fs_colour_alpha_tested", "fs_w_colour_alpha_tested"],
            ),
            Blend::Glass => {
                (add(F::One, F::OneMinusSrcAlpha), W::ALL, Program::OwnAlpha, None, false, ["fs_own_alpha", "fs_w_own_alpha"])
            }
            Blend::AdditiveTint => (
                add(F::SrcAlpha, F::One),
                W::COLOR,
                Program::TintMix,
                None,
                false,
                ["fs_additive_tint", "fs_w_additive_tint"],
            ),
            Blend::AlphaTest => (
                None,
                W::COLOR,
                Program::OwnAlpha,
                Some(0),
                true,
                ["fs_own_alpha_tested_zero", "fs_w_own_alpha_tested_zero"],
            ),
            Blend::AlphaTint => (
                add(F::SrcAlpha, F::OneMinusSrcAlpha),
                W::COLOR,
                Program::TintMix,
                Some(1),
                false,
                ["fs_tint_tested", "fs_w_tint_tested"],
            ),
            Blend::Distortion => (
                add(F::SrcAlpha, F::OneMinusSrcAlpha),
                W::COLOR,
                Program::Distortion,
                Some(0),
                false,
                ["fs_distortion", "fs_w_distortion"],
            ),
        };
        DrawPlan { blend, write_mask, program, alpha_test, depth_write, fragments }
    }
}

/// The draw pipeline for one target format and blend.
pub struct ParticleDraw {
    pipeline: wgpu::RenderPipeline,
    /// The same draw with its depth from the vertex stage
    /// ([`crate::particle_system::early_depth`]), where the blend does not
    /// write depth: no `frag_depth`, so the GPU may test depth before the
    /// fragment shader runs. Its layout differs (the view is read by the
    /// vertex stage alone), so it has bind groups of its own.
    early: Option<wgpu::RenderPipeline>,
    /// The pipeline reads the frame copy ([`DrawPlan::frame`]).
    frame: bool,
    /// The lit draw: the sun and the smoke's shadow on the colour
    /// ([`ParticleDraw::w_buffered_lit`]), with their bindings.
    lit: bool,
    /// The soft draw ([`ParticleDraw::w_buffered_soft`]): it reads the
    /// scene's depth (binding 17) and draws in a pass that holds the depth
    /// attachment read-only.
    soft: bool,
}

/// The soft entry of a draw's non-W fragment entry (`particle_draw.wgsl`,
/// the `*_soft` entries), lit names included; `None` for a blend with none
/// (one that writes depth, [`DrawPlan::depth_write`]).
pub fn soft_fragment(entry: &str) -> Option<&'static str> {
    Some(match entry {
        "fs" => "fs_soft",
        "fs_tested" => "fs_tested_soft",
        "fs_colour_alpha_tested" => "fs_colour_alpha_tested_soft",
        "fs_own_alpha" => "fs_own_alpha_soft",
        "fs_additive_tint" => "fs_additive_tint_soft",
        "fs_tint_tested" => "fs_tint_tested_soft",
        "fs_distortion" => "fs_distortion_soft",
        "fs_lit_tested" => "fs_lit_tested_soft",
        "fs_lit_colour_alpha_tested" => "fs_lit_colour_alpha_tested_soft",
        "fs_lit_tint_tested" => "fs_lit_tint_tested_soft",
        _ => return None,
    })
}

/// Whether a system of `blend` draws soft under the Soft Particles row:
/// every blend but the one that writes depth (`particle_alphatest`), whose
/// pass must write the depth attachment and is drawn hard.
pub fn soft_blend(blend: Blend) -> bool {
    !blend.plan().depth_write
}

/// A system's draw bindings: its two particle buffers, the view and the
/// sprite texture.
pub struct DrawBinding {
    groups: [wgpu::BindGroup; 2],
    early: Option<[wgpu::BindGroup; 2]>,
}

impl ParticleDraw {
    /// `depth`: the pass's depth format, tested (less-equal), written only
    /// by a blend whose pass writes it ([`DrawPlan::depth_write`]).
    pub fn new(device: &wgpu::Device, color: wgpu::TextureFormat, depth: Option<wgpu::TextureFormat>, blend: Blend) -> Self {
        Self::with_fragment(device, color, depth, blend, false, wgpu::StencilState::default(), false)
    }

    /// The draw into a guest W-buffer of `depth`'s format: the depth each
    /// fragment tests (less-equal) and, for a blend that writes depth,
    /// stores is its W-buffer value
    /// from the view's `w_row` and `depth` ([`crate::particle_system::View`]),
    /// not the clip's z (docs/graphics/retire-d3d-r2.md, "R2's particle
    /// mirror").
    pub fn w_buffered(device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat, blend: Blend) -> Self {
        Self::with_fragment(device, color, Some(depth), blend, true, wgpu::StencilState::default(), false)
    }

    /// [`ParticleDraw::w_buffered`] lit by the live sun when `lit` and the
    /// blend is one the sun lights (`crate::particle_light::lit_blend`):
    /// the `fs_lit_*` entries, which bind the sun, the uniform and the
    /// smoke's opacity map besides (`crate::particle_light::bindings`).
    /// Unlit, it is [`ParticleDraw::w_buffered`].
    pub fn w_buffered_lit(device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat, blend: Blend, lit: bool) -> Self {
        Self::w_buffered_soft(device, color, depth, blend, lit, false)
    }

    /// [`ParticleDraw::w_buffered_lit`], soft when `soft` and the blend
    /// draws soft ([`soft_blend`]): the `*_soft` entries
    /// ([`soft_fragment`]), which read the scene's depth at binding 17 and
    /// fade by it (docs/engine/native-render/objects/native-particles.md,
    /// "Soft particles"). The main pipeline tests no depth on the
    /// attachment (the fade drops what is behind); the early one
    /// (`vs_early`) tests it as before. The pass must hold the depth
    /// attachment read-only ([`ParticleDraw::soft`]).
    pub fn w_buffered_soft(
        device: &wgpu::Device,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        blend: Blend,
        lit: bool,
        soft: bool,
    ) -> Self {
        let lit = lit && crate::particle_light::lit_blend(blend);
        let soft = soft && soft_blend(blend);
        Self::build(device, color, Some(depth), blend, true, wgpu::StencilState::default(), lit, soft)
    }

    /// [`ParticleDraw::w_buffered`] under `stencil`, the guest draw's
    /// (`fog_gpu::layer_stencil`); the pass sets its reference.
    pub fn w_buffered_stencil(
        device: &wgpu::Device,
        color: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        blend: Blend,
        stencil: wgpu::StencilState,
    ) -> Self {
        Self::with_fragment(device, color, Some(depth), blend, true, stencil, false)
    }

    fn with_fragment(
        device: &wgpu::Device,
        color: wgpu::TextureFormat,
        depth: Option<wgpu::TextureFormat>,
        blend: Blend,
        w_buffered: bool,
        stencil: wgpu::StencilState,
        lit: bool,
    ) -> Self {
        Self::build(device, color, depth, blend, w_buffered, stencil, lit, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        device: &wgpu::Device,
        color: wgpu::TextureFormat,
        depth: Option<wgpu::TextureFormat>,
        blend: Blend,
        w_buffered: bool,
        stencil: wgpu::StencilState,
        lit: bool,
        soft: bool,
    ) -> Self {
        let module = draw_module(device, "particle draw");
        let mut plan = blend.plan();
        if lit {
            plan.fragments = plan.fragments.map(crate::particle_light::lit_fragment);
        }
        // The soft entry, where the draw is W-buffered on a depth target and
        // the blend has one.
        let soft_entry = soft
            .then(|| soft_fragment(plan.fragments[0]))
            .flatten()
            .filter(|_| w_buffered && depth.is_some() && !plan.depth_write);
        let compare = |tested: bool| if tested { wgpu::CompareFunction::LessEqual } else { wgpu::CompareFunction::Always };
        let build = |vertex: &str, fragment: &str, tested: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("particle draw"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
                depth_stencil: depth.map(|format| wgpu::DepthStencilState {
                    format,
                    depth_write_enabled: Some(plan.depth_write),
                    depth_compare: Some(compare(tested)),
                    stencil: stencil.clone(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: color,
                        blend: plan.blend,
                        write_mask: plan.write_mask,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        if let Some(entry) = soft_entry {
            // Soft: the fade drops what is behind the scene's surface, so
            // the main pipeline tests nothing on the attachment; the early
            // one keeps the test, its W in the clip z.
            let pipeline = build("vs_soft", entry, false);
            let early = Some(build("vs_early_soft", entry, true));
            return Self { pipeline, early, frame: plan.frame(), lit, soft: true };
        }
        let pipeline = build("vs", plan.fragments[usize::from(w_buffered)], true);
        // The depth-less fragment entry, with the depth in the vertex's
        // clip z, for a blend that only tests (a written depth stays the
        // fragment's).
        let early = (w_buffered && depth.is_some() && !plan.depth_write).then(|| build("vs_early", plan.fragments[0], true));
        Self { pipeline, early, frame: plan.frame(), lit, soft: false }
    }

    /// Whether the draw is the soft one: it binds the scene's depth
    /// ([`ParticleDraw::bind_soft`]) and its pass holds the depth attachment
    /// read-only.
    pub fn soft(&self) -> bool {
        self.soft
    }

    /// Bind `system` for drawing with `view` (a [`crate::particle_system::View`]
    /// uniform), its sprite texture and its definition (whose `look` the
    /// draw reads).
    pub fn bind(
        &self,
        device: &wgpu::Device,
        system: &GpuParticles,
        view: &wgpu::Buffer,
        texture: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> DrawBinding {
        self.bind_frame(device, system, view, texture, sampler, None, None)
    }

    /// Whether the draw is the lit one, which binds
    /// `crate::particle_light::LitResources`.
    pub fn lit(&self) -> bool {
        self.lit
    }

    /// [`ParticleDraw::bind`] with the frame copy a distortion draw reads
    /// ([`DrawPlan::frame`]; other draws take none, and a distortion draw
    /// without one is a bug: it panics), and the lit draw's resources
    /// ([`ParticleDraw::lit`]; a lit draw without them panics, an unlit one
    /// ignores them).
    pub fn bind_frame(
        &self,
        device: &wgpu::Device,
        system: &GpuParticles,
        view: &wgpu::Buffer,
        texture: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        frame: Option<&wgpu::TextureView>,
        light: Option<&crate::particle_light::LitResources>,
    ) -> DrawBinding {
        self.bind_soft(device, system, view, texture, sampler, frame, light, None)
    }

    /// [`ParticleDraw::bind_frame`] with the depths a soft draw reads: the
    /// scene's (a depth-only view of the pass's depth attachment) and the
    /// transparent surfaces' (`crate::surface_depth`; with none drawn, any
    /// depth texture, which the draw then does not read). A soft draw
    /// without them is a bug: it panics; another ignores them.
    #[allow(clippy::too_many_arguments)]
    pub fn bind_soft(
        &self,
        device: &wgpu::Device,
        system: &GpuParticles,
        view: &wgpu::Buffer,
        texture: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        frame: Option<&wgpu::TextureView>,
        light: Option<&crate::particle_light::LitResources>,
        depth: Option<(&wgpu::TextureView, &wgpu::TextureView)>,
    ) -> DrawBinding {
        let frame = self.frame.then(|| frame.expect("a distortion draw binds the frame copy"));
        let light = self.lit.then(|| light.expect("a lit draw binds the sun and the smoke"));
        let depth = self.soft.then(|| depth.expect("a soft draw binds the scene's and the surfaces' depths"));
        let groups = |pipeline: &wgpu::RenderPipeline| {
            let layout = pipeline.get_bind_group_layout(0);
            [0, 1].map(|i: usize| {
                let mut entries = vec![
                    wgpu::BindGroupEntry { binding: 0, resource: system.particles[i].as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: view.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(texture) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(sampler) },
                    wgpu::BindGroupEntry { binding: 8, resource: system.definition.as_entire_binding() },
                ];
                if let Some(frame) = frame {
                    entries.push(wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::TextureView(frame) });
                }
                if let Some(light) = light {
                    entries.extend(light.entries());
                }
                if let Some((scene, surfaces)) = depth {
                    entries.push(wgpu::BindGroupEntry { binding: 17, resource: wgpu::BindingResource::TextureView(scene) });
                    entries.push(wgpu::BindGroupEntry { binding: 18, resource: wgpu::BindingResource::TextureView(surfaces) });
                }
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("particle draw"),
                    layout: &layout,
                    entries: &entries,
                })
            })
        };
        let early = self.early.as_ref().map(groups);
        DrawBinding { groups: groups(&self.pipeline), early }
    }

    /// The draw entry: the system's current particles into the open pass,
    /// one `draw_indirect` whose instance count the last update wrote.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, system: &GpuParticles, binding: &DrawBinding) {
        self.draw_with(pass, system, binding, false);
    }

    /// [`ParticleDraw::draw`], with the depth from the vertex stage when
    /// `early` and the draw has that pipeline (a blend that writes no
    /// depth, built W-buffered). The caller decides by
    /// [`crate::particle_system::early_depth`].
    pub fn draw_with(&self, pass: &mut wgpu::RenderPass<'_>, system: &GpuParticles, binding: &DrawBinding, early: bool) {
        match (early, &self.early, &binding.early) {
            (true, Some(pipeline), Some(groups)) => {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &groups[system.current()], &[]);
            }
            _ => {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &binding.groups[system.current()], &[]);
            }
        }
        pass.draw_indirect(system.indirect(), args::DRAW);
    }
}
