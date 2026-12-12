//! The sky's shape for the atmosphere: the live sky's radiance as quadratic
//! SH ([`SkyShape`]), the cone means and the sky words the sky term and the
//! atmosphere's tests read (docs/engine/native-render/lighting/atmosphere.md).
//! No bake and no solver reads it.

/// A sky visibility word (dynamic-live-gi.md, "Sky light"): the bent
/// direction `bent` (world frame, its length the share of the open rays
/// that agree with it) as three snorm8, and the openness `open` (the
/// cosine-weighted share of rays that leave the level) as unorm8.
pub fn sky_word(bent: [f32; 3], open: f32) -> u32 {
    let b = bent.map(|v| u32::from(level_packs::lightmap_bundle::snorm8_pack(v) as u8));
    let o = (open.clamp(0.0, 1.0) * 255.0).round() as u32;
    b[0] | b[1] << 8 | b[2] << 16 | o << 24
}

/// A sky word's openness, 0 to 1.
pub fn openness(word: u32) -> f32 {
    (word >> 24) as f32 / 255.0
}

/// The share of the open sky a point with none in view still takes (the
/// underside of an overhang, a ledge's shade): the sky reaches it round the
/// rock and by the rock's own bounce, which the gathers lose where a surfel's
/// cell sits under the surface (dead surfels) and the sky senders are
/// left out. Retail's shade there is lit rock. A **Guess**; `live_bounce.wgsl`
/// carries the same number (`SKY_OCCLUDED`).
pub const SKY_OCCLUDED: f32 = 0.25;

/// A sky word's openness for the sky term: [`openness`] held at
/// [`SKY_OCCLUDED`] or over. A cluster with no sky has a black `C`, so
/// sealed rooms stay dark.
pub fn sky_open(word: u32) -> f32 {
    openness(word).max(SKY_OCCLUDED)
}

/// A sky word's bent direction.
pub fn bent(word: u32) -> [f32; 3] {
    [0, 8, 16].map(|s| level_packs::lightmap_bundle::snorm8_unpack(((word >> s) & 0xff) as u8 as i8))
}

/// A normal word: the unit vector `n` (world frame) as three snorm8 in the
/// low bytes and 127 in the top one, so an `Rgba8Snorm` texel of it reads

/// Luminance of linear RGB (Rec. 709).
pub fn luminance(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}



/// The live sky (dynamic-live-gi.md, "Sky light"): the atmosphere's
/// radiance as quadratic SH a channel (`native_render::atmosphere`), what
/// an open floor saw of it at the authored sun, the clouds' dimming and
/// the sun's colour change. A cluster's fitted sky `C` stays the colour:
/// the shape only moves it with the sun, the bent direction and the cone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyShape {
    /// The live sky's radiance, SH order 2 (9 coefficients, the band
    /// order of [`sh9`]) a channel: `(1 - a) M + a M_ref * mean(M) /
    /// mean(M_ref)`, `a` `sky.authored`.
    pub sh: [[f32; 3]; 9],
    /// The mean radiance over the upper hemisphere at the authored sun:
    /// what the fitted sky `C` stands for. An open floor at the authored
    /// sun gathers `C` exactly.
    pub reference: [f32; 3],
    /// `sky.cloud * cover`, 0 to 1: the sky term's dimming, pulled to grey
    /// by the same share.
    pub cloud: f32,
    /// `k' / k`: the sun's colour through the atmosphere at its live
    /// elevation over that at the authored one, faded out below the
    /// horizon.
    pub sun: [f32; 3],
}

impl SkyShape {
    /// The shape that draws as slice 1: a uniform sky, no cloud, the
    /// fitted sun.
    pub fn flat() -> Self {
        let mut sh = [[0.0; 3]; 9];
        sh[0] = [1.0 / SH_Y00; 3];
        Self { sh, reference: [1.0; 3], cloud: 0.0, sun: [1.0; 3] }
    }
}

/// `Y00`, the constant band of the real SH basis.
pub const SH_Y00: f32 = 0.282_094_8;

/// The real SH basis to order 2 at unit direction `d`: `Y00`, `Y1-1`,
/// `Y10`, `Y11`, `Y2-2`, `Y2-1`, `Y20`, `Y21`, `Y22` (Ramamoorthi and
/// Hanrahan's order).
pub fn sh9(d: [f32; 3]) -> [f32; 9] {
    let [x, y, z] = d;
    [
        SH_Y00,
        0.488_602_5 * y,
        0.488_602_5 * z,
        0.488_602_5 * x,
        1.092_548_4 * x * y,
        1.092_548_4 * y * z,
        0.315_391_57 * (3.0 * z * z - 1.0),
        1.092_548_4 * x * z,
        0.546_274_2 * (x * x - y * y),
    ]
}

/// The cosine of the half angle of the cone a texel of openness `o` sees
/// the sky through: the cone whose cosine-weighted share of a hemisphere
/// is `o` (`sin^2` of the half angle), held off a point so its mean stays
/// finite.
pub fn cone_cos(o: f32) -> f32 {
    (1.0 - o.clamp(0.0, 1.0)).sqrt().min(0.999)
}

/// The mean of the SH radiance `sh` over the cone of half-angle cosine
/// `c` round unit direction `d` (Funk-Hecke: band `l` scales by
/// `2 pi * integral of P_l over c..1`), held at zero or more.
pub fn cone_mean(sh: &[[f32; 3]; 9], d: [f32; 3], c: f32) -> [f32; 3] {
    let y = sh9(d);
    let pi = std::f32::consts::PI;
    let band = [2.0 * pi * (1.0 - c), pi * (1.0 - c * c), pi * c * (1.0 - c * c)];
    let solid = 2.0 * pi * (1.0 - c);
    std::array::from_fn(|ch| {
        let mut v = 0.0;
        for (i, yi) in y.iter().enumerate() {
            let l = if i == 0 { 0 } else if i < 4 { 1 } else { 2 };
            v += band[l] * sh[i][ch] * yi;
        }
        (v / solid.max(1e-6)).max(0.0)
    })
}

/// The sky term's scale at a texel or surfel of sky word `word` under
/// `shape`, a channel: the live sky's mean through the bent cone over the
/// authored sky's open-floor mean, dimmed and greyed by the clouds. 1 on
/// an open floor at the authored sun with no cloud; `[1; 3]` with no shape.
pub fn sky_scale(shape: Option<&SkyShape>, word: u32) -> [f32; 3] {
    let Some(s) = shape else { return [1.0; 3] };
    let o = sky_open(word);
    let b = bent(word);
    let len = (b[0] * b[0] + b[1] * b[1] + b[2] * b[2]).sqrt();
    let d = if len > 1e-3 { b.map(|v| v / len) } else { [0.0, 0.0, 1.0] };
    let mean = cone_mean(&s.sh, d, cone_cos(o));
    let r: [f32; 3] = std::array::from_fn(|c| if s.reference[c] > 1e-6 { mean[c] / s.reference[c] } else { 0.0 });
    let w = s.cloud.clamp(0.0, 1.0);
    let grey = luminance(r);
    r.map(|v| (v + (grey - v) * w) * (1.0 - w))
}

/// The open sky's change, as one number: the luminance of [`sky_scale`]
/// for an open floor. The fill follows it in the open
/// (`mix(1, gi.sky * sky_now / sky_ref, o)`); 1 with no shape.
pub fn open_sky(shape: Option<&SkyShape>) -> f32 {
    luminance(sky_scale(shape, sky_word([0.0, 0.0, 1.0], 1.0)))
}

