//! A patrol walks across the mouth of the climb. Its only portal crosses
//! the centre of the landing. The water and the climb have no AI links.
use super::{JOINS, Quad, pair};
use tags::pathfinding::PathfindingData;

pub const BEACH_OFFSETS: [i32; 2] = [56, -56];
pub const BEACHES: usize = 4 * BEACH_OFFSETS.len();

/// Ordinal in the appended banks, relative to the first beach zone/order.
pub fn beach_index(index: u8, y: i32) -> Option<usize> {
    if !(1..=4).contains(&index) {
        return None;
    }
    let bank = BEACH_OFFSETS.iter().position(|&offset| offset == y)?;
    Some(usize::from(index - 1) * BEACH_OFFSETS.len() + bank)
}

#[derive(Clone, Copy, Debug)]
pub struct Beach {
    pub quads: [Quad; 2],
    pub surfaces: [u16; 2],
    pub sectors: [u16; 2],
    /// Two initial guards, then two alternate firing positions. Even
    /// positions use the west sector and odd positions use the east.
    pub posts: [[f32; 3]; 4],
}

fn centre(index: u8, y: i32) -> Result<(f32, f32), String> {
    beach_index(index, y).ok_or("unknown Incursion beach")?;
    Ok((
        224. + 256. * f32::from(index - 1) + 128.,
        y.signum() as f32 * 384.,
    ))
}

/// Both mirrored beaches have a flat, dry saddle. End the strip short
/// of the ramp curbs and the equipment pads on the two outside flanks.
pub fn beach_quads(index: u8, y: i32) -> Result<[Quad; 2], String> {
    let (x, y) = centre(index, y)?;
    let (a, b) = if y > 0. {
        (y - 5.5, y - 1.)
    } else {
        (y + 1., y + 5.5)
    };
    Ok([x - 5.5, x].map(|u| {
        [
            [u, a, 2.5],
            [u + 5.5, a, 2.5],
            [u + 5.5, b, 2.5],
            [u, b, 2.5],
        ]
    }))
}

/// Leave the vehicle's line open between both pairs. Keep the two
/// starting guards furthest from that line, looking down the approach.
pub fn beach_posts(index: u8, y: i32) -> Result<[[f32; 3]; 4], String> {
    let (x, y) = centre(index, y)?;
    Ok([[-4., -2.], [4., -2.], [-2.5, -4.5], [2.5, -4.5]]
        .map(|[dx, dy]| [x + dx, y + y.signum() * dy, 2.5]))
}

pub fn beach(pf: &PathfindingData, index: u8, y: i32) -> Result<Beach, String> {
    let ordinal = beach_index(index, y).ok_or("unknown Incursion beach")?;
    let strip = pair(pf, beach_quads(index, y)?, usize::from(JOINS) + ordinal)?;
    Ok(Beach {
        quads: strip.quads,
        surfaces: strip.surfaces,
        sectors: strip.sectors,
        posts: beach_posts(index, y)?,
    })
}

/// On a peninsula one more guard holds the island end of the causeway
/// from this post: the west alternate, nearer the spit, which runs in from
/// the west. It is free whichever posts the patrol's sentries take.
pub const CROSSING_POST: usize = 2;
