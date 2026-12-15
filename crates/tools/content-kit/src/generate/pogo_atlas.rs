//! Paints the Pogo Stick's three texture atlases (content/pogo/README.md).
//!
//! ```text
//! cargo run -p content-kit --bin content-gen -- pogo-atlas            # writes content/pogo/models/<style>.png
//! cargo run -p content-kit --bin content-gen -- pogo-atlas --check    # exits 1 if a PNG's pixels differ
//! ```
//!
//! No input files, fixed seeds: the same pixels every run. Each atlas is
//! 512x256 RGBA, opaque. The regions are the same on all three, in pixels
//! (x0, y0, x1, y1), and `content/pogo/kit.yaml` (`regions`) holds the same
//! table, which the models' parts name:
//!
//! ```text
//! body       0    0  256  128   the main shell, u around the shaft
//! body_dark  256  0  384  128   the lower sleeve and the dark frame parts
//! piston     384  0  512  128   the piston rod or light column
//! grip       0  128  128  192   the two hand grips
//! peg        0  192  128  256   the foot pegs' tread
//! foot       128 128  256  256   the foot
//! accent     256 128  384  256   painted panels, numerals, light seams
//! glow       384 128  512  256   the coil, the plasma, the light rings
//! ```
//!
//! A lathe maps u (left to right) around its axis and v (top to bottom)
//! along its profile; a sweep maps u along its path and v around its
//! section; a box maps the whole region onto each face.
//!
//! `--check` compares pixels, not file bytes: deflaters differ in what they
//! write, and a write leaves a PNG alone when its pixels already match.

use std::f64::consts::PI;

use anyhow::Result;

use super::paint::{Canvas, Region, Rgb, Rng, fbm, h32, mix, repo_root, scale};
use super::png;

const W: i64 = 512;
const H: i64 = 256;
const REGIONS: &[Region] = &[
    ("body", [0, 0, 256, 128]),
    ("body_dark", [256, 0, 384, 128]),
    ("piston", [384, 0, 512, 128]),
    ("grip", [0, 128, 128, 192]),
    ("peg", [0, 192, 128, 256]),
    ("foot", [128, 128, 256, 256]),
    ("accent", [256, 128, 384, 256]),
    ("glow", [384, 128, 512, 256]),
];

const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    [r as f64, g as f64, b as f64]
}

/// Our own 5x7 stencil digits: each row five bits, the stencil bridges cut in.
fn digit(ch: char) -> [&'static str; 7] {
    match ch {
        '0' => ["01110", "10001", "10001", "00000", "10001", "10001", "01110"],
        '1' => ["00100", "01100", "00100", "00000", "00100", "00100", "01110"],
        '2' => ["01110", "10001", "00001", "00110", "01000", "10000", "11011"],
        '3' => ["11110", "00001", "00001", "01100", "00001", "00001", "11110"],
        '4' => ["10010", "10010", "10010", "11011", "00010", "00010", "00010"],
        '5' => ["11011", "10000", "10000", "01110", "00001", "00001", "11110"],
        '6' => ["01110", "10000", "10000", "10110", "10001", "10001", "01110"],
        '7' => ["11011", "00001", "00010", "00000", "00100", "00100", "00100"],
        '8' => ["01110", "10001", "10001", "00000", "10001", "10001", "01110"],
        '9' => ["01110", "10001", "10001", "01101", "00001", "00001", "01110"],
        other => panic!("no stencil digit {other}"),
    }
}

/// `text` at (x, y), each stencil cell `cell` pixels, chipped by noise.
#[allow(clippy::too_many_arguments)]
fn stencil(c: &mut Canvas, region: &str, text: &str, x: i64, y: i64, cell: i64, colour: Rgb, seed: i64) {
    for (k, ch) in text.chars().enumerate() {
        for (j, row) in digit(ch).iter().enumerate() {
            for (i, bit) in row.chars().enumerate() {
                if bit != '1' {
                    continue;
                }
                for dy in 0..cell {
                    for dx in 0..cell {
                        let px = x + (k as i64 * 6 + i as i64) * cell + dx;
                        let py = y + j as i64 * cell + dy;
                        let chip = fbm(px as f64, py as f64, 5.0, seed);
                        c.blend(region, px, py, colour, if chip > 0.34 { 0.95 } else { 0.25 });
                    }
                }
            }
        }
    }
}

