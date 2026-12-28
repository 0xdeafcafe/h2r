//! BSP surgery in the Geometry tool (docs/apps/studio/bsp-surgery.md): select
//! a piece of the level (connected faces, a lasso), snip it to an
//! instance or within the structure, move it, copy it. Every step goes
//! through `geometry_edit::GeometrySession::snip` and `place`, which keep
//! the structure sealed or refuse whole; a refusal's edges stay for the
//! World to draw (`viewport/mesh_tool.rs`).
//!
//! The window (`ui::screens::world::geometry`, Alt-drag on the gizmo) and the agent API
//! (`bsp.mesh.select_connected`, `snip`, `transform`, `sealed`) both go
//! through [`SurgeryAction`].

use geometry_edit::mesh_edit::connected::{self, Connected};
use geometry_edit::mesh_edit::seal::Seal;
use geometry_edit::mesh_edit::{Affine, Mesh, MeshOp, SelectHow, SelectMode, math};
use geometry_edit::whole::Whole;
use geometry_edit::{Snip, SnipKind, Target, TargetKind};

use super::App;
use super::modeling::Modeling;

/// The Geometry tool's surgery settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surgery {
    /// Where Select connected stops.
    pub connected: Connected,
    /// The numeric move and turn (degrees about up) Move and Copy use.
    pub translate: [f32; 3],
    pub rotate: f32,
    /// Where the Move and Copy fields turn the piece.
    pub(crate) pivot: CutPivot,
    /// The snipped instance placement the move fields act on, when one is
    /// picked: (definition, placement).
    pub instance: Option<(usize, usize)>,
    cuts: Vec<std::sync::Arc<Cut>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CutPivot {
    #[default]
    Foot,
    Piece,
}

impl CutPivot {
    pub(crate) const ALL: [Self; 2] = [Self::Foot, Self::Piece];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Foot => "Middle of the foot",
            Self::Piece => "Middle of the piece",
        }
    }

    fn selected(self, mesh: &Mesh, foot: math::Vec3) -> math::Vec3 {
        if self == Self::Foot {
            return foot;
        }
        let verts: std::collections::BTreeSet<_> = mesh.selection().faces()
            .filter(|&f| mesh.is_face(f)).flat_map(|f| mesh.face_verts(f)).collect();
        let points: Vec<_> = verts.into_iter().map(|v| mesh.position(v)).collect();
        math::centroid(&points)
    }

    fn placed(self, piece: &geometry_edit::Snipped, at: &geometry_edit::Placement) -> math::Vec3 {
        if self == Self::Foot && !piece.caps.is_empty() {
            return at.position;
        }
        let points: Vec<_> = piece.mesh.vert_ids().map(|v| piece.mesh.position(v)).collect();
        at.apply(math::centroid(&points))
    }
}

/// Keep the kernel's foot as its origin while turning about the chosen point.
fn turn_about(matrix: [[f32; 4]; 3], foot: math::Vec3, pivot: math::Vec3) -> [[f32; 4]; 3] {
    Affine { rows: matrix }.about(math::sub(pivot, foot)).rows
}

/// A transaction receipt, never written into the level. The serial follows
/// the undo stack, including a save which sets a placement into its room.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cut {
    pub room: Target,
    pub step: u64,
    pub origin: [f32; 3],
    pub at: [f32; 3],
    pub rim: Vec<[[f32; 3]; 2]>,
    pub foot: Vec<[[f32; 3]; 2]>,
    pub faces: Vec<geometry_edit::mesh_edit::FaceId>,
    pub caps: Vec<geometry_edit::mesh_edit::FaceId>,
    pub reason: Option<&'static str>,
    pub copy: bool,
    pub opening: bool,
    pub placed: Option<(usize, usize)>,
}

impl Surgery {
    pub(crate) fn last(&self, session: &geometry_edit::GeometrySession) -> Option<&Cut> {
        self.cuts.iter().rev().map(std::sync::Arc::as_ref).find(|cut| {
            session.mesh(cut.room).is_some() && session.steps(true).any(|(step, _)| step == cut.step)
        })
    }

