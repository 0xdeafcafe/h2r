//! The live bounce's passes timed on a real BSP's `.h2lb` and bundle
//! (docs/engine/native-render/lighting/live-bounce.md, "Cost"):
//!
//! ```text
//! cargo run --release -p native-render --example live_bounce_bench -- \
//!   <data>/lightmaps/coagulation-bsp0/<state>.h2lb
//! ```
//!
//! It prints each kind of frame's wall time (submit to done, the device
//! waited on every frame) and the frames a sun change takes to settle.
//! The sun map is drawn over no geometry (every surfel lit): the passes'
//! cost, not the depth pass's.

use level_packs::lightmap_bundle::Bundle;
use level_packs::live_bounce::LiveBounce as File;
use native_render::day_cycle::Light;
use native_render::live_bounce::{self, LiveBounce, PageInput};
use native_render::sun_world::SunGeometry;
use std::time::Instant;

fn empty_world(device: &wgpu::Device) -> SunGeometry {
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 64, usage, mapped_at_creation: false })
    };
    SunGeometry {
        vertices: buffer(wgpu::BufferUsages::VERTEX),
        indices: buffer(wgpu::BufferUsages::INDEX),
        ranges: Default::default(),
        cutouts: Default::default(),
    }
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    v.map(|c| c / l)
}

static TIMER: std::sync::OnceLock<gfx::timing::StageTimer> = std::sync::OnceLock::new();

/// Each pass label's GPU time since the last call.
fn passes(what: &str) {
    let mut by: std::collections::BTreeMap<&'static str, (u32, f64, f64)> = Default::default();
    let mut spans = (0u32, 0.0f64);
    for f in gfx::timing::drain().frames {
        if let Some(ns) = f.span_ns {
            spans.0 += 1;
            spans.1 += ns as f64 / 1e6;
        }
        for st in &f.stages {
            for p in &st.passes {
                let e = by.entry(p.label).or_insert((0, 0.0, 0.0));
                let ms = p.nanos as f64 / 1e6;
                e.0 += 1;
                e.1 += ms;
                e.2 = e.2.max(ms);
            }
        }
    }
    println!("  {what}: GPU span mean {:.3} ms over {} timed frames", spans.1 / f64::from(spans.0.max(1)), spans.0);
    for (label, (n, sum, max)) in by {
        println!("    {label:24} {n:4} x, mean {:.3} ms, max {:.3} ms", sum / f64::from(n), max);
    }
}

/// One frame: plan, record, submit, wait. Its wall time in ms and the
/// stage it ran in; `None` for an idle frame. Each pass's GPU time goes to
/// the timing history ([`passes`]).
fn frame(ctx: &gfx::GfxContext, lb: &LiveBounce, world: &SunGeometry, to_sun: [f32; 3]) -> Option<(f64, &'static str)> {
    let timer = TIMER.get_or_init(|| gfx::timing::StageTimer::new(&ctx.device, &ctx.queue));
    live_bounce::note_frame();
    let started = Instant::now();
    let stage = live_bounce::status().map_or("none", |s| s.stage.name());
    let (planned, writes) = lb.plan(&Light::sun(to_sun), 1.0)?;
    for (buffer, at, bytes) in writes {
        ctx.queue.write_buffer(&buffer, at, &bytes);
    }
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    let active = timer.begin(&ctx.device, gfx::timing::Source::Display);
    let scope = active.as_ref().map(|a| a.open(gfx::timing::StageKey::frame("live bounce")));
    lb.record(&mut encoder, &planned, world);
    if let Some(scope) = scope {
        scope.close(None);
    }
    let resolved = active.as_ref().is_some_and(|a| a.resolve(&mut encoder));
    ctx.queue.submit([encoder.finish()]);
    if resolved && let Some(a) = active {
        a.submitted();
    }
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    Some((started.elapsed().as_secs_f64() * 1e3, stage))
}

