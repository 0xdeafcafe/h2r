//! Packs the tvOS, iOS, Xbox or standalone Quest app's inputs on the Mac
//! (ship/platform/{tvos,ios,xbox,quest}/build.sh).
//!
//!     cargo run --release -p device-pack -- <halo2.iso> <out-dir> \
//!         [--platform tvos|ios|xbox|quest] [--maps demo|all|external] [--gen DIR] [--no-module] [--no-disc]
//!
//! * `<out>/disc/`: the selected disc files, copied
//!   with their tree, keeping byte-identical copies;
//! * `<out>/h2game.framework/`: the generated module, lifted, emitted and
//!   compiled for the platform (`H2_EMIT_TARGET=tvos` or `ios`,
//!   `recomp::build`) in `--gen` (default `$TMPDIR/h2<platform>-gen`), with
//!   its stamp and an Info.plist; for `xbox`, `<out>/h2game.dll` and
//!   `<out>/h2game.dll.stamp` instead (`H2_EMIT_TARGET=windows`, which
//!   needs `H2_XWIN`: ship/platform/windows/env.sh). Quest uses
//!   `<out>/libh2game.so` and `<out>/libh2game.so.stamp` (`H2_EMIT_TARGET=android`).
//! * `<out>/bootcache/`: the image's analysis, so the first launch on the
//!   device need not analyse the XBE.
//!
//! `--platform` defaults to tvos.
//!
//! `--maps demo|all|external` (default all on Apple and Quest, demo on Xbox)
//! chooses the disc files. `external` leaves the ISO on the Apple device.
//! `demo` is `DISC_FILES`, `all` the whole disc (`device_pack::maps`). Files an earlier
//! pack copied that this one does not want are removed from `<out>/disc/`,
//! so going back to `demo` shrinks the bundle again. The map pack's
//! hard-disk seed comes from `device-mappack`.
//!
//! `--no-disc` packs none of them, for an app whose disc the paired computer
//! sends apart from it (docs/apps/device-play/device-play.md).
//!
//! The module build is the full-image emit and clang build (about 400 MB
//! of C): run it under the emit gate on a shared machine. `--no-module`
//! reuses a matching framework and boot cache on Apple.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use device_pack::layout::Platform;
use device_pack::maps::Maps;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut pos = Vec::new();
    let mut gen_dir = None;
    let mut module = true;
    let mut platform = Platform::Tvos;
    let mut maps = None;
    let mut no_disc = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--gen" => {
                gen_dir = Some(PathBuf::from(
                    args.next().context("--gen needs a directory")?,
                ))
            }
            "--platform" => {
                let p = args
                    .next()
                    .context("--platform needs tvos, ios, xbox or quest")?;
                platform = Platform::parse(&p).with_context(|| {
                    format!("--platform {p}: expected tvos, ios, xbox or quest")
                })?;
            }
            "--no-module" => module = false,
            "--no-disc" => no_disc = true,
            "--maps" => {
                let m = args.next().context("--maps needs demo, all or external")?;
                maps = Some(
                    Maps::parse(&m)
                        .with_context(|| format!("--maps {m}: expected demo, all or external"))?,
                );
            }
            _ => pos.push(PathBuf::from(a)),
        }
    }
    let [iso, out] = pos.as_slice() else {
        bail!(
            "usage: device-pack <halo2.iso> <out-dir> [--platform tvos|ios|xbox|quest] [--maps demo|all|external] [--gen DIR] [--no-module] [--no-disc]"
        );
    };
    let maps = maps.unwrap_or_else(|| platform.default_maps());
    maps.validate(platform)?;
    let gen_dir = gen_dir
        .unwrap_or_else(|| std::env::temp_dir().join(format!("h2{}-gen", platform.emit_target())));
    std::fs::create_dir_all(out)?;
    if module || platform != Platform::Quest {
        prepare_module(iso, out, &gen_dir, platform, module)?;
    }
    if no_disc {
        // An Xcode project copies the folder, whatever is in it.
        device_pack::maps::prepare_external(out)?;
        eprintln!("pack: no disc files, the paired computer sends them");
    } else if maps == Maps::External {
        device_pack::maps::prepare_external(out)?;
        eprintln!("pack: external disc, copy the matching ISO to Games/halo2.iso");
    } else {
        disc(iso, &out.join("disc"), maps)?;
    }
    Ok(())
}

