//! What a structure would take of what a map can hold, counted before it is
//! built (docs/apps/studio/whole-levels.md, "What fits").
//!
//! The faces are gathered, joined and cut apart as [`build`](super::build)
//! does it. What is left out is what takes the time: the trees, the rooms,
//! the light and the pictures. A structure past a limit is counted to the
//! end, so that it can be said by how much.
//!
//! What the structure has no room for has collision of its own, each placed
//! object apart (`apart`): the solid limits are the structure's alone, `object_faces` the most any one
//! object's collision has. An object that turns out not to compile alone goes
//! to the structure only when it is built, and the build's report says so.

use serde::Serialize;

use content_kit::stage::brushed::DEFINITION_SURFACES;

use super::*;

/// One thing a map can hold only so much of.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Limit {
    /// What programs call it.
    pub key: &'static str,
    /// What a person calls it.
    pub what: &'static str,
    pub value: usize,
    pub max: usize,
}

impl Limit {
    /// How much too much there is.
    pub fn over(&self) -> usize {
        self.value.saturating_sub(self.max)
    }

    pub fn is_passed(&self) -> bool {
        self.value > self.max
    }

    /// It in one line.
    pub fn said(&self) -> String {
        let [value, max, over] = [self.value, self.max, self.over()].map(grouped);
        if self.is_passed() {
            return format!("{}: {value}, {over} more than the {max} a map can hold", self.what);
        }
        format!("{}: {value} of {max}", self.what)
    }
}

/// `n` with a comma between thousands.
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// What a structure takes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Takes {
    /// Drawn triangles. No field of a map ends these: the rooms do.
    pub triangles: usize,
    pub limits: Vec<Limit>,
}

impl Takes {
    pub fn passed(&self) -> impl Iterator<Item = &Limit> {
        self.limits.iter().filter(|l| l.is_passed())
    }

    pub fn fits(&self) -> bool {
        self.passed().next().is_none()
    }
}

/// Counts what `scene` would take, without building it.
pub fn takes(scene: &Scene, opts: &Options) -> Result<Takes> {
    let space = Space::new(scene, opts)?;
    // Each material by its own name: what it is drawn with counts for nothing.
    let named = |name: &str| Some(TagKey::new(map::FourCC(*b"shad"), name));
    let resolved = resolve_all(scene, &named, opts);
    let mut palette = Palette::new(resolved.len());
    let world = world(scene, &space);
    let (mut tris, _, _) = gather(scene, &world, &resolved, &mut palette);
    let faces = make_faces(scene, &world, &tris, &resolved);
    let (corners, indices) = load_of(&faces.faces);
    let placed = Apart::of(&mut tris, &resolved, opts.objects_apart);
    let apart = collision_build::disjoint_welded(&polygons(&own(&tris), &resolved), collision_build::DEFAULT_WELD);
    let solid = collision_build::counts(&apart.polygons, collision_build::DEFAULT_WELD);
    let solid = solid.map_err(|e| compile_error(&e))?;

    let most = collision_build::Limits::STRUCTURE;
    let limit = |key, what, value, max| Limit { key, what, value, max };
    Ok(Takes {
        triangles: faces.drawn_triangles,
        limits: vec![
            limit("solid_faces", "Solid faces", solid.surfaces, most.surfaces),
            limit("solid_planes", "Different planes of solid faces", solid.planes, most.planes),
            limit("solid_edges", "Edges of solid faces", solid.edges, most.edges),
            limit("solid_corners", "Corners of solid faces", solid.vertices, most.vertices),
            // Of a placed object, or of each part of one that was parted.
            limit("object_faces", "Solid faces of one placed object", placed.parts().map(|p| p.surfaces).max().unwrap_or(0), DEFINITION_SURFACES - 1),
            limit("objects", "Placed objects", placed.parts().count(), i16::MAX as usize),
            limit("materials", "Materials", palette.list.len(), usize::from(u16::MAX)),
            // The build parts what is drawn into as many rooms as it needs.
            limit("rooms", "Rooms", corners.max(indices).div_ceil(ROOM_CAP).max(1), MAX_ROOMS),
        ],
    })
}

#[cfg(test)]
#[path = "limits_tests.rs"]
mod tests;
