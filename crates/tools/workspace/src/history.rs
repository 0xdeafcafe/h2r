//! A project's history in Git (docs/apps/studio/project-history.md): the
//! authoring root is an optional Git repository, kept apart from the data
//! root (the disc's tags, the derived maps), which never sits in one.
//!
//! Everything goes through the `git` command, so the user's own Git client,
//! hooks, credential helper and `git lfs` see the same repository. Studio
//! never talks to a remote here (no fetch, push, branch or merge).
//!
//! | Call | Git |
//! |---|---|
//! | [`init`] | `git init`, then the ignore and attribute rules ([`IGNORE`], [`ATTRIBUTES`]), written before any asset is added |
//! | [`Repo::open`] | `git rev-parse --show-toplevel` |
//! | [`Repo::status`] | `git status --porcelain=v1 -z -uall` |
//! | [`Repo::diff`] | `git diff` (`--cached` when staged, `--no-index` for a new file) |
//! | [`Repo::stage`], [`Repo::unstage`] | `git add -A --`, `git reset -q --` |
//! | [`Repo::commit`] | `git commit -m` |
//! | [`Repo::restore`] | `git restore --source=HEAD --staged --worktree --` |
//! | [`Repo::history`] | `git log --follow -- <path>` |
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;

use crate::project::git_checkout;

/// The rules for what is derived: a built map, a package's build output and
/// the editor's own scratch are never committed. The sources are.
pub const IGNORE: &str = "\
# Studio: derived outputs are rebuilt from the sources, never committed.
/maps/
/cache/
/out/
/workspace/generated/
*.map
*.h2package
# Editor scratch and platform litter.
*.tmp
*.swp
.DS_Store
Thumbs.db
";

/// The binary art and audio a project holds, kept in Git LFS when the user
/// has set LFS up (`git lfs install`; Studio runs no LFS host). Without it
/// Git ignores the attribute and stores the bytes as they are.
pub const ATTRIBUTES: &str = "\
# Studio: binary sources go through Git LFS when it is installed.
*.png filter=lfs diff=lfs merge=lfs -text
*.jpg filter=lfs diff=lfs merge=lfs -text
*.jpeg filter=lfs diff=lfs merge=lfs -text
*.tga filter=lfs diff=lfs merge=lfs -text
*.dds filter=lfs diff=lfs merge=lfs -text
*.wav filter=lfs diff=lfs merge=lfs -text
*.ogg filter=lfs diff=lfs merge=lfs -text
*.flac filter=lfs diff=lfs merge=lfs -text
*.mp3 filter=lfs diff=lfs merge=lfs -text
*.glb filter=lfs diff=lfs merge=lfs -text
*.fbx filter=lfs diff=lfs merge=lfs -text
";

/// What stops a history call.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A refusal that names why and what to do.
    #[error("{0}")]
    Refused(String),
    /// `git` ran and said no.
    #[error("git {args}: {why}")]
    Git { args: String, why: String },
    /// `git` is not installed or did not start.
    #[error("git did not run: {0}")]
    Spawn(String),
    #[error("{}: {}", .0.display(), .1)]
    Io(PathBuf, String),
}

fn refused(why: impl Into<String>) -> Error {
    Error::Refused(why.into())
}

/// Whether `inner` is `outer` or below it, by their absolute paths with
/// symlinks resolved as far as they exist.
fn within(inner: &Path, outer: &Path) -> bool {
    resolved(inner).starts_with(resolved(outer))
}

fn resolved(p: &Path) -> PathBuf {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|d| d.join(p))
            .unwrap_or_else(|_| p.to_path_buf())
    };
    // The deepest ancestor that exists is resolved; the rest is appended.
    let mut tail = Vec::new();
    let mut at = abs.as_path();
    loop {
        if let Ok(real) = at.canonicalize() {
            return tail.iter().rev().fold(real, |acc, c| acc.join(c));
        }
        match (at.parent(), at.file_name()) {
            (Some(parent), Some(name)) => {
                tail.push(name.to_owned());
                at = parent;
            }
            _ => return abs,
        }
    }
}

/// The authoring root must not hold game data: the data root and the tag
/// tree are the disc's content and never sit in a repository
/// ([`crate::project::Roots::refuse_checkout`] refuses the builds that
/// would). `root` is refused when it is, contains or lies inside either.
pub fn refuse_data_root(root: &Path, data: &Path, tree: &Path) -> Result<(), Error> {
    for (what, dir) in [("data root", data), ("tag tree", tree)] {
        if within(dir, root) || within(root, dir) {
            return Err(refused(format!(
                "{} is the {what} or holds it: the {what} is game data made from your disc and never sits in a repository; choose an authoring folder of its own",
                root.display()
            )));
        }
    }
    Ok(())
}

