//! ick's mark: Studio's app icon, drawn from shapes at any size
//! (docs/apps/studio/native-menu.md, "About").
//!
//! ```text
//!      .-~~~-.    an accent ring, open at the upper right,
//!    /    o    \  around a white lowercase i (its dot and stem),
//!   |     |     | on Studio's dark plate
//!    \    |    /
//!      `-...-'
//! ```
//!
//! One source for every place ick shows its icon: the About window's
//! left column (a texture of [`render`]), the unbundled editor's Dock tile
//! ([`png`] through [`crate::set_dock_icon_png`]) and `ick.app`'s
//! `AppIcon.icns` (`crates/apps/cli/src/studio_app.rs`, the iconset sizes
//! from [`render`]). Nothing generated is committed.
//!
//! The shapes sit on a 1024 grid: Apple's icon plate (824 square, corner
//! radius 185, centred) and the mark inside it. Each pixel takes the
//! signed distance to each shape, so the edges are antialiased at 16 px as
//! at 1024.

/// The plate's half size and corner radius on the 1024 grid.
const PLATE_HALF: f32 = 412.0;
const PLATE_R: f32 = 185.0;
/// The plate's fill, top to bottom: Studio's dialog chrome
/// (crates/apps/studio/src/theme.rs `BG` at the foot).
const PLATE_TOP: [f32; 3] = [32.0, 37.0, 46.0];
const PLATE_FOOT: [f32; 3] = [18.0, 21.0, 26.0];
/// The ring: its centre line's radius, half its stroke, the gap's centre
/// angle (screen axes, y down: upper right) and half the gap.
const RING_R: f32 = 252.0;
const RING_HALF: f32 = 50.0;
const GAP_AT: f32 = -40.0 * std::f32::consts::PI / 180.0;
const GAP_HALF: f32 = 34.0 * std::f32::consts::PI / 180.0;
/// The i: the dot's centre and radius, the stem's two cap centres and
/// half its width.
const DOT: ([f32; 2], f32) = ([512.0, 380.0], 46.0);
const STEM: ([f32; 2], [f32; 2], f32) = ([512.0, 496.0], [512.0, 628.0], 44.0);
/// The ring's ink (theme.rs `ACCENT`) and the i's (theme.rs `TEXT`).
const ACCENT: [f32; 3] = [150.0, 188.0, 242.0];
const INK: [f32; 3] = [236.0, 236.0, 236.0];

/// The icon at `size` px square, straight RGBA8, row by row.
pub fn render(size: u32) -> Vec<u8> {
    let s = size as f32 / 1024.0;
    let cover = |d: f32| (0.5 - d * s).clamp(0.0, 1.0);
    let mut px = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let p = [(x as f32 + 0.5) / s, (y as f32 + 0.5) / s];
            let alpha = cover(plate(p));
            if alpha <= 0.0 {
                continue;
            }
            let t = p[1] / 1024.0;
            let mut c: [f32; 3] = std::array::from_fn(|i| PLATE_TOP[i] + (PLATE_FOOT[i] - PLATE_TOP[i]) * t);
            over(&mut c, ACCENT, cover(ring(p)));
            over(&mut c, INK, cover(glyph_i(p)));
            let o = ((y * size + x) * 4) as usize;
            for i in 0..3 {
                px[o + i] = c[i].round() as u8;
            }
            px[o + 3] = (alpha * 255.0).round() as u8;
        }
    }
    px
}

/// [`render`] as a PNG.
pub fn png(size: u32) -> Result<Vec<u8>, String> {
    crate::encode(&crate::Rgba { width: size, height: size, pixels: render(size) })
}

fn over(c: &mut [f32; 3], ink: [f32; 3], a: f32) {
    for i in 0..3 {
        c[i] += (ink[i] - c[i]) * a;
    }
}

fn len(v: [f32; 2]) -> f32 {
    v[0].hypot(v[1])
}

/// Distance to the rounded-square plate, negative inside.
fn plate(p: [f32; 2]) -> f32 {
    let q = [(p[0] - 512.0).abs() - PLATE_HALF + PLATE_R, (p[1] - 512.0).abs() - PLATE_HALF + PLATE_R];
    len([q[0].max(0.0), q[1].max(0.0)]) + q[0].max(q[1]).min(0.0) - PLATE_R
}

/// Distance to the open ring with round caps, negative inside the stroke.
fn ring(p: [f32; 2]) -> f32 {
    let d = [p[0] - 512.0, p[1] - 512.0];
    let mut off = d[1].atan2(d[0]) - GAP_AT;
    // Into -pi..pi about the gap's centre.
    off = (off + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    if off.abs() >= GAP_HALF {
        return (len(d) - RING_R).abs() - RING_HALF;
    }
    // In the gap's wedge: the nearer cap.
    let cap = |a: f32| len([d[0] - RING_R * a.cos(), d[1] - RING_R * a.sin()]);
    cap(GAP_AT - GAP_HALF).min(cap(GAP_AT + GAP_HALF)) - RING_HALF
}

/// Distance to the i: its dot and its stem, a capsule.
fn glyph_i(p: [f32; 2]) -> f32 {
    let dot = len([p[0] - DOT.0[0], p[1] - DOT.0[1]]) - DOT.1;
    let (a, b, half) = STEM;
    let (ab, ap) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let t = ((ap[0] * ab[0] + ap[1] * ab[1]) / (ab[0] * ab[0] + ab[1] * ab[1])).clamp(0.0, 1.0);
    let stem = len([ap[0] - ab[0] * t, ap[1] - ab[1] * t]) - half;
    dot.min(stem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_is_a_plate_with_a_ring_and_an_i() {
        for size in [16, 64, 256, 1024] {
            let px = render(size);
            assert_eq!(px.len(), (size * size * 4) as usize);
            let at = |x: f32, y: f32| {
                let (x, y) = ((x / 1024.0 * size as f32) as u32, (y / 1024.0 * size as f32) as u32);
                &px[((y * size + x) * 4) as usize..][..4]
            };
            assert_eq!(at(0.0, 0.0)[3], 0, "corner outside the plate at {size}");
            assert_eq!(at(512.0, 200.0)[3], 255, "plate at {size}");
            // The ring's left side is the accent, the i's stem near white.
            assert!(at(512.0 - RING_R, 512.0)[2] > 150, "ring at {size}");
            assert!(at(512.0, 560.0)[0] > 150, "stem at {size}");
        }
        // The gap at the upper right shows the plate through it.
        let px = render(1024);
        let (x, y) = ((512.0 + RING_R * GAP_AT.cos()) as usize, (512.0 + RING_R * GAP_AT.sin()) as usize);
        assert!(px[(y * 1024 + x) * 4 + 2] < 80, "the ring is open at the upper right");
        assert!(png(32).unwrap().starts_with(b"\x89PNG"));
    }
}
