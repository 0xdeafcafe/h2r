//! `cargo xtask docs-check`: check the docs against the repository. Reads
//! only; needs git.
//!
//! ```text
//! cargo xtask docs-check                 # every check, every doc
//! cargo xtask docs-check docs/perf       # only docs under these paths
//! cargo xtask docs-check --strict ...    # names, paths and style fail too
//! ```
//!
//! Checks:
//!
//! | check | what it finds |
//! |---|---|
//! | links | relative markdown links and #anchors that do not resolve (always fails the run) |
//! | index | a docs/**/*.md not linked from docs/README.md (always fails) |
//! | names | H2_* variables and impl.* switches a doc names that the code does not have |
//! | switches | an H2_* variable the code reads with no row in docs/runtime/switches.md (a `H2_FOO_*` row covers the family) |
//! | tree | docs/&lt;group&gt;/&lt;crate&gt;/ that names no crates/&lt;group&gt;/&lt;crate&gt; (or a family: tools/h1, live/web); folders below a crate folder are free (always fails) |
//! | paths | backticked crates/, platform/, scripts/, deploy/ and web/ paths that do not exist |
//! | style | headings that record history instead of the design |
//! | voice | an em dash, a banned word, an American spelling, connective filler or a manufactured contrast (docs/meta/docs-style.md rule 14) |
//! | length | a paragraph over `MAX_SENTENCES` sentences (rule 12) |
//! | code | docs/*.md paths cited in code comments that do not exist (always fails), and the section they cite (`§ 5.2` or "Title") that is no longer a heading |
//!
//! names and paths also skip pages whose status line says Design or plan:
//! they name things that do not exist yet.
//!
//! names, paths and style skip dated records (docs/**/notes/, docs/reviews/)
//! and docs/meta/, which describe the tree as it was or quote what is wrong.
//! They are findings to clear or to justify, because a design page for
//! unbuilt work names things that do not exist yet; --strict turns them into
//! failures. docs/meta/docs-style.md has the rules.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use anyhow::Result;
use regex::Regex;

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).unwrap());
    };
}

