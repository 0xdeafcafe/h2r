//! An error in the words of the window. What the system, the game's agent
//! API or a debug print wrote (`session.status: Resource temporarily
//! unavailable (os error 35)`) never reaches a label, a status line or a
//! pane: every place that shows an error's own text takes it through here.
//!
//! * [`from_game`] is for a reason the game or its connection gave: the
//!   method in front goes, and a line that still names one gets general
//!   words.
//! * [`said`] is for any other error's text: system errors, debug prints
//!   and a game method in front, and nothing else. A script's message keeps
//!   the builtins it names.
//! * [`shown`] is [`said`] for the kit, which draws whatever it is handed.
//!
//! The raw text is for the Log. [`told`] and [`shown`] keep it, once each,
//! and the status bar writes it there ([`taken`]).
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashSet;

/// What the system says, and what it means to a person. The words follow
/// what was being done (`open a.map: `).
const SYSTEM: [(&str, &str); 24] = [
    ("resource temporarily unavailable", "there was no answer in time"),
    ("timed out", "there was no answer in time"),
    ("did not properly respond", "there was no answer in time"),
    ("connection refused", "nothing answered there"),
    ("actively refused", "nothing answered there"),
    ("broken pipe", "the connection was lost"),
    ("connection reset", "the connection was lost"),
    ("connection was aborted", "the connection was lost"),
    ("forcibly closed", "the connection was lost"),
    ("socket is not connected", "the connection was lost"),
    ("network is unreachable", "the network can't be reached"),
    ("no route to host", "the network can't be reached"),
    ("no such file", "it is not there"),
    ("the system cannot find", "it is not there"),
    ("permission denied", "ick is not allowed to do that"),
    ("operation not permitted", "ick is not allowed to do that"),
    ("access is denied", "ick is not allowed to do that"),
    ("no space left", "there is no room left on the disk"),
    ("not enough space", "there is no room left on the disk"),
    ("quota exceeded", "there is no room left on the disk"),
    ("read-only file system", "the disk can't be written to"),
    ("too many open files", "too many files are open"),
    ("being used by another process", "another program has it open"),
    ("file exists", "there is one by that name already"),
];

/// What the names of the game's agent API start with. Those a script's
/// builtins share (`player`, `unit`, `match`, `hud`) are left out.
const GAME: [&str; 32] = [
    "anim", "audio", "campaign", "cinematic", "collision", "debug", "edit", "editor", "features", "flight", "forge", "game",
    "havok", "host", "input", "lighting", "live", "load", "map", "maps", "packages", "pointer", "probe", "profile", "render",
    "session", "sim", "state", "trace", "vr", "water", "world",
];

/// The ends of file names and sites, which are dotted too.
const FILES: [&str; 32] = [
    "app", "bin", "bmp", "com", "dds", "dll", "dylib", "exe", "fbx", "glb", "gltf", "html", "iso", "jpeg", "jpg", "json", "log",
    "map", "md", "net", "obj", "org", "png", "rs", "rules", "sock", "tga", "toml", "txt", "wav", "yaml", "zip",
];

/// How many raw lines are remembered, so one drawn each frame is in the Log
/// once.
const KEPT: usize = 256;

#[derive(Default)]
struct Raw {
    seen: HashSet<String>,
    new: Vec<String>,
}

/// What is said where something failed and its own words are empty.
pub const NO_REASON: &str = "It failed and nothing said why. Try it again: if it fails again, the Console's log has what came before it";

thread_local! {
    static RAW: RefCell<Raw> = RefCell::new(Raw::default());
}

