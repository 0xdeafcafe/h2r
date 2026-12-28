//! A project's history in Git (docs/apps/studio/project-history.md): the
//! authoring root is an optional Git repository, kept apart from the data
//! root (the disc's tags, the derived maps), which never sits in one.
//!
//! Everything goes through the `git` command, so the user's own Git client,
//! hooks, credential helper and `git lfs` see the same repository. Studio
//! never talks to a remote here (no fetch, push or merge), never forces, and
//! only works in the repository the user opened or started.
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
//! | [`Repo::recent`] | `git log HEAD`, each commit with the local branches at it |
//! | [`Repo::under`] | `git log HEAD -- <folder>` |
//! | [`Repo::changed`], [`Repo::bytes`] | `git diff-tree` and `git cat-file blob` of a commit, and of the one before it |
//! | [`Repo::branches`] | `git for-each-ref refs/heads` |
//! | [`Repo::fork`] | `git branch --no-track <name> <commit>`, then [`Repo::switch`] when asked |
//! | [`Repo::switch`] | `git switch --no-guess <name>`, never `--force` or `--discard-changes`, after the safety checks |
//! | [`Repo::expect`] | none: the [`Status::state`] read before an edit must still hold |
use hostfs::PathExt;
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
        if let Ok(real) = at.fs_canonicalize() {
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
    hostfs::create_dir_all(root).map_err(|e| Error::Io(root.to_path_buf(), e.to_string()))?;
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
    /// The commit `HEAD` names (the full id), `None` before the first.
    pub head: Option<String>,
    pub entries: Vec<Entry>,
    /// A fingerprint of the branch, `HEAD`, every changed path and its
    /// working file's size and time. An edit made from what was read passes
    /// it back ([`Repo::expect`]) and is refused once it no longer holds.
    pub state: String,
}

/// One local branch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Branch {
    pub name: String,
    /// The commit it names (the full id) and its short form.
    pub head: String,
    pub short: String,
    /// `HEAD` is on it.
    pub current: bool,
    /// Its commit's subject and ISO 8601 committer date.
    pub subject: String,
    pub date: String,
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
    /// The local branches at this commit (in [`Repo::recent`] only).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub branches: Vec<String>,
}

/// The record format of [`Repo::history`] and [`Repo::recent`]: id, author,
/// date, subject and the local branches at the commit.
const LOG_FORMAT: &str = "--format=%H%x1f%an%x1f%aI%x1f%s%x1f%D%x1e";

fn commits(out: Vec<u8>) -> Vec<Commit> {
    text(out)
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
                // `HEAD -> main, fork` with the decorations kept to
                // refs/heads; a detached HEAD shows as `HEAD`.
                branches: f
                    .next()
                    .unwrap_or_default()
                    .split(", ")
                    .map(|d| d.trim().trim_start_matches("HEAD -> "))
                    .filter(|d| !d.is_empty() && *d != "HEAD")
                    .map(str::to_owned)
                    .collect(),
            })
        })
        .collect()
}

