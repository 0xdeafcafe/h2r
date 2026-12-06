//! `h2 ark`: the installs behind the full-screen picker, run over
//! `package_prepare::prepare` (docs/apps/cli/ark.md, "Installs"). The screen
//! and flags are in `cmd_ark`; this file maps what is picked to what runs.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use boot::ark_stamp::{self, Inputs, Step};
use cmd_ark::{Event, Install, Installer, Kind};

use crate::package_prepare::{self, Opts};

/// Which converters a pick runs. One place to extend when a source gets one.
fn opts_for(picks: &[Kind], force: bool) -> Opts {
    let any = |ks: &[Kind]| picks.iter().any(|k| ks.contains(k));
    Opts {
        force,
        halo1: any(&[Kind::Halo1Xbox, Kind::Halo1Pc, Kind::Halo1Ce]),
        map_pack: any(&[Kind::MapPack]),
        halo3: any(&[Kind::Halo3Xbox]),
    }
}

/// Kinds with a converter in `prepare`: what a run does for them.
fn converts(kind: Kind) -> bool {
    let o = opts_for(&[kind], false);
    o.halo1 || o.map_pack || o.halo3
}

/// Kinds the Halo 2 store extract installs: the disc, and the Xbox Live
/// maps (`h2x/`) the tag tree extracts beside it.
fn extracts(kind: Kind) -> bool {
    matches!(kind, Kind::Halo2Xbox | Kind::Halo2XboxDlc)
}

/// The default folder: the one `H2_DISC` names (or holds), else `disc/`.
pub fn default_folder() -> PathBuf {
    match std::env::var_os("H2_DISC").map(PathBuf::from) {
        Some(p) if p.is_dir() => p,
        Some(p) => p.parent().map(Path::to_path_buf).unwrap_or(p),
        None => crate::repo_root().join("disc"),
    }
}

struct Ark {
    /// The Halo 2 disc image (or where it would be).
    disc: PathBuf,
    data: PathBuf,
    halo1: Install,
    map_pack: Install,
    halo3: Install,
}

/// Where `prepare` stands for one converter, by a dry run.
fn look(disc: &Path, data: &Path, o: Opts) -> Install {
    let r = catch_unwind(AssertUnwindSafe(|| {
        package_prepare::look(disc, data, o, &mut |_| {})
    }));
    match r {
        Ok(c) if c.to_convert > 0 && c.held > 0 => Install::Stale,
        Ok(c) if c.to_convert == 0 && c.held > 0 => Install::UpToDate,
        _ => Install::New,
    }
}

impl Ark {
    fn new(folder: &Path) -> Ark {
        Ark::at(folder, content::store::default_data_root())
    }

    fn at(folder: &Path, data: PathBuf) -> Ark {
        let disc = cmd_ark::scan(folder)
            .sources
            .into_iter()
            .find(|s| s.kind == Kind::Halo2Xbox)
            .map_or_else(|| folder.join("halo2.iso"), |s| s.path);
        let halo1 = look(&disc, &data, opts_for(&[Kind::Halo1Xbox], false));
        let map_pack = look(&disc, &data, opts_for(&[Kind::MapPack], false));
        let halo3 = look(&disc, &data, opts_for(&[Kind::Halo3Xbox], false));
        Ark {
            disc,
            data,
            halo1,
            map_pack,
            halo3,
        }
    }
}

