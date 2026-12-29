//! A level's open sea in another game's water
//! (docs/engine/native-render/water.md, "The open sea").
//!
//! The game draws it as a grid round the camera at one height, with strips of
//! the level's own along the beach. In a style of a person's all of those give
//! way to one surface from the shore to the horizon, found by where water
//! comes to (`water_shore::sea`).
//!
//! ```text
//!  the BSP's water definition ─> Open ─┐
//!  the level's faces ──────────────────┴─> near ─┬─> split keeps it as it is cut
//!                                          far  ─┘   fades to what is behind at its rim
//! ```

use level_packs::water_authored::{self as authored, Appended, Shore, UV_PER_UNIT};
use level_packs::water_pack::{Look, Pack, Surface, Vertex, param as q};
use water_shore::Ground;
use water_shore::sea::{Mesh, Sea};

use crate::shore::HARDLY;

/// How the names of the looks of a sea begin: over the level's ground, and
/// past it.
const NEAR: &str = "sea:";
const FAR: &str = "far sea:";
/// A see-through part this near the sea's height all over is a part of it: the
/// foam along its beach.
const FOAM: f32 = 0.25;
/// A solid part this near is the strip its beach is blended with.
const STRIP: f32 = 0.03;

/// The open water of a BSP as its tags have it.
#[derive(Clone, Debug, PartialEq)]
pub struct Open {
    /// The name of its shader's tag.
    pub look: String,
    pub height: f32,
    /// How far from the eye the game draws it, world units.
    pub far: f32,
    pub fog: Option<Fog>,
}

/// How open water goes to one colour with the distance from the eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub near: f32,
    pub far: f32,
    /// On the screen, 0 to 1.
    pub colour: [f32; 3],
}

/// Whether a look is a sea's.
pub(crate) fn is_sea(look: &Look) -> bool {
    look.name.starts_with(NEAR) || is_far(look)
}

/// Whether it is that of the part of a sea past the level.
pub(crate) fn is_far(look: &Look) -> bool {
    look.name.starts_with(FAR)
}

/// The name of the preset a look was made from.
#[cfg(feature = "gpu")]
pub(crate) fn preset_of(look: &Look) -> &str {
    let name = &look.name;
    name.strip_prefix(NEAR).or_else(|| name.strip_prefix(FAR)).unwrap_or(name)
}

/// Where the sea of `open` is in a level of `ground`.
pub(crate) fn find(open: &Open, ground: Option<&Ground>) -> Sea {
    match ground {
        Some(ground) => Sea::of(ground, open.height, &[]),
        None => Sea::of(&Ground::default(), open.height, &[]),
    }
}

/// Puts `sea` in `pack` in `look`, with `wave` at each corner. `shore` is what
/// it will have over the level. Its place in the pack; none where there is no
/// room for its looks.
pub(crate) fn lay(
    pack: &mut Pack,
    open: &Open,
    sea: &Sea,
    (look, wave): (Look, [f32; 9]),
    shore: Shore,
    done: &mut Appended,
) -> Option<usize> {
    let Some(first) = u16::try_from(pack.looks.len() + 1).ok().map(|last| last - 1) else {
        done.skipped.push(format!("{}: too many water looks", authored::sea_id(pack.structure_checksum)));
        return None;
    };
    let mut past = look.clone();
    past.name = format!("{FAR}{}", look.name);
    // Its waves and its foam are the open water's. A look with a painted
    // bank has its own pattern there, and no rim that fades.
    past.options.global_shape = 0;
    past.options.foam &= 1;
    if past.options.bank_alpha != 2 || look.has_waves() {
        past.options.bank_alpha = 1;
        past.params[q::BANKALPHA_INFLUENCE_DEPTH] = 1.0;
    }
    if look.has_waves() {
        // As the shore leaves it over the level (`crate::shore`).
        past.options.watercolor = 0;
        if let Some(clear) = shore.clear {
            past.params[q::WATER_MURKINESS] = -HARDLY.ln() / clear;
        }
    }
    let near = Look { name: format!("{NEAR}{}", look.name), ..look };
    let mesh = sea.mesh(open.far);
    pack.looks.extend([near, past]);
    let at = pack.surfaces.len();
    for (triangles, look, is_far) in [(&mesh.near, first, false), (&mesh.far, first + 1, true)] {
        if !triangles.is_empty() {
            pack.surfaces.push(surface(&mesh, triangles, open.height, look, wave, is_far));
        }
    }
    Some(at)
}

fn surface(mesh: &Mesh, triangles: &[[u32; 3]], z: f32, look: u16, wave: [f32; 9], is_far: bool) -> Surface {
    let mut at = vec![u32::MAX; mesh.corners.len()];
    let mut vertices = Vec::new();
    let triangles = triangles
        .iter()
        .map(|t| {
            t.map(|i| {
                let to = &mut at[i as usize];
                if *to == u32::MAX {
                    *to = vertices.len() as u32;
                    let corner = mesh.corners[i as usize];
                    let [x, y] = corner.at;
                    let mut water = wave;
                    water[0] *= corner.waves;
                    if is_far {
                        water[1] = corner.shows;
                    }
                    vertices.push(Vertex {
                        position: [x, y, z],
                        uv: [x * UV_PER_UNIT, y * UV_PER_UNIT],
                        normal: [0.0, 0.0, 1.0],
                        tangent: [1.0, 0.0, 0.0],
                        binormal: [0.0, -1.0, 0.0],
                        lightmap: [0.0; 2],
                        water,
                    });
                }
                *to
            })
        })
        .collect();
    Surface { look, page: -1, cluster: 0, vertices, triangles }
}

/// The parts of `world` that are the open sea's own, at `height`: what of it
/// lies on the water all over and is not itself water (`water`, the level's
/// pools). They are drawn with the game's sea and not with another's.
#[cfg(feature = "gpu")]
pub fn parts_of(
    world: &native_render::world::World,
    water: &std::collections::HashSet<(native_render::world::Owner, u32)>,
    height: f32,
) -> std::collections::HashSet<(native_render::world::Owner, u32)> {
    let lies = |b: &native_render::world::Aabb, near: f32| (b.min[2] - height).abs() <= near && (b.max[2] - height).abs() <= near;
    let foam = world.transparents.iter().filter(|t| lies(&t.bounds, FOAM)).map(|t| (t.owner, t.part));
    let strips = world.draws.iter().filter(|d| lies(&d.bounds, STRIP)).map(|d| (d.owner, d.part));
    foam.chain(strips).filter(|part| !water.contains(part)).collect()
}

#[cfg(all(test, feature = "gpu"))]
mod tests;
