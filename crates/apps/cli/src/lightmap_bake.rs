//! Studio's two offline lighting commands boot only to the mounted VFS.
//! The native loader checks the selected map's origin before copying it,
//! so both commands see the same custom map and checksums as the game.
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use cmd_live::lighting::{self, LightmapArgs, ServedMap};

pub fn run(args: Vec<String>) -> Result<()> {
    let mut args = args.into_iter();
    let parsed = match args.next().as_deref() {
        Some("bake") => lighting::parse_bake(args)?,
        Some("lightmaps") => LightmapArgs::parse(args)?,
        _ => bail!("expected lighting bake or lightmaps"),
    };
    let Some(mut a) = parsed else { return Ok(()) };
    // The built-in packages (content/lighting's recipe) come from this
    // binary's checkout, as `h2 play`'s do.
    let checkout = cli_common::repo_root();
    let disc = match a.disc.clone() {
        Some(d) => d,
        None => cli_common::default_disc()?,
    };
    a.disc = Some(disc.clone());
    let data = a.data.clone().unwrap_or_else(content::store::default_data_root);
    a.data = Some(data.clone());
    // The `lighting.bake_memory` setting where no --memory was given.
    if a.memory.is_none() {
        let (store, _) = boot::setting_defs::load(&data, &[]);
        a.memory_from_setting(boot::setting_defs::bake_memory(&store));
    }
    let out = a
        .out
        .clone()
        .or_else(|| std::env::var_os("H2_IMAGE").filter(|v| !v.is_empty()).map(PathBuf::from))
        .unwrap_or_else(|| std::env::temp_dir().join("h2boot"));
    game::native_map::set_checkout(checkout.clone());
    let xbe = boot::read_xbe(&disc)?;
    crate::lend_bumps(&xbe);
    let jobs = std::thread::available_parallelism().map_or(4, |n| n.get());
    let plan = boot::tier::prepare(&xbe, &disc, &out, boot::tier::Choice::from_env()?, jobs, false)
        .context("the game image the bake boots to its files")?;
    let opts = boot::RunOpts {
        disc,
        data_root: data.clone(),
        // The bake exits from `on_vfs`; a boot that never mounts a VFS
        // stops at its first slice.
        max_slices: 1,
        transfers_per_slice: 50_000_000,
        stopgaps: true,
        trace: None,
        d3d: true,
        bink: true,
        dsound: true,
        xapi: true,
        movies: boot::movies_glue::Movies::Off,
    };
    // The boot's clock, read when its VFS is mounted: the `read phases` line's boot.
    let booted = std::time::Instant::now();
    let host = boot::Host {
        // Lighting depends only on the level's own geometry and lights:
        // the saved `game.sandbox` does not change what is baked.
        levels_native: true,
        // Nothing here draws a menu: no map catalogue, level pictures or
        // font kits (`boot::Host::levels_only`).
        levels_only: true,
        on_vfs: Some(Box::new(move |vfs: &Arc<Mutex<vfs::Vfs>>| {
            lighting::set_boot_seconds(booted.elapsed().as_secs_f64());
            eprintln!("{}", boot_phases(booted.elapsed().as_secs_f64()));
            let code = bake_on(vfs, &a, &checkout, &data);
            let _ = std::io::stdout().flush();
            let _ = std::io::stderr().flush();
            // Before the guest runs: nothing of the game's is left to stop.
            std::process::exit(code);
        })),
        ..boot::Host::default()
    };
    eprintln!("lightmaps: booting the game to its files ({})", plan.dylib.display());
    boot::run_hosted(&xbe, &plan.dylib, &opts, host)?;
    bail!("the game booted without mounting its files; nothing was baked")
}

/// The boot's line: its seconds to the mounted VFS and each step that took
/// 0.05 s or more, in the order they began.
fn boot_phases(total: f64) -> String {
    let mut steps = timeline::launch::recorded();
    steps.sort_by_key(|s| s.at);
    let mut line = format!("lightmaps: boot {total:.1} s to the files");
    for s in steps.iter().filter(|s| s.took.as_secs_f64() >= 0.05) {
        line.push_str(&format!("; {} {:.1} s", s.name, s.took.as_secs_f64()));
    }
    line
}

/// The bake over the game's VFS `vfs`: the process's exit code.
fn bake_on(vfs: &Arc<Mutex<vfs::Vfs>>, a: &LightmapArgs, checkout: &std::path::Path, data: &std::path::Path) -> i32 {
    // The native loaders' sources, as the boot mounts them after this.
    let sources = game::native_map::mount(Arc::clone(vfs), None, data);
    let mut serve = |map: &str| -> Result<ServedMap> {
        served_map_file(map, data)
    };
    let result = lighting::lightmaps(a, checkout, &mut serve);
    drop(sources);
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {e:#}");
            1
        }
    }
}

fn served_map_file(
    map: &str,
    root: &std::path::Path,
) -> Result<ServedMap> {
    use std::io::Write;
    let dir = root.join(level_packs::lightmap_bundle::DIRECTORY);
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let name: String = map
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    let file = ServedMap::new(dir.join(format!("{name}.{}.level.map", std::process::id())));
    let path = file.path();
    let mut out = std::io::BufWriter::with_capacity(
        1 << 20,
        std::fs::File::create(path).with_context(|| format!("write {}", path.display()))?,
    );
    game::native_map::write_custom_map(map, &mut out)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    out.flush().with_context(|| format!("write {}", path.display()))?;
    drop(out);
    Ok(file)
}
