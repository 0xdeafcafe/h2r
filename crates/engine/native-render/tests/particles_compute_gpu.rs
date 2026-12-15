//! GPU particle systems on a headless device (skips without an adapter;
//! docs/engine/native-render/objects/native-particles.md, "GPU particle systems"). An invented
//! system runs on the GPU and on the CPU reference evaluator
//! ([`reference`], test-only) for forty frames, more than a workgroup of
//! particles dying across blocks; every frame's buffer equals the
//! reference's in order within float tolerance. A dead particle is
//! compacted out, births past the capacity are dropped, and the draw's
//! instance count is the one the GPU wrote: a stale record beyond it is
//! not drawn.
#![cfg(feature = "gpu")]

#[path = "particles_compute_gpu/reference.rs"]
mod reference;

use native_render::particle_compute::{Blend, GpuParticles, ParticleCompute, ParticleDraw};
use native_render::particle_system::{
    ColourProperty, Counts, Definition, GRADIENT, Held, Input, Look, NO_INPUT, Particle, Property, Spawn, Sprite, View,
    args, flag, modifier, orientation, pack,
};

const DT: f32 = 1.0 / 60.0;

fn read(ctx: &gfx::GfxContext, buffer: &wgpu::Buffer, size: u64) -> Vec<u8> {
    let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    enc.copy_buffer_to_buffer(buffer, 0, &staging, 0, size);
    ctx.queue.submit([enc.finish()]);
    staging.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    staging.slice(..).get_mapped_range().unwrap().to_vec()
}

fn counts(ctx: &gfx::GfxContext, s: &GpuParticles) -> Counts {
    *bytemuck::from_bytes(&read(ctx, s.counts(), size_of::<Counts>() as u64))
}

fn particles(ctx: &gfx::GfxContext, s: &GpuParticles, n: u32) -> Vec<Particle> {
    let bytes = read(ctx, s.particles(), u64::from(n.max(1)) * size_of::<Particle>() as u64);
    bytemuck::cast_slice(&bytes)[..n as usize].to_vec()
}

/// The whole indirect-arguments buffer: the next update's dispatch, the
/// scatter's, the draw's.
fn indirect_words(ctx: &gfx::GfxContext, s: &GpuParticles) -> Vec<u32> {
    bytemuck::cast_slice(&read(ctx, s.indirect(), args::BYTES)).to_vec()
}

fn draw_args(ctx: &gfx::GfxContext, s: &GpuParticles) -> [u32; 4] {
    let bytes = read(ctx, s.indirect(), args::BYTES);
    let words: &[u32] = bytemuck::cast_slice(&bytes);
    let at = (args::DRAW / 4) as usize;
    [words[at], words[at + 1], words[at + 2], words[at + 3]]
}

fn step(ctx: &gfx::GfxContext, compute: &ParticleCompute, s: &mut GpuParticles) {
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    s.update(compute, &ctx.queue, &mut enc, DT);
    ctx.queue.submit([enc.finish()]);
}

/// A small deterministic generator for the invented data.
struct Lcg(u64);
impl Lcg {
    fn u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as u32
    }
    fn unit(&mut self) -> f32 {
        (self.u32() >> 8) as f32 / (1u32 << 23) as f32
    }
}

fn curve(f: impl Fn(f32) -> f32) -> [f32; 16] {
    std::array::from_fn(|i| f(i as f32 / 15.0))
}

/// Every evaluation path: random sequence, frame blend, flips, the
/// particle's tint, spin, mapped and modified properties, a ranged colour,
/// the spin phase (guest input 11) wrapping both ways, and two held guest
/// inputs (slots 3 and 8 of `Spawn::guest`: inputs 7 and 13).
fn invented() -> (Definition, Vec<Sprite>) {
    let sprites: Vec<Sprite> = (0..12)
        .map(|i| {
            let (u0, v0) = ((i % 4) as f32 * 0.25, (i / 4) as f32 * 0.25);
            let (w, h) = (0.25 - 0.01 * (i % 3) as f32, 0.2 + 0.015 * (i % 5) as f32);
            Sprite { window: [u0, u0 + w, v0, v0 + h], registration: [0.4 + 0.02 * i as f32, 0.55], _pad: [4.0, 0.0] }
        })
        .collect();
    let mut rotation = Property::curve(Input::Random0, curve(|x| x));
    rotation.range = Input::Random1 as u32;
    rotation.curve_hi = pack(curve(|x| 1.0 - 0.5 * x));
    rotation.map = 1;
    rotation.lo = -0.5;
    rotation.hi = 0.5;
    rotation.modifier_input = Input::Spin as u32;
    rotation.modifier = modifier::ADD;
    let mut alpha = Property::curve(Input::Life, curve(|x| 1.0 - x * x));
    alpha.modifier_input = Input::Random2 as u32;
    alpha.modifier = modifier::MULTIPLY;
    let mut size = Property::curve(Input::Life, curve(|x| 0.2 + 0.8 * x));
    size.range = Input::Held1 as u32;
    size.curve_hi = pack(curve(|x| 0.5 + 0.25 * x));
    size.modifier_input = Input::Random3 as u32;
    size.modifier = modifier::ADD;
    let frame = Property::curve(Input::Life, curve(|x| x));
    let colour = ColourProperty {
        input: Input::Life as u32,
        range: Input::Random0 as u32,
        modifier_input: Input::Held0 as u32,
        modifier: modifier::MULTIPLY,
        curve_lo: pack(curve(|x| x)),
        curve_hi: pack(curve(|x| 1.0 - x)),
        gradient: std::array::from_fn(|i| {
            let t = i as f32 / (GRADIENT - 1) as f32;
            [1.0 - t, 0.3 + 0.5 * t, t * t, 0.0]
        }),
    };
    let definition = Definition {
        flags: flag::FLIP_U | flag::FLIP_V | flag::RANDOM_SEQUENCE | flag::PARTICLE_TINT | flag::SPIN,
        sequence_first: 0,
        sequence_pick: 3,
        frames: 4,
        sequences: 3,
        angle_scale: std::f32::consts::TAU,
        spin: 0.25,
        size_scale: 1.5,
        tint: [0.9, 1.0, 0.8, 0.6],
        gravity: [0.0, 0.0, -4.9],
        drag: 0.3,
        fixed_window: [0.0; 4],
        fixed_corners: [0.0; 4],
        rotation,
        alpha,
        size,
        frame,
        colour,
        look: Look::default(),
        held: Held { lanes: [3, 8, NO_INPUT, NO_INPUT], ..Held::default() },
    };
    (definition, sprites)
}

