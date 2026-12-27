//! The native Halo 3 command and package adapter. Both use the same
//! disc reader and converter as web-runtime.

use std::path::{Path, PathBuf};
use anyhow::{Result, anyhow};
use cli_help::Help;
pub use h3_import::h3_store_import::*;
use h3_import::DiscRef;

pub fn disc_maps(path: &Path) -> Result<Vec<String>> {
    h3_import::h3_store_import::disc_maps(&DiscRef::Path(path.to_owned()))
}

/// The playable maps of the disc at `path` and of the loose maps `loose`,
/// in import order (docs/games/h3/import.md, "Loose maps").
pub fn disc_and_loose_maps(path: &Path, loose: &[PathBuf]) -> Result<Vec<String>> {
    let disc = DiscRef::Path(path.to_owned());
    h3_import::h3_store_import::source_maps(h3_import::h3_store_maps::Maps { disc: &disc, loose })
}

static HELP: Help = Help {
    name: "h2 import halo3",
    usage: &["h2 import halo3 [HALO3_ISO] [OPTIONS]"],
    summary: "Import Halo 3 levels into the tag store, converted to Halo 2 tags.",
    commands: &[],
    options: &[
        ("--map <NAME>", "select a multiplayer map or a campaign mission (experimental opening), repeatable. Default is all multiplayer maps and the nine gameplay missions"),
        ("--data <DIR>", "the data root, as for `h2 play`"),
        ("--h3x <DIR>", "also import the loose Halo 3 maps in DIR and its subfolders, repeatable. Default is the ones in the disc's folder and its subfolders"),
        ("--no-h3x", "leave out the loose Halo 3 maps"),
        ("--force", "convert maps again, even one already imported"),
        ("--dry-run", "say what would be imported; write nothing"),
        ("--verbose", "also print per-tag notes, conversion losses and phase timings (saved in <data>/tags/halo3/import.log and losses.txt)"),
        ("--lightmaps-only", "write only each BSP's lightmap bundles; no tag, store or pack is touched"),
    ],
    sections: &[
        ("ARGUMENTS", &[("HALO3_ISO", "the Halo 3 disc (default: disc/halo3.iso)")]),
        (
            "NOTES",
            &[
                ("Halo 2 first", "extract Halo 2 into the store first (`h2 tags extract`)"),
                ("errors", "unresolved conversions return a nonzero exit status, including cached and shared errors. See tags/halo3/errors.txt"),
                ("skipped", "a map whose SHA-256 is recorded and whose parts are all current; one whose HUD or strings part alone changed runs that step alone"),
            ],
        ),
        ("EXIT STATUS", &[("0", "no map failed and no named conversion errors remain"), ("1", "a map failed or a conversion error remains")]),
    ],
    examples: &["h2 import halo3", "h2 import halo3 --map guardian --dry-run", "h2 import halo3 --map guardian --lightmaps-only"],
    see: &[],
};

/// The parsed command line.
#[derive(Debug, PartialEq)]
pub struct Args {
    /// The disc (`None`: `disc/halo3.iso`).
    pub iso: Option<PathBuf>,
    /// The data root.
    pub data: Option<PathBuf>,
    /// The maps (`--map`); none selects every playable map ([`disc_maps`]).
    pub maps: Vec<String>,
    /// `--force`.
    pub force: bool,
    /// `--dry-run`.
    pub dry_run: bool,
    /// `--lightmaps-only`: [`import_lightmaps`].
    pub lightmaps_only: bool,
    /// `--verbose`.
    pub verbose: bool,
    /// `--h3x`: folders of loose maps (none: the disc's folder).
    pub h3x: Vec<PathBuf>,
    /// `--no-h3x`.
    pub no_h3x: bool,
}

/// Parses the arguments after `h2 import halo3`.
pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut a =
        Args { iso: None, data: None, maps: Vec::new(), force: false, dry_run: false, lightmaps_only: false, verbose: false, h3x: Vec::new(), no_h3x: false };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--force" => a.force = true,
            "--dry-run" => a.dry_run = true,
            "--lightmaps-only" => a.lightmaps_only = true,
            "--verbose" => a.verbose = true,
            "--map" => a.maps.push(it.next().ok_or("--map needs a map name")?.to_ascii_lowercase()),
            "--data" => a.data = Some(it.next().ok_or("--data needs a folder")?.into()),
            "--h3x" => a.h3x.push(it.next().ok_or("--h3x needs a folder of maps")?.into()),
            "--no-h3x" => a.no_h3x = true,
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            _ if a.iso.is_none() => a.iso = Some(arg.into()),
            _ => return Err(format!("unexpected argument {arg}")),
        }
    }
    Ok(a)
}

