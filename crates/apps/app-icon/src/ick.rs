//! Studio's app icon and the procedural fallback
//! (docs/apps/studio/native-menu.md, "ick's mark").
//!
//! About, the unbundled Dock tile and the macOS packager share [`icon`].
//! Personal and checkout logos override the embedded Cortana portrait.
//! [`render`] draws the fallback if the embedded PNG cannot be decoded.
//!
//! ```text
//!   +--------------------------+
//!   |   .--------.             |   a holographic head in the accent
//!   |  /  ^   --  \  ,||,      |   violet, scanlined, leaning back from
//!   | |  (o_ )(o_) | |  |      |   a palm raised at it: one brow up,
//!   | |   ~~~~~~   | '--'      |   half-lidded eyes sliding right,
//!   |  '----------'            |   a wavy grimace. "ew, the ick"
//!   |         i c k            |   the wordmark, a light accent tint
//!   +--------------------------+
//! ```
//!
//! An original character, no one's likeness. The face sits on Studio's
//! dark plate in the accent violet `#9B8AFF` with plasma-cyan `#2DD4E8`
//! highlights (the ick visual system's accent and highlight). Above 32 px
//! the head, its hand and the wordmark share the plate; at 32 px and
//! below the head alone fills it, without the hand, the scanlines or the
//! word, and at 16 px without the brows, so the eyes and mouth still read.
//!
//! The shapes sit on a 1024 grid: Apple's icon plate (824 square, corner
//! radius 185, centred) and the drawing inside it. Each pixel takes the
//! signed distance to each shape, so edges are antialiased at every size;
//! a stroke keeps a minimum width in pixels so it survives small sizes.

use std::f32::consts::PI;
use std::sync::OnceLock;

use crate::Rgba;

/// ick's 1024 px master, also available after the build checkout is gone.
const BUNDLED_LOGO: &[u8] = include_bytes!("../assets/ick.png");

/// Personal artwork shared by ick and the app packager across checkouts.
pub fn artwork_dir() -> Option<std::path::PathBuf> {
    Some(host_dirs::config()?.join("ick"))
}

/// The checkout's logo, when the checkout ick was built from has one: any
/// PNG, centre-cropped to a square and scaled to each size.
pub const LOGO_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../studio/assets/about/logo.png");

type V = [f32; 2];
type Rgb = [f32; 3];

/// The plate's fill, top to bottom.
const PLATE_TOP: Rgb = [29.0, 35.0, 45.0];
const PLATE_FOOT: Rgb = [12.0, 15.0, 20.0];
/// The ick visual system's accent violet and plasma-cyan highlight.
const VIOLET: Rgb = [155.0, 138.0, 255.0];
const CYAN: Rgb = [45.0, 212.0, 232.0];
/// The eyes' whites.
const WHITE: Rgb = [236.0, 246.0, 255.0];
/// The wordmark: a light tint of the accent.
const TINT: Rgb = [206.0, 199.0, 255.0];

/// The face's own grid: the head's centre, half size, corner radius and
/// lean (back, away from the hand).
const HEAD_C: V = [470.0, 500.0];
const HEAD_HALF: V = [245.0, 285.0];
const HEAD_R: f32 = 170.0;
const HEAD_TILT: f32 = -10.0 * PI / 180.0;
/// The scanlines' period on the face's grid; they fade out below 3 px.
const SCANLINE: f32 = 36.0;
/// The eyes: centre and lid height offset, left then right.
const EYES: [(V, f32); 2] = [([385.0, 480.0], 2.0), ([560.0, 470.0], -6.0)];
/// The hand: palm centre, its turn, and the fingers' (x offset, length).
const HAND_C: V = [770.0, 690.0];
const HAND_TURN: f32 = 12.0 * PI / 180.0;
const FINGERS: [(f32, f32); 4] = [(-54.0, 92.0), (-18.0, 116.0), (18.0, 112.0), (54.0, 90.0)];

/// Where the face goes on the plate: `(scale, face point, plate point)`,
/// the face scaled about its point onto the plate's.
const FACE_WITH_WORD: (f32, V, V) = (0.72, [555.0, 492.0], [512.0, 390.0]);
const FACE_ALONE: (f32, V, V) = (1.3, [472.0, 512.0], [512.0, 516.0]);