fn scratches(c: &mut Canvas, region: &str, seed: i64, count: i64, colour: Rgb, alpha: f64, length: (f64, f64)) {
    let [x0, y0, x1, y1] = c.region(region);
    let mut r = Rng::new(seed);
    for _ in 0..count {
        let ax = r.range(0.0, (x1 - x0) as f64);
        let ay = r.range(0.0, (y1 - y0) as f64);
        let base = r.range(-0.5, 0.5);
        let ang = base + if r.next() < 0.6 { PI / 2.0 } else { 0.0 };
        let ln = r.range(length.0, length.1);
        let a = alpha * r.range(0.4, 1.0);
        c.line(
            region,
            (ax, ay),
            (ax + ang.cos() * ln, ay + ang.sin() * ln),
            colour,
            a,
            1,
        );
    }
}

/// Paint over metal: the paint chipped where the noise is high and at the
/// region's edges, the bare metal showing through.
fn worn_metal(base: Rgb, bare: Rgb, seed: i64) -> impl Fn(i64, i64, i64, i64) -> Rgb {
    move |x, y, w, h| {
        let (xf, yf) = (x as f64, y as f64);
        let n = fbm(xf, yf, 22.0, seed);
        let fine = h32(x, y, seed + 7);
        let shade = 0.86 + 0.22 * fbm(xf, yf, 48.0, seed + 3) + (fine - 0.5) * 0.07 * 1.0;
        let mut col = scale(base, shade);
        let edge = x.min(y).min(w - 1 - x).min(h - 1 - y);
        let wear = (n - 0.62) * 6.0 + ((5 - edge) as f64 / 5.0).max(0.0) * (0.5 + n);
        if wear > 0.0 {
            col = mix(col, scale(bare, 0.85 + 0.3 * fine), wear.min(1.0));
        }
        col
    }
}

/// Panel seams: a dark line and a light lip beside it.
fn seams(c: &mut Canvas, region: &str, xs: &[i64], ys: &[i64], dark: Rgb, light: Rgb) {
    let [x0, y0, x1, y1] = c.region(region);
    let (w, h) = ((x1 - x0) as f64, (y1 - y0) as f64);
    for &x in xs {
        let x = x as f64;
        c.line(region, (x, 0.0), (x, h - 1.0), dark, 0.85, 1);
        c.line(region, (x + 1.0, 0.0), (x + 1.0, h - 1.0), light, 0.35, 1);
    }
    for &y in ys {
        let y = y as f64;
        c.line(region, (0.0, y), (w - 1.0, y), dark, 0.85, 1);
        c.line(region, (0.0, y + 1.0), (w - 1.0, y + 1.0), light, 0.35, 1);
    }
}

fn rivets(c: &mut Canvas, region: &str, points: &[(i64, i64)], dark: Rgb, light: Rgb) {
    for &(x, y) in points {
        let (x, y) = (x as f64, y as f64);
        c.disc(region, x + 0.6, y + 0.8, 2.6, dark, 0.7);
        c.disc(region, x, y, 2.0, light, 0.9);
        c.disc(region, x - 0.6, y - 0.6, 0.8, rgb(255, 255, 255), 0.5);
    }
}

/// A polished rod: light and dark bands across u, brushed along v.
fn cylinder_shine(base: Rgb, bands: &'static [(f64, f64, f64)], seed: i64) -> impl Fn(i64, i64, i64, i64) -> Rgb {
    move |x, y, w, _h| {
        let u = x as f64 / w as f64;
        let mut k = 0.0;
        for &(centre, width, gain) in bands {
            let d = (u - centre).abs().min(1.0 - (u - centre).abs());
            k += gain * (-super::paint::sq(d / width)).exp();
        }
        let brushed = (h32(x, y.div_euclid(3), seed) - 0.5) * 0.06;
        scale(base, 0.8 + k + brushed)
    }
}

