//! `h2 bots nav`: build the bots' nav mesh and walls for disc maps, cached
//! under the data root (docs/live/bots/bots.md, stage 2). Derived from the
//! user's disc, so the files stay on this machine. The game builds the
//! same files by itself (`bots::autonav`); this is the same worker, run in
//! the foreground.
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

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
    usage: &["h2 bots nav <MAP|all> [--sandboxes <LIST|all>] [--force] [--disc <PATH>] [--data <PATH>]"],
    summary: "Build each map's bot nav mesh and line-of-sight walls from its collision into the data root.",
    commands: &[],
    options: &[
        ("--sandboxes <LIST|all>", "the sandboxes to build for: native, halo1, halo2, halo3 (comma-separated) or all; one pass per distinct movement profile, each map once, into files keyed by it"),
        ("--force", "rebuild and skip the shared cache (a named map always does)"),
        ("--disc <PATH>", "the disc .iso to read maps from (default: the repo disc or H2_DISC)"),
        ("--data <PATH>", "the data root to write <data>/bots/ into (default: the one `h2 play` uses)"),
    ],
    sections: &[(
        "ARGUMENTS",
        &[
            ("<MAP>", "a disc map name such as lockout, an imported level such as halo1_a10 or halo3_guardian, or a .map file"),
            ("all", "every disc and imported (halo1, halo3 store) multiplayer map whose file is missing or stale"),
        ],
    ), (
        "ENVIRONMENT",
        &[("H2_BOTS_NAV_AUTO=0", "stop the game building missing meshes when it runs")],
    )],
    examples: &["h2 bots nav lockout", "h2 bots nav all --data /tmp/h2data"],
    see: &["docs/live/bots/bots.md"],
};
pub fn run(args: Vec<String>) -> Result<()> {
    let mut args = args.into_iter();
    match args.next().as_deref() {
        Some("nav") => {}
        Some("-h" | "--help") | None => HELP.exit(),
        Some(other) => return Err(HELP.error(format!("unknown bots command {other}"))),
    }
    let (mut positional, mut disc, mut data, mut force) = (Vec::new(), None, None, false);
    let mut sandboxes: Vec<&'static str> = vec!["native"];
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
            "--sandboxes" => {
                let v = args.next().context("--sandboxes needs a list or `all`")?;
                sandboxes = parse_sandboxes(&v).map_err(|e| HELP_NAV.error(e))?;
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
    let out = bots::cache::dir(&data.clone().unwrap_or_else(content::store::default_data_root));
    std::fs::create_dir_all(&out).with_context(|| format!("creating {}", out.display()))?;
    let all = map == "all";
    let root = data.unwrap_or_else(content::store::default_data_root);
    let scratch = scratch_dir();
    let disc = if all {
        Some(disc.map(Ok).unwrap_or_else(super::default_disc)?)
    } else {
        disc
    };
    let mut failed = 0;
    // One build per distinct movement profile: each sandbox's links are
    // made for its own movement and land in files keyed by it, so the
    // game finds them ahead of play. Sandboxes of one profile share a pass.
    for (sandbox, profile) in distinct_profiles(&sandboxes) {
        bots::movement::set_active(profile);
        println!("h2 bots nav: sandbox {sandbox} ({})", profile_files(&profile));
        let sources = if all {
            let disc = disc.as_deref().context("no disc")?;
            dedup_keys(all_sources(disc, &root, &scratch, STORE_MAPS.get().copied())?)
        } else {
            vec![nav_source(disc.as_deref(), &root, &scratch, STORE_MAPS.get().copied(), map, sandbox)?]
        };
        let mut sources = Some(sources);
        let (worker, _) = Worker::new(out.clone(), Box::new(move || sources.take().unwrap_or_default()));
        let sum = worker
            .shared_cache(bots::autonav::shared_cache_dir())
            .force(force || !all)
            .any_kind(!all)
            .log(|l| println!("{l}"))
            .run();
        failed += sum.failed.len();
    }
    bots::movement::set_active(Default::default());
    let _ = std::fs::remove_dir_all(&scratch);
    if failed > 0 {
        bail!("{failed} maps failed");
    }
    Ok(())
}

/// The movement profile a sandbox builds its links for
/// (`MovementProfile::of_model`; Halo 3's table is read by the game, so
/// building ahead of play assumes Halo 2's numbers for it).
fn sandbox_profile(sandbox: &str) -> bots::movement::MovementProfile {
    bots::movement::MovementProfile::of_model(sandbox, None)
}

/// `sandboxes` with their profiles, the first of each distinct profile.
fn distinct_profiles(sandboxes: &[&'static str]) -> Vec<(&'static str, bots::movement::MovementProfile)> {
    let mut out: Vec<(&'static str, bots::movement::MovementProfile)> = Vec::new();
    for &sandbox in sandboxes {
        let profile = sandbox_profile(sandbox);
        if !out.iter().any(|(_, p)| p.hash() == profile.hash()) {
            out.push((sandbox, profile));
        }
    }
    out
}

/// What the profile's files are called, for the log.
fn profile_files(profile: &bots::movement::MovementProfile) -> String {
    bots::cache::file_name_for("<map>", 0, profile)
}

/// The nav step of `h2 import`'s "Finishing" (docs/apps/cli/import.md): the
/// disc's multiplayer maps whose mesh is missing or stale, built in the
/// foreground into `data`'s bots directory, `log` told each line. Maps
/// already fresh are kept; the game builds none at launch.
pub fn build_all(disc: &Path, data: &Path, log: impl FnMut(&str) + Send + 'static) -> Result<bots::autonav::Summary> {
    let out = bots::cache::dir(data);
    std::fs::create_dir_all(&out).with_context(|| format!("creating {}", out.display()))?;
    let scratch = scratch_dir();
    let mut sources = Some(all_sources(disc, data, &scratch, STORE_MAPS.get().copied())?);
    let (worker, _) = Worker::new(out, Box::new(move || sources.take().unwrap_or_default()));
    let sum = worker.shared_cache(bots::autonav::shared_cache_dir()).log(log).run();
    let _ = std::fs::remove_dir_all(&scratch);
    Ok(sum)
}

/// Makes sure `map`'s nav mesh and visibility grid are in `data`'s bots
/// directory before a run that does not build them itself (`h2 sim` sets
/// `H2_BOTS_NAV_AUTO=0`): a fresh file is kept, a finished build in the
/// shared cache is copied, and anything else is built here, in the
/// foreground. A Firefight kit map (`firefight-<base>`) plays on its base
/// map's mesh. `map` is a disc map (`lockout`) or an imported level by the
/// name the game opens it by (`halo1_a10`, `halo3_guardian`); `sandbox`
/// (`native`, `halo1`, `halo2`, `halo3`; `None` is native) is checked, and
/// is the sandbox the run loads the level in. A build that fails is an
/// error naming the map.
pub fn ensure(disc: &Path, data: &Path, map: &str, sandbox: Option<&str>) -> Result<()> {
    let base = map.strip_prefix("firefight-").unwrap_or(map);
    let scratch = scratch_dir();
    // The files the run loads are keyed by its sandbox's movement.
    bots::movement::set_active(sandbox_profile(parse_sandbox(sandbox)?));
    let source = nav_source(
        Some(disc),
        data,
        &scratch,
        STORE_MAPS.get().copied(),
        base,
        parse_sandbox(sandbox)?,
    )
    .with_context(|| format!("the bots' nav for {base}: finding the map"));
    let built = source.and_then(|s| ensure_with(s, data, base, bots::autonav::shared_cache_dir()));
    let _ = std::fs::remove_dir_all(&scratch);
    built
}

/// Builds the imported multiplayer levels' map images into a directory
/// (the second argument, made by the caller), and returns each as a source
/// keyed by the name the game opens it by. Set once by the app that has the
/// game's store (`set_store_maps`); cmd-drive has no game of its own.
pub type StoreMaps = fn(data: &Path, scratch: &Path) -> Vec<Box<dyn Source>>;

static STORE_MAPS: OnceLock<StoreMaps> = OnceLock::new();

/// Registers the imported levels' source (once; a second call is ignored).
pub fn set_store_maps(f: StoreMaps) {
    let _ = STORE_MAPS.set(f);
}

/// Whether `name` is an imported level's map name (`halo1_<stem>`,
/// `halo3_<stem>`) rather than a disc map: store levels never take a disc
/// map's name, so a same-stem pair (`zanzibar`, `halo3_zanzibar`) are two
/// maps with two mesh files.
pub fn is_store_map(name: &str) -> bool {
    name.starts_with("halo1_") || name.starts_with("halo3_")
}

/// The sandbox ids (`sim_bench::config::SANDBOXES`, `game.sandbox`).
const SANDBOXES: [&str; 4] = ["native", "halo1", "halo2", "halo3"];

fn sandbox_id(s: &str) -> Result<&'static str, String> {
    let t = s.trim().to_ascii_lowercase();
    SANDBOXES
        .iter()
        .copied()
        .find(|id| *id == t)
        .ok_or_else(|| format!("unknown sandbox {s:?} (native, halo1, halo2, halo3)"))
}

/// A sandbox id, `None` as native.
fn parse_sandbox(s: Option<&str>) -> Result<&'static str> {
    s.map_or(Ok("native"), |s| sandbox_id(s).map_err(anyhow::Error::msg))
}

/// `--sandboxes`: a comma list of ids, or `all`.
fn parse_sandboxes(v: &str) -> Result<Vec<&'static str>, String> {
    if v.trim().eq_ignore_ascii_case("all") {
        return Ok(SANDBOXES.to_vec());
    }
    let mut out: Vec<&'static str> = Vec::new();
    for part in v.split(',').filter(|p| !p.trim().is_empty()) {
        let id = sandbox_id(part)?;
        if !out.contains(&id) {
            out.push(id);
        }
    }
    if out.is_empty() {
        return Err("--sandboxes names no sandbox".into());
    }
    Ok(out)
}

fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("h2-nav-store-{}", std::process::id()))
}

/// The map to build for `map`: an imported level from the store source,
/// anything else a disc map or a `.map` file. `sandbox` picks no other
/// file: a mesh is keyed by its map's name, which already tells the game's
/// levels apart.
fn nav_source(
    disc: Option<&Path>,
    data: &Path,
    scratch: &Path,
    store: Option<StoreMaps>,
    map: &str,
    sandbox: &str,
) -> Result<Box<dyn Source>> {
    let _ = sandbox;
    if is_store_map(map) && !Path::new(map).is_file() {
        let store = store.with_context(|| format!("{map} is an imported level, and this build has no store to read it from"))?;
        std::fs::create_dir_all(scratch)?;
        return store(data, scratch)
            .into_iter()
            .find(|s| s.key().eq_ignore_ascii_case(map))
            .with_context(|| format!("{map} is not a multiplayer level of the imported store (`h2 import halo1` or `halo3`)"));
    }
    one(map, disc.map(Path::to_owned))
}

/// Every multiplayer map there is: the disc's and the store's.
fn all_sources(
    disc: &Path,
    data: &Path,
    scratch: &Path,
    store: Option<StoreMaps>,
) -> Result<Vec<Box<dyn Source>>> {
    let mut sources = disc_maps(disc)?;
    if let Some(store) = store {
        std::fs::create_dir_all(scratch)?;
        sources.extend(store(data, scratch));
    }
    Ok(sources)
}

