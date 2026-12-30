//! `h2 tags extract`, `h2 tags build`, `h2 tags reassemble` and `h2 tags
//! catalogue`: the loose tag repository (docs/formats/tags/tag-repo.md), the
//! maps it gives back and the assets it holds (docs/tools/workspace/asset-store.md).
use std::collections::BTreeSet;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use cli_help::Help;
use map::{FourCC, Map};
use tag_repo_build::catalogue::{self, Variants};
use tag_repo_build::extract::MapWork;
use tags::repo::store::{EXTRACT_FILE, PutReport};
use tags::repo::{MapSet, TagRepo};
use tag_repo_build::drive::{MapInfo, Run, extract as extract_maps, shared_file};
use tag_repo_build::{EXTRACT_VERSION, MapSource, SharedFiles, compare};
use tags::schema::Schema;

use crate::safe_out::{self, OutDir};

pub(crate) static HELP_EXTRACT: Help = Help {
    name: "h2 tags extract",
    usage: &["h2 tags extract [INPUT...] [--out <REPO>] [OPTIONS]"],
    summary: "Write every tag of every map into a tag repository, one file per tag.",
    commands: &[],
    options: &[
        ("--out <REPO>", "the repository to write (default: <data>/tags)"),
        ("--mappack <PATH>", "also extract the Map Pack, an image or a folder; repeats"),
        ("--h2x <DIR>", "also extract the Xbox-format maps in DIR; repeats"),
        ("--no-h2x", "leave out the Xbox-format maps"),
        ("--maps <A,B>", "only these maps"),
        ("--update", "extract only what moved; do nothing if nothing did"),
        ("--verify", "read each stored tag back and compare it"),
    ],
    sections: &[
        (
            "INPUT",
            &[
                ("disc.iso, file.map", "the disc or a map to extract (default: the default disc)"),
                ("MAPPACK_DIR", "a folder is the Halo 2 Multiplayer Map Pack"),
            ],
        ),
        (
            "ENVIRONMENT",
            &[
                ("H2_H2X_DIR", "the Xbox-format maps (default: h2x/ beside the disc image)"),
                ("H2_H2X=0", "leave out the Xbox-format maps"),
            ],
        ),
    ],
    examples: &[
        "h2 tags extract",
        "h2 tags extract disc/halo2.iso --out /tmp/tags --maps lockout,zanzibar",
        "h2 tags extract --update",
    ],
    see: &["docs/formats/tags/tag-repo.md"],
};

pub(crate) static HELP_BUILD: Help = Help {
    name: "h2 tags build",
    usage: &[
        "h2 tags build REPO SCENARIO --out <FILE> [OPTIONS]",
        "h2 tags build --project <FILE> [OPTIONS]",
    ],
    summary: "Build a map file from a tag repository alone, by closure from its scenario.",
    commands: &[],
    options: &[
        ("--out <FILE>", "the map to write (required)"),
        ("--map <NAME>", "the map whose manifest gives the header values (default: the scenario's own)"),
        ("--compare <DISC>", "read the result back and compare every tag with the disc's map"),
        ("--onto <DISC>", "keep the disc map's file, BSP regions and inexact tags; build the rest"),
        ("--sandbox <ID>", "build the level for that sandbox from the store (`native`: its own game)"),
        ("--sandboxes <DIR>", "the *.sandbox.yaml files (default: found upward from here)"),
        ("--force", "overwrite an existing output"),
        ("--project <FILE>", "build a map.toml instead (see h2 tags build --project --help)"),
    ],
    sections: &[],
    examples: &[
        r"h2 tags build /tmp/tags scenarios\multi\lockout\lockout --out /tmp/lockout.map",
        r"h2 tags build /tmp/tags scenarios\multi\lockout\lockout --out /tmp/l.map --compare disc/halo2.iso",
    ],
    see: &["docs/formats/tags/tag-repo.md"],
};

pub(crate) static HELP_BUILD_PROJECT: Help = Help {
    name: "h2 tags build --project",
    usage: &["h2 tags build --project <FILE> [--disc <ISO> | --repo <DIR>] [OPTIONS]"],
    summary: "Build the map a map.toml names over its base map and write it as a map package.",
    commands: &[],
    options: &[
        ("--project <FILE>", "the map.toml (e.g. content/stage/map.toml) (required)"),
        ("--disc <ISO>", "read the base map from this disc (default: the default disc)"),
        ("--repo <DIR>", "read the base map from a tag tree `h2 tags extract` wrote"),
        ("--data <DIR>", "where the map package <data>/maps/<name>/ goes (default: the data folder)"),
        ("--out <FILE>", "also write the map alone"),
        ("--report <FILE>", "write the build report as JSON"),
        ("--force", "overwrite existing output"),
    ],
    sections: &[],
    examples: &["h2 tags build --project content/stage/map.toml", "h2 tags build --project content/stage/map.toml --out /tmp/stage.map"],
    see: &["docs/apps/studio/content-stage.md"],
};

pub(crate) static HELP_REASSEMBLE: Help = Help {
    name: "h2 tags reassemble",
    usage: &["h2 tags reassemble [--repo <REPO>] MAP --out <FILE>", "h2 tags reassemble [--repo <REPO>] --all [--compare <DISC>]"],
    summary: "Rebuild a map file from the repository, byte for byte, or check every map.",
    commands: &[],
    options: &[
        ("--repo <REPO>", "the repository (default: <data>/tags)"),
        ("-o, --out <FILE>", "the map to write (one map only)"),
        ("--all", "reassemble every map the repository records and check its SHA-256"),
        ("--compare <DISC>", "with --all, also check against the disc's own files"),
        ("--force", "overwrite an existing output"),
    ],
    sections: &[("EXIT STATUS", &[("1", "a map differs, has no skeleton, or (--compare) is not in the repository")])],
    examples: &["h2 tags reassemble lockout --out /tmp/lockout.map", "h2 tags reassemble --all --compare disc/halo2.iso"],
    see: &["docs/formats/tags/tag-repo.md"],
};

pub(crate) static HELP_CATALOGUE: Help = Help {
    name: "h2 tags catalogue",
    usage: &["h2 tags catalogue [--repo <REPO>] [--force]"],
    summary: "Build the repository's asset catalogue and list each group that has variants.",
    commands: &[],
    options: &[
        ("--repo <REPO>", "the repository (default: <data>/tags)"),
        ("--force", "rebuild assets.idx even when it is current"),
    ],
    sections: &[],
    examples: &["h2 tags catalogue", "h2 tags catalogue --repo /tmp/tags --force"],
    see: &["docs/tools/workspace/asset-store.md"],
};

