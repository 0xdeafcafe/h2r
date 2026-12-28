//! An outline as convex pieces, which is what a weather polyhedron is.

/// An outline with more pieces than this is kept as the one shape round it.
const MOST_PIECES: usize = 6;

type Point = [f32; 2];

fn cross(o: Point, a: Point, b: Point) -> f32 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

fn area(points: &[Point]) -> f32 {
    (1..points.len().saturating_sub(1)).map(|i| cross(points[0], points[i], points[i + 1])).sum::<f32>() / 2.0
}

fn is_convex(points: &[Point]) -> bool {
    let n = points.len();
    (0..n).all(|i| cross(points[i], points[(i + 1) % n], points[(i + 2) % n]) >= -1e-4)
}

/// The convex shape round `points`, counter-clockwise.
pub fn hull(points: &[Point]) -> Vec<Point> {
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    sorted.dedup();
    if sorted.len() < 3 {
        return sorted;
    }
    let half = |points: &mut dyn Iterator<Item = Point>| {
        let mut out: Vec<Point> = Vec::new();
        for p in points {
            while out.len() >= 2 && cross(out[out.len() - 2], out[out.len() - 1], p) <= 1e-6 {
                out.pop();
            }
            out.push(p);
        }
        out.pop();
        out
    };
    let mut out = half(&mut sorted.iter().copied());
    out.extend(half(&mut sorted.iter().rev().copied()));
    out
}

/// The outline as convex shapes that cover all of it, each counter-clockwise.
/// One with too many corners inwards is the one shape round it, which covers
/// more.
pub fn convex(corners: &[Point]) -> Vec<Vec<Point>> {
    let mut left = corners.to_vec();
    left.dedup();
    if area(&left) < 0.0 {
        left.reverse();
    }
    if left.len() < 3 || area(&left) < 1e-4 {
        return Vec::new();
    }
    if is_convex(&left) {
        return vec![hull(&left)];
    }
    let mut pieces: Vec<Vec<Point>> = Vec::new();
    while left.len() > 3 {
        let n = left.len();
        let ear = (0..n).find(|&i| {
            let [a, b, c] = [left[(i + n - 1) % n], left[i], left[(i + 1) % n]];
            let inside = |p: Point| cross(a, b, p) >= 0.0 && cross(b, c, p) >= 0.0 && cross(c, a, p) >= 0.0;
            cross(a, b, c) > 1e-6 && !left.iter().any(|&p| p != a && p != b && p != c && inside(p))
        });
        // One that crosses itself has none.
        let Some(i) = ear else { return vec![hull(corners)] };
        join(&mut pieces, vec![left[(i + n - 1) % n], left[i], left[(i + 1) % n]]);
        left.remove(i);
    }
    join(&mut pieces, left);
    if pieces.len() > MOST_PIECES { vec![hull(corners)] } else { pieces }
}

/// Adds `piece`, or makes one of `pieces` larger by it when the two together
/// are convex.
fn join(pieces: &mut Vec<Vec<Point>>, piece: Vec<Point>) {
    for had in pieces.iter_mut() {
        let both: Vec<Point> = had.iter().chain(&piece).copied().collect();
        let round = hull(&both);
        if area(&round) <= area(had) + area(&piece) + 1e-3 {
            *had = round;
            return;
        }
    }
    pieces.push(piece);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shape_with_a_corner_inwards_is_covered_and_no_more() {
        let l = [[0.0, 0.0], [4.0, 0.0], [4.0, 2.0], [2.0, 2.0], [2.0, 4.0], [0.0, 4.0]];
        let pieces = convex(&l);
        assert!((2..=3).contains(&pieces.len()), "{pieces:?}");
        assert!(pieces.iter().all(|p| is_convex(p)));
        assert!((pieces.iter().map(|p| area(p)).sum::<f32>() - 12.0).abs() < 1e-3);
        // The other way round it is the same.
        let back: Vec<_> = l.iter().rev().copied().collect();
        assert_eq!(convex(&back).len(), pieces.len());
    }

    #[test]
    fn a_jagged_one_is_the_shape_round_it() {
        let star: Vec<Point> = (0..40)
            .map(|k| {
                let (r, a) = (if k % 2 == 0 { 4.0 } else { 2.0 }, std::f32::consts::TAU * k as f32 / 40.0);
                [r * a.cos(), r * a.sin()]
            })
            .collect();
        let pieces = convex(&star);
        assert_eq!(pieces.len(), 1);
        assert!(area(&pieces[0]) >= area(&star));
    }

    #[test]
    fn a_line_is_nothing() {
        assert!(convex(&[[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]]).is_empty());
    }
}