fn paint_unsc(c: &mut Canvas) {
    let (olive, steel, gun) = (rgb(84, 92, 58), rgb(148, 150, 146), rgb(56, 60, 64));
    c.paint("body", worn_metal(olive, steel, 11));
    seams(c, "body", &[0, 64, 128, 192, 255], &[14, 96, 120], rgb(26, 30, 20), rgb(132, 138, 100));
    let mut points = Vec::new();
    for x in [0, 64, 128, 192] {
        for dx in [7, 57] {
            for y in [22, 88] {
                points.push((x + dx, y));
            }
        }
    }
    rivets(c, "body", &points, rgb(30, 34, 24), rgb(120, 126, 100));
    stencil(c, "body", "07", 78, 40, 4, rgb(206, 164, 42), 31);
    stencil(c, "body", "07", 206, 40, 4, rgb(206, 164, 42), 32);
    scratches(c, "body", 12, 70, rgb(170, 172, 160), 0.5, (6.0, 26.0));
    scratches(c, "body", 13, 30, rgb(30, 34, 24), 0.4, (6.0, 26.0));

    c.paint("body_dark", worn_metal(gun, rgb(160, 162, 164), 21));
    let [x0, y0, x1, y1] = c.region("body_dark");
    let mut y = 6;
    while y < y1 - y0 {
        let (yf, right) = (y as f64, (x1 - x0 - 1) as f64);
        c.line("body_dark", (0.0, yf), (right, yf), rgb(22, 24, 28), 0.8, 2);
        c.line("body_dark", (0.0, yf + 2.0), (right, yf + 2.0), rgb(110, 116, 122), 0.45, 1);
        y += 14;
    }
    scratches(c, "body_dark", 22, 40, rgb(176, 180, 184), 0.45, (6.0, 26.0));

    c.paint(
        "piston",
        cylinder_shine(rgb(150, 156, 164), &[(0.28, 0.07, 0.55), (0.7, 0.12, -0.3)], 41),
    );
    for y in [10.0, 60.0, 110.0] {
        c.line("piston", (0.0, y), (127.0, y), rgb(60, 64, 70), 0.5, 1);
    }
    scratches(c, "piston", 42, 18, rgb(40, 44, 50), 0.35, (20.0, 60.0));

    let rubber = |x: i64, y: i64, _w: i64, _h: i64| {
        let knurl = ((x + y).div_euclid(6) + (x - y).div_euclid(6)).rem_euclid(2);
        let n = fbm(x as f64, y as f64, 16.0, 51);
        scale(rgb(34, 34, 36), 0.7 + 0.35 * knurl as f64 + 0.25 * n)
    };
    c.paint("grip", rubber);
    for x in [4.0, 122.0] {
        c.line("grip", (x, 0.0), (x, 63.0), rgb(12, 12, 14), 0.9, 2);
    }

    let tread = |x: i64, y: i64, _w: i64, _h: i64| {
        let a = (x + 2 * y).rem_euclid(24) < 5 && (x.div_euclid(12) + y.div_euclid(12)).rem_euclid(2) == 0;
        let b = (2 * y - x).rem_euclid(24) < 5 && (x.div_euclid(12) + y.div_euclid(12)).rem_euclid(2) == 1;
        let n = fbm(x as f64, y as f64, 18.0, 61);
        let mut base = scale(rgb(92, 96, 100), 0.8 + 0.3 * n);
        if a || b {
            base = mix(base, rgb(176, 180, 184), 0.75);
        }
        if n > 0.66 {
            base = mix(base, rgb(110, 82, 58), 0.5);
        }
        base
    };
    c.paint("peg", tread);

    let foot = |x: i64, y: i64, _w: i64, h: i64| {
        let groove = y.rem_euclid(16) < 4;
        let n = fbm(x as f64, y as f64, 20.0, 71);
        let col = scale(rgb(40, 38, 36), if groove { 0.55 } else { 0.85 + 0.3 * n });
        let hf = h as f64;
        let dust = ((y as f64 - hf * 0.62) / (hf * 0.38)).max(0.0) * (0.35 + 0.5 * n);
        mix(col, rgb(128, 108, 78), dust)
    };
    c.paint("foot", foot);

    c.paint("accent", worn_metal(rgb(196, 154, 34), steel, 81));
    for y in 96i64..128 {
        for x in 0..128 {
            if (x + y).div_euclid(12) % 2 == 0 && fbm(x as f64, y as f64, 7.0, 82) > 0.3 {
                c.blend("accent", x, y, rgb(22, 22, 20), 0.9);
            }
        }
    }
    c.line("accent", (0.0, 94.0), (127.0, 94.0), rgb(22, 22, 20), 0.9, 2);
    stencil(c, "accent", "04", 34, 22, 6, rgb(24, 24, 22), 83);
    scratches(c, "accent", 84, 40, rgb(156, 156, 150), 0.55, (6.0, 26.0));

    let coil = |x: i64, y: i64, _w: i64, h: i64| {
        use super::paint::sq;
        let v = y as f64 / h as f64;
        let k = (-sq((v - 0.3) / 0.12)).exp() * 0.9 - (-sq((v - 0.8) / 0.15)).exp() * 0.3;
        let n = fbm(x as f64, y as f64, 14.0, 92);
        let col = scale(rgb(48, 50, 54), 0.75 + k + 0.2 * n);
        mix(col, rgb(104, 62, 40), (n - 0.68).max(0.0) * 3.0)
    };
    c.paint("glow", coil);
}

