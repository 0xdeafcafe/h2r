//! The solid faces of placed objects, kept out of the structure's collision
//! (docs/apps/studio/structure-import.md, "Placed objects").
//!
//! Each object is cut apart from itself alone and has a collision BSP of its
//! own, so two that pass through each other cut nothing, and only the faces
//! of no object count against what one structure BSP holds. Computer players
//! walk on the structure's own faces only, so nothing stands apart while the
//! structure can hold it all, and past that it keeps the objects with the most
//! floor for their faces. [`Apart::of`] says how they part, for the count
//! ([`limits::takes`]) and the build alike; [`Apart::build`] compiles them.

use std::sync::Arc;

use content_kit::stage::brushed::{DEFINITION_SURFACES, PlacedSolid};

use super::memo::Memo;
use super::*;

/// Why an object does not stand apart, in words.
type Alone<T> = std::result::Result<T, String>;

/// A piece of an object that one collision BSP holds.
#[derive(Clone)]
pub(super) struct Part {
    /// Where its polygons' origin stands: whole world units, so that moving
    /// them rounds nothing off.
    at: [f32; 3],
    polys: Vec<Polygon>,
    pub(super) surfaces: usize,
}

/// One placed object's solid faces.
#[derive(Clone)]
struct Object {
    number: u32,
    /// Its triangles.
    tris: Vec<usize>,
    cut: usize,
    covered: usize,
    parts: Vec<Part>,
}

/// The placed objects of a scene.
#[derive(Clone, Default)]
pub(super) struct Apart {
    objects: Vec<Object>,
    notes: Vec<String>,
}

/// What building the objects came to.
#[derive(Default)]
pub(super) struct Solids {
    pub(super) placed: Vec<PlacedSolid>,
    pub(super) objects: usize,
    pub(super) surfaces: usize,
    /// The most faces one of `placed` has.
    pub(super) largest: usize,
    pub(super) polygons: usize,
    pub(super) cut: usize,
    pub(super) covered: usize,
    pub(super) climbable: usize,
    pub(super) invisible: usize,
    pub(super) notes: Vec<String>,
    pub(super) problems: Vec<String>,
}

/// How much of what a structure BSP holds is filled at most: the rooms' portals
/// cut more faces than are counted here.
const FILLED: f32 = 0.9;
/// The shares of that the objects that stay are picked for, tried in turn:
/// where two pass through each other they are cut into more faces than they
/// have apart.
const SHARES: [f32; 3] = [0.9, 0.65, 0.35];
/// How steep a floor is at most: its normal's height.
const FLOOR: f32 = 0.7;

/// Whether one structure BSP holds the solid faces of `tris`.
fn is_held(tris: &[&Tri], resolved: &[Resolved]) -> bool {
    let apart = collision_build::disjoint_welded(&polygons(tris, resolved), collision_build::DEFAULT_WELD);
    let most = collision_build::Limits::STRUCTURE;
    collision_build::counts(&apart.polygons, collision_build::WELDED).is_ok_and(|n| {
        let counted = [(n.surfaces, most.surfaces), (n.planes, most.planes), (n.edges, most.edges), (n.vertices, most.vertices)];
        counted.iter().all(|&(n, most)| n as f32 <= most as f32 * FILLED)
    })
}

/// The area of `t` a body can stand on.
fn floor(t: &Tri) -> f32 {
    let [a, b, c] = t.pts;
    let (u, v) = (sub(b, a), sub(c, a));
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let twice = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if n[2] > twice * FLOOR { twice / 2.0 } else { 0.0 }
}

/// Gives an object's triangles to the structure.
fn send_back(tris: &mut [Tri], of: &[usize]) {
    for &t in of {
        tris[t].object = None;
    }
}

/// How the last scenes' objects part, each with the triangles it gives the
/// structure.
static PARTED: Memo<(Arc<Apart>, Arc<Vec<usize>>)> = Memo::new();