/// Starts a history at `root` (made when missing): `git init`, with the
/// ignore and attribute rules written first, so the first status already
/// leaves the derived outputs out. Refused inside another checkout (a nested
/// repository is never made silently: open that one, or pick another
/// folder) and when `root` already is one.
pub fn init(root: &Path) -> Result<Repo, Error> {
    if let Some(parent) = git_checkout(root) {
        return Err(refused(if resolved(&parent) == resolved(root) {
            format!("{} already has a Git repository: open it", root.display())
        } else {
            format!(
                "{} is inside the Git checkout {}: open that one, or choose another folder (Studio does not nest repositories)",
                root.display(),
                parent.display()
            )
        }));
    }
    std::fs::create_dir_all(root).map_err(|e| Error::Io(root.to_path_buf(), e.to_string()))?;
    run(root, &["init", "-q"])?;
    let repo = Repo::open(root)?;
    repo.write_rules()?;
    Ok(repo)
}

/// What a file's two columns of `git status` mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Change {
    Added,
    Modified,
    Deleted,
    Renamed,
    Untracked,
    Conflicted,
    /// Anything else Git reports (a type change, a copy).
    Other,
}

impl Change {
    fn of(c: u8) -> Option<Self> {
        match c {
            b' ' => None,
            b'A' => Some(Self::Added),
            b'M' => Some(Self::Modified),
            b'D' => Some(Self::Deleted),
            b'R' => Some(Self::Renamed),
            b'U' => Some(Self::Conflicted),
            b'?' => Some(Self::Untracked),
            _ => Some(Self::Other),
        }
    }
}

/// One path of the status.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Entry {
    /// Relative to the repository root, with `/`.
    pub path: String,
    /// The path a rename came from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Staged: in the index against `HEAD`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub staged: Option<Change>,
    /// Unstaged: in the working copy against the index (or untracked).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unstaged: Option<Change>,
}

/// The repository's state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Status {
    pub root: String,
    /// The branch, or `None` on a detached `HEAD`.
    pub branch: Option<String>,
    /// Whether any commit exists.
    pub has_commits: bool,
    pub entries: Vec<Entry>,
}

/// A path's diff.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Diff {
    pub path: String,
    pub staged: bool,
    /// A binary file (a bitmap, a sound): no text, its sizes instead.
    pub binary: bool,
    /// The unified diff, empty for a binary file.
    pub text: String,
    /// Lines added and removed (zero for a binary file).
    pub added: u32,
    pub removed: u32,
}

/// One commit of a path's history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Commit {
    pub id: String,
    pub short: String,
    pub author: String,
    /// ISO 8601, the author date.
    pub date: String,
    pub subject: String,
}

/// An open repository.
#[derive(Clone, Debug)]
pub struct Repo {
    root: PathBuf,
}

fn git(root: &Path) -> Command {
    let mut c = Command::new("git");
    c.current_dir(root)
        // Quoted paths, prompts and a pager would all garble or hang.
        .args(["-c", "core.quotepath=off", "-c", "core.pager=cat"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C");
    c
}

/// Runs git at `root`; its stdout, or the failure.
fn run(root: &Path, args: &[&str]) -> Result<Vec<u8>, Error> {
    let out = git(root)
        .args(args)
        .output()
        .map_err(|e| Error::Spawn(e.to_string()))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(Error::Git {
            args: args.join(" "),
            why: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        })
    }
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8_lossy(&bytes).into_owned()
}

/// A path that stays inside the repository: relative, no `..`.
fn checked(path: &str) -> Result<&str, Error> {
    let p = Path::new(path);
    if path.is_empty()
        || p.is_absolute()
        || p.components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(refused(format!(
            "{path:?} is not a path inside the repository (relative, no ..)"
        )));
    }
    Ok(path)
}

