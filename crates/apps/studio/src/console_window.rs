//! Windows: Studio with no console window beside its own.
//!
//! `h2studio.exe` is a console program, as it is a command too (`call`,
//! `extract`, `--serve`, `--screenshot`), and Windows gives a double-clicked
//! console program a window of its own. A `windows` program instead would
//! have no output in a terminal, and one that lets go of its console
//! (`FreeConsole`) has a window opened for every console program it starts:
//! the game, the level's renderer, git. So a Studio that is alone on its
//! console starts itself again on one that has no window, which its children
//! share, and leaves. Started from a terminal it is not alone, and stays.
//! See docs/apps/app/windows.md, "The console".
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

use windows_sys::Win32::System::Console::{GetConsoleProcessList, GetConsoleWindow};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

/// Set on the Studio started again, so that one never starts a third.
const STARTED_AGAIN: &str = "H2_STUDIO_NO_CONSOLE";

/// What makes a start a command, whose output belongs in the console.
const COMMANDS: [&str; 9] = ["call", "extract", "mcp", "tasks", "--serve", "--screenshot", "--sim-spike", "--help", "-h"];

/// Starts Studio again with no console window when this one opened only for
/// it: true says to leave. A start that fails keeps the console.
pub fn leave() -> bool {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let command = args.iter().any(|a| COMMANDS.iter().any(|c| a == c));
    if command || std::env::var_os(STARTED_AGAIN).is_some() || !opened_for_us(processes(), has_window()) {
        return false;
    }
    let Ok(program) = std::env::current_exe() else { return false };
    let started = Command::new(program)
        .args(args)
        .env(STARTED_AGAIN, "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    match started {
        Ok(_) => true,
        Err(e) => {
            eprintln!("h2studio: it keeps this console, as it did not start again without one: {e}");
            false
        }
    }
}

/// Shows why Studio stopped, when no console would.
pub fn tell(error: &str) {
    if has_window() || std::env::var_os(STARTED_AGAIN).is_none() {
        return;
    }
    let wide = |s: &str| std::ffi::OsStr::new(s).encode_wide().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(error), wide("ick"));
    // SAFETY: two strings that end in a nul and outlive the call.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR) };
}

/// A console with a window and no process but this one was opened for it: a
/// shell that started Studio would be on it too.
fn opened_for_us(processes: u32, window: bool) -> bool {
    window && processes == 1
}

/// How many processes share this one's console; 0 with none.
fn processes() -> u32 {
    let mut ids = [0u32; 4];
    // SAFETY: the buffer and its length; a longer list only returns its count.
    unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) }
}

fn has_window() -> bool {
    // SAFETY: takes nothing, returns a handle that is only compared.
    !unsafe { GetConsoleWindow() }.is_null()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHILD: &str = "H2_TEST_WINDOWLESS_CHILD";

    #[test]
    fn only_a_console_of_its_own_is_left() {
        assert!(opened_for_us(1, true), "a double click");
        assert!(!opened_for_us(2, true), "a terminal's shell is on it too");
        assert!(!opened_for_us(1, false), "started again: no window");
        assert!(!opened_for_us(0, false), "no console");
    }

    /// The child half of the test below.
    #[test]
    fn a_child_looks_at_its_console() {
        if std::env::var_os(CHILD).is_some() {
            assert!(!has_window(), "CREATE_NO_WINDOW gave it a window");
            assert!(processes() >= 1, "and it has a console, for its own children to share");
        }
    }

    #[test]
    fn a_studio_started_again_has_a_console_without_a_window() {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "console_window::tests::a_child_looks_at_its_console"])
            .env(CHILD, "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .unwrap();
        assert!(status.success(), "{status}");
    }
}
