//! The crate's tests, a file a part, and the grounds they share.

use ground_edit::Ground;

use crate::{Bend, Body, Pools, Shape, Under, Waters};

mod documents;
mod halos;
mod laying;
mod meshes;
mod queries;
mod rivers;

/// Ground of `n` x `n` blocks from the world's origin, as high as `z` says.
fn shaped(n: usize, z: impl Fn(f64, f64) -> f64) -> Ground {
    let side = n * 64 + 1;
    let heights: Vec<f32> = (0..side * side).map(|i| z((i % side) as f64 * 0.5, (i / side) as f64 * 0.5) as f32).collect();
    Ground::from_samples([0, 0], [n, n], &heights).expect("ground")
}

/// A bowl 10 units out from a place, `deep` under what is round it.
fn bowl(x: f64, y: f64, at: [f64; 2], deep: f64) -> f64 {
    let q = ((x - at[0]).powi(2) + (y - at[1]).powi(2)) / 100.0;
    -deep * (1.0 - q).max(0.0)
}

/// Two bowls in ground 4 high, down to -2 and -3, with a gap between them
/// that is 2 high.
fn bowls() -> Ground {
    shaped(2, |x, y| {
        let z = 4.0 + bowl(x, y, [20.0, 32.0], 6.0) + bowl(x, y, [46.0, 32.0], 7.0);
        if (y - 32.0).abs() < 2.0 && x > 20.0 && x < 46.0 { z.min(2.0) } else { z }
    })
}

fn body(id: &str, shape: Shape) -> Body {
    Body { id: id.into(), look: "lake".into(), of: crate::Halo::default(), shape, floats: true, flow: [0.0; 2], deep: 4.0, under: Under::default() }
}

fn lake(at: [f32; 2], z: f32) -> Body {
    body("lake-1", Shape::Lake { at, z })
}

fn river(path: &[([f32; 2], f32)], deep: f32) -> Body {
    let path = path.iter().map(|&(at, width)| Bend { at, width }).collect();
    body("river-1", Shape::River { path, deep, speed: 1.0 })
}

fn laid(ground: &Ground, bodies: Vec<Body>) -> Pools {
    Waters { bodies, ..Waters::default() }.lay(ground).expect("laid")
}
