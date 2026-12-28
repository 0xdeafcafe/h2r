//! Perspective fit and navigation for Studio's offline preview stages.

use native_render::model::{Model, ModelDraw};
use scenario_edit::geometry::{Camera, Exact};
use scenario_edit::native_view::preview::{Matrix, Piece};

pub(crate) type Bounds = ([f32; 3], [f32; 3]);

/// Leave about twelve percent of the limiting dimension free.
pub(crate) const FILL: f32 = 0.88;

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}

pub(crate) fn middle((lo, hi): Bounds) -> [f32; 3] {
    std::array::from_fn(|i| lo[i] + (hi[i] - lo[i]) * 0.5)
}

pub(crate) fn corners((lo, hi): Bounds) -> [[f32; 3]; 8] {
    std::array::from_fn(|n| std::array::from_fn(|i| if n & (1 << i) == 0 { lo[i] } else { hi[i] }))
}

pub(crate) fn bounds(points: &[[f32; 3]]) -> Option<Bounds> {
    let (&first, rest) = points.split_first()?;
    Some(rest.iter().fold((first, first), |(lo, hi), p| {
        (
            std::array::from_fn(|i| lo[i].min(p[i])),
            std::array::from_fn(|i| hi[i].max(p[i])),
        )
    }))
}

/// Skin just the vertices reached by the selected permutations' draws.
pub(crate) fn visible(piece: &Piece, nodes: &[Matrix], points: &mut Vec<[f32; 3]>) {
    let model = &piece.model.model;
    drawn_vertices(model, model.draws.iter().chain(&model.transparents), nodes, points);
}

/// Skin the opaque draws when the offline picture lacks the blended part.
pub(crate) fn visible_opaque(piece: &Piece, nodes: &[Matrix], points: &mut Vec<[f32; 3]>) {
    let model = &piece.model.model;
    drawn_vertices(model, &model.draws, nodes, points);
}

pub(crate) const SWORD_BLADE_MISSING: &str = "The blade needs the game. Showing the hilt";

/// The stock sword's blended blade is absent in the hosted picture at
/// rest. Keep the opaque hilt in frame. Other models can draw beyond their
/// opaque parts, so keep their blended geometry in the fit.
pub(crate) fn sword_at_rest(name: &str, piece: &Piece) -> bool {
    let model = &piece.model.model;
    let stock = ["objects", "weapons", "melee", "energy_blade", "energy_blade"];
    let mut parts = name.split(['\\', '/']);
    !model.draws.is_empty()
        && !model.transparents.is_empty()
        && stock.into_iter().all(|word| parts.next().is_some_and(|p| word.eq_ignore_ascii_case(p)))
        && parts.next().is_none()
}

fn drawn_vertices<'a>(
    model: &Model,
    draws: impl IntoIterator<Item = &'a ModelDraw>,
    nodes: &[Matrix],
    points: &mut Vec<[f32; 3]>,
) {
    let indices = draws.into_iter().filter_map(|draw| {
        let start = draw.first_index as usize;
        let end = start.checked_add(draw.index_count as usize)?;
        model.indices.get(start..end)
    }).flatten();
    let mut seen = vec![false; model.vertices.len()];
    for &index in indices {
        let i = index as usize;
        if let Some(seen) = seen.get_mut(i)
            && !std::mem::replace(seen, true)
        {
            let vertex = &model.vertices[i];
            let p = if model.inverse_binds.is_empty() {
                nodes
                    .first()
                    .map_or(vertex.position, |node| node.point(vertex.position))
            } else {
                model.skin(vertex, nodes)
            };
            if p.iter().all(|v| v.is_finite()) {
                points.push(p);
            }
        }
    }
}

