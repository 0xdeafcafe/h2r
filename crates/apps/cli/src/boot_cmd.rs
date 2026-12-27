//! `h2 build`, `h2 run` and `h2 serve`: the boot tracer (crates/apps/boot,
//! docs/runtime/boot.md); `serve` is `run` with the agent API on and no
//! building (docs/extensions/agent/agent-api.md).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use cli_help::{Help, Row};

/// Options of `run` and `serve` (and the host's `serve`).
const SHARED_OPTIONS: &[Row] = &[
    ("--out <PATH>", "the build folder: generated C, objects and the game module (default: $TMPDIR/h2boot)"),
    ("--data <PATH>", "the runtime data folder (default: $H2_DATA, else the app data folder)"),
    ("--fresh-data", "empty the data folder first, so runs compare frame for frame"),
    ("--slices <N>", "stop after N slices (default: 100000 for run, none for serve)"),
    ("--transfers <N>", "transfers per slice (default: 50000000)"),
    ("--no-stopgaps", "turn the stopgap patches off"),
    ("--no-d3d", "turn the guest D3D shim off"),
    ("--no-bink", "turn the Bink shim off"),
    ("--no-dsound", "turn the DirectSound shim off"),
    ("--no-xapi", "turn the XAPI shim off"),
    ("--no-movies", "skip the intro, attract and credits movies"),
    ("--settings <PATH>", "read our settings from PATH/settings.toml, as `h2 play` does (default: none, menus stay retail)"),
    ("--film <PATH>", "record a film to PATH"),
];

/// The imports run and serve do before the game boots.
#[cfg(feature = "desktop")]
const IMPORT_OPTIONS: &[Row] = &[
    ("--movies <PATH>", "play the movies `h2 movies` installed there for this disc"),
    ("--no-import", "skip the import of new or stale disc-folder sources (or set H2_IMPORT=0)"),
    ("--no-mappack", "skip the Map Pack install (or set H2_MAPPACK=0)"),
    ("--no-halo1", "skip the Halo 1 import (or set H2_HALO1=0)"),
    ("--no-halo3", "skip the Halo 3 import (or set H2_HALO3=0)"),
];

const SERVE_OPTIONS: &[Row] = &[
    ("--socket <PATH>", "the agent API socket (default: $H2_AGENT, else agent.sock in the cache folder)"),
    ("--tier <fast|clang>", "the module to run (default: clang)"),
    ("--system-link", "enable the XNet sockets for a headless LAN game"),
    ("--host-light", "skip world rendering, use a silent clock, pace to real time (needs --system-link)"),
    ("--host-bots", "enable bots on a light host (needs --host-light)"),
    ("--campaign-light <LEVEL>", "run an offline campaign mission with no drawing or sound output (full clang module)"),
];

#[cfg(feature = "desktop")]
static HELP_BUILD: Help = Help {
    name: "h2 build",
    usage: &["h2 build <DISC|default.xbe> [OPTIONS]"],
    summary: "Build the game module from the disc image, and extract the asset store.",
    commands: &[],
    options: &[
        ("--out <PATH>", "the build folder (default: $TMPDIR/h2boot)"),
        ("--data <PATH>", "the data folder to extract the asset store into (default: the data root)"),
        ("--jobs <N>", "compile jobs (default: the CPU count)"),
        ("--tier <fast|clang>", "clang's optimised module, or the Cranelift fast tier in OUT/fast (default: clang)"),
        ("--arch <TARGET>", "build one target, e.g. android for Quest or x86_64-linux for a Linux host"),
        ("--profile <host>", "build the light host's slim module (needs --coverage, a separate --out)"),
        ("--coverage <PATH>", "the light host audit's address list for --profile host"),
        ("--background", "build at low priority; do nothing when another build holds --out"),
        ("--check", "build nothing: exit 0 when the module is current, 3 when not"),
    ],
    sections: &[(
        "ENVIRONMENT",
        &[
            ("H2_DISC", "the disc, when none is given"),
            ("H2_TIER", "the tier, when --tier is not given"),
            ("H2_ANDROID_NDK", "NDK directory for --arch android (arm64, API 32)"),
            ("H2_EMIT_TARGET", "the build target, when --arch is not given"),
            ("H2_OPT", "the optimisation level; use the same for `h2 run`"),
        ],
    )],
    examples: &["h2 build disc/halo2.iso", "h2 build disc/halo2.iso --tier fast", "h2 build disc/halo2.iso --check", "h2 build disc/halo2.iso --arch x86_64-linux --out /tmp/h2linux"],
    see: &["docs/runtime/boot.md", "docs/recompiler/clif/cranelift-tier.md"],
};

