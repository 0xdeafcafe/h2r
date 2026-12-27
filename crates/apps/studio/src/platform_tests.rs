//! No screen and no state of Studio's tells platforms apart: what differs is
//! asked of `host_shell` (docs/platform/host-shell/host-shell.md), which has
//! one answer per platform and says why where there is none.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use host_shell::Host;
use host_shell::words::say_on;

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

/// The files with a text of a Mac's words that is put into the system's own
/// where it is shown, or that is true as it stands, and which.
const AS_WRITTEN: [(&str, &str); 6] = [
    ("app/commands/catalogue.rs", "a table: app/commands/menu_bar.rs says its rows"),
    ("app/device_hub/told.rs", "the game is built for Apple's devices on a Mac and nowhere else"),
    ("app/guide.rs", "a table: the kit and api/guide.rs say it"),
    ("app/shortcuts.rs", "the table of keys: theme::keys and api/interact.rs say them"),
    ("device_build/signing.rs", "Apple's signing teams are found on a Mac and nowhere else"),
    ("voice/clone.rs", "a name written into packages: the kit and api/voice_screen.rs say it"),
];

/// A text in a file: its line, the calls it stands in, and what it says.
struct Text {
    line: usize,
    calls: Vec<String>,
    says: String,
}

/// Every text of a file but its tests', without the line breaks that are only
/// in the source.
fn texts(source: &str) -> Vec<Text> {
    let code = crate::source_scan::shipped(source);
    let bytes = code.as_bytes();
    let (mut out, mut calls, mut at) = (Vec::new(), Vec::new(), 0);
    while at < bytes.len() {
        match bytes[at] {
            b'"' => {
                let end = code[at + 1..].find('"').map_or(code.len(), |n| at + 1 + n);
                let mut lines = source[at + 1..end].split("\\\n");
                let first = lines.next().unwrap_or_default().to_owned();
                let says = lines.fold(first, |said, line| said + line.trim_start());
                out.push(Text { line: code[..at].matches('\n').count() + 1, calls: calls.clone(), says });
                at = end;
            }
            b'(' | b'[' | b'{' => {
                let name = code[..at].rsplit(|c: char| !(c.is_alphanumeric() || "_!.".contains(c))).next();
                calls.push(name.unwrap_or_default().to_owned());
            }
            b')' | b']' | b'}' => {
                calls.pop();
            }
            _ => {}
        }
        at += 1;
    }
    out
}

/// Whether `text` still has a word that is a Mac's alone.
fn macs_own(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "Mac" | "Macs" | "Finder" | "Keychain"))
}

/// What is wrong with a text of `file`, for somebody with no Mac.
fn wrong(file: &str, text: &Text) -> Option<&'static str> {
    // The attribute that leaves an empty field out names a type.
    if text.says.contains("Option::") {
        return None;
    }
    let there = say_on(&text.says, Host::Windows, false);
    if ["Ctrl/Ctrl", "Ctrl or Ctrl"].iter().any(|twice| there.contains(twice)) {
        return Some("Cmd alone is enough, it is said as Ctrl");
    }
    // The kit says what a screen draws.
    let drawn = file == "ui.rs" || file.starts_with("ui/");
    let method = |call: &str| file.starts_with("api/") && matches!(call, "def" | "planned");
    let said = drawn || text.calls.iter().any(|call| matches!(call.as_str(), "say" | "fixed") || method(call));
    if !drawn && macs_own(&there) {
        return Some("host_shell::words has no other word for this");
    }
    (!said && there != text.says.as_str()).then_some("put it through host_shell::words, `fixed` or `say`")
}

/// The window's texts go through the kit, which says them in the system's
/// words. What the agent API answers, and what a job or the game's link says,
/// is written in the other folders and goes through no kit.
#[test]
fn no_text_calls_another_computer_a_mac() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut all = Vec::new();
    files(&src, &mut all);
    let (mut found, mut needed) = (Vec::new(), Vec::new());
    for file in all {
        let name = file.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        // The drawings the tests are made with.
        if tests(&name) || name.starts_with("headless/") {
            continue;
        }
        for text in texts(&std::fs::read_to_string(&file).unwrap()) {
            let Some(why) = wrong(&name, &text) else { continue };
            if AS_WRITTEN.iter().any(|(at, _)| *at == name) {
                needed.push(name.clone());
            } else {
                found.push(format!("{name}:{} {:?}: {why}", text.line, text.says));
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
    let spare: Vec<&str> = AS_WRITTEN.iter().map(|(at, _)| *at).filter(|at| !needed.iter().any(|n| n == at)).collect();
    assert!(spare.is_empty(), "these have no such text any more, so they need no leave: {spare:?}");
}

#[test]
fn a_text_is_read_with_the_calls_round_it() {
    let source = "fn f() {\n    a.say(\"this Mac\");\n    g(words::fixed(\"one \\\n        this Mac\"), r#\"a \"b\" Cmd\"#);\n}\n";
    let read = texts(source);
    let says: Vec<_> = read.iter().map(|t| (t.line, t.says.as_str())).collect();
    assert_eq!(says, [(2, "this Mac"), (3, "one this Mac"), (4, "a \"b\" Cmd")]);
    let wrong: Vec<_> = read.iter().map(|t| wrong("api/x.rs", t).is_some()).collect();
    assert_eq!(wrong, [true, false, true], "a method that is only called `say` says nothing");
}

/// `session.methods`, the assistant's tools and the command pane read the methods
/// from one table, whose texts are said as it is made.
#[test]
fn every_method_is_described_in_each_systems_words() {
    let on = |host| {
        move |text: &'static str| -> &'static str {
            match say_on(text, host, false) {
                Cow::Borrowed(_) => text,
                Cow::Owned(said) => Box::leak(said.into_boxed_str()),
            }
        }
    };
    let keys = |shape: &str| {
        let shape: serde_json::Value = serde_json::from_str(shape).ok()?;
        Some(shape.as_object()?.keys().cloned().collect::<Vec<_>>())
    };
    let methods = crate::api::Api::new().methods();
    // On a Mac these are the texts as they were written.
    assert!(host_shell::host() != Host::Mac || methods.iter().any(|d| d.summary.contains("the Keychain")));
    for d in &methods {
        assert_eq!(&d.clone().said(host_shell::words::fixed), d, "said once, and the same said again");
        for host in [Host::Windows, Host::Linux] {
            let there = d.clone().said(on(host));
            for text in [there.summary, there.params, there.result] {
                assert!(!macs_own(text) && !text.contains("Cmd"), "{} on {host:?}: {text}", d.name);
            }
            assert_eq!(keys(there.params), keys(d.params), "{} takes the same everywhere", d.name);
        }
    }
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
