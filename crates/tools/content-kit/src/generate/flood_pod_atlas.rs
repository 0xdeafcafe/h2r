//! Paints the Flood pod's texture atlas (content/flood-pod/README.md).
//!
//! ```text
//! cargo run -p content-kit --bin content-gen -- flood-pod-atlas            # writes content/flood-pod/flood_pod.png
//! cargo run -p content-kit --bin content-gen -- flood-pod-atlas --check    # exits 1 if the PNG's pixels differ
//! ```
//!
//! No input files, fixed seeds: the same pixels every run. The atlas is
//! 512x256 RGBA, opaque. Its regions, in pixels (x0, y0, x1, y1), are the
//! table `content/flood-pod/kit.yaml` (`regions`) holds, which the model's
//! parts name:
//!
//! ```text
//! flesh      0    0  256  128   the root bulb, u around it
//! petal      256  0  512  128   a petal's plate, u from hinge to tip
//! sac        0  128  128  256   the sac under the petals, the pustules
//! bone       128 128  256  256   the tip, the petals' spines
//! rib        256 128  384  256   the collar, the ribs down the root
//! tendril    384 128  512  256   the tendrils, u from root to end
//! ```
//!
//! A lathe maps u (left to right) around its axis and v (top to bottom)
//! along its profile; a sweep maps u along its path and v around its section;
//! a box maps the whole region onto each face.
//!
//! Both runs print the pixels' hash (FNV-1a, 64 bits, over the RGBA bytes row
//! by row), which `content-kit`'s tests hold (`ATLAS_PIXELS`). `--check`
//! compares pixels, not file bytes: deflaters differ in what they write.

use std::f64::consts::{PI, TAU};

use anyhow::Result;

use super::paint::{Canvas, Region, Rgb, Rng, fbm, mix, repo_root, scale, sq, vnoise};
use super::png;

const W: i64 = 512;
const H: i64 = 256;
const REGIONS: &[Region] = &[
    ("flesh", [0, 0, 256, 128]),
    ("petal", [256, 0, 512, 128]),
    ("sac", [0, 128, 128, 256]),
    ("bone", [128, 128, 256, 256]),
    ("rib", [256, 128, 384, 256]),
    ("tendril", [384, 128, 512, 256]),
];

/// How far round a petal's section its outer face goes (v, 0 to 1): the rest
/// is the inner face. From the section's edge lengths in flood_pod.yaml.
const PETAL_OUTER: f64 = 0.513;

// The Flood's colours, ours: sallow flesh, bruised folds, raw meat, old
// bone, and the sick yellow-green of what grows inside.
const FLESH: Rgb = [156.0, 132.0, 92.0];
const FLESH_PALE: Rgb = [196.0, 176.0, 128.0];
const BRUISE: Rgb = [86.0, 52.0, 58.0];
const MEAT: Rgb = [150.0, 58.0, 52.0];
const MEAT_DARK: Rgb = [84.0, 28.0, 30.0];
const HIDE: Rgb = [74.0, 66.0, 44.0];
const HIDE_DARK: Rgb = [38.0, 34.0, 26.0];
const BONE: Rgb = [214.0, 200.0, 160.0];
const BONE_DARK: Rgb = [120.0, 102.0, 70.0];
const GLOW: Rgb = [214.0, 222.0, 96.0];
const GLOW_DEEP: Rgb = [96.0, 124.0, 40.0];
const GRISTLE: Rgb = [110.0, 60.0, 50.0];
const TENDRIL: Rgb = [104.0, 70.0, 78.0];
const TENDRIL_DARK: Rgb = [40.0, 26.0, 32.0];

/// A wandering line that forks: a vein. `band` keeps it between two rows
/// (y0, y1).
#[allow(clippy::too_many_arguments)]
fn vein(
    c: &mut Canvas,
    region: &str,
    rng: &mut Rng,
    start: (f64, f64),
    mut heading: f64,
    steps: i64,
    colour: Rgb,
    alpha: f64,
    width: f64,
    band: Option<(f64, f64)>,
) {
    let (mut x, mut y) = start;
    for i in 0..steps {
        heading += rng.range(-0.45, 0.45);
        x += heading.cos() * 1.6;
        y += heading.sin() * 1.6;
        if let Some((b0, b1)) = band
            && !(b0 <= y && y < b1)
        {
            heading = -heading;
            y = b0.max((b1 - 1.0).min(y));
        }
        let fade = 1.0 - i as f64 / steps as f64;
        let r = 0.6f64.max(width * (0.4 + 0.6 * fade));
        c.disc(region, x, y, r, colour, alpha * (0.5 + 0.5 * fade));
        if width > 1.2 && rng.next() < 0.035 {
            let turn = rng.range(0.5, 1.1) * if rng.next() < 0.5 { 1.0 } else { -1.0 };
            vein(
                c,
                region,
                rng,
                (x, y),
                heading + turn,
                ((steps - i) as f64 * 0.6) as i64,
                colour,
                alpha * 0.8,
                width * 0.6,
                band,
            );
        }
    }
}

