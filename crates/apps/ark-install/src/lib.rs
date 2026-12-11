//! The installs behind `h2 ark` and Studio's content home
//! (docs/apps/cli/ark.md, "Installs"): [`Ark`] is the [`cmd_import::Installer`]
//! both run, over the converters in [`prepare`]. It lives apart from the `h2`
//! crate so Studio can link it: one install, two front ends.
//!
//! An install runs the Halo 2 store extract for the disc and its DLC, the
//! converters for the rest, then the finishing steps ([`finish`]).
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use boot::finish_stamp::{self, Inputs, Step};
use cmd_import::{Event, Install, Installer, Kind};

pub mod prepare;

use prepare::Opts;

/// Which converters a pick runs. One place to extend when a source gets one.
pub fn opts_for(picks: &[Kind], force: bool) -> Opts {
    let any = |ks: &[Kind]| picks.iter().any(|k| ks.contains(k));
    Opts {
        force,
        halo1: any(&[Kind::Halo1Xbox, Kind::Halo1Pc, Kind::Halo1Ce]),
        map_pack: any(&[Kind::MapPack]),
        halo3: any(&[Kind::Halo3Xbox]),
    }
}

/// Kinds with a converter in `prepare`: what a run does for them.
pub fn converts(kind: Kind) -> bool {
    let o = opts_for(&[kind], false);
    o.halo1 || o.map_pack || o.halo3
}

/// Kinds the Halo 2 store extract installs: the disc, and the Xbox Live
/// maps (`h2x/`) the tag tree extracts beside it.
pub fn extracts(kind: Kind) -> bool {
    matches!(kind, Kind::Halo2Xbox | Kind::Halo2XboxDlc)
}

/// The disc folder: the one `H2_DISC` names (or holds), else `fallback`
/// (the checkout's `disc/`, which each front end finds its own way).
pub fn default_folder(fallback: impl FnOnce() -> PathBuf) -> PathBuf {
    match std::env::var_os("H2_DISC").map(PathBuf::from) {
        Some(p) if p.is_dir() => p,
        Some(p) => p.parent().map(Path::to_path_buf).unwrap_or(p),
        None => fallback(),
    }
}

/// The installs over one disc folder and data root.
pub struct Ark {
    /// The Halo 2 disc image (or where it would be).
    disc: PathBuf,
    data: PathBuf,
    /// The Halo 2 store extract's (the disc and its DLC).
    halo2: Install,
    halo1: Install,
    map_pack: Install,
    halo3: Install,
    /// Convert every unit again, though up to date (the Imports view's
    /// Convert again). The Halo 2 extract stays as it is.
    pub force: bool,
}

/// Where `prepare` stands for one converter, by a dry run.
fn look(disc: &Path, data: &Path, o: Opts) -> Install {
    let r = catch_unwind(AssertUnwindSafe(|| prepare::look(disc, data, o, &mut |_| {})));
    match r {
        Ok(c) if c.to_convert > 0 && c.held > 0 => Install::Stale,
        Ok(c) if c.to_convert == 0 && c.held > 0 => Install::UpToDate,
        _ => Install::New,
    }
}

/// Where the Halo 2 store stands for the disc, by its plan: nothing to
/// extract is up to date, a plan over an extracted store is stale,
/// otherwise new.
fn store_state(disc: &Path, data: &Path) -> Install {
    if !disc.is_file() {
        return Install::New;
    }
    let extracted = finish_stamp::store_revision(data) != "none";
    match catch_unwind(AssertUnwindSafe(|| cmd_dev::store_prepare::plan_only(disc, data))) {
        Ok(Ok(None)) if extracted => Install::UpToDate,
        Ok(Ok(Some(_))) if extracted => Install::Stale,
        _ => Install::New,
    }
}

impl Ark {
    /// Over the default data root.
    pub fn new(folder: &Path) -> Ark {
        Ark::at(folder, content::store::default_data_root())
    }

