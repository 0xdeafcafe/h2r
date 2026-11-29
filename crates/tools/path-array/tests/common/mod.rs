#![allow(dead_code)]

use path_array::Vec3;

pub fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn dist(a: Vec3, b: Vec3) -> f64 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    dot(d, d).sqrt()
}

pub fn near(a: Vec3, b: Vec3, tol: f64) -> bool {
    dist(a, b) <= tol
}

pub fn assert_near(a: Vec3, b: Vec3, tol: f64) {
    assert!(near(a, b, tol), "{a:?} is not within {tol} of {b:?}");
}

pub fn assert_unit_frame(forward: Vec3, up: Vec3) {
    assert!(
        (dot(forward, forward) - 1.0).abs() < 1e-9,
        "forward {forward:?}"
    );
    assert!((dot(up, up) - 1.0).abs() < 1e-9, "up {up:?}");
    assert!(
        dot(forward, up).abs() < 1e-9,
        "forward {forward:?} up {up:?}"
    );
}
