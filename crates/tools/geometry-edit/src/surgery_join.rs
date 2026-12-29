//! Join two capped selections from one BSP. Only generated caps are sockets.
//! Work in the first definition's frame, retaining its world placement.
use std::collections::BTreeMap;

use super::*;
use mesh_edit::{FaceId, VertId, face_flags, math};

const EPS: f32 = 0.001;

impl GeometrySession {
    /// Replace two single placements with a new definition at the first
    /// placement. The second definition snaps to it with a yaw and translation.
    /// Each pair is (definition index, index in that definition's caps).
    pub fn join_snipped(&mut self, a: (usize, usize), b: (usize, usize)) -> Result<usize, Error> {
        self.seal();
        self.surgery_refusal = None;
        let joined = self.joined_piece(a, b)?;
        self.record(self.state.clone(), None, "join two pieces");
        self.state.snipped[a.0].placements.clear();
        self.state.snipped[b.0].placements.clear();
        let index = self.state.snipped.len();
        self.state.snipped.push(joined);
        self.rev += 1;
        Ok(index)
    }

    /// Test the actual join, including the seam samples, without consuming either placement.
    pub fn check_join(&self, a: (usize, usize), b: (usize, usize)) -> Result<Option<bool>, Error> {
        self.joined_piece(a, b).map(|piece| piece.crossing)
    }

    fn joined_piece(&self, a: (usize, usize), b: (usize, usize)) -> Result<Snipped, Error> {
        let get = |(i, cap): (usize, usize)| {
            let d = self
                .snipped()
                .get(i)
                .ok_or_else(|| Error::NoTarget(format!("snipped definition {i}")))?;
            let f = *d
                .caps
                .get(cap)
                .ok_or_else(|| Error::NoTarget(format!("cap {cap} of definition {i}")))?;
            Ok::<_, Error>((d, f))
        };
        let (first, left) = get(a)?;
        let (second, right) = get(b)?;
        let refuse = |reason: String| Error::Refused {
            target: first.from.id(),
            reason,
        };
        if a.0 == b.0 || first.structure != second.structure || first.placements.len() != 1 || second.placements.len() != 1 {
            return Err(refuse(
                "Pick two pieces cut off the same part of the level, each standing in one place".into(),
            ));
        }
        join(first, left, second, right).map_err(refuse)
    }
}

