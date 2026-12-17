//! Pick from the scenario's existing south-bank posts. The caller supplies
//! the current view at placement time.
use super::Point;

const MIN_RANGE: f32 = 6.;
const MAX_RANGE: f32 = 24.;
const POST_SPACING: f32 = 1.2;

fn valid(p: &Point) -> bool {
    p.iter().all(|v| v.is_finite() && v.abs() < 1e4)
}

fn delta(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Prefer the post furthest behind the view direction. Keep the first
/// scenario row on a tie so the same observation always replays alike.
pub(super) fn reserve(
    posts: &[Point],
    used: &[Point],
    player: Point,
    forward: Point,
    clear: impl Fn(Point) -> bool,
) -> Option<Point> {
    if posts.len() > 64 || used.len() > 64 || !valid(&player) || !used.iter().all(valid) {
        return None;
    }
    let length = dot(forward, forward).sqrt();
    if !length.is_finite() || length < 1e-4 {
        return None;
    }
    let view = forward.map(|x| x / length);
    let mut best = None;
    for &post in posts.iter().filter(|p| valid(p)) {
        let offset = delta(post, player);
        let range = dot(offset, offset).sqrt();
        if !(MIN_RANGE..=MAX_RANGE).contains(&range) {
            continue;
        }
        // Keep the entire front hemisphere clear, plus a margin of about
        // 14 degrees for the actor's extent and a slight camera turn.
        let facing = dot(view, offset) / range;
        if facing > -0.25 || best.is_some_and(|(score, _)| facing >= score) {
            continue;
        }
        if used.iter().any(|&p| {
            let d = delta(post, p);
            dot(d, d) < POST_SPACING * POST_SPACING
        }) {
            continue;
        }
        if clear(post) {
            best = Some((facing, post));
        }
    }
    best.map(|(_, post)| post)
}

#[cfg(test)]
mod tests {
    use super::Point;

    fn reserve(posts: &[Point], used: &[Point], player: Point, view: Point) -> Option<Point> {
        super::reserve(posts, used, player, view, |_| true)
    }

    #[test]
    fn occupied_rear_post_falls_back_to_another_hidden_post() {
        let posts = [[-8., 0., 0.], [-8., 3., 0.], [8., 0., 0.]];
        let choose = |allowed| super::reserve(&posts, &[], [0.; 3], [1., 0., 0.], |p| p == allowed);
        assert_eq!(choose(posts[1]), Some(posts[1]));
        assert_eq!(choose(posts[2]), None);
    }

    #[test]
    fn ford_reserve_requires_a_clear_rear_post() {
        // Rounded Studio south_ford positions and the observed opening pose.
        let posts = [
            [-9.478573, -12.309896, 1.115200],
            [-8.590047, -11.344108, 1.020641],
            [-7.701521, -10.378320, 0.923005],
            [-9.401310, -14.164211, 1.166592],
            [-7.624259, -12.232634, 0.949589],
            [-8.435521, -15.052736, 1.070447],
        ];
        let player = [-8.194039, 8.835890, 0.564276];
        let used = super::super::pair(&posts).unwrap();
        assert_eq!(used, [posts[2], posts[5]]);
        assert_eq!(
            reserve(&posts, &used, player, [-0.710016, -0.704185, 0.]),
            None
        );
        let north = [0., 1., 0.];
        assert_eq!(reserve(&posts, &used, player, north), Some(posts[1]));
        assert_eq!(reserve(&posts, &posts, player, north), None);
    }

    #[test]
    fn ford_reserve_checks_range_spacing_and_view_in_three_dimensions() {
        let player = [0.; 3];
        let forward = [1., 0., 0.];
        let rear = [-10., 0., 0.];
        let other = [-10., 4., 0.];
        for bad in [
            player,
            [-5., 0., 0.],
            [-23., 0., 9.],
            [8., 0., 0.],
            [-1., 8., 0.],
            [f32::NAN; 3],
        ] {
            assert_eq!(reserve(&[bad], &[], player, forward), None);
        }
        let posts = [other, rear];
        assert_eq!(reserve(&posts, &[], player, [3., 0., 0.]), Some(rear));
        assert_eq!(
            reserve(&posts, &[[-10., 0., 1.]], player, forward),
            Some(other)
        );
        assert_eq!(reserve(&[rear], &[], player, [0., 0., -1.]), None);
        for bad in [player, [f32::NAN; 3], [f32::INFINITY; 3]] {
            assert_eq!(reserve(&posts, &[], player, bad), None);
        }
        assert_eq!(reserve(&posts, &[], [f32::NAN; 3], forward), None);
        assert_eq!(reserve(&posts, &[[f32::NAN; 3]], player, forward), None);
        assert_eq!(reserve(&[rear; 65], &[], player, forward), None);
    }
}
