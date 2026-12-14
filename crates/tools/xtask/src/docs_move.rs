//! `cargo xtask docs-move`: move docs pages to the crate-mirror layout and
//! repoint every citation.
//!
//! ```text
//! cargo xtask docs-move --only graphics/            # dry run (the default)
//! cargo xtask docs-move --pages lane-m1.txt         # dry run over a page list
//! cargo xtask docs-move --pages lane-m1.txt --apply # do it
//! cargo xtask docs-move --all --apply               # every move row
//! ```
//!
//! The layout is docs/<group>/<crate>/<page>.md, with free topic folders below
//! a crate folder (docs/meta/docs-style.md, "Where a page lives"). The map is
//! scripts/docs-pathmap.tsv: `old<TAB>new<TAB>kind`, paths from the repo root.
//!
//! | kind | what it does |
//! |---|---|
//! | move | `git mv` now |
//! | merge | a page folded into another; waits for its own lane, skipped here |
//! | repoint | a deleted page; its citations go to `new`, or are dropped when `new` is `-` (only with --repoint, and refused while a `-` row is still cited) |
//!
//! Select rows with --only PREFIX (an old path prefix, with or without
//! `docs/`; repeatable), --pages FILE (any text: every `*.md` token is an old
//! path, so a lane's list from the plan works as it is) or --all. Nothing is
//! selected by default.
//!
//! Steps (1 to 4 and 6 are all that is needed; 3 and 4 are idempotent, so
//! rerun them after a rebase):
//!
//! 1. check: old exists, new is free, no two rows share a new path, the new
//!    folder passes docs-check's `tree` rule, no new path is also an old one.
//! 2. move: `git mv old new`.
//! 3. links: every relative link and image in every tracked .md page (docs,
//!    crate READMEs, root pages): resolve it from the page's old folder, map
//!    the target, write it relative to the page's new folder, keep #anchors.
//! 4. paths: every `docs/....md` mention in tracked files under crates,
//!    platform, scripts, web, editors, content, deploy, .github, .claude, docs
//!    and the root pages; `§ n` and "Heading" suffixes stay.
//! 5. index: docs/README.md links are repointed in place by step 3;
//!    regrouping its sections is a hand edit in the last lane.
//! 6. verify: docs-check before and after; links, index, code and tree must be
//!    clean afterwards, and paths and code-sections may not grow.
//!
//! Dry run prints the summary of 1 to 4 and changes nothing.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

use anyhow::{Result, bail};
use regex::{Captures, Regex};

use crate::docs_check::{self, SELF_SOURCES, posix_dirname, posix_join, posix_normpath, posix_relpath};

const USAGE: &str = "\
cargo xtask docs-move [--apply] [--repoint] (--only PREFIX | --pages FILE | --all)...

  --apply       do it (the default is a dry run)
  --only PREFIX rows whose old path starts with PREFIX (repeatable)
  --pages FILE  rows for every *.md token in FILE
  --all         every move row
  --repoint     also repoint citations of deleted pages
";

const PATHMAP: &str = "scripts/docs-pathmap.tsv";
const SCAN_DIRS: &[&str] = &["crates", "platform", "scripts", "web", "editors", "content", "deploy", ".github", ".claude", "docs"];
const SCAN_ROOT: &[&str] = &["AGENTS.md", "README.md", "CONTRIBUTING.md", "HANDOVER.md", "justfile", "CLAUDE.md"];

