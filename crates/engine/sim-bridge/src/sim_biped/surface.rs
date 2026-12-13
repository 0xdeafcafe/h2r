//! Resolve the sphere query's mean push against actual contact planes.
use sim_objects::biped::step_host::RayHit;

type Vec3 = [f32; 3];

pub(super) trait Rays {
    fn cast(&mut self, start: Vec3, delta: Vec3) -> impl Future<Output = Option<RayHit>> + Send;
}

impl Rays for super::BipedCalls {
    async fn cast(&mut self, start: Vec3, delta: Vec3) -> Option<RayHit> {
        super::BipedHost::step_ray(self, start, delta).await
    }
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The ray against the mean push can land on the next triangle of a
/// flat floor. Its direction then points sideways even though both
/// triangles face straight up. Only use the perpendicular point when a
/// second ray finds the same plane there. A miss can be a real edge.
pub(super) async fn nearest(
    center: Vec3,
    back: Vec3,
    direction: Vec3,
    rays: &mut impl Rays,
) -> Option<Vec3> {
    let hit = rays.cast(center, back).await?;
    let at = |delta: Vec3, t: f32| [0, 1, 2].map(|i| center[i] + t * delta[i]);
    let original = Some(at(back, hit.fraction));
    let n = hit.normal;
    let toward = -dot(back, n);
    if n[2] < std::f32::consts::FRAC_1_SQRT_2 || toward <= 0.0 {
        return original;
    }
    let tangent = [0, 1, 2].map(|i| back[i] + toward * n[i]);
    let side = dot(tangent, tangent).sqrt();
    if side < 1e-5 {
        return original;
    }
    let reach = dot(back, back).sqrt();
    let down = n.map(|v| -v * reach);
    let Some(floor) = rays.cast(center, down).await else {
        return original;
    };
    let depth = reach * floor.fraction;
    if dot(floor.normal, n) < 0.99999 || (depth - hit.fraction * toward).abs() > 1e-4 {
        return original;
    }

    // A wall also deflects the mean push. After sliding along the floor
    // the next sweep must still see it, even at a glancing angle where
    // the center ray along the move does not reach the wall.
    if dot(direction, tangent) > 0.0 {
        let across = tangent.map(|v| v * (reach / side));
        if let Some(wall) = rays.cast(center, across).await {
            if dot(direction, wall.normal) < 0.0
                && (dot(direction, n) >= -1e-4 || wall.fraction < floor.fraction)
            {
                return Some(at(across, wall.fraction));
            }
        }
    }
    Some(at(down, floor.fraction))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::task::{Context, Poll, Waker};

    // The measured lower sphere at a floor seam. The oblique ray lands
    // on the adjacent triangle and the vertical one on the triangle below.
    const CENTER: Vec3 = [48.24092, 17.881, 48.12062];
    const UP: Vec3 = [0.0, 0.0, 1.0];
    const FLOOR: f32 = 47.99994;

    struct Scene {
        edge: bool,
        wall: bool,
    }

    impl Rays for Scene {
        async fn cast(&mut self, _: Vec3, delta: Vec3) -> Option<RayHit> {
            if delta[2] < 0.0 && (!self.edge || delta[1] < 0.0) {
                return Some(RayHit {
                    fraction: (FLOOR - CENTER[2]) / delta[2],
                    normal: UP,
                });
            }
            if self.wall && delta[1] < 0.0 {
                return Some(RayHit {
                    fraction: -0.19 / delta[1],
                    normal: [0.0, 1.0, 0.0],
                });
            }
            None
        }
    }

    fn probe(direction: Vec3, edge: bool, wall: bool) -> Vec3 {
        let back = [0.0, -0.51524 * 0.425, -0.85704 * 0.425];
        let mut scene = Scene { edge, wall };
        let mut future = std::pin::pin!(nearest(CENTER, back, direction, &mut scene));
        let Poll::Ready(Some(point)) = future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        else {
            panic!("all test rays answer immediately")
        };
        point
    }

    #[test]
    fn coplanar_seam_does_not_turn_the_floor_into_a_ramp() {
        for dir in [[0.0; 3], [0.0, 0.0, -1.0], [0.0, -1.0, 0.0]] {
            assert_eq!(probe(dir, false, false), [CENTER[0], CENTER[1], FLOOR]);
        }
    }

    #[test]
    fn missing_floor_under_the_sphere_keeps_the_edge() {
        let point = probe([0.0, -1.0, 0.0], true, false);
        assert!(point[1] < CENTER[1] - 0.07);
        assert_eq!(point[2], FLOOR);
    }

    #[test]
    fn a_glancing_move_along_the_floor_still_hits_the_wall() {
        let point = probe([0.8660254, -0.5, 0.0], false, true);
        assert!((point[1] - (CENTER[1] - 0.19)).abs() < 1e-5);
        assert_eq!(point[2], CENTER[2]);
        assert_eq!(probe([0.0, 1.0, 0.0], false, true)[2], FLOOR);
    }
}
