//! The extra ground of a 96 or 128 wu island. Studio briefs bfe84520e83a
//! and 6bdfd9ea182e, valley-landmarks and forerunner-terrain articles.
//! Low beds give the camp on the east plain cover to fight from, ledges
//! break the ridge's cliffs and worn stone lies on the far beaches.
use super::super::{Ground, Stream, ledge, shore_bed, site};
use super::fragment;
use crate::director::live::place::ground::{IslandFrame, island_frame};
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
) -> Result<[Vec<site::Hull>; 2], String> {
    let IslandFrame { mid, top, grow, ridge, massif, .. } = island_frame(shape);
    if grow <= 0. {
        return Ok([Vec::new(), Vec::new()]);
    }
    let mut rng = Stream::new(u32::from_le_bytes([shape[3], shape[4], shape[5], 0x5c]));
    let [cx, cy] = CAMP_OFFSET;
    let mut cover = Vec::new();
    for [dx, dy, rise] in CAMP_COVER {
        cover.push(shore_bed(&mut rng, ground, anchor(cx + dx, cy + dy)?, 2.2, rise, warm)?);
    }

    // Ledges stand where the ridge's flat top breaks into cliff: round
    // its north, west and east flanks. The south flank faces the camp.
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
        let (sin, cos) = angle.to_radians().sin_cos();
        // The rib is sheared: x leans back by 0.37 units per unit of y.
        let (a, b) = (0.8 * cos, 0.8 * sin);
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
    if cover.len() > site::MAX_HULLS || stone.len() > site::MAX_HULLS {
        return Err("island extras overflow a batch".into());
    }
    Ok([cover, stone])
}
