//! Each use of a tool in plain words: what is asked for, what it does, what
//! it did and what came of it. The programs name their
//! tools their own way; `codex.rs` gives its items the names Claude has for
//! the same thing, so one table does for both.

use serde_json::Value;

use super::MCP;
use super::conversation::Went;
use super::wire::clip;

/// The longest a line's own words are.
const MAX: usize = 90;

/// Studio's tool `tool` is, without the server's name before it.
pub(crate) fn studios(tool: &str) -> Option<&str> {
    tool.strip_prefix("mcp__")?.strip_prefix(MCP)?.strip_prefix("__")
}

/// The first of `keys` that `with` has words under.
fn word<'a>(with: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| with[*k].as_str()).map(str::trim).filter(|s| !s.is_empty())
}

/// The end of a path.
fn file(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// What `tool` does with `with`, in one plain line.
pub(crate) fn line(tool: &str, with: &Value) -> String {
    let of = |with: &Value, verb: &str, keys: &[&str], none: &str| match word(with, keys) {
        Some(w) => format!("{verb} {}", clip(w.lines().next().unwrap_or(w), MAX)),
        None => none.to_owned(),
    };
    if let Some(own) = studios(tool) {
        return match own {
            "context" => "Look at what is open".to_owned(),
            "find" => of(with, "Look for", &["query"], "Look through the game"),
            "read" => of(with, "Read", &["id", "path"], "Read what is open"),
            "change" => word(with, &["label"]).map(str::to_owned).unwrap_or_else(|| {
                let first = &with["edits"][0];
                of(first, "Change", &["id"], "Make a change")
            }),
            "picture" => of(with, "Draw a picture of", &["of"], "Draw a picture"),
            "check" => of(with, "Check", &["what", "id"], "Check what is open"),
            "simulate" => of(with, "Try out", &["what"], "Try it out"),
            "history" => "Go through the changes".to_owned(),
            "help" => of(with, "Look up", &["query", "method", "page"], "Look up how"),
            "call" => of(with, "Use", &["method"], "Use a tool of the editor"),
            other => format!("Use {}", other.replace('_', " ")),
        };
    }
    match tool {
        "Bash" => word(with, &["description"])
            .map(|d| clip(d, MAX))
            .unwrap_or_else(|| of(with, "Run", &["command"], "Run a command")),
        "Read" | "NotebookRead" => word(with, &["file_path", "path"]).map_or_else(|| "Read a file".to_owned(), |p| format!("Read {}", file(p))),
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => match (word(with, &["file_path", "notebook_path"]), with["files"].as_u64()) {
            (Some(p), Some(n)) if n > 1 => format!("Change {} and {} more", file(p), n - 1),
            (Some(p), _) => format!("Change {}", file(p)),
            (None, _) => "Change a file".to_owned(),
        },
        "Glob" | "Grep" | "LS" => of(with, "Search the files for", &["pattern", "path"], "Search the files"),
        "WebSearch" => of(with, "Search the web for", &["query"], "Search the web"),
        "WebFetch" => of(with, "Open", &["url"], "Open a page"),
        "Task" | "Agent" => of(with, "Hand on", &["description"], "Hand on a part of it"),
        "Skill" => of(with, "Use the skill", &["skill", "command", "name"], "Use a skill"),
        "TodoWrite" | "TaskCreate" | "TaskUpdate" => "Keep its list of steps".to_owned(),
        "ToolSearch" => "Look for a tool".to_owned(),
        "AskUserQuestion" => "Ask you".to_owned(),
        other => match other.strip_prefix("mcp__").and_then(|t| t.split_once("__")) {
            Some((server, tool)) => format!("Use {} of {server}", tool.replace('_', " ")),
            None => format!("Use {other}"),
        },
    }
}


/// What a step was, for the one sentence that stands for several of them
/// (`steps.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// It read, measured or checked something.
    Looked,
    Searched,
    /// An edit or a run that was tried and left nothing behind.
    Tried,
    /// [`Self::Tried`], of where a thing stands.
    TriedPlace,
    Moved,
    Changed,
    Pictured,
    Ran,
    Handed,
    /// It ran a method of ick's that may change something, or changed a file:
    /// the panel shows either by itself.
    Did,
    Wrote,
    /// It asked the owner.
    Asked,
    /// It got itself ready: a list of steps, a skill, a tool.
    Ready,
    Other,
}