re!(LINK, r#"!?\[[^\]]*\]\(([^)\s]+)(?:\s+"[^"]*")?\)"#);
re!(ENV, r"H2_[A-Z0-9_]+");
re!(SWITCH, r"impl\.[a-z0-9_-]+(?:\.[a-z0-9_-]+)*");
re!(CODE_PATH, r"`((?:crates|platform|scripts|deploy|web)/[A-Za-z0-9_./\-]+)(?:[:#][^`]*)?`");
re!(HEADING, r"^(#{1,6})\s+(.*?)\s*#*\s*$");
re!(
    HISTORY_HEADING,
    r"(?i)20\d\d-\d\d-\d\d|\bas built\b|\bwhat (?:was|is) built\b|\bchangelog\b|^(?:\d+\.? )?(?:development |change )?history$|\bsuperseded\b|^update\b|\(re-?measured\)|^re-?measured\b|\(landed\)|\bbuilt: slice \d"
);
re!(SCHEME, r"^[a-z][a-z0-9+.-]*:");
re!(DESIGN_STATUS, r"(?im)^Status:\s*(?:Design|plan)\b");
re!(MARKDOWN_LINK, r"\[([^\]]*)\]\([^)]*\)");
re!(ANCHOR, r#"<a\s+(?:name|id)="([^"]+)""#);
re!(NOT_YET, r"^\s*\((?:new|planned|proposed|build output)\)");
re!(
    CODE_REF,
    r#"(docs/[A-Za-z0-9_/.\-]+\.md)(?:[\s,;:(]{0,4}(?:§\s*([0-9]+(?:\.[0-9]+)*)|"([^"]{3,80})"))?"#
);
re!(RUN_IN, r"^\s*(?:[-*]\s+|\d+\.\s+)?\*\*([^*]{3,80}?)[.:]?\*\*");
re!(
    BANNED,
    concat!(
        r"(?i)\b(?:delve[sd]?|leverag(?:e|es|ed|ing)|utili[sz](?:e|es|ed|ing)|robust(?:ly|ness)?",
        r"|seamless(?:ly)?|unlock(?:s|ed|ing)?|elevat(?:e|es|ed|ing)|empower(?:s|ed|ing)?",
        r"|tapestry|vibrant|groundbreaking|revolutionary|next-level|game-chang(?:er|ing)",
        r"|superpowers?|paradigm|synerg(?:y|ize|istic)|key takeaway|in essence|fundamentally",
        r"|essentially|streamline[sd]?|landscape|cutting-edge|state-of-the-art|best-in-class",
        r"|let's dive|at the end of the day|comprehensive solution|journey",
        r"|furthermore|moreover|additionally|it's worth noting|it is worth noting)\b",
        r"|\bindeed,"
    )
);
re!(
    CONTRAST,
    r"(?i)\b(?:isn't|is not|not) (?:just|only|about)\b[^.]{0,60}?,? (?:it's|it is|but)\b|\bisn't the interesting (?:bit|part)"
);
// `licenses? (?=to\b)` in the original: the lookahead is matched here and
// trimmed off the reported word by `american_word`.
re!(
    AMERICAN,
    concat!(
        r"(?i)\b(?:behavior\w*|colors?|colored|colorful|centers?|centered|analyz(?:e|es|ed|ing)",
        r"|optimiz\w*|\w+ization\w*|realiz\w*|judgment|favorites?|neighbors?|gray",
        r"|licenses? to\b|catalog(?:ed|ing)?)\b"
    )
);
re!(AMERICAN_OK, r"(?i)^(?:realization)$");
re!(SENTENCE_END, r"[.!?]\s+[A-Z]");
re!(NOT_PROSE, r"^\s*(?:[-*+>|#]|\d+[.)]\s|<)");
re!(INLINE_CODE, r"`[^`]*`");
re!(MD_FILE_LINK_TEXT, r"\[[^\]]*\.md\]");
re!(LINK_TARGET, r"\]\([^)]*\)");
re!(URL, r"https?://\S+");

/// Names that are placeholders in prose, not variables.
const ENV_PLACEHOLDERS: &[&str] = &["H2_A", "H2_B", "H2_X", "H2_AFTER", "H2_BEFORE"];

/// C ABI constants and macros in generated code and its tests: H2_ names that
/// are not environment variables.
const ENV_ABI: &[&str] = &[
    "H2_ABI_VERSION", "H2_CALL", "H2_JUMP", "H2_RETURN", "H2_FAULT", "H2_STOP", "H2_ENTRY", "H2_RESUME", "H2_RETURN_TARGET",
    "H2_HARNESS_EXIT", "H2_PART", "H2_CLOCK", "H2_LOOP_POLL", "H2_PREEMPT", "H2_ACC_SETTLE", "H2_ACC_SETTLE_POLLED", "H2_LD",
    "H2_LDR", "H2_ST", "H2_STR", "H2_X", "H2_ACCOUNTING", "H2_ACC_REFRESH", "H2_ATOMIC", "H2_DCALL", "H2_DJUMP",
    "H2_DIRECT_VIEW", "H2_EPILOGUE", "H2_EPILOGUE_BODY", "H2_EXIT_CALL", "H2_EXPORT", "H2_FIX_ABS", "H2_FLAT_NOTE",
    "H2_FLAT_OWNER", "H2_GATE_DROP", "H2_H", "H2_HALT", "H2_HCALL", "H2_ICALL", "H2_IJUMP", "H2_LOCALS_HOMED", "H2_PART_GOTO",
    "H2_PART_LENT", "H2_PART_RELEND", "H2_PREEMPT_LOCALS", "H2_RAISE", "H2_SETF", "H2_SPAN", "H2_SPAN_LD", "H2_SPAN_ST",
    "H2_PAIR", "H2_PAIR_LD", "H2_PAIR_ST", "H2_SSE_RUN", "H2_SSE_RUN_NF", "H2_UNDEFF", "H2_WRITE_XMM", "H2_XFER",
    // A -D macro that only keys the compiler cache (emit/src/compile/pgo.rs).
    "H2_PGO_PROFILE",
    // The generated C's guest RAM size, a -D macro (emit/src/compile.rs, `ram_size_flag`).
    "H2_RAM_SIZE",
    // A placeholder in a usage message (`H2_NAME=VALUE`).
    "H2_NAME",
];

const SWITCHES_DOC: &str = "docs/runtime/switches.md";
const MAX_SENTENCES: usize = 4;
const MAX_LINES: usize = 600;

/// docs/<group>/<crate>/...: a folder under a crate group's docs names a
/// crate. These folders hold a family of crates, or code outside crates/.
const TREE_FAMILIES: &[&str] = &["games/h1", "games/h3", "games/campaign-evolved", "live/web"];
/// Group-level folders that are not crates.
const TREE_FOLDERS: &[&str] = &["notes"];
/// Paths used as examples in doc comments, not citations.
const CODE_REF_EXAMPLES: &[&str] = &["docs/x.md", "docs/a.md"];

/// The source files that quote the names and paths above as data. The
/// greps over the code leave them out.
pub const SELF_SOURCES: &[&str] = &["crates/tools/xtask/src/docs_check.rs", "crates/tools/xtask/src/docs_move.rs"];

/// Python's `posixpath.normpath`.
pub fn posix_normpath(path: &str) -> String {
    if path.is_empty() {
        return ".".to_owned();
    }
    let initial = path.starts_with('/');
    let mut new: Vec<&str> = Vec::new();
    for comp in path.split('/') {
        if comp.is_empty() || comp == "." {
            continue;
        }
        if comp != ".." || (!initial && new.is_empty()) || new.last() == Some(&"..") {
            new.push(comp);
        } else if !new.is_empty() {
            new.pop();
        }
    }
    let joined = new.join("/");
    let out = if initial { format!("/{joined}") } else { joined };
    if out.is_empty() { ".".to_owned() } else { out }
}

/// Python's `posixpath.join` for two parts.
pub fn posix_join(a: &str, b: &str) -> String {
    if b.starts_with('/') || a.is_empty() {
        b.to_owned()
    } else if a.ends_with('/') {
        format!("{a}{b}")
    } else {
        format!("{a}/{b}")
    }
}

/// Python's `posixpath.dirname`.
pub fn posix_dirname(p: &str) -> String {
    match p.rfind('/') {
        None => String::new(),
        Some(i) => {
            let head = &p[..=i];
            if head.chars().all(|c| c == '/') { head.to_owned() } else { head.trim_end_matches('/').to_owned() }
        }
    }
}

/// Python's `posixpath.relpath(path, start)` for relative paths from one root.
pub fn posix_relpath(path: &str, start: &str) -> String {
    let split = |p: &str| -> Vec<String> {
        posix_normpath(if p.is_empty() { "." } else { p }).split('/').filter(|c| !c.is_empty() && *c != ".").map(str::to_owned).collect()
    };
    let (s, p) = (split(start), split(path));
    let common = s.iter().zip(p.iter()).take_while(|(a, b)| a == b).count();
    let mut out: Vec<String> = vec!["..".to_owned(); s.len() - common];
    out.extend(p[common..].iter().cloned());
    if out.is_empty() { ".".to_owned() } else { out.join("/") }
}

fn git_lines(root: &Path, args: &[&str]) -> Vec<String> {
    let out = Command::new("git").arg("-C").arg(root).args(args).output();
    match out {
        Ok(o) => String::from_utf8_lossy(&o.stdout).split('\n').filter(|l| !l.is_empty()).map(str::to_owned).collect(),
        Err(_) => Vec::new(),
    }
}

/// The repository root, from the current directory.
pub fn repo_root() -> Result<PathBuf> {
    let out = Command::new("git").args(["rev-parse", "--show-toplevel"]).output()?;
    if !out.status.success() {
        anyhow::bail!("not in a git repository");
    }
    Ok(PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))
}

/// Why docs path `path` breaks the docs/<group>/<crate>/ layout, or `None`.
pub fn tree_problem(root: &Path, path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() < 4 || parts[0] != "docs" {
        return None;
    }
    let (group, krate) = (parts[1], parts[2]);
    if !root.join("crates").join(group).is_dir() {
        return None; // not a crate group: dev/, meta/, reviews/, retail/, images/
    }
    if TREE_FOLDERS.contains(&krate) || TREE_FAMILIES.contains(&format!("{group}/{krate}").as_str()) {
        return None;
    }
    if root.join("crates").join(group).join(krate).is_dir() {
        return None;
    }
    Some(format!("docs/{group}/{krate}/ is not crates/{group}/{krate} (or a listed family)"))
}

/// Dated records and the pages about the docs: not statements of the design.
fn is_record(path: &str) -> bool {
    path.contains("/notes/") || path.starts_with("docs/reviews/") || path.starts_with("docs/meta/")
}

/// The anchor GitHub gives a heading.
pub fn slug(heading: &str) -> String {
    let lowered = heading.trim().to_lowercase();
    let text = MARKDOWN_LINK.replace_all(&lowered, "$1").replace('`', "");
    let mut out = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else if ch == ' ' {
            out.push('-');
        }
    }
    out
}

