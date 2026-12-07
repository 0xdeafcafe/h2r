//! `h2 ark`: the command and the look before a launch (docs/apps/cli/ark.md).
//! The screen and flags are in `cmd_ark`; the installs are `ark_install::Ark`,
//! which Studio's content home runs too.

use std::path::{Path, PathBuf};

use ark_install::Ark;
use cmd_ark::{Event, Installer};

/// The default folder: the one `H2_DISC` names (or holds), else `disc/`.
pub fn default_folder() -> PathBuf {
    ark_install::default_folder(|| crate::repo_root().join("disc"))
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

/// `h2 ark ...` (the words after `ark`).
pub fn run(args: Vec<String>) -> anyhow::Result<()> {
    let folder = args
        .windows(2)
        .find(|w| w[0] == "--disc")
        .map_or_else(default_folder, |w| PathBuf::from(&w[1]));
    let mut ark = Ark::new(&folder);
    cmd_ark::run(args, default_folder(), &mut ark).map_err(|e| anyhow::anyhow!("{e}"))
}

