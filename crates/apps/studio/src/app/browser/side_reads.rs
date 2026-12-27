//! The reads of the level's geometry, by the native build's names
//! (`app/side_reads.rs`). The page has one thread and not the whole disc: a
//! read is tried once a frame until its bytes are here
//! (`h2_web::on_demand`), and then the action that needed it runs again.
//! The page stands still while a whole level's surface is made.

use geometry_edit::areas::{self, AreaGeom, BspGroup};
use geometry_edit::{GeometrySession, Target, TargetRead};
use map::TagId;
use scenario_edit::geometry::RawFiles;

use super::art_reads::{Got as Read, is_reading};
use super::bsp_areas::AreaMode;
use super::bsp_whole::{StructureRead, read_structure};
use super::modeling::structure_targets;
use super::{Action, App};

/// What a read is of. A `rev` is the open level's
/// ([`scenario_edit::Session::world_rev`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Want {
    /// The structures' areas and the triangles of each: what a click finds
    /// one by (`super::bsp_areas`).
    Areas { rev: u64 },
    /// A mesh to edit.
    Model { rev: u64, target: Target },
    /// Every area of a structure BSP.
    Structure { rev: u64, tag: TagId, instances: bool },
}

/// Which reads stand in for one another: of the meshes, the newest asked for
/// is the one opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Model,
}

impl Want {
    fn rev(&self) -> u64 {
        match self {
            Want::Areas { rev } | Want::Model { rev, .. } | Want::Structure { rev, .. } => *rev,
        }
    }
}

/// What to do once a read is in.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Then {
    /// Run the action that needed it again.
    Run(Action),
}

enum Got {
    Areas(Vec<BspGroup>, Vec<AreaGeom>),
    Model(TargetRead),
    Structure(StructureRead),
}

struct Pending {
    want: Want,
    then: Option<Then>,
}

/// The reads under way, and the one that is in while its action runs.
#[derive(Default)]
pub struct SideReads {
    pending: Vec<Pending>,
    ready: Option<(Want, Read<Got>)>,
    /// What found its bytes missing and runs again the next frame.
    again: Option<Action>,
}

impl SideReads {
    /// Whether a mesh or a structure is being read, to open once it is here.
    pub(crate) fn opening(&self) -> bool {
        self.pending.iter().any(|p| p.then.is_some())
    }

    /// Open nothing that was asked for so far: the user has moved on. The
    /// areas are still read.
    pub(super) fn forget(&mut self, _: Kind) {
        self.pending.retain(|p| matches!(p.want, Want::Areas { .. }));
        for p in &mut self.pending {
            p.then = None;
        }
        self.again = None;
    }

    /// `action` read bytes that are on their way ([`is_reading`]): it runs
    /// again.
    pub(super) fn again(&mut self, action: Action) {
        crate::perf::keep_drawing("geometry");
        self.again = Some(action);
    }
}

impl App {
    /// Whether what `want` names is still to be read: `then` follows once it
    /// is in. `false` when it is in, or could not be read: take it.
    pub(super) fn read_waits(&mut self, want: &Want, then: Option<Then>) -> bool {
        if self.reads.ready.as_ref().is_some_and(|(w, _)| w == want) {
            return false;
        }
        match self.reads.pending.iter_mut().find(|p| p.want == *want) {
            Some(p) => p.then = then.or(p.then.take()),
            None => {
                if !matches!(want, Want::Areas { .. }) {
                    self.reads.forget(Kind::Model);
                }
                self.reads.pending.push(Pending { want: *want, then });
            }
        }
        crate::perf::keep_drawing("geometry");
        true
    }

    /// Whether the areas of the level are still to be read, before `again`
    /// can find one. A click on the level waits here the first time.
    pub(super) fn areas_wait(&mut self, again: Action) -> bool {
        !self.areas.have(&self.session) && self.read_waits(&Want::Areas { rev: self.session.world_rev() }, Some(Then::Run(again)))
    }

    /// Try the reads under way, and go on with what waited on those that
    /// are in. Called once a frame, before the window is drawn.
    pub(crate) fn poll_reads(&mut self) {
        if !self.session.is_open() {
            self.reads = SideReads::default();
            return;
        }
        if let Some(action) = self.reads.again.take() {
            self.run(action);
        }
        let rev = self.session.world_rev();
        // The pointer finds an area by them.
        if self.areas.mode == AreaMode::Geometry && !self.areas.have(&self.session) {
            self.read_waits(&Want::Areas { rev }, None);
        }
        let mut landed = Vec::new();
        for p in std::mem::take(&mut self.reads.pending) {
            if p.want.rev() != rev {
                continue;
            }
            match self.read_want(&p.want) {
                Err(why) if is_reading(&why) => self.reads.pending.push(p),
                got => landed.push((p, got)),
            }
        }
        for (p, got) in landed {
            if let Want::Areas { .. } = p.want {
                let (groups, geoms) = match got {
                    Ok(Got::Areas(groups, geoms)) => (groups, geoms),
                    // Kept as none, so it is not read again each frame.
                    Ok(_) => Default::default(),
                    Err(why) => {
                        self.error(format!("The level's geometry does not read: {why}"));
                        Default::default()
                    }
                };
                self.areas.keep(&self.session, groups, geoms);
            } else {
                self.reads.ready = Some((p.want, got));
            }
            if let Some(Then::Run(action)) = p.then {
                self.run(action);
            }
            self.reads.ready = None;
        }
    }

    /// One try at `want`.
    fn read_want(&self, want: &Want) -> Read<Got> {
        let source = self.session.source().cloned().ok_or("no level is open")?;
        let target = |t: Target| (u64::from(t.tag.0) << 32) | ((t.kind as u64) << 28) | u64::from(t.index);
        match *want {
            Want::Areas { rev } => self.disc().read(("level areas", rev), || {
                let list = structure_targets(&self.session)?;
                let mut map = source.open().map_err(|e| e.to_string())?;
                let mut raw = RawFiles::open(&source).map_err(|e| e.to_string())?;
                Ok(Got::Areas(areas::groups(&list), areas::read_areas(&mut map, &mut raw)))
            }),
            Want::Model { target: t, .. } => self.disc().read(("level mesh", target(t)), || {
                let mut map = source.open().map_err(|e| e.to_string())?;
                let mut raw = RawFiles::open(&source).map_err(|e| e.to_string())?;
                GeometrySession::read_target(&mut map, &mut raw, t).map(Got::Model).map_err(|e| e.to_string())
            }),
            Want::Structure { tag, instances, .. } => {
                let key = (u64::from(tag.0) << 1) | u64::from(instances);
                self.disc().read(("level surface", key), || read_structure(&source, tag, instances).map(Got::Structure))
            }
        }
    }

    /// The read of `want`, when it is in.
    fn take_read(&mut self, want: &Want) -> Option<Read<Got>> {
        self.reads.ready.take_if(|(w, _)| w == want).map(|(_, got)| got)
    }

    pub(super) fn take_model(&mut self, want: &Want) -> Option<Read<TargetRead>> {
        self.take_read(want).map(|got| match got? {
            Got::Model(read) => Ok(read),
            _ => Err(MIXED.to_owned()),
        })
    }

    pub(super) fn take_structure(&mut self, want: &Want) -> Option<Read<StructureRead>> {
        self.take_read(want).map(|got| match got? {
            Got::Structure(read) => Ok(read),
            _ => Err(MIXED.to_owned()),
        })
    }
}

/// A read answered with another kind of thing than was asked for: a bug.
const MIXED: &str = "the read answered something else";
