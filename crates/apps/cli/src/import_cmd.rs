//! `h2 import` and the import `h2 play`, `run` and `serve` do at start
//! (docs/apps/cli/import.md). One import per source, each converting only
//! what is stale and nothing when it is current:
//!
//! | Part | What it does | Stale when |
//! |------|--------------|------------|
//! | [`Part::Halo2`] | the Halo 2 tag extract (`store_prepare`, the same as `h2 tags extract --update`) | a map, the extractor or a layout changed |
//! | [`Part::MapPack`] | the Map Pack converter | its converter version or disc changed |
//! | [`Part::Halo1`] | the Halo 1 tag store import | `h1_store_import::converter_version()` or a source changed |
//! | [`Part::Halo3`] | the Halo 3 tag store import | `h3_store_import::CONVERTER` or the disc changed |
//!
//! Staleness of the converters is read from their own stamps
//! (`workspace::pending`: a unit's key covers the converter's version), so
//! a version bump of any source makes it stale. The picker of plain
//! `h2 import` ([`cmd_import`]), `h2 import halo2`, and the start of
//! `h2 play` all go through [`run_stale`] over the same [`Work`].

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use boot::finish_stamp::{self, Inputs, Step};
use cli_help::Help;
use cmd_import::{Event, Install, Installer, Kind, Scan};

use crate::package_prepare::{self, Opts};

/// One piece of an import: what stale means and what runs is per part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// The Halo 2 tag extract (the disc, and the Xbox Live maps beside it).
    Halo2,
    /// The Halo 2 Multiplayer Map Pack.
    MapPack,
    Halo1,
    Halo3,
}

impl Part {
    /// What a line calls it.
    pub fn name(self) -> &'static str {
        match self {
            Part::Halo2 => "halo2",
            Part::MapPack => "halo2 map pack",
            Part::Halo1 => "halo1",
            Part::Halo3 => "halo3",
        }
    }

    /// The part a scanned kind is imported by (none: not importable).
    pub fn of(kind: Kind) -> Option<Part> {
        match kind {
            Kind::Halo2Xbox | Kind::Halo2XboxDlc => Some(Part::Halo2),
            Kind::MapPack => Some(Part::MapPack),
            Kind::Halo1Xbox | Kind::Halo1Pc | Kind::Halo1Ce => Some(Part::Halo1),
            Kind::Halo3Xbox => Some(Part::Halo3),
            Kind::Halo2Pc => None,
        }
    }
}

/// The parts of one source word of `h2 import <source>`: `halo2` is the
/// extract and its Map Pack.
pub fn parts_of(source: &str) -> Option<&'static [Part]> {
    Some(match source {
        "halo2" => &[Part::Halo2, Part::MapPack],
        "halo1" => &[Part::Halo1],
        "halo3" => &[Part::Halo3],
        _ => return None,
    })
}

/// What stale work to do and how: [`run_stale`] over this is the whole
/// import, so a test can stand a fake in for the disc readers.
pub trait Work {
    /// Where the part stands.
    fn state(&mut self, part: Part) -> Install;
    /// Imports the part; the closing lines, or why it failed.
    fn import(&mut self, part: Part, say: &mut dyn FnMut(String)) -> Result<Vec<String>, String>;
}

/// What [`run_stale`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub imported: Vec<Part>,
    pub current: Vec<Part>,
    pub failed: Vec<(Part, String)>,
    /// One line per part, then the lines an import closed with.
    pub lines: Vec<String>,
}

/// Imports each of `parts` that is not up to date, in order, and does
/// nothing for one that is. One line per part says which.
pub fn run_stale(parts: &[Part], work: &mut dyn Work, say: &mut dyn FnMut(String)) -> Report {
    let mut rep = Report::default();
    let mut parts = parts.to_vec();
    parts.sort();
    parts.dedup();
    for p in parts {
        let state = work.state(p);
        if state == Install::UpToDate {
            rep.current.push(p);
            rep.lines.push(format!("{}: up to date", p.name()));
            continue;
        }
        let why = if state == Install::New { "new" } else { "stale" };
        say(format!("{}: {why}; importing", p.name()));
        match work.import(p, say) {
            Ok(lines) => {
                rep.imported.push(p);
                rep.lines.push(format!("{}: imported", p.name()));
                rep.lines.extend(lines);
            }
            Err(e) => {
                rep.lines.push(format!("{}: {e}", p.name()));
                rep.failed.push((p, e));
            }
        }
    }
    rep
}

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
            Part::Halo1 => self.halo1,
            Part::Halo3 => self.halo3,
        }
    }
}