fn paint(c: &mut Canvas) {
    // The root: swollen rings going down it (the lathe's profile runs top
    // to bottom in v), mottled, bruised in the folds, veined.
    let root = |x: i64, y: i64, _w: i64, h: i64| {
        let (xf, yf) = (x as f64, y as f64);
        let v = yf / h as f64;
        let swell = 0.5 + 0.5 * (v * TAU * 5.0 + 0.6 * fbm(xf, yf, 40.0, 11)).cos();
        let mut base = mix(FLESH, FLESH_PALE, fbm(xf, yf, 28.0, 12));
        base = mix(base, BRUISE, sq(1.0 - swell) * 0.75);
        base = mix(base, MEAT, (fbm(xf, yf, 18.0, 15) - 0.55).max(0.0) * 1.6);
        // Darker toward the tip, where it has been through the air.
        base = mix(base, HIDE_DARK, (v - 0.7).max(0.0) * 1.4);
        scale(base, 0.86 + 0.28 * vnoise(xf, yf, 3.0, 16))
    };
    c.paint("flesh", root);
    let mut rng = Rng::new(101);
    for _ in 0..9 {
        let sx = rng.range(0.0, 256.0);
        let sy = rng.range(0.0, 30.0);
        vein(c, "flesh", &mut rng, (sx, sy), PI / 2.0, 70, MEAT_DARK, 0.7, 2.2, None);
    }
    for _ in 0..14 {
        let cx = rng.range(6.0, 250.0);
        let cy = rng.range(8.0, 120.0);
        let r = rng.range(2.0, 5.0);
        c.disc("flesh", cx, cy, r, FLESH_PALE, 0.5);
    }

    // A petal: its outer face a hide ridged from hinge to tip, its inner
    // face raw meat with a wet seam down the middle.
    let outer = (128.0 * PETAL_OUTER) as i64;
    let petal = move |x: i64, y: i64, w: i64, h: i64| {
        let (xf, yf) = (x as f64, y as f64);
        let u = xf / w as f64;
        let base = if y < outer {
            let across = yf / outer as f64;
            let ridge = 0.5 + 0.5 * (across * TAU * 6.0 + 0.8 * fbm(xf, yf, 50.0, 21)).cos();
            let mut base = mix(HIDE_DARK, HIDE, ridge * (0.6 + 0.4 * fbm(xf, yf, 20.0, 22)));
            // Flesh shows through near the hinge and at the edges.
            let edge = across.min(1.0 - across);
            base = mix(base, FLESH, (0.12 - edge).max(0.0) * 5.0);
            base = mix(base, BRUISE, (0.18 - u).max(0.0) * 3.0);
            mix(base, BONE_DARK, (u - 0.82).max(0.0) * 3.0)
        } else {
            let across = (y - outer) as f64 / (h - outer) as f64;
            let mut base = mix(MEAT, MEAT_DARK, fbm(xf, yf, 16.0, 25));
            let seam = (-sq((across - 0.5) / 0.07)).exp();
            base = mix(base, GLOW_DEEP, seam * 0.6);
            mix(base, FLESH_PALE, (vnoise(xf, yf, 5.0, 26) - 0.78).max(0.0) * 2.5)
        };
        scale(base, 0.86 + 0.28 * vnoise(xf, yf, 3.0, 27))
    };
    c.paint("petal", petal);
    let mut rng = Rng::new(202);
    let outer_f = outer as f64;
    for _ in 0..7 {
        let sx = rng.range(0.0, 40.0);
        let sy = rng.range(4.0, outer_f - 4.0);
        vein(c, "petal", &mut rng, (sx, sy), 0.0, 110, MEAT_DARK, 0.55, 1.8, Some((0.0, outer_f)));
    }
    for _ in 0..6 {
        let sx = rng.range(0.0, 60.0);
        let sy = rng.range(outer_f + 4.0, 124.0);
        vein(c, "petal", &mut rng, (sx, sy), 0.0, 90, BRUISE, 0.6, 1.8, Some((outer_f, 128.0)));
    }

    // The sac: a membrane lit from inside, brightest in the middle rows,
    // with dark shapes behind it.
    let sac = |x: i64, y: i64, _w: i64, h: i64| {
        let (xf, yf) = (x as f64, y as f64);
        let v = yf / h as f64;
        let lit = 0.45 + 0.55 * (v * PI).sin();
        let mut base = mix(GLOW_DEEP, GLOW, lit * (0.55 + 0.45 * fbm(xf, yf, 22.0, 31)));
        let shape = (fbm(xf, yf, 30.0, 34) - 0.52).max(0.0) * 3.0;
        base = mix(base, HIDE_DARK, shape * 0.7);
        scale(base, 0.9 + 0.2 * vnoise(xf, yf, 3.0, 35))
    };
    c.paint("sac", sac);
    let mut rng = Rng::new(303);
    for _ in 0..8 {
        let sx = rng.range(0.0, 128.0);
        let sy = rng.range(0.0, 128.0);
        let heading = rng.range(0.0, TAU);
        vein(c, "sac", &mut rng, (sx, sy), heading, 60, GRISTLE, 0.6, 1.6, None);
    }

    // Bone: pale, grained along u, stained in its cracks.
    let bone = |x: i64, y: i64, _w: i64, _h: i64| {
        let (xf, yf) = (x as f64, y as f64);
        let grain = fbm(xf, yf * 6.0, 36.0, 41);
        let mut base = mix(BONE_DARK, BONE, 0.35 + 0.65 * grain);
        base = mix(base, GRISTLE, (fbm(xf, yf, 14.0, 44) - 0.62).max(0.0) * 2.0);
        scale(base, 0.88 + 0.24 * vnoise(xf, yf, 3.0, 45))
    };
    c.paint("bone", bone);
    let mut rng = Rng::new(404);
    for _ in 0..6 {
        let sx = rng.range(0.0, 30.0);
        let sy = rng.range(0.0, 128.0);
        vein(c, "bone", &mut rng, (sx, sy), 0.0, 60, BONE_DARK, 0.8, 1.0, None);
    }

    // The collar and ribs: gristle, banded across.
    let rib = |x: i64, y: i64, w: i64, _h: i64| {
        let (xf, yf) = (x as f64, y as f64);
        let band = 0.5 + 0.5 * (xf / w as f64 * TAU * 9.0 + fbm(xf, yf, 24.0, 51)).cos();
        let mut base = mix(MEAT_DARK, GRISTLE, band * (0.5 + 0.5 * fbm(xf, yf, 18.0, 52)));
        base = mix(base, FLESH, (vnoise(xf, yf, 6.0, 54) - 0.74).max(0.0) * 2.0);
        scale(base, 0.86 + 0.28 * vnoise(xf, yf, 3.0, 55))
    };
    c.paint("rib", rib);

    // A tendril: thick and bruised at the root (u 0), dark and dry at its
    // end, ringed all the way.
    let tendril = |x: i64, y: i64, w: i64, _h: i64| {
        let (xf, yf) = (x as f64, y as f64);
        let u = xf / w as f64;
        let ring = 0.5 + 0.5 * (u * TAU * 14.0 + 0.5 * fbm(xf, yf, 20.0, 61)).cos();
        let mut base = mix(TENDRIL, TENDRIL_DARK, u * 0.8 + 0.2 * (1.0 - ring));
        base = mix(base, FLESH, (0.2 - u).max(0.0) * 3.0 * fbm(xf, yf, 12.0, 63));
        scale(base, 0.86 + 0.28 * vnoise(xf, yf, 3.0, 64))
    };
    c.paint("tendril", tendril);
}

pub fn run(args: &[String]) -> Result<bool> {
    let check = args.iter().any(|a| a == "--check");
    let path = repo_root().join("content/flood-pod/flood_pod.png");
    let mut c = Canvas::new(W, H, REGIONS);
    paint(&mut c);
    let rgba = c.rgba();
    println!("pixels: {:#018x}", png::fnv64(&rgba));
    if check {
        let same = png::file_has_pixels(&path, W as u32, H as u32, &rgba);
        println!("{}: {}", path.display(), if same { "same" } else { "DIFFERENT" });
        return Ok(same);
    }
    match png::write_if_changed(&path, W as u32, H as u32, &rgba)? {
        Some(n) => println!("{}: {n} bytes", path.display()),
        None => println!("{}: unchanged (same pixels)", path.display()),
    }
    Ok(true)
}
