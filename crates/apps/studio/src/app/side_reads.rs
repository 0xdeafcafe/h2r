//! The reads beside a level's: another map's tags, a bitmap, a
//! mesh of the level or of a model, each on a worker thread so the window
//! never waits on the disc
//! (docs/apps/studio/loading.md, "Beside a level").
//!
//! An action that needs one asks for it ([`App::read_waits`]). While the
//! read runs the action leaves things as they are; the read lands between
//! frames ([`App::poll_reads`]) and the action runs again, taking what was
//! read instead of reading it. Of several asked for of one kind (two
//! bitmaps clicked one after the other) only the newest is acted on.
//!
//! As with a level's open, only the window reads aside
//! ([`super::loading::Loads::background`]). Elsewhere `read_waits` answers
//! that nothing is to wait for, and the action reads inline.
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use geometry_edit::{GeometrySession, Target, TargetRead};
use map::TagId;
use workspace::{hud_arsenal, weapon_draw};

use super::bsp_whole::{StructureRead, read_structure};
use super::tag_browse::{self, SharedCacheFiles};
use super::tag_doc::{TagDoc, TagRead};
use super::textures::{OpenBitmap, read_bitmap};
use super::{Action, App, ToolKind};
use crate::ui::sandbox::load;

/// What a read is of. A `rev` is the open level's
/// ([`scenario_edit::Session::world_rev`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Want {
    /// The tags of map `map` of the source at `library`.
    Tags { library: PathBuf, map: String },
    /// A bitmap of the open level, every image decoded.
    Bitmap { rev: u64, tag: TagId },
    /// A mesh to edit.
    Model { rev: u64, target: Target },
    /// Every area of a structure BSP.
    Structure { rev: u64, tag: TagId, instances: bool },
    /// The level one of the three HUDs is previewed in (`ui::sandbox`).
    Hud(Box<load::Request>),
    /// Every weapon the HUD pages can hold.
    HudWeapons { data: PathBuf, store: PathBuf },
    /// The model a weapon's picture is drawn from.
    HudModel { store: PathBuf, path: String },
}

/// Which reads stand in for one another: the newest ask of a kind is the
/// one acted on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Tags,
    Bitmap,
    Model,
    Hud,
}

impl Want {
    fn kind(&self) -> Kind {
        match self {
            Want::Tags { .. } => Kind::Tags,
            Want::Bitmap { .. } => Kind::Bitmap,
            Want::Model { .. } | Want::Structure { .. } => Kind::Model,
            Want::Hud(_) | Want::HudWeapons { .. } | Want::HudModel { .. } => Kind::Hud,
        }
    }
}

enum Got {
    Tags(TagRead),
    Bitmap(OpenBitmap),
    Model(TargetRead),
    Structure(StructureRead),
    Hud(Box<load::Opened>),
    HudWeapons(Vec<hud_arsenal::Entry>),
    HudModel(weapon_draw::Weapon),
}

type Job = Box<dyn FnOnce() -> Result<Got, String> + Send>;

fn job(label: String, run: impl FnOnce() -> Result<Got, String> + Send + 'static) -> (String, Job) {
    (label, Box::new(run))
}

/// What to do once a read is in.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Then {
    /// Run the action that needed it again.
    Run(Action),
    /// Show map `map` in the Tags tool and turn to that tool
    /// ([`App::show_browse`]).
    Browse { map: String, shared: bool },
    /// Show map `map` in the Tags tool again with `selected`, its edits
    /// discarded ([`App::discard_browsed`]).
    Fresh { map: String, selected: Option<TagId> },
    /// Put a character of map `map` on the Pose page.
    Pose { map: String, object: TagId },
}

struct Pending {
    want: Want,
    /// `Reading shared's tags`.
    label: String,
    started: Instant,
    then: Option<Then>,
    /// Someone comes back for it without a [`Then`] (an agent's held call,
    /// the page strip asking again each frame).
    keep: bool,
    rx: mpsc::Receiver<Result<Got, String>>,
}

/// What a call waits for that ick reads behind the window. The others go on
/// meanwhile (`api::later`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Behind {
    /// The tags of every level.
    Index,
    /// A clean-up of the workspace.
    Prune,
}

/// How a call of the agent API reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Calling {
    /// No call runs: the window's own action.
    #[default]
    No,
    /// The call answers with its read in, so it reads inline.
    Inline,
    /// The call is held until its read is in, then runs again.
    Held,
}

