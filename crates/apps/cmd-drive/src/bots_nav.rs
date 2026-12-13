//! `h2 bots nav`: build the bots' nav mesh and walls for disc and store maps, cached
//! under the data root (docs/live/bots/bots.md, stage 2). Derived from the
//! user's disc, so the files stay on this machine. The game builds the
//! same files by itself (`bots::autonav`); this is the same worker, run in
//! the foreground.
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use bots::autonav::{Region, Source, Worker};
use cli_help::Help;

static HELP: Help = Help {
    name: "h2 bots",
    usage: &["h2 bots nav <MAP|all> [OPTIONS]", "h2 bots test [OPTIONS]", "h2 bots verdict <LOG>"],
    summary: "Build the bots' nav meshes, or run and judge a Clankers test game.",
    commands: &[
        ("nav <MAP|all>", "build the nav mesh and walls of a map, or of every disc multiplayer map"),
        ("test", "run Clankers in a Live custom game on this Mac (`h2 bots test --help`)"),
        ("verdict <LOG>", "print the verdict of a bots.log again (`h2 bots verdict --help`)"),
    ],
    options: &[],
    sections: &[],
    examples: &["h2 bots nav lockout", "h2 bots nav all", "h2 bots test --count 5"],
    see: &["docs/live/bots/bots.md"],
};

static HELP_NAV: Help = Help {
    name: "h2 bots nav",
    usage: &["h2 bots nav <MAP|all> [--force] [--disc <PATH>] [--data <PATH>]"],
    summary: "Build each map's bot nav mesh and line-of-sight walls from its collision into the data root.",
    commands: &[],
    options: &[
        ("--force", "rebuild and skip the shared cache (a named map always does)"),
        ("--disc <PATH>", "the disc .iso to read maps from (default: the repo disc or H2_DISC)"),
        ("--data <PATH>", "the data root to write <data>/bots/ into (default: the one `h2 play` uses)"),
    ],
    sections: &[(
        "ARGUMENTS",
        &[
            ("<MAP>", "a disc or imported map such as lockout or halo3_guardian, or a .map file"),
            ("all", "every disc multiplayer map whose file is missing or stale"),
        ],
    ), (
        "ENVIRONMENT",
        &[("H2_BOTS_NAV_AUTO=0", "stop the game building missing meshes when it runs")],
    )],
    examples: &["h2 bots nav lockout", "h2 bots nav all --data /tmp/h2data"],
    see: &["docs/live/bots/bots.md"],
};
/// The bin supplies the game's level resolver and image builder. Only a
/// name outside the store may fall through to the disc.
pub type StoreSource = fn(Option<&Path>, &Path, &str) -> Result<Option<Box<dyn Source>>>;

pub fn run(args: Vec<String>, store: StoreSource) -> Result<()> {
    let mut args = args.into_iter();
    match args.next().as_deref() {
        Some("nav") => {}
        Some("-h" | "--help") | None => HELP.exit(),
        Some(other) => return Err(HELP.error(format!("unknown bots command {other}"))),
    }
    let (mut positional, mut disc, mut data, mut force) = (Vec::new(), None, None, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--disc" => {
                disc = Some(PathBuf::from(
                    args.next().context("--disc needs an ISO path")?,
                ))
            }
            "--data" => {
                data = Some(PathBuf::from(
                    args.next().context("--data needs a directory")?,
                ))
            }
            "--force" => force = true,
            "-h" | "--help" => HELP_NAV.exit(),
            s if s.starts_with('-') => return Err(HELP_NAV.unknown(s)),
            _ => positional.push(a),
        }
    }
    let [map] = positional.as_slice() else {
        return Err(HELP_NAV.error("nav takes one map name, a map file, or `all`"));
    };
    let data = data.unwrap_or_else(content::store::default_data_root);
    let out = bots::cache::dir(&data);
    std::fs::create_dir_all(&out).with_context(|| format!("creating {}", out.display()))?;
    let all = map == "all";
    let sources = if all {
        disc_maps(&disc.map(Ok).unwrap_or_else(super::default_disc)?)?
    } else {
        vec![one(map, disc, &data, store)?]
    };
    let mut sources = Some(sources);
    let (worker, _) = Worker::new(out, Box::new(move || sources.take().unwrap_or_default()));
    let sum = worker
        .shared_cache(bots::autonav::shared_cache_dir())
        .force(force || !all)
        .any_kind(!all)
        .log(|l| println!("{l}"))
        .run();
    if !sum.failed.is_empty() {
        bail!("{} maps failed", sum.failed.len());
    }
    Ok(())
}

