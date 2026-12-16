//! `h2 import` and the import `h2 play`, `run` and `serve` do at start
//! (docs/apps/cli/import.md). One import per source, each converting only
//! what is stale and nothing when it is current:
//!
//! | Part | What it does | Stale when |
//! |------|--------------|------------|
//! | [`Part::Halo2`] | the Halo 2 tag extract (`store_prepare`, the same as `h2 tags extract --update`) | a map, the extractor or a layout changed |
//! | [`Part::MapPack`] | the Map Pack converter | its converter version or disc changed |
//! | [`Part::Halo2Vista`] | the Halo 2 Vista converter (`ark_install::vista`) | its converter version, a Vista map or a shared cache changed |
//! | [`Part::Halo1`] | the Halo 1 tag store import | `h1_store_import::converter_version()` or a source changed |
//! | [`Part::Halo3`] | the Halo 3 tag store import | a part of `h3_store_parts::converter_version()` or the disc changed |
//!
//! Staleness of the converters is read from their own stamps
//! (`workspace::pending`: a unit's key covers the converter's version), so
//! a version bump of any source makes it stale. The picker of plain
//! `h2 import` ([`cmd_import`]), `h2 import halo2`, and the start of
//! `h2 play` share [`Import`]. Explicit picks bypass the freshness probe.
//!
//! The start of `h2 play`, `run` and `serve` leaves stale Halo 3 maps
//! (multiplayer first, then campaign) for after boot ([`at_start`],
//! `Defer::Stale`): they convert one at a time in the background ([`crate::import_later`]), each
//! through [`levels_later`], a picked one first (docs/games/h3/import.md,
//! "After boot"). Only with `H2_IMPORT_LATER` on; unset, they convert before boot.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use ark_install::{Ark, Import, discovery::Snapshot};
use cli_help::Help;
use cmd_import::schedule::{Part, parts_of, run_stale};
use crate::h3_store_import::package::Defer;
use cmd_import::{Event, Scan};

/// Which converters this run has: `--no-halo1`, `H2_HALO1=0` and the like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Enable {
    pub halo1: bool,
    pub halo3: bool,
    pub map_pack: bool,
}

impl Enable {
    pub const ALL: Enable = Enable { halo1: true, halo3: true, map_pack: true };

    /// The switches of `h2 play`, `run` and `serve`.
    pub fn from_flags(no_halo1: bool, no_halo3: bool, no_mappack: bool) -> Enable {
        Enable {
            halo1: crate::h1_import::auto_enabled(no_halo1),
            halo3: crate::h3_store_import::package::auto_enabled(no_halo3),
            map_pack: crate::mappack_cmd::auto_enabled(no_mappack),
        }
    }

    fn allows(self, part: Part) -> bool {
        match part {
            Part::Halo2 => true,
            Part::MapPack => self.map_pack,
            Part::Halo2Vista => true,
            Part::Halo1 => self.halo1,
            Part::Halo3 => self.halo3,
        }
    }
}

/// The folder containing the default disc.
pub fn default_folder() -> PathBuf {
    ark_install::default_folder(|| crate::repo_root().join("disc"))
}