/// Lifetimes half a step off a multiple of it, so death never hangs on
/// the last bit of the accumulated age.
fn spawns(rng: &mut Lcg, first: u32, n: u32) -> Vec<Spawn> {
    (first..first + n)
        .map(|id| Spawn {
            position: [rng.unit() * 8.0 - 4.0, rng.unit() * 8.0 - 4.0, rng.unit() * 2.0],
            lifetime: (3 + rng.u32() % 36) as f32 * DT + 0.5 * DT,
            velocity: [rng.unit() * 2.0 - 1.0, rng.unit() * 2.0 - 1.0, rng.unit() * 3.0],
            id,
            random: [rng.unit(), rng.unit(), rng.unit(), rng.unit()],
            words: rng.u32(),
            tint: rng.u32() & 0x00ff_ffff,
            // Phases either side of zero, turning either way.
            spin: rng.unit() * 4.0 - 2.0,
            spin_rate: rng.unit() * 6.0 - 3.0,
            axis: [rng.unit() - 0.5, rng.unit() - 0.5, rng.unit()],
            guest: std::array::from_fn(|_| rng.unit()),
            ..Default::default()
        })
        .collect()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-3 + 1e-4 * a.abs().max(b.abs())
}

fn close4(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(&b).all(|(&x, &y)| close(x, y))
}

fn colour_close(a: u32, b: u32) -> bool {
    a.to_le_bytes().iter().zip(b.to_le_bytes()).all(|(&x, y)| x.abs_diff(y) <= 1)
}

#[test]
fn the_compute_update_equals_the_cpu_reference_over_forty_frames() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let (definition, sprites) = invented();
    let compute = ParticleCompute::new(&ctx.device);
    let mut gpu = GpuParticles::new(&ctx.device, &compute, &definition, &sprites, 1024).unwrap();
    let mut cpu = reference::System { definition, sprites, capacity: 1024, particles: Vec::new() };
    let mut rng = Lcg(0x5eed);
    let (mut next_id, mut edges, mut compared, mut most) = (0, 0, 0, 0);
    let mut died = false;
    for frame in 0..40 {
        let n = if frame == 0 { 300 } else { 17 };
        let born = spawns(&mut rng, next_id, n);
        next_id += n;
        gpu.emit(&born);
        step(&ctx, &compute, &mut gpu);
        let before = cpu.particles.len();
        let near = cpu.step(&born, DT);
        died |= cpu.particles.len() < before + born.len();
        most = most.max(cpu.particles.len());

        let c = counts(&ctx, &gpu);
        assert_eq!(c.count as usize, cpu.particles.len(), "frame {frame}: live count");
        assert_eq!(draw_args(&ctx, &gpu), [6, c.count, 0, 0], "frame {frame}: the draw's arguments");
        let got = particles(&ctx, &gpu, c.count);
        for (i, (g, (want, edge))) in got.iter().zip(cpu.particles.iter().zip(&near)).enumerate() {
            let at = format!("frame {frame}, slot {i}, id {}", want.id);
            assert_eq!(g.id, want.id, "{at}: order");
            assert!(close(g.age, want.age), "{at}: age {} vs {}", g.age, want.age);
            for k in 0..3 {
                assert!(close(g.position[k], want.position[k]), "{at}: position {:?} vs {:?}", g.position, want.position);
                assert!(close(g.velocity[k], want.velocity[k]), "{at}: velocity {:?} vs {:?}", g.velocity, want.velocity);
            }
            assert!(colour_close(g.colour, want.colour), "{at}: colour {:08x} vs {:08x}", g.colour, want.colour);
            assert!(close(g.size, want.size), "{at}: size {} vs {}", g.size, want.size);
            assert!(close(g.spin, want.spin), "{at}: spin {} vs {}", g.spin, want.spin);
            assert_eq!(g.axis, want.axis, "{at}: the birth's axis, carried as it is");
            assert_eq!(g.held, want.held, "{at}: the held guest inputs, carried as they are");
            if *edge {
                edges += 1;
                continue;
            }
            assert!(close(g.rotation, want.rotation), "{at}: rotation {} vs {}", g.rotation, want.rotation);
            assert!(close4(g.window, want.window), "{at}: window {:?} vs {:?}", g.window, want.window);
            assert!(close4(g.next_window, want.next_window), "{at}: next window {:?} vs {:?}", g.next_window, want.next_window);
            assert!(close4(g.corners, want.corners), "{at}: corners {:?} vs {:?}", g.corners, want.corners);
            assert!(close(g.blend, want.blend), "{at}: blend {} vs {}", g.blend, want.blend);
            compared += 1;
        }
    }
    assert!(died, "particles died along the way");
    assert!(most > 256, "more than one workgroup of particles: {most}");
    assert!(edges * 100 < compared, "frame and spin edges skipped: {edges} of {compared}");
}

/// No bitmap, no curves: the definition's window and white, unit size.
fn plain() -> Definition {
    let (mut d, _) = invented();
    d.flags = flag::FIXED_WINDOW;
    d.fixed_window = [0.0, 1.0, 0.0, 1.0];
    d.fixed_corners = [-1.0, -1.0, 1.0, 1.0];
    d.frames = 0;
    d.sequences = 0;
    d.tint = [1.0; 4];
    d.gravity = [0.0; 3];
    d.drag = 0.0;
    d.rotation = Property::constant(0.0);
    d.alpha = Property::constant(1.0);
    d.size = Property::constant(1.0);
    d.size_scale = 0.25;
    d.colour.input = Input::Zero as u32;
    d.colour.range = Input::Zero as u32;
    d.colour.gradient = [[1.0, 0.0, 0.0, 0.0]; GRADIENT];
    d
}