fn disc(iso: &Path, dest: &Path, maps: Maps) -> Result<()> {
    if dest.is_symlink() {
        bail!("expected a directory at {}", dest.display());
    }
    let image = File::open(iso).with_context(|| format!("opening {}", iso.display()))?;
    let mut x = xiso::Xiso::open(BufReader::new(&image))?;
    let entries = x.entries()?;
    let (mut files, mut bytes, mut written) = (0, 0u64, 0);
    let mut keep = std::collections::BTreeSet::new();
    for e in entries.iter().filter(|e| maps.wants(&e.path, e.is_dir)) {
        let rel = PathBuf::from(e.path.trim_start_matches('/'));
        if rel
            .components()
            .any(|p| !matches!(p, std::path::Component::Normal(_)))
        {
            bail!("bad disc path {}", e.path);
        }
        let to = dest.join(&rel);
        keep.insert(rel);
        if e.is_dir {
            if to.is_symlink() {
                bail!("expected a directory at {}", to.display());
            }
            std::fs::create_dir_all(&to)?;
            continue;
        }
        std::fs::create_dir_all(to.parent().unwrap())?;
        files += 1;
        bytes += e.size as u64;
        let (start, size) = x.file_range(e);
        let source = xiso::FileSlice::new(&image, start, size);
        if device_pack::maps::pack_file(source, size, &to)
            .with_context(|| format!("packing {}", e.path))?
        {
            written += 1;
        }
    }
    let (gone, gone_bytes) = device_pack::maps::prune(dest, &keep)?;
    if gone > 0 {
        eprintln!(
            "pack: disc: removed {gone} files ({:.0} MB) an earlier pack left",
            gone_bytes as f64 / 1e6
        );
    }
    eprintln!(
        "pack: disc ({maps:?}): {files} files ({written} written), {:.0} MB in {}",
        bytes as f64 / 1e6,
        dest.display()
    );
    Ok(())
}

fn prepare_module(
    iso: &Path,
    out: &Path,
    gen_dir: &Path,
    platform: Platform,
    build: bool,
) -> Result<()> {
    let cache = out.join("bootcache");
    if cache.is_symlink() {
        bail!("expected a directory at {}", cache.display());
    }
    std::fs::create_dir_all(&cache)?;
    // The generator's switches change the module and its stamp; the app on
    // the device computes the stamp with them unset, so they must be here.
    for k in [
        "H2_FASTMEM",
        "H2_PERF",
        "H2_X87_NATIVE",
        "H2_SSE_NATIVE",
        "H2_DIRECT_CALLS",
        "H2_ACCESS_COUNT",
        "H2_PASSES",
        "H2_LIFT_PRUNE",
        "H2_OPT",
    ] {
        if std::env::var_os(k).is_some() {
            bail!("{k} is set; unset it (the app computes the module stamp with the defaults)");
        }
    }
    // SAFETY: set before any thread starts.
    unsafe {
        // A shipped module carries no debug info; the stamp leaves it out.
        std::env::set_var("H2_DEBUG", "none");
        std::env::set_var("H2_EMIT_TARGET", platform.emit_target());
        std::env::set_var("H2_BOOT_CACHE", &cache);
    }
    device_pack::register_image_entries();
    let xbe = recomp::read_xbe(iso)?;
    let module = out.join(platform.packed_module());
    let analysis = recomp::analysis_cache(&xbe);
    let check = || device_pack::layout::check_module(&module, &xbe, analysis.as_deref());
    if let Err(stale) = check() {
        if !build {
            return Err(stale);
        }
        let jobs = std::thread::available_parallelism().map_or(4, |n| n.get());
        let lib = recomp::build(&xbe, gen_dir, jobs)?;
        if module.canonicalize().ok().as_ref() != Some(&lib.canonicalize()?) {
            std::fs::create_dir_all(module.parent().unwrap())?;
            let stamp = module.with_added_extension("stamp");
            if stamp.try_exists()? {
                std::fs::remove_file(&stamp)?;
            }
            std::fs::copy(&lib, &module)?;
            std::fs::copy(lib.with_added_extension("stamp"), stamp)?;
        }
        check()?;
    } else {
        eprintln!("pack: reusing matching game module and boot analysis");
    }
    if let Some(plist) = platform.framework_plist() {
        let fw = module.parent().unwrap();
        std::fs::create_dir_all(fw)?;
        std::fs::write(fw.join("Info.plist"), plist)?;
    }
    // Only this build's analysis is for the app: the unread-target sets are
    // written on the device, and an older analysis (another analyzer or
    // Cargo.lock) would only be copied over and never match.
    let current = analysis.and_then(|p| p.file_name().map(|n| n.to_owned()));
    for e in std::fs::read_dir(&cache)?.flatten() {
        if Some(e.file_name()) != current {
            let _ = std::fs::remove_file(e.path());
        }
    }
    eprintln!(
        "pack: module {:.0} MB at {} (the C and objects stay in {}; delete them when done)",
        std::fs::metadata(&module)?.len() as f64 / 1e6,
        module.display(),
        gen_dir.display()
    );
    Ok(())
}
