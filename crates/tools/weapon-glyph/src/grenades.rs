//! The grenades' glyphs, drawn in code: original shapes in the weapon
//! glyphs' style (a fill, a one-pixel outline, creases and a few bright
//! lines), not a copy of any picture. Each shape is a few ellipses and bars
//! in pixel space, sampled four by four per pixel.
use crate::{BRIGHT, FILL, Glyph, LEVELS, LINE};

const SAMPLES: usize = 4;

/// What a point of a shape is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ink {
    Empty,
    Body,
    Crease,
    Bright,
}

fn ellipse(x: f32, y: f32, cx: f32, cy: f32, rx: f32, ry: f32) -> f32 {
    let (dx, dy) = ((x - cx) / rx, (y - cy) / ry);
    (dx * dx + dy * dy).sqrt()
}

fn bar(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> bool {
    x >= x0 && x <= x1 && y >= y0 && y <= y1
}

/// The frag grenade: an oval body scored in a grid, a fuze neck, the
/// spoon's curve down its right side and the pin's ring.
fn frag(x: f32, y: f32) -> Ink {
    let body = ellipse(x, y, 10.0, 13.4, 9.9, 8.7);
    let ring = ellipse(x, y, 4.2, 3.4, 3.2, 3.2);
    let in_ring = (0.45..=1.0).contains(&ring);
    let neck = bar(x, y, 7.4, 3.6, 12.6, 7.0);
    if body > 1.0 && !neck && !in_ring {
        return Ink::Empty;
    }
    // The spoon: the body's rim, right side, from the neck down.
    let rim = body;
    if x > 12.5 && y < 19.0 && (0.80..=0.93).contains(&rim) {
        return Ink::Bright;
    }
    if bar(x, y, 7.4, 6.6, 12.6, 7.4) || (ring > 0.45 && ring < 0.62) {
        return Ink::Bright;
    }
    if body <= 1.0 {
        let scored = (y - 11.2).rem_euclid(3.4) < 0.75 && y > 8.5;
        let column = (x - 10.0).abs() < 0.45 && y > 7.5;
        if scored || column {
            return Ink::Crease;
        }
    }
    Ink::Body
}

/// The plasma grenade: a round shell with an equator band, two meridians
/// and a boss on top.
fn plasma(x: f32, y: f32) -> Ink {
    let shell = ellipse(x, y, 11.0, 11.4, 10.5, 10.5);
    let boss = bar(x, y, 8.6, 0.0, 13.4, 3.2);
    if shell > 1.0 && !boss {
        return Ink::Empty;
    }
    if shell <= 1.0 {
        if (y - 11.4).abs() < 0.55 {
            return Ink::Bright;
        }
        let m = ellipse(x, y, 11.0, 11.4, 5.4, 10.5);
        if (0.93..=1.07).contains(&m) {
            return Ink::Crease;
        }
        let inner = ellipse(x, y, 11.0, 11.4, 7.0, 7.0);
        if (0.9..=1.0).contains(&inner) {
            return Ink::Crease;
        }
    }
    Ink::Body
}

/// The spike grenade (Halo 3): a short capsule body with three spikes out of
/// each end's shoulders, the middle band scored.
fn spike(x: f32, y: f32) -> Ink {
    let body = ellipse(x, y, 11.0, 13.4, 6.2, 8.5);
    // Spikes: thin triangles pointing out left, right and up.
    let tri = |tip: (f32, f32), base: (f32, f32), half: f32| {
        let (dx, dy) = (tip.0 - base.0, tip.1 - base.1);
        let len = (dx * dx + dy * dy).sqrt();
        let (px, py) = ((x - base.0), (y - base.1));
        let along = (px * dx + py * dy) / len;
        let across = (px * -dy + py * dx).abs() / len;
        (0.0..=len).contains(&along) && across <= half * (1.0 - along / len)
    };
    // The tips reach the glyph's edges: ink on every side.
    let spiked = tri((0.0, 13.4), (6.0, 13.4), 3.0)
        || tri((22.0, 13.4), (16.0, 13.4), 3.0)
        || tri((11.0, 0.0), (11.0, 5.4), 3.0)
        || tri((3.0, 3.0), (7.0, 6.5), 1.8)
        || tri((19.0, 3.0), (15.0, 6.5), 1.8);
    if body > 1.0 && !spiked {
        return Ink::Empty;
    }
    if spiked && body > 1.0 {
        return Ink::Crease;
    }
    if (y - 13.4).abs() < 0.55 {
        return Ink::Bright;
    }
    if (0.7..=0.85).contains(&body) {
        return Ink::Crease;
    }
    Ink::Body
}

/// The firebomb grenade (Halo 3): a round flask with a neck and a bright
/// flame on its wick.
fn fire(x: f32, y: f32) -> Ink {
    // The flask spans the glyph's width and reaches its bottom edge: ink on
    // every side, as retail's glyphs are flush to their box.
    let flask = ellipse(x, y, 11.0, 14.0, 11.0, 8.0);
    let neck = bar(x, y, 8.8, 6.0, 13.2, 9.6);
    let flame = ellipse(x, y, 11.0, 3.2, 2.6, 3.0);
    if flame <= 1.0 {
        return Ink::Bright;
    }
    if flask > 1.0 && !neck {
        return Ink::Empty;
    }
    if bar(x, y, 8.8, 6.0, 13.2, 6.8) || (flask <= 1.0 && (0.78..=0.9).contains(&flask)) {
        return Ink::Crease;
    }
    Ink::Body
}

fn draw(width: usize, height: usize, ink: impl Fn(f32, f32) -> Ink) -> Glyph {
    let at = |sx: usize, sy: usize| {
        let s = SAMPLES as f32;
        ink((sx as f32 + 0.5) / s, (sy as f32 + 0.5) / s)
    };
    let (gw, gh) = (width * SAMPLES, height * SAMPLES);
    let grid: Vec<Ink> = (0..gw * gh).map(|i| at(i % gw, i / gw)).collect();
    // A body sample is on the outline when one a pixel away is empty.
    let edge = |sx: usize, sy: usize| {
        let r = SAMPLES as i64;
        [(-r, 0), (r, 0), (0, -r), (0, r)].iter().any(|&(dx, dy)| {
            let (x, y) = (sx as i64 + dx, sy as i64 + dy);
            x < 0 || y < 0 || x >= gw as i64 || y >= gh as i64 || grid[y as usize * gw + x as usize] == Ink::Empty
        })
    };
    let n = (SAMPLES * SAMPLES) as f32;
    let mut alpha = vec![0u8; width * height];
    for py in 0..height {
        for px in 0..width {
            let (mut fill, mut out, mut crease, mut bright) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for y in 0..SAMPLES {
                for x in 0..SAMPLES {
                    let (sx, sy) = (px * SAMPLES + x, py * SAMPLES + y);
                    match grid[sy * gw + sx] {
                        Ink::Empty => continue,
                        Ink::Body => {}
                        Ink::Crease => crease += 1.0,
                        Ink::Bright => bright += 1.0,
                    }
                    fill += 1.0;
                    if edge(sx, sy) {
                        out += 1.0;
                    }
                }
            }
            let boost = |c: f32| (c / n * 1.6).min(1.0);
            let a = (f32::from(FILL) * fill / n)
                .max(f32::from(LINE) * boost(out))
                .max(f32::from(LINE) * boost(crease))
                .max(f32::from(BRIGHT) * boost(bright));
            alpha[py * width + px] = *LEVELS
                .iter()
                .min_by_key(|&&l| ((f32::from(l) - a).abs() * 100.0) as i32)
                .unwrap_or(&0);
        }
    }
    Glyph::new(width, height, alpha)
}

/// Which grenade to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grenade {
    /// Halo 1's and Halo 3's fragmentation grenade.
    Frag,
    /// The plasma grenade.
    Plasma,
    /// Halo 3's spike grenade.
    Spike,
    /// Halo 3's firebomb grenade.
    Fire,
}

impl Grenade {
    /// Every shape, in a fixed order.
    pub const ALL: [Grenade; 4] = [Self::Frag, Self::Plasma, Self::Spike, Self::Fire];

    /// The glyph, in retail's weapon glyph metrics.
    pub fn glyph(self) -> Glyph {
        match self {
            Self::Frag => draw(20, 22, frag),
            Self::Plasma => draw(22, 22, plasma),
            Self::Spike => draw(22, 22, spike),
            Self::Fire => draw(22, 22, fire),
        }
    }
}

/// The glyph of a grenade: `plasma` or the frag grenade.
pub fn grenade(plasma_grenade: bool) -> Glyph {
    if plasma_grenade { Grenade::Plasma } else { Grenade::Frag }.glyph()
}