/// Whether `word` is dotted lowercase, as the game's methods are
/// (`world.object.set`), and no file's name.
fn is_method(word: &str) -> bool {
    let Some((first, _)) = word.split_once('.') else { return false };
    let named = word
        .split('.')
        .all(|p| p.len() > 1 && p.starts_with(|c: char| c.is_ascii_lowercase()) && p.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
    let end = word.rsplit('.').next().unwrap_or("");
    // `edit.map` is a call, `a.map` a level.
    named && (!FILES.contains(&end) || (end == "map" && GAME.contains(&first)))
}

/// Whether text holds a dotted lowercase name like `world.object.set`.
pub fn names_a_method(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
        // A sentence's full stop is not part of the name.
        .any(|word| is_method(word.trim_end_matches('.')))
}

/// `text` without the call it starts with (`session.status: `). `any`: a
/// call of whatever name, else one of the game's own.
fn without_call(text: &str, any: bool) -> &str {
    match text.split_once(": ") {
        Some((head, rest))
            if is_method(head) && (any || head.split('.').next().is_some_and(|first| GAME.contains(&first))) =>
        {
            rest
        }
        _ => text,
    }
}

/// The first debug print of an I/O error in `text` as the error's own words
/// and its code: `Os { code: 2, kind: NotFound, message: "..." }`.
fn without_print(text: &str) -> Option<String> {
    let (at, key) = [("Os { ", "message: \""), ("Custom { ", "error: \"")]
        .into_iter()
        .filter_map(|(head, key)| Some((text.find(head)?, key)))
        .min_by_key(|(at, _)| *at)?;
    let print = &text[at..];
    let from = print.find(key)? + key.len();
    let message = print[from..].split('"').next()?;
    let after = &print[from + message.len()..];
    let after = after.strip_prefix("\" }").or_else(|| after.strip_prefix('"')).unwrap_or(after);
    let code = print[..from].split("code: ").nth(1).and_then(|c| c.split(',').next()).unwrap_or("0");
    Some(format!("{}{message} (os error {code}){after}", &text[..at]))
}

/// `text` without its first `(os error N)`, the system's words before it in
/// plain ones.
fn without_code(text: &str) -> Option<String> {
    const OPEN: &str = "(os error ";
    let open = text.find(OPEN)?;
    let close = open + text[open..].find(')')?;
    let before = text[..open].trim_end();
    let start = [": ", "; "].iter().filter_map(|end| Some(before.rfind(end)? + end.len())).max().unwrap_or(0);
    let message = before[start..].trim_end_matches('.');
    let lower = message.to_ascii_lowercase();
    let known = SYSTEM.iter().find(|(theirs, _)| lower.contains(theirs));
    let words = known.map_or(message, |(_, ours)| *ours);
    let words = if start == 0 { upper(words) } else { words.to_owned() };
    Some(format!("{}{words}{}", &before[..start], &text[close + 1..]))
}

fn upper(words: &str) -> String {
    let mut words = words.to_owned();
    if let Some(first) = words.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    words
}

fn cleaned(line: &str, any: bool) -> String {
    let mut out = without_call(line, any).to_owned();
    while let Some(next) = without_print(&out) {
        out = next;
    }
    while let Some(next) = without_code(&out) {
        out = next;
    }
    out
}

/// Whether a line was written for a program: [`said`] would change it.
fn marked(line: &str) -> bool {
    line.contains("(os error ")
        || line.contains("Os { code: ")
        || line.contains("Custom { kind: ")
        || without_call(line, false).len() != line.len()
}

/// `raw` with each line that was written for a program in plain words; the
/// others as they are.
pub fn said(raw: &str) -> String {
    if !raw.lines().any(marked) {
        return raw.to_owned();
    }
    let words = raw.lines().map(|line| if marked(line) { cleaned(line, false) } else { line.to_owned() }).collect::<Vec<_>>().join("\n");
    // Only the name of the call was there.
    if words.trim().is_empty() { NO_REASON.to_owned() } else { words }
}

/// A reason the game or its connection gave, as one line: no call, no code
/// and no full stop. One that is about a call gets general words.
pub fn from_game(raw: &str) -> String {
    upper(&reason(raw))
}

/// [`from_game`] as it was written, without a capital.
pub fn reason(raw: &str) -> String {
    let line = raw.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let line = cleaned(line, true);
    let line = line.trim().trim_end_matches('.');
    if line.is_empty() {
        "The engine gave no reason".to_owned()
    } else if line.starts_with("protocol: ") {
        "The engine's answer could not be read".to_owned()
    } else if names_a_method(line) || line.contains("(code ") {
        "The engine couldn't do part of that".to_owned()
    } else {
        line.to_owned()
    }
}

/// [`from_game`], with `raw` kept for the Log.
pub fn told(raw: &str) -> String {
    let words = from_game(raw);
    if words != raw {
        keep(raw);
    }
    words
}

/// What the kit draws of `words`: themselves, unless a program wrote them.
/// Then [`said`]'s, with the raw text kept for the Log.
pub fn shown(words: &str) -> Cow<'_, str> {
    if !words.lines().any(marked) {
        return host_shell::words::say(words);
    }
    keep(words);
    Cow::Owned(host_shell::words::say(&said(words)).into_owned())
}

/// [`shown`] for what went wrong, which never draws nothing: a program that
/// ended without a word still has [`NO_REASON`].
pub fn error(words: &str) -> Cow<'_, str> {
    if words.trim().is_empty() { Cow::Borrowed(NO_REASON) } else { shown(words) }
}