/// The parts the scan's sources call for, in order, minus those switched off.
pub fn parts_found(scan: &Scan, enable: Enable) -> Vec<Part> {
    let mut v: Vec<Part> = scan
        .sources
        .iter()
        .filter_map(|s| Part::of(s.kind))
        .filter(|p| enable.allows(*p))
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Whether the import at the start of `h2 play`, `run` and `serve` runs:
/// not with `--no-import`, and not with `H2_IMPORT` set to `0`, `false`,
/// `no` or `off`.
pub fn start_enabled(no_flag: bool) -> bool {
    start_enabled_with(no_flag, std::env::var("H2_IMPORT").ok().as_deref())
}

fn start_enabled_with(no_flag: bool, env: Option<&str>) -> bool {
    let off = env.is_some_and(|v| ["0", "false", "no", "off"].contains(&v.trim().to_ascii_lowercase().as_str()));
    !no_flag && !off
}

/// Whether the start leaves stale Halo 3 maps for after boot: only with
/// `H2_IMPORT_LATER` set to `1`, `true`, `yes` or `on`. Unset, every stale
/// map converts before boot: a background conversion slows the game.
pub fn start_defers() -> bool {
    start_defers_with(std::env::var("H2_IMPORT_LATER").ok().as_deref())
}

fn start_defers_with(env: Option<&str>) -> bool {
    env.is_some_and(|v| ["1", "true", "yes", "on"].contains(&v.trim().to_ascii_lowercase().as_str()))
}

/// The disc folder's snapshot for the game disc `disc`. The start and the
/// later conversion of its levels ([`levels_later`]) read the same one, so
/// their Halo 3 input, and with it their stamp keys, agree.
fn snapshot_of(disc: &Path) -> Snapshot {
    let folder = if disc.is_dir() {
        disc.to_path_buf()
    } else {
        disc.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    };
    Snapshot::gather(&folder, disc.is_file().then_some(disc))
}

/// The private Incursion host needs the base store for its squad kit and
/// a current key index for the installed sandbox. Never queue another
/// game's conversions, the all-map bot mesh pass or the variant port.
pub fn incursion_at_start(disc: &Path, data: &Path, no_import: bool) {
    let mut real = Import::new(disc.to_owned(), data.to_owned(), None);
    let result = catch_unwind(AssertUnwindSafe(|| {
        incursion_store(start_enabled(no_import), &mut real, || {
            use boot::finish_stamp::{self, Inputs};
            if !finish_stamp::levels_index_path(data).is_file()
                || finish_stamp::read(data).levels.as_ref() != Some(&Inputs::current(data).levels)
            {
                match finish_stamp::refresh_levels(data, boot::store_status::build_levels_index) {
                    Ok(n) => eprintln!("import: store levels: {n} tags indexed"),
                    Err(e) => eprintln!("import: store levels: {e}"),
                }
            }
        });
    }));
    if result.is_err() {
        eprintln!("import: Incursion store preparation stopped; checking the installed kit");
    }
}

fn incursion_store(enabled: bool, work: &mut dyn cmd_import::schedule::Work, index: impl FnOnce()) {
    if !enabled {
        return;
    }
    let report = run_stale(&[Part::Halo2], work, &mut |s| eprintln!("import: {s}"));
    for line in report.lines {
        eprintln!("import: {line}");
    }
    if report.failed.is_empty() {
        index();
    }
}

/// At the start of `h2 play`, `run` and `serve`: imports every source the
/// disc folder holds that is stale, with no question, and logs one line per
/// source, except the stale Halo 3 campaign levels ([`start_defers`]). The
/// stems of those, which convert after boot ([`crate::import_later`]).
/// Never fails: the game starts with what is there.
pub fn at_start(disc: &Path, data: &Path, enable: Enable, no_import: bool) -> Vec<String> {
    if !start_enabled(no_import) {
        return Vec::new();
    }
    let snapshot = snapshot_of(disc);
    let mut parts = parts_found(&snapshot.scan, enable);
    // The Halo 2 disc the game was given is a source even when it is not
    // in the folder's top levels (`h2 play --disc elsewhere/halo2.iso`).
    if disc.is_file() && !parts.contains(&Part::Halo2) {
        parts.insert(0, Part::Halo2);
    }
    if parts.is_empty() {
        campaign_evolved_at_start(data);
        return Vec::new();
    }
    let mut real = Import::from_snapshot(&snapshot, data.to_owned());
    if start_defers() {
        real.halo3_defer = Defer::Stale;
    }
    // The screen's log rows (a `; ` list grouped, the prefix split off),
    // one per line.
    let say = |s: &str| cmd_import::log::plain(s, None).iter().for_each(|l| eprintln!("import: {l}"));
    let r = catch_unwind(AssertUnwindSafe(|| run_stale(&parts, &mut real, &mut |s| say(&s))));
    match r {
        Ok(rep) => {
            rep.lines.iter().for_each(|l| say(l.as_str()));
            real.notes.iter().for_each(|l| say(l.as_str()));
            if real.disc.is_file() {
                let lines = real.finish(&mut |e| {
                    if let Event::Log(line) = e { say(&line); }
                });
                lines.iter().for_each(|line| say(line));
            }
            campaign_evolved_at_start(data);
            // Multiplayer maps first: they are what a quick game picks.
            let mut later: Vec<String> = real.deferred.iter().cloned().collect();
            later.sort_by_key(|l| crate::h3_store_import::campaign_level(l));
            if !later.is_empty() {
                say(&format!(
                    "halo3: {} map(s) convert after boot, one at a time ({}); a level picked before then converts first",
                    later.len(),
                    later.join(", ")
                ));
            }
            later
        }
        Err(_) => {
            eprintln!("import: stopped; the game starts with what is there");
            Vec::new()
        }
    }
}

/// A source explicitly imported in Studio or the CLI is shared with the game.
/// This follows the base-store import, and the caller's startup switch check.
fn campaign_evolved_at_start(data: &Path) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let store = content::store::tags_root(data);
        let converted = campaign_evolved_import::automatic::import_registered(&store)?;
        if let Some(report) = converted {
            let tags = boot::finish_stamp::refresh_levels(data, boot::store_status::build_levels_index)?;
            eprintln!("import: campaign-evolved: refreshed {} content records; {tags} tags indexed", report.objects.len());
        }
        Ok::<(), String>(())
    }));
    match result {
        Ok(Ok(())) => {}
        Ok(Err(error)) => eprintln!("import: campaign-evolved: {error}; keeping installed content, retrying next start"),
        Err(_) => eprintln!("import: campaign-evolved: converter stopped; keeping installed content, retrying next start"),
    }
}

