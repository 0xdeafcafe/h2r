//! The shell the Console's Terminal opens (`ui::console::completion` gives
//! it `h2`'s completion).
use std::path::PathBuf;

use portable_pty::CommandBuilder;

/// The user's shell. Windows' own answer is `cmd.exe`, which completes no
/// program's words, so there it is PowerShell: the newer one (`pwsh`) where
/// it is installed, else the one every Windows has.
pub fn path() -> PathBuf {
    if !cfg!(windows) {
        return CommandBuilder::new_default_prog().get_shell().into();
    }
    let dirs = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&dirs)
        .map(|dir| dir.join("pwsh.exe"))
        .find(|shell| shell.is_file())
        .unwrap_or_else(|| "powershell.exe".into())
}

#[cfg(test)]
mod tests {
    /// It is passed on a command line, where Windows' programs disagree on
    /// how a double quote is written.
    #[test]
    fn the_powershell_start_has_no_double_quote() {
        assert!(!include_str!("ui/console/completion/powershell").contains('"'));
    }

    /// Asks both PowerShells for what Tab would offer, with a program that
    /// says what it was asked in place of `h2`.
    #[cfg(windows)]
    #[test]
    fn powershell_offers_what_h2_says() {
        let dir = tempfile::tempdir().unwrap();
        let h2 = dir.path().join("h2.cmd");
        std::fs::write(&h2, "@echo off\r\necho %4\r\necho %5\r\necho %6\r\necho two words\r\n").unwrap();
        let start = include_str!("ui/console/completion/powershell");
        let ask = "(TabExpansion2 -inputScript 'h2 tags bu' -cursorColumn 10).CompletionMatches | ForEach-Object { $_.CompletionText }";
        for shell in [super::path(), "powershell.exe".into()] {
            let out = std::process::Command::new(&shell)
                .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
                .arg(format!("{start}\n{ask}"))
                .env("STUDIO_CONSOLE_H2", &h2)
                .env("STUDIO_CONSOLE_TAGS", dir.path().join("tags"))
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            let lines: Vec<&str> = said.lines().map(str::trim).collect();
            let errors = String::from_utf8_lossy(&out.stderr);
            assert_eq!(lines, ["--", "tags", "bu", "'two words'"], "{}: {errors}", shell.display());
        }
    }
}
