//! The Model tab's CPU pictures (docs/apps/studio/model-tab.md, "Drawing"):
//! Shaded and Wireframe from the posed model's skinned vertices, and the
//! bone and marker overlays `anim.sample` draws into its PNG. The window
//! uploads the same pictures; only Textured needs the GPU.

use scenario_edit::geometry::{self, Camera};
use scenario_edit::native_view::preview::{Matrix, Piece};
pub use tag_pictures::raster::Canvas;

use super::{Posed, project};

/// The shaded surface's grey before the light (sRGB 0..1).
const SURFACE: [f32; 3] = [0.78, 0.77, 0.74];
/// The wire's colour.
pub const WIRE: [u8; 4] = [200, 200, 200, 255];
/// Bones and joints: the design standards' light colour.
pub const BONE: [u8; 4] = [240, 228, 66, 255];
/// Markers: the collision family's colour, distinct from the bones.
pub const MARKER: [u8; 4] = [204, 121, 167, 255];

/// The triangles of `piece`, posed as `nodes`, on `canvas` seen by
/// `camera`: grey faces lit from the eye, or with `wire` their edges alone.
pub fn surface(canvas: &mut Canvas, piece: &Piece, nodes: &[Matrix], camera: &Camera, wire: bool) {
    let model = &piece.model.model;
    let world: Vec<[f32; 3]> = model.vertices.iter().map(|v| model.skin(v, nodes)).collect();
    let triangles = model.indices.as_chunks::<3>().0.iter().map(|triangle| triangle.map(|index| index as usize));
    surface_vertices(canvas, &world, triangles, camera, wire);
}

/// The shaded and wireframe modes also draw authored vertices before the
/// source has a map tag and skeleton.
pub(crate) fn surface_vertices(
    canvas: &mut Canvas, world: &[[f32; 3]], triangles: impl Iterator<Item = [usize; 3]>,
    camera: &Camera, wire: bool,
) {
    let (w, h) = (canvas.width as f32, canvas.height as f32);
    let aspect = w / h;
    let screen: Vec<Option<[f32; 3]>> = world
        .iter()
        .map(|&p| project(camera, aspect, p).map(|(uv, d)| [uv[0] * w, uv[1] * h, d]))
        .collect();
    let forward = camera.forward();
    for [a, b, c] in triangles {
        let (Some(Some(pa)), Some(Some(pb)), Some(Some(pc))) = (screen.get(a), screen.get(b), screen.get(c)) else {
            continue;
        };
        if wire {
            canvas.line([pa[0], pa[1]], [pb[0], pb[1]], WIRE);
            canvas.line([pb[0], pb[1]], [pc[0], pc[1]], WIRE);
            canvas.line([pc[0], pc[1]], [pa[0], pa[1]], WIRE);
            continue;
        }
        let n = geometry::normalize(geometry::cross(
            geometry::sub(world[b], world[a]),
            geometry::sub(world[c], world[a]),
        ));
        // A headlight: faces toward the eye bright, edge-on ones dark.
        let light = 0.25 + 0.75 * geometry::dot(n, forward).abs().min(1.0);
        let light = if light.is_finite() { light } else { 0.25 };
        let grey = SURFACE.map(|s| (s * light * 255.0).round().clamp(0.0, 255.0) as u8);
        canvas.triangle([*pa, *pb, *pc], grey);
    }
}

/// The triangles of `piece` as [`surface`] draws them, each point in the
/// colour `colour` gives it from the triangle's number and how much of each
/// corner is there.
pub fn painted(canvas: &mut Canvas, piece: &Piece, nodes: &[Matrix], camera: &Camera, colour: impl Fn(u32, [f32; 3]) -> [u8; 3]) {
    let model = &piece.model.model;
    let (w, h) = (canvas.width as f32, canvas.height as f32);
    let world: Vec<[f32; 3]> = model.vertices.iter().map(|v| model.skin(v, nodes)).collect();
    let screen: Vec<Option<[f32; 3]>> = world.iter().map(|&p| project(camera, w / h, p).map(|(uv, d)| [uv[0] * w, uv[1] * h, d])).collect();
    let forward = camera.forward();
    for (n, tri) in model.indices.chunks_exact(3).enumerate() {
        let [a, b, c] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        let (Some(Some(pa)), Some(Some(pb)), Some(Some(pc))) = (screen.get(a), screen.get(b), screen.get(c)) else {
            continue;
        };
        let across = geometry::cross(geometry::sub(world[b], world[a]), geometry::sub(world[c], world[a]));
        let light = 0.35 + 0.65 * geometry::dot(geometry::normalize(across), forward).abs().min(1.0);
        let light = if light.is_finite() { light } else { 0.35 };
        canvas.triangle_with([*pa, *pb, *pc], |share| colour(n as u32, share).map(|v| (f32::from(v) * light).round().clamp(0.0, 255.0) as u8));
    }
}

/// The bones (each node to its parent, joints as dots) and the markers
/// (dots) over `canvas`.
pub fn overlays(canvas: &mut Canvas, posed: &Posed, camera: &Camera, bones: bool, markers: bool) {
    let (w, h) = (canvas.width as f32, canvas.height as f32);
    let aspect = w / h;
    let px = |uv: [f32; 2]| [uv[0] * w, uv[1] * h];
    if bones {
        for (a, b) in super::bones(posed, camera, aspect) {
            canvas.line(px(a), px(b), BONE);
        }
        for j in super::joints(posed, camera, aspect) {
            canvas.dot(px(j), 2.0, BONE);
        }
    }
    if markers {
        for (_, at) in super::marker_points(posed, camera, aspect) {
            canvas.dot(px(at), 3.0, MARKER);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authored_vertices_draw_as_surfaces_and_wires() {
        let vertices = [[0.0, -1.0, -1.0], [0.0, 1.0, -1.0], [0.0, 0.0, 1.0]];
        let size = [64, 64];
        let bounds = ([0.0, -1.0, -1.0], [0.0, 1.0, 1.0]);
        let camera = super::super::framing::fit(bounds, &vertices, [0.0, 0.0], size, 0.0);
        let mut shaded = Canvas::new(size, [0.0; 3]);
        let mut wire = Canvas::new(size, [0.0; 3]);
        surface_vertices(&mut shaded, &vertices, [[0, 1, 2]].into_iter(), &camera, false);
        surface_vertices(&mut wire, &vertices, [[0, 1, 2]].into_iter(), &camera, true);
        assert!(wire.covered([0.0; 3]) > 0);
        assert!(shaded.covered([0.0; 3]) > wire.covered([0.0; 3]));
    }
}