pub(crate) static HELP_IMPORT: Help = Help {
    name: "h2 tags import",
    usage: &["h2 tags import FILE --into <PACKAGE> [--tag <PATH>] [--class <CLASS>] [--json]"],
    summary: "Import a WAV (as a snd!) or a PNG (as a bitm) into a package as an item that writes the tag.",
    commands: &[],
    options: &[
        ("--into <PACKAGE>", "a package folder, or the id of one under <data>/packages/ (required)"),
        ("--tag <PATH>", "the tag path (default: sounds\\<name> or bitmaps\\<name>)"),
        ("--class <CLASS>", "a sound's class name or number (default ui)"),
        ("--json", "print the result as JSON"),
    ],
    sections: &[],
    examples: &["h2 tags import beep.wav --into content/mypack", "h2 tags import logo.png --into mypack --tag bitmaps\\logo"],
    see: &["docs/tools/workspace/tag-workspace.md"],
};

type DiscMap = Map<BufReader<File>>;

/// Whether `args` (after `h2 tags`) is one of these subcommands.
pub(crate) fn handles(args: &[String]) -> bool {
    matches!(
        args.first().map(String::as_str),
        Some("extract" | "build" | "reassemble" | "catalogue" | "import")
    )
}

pub(crate) fn run(args: Vec<String>) -> Result<()> {
    match args.first().map(String::as_str) {
        Some("extract") => extract(&args[1..]),
        Some("build") => build(&args[1..]),
        Some("reassemble") => reassemble(&args[1..]),
        Some("catalogue") => catalogue_cmd(&args[1..]),
        Some("import") => import_cmd(&args[1..]),
        _ => Err(crate::maps::HELP_TAGS.error("expected a tags command")),
    }
}

/// A map file inside an ISO or on its own: (stem, path, base, length) and
/// the disc it is of.
#[derive(Clone)]
struct Source {
    stem: String,
    path: PathBuf,
    base: u64,
    len: u64,
    set: MapSet,
}

impl Source {
    fn open(&self) -> Result<DiscMap> {
        Map::from_region(BufReader::new(File::open(&self.path)?), self.base, self.len)
            .with_context(|| format!("parsing {}", self.stem))
    }

    /// SHA-256 of the map file's bytes (hex): the disc's identity.
    fn file_hash(&self) -> Result<String> {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = File::open(&self.path)?;
        f.seek(SeekFrom::Start(self.base))?;
        tag_repo_build::extract::file_hash(f.take(self.len))
            .with_context(|| format!("hashing {}", self.stem))
    }
}

fn sources(inputs: &[PathBuf]) -> Result<Vec<Source>> {
    let mut out = Vec::new();
    for p in inputs {
        safe_out::protect(p);
        let is_map = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("map"));
        if is_map {
            let stem = p
                .file_stem()
                .context("map file name")?
                .to_string_lossy()
                .into_owned();
            let len = std::fs::metadata(p)?.len();
            out.push(Source {
                stem,
                path: p.clone(),
                base: 0,
                len,
                set: MapSet::Disc,
            });
            // Shared caches next to a lone map.
            for s in ["mainmenu", "shared", "single_player_shared"] {
                let q = p.with_file_name(format!("{s}.map"));
                if q != *p && q.exists() && !out.iter().any(|o: &Source| o.stem == s) {
                    let len = std::fs::metadata(&q)?.len();
                    out.push(Source {
                        stem: s.into(),
                        path: q,
                        base: 0,
                        len,
                        set: MapSet::Disc,
                    });
                }
            }
            continue;
        }
        let mut iso = xiso::Xiso::open(BufReader::new(
            File::open(p).with_context(|| format!("opening {}", p.display()))?,
        ))?;
        for e in iso.entries()? {
            let file = e.path.rsplit(['/', '\\']).next().unwrap_or("");
            let Some(stem) = file.strip_suffix(".map") else {
                continue;
            };
            if e.is_dir || out.iter().any(|o: &Source| o.stem == stem) {
                continue;
            }
            out.push(Source {
                stem: stem.to_owned(),
                path: p.clone(),
                base: iso.partition_offset() + u64::from(e.sector) * xiso::SECTOR,
                len: e.size.into(),
                set: MapSet::Disc,
            });
        }
    }
    Ok(out)
}

/// The maps of the Map Pack at `path` (its image, or a folder holding the
/// same tree): the Map Pack set, named in lower case as the game loads
/// them.
fn mappack_sources(path: &Path) -> Result<Vec<Source>> {
    safe_out::protect(path);
    let pack = editor_core::MapPack::open(path)?;
    Ok(pack
        .disc_maps()?
        .into_iter()
        .map(|m| Source {
            stem: m.stem,
            path: m.path,
            base: m.base,
            len: m.len,
            set: m.set,
        })
        .collect())
}

/// The maps of the `h2x/` folder at `path`, as the h2x set.
fn h2x_sources(path: &Path) -> Result<Vec<Source>> {
    safe_out::protect(path);
    Ok(editor_core::h2x::disc_maps(path)?
        .into_iter()
        .map(|m| Source {
            stem: m.stem,
            path: m.path,
            base: m.base,
            len: m.len,
            set: m.set,
        })
        .collect())
}

/// The disc's sources, the Map Pack's and `h2x/`'s, with one name for one
/// map: a Map Pack or h2x map named like another is refused, naming both
/// files.
fn all_sources(discs: &[PathBuf], packs: &[PathBuf], h2x: &[PathBuf]) -> Result<Vec<Source>> {
    let mut out = sources(discs)?;
    for p in h2x {
        for m in h2x_sources(p)? {
            if let Some(o) = out.iter().find(|o| o.stem == m.stem) {
                bail!(
                    "{}.map is in {} and in the h2x folder {}: one name cannot be two maps",
                    m.stem,
                    o.path.display(),
                    p.display()
                );
            }
            out.push(m);
        }
    }
    for p in packs {
        for m in mappack_sources(p)? {
            if let Some(o) = out.iter().find(|o| o.stem == m.stem) {
                bail!(
                    "{}.map is in {} and in the Map Pack at {}: one name cannot be two maps",
                    m.stem,
                    o.path.display(),
                    p.display()
                );
            }
            out.push(m);
        }
    }
    Ok(out)
}

