//! Turns: quaternions `[x, y, z, w]`, composed as the engine does
//! ([`hamilton`]).

pub use tags::anim_sample::hamilton;

/// No turn.
pub const IDENTITY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// The turn back.
pub fn conj([x, y, z, w]: [f32; 4]) -> [f32; 4] {
    [-x, -y, -z, w]
}

/// `q` at length 1, or no turn when it has none.
pub fn unit(q: [f32; 4]) -> [f32; 4] {
    let l = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if l > 1e-12 && l.is_finite() { q.map(|v| v / l) } else { IDENTITY }
}

/// `v` turned by `q`.
pub fn rotate(q: [f32; 4], [x, y, z]: [f32; 3]) -> [f32; 3] {
    let [a, b, c, _] = hamilton(hamilton(q, [x, y, z, 0.0]), conj(q));
    [a, b, c]
}