/// A step in plain words, never with the name of a tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Told {
    pub kind: Kind,
    /// "Looking at Red base".
    pub now: String,
    /// "Looked at Red base".
    pub done: String,
}

/// The verbs a label may begin with: as it is told to do it, while it is
/// done, and once it was.
const VERBS: [[&str; 3]; 52] = [
    ["add", "adding", "added"], ["build", "building", "built"], ["change", "changing", "changed"], ["check", "checking", "checked"],
    ["clean", "cleaning", "cleaned"], ["clear", "clearing", "cleared"], ["copy", "copying", "copied"], ["count", "counting", "counted"],
    ["darken", "darkening", "darkened"], ["delete", "deleting", "deleted"], ["duplicate", "duplicating", "duplicated"], ["find", "finding", "found"],
    ["fix", "fixing", "fixed"], ["get", "getting", "got"], ["give", "giving", "gave"], ["keep", "keeping", "kept"],
    ["let", "letting", "let"], ["lift", "lifting", "lifted"], ["light", "lighting", "lit"], ["list", "listing", "listed"],
    ["look", "looking", "looked"], ["lower", "lowering", "lowered"], ["make", "making", "made"], ["measure", "measuring", "measured"],
    ["move", "moving", "moved"], ["open", "opening", "opened"], ["paint", "painting", "painted"], ["place", "placing", "placed"],
    ["print", "printing", "printed"], ["put", "putting", "put"], ["raise", "raising", "raised"], ["read", "reading", "read"],
    ["remove", "removing", "removed"], ["rename", "renaming", "renamed"], ["replace", "replacing", "replaced"], ["run", "running", "ran"],
    ["scale", "scaling", "scaled"], ["search", "searching", "searched"], ["set", "setting", "set"], ["show", "showing", "showed"],
    ["shrink", "shrinking", "shrank"], ["slow", "slowing", "slowed"], ["speed", "speeding", "sped"], ["start", "starting", "started"],
    ["swap", "swapping", "swapped"], ["take", "taking", "took"], ["test", "testing", "tested"], ["tilt", "tilting", "tilted"],
    ["try", "trying", "tried"], ["turn", "turning", "turned"], ["use", "using", "used"], ["write", "writing", "wrote"],
];

/// `words` with its first letter large.
pub(crate) fn capital(words: &str) -> String {
    let mut all = words.chars();
    all.next().map_or_else(String::new, |c| c.to_uppercase().chain(all).collect())
}

/// `label`, which tells what to do ("make the Warthog heavier"), while it is
/// done and once it was. A label that begins with no verb is what `other`
/// was done to.
fn told_as(label: &str, other: [&str; 2]) -> [String; 2] {
    let label = clip(label.lines().next().unwrap_or(label).trim().trim_end_matches('.'), MAX);
    let (first, rest) = label.split_at(label.find(|c: char| !c.is_alphabetic()).unwrap_or(label.len()));
    match VERBS.iter().find(|v| v[0].eq_ignore_ascii_case(first)) {
        Some([_, now, done]) => [now, done].map(|verb| format!("{}{rest}", capital(verb))),
        None => other.map(|verb| format!("{verb} {label}")),
    }
}

/// A thing as it is read: the end of a tag's path, a kind of placement for
/// one of many, and other words as they are. None for what is not words.
fn thing(raw: &str) -> Option<String> {
    let raw = raw.lines().next().unwrap_or(raw).trim();
    let end = match raw.contains(['\\', ':']) {
        true => raw.rsplit(['\\', '/', ':']).next().unwrap_or(raw),
        false => raw,
    };
    let end = match end.split_once('[') {
        Some((block, number)) if number.ends_with(']') => format!("one of the {}s", block.trim_end_matches('s')),
        _ => end.to_owned(),
    };
    let end = if end.contains(' ') { end } else { end.replace('_', " ") };
    let odd = |c: char| "{}[]<>\"=;".contains(c);
    (!end.trim().is_empty() && !end.contains(odd) && !end.starts_with("0x")).then(|| clip(end.trim(), MAX))
}

