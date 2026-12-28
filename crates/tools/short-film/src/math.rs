use crate::{Place, Vec3};

pub(crate) fn add(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i])
}
pub(crate) fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}
pub(crate) fn scale(v: Vec3, amount: f64) -> Vec3 {
    v.map(|axis| axis * amount)
}
pub(crate) fn mix(a: Vec3, b: Vec3, amount: f64) -> Vec3 {
    add(a, scale(sub(b, a), amount))
}
pub(crate) fn dot(a: Vec3, b: Vec3) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}
pub(crate) fn cross(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
}
pub(crate) fn length(v: Vec3) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}
pub(crate) fn distance(a: Vec3, b: Vec3) -> f64 {
    length(sub(a, b))
}
pub(crate) fn unit(v: Vec3, otherwise: Vec3) -> Vec3 {
    let n = length(v);
    if n > 1e-9 {
        scale(v, n.recip())
    } else {
        otherwise
    }
}
pub(crate) fn at(place: Place, [x, y, z]: Vec3) -> Vec3 {
    let (sin, cos) = place.facing.sin_cos();
    add(place.position, [cos * x - sin * y, sin * x + cos * y, z])
}