fn shared(schema: &Schema, all: &[Source]) -> Result<SharedFiles<BufReader<File>>> {
    let mut s = SharedFiles::default();
    for src in all {
        if let Some(f) = shared_file(&src.stem) {
            s.set(schema, f, src.open()?)?;
        }
    }
    Ok(s)
}

/// `--out`, else the store: `<data>/tags`, as the other `tags` subcommands.
fn out_or_default(out: Option<PathBuf>) -> PathBuf {
    out.unwrap_or_else(|| content::store::default_data_root().join("tags"))
}

fn extract(args: &[String]) -> Result<()> {
    let mut inputs = Vec::new();
    let mut packs = Vec::new();
    let mut h2x = Vec::new();
    let mut no_h2x = false;
    let mut out = None;
    let mut wanted: Option<Vec<String>> = None;
    let mut verify = false;
    let mut only_moved = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = Some(PathBuf::from(it.next().context("--out needs a directory")?)),
            "--maps" => {
                wanted = Some(
                    it.next()
                        .context("--maps needs names")?
                        .split(',')
                        .map(|s| s.trim_end_matches(".map").to_owned())
                        .collect(),
                )
            }
            "--mappack" => packs.push(PathBuf::from(
                it.next().context("--mappack needs an image or a folder")?,
            )),
            "--h2x" => h2x.push(PathBuf::from(
                it.next().context("--h2x needs a folder of maps")?,
            )),
            "--no-h2x" => no_h2x = true,
            "--verify" => verify = true,
            "--update" => only_moved = true,
            "-h" | "--help" => {
                print!("{}", HELP_EXTRACT.render());
                return Ok(());
            }
            a if a.starts_with('-') => return Err(HELP_EXTRACT.unknown(a)),
            // A folder is the Map Pack (the disc's own inputs are images and
            // map files); its maps read the disc's shared caches.
            a if Path::new(a).is_dir() => packs.push(PathBuf::from(a)),
            a => inputs.push(PathBuf::from(a)),
        }
    }
    if inputs.is_empty() {
        inputs.push(super::default_disc()?);
    }
    let out = out_or_default(out);
    if h2x.is_empty() && !no_h2x {
        h2x.extend(inputs.first().and_then(|d| editor_core::h2x::near(d)));
    }
    for i in inputs.iter().chain(&packs).chain(&h2x) {
        safe_out::guard_target(&out, Some(i))?;
    }
    let all = all_sources(&inputs, &packs, &h2x)?;
    let hashing = std::time::Instant::now();
    // The hash identifies a map to the plan; a map not asked for is not planned.
    let infos = all
        .iter()
        .map(|s| {
            let wanted_here = wanted.as_ref().is_none_or(|w| w.contains(&s.stem));
            Ok(MapInfo {
                stem: s.stem.clone(),
                set: s.set,
                hash: if wanted_here { s.file_hash()? } else { String::new() },
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let mut repo = TagRepo::create(&out)?;
    let mut totals = (0usize, 0usize, 0usize, 0usize, 0usize, 0u64);
    let started = std::time::Instant::now();
    let mut t = std::time::Instant::now();
    let mut open = |stem: &str| -> tags::repo::Result<DiscMap> {
        let src = all
            .iter()
            .find(|s| s.stem == stem)
            .ok_or_else(|| tags::repo::Error::Invalid(format!("{stem}.map is not an input")))?;
        src.open()
            .map_err(|e| tags::repo::Error::Invalid(format!("{e:#}")))
    };
    let mut on_plan = |plan: &tag_repo_build::Plan| {
        if plan.reset {
            println!(
                "{}: no record under extractor {EXTRACT_VERSION} and this tag file format; emptying the tree (raw resources kept; those the new tree does not name go at the end)",
                out.display()
            );
        }
        for w in &plan.maps {
            match &w.groups {
                None => println!(
                    "plan {:<24} whole map ({:?}{})",
                    w.map,
                    w.why,
                    if w.set == MapSet::Disc {
                        String::new()
                    } else {
                        format!(", {}", w.set.name())
                    }
                ),
                Some(g) => println!(
                    "plan {:<24} {} groups whose layout moved: {}",
                    w.map,
                    g.len(),
                    g.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            }
        }
    };
    let mut on_map = |w: &MapWork, r: &PutReport| {
        if let Some(k) = &r.skeleton {
            println!(
                "{:<24} skeleton {} KB ({} KB on disk), {} named extents ({} MB), {} unnamed ({} KB); reassembles to its SHA-256",
                w.map,
                k.skeleton.0 >> 10,
                k.skeleton.1 >> 10,
                k.named.0,
                k.named.1 >> 20,
                k.unnamed.0,
                k.unnamed.1 >> 10
            );
        }
        println!(
            "{:<24} {:>5} new {:>5} same {:>4} variants {:>2} lossy {:>2} refused  raw {:>5} new ({} MB)  {:.1?}",
            w.map,
            r.new,
            r.same,
            r.variants.len(),
            r.lossy.len(),
            r.refused.len(),
            r.raw_new.0,
            r.raw_new.1 >> 20,
            t.elapsed()
        );
        for (k, why) in &r.refused {
            println!("    refused {k}: {why}");
        }
        totals.0 += r.new;
        totals.1 += r.same;
        totals.2 += r.variants.len();
        totals.3 += r.lossy.len();
        totals.4 += r.refused.len();
        totals.5 += r.raw_new.1;
        t = std::time::Instant::now();
    };
    let run = Run { wanted: wanted.as_deref(), verify, only_moved };
    let Some(done) = extract_maps(&mut repo, &infos, run, &mut open, &mut on_plan, &mut on_map)? else {
        println!(
            "{}: up to date ({} maps, extractor {EXTRACT_VERSION}, file hashes read in {:.1?}); nothing to extract",
            out.display(),
            infos.len(),
            hashing.elapsed()
        );
        return Ok(());
    };
    println!(
        "{} maps: {} tags new, {} identical to a stored one, {} variants, {} lossy, {} refused; raw {} MB; {} main files settled; {:.1?}",
        done.maps,
        totals.0,
        totals.1,
        totals.2,
        totals.3,
        totals.4,
        totals.5 >> 20,
        done.settled.promoted,
        started.elapsed()
    );
    println!(
        "{} keys with variants (same path, other contents; per map) listed in {}; versions in {}",
        done.settled.conflicts,
        out.join("conflicts.txt").display(),
        out.join(EXTRACT_FILE).display()
    );
    match &done.pruned {
        Some(Ok(p)) => println!(
            "{} raw resources the new tree no longer names removed ({} MB)",
            p.removed.len(),
            p.bytes >> 20
        ),
        Some(Err(why)) => println!("raw resources kept: the prune did not run: {why}"),
        None => {}
    }
    Ok(())
}

/// `h2 tags build --sandbox`: the level for a sandbox, from the store's tags
/// (docs/games/h1/asset-store.md, "Build on load").
fn build_sandbox(
    repo_dir: &Path,
    scenario: &str,
    id: &str,
    dir: Option<&Path>,
    out: &Path,
    force: bool,
) -> Result<()> {
    use workspace::level_sandbox::{build_file, level_ref, level_ref_of, target_of};
    use workspace::sandbox::{checkout_dirs, read_dirs, resolve_in};
    let dirs: Vec<PathBuf> = match dir {
        Some(d) => vec![d.to_owned()],
        None => checkout_dirs(&std::env::current_dir()?)
            .context("no content/core/sandboxes above here; pass --sandboxes DIR")?,
    };
    let parsed = read_dirs(&dirs).map_err(anyhow::Error::msg)?;
    let set = resolve_in(parsed, repo_dir).map_err(anyhow::Error::msg)?;
    for (file, row, key) in &set.unavailable {
        eprintln!("{file}: {row}: {key} is not in the store; the row is dropped");
    }
    let level = level_ref_of(repo_dir, scenario)
        .or_else(|_| level_ref(repo_dir, scenario))
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let target = target_of(id, &level, &set).map_err(|e| anyhow::anyhow!("{e}"))?;
    let started = std::time::Instant::now();
    let built = build_file(repo_dir, &set, &level, &target).map_err(|e| anyhow::anyhow!("{e}"))?;
    let name = out
        .file_name()
        .context("--out names a file")?
        .to_string_lossy()
        .into_owned();
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let path = OutDir::new(parent, force)?.write(&[name], &built.bytes)?;
    let a = &built.applied;
    println!(
        "{}: {} bytes, {} tags for sandbox {target}: {} swapped, {} dropped, {} kept, {} characters, {} player units, {} list entries; {} sounds, {} strings, {} skies, {:.1?}",
        path.display(),
        built.bytes.len(),
        built.tags,
        a.swapped,
        a.dropped,
        a.kept,
        a.characters,
        a.players,
        a.list_entries,
        built.sounds,
        built.strings,
        built.skies,
        started.elapsed()
    );
    for m in &a.seat_modes {
        println!("  seat {:?}: {} shares its mode {:?}", m.seat, m.graph, m.mode);
    }
    for g in &a.seat_gaps {
        println!("  seat gap: {} has no mode for {}'s seat {:?}", g.graph, g.vehicle, g.seat);
    }
    for g in &a.health_gaps {
        println!("  health gap: {}: {}", g.hud, g.why);
    }
    for gap in &a.prompt_gaps {
        println!("  gap: {gap}");
    }
    Ok(())
}

fn build(args: &[String]) -> Result<()> {
    if args.iter().any(|a| a == "--project") {
        return build_project(args);
    }
    let mut positional = Vec::new();
    let mut out = None;
    let mut map = None;
    let mut against = None;
    let mut onto = None;
    let mut force = false;
    let mut sandbox = None;
    let mut sandboxes = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = Some(PathBuf::from(it.next().context("--out needs a file")?)),
            "--sandbox" => sandbox = Some(it.next().context("--sandbox needs an id")?.clone()),
            "--sandboxes" => {
                sandboxes = Some(PathBuf::from(it.next().context("--sandboxes needs a directory")?))
            }
            "--map" => map = Some(it.next().context("--map needs a name")?.clone()),
            "--compare" => {
                against = Some(PathBuf::from(it.next().context("--compare needs a disc")?))
            }
            "--onto" => onto = Some(PathBuf::from(it.next().context("--onto needs a disc")?)),
            "--force" => force = true,
            "-h" | "--help" => {
                print!("{}", HELP_BUILD.render());
                return Ok(());
            }
            a if a.starts_with('-') => return Err(HELP_BUILD.unknown(a)),
            a => positional.push(a.to_owned()),
        }
    }
    let [repo_dir, scenario] = positional.as_slice() else {
        return Err(HELP_BUILD.error("expected a REPO and a SCENARIO"));
    };
    let out = out.ok_or_else(|| HELP_BUILD.error("--out is required"))?;
    let repo_dir = Path::new(repo_dir);
    let started = std::time::Instant::now();
    if let Some(id) = sandbox {
        return build_sandbox(repo_dir, scenario, &id, sandboxes.as_deref(), &out, force);
    }
    if let Some(disc) = onto {
        return build_onto(repo_dir, scenario, map, &disc, &out, force);
    }
    // Imported scenarios also need their converted resources and gameplay
    // variants settled. A plain build uses the level's native sandbox.
    if map.is_none() && against.is_none()
        && let Ok(level) = workspace::level_sandbox::level_ref_of(repo_dir, scenario)
        && level.game.is_some()
    {
        return build_sandbox(repo_dir, scenario, workspace::level_sandbox::NATIVE, sandboxes.as_deref(), &out, force);
    }
    let (set, report, closure) = tag_repo_build::build::from_repo(repo_dir, scenario, map.as_deref())?;
    let (bytes, layout) = set.build().context("laying out the map")?;
    let name = out
        .file_name()
        .context("--out names a file")?
        .to_string_lossy()
        .into_owned();
    let dir = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut od = OutDir::new(dir, force)?;
    if let Some(d) = &against {
        od = od.protecting(d);
    }
    let path = od.write(&[name], &bytes)?;
    println!(
        "{}: {} bytes, {} tags ({} aliases) by closure, {} BSP regions, {} raw copied ({} MB), {} shared-cache pointers kept, metadata {:#x}, {:.1?}",
        path.display(),
        layout.file_size,
        report.tags,
        report.aliases,
        report.bsps,
        report.raw.0,
        report.raw.1 >> 20,
        report.external,
        layout.memory_size,
        started.elapsed()
    );
    for (from, to) in report.dangling.iter().take(10) {
        println!("    nulled reference {from} -> {to}");
    }
    for k in &report.orphan_bsps {
        println!("    BSP tag no descriptor names, left without data: {k}");
    }
    let lossy: Vec<String> = closure
        .tags
        .iter()
        .filter(|t| t.tree().is_some_and(|tr| !tr.losses.is_empty()))
        .map(|t| t.key.to_string())
        .collect();
    if !lossy.is_empty() {
        println!(
            "    {} tags carry extraction losses: {}",
            lossy.len(),
            lossy.join(", ")
        );
    }
    let Some(disc) = against else {
        return Ok(());
    };
    let m = TagRepo::open(repo_dir)?;
    let stem = match map {
        Some(m) => m,
        None => m
            .map_of_scenario(scenario)?
            .context("no manifest names the scenario; pass --map")?,
    };
    let all = sources(&[disc])?;
    let src = all
        .iter()
        .find(|s| s.stem == stem)
        .with_context(|| format!("{stem}.map is not on the disc"))?;
    let schema = Schema::builtin();
    let mut sh = shared(schema, &all)?;
    let mut none = SharedFiles::default();
    none.unread_ok = true;
    let built = Map::from_reader(std::io::Cursor::new(bytes))?;
    let mut b = MapSource::new(schema, built, &mut none)?;
    let mut s = MapSource::new(schema, src.open()?, &mut sh)?;
    let c = compare(&mut b, &mut s)?;
    let in_closure: std::collections::HashSet<_> =
        closure.tags.iter().map(|t| t.key.clone()).collect();
    let mut unreached = std::collections::BTreeMap::<String, usize>::new();
    for t in s.tags() {
        let k = tags::repo::TagKey::new(t.group, t.name.clone().unwrap_or_default());
        if !in_closure.contains(&k) {
            *unreached.entry(t.group.to_string()).or_default() += 1;
        }
    }
    println!(
        "compared with {stem}.map: {} of {} tags identical, {} differ, {} not in the disc map, {} refused; {} local raw resources compared byte for byte; disc map has {} tags, {} not reached {:?}",
        c.same,
        report.tags,
        c.differ.len(),
        c.missing.len(),
        c.refused.len(),
        c.raw_compared,
        s.tags().len(),
        unreached.values().sum::<usize>(),
        unreached
    );
    for (k, d) in c.differ.iter().take(10) {
        println!("    differs {k}: {d}");
    }
    if !c.lossy.is_empty() {
        println!(
            "    identical but lossy in both (fields the schema could not keep): {}",
            c.lossy
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    if !c.differ.is_empty() || !c.missing.is_empty() {
        bail!("the rebuilt map differs from the disc's");
    }
    Ok(())
}

/// `--onto`: the disc map's file with every tag the repository has exactly
/// rebuilt from it (`tag_repo_build::build::onto_retail`).
fn build_onto(
    repo_dir: &Path,
    scenario: &str,
    map: Option<String>,
    disc: &Path,
    out: &Path,
    force: bool,
) -> Result<()> {
    let base = TagRepo::open(repo_dir)?;
    let stem = match map {
        Some(m) => m,
        None => base
            .map_of_scenario(scenario)?
            .context("no manifest names the scenario; pass --map")?,
    };
    let all = sources(&[disc.to_path_buf()])?;
    let src = all
        .iter()
        .find(|s| s.stem == stem)
        .with_context(|| format!("{stem}.map is not on the disc"))?;
    let mut repo = TagRepo::for_map(repo_dir, &stem)?;
    let schema = Schema::builtin();
    let (set, report) = tag_repo_build::build::onto_retail(schema, src.open()?, &mut repo)?;
    let (bytes, layout) = set.build().context("laying out the map")?;
    let name = out
        .file_name()
        .context("--out names a file")?
        .to_string_lossy()
        .into_owned();
    let dir = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let path = OutDir::new(dir, force)?
        .protecting(disc)
        .write(&[name], &bytes)?;
    println!(
        "{}: {} bytes; {} tags built from the repository ({} aliases), {} left as the disc's ({} lossy in the repository, {} missing); {} raw copied, {} raw pointers kept",
        path.display(),
        layout.file_size,
        report.replaced,
        report.aliases,
        report.pinned,
        report.lossy.len(),
        report.missing.len(),
        report.build.raw.0,
        report.build.external,
    );
    let mut sh = shared(schema, &all)?;
    let mut none = SharedFiles::default();
    none.unread_ok = true;
    let built = Map::from_reader(std::io::Cursor::new(bytes))?;
    let mut b = MapSource::new(schema, built, &mut none)?;
    let mut s = MapSource::new(schema, src.open()?, &mut sh)?;
    let c = compare(&mut b, &mut s)?;
    println!(
        "compared with {stem}.map: {} identical, {} differ, {} not in the disc map, {} refused",
        c.same,
        c.differ.len(),
        c.missing.len(),
        c.refused.len()
    );
    for (k, d) in c.differ.iter().take(10) {
        println!("    differs {k}: {d}");
    }
    if !c.differ.is_empty() || !c.missing.is_empty() {
        bail!("the rebuilt map differs from the disc's");
    }
    Ok(())
}

/// `--project`: the content stage over its base (`content_kit::stage::map`).
fn build_project(args: &[String]) -> Result<()> {
    let mut project = None;
    let mut disc = None;
    let mut repo_dir = None;
    let mut data = None;
    let mut out = None;
    let mut report = None;
    let mut force = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut path = |what: &str| -> Result<PathBuf> {
            Ok(PathBuf::from(
                it.next().with_context(|| format!("{a} needs {what}"))?,
            ))
        };
        match a.as_str() {
            "--project" => project = Some(path("a project file")?),
            "--disc" => disc = Some(path("a disc")?),
            "--repo" => repo_dir = Some(path("a tag tree")?),
            "--data" => data = Some(path("a data directory")?),
            "--out" => out = Some(path("a file")?),
            "--report" => report = Some(path("a file")?),
            "--force" => force = true,
            "-h" | "--help" => {
                print!("{}", HELP_BUILD_PROJECT.render());
                return Ok(());
            }
            a => return Err(HELP_BUILD_PROJECT.unknown(a)),
        }
    }
    let project_path = project.ok_or_else(|| HELP_BUILD_PROJECT.error("--project needs a file"))?;
    if disc.is_some() && repo_dir.is_some() {
        return Err(HELP_BUILD_PROJECT.error("give --disc or --repo, not both"));
    }
    let text = std::fs::read_to_string(&project_path)
        .with_context(|| format!("reading {}", project_path.display()))?;
    let project = workspace::stage::project(&text)?;
    let started = std::time::Instant::now();
    let (built, base) = match repo_dir {
        Some(dir) => {
            let (base, mut repo) = content_kit::stage::map::Base::from_repo(&dir, &project.base)?;
            (content_kit::stage::map::build(&mut repo, &base, &project)?, base)
        }
        None => {
            let disc = disc.map(Ok).unwrap_or_else(super::default_disc)?;
            let all = sources(std::slice::from_ref(&disc))?;
            let src = all
                .iter()
                .find(|s| s.stem == project.base)
                .with_context(|| format!("{}.map is not on {}", project.base, disc.display()))?;
            let schema = Schema::builtin();
            let mut sh = shared(schema, &all)?;
            let mut ms = MapSource::new(schema, src.open()?, &mut sh)?;
            let base = content_kit::stage::map::Base::from_map(&mut ms, &project.base)?;
            (content_kit::stage::map::build(&mut ms, &base, &project)?, base)
        }
    };
    let data = data.unwrap_or_else(content::store::default_data_root);
    let package = content_kit::stage::map::package(&built, &project, &base, &data)?;
    let write = |path: &Path, bytes: &[u8]| -> Result<PathBuf> {
        let name = path
            .file_name()
            .context("an output names a file")?
            .to_string_lossy()
            .into_owned();
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        Ok(OutDir::new(dir, force)?.write(&[name], bytes)?)
    };
    if let Some(out) = &out {
        println!("{}", write(out, &built.bytes)?.display());
    }
    if let Some(path) = &report {
        let json = serde_json::to_vec_pretty(&built.report)?;
        println!("{}", write(path, &json)?.display());
    }
    let r = &built.report;
    println!(
        "{}: {} over {} ({} bytes, {} tags, {} BSP region, tag memory {:#x} of {:#x}, key {}), {:.1?}",
        package.display(),
        project.scenario,
        base.map,
        r.file_size,
        r.tags,
        r.bsps,
        r.memory_size,
        r.memory_max,
        &r.key[..16],
        started.elapsed()
    );
    if let Some(why) = &r.gestalt_whole {
        println!("    sound gestalt kept whole: {why}");
    }
    for gap in &r.scenario_edit.gaps {
        println!("    base scenario: {gap}");
    }
    Ok(())
}

/// Files and bytes under `dir` (0 when it is not there).
fn dir_size(dir: &Path) -> (u64, u64) {
    let mut out = (0, 0);
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                todo.push(e.path());
            } else if let Ok(m) = e.metadata() {
                out.0 += 1;
                out.1 += m.len();
            }
        }
    }
    out
}

