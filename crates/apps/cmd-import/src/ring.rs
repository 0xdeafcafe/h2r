//! The `h2 import` banner: a Halo ring turning in 3D around a block "2r".
//!
//! The ring is a flat band (a short cylinder). Its own axis is tipped
//! toward the viewer, as on the Halo 2 box, so the lived-on inner face shows;
//! the whole thing then turns about the screen's vertical axis, sweeping
//! from that wide ellipse through a tumbling sliver and back. Each frame samples the band, projects it with
//! perspective, keeps the nearest sample per cell (a z-buffer) and shades it
//! by its facing to the light, donut.c style. The glyph sits in the ring's
//! plane at its centre: the near half of the ring passes in front of it, the
//! far half behind. [`frame`] is a pure function of the angle.

/// Rows of the banner.
pub const H: usize = 13;
/// Columns of the banner.
pub const W: usize = 46;

/// Shades from dark to lit.
const RAMP: &[u8] = b".,-~:;=!*#$@";
/// Camera distance, in ring radii.
const DIST: f32 = 4.0;
/// Half the band's width, in ring radii.
const BAND: f32 = 0.24;
/// How far the ring's axis is tipped from straight up toward the viewer,
/// radians.
const TILT: f32 = 1.2;
/// Rows from the centre to the rim at the ring's own distance.
const RADIUS_ROWS: f32 = 5.6;
/// A terminal cell is about twice as tall as it is wide.
const ASPECT: f32 = 2.05;

/// The block "2r" in the middle.
const GLYPH: [&str; 5] = [
    "████     ", //
    "    █    ", //
    " ███  █▀▀", //
    "█     █  ", //
    "█████ █  ", //
];

/// What one cell of the banner shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cell {
    Empty,
    /// The "2r".
    Glyph(char),
    /// The ring: its character, how lit it is (0..=1) and whether it is the
    /// band's inner (lived-on) face.
    Ring { ch: char, lit: f32, inner: bool },
}

/// The banner at `angle` radians of spin.
pub fn frame(angle: f32) -> Vec<Vec<Cell>> {
    let mut out = vec![vec![Cell::Empty; W]; H];
    // 1/z of whatever each cell shows; larger is nearer.
    let mut depth = vec![vec![0.0f32; W]; H];
    let (cx, cy) = (W as f32 / 2.0, H as f32 / 2.0);

    // The glyph lies in the ring's plane, so at the ring's centre depth.
    let top = (H - GLYPH.len()) / 2;
    for (r, row) in GLYPH.iter().enumerate() {
        let n = row.chars().count();
        let left = (W - n) / 2;
        for (c, ch) in row.chars().enumerate() {
            if ch != ' ' {
                out[top + r][left + c] = Cell::Glyph(ch);
                depth[top + r][left + c] = 1.0 / DIST;
            }
        }
    }

    let (sa, ca) = angle.sin_cos();
    let (st, ct) = TILT.sin_cos();
    // Light from the upper left, a little toward the viewer.
    let light = norm([-0.45, 0.75, -0.5]);
    let ky = RADIUS_ROWS * DIST;
    let kx = ky * ASPECT;
    const US: usize = 900;
    const VS: usize = 9;
    for i in 0..US {
        let u = i as f32 / US as f32 * std::f32::consts::TAU;
        let (su, cu) = u.sin_cos();
        for j in 0..VS {
            let v = -BAND + 2.0 * BAND * j as f32 / (VS - 1) as f32;
            // Untipped, the ring lies flat: radius in x/z, band along y.
            let p = turn([cu, v, su], sa, ca, st, ct);
            let n = turn([cu, 0.0, su], sa, ca, st, ct);
            let z = p[2] + DIST;
            let ooz = 1.0 / z;
            let sx = (cx + kx * p[0] * ooz).floor();
            let sy = (cy - ky * p[1] * ooz).floor();
            if sx < 0.0 || sy < 0.0 || sx >= W as f32 || sy >= H as f32 {
                continue;
            }
            let (x, y) = (sx as usize, sy as usize);
            if ooz <= depth[y][x] {
                continue;
            }
            // The face the camera sees: outward unless it faces away.
            let to_cam = [-p[0], -p[1], -z];
            let inner = dot(n, to_cam) < 0.0;
            let face = if inner { [-n[0], -n[1], -n[2]] } else { n };
            let lit = 0.3 + 0.7 * dot(face, light).max(0.0);
            let at = ((lit * (RAMP.len() - 1) as f32).round() as usize).min(RAMP.len() - 1);
            depth[y][x] = ooz;
            out[y][x] = Cell::Ring { ch: RAMP[at] as char, lit, inner };
        }
    }
    out
}

/// The banner at `angle` as plain text rows.
pub fn text(angle: f32) -> Vec<String> {
    frame(angle)
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|c| match c {
                    Cell::Empty => ' ',
                    Cell::Glyph(ch) | Cell::Ring { ch, .. } => ch,
                })
                .collect()
        })
        .collect()
}

/// The fixed tip about the horizontal axis, then the spin about the
/// vertical.
fn turn(p: [f32; 3], sa: f32, ca: f32, st: f32, ct: f32) -> [f32; 3] {
    let y = p[1] * ct - p[2] * st;
    let z = p[1] * st + p[2] * ct;
    let x = p[0] * ca + z * sa;
    let z = -p[0] * sa + z * ca;
    [x, y, z]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt();
    [a[0] / l, a[1] / l, a[2] / l]
}
