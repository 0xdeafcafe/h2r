//! Install the discovered sources for the CLI and Studio (docs/apps/cli/import.md).
//! The scheduler owns ordering. Converter stamps own unit-level freshness.
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use boot::finish_stamp::{self, Inputs, Step};
use cmd_import::schedule::{Part, Work, run_picks};
use cmd_h1::h3_store_import::package::Defer;
use cmd_import::{Event, Install, Installer, Kind};
use discovery::Snapshot;
use prepare::Opts;
pub use workspace::Told;

pub const CANCELLED: &str = "Conversion cancelled";

pub mod away;
pub mod discovery;
pub mod disk_room;
pub mod keep;
pub mod level_card;
pub mod prepare;
pub mod vista;

/// The disc folder: the one `H2_DISC` names (or holds), else `fallback`
/// (the checkout's `disc/`, which each front end finds its own way).
pub fn default_folder(fallback: impl FnOnce() -> PathBuf) -> PathBuf {
    match std::env::var_os("H2_DISC").map(PathBuf::from) {
        Some(p) if p.is_dir() => p,
        Some(p) => p.parent().map(Path::to_path_buf).unwrap_or(p),
        None => fallback(),
    }
}

/// The version this build converts the levels of `game` under; none for a
/// game it does not convert level by level.
pub fn converter_of(game: h1_store::key::Game) -> Option<String> {
    use h1_store::key::Game;
    match game {
        Game::Halo1 => Some(cmd_h1::h1_store_import::converter_version()),
        Game::Halo3 => Some(cmd_h1::h3_store_import::converter_version()),
        Game::Registered(_) => None,
    }
}

/// The levels of `game` that the store under `data` has whole, as this
/// build converts them: converted by it under the version it has, with
/// their textures there. The others it holds could be made better.
pub fn current_levels(data: &Path, game: h1_store::key::Game) -> BTreeSet<String> {
    let Some(version) = converter_of(game) else { return BTreeSet::new() };
    let dir = content::store::tags_root(data).join(game.dir());
    let text = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();
    if text("converter").trim() != version {
        return BTreeSet::new();
    }
    let whole = |stem: &str| game != h1_store::key::Game::Halo3 || cmd_h1::h3_store_import::packs_present(data, stem);
    // Kind, hash, file and levels, a tab between them (`h1_store::store`).
    text("sources.txt").lines().filter_map(|l| l.split('\t').nth(3)).flat_map(|l| l.split(',')).filter(|l| !l.is_empty() && whole(l)).map(str::to_owned).collect()
}

/// Shared work for launch, source-specific commands and the picker.
pub struct Import {
    pub disc: PathBuf,
    data: PathBuf,
    halo3_iso: Option<PathBuf>,
    /// The loose Halo 3 maps the scan found (`h3x/`); `None`: the
    /// converter looks beside the game disc.
    halo3_maps: Option<Vec<PathBuf>>,
    /// The folder of Halo 2 Vista maps the scan found.
    halo2_vista: Option<PathBuf>,
    /// The Halo 1 disc and the folders of its maps for Windows the scan
    /// found.
    halo1_iso: Option<PathBuf>,
    halo1_maps: Vec<PathBuf>,
    /// Only these levels ([`Opts::only`]).
    only: BTreeSet<String>,
    told: Told,
    force: bool,
    /// The stale Halo 3 maps this import leaves for later: the start of
    /// `h2 play`, `run` and `serve` sets [`Defer::Stale`].
    pub halo3_defer: Defer,
    /// The maps the probes and imports left for later ([`Self::halo3_defer`]).
    pub deferred: BTreeSet<String>,
    pub notes: Vec<String>,
}

impl Import {
    pub fn new(disc: PathBuf, data: PathBuf, halo3_iso: Option<PathBuf>) -> Self {
        Self {
            disc,
            data,
            halo3_iso,
            halo3_maps: None,
            halo2_vista: None,
            halo1_iso: None,
            halo1_maps: Vec::new(),
            only: BTreeSet::new(),
            told: Told::default(),
            force: false,
            halo3_defer: Defer::Nothing,
            deferred: BTreeSet::new(),
            notes: Vec::new(),
        }
    }

