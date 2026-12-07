//! `h2 package prepare`, and the same step before `h2 play`, `h2 run` and
//! `h2 serve` boot (docs/apps/studio/studio-redesign.md, "How the game consumes
//! packages", Prepare; "Conversions"). The game's set (baked, then
//! `<data>/packages/`, under `set.toml`) is read as prepare sees it, and
//! its `convert` items run with the converters (`ark_install::prepare`,
//! shared with `h2 ark` and Studio): the Map Pack install and the Halo 1 and
//! Halo 3 tag store imports. What each converted is stamped under
//! `<data>/packages/stamps/` (`workspace::convert`). A package whose converter finds no disc and has
//! converted nothing before is off at boot, with the reason.
//!
//! The asset store is brought up to date first (`store_prepare`).
//!
//! `map` and `map-patch` items build at boot (`boot::packages::prepare_maps`).
//! The other `h2 package` commands run in `h2-tools`; this one runs the
//! converters, which link the game's disc readers, so it stays in `h2`
//! (`tools::forwards`).
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

pub use ark_install::prepare::{Opts, look, prepare, summary};

const USAGE: &str = "usage: h2 package prepare [--disc <halo2.iso>] [--data DIR] [--force] [--no-halo1] [--no-halo3] [--no-mappack]

Runs the convert items of the game's packages: the Halo 1 import into the
tag store (`h2 import halo1`: the Halo 1 disc beside the game disc and the
Custom Edition folders beside it), the Halo 3 import (`h2 import halo3`: the
halo3.iso beside the game disc, the default maps), and the Map Pack from the
Map Pack disc beside it. Each converts once; one whose disc or converter changed, or whose
output is gone, converts again, and a run that stopped carries on where it
was. The Halo 1 import skips each map the store already has, and waits for
Halo 2 to be extracted into the store. --force converts everything again.
--no-halo1 (or H2_HALO1=0) skips the Halo 1 import, --no-halo3 (or
H2_HALO3=0) the Halo 3 import, --no-mappack (or H2_MAPPACK=0) the Map Pack. h2 play, run and serve do this before they boot.";

/// Before the game boots: look, never extract or convert. A stale store
/// or a map not converted is one line naming `h2 ark` (`ark_cmd::on_launch`),
/// which does the work with progress; a map that failed for this converter version
/// stays failed (`--force` tries again). The disc folder is looked at first
/// ([`crate::ark_cmd::on_launch`]), which may ask to install. The game starts with what is
/// there, so it never draws while it extracts or converts. Never fails.
pub fn before_boot(
    disc: &Path,
    data: &Path,
    no_halo1: bool,
    no_halo3: bool,
    no_mappack: bool,
    no_ark_prompt: bool,
    ark: bool,
) {
    let mut notes: Vec<String> = Vec::new();
    if crate::store_prepare::before_boot(disc, data).is_some() {
        notes.push("Halo 2 store out of date".to_owned());
    }
    let o = Opts {
        force: false,
        halo1: crate::h1_import::auto_enabled(no_halo1),
        halo3: crate::h3_store_import::package::auto_enabled(no_halo3),
        map_pack: crate::mappack_cmd::auto_enabled(no_mappack),
    };
    let r = catch_unwind(AssertUnwindSafe(|| {
        look(disc, data, o, &mut |s| eprintln!("packages: {s}"))
    }));
    match r {
        Ok(out) => {
            if out.to_convert > 0 {
                notes.push(format!("{} maps not converted", out.to_convert));
            }
            // New things in the disc folder, and the notes above: one line
            // naming `h2 ark`, or one question on a terminal.
            crate::ark_cmd::on_launch(disc, data, no_ark_prompt, ark, &notes);
            if out.not_retried > 0 {
                eprintln!(
                    "packages: {} maps failed before and are not tried again (`h2 package prepare --force` tries)",
                    out.not_retried
                );
            }
        }
        Err(_) => {
            crate::ark_cmd::on_launch(disc, data, no_ark_prompt, ark, &notes);
            eprintln!("packages: look stopped; the game starts with what is there");
        }
    }
    // `h2 ark`'s "Finishing" steps (docs/apps/cli/ark.md): named, never run.
    if let Some(line) = ark_line(&boot::ark_stamp::ark_pending(data)) {
        eprintln!("{line}");
    }
}