static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"!?\[[^\]]*\]\(([^)\s]+)(?:\s+"[^"]*")?\)"#).unwrap());
static REFDEF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\s{0,3}\[[^\]]+\]:\s*)(\S+)").unwrap());
static SCHEME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^[a-z][a-z0-9+.-]*:").unwrap());
static FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(```|~~~)").unwrap());
static MD_TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9_./\-]+\.md").unwrap());

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub old: String,
    pub new: String,
    pub kind: String,
}

#[derive(Debug, Default)]
struct Opts {
    apply: bool,
    only: Vec<String>,
    pages: Option<String>,
    all: bool,
    repoint: bool,
}

fn parse(args: &[String]) -> std::result::Result<Opts, String> {
    let mut o = Opts::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_owned())),
            _ => (a.as_str(), None),
        };
        let mut value = |name: &str| inline.clone().or_else(|| it.next().cloned()).ok_or_else(|| format!("argument {name}: expected one argument"));
        match flag {
            "--apply" => o.apply = true,
            "--all" => o.all = true,
            "--repoint" => o.repoint = true,
            "--only" => o.only.push(value("--only")?),
            "--pages" => o.pages = Some(value("--pages")?),
            other => return Err(format!("unrecognized arguments: {other}")),
        }
    }
    if o.only.is_empty() && o.pages.is_none() && !o.all {
        return Err("select rows with --only, --pages or --all".to_owned());
    }
    Ok(o)
}

/// The rows of the path map text.
pub fn parse_map(text: &str) -> Result<Vec<Row>> {
    let mut rows = Vec::new();
    for line in text.split('\n') {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
        let [old, new, kind] = parts[..] else { bail!("{PATHMAP}: not `old<TAB>new<TAB>kind`: {line}") };
        rows.push(Row { old: old.to_owned(), new: new.to_owned(), kind: kind.to_owned() });
    }
    Ok(rows)
}

fn choose(chosen: &mut Vec<Row>, row: &Row) {
    match chosen.iter().position(|r| r.old == row.old) {
        Some(i) => chosen[i] = row.clone(),
        None => chosen.push(row.clone()),
    }
}

/// The rows this run applies, the rows it skips by kind, and the problems
/// with the selection.
fn select(rows: &[Row], o: &Opts, pages_text: Option<&str>) -> (Vec<Row>, Vec<Row>, Vec<String>) {
    let mut problems = Vec::new();
    let mut by_old: HashMap<&str, &Row> = HashMap::new();
    for r in rows {
        by_old.insert(&r.old, r);
    }
    let mut chosen: Vec<Row> = Vec::new();
    if o.all {
        for r in rows {
            choose(&mut chosen, r);
        }
    }
    for prefix in &o.only {
        let p = if prefix.starts_with("docs/") { prefix.clone() } else { format!("docs/{prefix}") };
        let dir = format!("{}/", p.trim_end_matches('/'));
        let hit: Vec<&Row> = rows.iter().filter(|r| r.old == p || r.old.starts_with(&dir)).collect();
        if hit.is_empty() {
            problems.push(format!("--only {prefix}: no pathmap row"));
        }
        for r in hit {
            choose(&mut chosen, r);
        }
    }
    if let Some(text) = pages_text {
        for tok in MD_TOKEN.find_iter(text) {
            let tok = tok.as_str();
            let p = if tok.starts_with("docs/") { tok.to_owned() } else { format!("docs/{tok}") };
            match by_old.get(p.as_str()) {
                Some(r) => choose(&mut chosen, r),
                None => problems.push(format!("{p}: in the page list but not in {}", PATHMAP.rsplit('/').next().unwrap_or(PATHMAP))),
            }
        }
    }
    let allowed = |k: &str| k == "move" || (o.repoint && k == "repoint");
    let skipped = chosen.iter().filter(|r| !allowed(&r.kind)).cloned().collect();
    let selected = chosen.into_iter().filter(|r| allowed(&r.kind)).collect();
    (selected, skipped, problems)
}

/// Splits at the first `sep`: `(before, sep or "", after)`.
fn partition<'a>(s: &'a str, sep: &'static str) -> (&'a str, &'static str, &'a str) {
    match s.split_once(sep) {
        Some((a, b)) => (a, sep, b),
        None => (s, "", ""),
    }
}

fn fix_target(target: &str, old_dir: &str, new_dir: &str, mp: &HashMap<String, String>, count: &mut usize) -> String {
    if target.is_empty() || target.starts_with('#') || target.starts_with('/') || SCHEME.is_match(target) || target.contains('%') {
        return target.to_owned();
    }
    let (path, sep, rest) = partition(target, "#");
    let (path, qsep, query) = partition(path, "?");
    if path.is_empty() {
        return target.to_owned();
    }
    let t0 = posix_normpath(&posix_join(old_dir, path));
    if t0.starts_with("..") {
        return target.to_owned();
    }
    let t1 = mp.get(&t0).cloned().unwrap_or_else(|| t0.clone());
    if t1 == t0 && old_dir == new_dir {
        return target.to_owned();
    }
    let mut link = posix_relpath(&t1, new_dir);
    if path.ends_with('/') && !link.ends_with('/') {
        link.push('/');
    }
    *count += 1;
    format!("{link}{qsep}{query}{sep}{rest}")
}

/// Step 3 on one page. Returns the new text and how many links changed.
pub fn rewrite_links(text: &str, old_page: &str, new_page: &str, mp: &HashMap<String, String>) -> (String, usize) {
    let (old_dir, new_dir) = (posix_dirname(old_page), posix_dirname(new_page));
    let mut count = 0usize;
    let mut out: Vec<String> = Vec::new();
    let mut fenced = false;
    for line in text.split('\n') {
        if FENCE.is_match(line) {
            fenced = !fenced;
            out.push(line.to_owned());
            continue;
        }
        if fenced {
            out.push(line.to_owned());
            continue;
        }
        let mut line = LINK
            .replace_all(line, |c: &Captures| {
                let whole = c.get(0).unwrap();
                let t = c.get(1).unwrap();
                let fixed = fix_target(t.as_str(), &old_dir, &new_dir, mp, &mut count);
                let w = whole.as_str();
                format!("{}{}{}", &w[..t.start() - whole.start()], fixed, &w[t.end() - whole.start()..])
            })
            .into_owned();
        let refdef = REFDEF.captures(&line).map(|m| {
            let g2 = m.get(2).unwrap();
            (m[1].to_owned(), g2.as_str().to_owned(), g2.end())
        });
        if let Some((head, target, end)) = refdef {
            let fixed = fix_target(&target, &old_dir, &new_dir, mp, &mut count);
            line = format!("{head}{fixed}{}", &line[end..]);
        }
        out.push(line);
    }
    (out.join("\n"), count)
}

/// Step 4 on one file: `docs/....md` mentions through the map. A mention is
/// not preceded by a path character and not followed by a letter, digit or
/// underscore.
pub fn rewrite_mentions(text: &str, mp: &HashMap<String, String>) -> (String, usize) {
    let b = text.as_bytes();
    let is_class = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'/' | b'.' | b'-');
    let mut out = String::with_capacity(text.len());
    let (mut n, mut i, mut last) = (0, 0, 0);
    while let Some(off) = text[i..].find("docs/") {
        let s = i + off;
        if s > 0 && is_class(b[s - 1]) {
            i = s + 1;
            continue;
        }
        let mut r = s + 5;
        while r < b.len() && is_class(b[r]) {
            r += 1;
        }
        // The longest end that is `.md` after at least one path character
        // and is not followed by a name character.
        let mut found = None;
        let mut e = r;
        while e >= s + 9 {
            if &b[e - 3..e] == b".md" && (e == b.len() || !(b[e].is_ascii_alphanumeric() || b[e] == b'_')) {
                found = Some(e);
                break;
            }
            e -= 1;
        }
        match found {
            Some(e) => {
                if let Some(new) = mp.get(&text[s..e]) {
                    out.push_str(&text[last..s]);
                    out.push_str(new);
                    last = e;
                    n += 1;
                }
                i = e;
            }
            None => i = s + 1,
        }
    }
    out.push_str(&text[last..]);
    (out, n)
}

/// Step 1. Returns the problems.
fn check_rows(root: &Path, selected: &[Row], all: &[Row], tracked: &BTreeSet<String>) -> Vec<String> {
    let mut problems = Vec::new();
    let olds: BTreeSet<&str> = all.iter().map(|r| r.old.as_str()).collect();
    let mut seen: HashMap<&str, &str> = HashMap::new();
    for r in selected {
        if r.kind == "repoint" {
            continue;
        }
        let done = !tracked.contains(&r.old) && tracked.contains(&r.new);
        if !tracked.contains(&r.old) && !done {
            problems.push(format!("{}: does not exist", r.old));
        }
        if tracked.contains(&r.new) && !done {
            problems.push(format!("{} -> {}: target exists", r.old, r.new));
        }
        if let Some(prev) = seen.get(r.new.as_str()) {
            problems.push(format!("{} and {} both go to {}", r.old, prev, r.new));
        }
        seen.insert(&r.new, &r.old);
        if let Some(why) = docs_check::tree_problem(root, &r.new) {
            problems.push(format!("{} -> {}: {why}", r.old, r.new));
        }
        if olds.contains(r.new.as_str()) {
            problems.push(format!("{} -> {}: the target is also an old path in the map", r.old, r.new));
        }
    }
    problems
}

fn git(root: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git").arg("-C").arg(root).args(args).output()?;
    if !out.status.success() {
        bail!("git {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn tracked_text_files(root: &Path) -> Result<Vec<String>> {
    let mut args = vec!["ls-files", "--"];
    args.extend(SCAN_DIRS);
    args.extend(SCAN_ROOT);
    let files = git(root, &args)?;
    Ok(files
        .split('\n')
        .filter(|f| !f.is_empty() && *f != PATHMAP && !SELF_SOURCES.contains(f) && !f.starts_with("docs/images/"))
        .map(str::to_owned)
        .collect())
}

fn read(root: &Path, path: &str) -> Option<String> {
    String::from_utf8(fs::read(root.join(path)).ok()?).ok()
}

/// Runs `docs-move <args>` from the repository `root`; the exit code.
pub fn run(root: &Path, args: &[String]) -> Result<i32> {
    let o = match parse(args) {
        Ok(o) => o,
        Err(msg) => {
            eprint!("{USAGE}");
            eprintln!("docs-move: error: {msg}");
            return Ok(2);
        }
    };
    match go(root, &o) {
        Ok(code) => Ok(code),
        Err(e) => {
            eprintln!("{e:#}");
            Ok(1)
        }
    }
}

fn go(root: &Path, o: &Opts) -> Result<i32> {
    let map_text = fs::read_to_string(root.join(PATHMAP))?;
    let allrows = parse_map(&map_text)?;
    let pages_text = match &o.pages {
        Some(p) => Some(fs::read_to_string(p)?),
        None => None,
    };
    let (selected, skipped, mut problems) = select(&allrows, o, pages_text.as_deref());
    let tracked: BTreeSet<String> = git(root, &["ls-files", "docs"])?.split('\n').map(str::to_owned).collect();
    problems.extend(check_rows(root, &selected, &allrows, &tracked));

    let moves: Vec<(&str, &str)> = selected.iter().filter(|r| r.kind == "move" && tracked.contains(&r.old)).map(|r| (r.old.as_str(), r.new.as_str())).collect();
    let already = selected.iter().filter(|r| r.kind == "move" && !tracked.contains(&r.old)).count();
    let mp: HashMap<String, String> =
        selected.iter().filter(|r| r.new != "-" && (r.kind == "move" || r.kind == "repoint")).map(|r| (r.old.clone(), r.new.clone())).collect();
    let mp_all: Vec<&Row> = selected.iter().filter(|r| r.kind == "move" || r.kind == "repoint").collect();

    // Steps 3 and 4 over every tracked text file, computed from the state before the move.
    let files = tracked_text_files(root)?;
    let mut edits: Vec<(String, String, String)> = Vec::new(); // (old path, new path, new text)
    let (mut link_n, mut link_files, mut ment_n, mut ment_files, mut cite_code, mut cite_docs) = (0, 0, 0, 0, 0, 0);
    let mut dropped: BTreeMap<String, usize> = BTreeMap::new();
    for path in &files {
        let Some(text) = read(root, path) else { continue };
        let new_path = mp.get(path).cloned().unwrap_or_else(|| path.clone());
        let mut out = text.clone();
        if path.ends_with(".md") {
            let (t, n) = rewrite_links(&out, path, &new_path, &mp);
            out = t;
            if n > 0 {
                link_n += n;
                link_files += 1;
            }
        }
        let (t, n) = rewrite_mentions(&out, &mp);
        out = t;
        if n > 0 {
            ment_n += n;
            ment_files += 1;
            if path.starts_with("docs/") {
                cite_docs += n;
            } else {
                cite_code += n;
            }
        }
        for r in &mp_all {
            if r.new == "-" && text.contains(&r.old) {
                *dropped.entry(r.old.clone()).or_default() += text.matches(&r.old).count();
            }
        }
        if out != text || new_path != *path {
            edits.push((path.clone(), new_path, out));
        }
    }
    for r in &selected {
        if r.kind == "repoint" && r.new == "-" {
            if let Some(n) = dropped.get(&r.old).filter(|n| **n > 0) {
                problems.push(format!("{}: a `-` row is still cited {n} time(s); pick a target", r.old));
            }
        }
    }

    let mut groups: BTreeMap<String, usize> = BTreeMap::new();
    for (_, n) in &moves {
        let parts: Vec<&str> = n.split('/').collect();
        let key = if n.matches('/').count() >= 3 { parts[1..3].join("/") } else { parts.get(1).copied().unwrap_or("").to_owned() };
        *groups.entry(key).or_default() += 1;
    }

    println!("docs-move ({})", if o.apply { "APPLY" } else { "DRY RUN" });
    if skipped.is_empty() {
        println!("  rows selected        {}  (move {}, already moved {already})", selected.len(), moves.len());
    } else {
        let kinds: BTreeSet<&str> = skipped.iter().map(|r| r.kind.as_str()).collect();
        println!(
            "  rows selected        {}  (move {}, already moved {already}, skipped {}: {})",
            selected.len(),
            moves.len(),
            skipped.len(),
            kinds.into_iter().collect::<Vec<_>>().join(", ")
        );
    }
    println!("  pages to git mv      {}", moves.len());
    println!("  relative links       {link_n} rewritten in {link_files} pages");
    println!("  `docs/...md` mentions {ment_n} rewritten in {ment_files} files ({cite_code} outside docs, {cite_docs} inside)");
    println!("  files written        {}", edits.len());
    println!("  new folders          {}", groups.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", "));
    for p in &problems {
        println!("  PROBLEM {p}");
    }
    if !problems.is_empty() {
        println!("{} problem(s); nothing changed", problems.len());
        return Ok(1);
    }
    if !o.apply {
        return Ok(0);
    }

    let before = docs_check::evaluate(root, false, &[], false).counts;
    for &(old, new) in &moves {
        if let Some(parent) = root.join(new).parent() {
            fs::create_dir_all(parent)?;
        }
        if old.to_lowercase() == new.to_lowercase() {
            let tmp = format!("{old}.docs-move");
            git(root, &["mv", old, &tmp])?;
            git(root, &["mv", &tmp, new])?;
        } else {
            git(root, &["mv", old, new])?;
        }
    }
    for (_, new, text) in &edits {
        fs::write(root.join(new), text)?;
    }
    let after = docs_check::evaluate(root, false, &[], false).counts;
    println!("  verify (docs-check findings, before -> after)");
    let mut bad: Vec<&str> = Vec::new();
    let names: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    for name in names {
        let (b, a) = (before.get(name).copied().unwrap_or(0), after.get(name).copied().unwrap_or(0));
        println!("    {name:14} {b} -> {a}");
        if matches!(name.as_str(), "links" | "index" | "code" | "tree") && a > 0 {
            bad.push(name.as_str());
        }
        if matches!(name.as_str(), "paths" | "code-sections") && a > b {
            bad.push(name.as_str());
        }
    }
    if !bad.is_empty() {
        println!("verify failed: {}", bad.join(", "));
        return Ok(1);
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect()
    }

    fn row(old: &str, new: &str, kind: &str) -> Row {
        Row { old: old.into(), new: new.into(), kind: kind.into() }
    }

    #[test]
    fn links_are_rewritten_for_the_moved_target_and_the_moved_page() {
        let mp = map(&[("docs/a/one.md", "docs/formats/a/one.md")]);
        // A page that stays: its link to the moved page changes.
        let (out, n) = rewrite_links("See [one](a/one.md#sec) and [web](https://x.y/a.md) and [self](#top).", "docs/README.md", "docs/README.md", &mp);
        assert_eq!(out, "See [one](formats/a/one.md#sec) and [web](https://x.y/a.md) and [self](#top).");
        assert_eq!(n, 1);
        // The moved page itself: links to pages that stay are rebased.
        let (out, n) = rewrite_links("[up](../README.md) ![pic](img/p.png)", "docs/a/one.md", "docs/formats/a/one.md", &mp);
        assert_eq!(out, "[up](../../README.md) ![pic](../../a/img/p.png)");
        assert_eq!(n, 2);
    }

    #[test]
    fn fenced_code_and_reference_definitions_are_handled() {
        let mp = map(&[("docs/a/one.md", "docs/b/one.md")]);
        let text = "```\n[x](a/one.md)\n```\n[ref]: a/one.md \"title\"\n[y](a/one.md)";
        let (out, n) = rewrite_links(text, "docs/README.md", "docs/README.md", &mp);
        assert_eq!(out, "```\n[x](a/one.md)\n```\n[ref]: b/one.md \"title\"\n[y](b/one.md)");
        assert_eq!(n, 2);
    }

    #[test]
    fn mentions_follow_the_map_and_respect_word_edges() {
        let mp = map(&[("docs/a/one.md", "docs/b/one.md")]);
        let (out, n) = rewrite_mentions("see docs/a/one.md, `docs/a/one.md`, xdocs/a/one.md, docs/a/one.mdx and /docs/a/one.md.", &mp);
        assert_eq!(out, "see docs/b/one.md, `docs/b/one.md`, xdocs/a/one.md, docs/a/one.mdx and /docs/a/one.md.");
        assert_eq!(n, 2);
        // A shorter match inside a longer run when the longest is followed by a name character.
        let mp = map(&[("docs/a.md", "docs/z.md")]);
        let (out, n) = rewrite_mentions("docs/a.md.mdx", &mp);
        assert_eq!((out.as_str(), n), ("docs/z.md.mdx", 1));
        assert_eq!(rewrite_mentions("nothing here", &mp), ("nothing here".to_owned(), 0));
    }

    #[test]
    fn the_map_parses_and_rows_are_selected_by_prefix_page_and_all() {
        let rows = parse_map("# old\tnew\tkind\ndocs/a/x.md\tdocs/p/a/x.md\tmove\ndocs/a/y.md\tdocs/p/a/y.md\tmerge\ndocs/b/z.md\t-\trepoint\n").unwrap();
        assert_eq!(rows.len(), 3);
        assert!(parse_map("only\ttwo\n").is_err());
        let o = Opts { only: vec!["a/".into()], ..Opts::default() };
        let (sel, skipped, problems) = select(&rows, &o, None);
        assert_eq!(sel, [row("docs/a/x.md", "docs/p/a/x.md", "move")]);
        assert_eq!(skipped, [row("docs/a/y.md", "docs/p/a/y.md", "merge")]);
        assert!(problems.is_empty());
        let o = Opts { all: true, repoint: true, ..Opts::default() };
        let (sel, skipped, _) = select(&rows, &o, None);
        assert_eq!((sel.len(), skipped.len()), (2, 1));
        let o = Opts { only: vec!["nope/".into()], pages: Some("p".into()), ..Opts::default() };
        let (_, _, problems) = select(&rows, &o, Some("see a/x.md and docs/q.md"));
        assert_eq!(
            problems,
            ["--only nope/: no pathmap row", "docs/q.md: in the page list but not in docs-pathmap.tsv"]
        );
    }

    #[test]
    fn row_checks_find_missing_taken_and_clashing_targets() {
        let all = vec![row("docs/a/x.md", "docs/p/x.md", "move"), row("docs/a/y.md", "docs/p/x.md", "move"), row("docs/a/z.md", "docs/a/x.md", "move")];
        let tracked: BTreeSet<String> = ["docs/a/x.md", "docs/a/z.md"].iter().map(|s| (*s).to_owned()).collect();
        let problems = check_rows(Path::new("/nonexistent-root"), &all, &all, &tracked);
        assert_eq!(
            problems,
            [
                "docs/a/y.md: does not exist",
                "docs/a/y.md and docs/a/x.md both go to docs/p/x.md",
                "docs/a/z.md -> docs/a/x.md: target exists",
                "docs/a/z.md -> docs/a/x.md: the target is also an old path in the map",
            ]
        );
    }

    #[test]
    fn the_command_line_needs_a_selection() {
        let args = |s: &str| s.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        assert!(parse(&args("--apply")).is_err());
        let o = parse(&args("--only graphics/ --only=audio/ --repoint --apply")).unwrap();
        assert_eq!(o.only, ["graphics/", "audio/"]);
        assert!(o.apply && o.repoint && !o.all);
        assert!(parse(&args("--all --bogus")).is_err());
    }
}
