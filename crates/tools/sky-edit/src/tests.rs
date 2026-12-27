//! The crate's tests, a file a part, and what they share.

use crate::{Backdrop, Gradient, Number, Sky, Vec3, apart};
use key_curves::{Curve, Key};

mod airs;
mod documents;
mod fogs;
mod games;
mod gradients;
mod hands;
mod looks;
mod moments;
mod pictures;
mod pieces;

fn keyed(keys: &[(f64, f32)]) -> Number {
    Number::Curve(Curve::new(keys.iter().map(|&(at, v)| Key::new(at, v)).collect()).expect("keys"))
}

/// A sky of one colour with nothing in it.
fn plain(colour: Vec3) -> Sky {
    let c = || colour.into();
    let backdrop =
        Gradient { top: c(), stops: Vec::new(), horizon: c(), below: c(), darkens: 0.0.into(), ..Gradient::default() };
    let mut sky = Sky { backdrop: Backdrop::Gradient(backdrop), layers: Vec::new(), ..Sky::default() };
    sky.sun.glow = 0.0.into();
    sky
}

fn bright(c: Vec3) -> f32 {
    (c[0] + c[1] + c[2]) / 3.0
}

fn near(a: Vec3, b: Vec3, by: f32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
}

/// Two ways are the same within so many degrees.
fn same_way(a: Vec3, b: Vec3, degrees: f32) {
    assert!(apart(a, b) <= degrees, "{a:?} and {b:?} are {} degrees apart", apart(a, b));
}
