//! The extra ground of a 96 or 128 wu island. Studio briefs bfe84520e83a
//! and 6bdfd9ea182e, valley-landmarks and forerunner-terrain articles.
//! Low beds give the camp on the east plain cover to fight from, ledges
//! break the ridge's cliffs and worn stone lies on the far beaches.
use super::super::{Ground, Stream, ledge, shore_bed, site};
use super::fragment;
use crate::director::live::place::ground::{CAMP_TRAIL, IslandFrame, island_frame};
use agent_proto::hot::SEA_LEVEL;
use pathfind::incursion::CAMP_OFFSET;

/// Cover beds about the camp centre: local (x, y, rise). Two stand three
/// units in front of the guards, between them and the trail; two shelter
/// the flanks. Every bed keeps more than 2.5 units from the line through
/// both quads, which the live binding sweeps, and off the trail.
const CAMP_COVER: [[f32; 3]; 4] =
    [[-4., -4.6, 1.05], [4., -4.6, 1.15], [-9.5, -3.5, 1.2], [9.5, -3., 1.1]];

/// Camp cover, then ridge ledges and beach stones. `anchor` maps local
/// (x, y) about the island centre to a point on the quantized ground.
pub(super) fn dress(
    shape: [u8; 8],
    ground: &Ground,
    anchor: &dyn Fn(f32, f32) -> Result<[f32; 3], &'static str>,
    [warm, wet]: [&str; 2],
) -> Result<[Vec<site::Hull>; 3], String> {
    let IslandFrame { mid, top, grow, ridge, massif, .. } = island_frame(shape);
    if grow <= 0. {
        return Ok([Vec::new(), Vec::new(), Vec::new()]);
    }
    let mut rng = Stream::new(u32::from_le_bytes([shape[3], shape[4], shape[5], 0x5c]));
    let [cx, cy] = CAMP_OFFSET;
    let mut cover = Vec::new();
    // Jitter every bed's place and size within 0.4 units and never larger, so each guard
    // keeps cover and the flank beds stay off the trail.
    for [dx, dy, rise] in CAMP_COVER {
        let (dx, dy) = (dx + 0.4 * rng.signed(), dy + 0.4 * rng.signed());
        let (span, rise) = (2.2 * rng.range(0.75, 1.), rise * rng.range(0.85, 1.2));
        cover.push(shore_bed(&mut rng, ground, anchor(cx + dx, cy + dy)?, span, rise, warm)?);
    }

    // Ledges stand on the ridge's lower cliff band and bench: round its
    // north, west and east flanks. The south flank faces the camp. Jitter
    // each one's bearing, reach and size so no row of equal blocks lines
    // the rim.
    let mut stone = Vec::new();
    let [rx, ry, w, d] = ridge;
    for (angle, span, rise) in [
        (-20_f32, 3.4, 3.),
        (25., 3., 3.6),
        (70., 3.8, 4.2),
        (115., 3.2, 3.8),
        (160., 3.6, 3.2),
        (205., 2.8, 2.6),
    ] {
        let (sin, cos) = (angle + rng.range(-14., 14.)).to_radians().sin_cos();
        let reach = rng.range(0.72, 0.86);
        let (span, rise) = (span * rng.range(0.65, 1.), rise * rng.range(0.7, 1.35));
        // The rib is sheared: x leans back by 0.37 units per unit of y.
        let (a, b) = (reach * cos, reach * sin);
        let (x, y) = (rx - 0.37 * d * b + w * a, ry + d * b);
        stone.push(ledge(&mut rng, ground, anchor(x, y)?, span, rise, warm)?);
    }
    // Walk out from the massif's centre to the waterline and leave a pair
    // of worn stones there. Skip the bay behind the lookout, the camp and
    // the near shore of the landing frame.
    let [mx, my, radius] = massif;
    for angle in [-10_f32, 40., 90., 140., 190.] {
        let (sin, cos) = angle.to_radians().sin_cos();
        let mut r = 0.5 * radius;
        let mut at = None;
        while r < radius + 16. {
            let (x, y) = (mx + r * cos, my + r * sin);
            if y > top - 1. {
                break;
            }
            match anchor(x, y) {
                Ok(p) if p[2] <= SEA_LEVEL + 0.3 => {
                    at = Some((x, y));
                    break;
                }
                Ok(_) => r += 0.5,
                Err(_) => break,
            }
        }
        let Some((x, y)) = at else { continue };
        if y < 30. || (x - cx).hypot(y - cy) < 12. || (x - mid).abs() < 14. && y < 42. {
            continue;
        }
        for (dx, dy, span, rise) in [(0., 0.6, 1.9, 0.8), (1.3, -0.4, 1.1, 0.45)] {
            let p = anchor(x + dx * sin - dy * cos, y - dx * cos - dy * sin)?;
            let mat = if p[2] > SEA_LEVEL + 0.15 { warm } else { wet };
            stone.push(fragment(&mut rng, ground, p, span, rise, mat)?);
        }
    }
    // Cover clusters break the open plain between the camp and the
    // ridge's apron: two or three stones each, jittered in size and
    // spacing, clear of the camp, its trail and the beaches.
    let mut scatter = Vec::new();
    let mut clusters: Vec<[f32; 2]> = Vec::new();
    let mut spots = Vec::new();
    let mut y = 30.;
    while y < top - 10. {
        let mut x = mid - 30.;
        while x < mid + 30. {
            spots.push([x + 3. * rng.signed(), y + 3. * rng.signed()]);
            x += 9.;
        }
        y += 9.;
    }
    for [x, y] in spots {
        if clusters.len() == 4 {
            break;
        }
        let a = (x - rx + 0.37 * (y - ry)) / w;
        let b = (y - ry) / d;
        let near_trail = CAMP_TRAIL.windows(2).any(|s| {
            let ([ax, ay, _], [bx, by, _]) = (s[0], s[1]);
            let (dx, dy) = (bx - ax, by - ay);
            let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
            (x - ax - t * dx).hypot(y - ay - t * dy) < 10.
        });
        // Leave the grove north of the lookout's cove (studio's scenery
        // pass plants a pair at local x -7..-5, y 41..47) open.
        let grove = (-13. ..=1.).contains(&x) && (35. ..=53.).contains(&y);
        if a.hypot(b) < 1.5
            || grove
            || (x - cx).hypot(y - cy) < 15.
            || near_trail
            || clusters.iter().any(|c| (c[0] - x).hypot(c[1] - y) < 14.)
            || !matches!(anchor(x, y), Ok(p) if p[2] > SEA_LEVEL + 1.4)
        {
            continue;
        }
        let count = if rng.unit() < 0.5 { 2 } else { 3 };
        let mut placed = 0;
        for _ in 0..count {
            let (u, v) = (x + 2.2 * rng.signed(), y + 2.2 * rng.signed());
            let Ok(p) = anchor(u, v) else { continue };
            let (span, rise) = (rng.range(0.9, 2.3), rng.range(0.45, 1.3));
            scatter.push(fragment(&mut rng, ground, p, span, rise, warm)?);
            placed += 1;
        }
        if placed > 0 {
            clusters.push([x, y]);
        }
    }
    if cover.len() > site::MAX_HULLS || stone.len() > site::MAX_HULLS || scatter.len() > site::MAX_HULLS {
        return Err("island extras overflow a batch".into());
    }
    Ok([cover, stone, scatter])
}