fn mb(b: u64) -> String {
    format!("{:.1} MB", b as f64 / (1u64 << 20) as f64)
}

/// `h2 tags reassemble`: one map out of the store, or every map checked
/// (the coordinator's disc check for docs/tools/workspace/asset-store.md, AS1).
fn reassemble(args: &[String]) -> Result<()> {
    let mut repo_dir = None;
    let mut out = None;
    let mut all = false;
    let mut against = None;
    let mut force = false;
    let mut maps = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--repo" => {
                repo_dir = Some(PathBuf::from(
                    it.next().context("--repo needs a directory")?,
                ))
            }
            "--out" | "-o" => out = Some(PathBuf::from(it.next().context("--out needs a file")?)),
            "--compare" => {
                against = Some(PathBuf::from(it.next().context("--compare needs a disc")?))
            }
            "--all" => all = true,
            "--force" => force = true,
            "-h" | "--help" => {
                print!("{}", HELP_REASSEMBLE.render());
                return Ok(());
            }
            a if a.starts_with('-') => return Err(HELP_REASSEMBLE.unknown(a)),
            a => maps.push(a.trim_end_matches(".map").to_owned()),
        }
    }
    let repo_dir = repo_dir.unwrap_or_else(|| content::store::default_data_root().join("tags"));
    let repo = TagRepo::open(&repo_dir)?;
    let record = repo.extract_record()?;
    if !all {
        let [map] = maps.as_slice() else {
            return Err(HELP_REASSEMBLE.error("name one map, or --all"));
        };
        let out = out.ok_or_else(|| HELP_REASSEMBLE.error("--out is required for one map"))?;
        let mut bytes = Vec::new();
        let hash = repo.reassemble(map, &mut bytes)?;
        let name = out
            .file_name()
            .context("--out names a file")?
            .to_string_lossy()
            .into_owned();
        let dir = out
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let path = OutDir::new(dir, force)?.write(&[name], &bytes)?;
        let recorded = record.as_ref().and_then(|r| r.maps.get(map.as_str()));
        println!(
            "{}: {} bytes, SHA-256 {hash}{}",
            path.display(),
            bytes.len(),
            match recorded {
                Some(m) if m.file == hash => " (the extracted file's)",
                Some(_) => " (NOT the extracted file's)",
                None => "",
            }
        );
        if recorded.is_some_and(|m| m.file != hash) {
            bail!("{map} does not reassemble to the file it was extracted from");
        }
        return Ok(());
    }
    if out.is_some() || !maps.is_empty() {
        return Err(HELP_REASSEMBLE.error("--all takes no map and no --out"));
    }
    let record = record.context(format!(
        "{} has no {EXTRACT_FILE}: extract first",
        repo_dir.display()
    ))?;
    let started = std::time::Instant::now();
    let mut disc = std::collections::BTreeMap::new();
    if let Some(d) = &against {
        for s in sources(std::slice::from_ref(d))? {
            let h = s.file_hash()?;
            disc.insert(s.stem.clone(), h);
        }
    }
    let mut names: std::collections::BTreeSet<String> = record.maps.keys().cloned().collect();
    names.extend(disc.keys().cloned());
    let mut failed = Vec::new();
    let (mut logical, mut skel, mut skel_file, mut ext_n, mut ext_b) =
        (0u64, 0u64, 0u64, 0usize, 0u64);
    for map in &names {
        let Some(rec) = record.maps.get(map) else {
            println!("{map:<24} on the disc, not in the store");
            failed.push(map.clone());
            continue;
        };
        if !repo.has_skeleton(map) {
            println!("{map:<24} no skeleton or extent table (extract --update takes it again)");
            failed.push(map.clone());
            continue;
        }
        let mut f = repo.store_file(map)?;
        let hash = match tag_repo_build::extract::file_hash(&mut f) {
            Ok(h) => h,
            Err(e) => {
                println!("{map:<24} does not read back: {e}");
                failed.push(map.clone());
                continue;
            }
        };
        let skel_size = std::fs::metadata(repo_dir.join("maps").join(format!("{map}.skel")))
            .map(|m| m.len())
            .unwrap_or(0);
        let x = tags::repo::StoreFile::extents(&repo_dir, map)?;
        logical += f.len();
        skel += f.skeleton_bytes();
        skel_file += skel_size;
        ext_n += x.extents.len();
        ext_b += x.raw_bytes();
        let vs_record = hash == rec.file;
        let vs_disc = disc.get(map).map(|d| *d == hash);
        let ok = vs_record && vs_disc != Some(false);
        println!(
            "{map:<24} {:>10} skeleton {:>10} ({:>10} on disk) {:>6} extents  {}{}",
            mb(f.len()),
            mb(f.skeleton_bytes()),
            mb(skel_size),
            x.extents.len(),
            if vs_record {
                "= extract.toml"
            } else {
                "!= extract.toml"
            },
            match vs_disc {
                Some(true) => ", = disc",
                Some(false) => ", != disc",
                None => "",
            }
        );
        if !ok {
            failed.push(map.clone());
        }
    }
    let tags_size = dir_size(&repo_dir.join("tags"));
    let raw_size = dir_size(&repo_dir.join("raw"));
    println!(
        "{} maps, {} as map files; store: tag files {} ({} files), raw {} ({} files), skeletons {} ({} before compression), extent tables {} extents over {}; {:.1?}",
        names.len(),
        mb(logical),
        mb(tags_size.1),
        tags_size.0,
        mb(raw_size.1),
        raw_size.0,
        mb(skel_file),
        mb(skel),
        ext_n,
        mb(ext_b),
        started.elapsed()
    );
    if !failed.is_empty() {
        bail!(
            "{} maps do not reassemble: {}",
            failed.len(),
            failed.join(", ")
        );
    }
    println!("every map reassembles to its SHA-256");
    Ok(())
}

