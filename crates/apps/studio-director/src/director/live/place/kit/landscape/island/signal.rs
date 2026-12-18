//! Studio briefs bfe84520e83a and 6bdfd9ea182e, valley-landmarks and
//! forerunner-architecture. A light above the roof marks the solid end
//! of the gallery from the water. Inside, the sight points back to shore.

use super::{CORE, EDGE, ISLAND_U, ISLAND_V, LIGHT, SHELL, loft, site};
use agent_proto::hot::COAST_BOUNDS;

// Keep the rake of the gallery in plan, including on the opposite bank.
fn course<const N: usize>(side: f32, points: [[f32; 3]; N]) -> [[f32; 3]; N] {
    let mut ring = points.map(|[u, v, z]| [u, side * (v + 0.19 * u), z]);
    if side < 0. {
        ring.reverse();
    }
    ring
}

pub(super) fn beacon(at: [f32; 3], side: f32) -> site::Hull {
    // The first two courses are the original end wall from floor to
    // lintel. Continue its outer slope through the roof, squeezing the
    // two returns together above the narrow band of illuminated faces.
    let rings = [
        [11.3, 12., 17.6, 4.45, 11.55],
        [14.1, 10., 16., 4.45, 11.55],
        [16., 11.2, 14.8, 4.76, 10.06],
        [16.34, 11.48, 14.55, 4.84, 9.76],
        [17.34, 12.54, 13.5, 5.15, 8.4],
    ]
    .map(|[z, a, b, near, far]| {
        course(side, [[a, near, z], [b, near, z], [b, far, z], [a, far, z]])
    });
    let mut wall = loft(at, rings, CORE);
    for (band, material) in wall.faces[2..]
        .chunks_exact_mut(4)
        .zip([CORE, SHELL, LIGHT, EDGE])
    {
        for face in band {
            face.material = material.into();
        }
    }
    wall
}

pub(super) fn console(at: [f32; 3], side: f32) -> [site::Hull; 2] {
    // The top leans towards the operator, with a folded rim. All three
    // sections share its slope so the bevels stay planar.
    let top = |v: f32| 11.77 - 0.22 * (v - 5.2);
    let rings = [(0.72, -0.5), (1., -0.09), (0.87, 0.)].map(|(r, dz)| {
        let points = [
            [-0.85, -0.55],
            [0.85, -0.55],
            [1.2, -0.25],
            [1.2, 0.22],
            [0.76, 0.55],
            [-0.76, 0.55],
            [-1.2, 0.22],
            [-1.2, -0.25],
        ]
        .map(|[x, y]| {
            let v = 5.58 + r * y;
            [9.72 + r * x, v, top(v) + dz]
        });
        course(side, points)
    });
    let mut desk = loft(at, rings, CORE);
    for face in &mut desk.faces[10..] {
        face.material = EDGE.into();
    }

    // Project the surveyed crossing into the skewed gallery coordinates.
    // From the console stop, the tip and centre of the heel line up with
    // the launch through the glass. Keep the whole lens below this ray.
    let [x, y, _] = agent_proto::hot::lookout_path(0., 1.)[10];
    let du = 96. - x;
    let dv = COAST_BOUNDS[3] - y - 0.19 * du;
    let operator_v = y - ISLAND_V - 0.19 * (x - ISLAND_U);
    let bearing = |v| x - ISLAND_U + (v - operator_v) * du / dv;
    let lens = [-0.025, 0.048].map(|dz| {
        let outline = [
            (0., 5.24),
            (0.27, 5.63),
            (0.27, 5.89),
            (-0.27, 5.89),
            (-0.27, 5.63),
        ];
        course(
            side,
            outline.map(|(dx, v)| [bearing(v) + dx, v, top(v) + dz]),
        )
    });
    let mut sight = loft(at, lens, EDGE);
    sight.faces[1].material = LIGHT.into();
    [desk, sight]
}

#[cfg(test)]
mod tests {
    use super::super::lookout;
    use super::*;
    use pathfind::incursion::{EYE_HEIGHT, intersects};

    #[test]
    fn lookout_light_clears_the_roof_and_console_points_to_the_launch() {
        for side in [-1., 1.] {
            let origin = 480.;
            let at = [origin + ISLAND_U, side * ISLAND_V, 0.];
            let launch = [origin + 96., side * COAST_BOUNDS[3], 0.];
            let mut eye = agent_proto::hot::lookout_path(origin, side)[10];
            eye[2] += EYE_HEIGHT;
            let [desk, sight] = console(at, side);
            let lens = &sight.faces[1];
            assert_eq!(lens.material, LIGHT);
            let mut rim = lens.ring.clone();
            if side < 0. {
                rim.reverse();
            }
            let heel = std::array::from_fn(|i| (rim[2][i] + rim[3][i]) * 0.5);
            for p in [rim[0], heel] {
                let t = (p[1] - eye[1]) / (launch[1] - eye[1]);
                let line = |i: usize| eye[i] + t * (launch[i] - eye[i]);
                assert!(t > 0. && t < 1.);
                assert!((p[0] - line(0)).abs() < 0.001);
                assert!(p[2] + 0.09 < line(2));
                assert!(!intersects(&desk.planes, eye, p, 0., 0., 0.));
                assert!(intersects(&desk.planes, p, p, -0.06, 0., 0.));
            }

            for reach in [0., 4.] {
                let parts = lookout(at, side, reach, "stone");
                assert_eq!(parts.len(), 16);
                let lamp = [at[0] + 13., side * (ISLAND_V + 4.81 + 0.19 * 13.), 16.17];
                for from in [launch, [at[0], side * (ISLAND_V - 37.), 1.35]] {
                    let mut hits = parts
                        .iter()
                        .filter(|h| intersects(&h.planes, from, lamp, 0., 0., 0.));
                    let beacon = hits.next().unwrap();
                    assert!(hits.next().is_none());
                    assert_eq!(
                        beacon.faces.iter().filter(|f| f.material == LIGHT).count(),
                        4
                    );
                }
            }
        }
    }
}