fn at(position: [f32; 3], lifetime: f32, id: u32) -> Spawn {
    Spawn { position, lifetime, id, ..Default::default() }
}

#[test]
fn a_dead_particle_is_compacted_out_and_births_past_capacity_drop() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let compute = ParticleCompute::new(&ctx.device);
    let mut s = GpuParticles::new(&ctx.device, &compute, &plain(), &[], 8).unwrap();
    s.emit(&[at([0.0; 3], 0.5 * DT, 7), at([0.0; 3], 10.0, 8), at([0.0; 3], 10.0, 9)]);
    step(&ctx, &compute, &mut s);
    let ids = |s: &GpuParticles| particles(&ctx, s, counts(&ctx, s).count).iter().map(|p| p.id).collect::<Vec<_>>();
    assert_eq!(ids(&s), [7, 8, 9], "born in order, not aged on their first frame");
    step(&ctx, &compute, &mut s);
    assert_eq!(ids(&s), [8, 9], "7 outlived its half step and is gone");
    assert_eq!(counts(&ctx, &s), Counts { count: 2, old: 3, alive: 2, spawned: 0 });

    let burst: Vec<_> = (0..10).map(|i| at([0.0; 3], 10.0, 100 + i)).collect();
    s.emit(&burst);
    step(&ctx, &compute, &mut s);
    assert_eq!(ids(&s), [8, 9, 100, 101, 102, 103, 104, 105], "the survivors keep their places; six of ten fit");
    assert_eq!(draw_args(&ctx, &s), [6, 8, 0, 0]);
}

#[test]
fn a_mirror_is_its_births_alone_each_evaluated_at_its_own_age() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let compute = ParticleCompute::new(&ctx.device);
    let mut s = GpuParticles::new(&ctx.device, &compute, &plain(), &[], 8).unwrap();
    s.emit(&[at([0.0; 3], 10.0, 1), at([0.0; 3], 10.0, 2)]);
    step(&ctx, &compute, &mut s);
    assert_eq!(s.kernels(), 3, "an update: update, offsets, scatter");
    // A mirrored frame: the guest's particles as they are, older than
    // their lifetime or not; nothing of the last frame survives.
    s.emit(&[Spawn { age: 2.5, ..at([1.0; 3], 4.0, 3) }, Spawn { age: 9.0, ..at([2.0; 3], 4.0, 4) }]);
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    s.mirror(&compute, &ctx.queue, &mut enc);
    ctx.queue.submit([enc.finish()]);
    let got = particles(&ctx, &s, counts(&ctx, &s).count);
    assert_eq!(got.iter().map(|p| p.id).collect::<Vec<_>>(), [3, 4], "the births alone, in order");
    assert_eq!(got.iter().map(|p| p.age).collect::<Vec<_>>(), [2.5, 9.0], "each at its own age, not aged");
    assert_eq!(draw_args(&ctx, &s), [6, 2, 0, 0]);
    // A mirror has no survivors to age or compact: one kernel.
    assert_eq!(s.kernels(), 1);
    // An update after a mirror ages the mirrored particles.
    step(&ctx, &compute, &mut s);
    let aged = particles(&ctx, &s, counts(&ctx, &s).count);
    assert_eq!(aged.iter().map(|p| p.id).collect::<Vec<_>>(), [3], "the one past its lifetime dies");
    assert_eq!(aged[0].age, 2.5 + DT);
}

#[test]
fn a_mirror_reused_over_frames_is_each_frames_births_alone() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let compute = ParticleCompute::new(&ctx.device);
    // One system kept, as the frame graph's pool does, in a room larger
    // than the births: each frame's births replace the last frame's whole.
    let mut s = GpuParticles::new(&ctx.device, &compute, &plain(), &[], 16).unwrap();
    for (frame, n) in [5u32, 2, 9, 1, 9].into_iter().enumerate() {
        let births: Vec<_> = (0..n).map(|i| Spawn { age: 0.5, ..at([i as f32; 3], 4.0, 100 * frame as u32 + i) }).collect();
        s.set_definition(&ctx.queue, &plain());
        s.emit(&births);
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        s.mirror(&compute, &ctx.queue, &mut enc);
        ctx.queue.submit([enc.finish()]);
        let got = particles(&ctx, &s, counts(&ctx, &s).count);
        let want: Vec<u32> = (0..n).map(|i| 100 * frame as u32 + i).collect();
        assert_eq!(got.iter().map(|p| p.id).collect::<Vec<_>>(), want, "frame {frame}: its births alone, in order");
        assert!(got.iter().all(|p| p.age == 0.5), "frame {frame}: each at its own age");
        assert_eq!(draw_args(&ctx, &s), [6, n, 0, 0], "frame {frame}: the draw's instances");
    }
}