#[cfg(feature = "desktop")]
static HELP_RUN: Help = Help {
    name: "h2 run",
    usage: &["h2 run [DISC] [OPTIONS]"],
    summary: "Run the game headless on the boot tracer, building the module first when it is not current.",
    commands: &[],
    options: SHARED_OPTIONS,
    sections: &[
        (
            "TIER OPTIONS",
            &[
                ("--tier auto", "clang's module, built first when not current (default)"),
                ("--tier bridge", "the fast tier now, with clang's build started at low priority for the next start"),
                ("--tier fast", "the fast tier only"),
                ("--tier clang", "the same as auto"),
            ],
        ),
        ("IMPORT OPTIONS", IMPORT_OPTIONS),
        (
            "ENVIRONMENT",
            &[
                ("H2_DISC", "the disc, when none is given"),
                ("H2_TIER", "the tier, when --tier is not given"),
                ("H2_OPT", "the optimisation level; use the same as `h2 build`"),
                ("H2_LEVEL", "boot straight into this level (no intro)"),
            ],
        ),
    ],
    examples: &["h2 run disc/halo2.iso", "h2 run disc/halo2.iso --fresh-data --slices 5000", "h2 run disc/halo2.iso --tier bridge"],
    see: &["docs/runtime/boot.md", "docs/formats/content/map-pack.md", "docs/platform/bink-hle/bink-hle.md"],
};

#[cfg(feature = "desktop")]
static HELP_SERVE: Help = Help {
    name: "h2 serve",
    usage: &["h2 serve [DISC] [--socket <PATH>] [--campaign-light <LEVEL> | --system-link [--host-light [--host-bots]]] [RUN OPTIONS]"],
    summary: "Run the game headless with the agent API listening, never building.",
    commands: &[],
    options: SERVE_OPTIONS,
    sections: &[
        ("RUN OPTIONS", SHARED_OPTIONS),
        ("IMPORT OPTIONS", IMPORT_OPTIONS),
        (
            "ENVIRONMENT",
            &[
                ("H2_DISC", "the disc, when none is given"),
                ("H2_AGENT", "the agent socket, when --socket is not given"),
                ("H2_OPT", "the optimisation level the module was built with"),
            ],
        ),
        ("NOTES", &[("module", "stops and says so when the module is not current; build it with `h2 build`")]),
    ],
    examples: &["h2 serve disc/halo2.iso", "h2 serve disc/halo2.iso --socket /tmp/h2.sock", "h2 serve disc/halo2.iso --system-link --host-light --host-bots"],
    see: &["docs/extensions/agent/agent-api.md"],
};

#[cfg(not(feature = "desktop"))]
static HELP_SERVE: Help = Help {
    name: "h2 serve",
    usage: &["h2 serve [DISC] (--campaign-light <LEVEL> | --system-link --host-light [--host-bots]) [--socket <PATH>] [OPTIONS]"],
    summary: "Run the prebuilt game module headless with the agent API listening.",
    commands: &[],
    options: SERVE_OPTIONS,
    sections: &[
        ("RUN OPTIONS", SHARED_OPTIONS),
        (
            "ENVIRONMENT",
            &[
                ("H2_DISC", "the disc, when none is given"),
                ("H2_AGENT", "the agent socket, when --socket is not given"),
                ("H2_OPT", "the optimisation level the module was built with"),
            ],
        ),
    ],
    examples: &["h2 serve disc/halo2.iso --system-link --host-light", "h2 serve disc/halo2.iso --system-link --host-light --host-bots --socket /tmp/h2.sock"],
    see: &["docs/extensions/agent/agent-api.md"],
};

/// The help of the command `cmd` (`build`, `run` or `serve`).
fn help_of(cmd: &str) -> &'static Help {
    #[cfg(feature = "desktop")]
    match cmd {
        "build" => return &HELP_BUILD,
        "run" => return &HELP_RUN,
        _ => {}
    }
    let _ = cmd;
    &HELP_SERVE
}

