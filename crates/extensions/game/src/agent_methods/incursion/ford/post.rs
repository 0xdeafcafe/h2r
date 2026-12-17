//! Drop-zone selection on the six surveyed bank posts.
use super::{Point, distance2};
// Use a different clear bank post for each arrival. A visible transport
// signals the drop, so looking at the ford cannot prevent reinforcement.
pub(super) fn landing(
    posts: &[Point],
    player: Point,
    last: Option<Point>,
    mut clear: impl FnMut(Point) -> bool,
) -> Option<Point> {
    posts
        .iter()
        .copied()
        .filter(|&p| {
            p.iter().all(|v| v.is_finite() && v.abs() < 1e4)
                && distance2(player, p) >= 2.25 * 2.25
                && clear(p)
        })
        .max_by(|&a, &b| {
            let score = |p| {
                distance2(player, p).min(225.) + last.map_or(0., |q| distance2(q, p).min(16.) * 3.)
            };
            score(a).total_cmp(&score(b))
        })
}