/// The pre-boot `ark:` line for the finishing steps still pending (`None`:
/// none are).
pub fn ark_line(pending: &[&str]) -> Option<String> {
    (!pending.is_empty()).then(|| {
        format!(
            "ark: {} not finished; run `h2 ark`; the game starts with what is there",
            pending.join(", ")
        )
    })
}

#[cfg(test)]
mod ark_line_tests {
    use super::ark_line;

    #[test]
    fn pending_steps_join_one_line_and_none_is_silent() {
        assert_eq!(ark_line(&[]), None);
        let l = ark_line(&["store levels", "variant port"]).unwrap();
        assert!(l.starts_with("ark: store levels, variant port not finished"));
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    disc: Option<PathBuf>,
    data: Option<PathBuf>,
    force: bool,
    no_halo1: bool,
    no_halo3: bool,
    no_mappack: bool,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut out = Args::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |what: &str| {
            it.next()
                .filter(|v| !v.starts_with("--"))
                .map(PathBuf::from)
                .ok_or_else(|| format!("{what} needs a path"))
        };
        match a.as_str() {
            "--disc" => out.disc = Some(value("--disc")?),
            "--data" => out.data = Some(value("--data")?),
            "--force" => out.force = true,
            "--no-halo1" => out.no_halo1 = true,
            "--no-halo3" => out.no_halo3 = true,
            "--no-mappack" => out.no_mappack = true,
            other => return Err(format!("unexpected argument {other}")),
        }
    }
    Ok(out)
}

/// `h2 package prepare ...` (the words after `prepare`).
pub fn run(args: Vec<String>) -> Result<()> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return Ok(());
    }
    let a = parse(&args).map_err(|e| anyhow::anyhow!("{e}\n\n{USAGE}"))?;
    let disc = a
        .disc
        .or_else(|| std::env::var_os("H2_DISC").map(PathBuf::from))
        .unwrap_or_else(|| crate::repo_root().join("disc").join("halo2.iso"));
    let data = a.data.unwrap_or_else(content::store::default_data_root);
    let o = Opts {
        force: a.force,
        halo1: crate::h1_import::auto_enabled(a.no_halo1),
        halo3: crate::h3_store_import::package::auto_enabled(a.no_halo3),
        map_pack: crate::mappack_cmd::auto_enabled(a.no_mappack),
    };
    // The store first: the one place a stale store extracts besides
    // `h2 build`.
    if let Err(e) = crate::store_prepare::prepare(&disc, &data, false, &mut |s| println!("{s}")) {
        eprintln!("store: {e:#}");
    }
    let out = prepare(&disc, &data, o, &mut |s| println!("{s}"));
    let lines = summary(&out, true);
    if lines.is_empty() {
        println!("no package has a convert item to run");
    }
    for line in &lines {
        println!("{line}");
    }
    if !out.failed.is_empty() {
        bail!("{} conversions failed", out.failed.len());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_flags_read() {
        let a = parse(&words(&["--disc", "x.iso", "--force", "--no-halo1", "--no-halo3"])).unwrap();
        assert_eq!(a.disc, Some(PathBuf::from("x.iso")));
        assert!(a.force && a.no_halo1 && a.no_halo3 && !a.no_mappack);
        let b = parse(&words(&["--force"])).unwrap();
        assert!(!b.no_halo3);
        assert!(parse(&words(&["--data"])).unwrap_err().contains("--data"));
        assert!(parse(&words(&["--what"])).unwrap_err().contains("--what"));
    }
}