/// Halo models face +X. Flat meshes face their thinnest axis.
pub(crate) fn angles(group: [u8; 4], (lo, hi): Bounds) -> [f32; 2] {
    use std::f32::consts::FRAC_PI_2;
    let span: [f32; 3] = std::array::from_fn(|i| hi[i] - lo[i]);
    let flat = |i: usize, j: usize, k: usize| span[i] < span[j].min(span[k]) * 0.08;
    match &group {
        b"weap" | b"eqip" => [1.43, 0.14],
        b"vehi" | b"bipd" | b"crea" => [0.8, 0.3],
        _ if flat(0, 1, 2) => [0.0, 0.0],
        _ if flat(1, 0, 2) => [FRAC_PI_2, 0.0],
        _ if flat(2, 0, 1) => [0.0, 1.56],
        _ => [0.8, 0.3],
    }
}

/// Fit in the image above a bottom overlay, measured as a fraction of
/// image height. At a given distance the four frustum planes give an
/// interval of admissible camera offsets on each axis. Solve for the first
/// distance where those intervals overlap, then centre the projection.
pub(crate) fn fit(
    bounds: Bounds,
    points: &[[f32; 3]],
    [yaw, pitch]: [f32; 2],
    size: [u32; 2],
    bottom: f32,
) -> Camera {
    let centre = middle(bounds);
    let mut camera = Camera {
        target: centre,
        yaw,
        pitch,
        fov_y: 40f32.to_radians(),
        ..Camera::default()
    };
    let basis = camera.basis();
    let box_points = corners(bounds);
    let points = if points.is_empty() {
        &box_points
    } else {
        points
    };
    let view: Vec<_> = points
        .iter()
        .map(|p| {
            let delta = std::array::from_fn(|i| p[i] - centre[i]);
            [
                dot(delta, basis[1]),
                dot(delta, basis[2]),
                dot(delta, basis[0]),
            ]
        })
        .collect();
    let aspect = size[0].max(1) as f32 / size[1].max(1) as f32;
    let tangent = (camera.fov_y * 0.5).tan();
    let bottom = bottom.clamp(0.0, 0.45);
    let lens = [tangent * aspect, tangent];
    let span = extent(bounds);
    let mut distance = view.iter().map(|p| -p[2]).fold(0.0, f32::max) + span * 0.06;
    let limits = [
        [-FILL, FILL],
        [
            bottom - (1.0 - bottom) * FILL,
            bottom + (1.0 - bottom) * FILL,
        ],
    ];
    let edges: [[f32; 2]; 2] = std::array::from_fn(|i| {
        let [lo, hi] = limits[i].map(|v| v * lens[i]);
        let lower = view
            .iter()
            .map(|p| p[i] - hi * p[2])
            .fold(f32::NEG_INFINITY, f32::max);
        let upper = view
            .iter()
            .map(|p| p[i] - lo * p[2])
            .fold(f32::INFINITY, f32::min);
        distance = distance.max((lower - upper) / (hi - lo));
        [lower, upper]
    });
    let shift: [f32; 2] = std::array::from_fn(|i| {
        let [lo, hi] = limits[i].map(|v| v * lens[i]);
        let [lower, upper] = edges[i];
        let (mut a, mut b) = (lower - hi * distance, upper - lo * distance);
        for _ in 0..10 {
            let m = (a + b) * 0.5;
            let (left, right) = view
                .iter()
                .map(|p| (p[i] - m) / (distance + p[2]))
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(l, r), v| {
                    (l.min(v), r.max(v))
                });
            if left + right > lo + hi {
                a = m;
            } else {
                b = m;
            }
        }
        (a + b) * 0.5
    });
    camera.target =
        std::array::from_fn(|i| centre[i] + basis[1][i] * shift[0] + basis[2][i] * shift[1]);
    camera.distance = distance;
    clipped(camera, bounds)
}

fn extent((lo, hi): Bounds) -> f32 {
    (0..3).map(|i| hi[i] - lo[i]).fold(0.0001, f32::max)
}

