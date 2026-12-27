//! The level's surface as it is edited, for a picture that no game draws
//! (docs/apps/studio-web/viewport-desk.md, "The picture"). The picture's
//! level is the triangles the map was opened with. Those of an area that
//! has edits are left out of it, and the area's mesh is drawn in their
//! place, with the pieces that were cut out of it where they stand. The
//! level's art leaves the same areas out ([`EditedSurface::sections`]).
//!
//! The parts of a mesh that the level's picture has not (glass, water) are
//! left out of the edited one too.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use geometry_edit::mesh_edit::Mesh;
use geometry_edit::{GeometrySession, Target, TargetKind, changes_surface};
use map::TagId;
use native_render::world::Owner;
use scenario_edit::geometry::{Tri, cross, normalize, sub};
use tags::structure::InstancedGeometryInstance;

/// A triangle by its corners' bits, whichever comes first.
type Key = [[u32; 3]; 3];

fn key(p: &[[f32; 3]; 3]) -> Key {
    // Adding zero makes one zero of the two there are.
    let mut key = p.map(|c| c.map(|v| (v + 0.0).to_bits()));
    key.sort_unstable();
    key
}

/// An area with edits, and its triangles as they are.
struct Area {
    target: Target,
    /// The parts of its mesh that the level's picture has not.
    hidden: BTreeSet<u16>,
    drawn: Option<(Arc<Mesh>, Vec<Tri>)>,
}

/// What of the level is drawn in place of its own triangles.
#[derive(Default)]
pub(super) struct EditedSurface {
    areas: Vec<Area>,
    /// The session's revision it was last looked at in.
    rev: Option<u64>,
}

/// What a picture has to upload again.
#[derive(Default)]
pub(super) struct Upload {
    /// The level without the areas that have edits.
    pub(super) level: Option<Vec<Tri>>,
    /// Those areas as they are.
    pub(super) edited: Option<Vec<Tri>>,
}

/// The areas whose surface is not the file's.
fn changed(session: &GeometrySession) -> Vec<Target> {
    session
        .open_targets()
        .into_iter()
        .filter(|t| matches!(t.kind, TargetKind::Cluster | TargetKind::InstanceDef) && session.ops(*t).iter().any(changes_surface))
        .collect()
}

/// The placements a definition `t` is drawn at, each with its number.
fn drawn_at(session: &GeometrySession, t: Target) -> impl Iterator<Item = (u32, &InstancedGeometryInstance)> {
    session.instances(t).iter().filter(|(_, at)| at.is_rigid() && at.scale > 0.0).map(|(i, at)| (*i, at))
}

/// Every place `t`'s mesh is drawn at: a cluster is where it is.
fn placed(session: &GeometrySession, t: Target, p: [[f32; 3]; 3], mut each: impl FnMut([[f32; 3]; 3])) {
    match t.kind {
        TargetKind::InstanceDef => {
            for (_, at) in drawn_at(session, t) {
                each(p.map(|c| at.transform(c)));
            }
        }
        _ => each(p),
    }
}

/// `mesh`'s triangles, its `hidden` parts left out.
fn triangles(mesh: &Mesh, hidden: &BTreeSet<u16>) -> Vec<[[f32; 3]; 3]> {
    let made = mesh.export();
    made.triangles
        .iter()
        .enumerate()
        .filter(|(i, _)| made.groups.get(*i).is_none_or(|part| !hidden.contains(part)))
        .filter_map(|(_, t)| {
            let at = |k: usize| made.positions.get(t[k] as usize).copied();
            Some([at(0)?, at(1)?, at(2)?])
        })
        .collect()
}

fn tri(p: [[f32; 3]; 3]) -> Tri {
    Tri { p, n: normalize(cross(sub(p[1], p[0]), sub(p[2], p[0]))) }
}

