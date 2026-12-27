//! No screen and no state of Studio's tells platforms apart: what differs is
//! asked of `host_shell` (docs/platform/host-shell/host-shell.md), which has
//! one answer per platform and says why where there is none.

use std::path::{Path, PathBuf};

/// The files that do name a platform, and why it can't be asked for.
const ALLOWED: [(&str, &str); 12] = [
    ("ui.rs", "the rules page in a web view, a feature that only a Mac build has"),
    ("ui/about.rs", "a report names the system it was made on"),
    ("ui/game_view.rs", "a frame shared with the game's process is a different thing on each graphics driver"),
    ("ui/interact.rs", "the rules page in a web view, a feature that only a Mac build has"),
    ("ui/native_menu.rs", "the Mac's own menu bar"),
    ("ui/native_menu/appkit.rs", "the Mac's own menu bar"),
    ("ui/screens/game_type/mod.rs", "the rules page in a web view, a feature that only a Mac build has"),
    ("ui/console/terminal/backend.rs", "the terminal's key events"),
    ("ui/console/terminal/backend/decline.rs", "the terminal's key events"),
    ("ui/console/terminal/session.rs", "a shell ends with its terminal"),
    ("ui/console/terminal/streams.rs", "a terminal's two ends"),
    ("app/new_map.rs", "the socket that wakes the window's loop"),
];

/// The browser's half of the app, which has the page around it to talk to.
const PAGE: [&str; 3] = ["app/browser/audition_output.rs", "app/browser/screen_kit.rs", "app/string_ids.rs"];

/// What names a platform, in code and in the line of a `cfg`.
const TELLS: [&str; 8] = ["target_os", "target_family", "target_vendor", "target_arch", "std::os::", "consts::OS", "msg_send!", "libc::"];
const IN_CFG: [&str; 2] = ["unix", "windows"];

fn tells(line: &str) -> bool {
    TELLS.iter().any(|t| line.contains(t)) || (line.contains("cfg") && IN_CFG.iter().any(|t| line.contains(t)))
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for at in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
        if at.is_dir() {
            files(&at, out);
        } else if at.extension().is_some_and(|e| e == "rs") {
            out.push(at);
        }
    }
}

/// Whether a file is tests alone.
fn tests(name: &str) -> bool {
    name.ends_with("tests.rs") || name.contains("/tests/")
}

#[test]
fn no_screen_and_no_state_tells_platforms_apart() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut all = vec![src.join("ui.rs"), src.join("app.rs"), src.join("theme.rs")];
    for dir in ["ui", "app", "theme"] {
        files(&src.join(dir), &mut all);
    }
    let (mut found, mut needed) = (Vec::new(), Vec::new());
    for file in all {
        let name = file.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        if tests(&name) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        // A module of tests that need a shell.
        let text = text.split("#[cfg(all(test, unix))]\nmod ").next().unwrap_or_default();
        let code = crate::source_scan::shipped(text);
        for (n, line) in code.lines().enumerate().filter(|(_, line)| tells(line)) {
            if ALLOWED.iter().any(|(at, _)| *at == name) || PAGE.contains(&name.as_str()) {
                needed.push(name.clone());
            } else {
                found.push(format!("{name}:{} {}", n + 1, line.trim()));
            }
        }
    }
    assert!(found.is_empty(), "ask host_shell instead (docs/platform/host-shell/host-shell.md):\n{}", found.join("\n"));
    let spare: Vec<&str> = ALLOWED.iter().map(|(at, _)| *at).chain(PAGE).filter(|at| !needed.iter().any(|n| n == at)).collect();
    assert!(spare.is_empty(), "these name no platform any more, so they need no leave: {spare:?}");
}

/// A program that only one system has, run by name, is a platform told apart
/// with no `cfg` to find it by.
#[test]
fn no_screen_runs_a_systems_own_opener() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut all = Vec::new();
    for dir in ["ui", "app", "play"] {
        files(&src.join(dir), &mut all);
    }
    let mut found = Vec::new();
    for file in all {
        let text = std::fs::read_to_string(&file).unwrap();
        for program in ["open", "xdg-open", "explorer", "osascript", "security", "caffeinate", "notify-send"] {
            if text.contains(&format!("Command::new(\"{program}\")")) {
                found.push(format!("{} runs {program}", file.display()));
            }
        }
    }
    assert!(found.is_empty(), "ask host_shell instead:\n{}", found.join("\n"));
}