/// Lines outside fenced code blocks, with their numbers.
pub fn prose_of(text: &str) -> Vec<(usize, String)> {
    let mut fenced = false;
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if !fenced {
            out.push((i + 1, line.to_owned()));
        }
    }
    out
}

/// A line without inline code, link targets and URLs.
pub fn prose_only(line: &str) -> String {
    let a = INLINE_CODE.replace_all(line, "");
    let b = MD_FILE_LINK_TEXT.replace_all(&a, "[]");
    let c = LINK_TARGET.replace_all(&b, "]");
    URL.replace_all(&c, "").into_owned()
}

fn ends_with_word(before: &str, word: &str) -> bool {
    before.ends_with(word) && !before[..before.len() - word.len()].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_')
}

/// How many sentences a paragraph holds: the sentence ends followed by a
/// capital, not counting an initial, `e.g.`, `i.e.`, `vs.` or `etc.`.
pub fn sentence_count(text: &str) -> usize {
    let mut n = 0;
    for m in SENTENCE_END.find_iter(text) {
        let before = &text[..m.start()];
        if before.chars().next_back().is_some_and(|c| c.is_ascii_uppercase()) {
            continue;
        }
        if ["e.g", "i.e", "vs", "etc"].iter().any(|w| ends_with_word(before, w)) {
            continue;
        }
        n += 1;
    }
    n + 1
}

/// The voice findings on one line of prose, without the location.
pub fn voice_findings(line: &str) -> Vec<String> {
    let text = prose_only(line);
    let mut out = Vec::new();
    if text.contains('\u{2014}') {
        out.push("em dash".to_owned());
    }
    for m in BANNED.find_iter(&text) {
        out.push(format!("banned word: {}", m.as_str()));
    }
    for m in AMERICAN.find_iter(&text) {
        let mut word = m.as_str();
        if word.to_lowercase().starts_with("license") && word.ends_with("to") {
            word = &word[..word.len() - 2];
        }
        if !AMERICAN_OK.is_match(word) {
            out.push(format!("American spelling: {word}"));
        }
    }
    if CONTRAST.is_match(&text) {
        out.push("manufactured contrast".to_owned());
    }
    out
}