/// The wordmark "ick" on the plate's grid: stroke half width, x-height,
/// baseline, and each letter's x.
const WORD_HALF: f32 = 26.0;
const X_HEIGHT: f32 = 128.0;
const BASELINE: f32 = 858.0;
const WORD_X: [f32; 3] = [348.0, 472.0, 596.0];

/// The selected icon at `size` px square, straight RGBA8, row by row.
pub fn icon(size: u32) -> Vec<u8> {
    match logo() {
        Some(logo) => scale_square(logo, size),
        None => render(size),
    }
}

/// [`icon`] as a PNG.
pub fn png(size: u32) -> Result<Vec<u8>, String> {
    crate::encode(&Rgba { width: size, height: size, pixels: icon(size) })
}

/// Resolve the overrides and bundled portrait once per process.
fn logo() -> Option<&'static Rgba> {
    static LOGO: OnceLock<Option<Rgba>> = OnceLock::new();
    LOGO.get_or_init(|| {
        let personal = artwork_dir().map(|dir| dir.join("logo.png"));
        load_logo(personal.as_deref(), std::path::Path::new(LOGO_PATH))
    }).as_ref()
}

fn load_logo(personal: Option<&std::path::Path>, checkout: &std::path::Path) -> Option<Rgba> {
    personal
        .into_iter()
        .chain([checkout])
        .find_map(|path| crate::decode(&std::fs::read(path).ok()?).ok())
        .or_else(|| crate::decode(BUNDLED_LOGO).ok())
}

/// `src` centre-cropped to a square and scaled to `size`: each output
/// pixel the alpha-weighted mean of the source pixels under it.
fn scale_square(src: &Rgba, size: u32) -> Vec<u8> {
    let side = src.width.min(src.height) as f32;
    let (x0, y0) = ((src.width as f32 - side) * 0.5, (src.height as f32 - side) * 0.5);
    let step = side / size as f32;
    let mut out = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let span = |o: f32, i: u32, max: u32| {
                let a = (o + i as f32 * step).floor() as u32;
                let b = ((o + (i + 1) as f32 * step).ceil() as u32).max(a + 1).min(max);
                (a.min(max - 1), b)
            };
            let (sx, ex) = span(x0, x, src.width);
            let (sy, ey) = span(y0, y, src.height);
            let mut acc = [0.0f32; 4];
            for v in sy..ey {
                for u in sx..ex {
                    let p = &src.pixels[((v * src.width + u) * 4) as usize..][..4];
                    let a = p[3] as f32;
                    for i in 0..3 {
                        acc[i] += p[i] as f32 * a;
                    }
                    acc[3] += a;
                }
            }
            let n = ((ex - sx) * (ey - sy)) as f32;
            let o = ((y * size + x) * 4) as usize;
            if acc[3] > 0.0 {
                for i in 0..3 {
                    out[o + i] = (acc[i] / acc[3]).round() as u8;
                }
            }
            out[o + 3] = (acc[3] / n).round() as u8;
        }
    }
    out
}

/// The drawn mark at `size` px square, straight RGBA8, row by row.
pub fn render(size: u32) -> Vec<u8> {
    let s = size as f32 / 1024.0;
    let with_word = size > 32;
    let (k, from, to) = if with_word { FACE_WITH_WORD } else { FACE_ALONE };
    let shapes = Shapes::new();
    let mut px = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let p = [(x as f32 + 0.5) / s, (y as f32 + 0.5) / s];
            let alpha = (0.5 - rrect(p, [512.0, 512.0], [412.0, 412.0], 185.0) * s).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                continue;
            }
            let t = p[1] / 1024.0;
            let mut c: Rgb = std::array::from_fn(|i| PLATE_TOP[i] + (PLATE_FOOT[i] - PLATE_TOP[i]) * t);
            // The face's grid: pixels per face unit `fs`.
            let fp = [from[0] + (p[0] - to[0]) / k, from[1] + (p[1] - to[1]) / k];
            face(&mut c, &shapes, fp, s * k, size);
            if with_word {
                over(&mut c, TINT, (0.5 - word(p) * s).clamp(0.0, 1.0));
            }
            let o = ((y * size + x) * 4) as usize;
            for i in 0..3 {
                px[o + i] = c[i].round() as u8;
            }
            px[o + 3] = (alpha * 255.0).round() as u8;
        }
    }
    px
}

