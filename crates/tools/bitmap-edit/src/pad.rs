//! Growing what is known of a picture into what is not: the gutter round a
//! model's islands, and the colour under clear pixels.
//!
//! The game reads a texture between its pixels and from its smaller mips, so
//! a pixel no face lies on, or one that is clear, still colours the ones
//! beside it. Both are given what is nearest.

use crate::canvas::check_size;
use crate::error::Error;

/// A pixel nothing known is near.
pub(crate) const NONE: u32 = u32::MAX;

/// Most rings of pixels a gutter or [`spread_colour`] takes.
pub const MAX_PAD: u32 = 64;

/// For each pixel the known one it stands for: a known pixel itself, one
/// within `rounds` rings of them the nearest, and any other [`NONE`]. With
/// `wrap` the picture's edges meet, as a tiled texture's do.
///
/// It goes ring by ring, so a pixel is given the nearest of what its
/// neighbours were given; of two as near, the lower.
pub(crate) fn homes(w: u32, h: u32, known: &[bool], rounds: u32, wrap: bool) -> Vec<u32> {
    let (wide, high) = (i64::from(w), i64::from(h));
    let mut home: Vec<u32> = known
        .iter()
        .enumerate()
        .map(|(i, k)| if *k { i as u32 } else { NONE })
        .collect();
    let beside = |i: u32, dx: i64, dy: i64| {
        let (x, y) = (i64::from(i % w) + dx, i64::from(i / w) + dy);
        let (x, y) = if wrap {
            (x.rem_euclid(wide), y.rem_euclid(high))
        } else {
            (x, y)
        };
        let inside = (0..wide).contains(&x) && (0..high).contains(&y);
        inside.then_some((y * wide + x) as u32)
    };
    let mut ring: Vec<u32> = (0..w * h).filter(|i| home[*i as usize] != NONE).collect();
    for _ in 0..rounds {
        // (pixel, how far its home would be, the home)
        let mut found: Vec<(u32, i64, u32)> = Vec::new();
        for i in &ring {
            let from = home[*i as usize];
            for (dx, dy) in AROUND {
                if let Some(j) = beside(*i, dx, dy)
                    && home[j as usize] == NONE
                {
                    let (ax, ay) = apart(w, h, j, from, wrap);
                    found.push((j, ax * ax + ay * ay, from));
                }
            }
        }
        if found.is_empty() {
            break;
        }
        found.sort_unstable();
        found.dedup_by_key(|f| f.0);
        ring = found.iter().map(|f| f.0).collect();
        for (j, _, from) in found {
            home[j as usize] = from;
        }
    }
    home
}

const AROUND: [(i64, i64); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

/// The way from the pixel `a` to the pixel `b`, the short way round when
/// the edges meet.
pub(crate) fn apart(w: u32, h: u32, a: u32, b: u32, wrap: bool) -> (i64, i64) {
    let short = |d: i64, n: i64| {
        if !wrap {
            return d;
        }
        let d = d.rem_euclid(n);
        if d > n / 2 { d - n } else { d }
    };
    (
        short(i64::from(b % w) - i64::from(a % w), i64::from(w)),
        short(i64::from(b / w) - i64::from(a / w), i64::from(h)),
    )
}

/// Gives the clear pixels of `rgba` within `rounds` rings of ones that show
/// the colour of the nearest, and leaves their alpha at 0. For a picture
/// whose alpha is what shows of it, before it is made smaller or stored: a
/// clear pixel's black no longer darkens the edge beside it.
pub fn spread_colour(w: u32, h: u32, rgba: &mut [u8], rounds: u32) -> Result<(), Error> {
    check_size(w, h)?;
    if rgba.len() != w as usize * h as usize * 4 {
        return Err(Error::Rect(format!(
            "{w}x{h} needs {} bytes, got {}",
            w as usize * h as usize * 4,
            rgba.len()
        )));
    }
    if rounds > MAX_PAD {
        return Err(Error::Params(format!(
            "{rounds} rings is more than {MAX_PAD}"
        )));
    }
    let known: Vec<bool> = rgba.chunks_exact(4).map(|p| p[3] > 0).collect();
    let home = homes(w, h, &known, rounds, false);
    for (i, from) in home.into_iter().enumerate() {
        if known[i] || from == NONE {
            continue;
        }
        let o = from as usize * 4;
        let c = [rgba[o], rgba[o + 1], rgba[o + 2]];
        rgba[i * 4..i * 4 + 3].copy_from_slice(&c);
    }
    Ok(())
}

#[cfg(test)]
#[path = "pad_tests.rs"]
mod tests;