/// `h2 import halo3`.
pub fn run(args: &[String]) -> Result<()> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        HELP.exit();
    }
    let a = parse(args).map_err(|e| crate::h1_cmd::parse_failed(&HELP, e))?;
    let iso = a.iso.unwrap_or_else(|| crate::repo_root().join("disc").join("halo3.iso"));
    crate::safe_out::protect(&iso);
    let data = a.data.unwrap_or_else(content::store::default_data_root);
    let loose = loose_of(&iso, &a.h3x, a.no_h3x)?;
    let maps: Vec<String> = if a.maps.is_empty() {
        // A level somebody deleted comes back when it is asked for by name.
        let away = h1_store::away::stems(h1_store::key::Game::Halo3, &content::store::tags_root(&data));
        let (away, maps): (Vec<String>, Vec<String>) = disc_and_loose_maps(&iso, &loose)?.into_iter().partition(|m| away.contains(m));
        if !away.is_empty() {
            println!("deleted before, so not converted: {} (`--map <NAME>` has one back)", away.join(", "));
        }
        maps
    } else {
        a.maps
    };
    let content_dir = crate::repo_root().join("content");
    let req = Request {
        iso: &DiscRef::Path(iso),
        loose: &loose,
        data: &data,
        maps: &maps,
        content: &content_dir,
        force: a.force,
        dry_run: a.dry_run,
        verbose: a.verbose,
    };
    if a.lightmaps_only {
        let sum = import_lightmaps(&req, &mut |s| println!("{s}"))?;
        let failed: Vec<String> =
            sum.maps.iter().filter_map(|m| m.failed.as_ref().map(|why| format!("{}: {why}", m.stem))).collect();
        println!("{} map(s) had their lightmaps imported", sum.maps.iter().filter(|m| m.failed.is_none()).count());
        if !failed.is_empty() {
            return Err(anyhow!("{} map(s) not imported:\n  {}", failed.len(), failed.join("\n  ")));
        }
        return Ok(());
    }
    let sum = import(&req, &mut |s| println!("{s}"))?;
    let entered: Vec<&str> =
        sum.maps.iter().filter(|m| m.level.entered).map(|m| m.stem.as_str()).collect();
    println!(
        "{} map(s) converted, {} named error(s); levels entered: {}; store {}",
        sum.maps.iter().filter(|m| !m.skipped && m.failed.is_none()).count(),
        sum.rejection_count(),
        if entered.is_empty() { "none".to_owned() } else { entered.join(", ") },
        content::store::tags_root(&data).display()
    );
    sum.check_complete()
}

/// The loose maps of `h3x` (each folder and its subfolders), else of the
/// disc's folder; none with `--no-h3x`. A named folder with no Halo 3 map
/// is an error.
fn loose_of(iso: &Path, h3x: &[PathBuf], no_h3x: bool) -> Result<Vec<PathBuf>> {
    if no_h3x {
        return Ok(Vec::new());
    }
    if h3x.is_empty() {
        let dir = iso.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        return Ok(h3_import::h3_store_maps::loose_maps(dir));
    }
    let mut out = Vec::new();
    for dir in h3x {
        let found = h3_import::h3_store_maps::loose_maps(dir);
        if found.is_empty() {
            return Err(anyhow!("--h3x {}: no Halo 3 map there", dir.display()));
        }
        out.extend(found);
    }
    Ok(out)
}

#[path = "h3_import_package.rs"]
pub mod package;

#[cfg(test)]
mod help_tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }
}

#[cfg(test)]
mod arguments {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn the_arguments_are_a_disc_maps_a_data_root_and_two_switches() {
        let a = parse(&s(&["x.iso", "--map", "Guardian", "--map", "riverworld", "--data", "d", "--force", "--dry-run"]))
            .unwrap();
        assert_eq!(a.iso, Some("x.iso".into()));
        assert_eq!(a.maps, s(&["guardian", "riverworld"]));
        assert_eq!(a.data, Some("d".into()));
        assert!(a.force && a.dry_run);
        assert!(parse(&s(&["--disc", "h2.iso"])).is_err());
        let none = parse(&[]).unwrap();
        assert_eq!((none.iso, none.maps.is_empty(), none.force), (None, true, false));
        assert!(parse(&s(&["--map"])).is_err());
        assert!(parse(&s(&["--bogus"])).is_err());
        assert!(parse(&s(&["a.iso", "b.iso"])).is_err());
    }

    #[test]
    fn h3x_names_folders_of_loose_maps_and_no_h3x_leaves_them_out() {
        let a = parse(&s(&["--h3x", "a", "--h3x", "b"])).unwrap();
        assert_eq!(a.h3x, [PathBuf::from("a"), PathBuf::from("b")]);
        assert!(!a.no_h3x);
        assert!(parse(&s(&["--no-h3x"])).unwrap().no_h3x);
        assert!(parse(&s(&["--h3x"])).is_err());
        assert!(loose_of(Path::new("x.iso"), &[PathBuf::from("a")], true).unwrap().is_empty());
        let e = loose_of(Path::new("x.iso"), &[PathBuf::from("/nonexistent/h3x")], false).unwrap_err();
        assert!(e.to_string().contains("no Halo 3 map"), "{e}");
    }

    #[test]
    fn lightmaps_only_is_a_switch_that_reads_no_other_argument() {
        let a = parse(&s(&["--map", "guardian", "--lightmaps-only", "--data", "/data"])).unwrap();
        assert_eq!(a.maps, ["guardian"]);
        assert_eq!(a.data, Some("/data".into()));
        assert_eq!(a.iso, None);
        assert!(a.lightmaps_only && !a.force && !a.dry_run);
        assert!(!parse(&s(&["--map", "guardian"])).unwrap().lightmaps_only);
    }
}
