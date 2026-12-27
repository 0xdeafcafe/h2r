//! The one line each use of a tool is in the panel. The programs name their
//! tools their own way; `codex.rs` gives its items the names Claude has for
//! the same thing, so one table does for both.

use serde_json::Value;

use super::MCP;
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
}
