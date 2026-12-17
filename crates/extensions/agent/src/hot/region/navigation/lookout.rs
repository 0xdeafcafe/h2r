//! A player can detour to the offshore gallery. No guest AI sector is
//! implied by this check and the ordinary shore remains valid without it.
use super::{Hull, Point, Request, Source, Terrain, incursion, live_floor};

pub(super) fn post(
    req: Request,
    prefix: &str,
    grids: &Terrain,
    hulls: &[Hull],
    names: &[&str],
) -> Option<Point> {
    if !matches!(req.y, -56 | 56) {
        return None;
    }
    let has = |part| {
        names
            .iter()
            .any(|name| name.strip_prefix(prefix) == Some(part))
    };
    if !has("shoal:0") || !has("island_access:0") || !has("island_lookout:0") {
        return None;
    }
    let x = 224. + 256. * f32::from(req.index - 1);
    let route = agent_proto::hot::lookout_path(x, (req.y as f32).signum());
    let (point, source) = supported(&route, grids, hulls)?;
    let Source::Hull(i) = source else { return None };
    (names.get(i)?.strip_prefix(prefix) == Some("island_lookout:0")).then_some(point)
}

// Sweep a standing player between pitch breaks and recheck actual support
// at half-unit intervals. A hole in the lower flight must disqualify even
// a clear shelf at the top. Only the server chooses the pickup location.
fn supported(route: &[Point], grids: &Terrain, hulls: &[Hull]) -> Option<(Point, Source)> {
    let mut last = None;
    for pair in route.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if hulls
            .iter()
            .any(|h| incursion::blocks_walk(&h.planes, a, b))
        {
            return None;
        }
        let steps = ((b[0] - a[0]).hypot(b[1] - a[1]) * 2.).ceil().max(1.) as usize;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let [x, y, z] = std::array::from_fn(|j| a[j] + (b[j] - a[j]) * t);
            let (source, hit) = live_floor::nearest(
                Some(hulls),
                Some(grids),
                [x, y, z + 0.4],
                [0., 0., -0.8],
                1.,
            )?;
            let floor = z + 0.4 - 0.8 * hit.fraction;
            if (floor - z).abs() > 0.12 || hit.plane[2] < 0.95 {
                return None;
            }
            last = Some(([x, y, floor], source));
        }
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookout_cache_requires_clearance_and_continuous_footing() {
        let grids = Terrain::new();
        let route = [[0., 0., 1.], [3., 0., 1.], [6., 0., 1.]];
        let slab = |lo: f32, hi: f32, z: f32| Hull {
            planes: vec![
                [-1., 0., 0., -lo],
                [1., 0., 0., hi],
                [0., -1., 0., 2.],
                [0., 1., 0., 2.],
                [0., 0., -1., 0.],
                [0., 0., 1., z],
            ],
        };
        let floor = slab(-1., 7., 1.);
        let (point, source) = supported(&route, &grids, std::slice::from_ref(&floor)).unwrap();
        assert_eq!(source, Source::Hull(0));
        assert!((point[2] - 1.).abs() < 0.001);
        assert!(supported(&route, &grids, &[slab(-1., 1., 1.), slab(2., 7., 1.)]).is_none());
        assert!(supported(&route, &grids, &[floor, slab(1.2, 1.21, 2.)]).is_none());
    }
}