/// The real work, over the Halo 2 disc `disc` and the data root `data`.
pub struct Real {
    /// The Halo 2 disc image (or where it would be).
    pub disc: PathBuf,
    pub data: PathBuf,
    /// The Halo 3 disc the scan found, wherever it lies.
    pub halo3_iso: Option<PathBuf>,
    /// Lines the looks had for the person (a map that failed before).
    pub notes: Vec<String>,
}

impl Real {
    /// The converter options that run `part` alone.
    fn opts(&self, part: Part) -> Opts {
        Opts {
            force: false,
            halo1: part == Part::Halo1,
            halo3: part == Part::Halo3,
            map_pack: part == Part::MapPack,
            halo3_iso: self.halo3_iso.clone(),
        }
    }
}

impl Work for Real {
    fn state(&mut self, part: Part) -> Install {
        if part == Part::Halo2 {
            if !cmd_dev::store_prepare::store_root(&self.data).join("extract.toml").is_file() {
                return Install::New;
            }
            return match cmd_dev::store_prepare::before_boot(&self.disc, &self.data) {
                Some(_) => Install::Stale,
                None => Install::UpToDate,
            };
        }
        let o = self.opts(part);
        let r = catch_unwind(AssertUnwindSafe(|| {
            package_prepare::look(&self.disc, &self.data, &o, &mut |_| {})
        }));
        match r {
            Ok(c) => {
                if c.not_retried > 0 {
                    self.notes.push(format!(
                        "{}: {} maps failed before and are not tried again (`h2 package prepare --force` tries)",
                        part.name(),
                        c.not_retried
                    ));
                }
                if c.to_convert > 0 && c.held > 0 {
                    Install::Stale
                } else if c.to_convert == 0 && (c.held > 0 || c.not_retried > 0) {
                    Install::UpToDate
                } else if c.to_convert > 0 {
                    Install::New
                } else {
                    // Nothing held and nothing to convert: no input, so
                    // nothing to import.
                    Install::UpToDate
                }
            }
            Err(_) => Install::UpToDate,
        }
    }

    fn import(&mut self, part: Part, say: &mut dyn FnMut(String)) -> Result<Vec<String>, String> {
        if part == Part::Halo2 {
            return cmd_dev::store_prepare::prepare(&self.disc, &self.data, false, &mut |s| {
                say(s.to_owned())
            })
            .map(|_| Vec::new())
            .map_err(|e| format!("store: {e:#}"));
        }
        let out = package_prepare::prepare(&self.disc, &self.data, &self.opts(part), &mut |s| say(s));
        let lines = package_prepare::summary(&out, true);
        if out.failed.is_empty() {
            Ok(lines)
        } else {
            Err(format!("{} conversions failed: {}", out.failed.len(), lines.join("; ")))
        }
    }
}

/// The default folder: the one `H2_DISC` names (or holds), else `disc/`.
pub fn default_folder() -> PathBuf {
    match std::env::var_os("H2_DISC").map(PathBuf::from) {
        Some(p) if p.is_dir() => p,
        Some(p) => p.parent().map(Path::to_path_buf).unwrap_or(p),
        None => crate::repo_root().join("disc"),
    }
}

/// The Halo 2 disc of a scan, else where it would be in `folder`.
fn halo2_disc(scan: &Scan, folder: &Path) -> PathBuf {
    scan.sources
        .iter()
        .find(|s| s.kind == Kind::Halo2Xbox)
        .map_or_else(|| folder.join("halo2.iso"), |s| s.path.clone())
}