    fn remember(&mut self, session: &geometry_edit::GeometrySession, cut: Cut) {
        let steps: std::collections::HashSet<_> = session.steps(true).map(|(step, _)| step).collect();
        self.cuts.retain(|c| steps.contains(&c.step));
        self.cuts.push(std::sync::Arc::new(cut));
    }
}

impl Cut {
    fn before(mesh: &geometry_edit::mesh_edit::Mesh, room: Target, matrix: [[f32; 4]; 3], kind: SnipKind) -> Option<Self> {
        let (foot, hole) = mesh.snip_rim().ok()?;
        let origin = mesh.snip_pivot().ok()?;
        let xf = geometry_edit::mesh_edit::Affine { rows: matrix }.about(origin);
        let faces: Vec<_> = mesh.selection().faces().collect();
        let rim = if foot.is_empty() {
            faces.iter().flat_map(|&f| mesh.face_edges(f)).map(|e| mesh.edge_verts(e).map(|v| mesh.position(v))).collect()
        } else { foot.clone() };
        Some(Self {
            step: 0, room, origin, at: xf.apply(origin), rim, faces, caps: Vec::new(), reason: None,
            foot: foot.iter().map(|edge| edge.map(|v| xf.apply(v))).collect(),
            copy: matches!(kind, SnipKind::Structure { copy: true } | SnipKind::InstanceCopy),
            opening: !hole.is_empty(),
            placed: None,
        })
    }

    pub(crate) fn offset(&self, at: math::Vec3) -> String {
        let [x, y, z] = math::sub(at, self.origin).map(|v| if v.abs() < 0.005 { 0.0 } else { v });
        format!("{x:.2}, {y:.2}, {z:.2}")
    }
}

/// One surgery command.
#[derive(Clone, Debug, PartialEq)]
pub enum SurgeryAction {
    /// The selected faces grown to the connected piece, stopped where
    /// [`Surgery::connected`] says.
    SelectConnected,
    /// The faces inside a lasso given in the world, seen from `eye`
    /// (`bsp.mesh.select`).
    SelectLasso { eye: [f32; 3], points: Vec<[f32; 3]>, how: SelectHow },
    /// Snip the selected piece: to an instance, or within the structure
    /// (moved, or with `copy`, copied), by `matrix`.
    Snip { to: SnipKind, matrix: [[f32; 4]; 3], role: Option<String>, landmark: bool, use_form_pivot: bool },
    /// Move (or with `copy`, place a copy of) a snipped instance's
    /// placement by `matrix`.
    Place { definition: usize, placement: usize, matrix: [[f32; 4]; 3], copy: bool, use_form_pivot: bool },
    /// Snap the second definition to the first at their generated caps.
    Join { first: (usize, usize), second: (usize, usize) },
    /// Pick the snipped placement the move fields act on, or none (the
    /// selection).
    PickInstance(Option<(usize, usize)>),
    /// Set every placed piece into the room it was cut from
    /// (`GeometrySession::settle_pieces`), as Save does.
    Settle,
}

/// The structure's seal for the tool and `bsp.mesh.sealed`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SealStatus {
    pub seal: Seal,
    /// The edges the last refused surgery would have opened.
    pub refused: Option<Seal>,
}

impl SealStatus {
    /// The tool's Sealed line.
    pub fn line(&self) -> String {
        let s = &self.seal;
        if s.is_sealed() {
            "Sealed".to_owned()
        } else {
            format!("Sealed: {} open, {} non-manifold edges (as the file has them)", s.open.len(), s.non_manifold.len())
        }
    }
}

impl Modeling {
    /// The open area's structure's seal, when an area is open.
    pub fn seal_status(&self) -> Option<SealStatus> {
        let t = self.session.active.filter(|t| matches!(t.kind, TargetKind::Cluster))?;
        Some(self.seal_of(t.tag))
    }