/// The nav step of `h2 import`'s "Finishing" (docs/apps/cli/import.md): the
/// disc's multiplayer maps whose mesh is missing or stale, built in the
/// foreground into `data`'s bots directory, `log` told each line. Maps
/// already fresh are kept; the game builds none at launch.
pub fn build_all(disc: &Path, data: &Path, log: impl FnMut(&str) + Send + 'static) -> Result<bots::autonav::Summary> {
    let out = bots::cache::dir(data);
    std::fs::create_dir_all(&out).with_context(|| format!("creating {}", out.display()))?;
    let mut sources = Some(disc_maps(disc)?);
    let (worker, _) = Worker::new(out, Box::new(move || sources.take().unwrap_or_default()));
    Ok(worker.shared_cache(bots::autonav::shared_cache_dir()).log(log).run())
}

/// Makes sure `map`'s nav mesh and visibility grid are in `data`'s bots
/// directory before a run that does not build them itself (`h2 sim` sets
/// `H2_BOTS_NAV_AUTO=0`): a fresh file is kept, a finished build in the
/// shared cache is copied, and anything else is built here, in the
/// foreground. A Firefight kit map (`firefight-<base>`) plays on its base
/// map's mesh. A build that fails is an error naming the map.
pub fn ensure(disc: &Path, data: &Path, map: &str, store: StoreSource) -> Result<()> {
    let base = map.strip_prefix("firefight-").unwrap_or(map);
    let source = one(base, Some(disc.to_owned()), data, store)
        .with_context(|| format!("the bots' nav for {base}: finding the map"))?;
    ensure_with(source, data, base, bots::autonav::shared_cache_dir())
}

fn ensure_with(source: Box<dyn Source>, data: &Path, map: &str, shared: Option<PathBuf>) -> Result<()> {
    let out = bots::cache::dir(data);
    std::fs::create_dir_all(&out).with_context(|| format!("creating {}", out.display()))?;
    let mut sources = Some(vec![source]);
    let (worker, _) = Worker::new(out.clone(), Box::new(move || sources.take().unwrap_or_default()));
    let sum = worker
        .shared_cache(shared)
        .any_kind(true)
        .log(|l| eprintln!("h2 sim: bots nav: {l}"))
        .run();
    anyhow::ensure!(
        sum.failed.is_empty(),
        "the bots' nav for {map} did not build into {} ({}): run `h2 bots nav {map} --data {}` to see why",
        out.display(),
        sum.failed.join(", "),
        data.display()
    );
    Ok(())
}

/// The disc's `maps\*.map`, each a region of the image.
pub fn disc_maps(disc: &Path) -> Result<Vec<Box<dyn Source>>> {
    let mut iso = super::open_iso(disc)?;
    let partition = iso.partition_offset();
    Ok(iso
        .entries()?
        .iter()
        .filter(|e| {
            let p = e.path.to_ascii_lowercase();
            !e.is_dir && p.starts_with("/maps/") && p.ends_with(".map") && p.matches('/').count() == 2
        })
        .map(|e| disc_region(disc, partition, e))
        .collect())
}

fn disc_region(disc: &Path, partition: u64, e: &xiso::Entry) -> Box<dyn Source> {
    let name = e.path.rsplit('/').next().unwrap_or(&e.path);
    let key = name[..name.len() - ".map".len()].to_owned();
    let disc = disc.to_path_buf();
    Box::new(Region::new(
        key,
        partition + u64::from(e.sector) * xiso::SECTOR,
        e.size.into(),
        Box::new(move || {
            Ok(Box::new(std::io::BufReader::new(std::fs::File::open(&disc)?)))
        }),
    ))
}