/// The curves, as polylines on the face's grid.
struct Shapes {
    /// The grimace: two and a half waves, the right end lifted.
    mouth: Vec<V>,
    /// The raised brow, an arch over the left eye.
    brow: Vec<V>,
}

impl Shapes {
    fn new() -> Self {
        let mouth = (0..=40)
            .map(|i| {
                let t = i as f32 / 40.0;
                [360.0 + 250.0 * t, 640.0 - 22.0 * t + 20.0 * (t * PI * 5.0).sin()]
            })
            .collect();
        let brow = (0..=16)
            .map(|i| {
                let a = PI * 1.12 + i as f32 / 16.0 * PI * 0.62;
                [385.0 + 80.0 * a.cos(), 410.0 + 70.0 * a.sin()]
            })
            .collect();
        Self { mouth, brow }
    }
}

/// The face at face-grid point `fp`, `fs` pixels per unit, over `c`.
fn face(c: &mut Rgb, shapes: &Shapes, fp: V, fs: f32, size: u32) {
    let cover = |d: f32| (0.5 - d * fs).clamp(0.0, 1.0);
    // Half a stroke, kept at least `px` pixels wide.
    let min_w = |half: f32, px: f32| half.max(px * 0.5 / fs);
    let full = size > 32;

    let q = rotate(fp, HEAD_C, -HEAD_TILT);
    let head = rrect(q, HEAD_C, HEAD_HALF, HEAD_R);
    if head > 0.0 {
        over(c, VIOLET, 0.20 * (-head / 40.0).exp());
    }
    let line = if SCANLINE * fs >= 3.0 { 0.5 + 0.5 * (q[1] / SCANLINE * 2.0 * PI).cos() } else { 0.0 };
    over(c, VIOLET, cover(head) * (0.30 + 0.16 * line));
    // The outline, cyan where the light catches the upper left.
    let (dx, dy) = (q[0] - HEAD_C[0], q[1] - HEAD_C[1]);
    let rim = (((-dx - dy) / dx.hypot(dy).max(1e-3) - 0.6) * 3.0).clamp(0.0, 1.0);
    let edge: Rgb = std::array::from_fn(|i| VIOLET[i] + (CYAN[i] - VIOLET[i]) * rim);
    over(c, edge, cover(head.abs() - min_w(10.0, 1.2)));

    // The eyes: half-lidded, sliding right. Rounder and lidless small.
    let (ea, eb) = if full { (64.0, 46.0) } else { (70.0, 74.0) };
    for (e, lid) in EYES {
        let lens = ellipse(q, e, ea, eb).max(e[1] + lid - q[1]);
        over(c, WHITE, cover(lens));
        let pupil = len([q[0] - (e[0] + ea * 0.5), q[1] - (e[1] + eb * 0.5)]) - eb * 0.48;
        over(c, PLATE_FOOT, cover(pupil.max(lens)));
        if full {
            let line = segment(q, [e[0] - ea - 6.0, e[1] + lid], [e[0] + ea + 6.0, e[1] + lid - 6.0]);
            over(c, WHITE, cover(line - min_w(14.0, 1.5)));
        }
    }
    // The brows: the left arched high, the right flat and low.
    if size > 16 {
        over(c, CYAN, cover(polyline(q, &shapes.brow) - min_w(14.0, 1.6)));
        over(c, CYAN, cover(segment(q, [500.0, 405.0], [625.0, 420.0]) - min_w(14.0, 1.6)));
    }
    over(c, CYAN, cover(polyline(q, &shapes.mouth) - min_w(15.0, 1.8)));

    // The hand, palm out, in front of the head; on a dark backing so it
    // reads over the head.
    if full {
        let hq = rotate(fp, HAND_C, HAND_TURN);
        let palm = rrect(hq, HAND_C, [78.0, 82.0], 46.0);
        let fingers = FINGERS
            .iter()
            .map(|&(x, l)| segment(hq, [HAND_C[0] + x, HAND_C[1] - 40.0], [HAND_C[0] + x * 1.15, HAND_C[1] - 82.0 - l]) - 21.0)
            .fold(f32::MAX, f32::min);
        let thumb = segment(hq, [HAND_C[0] - 60.0, HAND_C[1] + 20.0], [HAND_C[0] - 128.0, HAND_C[1] - 40.0]) - 22.0;
        let hand = palm.min(fingers).min(thumb);
        over(c, PLATE_FOOT, cover(hand - min_w(12.0, 1.2)) * 0.85);
        over(c, VIOLET, cover(hand) * (0.34 + 0.16 * line));
        over(c, CYAN, cover(hand.abs() - min_w(9.0, 1.2)));
    }
}