pub(crate) fn start_memory_watch(data: &Path) {
    mem_watch::register_probe("perf.frame_buffer_bytes", timeline::phase::frame_buffer_bytes);
    mem_watch::register_probe(
        "perf.timeline_event_buffer_bytes",
        timeline::event_buffer_bytes,
    );
    #[cfg(feature = "desktop")]
    let commit = Some(app::BuildInfo::baked().sha).filter(|sha| *sha != "unknown");
    #[cfg(not(feature = "desktop"))]
    let commit = option_env!("H2_BUILD_SHA");
    mem_watch::start(data, commit);
}

pub fn run(cmd: &str, args: Vec<String>) -> Result<()> {
    let help = help_of(cmd);
    let tmp = std::env::temp_dir();
    let mut out = tmp.join("h2boot");
    let mut data = content::store::default_data_root();
    #[cfg(feature = "desktop")]
    let mut jobs = std::thread::available_parallelism().map_or(4, |n| n.get());
    let serve = cmd == "serve";
    // A server runs until the game exits.
    let mut slices = if serve { u64::MAX } else { 100_000u64 };
    let mut socket = None;
    let mut system_link = false;
    let mut host_light = false;
    let mut campaign_light = None;
    let mut host_bots = false;
    let mut film = None;
    let mut transfers = 50_000_000u64;
    let mut disc = None;
    let mut stopgaps = true;
    let mut d3d = true;
    let mut bink = true;
    let mut movies = boot::movies_glue::Movies::Auto;
    let mut dsound = true;
    let mut xapi = true;
    let mut fresh = false;
    #[cfg(feature = "desktop")]
    let mut check = false;
    #[cfg(feature = "desktop")]
    let mut build_arch = None;
    #[cfg(feature = "desktop")]
    let mut slim = false;
    #[cfg(feature = "desktop")]
    let mut coverage = None;
    #[cfg(feature = "desktop")]
    let mut no_mappack = false;
    #[cfg(feature = "desktop")]
    let mut no_halo1 = false;
    #[cfg(feature = "desktop")]
    let mut no_halo3 = false;
    #[cfg(feature = "desktop")]
    let mut no_import = false;
    let mut tier = None;
    #[cfg(feature = "desktop")]
    let mut background = false;
    let mut settings_dir = None;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().ok_or_else(|| help.error(format!("{a} needs a value")));
        match a.as_str() {
            "--out" => out = PathBuf::from(val()?),
            "--data" => data = PathBuf::from(val()?),
            #[cfg(feature = "desktop")]
            "--jobs" => jobs = val()?.parse()?,
            "--fresh-data" => fresh = true,
            #[cfg(feature = "desktop")]
            "--check" if cmd == "build" => check = true,
            #[cfg(feature = "desktop")]
            "--arch" if cmd == "build" => {
                let arches = emit::compile::architectures(Some(&val()?))?;
                let [arch] = arches.as_slice() else { bail!("h2 build --arch requires one target") };
                build_arch = Some(*arch);
            }
            #[cfg(feature = "desktop")]
            "--profile" if cmd == "build" => {
                anyhow::ensure!(val()? == "host", "expected --profile host");
                slim = true;
            }
            #[cfg(feature = "desktop")]
            "--coverage" if cmd == "build" => coverage = Some(PathBuf::from(val()?)),
            #[cfg(feature = "desktop")]
            "--background" if cmd == "build" => background = true,
            "--tier" => tier = Some(boot::tier::Choice::parse(&val()?)?),
            "--system-link" => system_link = true,
            "--host-light" => host_light = true,
            "--campaign-light" if serve => {
                anyhow::ensure!(campaign_light.is_none(), "give --campaign-light only once");
                campaign_light = Some(val()?);
            }
            "--film" if cmd != "build" => film = Some(PathBuf::from(val()?)),
            "--host-bots" => host_bots = true,
            "--socket" if serve => socket = Some(PathBuf::from(val()?)),
            "--settings" if cmd != "build" => settings_dir = Some(PathBuf::from(val()?)),
            "--no-stopgaps" => stopgaps = false,
            "--no-d3d" => d3d = false,
            "--no-bink" => bink = false,
            #[cfg(feature = "desktop")]
            "--movies" => movies = boot::movies_glue::Movies::Dir(PathBuf::from(val()?)),
            #[cfg(not(feature = "desktop"))]
            "--movies" => bail!("movie playback needs the desktop feature"),
            "--no-movies" => movies = boot::movies_glue::Movies::Off,
            "--no-dsound" => dsound = false,
            "--no-xapi" => xapi = false,
            #[cfg(feature = "desktop")]
            "--no-mappack" => no_mappack = true,
            #[cfg(feature = "desktop")]
            "--no-halo1" => no_halo1 = true,
            #[cfg(feature = "desktop")]
            "--no-halo3" => no_halo3 = true,
            #[cfg(feature = "desktop")]
            "--no-import" => no_import = true,
            #[cfg(feature = "desktop")]
            #[cfg(not(feature = "desktop"))]
            "--no-mappack" | "--no-halo1" | "--no-halo3" | "--no-import" => {}
            "--slices" => slices = val()?.parse()?,
            "--transfers" => transfers = val()?.parse()?,
            "-h" | "--help" => help.exit(),
            s if s.starts_with('-') => return Err(help.unknown(s)),
            _ if disc.is_none() => disc = Some(PathBuf::from(a)),
            _ => return Err(help.unknown(&a)),
        }
    }
    let mut live = headless_live_config(serve, system_link)?;
    check_host_options(serve, system_link, host_light, host_bots)?;
    if let Some(level) = campaign_light.as_deref() {
        boot::check_campaign_light(level, system_link, |key| std::env::var_os(key))?;
    }
    let light = host_light || campaign_light.is_some();
    let publisher = if host_light {
        leased_publisher(&mut live, |key| std::env::var_os(key))?
    } else {
        None
    };
    if light && (!d3d || !bink || !dsound || !xapi) {
        bail!("light mode needs the guest D3D, Bink, DirectSound and XAPI shims");
    }
    if light && matches!(movies, boot::movies_glue::Movies::Dir(_)) {
        bail!("light mode skips movies; remove --movies");
    }
    let disc = disc
        .or_else(|| std::env::var_os("H2_DISC").map(PathBuf::from))
        .ok_or_else(|| help.error("no disc: give DISC or set H2_DISC"))?;
    // A starter template named as the level (H2_LEVEL=incursion) is built
    // from the disc, served through H2_MAP_DIR and booted as its base's
    // level. Neither command takes a game variant: the map's own plays.
    if cmd != "build"
        && let Some(level) = std::env::var("H2_LEVEL").ok().filter(|l| !l.trim().is_empty())
    {
        #[cfg(feature = "desktop")]
        if let Some(p) = crate::starter_serve::prepare_level(&format!("h2 {cmd}"), &level, &disc, &data, false)? {
            // SAFETY: before the run starts any thread of its own.
            unsafe { std::env::set_var("H2_LEVEL", p.level) };
        }
        #[cfg(not(feature = "desktop"))]
        if level.trim().eq_ignore_ascii_case("incursion") {
            bail!("H2_LEVEL=incursion builds its map from the disc: it needs the desktop build of h2");
        }
    }
    let xbe = boot::read_xbe(&disc)?;
    crate::lend_bumps(&xbe);
    use boot::tier::{Choice, Tier};
    let choice = match tier {
        Some(t) => t,
        None => Choice::from_env()?,
    };
    #[cfg(feature = "desktop")]
    if cmd == "build" {
        // `build` builds one tier: clang's unless asked for the fast one.
        let fast = choice == Choice::Fast;
        let arch = match build_arch {
            Some(arch) => arch,
            None => emit::compile::Arch::target()?,
        };
        anyhow::ensure!(slim == coverage.is_some(), "--profile host and --coverage FILE must be used together");
        anyhow::ensure!(!slim || (!fast && !background), "--profile host requires the foreground clang tier");
        anyhow::ensure!(
            !slim || std::env::var_os(boot::host_audit::MODULE_ENV).is_none_or(|v| v.is_empty()),
            "--profile host conflicts with H2_HOST_MODULE"
        );
        let coverage = coverage.as_deref().map(boot::host_coverage::Coverage::read).transpose()?;
        let lib = if fast {
            boot::tier::check_fast_target(arch)?;
            boot::tier::fast_dylib(&out)
        } else {
            out.join(arch.module_file_name())
        };
        if check {
            let current = if let Some(coverage) = &coverage {
                boot::slim_current_for(&xbe, &lib, arch, coverage)
            } else if fast {
                boot::tier::fast_current(&xbe, &lib)
            } else {
                boot::dylib_current_for(&xbe, &lib, arch)
            };
            eprintln!(
                "h2 build --check: {} is {}",
                lib.display(),
                if current { "current" } else { "out of date" }
            );
            std::process::exit(if current { 0 } else { 3 });
        }
        if let Some(coverage) = &coverage {
            boot::build_slim(&xbe, &out, jobs, arch, coverage)?;
        } else if fast {
            boot::tier::build_fast_for(&xbe, &out, jobs, arch)?;
        } else {
            let _lock = if background {
                match background_lock(&out)? {
                    Some(l) => Some(l),
                    None => {
                        eprintln!("h2 build --background: another build holds {}; leaving it to that one", out.display());
                        return Ok(());
                    }
                }
            } else {
                None
            };
            boot::build_for(&xbe, &out, jobs, arch)?;
        }
        // The store is extracted on compile, once the image is built
        // (docs/tools/workspace/asset-store.md, "Extraction on compile"). A host
        // slim build has no data root of its own to fill.
        if !slim {
            crate::store_prepare::on_build(&disc, &data)?;
        }
        return Ok(());
    }
    // `serve` never builds, and runs clang's module unless told otherwise.
    let choice = if serve && tier.is_none() && std::env::var_os("H2_TIER").is_none() { Choice::Clang } else { choice };
    #[cfg(any(unix, windows))]
    let between_slices;
    let lib = if serve {
        let plan = if host_light {
            boot::tier::plan_light(&xbe, &out, choice)
        } else {
            boot::tier::plan(&xbe, &out, choice)
        };
        anyhow::ensure!(
            campaign_light.is_none() || plan.tier == Tier::Clang,
            "--campaign-light requires the full clang module"
        );
        if plan.build {
            bail!(
                "h2 serve: {} isn't built for this image and this h2; build it with `h2 build{}` first (serve never builds)",
                plan.dylib.display(),
                if plan.tier == Tier::Fast { " --tier fast" } else { "" }
            );
        }
        let path = socket.unwrap_or_else(agent_proto::default_socket);
        // SAFETY: set before the run starts any thread; boot reads it once.
        unsafe { std::env::set_var(agent_proto::ENV, &path) };
        #[cfg(unix)]
        {
            between_slices = stop_on_signal(path, light)?;
            // Install the signal handler first so a lost editor follows
            // the same shutdown path as an explicit SIGTERM.
            if let Some(parent) = crate::editor_parent::Parent::from_env() {
                crate::editor_parent::watch_parent(parent);
            }
        }
        #[cfg(windows)]
        {
            between_slices = crate::editor_parent::serve();
        }
        plan.dylib
    } else {
        #[cfg(feature = "desktop")]
        {
            #[cfg(any(unix, windows))]
            {
                between_slices = None;
            }
            boot::tier::prepare(&xbe, &disc, &out, choice, jobs, true)?.dylib
        }
        #[cfg(not(feature = "desktop"))]
        bail!("the host CLI requires h2 serve");
    };
    start_memory_watch(&data);
    if fresh {
        for d in fresh_data_dirs(&data, &[&disc, &out])? {
            std::fs::remove_dir_all(&d).with_context(|| format!("emptying {}", d.display()))?;
        }
    }
    // The packages' convert items: the Map Pack and Halo 1 discs beside
    // the game disc (docs/apps/studio/studio-redesign.md, "Conversions").
    #[cfg(feature = "desktop")]
    crate::package_prepare::before_boot(&disc, &data, no_halo1, no_halo3, no_mappack, no_import);
    // The built-in Firefight kits build on a worker while the game boots.
    #[cfg(feature = "desktop")]
    crate::firefight_kits::start(&disc, &data);
    let host = boot::Host {
        film_out: film,
        #[cfg(any(unix, windows))]
        between_slices,
        host_light,
        host_bots,
        settings: settings_dir.map(|d| settings_store(cmd, &d)),
        ..boot::Host::default()
    };
    // The launch rebuild's import children run with this binary, this
    // start's paths and the tier it runs (agent_proto::rebake::BakeEnv).
    let rebake_tier = match choice {
        Choice::Clang => Some("clang"),
        Choice::Fast => Some("fast"),
        _ => None,
    };
    if let Some(env) = agent_proto::rebake::BakeEnv::of_this_process(disc.clone(), data.clone(), out.clone(), rebake_tier) {
        agent_proto::rebake::set_env(env);
    }
    let opts = boot::RunOpts {
        disc,
        data_root: data,
        max_slices: slices,
        transfers_per_slice: transfers,
        stopgaps,
        trace: Some(out.join("kernel-trace.tsv")),
        d3d,
        bink,
        dsound,
        xapi,
        movies,
    };
    let r = match campaign_light {
        Some(level) => boot::run_campaign_light(&xbe, &lib, &opts, host, &level),
        None => boot::run_hosted_with_publisher(&xbe, &lib, &opts, host, &live, publisher),
    };
    // The kernel's storage may outlive the run (or never drop): store its
    // pending write metadata now. Signals and other abnormal exits fall
    // under the bounded loss in docs/runtime/vfs/storage.md "Write metadata".
    vfs::flush_pending_metadata();
    let r = r?;
    for l in &r.kernel_log {
        println!("DbgPrint: {}", l.trim_end());
    }
    println!(
        "outcome: {}",
        r.outcome.chars().take(400).collect::<String>()
    );
    println!("stop: {}", r.stop);
    println!("last eip: {:#010x}", r.eip);
    Ok(())
}

