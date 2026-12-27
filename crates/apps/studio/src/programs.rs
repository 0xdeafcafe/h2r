//! Where a program is looked for by name. The browser build has it too: the
//! game type editor names the editors it looks for there as well.

use std::path::{Path, PathBuf};

/// The files a program called `name` may be: `NAME.exe` and the `NAME.cmd`
/// npm and VS Code install on Windows, `NAME` elsewhere.
pub fn program_files(name: &str) -> Vec<String> {
    let extensions: &[&str] = if cfg!(windows) { &[".exe", ".cmd"] } else { &[""] };
    extensions.iter().map(|e| format!("{name}{e}")).collect()
}

/// The first of `dirs` holding the program `name`.
pub fn find_program(name: &str, dirs: &[PathBuf], is_file: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let files = program_files(name);
    dirs.iter().flat_map(|d| files.iter().map(move |f| d.join(f))).find(|p| is_file(p))
}
