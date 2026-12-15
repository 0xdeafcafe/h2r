//! `h2-editor --sim-spike <match.toml>`: phase 0 of "the sim runs in
//! Studio's process" (docs/apps/studio/notes/2026-12-07-play-same-picture.md).
//!
//! A Studio-internal entry, not a feature. It boots Studio's process as the
//! editor does (tag definitions, screens, the memory watchdog), puts a wgpu
//! device to work on the main thread, then runs `boot::run_sim` (the entry
//! `h2 sim run` calls) on a worker thread beside it: the clang module is
//! `dlopen`ed in this process, the guest RAM is mapped by the runtime's own
//! loader, and the runtime's fault handler is installed over a sentinel
//! handler this file installs first (standing in for Studio's own crash and
//! driver handlers). No window, no render in the sim.
//!
//! Pass: the run ends at the match's tick limit, the report carries the
//! rolling `state_digest_v1`, the digest equals `h2 sim run` on the same
//! file (`--ref <that report>`), the GPU kept working, and a fault no guest
//! owns still reached the sentinel after the handler was chained.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

const USAGE: &str = "usage: h2-editor --sim-spike <match.toml> [--disc ISO] [--out DIR] [--data DIR] \
[--report FILE] [--ref REPORT.json] [--ticks N]
  --disc  the XISO (else H2_DISC)       --out   the image dir `h2 build` filled (default $TMPDIR/h2boot)
  --data  h2's data root (default)      --report where the run writes its report
  --ref   a report `h2 sim run` wrote for the same file: the digests are compared
  --ticks overrides max_ticks (then the reference run needs the same limit)
Build the image first with `h2 build` (same H2_OPT, H2_TIER=clang); this never builds.";

/// Whether the arguments ask for the spike.
pub fn requested() -> bool {
    std::env::args().nth(1).as_deref() == Some("--sim-spike")
}

struct Args {
    file: PathBuf,
    disc: PathBuf,
    out: PathBuf,
    data: PathBuf,
    report: Option<PathBuf>,
    reference: Option<PathBuf>,
    ticks: Option<u64>,
}

fn args() -> Result<Args> {
    let mut it = std::env::args().skip(2);
    let (mut file, mut disc, mut out, mut data) = (None, None, None, None);
    let (mut report, mut reference, mut ticks) = (None, None, None);
    while let Some(a) = it.next() {
        let mut val = || it.next().with_context(|| format!("{a} needs a value"));
        match a.as_str() {
            "--disc" => disc = Some(PathBuf::from(val()?)),
            "--out" => out = Some(PathBuf::from(val()?)),
            "--data" => data = Some(PathBuf::from(val()?)),
            "--report" => report = Some(PathBuf::from(val()?)),
            "--ref" => reference = Some(PathBuf::from(val()?)),
            "--ticks" => ticks = Some(val()?.parse::<u64>().context("--ticks wants a number")?),
            "-h" | "--help" => bail!("{USAGE}"),
            _ if file.is_none() && !a.starts_with('-') => file = Some(PathBuf::from(a)),
            _ => bail!("unexpected {a}\n\n{USAGE}"),
        }
    }
    Ok(Args {
        file: std::path::absolute(file.context(USAGE)?)?,
        disc: disc
            .or_else(|| std::env::var_os("H2_DISC").map(PathBuf::from))
            .context("no disc: --disc or H2_DISC")?,
        out: out.unwrap_or_else(|| std::env::temp_dir().join("h2boot")),
        data: data.unwrap_or_else(content::store::default_data_root),
        report,
        reference,
        ticks,
    })
}

// ---- the sentinel: stands in for Studio's own SIGSEGV/SIGBUS handlers ----

/// Faults the sentinel saw, and the address it was told to repair.
static SENTINEL_SEEN: AtomicU64 = AtomicU64::new(0);
static SENTINEL_FIXES: AtomicU64 = AtomicU64::new(0);
static PROBE_PAGE: AtomicU64 = AtomicU64::new(0);

#[cfg(unix)]
extern "C" fn sentinel(_sig: i32, info: *mut libc::siginfo_t, _ctx: *mut libc::c_void) {
    // SAFETY: the kernel hands an SA_SIGINFO handler a valid siginfo.
    let addr = unsafe { (*info).si_addr() } as u64;
    let page = PROBE_PAGE.load(Ordering::SeqCst);
    SENTINEL_SEEN.fetch_add(1, Ordering::SeqCst);
    if page != 0 && addr >= page && addr < page + 4096 {
        // SAFETY: the probe page is ours; make it writable so the store retries.
        let ok = unsafe {
            libc::mprotect(page as *mut _, 4096, libc::PROT_READ | libc::PROT_WRITE) == 0
        };
        if ok {
            SENTINEL_FIXES.fetch_add(1, Ordering::SeqCst);
            return;
        }
    }
    // A fault nobody owns: this is what Studio's crash handler would see.
    // SAFETY: async-signal-safe.
    unsafe { libc::_exit(197) }
}