/// Explicit files and disc paths stay literal. An imported name resolves
/// through the game's level index before a DVD file is considered.
fn one(name: &str, disc: Option<PathBuf>, data: &Path, store: StoreSource) -> Result<Box<dyn Source>> {
    if Path::new(name).is_file() {
        return Ok(Box::new(Region::file(PathBuf::from(name))));
    }
    let name = match name.split_once(['/', '\\']) {
        Some((source, stem)) if source.eq_ignore_ascii_case("halo2") => stem,
        Some((source, _)) if source.eq_ignore_ascii_case("maps") || source.is_empty() => name,
        _ => match store(disc.as_deref(), data, name)? {
            Some(source) => return Ok(source),
            None => name,
        },
    };
    let disc = disc.map(Ok).unwrap_or_else(super::default_disc)?;
    let mut iso = super::open_iso(&disc)?;
    let mut path = name.trim_start_matches(['/', '\\']).replace('\\', "/");
    if !path.to_ascii_lowercase().ends_with(".map") {
        path.push_str(".map");
    }
    if !path.contains('/') {
        path = format!("maps/{path}");
    }
    let entry = iso.find(&path)?;
    Ok(disc_region(&disc, iso.partition_offset(), &entry))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!([super::HELP, super::HELP_NAV], &[]);
    }

    #[test]
    fn explicit_disc_paths_bypass_the_store_even_when_the_disc_is_missing() {
        let missing = std::env::temp_dir().join(format!("missing-nav-{}.iso", std::process::id()));
        for name in ["halo2/zanzibar", "maps/zanzibar.map", r"\maps\zanzibar.map"] {
            let result = one(name, Some(missing.clone()), Path::new("."), |_, _, _| {
                panic!("an explicit disc path must not consult the store")
            });
            assert!(result.is_err());
        }
    }

    #[test]
    fn imported_nav_uses_the_header_name_and_replaces_a_same_name_disc_mesh() {
        use bots::autonav::{self, Status};
        use bots::cache::MapData;

        struct Imported;
        impl Source for Imported {
            fn key(&self) -> &str {
                "halo3_zanzibar"
            }
            fn header(&mut self) -> Result<Vec<u8>, String> {
                let mut h = vec![0u8; autonav::MAP_HEADER_LEN];
                h[..4].copy_from_slice(b"daeh");
                h[4..8].copy_from_slice(&8u32.to_le_bytes());
                h[0x140..0x144].copy_from_slice(&1u32.to_le_bytes());
                h[0x198..0x1a0].copy_from_slice(b"zanzibar");
                h[0x7fc..].copy_from_slice(b"toof");
                Ok(h)
            }
            fn build(&mut self) -> Result<Vec<MapData>, String> {
                use bots::nav::{NavMesh, Poly};
                let face = Poly::new(vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 2.0, 0.0]]);
                Ok(vec![MapData {
                    nav: NavMesh::new(vec![face], vec![]),
                    ..MapData::default()
                }])
            }
        }

        let data = std::env::temp_dir().join(format!("nav-overlap-{}", std::process::id()));
        let dir = bots::cache::dir(&data);
        let mut header = Imported.header().unwrap();
        let imported = autonav::fingerprint(&header);
        header[0x2d0] ^= 1;
        let disc = autonav::fingerprint(&header);
        autonav::write_map(&dir, "zanzibar", disc, &[MapData::default()]).unwrap();
        let source = one("halo3_zanzibar", None, &data, |_, _, name| {
            assert_eq!(name, "halo3_zanzibar");
            Ok(Some(Box::new(Imported)))
        }).unwrap();
        ensure_with(source, &data, "halo3_zanzibar", None).unwrap();
        assert_eq!(autonav::status(&dir, "zanzibar", imported), Status::Fresh);
        assert_eq!(autonav::status(&dir, "zanzibar", disc), Status::OtherMap);
        assert_eq!(autonav::status(&dir, "halo3_zanzibar", imported), Status::Missing);
        std::fs::remove_dir_all(&data).unwrap();
    }

    /// A map whose nav cannot be built stops the run with the map named,
    /// rather than running bots that only roam.
    #[test]
    fn a_nav_that_does_not_build_is_a_named_error() {
        let t = std::env::temp_dir().join(format!("cli-bots-ensure-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(&t).unwrap();
        let map = t.join("broken.map");
        std::fs::write(&map, b"not a map").unwrap();
        let e = ensure_with(Box::new(Region::file(map)), &t.join("data"), "broken", None).unwrap_err();
        let text = e.to_string();
        assert!(text.starts_with("the bots' nav for broken did not build"), "{text}");
        assert!(text.contains("h2 bots nav broken --data"), "{text}");
        std::fs::remove_dir_all(&t).unwrap();
    }

    /// Against the user's disc (`H2_DISC` or `disc/`), read in place: every
    /// multiplayer map builds into a scratch directory, then a second pass
    /// finds them all up to date.
    #[test]
    #[ignore = "needs the user's disc"]
    fn every_multiplayer_map_builds_then_is_up_to_date() {
        let disc = super::super::default_disc().unwrap();
        let out = std::env::temp_dir().join(format!("cli-bots-nav-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&out);
        let pass = || {
            let mut s = Some(disc_maps(&disc).unwrap());
            let (w, _) = Worker::new(out.clone(), Box::new(move || s.take().unwrap_or_default()));
            w.log(|l| println!("{l}")).run()
        };
        let first = pass();
        assert!(first.failed.is_empty(), "{:?}", first.failed);
        assert!(first.built.len() >= 12, "{:?}", first.built);
        assert!(first.built.iter().any(|m| m == "lockout"));
        let again = pass();
        assert!(again.built.is_empty(), "{:?}", again.built);
        assert_eq!(again.fresh, first.built.len());
        std::fs::remove_dir_all(&out).unwrap();
    }
}
