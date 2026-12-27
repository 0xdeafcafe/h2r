//! The reads of the level's geometry, by the native build's names
//! (`app/side_reads.rs`). The page has one thread and not the whole disc: a
//! read is tried once a frame until its bytes are here
//! (`h2_web::on_demand`), and then the action that needed it runs again.
//! A whole level is read a few parts at a time ([`Part`]), so the page
//! goes on drawing, and shows how far it is.

use geometry_edit::areas::{self, AreaGeom, BspGroup, StructureAreas};
use geometry_edit::{GeometrySession, StructureReader, Target, TargetRead};
use map::TagId;
use scenario_edit::MapSource;
use scenario_edit::geometry::RawFiles;

use super::art_reads::{Disc, Got as Read, is_reading};
use super::bsp_areas::AreaMode;
use super::bsp_whole::{StructureRead, WholeMaterial, read_materials};
use super::modeling::structure_targets;
use super::textures::OpenBitmap;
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
    /// The images of a bitmap, to paint. It is read in the frame that asks,
    /// and again the next, so it is never under way here.
    Bitmap { rev: u64, tag: TagId },
}

/// Which reads stand in for one another: of the meshes, the newest asked for
/// is the one opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Model,
    Bitmap,
}

impl Want {
    fn rev(&self) -> u64 {
        match self {
            Want::Areas { rev } | Want::Model { rev, .. } | Want::Structure { rev, .. } | Want::Bitmap { rev, .. } => *rev,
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
    Bitmap(OpenBitmap),
}

/// How many parts of a level one run reads: the picker's triangles, and
/// meshes to edit, which take longer to make. The bytes of one run are kept
/// together, so more would not fit for a large level.
const CLUSTERS: usize = 48;
const MESHES: usize = 24;

/// What is read so far of what is wanted.
enum Part {
    /// The triangles of every cluster, a structure at a time.
    Areas { groups: Vec<BspGroup>, geoms: Vec<AreaGeom>, left: Vec<TagId>, open: Option<(StructureAreas, usize)>, done: usize },
    Model(TargetRead),
    Structure { tag: TagId, reader: StructureReader, materials: Vec<WholeMaterial> },
}

impl Part {
    /// Read on by one run. True once all of it is in.
    fn step(&mut self, disc: &Disc, source: &MapSource) -> Read<bool> {
        let raw = || RawFiles::open(source).map_err(|e| e.to_string());
        let of = |tag: TagId, n: usize| (u64::from(tag.0) << 32) | n as u64;
        match self {
            Part::Model(_) => Ok(true),
            Part::Areas { geoms, left, open, done, .. } => {
                if let Some((areas, at)) = open {
                    let Some(&tag) = left.first() else { return Ok(true) };
                    let to = (*at + CLUSTERS).min(areas.len());
                    geoms.extend(disc.read(("level clusters", of(tag, *at)), || Ok(areas.read(&mut raw()?, *at..to)))?);
                    *done += to - *at;
                    *at = to;
                    if to == areas.len() {
                        *open = None;
                        left.remove(0);
                    }
                } else if let Some(&tag) = left.first() {
                    let found = disc.read(("level structure", u64::from(tag.0)), || {
                        let mut map = source.open().map_err(|e| e.to_string())?;
                        Ok(StructureAreas::open(&mut map, &mut raw()?, tag))
                    })?;
                    match found {
                        Some(areas) => *open = Some((areas, 0)),
                        None => drop(left.remove(0)),
                    }
                }
                Ok(left.is_empty())
            }
            Part::Structure { tag, reader, .. } => {
                let (done, of_all) = reader.progress();
                if done < of_all {
                    let part = disc.read(("level surface", of(*tag, done)), || {
                        let mut map = source.open().map_err(|e| e.to_string())?;
                        reader.read(&mut map, &mut raw()?, MESHES).map_err(|e| e.to_string())
                    })?;
                    reader.take(part);
                }
                let (done, of_all) = reader.progress();
                Ok(done == of_all)
            }
        }
    }

    /// How many of its parts are in, and how many there are.
    fn progress(&self) -> (usize, usize) {
        match self {
            Part::Areas { groups, done, .. } => (*done, groups.iter().map(|g| g.clusters.len()).sum()),
            Part::Model(_) => (1, 1),
            Part::Structure { reader, .. } => reader.progress(),
        }
    }

    fn finish(self) -> Got {
        match self {
            Part::Areas { groups, geoms, .. } => Got::Areas(groups, geoms),
            Part::Model(read) => Got::Model(read),
            Part::Structure { reader, materials, .. } => Got::Structure(StructureRead { targets: reader.finish(), materials }),
        }
    }
}

struct Pending {
    want: Want,
    then: Option<Then>,
    part: Option<Part>,
    /// The page has said that it is being read.
    said: bool,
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

    /// What is being read to open, and how much of it is in, from 0 to 1.
    pub(crate) fn progress(&self) -> Option<(&'static str, f32)> {
        let p = self.pending.iter().find(|p| p.then.is_some())?;
        let doing = if matches!(p.want, Want::Areas { .. }) { "Looking through the level" } else { "Opening the level's geometry" };
        let (done, of) = p.part.as_ref().map_or((0, 1), Part::progress);
        Some((doing, (done as f32 / of.max(1) as f32).min(1.0)))
    }

    /// Open nothing that was asked for so far: the user has moved on. The
    /// areas are still read.
    pub(super) fn forget(&mut self, kind: Kind) {
        if kind == Kind::Bitmap {
            return;
        }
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
        if let Want::Bitmap { tag, .. } = *want {
            let read = self.read_disc_bitmap(tag);
            let waits = read.as_ref().is_err_and(|why| is_reading(why));
            if waits {
                if let Some(Then::Run(action)) = then {
                    self.reads.again = Some(action);
                }
                crate::perf::keep_drawing("picture");
            } else {
                self.reads.ready = Some((*want, read.map(Got::Bitmap)));
            }
            return waits;
        }
        match self.reads.pending.iter_mut().find(|p| p.want == *want) {
            Some(p) => p.then = then.or(p.then.take()),
            None => {
                if !matches!(want, Want::Areas { .. }) {
                    self.reads.forget(Kind::Model);
                }
                self.reads.pending.push(Pending { want: *want, then, part: None, said: false });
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
        let again = self.reads.again.take();
        if !self.session.is_open() {
            self.reads = SideReads::default();
        }
        // A bitmap is painted with no level open.
        if let Some(action) = again {
            self.run(action);
        }
        if !self.session.is_open() {
            return;
        }
        let rev = self.session.world_rev();
        // The pointer finds an area by them.
        if self.areas.mode == AreaMode::Geometry && !self.areas.have(&self.session) {
            self.read_waits(&Want::Areas { rev }, None);
        }
        let mut landed = Vec::new();
        for mut p in std::mem::take(&mut self.reads.pending) {
            if p.want.rev() != rev {
                continue;
            }
            // The first run waits for a frame that says what is going on.
            let got = if std::mem::replace(&mut p.said, true) { self.read_on(&mut p) } else { None };
            match got {
                Some(got) => landed.push((p, got)),
                None => {
                    crate::perf::keep_drawing("geometry");
                    self.reads.pending.push(p);
                }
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

    /// As much of `p` as a frame has room for: the page's reads take turns
    /// (`h2_web::on_demand`). `None` while there is more.
    fn read_on(&self, p: &mut Pending) -> Option<Read<Got>> {
        let Some(source) = self.session.source() else { return Some(Err("no level is open".into())) };
        let disc = self.disc();
        loop {
            let step = match &mut p.part {
                Some(part) => part.step(&disc, source),
                None => self.read_first(&p.want, &disc, source).map(|part| {
                    p.part = Some(part);
                    false
                }),
            };
            match step {
                Ok(false) => {}
                Ok(true) => return p.part.take().map(|part| Ok(part.finish())),
                Err(why) if is_reading(&why) => return None,
                Err(why) => return Some(Err(why)),
            }
        }
    }

    /// The first of what `want` needs: what there is of it.
    fn read_first(&self, want: &Want, disc: &Disc, source: &MapSource) -> Read<Part> {
        let open = || source.open().map_err(|e| e.to_string());
        let target = |t: Target| (u64::from(t.tag.0) << 32) | ((t.kind as u64) << 28) | u64::from(t.index);
        match *want {
            Want::Areas { rev } => disc.read(("level areas", rev), || {
                let groups = areas::groups(&structure_targets(&self.session)?);
                Ok(Part::Areas { groups, geoms: Vec::new(), left: areas::structures(&open()?), open: None, done: 0 })
            }),
            Want::Model { target: t, .. } => disc.read(("level mesh", target(t)), || {
                let mut raw = RawFiles::open(source).map_err(|e| e.to_string())?;
                GeometrySession::read_target(&mut open()?, &mut raw, t).map(Part::Model).map_err(|e| e.to_string())
            }),
            Want::Structure { tag, instances, .. } => {
                let key = (u64::from(tag.0) << 1) | u64::from(instances);
                disc.read(("level whole", key), || {
                    let mut map = open()?;
                    let materials = read_materials(&mut map, tag);
                    let reader = StructureReader::new(&mut map, tag, instances).map_err(|e| e.to_string())?;
                    Ok(Part::Structure { tag, reader, materials })
                })
            }
            // Read where it is asked for (`Self::read_waits`).
            Want::Bitmap { .. } => Err(MIXED.to_owned()),
        }
    }

    /// The read of `want`, when it is in.
    fn take_read(&mut self, want: &Want) -> Option<Read<Got>> {
        self.reads.ready.take_if(|(w, _)| w == want).map(|(_, got)| got)
    }

    /// Bitmap `want`, when it was asked for and is in.
    pub(super) fn take_ready_bitmap(&mut self, want: &Want) -> Option<Read<OpenBitmap>> {
        self.take_read(want).map(|got| match got? {
            Got::Bitmap(read) => Ok(read),
            _ => Err(MIXED.to_owned()),
        })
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