#[cfg(unix)]
fn install_sentinel() -> Result<()> {
    for sig in [libc::SIGSEGV, libc::SIGBUS] {
        // SAFETY: a zeroed sigaction, filled, installed once at start.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = sentinel as *const () as usize;
            action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
            libc::sigemptyset(&mut action.sa_mask);
            if libc::sigaction(sig, &action, std::ptr::null_mut()) != 0 {
                bail!("sigaction({sig}) failed");
            }
        }
    }
    Ok(())
}

/// One store into a `PROT_NONE` page no guest owns. The sentinel (the
/// handler installed before the runtime's) must repair it; if the runtime's
/// handler did not forward, the store kills the process.
#[cfg(unix)]
fn probe_chain() -> bool {
    // SAFETY: a private anonymous page this function owns for its life.
    unsafe {
        let p = libc::mmap(
            std::ptr::null_mut(),
            4096,
            libc::PROT_NONE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        );
        if p == libc::MAP_FAILED {
            return false;
        }
        let fixes = SENTINEL_FIXES.load(Ordering::SeqCst);
        PROBE_PAGE.store(p as u64, Ordering::SeqCst);
        std::ptr::write_volatile(p.cast::<u8>(), 1);
        PROBE_PAGE.store(0, Ordering::SeqCst);
        let ok = SENTINEL_FIXES.load(Ordering::SeqCst) == fixes + 1
            && std::ptr::read_volatile(p.cast::<u8>()) == 1;
        libc::munmap(p, 4096);
        ok
    }
}

// ---- the GPU: alive on the main thread while the sim runs ----

struct Gpu {
    ctx: gfx::GfxContext,
    target: wgpu::Texture,
    frames: u64,
}

impl Gpu {
    fn new() -> Result<Self> {
        let ctx = gfx::GfxContext::headless().map_err(|e| anyhow::anyhow!("no GPU: {e}"))?;
        let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sim-spike"),
            size: wgpu::Extent3d { width: 256, height: 256, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        Ok(Self { ctx, target, frames: 0 })
    }

    /// One cleared frame, submitted and waited for.
    fn frame(&mut self) -> Result<()> {
        let view = self.target.create_view(&Default::default());
        let shade = (self.frames % 256) as f64 / 255.0;
        let mut enc = self.ctx.device.create_command_encoder(&Default::default());
        drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sim-spike clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r: shade, g: 0.2, b: 0.4, a: 1.0 }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        }));
        self.ctx.queue.submit([enc.finish()]);
        self.ctx
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| anyhow::anyhow!("gpu poll: {e}"))?;
        self.frames += 1;
        Ok(())
    }
}

/// What `h2 sim run` sets before it boots (`sim_cmd::run_one`).
fn sim_env(config: &sim_bench::config::MatchConfig) {
    let env_threads = std::env::var(bots::think::THREADS_ENV).ok();
    let env_pipeline = std::env::var(bots::think::PIPELINE_ENV).ok();
    // SAFETY: set on the main thread before the worker starts; boot reads them once.
    unsafe {
        std::env::set_var("H2_BOTS_NAV_AUTO", "0");
        std::env::set_var("H2_BOTS_MAP_INLINE", "1");
        if env_threads.is_none()
            && let Some(t) = &config.bot_threads
        {
            std::env::set_var(bots::think::THREADS_ENV, t.env_value());
        }
        if env_pipeline.is_none()
            && let Some(on) = config.bot_pipeline
        {
            std::env::set_var(bots::think::PIPELINE_ENV, if on { "1" } else { "0" });
        }
        // A headless sim thinks serially unless asked; live play batches
        // (bots::think::headless_threads).
        if let Some(v) = bots::think::headless_threads(
            std::env::var(bots::think::THREADS_ENV).ok().as_deref(),
            std::env::var(bots::think::PIPELINE_ENV).ok().as_deref(),
        ) {
            std::env::set_var(bots::think::THREADS_ENV, v);
        }
        std::env::remove_var("H2_LEVEL");
        std::env::remove_var(agent_proto::ENV);
    }
}

fn digest_of(report: &Path) -> Result<(String, u64)> {
    let r: sim_bench::metrics::Report =
        serde_json::from_reader(std::io::BufReader::new(std::fs::File::open(report)?))
            .with_context(|| format!("reading {}", report.display()))?;
    let d = r.state_digest_v1.with_context(|| {
        format!("{} has no state_digest_v1: set detail = \"training\" in the match file", report.display())
    })?;
    Ok((d.digest, d.ticks))
}