impl Apart {
    /// The objects of `tris`, each in as many parts as it needs. What cannot
    /// stand apart is the structure's after this: its triangles name no
    /// object. A structure is never left without a solid face. Only what the
    /// structure cannot hold stands apart, unless `all` is to.
    pub(super) fn of(tris: &mut [Tri], resolved: &[Resolved], all: bool) -> Self {
        if !tris.iter().any(|t| t.collides && t.object.is_some()) {
            return Self::default();
        }
        let (apart, given) = PARTED.get(memo::key(tris, resolved, all), || {
            let named: Vec<usize> = (0..tris.len()).filter(|&i| tris[i].object.is_some()).collect();
            let apart = Self::part(tris, resolved, all);
            let given = named.into_iter().filter(|&i| tris[i].object.is_none()).collect();
            (Arc::new(apart), Arc::new(given))
        });
        send_back(tris, &given);
        Arc::unwrap_or_clone(apart)
    }

    fn part(tris: &mut [Tri], resolved: &[Resolved], all: bool) -> Self {
        let mut out = Self::default();
        if !all && is_held(&tris.iter().filter(|t| t.collides).collect::<Vec<_>>(), resolved) {
            tris.iter_mut().for_each(|t| t.object = None);
            return out;
        }
        let mut numbers: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for (i, t) in tris.iter().enumerate().filter(|(_, t)| t.collides) {
            if let Some(n) = t.object {
                numbers.entry(n).or_default().push(i);
            }
        }
        let bare = !tris.iter().any(|t| t.collides && t.object.is_none());
        let least = numbers.iter().min_by_key(|(n, of)| (of.len(), **n)).map(|(n, _)| *n);
        if let Some(of) = least.filter(|_| bare).and_then(|n| numbers.remove(&n)) {
            send_back(tris, &of);
            out.notes.push(format!(
                "nothing solid is the structure's own: the smallest placed object, of {} solid triangles, is",
                of.len()
            ));
        }
        for (number, of) in numbers {
            let own: Vec<&Tri> = of.iter().map(|&t| &tris[t]).collect();
            let apart = collision_build::disjoint_welded(&polygons(&own, resolved), collision_build::DEFAULT_WELD);
            match parts_of(apart.polygons) {
                Ok(parts) => out.objects.push(Object {
                    number,
                    tris: of,
                    cut: apart.cut.len(),
                    covered: apart.covered.len(),
                    parts,
                }),
                Err(why) => {
                    out.notes.push(fell_back(number, &why));
                    send_back(tris, &of);
                }
            }
        }
        if !all {
            out.keep_floors(tris, resolved);
            out.notes.push(format!(
                "the structure cannot hold all solid faces: {} placed objects have collision of their own, and computer players do not walk on them",
                out.objects.len()
            ));
        }
        out
    }

    /// Gives the structure as many objects as it has room for, those with the
    /// most floor for their faces first.
    fn keep_floors(&mut self, tris: &mut [Tri], resolved: &[Resolved]) {
        let faces = |o: &Object| o.parts.iter().map(|p| p.surfaces).sum::<usize>();
        let worth = |o: &Object| o.tris.iter().map(|&t| floor(&tris[t])).sum::<f32>() / faces(o).max(1) as f32;
        let mut ranked: Vec<(f32, usize, u32)> = self.objects.iter().map(|o| (worth(o), faces(o), o.number)).collect();
        ranked.retain(|&(worth, ..)| worth > 0.0);
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.2.cmp(&b.2)));
        let own = tris.iter().filter(|t| t.collides && t.object.is_none()).count();
        let most = collision_build::Limits::STRUCTURE.surfaces as f32 * FILLED;
        for share in SHARES {
            // A triangle is a face at most, before it is cut.
            let mut left = ((most * share) as usize).saturating_sub(own);
            let mut kept = BTreeSet::new();
            for &(_, faces, number) in &ranked {
                if faces <= left {
                    left -= faces;
                    kept.insert(number);
                }
            }
            if kept.is_empty() {
                return;
            }
            let stays = |t: &&Tri| t.collides && t.object.is_none_or(|n| kept.contains(&n));
            if is_held(&tris.iter().filter(stays).collect::<Vec<_>>(), resolved) {
                self.objects.retain(|o| !kept.contains(&o.number));
                for t in tris.iter_mut().filter(|t| t.object.is_some_and(|n| kept.contains(&n))) {
                    t.object = None;
                }
                return;
            }
        }
    }

    pub(super) fn parts(&self) -> impl Iterator<Item = &Part> {
        self.objects.iter().flat_map(|o| &o.parts)
    }

    /// Compiles every part. An object with one that does not compile is the
    /// structure's after this, and a note says so.
    pub(super) fn build(self, tris: &mut [Tri], materials: usize) -> Solids {
        let mut out = Solids { notes: self.notes, ..Solids::default() };
        for object in self.objects {
            let mut problems = Vec::new();
            let built: Alone<Vec<(Part, PlacedSolid)>> = (object.parts.into_iter())
                .map(|part| compiled(part, materials, &mut problems))
                .collect();
            let built = match built {
                Ok(built) => built,
                Err(why) => {
                    out.notes.push(fell_back(object.number, &why));
                    send_back(tris, &object.tris);
                    continue;
                }
            };
            if built.is_empty() {
                continue;
            }
            if built.len() > 1 {
                out.notes.push(format!(
                    "placed object {}: its collision is in {} parts, each of fewer than {DEFINITION_SURFACES} faces",
                    object.number,
                    built.len()
                ));
            }
            out.objects += 1;
            out.cut += object.cut;
            out.covered += object.covered;
            out.problems.extend(problems.into_iter().map(|p| format!("placed object {}: {p}", object.number)));
            for (part, solid) in built {
                let faces = solid.collision.surfaces.len();
                let flagged = |flag| part.polys.iter().filter(|p| p.flags & flag != 0).count();
                out.surfaces += faces;
                out.largest = out.largest.max(faces);
                out.polygons += part.polys.len();
                out.climbable += flagged(SURFACE_CLIMBABLE);
                out.invisible += flagged(SURFACE_INVISIBLE);
                out.placed.push(solid);
            }
        }
        out
    }
}