/// `h2 package prepare --level <stem>...`, the child the later conversion
/// runs ([`crate::import_later`]): converts the stale Halo 3 levels named,
/// from the same disc folder snapshot as the start, and leaves every other
/// stale map as it is; then rebuilds the store's levels index. It holds the
/// later lock ([`later_lock`]) while it converts, so the workers of two
/// games never write the store at once. An error when a level did not
/// convert.
pub fn levels_later(disc: &Path, data: &Path, levels: &[String]) -> anyhow::Result<()> {
    let _lock = later_lock(data)?;
    let snapshot = snapshot_of(disc);
    let mut real = Import::from_snapshot(&snapshot, data.to_owned());
    real.halo3_defer = Defer::AllBut(levels.iter().map(|l| l.to_ascii_lowercase()).collect());
    let rep = run_stale(&[Part::Halo3], &mut real, &mut |s| println!("{s}"));
    rep.lines.iter().for_each(|l| println!("{l}"));
    real.notes.iter().for_each(|l| println!("{l}"));
    if let Some((p, e)) = rep.failed.first() {
        anyhow::bail!("{}: {e}", p.name());
    }
    // The next start and Studio read the store's levels from it.
    match boot::finish_stamp::refresh_levels(data, boot::store_status::build_levels_index) {
        Ok(n) => println!("store levels index rebuilt ({n} tags)"),
        Err(e) => println!("store levels index not rebuilt: {e}; the next start rebuilds it"),
    }
    Ok(())
}

/// The lock a later conversion holds while it writes the Halo 3 store,
/// `<data>/packages/stamps/halo3-later.lock`; waited for while another
/// game's worker holds it.
fn later_lock(data: &Path) -> anyhow::Result<std::fs::File> {
    use anyhow::Context as _;
    let dir = data.join(workspace::PACKAGES_DIR).join(workspace::STAMPS_DIR);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let path = dir.join("halo3-later.lock");
    let f = std::fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    f.lock().with_context(|| format!("locking {}", path.display()))?;
    Ok(f)
}

/// Parse once and give the picker and the installer the same folder snapshot.
pub fn run(args: Vec<String>) -> anyhow::Result<()> {
    let args = cmd_import::parse_args(&args).map_err(anyhow::Error::msg)?;
    if args.help {
        cmd_import::run::HELP.exit();
    }
    let folder = args.disc.clone().unwrap_or_else(default_folder);
    let mut installer = Ark::new(&folder);
    let scan = installer.snapshot().scan.clone();
    cmd_import::run(args, &folder, scan, &mut installer).map_err(anyhow::Error::msg)
}

static HELP_HALO2: Help = Help {
    name: "h2 import halo2",
    usage: &["h2 import halo2 [DISC] [--data <PATH>] [--no-mappack]"],
    summary: "Bring the Halo 2 tag store up to date with the disc and the Xbox Live maps beside it.",
    commands: &[],
    options: &[
        ("--data <PATH>", "the data root (default: the data root of `h2 play`)"),
        ("--no-mappack", "leave the Map Pack out (or set H2_MAPPACK=0)"),
    ],
    sections: &[(
        "NOTES",
        &[
            ("DISC", "the Halo 2 disc (default: $H2_DISC, else disc/halo2.iso)"),
            ("extraction", "as `h2 tags extract --update`; opens no map when nothing moved"),
            ("Map Pack", "the Map Pack disc beside it converts when it or its converter changed"),
            ("current", "does nothing when everything is current"),
        ],
    )],
    examples: &["h2 import halo2", "h2 import halo2 disc/halo2.iso --no-mappack"],
    see: &["docs/apps/studio/studio-redesign.md"],
};

