//! Files and links outside the app.

use std::path::Path;

/// Opens a web page in the browser, in a tab of its own.
pub fn open_link(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(format!("{url} is not a link to a web page"));
    }
    crate::sys::open(url)
}

/// Opens `path` in the app its kind belongs to, and waits for the answer: a
/// file that is gone, or that no app opens, says so.
pub fn open(path: &Path) -> Result<(), String> {
    crate::can(crate::Offer::OpenFile)?;
    if !path.exists() {
        return Err("The file is gone".into());
    }
    crate::sys::open(&path.to_string_lossy())
}

/// Shows `path` in the file manager, picked where it can be.
pub fn reveal(path: &Path) -> Result<(), String> {
    crate::can(crate::Offer::Reveal)?;
    crate::sys::reveal(path)
}

/// Runs a program of the system's that opens something, and reads its answer.
#[allow(dead_code)] // Windows and the browser have calls for it
pub(crate) fn run(program: &str, args: &[&std::ffi::OsStr]) -> Result<(), String> {
    let out = std::process::Command::new(program).args(args).output().map_err(|e| format!("{program} did not run: {e}"))?;
    answer(program, out.status.success(), out.status.code(), &String::from_utf8_lossy(&out.stderr))
}

/// What a program's exit means: nothing when it succeeded, else its own first
/// line, else its status.
fn answer(program: &str, success: bool, code: Option<i32>, stderr: &str) -> Result<(), String> {
    if success {
        return Ok(());
    }
    match (stderr.lines().map(str::trim).find(|l| !l.is_empty()), code) {
        (Some(line), _) => Err(line.to_owned()),
        (None, Some(code)) => Err(format!("{program} exited with status {code}")),
        (None, None) => Err(format!("{program} was stopped by a signal")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_a_web_page_and_nothing_else() {
        for not in ["file:///etc/passwd", "/bin/sh", "javascript:alert(1)", ""] {
            assert!(open_link(not).is_err(), "{not}");
        }
    }

    #[test]
    fn a_file_that_is_gone_says_so() {
        assert_eq!(open(Path::new("/no/such/file")).unwrap_err(), "The file is gone");
    }

    #[test]
    fn the_openers_answer_is_its_own_first_line() {
        assert_eq!(answer("open", true, Some(0), "noise"), Ok(()));
        assert_eq!(answer("open", false, Some(1), "\nNo application knows how to open it.\nmore"), Err("No application knows how to open it.".into()));
        assert_eq!(answer("open", false, Some(3), ""), Err("open exited with status 3".into()));
        assert_eq!(answer("open", false, None, " "), Err("open was stopped by a signal".into()));
    }
}