fn covenant_shell(seed: i64, deep: Rgb, mid: Rgb, sheen: Rgb) -> impl Fn(i64, i64, i64, i64) -> Rgb {
    move |x, y, _w, _h| {
        let (xf, yf) = (x as f64, y as f64);
        let n = fbm(xf + 40.0 * (yf / 23.0).sin(), yf, 46.0, seed);
        let m = fbm(xf, yf + 30.0 * (xf / 31.0).sin(), 20.0, seed + 5);
        let mut col = mix(deep, mid, n * 1.25 - 0.1);
        // The iridescent sheen: long soft streaks that follow the noise.
        let streak = ((xf + 55.0 * n) / 17.0 + m * 4.0).sin();
        col = mix(col, sheen, (streak - 0.55).max(0.0) * 1.6);
        let vein = ((yf + 26.0 * m) / 9.5 + xf / 60.0).sin().abs();
        if vein < 0.07 {
            col = scale(col, 0.55);
        } else if vein < 0.14 {
            col = mix(col, sheen, 0.25);
        }
        scale(col, 0.92 + (h32(x, y, seed + 9) - 0.5) * 0.06)
    }
}

fn paint_covenant(c: &mut Canvas) {
    use super::paint::sq;
    c.paint("body", covenant_shell(101, rgb(58, 30, 112), rgb(52, 78, 170), rgb(190, 150, 226)));
    for x in [0.0, 128.0, 255.0] {
        c.line("body", (x, 0.0), (x, 127.0), rgb(22, 12, 52), 0.8, 2);
    }
    for (cx, cy) in [(64.0, 30.0), (192.0, 30.0), (64.0, 98.0), (192.0, 98.0)] {
        c.disc("body", cx, cy, 5.5, rgb(20, 12, 46), 0.85);
        c.disc("body", cx, cy, 3.5, rgb(120, 230, 255), 0.95);
        c.disc("body", cx - 1.0, cy - 1.0, 1.2, rgb(240, 255, 255), 0.9);
    }

    c.paint("body_dark", covenant_shell(111, rgb(26, 20, 62), rgb(44, 40, 118), rgb(128, 104, 196)));
    c.line("body_dark", (0.0, 4.0), (127.0, 4.0), rgb(150, 126, 214), 0.5, 2);
    c.line("body_dark", (0.0, 122.0), (127.0, 122.0), rgb(12, 8, 34), 0.8, 2);

    let column = |x: i64, y: i64, w: i64, _h: i64| {
        let (xf, yf) = (x as f64, y as f64);
        let u = xf / w as f64;
        let core = (-sq((u - 0.5) / 0.2)).exp();
        let flow = 0.75 + 0.25 * (yf / 5.0 + 6.0 * fbm(xf, yf, 18.0, 121)).sin();
        mix(rgb(18, 96, 170), rgb(214, 255, 255), core * flow)
    };
    c.paint("piston", column);

    let grip = |x: i64, y: i64, _w: i64, _h: i64| {
        let ridge = x.rem_euclid(10) < 3;
        let n = fbm(x as f64, y as f64, 20.0, 131);
        scale(rgb(40, 40, 74), (if ridge { 0.6 } else { 0.95 }) + 0.25 * n)
    };
    c.paint("grip", grip);

    c.paint("peg", covenant_shell(141, rgb(50, 30, 100), rgb(70, 60, 150), rgb(176, 140, 220)));
    for y in [20.0, 44.0] {
        c.line("peg", (6.0, y), (121.0, y), rgb(16, 10, 40), 0.9, 3);
        c.line("peg", (6.0, y + 1.0), (121.0, y + 1.0), rgb(110, 236, 255), 0.95, 1);
    }

    let cushion = |x: i64, y: i64, _w: i64, h: i64| {
        let (xf, yf) = (x as f64, y as f64);
        let v = yf / h as f64;
        let heat = (-sq((v - 0.55) / 0.3)).exp();
        let n = fbm(xf, yf * 2.0, 16.0, 151);
        let ripple = 0.8 + 0.2 * (yf / 3.5 + n * 7.0).sin();
        mix(rgb(14, 60, 132), rgb(190, 255, 255), heat * ripple * (0.7 + 0.5 * n))
    };
    c.paint("foot", cushion);

    c.paint("accent", covenant_shell(161, rgb(96, 70, 160), rgb(150, 120, 214), rgb(236, 214, 255)));
    for i in 0..5 {
        let cx = (20 + i * 22) as f64;
        c.disc("accent", cx, 64.0, 4.5, rgb(30, 16, 60), 0.85);
        let lamp = if i % 2 == 1 { rgb(255, 150, 220) } else { rgb(120, 236, 255) };
        c.disc("accent", cx, 64.0, 2.8, lamp, 0.95);
    }

    let plasma = |x: i64, y: i64, _w: i64, _h: i64| {
        let n = fbm(x as f64, y as f64, 14.0, 171);
        mix(rgb(60, 200, 240), rgb(236, 255, 255), 0.35 + 0.8 * n)
    };
    c.paint("glow", plasma);
}

