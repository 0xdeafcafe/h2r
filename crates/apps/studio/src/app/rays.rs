//! Where the pointer's ray is beside a line and on a level plane: what a
//! tool drags along an axis, or over the ground, goes by.
use scenario_edit::geometry::{Ray, Vec3};

/// Where along the line through `point` along `dir` (a unit vector) `ray`
/// passes nearest, or `None` when they run parallel.
pub fn axis_param(ray: &Ray, point: Vec3, dir: Vec3) -> Option<f32> {
    let dot = |a: Vec3, b: Vec3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let w0 = [point[0] - ray.origin[0], point[1] - ray.origin[1], point[2] - ray.origin[2]];
    let (a, b, c) = (dot(dir, dir), dot(dir, ray.dir), dot(ray.dir, ray.dir));
    let (d, e) = (dot(dir, w0), dot(ray.dir, w0));
    let denom = a * c - b * b;
    (denom.abs() > 1e-6).then(|| (b * e - c * d) / denom)
}

/// Where `ray` meets the horizontal plane at height `z`, if it does ahead of it.
pub fn ground_hit(ray: &Ray, z: f32) -> Option<Vec3> {
    if ray.dir[2].abs() < 1e-6 {
        return None;
    }
    let t = (z - ray.origin[2]) / ray.dir[2];
    (t > 0.0).then(|| {
        [
            ray.origin[0] + t * ray.dir[0],
            ray.origin[1] + t * ray.dir[1],
            z,
        ]
    })
}
