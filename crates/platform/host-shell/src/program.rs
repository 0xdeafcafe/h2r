//! Programs by name.

use std::path::{Path, PathBuf};

use crate::{Host, host};

/// The files a program called `name` may be: `NAME.exe` and the `NAME.cmd`
/// npm and VS Code install on Windows, `NAME` elsewhere.
pub fn files(name: &str) -> Vec<String> {
    let endings: &[&str] = if host() == Host::Windows { &[".exe", ".cmd"] } else { &[""] };
    endings.iter().map(|e| format!("{name}{e}")).collect()
}

/// The first of `dirs` that has the program `name`.
pub fn find(name: &str, dirs: &[PathBuf], is_file: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let files = files(name);
    dirs.iter().flat_map(|d| files.iter().map(move |f| d.join(f))).find(|p| is_file(p))
}

/// The program `name` on the `PATH`.
pub fn on_path(name: &str) -> Option<PathBuf> {
    let dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    find(name, &dirs, Path::is_file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_looked_for_by_the_names_this_system_gives_it() {
        let dirs = [PathBuf::from("a"), PathBuf::from("b")];
        let file = if host() == Host::Windows { "code.cmd" } else { "code" };
        let there = dirs[1].join(file);
        assert_eq!(find("code", &dirs, |p| p == there), Some(there.clone()));
        assert_eq!(find("code", &dirs, |_| false), None);
    }
}