/// Keeps `raw` for the Log, once however often it is drawn.
pub fn keep(raw: &str) {
    RAW.with_borrow_mut(|kept| {
        if kept.seen.contains(raw) {
            return;
        }
        if kept.seen.len() >= KEPT {
            kept.seen.clear();
        }
        kept.seen.insert(raw.to_owned());
        kept.new.push(raw.to_owned());
    });
}

/// The raw texts kept since the last call, for the Log.
pub fn taken() -> Vec<String> {
    RAW.with_borrow_mut(|kept| std::mem::take(&mut kept.new))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing of a program's own is left in `words`.
    fn is_plain(words: &str) -> bool {
        !words.contains("os error") && !words.contains("Os {") && !words.contains("kind: ") && !names_a_method(words)
    }

    #[test]
    fn a_systems_error_is_said_in_plain_words() {
        for (raw, words) in [
            ("session.takeover_info: Resource temporarily unavailable (os error 35)", "There was no answer in time"),
            ("Broken pipe (os error 32)", "The connection was lost"),
            ("connecting to the game at /tmp/h2.sock: Connection refused (os error 61)", "connecting to the game at /tmp/h2.sock: nothing answered there"),
            ("open maps/a.map: No such file or directory (os error 2)", "open maps/a.map: it is not there"),
            ("open maps/a.map: The system cannot find the file specified. (os error 2)", "open maps/a.map: it is not there"),
            ("open a.map: Os { code: 2, kind: NotFound, message: \"No such file or directory\" }", "open a.map: it is not there"),
            ("read: Custom { kind: Other, error: \"the disc ended\" }", "read: the disc ended"),
            ("write a.tag: Some new trouble (os error 999)", "write a.tag: Some new trouble"),
            ("a: Broken pipe (os error 32); b: No space left on device (os error 28)", "a: the connection was lost; b: there is no room left on the disk"),
        ] {
            assert_eq!(said(raw), words, "{raw}");
            assert!(is_plain(&from_game(raw)), "{raw}: {}", from_game(raw));
        }
    }

    #[test]
    fn words_a_person_wrote_are_left_alone() {
        taken();
        for words in [
            "The level has no spawn points.",
            "player.damage: takes 2 numbers",
            "Line 3: ai.run is not known",
            "superbounce.hud.yaml: line 4 has no name",
            "Two lines\nof prose.\n",
            "",
        ] {
            assert_eq!(shown(words), words);
            assert_eq!(said(words), words);
        }
        assert!(taken().is_empty(), "nothing to log");
    }

    #[test]
    fn an_error_is_never_drawn_without_words() {
        for blank in ["", "  ", "\n", "\t\n ", "sim.give: ", "session.status: \n"] {
            assert_eq!(error(blank), NO_REASON, "{blank:?}");
        }
        assert_eq!(shown("sim.give: "), NO_REASON, "the call alone says nothing");
        assert_eq!(error("The player is dead"), "The player is dead");
    }

    #[test]
    fn a_reason_of_the_games_names_no_call() {
        assert_eq!(from_game("editor.marks: mark 2: out of view."), "Mark 2: out of view");
        assert_eq!(from_game("pogo.launch: no map"), "No map");
        assert_eq!(from_game("the game does not offer session.claim"), "The engine couldn't do part of that");
        assert_eq!(from_game("refused (code -32000)"), "The engine couldn't do part of that");
        assert_eq!(from_game("world.query: protocol: expected a value"), "The engine's answer could not be read");
        assert_eq!(from_game("  "), "The engine gave no reason");
    }

    #[test]
    fn a_files_name_is_no_method() {
        for name in ["maps/a.map", "/tmp/game.sock", "superbounce.hud.yaml", "session.json", "e.g. this", "It ended. then"] {
            assert!(!names_a_method(name), "{name}");
        }
        for name in ["edit.map failed", "Moving requires world.object.set.", "(host.memory.gpu)"] {
            assert!(names_a_method(name), "{name}");
        }
    }

    #[test]
    fn the_raw_text_is_kept_for_the_log_once() {
        taken();
        let raw = "map.reload: Broken pipe (os error 32)";
        for _ in 0..3 {
            assert_eq!(shown(raw), "The connection was lost");
            assert_eq!(told(raw), "The connection was lost");
        }
        assert_eq!(taken(), [raw]);
        assert!(taken().is_empty());
        assert_eq!(shown(raw), "The connection was lost");
        assert!(taken().is_empty(), "drawn again, it is in the Log already");
    }
}