/// Forerunner line work: walks of straight runs with 45 degree turns, cut
/// dark with a light lip, some ending in a small square node.
fn engrave(c: &mut Canvas, region: &str, seed: i64, walks: i64, dark: Rgb, light: Rgb, glow: Option<Rgb>) {
    let [x0, y0, x1, y1] = c.region(region);
    let (w, h) = ((x1 - x0) as f64, (y1 - y0) as f64);
    let mut r = Rng::new(seed);
    const DIRS: [(f64, f64); 8] = [
        (1.0, 0.0),
        (1.0, 1.0),
        (0.0, 1.0),
        (-1.0, 1.0),
        (-1.0, 0.0),
        (-1.0, -1.0),
        (0.0, -1.0),
        (1.0, -1.0),
    ];
    for _ in 0..walks {
        let mut x = r.range(4.0, w - 4.0);
        let mut y = r.range(4.0, h - 4.0);
        let mut d = r.pick(4) * 2;
        for _ in 0..3 + r.pick(4) {
            let ln = r.range(8.0, 34.0) * if d % 2 == 0 { 1.0 } else { 0.5 };
            let dir = DIRS[d as usize];
            let nx = 3.0f64.max((w - 4.0).min(x + dir.0 * ln));
            let ny = 3.0f64.max((h - 4.0).min(y + dir.1 * ln));
            c.line(region, (x, y + 1.0), (nx, ny + 1.0), light, 0.5, 1);
            c.line(region, (x, y), (nx, ny), dark, 0.9, 1);
            if let Some(g) = glow {
                c.line(region, (x, y), (nx, ny), g, 0.35, 1);
            }
            x = nx;
            y = ny;
            d = (d + if r.next() < 0.5 { 1 } else { 7 }) % 8;
        }
        for dy in -2..3 {
            for dx in -2..3 {
                c.blend(region, x as i64 + dx, y as i64 + dy, glow.unwrap_or(dark), 0.9);
            }
        }
    }
}

fn forerunner_alloy(base: Rgb, seed: i64) -> impl Fn(i64, i64, i64, i64) -> Rgb {
    move |x, y, w, _h| {
        let brushed = (h32(x.div_euclid(5), y, seed) - 0.5) * 0.1;
        let n = fbm(x as f64, y as f64, 60.0, seed + 1);
        let band = 0.06 * (x as f64 / w as f64 * PI * 4.0).sin();
        scale(base, 0.84 + 0.22 * n + brushed + band)
    }
}

