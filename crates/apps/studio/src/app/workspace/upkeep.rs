//! The workspace's long reads, on threads of their own: the bytes of
//! everything it holds, and what a clean-up takes away
//! (docs/tools/workspace/tag-workspace.md, "Size and cleanup"). Each walks
//! every file of the tree, 200,000 of a whole disc's, so the window goes on
//! beside them. A call made without the socket reads inline.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use super::{Sizes, UNUSED_AFTER, newest, subdirs};
use crate::app::App;
use crate::app::side_reads::Behind;

type Pruned = Result<Value, String>;

/// The reads under way.
#[derive(Default)]
pub(super) struct Upkeep {
    /// The sizes being walked.
    sizes: Option<Receiver<Sizes>>,
    /// A clean-up under way, or done and not yet answered: whether it only
    /// says what would go.
    prune: Option<(bool, Prune)>,
}

enum Prune {
    Running(Receiver<Pruned>),
    Done(Pruned),
}

/// `read` on a thread, which wakes the window when it is done.
fn aside<T: Send + 'static>(name: &str, read: impl FnOnce() -> T + Send + 'static) -> Result<Receiver<T>, String> {
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _ = tx.send(read());
            crate::app::new_map::wake();
        })
        .map_err(|e| format!("starting it: {e}"))?;
    Ok(rx)
}

impl App {
    /// The sizes, or null while they are walked: over the socket a thread
    /// walks them, and the call answers without.
    pub(super) fn workspace_sizes(&mut self) -> Value {
        self.poll_upkeep();
        if let Some(sizes) = &self.workspace.sizes {
            return sizes.json();
        }
        let (tree, data) = (self.tags_root(), self.data_root());
        let walk = move || Sizes::walk(&tree, &data.join("workspace"), &data.join("maps"));
        if !self.reads.socket {
            return self.workspace.sizes.insert(walk()).json();
        }
        if self.workspace.upkeep.sizes.is_none() {
            self.workspace.upkeep.sizes = aside("workspace sizes", walk).ok();
        }
        Value::Null
    }

    /// The tree is another one: the sizes are walked again when asked for.
    pub(super) fn forget_sizes(&mut self) {
        self.workspace.sizes = None;
        self.workspace.upkeep.sizes = None;
    }

    /// `workspace.prune`: raw resources nothing names (no tag, manifest or
    /// extent table), generated layers no project asks for, and build caches
    /// unused for a week. The tree itself is never pruned in part. With
    /// `dry_run`, what would go. Project outputs are the map packages under
    /// `<data>/maps/`, not pruned here.
    pub fn workspace_prune(&mut self, dry_run: bool) -> Pruned {
        self.poll_upkeep();
        let answer = match self.workspace.upkeep.prune.take() {
            Some((asked, Prune::Done(done))) if asked == dry_run => done,
            Some(running @ (_, Prune::Running(_))) => {
                self.workspace.upkeep.prune = Some(running);
                self.reads.behind = Some(Behind::Prune);
                return Err("a clean-up of the workspace is under way".to_owned());
            }
            _ => {
                if self.workspace.job.is_some() {
                    return Err("the disc is being read into the workspace; clean it up when that is done".to_owned());
                }
                let (tree, data, roots) = (self.tags_root(), self.data_root(), self.project_roots());
                let read = move || prune(tree, data, &roots, dry_run);
                if self.reads.socket {
                    let rx = aside("workspace prune", read)?;
                    self.workspace.upkeep.prune = Some((dry_run, Prune::Running(rx)));
                    self.reads.behind = Some(Behind::Prune);
                    return Err("a clean-up of the workspace is under way".to_owned());
                }
                read()
            }
        };
        if !dry_run {
            self.forget_sizes();
        }
        answer
    }

    /// Takes what the threads have read.
    pub(super) fn poll_upkeep(&mut self) {
        let upkeep = &mut self.workspace.upkeep;
        if let Some(rx) = &upkeep.sizes {
            match rx.try_recv() {
                Ok(sizes) => {
                    self.workspace.sizes = Some(sizes);
                    upkeep.sizes = None;
                }
                Err(TryRecvError::Disconnected) => upkeep.sizes = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some((_, state)) = &mut upkeep.prune
            && let Prune::Running(rx) = state
        {
            match rx.try_recv() {
                Ok(done) => *state = Prune::Done(done),
                Err(TryRecvError::Disconnected) => *state = Prune::Done(Err("the clean-up stopped; the Log says why".to_owned())),
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    /// What is under way, for the footer.
    pub(crate) fn workspace_upkeep(&self) -> Option<&'static str> {
        let upkeep = &self.workspace.upkeep;
        if self.workspace_pruning() {
            return Some("Cleaning up the workspace");
        }
        upkeep.sizes.is_some().then_some("Measuring the workspace")
    }

    /// Whether a clean-up is under way.
    pub(crate) fn workspace_pruning(&self) -> bool {
        matches!(self.workspace.upkeep.prune, Some((_, Prune::Running(_))))
    }
}

/// The clean-up itself, over the disk alone.
fn prune(tree: PathBuf, data: PathBuf, roots: &::workspace::project::Roots, dry_run: bool) -> Pruned {
    let workspace = data.join("workspace");
    let mut bytes = 0u64;
    let mut removed: Vec<String> = Vec::new();
    // Raw resources nothing names: a tag file, a manifest's low-detail
    // region, or an extent table (the store's maps and the level
    // images under `<data>/store/images/`).
    if tree.join("repo.txt").exists() {
        let images = ::workspace::level::images_dir(&data);
        let pruned = tags::repo::prune::prune_raws(&tree, &[images], Duration::ZERO, dry_run)
            .map_err(|e| e.to_string())?;
        bytes += pruned.bytes;
        removed = pruned.removed;
    }
    // Generated layers no project asks for: each project's stack is
    // opened without writing, and its authored layer's fingerprint is
    // kept. When a stack does not open, every layer is kept and
    // `generated_why` says why: nothing is removed on a guess.
    let (wanted, generated_why) = match ::workspace::project::wanted_layers(roots) {
        Ok(w) => (Some(w), None),
        Err(why) => (None, Some(why)),
    };
    let generated = workspace.join(::workspace::authored::GENERATED_DIR);
    let mut generated_removed = Vec::new();
    let mut generated_kept = Vec::new();
    for (name, size) in subdirs(&generated) {
        if wanted.as_ref().is_none_or(|w| w.contains(&name)) {
            generated_kept.push(name);
            continue;
        }
        bytes += size;
        if !dry_run {
            let _ = std::fs::remove_dir_all(generated.join(&name));
        }
        generated_removed.push(name);
    }
    // Build caches unused for a week.
    let mut caches = Vec::new();
    for (name, size) in subdirs(&workspace.join("build")) {
        let dir = workspace.join("build").join(&name);
        let Some(used) = newest(&dir) else { continue };
        let unused = SystemTime::now().duration_since(used).unwrap_or_default();
        if unused < UNUSED_AFTER {
            continue;
        }
        bytes += size;
        caches.push(json!({
            "name": name,
            "unused_days": unused.as_secs() / 86_400,
        }));
        if !dry_run {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
    Ok(json!({
        "dry_run": dry_run,
        "raw_removed": removed.len(),
        "raw": removed,
        "generated_removed": generated_removed,
        "generated_kept": generated_kept,
        "generated_why": generated_why,
        "caches_removed": caches,
        // Project outputs are map packages under <data>/maps/, which
        // the map items name: none are pruned here.
        "outputs_removed": [],
        "bytes": bytes,
    }))
}