/// Run the spike; the process exits with its verdict.
pub fn run() -> Result<()> {
    let args = args()?;
    // The state of a Studio start (h2-editor's main), before anything else.
    boot::install_tag_definitions();
    boot::registration::register_screens();
    mem_watch::start(&args.data, option_env!("H2_BUILD_SHA"));
    #[cfg(unix)]
    {
        // Studio's handlers come first; the runtime must chain to them.
        install_sentinel()?;
        anyhow::ensure!(probe_chain(), "the sentinel did not repair the probe fault");
        eprintln!("sim-spike: sentinel handler installed, probe fault repaired");
    }
    let mut gpu = Gpu::new()?;
    gpu.frame()?;
    eprintln!("sim-spike: wgpu alive ({:?})", gpu.ctx.adapter.get_info().name);

    let xbe = boot::read_xbe(&args.disc)?;
    let choice = match std::env::var("H2_TIER") {
        Ok(t) if !t.is_empty() => boot::tier::Choice::parse(&t)?,
        _ => boot::tier::Choice::Clang,
    };
    anyhow::ensure!(
        choice == boot::tier::Choice::Clang,
        "the spike runs the clang module: H2_TIER=clang"
    );
    let plan = if boot::sim_glue::use_light_host()? {
        boot::tier::plan_light(&xbe, &args.out, choice)
    } else {
        boot::tier::plan(&xbe, &args.out, choice)
    };
    if plan.build {
        bail!(
            "{} isn't built for this image and this h2: `h2 build --out {}` first (the spike never builds)",
            plan.dylib.display(),
            args.out.display()
        );
    }
    let mut m = sim_bench::config::load_match(&args.file)
        .map_err(|e| anyhow::anyhow!("{}:\n{e}", args.file.display()))?;
    if let Some(n) = args.ticks {
        m.config.max_ticks = Some(n);
    }
    let report = args.report.clone().unwrap_or_else(|| {
        let stem = args.file.file_stem().and_then(|s| s.to_str()).unwrap_or("match");
        std::env::temp_dir().join("h2sim").join(format!("{}.studio.report.json", sim_bench::config::safe(stem)))
    });
    if let Some(dir) = report.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let _ = std::fs::remove_file(&report);
    sim_env(&m.config);
    eprintln!(
        "sim-spike: {} on {} ({} bots), max_ticks {:?}, module {}",
        args.file.display(),
        m.config.map,
        m.bots.len(),
        m.config.max_ticks,
        plan.dylib.display()
    );
    let opts = boot::RunOpts {
        disc: args.disc.clone(),
        data_root: args.data.clone(),
        max_slices: u64::MAX,
        transfers_per_slice: 50_000_000,
        stopgaps: true,
        trace: None,
        d3d: true,
        bink: true,
        dsound: true,
        xapi: true,
        movies: boot::movies_glue::Movies::Off,
    };
    let sim = boot::sim_glue::Sim::new(args.file.clone(), m, Some(report.clone()));
    let done = Arc::new(AtomicBool::new(false));
    let worker = {
        let (done, lib) = (done.clone(), plan.dylib.clone());
        std::thread::Builder::new()
            .name("sim-spike".into())
            .spawn(move || {
                let r = boot::run_sim(&xbe, &lib, &opts, sim, None);
                vfs::flush_pending_metadata();
                done.store(true, Ordering::SeqCst);
                r
            })?
    };
    // The "UI": a frame every 50 ms, a chain probe every second.
    let started = Instant::now();
    let (mut last_probe, mut probes, mut gaps) = (Instant::now(), 0u32, Duration::ZERO);
    while !done.load(Ordering::SeqCst) {
        let t = Instant::now();
        gpu.frame()?;
        gaps = gaps.max(t.elapsed());
        #[cfg(unix)]
        if last_probe.elapsed() >= Duration::from_secs(1) {
            anyhow::ensure!(probe_chain(), "a fault no guest owns did not reach the sentinel mid-run");
            probes += 1;
            last_probe = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let run = worker.join().map_err(|_| anyhow::anyhow!("the sim thread panicked"))??;
    #[cfg(unix)]
    {
        anyhow::ensure!(probe_chain(), "after the run, a fault no guest owns did not reach the sentinel");
        probes += 1;
    }
    let _ = last_probe;
    gpu.frame()?;
    println!("stop: {}", run.stop);
    println!(
        "sim-spike: {:.1}s, {} GPU frames (longest {:?}), {} chain probes ok, sentinel saw {} faults",
        started.elapsed().as_secs_f64(),
        gpu.frames,
        gaps,
        probes,
        SENTINEL_SEEN.load(Ordering::SeqCst)
    );
    anyhow::ensure!(report.exists(), "no report at {} (stopped: {})", report.display(), run.stop);
    let (digest, ticks) = digest_of(&report)?;
    println!("report: {}", report.display());
    println!("digest: {digest} ticks {ticks}");
    match &args.reference {
        Some(r) => {
            let (want, want_ticks) = digest_of(r)?;
            if want == digest && want_ticks == ticks {
                println!("sim-spike: PASS digest equals {}", r.display());
            } else {
                bail!("sim-spike: FAIL digest {digest} ({ticks} ticks) != {want} ({want_ticks} ticks) in {}", r.display());
            }
        }
        None => println!("sim-spike: no --ref; compare `digest:` with `h2 sim run`'s report (state_digest_v1)"),
    }
    Ok(())
}