/// The frame graph's path: each frame's definition, step and births staged
/// in the submission's upload arena and copied in encoder order, then every
/// system's kernels in one shared compute pass. Several systems a frame
/// cost the arena's one queue write, and each system's particles are those
/// the queue-written mirror makes with a pass of its own: the same records
/// byte for byte.
#[test]
fn a_staged_mirror_is_the_queued_one_with_one_queue_write_a_submission() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let compute = ParticleCompute::new(&ctx.device);
    let pool = gfx::ring::UploadPool::default();
    let mut staged: Vec<_> = (0..3).map(|_| GpuParticles::new(&ctx.device, &compute, &plain(), &[], 16).unwrap()).collect();
    let mut queued: Vec<_> = (0..3).map(|_| GpuParticles::new(&ctx.device, &compute, &plain(), &[], 16).unwrap()).collect();
    for (frame, n) in [5u32, 2, 9].into_iter().enumerate() {
        let births = |system: u32| -> Vec<Spawn> {
            (0..n + system).map(|i| Spawn { age: 0.25 * system as f32, ..at([i as f32; 3], 4.0, 1000 * system + 100 * frame as u32 + i) }).collect()
        };
        let arena = pool.begin();
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        let before = gfx::churn::snapshot();
        {
            let mut uploads = gfx::ring::EncoderUploads { arena: &arena, device: &ctx.device, queue: &ctx.queue, encoder: &mut enc };
            for (i, s) in staged.iter_mut().enumerate() {
                s.set_definition_staged(&mut uploads, &plain());
                s.emit(&births(i as u32));
                s.stage_mirror(&mut uploads);
            }
            let mut pass = uploads.encoder.begin_compute_pass(&Default::default());
            for s in staged.iter_mut() {
                s.dispatch_in(&compute, &mut pass);
                assert_eq!(s.kernels(), 1, "a mirror's one kernel");
            }
        }
        let front = arena.upload_commands(&ctx.queue);
        assert_eq!((gfx::churn::snapshot() - before).queue_writes, 1, "frame {frame}: the arena's one write for three systems");
        ctx.queue.submit(front.into_iter().chain([enc.finish()]));
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        for (i, s) in queued.iter_mut().enumerate() {
            s.set_definition(&ctx.queue, &plain());
            s.emit(&births(i as u32));
            s.mirror(&compute, &ctx.queue, &mut enc);
        }
        ctx.queue.submit([enc.finish()]);
        for (i, (a, b)) in staged.iter().zip(&queued).enumerate() {
            let (ca, cb) = (counts(&ctx, a).count, counts(&ctx, b).count);
            assert_eq!(ca, n + i as u32, "frame {frame}, system {i}: its births alone");
            assert_eq!(ca, cb, "frame {frame}, system {i}");
            let (pa, pb) = (particles(&ctx, a, ca), particles(&ctx, b, cb));
            assert_eq!(bytemuck::cast_slice::<Particle, u8>(&pa), bytemuck::cast_slice::<Particle, u8>(&pb), "frame {frame}, system {i}: the same records");
            assert_eq!(draw_args(&ctx, a), draw_args(&ctx, b), "frame {frame}, system {i}");
        }
    }
}

/// The frame's kernels are one compute pass for N systems, whatever N, with
/// the staged copies all before it; each system's particles are those of a
/// pass a system.
#[test]
fn n_staged_systems_run_their_kernels_in_one_compute_pass() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let compute = ParticleCompute::new(&ctx.device);
    let pool = gfx::ring::UploadPool::default();
    for n in [1usize, 5, 50] {
        let mut batched: Vec<_> = (0..n).map(|_| GpuParticles::new(&ctx.device, &compute, &plain(), &[], 16).unwrap()).collect();
        let mut single: Vec<_> = (0..n).map(|_| GpuParticles::new(&ctx.device, &compute, &plain(), &[], 16).unwrap()).collect();
        let births = |i: usize| -> Vec<Spawn> {
            (0..1 + i % 7).map(|k| Spawn { age: 0.5, ..at([k as f32; 3], 4.0, 100 * i as u32 + k as u32) }).collect()
        };
        let arena = pool.begin();
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        let recorded = {
            let mut uploads = gfx::ring::EncoderUploads { arena: &arena, device: &ctx.device, queue: &ctx.queue, encoder: &mut enc };
            for (i, s) in batched.iter_mut().enumerate() {
                s.set_definition_staged(&mut uploads, &plain());
                s.emit(&births(i));
                s.stage_mirror(&mut uploads);
            }
            GpuParticles::dispatch_all(batched.iter_mut(), &compute, uploads.encoder)
        };
        assert_eq!((recorded.passes, recorded.dispatches), (1, n as u32), "{n} systems: one pass, one dispatch each");
        let front = arena.upload_commands(&ctx.queue);
        ctx.queue.submit(front.into_iter().chain([enc.finish()]));
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        for (i, s) in single.iter_mut().enumerate() {
            s.set_definition(&ctx.queue, &plain());
            s.emit(&births(i));
            s.mirror(&compute, &ctx.queue, &mut enc);
        }
        ctx.queue.submit([enc.finish()]);
        for (i, (a, b)) in batched.iter().zip(&single).enumerate() {
            let (ca, cb) = (counts(&ctx, a).count, counts(&ctx, b).count);
            assert_eq!(ca, 1 + (i % 7) as u32, "{n} systems, system {i}: its births");
            assert_eq!(ca, cb);
            let (pa, pb) = (particles(&ctx, a, ca), particles(&ctx, b, cb));
            assert_eq!(bytemuck::cast_slice::<Particle, u8>(&pa), bytemuck::cast_slice::<Particle, u8>(&pb), "{n} systems, system {i}");
            assert_eq!(draw_args(&ctx, a), draw_args(&ctx, b));
        }
    }
}

/// A staged mirror is one births dispatch of `ceil(live / 256)` workgroups
/// and writes the counters and indirect arguments the three kernels write:
/// the same bytes, the same records, over a capacity far above the live
/// count and across a growing and a shrinking system.
#[test]
fn a_staged_mirror_is_one_dispatch_sized_to_its_live_count_and_the_kernels_bytes() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let compute = ParticleCompute::new(&ctx.device);
    let pool = gfx::ring::UploadPool::default();
    let mut staged = GpuParticles::new(&ctx.device, &compute, &plain(), &[], 1024).unwrap();
    let mut queued = GpuParticles::new(&ctx.device, &compute, &plain(), &[], 1024).unwrap();
    // Live counts either side of the workgroup size, a shrink, an empty frame.
    for (frame, n) in [1u32, 255, 256, 257, 600, 3, 0, 1024].into_iter().enumerate() {
        let births: Vec<Spawn> = (0..n).map(|i| Spawn { age: 0.1, ..at([i as f32; 3], 4.0, 100 * frame as u32 + i) }).collect();
        let arena = pool.begin();
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        let recorded = {
            let mut uploads = gfx::ring::EncoderUploads { arena: &arena, device: &ctx.device, queue: &ctx.queue, encoder: &mut enc };
            staged.set_definition_staged(&mut uploads, &plain());
            staged.emit(&births);
            staged.stage_mirror(&mut uploads);
            GpuParticles::dispatch_all([&mut staged], &compute, uploads.encoder)
        };
        assert_eq!((recorded.passes, recorded.dispatches), (1, 1), "frame {frame}: one dispatch for {n} live");
        let front = arena.upload_commands(&ctx.queue);
        ctx.queue.submit(front.into_iter().chain([enc.finish()]));
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        queued.set_definition(&ctx.queue, &plain());
        queued.emit(&births);
        queued.mirror(&compute, &ctx.queue, &mut enc);
        ctx.queue.submit([enc.finish()]);

        assert_eq!(counts(&ctx, &staged), counts(&ctx, &queued), "frame {frame}: the counters");
        assert_eq!(counts(&ctx, &staged).count, n);
        let words = indirect_words(&ctx, &staged);
        assert_eq!(words, indirect_words(&ctx, &queued), "frame {frame}: the indirect arguments");
        assert_eq!(words[0], n.div_ceil(256), "frame {frame}: the next update's size is the live count's, not the capacity's");
        let (a, b) = (particles(&ctx, &staged, n), particles(&ctx, &queued, n));
        assert_eq!(bytemuck::cast_slice::<Particle, u8>(&a), bytemuck::cast_slice::<Particle, u8>(&b), "frame {frame}: the records");
    }
}