/// FNV-1a: a fingerprint that stays the same across runs and builds.
fn fnv(bytes: &[u8], mut h: u64) -> u64 {
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// A local branch name Git accepts, never an option or a path trick.
fn branch_name(root: &Path, name: &str) -> Result<String, Error> {
    let name = name.trim();
    if name.is_empty()
        || name.starts_with('-')
        || name.contains("..")
        || name.contains("@{")
        || name == "HEAD"
    {
        return Err(refused(format!(
            "{name:?} is not a branch name: letters, digits, '-', '_', '/' and '.'"
        )));
    }
    let out = run(root, &["check-ref-format", "--branch", name]).map_err(|_| {
        refused(format!(
            "{name:?} is not a branch name Git accepts (no spaces, '~', '^', ':', '?', '*' or '[')"
        ))
    })?;
    Ok(text(out).trim().to_owned())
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
        if !dir.fs_is_dir() {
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
            let had = hostfs::read_to_string(&path).unwrap_or_default();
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
            hostfs::write(&path, out).map_err(|e| Error::Io(path.clone(), e.to_string()))?;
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
        let head = self.commit_of("HEAD");
        let state = self.fingerprint(branch.as_deref(), head.as_deref(), &entries);
        Ok(Status {
            root: self.root.display().to_string(),
            branch,
            has_commits: head.is_some(),
            head,
            entries,
            state,
        })
    }

    /// The full commit id `rev` (a commit id, short or full, or a branch)
    /// names, if it names one.
    pub fn resolve(&self, rev: &str) -> Option<String> {
        self.commit_of(rev.trim())
    }

    fn commit_of(&self, rev: &str) -> Option<String> {
        if rev.starts_with('-') {
            return None;
        }
        run(
            &self.root,
            &["rev-parse", "--verify", "-q", &format!("{rev}^{{commit}}")],
        )
        .ok()
        .map(|o| text(o).trim().to_owned())
        .filter(|id| !id.is_empty())
    }

    fn fingerprint(&self, branch: Option<&str>, head: Option<&str>, entries: &[Entry]) -> String {
        let mut h = 0xcbf2_9ce4_8422_2325;
        h = fnv(branch.unwrap_or("\0detached").as_bytes(), h);
        h = fnv(head.unwrap_or("\0unborn").as_bytes(), h);
        for e in entries {
            let line = format!("\n{}|{:?}|{:?}|{:?}", e.path, e.from, e.staged, e.unstaged);
            h = fnv(line.as_bytes(), h);
            // A file edited again after it was read changes the state too.
            if let Ok(meta) = hostfs::metadata(self.root.join(&e.path)) {
                let at = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos());
                h = fnv(format!("|{}|{at}", meta.len()).as_bytes(), h);
            }
        }
        format!("{h:016x}")
    }

    /// The status, refused when `state` (a [`Status::state`] read before)
    /// no longer holds: a file, the index, the branch or `HEAD` changed
    /// since, so an edit made from that view could act on something unseen.
    pub fn expect(&self, state: &str) -> Result<Status, Error> {
        let now = self.status()?;
        if now.state != state {
            return Err(refused(
                "the project changed since it was read (a file, what is staged, the branch or the last commit): refresh and look again",
            ));
        }
        Ok(now)
    }

    /// The local branches, the one `HEAD` is on first, then by their last
    /// commit, newest first.
    pub fn branches(&self) -> Result<Vec<Branch>, Error> {
        let out = run(
            &self.root,
            &[
                "for-each-ref",
                "--sort=-committerdate",
                "--format=%(refname:short)%1f%(objectname)%1f%(HEAD)%1f%(subject)%1f%(committerdate:iso-strict)%1e",
                "refs/heads",
            ],
        )?;
        let mut list: Vec<Branch> = text(out)
            .split('\x1e')
            .filter_map(|rec| {
                let mut f = rec.trim_start_matches('\n').split('\x1f');
                let name = f.next().filter(|n| !n.is_empty())?.to_owned();
                let head = f.next()?.to_owned();
                Some(Branch {
                    short: head.chars().take(8).collect(),
                    head,
                    name,
                    current: f.next()? == "*",
                    subject: f.next()?.to_owned(),
                    date: f.next()?.to_owned(),
                })
            })
            .collect();
        list.sort_by_key(|b| !b.current);
        Ok(list)
    }

    /// The project's last commits from `HEAD`, newest first, each with the
    /// local branches at it; `limit` caps them (30 when none).
    pub fn recent(&self, limit: Option<usize>) -> Result<Vec<Commit>, Error> {
        if !self.has_commits() {
            return Ok(Vec::new());
        }
        let n = format!("-n{}", limit.unwrap_or(30).max(1));
        let out = run(
            &self.root,
            &[
                "log",
                &n,
                "--decorate-refs=refs/heads/",
                LOG_FORMAT,
                "HEAD",
                "--",
            ],
        )?;
        Ok(commits(out))
    }

    /// Forks the local branch `name` at `from` (a commit id or a local
    /// branch; `HEAD` when none) and, with `switch`, switches to it. Refused
    /// before the first commit, for a name Git does not accept or that is
    /// taken, for a `from` that names no commit, and, with `switch`, when
    /// the switch would be refused (checked before the branch is made, so
    /// a refusal leaves nothing behind). Forking at `HEAD` and switching
    /// keeps every pending change: no file moves.
    pub fn fork(&self, name: &str, from: Option<&str>, switch: bool) -> Result<Branch, Error> {
        let status = self.status()?;
        let Some(head) = status.head.clone() else {
            return Err(refused(
                "no commits yet: commit the project once, then fork a branch from it",
            ));
        };
        let name = branch_name(&self.root, name)?;
        if self.commit_of(&format!("refs/heads/{name}")).is_some() {
            return Err(refused(format!(
                "a branch {name} already exists: pick another name, or switch to it"
            )));
        }
        let at = match from.map(str::trim).filter(|f| !f.is_empty()) {
            None => head,
            Some(rev) => self
                .commit_of(rev)
                .ok_or_else(|| refused(format!("{rev:?} names no commit of this project")))?,
        };
        if switch {
            self.switch_check(&status, &at, &name)?;
        }
        run(&self.root, &["branch", "--no-track", &name, &at])?;
        if switch {
            run(&self.root, &["switch", "-q", "--no-guess", &name]).map_err(|e| {
                match switch_refused(e) {
                    Error::Refused(why) => refused(format!(
                        "the branch {name} was made but not switched to: {why}"
                    )),
                    other => other,
                }
            })?;
        }
        self.branches()?
            .into_iter()
            .find(|b| b.name == name)
            .ok_or_else(|| refused(format!("the branch {name} was not made")))
    }

    /// Whether switching to `name` moves files: its commit differs from
    /// `HEAD`. Refused for a name that is no local branch.
    pub fn switch_moves(&self, name: &str) -> Result<bool, Error> {
        let target = self.local(name)?;
        Ok(self.commit_of("HEAD").as_deref() != Some(target.as_str()))
    }

    fn local(&self, name: &str) -> Result<String, Error> {
        let name = branch_name(&self.root, name)?;
        self.commit_of(&format!("refs/heads/{name}")).ok_or_else(|| {
            refused(format!(
                "{name} is not a local branch of this project (Studio switches only between local branches)"
            ))
        })
    }

    /// Switches to the local branch `name` without losing anything: a
    /// branch at `HEAD`'s commit always (pending changes stay as they are);
    /// another only with nothing pending in tracked files, nothing
    /// conflicted, no merge or rebase under way, and no commit on a
    /// detached `HEAD` that no branch holds. Git itself still refuses to
    /// overwrite an untracked file; Studio never forces.
    pub fn switch(&self, name: &str) -> Result<(), Error> {
        let target = self.local(name)?;
        let name = branch_name(&self.root, name)?;
        let status = self.status()?;
        if status.branch.as_deref() == Some(name.as_str()) {
            return Err(refused(format!("already on {name}")));
        }
        self.switch_check(&status, &target, &name)?;
        run(&self.root, &["switch", "-q", "--no-guess", &name])
            .map(drop)
            .map_err(switch_refused)
    }

    fn switch_check(&self, status: &Status, target: &str, name: &str) -> Result<(), Error> {
        for marker in ["MERGE_HEAD", "rebase-merge", "rebase-apply", "CHERRY_PICK_HEAD", "REVERT_HEAD"] {
            let rel = run(&self.root, &["rev-parse", "--git-path", marker])
                .map(|o| text(o).trim().to_owned())?;
            if self.root.join(rel).fs_exists() {
                return Err(refused(
                    "a merge, rebase, cherry-pick or revert is under way: finish or abort it in Git first",
                ));
            }
        }
        if status
            .entries
            .iter()
            .any(|e| e.staged == Some(Change::Conflicted))
        {
            return Err(refused("a path is conflicted: resolve it first"));
        }
        if status.head.as_deref() == Some(target) {
            // The same commit: no file changes, pending work stays put.
            return Ok(());
        }
        let pending: Vec<&str> = status
            .entries
            .iter()
            .filter(|e| e.staged.is_some() || e.unstaged.is_some_and(|c| c != Change::Untracked))
            .map(|e| e.path.as_str())
            .collect();
        if !pending.is_empty() {
            return Err(refused(format!(
                "{} changed file{} ({}) would be carried onto {name} or clash with it: commit them, or fork a branch here to keep them, then switch",
                pending.len(),
                if pending.len() == 1 { "" } else { "s" },
                pending.iter().take(3).copied().collect::<Vec<_>>().join(", ")
            )));
        }
        if status.branch.is_none()
            && let Some(head) = &status.head
        {
            let holders = run(
                &self.root,
                &["for-each-ref", "--contains", head, "--format=%(refname)", "refs/heads"],
            )?;
            if text(holders).trim().is_empty() {
                return Err(refused(
                    "HEAD is detached on commits no branch holds: fork a branch here first, or they would be left behind",
                ));
            }
        }
        Ok(())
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
            &["log", &n, "--follow", "--decorate-refs=refs/heads/", LOG_FORMAT, "--", path],
        )?;
        let mut list = commits(out);
        // An asset's log names no branches: that is the project log's.
        for c in &mut list {
            c.branches.clear();
        }
        Ok(list)
    }

    /// The commits that changed anything in the folder `dir` ("" for the
    /// whole repository), newest first, at most `limit`.
    pub fn under(&self, dir: &str, limit: usize) -> Result<Vec<Commit>, Error> {
        if !self.has_commits() {
            return Ok(Vec::new());
        }
        let n = format!("-n{}", limit.max(1));
        let args = ["log", &n, "--decorate-refs=refs/heads/", LOG_FORMAT, "HEAD", "--", folder(dir)?];
        Ok(commits(run(&self.root, &args)?))
    }

    /// The files of the folder `dir` that commit `id` changed, by the
    /// repository's paths. One that was renamed went and came, and a merge
    /// has none of its own.
    pub fn changed(&self, id: &str, dir: &str) -> Result<Vec<String>, Error> {
        let id = self.commit_of(id).ok_or_else(|| refused(format!("{id:?} is no commit here")))?;
        let args = ["diff-tree", "-r", "--root", "--no-commit-id", "--name-only", "--no-renames", "-z", &id, "--", folder(dir)?];
        Ok(text(run(&self.root, &args)?).split('\0').filter(|p| !p.is_empty()).map(str::to_owned).collect())
    }

    /// The file `path` as commit `id` has it, or as the one before it had it
    /// (`before`). `None` where it was not there. A file kept in Git LFS is
    /// read from the copy this machine has, else it is its pointer: nothing
    /// is fetched.
    pub fn bytes(&self, id: &str, path: &str, before: bool) -> Option<Vec<u8>> {
        let id = self.commit_of(id)?;
        let path = checked(path).ok()?;
        let bytes = run(&self.root, &["cat-file", "blob", &format!("{id}{}:{path}", if before { "^" } else { "" })]).ok()?;
        Some(self.large(&bytes).unwrap_or(bytes))
    }

    /// The file an LFS pointer stands for, where this machine has it.
    fn large(&self, pointer: &[u8]) -> Option<Vec<u8>> {
        let words = std::str::from_utf8(pointer).ok().filter(|t| t.starts_with("version https://git-lfs"))?;
        let oid = words.lines().find_map(|l| l.strip_prefix("oid sha256:"))?.trim();
        if oid.len() != 64 || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let of = text(run(&self.root, &["rev-parse", "--git-common-dir"]).ok()?);
        hostfs::read(self.root.join(of.trim()).join("lfs/objects").join(&oid[..2]).join(&oid[2..4]).join(oid)).ok()
    }
}

/// A folder of the repository as Git takes one.
fn folder(dir: &str) -> Result<&str, Error> {
    if dir.is_empty() { Ok(".") } else { checked(dir) }
}

/// Git's own refusal to switch (an untracked file it would overwrite) as a
/// Studio refusal: nothing was changed.
fn switch_refused(e: Error) -> Error {
    match e {
        Error::Git { why, .. } => refused(format!(
            "Git would not switch, so nothing changed: {why}"
        )),
        other => other,
    }
}

/// Whether `text` has no header comment of its own yet.
fn had_comment_free(text: &str) -> bool {
    !text.lines().any(|l| l.starts_with("# Studio:"))
}