/// Distance to the wordmark "ick", bold and round-capped, on the plate's
/// grid.
fn word(p: V) -> f32 {
    let [ix, cx, kx] = WORD_X;
    let (h, x) = (WORD_HALF, X_HEIGHT);
    let stem_i = segment(p, [ix, BASELINE - x + h], [ix, BASELINE - h]);
    let dot = len([p[0] - ix, p[1] - (BASELINE - x - 50.0)]) - h * 0.1;
    let c = arc(p, [cx, BASELINE - x * 0.5], x * 0.5 - h, 0.25 * PI, 1.75 * PI);
    let stem_k = segment(p, [kx, BASELINE - x - 62.0], [kx, BASELINE - h]);
    let arm = segment(p, [kx + 6.0, BASELINE - x * 0.36], [kx + 78.0, BASELINE - x + h]);
    let leg = segment(p, [kx + 30.0, BASELINE - x * 0.5], [kx + 84.0, BASELINE - h]);
    stem_i.min(dot).min(c).min(stem_k).min(arm).min(leg) - h
}

fn over(c: &mut Rgb, ink: Rgb, a: f32) {
    let a = a.clamp(0.0, 1.0);
    for i in 0..3 {
        c[i] += (ink[i] - c[i]) * a;
    }
}

fn len(v: V) -> f32 {
    v[0].hypot(v[1])
}

/// `p` turned by `a` about `c`.
fn rotate(p: V, c: V, a: f32) -> V {
    let (s, co) = a.sin_cos();
    let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
    [c[0] + dx * co - dy * s, c[1] + dx * s + dy * co]
}

/// Distance to a rounded rectangle, negative inside.
fn rrect(p: V, c: V, half: V, r: f32) -> f32 {
    let q = [(p[0] - c[0]).abs() - half[0] + r, (p[1] - c[1]).abs() - half[1] + r];
    len([q[0].max(0.0), q[1].max(0.0)]) + q[0].max(q[1]).min(0.0) - r
}

/// Distance to an ellipse's edge, roughly, negative inside.
fn ellipse(p: V, c: V, a: f32, b: f32) -> f32 {
    (len([(p[0] - c[0]) / a, (p[1] - c[1]) / b]) - 1.0) * a.min(b)
}

/// Distance to the segment `a`-`b`.
fn segment(p: V, a: V, b: V) -> f32 {
    let (ab, ap) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let t = ((ap[0] * ab[0] + ap[1] * ab[1]) / (ab[0] * ab[0] + ab[1] * ab[1])).clamp(0.0, 1.0);
    len([ap[0] - ab[0] * t, ap[1] - ab[1] * t])
}

fn polyline(p: V, points: &[V]) -> f32 {
    points.windows(2).map(|w| segment(p, w[0], w[1])).fold(f32::MAX, f32::min)
}

