//! The plain ball with an eye that stands in for him on a computer with
//! neither Halo 1 nor Halo 2: turned on a lathe about the way he looks, all of it numbers.

use std::f32::consts::TAU;

use spark_motion::monitor::{EYE, HALF};

use crate::{Him, Rgba, Vertex};

const ROUND: usize = 72;
/// The side of its maps.
const MAP: u32 = 256;

/// What a part of the line is made of.
#[derive(Clone, Copy, PartialEq)]
enum Of {
    Lens,
    Rim,
    Socket,
    Shell,
    Seam,
}

/// The line that is turned: how far forward, how far out, and what the way
/// to the next point is made of.
fn line() -> Vec<(f32, f32, Of)> {
    let mut line = vec![
        (0.900, 0.000, Of::Lens), (0.890, 0.100, Of::Lens), (0.860, 0.190, Of::Lens), (0.815, 0.270, Of::Rim),
        (0.875, 0.285, Of::Rim), (0.890, 0.335, Of::Rim), (0.860, 0.375, Of::Rim), (0.740, 0.390, Of::Socket),
        (0.560, 0.420, Of::Socket), (0.530, 0.540, Of::Socket), (0.600, 0.640, Of::Socket), (0.700, 0.670, Of::Shell),
    ];
    // The shell, with a groove a third of the way back and one at the back.
    for deg in (46..=180).step_by(4) {
        let (out, front) = (deg as f32).to_radians().sin_cos();
        let of = if deg == 78 || deg == 82 || deg == 142 { Of::Seam } else { Of::Shell };
        let deep = if of == Of::Seam { 0.955 } else { 1.0 };
        line.push((front * deep, out * deep, of));
    }
    line
}

/// The ball, in his model's axes and size.
pub fn ball() -> Him {
    let line = line();
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    // Which way each part of the line faces: forward and out.
    let faces: Vec<[f32; 2]> = line.windows(2).map(|p| {
        let [a, o] = [p[1].0 - p[0].0, p[1].1 - p[0].1];
        let long = a.hypot(o).max(1e-6);
        [o / long, -a / long]
    }).collect();
    for (i, face) in faces.iter().enumerate() {
        // Round where the line bends little, and an edge where it does not.
        let soft = |other: Option<&[f32; 2]>| match other {
            Some(o) if o[0] * face[0] + o[1] * face[1] > 0.88 => {
                let sum = [o[0] + face[0], o[1] + face[1]];
                let long = sum[0].hypot(sum[1]);
                sum.map(|v| v / long)
            }
            _ => *face,
        };
        let ends = [soft(i.checked_sub(1).and_then(|i| faces.get(i))), soft(faces.get(i + 1))];
        let first = vertices.len() as u32;
        // The middle of the row of its map this part is painted from.
        let row = (i as f32 + 0.5) / faces.len() as f32;
        for side in 0..=ROUND {
            let (s, c) = (TAU * side as f32 / ROUND as f32).sin_cos();
            for (end, normal) in ends.iter().enumerate() {
                let (front, out, _) = line[i + end];
                // The front leans up to where his eye is.
                let lift = EYE[1] * (front / EYE[2]).clamp(0.0, 1.0);
                vertices.push(Vertex {
                    position: [front * HALF, s * out * HALF, (c * out + lift) * HALF],
                    normal: [normal[0], s * normal[1], c * normal[1]],
                    uv: [side as f32 / ROUND as f32, row],
                });
            }
        }
        for side in 0..ROUND as u32 {
            let [a, b, c, d] = [0, 1, 2, 3].map(|n| first + side * 2 + n);
            indices.extend([a, b, c, c, b, d]);
        }
    }
    let parts = faces.len() as f32;
    let paint = |of: &dyn Fn(Of, f32) -> [u8; 4]| {
        let bytes = (0..MAP * MAP).flat_map(|n| {
            let (x, y) = ((n % MAP) as f32 / MAP as f32, (n / MAP) as f32 / MAP as f32);
            of(line[(y * parts) as usize].2, x)
        });
        Rgba { size: [MAP; 2], bytes: bytes.collect() }
    };
    // Four seams run back over the shell, and the two at the sides glow.
    let seam = |x: f32| ((x * 4.0 + 0.5).fract() - 0.5).abs() < 0.022;
    let base = paint(&|of, x| match of {
        Of::Lens => [20, 60, 120, 255],
        Of::Rim => [92, 97, 106, 255],
        Of::Socket => [30, 32, 38, 255],
        Of::Seam => [40, 110, 200, 255],
        Of::Shell if seam(x) => [34, 36, 42, 255],
        Of::Shell => [158, 163, 172, 255],
    });
    let sorts = paint(&|of, x| match of {
        Of::Lens | Of::Socket => [30, 0, 0, 255],
        Of::Rim => [190, 0, 0, 255],
        Of::Seam => [0, 190, 0, 255],
        Of::Shell if seam(x) => [0, 0, 0, 255],
        Of::Shell => [150, 0, 0, 255],
    });
    Him { vertices, indices, middle: [0.0; 3], base, sorts, room: room(), mirror: [[1.0, 1.0, 1.0, 0.45], [0.8, 0.9, 1.0, 1.0]] }
}

/// A plain room for the metal to mirror: light above, a dark floor and a
/// pale line where they meet.
fn room() -> [Rgba; 6] {
    const SIDE: u32 = 32;
    std::array::from_fn(|face| {
        let bytes = (0..SIDE * SIDE).flat_map(|n| {
            let [x, y] = [n % SIDE, n / SIDE].map(|v| (v as f32 + 0.5) / SIDE as f32 * 2.0 - 1.0);
            let up = match face { 2 => 1.0, 3 => -1.0, _ => -y } / (1.0 + x * x + y * y).sqrt();
            let light = if up > 0.0 { 0.30 + 0.45 * up } else { 0.10 * (1.0 + up) } + 0.35 * (-(up / 0.10).powi(2)).exp();
            [light * 0.92, light * 0.96, light, 1.0].map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8)
        });
        Rgba { size: [SIDE; 2], bytes: bytes.collect() }
    })
}