#[test]
fn a_mirrored_birth_reads_its_spin_phase_wrapped_and_does_not_turn() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let mut d = plain();
    d.angle_scale = 1.0;
    d.rotation = Property::curve(Input::Spin, curve(|x| x));
    let compute = ParticleCompute::new(&ctx.device);
    let mut s = GpuParticles::new(&ctx.device, &compute, &d, &[], 8).unwrap();
    let turning = |spin: f32, id| Spawn { spin, spin_rate: 100.0, age: 1.0, ..at([0.0; 3], 4.0, id) };
    s.emit(&[turning(1.25, 1), turning(-0.25, 2), turning(0.5, 3)]);
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    s.mirror(&compute, &ctx.queue, &mut enc);
    ctx.queue.submit([enc.finish()]);
    let got = particles(&ctx, &s, counts(&ctx, &s).count);
    let rotation: Vec<f32> = got.iter().map(|p| p.rotation).collect();
    for (r, want) in rotation.iter().zip([0.25, 0.75, 0.5]) {
        assert!(close(*r, want), "input 11 is the phase wrapped to 0..1: {rotation:?}");
    }
    assert_eq!(got.iter().map(|p| p.spin).collect::<Vec<_>>(), [1.25, -0.25, 0.5], "a birth is not turned");
}

#[test]
fn the_draw_count_comes_from_the_gpu_buffer() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    // A row of 64 texels is the copy's 256-byte alignment.
    const SIZE: u32 = 64;
    let compute = ParticleCompute::new(&ctx.device);
    let mut s = GpuParticles::new(&ctx.device, &compute, &plain(), &[], 4).unwrap();
    // A stays; B, to its right, dies at the second step. After the third
    // the current buffer is the one the first scatter wrote, B still in
    // its second slot, one past the count.
    s.emit(&[at([0.0, 0.0, 0.5], 10.0, 1), at([0.75, 0.0, 0.5], 0.5 * DT, 2)]);
    for _ in 0..3 {
        step(&ctx, &compute, &mut s);
    }
    assert_eq!(counts(&ctx, &s).count, 1);
    assert_eq!(draw_args(&ctx, &s), [6, 1, 0, 0]);
    assert_eq!(particles(&ctx, &s, 2)[1].id, 2, "B's stale record is still in the buffer");

    let view = View {
        clip_from_world: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]],
        right: [1.0, 0.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0, 0.0],
        w_row: [0.0; 4],
        depth: [0.0; 4],
        eye: [0.0; 4],
        viewport: [0.0; 4],
        origin: [0.0; 4],
    };
    use wgpu::util::DeviceExt;
    let view = ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::bytes_of(&view),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let texture = |size, usage| {
        ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage,
            view_formats: &[],
        })
    };
    let white = texture(1, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
    ctx.queue.write_texture(
        white.as_image_copy(),
        &[255; 4],
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4), rows_per_image: None },
        wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
    );
    let target = texture(SIZE, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
    let tv = target.create_view(&Default::default());
    let sampler = ctx.device.create_sampler(&Default::default());
    let draw = ParticleDraw::new(&ctx.device, wgpu::TextureFormat::Rgba8Unorm, None, Blend::Alpha);
    let binding = draw.bind(&ctx.device, &s, &view, &white.create_view(&Default::default()), &sampler);
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &tv,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        draw.draw(&mut pass, &s, &binding);
    }
    let out = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(SIZE * SIZE * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    enc.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &out,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE * 4), rows_per_image: Some(SIZE) },
        },
        wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
    );
    ctx.queue.submit([enc.finish()]);
    out.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let px = out.slice(..).get_mapped_range().unwrap().to_vec();
    let pixel = |x: u32, y: u32| {
        let i = ((y * SIZE + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    assert_eq!(pixel(SIZE / 2, SIZE / 2), [255, 0, 0, 255], "A drawn red at the centre");
    assert_eq!(pixel(1, 1), [0, 0, 0, 255], "clear outside A");
    assert_eq!(pixel(56, SIZE / 2), [0, 0, 0, 255], "B, past the GPU's count, not drawn");
}

#[test]
fn every_blend_builds_its_draw_plain_and_w_buffered() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    for blend in Blend::ALL {
        let scope = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let _plain = ParticleDraw::new(&ctx.device, wgpu::TextureFormat::Rgba8Unorm, None, blend);
        let _w = ParticleDraw::w_buffered(
            &ctx.device,
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureFormat::Depth24PlusStencil8,
            blend,
        );
        let error = pollster::block_on(scope.pop());
        assert!(error.is_none(), "{blend:?}: {error:?}");
    }
}

/// One mirrored frame of `spawns` (each a [`plain`] square, 0.25 a side
/// from its centre, red, alpha 1, on a white sprite) drawn with `blend`
/// and `look` over black, the eye at `eye`, clip z half the world's plus
/// a half: the target's side and pixels. `None` without an adapter.
fn drawn(spawns: &[Spawn], blend: Blend, look: Look, eye: [f32; 3]) -> Option<(u32, Vec<u8>)> {
    drawn_over(spawns, blend, Definition { look, ..plain() }, eye, wgpu::Color::BLACK)
}

/// [`drawn`] with its own `definition`, over `clear`.
fn drawn_over(
    spawns: &[Spawn],
    blend: Blend,
    definition: Definition,
    eye: [f32; 3],
    clear: wgpu::Color,
) -> Option<Picture> {
    let ctx = gfx::GfxContext::headless().ok()?;
    const SIZE: u32 = 64;
    let compute = ParticleCompute::new(&ctx.device);
    let mut s = GpuParticles::new(&ctx.device, &compute, &definition, &[], spawns.len() as u32).unwrap();
    s.emit(spawns);
    let view = View {
        clip_from_world: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 0.5, 0.0], [0.0, 0.0, 0.5, 1.0]],
        right: [1.0, 0.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0, 0.0],
        w_row: [0.0; 4],
        depth: [0.0; 4],
        eye: [eye[0], eye[1], eye[2], 1.0],
        viewport: [0.0; 4],
        origin: [0.0; 4],
    };
    use wgpu::util::DeviceExt;
    let view = ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::bytes_of(&view),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let texture = |size, usage| {
        ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage,
            view_formats: &[],
        })
    };
    let white = texture(1, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
    ctx.queue.write_texture(
        white.as_image_copy(),
        &[255; 4],
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4), rows_per_image: None },
        wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
    );
    let target = texture(SIZE, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
    let tv = target.create_view(&Default::default());
    let sampler = ctx.device.create_sampler(&Default::default());
    let draw = ParticleDraw::new(&ctx.device, wgpu::TextureFormat::Rgba8Unorm, None, blend);
    // A distortion draw reads the frame: here a ramp, red 4 x in column x.
    let frame = blend.plan().frame().then(|| {
        let ramp = texture(SIZE, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        let rgba: Vec<u8> =
            (0..SIZE * SIZE).flat_map(|i| [((i % SIZE) * 4) as u8, 0, 0, 255]).collect();
        ctx.queue.write_texture(
            ramp.as_image_copy(),
            &rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE * 4), rows_per_image: None },
            wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
        );
        ramp.create_view(&Default::default())
    });
    let binding =
        draw.bind_frame(&ctx.device, &s, &view, &white.create_view(&Default::default()), &sampler, frame.as_ref(), None);
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    s.mirror(&compute, &ctx.queue, &mut enc);
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &tv,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        draw.draw(&mut pass, &s, &binding);
    }
    let out = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(SIZE * SIZE * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    enc.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &out,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE * 4), rows_per_image: Some(SIZE) },
        },
        wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
    );
    ctx.queue.submit([enc.finish()]);
    out.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let px = out.slice(..).get_mapped_range().unwrap().to_vec();
    Some((SIZE, px))
}