/// `h2 import halo2 ...` (the words after `halo2`).
pub fn run_halo2(args: &[String]) -> anyhow::Result<()> {
    let (mut disc, mut data, mut no_mappack) = (None, None, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => HELP_HALO2.exit(),
            "--data" => data = Some(PathBuf::from(it.next().ok_or_else(|| HELP_HALO2.error("--data needs a folder"))?)),
            "--no-mappack" => no_mappack = true,
            s if s.starts_with('-') => return Err(HELP_HALO2.unknown(s)),
            s if disc.is_none() => disc = Some(PathBuf::from(s)),
            s => return Err(HELP_HALO2.unknown(s)),
        }
    }
    let disc = disc
        .or_else(|| std::env::var_os("H2_DISC").map(PathBuf::from))
        .unwrap_or_else(|| crate::repo_root().join("disc").join("halo2.iso"));
    let data = data.unwrap_or_else(content::store::default_data_root);
    let enable = Enable { map_pack: crate::mappack_cmd::auto_enabled(no_mappack), ..Enable::ALL };
    let mut real = Import::new(disc, data, None);
    let parts: Vec<Part> = parts_of("halo2").unwrap().iter().copied().filter(|p| enable.allows(*p)).collect();
    let rep = run_stale(&parts, &mut real, &mut |s| println!("{s}"));
    rep.lines.iter().for_each(|l| println!("{l}"));
    real.notes.iter().for_each(|l| println!("{l}"));
    if let Some((p, e)) = rep.failed.first() {
        anyhow::bail!("{}: {e}", p.name());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cmd_import::Kind;
    use cmd_import::schedule::Part::*;

    #[test]
    fn help_documents_every_flag() {
        // --disc is read by `run` for `h2 import`, whose help is in cmd-import.
        cli_help::assert_help_documented!(super::HELP_HALO2, &["--disc"]);
    }

    #[test]
    fn a_scanned_source_is_a_part_unless_switched_off() {
        let src = |kind, path: &str| cmd_import::Source {
            kind,
            path: PathBuf::from(path),
            maps: Vec::new(),
            bytes: 0,
            mtime: 0,
        };
        let scan = Scan {
            sources: vec![
                src(Kind::Halo2Xbox, "disc/halo2.iso"),
                src(Kind::MapPack, "disc/mappack.iso"),
                src(Kind::Halo1Ce, "disc/h1pcce"),
                src(Kind::Halo3Xbox, "disc/h3/halo3.iso"),
                src(Kind::Halo2Vista, "disc/vista"),
            ],
            unknown: Vec::new(),
        };
        assert_eq!(parts_found(&scan, Enable::ALL), [Halo2, MapPack, Halo2Vista, Halo1, Halo3]);
        let no3 = Enable { halo3: false, ..Enable::ALL };
        assert_eq!(parts_found(&scan, no3), [Part::Halo2, Part::MapPack, Part::Halo2Vista, Part::Halo1]);
    }

    #[test]
    fn incursion_only_updates_the_base_store_and_checks_its_index() {
        use cmd_import::Install;
        #[derive(Default)]
        struct Store {
            current: bool,
            probes: Vec<Part>,
            imports: Vec<Part>,
        }
        impl cmd_import::schedule::Work for Store {
            fn state(&mut self, p: Part) -> Result<Install, String> {
                self.probes.push(p);
                Ok(if self.current { Install::UpToDate } else { Install::Stale })
            }
            fn import(&mut self, p: Part, _: &mut dyn FnMut(String)) -> Result<Vec<String>, String> {
                self.imports.push(p);
                Ok(Vec::new())
            }
        }
        let mut store = Store::default();
        incursion_store(false, &mut store, || panic!("disabled import touched the index"));
        assert!(store.probes.is_empty() && store.imports.is_empty());
        let mut checks = 0;
        incursion_store(true, &mut store, || checks += 1);
        store.current = true;
        incursion_store(true, &mut store, || checks += 1);
        assert_eq!(store.probes, [Halo2, Halo2]);
        assert_eq!(store.imports, [Halo2]);
        assert_eq!(checks, 2);
    }

    #[test]
    fn stale_maps_convert_before_boot_unless_the_later_switch_is_on() {
        assert!(!start_defers_with(None));
        assert!(!start_defers_with(Some("0")));
        assert!(start_defers_with(Some("1")));
        assert!(start_defers_with(Some(" On ")));
    }

    #[test]
    fn the_start_import_switch() {
        assert!(start_enabled_with(false, None));
        assert!(!start_enabled_with(true, None));
        assert!(!start_enabled_with(false, Some("0")));
        assert!(!start_enabled_with(false, Some("Off")));
        assert!(start_enabled_with(false, Some("1")));
    }
}