fn join(a: &Snipped, fa: FaceId, b: &Snipped, fb: FaceId) -> Result<Snipped, String> {
    let (na, nb) = (a.mesh.face_normal(fa), b.mesh.face_normal(fb));
    let yaw = if na[2].abs() > 0.99999 {
        0.0
    } else {
        (-na[1]).atan2(-na[0]) - nb[1].atan2(nb[0])
    };
    let rot = Affine::rotate([0.0, 0.0, 1.0], yaw);
    let (ca, cb) = (a.mesh.face_center(fa), b.mesh.face_center(fb));
    let snap = |p| add(ca, rot.apply_vector(math::sub(p, cb)));
    let (va, vb) = (a.mesh.face_verts(fa), b.mesh.face_verts(fb));
    let n = va.len();
    if n != vb.len() {
        return Err(format!("The two cut ends do not match: one has {n} corners, the other {}", vb.len()));
    }
    if dot(na, rot.apply_vector(nb)) > -0.99999 {
        return Err("The two cut ends do not face each other, so the pieces cannot meet there".into());
    }
    let depth = |p| dot(na, math::sub(p, ca));
    if va.iter().any(|&v| depth(a.mesh.position(v)).abs() > EPS) {
        return Err("The cut end is not flat".into());
    }
    // A cap may face into a room or out of a solid. In either case the
    // complete shells must be on opposite sides of the common plane.
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for z in a
        .mesh
        .vert_ids()
        .map(|v| depth(a.mesh.position(v)))
        .chain(b.mesh.vert_ids().map(|v| -depth(snap(b.mesh.position(v)))))
    {
        lo = lo.min(z);
        hi = hi.max(z);
    }
    if lo < -EPS && hi > EPS || lo >= -EPS && hi <= EPS {
        return Err("The pieces would stand in one another where they join".into());
    }
    // Reverse winding and allow any starting corner. Never scale to fit.
    let start = (0..n)
        .find(|&offset| (0..n).all(|i| math::dist2(a.mesh.position(va[(offset + n - i) % n]), snap(b.mesh.position(vb[i]))) <= EPS * EPS))
        .ok_or("The two cut ends have different outlines")?;
    let mut mesh = Mesh::new();
    let mut caps = Vec::new();
    let mut seam = BTreeMap::<VertId, VertId>::new();
    for (d, omit, moving) in [(a, fa, false), (b, fb, true)] {
        let mut ids = BTreeMap::new();
        for v in d.mesh.vert_ids() {
            let p = d.mesh.position(v);
            let id = if moving {
                *seam.entry(v).or_insert_with(|| mesh.add_vert(snap(p), None))
            } else {
                mesh.add_vert(p, None)
            };
            ids.insert(v, id);
        }
        if !moving {
            for (i, &v) in vb.iter().enumerate() {
                seam.insert(v, ids[&va[(start + n - i) % n]]);
            }
        }
        for f in d.mesh.face_ids().filter(|&f| f != omit) {
            let mut poly = d.mesh.face_poly(f);
            for v in &mut poly.verts {
                *v = ids[v];
            }
            poly.src = None;
            poly.flags |= face_flags::LIGHTMAP_STALE;
            for c in &mut poly.corners {
                *c = c.fresh();
                if moving {
                    c.normal = rot.apply_vector(c.normal);
                    c.tangent = rot.apply_vector(c.tangent);
                    c.binormal = rot.apply_vector(c.binormal);
                    c.light_dir = rot.apply_vector(c.light_dir);
                }
            }
            let id = mesh.add_face(&poly).map_err(|e| e.to_string())?;
            if d.caps.contains(&f) {
                caps.push(id);
            }
        }
    }
    mesh.validate().map_err(|errors| errors.join("; "))?;
    if !seal(&[&mesh]).is_sealed() {
        return Err("the joined definition is not sealed".into());
    }
    let collision = check_collision(&mesh)?;
    let sill = va.iter().map(|&v| a.mesh.position(v)[2]).fold(f32::INFINITY, f32::min);
    let crossing = na[2].abs() < EPS && clear(&collision.bsp, [ca[0], ca[1], sill], na);
    Ok(Snipped {
        structure: a.structure,
        from: a.from,
        sources: a.sources.iter().chain(&b.sources).cloned().collect(),
        mesh: Arc::new(mesh),
        placements: a.placements.clone(),
        caps,
        crossing: Some(crossing),
    })
}

// A small footprint in definition units. These are sample rays, not a pathfinding certificate.
fn clear(bsp: &tags::collision::Bsp, center: [f32; 3], normal: [f32; 3]) -> bool {
    use collision_build::query::{locate, vector};
    let side = [-normal[1], normal[0], 0.0];
    for x in [-0.2, 0.0, 0.2] {
        let base = add(center, math::scale(side, x));
        let pt = |y, z| add(add(base, math::scale(normal, y)), [0.0, 0.0, z]);
        for y in [-0.25, -0.02, 0.02, 0.25] {
            let floor = vector(bsp, pt(y, 0.15), pt(y, -0.15));
            if !floor.hit.is_some_and(|h| (h.t - 0.5).abs() <= 0.1) {
                return false;
            }
        }
        for z in [0.05, 0.4, 0.75] {
            let (a, b) = (pt(-0.25, z), pt(0.25, z));
            if locate(bsp, a).is_none() || locate(bsp, b).is_none() {
                return false;
            }
            for trace in [vector(bsp, a, b), vector(bsp, b, a)] {
                if trace.hit.is_some() || !trace.missed.is_empty() {
                    return false;
                }
            }
        }
    }
    true
}