/// The reads in flight and those in, not taken yet.
#[derive(Default)]
pub struct SideReads {
    pending: Vec<Pending>,
    ready: Vec<(Want, Result<Got, String>)>,
    /// Bumped by every ask that waits, so an agent call that waits is told
    /// apart from one that does not (`api::Api::pump`).
    asked: u64,
    calling: Calling,
    /// The call running came over the socket: it can be held.
    pub(crate) socket: bool,
    /// What the call running over the socket found still being read.
    pub(crate) behind: Option<Behind>,
    /// The call running is one that opens a HUD page: it is held while the
    /// HUDs are built, with or without a window.
    pub(crate) hud_call: bool,
}

/// How many reads are kept for whoever asked without a [`Then`].
const READY_KEPT: usize = 4;

/// How many reads of the HUD pages run at once: the three HUDs of Compare.
/// Each holds a level, so weapons clicked one after the other wait their turn.
const HUDS_AT_ONCE: usize = 3;

/// A read (or a save, [`super::saves`]) shorter than this never shows in
/// the footer (it would flash).
pub(super) const SHOWS: Duration = Duration::from_millis(750);

impl SideReads {
    /// Whether a read is in flight.
    pub fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Whether a mesh or a structure is being read, to open once it is here.
    pub(crate) fn opening(&self) -> bool {
        self.pending.iter().any(|p| p.want.kind() == Kind::Model && p.then.is_some())
    }

    /// Changes whenever something waits on a read.
    pub fn asked(&self) -> u64 {
        self.asked
    }

    /// The footer's line for the read running longest, once it is worth one.
    pub(crate) fn running(&self) -> Option<&str> {
        self.pending.iter().find(|p| p.started.elapsed() >= SHOWS).map(|p| p.label.as_str())
    }

    /// Act on no read of `kind` asked for so far: the user has moved on.
    pub(super) fn forget(&mut self, kind: Kind) {
        for p in self.pending.iter_mut().filter(|p| p.want.kind() == kind) {
            p.then = None;
        }
    }

    /// Act on none of the reads asked for so far (another level opens).
    pub(super) fn forget_all(&mut self) {
        for p in &mut self.pending {
            p.then = None;
        }
    }
}

impl App {
    /// Whether reads and saves go to a worker now rather than run inline.
    pub(super) fn aside(&self) -> bool {
        self.loads.reads_aside() && self.reads.calling != Calling::Inline
    }

    /// Whether what `want` names is still to be read: a worker reads it
    /// and `then` follows once it is in, or whoever asked with no `then`
    /// asks again. `false` when it is in (or failed), and wherever reads
    /// run inline: go on, and take it or read it.
    pub(super) fn read_waits(&mut self, want: &Want, then: Option<Then>) -> bool {
        if !self.aside() || self.reads.ready.iter().any(|(w, _)| w == want) {
            return false;
        }
        // A held call runs again itself.
        let then = then.filter(|_| self.reads.calling != Calling::Held);
        if then.is_some() {
            self.reads.forget(want.kind());
        }
        self.start_read(want, then)
    }

    /// Read `want` on a worker, or wait on the read of it that runs. `false`
    /// when it cannot start.
    fn start_read(&mut self, want: &Want, then: Option<Then>) -> bool {
        let keep = then.is_none();
        if let Some(p) = self.reads.pending.iter_mut().find(|p| p.want == *want) {
            p.keep |= keep;
            p.then = then.or(p.then.take());
            self.reads.asked += 1;
            return true;
        }
        let Some((label, job)) = self.read_job(want) else {
            return false;
        };
        let (tx, rx) = mpsc::channel();
        let being_read = super::being_read::BeingRead::begin();
        let spawned = std::thread::Builder::new().name("studio-read".into()).spawn(move || {
            let _being_read = being_read;
            let _ = tx.send(job());
            // The window takes it on its next turn.
            super::new_map::wake();
        });
        if spawned.is_err() {
            return false;
        }
        self.reads.asked += 1;
        self.reads.pending.push(Pending { want: want.clone(), label, started: Instant::now(), then, keep, rx });
        true
    }