impl Installer for Ark {
    fn state(&self, kind: Kind) -> Install {
        match kind {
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
        let o = opts_for(picks, false);
        let mut lines = Vec::new();
        if o.halo1 || o.map_pack || o.halo3 {
            let out = package_prepare::prepare(&self.disc, &self.data, o, &mut |s| {
                progress(Event::Log(s))
            });
            lines = package_prepare::summary(&out, true);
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

/// The look before `h2 play`, `run` and `serve` boot (docs/apps/cli/ark.md,
/// "On launch"). `notes` are what the boot found out of date (the Halo 2
/// store, maps not converted). When the disc folder holds an add-on not
/// installed, or there are notes, and the folder's fingerprint is not the one
/// answered before: on a terminal ask (y opens the picker); otherwise log one
/// line naming `h2 ark`. Never fails.
pub fn on_launch(disc: &Path, data: &Path, no_prompt: bool, install_all: bool, notes: &[String]) {
    use cmd_ark::prompt::{self, Decision};
    use std::io::IsTerminal;
    let off = !prompt::enabled(no_prompt, std::env::var("H2_ARK_PROMPT").ok().as_deref());
    let folder = if disc.is_dir() {
        disc.to_path_buf()
    } else {
        disc.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    };
    let found = cmd_ark::scan(&folder);
    let fp = found.fingerprint();
    if install_all {
        // `--ark`: what `h2 ark --yes` does, then the fingerprint is answered.
        let mut ark = Ark::at(&folder, data.to_path_buf());
        let picks = cmd_ark::run::yes_picks(&found, &ark);
        if !picks.is_empty() {
            let r = ark.install(&picks, &mut |e| match e {
                Event::Log(l) => eprintln!("ark: {l}"),
                Event::Start(k) => eprintln!("ark: {}: installing", k.label()),
                Event::Done(k) => eprintln!("ark: {}: done", k.label()),
                Event::Progress(..) => {}
            });
            match r {
                Ok(lines) => lines.iter().for_each(|l| eprintln!("ark: {l}")),
                Err(e) => eprintln!("ark: {e}"),
            }
        }
        if let Err(e) = prompt::store(data, fp) {
            eprintln!("ark: could not record the answer in {}: {e}", prompt::store_path(data).display());
        }
        return;
    }
    let stored = prompt::load(data);
    if !off && stored == Some(fp) {
        return;
    }
    let mut ark = Ark::at(&folder, data.to_path_buf());
    let todo = prompt::pending(&found, &ark);
    let tty = !off && std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let stored = if off { None } else { stored };
    match prompt::decide(tty, !todo.is_empty() || !notes.is_empty(), fp, stored) {
        Decision::Silent => {}
        Decision::Log => {
            for s in &todo {
                eprintln!("ark: {}", prompt::log_line(s));
            }
            if !notes.is_empty() {
                eprintln!("ark: {}", prompt::notes_line(notes));
            }
        }
        Decision::Ask => {
            use std::io::Write;
            eprint!("ark: {}", prompt::question(&todo, notes));
            let _ = std::io::stderr().flush();
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
            if prompt::is_yes(&line) {
                if let Err(e) = cmd_ark::pick(&folder, found.clone(), &mut ark) {
                    eprintln!("ark: {e}");
                }
            }
            if let Err(e) = prompt::store(data, fp) {
                eprintln!("ark: could not record the answer in {}: {e}", prompt::store_path(data).display());
            }
        }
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
            let sum = crate::bots_nav::build_all(disc, data, |_| {}).map_err(|e| format!("{e:#}"))?;
            if sum.failed.is_empty() {
                Ok(format!("bot nav meshes: {} built, {} up to date", sum.built.len(), sum.fresh))
            } else {
                Err(format!("{} nav meshes failed ({})", sum.failed.len(), sum.failed.join(", ")))
            }
        }
        Step::Variants => {
            let r = boot::game_variants::port::port_for_ark(data);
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
    let mut stamp = ark_stamp::read(data);
    let mut lines = Vec::new();
    for step in ark_stamp::pending_steps(&stamp, &now) {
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
    if let Err(e) = ark_stamp::write(data, &stamp) {
        lines.push(format!("{}: {e}", ark_stamp::path(data).display()));
    }
    lines
}

/// `h2 ark ...` (the words after `ark`).
pub fn run(args: Vec<String>) -> anyhow::Result<()> {
    let folder = args
        .windows(2)
        .find(|w| w[0] == "--disc")
        .map_or_else(default_folder, |w| PathBuf::from(&w[1]));
    let mut ark = Ark::new(&folder);
    cmd_ark::run(args, default_folder(), &mut ark).map_err(|e| anyhow::anyhow!("{e}"))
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