/// `h2 tags catalogue`: the store's asset catalogue
/// (docs/tools/workspace/asset-store.md, "The catalogue"), built and written when
/// it is missing or stale, then the variants by group as the store keeps
/// the files and as the catalogue holds the assets.
fn catalogue_cmd(args: &[String]) -> Result<()> {
    let mut repo_dir = None;
    let mut force = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--repo" => {
                repo_dir = Some(PathBuf::from(
                    it.next().context("--repo needs a directory")?,
                ))
            }
            "--force" => force = true,
            "-h" | "--help" => {
                print!("{}", HELP_CATALOGUE.render());
                return Ok(());
            }
            a if a.starts_with('-') => return Err(HELP_CATALOGUE.unknown(a)),
            a => return Err(HELP_CATALOGUE.error(format!("catalogue takes no map name ({a})"))),
        }
    }
    let repo_dir = repo_dir.unwrap_or_else(|| content::store::default_data_root().join("tags"));
    TagRepo::open(&repo_dir)?;
    let schema = Schema::builtin();
    let current =
        catalogue::read(&repo_dir)?.is_some_and(|c| c.is_current(&repo_dir).unwrap_or(false));
    let started = std::time::Instant::now();
    let (c, report) = catalogue::build(&repo_dir, schema)?;
    let wrote = force || !current;
    if wrote {
        catalogue::write(&repo_dir, &c)?;
    }
    let keys = c.assets.iter().map(|a| &a.key).collect::<std::collections::BTreeSet<_>>().len();
    let (before, after) = report.totals();
    println!(
        "{}: {} maps, {keys} keys, {} assets, {} keys with more than one content (as files: {} keys with variants); {} tags not hashed; assets.idx {}; {:.1?}",
        repo_dir.display(),
        c.maps.len(),
        after.contents,
        after.split,
        before.split,
        report.problems.len(),
        if wrote {
            "written"
        } else {
            "current, not rewritten"
        },
        started.elapsed()
    );
    println!(
        "{:<8} {:>7} {:>7} {:>7} {:>8}  |  {:>7} {:>7} {:>8}",
        "group", "keys", "files", "var", "var read", "assets", "split", "other"
    );
    let row = |name: &str, b: &Variants, a: &Variants| {
        println!(
            "{name:<8} {:>7} {:>7} {:>7} {:>8}  |  {:>7} {:>7} {:>8}",
            b.keys, b.contents, b.split, b.others, a.contents, a.split, a.others
        );
    };
    let mut groups: Vec<&FourCC> = report
        .before
        .keys()
        .chain(report.after.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    groups.sort_by(|a, b| {
        let others = |g: &&FourCC| report.before.get(*g).map_or(0, |v| v.others);
        others(b).cmp(&others(a)).then_with(|| a.cmp(b))
    });
    let none = Variants::default();
    for g in &groups {
        let (b, a) = (
            report.before.get(g).unwrap_or(&none),
            report.after.get(g).unwrap_or(&none),
        );
        if b.split + a.split > 0 {
            row(&tags::defs::fourcc_text(**g), b, a);
        }
    }
    println!(
        "files: a key's contents as tag files; var: keys with more than one file; \
         var read: readings of another file than the first map's; assets: contents by \
         asset hash; split: keys with more than one asset; other: readings of another \
         asset than the first map's"
    );
    row("all", &before, &after);
    for p in report.problems.iter().take(20) {
        println!("  not hashed: {p}");
    }
    if report.problems.len() > 20 {
        println!("  ... and {} more not hashed", report.problems.len() - 20);
    }
    Ok(())
}

