//! `h2 complete -- WORD...`. The last word is the prefix at the cursor
//! (empty immediately after a space). Shells pass real argv, so spaces,
//! backslashes and quotes in a tag name never need a second shell parser.
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use cli_help::Help;
use tags::repo::TagRepo;

mod table;
use table::Table;

const FORMS: &[&str] = include!(concat!(env!("OUT_DIR"), "/completion_forms.rs"));

static HELP: Help = Help {
    name: "h2 complete",
    usage: &["h2 complete [--tag-index FILE] [--repo DIR] -- WORD..."],
    summary: "Print the shell completions for a partly typed h2 command, one per line.",
    commands: &[],
    options: &[
        ("--tag-index <FILE>", "the tag list Studio publishes (default: scan the tag folder)"),
        ("--repo <DIR>", "the tag folder to complete tag names from (default: Studio's)"),
        ("--", "everything after is the command line, WORD... as typed"),
    ],
    sections: &[],
    examples: &["h2 complete -- pl", "h2 complete -- tags build \"\""],
    see: &[],
};

fn candidates(words: &[String], tags: impl FnOnce() -> Vec<(String, String)>) -> BTreeSet<String> {
    let table = Table::from_forms(FORMS);
    let request = table.lookup(words);
    let mut matches = request.words;
    if request.tags {
        let prefix = request.prefix.to_ascii_lowercase().replace('/', "\\");
        for (group, path) in tags() {
            // Shell adapters use newline as a record separator.
            if path.contains(char::is_control) || path.is_empty() {
                continue;
            }
            let mut candidate = if prefix.contains(':') || request.qualified_tags {
                format!("{group}:{path}")
            } else {
                path
            };
            if candidate
                .to_ascii_lowercase()
                .replace('/', "\\")
                .starts_with(&prefix)
            {
                if request.prefix.contains('/') {
                    candidate = candidate.replace('\\', "/");
                }
                matches.insert(candidate);
            }
        }
    }
    matches
}

fn tag_paths(
    index: Option<&Path>,
    repo_root: Option<&Path>,
    words: &[String],
) -> Vec<(String, String)> {
    // Studio publishes the root and its open document in the same atomic
    // snapshot, including while a shell stays open across workspace changes.
    type Snapshot = (PathBuf, Vec<(String, String)>);
    let snapshot = index
        .and_then(|path| fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice::<Snapshot>(&bytes).ok());
    let (studio_root, mut names) =
        snapshot.unwrap_or_else(|| (content::store::default_data_root().join("tags"), Vec::new()));
    let repo_root = repo_root.unwrap_or(&studio_root);
    // The caller may be looking in a different repository from Studio's
    // default, for example "h2 tags build OTHER_TREE <scenario>".
    let override_dir = words
        .windows(2)
        .find(|p| p[0] == "--repo")
        .map(|p| &p[1])
        .or_else(|| {
            (words.first().is_some_and(|s| s == "tags")
                && words.get(1).is_some_and(|s| s == "build"))
            .then(|| words.get(2))
            .flatten()
            .filter(|s| !s.starts_with('-'))
        });
    let repo_root = override_dir.map_or(repo_root, Path::new);
    if let Ok(repo) = TagRepo::open(repo_root) {
        // A map argument can be a loose .map path or its stem. Use its
        // manifest when present to avoid listing tags from unrelated levels.
        let from_map = words
            .iter()
            .skip(1)
            .take(words.len().saturating_sub(2))
            .filter_map(|w| Path::new(w).file_stem()?.to_str())
            .filter(|stem| !stem.contains(['\\', '/']) && !stem.starts_with('.'))
            .find_map(|map| repo.manifest(map).ok());
        let keys = match from_map {
            Some(manifest) => manifest.tags.into_iter().map(|(key, _)| key).collect(),
            None => repo.scan().unwrap_or_default(),
        };
        names.extend(
            keys.into_iter()
                .map(|key| (tags::defs::fourcc_text(key.group), key.path)),
        );
    }
    names
}

pub(super) fn run(args: &[String]) -> Result<()> {
    let mut args = args.iter();
    let mut index = None;
    let mut repo = None;
    loop {
        match args.next().map(String::as_str) {
            Some("--tag-index") => {
                index = Some(PathBuf::from(
                    args.next().context("--tag-index needs a file")?,
                ))
            }
            Some("--repo") => {
                repo = Some(PathBuf::from(
                    args.next().context("--repo needs a directory")?,
                ))
            }
            Some("--") => break,
            Some("--help" | "-h") => HELP.exit(),
            Some(other) => return Err(HELP.unknown(other)),
            None => return Err(HELP.error("expected `--` before the words to complete")),
        }
    }
    let words = args.as_slice();
    for candidate in candidates(words, || {
        tag_paths(index.as_deref(), repo.as_deref(), words)
    }) {
        println!("{candidate}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }

    use super::*;
    fn query(line: &str) -> BTreeSet<String> {
        let words = line.split(' ').map(str::to_owned).collect::<Vec<_>>();
        candidates(&words, || {
            vec![("bitm".into(), r"demo\tag with space".into())]
        })
    }

    #[test]
    fn completion_follows_desktop_forwarded_and_nested_command_tables() {
        for tool in crate::tools::TOOLS {
            assert!(query("").contains(*tool), "{tool}");
        }
        for (line, expected) in [
            ("", "live"),
            ("live account re", "recover"),
            ("h1 sto", "store"),
            ("tags project ", "show"),
            ("tags extract --v", "--verify"),
            ("lab run --bra", "--branch"),
            ("lab host unp", "unpair"),
            ("rules editors ", "install"),
            ("build --ti", "--tier"),
            ("build --back", "--background"),
            ("serve --no-bi", "--no-bink"),
            ("tags project list --re", "--repo"),
            ("agent edit ", "set"),
            ("studio shell.f", "shell.focus"),
            ("settings ", "get"),
        ] {
            assert!(query(line).contains(expected), "{line:?} -> {expected}");
        }
        assert!(!query("tags extract --").contains("--tier"));
    }

    #[test]
    fn tag_positions_use_shell_words_and_keep_spaces() {
        assert!(query("bitmap map demo").contains(r"demo\tag with space"));
        assert!(query("tags import file --tag demo/").contains("demo/tag with space"));
        assert!(query("tags edits set file bitm:dem").contains(r"bitm:demo\tag with space"));
        assert!(query("tags extract --out demo").is_empty());
    }
}
