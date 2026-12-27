//! The git questions xtask asks. Paths are relative to the root.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

pub fn git(root: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .context("could not run git")?;
    if !out.status.success() {
        bail!("git {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(crate::proc::output_text(out.stdout))
}

/// Files that differ between the merge base of `base` and HEAD, and the
/// working tree: committed, staged, unstaged and untracked changes.
pub fn changed_files(root: &Path, base: &str) -> Result<Vec<String>> {
    let merge_base = git(root, &["merge-base", base, "HEAD"])
        .with_context(|| format!("no merge base with {base}; pass --base <rev>"))?;
    let merge_base = merge_base.trim();
    let mut files = BTreeSet::new();
    for f in git(root, &["diff", "--name-only", "--no-renames", "-z", merge_base])?.split('\0') {
        files.insert(f.to_owned());
    }
    for f in git(root, &["ls-files", "--others", "--exclude-standard", "-z"])?.split('\0') {
        files.insert(f.to_owned());
    }
    files.remove("");
    Ok(files.into_iter().collect())
}

/// Uncommitted files: staged, unstaged and untracked.
pub fn dirty_files(root: &Path) -> Result<Vec<String>> {
    let mut files = BTreeSet::new();
    for f in git(root, &["diff", "--name-only", "--no-renames", "-z", "HEAD"])?.split('\0') {
        files.insert(f.to_owned());
    }
    for f in git(root, &["ls-files", "--others", "--exclude-standard", "-z"])?.split('\0') {
        files.insert(f.to_owned());
    }
    files.remove("");
    Ok(files.into_iter().collect())
}

/// The lines naming files outside a crate, for
/// [`crate::workspace::Workspace::outside_inputs`].
/// With a known test closure, look for readers only in those packages.
pub fn outside_grep(root: &Path, dirs: &[&str]) -> Result<String> {
    // Ordinary git pathspecs match '/' in '*', including nested sources.
    let pathspecs = if dirs.is_empty() || dirs.contains(&"") {
        vec!["*.rs".to_owned()]
    } else {
        dirs.iter().map(|dir| format!("{dir}/*.rs")).collect()
    };
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "grep", "-n", "-I", "-E", "-e",
            r#"include(_str|_bytes)?!\(|#\[path|CARGO_MANIFEST_DIR|"/?\.\./|rerun-if-changed=\.\./"#,
            "--",
        ])
        .args(pathspecs)
        .output()
        .context("could not run git grep")?;
    // 1 is "no match".
    if !matches!(out.status.code(), Some(0 | 1)) {
        bail!("git grep failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(crate::proc::output_text(out.stdout))
}

/// One snapshot for the ledger, including the IDs of directories themselves.
/// Keep children in Git order: the library hash depends on that order.
#[derive(Default)]
pub struct HeadTree<'a> {
    ids: HashMap<&'a str, &'a str>,
    children: HashMap<&'a str, Vec<(&'a str, &'a str)>>,
}

impl<'a> HeadTree<'a> {
    pub fn parse(listing: &'a str) -> Result<Self> {
        let mut tree = Self::default();
        for entry in listing.split_terminator('\0') {
            let (info, path) = entry.split_once('\t').context("missing path in git ls-tree output")?;
            let id = info.split_whitespace().nth(2).context("missing object ID in git ls-tree output")?;
            tree.ids.insert(path, id);
            let parent = path.rsplit_once('/').map_or("", |(dir, _)| dir);
            tree.children.entry(parent).or_default().push((id, path));
        }
        Ok(tree)
    }

    pub fn id(&self, path: &str) -> Option<&str> {
        self.ids.get(path).copied()
    }

    pub fn children(&self, dir: &str) -> &[(&str, &str)] {
        self.children.get(dir).map_or(&[], Vec::as_slice)
    }
}

/// The directory holding the disc files: `disc/` beside the main
/// checkout (worktrees share it), else in this one.
pub fn disc_dir(root: &Path) -> Option<PathBuf> {
    let common = git(root, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).ok()?;
    let main = Path::new(common.trim()).parent()?.join("disc");
    [main, root.join("disc")].into_iter().find(|d| d.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_preserves_direct_children_in_git_order_and_indexes_nested_paths() {
        let listing = "040000 tree aa\tc\0\
                       100644 blob bb\tc/a.rs\0\
                       040000 tree cc\tc/a\0\
                       100644 blob dd\tc/a/nested\tname\0\
                       100644 blob ee\tc/z\0";
        let tree = HeadTree::parse(listing).unwrap();
        assert_eq!(tree.id("c"), Some("aa"));
        assert_eq!(tree.id("c/a/nested\tname"), Some("dd"));
        assert_eq!(tree.children("c"), &[("bb", "c/a.rs"), ("cc", "c/a"), ("ee", "c/z")]);
        assert_eq!(tree.id("missing"), None);
        assert!(tree.children("missing").is_empty());
        assert!(HeadTree::parse("malformed\0").is_err());
    }
}