fn fell_back(number: u32, why: &str) -> String {
    format!("placed object {number}: its collision does not stand alone ({why}); it is in the structure's own")
}

/// One part's collision, and the part as it compiled.
fn compiled(mut part: Part, materials: usize, problems: &mut Vec<String>) -> Alone<(Part, PlacedSolid)> {
    let mut retries = 0;
    let collision = settle(&mut part.polys, part.at, &mut retries, problems, |polys| {
        collision_build::build_with(polys, &structure_limits())
    })
    .map_err(|e| e.to_string())?
    .bsp;
    let faces = collision.surfaces.len();
    if !(1..DEFINITION_SURFACES).contains(&faces) {
        return Err(format!("{faces} faces in one part"));
    }
    problems.extend(collision_build::verify::check(&collision, materials));
    let at = part.at;
    Ok((part, PlacedSolid { at, collision }))
}

/// `polys` in parts of fewer than [`DEFINITION_SURFACES`] faces, each cut
/// from the next across its longest side, half its polygons to a side.
fn parts_of(polys: Vec<Polygon>) -> Alone<Vec<Part>> {
    let mut out = Vec::new();
    let mut left = vec![polys];
    while let Some(polys) = left.pop() {
        if polys.is_empty() {
            continue;
        }
        let part = counted(&polys)?;
        if part.surfaces == 0 {
            continue;
        }
        if part.surfaces < DEFINITION_SURFACES {
            out.push(part);
            continue;
        }
        if polys.len() < 2 {
            return Err(format!("{} faces from one polygon", part.surfaces));
        }
        let [low, high] = halves(polys);
        left.extend([high, low]);
    }
    Ok(out)
}

/// `polys` about their own middle, with the faces they compile to.
fn counted(polys: &[Polygon]) -> Alone<Part> {
    let b = bounds_of(polys.iter().flat_map(|p| p.points.iter().copied()));
    let at: [f32; 3] = std::array::from_fn(|a| ((b[2 * a] + b[2 * a + 1]) / 2.0).round());
    let mut polys = polys.to_vec();
    for p in polys.iter_mut().flat_map(|p| &mut p.points) {
        *p = sub(*p, at);
    }
    let counts = collision_build::counts(&polys, collision_build::WELDED).map_err(|e| e.to_string())?;
    Ok(Part { at, polys, surfaces: counts.surfaces })
}

fn halves(mut polys: Vec<Polygon>) -> [Vec<Polygon>; 2] {
    let axis = longest_axis(bounds_of(polys.iter().flat_map(|p| p.points.iter().copied())));
    polys.sort_by(|a, b| centroid(&a.points)[axis].total_cmp(&centroid(&b.points)[axis]));
    let high = polys.split_off(polys.len() / 2);
    [polys, high]
}

#[cfg(test)]
#[path = "apart_tests.rs"]
mod tests;