/// The first of `keys` with words that can be read, else `none`, after a
/// verb: [while it is done, once it was].
fn both(with: &Value, keys: &[&str], [now, done]: [&str; 2], none: [&str; 2]) -> [String; 2] {
    match word(with, keys).and_then(thing) {
        Some(of) => [format!("{now} {of}"), format!("{done} {of}")],
        None => none.map(str::to_owned),
    }
}

/// The last word of a method that only reads.
const READS: [&str; 15] =
    ["read", "get", "list", "state", "find", "search", "info", "describe", "status", "check", "look", "uses", "survey", "sample", "log"];
/// And of one that measures.
const MEASURES: [&str; 6] = ["trace", "measure", "distance", "bounds", "size", "pick"];

/// `call` with the method `method`: what it does by its last word.
fn method(method: &str, with: &Value) -> (Kind, [String; 2]) {
    let last = method.rsplit(['.', '_']).next().unwrap_or(method);
    // The person's words for it, where the program gave some.
    let of = |verbs: [&str; 2], none: [&str; 2]| both(with, &["label"], verbs, none);
    match last {
        l if MEASURES.contains(&l) => (Kind::Looked, of(["Measuring", "Measured"], ["Measuring the level", "Measured the level"])),
        l if READS.contains(&l) => (Kind::Looked, of(["Looking at", "Looked at"], ["Looking something up in ick", "Looked something up in ick"])),
        "render" | "capture" => (Kind::Pictured, of(["Taking a picture of", "Took a picture of"], ["Taking pictures", "Took a picture"])),
        _ => (Kind::Did, of(["Working on", "Worked on"], ["Using a tool of the editor", "Used a tool of the editor"])),
    }
}

/// What a use of `tool` with `with` is, in plain words. The exact request is
/// shown apart, once somebody asks for it.
pub(crate) fn told(tool: &str, with: &Value) -> Told {
    let (kind, [now, done]) = match studios(tool) {
        Some(own) => ours(own, with),
        None => others(tool, with),
    };
    Told { kind, now, done }
}

fn ours(own: &str, with: &Value) -> (Kind, [String; 2]) {
    match own {
        "context" => (Kind::Looked, ["Looking at what is open".to_owned(), "Looked at what is open".to_owned()]),
        "find" => (Kind::Searched, both(with, &["query"], ["Looking for", "Looked for"], ["Looking through the game", "Looked through the game"])),
        "read" => (Kind::Looked, both(with, &["id", "path"], ["Looking at", "Looked at"], ["Looking at what is open", "Looked at what is open"])),
        "change" => {
            let dry = with["dry_run"] == true;
            let edits = with["edits"].as_array().map(Vec::as_slice).unwrap_or_default();
            let verbs = if dry { ["Trying", "Tried"] } else { ["Changing", "Changed"] };
            let words = match word(with, &["label"]) {
                Some(label) => told_as(label, verbs),
                None => both(edits.first().unwrap_or(&Value::Null), &["id"], verbs, if dry { ["Trying a change", "Tried a change"] } else { ["Making a change", "Made a change"] }),
            };
            let kind = match dry {
                true if edits.iter().any(|e| e["position"].is_array()) => Kind::TriedPlace,
                true => Kind::Tried,
                false if words[1].starts_with("Moved") => Kind::Moved,
                false => Kind::Changed,
            };
            (kind, words)
        }
        "picture" => {
            let of = word(with, &["of"]).map(|of| match of {
                "window" | "level" | "menu" => format!("the {of}"),
                "hud" => "the HUD".to_owned(),
                other => thing(other).unwrap_or_else(|| "it".to_owned()),
            });
            let words = match of {
                Some(of) => [format!("Taking a picture of {of}"), format!("Took a picture of {of}")],
                None => ["Taking pictures".to_owned(), "Took a picture".to_owned()],
            };
            (Kind::Pictured, words)
        }
        "check" => {
            let words = match (word(with, &["what"]).filter(|what| *what != "all"), word(with, &["id"])) {
                (None, None) => ["Checking everything".to_owned(), "Checked everything".to_owned()],
                (Some("ui"), _) => ["Checking the menus".to_owned(), "Checked the menus".to_owned()],
                (Some("hud"), _) => ["Checking the HUD".to_owned(), "Checked the HUD".to_owned()],
                (Some(kind), _) if !kind.contains(' ') => [format!("Checking the {kind}"), format!("Checked the {kind}")],
                _ => both(with, &["what", "id"], ["Checking", "Checked"], ["Checking what is open", "Checked what is open"]),
            };
            (Kind::Looked, words)
        }
        "simulate" => {
            let words = match word(with, &["what"]) {
                Some("bots") => ["Letting bots play it", "Let bots play it"],
                Some("rules") => ["Running the script's tests", "Ran the script's tests"],
                Some("level") => ["Playing the level", "Played the level"],
                _ => ["Trying it out", "Tried it out"],
            };
            (Kind::Tried, words.map(str::to_owned))
        }
        "history" => (Kind::Looked, ["Going through the changes".to_owned(), "Went through the changes".to_owned()]),
        "help" => (Kind::Searched, both(with, &["query"], ["Looking up", "Looked up"], ["Looking up how", "Looked up how"])),
        "call" => method(word(with, &["method"]).unwrap_or_default(), with),
        _ => (Kind::Other, ["Using a tool of the editor".to_owned(), "Used a tool of the editor".to_owned()]),
    }
}