    pub fn from_snapshot(snapshot: &Snapshot, data: PathBuf) -> Self {
        let mut import = Self::new(
            snapshot.halo2_disc.clone(),
            data,
            snapshot.halo3_disc.clone(),
        );
        import.halo3_maps = Some(snapshot.halo3_maps.clone());
        import.halo2_vista = snapshot.halo2_vista.clone();
        let of = |kind| snapshot.scan.sources.iter().filter(move |s| s.kind == kind).map(|s| s.path.clone());
        import.halo1_iso = of(Kind::Halo1Xbox).next();
        // Not `Kind::Halo1Pc`: no converter reads that build of the maps.
        import.halo1_maps = of(Kind::Halo1Ce).collect();
        import
    }

    fn opts(&self, part: Part) -> Opts {
        Opts {
            force: self.force,
            halo1: part == Part::Halo1,
            halo3: part == Part::Halo3,
            map_pack: part == Part::MapPack,
            halo2_vista: part == Part::Halo2Vista,
            halo2_vista_dir: self.halo2_vista.clone(),
            halo3_iso: self.halo3_iso.clone(),
            halo3_maps: self.halo3_maps.clone(),
            halo3_defer: if part == Part::Halo3 { self.halo3_defer.clone() } else { Defer::Nothing },
            halo1_iso: self.halo1_iso.clone(),
            halo1_maps: self.halo1_maps.clone(),
            only: if matches!(part, Part::Halo1 | Part::Halo3) { self.only.clone() } else { BTreeSet::new() },
        }
    }

    /// Where `part` stands, a note, and the maps it leaves for later.
    fn probe(&self, part: Part) -> Result<(Install, Option<String>, Vec<String>), String> {
        catch_unwind(AssertUnwindSafe(|| {
            if part == Part::Halo2 {
                let installed = cmd_dev::store_prepare::store_root(&self.data)
                    .join("extract.toml")
                    .is_file();
                if !installed {
                    return Ok((Install::New, None, Vec::new()));
                }
                let plan = cmd_dev::store_prepare::plan_only(&self.disc, &self.data)
                    .map_err(|e| format!("store probe: {e:#}"))?;
                return Ok((
                    if plan.is_some() {
                        Install::Stale
                    } else {
                        Install::UpToDate
                    },
                    None,
                    Vec::new(),
                ));
            }
            let out = prepare::look(&self.disc, &self.data, &self.opts(part), &mut |_| {});
            let (state, note) = classify(&out)?;
            Ok((state, note, deferred_units(&out)))
        }))
        .unwrap_or_else(|_| Err("install probe stopped".into()))
    }

    pub fn finish(&self, progress: &mut dyn FnMut(Event)) -> Vec<String> {
        finish(
            &self.data,
            &mut |step, log| run_step(step, &self.disc, &self.data, log),
            progress,
        )
    }
}

/// The units a run or probe left for later ([`workspace::Converter::defers`]).
fn deferred_units(out: &workspace::Converted) -> Vec<String> {
    out.deferred.iter().map(|r| r.unit.clone()).collect()
}

fn classify(out: &workspace::Converted) -> Result<(Install, Option<String>), String> {
    if !out.failed.is_empty() {
        return Err(prepare::summary(out, true).join("; "));
    }
    if !out.off.is_empty() && out.held == 0 && out.to_convert == 0 && out.not_retried == 0 {
        return Err(prepare::summary(out, true).join("; "));
    }
    let note = (out.not_retried > 0).then(|| {
        format!(
            "{} maps failed before and are not tried again (`h2 package prepare --force` tries)",
            out.not_retried
        )
    });
    // New only when nothing of it was converted before: a single unit whose
    // key moved (the Halo 1 import) is stale, not new.
    let state = if out.to_convert > 0 {
        if out.held > 0 || out.again > 0 {
            Install::Stale
        } else {
            Install::New
        }
    } else {
        Install::UpToDate
    };
    Ok((state, note))
}

impl Work for Import {
    fn state(&mut self, part: Part) -> Result<Install, String> {
        let (state, note, deferred) = self.probe(part)?;
        self.deferred.extend(deferred);
        if let Some(note) = note {
            self.notes.push(format!("{}: {note}", part.name()));
        }
        Ok(state)
    }