/// How fast full bounce passes reach the fixed point on the CPU
/// (`level_packs::live_bounce::converge`, every surfel lit): after each
/// pass count, the largest and the mean error of a surfel's `D + I`
/// luminance against 96 passes', over the surfels with light.
fn convergence(file: &File, to_sun: [f32; 3]) {
    use level_packs::live_bounce::{Knobs, converge, luminance};
    let visible = vec![1.0f32; file.surfels.len() + file.water.len()];
    let knobs = Knobs::default();
    let (_, truth) = converge(file, to_sun, &visible, &knobs, 96);
    let floor = truth.iter().map(|e| luminance(*e)).fold(0.0f32, f32::max) * 1e-3;
    for passes in [1, 2, 3, 4, 6, 8, 10, 12, 16, 24, 32, 48] {
        let (_, e) = converge(file, to_sun, &visible, &knobs, passes);
        let (mut worst, mut sum, mut n) = (0.0f32, 0.0f64, 0u32);
        for (a, b) in e.iter().zip(&truth) {
            let (a, b) = (luminance(*a), luminance(*b));
            if b > floor {
                let r = (a - b).abs() / b;
                worst = worst.max(r);
                sum += f64::from(r);
                n += 1;
            }
        }
        println!("  convergence: {passes:2} passes, worst {:.4}, mean {:.5}", worst, sum / f64::from(n.max(1)));
    }
}