fn others(tool: &str, with: &Value) -> (Kind, [String; 2]) {
    let plain = |kind, words: [&str; 2]| (kind, words.map(str::to_owned));
    // A file goes by its name alone.
    let named = |verbs: [&str; 2], none: [&str; 2]| match word(with, &["file_path", "notebook_path", "path"]) {
        Some(path) => verbs.map(|verb| format!("{verb} {}", clip(file(path), MAX))),
        None => none.map(str::to_owned),
    };
    match tool {
        "Bash" => match word(with, &["description"]) {
            Some(d) => (Kind::Ran, told_as(d, ["Running:", "Ran:"])),
            None => plain(Kind::Ran, ["Running a command", "Ran a command"]),
        },
        "Read" | "NotebookRead" => (Kind::Looked, named(["Reading", "Read"], ["Reading a file", "Read a file"])),
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => (Kind::Wrote, match with["files"].as_u64() {
            Some(n) if n > 1 => [format!("Changing {n} files"), format!("Changed {n} files")],
            _ => named(["Changing", "Changed"], ["Changing a file", "Changed a file"]),
        }),
        "Glob" | "Grep" | "LS" => plain(Kind::Searched, ["Searching the files", "Searched the files"]),
        "WebSearch" => (Kind::Searched, both(with, &["query"], ["Searching the web for", "Searched the web for"], ["Searching the web", "Searched the web"])),
        "WebFetch" => plain(Kind::Looked, ["Reading a page of the web", "Read a page of the web"]),
        "Task" | "Agent" => (Kind::Handed, both(with, &["description"], ["Handing on:", "Handed on:"], ["Handing on a part of it", "Handed on a part of it"])),
        "Skill" => plain(Kind::Ready, ["Reading up on how it is done", "Read up on how it is done"]),
        "TodoWrite" | "TaskCreate" | "TaskUpdate" => plain(Kind::Ready, ["Keeping its list of steps", "Kept its list of steps"]),
        "ToolSearch" => plain(Kind::Ready, ["Looking for a tool", "Looked for a tool"]),
        "AskUserQuestion" => plain(Kind::Asked, ["Asking you", "Asked you"]),
        _ => plain(Kind::Other, ["Using a tool you added", "Used a tool you added"]),
    }
}

/// `told` once it took `n` pictures.
pub(crate) fn took(told: &Told, n: usize) -> String {
    match told.done.strip_prefix("Took a picture") {
        Some(of) if n > 1 => format!("Took {n} pictures{of}"),
        _ => told.done.clone(),
    }
}

/// The longest a result beside a step is, in letters.
const CAME: usize = 28;