type Picture = (u32, Vec<u8>);

fn pixel((size, px): &Picture, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * size + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}

/// Pixels not black.
fn lit((_, px): &Picture) -> usize {
    px.chunks(4).filter(|p| p[..3] != [0, 0, 0]).count()
}

/// Lit pixels in the middle row.
fn row(p: &Picture) -> usize {
    (0..p.0).filter(|&x| pixel(p, x, p.0 / 2)[0] > 0).count()
}

fn with_axis(axis: [f32; 3]) -> Spawn {
    Spawn { axis, ..at([0.0; 3], 10.0, 1) }
}

/// The eye straight down -z from the particle at the origin.
const EYE: [f32; 3] = [0.0, 0.0, -10.0];

#[test]
fn class_2_lays_the_quad_across_its_axis_and_fades_it_edge_on() {
    let plane = |edge_fade| Look { orientation: orientation::PLANE, edge_fade, ..Look::default() };
    // The axis at the eye: within acos(sqrt(0.99)) of z, so r is x; the
    // quad's axes are y and -x: class 0's square, turned a quarter.
    let Some(facing) = drawn(&[with_axis([0.0, 0.0, 1.0])], Blend::Additive, plane(1.0), EYE) else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let view = drawn(&[with_axis([0.0, 0.0, 1.0])], Blend::Additive, Look::default(), EYE).unwrap();
    assert_eq!(pixel(&facing, 32, 32), [255, 0, 0, 255], "|d| 1: no fade");
    assert_eq!(lit(&facing), lit(&view), "class 0's square");
    // Edge on: the yz plane, a line on screen; alpha 1 - (1 - 0)^4 = 0.
    let edge = drawn(&[with_axis([1.0, 0.0, 0.0])], Blend::Additive, plane(1.0), EYE).unwrap();
    assert_eq!(lit(&edge), 0, "nothing drawn edge on");
    // Tilted 60 degrees off the eye line about y: r is z, the axes -y and
    // (cos, 0, -sin), half as wide.
    let (c, s) = (0.5f32, 0.75f32.sqrt());
    let tilted = drawn(&[with_axis([s, 0.0, c])], Blend::Additive, plane(0.0), EYE).unwrap();
    assert!(row(&tilted).abs_diff(row(&view) / 2) <= 1, "{} vs half of {}", row(&tilted), row(&view));
    assert_eq!(pixel(&tilted, 32, 32), [255, 0, 0, 255], "v15.w 0: no fade");
    // v15.w 1: |d| 0.5, 1 - (1 - 0.5)^4 = 0.9375 on the alpha.
    let dim = drawn(&[with_axis([s, 0.0, c])], Blend::Additive, plane(1.0), EYE).unwrap();
    let r = pixel(&dim, 32, 32)[0];
    assert!(r.abs_diff(239) <= 1, "red times alpha 0.9375: {r}");
}