    /// The footer's line for reading `want` and the read itself, or `None`
    /// when it cannot start: the inline read says why.
    fn read_job(&self, want: &Want) -> Option<(String, Job)> {
        let tag_name = |tag: TagId| {
            let name = self.shown_tags().tag(tag).map(|t| t.name.as_str()).unwrap_or_default();
            name.rsplit('\\').next().unwrap_or_default().to_owned()
        };
        Some(match want {
            Want::Tags { map, .. } => {
                let source = self.source.as_ref()?;
                let (path, region) = source.location(map).ok()?;
                let shared = SharedCacheFiles::of(source);
                let registry = self.tags.registry();
                let own = map.clone();
                job(format!("Reading {map}'s tags"), move || {
                    let mut m = tag_browse::open_reader(tag_browse::file_reader(&path)?, region, &path.display().to_string())?;
                    let mut doc = TagDoc::new(registry);
                    doc.load(&mut m).map_err(|e| e.to_string())?;
                    drop(m);
                    shared.resolve(&mut doc, &own);
                    doc.into_read().map(Got::Tags).ok_or_else(|| "it holds no tags".to_owned())
                })
            }
            Want::Bitmap { tag, .. } => {
                let (source, name) = self.bitmap_source(*tag).ok()?;
                let (tag, table) = (*tag, self.bump_table());
                job(format!("Reading {}", tag_name(tag)), move || read_bitmap(&source, tag, name, table.as_ref()).map(Got::Bitmap))
            }
            Want::Model { target, .. } => {
                let meshes = self.level_meshes().ok()?;
                let target = *target;
                job(format!("Reading {}", target.id()), move || {
                    let (mut m, mut raw) = meshes.open()?;
                    GeometrySession::read_target(&mut m, &mut raw, target).map(Got::Model).map_err(|e| e.to_string())
                })
            }
            Want::Structure { tag, instances, .. } => {
                let source = self.session.source()?.clone();
                let (tag, instances) = (*tag, *instances);
                job(format!("Reading the whole of {}", tag_name(tag)), move || {
                    read_structure(&source, tag, instances).map(Got::Structure)
                })
            }
            Want::Hud(request) => {
                let open = request.job(self).ok()?;
                job(request.words().to_owned(), move || open().map(|opened| Got::Hud(Box::new(opened))))
            }
            Want::HudWeapons { data, store } => {
                let (data, store) = (data.clone(), store.clone());
                job("Reading the weapons".into(), move || load::weapons(&data, &store).map(Got::HudWeapons))
            }
            Want::HudModel { store, path } => {
                let (store, path) = (store.clone(), path.clone());
                let name = path.rsplit('\\').next().unwrap_or(&path).replace('_', " ");
                job(format!("Reading the {name}"), move || hud_arsenal::model(&store, &path).map(Got::HudModel))
            }
        })
    }

    /// Whether a read of `want` still answers what is open.
    fn read_fits(&self, want: &Want) -> bool {
        match want {
            Want::Tags { library, .. } => self.source.as_ref().is_some_and(|s| s.path() == library),
            Want::Bitmap { rev, .. } | Want::Model { rev, .. } | Want::Structure { rev, .. } => {
                *rev == self.session.world_rev()
            }
            Want::Hud(request) => request.fits(self),
            Want::HudWeapons { store, .. } | Want::HudModel { store, .. } => *store == self.tags_root(),
        }
    }