impl Repo {
    /// The repository `dir` is in (its top, even when `dir` is below it).
    pub fn open(dir: &Path) -> Result<Self, Error> {
        if !dir.is_dir() {
            return Err(refused(format!("{} is not a folder", dir.display())));
        }
        let top = run(dir, &["rev-parse", "--show-toplevel"]).map_err(|e| match e {
            Error::Git { .. } => refused(format!(
                "{} is not in a Git repository: start a history there first",
                dir.display()
            )),
            other => other,
        })?;
        Ok(Self {
            root: PathBuf::from(text(top).trim()),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Adds the rules that are missing to `.gitignore` and the attributes
    /// file, keeping the user's lines.
    fn write_rules(&self) -> Result<(), Error> {
        for (name, rules) in [(".gitignore", IGNORE), (".gitattributes", ATTRIBUTES)] {
            let path = self.root.join(name);
            let had = std::fs::read_to_string(&path).unwrap_or_default();
            let missing: Vec<&str> = rules
                .lines()
                .filter(|l| !l.starts_with('#') && !l.is_empty())
                .filter(|l| !had.lines().any(|h| h.trim() == *l))
                .collect();
            if missing.is_empty() {
                continue;
            }
            let mut out = had;
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            if had_comment_free(&out) {
                out.push_str(rules.lines().next().unwrap_or_default());
                out.push('\n');
            }
            for l in missing {
                out.push_str(l);
                out.push('\n');
            }
            std::fs::write(&path, out).map_err(|e| Error::Io(path.clone(), e.to_string()))?;
        }
        Ok(())
    }

    fn has_commits(&self) -> bool {
        run(&self.root, &["rev-parse", "--verify", "-q", "HEAD"]).is_ok()
    }

    /// The branch, the commits' presence and every changed path.
    pub fn status(&self) -> Result<Status, Error> {
        let branch = run(&self.root, &["symbolic-ref", "--short", "-q", "HEAD"])
            .ok()
            .map(|b| text(b).trim().to_owned());
        let raw = run(&self.root, &["status", "--porcelain=v1", "-z", "-uall"])?;
        let mut entries = Vec::new();
        let mut parts = raw.split(|b| *b == 0).filter(|p| !p.is_empty());
        while let Some(rec) = parts.next() {
            if rec.len() < 4 {
                continue;
            }
            let (x, y) = (rec[0], rec[1]);
            let path = text(rec[3..].to_vec());
            // A rename or copy is followed by the path it came from.
            let from = matches!(x, b'R' | b'C')
                .then(|| parts.next().map(|p| text(p.to_vec())))
                .flatten();
            let untracked = x == b'?';
            let conflicted =
                x == b'U' || y == b'U' || (x, y) == (b'A', b'A') || (x, y) == (b'D', b'D');
            entries.push(Entry {
                path,
                from,
                staged: if untracked {
                    None
                } else if conflicted {
                    Some(Change::Conflicted)
                } else {
                    Change::of(x)
                },
                unstaged: if untracked {
                    Some(Change::Untracked)
                } else if conflicted {
                    None
                } else {
                    Change::of(y)
                },
            });
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(Status {
            root: self.root.display().to_string(),
            branch,
            has_commits: self.has_commits(),
            entries,
        })
    }

    /// A path's change: the working copy against the index, or the index
    /// against `HEAD` when `staged`. A new file shows whole. A binary file
    /// (a bitmap, a sound, or the LFS pointer of one) is named as one with
    /// no text.
    pub fn diff(&self, path: &str, staged: bool) -> Result<Diff, Error> {
        let path = checked(path)?;
        let tracked = run(&self.root, &["ls-files", "--error-unmatch", "--", path]).is_ok();
        let args: Vec<&str> = if staged {
            vec![
                "diff",
                "--cached",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--",
                path,
            ]
        } else if tracked {
            vec![
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--",
                path,
            ]
        } else {
            vec![
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--no-index",
                "--",
                "/dev/null",
                path,
            ]
        };
        // `--no-index` exits 1 when the files differ.
        let out = git(&self.root)
            .args(&args)
            .output()
            .map_err(|e| Error::Spawn(e.to_string()))?;
        if !out.status.success() && out.status.code() != Some(1) {
            return Err(Error::Git {
                args: args.join(" "),
                why: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            });
        }
        let body = String::from_utf8_lossy(&out.stdout).into_owned();
        let binary = body.lines().any(|l| {
            l.starts_with("Binary files ")
                || l == "GIT binary patch"
                // Git LFS stores a pointer; the file it stands for is binary.
                || l.trim_start_matches(['+', '-', ' ']).starts_with("version https://git-lfs.github.com")
        });
        let (mut added, mut removed) = (0, 0);
        if !binary {
            for l in body.lines() {
                if l.starts_with('+') && !l.starts_with("+++") {
                    added += 1;
                } else if l.starts_with('-') && !l.starts_with("---") {
                    removed += 1;
                }
            }
        }
        Ok(Diff {
            path: path.to_owned(),
            staged,
            binary,
            text: if binary { String::new() } else { body },
            added,
            removed,
        })
    }

    /// Stages the paths (all changes when none): additions, edits and
    /// deletions, as `git add -A` does.
    pub fn stage(&self, paths: &[String]) -> Result<(), Error> {
        let mut args = vec!["add", "-A", "--"];
        let all = paths.is_empty();
        for p in paths {
            args.push(checked(p)?);
        }
        if all {
            args.push(".");
        }
        run(&self.root, &args).map(drop)
    }

    /// Takes the paths out of the index again (all when none), leaving the
    /// working copy as it is.
    pub fn unstage(&self, paths: &[String]) -> Result<(), Error> {
        let mut args: Vec<&str> = if self.has_commits() {
            vec!["reset", "-q", "--"]
        } else {
            // No `HEAD` to reset to: drop the paths from the index.
            vec!["rm", "-r", "--cached", "-q", "--ignore-unmatch", "--"]
        };
        let all = paths.is_empty();
        for p in paths {
            args.push(checked(p)?);
        }
        if all {
            args.push(".");
        }
        run(&self.root, &args).map(drop)
    }

    /// Commits what is staged; the new commit's id. Refused for an empty
    /// message, with nothing staged, or without a Git identity (which names
    /// how to set it).
    pub fn commit(&self, message: &str) -> Result<String, Error> {
        if message.trim().is_empty() {
            return Err(refused("a commit needs a message"));
        }
        let status = self.status()?;
        if !status.entries.iter().any(|e| e.staged.is_some()) {
            return Err(refused(
                "nothing is staged: stage the files to commit first",
            ));
        }
        if status
            .entries
            .iter()
            .any(|e| e.staged == Some(Change::Conflicted))
        {
            return Err(refused("a path is conflicted: resolve it first"));
        }
        if run(&self.root, &["var", "GIT_AUTHOR_IDENT"]).is_err() {
            return Err(refused(
                "Git has no author identity: run `git config --global user.name \"Your Name\"` and `git config --global user.email you@example.com`, then commit again",
            ));
        }
        run(&self.root, &["commit", "-q", "-m", message])?;
        Ok(text(run(&self.root, &["rev-parse", "HEAD"])?)
            .trim()
            .to_owned())
    }

    /// Puts the paths back as the last commit has them, in the index and the
    /// working copy: edits are discarded, a deleted file returns, a staged
    /// addition is taken out of the index and its file left alone. Refused
    /// for a path with no committed version that is not staged.
    pub fn restore(&self, paths: &[String]) -> Result<(), Error> {
        if paths.is_empty() {
            return Err(refused("name the files to restore"));
        }
        for p in paths {
            let p = checked(p)?;
            let in_head = self.has_commits()
                && run(&self.root, &["cat-file", "-e", &format!("HEAD:{p}")]).is_ok();
            let in_index = run(&self.root, &["ls-files", "--error-unmatch", "--", p]).is_ok();
            if in_head {
                run(
                    &self.root,
                    &[
                        "restore",
                        "--source=HEAD",
                        "--staged",
                        "--worktree",
                        "--",
                        p,
                    ],
                )?;
            } else if in_index {
                // Added since the last commit: only the staging is undone.
                self.unstage(&[p.to_owned()])?;
            } else {
                return Err(refused(format!(
                    "{p} has no committed version to restore (it is new: delete it yourself if you want it gone)"
                )));
            }
        }
        Ok(())
    }

    /// The commits that changed `path`, newest first, following renames;
    /// `limit` caps them (50 when none).
    pub fn history(&self, path: &str, limit: Option<usize>) -> Result<Vec<Commit>, Error> {
        let path = checked(path)?;
        if !self.has_commits() {
            return Ok(Vec::new());
        }
        let n = format!("-n{}", limit.unwrap_or(50).max(1));
        let out = run(
            &self.root,
            &[
                "log",
                &n,
                "--follow",
                "--format=%H%x1f%an%x1f%aI%x1f%s%x1e",
                "--",
                path,
            ],
        )?;
        Ok(text(out)
            .split('\x1e')
            .filter_map(|rec| {
                let mut f = rec.trim_start_matches('\n').split('\x1f');
                let id = f.next().filter(|i| !i.is_empty())?.to_owned();
                Some(Commit {
                    short: id.chars().take(8).collect(),
                    id,
                    author: f.next()?.to_owned(),
                    date: f.next()?.to_owned(),
                    subject: f.next()?.to_owned(),
                })
            })
            .collect())
    }
}

/// Whether `text` has no header comment of its own yet.
fn had_comment_free(text: &str) -> bool {
    !text.lines().any(|l| l.starts_with("# Studio:"))
}