#[test]
fn class_1_lays_the_quad_along_its_axis_turned_to_the_eye_and_fades_end_on() {
    let along = |edge_fade| Look { orientation: orientation::AXIS, edge_fade, ..Look::default() };
    // Across the view: u the axis (x, any length), v =
    // normalize(cross(centre - eye, u)) = y: class 0's square.
    let Some(across) = drawn(&[with_axis([2.0, 0.0, 0.0])], Blend::Additive, along(1.0), EYE) else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let view = drawn(&[with_axis([1.0, 0.0, 0.0])], Blend::Additive, Look::default(), EYE).unwrap();
    assert_eq!(pixel(&across, 32, 32), [255, 0, 0, 255], "|d| 0: 1 - 0^4, no fade");
    assert_eq!(lit(&across), lit(&view));
    // Tilted 60 degrees towards the eye: as wide as the axis's sine, and
    // 1 - 0.5^4 = 0.9375 on the alpha.
    let (c, s) = (0.5f32, 0.75f32.sqrt());
    let tilted = drawn(&[with_axis([s, 0.0, c])], Blend::Additive, along(1.0), EYE).unwrap();
    let want = (row(&view) as f32 * s).round() as usize;
    assert!(row(&tilted).abs_diff(want) <= 1, "{} vs {want}", row(&tilted));
    let r = pixel(&tilted, 32, 32)[0];
    assert!(r.abs_diff(239) <= 1, "red times alpha 0.9375: {r}");
}

#[test]
fn the_additive_tint_mixes_the_sprite_times_the_colour_with_its_fourth_power_blend() {
    // A white sprite and a red colour of alpha 1, added over black: c0.a
    // 1 is t v, red; c0.a 0 is (1 - v) t^4 + v t, white.
    let tint = |tint_mix| Look { tint_mix, ..Look::default() };
    let Some(times) = drawn(&[with_axis([0.0; 3])], Blend::AdditiveTint, tint(1.0), EYE) else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    assert_eq!(pixel(&times, 32, 32), [255, 0, 0, 255]);
    let power = drawn(&[with_axis([0.0; 3])], Blend::AdditiveTint, tint(0.0), EYE).unwrap();
    assert_eq!(pixel(&power, 32, 32), [255, 255, 255, 255]);
    let half = drawn(&[with_axis([0.0; 3])], Blend::AdditiveTint, tint(128.0 / 255.0), EYE).unwrap();
    let g = pixel(&half, 32, 32)[1];
    assert!(g.abs_diff(127) <= 1, "green 1 - c0.a: {g}");
}

/// [`plain`] with the alpha constant `alpha`.
fn alpha_of(alpha: f32) -> Definition {
    Definition { alpha: Property::constant(alpha), ..plain() }
}

const GREY: wgpu::Color = wgpu::Color { r: 0.5, g: 0.5, b: 0.5, a: 1.0 };

#[test]
fn the_alpha_test_pass_writes_its_colour_times_its_alpha_unblended_over_alpha_0() {
    // particle_alphatest: rgb r0 r0.a, no blend, RGB written, alpha test
    // greater than 0. Red at alpha 0.5 over grey replaces it with half red.
    let Some(half) = drawn_over(&[with_axis([0.0; 3])], Blend::AlphaTest, alpha_of(0.5), EYE, GREY) else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let [r, g, b, a] = pixel(&half, 32, 32);
    assert!(r.abs_diff(128) <= 1 && (g, b) == (0, 0), "r0 r0.a written as it is, not blended: {r} {g} {b}");
    assert_eq!(a, 255, "RGB only: the target's alpha kept");
    // Alpha 1/255 passes greater than 0; alpha 0 does not.
    let faint = drawn_over(&[with_axis([0.0; 3])], Blend::AlphaTest, alpha_of(1.0 / 255.0), EYE, GREY).unwrap();
    assert_eq!(pixel(&faint, 32, 32)[1], 0, "drawn: green gone");
    let none = drawn_over(&[with_axis([0.0; 3])], Blend::AlphaTest, alpha_of(0.0), EYE, GREY).unwrap();
    assert_eq!(pixel(&none, 32, 32), pixel(&none, 1, 1), "discarded: the grey stays");
}

#[test]
fn the_distortion_reads_the_frame_at_the_pixel_offset_by_the_bump_matrix_times_the_sprite() {
    // effect_shader_alphablend_distortion: t1 = frame at (pixel + m t0.rg
    // mapped to -1..1), rgb t1 v1, alpha v1.a, SRCALPHA INVSRCALPHA. A white
    // sprite maps to (1, 1): m00 = 8 moves the read 8 pixels along x, the
    // ramp's red 4 a column. The quad covers the target's centre.
    let bump = |bump| Definition { look: Look { bump, ..Look::default() }, ..alpha_of(1.0) };
    let Some(none) = drawn_over(&[with_axis([0.0; 3])], Blend::Distortion, bump([0.0; 4]), EYE, wgpu::Color::BLACK) else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let [r, g, b, _] = pixel(&none, 32, 32);
    assert!(r.abs_diff(128) <= 2 && g == 0 && b == 0, "no matrix: the frame at the pixel itself (column 32): {r} {g} {b}");
    let moved = drawn_over(&[with_axis([0.0; 3])], Blend::Distortion, bump([8.0, 0.0, 0.0, 0.0]), EYE, wgpu::Color::BLACK).unwrap();
    let [r, ..] = pixel(&moved, 32, 32);
    assert!(r.abs_diff(160) <= 2, "m00 8 reads 8 columns right: {r}");
    let across = drawn_over(&[with_axis([0.0; 3])], Blend::Distortion, bump([0.0, 8.0, 0.0, 0.0]), EYE, wgpu::Color::BLACK).unwrap();
    assert!(pixel(&across, 32, 32)[0].abs_diff(128) <= 2, "m01 moves along y (dv = m01 s + m11 t), the ramp is flat there");
    assert_eq!(pixel(&moved, 1, 1), [0, 0, 0, 255], "clear outside the quad");
}

