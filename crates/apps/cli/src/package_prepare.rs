//! `h2 package prepare`, and the converters `h2 import` and the import at the
//! start of `h2 play`, `h2 run` and `h2 serve` run ([`crate::import_cmd`])
//! (docs/apps/studio/studio-redesign.md, "How the game consumes
//! packages", Prepare; "Conversions"). The game's set (baked, then
//! `<data>/packages/`, under `set.toml`) is read as prepare sees it, and
//! its `convert` items run with the converters `h2` has: the Map Pack
//! install ([`MapPack`]) and the Halo 1 and Halo 3 tag store imports ([`Halo1`],
//! [`Halo3`]). What each
//! converted is stamped under `<data>/packages/stamps/`
//! (`workspace::convert`). A package whose converter finds no disc and has
//! converted nothing before is off at boot, with the reason.
//!
//! The asset store is brought up to date first (`store_prepare`).
//!
//! `map` and `map-patch` items build at boot (`boot::packages::prepare_maps`).
//! The other `h2 package` commands run in `h2-tools`; this one runs the
//! converters, which link the game's disc readers, so it stays in `h2`
//! (`tools::forwards`).
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use cli_help::Help;
use workspace::{Converted, Converter, GameSet};

use crate::h1_import::package::Halo1;
use crate::h3_store_import::package::Halo3;
use crate::mappack_cmd::package::MapPack;

static HELP: Help = Help {
    name: "h2 package prepare",
    usage: &["h2 package prepare [--disc <PATH>] [--data <PATH>] [--force] [--no-halo1] [--no-halo3] [--no-mappack]"],
    summary: "Run the convert items of the game's packages: the Halo 1, Halo 3 and Map Pack imports.",
    commands: &[],
    options: &[
        ("--disc <PATH>", "the Halo 2 disc (default: $H2_DISC, else disc/halo2.iso)"),
        ("--data <PATH>", "the data folder to convert into (default: the data root)"),
        ("--force", "convert everything again, and retry what failed before"),
        ("--no-halo1", "skip the Halo 1 import (or set H2_HALO1=0)"),
        ("--no-halo3", "skip the Halo 3 import (or set H2_HALO3=0)"),
        ("--no-mappack", "skip the Map Pack install (or set H2_MAPPACK=0)"),
    ],
    sections: &[(
        "NOTES",
        &[
            ("each item", "converts once; again when its disc, converter or output changed"),
            ("Halo 1", "needs the Halo 1 disc beside the game disc and Halo 2 extracted"),
            ("Halo 3", "needs halo3.iso beside the game disc"),
            ("Map Pack", "needs the Map Pack disc beside the game disc"),
            ("play, run, serve", "do this before they boot"),
        ],
    )],
    examples: &["h2 package prepare", "h2 package prepare --disc disc/halo2.iso --no-halo3", "h2 package prepare --force"],
    see: &["docs/apps/studio/studio-redesign.md"],
};

/// Which converters run, and whether the stamps are forgotten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opts {
    pub force: bool,
    pub halo1: bool,
    pub halo3: bool,
    pub map_pack: bool,
    /// The Halo 3 disc, when the caller scanned the disc folder and found
    /// it; else the converter looks beside the game disc.
    pub halo3_iso: Option<PathBuf>,
}

/// Run the set's `convert` items for the game disc `disc` into `data`.
pub fn prepare(disc: &Path, data: &Path, o: &Opts, say: &mut dyn FnMut(String)) -> Converted {
    walk(disc, data, o, false, say)
}

/// What [`prepare`] would convert, without converting (`h2 import`'s
/// staleness check).
pub fn look(disc: &Path, data: &Path, o: &Opts, say: &mut dyn FnMut(String)) -> Converted {
    walk(disc, data, o, true, say)
}

fn walk(disc: &Path, data: &Path, o: &Opts, dry: bool, say: &mut dyn FnMut(String)) -> Converted {
    let (baked, problems) = boot::packages::baked();
    for p in problems {
        say(p);
    }
    let set = GameSet::read_unprepared(baked, data, &|_| true);
    let halo1 = Halo1 {
        game_disc: disc.to_owned(),
        data: data.to_owned(),
        force: o.force,
    };
    let halo3 = Halo3 {
        game_disc: disc.to_owned(),
        data: data.to_owned(),
        force: o.force,
        iso: o.halo3_iso.clone(),
    };
    let map_pack = MapPack {
        game_disc: disc.to_owned(),
        data: data.to_owned(),
    };
    let mut converters: Vec<&dyn Converter> = Vec::new();
    if o.map_pack {
        converters.push(&map_pack);
    }
    if o.halo1 {
        converters.push(&halo1);
    }
    if o.halo3 {
        converters.push(&halo3);
    }
    if dry {
        workspace::pending(data, &set.loaded(), &converters, say)
    } else {
        workspace::convert(data, &set.loaded(), &converters, o.force, say)
    }
}