/// The first source of each key.
fn dedup_keys(sources: Vec<Box<dyn Source>>) -> Vec<Box<dyn Source>> {
    let mut seen = std::collections::HashSet::new();
    sources
        .into_iter()
        .filter(|s| seen.insert(s.key().to_ascii_lowercase()))
        .collect()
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

/// A map file, or a disc map by name.
fn one(name: &str, disc: Option<PathBuf>) -> Result<Box<dyn Source>> {
    if Path::new(name).is_file() {
        return Ok(Box::new(Region::file(PathBuf::from(name))));
    }
    let disc = disc.map(Ok).unwrap_or_else(super::default_disc)?;
    let mut iso = super::open_iso(&disc)?;
    let mut path = name.trim_start_matches('/').to_owned();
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

    /// Against the user's disc (`H2_DISC` or `disc/`), read in place: every
    /// multiplayer map builds into a scratch directory, then a second pass
    /// finds them all up to date.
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

    fn fake_store(_data: &Path, scratch: &Path) -> Vec<Box<dyn Source>> {
        ["halo3_zanzibar", "halo1_a10"]
            .iter()
            .map(|name| {
                let path = scratch.join(format!("{name}.map"));
                std::fs::write(&path, b"x").unwrap();
                Box::new(Region::file(path)) as Box<dyn Source>
            })
            .collect()
    }

    /// An imported level and a disc map of the same stem are two maps with
    /// two keys: the store's is found by its game-prefixed name, the disc's
    /// by its own, and neither stands in for the other.
    #[test]
    fn a_store_level_and_a_disc_map_of_one_stem_are_apart() {
        let t = std::env::temp_dir().join(format!("cli-bots-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let scratch = t.join("scratch");
        let data = t.join("data");
        assert!(is_store_map("halo3_zanzibar") && is_store_map("halo1_a10"));
        assert!(!is_store_map("zanzibar") && !is_store_map("halo2_zanzibar"));
        for sandbox in SANDBOXES {
            let src = nav_source(None, &data, &scratch, Some(fake_store), "halo3_zanzibar", sandbox).unwrap();
            assert_eq!(src.key(), "halo3_zanzibar");
        }
        let missing = nav_source(None, &data, &scratch, Some(fake_store), "halo3_nowhere", "native");
        assert!(missing.err().unwrap().to_string().contains("not a multiplayer level"));
        let bare = nav_source(None, &data, &scratch, None, "halo3_zanzibar", "native");
        assert!(bare.err().unwrap().to_string().contains("no store"));
        // The bare stem is the disc's, so a missing disc map is not found
        // among the store's.
        let disc = nav_source(Some(&t.join("none.iso")), &data, &scratch, Some(fake_store), "zanzibar", "native");
        assert!(disc.is_err());
        let _ = std::fs::remove_dir_all(&t);
    }

    /// `--sandboxes` takes a list or `all`, and `ensure` refuses a sandbox
    /// that is none before it looks for anything.
    #[test]
    fn sandboxes_parse_and_ensure_checks_its_sandbox() {
        assert_eq!(parse_sandboxes("all").unwrap(), SANDBOXES);
        assert_eq!(parse_sandboxes("halo3, Halo1,halo3").unwrap(), ["halo3", "halo1"]);
        assert!(parse_sandboxes("halo9").unwrap_err().contains("unknown sandbox"));
        assert!(parse_sandboxes(",").is_err());
        // Native and Halo 2 share a profile and its files; Halo 1 has its own.
        let all = distinct_profiles(&SANDBOXES);
        assert_eq!(all.iter().map(|(s, _)| *s).collect::<Vec<_>>(), ["native", "halo1"]);
        assert!(sandbox_profile("native").is_default() && !sandbox_profile("halo1").is_default());
        assert_ne!(profile_files(&sandbox_profile("halo1")), profile_files(&sandbox_profile("native")));
        let e = ensure(Path::new("none.iso"), Path::new("none"), "lockout", Some("halo9")).unwrap_err();
        assert!(e.to_string().contains("unknown sandbox"), "{e}");
        let dir = std::env::temp_dir().join(format!("h2-dedup-keys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let twice = fake_store(Path::new("."), &dir).into_iter().chain(fake_store(Path::new("."), &dir));
        assert_eq!(dedup_keys(twice.collect()).len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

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