/// The docs and what the checks remember between files.
struct Docs {
    root: PathBuf,
    design: HashMap<String, bool>,
    anchors: HashMap<String, BTreeSet<String>>,
    texts: HashMap<String, String>,
}

impl Docs {
    fn new(root: &Path) -> Self {
        Docs { root: root.to_path_buf(), design: HashMap::new(), anchors: HashMap::new(), texts: HashMap::new() }
    }

    fn text(&mut self, path: &str) -> &str {
        if !self.texts.contains_key(path) {
            let t = fs::read(self.root.join(path)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
            self.texts.insert(path.to_owned(), t);
        }
        &self.texts[path]
    }

    fn prose_lines(&mut self, path: &str) -> Vec<(usize, String)> {
        prose_of(self.text(path))
    }

    /// A page whose status line says Design (or plan) names things that do
    /// not exist yet; names and paths on it are not checked.
    fn is_design(&mut self, path: &str) -> bool {
        if let Some(&d) = self.design.get(path) {
            return d;
        }
        let head: String = self.text(path).chars().take(2000).collect();
        let d = DESIGN_STATUS.is_match(&head);
        self.design.insert(path.to_owned(), d);
        d
    }

    fn anchors(&mut self, path: &str) -> &BTreeSet<String> {
        if !self.anchors.contains_key(path) {
            let mut found = BTreeSet::new();
            let mut counts: HashMap<String, usize> = HashMap::new();
            for (_, line) in self.prose_lines(path) {
                if let Some(m) = HEADING.captures(&line) {
                    let s = slug(&m[2]);
                    let n = counts.entry(s.clone()).or_default();
                    found.insert(if *n == 0 { s.clone() } else { format!("{s}-{n}") });
                    *n += 1;
                }
                for a in ANCHOR.captures_iter(&line) {
                    found.insert(a[1].to_owned());
                }
            }
            self.anchors.insert(path.to_owned(), found);
        }
        &self.anchors[path]
    }

    fn exists(&self, path: &str) -> bool {
        self.root.join(path).exists()
    }

    fn check_links(&mut self, files: &[String]) -> Vec<String> {
        let mut bad = Vec::new();
        for path in files {
            for (number, line) in self.prose_lines(path) {
                let stripped = INLINE_CODE.replace_all(&line, "").into_owned();
                for m in LINK.captures_iter(&stripped) {
                    let target = &m[1];
                    if SCHEME.is_match(target) {
                        continue;
                    }
                    let (file_part, fragment) = match target.split_once('#') {
                        Some((f, r)) => (f, r),
                        None => (target, ""),
                    };
                    let mut dest = path.clone();
                    if !file_part.is_empty() {
                        dest = posix_normpath(&posix_join(&posix_dirname(path), file_part));
                    }
                    if !self.exists(&dest) {
                        bad.push(format!("{path}:{number}: {target}: no such file"));
                    } else if !fragment.is_empty() && dest.ends_with(".md") && !self.anchors(&dest).contains(&fragment.to_lowercase()) {
                        bad.push(format!("{path}:{number}: {target}: no such heading"));
                    }
                }
            }
        }
        bad
    }

    fn check_index(&mut self, all_docs: &[String]) -> Vec<String> {
        let index = "docs/README.md";
        let text = self.text(index).to_owned();
        let linked: HashSet<String> = LINK
            .captures_iter(&text)
            .filter(|m| !SCHEME.is_match(&m[1]))
            .map(|m| posix_normpath(&posix_join("docs", m[1].split('#').next().unwrap_or(""))))
            .collect();
        let mut bad = Vec::new();
        for path in all_docs {
            // `studio-docs` links each page it writes from Studio's home page.
            if path == index || linked.contains(path) || self.text(path).contains(crate::studio_docs::MARK) {
                continue;
            }
            bad.push(format!("{path}: not linked from {index}"));
        }
        bad
    }

    fn check_tree(&self, all_docs: &[String]) -> Vec<String> {
        all_docs.iter().filter_map(|p| tree_problem(&self.root, p).map(|why| format!("{p}: {why}"))).collect()
    }

    /// H2_* names the code reads or sets: quoted literals, shell `$H2_X`
    /// expansions and `H2_X=` assignments, outside C sources and markdown.
    fn read_env_names(&self) -> BTreeSet<String> {
        let pattern = r#"(["'$]|[$][{])H2_[A-Z0-9_]+|H2_[A-Z0-9_]+="#;
        let mut args: Vec<String> = ["grep", "-ohE", pattern, "--", "crates", "web", "platform", "scripts", "deploy", "justfile", ".github", ":!*.md", ":!*.c", ":!*.h"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        args.extend(SELF_SOURCES.iter().map(|s| format!(":!{s}")));
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let abi: HashSet<&str> = ENV_ABI.iter().copied().collect();
        git_lines(&self.root, &refs)
            .iter()
            .filter_map(|l| ENV.find(l).map(|m| m.as_str().to_owned()))
            .filter(|n| !abi.contains(n.as_str()) && !n.ends_with('_'))
            .collect()
    }

    /// Every H2_* variable the code reads has a row in switches.md.
    fn check_switches(&mut self) -> Vec<String> {
        let text = self.text(SWITCHES_DOC).to_owned();
        let listed: HashSet<String> = ENV.find_iter(&text).map(|m| m.as_str().to_owned()).collect();
        // `H2_FOO_*`, `H2_FOO*` and `H2_FOO_` cover every name with that prefix.
        let star = Regex::new(r"(H2_[A-Z0-9_]*)\*").unwrap();
        let mut prefixes: HashSet<String> = star.captures_iter(&text).map(|c| c[1].to_owned()).collect();
        prefixes.extend(listed.iter().filter(|n| n.ends_with('_')).cloned());
        self.read_env_names()
            .into_iter()
            .filter(|name| !listed.contains(name) && !prefixes.iter().any(|p| name.starts_with(p.as_str())))
            .map(|name| format!("{SWITCHES_DOC}: {name}: read in the code, not listed"))
            .collect()
    }

    fn code_names(&self) -> (HashSet<String>, HashSet<String>) {
        let envs: HashSet<String> = git_lines(&self.root, &["grep", "-ohE", "H2_[A-Z0-9_]+", "--", ".", ":!docs", ":!*.md"]).into_iter().collect();
        // POSIX ERE for git grep: no (?:...) groups.
        let mut switches: HashSet<String> =
            git_lines(&self.root, &["grep", "-ohE", r"impl\.[a-z0-9_-]+(\.[a-z0-9_-]+)*", "--", "crates"]).into_iter().collect();
        // Registered as `.implementation("sim.arena-hash", ..)`: the `impl.` is implied.
        // Some switches are named as a plain string (`"sim.native_simd"`).
        for quoted in git_lines(&self.root, &["grep", "-ohE", r#""(sim|audio|render|net|input)\.[a-z0-9_.-]+""#, "--", "crates"]) {
            switches.insert(format!("impl.{}", quoted.trim_matches('"')));
        }
        (envs, switches.into_iter().map(|s| s.trim_end_matches('.').to_owned()).collect())
    }

    fn check_names(&mut self, files: &[String]) -> Vec<String> {
        let (envs, switches) = self.code_names();
        let mut bad = Vec::new();
        for path in files {
            if is_record(path) || self.is_design(path) {
                continue;
            }
            for (number, line) in self.prose_lines(path) {
                let names: BTreeSet<&str> = ENV.find_iter(&line).map(|m| m.as_str()).collect();
                for name in names {
                    if envs.contains(name) || ENV_PLACEHOLDERS.contains(&name) {
                        continue;
                    }
                    // `H2_BOOT_*` is written as a prefix: accept a real one.
                    if name.ends_with('_') && envs.iter().any(|e| e.starts_with(name)) {
                        continue;
                    }
                    bad.push(format!("{path}:{number}: {name}: not read anywhere in the code"));
                }
                let names: BTreeSet<&str> = SWITCH.find_iter(&line).map(|m| m.as_str()).collect();
                for name in names {
                    let name = name.trim_end_matches('.');
                    if switches.contains(name)
                        || switches.iter().any(|s| {
                            s.starts_with(&format!("{name}.")) || s.starts_with(&format!("{name}_")) || (name.ends_with('_') && s.starts_with(name))
                        })
                    {
                        continue;
                    }
                    bad.push(format!("{path}:{number}: {name}: no such switch in crates/"));
                }
            }
        }
        bad
    }

    fn ignored(&self, path: &str) -> bool {
        Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(["check-ignore", "-q", path])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    fn check_paths(&mut self, files: &[String]) -> Vec<String> {
        let mut bad = Vec::new();
        for path in files {
            if is_record(path) || self.is_design(path) {
                continue;
            }
            for (number, line) in self.prose_lines(path) {
                for m in CODE_PATH.captures_iter(&line) {
                    let cited = m[1].trim_end_matches(['.', ',', ';']);
                    if NOT_YET.is_match(&line[m.get(0).unwrap().end()..]) {
                        continue; // marked as a file the page proposes or a build output
                    }
                    if cited.contains(['*', '<', '>']) || cited.contains("...") {
                        continue;
                    }
                    if self.exists(cited) || self.exists(&format!("{cited}.rs")) {
                        continue;
                    }
                    if self.ignored(cited) {
                        continue; // a build output or local file, by .gitignore
                    }
                    bad.push(format!("{path}:{number}: {cited}: no such path"));
                }
            }
        }
        bad
    }

    /// The lowercased headings and bold run-in leads of a page: code may cite
    /// any of them as a section.
    fn headings(&mut self, path: &str) -> Vec<String> {
        let mut found = Vec::new();
        for (_, line) in self.prose_lines(path) {
            let text = match HEADING.captures(&line) {
                Some(m) => Some(m[2].to_owned()),
                None => RUN_IN.captures(&line).map(|m| m[1].to_owned()),
            };
            if let Some(t) = text {
                found.push(t.replace('`', "").to_lowercase());
            }
        }
        found
    }

    /// `(missing files, missing sections)` cited from tracked non-markdown files.
    fn check_code_refs(&mut self) -> (Vec<String>, Vec<String>) {
        let (mut missing, mut sections) = (Vec::new(), Vec::new());
        let mut cache: HashMap<String, Vec<String>> = HashMap::new();
        let mut args: Vec<String> = ["grep", "-nE", r"docs/[A-Za-z0-9_/.-]+\.md", "--", "crates", "platform", "scripts", "web", "deploy", "justfile", ":!*.md"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        args.extend(SELF_SOURCES.iter().map(|s| format!(":!{s}")));
        args.push(":!scripts/docs-pathmap.tsv".to_owned());
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        for hit in git_lines(&self.root, &refs) {
            let mut it = hit.splitn(3, ':');
            let (Some(src), Some(number), Some(text)) = (it.next(), it.next(), it.next()) else { continue };
            for m in CODE_REF.captures_iter(text) {
                let doc = &m[1];
                let section = m.get(2).map(|s| s.as_str());
                let title = m.get(3).map(|s| s.as_str());
                if CODE_REF_EXAMPLES.contains(&doc) || in_external_url(text, m.get(1).unwrap().start()) {
                    continue;
                }
                if !self.exists(doc) {
                    missing.push(format!("{src}:{number}: {doc}: no such file"));
                    continue;
                }
                if !cache.contains_key(doc) {
                    let h = self.headings(doc);
                    cache.insert(doc.to_owned(), h);
                }
                let heads = &cache[doc];
                if let Some(section) = section {
                    let re = Regex::new(&format!(r"^(?:§\s*)?{}(?:[.:\s]|$)", regex::escape(section))).unwrap();
                    if !heads.iter().any(|h| re.is_match(h)) {
                        sections.push(format!("{src}:{number}: {doc} § {section}: no such heading"));
                    }
                }
                if let Some(title) = title {
                    let want = title.replace('`', "").to_lowercase();
                    let want = want.trim_end_matches('.');
                    if !heads.iter().any(|h| h.contains(want)) {
                        sections.push(format!("{src}:{number}: {doc} \"{title}\": no such heading"));
                    }
                }
            }
        }
        (missing, sections)
    }

    fn check_style(&mut self, files: &[String]) -> Vec<String> {
        let mut bad = Vec::new();
        for path in files {
            if is_record(path) || !path.starts_with("docs/") {
                continue;
            }
            // Studio's guide has a page called History: the place in the window.
            if self.text(path).contains(crate::studio_docs::MARK) {
                continue;
            }
            for (number, line) in self.prose_lines(path) {
                if let Some(m) = HEADING.captures(&line)
                    && HISTORY_HEADING.is_match(&m[2])
                {
                    bad.push(format!("{path}:{number}: history heading: {}", &m[2]));
                }
            }
        }
        bad
    }

    fn check_voice(&mut self, files: &[String]) -> Vec<String> {
        let mut bad = Vec::new();
        for path in files {
            if !path.starts_with("docs/") || path.starts_with("docs/meta/") {
                continue;
            }
            for (number, line) in self.prose_lines(path) {
                for f in voice_findings(&line) {
                    bad.push(format!("{path}:{number}: {f}"));
                }
            }
        }
        bad
    }

    fn check_length(&mut self, files: &[String]) -> Vec<String> {
        let mut bad = Vec::new();
        for path in files {
            if !path.starts_with("docs/") || path.starts_with("docs/meta/") {
                continue;
            }
            let lines = self.prose_lines(path);
            bad.extend(long_paragraphs(path, &lines));
        }
        bad
    }

    fn check_pagelen(&mut self, files: &[String]) -> Vec<String> {
        let mut bad = Vec::new();
        for path in files {
            if !path.starts_with("docs/") || path.starts_with("docs/meta/") {
                continue;
            }
            // One table of every feature, written from a file, has no topics.
            if self.text(path).contains(crate::studio_docs::MARK) {
                continue;
            }
            let count = self.text(path).lines().count();
            if count > MAX_LINES {
                bad.push(format!("{path}:1: page of {count} lines (over {MAX_LINES}: split by topic)"));
            }
        }
        bad
    }
}

/// The paragraphs of more than `MAX_SENTENCES` sentences among the prose
/// `lines` of `path`.
pub fn long_paragraphs(path: &str, lines: &[(usize, String)]) -> Vec<String> {
    fn flush(para: &mut Vec<String>, start: usize, path: &str, bad: &mut Vec<String>) {
        if let Some(first) = para.first() {
            if ["Status:", "Code:", "Tests:", "Switch:"].iter().any(|p| first.starts_with(p)) {
                para.clear();
                return;
            }
            let text = prose_only(&para.join(" "));
            let count = sentence_count(&text);
            if count > MAX_SENTENCES {
                bad.push(format!("{path}:{start}: paragraph of {count} sentences"));
            }
        }
        para.clear();
    }
    let mut bad = Vec::new();
    let (mut para, mut start, mut in_item) = (Vec::new(), 0, false);
    for (number, line) in lines {
        if line.trim().is_empty() {
            flush(&mut para, start, path, &mut bad);
            in_item = false;
            continue;
        }
        if NOT_PROSE.is_match(line) {
            flush(&mut para, start, path, &mut bad);
            in_item = true; // a list item or table: indented lines continue it
            continue;
        }
        if in_item && line.starts_with(' ') {
            continue;
        }
        in_item = false;
        if line.starts_with("    ") {
            flush(&mut para, start, path, &mut bad);
            continue;
        }
        if para.is_empty() {
            start = *number;
        }
        para.push(line.trim().to_owned());
    }
    flush(&mut para, start, path, &mut bad);
    bad
}

/// Pages changed in this branch against origin/master, or uncommitted.
fn changed_pages(root: &Path) -> HashSet<String> {
    let base = git_lines(root, &["merge-base", "HEAD", "origin/master"]);
    let mut names: HashSet<String> = HashSet::new();
    if let Some(b) = base.first() {
        names.extend(git_lines(root, &["diff", "--name-only", b, "--"]));
    }
    names.extend(git_lines(root, &["diff", "--name-only", "HEAD", "--"]));
    names.extend(git_lines(root, &["ls-files", "--others", "--exclude-standard"]));
    names
}

/// What a run found: the failure verdict and the finding count of each check.
pub struct Outcome {
    pub failed: bool,
    pub counts: BTreeMap<String, usize>,
}

/// Runs every check. Findings go to stdout and the counts to stderr when
/// `print` is set.
pub fn evaluate(root: &Path, strict: bool, wanted: &[String], print: bool) -> Outcome {
    let mut docs = Docs::new(root);
    let mut all_docs = git_lines(root, &["ls-files", "docs/*.md", "docs/**/*.md"]);
    let mut tracked = all_docs.clone();
    tracked.extend(git_lines(root, &["ls-files", "README.md", "AGENTS.md", "CONTRIBUTING.md", "crates/*/*/README.md"]));
    let files: Vec<String> = tracked
        .into_iter()
        .filter(|p| root.join(p).exists() && (wanted.is_empty() || wanted.iter().any(|w| p == w || p.starts_with(&format!("{w}/")))))
        .collect();
    all_docs.retain(|p| root.join(p).exists());

    let (mut missing, mut sections) = docs.check_code_refs();
    if !wanted.is_empty() {
        missing.retain(|m| wanted.iter().any(|w| m.contains(&format!(" {w}"))));
        sections.retain(|m| wanted.iter().any(|w| m.contains(&format!(" {w}"))));
    }
    let checks: Vec<(&str, Vec<String>, bool)> = vec![
        ("links", docs.check_links(&files), true),
        ("index", docs.check_index(&all_docs), true),
        ("tree", docs.check_tree(&all_docs), true),
        ("code", missing, true),
        ("code-sections", sections, false),
        ("names", docs.check_names(&files), false),
        ("switches", docs.check_switches(), false),
        ("paths", docs.check_paths(&files), false),
        ("style", docs.check_style(&files), false),
    ];
    let touched = changed_pages(root);
    let soft: Vec<(&str, Vec<String>)> =
        vec![("voice", docs.check_voice(&files)), ("length", docs.check_length(&files)), ("pagelen", docs.check_pagelen(&files))];
    let mut counts = BTreeMap::new();
    let mut failed = false;
    for (name, found, hard) in &checks {
        for line in found {
            if print {
                println!("{name}: {line}");
            }
        }
        if print {
            eprintln!("{name}: {} finding(s)", found.len());
        }
        counts.insert((*name).to_owned(), found.len());
        failed = failed || (!found.is_empty() && (*hard || strict));
    }
    for (name, found) in &soft {
        // A page changed in this branch must be clean; the rest are warnings.
        let is_mine = |f: &str| touched.contains(f.split(':').next().unwrap_or(""));
        let mine = found.iter().filter(|f| is_mine(f)).count();
        for line in found {
            if print {
                if is_mine(line) {
                    println!("{name}: {line}");
                } else {
                    println!("{name}: warning: {line}");
                }
            }
        }
        if print {
            eprintln!("{name}: {} finding(s), {mine} on changed pages", found.len());
        }
        counts.insert((*name).to_owned(), found.len());
        failed = failed || mine > 0;
    }
    Outcome { failed, counts }
}

// A dependency notice may link to another project's docs in the same
// line as a local reference. Only skip the path inside the URL.
fn in_external_url(text: &str, start: usize) -> bool {
    let prefix = text[..start].rsplit(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>' | '(' | ')')).next().unwrap_or("");
    prefix.contains("https://") || prefix.contains("http://")
}

/// Runs `docs-check <args>` from the repository `root`; the exit code.
pub fn run(root: &Path, args: &[String]) -> Result<i32> {
    let strict = args.iter().any(|a| a == "--strict");
    let wanted: Vec<String> = args.iter().filter(|a| !a.starts_with("--")).map(|a| a.trim_end_matches('/').to_owned()).collect();
    Ok(i32::from(evaluate(root, strict, &wanted, true).failed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_document_paths_do_not_hide_local_references() {
        let line = "https://example.org/pkg/docs/remote.md and `docs/local.md` (../docs/relative.md)";
        let refs: Vec<_> = CODE_REF.captures_iter(line).map(|m| in_external_url(line, m.get(1).unwrap().start())).collect();
        assert_eq!(refs, [true, false, false]);
    }

    #[test]
    fn posix_paths_behave_like_python() {
        assert_eq!(posix_normpath("a/./b/../c"), "a/c");
        assert_eq!(posix_normpath("../a/../../b"), "../../b");
        assert_eq!(posix_normpath(""), ".");
        assert_eq!(posix_normpath("/.."), "/");
        assert_eq!(posix_join("docs/a", "../b.md"), "docs/a/../b.md");
        assert_eq!(posix_join("", "b.md"), "b.md");
        assert_eq!(posix_join("a", "/b"), "/b");
        assert_eq!(posix_dirname("docs/a/b.md"), "docs/a");
        assert_eq!(posix_dirname("b.md"), "");
        assert_eq!(posix_relpath("docs/a/b.md", "docs/c"), "../a/b.md");
        assert_eq!(posix_relpath("docs/a/b.md", "docs/a"), "b.md");
        assert_eq!(posix_relpath("README.md", ""), "README.md");
        assert_eq!(posix_relpath("docs", "docs"), ".");
    }

    #[test]
    fn slugs_follow_github() {
        assert_eq!(slug("The `foo` Bar: 1.2"), "the-foo-bar-12");
        assert_eq!(slug("[Link text](x.md) and_more"), "link-text-and_more");
    }

    #[test]
    fn fenced_code_is_not_prose() {
        let text = "one\n```\ncode\n```\ntwo";
        assert_eq!(prose_of(text), [(1, "one".to_owned()), (5, "two".to_owned())]);
    }

    #[test]
    fn sentences_are_counted_without_abbreviations() {
        assert_eq!(sentence_count("One. Two. Three."), 3);
        assert_eq!(sentence_count("See e.g. The thing. Then it ends."), 2);
        assert_eq!(sentence_count("A vs. The other. Done."), 2);
        // An initial before the stop is not a sentence end.
        assert_eq!(sentence_count("Use A. B. Then go."), 1);
        assert_eq!(sentence_count("No end here"), 1);
        assert_eq!(sentence_count("Really? Yes! Fine."), 3);
    }

    #[test]
    fn a_paragraph_over_the_limit_is_found() {
        let lines: Vec<(usize, String)> = [
            "One is here. Two is here. Three is here.",
            "Four is here. Five is here.",
            "",
            "- A list item. Another sentence. And more. And more. And more.",
            "",
            "Status: Done. A. B. C. D. E. F.",
        ]
        .iter()
        .enumerate()
        .map(|(i, l)| (i + 1, (*l).to_owned()))
        .collect();
        assert_eq!(long_paragraphs("docs/x.md", &lines), ["docs/x.md:1: paragraph of 5 sentences"]);
    }

    #[test]
    fn voice_rules_flag_the_banned_forms() {
        assert_eq!(voice_findings("It is robust \u{2014} really."), ["em dash", "banned word: robust"]);
        assert_eq!(voice_findings("The behavior of color."), ["American spelling: behavior", "American spelling: color"]);
        assert_eq!(voice_findings("It is not just fast, it's small."), ["manufactured contrast"]);
        assert!(voice_findings("A `robust` thing in code and https://robust.example").is_empty());
        assert_eq!(voice_findings("a licence, this license to use"), ["American spelling: license "]);
        assert!(voice_findings("The realization came.").is_empty());
    }

    #[test]
    fn history_headings_are_recognised() {
        assert!(HISTORY_HEADING.is_match("Update on 2026-01-02"));
        assert!(HISTORY_HEADING.is_match("As built"));
        assert!(HISTORY_HEADING.is_match("3. History"));
        assert!(!HISTORY_HEADING.is_match("How the design works"));
    }

    #[test]
    fn headings_and_anchors_are_matched() {
        let m = HEADING.captures("## The Title ##").unwrap();
        assert_eq!(&m[2], "The Title");
        assert!(RUN_IN.is_match("- **Sky.** Text"));
        let l = LINK.captures("see [x](../a.md#sec \"t\") now").unwrap();
        assert_eq!(&l[1], "../a.md#sec");
    }

    #[test]
    fn the_tree_rule_names_real_crates() {
        let dir = std::env::temp_dir().join(format!("xtask-tree-{}", std::process::id()));
        fs::create_dir_all(dir.join("crates/formats/tags")).unwrap();
        assert_eq!(tree_problem(&dir, "docs/formats/tags/a.md"), None);
        assert_eq!(tree_problem(&dir, "docs/formats/notes/a.md"), None);
        assert_eq!(tree_problem(&dir, "docs/dev/anything/a.md"), None);
        assert_eq!(tree_problem(&dir, "docs/formats/a.md"), None);
        assert_eq!(
            tree_problem(&dir, "docs/formats/nope/a.md").as_deref(),
            Some("docs/formats/nope/ is not crates/formats/nope (or a listed family)")
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
