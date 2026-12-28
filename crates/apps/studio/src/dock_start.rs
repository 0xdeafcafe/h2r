//! ick.app's start (docs/apps/cli/building.md, "ick in the Dock").
//!
//! `h2studio` is the program of the macOS bundle, so that macOS takes the
//! process for the app: its notifications, name and icon. Started from the
//! Dock it has no disc, no build settings and no game image. The bundle's
//! script (`crates/apps/cli/src/studio_app.rs`) has them: it runs the
//! installed `h2 studio`, which gets the game ready and starts this program
//! again. Every step replaces the one before in the same process.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The script, in the bundle's `Contents`.
const SCRIPT: &str = "Resources/start";
/// The bundle's path, which the script sets: the program has been through it.
const APP_ENV: &str = "H2_STUDIO_APP";

/// The script to run in this program's place: that of the bundle `exe` is
/// the program of, on a start with no arguments but Launch Services' own.
fn script(exe: &Path, args: &[OsString], been: bool) -> Option<PathBuf> {
    if been || args.iter().any(|a| !a.to_string_lossy().starts_with("-psn_")) {
        return None;
    }
    let contents = exe.parent().filter(|d| d.ends_with("Contents/MacOS"))?.parent()?;
    Some(contents.join(SCRIPT)).filter(|s| s.is_file())
}

/// Runs the bundle's script in place of this program, if this is a start from
/// the Dock. Returns in every other case, and when there is no shell to run
/// it: ick opens without a game then.
pub fn hand_over() {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::process::CommandExt;
        let args: Vec<OsString> = std::env::args_os().skip(1).collect();
        let been = std::env::var_os(APP_ENV).is_some();
        if let Some(script) = std::env::current_exe().ok().and_then(|exe| script(&exe, &args, been)) {
            let why = std::process::Command::new("/bin/sh").arg(&script).exec();
            eprintln!("h2studio: {} did not run: {why}", script.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_bare_start_of_the_bundles_program_goes_through_its_script() {
        let dir = tempfile::tempdir().unwrap();
        let contents = dir.path().join("ick.app/Contents");
        let exe = contents.join("MacOS/ick");
        assert_eq!(script(&exe, &[], false), None, "an app with no script");
        std::fs::create_dir_all(contents.join("Resources")).unwrap();
        std::fs::write(contents.join(SCRIPT), "").unwrap();
        let there = Some(contents.join(SCRIPT));
        assert_eq!(script(&exe, &[], false), there);
        assert_eq!(script(&exe, &["-psn_0_12345".into()], false), there);
        // Started by h2 studio, by a restart, or by an agent.
        assert_eq!(script(&exe, &[], true), None);
        for args in [["--restore", "x.json"], ["call", "status"], ["extract", "lockout"]] {
            assert_eq!(script(&exe, &args.map(OsString::from), false), None, "{args:?}");
        }
        assert_eq!(script(&dir.path().join("bin/h2studio"), &[], false), None);
    }
}