    fn import(&mut self, part: Part, say: &mut dyn FnMut(String)) -> Result<Vec<String>, String> {
        if self.told.cancelled() {
            return Err(CANCELLED.to_owned());
        }
        if part == Part::Halo2 {
            return cmd_dev::store_prepare::prepare_until(
                &self.disc, &self.data, false, &mut |s| say(s.to_owned()), &|| self.told.cancelled(),
            )
            .map(|_| Vec::new())
            .map_err(|e| format!("store: {e:#}"));
        }
        let out = prepare::prepare_told(&self.disc, &self.data, &self.opts(part), &self.told, say);
        self.deferred.extend(deferred_units(&out));
        let lines = prepare::summary(&out, true);
        if out.failed.is_empty() {
            Ok(lines)
        } else {
            Err(format!(
                "{} conversions failed: {}",
                out.failed.len(),
                lines.join("; ")
            ))
        }
    }
}

/// Probe only kinds present in the snapshot, once per part.
pub struct Ark {
    snapshot: Arc<Snapshot>,
    work: Import,
    states: BTreeMap<Part, OnceCell<Install>>,
    pub force: bool,
    /// Convert only these levels of a Halo 1 or Halo 3 source, by map name
    /// (`guardian`), again though they failed before. None is all.
    pub only: BTreeSet<String>,
    /// Told as each of them starts.
    pub told: Told,
}

impl Ark {
    pub fn new(folder: &Path) -> Self {
        Self::at(folder, content::store::default_data_root())
    }

    pub fn at(folder: &Path, data: PathBuf) -> Self {
        Self::from_snapshot(Arc::new(Snapshot::gather(folder, None)), data)
    }

    /// Studio passes the exact row the user selected. Refuse a changed or missing source.
    pub fn for_source(
        snapshot: Arc<Snapshot>,
        data: PathBuf,
        picked: &cmd_import::Source,
    ) -> Result<Self, String> {
        if !snapshot.scan.sources.contains(picked) {
            return Err(format!(
                "{} changed, refresh the source list",
                picked.path.display()
            ));
        }
        let mut ark = Self::from_snapshot(snapshot, data);
        match picked.kind {
            Kind::Halo2Xbox => ark.work.disc = picked.path.clone(),
            Kind::Halo3Xbox => ark.work.halo3_iso = Some(picked.path.clone()),
            Kind::Halo2Vista => ark.work.halo2_vista = Some(picked.path.clone()),
            Kind::Halo1Xbox => ark.work.halo1_iso = Some(picked.path.clone()),
            _ => {}
        }
        Ok(ark)
    }

    pub fn from_snapshot(snapshot: Arc<Snapshot>, data: PathBuf) -> Self {
        let work = Import::from_snapshot(&snapshot, data);
        let states = snapshot
            .scan
            .sources
            .iter()
            .filter_map(|s| Part::of(s.kind))
            .map(|part| (part, OnceCell::new()))
            .collect();
        Self {
            snapshot,
            work,
            states,
            force: false,
            only: BTreeSet::new(),
            told: Told::default(),
        }
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
}

impl Installer for Ark {
    fn state(&self, kind: Kind) -> Install {
        let Some(part) = Part::of(kind) else {
            return Install::New;
        };
        let Some(state) = self.states.get(&part) else {
            return Install::New;
        };
        *state.get_or_init(|| {
            self.work
                .probe(part)
                .map_or(Install::Failed, |(state, _, _)| state)
        })
    }

    fn install(
        &mut self,
        picks: &[Kind],
        progress: &mut dyn FnMut(Event),
    ) -> Result<Vec<String>, String> {
        if self.told.cancelled() {
            return Err(CANCELLED.to_owned());
        }
        self.snapshot.recheck(picks)?;
        if self.told.cancelled() {
            return Err(CANCELLED.to_owned());
        }
        self.work.force = self.force;
        self.work.only = self.only.iter().map(|l| l.to_ascii_lowercase()).collect();
        self.work.told = self.told.clone();
        let mut report = run_picks(picks, &mut self.work, progress);
        if !self.told.cancelled() {
            report.lines.extend(self.work.finish(progress));
        }
        self.work.only.clear();
        for state in self.states.values_mut() {
            state.take();
        }
        if self.told.cancelled() {
            Err(CANCELLED.to_owned())
        } else {
            report.result()
        }
    }

    fn finish_pending(&self, progress: &mut dyn FnMut(Event)) -> Vec<String> {
        if self.work.disc.is_file() && self.state(Kind::Halo2Xbox) == Install::UpToDate {
            self.work.finish(progress)
        } else {
            Vec::new()
        }
    }