fn paint_forerunner(c: &mut Canvas) {
    use super::paint::sq;
    let (blue, white) = (rgb(70, 170, 255), rgb(224, 244, 255));
    c.paint("body", forerunner_alloy(rgb(168, 174, 182), 201));
    seams(c, "body", &[0, 85, 170, 255], &[10, 118], rgb(70, 76, 86), rgb(222, 228, 234));
    engrave(c, "body", 202, 26, rgb(74, 80, 92), rgb(226, 232, 238), None);
    for x in [42i64, 127, 212] {
        for y in 24i64..104 {
            let fall = 1.0 - (y - 64).abs() as f64 / 44.0;
            c.blend("body", x, y, blue, 0.9 * fall);
            c.blend("body", x - 1, y, blue, 0.35 * fall);
            c.blend("body", x + 1, y, blue, 0.35 * fall);
        }
        c.line("body", (x as f64, 40.0), (x as f64, 88.0), white, 0.7, 1);
    }

    c.paint("body_dark", forerunner_alloy(rgb(104, 110, 120), 211));
    seams(c, "body_dark", &[0, 127], &[8, 64, 120], rgb(40, 44, 52), rgb(170, 176, 186));
    engrave(c, "body_dark", 212, 14, rgb(44, 48, 58), rgb(168, 174, 184), Some(blue));

    let core = move |x: i64, y: i64, w: i64, _h: i64| {
        let u = x as f64 / w as f64;
        let k = (-sq((u - 0.5) / 0.22)).exp();
        let pulse = 0.85 + 0.15 * (y as f64 / 6.0).sin();
        mix(rgb(30, 80, 170), white, k * pulse)
    };
    c.paint("piston", core);

    c.paint("grip", forerunner_alloy(rgb(58, 62, 70), 221));
    for y in [12.0, 32.0, 52.0] {
        c.line("grip", (4.0, y), (123.0, y), rgb(20, 22, 28), 0.9, 2);
        c.line("grip", (4.0, y + 2.0), (123.0, y + 2.0), blue, 0.6, 1);
    }

    c.paint("peg", forerunner_alloy(rgb(150, 156, 166), 231));
    seams(c, "peg", &[0, 127], &[0, 63], rgb(60, 66, 76), rgb(220, 226, 232));
    for y in [6.0, 56.0] {
        c.line("peg", (6.0, y), (121.0, y), blue, 0.85, 2);
    }
    engrave(c, "peg", 232, 6, rgb(70, 76, 88), rgb(220, 226, 232), None);

    let pad = move |x: i64, y: i64, w: i64, h: i64| {
        let mut col = forerunner_alloy(rgb(160, 166, 176), 241)(x, y, w, h);
        let ring = ((y as f64 / h as f64 * 4.0) % 1.0 - 0.5).abs();
        if ring < 0.06 {
            col = mix(col, blue, 0.9);
        } else if ring < 0.12 {
            col = scale(col, 0.6);
        }
        col
    };
    c.paint("foot", pad);

    c.paint("accent", forerunner_alloy(rgb(178, 184, 192), 251));
    for x in (8..128).step_by(24) {
        for y in 0..128 {
            let fall = 0.55 + 0.45 * (y as f64 / 128.0 * PI).sin();
            for (dx, a) in [(-2, 0.25), (-1, 0.6), (0, 1.0), (1, 0.6), (2, 0.25)] {
                c.blend("accent", x + dx, y, if dx != 0 { blue } else { white }, a * fall);
            }
        }
    }
    engrave(c, "accent", 252, 8, rgb(80, 86, 98), rgb(230, 236, 242), None);

    let rings = move |x: i64, y: i64, _w: i64, h: i64| {
        let v = y as f64 / h as f64;
        let k = (-sq((v - 0.5) / 0.28)).exp();
        mix(rgb(40, 110, 210), white, k * (0.8 + 0.2 * fbm(x as f64, y as f64, 12.0, 261)))
    };
    c.paint("glow", rings);
}

const STYLES: [(&str, fn(&mut Canvas)); 3] = [
    ("unsc", paint_unsc),
    ("covenant", paint_covenant),
    ("forerunner", paint_forerunner),
];

pub fn run(args: &[String]) -> Result<bool> {
    let check = args.iter().any(|a| a == "--check");
    let out = repo_root().join("content/pogo/models");
    let mut bad = 0;
    for (name, paint) in STYLES {
        let mut c = Canvas::new(W, H, REGIONS);
        paint(&mut c);
        let rgba = c.rgba();
        let path = out.join(format!("{name}.png"));
        if check {
            let same = png::file_has_pixels(&path, W as u32, H as u32, &rgba);
            println!("{}: {}", path.display(), if same { "same" } else { "DIFFERENT" });
            bad += usize::from(!same);
        } else {
            match png::write_if_changed(&path, W as u32, H as u32, &rgba)? {
                Some(n) => println!("{}: {n} bytes", path.display()),
                None => println!("{}: unchanged (same pixels)", path.display()),
            }
        }
    }
    Ok(bad == 0)
}