fn depths(camera: &Camera, bounds: Bounds) -> [f32; 2] {
    let eye = camera.eye();
    let forward = camera.forward();
    corners(bounds)
        .into_iter()
        .map(|p| dot(std::array::from_fn(|i| p[i] - eye[i]), forward))
        .fold([f32::INFINITY, f32::NEG_INFINITY], |[lo, hi], d| {
            [lo.min(d), hi.max(d)]
        })
}

pub(crate) fn clipped(mut camera: Camera, bounds: Bounds) -> Camera {
    let [lo, hi] = depths(&camera, bounds);
    let span = extent(bounds);
    let near = (lo * 0.25).max(span * 0.0001);
    let far = (hi + span * 24.0).max(near + span);
    camera.exact = Some(Exact {
        eye: camera.eye(),
        forward: camera.forward(),
        up: camera.basis()[2],
        near,
        far,
    });
    camera
}

/// Orbit around the model's middle, retaining optical centring in camera
/// space. A wheel step follows the pointer's ray at the pivot's depth.
pub(crate) fn navigate(
    mut camera: Camera,
    bounds: Bounds,
    aspect: f32,
    turn: [f32; 2],
    pan: [f32; 2],
    nearer: f32,
    pointer: [f32; 2],
) -> Camera {
    camera.exact = None;
    let centre = middle(bounds);
    let old = camera.basis();
    let offset = std::array::from_fn(|i| camera.target[i] - centre[i]);
    camera.orbit(-turn[0], turn[1]);
    let [forward, right, up] = camera.basis();
    camera.target = std::array::from_fn(|i| {
        centre[i]
            + forward[i] * dot(offset, old[0])
            + right[i] * dot(offset, old[1])
            + up[i] * dot(offset, old[2])
    });
    let span = extent(bounds);
    // Keep the eye on this side of the nearest possible surface.
    let nearest = if turn != [0.0; 2] || nearer > 1.0 {
        camera.distance - depths(&camera, bounds)[0] + span * 0.035
    } else {
        0.0
    };
    let min = nearest.max(span * 0.04);
    let far = min.max(span * 80.0).max(camera.distance);
    let distance = (camera.distance / nearer.max(0.01)).clamp(min, far);
    let shift = (camera.distance - distance) * 2.0 * (camera.fov_y * 0.5).tan();
    for i in 0..3 {
        camera.target[i] +=
            shift * (right[i] * (pointer[0] - 0.5) * aspect - up[i] * (pointer[1] - 0.5));
    }
    camera.distance = distance;
    camera.pan(pan[0], pan[1], 1.0);
    clipped(camera, bounds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::TagId;
    use native_render::model::ModelVertex;
    use scenario_edit::native_view::NativeModel;

    #[test]
    fn fits_and_centres_at_each_size_with_room_for_an_overlay() {
        for size in [[1280, 500], [340, 720], [184, 136]] {
            let aspect = size[0] as f32 / size[1] as f32;
            for (group, hi) in [
                (*b"eqip", [0.05, 0.04, 0.06]),
                (*b"vehi", [48.0, 28.0, 54.0]),
                (*b"weap", [8.0, 0.2, 1.0]),
                (*b"mode", [0.0, 1.0, 2.0]),
            ] {
                let b = ([0.0; 3], hi);
                let mut points = corners(b).to_vec();
                points.remove(7);
                let camera = fit(b, &points, angles(group, b), size, 0.2);
                let uv: Vec<_> = points
                    .iter()
                    .map(|p| camera.project(*p, aspect).unwrap())
                    .collect();
                for i in 0..2 {
                    let lo = uv.iter().map(|p| p[i]).fold(1.0, f32::min);
                    let hi = uv.iter().map(|p| p[i]).fold(0.0, f32::max);
                    let centre = [0.5, 0.4][i];
                    assert!(((lo + hi) * 0.5 - centre).abs() < 0.002, "{uv:?}");
                    assert!(
                        lo >= centre * (1.0 - FILL) - 0.001 && hi <= centre * (1.0 + FILL) + 0.001
                    );
                }
                let [_, hi] = depths(&camera, b);
                let (near, far) = camera.near_far();
                assert!(near > 0.0 && hi < far);
            }
        }
    }

    #[test]
    fn a_rifle_profile_fills_the_frame_evenly_from_both_sides() {
        let shape = ([0.0, -0.10, -0.12], [1.32, 0.06, 0.12]);
        let mut points = corners(([0.75, -0.10, -0.12], [1.32, 0.06, 0.12])).to_vec();
        points.extend(corners(([0.0, -0.02, 0.01], [0.75, 0.02, 0.05])));
        for size in [[1200, 800], [240, 160]] {
            for yaw in [1.43, 1.43 + std::f32::consts::PI] {
                let camera = fit(shape, &points, [yaw, 0.14], size, 0.0);
                let aspect = size[0] as f32 / size[1] as f32;
                let [left, top, right, bottom] = points.iter().fold([1.0_f32, 1.0, 0.0, 0.0], |[l, t, r, b], p| {
                    let [x, y] = camera.project(*p, aspect).unwrap();
                    [l.min(x), t.min(y), r.max(x), b.max(y)]
                });
                assert!((right - left - FILL).abs() < 0.002, "{left}..{right}");
                assert!((left + right - 1.0).abs() < 0.002, "{left}..{right}");
                assert!((top + bottom - 1.0).abs() < 0.002, "{top}..{bottom}");
            }
        }
    }

    #[test]
    fn a_blade_that_does_not_draw_cannot_centre_or_shrink_its_hilt() {
        let hilt = [[0.0, -0.1, 0.0], [0.0, 0.1, 0.0], [0.0, 0.0, 0.3]];
        let blade = [[0.0, -0.1, 0.1], [1.0, -0.1, 0.1], [0.0, 0.0, 0.2]];
        let vertices = hilt.into_iter().chain(blade).map(|position| ModelVertex { position, ..Default::default() }).collect();
        let model = Model {
            vertices,
            indices: vec![0, 1, 2, 3, 4, 5],
            draws: vec![ModelDraw { material: 0, first_index: 0, index_count: 3 }],
            transparents: vec![ModelDraw { material: 1, first_index: 3, index_count: 3 }],
            ..Default::default()
        };
        let piece = Piece {
            model: NativeModel::of_model(TagId(1), model),
            mode: TagId(1),
            untextured: Vec::new(),
            picked: Vec::new(),
            left_off: Vec::new(),
            skeleton: Vec::new(),
            node_names: Vec::new(),
        };
        assert!(sword_at_rest("objects/weapons/melee/energy_blade/energy_blade", &piece));
        assert!(!sword_at_rest("custom/energy_blade/energy_blade", &piece));
        let mut points = Vec::new();
        visible_opaque(&piece, &[Matrix::IDENTITY], &mut points);
        assert_eq!(points.as_slice(), hilt.as_slice());
        points.clear();
        visible(&piece, &[Matrix::IDENTITY], &mut points);
        assert!(points.contains(&blade[1]));
    }

    #[test]
    fn wheel_leaves_the_point_on_its_ray_and_stays_outside_the_model() {
        let b = ([-1.0; 3], [1.0; 3]);
        let c = fit(b, &[], [0.8, 0.3], [400, 400], 0.0);
        let pointer = [0.63, 0.42];
        let [_, right, up] = c.basis();
        let h = c.distance * 2.0 * (c.fov_y * 0.5).tan();
        let p = std::array::from_fn(|i| c.target[i] + h * (right[i] * 0.13 + up[i] * 0.08));
        let next = navigate(c, b, 1.0, [0.0; 2], [0.0; 2], 1000.0, pointer);
        let uv = next.project(p, 1.0).unwrap();
        assert!((uv[0] - pointer[0]).abs() < 0.001 && (uv[1] - pointer[1]).abs() < 0.001);
        assert!(depths(&next, b)[0] > next.near_far().0);
    }
}