/// The Halo 3 disc of a scan.
fn halo3_disc(scan: &Scan) -> Option<PathBuf> {
    scan.sources.iter().find(|s| s.kind == Kind::Halo3Xbox).map(|s| s.path.clone())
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

/// What the picker shows and runs, over the disc folder `folder`.
struct Picker {
    real: Real,
}

impl Picker {
    fn new(folder: &Path, data: PathBuf) -> Picker {
        let scan = cmd_import::scan(folder);
        Picker {
            real: Real { disc: halo2_disc(&scan, folder), data, halo3_iso: halo3_disc(&scan), notes: Vec::new() },
        }
    }
}

impl Installer for Picker {
    fn state(&self, kind: Kind) -> Install {
        // `state` is `&self`; the look is a fresh one over the same paths.
        let Some(part) = Part::of(kind) else { return Install::New };
        let mut r = Real {
            disc: self.real.disc.clone(),
            data: self.real.data.clone(),
            halo3_iso: self.real.halo3_iso.clone(),
            notes: Vec::new(),
        };
        r.state(part)
    }

    fn install(&mut self, picks: &[Kind], progress: &mut dyn FnMut(Event)) -> Result<Vec<String>, String> {
        let mut parts: Vec<Part> = picks.iter().filter_map(|k| Part::of(*k)).collect();
        parts.sort();
        parts.dedup();
        let mut lines = Vec::new();
        let mut failed = Vec::new();
        for part in parts {
            let kinds: Vec<Kind> = picks.iter().copied().filter(|k| Part::of(*k) == Some(part)).collect();
            kinds.iter().for_each(|k| progress(Event::Start(*k)));
            // A picked part imports whether or not it looks stale: the
            // person asked for it, and a current one does nothing.
            let r = self.real.import(part, &mut |s| progress(Event::Log(s)));
            match r {
                Ok(l) => lines.extend(l),
                Err(e) => failed.push(format!("{}: {e}", part.name())),
            }
            kinds.iter().for_each(|k| progress(Event::Done(*k)));
        }
        let (disc, data) = (self.real.disc.clone(), self.real.data.clone());
        lines.extend(finish(&data, &mut |step, log| run_step(step, &disc, &data, log), progress));
        if failed.is_empty() { Ok(lines) } else { Err(failed.join("; ")) }
    }

    fn log_dir(&self) -> Option<PathBuf> {
        Some(self.real.data.join("logs"))
    }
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

/// At the start of `h2 play`, `run` and `serve`: imports every source the
/// disc folder holds that is stale, with no question, and logs one line per
/// source. Never fails: the game starts with what is there.
pub fn at_start(disc: &Path, data: &Path, enable: Enable, no_import: bool) {
    if !start_enabled(no_import) {
        return;
    }
    let folder = if disc.is_dir() {
        disc.to_path_buf()
    } else {
        disc.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    };
    let scan = cmd_import::scan(&folder);
    let mut parts = parts_found(&scan, enable);
    // The Halo 2 disc the game was given is a source even when it is not
    // in the folder's top levels (`h2 play --disc elsewhere/halo2.iso`).
    if disc.is_file() && !parts.contains(&Part::Halo2) {
        parts.insert(0, Part::Halo2);
    }
    if parts.is_empty() {
        return;
    }
    let mut real = Real {
        disc: if disc.is_file() { disc.to_path_buf() } else { halo2_disc(&scan, &folder) },
        data: data.to_path_buf(),
        halo3_iso: halo3_disc(&scan),
        notes: Vec::new(),
    };
    // The screen's log rows (a `; ` list grouped, the prefix split off),
    // one per line.
    let say = |s: &str| cmd_import::log::plain(s, None).iter().for_each(|l| eprintln!("import: {l}"));
    let r = catch_unwind(AssertUnwindSafe(|| run_stale(&parts, &mut real, &mut |s| say(&s))));
    match r {
        Ok(rep) => {
            rep.lines.iter().for_each(|l| say(l.as_str()));
            real.notes.iter().for_each(|l| say(l.as_str()));
            if real.disc.is_file() {
                finish_and_say(&real.disc, data);
            }
        }
        Err(_) => eprintln!("import: stopped; the game starts with what is there"),
    }
}

/// The finishing steps, when any is pending, as lines.
fn finish_and_say(disc: &Path, data: &Path) {
    let now = Inputs::current(data);
    if finish_stamp::pending_steps(&finish_stamp::read(data), &now).is_empty() {
        return;
    }
    let lines = finish(data, &mut |step, log| run_step(step, disc, data, log), &mut |e| {
        if let Event::Log(l) = e {
            eprintln!("import: {l}");
        }
    });
    lines.iter().for_each(|l| eprintln!("import: {l}"));
}

/// One finishing step's work, over the data root: the line it reports, or
/// why it stopped.
fn run_step(step: Step, disc: &Path, data: &Path, log: &mut dyn FnMut(String)) -> Result<String, String> {
    match step {
        Step::Levels => {
            boot::store_status::build_levels_index(data).map(|n| format!("store levels: {n} tags indexed"))
        }
        Step::Nav => {
            let sum = crate::bots_nav::build_all(disc, data, |_| {}).map_err(|e| format!("{e:#}"))?;
            if sum.failed.is_empty() {
                Ok(format!("bot nav meshes: {} built, {} up to date", sum.built.len(), sum.fresh))
            } else {
                Err(format!("{} nav meshes failed ({})", sum.failed.len(), sum.failed.join(", ")))
            }
        }
        Step::Variants => {
            let r = boot::game_variants::port::port_for_import(data);
            log(r.line());
            Ok(format!("variant port: {} ported, {} already ported", r.ported, r.skipped))
        }
    }
}

/// The "Finishing" step (docs/apps/cli/import.md, "Finishing"): each step
/// whose stamped inputs differ from the current ones runs, and its inputs
/// are stamped when it succeeds. A step that stops is a line and stays
/// pending; it never fails the import.
fn finish(
    data: &Path,
    run: &mut dyn FnMut(Step, &mut dyn FnMut(String)) -> Result<String, String>,
    progress: &mut dyn FnMut(Event),
) -> Vec<String> {
    let now = Inputs::current(data);
    let mut stamp = finish_stamp::read(data);
    let mut lines = Vec::new();
    for step in finish_stamp::pending_steps(&stamp, &now) {
        progress(Event::Log(format!("Finishing: {}", step.label())));
        let r = catch_unwind(AssertUnwindSafe(|| run(step, &mut |l| progress(Event::Log(l)))));
        match r {
            Ok(Ok(line)) => {
                stamp.set(step, now.get(step).to_owned());
                lines.push(line);
            }
            Ok(Err(e)) => lines.push(format!("{}: {e}; left pending", step.label())),
            Err(_) => lines.push(format!("{}: stopped; left pending", step.label())),
        }
    }
    if let Err(e) = finish_stamp::write(data, &stamp) {
        lines.push(format!("{}: {e}", finish_stamp::path(data).display()));
    }
    lines
}

/// Plain `h2 import` (the words after `import`): the picker, a list, or
/// `--yes`.
pub fn run(args: Vec<String>) -> anyhow::Result<()> {
    let folder = args
        .windows(2)
        .find(|w| w[0] == "--disc")
        .map_or_else(default_folder, |w| PathBuf::from(&w[1]));
    let mut picker = Picker::new(&folder, content::store::default_data_root());
    cmd_import::run(args, default_folder(), &mut picker).map_err(|e| anyhow::anyhow!("{e}"))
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
    let mut real = Real { disc, data, halo3_iso: None, notes: Vec::new() };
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
    use std::collections::BTreeMap;

    #[test]
    fn help_documents_every_flag() {
        // --disc is read by `run` for `h2 import`, whose help is in cmd-import.
        cli_help::assert_help_documented!(super::HELP_HALO2, &["--disc"]);
    }

    /// A fake: each part has a state, and importing makes it current.
    struct Fake {
        state: BTreeMap<Part, Install>,
        ran: Vec<Part>,
        fail: Option<Part>,
    }

    impl Fake {
        fn new(states: &[(Part, Install)]) -> Fake {
            Fake { state: states.iter().copied().collect(), ran: Vec::new(), fail: None }
        }
    }

    impl Work for Fake {
        fn state(&mut self, p: Part) -> Install {
            self.state[&p]
        }

        fn import(&mut self, p: Part, _: &mut dyn FnMut(String)) -> Result<Vec<String>, String> {
            self.ran.push(p);
            if self.fail == Some(p) {
                return Err("invented".into());
            }
            self.state.insert(p, Install::UpToDate);
            Ok(Vec::new())
        }
    }

    const ALL: [Part; 4] = [Part::Halo2, Part::MapPack, Part::Halo1, Part::Halo3];

    #[test]
    fn only_the_stale_source_runs_and_each_source_is_a_line() {
        // Halo 3's converter went up: it is stale, the rest are current.
        let mut w = Fake::new(&[
            (Part::Halo2, Install::UpToDate),
            (Part::MapPack, Install::UpToDate),
            (Part::Halo1, Install::UpToDate),
            (Part::Halo3, Install::Stale),
        ]);
        let rep = run_stale(&ALL, &mut w, &mut |_| {});
        assert_eq!(w.ran, [Part::Halo3]);
        assert_eq!(rep.imported, [Part::Halo3]);
        assert_eq!(rep.current, [Part::Halo2, Part::MapPack, Part::Halo1]);
        assert_eq!(rep.lines.len(), 4);
        assert!(rep.lines.contains(&"halo3: imported".to_owned()));
        // Again: everything is current, nothing runs.
        let rep = run_stale(&ALL, &mut w, &mut |_| {});
        assert_eq!(w.ran, [Part::Halo3]);
        assert!(rep.imported.is_empty() && rep.failed.is_empty());
        assert_eq!(rep.current.len(), 4);
    }

    #[test]
    fn nothing_stale_runs_nothing() {
        let mut w = Fake::new(&ALL.map(|p| (p, Install::UpToDate)));
        let rep = run_stale(&ALL, &mut w, &mut |_| {});
        assert!(w.ran.is_empty() && rep.imported.is_empty());
    }

    #[test]
    fn a_failure_is_a_line_and_the_other_sources_still_run() {
        let mut w = Fake::new(&ALL.map(|p| (p, Install::New)));
        w.fail = Some(Part::Halo1);
        let rep = run_stale(&ALL, &mut w, &mut |_| {});
        assert_eq!(w.ran, ALL.to_vec());
        assert_eq!(rep.failed.len(), 1);
        assert!(rep.lines.contains(&"halo1: invented".to_owned()));
    }

    #[test]
    fn halo2_runs_before_the_sources_that_need_its_store() {
        let mut w = Fake::new(&ALL.map(|p| (p, Install::New)));
        run_stale(&[Part::Halo3, Part::Halo1, Part::Halo2], &mut w, &mut |_| {});
        assert_eq!(w.ran, [Part::Halo2, Part::Halo1, Part::Halo3]);
    }

    /// The old install looked at a source only if the scan named it and
    /// the lookup found its disc beside the Halo 2 disc; a source it did
    /// not look at was never converted. Now a scanned source is a part, and
    /// a switch is the only way out.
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
                src(Kind::Halo2Pc, "disc/vista"),
            ],
            unknown: Vec::new(),
        };
        assert_eq!(parts_found(&scan, Enable::ALL), ALL.to_vec());
        let no3 = Enable { halo3: false, ..Enable::ALL };
        assert_eq!(parts_found(&scan, no3), [Part::Halo2, Part::MapPack, Part::Halo1]);
        // Wherever the scan found Halo 3 is where the converter looks.
        assert_eq!(halo3_disc(&scan), Some(PathBuf::from("disc/h3/halo3.iso")));
        assert_eq!(halo2_disc(&scan, Path::new("x")), PathBuf::from("disc/halo2.iso"));
        assert_eq!(halo2_disc(&Scan::default(), Path::new("x")), PathBuf::from("x/halo2.iso"));
    }

    #[test]
    fn a_source_word_names_its_parts() {
        assert_eq!(parts_of("halo2"), Some(&[Part::Halo2, Part::MapPack][..]));
        assert_eq!(parts_of("halo1"), Some(&[Part::Halo1][..]));
        assert_eq!(parts_of("halo3"), Some(&[Part::Halo3][..]));
        assert_eq!(parts_of("ark"), None);
        assert_eq!(Part::of(Kind::Halo1Pc), Some(Part::Halo1));
        assert_eq!(Part::of(Kind::Halo2Pc), None);
    }

    #[test]
    fn the_start_import_switch() {
        assert!(start_enabled_with(false, None));
        assert!(!start_enabled_with(true, None));
        assert!(!start_enabled_with(false, Some("0")));
        assert!(!start_enabled_with(false, Some("Off")));
        assert!(start_enabled_with(false, Some("1")));
    }

    #[test]
    fn finishing_runs_each_step_once_and_stamps_it() {
        let d = std::env::temp_dir().join(format!("import-finish-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut ran = Vec::new();
        let first = finish(
            &d,
            &mut |s, _| {
                ran.push(s);
                if s == Step::Nav { Err("no disc".into()) } else { Ok(s.label().into()) }
            },
            &mut |_| {},
        );
        assert_eq!(ran, Step::ALL.to_vec());
        assert!(first.iter().any(|l| l.contains("bot nav meshes: no disc; left pending")));
        // Again: only the step that stopped is still pending.
        let mut ran = Vec::new();
        finish(&d, &mut |s, _| { ran.push(s); Ok(String::new()) }, &mut |_| {});
        assert_eq!(ran, vec![Step::Nav]);
        // Now everything is current: nothing runs.
        let mut ran = Vec::new();
        finish(&d, &mut |s, _| { ran.push(s); Ok(String::new()) }, &mut |_| {});
        assert!(ran.is_empty());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