    fn log_dir(&self) -> Option<PathBuf> {
        Some(self.work.data.join("logs"))
    }
}

/// One finishing step's work, over the data root: the line it reports, or
/// why it stopped.
fn run_step(
    step: Step,
    disc: &Path,
    data: &Path,
    log: &mut dyn FnMut(String),
) -> Result<String, String> {
    match step {
        Step::Levels => boot::store_status::build_levels_index(data)
            .map(|n| format!("store levels: {n} tags indexed")),
        Step::Nav => {
            let sum =
                cmd_drive::bots_nav::build_all(disc, data, |_| {}).map_err(|e| format!("{e:#}"))?;
            if sum.failed.is_empty() {
                Ok(format!(
                    "bot nav meshes: {} built, {} up to date",
                    sum.built.len(),
                    sum.fresh
                ))
            } else {
                Err(format!(
                    "{} nav meshes failed ({})",
                    sum.failed.len(),
                    sum.failed.join(", ")
                ))
            }
        }
        Step::Variants => {
            let r = boot::game_variants::port::port_for_import(data);
            log(r.line());
            Ok(format!(
                "variant port: {} ported, {} already ported",
                r.ported, r.skipped
            ))
        }
    }
}

/// The "Finishing" step (docs/apps/cli/import.md, "Finishing"): each step
/// whose stamped inputs differ from the current ones runs, and its inputs
/// are stamped when it succeeds. A step that stops is a line and stays
/// pending; it never fails the install.
fn finish(
    data: &Path,
    run: &mut dyn FnMut(Step, &mut dyn FnMut(String)) -> Result<String, String>,
    progress: &mut dyn FnMut(Event),
) -> Vec<String> {
    let now = Inputs::current(data);
    let mut stamp = finish_stamp::read(data);
    let mut lines = Vec::new();
    let pending = finish_stamp::pending_steps(&stamp, &now);
    if pending.is_empty() {
        return lines;
    }
    for step in pending {
        progress(Event::Log(format!("Finishing: {}", step.label())));
        let r = catch_unwind(AssertUnwindSafe(|| {
            run(step, &mut |l| progress(Event::Log(l)))
        }));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probes_separate_failures_held_units_and_pending_work() {
        let mut c = workspace::Converted::default();
        assert_eq!(classify(&c).unwrap(), (Install::UpToDate, None));
        c.off.push(workspace::InputOff {
            package: "test".into(),
            item: 0,
            why: "missing input".into(),
        });
        assert!(classify(&c).unwrap_err().contains("missing input"));
        c.off.clear();
        c.to_convert = 2;
        assert_eq!(classify(&c).unwrap().0, Install::New);
        // A unit converted before under another key: stale, though none is held.
        c.again = 1;
        assert_eq!(classify(&c).unwrap().0, Install::Stale);
        c.again = 0;
        c.held = 3;
        assert_eq!(classify(&c).unwrap().0, Install::Stale);
        c.to_convert = 0;
        assert_eq!(classify(&c).unwrap(), (Install::UpToDate, None));
        c.not_retried = 1;
        assert!(classify(&c).unwrap().1.unwrap().contains("--force"));
        c.failed.push(workspace::ConvertFailed {
            package: "test".into(),
            item: 0,
            unit: None,
            why: "failed probe".into(),
        });
        assert!(classify(&c).unwrap_err().contains("failed probe"));
    }

    #[test]
    fn the_converter_gets_the_selected_disc_and_force_only_when_requested() {
        let mut run = Import::new(
            "renamed.iso".into(),
            "data".into(),
            Some("nested/three.iso".into()),
        );
        let o = run.opts(Part::Halo3);
        assert_eq!(o.halo3_iso, Some(PathBuf::from("nested/three.iso")));
        assert!(o.halo3 && !o.halo1 && !o.map_pack && !o.force);
        run.force = true;
        let o = run.opts(Part::MapPack);
        assert!(!o.halo3 && !o.halo1 && o.map_pack && o.force);
        run.halo2_vista = Some("vista".into());
        let o = run.opts(Part::Halo2Vista);
        assert!(o.halo2_vista && !o.map_pack && !o.halo1 && !o.halo3);
        assert_eq!(o.halo2_vista_dir, Some(PathBuf::from("vista")));
    }

    #[test]
    fn a_few_levels_are_asked_of_the_games_that_convert_level_by_level() {
        let mut run = Import::new("halo2.iso".into(), "data".into(), None);
        run.only = BTreeSet::from(["guardian".to_owned()]);
        assert_eq!(run.opts(Part::Halo3).only, run.only);
        assert_eq!(run.opts(Part::Halo1).only, run.only);
        assert!(run.opts(Part::MapPack).only.is_empty(), "the Map Pack installs whole");
    }

    #[test]
    fn a_level_is_current_under_this_version_with_its_textures() {
        use h1_store::key::Game;
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path();
        let write = |game: &str, version: &str| {
            let dir = content::store::tags_root(data).join(game);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("converter"), version).unwrap();
            std::fs::write(dir.join("sources.txt"), "disc\tab\ta10.map\ta10\ndisc\tcd\tb30.map\tb30\n").unwrap();
        };
        assert!(current_levels(data, Game::Halo1).is_empty());
        write("halo1", "0.0.0");
        assert!(current_levels(data, Game::Halo1).is_empty(), "an older version made them");
        write("halo1", &cmd_h1::h1_store_import::converter_version());
        assert_eq!(current_levels(data, Game::Halo1), BTreeSet::from(["a10".to_owned(), "b30".to_owned()]));
        write("halo3", &cmd_h1::h3_store_import::converter_version());
        assert!(current_levels(data, Game::Halo3).is_empty(), "with no textures they are made again");
    }

    #[test]
    fn a_folder_of_custom_maps_is_read_wherever_the_scan_found_it() {
        let temp = tempfile::tempdir().unwrap();
        let mine = temp.path().join("anything");
        std::fs::create_dir(&mine).unwrap();
        let mut head = vec![0; 2048];
        head[..4].copy_from_slice(b"daeh");
        head[4..8].copy_from_slice(&0x261u32.to_le_bytes());
        std::fs::write(mine.join("timberland.map"), &head).unwrap();
        let import = Import::from_snapshot(&Snapshot::gather(temp.path(), None), "data".into());
        assert_eq!(import.opts(Part::Halo1).halo1_maps, [mine]);
    }

    #[test]
    fn studio_selection_and_cli_share_the_probe_and_refuse_changed_inputs_before_finishing() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("input");
        let data = temp.path().join("output");
        std::fs::create_dir(&folder).unwrap();
        let map = folder.join("test.map");
        let mut bytes = vec![0; 2048];
        bytes[..4].copy_from_slice(b"daeh");
        bytes[4..8].copy_from_slice(&7u32.to_le_bytes());
        std::fs::write(&map, &bytes).unwrap();
        let snapshot = Arc::new(Snapshot::gather(&folder, None));
        let picked = snapshot.scan.sources.first().unwrap();
        let mut cli = Ark::from_snapshot(snapshot.clone(), data.clone());
        let mut studio = Ark::for_source(snapshot.clone(), data.clone(), picked).unwrap();
        assert_eq!(cli.work.opts(Part::Halo1), studio.work.opts(Part::Halo1));
        std::fs::write(&map, b"changed").unwrap();
        for installer in [&mut cli, &mut studio] {
            let err = installer
                .install(&[picked.kind], &mut |_| panic!("unexpected write"))
                .unwrap_err();
            assert!(err.contains("refresh"), "{err}");
            assert!(!data.exists());
        }
    }

    #[test]
    fn finishing_runs_each_step_once_and_stamps_it() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().to_owned();
        let mut ran = Vec::new();
        let first = finish(
            &d,
            &mut |s, _| {
                ran.push(s);
                if s == Step::Nav {
                    Err("no disc".into())
                } else {
                    Ok(s.label().into())
                }
            },
            &mut |_| {},
        );
        assert_eq!(ran, Step::ALL.to_vec());
        assert!(
            first
                .iter()
                .any(|l| l.contains("bot nav meshes: no disc; left pending"))
        );
        // Again: only the step that stopped is still pending.
        let mut ran = Vec::new();
        finish(
            &d,
            &mut |s, _| {
                ran.push(s);
                Ok(String::new())
            },
            &mut |_| {},
        );
        assert_eq!(ran, vec![Step::Nav]);
        // Now everything is current: nothing runs.
        let mut ran = Vec::new();
        finish(
            &d,
            &mut |s, _| {
                ran.push(s);
                Ok(String::new())
            },
            &mut |_| {},
        );
        assert!(ran.is_empty());
    }
}
