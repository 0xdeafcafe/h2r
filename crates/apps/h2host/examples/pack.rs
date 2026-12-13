//! Packs the tvOS, iOS, Xbox or standalone Quest app's inputs on the Mac
//! (ship/platform/{tvos,ios,xbox,quest}/build.sh).
//!
//!     cargo run --release -p h2host --example pack -- <halo2.iso> <out-dir> \
//!         [--platform tvos|ios|xbox|quest] [--maps demo|all] [--gen DIR] [--no-module]
//!
//! * `<out>/disc/`: the selected disc files, copied
//!   with their tree (keep matching sizes except for the XBE);
//! * `<out>/h2game.framework/`: the generated module, lifted, emitted and
//!   compiled for the platform (`H2_EMIT_TARGET=tvos` or `ios`,
//!   `boot::build`) in `--gen` (default `$TMPDIR/h2<platform>-gen`), with
//!   its stamp and an Info.plist; for `xbox`, `<out>/h2game.dll` and
//!   `<out>/h2game.dll.stamp` instead (`H2_EMIT_TARGET=windows`, which
//!   needs `H2_XWIN`: ship/platform/windows/env.sh). Quest uses
//!   `<out>/libh2game.so` and `<out>/libh2game.so.stamp` (`H2_EMIT_TARGET=android`).
//! * `<out>/bootcache/`: the image's analysis, so the first launch on the
//!   device need not analyse the XBE.
//!
//! `--platform` defaults to tvos.
//!
//! `--maps demo|all` (default all on Quest, demo elsewhere) picks the disc files: `demo` is
//! `DISC_FILES`, `all` the whole disc (`h2host::maps`). Files an earlier
//! pack copied that this one does not want are removed from `<out>/disc/`,
//! so going back to `demo` shrinks the bundle again. The map pack's
//! hard-disk seed is `build.sh`'s (`h2 import-mappack`), not this.
//!
//! The module build is the full-image emit and clang build (about 400 MB
//! of C): run it under the emit gate on a shared machine. `--no-module`
//! skips it.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use h2host::layout::Platform;
use h2host::maps::Maps;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut pos = Vec::new();
    let mut gen_dir = None;
    let mut module = true;
    let mut platform = Platform::Tvos;
    let mut maps = None;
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
            "--maps" => {
                let m = args.next().context("--maps needs demo or all")?;
                maps = Some(
                    Maps::parse(&m).with_context(|| format!("--maps {m}: expected demo or all"))?,
                );
            }
            _ => pos.push(PathBuf::from(a)),
        }
    }
    let [iso, out] = pos.as_slice() else {
        bail!(
            "usage: pack <halo2.iso> <out-dir> [--platform tvos|ios|xbox|quest] [--maps demo|all] [--gen DIR] [--no-module]"
        );
    };
    let gen_dir = gen_dir
        .unwrap_or_else(|| std::env::temp_dir().join(format!("h2{}-gen", platform.emit_target())));
    std::fs::create_dir_all(out)?;
    disc(
        iso,
        &out.join("disc"),
        maps.unwrap_or_else(|| platform.default_maps()),
    )?;
    if module {
        build_module(iso, out, &gen_dir, platform)?;
    }
    Ok(())
}

fn disc(iso: &Path, dest: &Path, maps: Maps) -> Result<()> {
    let mut x = xiso::Xiso::open(BufReader::new(
        File::open(iso).with_context(|| format!("opening {}", iso.display()))?,
    ))?;
    let (mut files, mut bytes) = (0, 0u64);
    let mut keep = std::collections::BTreeSet::new();
    for e in x
        .entries()?
        .iter()
        .filter(|e| maps.wants(&e.path, e.is_dir))
    {
        let rel = PathBuf::from(e.path.trim_start_matches('/'));
        let to = dest.join(&rel);
        keep.insert(rel);
        if e.is_dir {
            std::fs::create_dir_all(&to)?;
            continue;
        }
        std::fs::create_dir_all(to.parent().unwrap())?;
        files += 1;
        bytes += e.size as u64;
        // The executable identifies the module. A different disc revision
        // can have an XBE of the same size. Always copy this small file.
        if !e
            .path
            .trim_start_matches('/')
            .eq_ignore_ascii_case("default.xbe")
            && std::fs::metadata(&to).is_ok_and(|m| m.len() == e.size as u64)
        {
            continue;
        }
        let tmp = to.with_extension("partial");
        x.copy_to(e, &mut File::create(&tmp)?)?;
        std::fs::rename(&tmp, &to)?;
    }
    let (gone, gone_bytes) = h2host::maps::prune(dest, &keep)?;
    if gone > 0 {
        eprintln!(
            "pack: disc: removed {gone} files ({:.0} MB) an earlier pack left",
            gone_bytes as f64 / 1e6
        );
    }
    eprintln!(
        "pack: disc ({maps:?}): {files} files, {:.0} MB in {}",
        bytes as f64 / 1e6,
        dest.display()
    );
    Ok(())
}

fn build_module(iso: &Path, out: &Path, gen_dir: &Path, platform: Platform) -> Result<()> {
    let cache = out.join("bootcache");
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
    boot::register_image_entries();
    let xbe = boot::read_xbe(iso)?;
    let jobs = std::thread::available_parallelism().map_or(4, |n| n.get());
    let lib = boot::build(&xbe, gen_dir, jobs)?;
    let module = out.join(platform.packed_module());
    if let Some(plist) = platform.framework_plist() {
        let fw = module.parent().unwrap();
        std::fs::create_dir_all(fw)?;
        std::fs::write(fw.join("Info.plist"), plist)?;
    }
    if module.canonicalize().ok().as_ref() != Some(&lib.canonicalize()?) {
        std::fs::copy(&lib, &module)?;
        std::fs::copy(
            lib.with_added_extension("stamp"),
            module.with_added_extension("stamp"),
        )?;
    }
    // Only this build's analysis is for the app: the unread-target sets are
    // written on the device, and an older analysis (another analyzer or
    // Cargo.lock) would only be copied over and never match.
    let current = boot::analysis_cache(&xbe).and_then(|p| p.file_name().map(|n| n.to_owned()));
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