/// The lines a run ends with. `offs`: name the packages left off for want
/// of a disc (the boot leaves those to `packages.list`).
pub fn summary(out: &Converted, offs: bool) -> Vec<String> {
    let mut lines = Vec::new();
    if offs {
        for o in &out.off {
            lines.push(format!("{} is off: {}", o.package, o.why));
        }
    }
    for f in &out.failed {
        lines.push(match &f.unit {
            Some(u) => format!("{} item {} {u}: {}", f.package, f.item, f.why),
            None => format!("{} item {}: {}", f.package, f.item, f.why),
        });
    }
    // `out.skipped` (an item whose converter is switched off for this run)
    // is not said: the player chose the switch, and the maps it covers are
    // not in the counts below.
    if !out.ran.is_empty() || out.held > 0 || out.not_retried > 0 {
        let mut line = format!("{} map(s) converted, {} already up to date", out.ran.len(), out.held);
        if out.not_retried > 0 {
            line += &format!(
                ", {} failed before and not tried again (--force tries)",
                out.not_retried
            );
        }
        lines.push(line);
    }
    lines
}

/// Before the game boots: import every source the disc folder holds that is
/// stale, with no question ([`crate::import_cmd::at_start`]), and log one
/// line per source. A map that failed for this converter version stays
/// failed (`--force` tries again). Never fails.
pub fn before_boot(
    disc: &Path,
    data: &Path,
    no_halo1: bool,
    no_halo3: bool,
    no_mappack: bool,
    no_import: bool,
) {
    let enable = crate::import_cmd::Enable::from_flags(no_halo1, no_halo3, no_mappack);
    crate::import_cmd::at_start(disc, data, enable, no_import);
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

fn parse(args: &[String]) -> Result<Args> {
    let mut out = Args::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |what: &str| {
            it.next()
                .filter(|v| !v.starts_with("--"))
                .map(PathBuf::from)
                .ok_or_else(|| HELP.error(format!("{what} needs a path")))
        };
        match a.as_str() {
            "--disc" => out.disc = Some(value("--disc")?),
            "--data" => out.data = Some(value("--data")?),
            "--force" => out.force = true,
            "--no-halo1" => out.no_halo1 = true,
            "--no-halo3" => out.no_halo3 = true,
            "--no-mappack" => out.no_mappack = true,
            other => return Err(HELP.unknown(other)),
        }
    }
    Ok(out)
}

/// `h2 package prepare ...` (the words after `prepare`).
pub fn run(args: Vec<String>) -> Result<()> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        HELP.exit();
    }
    let a = parse(&args)?;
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
        halo3_iso: None,
    };
    // The store first: the one place a stale store extracts besides
    // `h2 build`.
    if let Err(e) = crate::store_prepare::prepare(&disc, &data, false, &mut |s| println!("{s}")) {
        eprintln!("store: {e:#}");
    }
    let out = prepare(&disc, &data, &o, &mut |s| println!("{s}"));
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
    use workspace::{ConvertFailed, InputOff, Ran};

    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }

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
        assert!(parse(&words(&["--data"])).unwrap_err().to_string().contains("--data"));
        assert!(parse(&words(&["--what"])).unwrap_err().to_string().contains("--what"));
    }

    #[test]
    fn the_summary_names_what_is_off_only_when_asked() {
        let out = Converted {
            ran: vec![Ran {
                package: "halo1".into(),
                item: 0,
                unit: "a10".into(),
            }],
            held: 2,
            off: vec![InputOff {
                package: "map-pack".into(),
                item: 0,
                why: "no Map Pack disc".into(),
            }],
            failed: vec![ConvertFailed {
                package: "halo1".into(),
                item: 0,
                unit: Some("b30".into()),
                why: "invented".into(),
            }],
            ..Converted::default()
        };
        let with = summary(&out, true);
        assert_eq!(with[0], "map-pack is off: no Map Pack disc");
        assert_eq!(with[1], "halo1 item 0 b30: invented");
        assert_eq!(with[2], "1 map(s) converted, 2 already up to date");
        assert_eq!(summary(&out, false).len(), 2);
    }
}
