//! Water displacement at a game tick, shared by buoyancy queries and drawing.

/// Game ticks a second (the sim's fixed rate).
pub const TICKS_PER_SECOND: u32 = 30;

/// The water's clock at game tick `tick`, in seconds: the same tick is
/// the same time on every peer, a paused game's tick does not move, and a
/// replay's tick is the recorded one.
pub fn game_seconds(tick: u32) -> f32 {
    (f64::from(tick) / f64::from(TICKS_PER_SECOND)) as f32
}

/// A wave map's texel `t` (0..1) as the signed value it stands for:
/// `t * range - range / 2`.
pub fn signed(t: f32, range: f32) -> f32 {
    t * range - 0.5 * range
}

/// One displacement fetch's three values: the texel's green on the
/// forward axis (range y), red on the side axis (range x), blue up
/// (range z), as the vertex microcode routes them.
pub fn displacement_texel(texel: [f32; 3], range: [f32; 3]) -> [f32; 3] {
    [signed(texel[1], range[1]), signed(texel[0], range[0]), signed(texel[2], range[2])]
}

/// The inputs of a vertex's displacement.
#[derive(Clone, Copy, Debug)]
pub struct Wave {
    /// The main and aux fetches' values ([`displacement_texel`]).
    pub main: [f32; 3],
    pub aux: [f32; 3],
    /// `wave_height`, `wave_height_aux`.
    pub heights: [f32; 2],
    /// The displacement array's scale (x, y).
    pub scale: [f32; 2],
    /// The vertex's wave amplitude (its water value 0).
    pub amplitude: f32,
    /// The global shape's height and choppiness factors (1, 1 for none).
    pub shape: [f32; 2],
    /// `choppiness_forward`, `_backward`, `_side`.
    pub chop: [f32; 3],
}

/// How far a vertex moves along its tangent, its side (minus its
/// binormal) and its normal: the main and aux waves summed by their
/// heights, over the square root of the absolute UV scale product, times the
/// amplitude; forward chopped by the backward choppiness where it leans
/// back (>= 0) and the forward where it leans ahead, side by the side
/// choppiness, both by the shape's choppiness; up by the shape's height.
pub fn displace(w: &Wave) -> [f32; 3] {
    let area = (w.scale[0] * w.scale[1]).abs();
    if area == 0.0 {
        return [0.0; 3];
    }
    let k = w.amplitude / area.sqrt();
    let d: [f32; 3] = std::array::from_fn(|i| (w.main[i] * w.heights[0] + w.aux[i] * w.heights[1]) * k);
    let forward = d[0] * if d[0] >= 0.0 { w.chop[1] } else { w.chop[0] } * w.shape[1];
    let side = d[1] * w.chop[2] * w.shape[1];
    [forward, side, d[2] * w.shape[0]]
}