/// Distance to an arc of radius `r` about `c` from angle `a0` to `a1`
/// (screen axes, y down), its ends round.
fn arc(p: V, c: V, r: f32, a0: f32, a1: f32) -> f32 {
    let d = [p[0] - c[0], p[1] - c[1]];
    let (mid, half) = ((a0 + a1) * 0.5, (a1 - a0) * 0.5);
    let off = (d[1].atan2(d[0]) - mid + PI).rem_euclid(2.0 * PI) - PI;
    if off.abs() <= half {
        return (len(d) - r).abs();
    }
    let end = |a: f32| len([d[0] - r * a.cos(), d[1] - r * a.sin()]);
    end(a0).min(end(a1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn personal_artwork_wins_and_an_invalid_file_falls_through() {
        let valid = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/AppIcon-512.png");
        let invalid = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ick.rs");
        let bundled = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/ick.png");
        let logo = crate::decode(crate::DOCK_PNG).unwrap();
        assert_eq!(load_logo(Some(&valid), &bundled).as_ref(), Some(&logo));
        assert_eq!(load_logo(Some(&invalid), &valid).as_ref(), Some(&logo));
    }

    #[test]
    fn a_clean_install_uses_the_bundled_portrait() {
        let missing = std::path::Path::new("");
        let logo = load_logo(None, missing).expect("bundled ick portrait");
        assert_eq!((logo.width, logo.height), (1024, 1024));
        assert_eq!(logo.pixels[3], 0);
        assert_eq!(at(&logo.pixels, 1024, [512.0, 512.0])[3], 255);
    }

    /// The pixel at grid point `at` of a `size` render.
    fn at(px: &[u8], size: u32, at: V) -> [u8; 4] {
        let (x, y) = ((at[0] / 1024.0 * size as f32) as u32, (at[1] / 1024.0 * size as f32) as u32);
        px[((y * size + x) * 4) as usize..][..4].try_into().unwrap()
    }

    /// Where a face-grid point lands on the plate.
    fn placed((k, from, to): (f32, V, V), p: V) -> V {
        [to[0] + (p[0] - from[0]) * k, to[1] + (p[1] - from[1]) * k]
    }

    #[test]
    fn the_mark_is_a_face_on_a_plate_with_the_word_above_32_px() {
        for size in [16, 32, 64, 256, 1024] {
            let px = render(size);
            assert_eq!(px.len(), (size * size * 4) as usize);
            assert_eq!(at(&px, size, [0.0, 0.0])[3], 0, "corner outside the plate at {size}");
            assert_eq!(at(&px, size, [512.0, 140.0])[3], 255, "plate at {size}");
            let layout = if size > 32 { FACE_WITH_WORD } else { FACE_ALONE };
            // The head's middle, between the eyes and mouth, is violet-tinted.
            let cheek = at(&px, size, placed(layout, [470.0, 560.0]));
            assert!(cheek[2] > cheek[1] + 20, "violet head at {size}: {cheek:?}");
            // From 32 px up an eye's white shows below its lid.
            let (e, _) = EYES[0];
            let white = at(&px, size, placed(layout, rotate([e[0] - 20.0, e[1] + 28.0], HEAD_C, HEAD_TILT)));
            assert!(size < 32 || white[0] > 150, "eye at {size}: {white:?}");
        }
        // Above 32 px the word sits under the face: the i's stem.
        let px = render(256);
        let stem = at(&px, 256, [WORD_X[0], BASELINE - X_HEIGHT * 0.5]);
        assert!(stem[0] > 180 && stem[2] > 230, "wordmark: {stem:?}");
        // At 32 px it does not.
        let px = render(32);
        let there = at(&px, 32, [WORD_X[0], BASELINE - X_HEIGHT * 0.5]);
        assert!(there[0] < 120, "no word at 32: {there:?}");
    }

    #[test]
    fn a_logo_is_cropped_square_and_scaled() {
        // 4 x 2, left half red, right half blue: the square is the middle.
        let mut pixels = Vec::new();
        for _ in 0..2 {
            for x in 0..4 {
                pixels.extend_from_slice(if x < 2 { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
            }
        }
        let src = Rgba { width: 4, height: 2, pixels };
        let out = scale_square(&src, 2);
        assert_eq!(&out[0..4], &[255, 0, 0, 255]);
        assert_eq!(&out[4..8], &[0, 0, 255, 255]);
        // Scaled up, each source pixel covers several.
        let up = scale_square(&src, 8);
        assert_eq!(up.len(), 8 * 8 * 4);
        assert_eq!(&up[0..4], &[255, 0, 0, 255]);
        assert!(png(32).unwrap().starts_with(b"\x89PNG"));
    }
}