#[test]
fn the_alpha_blend_tint_blends_the_tint_stages_without_c0_and_tests_greater_than_1() {
    // effect_shader_alphablend_tint: rgb r0 = (1 - v) t^4 + v t, alpha t.a
    // v.a, SRCALPHA INVSRCALPHA. A white sprite: r0 is white whatever the
    // colour, the tint mix not read.
    let tinted = Definition { look: Look { tint_mix: 1.0, ..Look::default() }, ..alpha_of(0.5) };
    let Some(half) = drawn_over(&[with_axis([0.0; 3])], Blend::AlphaTint, tinted, EYE, wgpu::Color::BLACK) else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let [r, g, b, _] = pixel(&half, 32, 32);
    assert!(r.abs_diff(128) <= 1 && r == g && g == b, "white at alpha 0.5 over black: {r} {g} {b}");
    let faint = alpha_of(1.0 / 255.0);
    let tested = drawn_over(&[with_axis([0.0; 3])], Blend::AlphaTint, faint, EYE, wgpu::Color::BLACK).unwrap();
    assert_eq!(lit(&tested), 0, "alpha 1 is not greater than ALPHAREF 1");
}

#[test]
fn a_held_guest_input_is_the_births_own_value() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    // Alpha the identity of held lane 0, which reads guest slot 2 (input 6).
    let mut d = plain();
    d.alpha = Property::curve(Input::Held0, curve(|x| x));
    d.held = Held { lanes: [2, NO_INPUT, NO_INPUT, NO_INPUT], ..Held::default() };
    let compute = ParticleCompute::new(&ctx.device);
    let mut s = GpuParticles::new(&ctx.device, &compute, &d, &[], 4).unwrap();
    let with = |v: f32, id| {
        let mut b = Spawn { age: 1.0, ..at([0.0; 3], 4.0, id) };
        b.guest[2] = v;
        b.guest[0] = 0.9;
        b
    };
    s.emit(&[with(0.25, 1), with(0.75, 2)]);
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    s.mirror(&compute, &ctx.queue, &mut enc);
    ctx.queue.submit([enc.finish()]);
    let got = particles(&ctx, &s, counts(&ctx, &s).count);
    let alpha: Vec<u32> = got.iter().map(|p| p.colour >> 24).collect();
    assert_eq!(alpha, [64, 191], "guest slot 2, not slot 0");
    assert_eq!(got[0].held, [0.25, 0.0, 0.0, 0.0], "an unused lane reads 0");
}

/// Three squares at depths 0.25, 0.4 and 0.75 (the view's W row is z over
/// a full scale of 1), drawn over a depth buffer cleared to 0.5 with `blend`,
/// by the fragment's depth or the vertex's (`early`). `None` without an adapter.
fn drawn_against_depth(blend: Blend, early: bool) -> Option<Picture> {
    let ctx = gfx::GfxContext::headless().ok()?;
    const SIZE: u32 = 64;
    let compute = ParticleCompute::new(&ctx.device);
    let spawns = [at([-0.5, 0.0, 0.25], 4.0, 1), at([0.0, 0.0, 0.4], 4.0, 2), at([0.5, 0.0, 0.75], 4.0, 3)];
    let mut s = GpuParticles::new(&ctx.device, &compute, &plain(), &[], 3).unwrap();
    s.emit(&spawns);
    let view = View {
        clip_from_world: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 0.5, 0.0], [0.0, 0.0, 0.5, 1.0]],
        right: [1.0, 0.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0, 0.0],
        w_row: [0.0, 0.0, 1.0, 0.0],
        depth: [1.0, 0.0, 1.0, 0.0],
        eye: [0.0, 0.0, -5.0, 1.0],
        viewport: [0.0; 4],
        origin: [0.0; 4],
    };
    assert!(native_render::particle_system::early_depth(blend, orientation::VIEW, &view));
    use wgpu::util::DeviceExt;
    let view = ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::bytes_of(&view),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let texture = |size, format, usage| {
        ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let rgba = wgpu::TextureFormat::Rgba8Unorm;
    let white = texture(1, rgba, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
    ctx.queue.write_texture(
        white.as_image_copy(),
        &[255; 4],
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4), rows_per_image: None },
        wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
    );
    let target = texture(SIZE, rgba, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
    let tv = target.create_view(&Default::default());
    let depth = texture(SIZE, wgpu::TextureFormat::Depth32Float, wgpu::TextureUsages::RENDER_ATTACHMENT);
    let dv = depth.create_view(&Default::default());
    let sampler = ctx.device.create_sampler(&Default::default());
    let draw = ParticleDraw::w_buffered(&ctx.device, rgba, wgpu::TextureFormat::Depth32Float, blend);
    let frame = blend.plan().frame().then(|| white.create_view(&Default::default()));
    let binding =
        draw.bind_frame(&ctx.device, &s, &view, &white.create_view(&Default::default()), &sampler, frame.as_ref(), None);
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    s.mirror(&compute, &ctx.queue, &mut enc);
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &tv,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &dv,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.5), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        draw.draw_with(&mut pass, &s, &binding, early);
    }
    let out = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(SIZE * SIZE * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    enc.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &out,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE * 4), rows_per_image: Some(SIZE) },
        },
        wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
    );
    ctx.queue.submit([enc.finish()]);
    out.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let px = out.slice(..).get_mapped_range().unwrap().to_vec();
    Some((SIZE, px))
}

#[test]
fn the_vertex_stage_depth_draws_the_pixels_the_fragments_depth_does() {
    for blend in Blend::ALL.into_iter().filter(|b| !b.plan().depth_write) {
        let Some(by_fragment) = drawn_against_depth(blend, false) else {
            eprintln!("no wgpu adapter; skipping");
            return;
        };
        let by_vertex = drawn_against_depth(blend, true).unwrap();
        assert_eq!(by_fragment, by_vertex, "{blend:?}: the same picture");
        // The squares at 0.25 and 0.4 are in front of the buffer's 0.5, the one
        // at 0.75 behind it.
        assert!(lit(&by_vertex) > 0, "{blend:?}: something drawn");
        assert_eq!(pixel(&by_vertex, 48, 32), [0, 0, 0, 255], "{blend:?}: the square behind the buffer is hidden");
    }
}