/// What came of a step in a word or two, read from ick's own words and the
/// counts in them, and whether that is all its answer said. Nothing where
/// the answer has no such word: it is never made up.
pub(crate) fn came(went: Went, text: &str) -> (String, bool) {
    let (says, data) = match text.split_once("<studio-data>") {
        Some((says, rest)) => (says, rest.split("</studio-data>").next().unwrap_or_default()),
        None => (text, ""),
    };
    let first = says.trim().lines().next().unwrap_or_default().trim().trim_end_matches('.');
    let one_line = says.trim().lines().count() <= 1 && data.is_empty();
    let short = (!first.is_empty() && first != "Done" && first.chars().count() <= CAME && !first.contains(['{', '\\', '_', '<', '"'])).then(|| first.to_owned());
    match went {
        Went::Working => return (String::new(), true),
        Went::Badly if text.trim().is_empty() => return ("Did not finish".to_owned(), true),
        Went::Badly => return short.map_or_else(|| ("Did not work".to_owned(), false), |s| (s, one_line)),
        Went::Refused => return ("Not done".to_owned(), text.trim().is_empty()),
        Went::Well => {}
    }
    // "3 placed", "2 of 40 found", "12 squads", "0 errors, 2 warnings and ...".
    let mut words = first.split_whitespace();
    let number = |w: Option<&str>| w.and_then(|w| w.parse::<usize>().ok());
    let many = |n: usize, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    if let Some(n) = number(words.next()) {
        let said = match words.next().map(|w| w.trim_end_matches([',', '.'])) {
            Some("of") => number(words.next()).map(|all| many(all, "thing")),
            Some("placed" | "found") => Some(many(n, "thing")),
            Some("squads") => Some(many(n, "squad")),
            Some("strings") => Some(many(n, "line")),
            Some("errors") => Some(if n == 0 { "Nothing wrong".to_owned() } else { many(n, "error") }),
            _ => None,
        };
        if let Some(said) = said {
            return (said, one_line);
        }
    }
    // A method that measured says how far.
    if let Ok(data) = serde_json::from_str::<Value>(data.trim())
        && let Some(metres) = data["result"]["metres"].as_f64()
    {
        return (format!("{metres:.0} m"), data["result"].as_object().is_some_and(|o| o.len() == 1));
    }
    if data.is_empty() && let Some(short) = short {
        return (short, one_line);
    }
    (String::new(), text.trim().is_empty())
}

/// `with` as it is read once a step is pressed: `method` over its params, a
/// line each where they are plain values, else as JSON.
pub(crate) fn asked(tool: &str, with: &Value) -> String {
    let own = studios(tool);
    let (head, given) = match own {
        Some("call") => (word(with, &["method"]).unwrap_or("call"), &with["params"]),
        Some(own) => (own, with),
        None => (tool, with),
    };
    let flat = |v: &Value| match v {
        Value::Array(all) if all.iter().all(|v| !v.is_array() && !v.is_object()) => Some(all.iter().map(shown).collect::<Vec<_>>().join(", ")),
        Value::Array(_) | Value::Object(_) => None,
        one => Some(shown(one)),
    };
    let body = match given {
        Value::Null => String::new(),
        Value::Object(o) if o.is_empty() => String::new(),
        Value::Object(o) => {
            let wide = o.keys().map(|k| k.chars().count()).max().unwrap_or(0) + 2;
            let lines: Option<Vec<String>> = o.iter().map(|(k, v)| flat(v).map(|v| format!("{k:<wide$}{v}"))).collect();
            lines.map_or_else(|| serde_json::to_string_pretty(given).unwrap_or_default(), |lines| lines.join("\n"))
        }
        other => shown(other),
    };
    if body.is_empty() { head.to_owned() } else { format!("{head}\n{body}") }
}