    /// Take the reads that are in and go on with what waited on them.
    /// [`App::poll_loads`] calls this between frames.
    pub(super) fn poll_reads(&mut self) -> bool {
        let mut landed = Vec::new();
        let mut i = 0;
        while let Some(p) = self.reads.pending.get(i) {
            let got = match p.rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    i += 1;
                    continue;
                }
                Ok(got) => got,
                Err(mpsc::TryRecvError::Disconnected) => Err("the read stopped".into()),
            };
            let p = self.reads.pending.remove(i);
            landed.push((p, got));
        }
        if landed.is_empty() {
            return false;
        }
        for (p, got) in landed {
            // Another level or source since, or nobody waits any more.
            if !self.read_fits(&p.want) || (p.then.is_none() && !p.keep) {
                continue;
            }
            self.reads.ready.push((p.want.clone(), got));
            if let Some(then) = p.then {
                self.run_then(then);
                if !p.keep {
                    self.reads.ready.retain(|(w, _)| *w != p.want);
                }
            }
        }
        let mut ready = std::mem::take(&mut self.reads.ready);
        ready.retain(|(w, _)| self.read_fits(w));
        let over = ready.len().saturating_sub(READY_KEPT);
        ready.drain(..over);
        self.reads.ready = ready;
        crate::ui::sandbox::carry_on(self);
        true
    }

    /// Whether what a HUD page needs is still to be read. The page goes on
    /// ([`crate::ui::sandbox::carry_on`]) once it is in, and an agent's
    /// call that opens the page runs again. `false` when it is in, and
    /// where it is read there and then.
    pub(crate) fn hud_waits(&mut self, want: &Want) -> bool {
        let aside = self.reads.hud_call || (self.loads.background && self.reads.calling == Calling::No);
        if !aside || self.reads.ready.iter().any(|(w, _)| w == want) {
            return false;
        }
        let huds = || self.reads.pending.iter().filter(|p| p.want.kind() == Kind::Hud);
        if huds().count() >= HUDS_AT_ONCE && huds().all(|p| p.want != *want) {
            self.reads.asked += 1;
            return true;
        }
        self.start_read(want, None)
    }

    /// Drop what the HUD pages asked for: the page is open, or left.
    pub(crate) fn hud_reads_done(&mut self) {
        self.reads.ready.retain(|(want, _)| want.kind() != Kind::Hud);
        for p in self.reads.pending.iter_mut().filter(|p| p.want.kind() == Kind::Hud) {
            p.keep = false;
        }
    }

    fn run_then(&mut self, then: Then) {
        match then {
            Then::Run(action) => return self.run(action),
            Then::Browse { map, shared } => self.show_browse(&map, shared),
            Then::Fresh { map, selected } => self.show_fresh(&map, selected),
            Then::Pose { map, object } => self.pose_show(&map, object),
        }
        // As a dispatched action leaves them (`App::run`).
        self.packages_changed();
        self.sync_tool_tabs(true);
    }

    /// The read of `want`, when one is in.
    fn take_read(&mut self, want: &Want) -> Option<Result<Got, String>> {
        let i = self.reads.ready.iter().position(|(w, _)| w == want)?;
        Some(self.reads.ready.remove(i).1)
    }

    pub(super) fn take_tags(&mut self, want: &Want) -> Option<Result<TagRead, String>> {
        self.take_read(want).map(|r| r.and_then(|got| match got {
            Got::Tags(read) => Ok(read),
            _ => Err(MIXED.into()),
        }))
    }

    pub(super) fn take_bitmap(&mut self, want: &Want) -> Option<Result<OpenBitmap, String>> {
        self.take_read(want).map(|r| r.and_then(|got| match got {
            Got::Bitmap(read) => Ok(read),
            _ => Err(MIXED.into()),
        }))
    }

    pub(super) fn take_model(&mut self, want: &Want) -> Option<Result<TargetRead, String>> {
        self.take_read(want).map(|r| r.and_then(|got| match got {
            Got::Model(read) => Ok(read),
            _ => Err(MIXED.into()),
        }))
    }

    pub(super) fn take_structure(&mut self, want: &Want) -> Option<Result<StructureRead, String>> {
        self.take_read(want).map(|r| r.and_then(|got| match got {
            Got::Structure(read) => Ok(read),
            _ => Err(MIXED.into()),
        }))
    }

    pub(crate) fn take_hud(&mut self, want: &Want) -> Option<Result<load::Opened, String>> {
        self.take_read(want).map(|r| r.and_then(|got| match got {
            Got::Hud(opened) => Ok(*opened),
            _ => Err(MIXED.into()),
        }))
    }

    pub(crate) fn take_hud_weapons(&mut self, want: &Want) -> Option<Result<Vec<hud_arsenal::Entry>, String>> {
        self.take_read(want).map(|r| r.and_then(|got| match got {
            Got::HudWeapons(weapons) => Ok(weapons),
            _ => Err(MIXED.into()),
        }))
    }

    pub(crate) fn take_hud_model(&mut self, want: &Want) -> Option<Result<weapon_draw::Weapon, String>> {
        self.take_read(want).map(|r| r.and_then(|got| match got {
            Got::HudModel(weapon) => Ok(weapon),
            _ => Err(MIXED.into()),
        }))
    }

    /// Run `f` with every read and save inline: its caller needs what was
    /// read or written as soon as it returns.
    pub(crate) fn inline<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let was = std::mem::replace(&mut self.reads.calling, Calling::Inline);
        let menus = super::screen_kit::aside(false);
        let r = f(self);
        super::screen_kit::aside(menus);
        self.reads.calling = was;
        r
    }

    /// Run `f`, an agent call. It reads and saves inline, for its answer
    /// needs them, unless all it does is `browse` another map and it came over
    /// the socket: then it is held while the read runs.
    pub(crate) fn reads_for_call<T>(&mut self, browse: bool, f: impl FnOnce(&mut Self) -> T) -> T {
        let hold = browse && self.reads.socket && self.reads.calling == Calling::No;
        let calling = if hold { Calling::Held } else { Calling::Inline };
        let was = std::mem::replace(&mut self.reads.calling, calling);
        let menus = super::screen_kit::aside(self.aside());
        let r = f(self);
        super::screen_kit::aside(menus);
        self.reads.calling = was;
        r
    }
}

/// A read answered with another kind of thing than was asked for: a bug.
const MIXED: &str = "the read answered something else";

#[cfg(test)]
#[path = "side_reads_tests.rs"]
mod tests;