fn check_host_options(serve: bool, system_link: bool, light: bool, bots: bool) -> Result<()> {
    if light && !(serve && system_link) {
        bail!("--host-light requires h2 serve --system-link");
    }
    if bots && !light {
        bail!("--host-bots requires --host-light");
    }
    Ok(())
}

fn leased_publisher(
    config: &mut boot::LiveConfig,
    env: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Result<Option<boot::HostPublisher>> {
    let values = ["H2_HOST_TOKEN", "H2_HOST_LIVE_URL", "H2_HOST_LEASE_JSON"].map(env);
    if values.iter().all(Option::is_none) {
        return Ok(None);
    }
    let [Some(token), Some(url), Some(json)] = values.map(|v| v.and_then(|s| s.into_string().ok()))
    else {
        bail!("host publication requires H2_HOST_TOKEN, H2_HOST_LIVE_URL and H2_HOST_LEASE_JSON");
    };
    anyhow::ensure!(
        live_proto::bearer_allowed(&url),
        "host publication requires HTTPS or loopback HTTP"
    );
    let lease = serde_json::from_str(&json).context("invalid H2_HOST_LEASE_JSON")?;
    let publisher = boot::HostPublisher::new(lease, token)?;
    config.server_url = Some(url);
    Ok(Some(publisher))
}

/// System Link only needs the XNet boundary. Leave accounts and HTTP unset.
fn headless_live_config(serve: bool, system_link: bool) -> Result<boot::LiveConfig> {
    if system_link && !serve {
        bail!("--system-link requires h2 serve");
    }
    Ok(boot::LiveConfig {
        enabled: system_link,
        ..Default::default()
    })
}

/// `--settings DIR`: our settings store, built as `h2 play` builds its own
/// (`boot::setting_defs::load`): `DIR/settings.toml`, then the environment,
/// then each default. A bad value is logged and the next source used.
fn settings_store(cmd: &str, dir: &Path) -> Arc<settings::Store> {
    let (store, problems) = boot::setting_defs::load(dir, &[]);
    for p in problems {
        eprintln!("h2 {cmd}: {p}");
    }
    eprintln!("h2 {cmd}: settings from {}", settings::path_in(dir).display());
    Arc::new(store)
}

/// `build --background`: lower this process's priority (clang's processes
/// inherit it) and take `out`'s background-build lock, held until the
/// returned file drops; `None` when another build holds it.
#[cfg(feature = "desktop")]
fn background_lock(out: &Path) -> Result<Option<std::fs::File>> {
    std::fs::create_dir_all(out)?;
    let path = boot::tier::background_lock_path(out);
    let f = std::fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    match f.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
        Err(std::fs::TryLockError::Error(error)) => {
            return Err(error).with_context(|| format!("locking {}", path.display()));
        }
    }
    #[cfg(unix)]
    // SAFETY: plain priority change of this process.
    if unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 19) } != 0 {
        eprintln!("warning: build --background: lowering priority: {}", std::io::Error::last_os_error());
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass,
        };
        // Child processes inherit a below-normal priority class by default.
        if unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) } == 0 {
            eprintln!("warning: build --background: lowering priority: {}", std::io::Error::last_os_error());
        }
    }
    Ok(Some(f))
}