impl EditedSurface {
    /// What changed since the last call, over `level`, the triangles the map
    /// was opened with.
    pub(super) fn follow(&mut self, session: &GeometrySession, level: &[Tri]) -> Upload {
        if self.rev == Some(session.rev()) {
            return Upload::default();
        }
        self.rev = Some(session.rev());
        let mut upload = Upload::default();
        let now = changed(session);
        let mut again = false;
        if !self.areas.iter().map(|a| a.target).eq(now.iter().copied()) {
            upload.level = Some(self.leave_out(session, now, level));
            again = true;
        }
        for area in &mut self.areas {
            let Some(mesh) = session.mesh(area.target) else { continue };
            if area.drawn.as_ref().is_some_and(|(was, _)| Arc::ptr_eq(was, mesh)) {
                continue;
            }
            let mut out = Vec::new();
            for p in triangles(mesh, &area.hidden) {
                placed(session, area.target, p, |p| out.push(tri(p)));
            }
            area.drawn = Some((mesh.clone(), out));
            again = true;
        }
        // A piece that was cut out moves with no mesh changed.
        if again || !session.snipped().is_empty() {
            let mut all: Vec<Tri> = self.areas.iter().filter_map(|a| a.drawn.as_ref()).flat_map(|(_, t)| t.iter().copied()).collect();
            for piece in session.snipped() {
                let mesh = triangles(&piece.mesh, &BTreeSet::new());
                for at in &piece.placements {
                    all.extend(mesh.iter().map(|p| tri(p.map(|c| at.apply(c)))));
                }
            }
            upload.edited = Some(all);
        }
        upload
    }

    /// The parts of the level's structures that those areas are, each by its
    /// structure's tag.
    pub(super) fn sections(&self, session: &GeometrySession) -> HashSet<(TagId, Owner)> {
        let mut parts = HashSet::new();
        for t in self.areas.iter().map(|a| a.target) {
            match t.kind {
                TargetKind::Cluster => {
                    parts.insert((t.tag, Owner::Cluster(t.index)));
                }
                _ => parts.extend(drawn_at(session, t).map(|(i, _)| (t.tag, Owner::Instance(i)))),
            }
        }
        parts
    }

    /// `level` without the areas `now`, which are kept with the parts of
    /// each that `level` has not.
    fn leave_out(&mut self, session: &GeometrySession, now: Vec<Target>, level: &[Tri]) -> Vec<Tri> {
        let there: HashSet<Key> = if now.is_empty() { HashSet::new() } else { level.iter().map(|t| key(&t.p)).collect() };
        let mut gone: HashSet<Key> = HashSet::new();
        let mut was: HashMap<Target, Area> = std::mem::take(&mut self.areas).into_iter().map(|a| (a.target, a)).collect();
        for target in now {
            let (mut parts, mut seen) = (BTreeSet::new(), BTreeSet::new());
            if let Some(source) = session.mesh(target).and_then(|m| m.source()) {
                for (i, t) in source.triangles.iter().enumerate() {
                    let part = source.groups.get(i).copied().unwrap_or(0);
                    parts.insert(part);
                    let at = |k: usize| source.positions.get(t[k] as usize).copied();
                    let (Some(a), Some(b), Some(c)) = (at(0), at(1), at(2)) else { continue };
                    placed(session, target, [a, b, c], |p| {
                        let key = key(&p);
                        if there.contains(&key) {
                            seen.insert(part);
                            gone.insert(key);
                        }
                    });
                }
            }
            let hidden = parts.difference(&seen).copied().collect();
            let drawn = was.remove(&target).and_then(|a| a.drawn);
            self.areas.push(Area { target, hidden, drawn });
        }
        if gone.is_empty() {
            return level.to_vec();
        }
        level.iter().filter(|t| !gone.contains(&key(&t.p))).copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_triangle_is_the_same_from_any_corner() {
        let (a, b, c) = ([0.0, 1.0, 2.0], [3.0, -0.0, 5.0], [6.0, 7.0, 8.0]);
        assert_eq!(key(&[a, b, c]), key(&[c, a, b]));
        assert_eq!(key(&[a, b, c]), key(&[a, [3.0, 0.0, 5.0], c]));
        assert_ne!(key(&[a, b, c]), key(&[a, b, [6.0, 7.0, 8.5]]));
    }

    #[test]
    fn nothing_edited_uploads_nothing_after_the_first_look() {
        let level = [tri([[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]])];
        let (mut surface, session) = (EditedSurface::default(), GeometrySession::new());
        let first = surface.follow(&session, &level);
        assert!(first.level.is_none() && first.edited.is_none());
        assert!(surface.follow(&session, &level).edited.is_none());
        assert!(surface.sections(&session).is_empty());
    }
}