/// The importer's subcommand: a source file through the importer its
/// extension names (`workspace::importer`), into a package.
fn import_cmd(args: &[String]) -> Result<()> {
    use workspace::importer::{self, Options};
    let (mut file, mut into, mut tag, mut class, mut json) = (None, None, None, None, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--into" => into = Some(PathBuf::from(it.next().context("--into needs a package")?)),
            "--tag" => tag = Some(it.next().context("--tag needs a tag path")?.clone()),
            "--class" => class = Some(it.next().context("--class needs a sound class")?.clone()),
            "--json" => json = true,
            "-h" | "--help" => {
                print!("{}", HELP_IMPORT.render());
                return Ok(());
            }
            a if a.starts_with('-') => return Err(HELP_IMPORT.unknown(a)),
            a if file.is_none() => file = Some(PathBuf::from(a)),
            a => return Err(HELP_IMPORT.error(format!("import takes one file ({a} is a second)"))),
        }
    }
    let file = file.ok_or_else(|| HELP_IMPORT.error("import needs a file"))?;
    let into = into.ok_or_else(|| HELP_IMPORT.error("import needs --into"))?;
    let importer = importer::importer_for(&file).with_context(|| {
        format!(
            "{}: no importer reads this kind of file (a .wav or a .png)",
            file.display()
        )
    })?;
    // A package: a directory with a manifest, or an id under <data>/packages.
    let by_id = content::store::default_data_root()
        .join("packages")
        .join(&into);
    let dir = [into.clone(), by_id]
        .into_iter()
        .find(|d| d.join(content::package::MANIFEST_FILE).is_file());
    let Some(dir) = dir else {
        if into.join(EXTRACT_FILE).is_file() {
            bail!(
                "{}: a tag repository holds loose tags, and a {} has none: import into a package, whose build writes the tag",
                into.display(),
                importer.name()
            );
        }
        bail!(
            "{}: not a package (no manifest) or a package id",
            into.display()
        );
    };
    let stem = file
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| importer::file_stem(s, "import"))
        .unwrap_or_else(|| "import".into());
    let manifest = std::fs::read_to_string(dir.join(content::package::MANIFEST_FILE))?;
    let manifest = content::package::Manifest::from_toml(&manifest)?;
    // A package made in Studio has a folder of its own for new tags.
    let tag = importer::clean_tag(&tag.unwrap_or_else(|| importer.default_tag(&stem)))?;
    let options = Options {
        tag: manifest.own_path(&tag).unwrap_or(tag),
        class,
    };
    let bytes = std::fs::read(&file).with_context(|| file.display().to_string())?;
    let imported = importer.import(&file, &bytes, &options)?;
    let id = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("the package");
    let item = importer::into_package(&dir, id, &imported)?;
    if json {
        let mut out = imported.summary.clone();
        out["source"] = imported.source.clone().into();
        out["item"] = item.into();
        out["dir"] = dir.display().to_string().into();
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else {
        println!(
            "{}:{} into {} as item {item} ({})",
            imported.key.group,
            imported.key.path,
            dir.display(),
            imported.source
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!([super::HELP_EXTRACT, super::HELP_BUILD, super::HELP_BUILD_PROJECT, super::HELP_REASSEMBLE, super::HELP_CATALOGUE, super::HELP_IMPORT], &[]);
    }

    use super::*;

    #[test]
    fn extract_without_out_goes_to_the_stores_tags_folder() {
        let explicit = PathBuf::from("somewhere/else");
        assert_eq!(out_or_default(Some(explicit.clone())), explicit);
        assert_eq!(
            out_or_default(None),
            content::store::default_data_root().join("tags")
        );
        // --out is optional for extract.
        assert!(HELP_EXTRACT.usage[0].contains("[--out <REPO>]"));
    }

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("h2-tagrepo-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn head() -> Vec<u8> {
        let mut b = b"daeh".to_vec();
        b.extend([8, 0, 0, 0, 0, 0, 0, 0]);
        b
    }

    #[test]
    fn h2x_maps_join_the_disc_maps_under_their_own_set() {
        let d = tmp("h2x");
        std::fs::write(d.join("lockout.map"), head()).unwrap();
        std::fs::create_dir_all(d.join("h2x")).unwrap();
        std::fs::write(d.join("h2x/Derelict.map"), head()).unwrap();
        let all = all_sources(&[d.join("lockout.map")], &[], &[d.join("h2x")]).unwrap();
        let sets: Vec<_> = all.iter().map(|s| (s.stem.as_str(), s.set)).collect();
        assert_eq!(sets, [("lockout", MapSet::Disc), ("derelict", MapSet::H2x)]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_h2x_map_named_like_a_disc_map_is_refused() {
        let d = tmp("h2x-dup");
        std::fs::write(d.join("lockout.map"), head()).unwrap();
        std::fs::create_dir_all(d.join("h2x")).unwrap();
        std::fs::write(d.join("h2x/lockout.map"), head()).unwrap();
        let e = all_sources(&[d.join("lockout.map")], &[], &[d.join("h2x")])
            .err()
            .expect("refused")
            .to_string();
        assert!(e.contains("lockout.map") && e.contains("one name"), "{e}");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Extracts the `$PWD/disc/h2x` maps (`derelict`, `highplains2`) with
    /// the shared caches of `$PWD/disc/halo2.iso` into a temp repository and
    /// checks each is recorded as `h2x`, has its scenario and reassembles
    /// byte for byte. Run: `cargo xtask test -p h2-tools -- --ignored
    /// h2x_maps_extract_from_the_disc_folder`.
    #[test]
    #[ignore = "needs disc/halo2.iso and disc/h2x/*.map"]
    fn h2x_maps_extract_from_the_disc_folder() {
        let cwd = std::env::current_dir().unwrap();
        let root = cwd
            .ancestors()
            .find(|p| p.join("disc/h2x").is_dir())
            .expect("run from a checkout with disc/h2x")
            .to_owned();
        let out = tmp("h2x-disc");
        let args: Vec<String> = [
            "--out",
            out.to_str().unwrap(),
            root.join("disc/halo2.iso").to_str().unwrap(),
            "--h2x",
            root.join("disc/h2x").to_str().unwrap(),
            "--maps",
            "derelict,highplains2",
        ]
        .map(String::from)
        .into();
        extract(&args).unwrap();
        let repo = TagRepo::open(&out).unwrap();
        for (map, scenario) in [
            ("derelict", "scenarios\\multi\\halo\\derelict\\derelict"),
            (
                "highplains2",
                "scenarios\\multi\\halo\\highplains\\highplains2",
            ),
        ] {
            let m = repo.manifest(map).unwrap();
            assert_eq!(m.set, MapSet::H2x, "{map}");
            assert_eq!(m.scenario.map(|k| k.path).as_deref(), Some(scenario));
            let file = out.join(format!("{map}.reassembled.map"));
            reassemble(&[
                "--repo".into(),
                out.display().to_string(),
                map.into(),
                "--out".into(),
                file.display().to_string(),
            ])
            .unwrap();
            assert_eq!(
                std::fs::read(&file).unwrap(),
                std::fs::read(root.join("disc/h2x").join(format!("{map}.map"))).unwrap(),
                "{map} reassembles byte for byte"
            );
            std::fs::remove_file(&file).unwrap();
        }
        let _ = std::fs::remove_dir_all(&out);
    }
}