    /// Structure `tag`'s seal over its open areas.
    pub fn seal_of(&self, tag: map::TagId) -> SealStatus {
        SealStatus { seal: self.session.sealed(tag), refused: self.session.surgery_refusal().cloned() }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(super) fn run_surgery(&mut self, a: SurgeryAction) -> Result<(), String> {
        // An operation still being tried is kept before the cut.
        self.whole_try_end(false)?;
        match a {
            SurgeryAction::SelectConnected => self.surgery_select_connected(),
            SurgeryAction::SelectLasso { eye, points, how } => {
                let t = self.surgery_area()?;
                let mesh = self.modeling.session.mesh(t).ok_or(OPEN_FIRST)?;
                let faces = connected::lasso_faces(mesh, eye, &points);
                self.surgery_select(t, faces.iter().map(|f| f.0).collect(), how)
            }
            SurgeryAction::Snip { to, mut matrix, role, landmark, use_form_pivot } => {
                let t = self.surgery_area()?;
                let mesh = self.modeling.session.mesh(t).ok_or(OPEN_FIRST)?;
                if use_form_pivot && let Ok(foot) = mesh.snip_pivot() {
                    matrix = turn_about(matrix, foot, self.surgery.pivot.selected(mesh, foot));
                }
                let before = Cut::before(mesh, t, matrix, to);
                let first_new = mesh.id_marks().2;
                let got = self.modeling.session.snip_with_source(t, to, matrix, role, landmark).map_err(|e| e.to_string())?;
                if let Some(mut cut) = before
                    && let Some(step) = self.modeling.session.step_serial()
                {
                    cut.step = step;
                    match got {
                        Snip::Instance { definition, placement } => {
                            cut.placed = Some((definition, placement));
                            cut.reason = (!cut.foot.is_empty()).then_some("The foot stays closed until it is set into the room");
                        }
                        Snip::Structure => {
                            let after = self.modeling.session.mesh(t).ok_or(OPEN_FIRST)?;
                            // Copied faces are appended first. Hole caps are never selected.
                            let start = first_new + if cut.copy { cut.faces.len() as u32 } else { 0 };
                            cut.faces = after.selection().faces().collect();
                            cut.caps = cut.faces.iter().copied().filter(|f| f.0 >= start).collect();
                            cut.reason = cut.caps.first().map(|&cap| after.kept_foot_reason(cap));
                        }
                    }
                    self.surgery.remember(&self.modeling.session, cut);
                }
                match got {
                    Snip::Instance { definition, placement } => {
                        self.surgery.instance = Some((definition, placement));
                        self.info(if to == SnipKind::InstanceCopy {
                            "Copied the selection to an instance. Source unchanged."
                        } else {
                            "snipped the piece to an instance; the hole is capped and the structure sealed"
                        });
                    }
                    Snip::Structure => self.info(match to {
                        SnipKind::Structure { copy: true } => "copied the piece; the structure is sealed",
                        _ => "moved the piece; the structure is sealed",
                    }),
                }
                Ok(())
            }
            SurgeryAction::Join { first, second } => {
                // The two cap handles identify the inputs even with no room
                // faces selected. The kernel checks structure and ownership.
                let joined = self.modeling.session.join_snipped(first, second).map_err(|e| e.to_string())?;
                self.surgery.instance = Some((joined, 0));
                Ok(())
            }
            SurgeryAction::Place { definition, placement, mut matrix, copy, use_form_pivot } => {
                let session = &self.modeling.session;
                let cut = self.surgery.last(session)
                    .filter(|c| c.placed.is_some_and(|(d, _)| d == definition)).cloned();
                if use_form_pivot
                    && let Some(piece) = session.snipped().get(definition)
                    && let Some(at) = piece.placements.get(placement)
                {
                    matrix = turn_about(matrix, at.position, self.surgery.pivot.placed(piece, at));
                }
                let at = self
                    .modeling
                    .session
                    .place(definition, placement, matrix, copy)
                    .map_err(|e| e.to_string())?;
                if let Some(mut cut) = cut
                    && let Some(step) = self.modeling.session.step_serial()
                {
                    let placed = &self.modeling.session.snipped()[definition].placements[at];
                    if !cut.foot.is_empty() {
                        cut.foot = cut.rim.iter().map(|edge| edge.map(|v| placed.apply(math::sub(v, cut.origin)))).collect();
                    }
                    cut.at = placed.position;
                    cut.placed = Some((definition, at));
                    cut.step = step;
                    self.surgery.remember(&self.modeling.session, cut);
                }
                self.surgery.instance = Some((definition, at));
                Ok(())
            }
            SurgeryAction::PickInstance(pick) => {
                self.surgery.instance = pick;
                Ok(())
            }
            SurgeryAction::Settle => match self.settle_pieces()? {
                0 => Err("there is no placed piece to set into the level".into()),
                _ => Ok(()),
            },
        }
    }

    /// Every placed piece set into the room it was cut from, one undo
    /// step: what a save holds of it. How many there were.
    pub(super) fn settle_pieces(&mut self) -> Result<usize, String> {
        let pieces = self.modeling.session.settle_pieces().map_err(|e| e.to_string())?;
        if pieces > 0 {
            self.surgery.instance = None;
            self.info(match pieces {
                1 => "Set the placed piece into the level: it is part of its room, and Undo takes it out again".to_owned(),
                n => format!("Set {n} placed pieces into the level: they are part of their rooms, and Undo takes them out again"),
            });
            self.push_geometry_changes();
        }
        Ok(pieces)
    }

    /// The cluster surgery works on: the open one, or with the whole BSP
    /// open the one the selection is in.
    fn surgery_area(&self) -> Result<Target, String> {
        if self.bsp.whole.is_some() {
            let with: Vec<Target> = self
                .desk()
                .whole_meshes()
                .iter()
                .filter(|(t, m)| t.kind == TargetKind::Cluster && !m.selection().is_empty())
                .map(|(t, _)| *t)
                .collect();
            return match with[..] {
                [t] => Ok(t),
                [] => Err("select the piece first: a click with Piece on takes all of it".into()),
                _ => Err(TWO_AREAS.into()),
            };
        }
        self.modeling
            .session
            .active
            .filter(|t| t.kind == TargetKind::Cluster)
            .ok_or_else(|| OPEN_FIRST.to_owned())
    }

    fn surgery_select(&mut self, t: Target, ids: Vec<u32>, how: SelectHow) -> Result<(), String> {
        let mut ops = Vec::new();
        if self.modeling.session.mesh(t).is_some_and(|m| m.selection().mode() != SelectMode::Face) {
            ops.push(MeshOp::Mode { mode: SelectMode::Face });
        }
        ops.push(MeshOp::Select { ids, how });
        self.modeling.session.seal();
        self.modeling.session.apply(t, &ops, None).map(|_| ()).map_err(|e| e.to_string())
    }

    /// [`SurgeryAction::SelectConnected`].
    fn surgery_select_connected(&mut self) -> Result<(), String> {
        if self.bsp.whole.is_some() {
            let meshes = self.desk().whole_meshes();
            let refs: Vec<_> = meshes.iter().map(|(t, m)| (*t, &**m)).collect();
            let whole = Whole::new(&refs);
            if whole.selected_face_count() == 0 {
                return Err(FACE_FIRST.into());
            }
            return self.whole_apply(whole.select_connected(self.surgery.connected), None);
        }
        let t = self.surgery_area()?;
        let mesh = self.modeling.session.mesh(t).ok_or(OPEN_FIRST)?;
        let seeds: Vec<_> = mesh.selection().faces().filter(|&f| mesh.is_face(f)).collect();
        if seeds.is_empty() {
            return Err(FACE_FIRST.into());
        }
        let faces = connected::connected_faces(mesh, &seeds, self.surgery.connected);
        self.surgery_select(t, faces.iter().map(|f| f.0).collect(), SelectHow::Add)
    }
}

const FACE_FIRST: &str = "select a face of the piece first: Select connected grows it to the piece";

/// Why a piece over a seam is not cut out.
pub const TWO_AREAS: &str =
    "the piece runs over a seam between two areas, and a cut takes one area's: select the part in one of them";

/// Why surgery needs an open area.
pub const OPEN_FIRST: &str = "open an area of the level first: click it in the World";

#[cfg(test)]
#[path = "bsp_surgery_tests.rs"]
mod tests;