fn shown(v: &Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_use_is_one_plain_line() {
        for (tool, with, says) in [
            ("mcp__studio__find", json!({"query": "rifle"}), "Look for rifle"),
            ("mcp__studio__change", json!({"label": "Slow the rifle", "edits": [{"id": "a"}]}), "Slow the rifle"),
            ("mcp__studio__change", json!({"edits": [{"id": "a"}]}), "Change a"),
            ("mcp__studio__context", json!({}), "Look at what is open"),
            ("mcp__studio__new_thing", json!({}), "Use new thing"),
            ("Bash", json!({"command": "ls\nrm x"}), "Run ls"),
            ("Bash", json!({"command": "ls", "description": "List the files"}), "List the files"),
            ("Edit", json!({"file_path": "/a/b.txt", "files": 3}), "Change b.txt and 2 more"),
            ("mcp__notes__add_note", json!({}), "Use add note of notes"),
            ("Later", json!(null), "Use Later"),
        ] {
            assert_eq!(line(tool, &with), says);
        }
        assert_eq!(studios("mcp__studio__find"), Some("find"));
        assert_eq!(studios("mcp__studious__find"), None);
    }

    #[test]
    fn a_step_is_told_while_it_is_done_and_once_it_was() {
        for (tool, with, now, done) in [
            ("mcp__studio__read", json!({"id": "vehi:objects\\vehicles\\warthog\\warthog"}), "Looking at warthog", "Looked at warthog"),
            ("mcp__studio__read", json!({"id": "vehicles[3]"}), "Looking at one of the vehicles", "Looked at one of the vehicles"),
            ("mcp__studio__find", json!({"query": "red flag"}), "Looking for red flag", "Looked for red flag"),
            ("mcp__studio__change", json!({"label": "make the Warthog heavier"}), "Making the Warthog heavier", "Made the Warthog heavier"),
            ("mcp__studio__change", json!({"label": "Heavier Warthog", "dry_run": true}), "Trying Heavier Warthog", "Tried Heavier Warthog"),
            ("mcp__studio__check", json!({}), "Checking everything", "Checked everything"),
            ("mcp__studio__check", json!({"what": "sounds"}), "Checking the sounds", "Checked the sounds"),
            ("mcp__studio__picture", json!({"of": "level"}), "Taking a picture of the level", "Took a picture of the level"),
            ("Bash", json!({"command": "ls", "description": "List the files"}), "Listing the files", "Listed the files"),
            ("Bash", json!({"command": "ls -la"}), "Running a command", "Ran a command"),
            ("Edit", json!({"file_path": "/a/b.txt"}), "Changing b.txt", "Changed b.txt"),
            ("mcp__notes__add_note", json!({}), "Using a tool you added", "Used a tool you added"),
        ] {
            let said = told(tool, &with);
            assert_eq!((said.now.as_str(), said.done.as_str()), (now, done));
        }
        let two = told("mcp__studio__picture", &json!({}));
        assert_eq!([took(&two, 0), took(&two, 2)], ["Took a picture", "Took 2 pictures"]);
        assert_eq!(took(&told("mcp__studio__picture", &json!({"of": "level"})), 3), "Took 3 pictures of the level");
    }

    #[test]
    fn what_came_is_read_and_never_made_up() {
        for (went, text, says, whole) in [
            (Went::Well, "3 placed.", "3 things", true),
            (Went::Well, "2 of 40 found.\n<studio-data>\n[]\n</studio-data>", "40 things", false),
            (Went::Well, "0 errors, 0 warnings and 0 notes.", "Nothing wrong", true),
            (Went::Well, "Done.\n<studio-data>\n{\"result\":{\"metres\":41.2}}\n</studio-data>", "41 m", true),
            (Went::Well, "Done.\n<studio-data>\n{\"result\":{\"ok\":true}}\n</studio-data>", "", false),
            (Went::Well, "", "", true),
            (Went::Badly, "", "Did not finish", true),
            (Went::Badly, "No such tag objects\\a\\b", "Did not work", false),
            (Went::Refused, "It is the owner's", "Not done", false),
        ] {
            assert_eq!(came(went, text), (says.to_owned(), whole), "{text}");
        }
    }

    #[test]
    fn the_exact_request_is_read_line_by_line() {
        let trace = json!({"method": "world.trace", "params": {"from": [12.4, -86.0, 1.1], "to": [40.2, -74.8, 1.6]}});
        assert_eq!(asked("mcp__studio__call", &trace), "world.trace\nfrom  12.4, -86.0, 1.1\nto    40.2, -74.8, 1.6");
        assert_eq!(asked("mcp__studio__context", &json!({})), "context");
        assert!(asked("Bash", &json!({"deep": {"a": 1}})).starts_with("Bash\n{"));
    }
}