/// The directories `--fresh-data` empties (`<data>/disk`, `<data>/metadata`,
/// those that exist), or an error, deleting nothing, when one of them is or
/// contains a path in `keep` (the disc or image, the build output).
fn fresh_data_dirs(data: &Path, keep: &[&Path]) -> Result<Vec<PathBuf>> {
    // Both spellings: as given (made absolute) and with links resolved.
    let forms = |p: &Path| -> Vec<PathBuf> {
        let mut v = Vec::new();
        if let Ok(a) = std::path::absolute(p) {
            v.push(a);
        }
        if let Ok(c) = p.canonicalize() {
            v.push(c);
        }
        v
    };
    let mut out = Vec::new();
    for sub in ["disk", "metadata"] {
        let d = data.join(sub);
        if !d.exists() {
            continue;
        }
        for k in keep {
            if forms(&d)
                .iter()
                .any(|d| forms(k).iter().any(|k| k.starts_with(d)))
            {
                bail!(
                    "--fresh-data would delete {} with {} in it; use another --data",
                    d.display(),
                    k.display()
                );
            }
        }
        out.push(d);
    }
    Ok(out)
}

/// Let a light host finish its recording and upload on the game thread's
/// normal teardown path. Other servers keep their immediate signal exit.
#[cfg(unix)]
fn stop_on_signal(socket: PathBuf, graceful: bool) -> Result<Option<boot::BetweenSlices>> {
    use std::sync::atomic::{AtomicBool, Ordering};

    let stopping = graceful.then(|| Arc::new(AtomicBool::new(false)));
    let signal_stop = stopping.clone();
    // SAFETY: plain sigset operations on a local, and a mask change on
    // this thread before any other thread exists.
    let set = unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::sigaddset(&mut set, libc::SIGTERM);
        let r = libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        if r != 0 {
            bail!(
                "h2 serve: blocking SIGINT/SIGTERM: {}",
                std::io::Error::from_raw_os_error(r)
            );
        }
        set
    };
    std::thread::Builder::new()
        .name("serve-signals".into())
        .spawn(move || {
            let mut sig = 0;
            // SAFETY: waits on the signals blocked above.
            if unsafe { libc::sigwait(&set, &mut sig) } != 0 {
                return;
            }
            eprintln!("h2 serve: signal {sig}: stopping");
            if let Some(stop) = signal_stop {
                stop.store(true, Ordering::Release);
            } else {
                let _ = std::fs::remove_file(&socket);
                vfs::flush_pending_metadata();
                std::process::exit(128 + sig);
            }
        })?;
    let Some(stop) = stopping else {
        return Ok(None);
    };
    Ok(Some(Box::new(move |_| !stop.load(Ordering::Acquire))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "desktop")]
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!([super::HELP_BUILD, super::HELP_RUN, super::HELP_SERVE], &[]);
    }

    #[cfg(not(feature = "desktop"))]
    #[test]
    fn help_documents_every_flag() {
        // The flags only the desktop build reads; the host's serve rejects them.
        cli_help::assert_help_documented!(
            super::HELP_SERVE,
            &[
                "--jobs", "--check", "--arch", "--profile", "--coverage", "--background", "--movies",
                "--no-mappack", "--no-halo1", "--no-halo3", "--no-import",
            ]
        );
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("h2-boot-cmd-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn light_host_and_its_bots_are_explicit_opt_ins() {
        assert!(check_host_options(true, true, true, false).is_ok());
        assert!(check_host_options(true, true, true, true).is_ok());
        assert!(check_host_options(true, true, false, false).is_ok());
        assert!(check_host_options(true, false, true, false).is_err());
        assert!(check_host_options(false, true, true, false).is_err());
        assert!(check_host_options(true, true, false, true).is_err());
    }

    #[test]
    fn campaign_light_is_a_single_offline_level() {
        use boot::check_campaign_light;
        assert!(check_campaign_light("03a_oldmombasa", false, |_| None).is_ok());
        assert!(check_campaign_light(" ", false, |_| None).is_err());
        assert!(check_campaign_light("03a_oldmombasa", true, |_| None).is_err());
        for key in ["H2_SIM", "H2_LEVEL", "H2_BOOT_GFX", "H2_HOST_MODULE"] {
            let err = check_campaign_light("03a_oldmombasa", false, |k| (k == key).then(|| "set".into()))
                .unwrap_err();
            assert!(err.to_string().contains(key));
        }
    }

    #[test]
    fn system_link_enables_accountless_networking_only_on_request() {
        let lan = headless_live_config(true, true).unwrap();
        assert!(lan.enabled);
        assert!(lan.accounts_path.is_none() && lan.server_url.is_none() && !lan.offer_new_account);
        assert!(!headless_live_config(true, false).unwrap().enabled);
        assert!(!headless_live_config(false, false).unwrap().enabled);
        for cmd in ["run", "build"] {
            let error = run(cmd, vec!["--system-link".into()]).unwrap_err();
            assert_eq!(error.to_string(), "--system-link requires h2 serve");
        }
    }

    #[test]
    fn leased_publication_requires_the_complete_child_environment() {
        let mut config = headless_live_config(true, true).unwrap();
        assert!(leased_publisher(&mut config, |_| None).unwrap().is_none());
        for missing in ["H2_HOST_TOKEN", "H2_HOST_LIVE_URL", "H2_HOST_LEASE_JSON"] {
            assert!(
                leased_publisher(&mut config, |key| (key != missing).then(|| "value".into()))
                    .is_err()
            );
        }
        assert!(config.server_url.is_none() && config.accounts_path.is_none());
    }

    #[test]
    fn fresh_data_does_not_delete_its_input() {
        let root = scratch("input");
        let data = root.join("data");
        let image = data.join("disk/Partition1/synthetic.xbe");
        std::fs::create_dir_all(image.parent().unwrap()).unwrap();
        std::fs::write(&image, b"XBEH").unwrap();
        std::fs::create_dir_all(data.join("metadata")).unwrap();
        let out = root.join("out");
        assert!(fresh_data_dirs(&data, &[&image, &out]).is_err());
        // The image inside metadata, or the data dir's partitions as --out.
        assert!(
            fresh_data_dirs(&data, &[&data.join("metadata/x.iso")]).is_err(),
            "inside metadata, by its spelling"
        );
        assert!(
            fresh_data_dirs(&data, &[&data.join("disk")]).is_err(),
            "equal"
        );
        // Spelled with `..` it is still inside.
        assert!(
            fresh_data_dirs(
                &data,
                &[&data.join("metadata/../disk/Partition1/synthetic.xbe")]
            )
            .is_err()
        );
        assert!(image.exists(), "nothing was deleted");
        let elsewhere = root.join("halo2.iso");
        std::fs::write(&elsewhere, b"").unwrap();
        let dirs = fresh_data_dirs(&data, &[&elsewhere, &out]).unwrap();
        assert_eq!(dirs, [data.join("disk"), data.join("metadata")]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `--settings DIR` reads DIR's settings.toml, and the store has what
    /// the settings-gated menus look for (the skulls' settings, which put
    /// the Skulls page on the plan).
    #[test]
    fn settings_come_from_the_given_directory() {
        let dir = scratch("settings");
        std::fs::write(settings::path_in(&dir), "[graphics]\nfov = 100\n").unwrap();
        let store = settings_store("serve", &dir);
        assert_eq!(store.handle::<u32>(boot::setting_defs::FOV.key).get(), 100);
        assert!(
            store.def(boot::skulls::SKULLS[0].key).is_some(),
            "the skulls' settings are on the store"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fresh_data_skips_what_is_not_there() {
        let root = scratch("empty");
        assert!(
            fresh_data_dirs(&root.join("data"), &[&root.join("halo2.iso")])
                .unwrap()
                .is_empty()
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