    /// Over `folder`'s sources into `data`. Reads each converter's state by
    /// a dry run: seconds on a full disc folder, so a window calls it off
    /// its UI thread.
    pub fn at(folder: &Path, data: PathBuf) -> Ark {
        let disc = cmd_import::scan(folder)
            .sources
            .into_iter()
            .find(|s| s.kind == Kind::Halo2Xbox)
            .map_or_else(|| folder.join("halo2.iso"), |s| s.path);
        let halo2 = store_state(&disc, &data);
        let halo1 = look(&disc, &data, opts_for(&[Kind::Halo1Xbox], false));
        let map_pack = look(&disc, &data, opts_for(&[Kind::MapPack], false));
        let halo3 = look(&disc, &data, opts_for(&[Kind::Halo3Xbox], false));
        Ark {
            disc,
            data,
            halo2,
            halo1,
            map_pack,
            halo3,
            force: false,
        }
    }
}

impl Installer for Ark {
    fn state(&self, kind: Kind) -> Install {
        match kind {
            Kind::Halo2Xbox | Kind::Halo2XboxDlc => self.halo2,
            Kind::Halo1Xbox | Kind::Halo1Pc | Kind::Halo1Ce => self.halo1,
            Kind::MapPack => self.map_pack,
            Kind::Halo3Xbox => self.halo3,
            _ => Install::New,
        }
    }

    fn install(
        &mut self,
        picks: &[Kind],
        progress: &mut dyn FnMut(Event),
    ) -> Result<Vec<String>, String> {
        for &k in picks {
            progress(Event::Start(k));
        }
        if picks.iter().any(|k| extracts(*k)) {
            let r = cmd_dev::store_prepare::prepare(&self.disc, &self.data, false, &mut |s| {
                progress(Event::Log(s.to_owned()))
            });
            if let Err(e) = r {
                return Err(format!("store: {e:#}"));
            }
            for k in picks.iter().filter(|k| extracts(**k)) {
                progress(Event::Done(*k));
            }
        }
        let o = opts_for(picks, self.force);
        let mut lines = Vec::new();
        if o.halo1 || o.map_pack || o.halo3 {
            let out = prepare::prepare(&self.disc, &self.data, o, &mut |s| progress(Event::Log(s)));
            lines = prepare::summary(&out, true);
            if !out.failed.is_empty() {
                return Err(format!(
                    "{} conversions failed: {}",
                    out.failed.len(),
                    lines.join("; ")
                ));
            }
        }
        for &k in picks {
            if converts(k) {
                progress(Event::Done(k));
            } else if !extracts(k) {
                lines.push(format!("{}: no install yet; left as it is", k.label()));
                progress(Event::Done(k));
            }
        }
        let (disc, data) = (self.disc.clone(), self.data.clone());
        lines.extend(finish(&data, &mut |step, log| run_step(step, &disc, &data, log), progress));
        Ok(lines)
    }
}

/// One finishing step's work, over the data root: the line it reports, or
/// why it stopped.
fn run_step(step: Step, disc: &Path, data: &Path, log: &mut dyn FnMut(String)) -> Result<String, String> {
    match step {
        Step::Levels => {
            boot::store_status::build_levels_index(data).map(|n| format!("store levels: {n} tags indexed"))
        }
        Step::Nav => {
            let sum = cmd_drive::bots_nav::build_all(disc, data, |_| {}).map_err(|e| format!("{e:#}"))?;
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

/// The "Finishing" step (docs/apps/cli/ark.md, "Finishing"): each step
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_map_to_converters() {
        let o = opts_for(&[Kind::Halo1Ce, Kind::Halo3Xbox], false);
        assert!(o.halo1 && !o.map_pack);
        let o = opts_for(&[Kind::MapPack], true);
        assert!(!o.halo1 && o.map_pack && o.force);
        let o = opts_for(&[Kind::Halo3Xbox, Kind::Halo2Xbox], false);
        assert!(!o.halo1 && !o.map_pack && o.halo3);
        assert!(converts(Kind::Halo1Pc) && converts(Kind::Halo3Xbox));
        assert!(extracts(Kind::Halo2XboxDlc) && !converts(Kind::Halo2XboxDlc));
    }

    #[test]
    fn finishing_runs_each_step_once_and_stamps_it() {
        let d = std::env::temp_dir().join(format!("ark-finish-{}", std::process::id()));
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