#[derive(Default)]
struct Tally(std::collections::BTreeMap<&'static str, (u32, f64, f64)>);

impl Tally {
    fn add(&mut self, (ms, stage): (f64, &'static str)) {
        let e = self.0.entry(stage).or_insert((0, 0.0, 0.0));
        e.0 += 1;
        e.1 += ms;
        e.2 = e.2.max(ms);
    }
    fn print(&self, what: &str) {
        for (stage, (n, sum, max)) in &self.0 {
            println!("  {what}: {stage:9} {n:4} frames, mean {:.3} ms, max {:.3} ms, sum {:.1} ms", sum / f64::from(*n), max, sum);
        }
    }
}

/// Runs frames at `to_sun` until settled (at most `cap`): the working
/// frames it took.
fn settle(ctx: &gfx::GfxContext, lb: &LiveBounce, world: &SunGeometry, to_sun: [f32; 3], cap: u32, tally: &mut Tally) -> (u32, f64) {
    let started = Instant::now();
    let mut worked = 0;
    for _ in 0..cap {
        match frame(ctx, lb, world, to_sun) {
            Some(f) => {
                worked += 1;
                tally.add(f);
            }
            None => break,
        }
    }
    (worked, started.elapsed().as_secs_f64() * 1e3)
}

fn main() {
    let Some(path) = std::env::args_os().nth(1).map(std::path::PathBuf::from) else {
        eprintln!("usage: live_bounce_bench <file.h2lb> (its bundle beside it)");
        return;
    };
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no adapter");
        return;
    };
    let t = Instant::now();
    let file = File::read(&path).expect("the .h2lb");
    let read_lb = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    let bundle = Bundle::read(&path.with_extension("h2lm")).expect("the bundle beside it");
    let read_bundle = t.elapsed().as_secs_f64() * 1e3;
    println!(
        "{}: {} surfels, {} links, {} gathers, {} gather words, {} pages; read {read_lb:.0} ms, bundle {read_bundle:.0} ms",
        path.display(),
        file.surfels.len(),
        file.links.len(),
        file.gather_count(),
        file.gather_words.len(),
        file.pages.len()
    );
    let t = Instant::now();
    let mut held = Vec::new();
    for lp in &file.pages {
        let Some(page) = bundle.pages.iter().find(|p| p.index == lp.page) else { continue };
        let Some((live, view)) = live_bounce::live_ambient(&ctx.device, &ctx.queue, page) else { continue };
        held.push((lp, view, live, [page.width, page.height]));
    }
    let texels: u64 = held.iter().map(|(lp, _, _, s)| {
        let r = live_bounce::bundle_rect(lp, *s);
        u64::from(r[2]) * u64::from(r[3])
    }).sum();
    let inputs = held.into_iter().map(|(page, baked, live, size)| PageInput { page, baked, live, size }).collect();
    let lb = LiveBounce::new(&ctx.device, &file, inputs).expect("install");
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    println!("  install {:.0} ms, {texels} bundle texels received", t.elapsed().as_secs_f64() * 1e3);
    let world = empty_world(&ctx.device);
    gfx::timing::arm();
    if std::env::var_os("H2_BENCH_NOWATER").is_some() {
        live_bounce::set_water(0.0);
    }
    let baked = file.to_sun;
    let moved = unit([baked[0] + 0.4, baked[1] - 0.3, baked[2].max(0.3)]);
    if std::env::var_os("H2_BENCH_CONVERGENCE").is_some() {
        convergence(&file, moved);
    }
    for (name, dynamic) in [("Dynamic (Live)", true), ("Evolved (Drawn)", false)] {
        live_bounce::note_lighting(dynamic);
        live_bounce::set_enabled(1.0);
        let mut tally = Tally::default();
        let (n, ms) = settle(&ctx, &lb, &world, baked, 2000, &mut tally);
        println!("{name}: reference and first settle {n} working frames, {ms:.0} ms");
        passes("reference and settle");
        let (n, ms) = settle(&ctx, &lb, &world, moved, 2000, &mut tally);
        println!("{name}: a sun change settles in {n} working frames, {ms:.0} ms");
        passes("sun change");
        // A drag: the sun moved every frame for 60 frames.
        let t = Instant::now();
        for f in 0..60 {
            let a = f as f32 / 60.0;
            if let Some(x) = frame(&ctx, &lb, &world, unit([moved[0] - 0.4 * a, moved[1] + 0.3 * a, moved[2]])) {
                tally.add(x);
            }
        }
        println!("{name}: a 60-frame drag {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
        passes("drag");
        let (n, ms) = settle(&ctx, &lb, &world, baked, 2000, &mut tally);
        println!("{name}: after the drag, settled in {n} working frames, {ms:.0} ms");
        tally.print(name);
    }
    // The fixed point under Dynamic at the moved sun, read back as the
    // objects read it: written to H2_BENCH_DUMP, or compared with
    // H2_BENCH_COMPARE's (another build's) texel by texel.
    live_bounce::note_lighting(true);
    let mut tally = Tally::default();
    settle(&ctx, &lb, &world, moved, 4000, &mut tally);
    live_bounce::request_converged();
    for _ in 0..400 {
        frame(&ctx, &lb, &world, moved);
    }
    let mut values = Vec::new();
    for lp in &file.pages {
        let Some(page) = bundle.pages.iter().find(|p| p.index == lp.page) else { continue };
        let [x0, y0, w, h] = live_bounce::bundle_rect(lp, [page.width, page.height]);
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                values.push(live_bounce::live_ambient_at(lp.page, x, y).unwrap_or([f32::NAN; 3]));
            }
        }
    }
    let flat: Vec<u8> = values.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
    if let Some(out) = std::env::var_os("H2_BENCH_DUMP") {
        std::fs::write(&out, &flat).expect("write the dump");
        println!("dumped {} texels", values.len());
    }
    if let Some(theirs) = std::env::var_os("H2_BENCH_COMPARE") {
        let theirs = std::fs::read(theirs).expect("read the dump");
        let theirs: Vec<f32> = theirs.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
        let ours: Vec<f32> = values.iter().flatten().copied().collect();
        assert_eq!(theirs.len(), ours.len(), "the same texels");
        let peak = theirs.iter().copied().filter(|v| v.is_finite()).fold(0.0f32, f32::max);
        let (mut worst, mut sum, mut n, mut over) = (0.0f32, 0.0f64, 0u64, 0u64);
        for (a, b) in ours.iter().zip(&theirs) {
            if !a.is_finite() || !b.is_finite() {
                assert_eq!(a.is_finite(), b.is_finite(), "the same texels read back");
                continue;
            }
            // Relative to the texel, floored at 1% of the brightest.
            let d = (a - b).abs() / b.abs().max(0.01 * peak);
            worst = worst.max(d);
            sum += f64::from(d);
            n += 1;
            over += u64::from(d > 0.02);
        }
        println!("compare: {n} channels, worst {worst:.4}, mean {:.6}, {over} over 2%", sum / n.max(1) as f64);
    }
    live_bounce::retire();
}
