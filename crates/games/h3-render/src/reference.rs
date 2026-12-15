//! The standard, terrain and halogram families' pixel maths as plain Rust, what
//! `standard.wgsl` is checked against (docs/games/h3/materials.md, "The
//! standard family", "The terrain family").

use level_packs::lightmap_bundle::Sample;
use level_packs::texture_pack::Curve;

/// The detail map's multiplier, the albedo entry point's `c255.z`
/// (materials.md, "The standard family").
pub const DETAIL_MULTIPLIER: f32 = 4.59479;

/// The texture fetch's curve: a stored colour to linear.
pub fn degamma(c: [f32; 3], curve: Curve) -> [f32; 3] {
    c.map(|v| match curve {
        Curve::Linear => v,
        Curve::Gamma2 => v * v,
        Curve::Srgb if v <= 0.04045 => v / 12.92,
        Curve::Srgb => ((v + 0.055) / 1.055).powf(2.4),
    })
}

/// One layer's inputs at a pixel.
#[derive(Clone, Debug, PartialEq)]
pub struct PixelLayer {
    /// The base and detail maps' texels, as stored (0..1).
    pub base: [f32; 3],
    pub detail: [f32; 3],
    /// The base and detail maps' curves.
    pub curves: [Curve; 2],
    /// The bump map's texel (`x`, `y` as stored, 0..1), when drawn.
    pub bump: Option<[f32; 2]>,
    pub diffuse_coefficient: f32,
    /// The layer draws (a terrain's `off` material does not).
    pub drawn: bool,
}

/// The inputs of one pixel.
#[derive(Clone, Debug, PartialEq)]
pub struct Pixel {
    /// One layer (the standard family) or up to four (the terrain).
    pub layers: Vec<PixelLayer>,
    /// The terrain's blend map texel (red, green, blue, alpha), as stored;
    /// `None` for the standard family.
    pub blend: Option<[f32; 4]>,
    /// The interpolated normal, binormal and tangent (world space).
    pub frame: [[f32; 3]; 3],
    /// The SH lightmap texel.
    pub light: Sample,
    pub albedo_color: [f32; 3],
    /// `g_exposure.x` and `g_alt_exposure.x`.
    pub exposure: f32,
    pub alt_exposure: f32,
    pub self_illum: Option<PixelSelfIllum>,
    /// The standard family's albedo option and its second map's texel.
    pub albedo: PixelAlbedo,
}

/// The standard family's albedo option at a pixel.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum PixelAlbedo {
    #[default]
    Default,
    ConstantColor,
    /// `detail_map2`'s texel as stored, and its curve.
    TwoDetail { detail2: [f32; 3], curve: Curve },
    /// `color_mask_map`'s texel as stored, its curve, `albedo_color2`,
    /// `albedo_color3` and `neutral_gray`.
    ColorMask { mask: [f32; 3], curve: Curve, colors: [[f32; 3]; 3] },
    /// `change_color_map`'s texel as stored, its curve, and the object's
    /// primary and secondary change colours.
    TwoChangeColor { mask: [f32; 3], curve: Curve, colors: [[f32; 3]; 2] },
    /// `change_color_map`'s texel as stored (red, green, blue through its
    /// curve, alpha linear), its curve, and the object's primary,
    /// secondary, tertiary and quaternary change colours.
    FourChangeColor { mask: [f32; 4], curve: Curve, colors: ChangeColours },
}

/// An object's four change colours (primary, secondary, tertiary,
/// quaternary), linear, as Halo 2 gives its own objects' shaders: the
/// object's render-state record's colour slots 0 to 3
/// (`scene_extract::layout::object_lighting::change_colours`;
/// docs/games/h3/materials.md, "Change colours").
pub type ChangeColours = [[f32; 3]; 4];

/// The change colours of a part with no object (a structure part's):
/// white, which leaves base times detail untinted.
pub const WHITE_CHANGE_COLOURS: ChangeColours = [[1.0; 3]; 4];

/// The alpha test's reference: an alpha test map texel below it is not
/// drawn. Xenos tests in the render state, not the shader, and the state
/// is not read (**S**: 0.5).
pub const ALPHA_REFERENCE: f32 = 0.5;

/// The albedo of `base_detail` (the layers' base times detail, linear) by
/// option, from each option's albedo entry point:
/// - default: `* 4.59479 * albedo_color`;
/// - constant_color: `albedo_color` alone (`max oC0.xyz, c98, c98`);
/// - two_detail: `* detail_map2 * 21.112095` (4.59479 squared, `c255.x`),
///   no `albedo_color`;
/// - color_mask: `* 4.59479 * product over k of (mask_k * color_k /
///   neutral_gray + 1 - mask_k)`, `color_k` `albedo_color`,
///   `albedo_color2`, `albedo_color3`;
/// - two_change_color: `* 4.59479 * (cc.r * primary + 1 - cc.r) * (cc.g *
///   secondary + 1 - cc.g)`, `cc` the change colour map, no
///   `albedo_color` (`mad r6.xyz, r4.x, c235, 1 - r4.x`; `mul r4.yzw,
///   r4.y, c100`, `add r4, 1 - r4.y, r4`);
/// - four_change_color: the same with all four, `cc.r` primary (`c235`),
///   `cc.g` secondary (`c100`), `cc.b` tertiary (`c101`), `cc.a`
///   quaternary (`c102`), the map's alpha linear (mp_cobra's albedo,
///   slots 19 to 31).
pub fn albedo(option: &PixelAlbedo, base_detail: [f32; 3], albedo_color: [f32; 3]) -> [f32; 3] {
    match option {
        PixelAlbedo::Default => std::array::from_fn(|c| base_detail[c] * DETAIL_MULTIPLIER * albedo_color[c]),
        PixelAlbedo::ConstantColor => albedo_color,
        PixelAlbedo::TwoDetail { detail2, curve } => {
            let d = degamma(*detail2, *curve);
            std::array::from_fn(|c| base_detail[c] * d[c] * DETAIL_MULTIPLIER * DETAIL_MULTIPLIER)
        }
        PixelAlbedo::ColorMask { mask, curve, colors } => {
            let m = degamma(*mask, *curve);
            let [c2, c3, gray] = *colors;
            let tint = |c: usize| {
                [albedo_color, c2, c3].iter().enumerate().map(|(k, col)| m[k] * col[c] / gray[c] + 1.0 - m[k]).product::<f32>()
            };
            std::array::from_fn(|c| base_detail[c] * DETAIL_MULTIPLIER * tint(c))
        }
        PixelAlbedo::TwoChangeColor { mask, curve, colors } => {
            let m = degamma(*mask, *curve);
            let [primary, secondary] = *colors;
            std::array::from_fn(|c| {
                base_detail[c] * DETAIL_MULTIPLIER * (m[0] * primary[c] + 1.0 - m[0]) * (m[1] * secondary[c] + 1.0 - m[1])
            })
        }
        PixelAlbedo::FourChangeColor { mask, curve, colors } => {
            let rgb = degamma([mask[0], mask[1], mask[2]], *curve);
            let m = [rgb[0], rgb[1], rgb[2], mask[3]];
            std::array::from_fn(|c| base_detail[c] * DETAIL_MULTIPLIER * (0..4).map(|k| m[k] * colors[k][c] + 1.0 - m[k]).product::<f32>())
        }
    }
}

/// The albedo and alpha of the options that mix their detail maps
/// (`detail_blend`, `two_detail_overlay`, `two_detail_black_point`,
/// `three_detail_blend`), from their albedo entry points; `b` the base
/// map, `d1`, `d2`, `d3` the detail maps (`detail_map`, `detail_map2`,
/// then `detail_map_overlay` or `detail_map3`), colours linear, alphas
/// as stored. `None` for another option.
/// - detail_blend: `b * 4.59479 * lerp(d1, d2, b.a)`, alpha
///   `lerp(d1.a, d2.a, b.a)`;
/// - two_detail_overlay: `b * 21.112095 * lerp(d1, d2, b.a) * d3`, alpha
///   `lerp(d1.a, d2.a, b.a) * d3.a`;
/// - two_detail_black_point: `b * d1 * d2 * 21.112095`, alpha the black
///   point `b.a` applied to `a = d1.a * d2.a`:
///   `(1 + b.a) / 2 * saturate((a - b.a) / ((1 - b.a) / 2)) +
///   saturate(a - (1 + b.a) / 2)`;
/// - three_detail_blend: `b * 4.59479 * lerp(lerp(d1, d2, saturate(2 b.a)),
///   d3, saturate(2 b.a - 1))`, alpha 1.
pub fn detail_albedo(option: h3_tags::shader::Albedo, b: [f32; 4], d1: [f32; 4], d2: [f32; 4], d3: [f32; 4]) -> Option<([f32; 3], f32)> {
    use h3_tags::shader::Albedo;
    let k = DETAIL_MULTIPLIER;
    let lerp = |x: f32, y: f32, t: f32| x + (y - x) * t;
    let sat = |x: f32| x.clamp(0.0, 1.0);
    let mixed: [f32; 4] = std::array::from_fn(|c| lerp(d1[c], d2[c], b[3]));
    Some(match option {
        Albedo::DetailBlend => (std::array::from_fn(|c| b[c] * k * mixed[c]), mixed[3]),
        Albedo::TwoDetailOverlay => (std::array::from_fn(|c| b[c] * k * k * mixed[c] * d3[c]), mixed[3] * d3[3]),
        Albedo::TwoDetailBlackPoint => {
            let a = d1[3] * d2[3];
            let half_up = 0.5 * (1.0 + b[3]);
            let ramp = sat((a - b[3]) / (0.5 * (1.0 - b[3])).max(1e-6));
            (std::array::from_fn(|c| b[c] * k * k * d1[c] * d2[c]), half_up * ramp + sat(a - half_up))
        }
        Albedo::ThreeDetailBlend => {
            let (t1, t2) = (sat(2.0 * b[3]), sat(2.0 * b[3] - 1.0));
            (std::array::from_fn(|c| b[c] * k * lerp(lerp(d1[c], d2[c], t1), d3[c], t2)), 1.0)
        }
        _ => return None,
    })
}

/// A decal's albedo and alpha for the options only `rmd ` has, from its
/// `default` pixel shaders (docs/games/h3/materials.md, "The decal
/// family"); `base` the base map's texel and `map` the change colour map's,
/// colours linear (the maps through their curves), `None` for another
/// option.
/// - change_color (`mp_personal_decals`): `(m.r p + 1 - m.r) (m.g s + 1 -
///   m.g) (m.b t + 1 - m.b)` for the primary, secondary and tertiary
///   change colours, alpha `m.a`;
/// - tinting=fully_modulated (`elite_inscriptions`): `b * lerp(tint, 1,
///   |b| / sqrt 3) * intensity`, alpha `b.a`.
pub fn decal_albedo(
    option: h3_tags::shader::Albedo,
    base: [f32; 4],
    map: [f32; 4],
    tint: [f32; 3],
    intensity: f32,
    colours: &ChangeColours,
) -> Option<([f32; 3], f32)> {
    use h3_tags::shader::Albedo;
    match option {
        Albedo::DecalChangeColor => {
            let mix = |k: usize| std::array::from_fn::<f32, 3, _>(|c| map[k] * colours[k][c] + 1.0 - map[k]);
            let (p, s, t) = (mix(0), mix(1), mix(2));
            Some((std::array::from_fn(|c| p[c] * s[c] * t[c]), map[3]))
        }
        Albedo::DecalFullyModulated => {
            let len = (base[0] * base[0] + base[1] * base[1] + base[2] * base[2]).sqrt() / 3f32.sqrt();
            Some((std::array::from_fn(|c| base[c] * (tint[c] + (1.0 - tint[c]) * len) * intensity), base[3]))
        }
        _ => None,
    }
}

/// A standard material's self-illumination inputs at a pixel.
#[derive(Clone, Debug, PartialEq)]
pub struct PixelSelfIllum {
    /// The map's and the detail map's texels, as stored, and their curves;
    /// `simple` reads no detail (`None`).
    pub map: [f32; 3],
    pub detail: Option<[f32; 3]>,
    pub curves: [Curve; 2],
    pub color: [f32; 3],
    pub intensity: f32,
    /// `self_illum_times_diffuse`: its `primary_change_color_blend` and
    /// the object's primary change colour; `None` for the other options.
    pub times_diffuse: Option<(f32, [f32; 3])>,
}

/// `g_alt_exposure.x`, the self-illumination's own exposure before
/// `g_exposure`, for a level whose camera settings do not give it
/// (`h3::world::alt_exposure`): 1, the lit colour's exposure.
pub const ALT_EXPOSURE: f32 = 1.0;

/// The self-illumination's colour, linear, before the exposure:
/// static_per_pixel's `map * (detail * 4.59479) * self_illum_color *
/// self_illum_intensity * g_alt_exposure.x` (`illum_detail`; `simple`
/// has no detail). `self_illum_times_diffuse` (the Spartan's `lights`,
/// static_sh slots 77 to 88) is
/// `map * lerp(albedo, 1, t) * lerp(self_illum_color, primary, blend) *
/// self_illum_intensity * g_alt_exposure.x`, `t = max(10 map.g - 9, 0)`
/// (`mad r0.x, r1.y, c254.z, c253.x`, `max r1.w, r0.x, 0`), `albedo` the
/// albedo entry point's.
pub fn self_illumination(s: &PixelSelfIllum, albedo: [f32; 3], alt_exposure: f32) -> [f32; 3] {
    let map = degamma(s.map, s.curves[0]);
    if let Some((blend, primary)) = s.times_diffuse {
        let t = (10.0 * map[1] - 9.0).max(0.0);
        return std::array::from_fn(|c| {
            let tint = s.color[c] * (1.0 - blend) + primary[c] * blend;
            map[c] * ((1.0 - t) * albedo[c] + t) * tint * s.intensity * alt_exposure
        });
    }
    let detail = s.detail.map_or([1.0; 3], |d| degamma(d, s.curves[1]).map(|x| x * DETAIL_MULTIPLIER));
    std::array::from_fn(|c| map[c] * detail[c] * s.color[c] * s.intensity * alt_exposure)
}

/// `self_illumination=from_diffuse`'s colour, linear, before the exposure:
/// the albedo entry point's colour times `self_illum_color` times
/// `self_illum_intensity` times `g_alt_exposure.x` (static_per_pixel of the
/// Chill sun ring: `mul r0.xyz, r0, c100`, `c235.x`, `c12.x` after the
/// albedo's `mul c98`). It reads no map of its own.
pub fn from_diffuse(albedo: [f32; 3], color: [f32; 3], intensity: f32, alt_exposure: f32) -> [f32; 3] {
    std::array::from_fn(|c| albedo[c] * color[c] * intensity * alt_exposure)
}

/// `x^y` as the microcode takes it, `exp2(y log2 |x|)` (`log`, `mul`,
/// `exp`): 0 at 0.
fn pow_abs(x: f32, y: f32) -> f32 {
    if x == 0.0 { 0.0 } else { (y * x.abs().log2()).exp2() }
}

/// `self_illumination=plasma`'s colour, linear, before the exposure
/// (docs/games/h3/materials.md, "Self-illumination options"; static_per_pixel
/// of a plasma set): with `d = 1 - |noise_a - noise_b|` (the noise maps'
/// red) and `P_t = d^thinness_t` for the medium, wide and sharp bands,
/// `mask * intensity * g_alt_exposure.x * (wide.rgb wide.a (P_wide -
/// P_medium) + sharp.rgb sharp.a P_sharp + medium.rgb medium.a (P_medium -
/// P_sharp))`. `colors` and `thinness` are in the order medium, wide,
/// sharp; `mask` is the alpha mask map's alpha.
pub fn plasma(noise_a: f32, noise_b: f32, mask: f32, colors: [[f32; 4]; 3], thinness: [f32; 3], intensity: f32, alt_exposure: f32) -> [f32; 3] {
    let d = 1.0 - (noise_a - noise_b).abs();
    let [medium, wide, sharp] = thinness.map(|t| pow_abs(d, t));
    std::array::from_fn(|c| {
        let [cm, cw, cs] = colors.map(|k| k[c] * k[3]);
        (cw * (wide - medium) + cs * sharp + cm * (medium - sharp)) * mask * intensity * alt_exposure
    })
}

/// `self_illumination=3_channel_self_illum`'s colour, linear, before the
/// exposure: the map's red, green and blue each weigh a colour (its rgb
/// times its alpha), `channels` the three in order, times the intensity
/// and `g_alt_exposure.x`.
pub fn three_channel(map: [f32; 3], channels: [[f32; 4]; 3], intensity: f32, alt_exposure: f32) -> [f32; 3] {
    std::array::from_fn(|c| (0..3).map(|k| map[k] * channels[k][3] * channels[k][c]).sum::<f32>() * intensity * alt_exposure)
}

/// The per-layer step of `self_illumination=multilayer_additive`, in the
/// map's space: `(aspect xs (V.T), ys (V.B)) layer_depth / (4 groups)`,
/// `scale` the map's transform `(xs, ys)`, `to_eye_tangent` and
/// `to_eye_binormal` the unit view vector's tangent and binormal parts.
pub fn multilayer_step(scale: [f32; 2], to_eye_tangent: f32, to_eye_binormal: f32, aspect: f32, depth: f32, groups: f32) -> [f32; 2] {
    let total = (4.0 * groups).max(1.0);
    [aspect * scale[0] * to_eye_tangent * depth / total, scale[1] * to_eye_binormal * depth / total]
}

/// `self_illumination=multilayer_additive`'s colour, linear, before the
/// exposure: `layers` the map's texels (linear) at `uv - k step`, `k` from
/// 0; summed with weight `depth_darken^k`, over the layer count, to the
/// power `layer_contrast`, times `self_illum_color`, the intensity and
/// `g_alt_exposure.x`.
pub fn multilayer(layers: &[[f32; 3]], darken: f32, contrast: f32, color: [f32; 3], intensity: f32, alt_exposure: f32) -> [f32; 3] {
    let total = (layers.len() as f32).max(1.0);
    std::array::from_fn(|c| {
        let sum: f32 = layers.iter().enumerate().map(|(k, t)| t[c] * darken.powi(k as i32)).sum();
        pow_abs(sum / total, contrast) * color[c] * intensity * alt_exposure
    })
}

/// An animated parameter (`SelfIllum::animation`) at `time` seconds:
/// `from` to `to` over `period`, looping; `still` for a period of 0
/// (`standard.wgsl`'s `h3_ramp`).
pub fn ramp(r: [f32; 3], time: f32, still: f32) -> f32 {
    if r[2] <= 0.0 {
        return still;
    }
    let f = (time / r[2]).fract();
    r[0] + (r[1] - r[0]) * f
}

/// The tone curve's white, `W`: the `f32` at default.xex 0x82737658
/// (1.0), a rasterizer global that also scales the exposure (0x8216bce0)
/// and the bloom threshold (0x82184298).
pub const TONE_WHITE: f32 = 1.0;

/// `tone_curve_constants` (final_composite's pixel c3) as default.xex
/// 0x82186130 sets them with the curve on (the byte at 0x82737655, 1):
/// `k = 1.4938016 / W` (the `f32` at 0x82000b3c), then `(W, k *
/// 1.0041494, 0, k^3 * -0.15)` (0x82000b50, 0x82000b54; the 0 at
/// 0x8202251c). With `W = 1`: `(1, 1.5, 0, -0.5)`.
pub fn tone_curve_constants(white: f32) -> [f32; 4] {
    let k = f32::from_bits(0x3fbf_34e4) / white;
    [f32::from_bits(0x3fbf_34e4) / k, k * f32::from_bits(0x3f80_87f8), 0.0, k * k * k * f32::from_bits(0xbe19_999a)]
}

/// final_composite's tone curve on one linear channel (slots 17 to 20):
/// `x = min(x, c.x)`, then `x * (c.y + x * (c.z + x * c.w))`. With
/// [`TONE_WHITE`] it is `1.5 x - 0.5 x^3`: slope 1.5 at black (the
/// inverse of the exposure's 0.66943), flat at white.
pub fn tone(x: f32) -> f32 {
    let c = tone_curve_constants(TONE_WHITE);
    let x = x.min(c[0]);
    x * (c[1] + x * (c[2] + x * c[3]))
}

/// One channel from the material's lit, exposed colour to Halo 2's frame,
/// as retail takes it to the screen with no bloom and no screen effect
/// (docs/games/h3/materials.md, "To the screen"): the LDR target holds
/// it clamped to 0..1 (8 bits, gamma 2 under `ldr_gamma2`);
/// final_composite reads it back linear, applies [`tone`], and the frame
/// holds the result gamma 2 (`sqrt`) as the LDR target does.
pub fn to_screen(exposed: f32) -> f32 {
    tone(exposed.max(0.0).min(1.0)).sqrt()
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 0.0 { v.map(|x| x / l) } else { v }
}

/// A layer's tangent-space normal: the bump map's (`z` rebuilt), or up.
pub fn tangent_normal(bump: Option<[f32; 2]>) -> [f32; 3] {
    let Some([x, y]) = bump else { return [0.0, 0.0, 1.0] };
    let (x, y) = (2.0 * x - 1.0, 2.0 * y - 1.0);
    [x, y, (1.0 - x * x - y * y).clamp(0.0, 1.0).sqrt()]
}

/// `bump_mapping=detail`'s tangent-space normal (`standard.wgsl`'s
/// `h3_detail_normal`; the albedo entry point of `rmsh` with
/// `bump_mapping=detail`, `dp2add`/`min`/`rsq`/`sqrt`/`mad`): the bump and
/// detail bump taps (stored 0 to 1) as signed xy; each xy is scaled by
/// `rsq(max(|xy|^2, 1))`, the bump's z is `sqrt(1 - min(|xy|^2, 1))` times
/// its scale, the two xys add, and the three renormalise.
pub fn detail_bump_normal(bump: [f32; 2], detail: [f32; 2]) -> [f32; 3] {
    let signed = |t: [f32; 2]| [2.0 * t[0] - 1.0, 2.0 * t[1] - 1.0];
    let (b, d) = (signed(bump), signed(detail));
    let (bb, dd) = (b[0] * b[0] + b[1] * b[1], d[0] * d[0] + d[1] * d[1]);
    let (sb, sd) = (1.0 / bb.max(1.0).sqrt(), 1.0 / dd.max(1.0).sqrt());
    let z = (1.0 - bb.min(1.0)).sqrt() * sb;
    normalize([b[0] * sb + d[0] * sd, b[1] * sb + d[1] * sd, z])
}

/// `parallax=simple` or `interpolated`: the texture coordinates the albedo
/// entry point reads its maps at (`standard.wgsl`'s `h3_parallax_uv`).
/// `xf` is the height map's transform (scale x, y, offset x, y), `scale`
/// `height_scale`, `to_eye` the unit vector to the eye along the tangent,
/// binormal and normal, `height` the height map's green at a point of its
/// own space.
pub fn parallax_uv(interpolated: bool, uv: [f32; 2], xf: [f32; 4], scale: f32, to_eye: [f32; 3], height: impl Fn([f32; 2]) -> f32) -> [f32; 2] {
    let [vt, vb, vn] = to_eye;
    let p0 = [uv[0] * xf[0] + xf[2], uv[1] * xf[1] + xf[3]];
    let s0 = scale * (height(p0) - 0.5);
    let offs = [s0 * vt, s0 * vb];
    if !interpolated {
        return [uv[0] + offs[0] / xf[0], uv[1] + offs[1] / xf[1]];
    }
    let p1 = [p0[0] + offs[0], p0[1] + offs[1]];
    let s1 = scale * (height(p1) - 0.5);
    let (a, b) = (s0 - s0 * vn, s1 - s0 * vn);
    let sign = |x: f32| i32::from(x > 0.0) - i32::from(x < 0.0);
    let p = if sign(a) == sign(b) {
        [p1[0] + b * vt, p1[1] + b * vb]
    } else {
        let t = s0 / (s0 * vn - s1 + s0);
        [p0[0] + t * offs[0], p0[1] + t * offs[1]]
    };
    [(p[0] - xf[2]) / xf[0], (p[1] - xf[3]) / xf[1]]
}

/// The layers' weights: the standard family's one layer whole; the
/// terrain's blend texel's red, green, blue and alpha (layer 0, 1, 2, 3)
/// over their sum across the drawn layers (`rmtr` albedo: `dp4` of the
/// blend with 1 for four layers, `dp3` of the drawn three, `adds` of red
/// and green for two, then `rcp`). Where they sum to 0 retail's `rcp` is
/// infinite and every layer is skipped (`cndgt` on a NaN weight): all 0.
pub fn weights(layers: &[PixelLayer], blend: Option<[f32; 4]>) -> [f32; 4] {
    let Some(b) = blend else { return [1.0, 0.0, 0.0, 0.0] };
    let w: [f32; 4] = std::array::from_fn(|l| if layers.get(l).is_some_and(|x| x.drawn) { b[l] } else { 0.0 });
    let sum = w[0] + w[1] + w[2] + w[3];
    if sum > 0.0 { w.map(|x| x / sum) } else { [0.0; 4] }
}

/// The pixel's colour in Halo 2's LDR frame. The albedo entry point mixes
/// each drawn layer's base times detail (linear) by [`weights`] (a layer
/// of weight 0 is skipped), times the detail multiplier and
/// `albedo_color`; its normal is the weighted sum of the layers' tangent
/// normals, normalized. static_per_pixel lights it with the SH's diffuse
/// light at that normal over pi, times the layers' diffuse coefficients
/// mixed by the same weights (`mad r2.w, w1, diffuse_coefficient_m_1,
/// w0`), adds the self-illumination ([`self_illumination`] at
/// `g_alt_exposure.x`), times `g_exposure.x`, then goes to the screen
/// ([`to_screen`]).
pub fn shade(p: &Pixel) -> [f32; 3] {
    let w = weights(&p.layers, p.blend);
    let mut albedo = [0.0f32; 3];
    let mut t = [0.0f32; 3];
    let mut coefficient = 0.0;
    for (l, layer) in p.layers.iter().enumerate().take(4) {
        if w[l] <= 0.0 {
            continue;
        }
        let (base, detail) = (degamma(layer.base, layer.curves[0]), degamma(layer.detail, layer.curves[1]));
        let tn = tangent_normal(layer.bump);
        for c in 0..3 {
            albedo[c] += w[l] * base[c] * detail[c];
            t[c] += w[l] * tn[c];
        }
        coefficient += w[l] * layer.diffuse_coefficient;
    }
    if t == [0.0; 3] {
        t = [0.0, 0.0, 1.0];
    }
    let [n, b, tg] = p.frame;
    let n = normalize(n);
    let normal = normalize(std::array::from_fn(|k| t[0] * tg[k] + t[1] * b[k] + t[2] * n[k]));
    let e = p.light.irradiance(normal, &[]);
    let albedo = self::albedo(&p.albedo, albedo, p.albedo_color);
    let emit = p.self_illum.as_ref().map_or([0.0; 3], |s| self_illumination(s, albedo, p.alt_exposure));
    std::array::from_fn(|c| {
        let diffuse = albedo[c] * e[c] / std::f32::consts::PI * coefficient;
        to_screen((diffuse + emit[c]) * p.exposure)
    })
}

/// What a blended material's pixel needs beyond [`shade`]'s inputs
/// (docs/games/h3/materials.md, "Blend modes").
#[derive(Clone, Debug, PartialEq)]
pub struct PixelBlend {
    /// `postprocess.blend_mode`.
    pub mode: u8,
    /// The albedo entry point's alpha: `base.a * detail.a *
    /// albedo_color.a`.
    pub albedo_alpha: f32,
    /// `N.V`: the shading normal against the direction to the eye (the
    /// halogram's: the interpolated normal's).
    pub n_dot_v: f32,
    /// `material_model=glass`: `fresnel_coefficient`,
    /// `fresnel_curve_steepness`, `fresnel_curve_bias`.
    pub glass: Option<[f32; 3]>,
    /// The halogram's edge fade: edge tint, centre tint, power.
    pub halogram: Option<([f32; 3], [f32; 3], f32)>,
}

/// `x^y` as the microcode takes it (`log`, `mulsc`, `exp`): `exp(y *
/// log|x|)`, 0 at `x = 0`.
pub fn ucode_pow(x: f32, y: f32) -> f32 {
    (y * x.abs().max(1e-30).log2()).exp2()
}

/// glass's alpha (its static_per_pixel, slots 182 to 196):
/// `saturate(albedo.a + bias + coef + (1 - coef) * (1 - max(N.V, 0))^steepness)`.
pub fn glass_alpha(albedo_alpha: f32, n_dot_v: f32, [coefficient, steepness, bias]: [f32; 3]) -> f32 {
    let f = coefficient + (1.0 - coefficient) * ucode_pow(1.0 - n_dot_v.max(0.0), steepness);
    (albedo_alpha + bias + f).clamp(0.0, 1.0)
}

/// The halogram's edge fade (its static_per_pixel, slots 16 to 20):
/// `lerp(edge_tint, center_tint, |N.V|^power)`.
pub fn edge_fade(edge: [f32; 3], center: [f32; 3], power: f32, n_dot_v: f32) -> [f32; 3] {
    let t = ucode_pow(n_dot_v, power);
    std::array::from_fn(|c| edge[c] + (center[c] - edge[c]) * t)
}

/// A blended material's colour and alpha as the frame takes them, from
/// its lit `diffuse` and self-illumination `emit` (linear, before the
/// exposure): glass scales its diffuse by the albedo's alpha and writes
/// [`glass_alpha`]. The halogram writes its glow times [`edge_fade`].
/// It keeps albedo coverage for alpha blending and writes zero alpha
/// otherwise. `pre_multiplied_alpha` (5) scales the colour by the alpha
/// before the exposure (`mul r0.yzw, r0.yyzw, r0.xxxx`); the result goes
/// to the screen ([`to_screen`]). `g_exposure.w`, which scales retail's
/// written alpha, is taken as 1.
pub fn blended(b: &PixelBlend, diffuse: [f32; 3], emit: [f32; 3], exposure: f32) -> ([f32; 3], f32) {
    let mut lit: [f32; 3] = std::array::from_fn(|c| diffuse[c] + emit[c]);
    let mut alpha = if b.mode == 0 { 1.0 } else { b.albedo_alpha };
    if let Some(g) = b.glass {
        alpha = glass_alpha(b.albedo_alpha, b.n_dot_v, g);
        lit = diffuse.map(|d| d * b.albedo_alpha);
    }
    if let Some((edge, center, power)) = b.halogram {
        let fade = self::edge_fade(edge, center, power, b.n_dot_v.abs());
        lit = std::array::from_fn(|c| emit[c] * fade[c]);
        alpha = if b.mode == 3 { b.albedo_alpha } else { 0.0 };
    }
    if b.mode == 5 {
        lit = lit.map(|x| x * alpha);
    }
    (lit.map(|x| to_screen(x * exposure)), alpha)
}

/// Rec. 709 luminance, the weights Halo 3 takes the dominant direction
/// with (`level_packs::lightmap_bundle::irradiance::LUMINANCE`).
pub(crate) const LUMINANCE: [f32; 3] = [0.212656, 0.715158, 0.0721856];

/// The irradiance an object's light probe gives unit normal `n`, as
/// `static_sh` lights an object part (docs/games/h3/materials.md, "Object
/// lighting"): `pi` times its diffuse light, as the bundle's evaluator
/// returns it. `sh` is a bundle texel's four layers (`L00`, `L1-1`,
/// `L10`, `L11` in `rgb`, the dominant intensity `I` in `w` of the first
/// three). Retail's sampler takes bands 0 and 1 as stored and makes band 2
/// from the dominant light, `L2m = I Y2m(d)` (0x82161ff0), `d` the
/// direction of the luminance of `(-L11, -L1-1, L10)`; `static_sh` then
/// weighs the nine coefficients by the clamped cosine's band weights. By
/// the addition theorem band 2 is `I (pi / 4) (5 / 4 pi) P2(n . d)`. No
/// dominant clamped cosine is added: `static_sh` reads the dominant light
/// only for its specular.
pub fn probe_irradiance(sh: [[f32; 4]; 4], n: [f32; 3]) -> [f32; 3] {
    let lum = |k: usize| (0..3).map(|c| sh[k][c] * LUMINANCE[c]).sum::<f32>();
    let raw = [-lum(3), -lum(1), lum(2)];
    let len = (raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2]).sqrt();
    let (d, dom) = if len > 0.0 { (raw.map(|v| v / len), [sh[0][3], sh[1][3], sh[2][3]]) } else { ([0.0; 3], [0.0; 3]) };
    let c = n[0] * d[0] + n[1] * d[1] + n[2] * d[2];
    let p2 = 0.5 * (3.0 * c * c - 1.0);
    std::array::from_fn(|k| {
        let band1 = -n[0] * sh[3][k] - n[1] * sh[1][k] + n[2] * sh[2][k];
        0.886_227 * sh[0][k] + 1.023_328 * band1 + 0.3125 * p2 * dom[k]
    })
}

fn fresnel(f0: f32, cosine: f32) -> f32 {
    let eta = (1.0 + f0.sqrt()) / (1.0 - f0.sqrt());
    let g = (eta * eta - (1.0 - cosine * cosine)).max(0.0).sqrt();
    let a2 = (g - cosine).powi(2) / ((g + cosine).powi(2) + 1e-5);
    let b = (cosine * (g + cosine) - 1.0) / (cosine * (g - cosine) + 1.0);
    0.5 * a2 * (1.0 + b * b)
}

/// Dynamic environment contribution. Each linear cube sample has a separate
/// HDR multiplier. `weight` is the share of the first sample.
pub fn cook_environment(
    cook: h3_tags::shader::CookTorrance,
    albedo: [f32; 3],
    mask: f32,
    nv: f32,
    [a, b]: [[f32; 4]; 2],
    weight: f32,
) -> [f32; 3] {
    let Some(tint) = cook.dynamic else { return [0.0; 3] };
    if nv <= 0.0 || mask <= 0.0 {
        return [0.0; 3];
    }
    let w = weight.clamp(0.0, 1.0);
    std::array::from_fn(|i| {
        let hdr = 256.0 * (w * a[i] * a[3] + (1.0 - w) * b[i] * b[3]);
        let f0 = (cook.fresnel[i] + (albedo[i] - cook.fresnel[i]) * cook.albedo_blend).clamp(0.0, 0.999);
        let response = (cook.tint[i] * fresnel(f0, nv.min(1.0))).max(0.001);
        hdr * tint[i] * response * cook.environment * cook.coefficient * mask
    })
}

/// Specular radiance for a standard object's constant material, before fog
/// and exposure. Mirrors `cook_torrance.wgsl`. Normal and eye vectors have unit length.
pub fn cook_torrance(
    cook: h3_tags::shader::CookTorrance,
    albedo: [f32; 3],
    mask: f32,
    n: [f32; 3],
    geometric: [f32; 3],
    eye: [f32; 3],
    sh: [[f32; 4]; 4],
) -> [f32; 3] {
    fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }
    let nv = dot(n, eye).min(1.0);
    if nv <= 0.0 || mask <= 0.0 || cook.coefficient <= 0.0 {
        return [0.0; 3];
    }
    let lum = |k: usize| (0..3).map(|c| sh[k][c] * LUMINANCE[c]).sum::<f32>();
    let raw = [-lum(3), -lum(1), lum(2)];
    let len2 = dot(raw, raw);
    let d = raw.map(|x| x / len2.max(1e-20).sqrt());
    let nl = dot(n, d);
    let m2 = cook.roughness.max(0.05).powi(2);
    let h = normalize(std::array::from_fn(|i| eye[i] + d[i]));
    let nh = dot(n, h).clamp(1e-5, 1.0);
    let vh = dot(eye, h).clamp(1e-5, 1.0);
    let q = m2 * nh * nh;
    let distribution = ((nh * nh - 1.0) / q).exp() / (q * nh * nh + 1e-5);
    let visibility = (2.0 * nh * nv.min(nl.max(0.0)) / vh).min(1.0);
    let r = std::array::from_fn(|i| 2.0 * nv * n[i] - eye[i]);
    std::array::from_fn(|i| {
        let dom = if len2 > 1e-20 { sh[i][3] } else { 0.0 };
        let f0 = (cook.fresnel[i] + (albedo[i] - cook.fresnel[i]) * cook.albedo_blend).clamp(0.0, 0.999);
        let brdf = fresnel(f0, vh) * distribution * visibility / (std::f32::consts::PI * nv + 1e-5);
        let direct = dom * brdf.min(1.0 + dot(geometric, d).clamp(-1.0, 1.0));
        let l0 = 0.282095 * (sh[0][i] - 0.282095 * dom);
        let first = -r[0] * sh[3][i] - r[1] * sh[1][i] + r[2] * sh[2][i];
        let l1 = 0.488603 * (first - 0.488603 * dot(r, d) * dom);
        let area = (l0 + ((1.0 - m2) / (1.0 + m2)).max(0.0) * l1).max(0.0);
        (cook.area * area * fresnel(f0, nv) + cook.analytical * direct) * cook.tint[i] * cook.coefficient * mask
    })
}

/// Foliage's wind sway (`standard.wgsl`'s `h3_sway`, docs/games/h3/materials.md,
/// "Foliage"): the offset in world units added to a vertex of uv `uv` at
/// `clock` (`g_tree_animation_coeff`) with `amplitude`
/// (`animation_amplitude_horizontal`). The integer parts of the uv are the
/// tree's per-vertex phase, the fraction of u its weight.
pub fn sway_offset(uv: [f32; 2], clock: f32, amplitude: f32) -> [f32; 3] {
    let wave = |x: f32| (std::f32::consts::PI * (0.5 - 2.0 * ((x - x.floor()) - 0.5).abs())).sin();
    let frac = |x: f32| x - x.floor();
    let (fx, fy) = (uv[0].floor(), uv[1].floor());
    let s = 7.0 * fy + fx + 3.0;
    let wave_z = wave(0.895_015 * s + clock);
    let wave_xy = wave(1.886_79 * (fx + 3.0) + clock);
    let weight = frac(uv[0]) * amplitude;
    [(frac(1.375_52 * s) - 0.5) * wave_xy * weight, (frac(2.695_42 * s) - 0.5) * wave_xy * weight, 0.3 * wave_z * weight]
}

/// `vertex_color_lighting` (an object part with a colour stream, the
/// sky's; docs/games/h3/objects.md, "The sky"): the albedo times the
/// vertex colour plus the self-illumination, no 1/pi and no diffuse
/// coefficient (the pixel shader's `mad r0.xyz, r1, r0, r2`).
pub fn vertex_colour_lit(albedo: [f32; 3], colour: [f32; 3], emit: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|k| albedo[k] * colour[k] + emit[k])
}

/// A terrain's environment map (`standard.wgsl`'s `env_add`;
/// docs/games/h3/materials.md, "The terrain family"): the SH irradiance
/// `irradiance` along the reflection over pi, times the cube's colour
/// `cube` (alpha `cube_alpha`) and `tint`, times `contribution` (the layers'
/// weighted environment_specular_contribution) and Schlick's Fresnel of the
/// weighted `steepness` from the specular tint `f0` at `n_dot_v`.
pub fn terrain_environment(irradiance: [f32; 3], cube: [f32; 3], cube_alpha: f32, tint: [f32; 3], contribution: f32, steepness: f32, f0: [f32; 3], n_dot_v: f32) -> [f32; 3] {
    let t = (1.0 - n_dot_v.clamp(0.0, 1.0)).powf(steepness);
    std::array::from_fn(|k| irradiance[k].max(0.0) / std::f32::consts::PI * cube[k] * tint[k] * cube_alpha * contribution * (f0[k] + (1.0 - f0[k]) * t))
}

/// Halo 3's atmosphere at `world` seen from `eye` under the seven
/// constants `a` (`c233`..`c238`, `c15`; [`h3_tags::shader::Atmosphere`]):
/// the extinction and the inscatter, the vertex shader's o6 and o7 (glvs
/// rigid `vertex_color_lighting`, slots 45 to 85). `c234.w < 0` gives 1
/// and 0.
pub fn atmosphere(a: &h3_tags::shader::Atmosphere, world: [f32; 3], eye: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let [c233, c234, c235, c236, c237, c238, c15] = *a;
    if c234[3] < 0.0 {
        return ([1.0; 3], [0.0; 3]);
    }
    let to_eye: [f32; 3] = std::array::from_fn(|k| eye[k] - world[k]);
    let dist = (to_eye[0] * to_eye[0] + to_eye[1] * to_eye[1] + to_eye[2] * to_eye[2]).sqrt();
    let dir = to_eye.map(|x| x / dist.max(1e-6));
    let h_obj = (world[2] - c236[3]).max(0.0);
    let h_cam = (eye[2] - c236[3]).max(0.0);
    let d = (c233[3] + dist).max(0.0).min(c234[3]);
    let cos = dir[0] * c233[0] + dir[1] * c233[1] + dir[2] * c233[2];
    // Each layer's optical depth over the path, scale height `h`.
    let depth = |h: f32| {
        let e_cam = (-h_cam / h).exp();
        let dh = h_cam - h_obj;
        if dh * dh > 0.001 { h * ((-h_obj / h).exp() - e_cam) * d / dh } else { d * e_cam }
    };
    let (p, m) = (depth(c237[3]), depth(c238[3]));
    let extinction: [f32; 3] = std::array::from_fn(|k| (-(p * c236[k] + m * c235[k])).exp2());
    let rayleigh = 1.0 + cos * cos;
    let mie = (cos * c15[0] + c235[3]).abs().max(1e-30).powf(-1.5);
    let inscatter = std::array::from_fn(|k| c234[k] * (rayleigh * c237[k] + mie * c238[k]) * (1.0 - extinction[k]));
    (extinction, inscatter)
}

/// The lit colour under the atmosphere, before the exposure:
/// `lit * extinction + inscatter` (`mad r0.xyz, r0, r6, r7`).
pub fn fogged(lit: [f32; 3], (extinction, inscatter): ([f32; 3], [f32; 3])) -> [f32; 3] {
    std::array::from_fn(|k| lit[k] * extinction[k] + inscatter[k])
}

/// [`fogged`] for a material of blend `mode` (`PixelBlend::mode`): an
/// additive one (1) and a blended halogram (`halogram`) take the extinction
/// alone; an opaque halogram keeps its inscatter. The additive blend adds the colour whatever the texel's alpha,
/// so an added inscatter would light the whole card, its clear texels
/// too, as a pale rectangle: a sky's additive cloud wisps and sun halves
/// drew so on Valhalla (**S**: the halogram's own ucode is traced, an
/// `rmsh` additive's is not; docs/games/h3/materials.md, "The atmosphere").
pub fn fogged_for(lit: [f32; 3], atmosphere: ([f32; 3], [f32; 3]), mode: u32, halogram: bool) -> [f32; 3] {
    // A halogram of the opaque mode keeps its inscatter (the scope halograms'
    // static_per_pixel ends `mad r0.xyz, r0, r6, r7`).
    let inscatter = if (halogram && mode != 0) || mode == 1 { [0.0; 3] } else { atmosphere.1 };
    fogged(lit, (atmosphere.0, inscatter))
}

#[cfg(test)]
mod probe_tests {
    use super::*;

    /// `static_sh`'s diffuse on one channel as its ucode computes it from
    /// the ten constants the CPU packs (0x82179f40), nine coefficients in
    /// the order `L00, L1-1, L10, L11, L2-2, L2-1, L20, L21, L22`, times
    /// pi (the evaluator's scale).
    fn static_sh(l: [f32; 9], n: [f32; 3]) -> f32 {
        let s = 3f32.sqrt();
        let [x, y, z] = n;
        let c2 = [l[3], l[1], -l[2]];
        let c5 = [-l[4], l[5], l[7]];
        let c8 = [-l[8], l[8], -s * l[6], s * l[6]];
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        0.886227 * l[0] - 1.023328 * dot(n, c2) - 0.858086 * dot(c5, [x * y, y * z, z * x])
            - 0.429043 * (dot([c8[0], c8[1], c8[2]], [x * x, y * y, z * z]) + c8[3] / 3.0)
    }

    /// Band 2 of a direction in Halo 3's basis (`Y2-1`, `Y21` negative).
    fn y2(d: [f32; 3]) -> [f32; 5] {
        let [x, y, z] = d;
        [1.092548 * x * y, -1.092548 * y * z, 0.315392 * (3.0 * z * z - 1.0), -1.092548 * x * z, 0.546274 * (x * x - y * y)]
    }

    fn norm(v: [f32; 3]) -> [f32; 3] {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        v.map(|x| x / l)
    }

    #[test]
    fn the_probe_lights_as_static_sh_with_band_2_from_the_dominant_light() {
        let sh = [[0.9, 0.7, 0.5, 0.6], [-0.2, -0.1, 0.05, 0.4], [0.3, 0.25, 0.1, 0.2], [-0.15, -0.3, -0.05, 0.0]];
        let lum = |k: usize| (0..3).map(|c| sh[k][c] * LUMINANCE[c]).sum::<f32>();
        let d = norm([-lum(3), -lum(1), lum(2)]);
        let dom = [sh[0][3], sh[1][3], sh[2][3]];
        for n in [[0.0, 0.0, 1.0], norm([0.3, -0.5, 0.8]), norm([-0.9, 0.1, -0.2]), d] {
            let e = probe_irradiance(sh, n);
            for k in 0..3 {
                let b2 = y2(d).map(|y| dom[k] * y);
                let l = [sh[0][k], sh[1][k], sh[2][k], sh[3][k], b2[0], b2[1], b2[2], b2[3], b2[4]];
                let want = static_sh(l, n);
                assert!((e[k] - want).abs() < 1e-4, "n {n:?} channel {k}: {} vs {want}", e[k]);
            }
        }
    }

    #[test]
    fn a_probe_with_no_dominant_light_is_its_bands_0_and_1() {
        let sh = [[1.0, 1.0, 1.0, 0.0], [0.0; 4], [0.0; 4], [0.0; 4]];
        assert_eq!(probe_irradiance(sh, [0.0, 0.0, 1.0]), [0.886_227; 3]);
    }
}

#[cfg(test)]
mod atmosphere_tests {
    use super::*;

    /// The detail-mixing options at hand-worked texels.
    #[test]
    fn the_detail_mixing_options_follow_their_albedo_entry_points() {
        use h3_tags::shader::Albedo;
        let k = DETAIL_MULTIPLIER;
        let (b, d1, d2, d3) = ([0.5, 0.5, 0.5, 0.25], [0.2, 0.4, 0.6, 1.0], [0.6, 0.4, 0.2, 0.5], [1.0, 0.5, 0.25, 0.8]);
        let (c, a) = detail_albedo(Albedo::DetailBlend, b, d1, d2, d3).unwrap();
        assert!((c[0] - 0.5 * k * 0.3).abs() < 1e-5 && (a - 0.875).abs() < 1e-6);
        let (c, a) = detail_albedo(Albedo::TwoDetailOverlay, b, d1, d2, d3).unwrap();
        assert!((c[1] - 0.5 * k * k * 0.4 * 0.5).abs() < 1e-4 && (a - 0.875 * 0.8).abs() < 1e-6);
        // Black point 0.25: a = 0.5 ramps (0.5 - 0.25) / 0.375 = 2/3 of
        // the way up to 0.625.
        let (c, a) = detail_albedo(Albedo::TwoDetailBlackPoint, b, d1, d2, d3).unwrap();
        assert!((c[2] - 0.5 * k * k * 0.6 * 0.2).abs() < 1e-4 && (a - 0.625 * 2.0 / 3.0).abs() < 1e-5);
        // Base alpha 0.25: halfway from d1 to d2, none of d3; at 1, d3.
        let (c, a) = detail_albedo(Albedo::ThreeDetailBlend, b, d1, d2, d3).unwrap();
        assert!((c[0] - 0.5 * k * 0.4).abs() < 1e-5 && a == 1.0);
        let (c, _) = detail_albedo(Albedo::ThreeDetailBlend, [0.5, 0.5, 0.5, 1.0], d1, d2, d3).unwrap();
        assert!((c[0] - 0.5 * k * 1.0).abs() < 1e-5);
        assert_eq!(detail_albedo(Albedo::TwoDetail, b, d1, d2, d3), None);
    }

    /// No atmosphere leaves the colour as lit.
    #[test]
    fn no_atmosphere_leaves_the_colour() {
        let lit = [0.2, 0.4, 0.6];
        let off = atmosphere(&h3_tags::shader::ATMOSPHERE_OFF, [0.0, 0.0, 10.0], [100.0, 0.0, 10.0]);
        assert_eq!(off, ([1.0; 3], [0.0; 3]));
        assert_eq!(fogged(lit, off), lit);
    }

    /// An additive card's clear texel (colour 0) stays black under a
    /// bright inscatter, as an opaque or alpha-blended one is lit by it;
    /// the halogram takes the extinction alone as well.
    #[test]
    fn an_additive_material_takes_no_inscatter() {
        let air = ([0.5; 3], [0.7, 0.7, 1.1]);
        assert_eq!(fogged_for([0.0; 3], air, 1, false), [0.0; 3], "an additive clear texel adds nothing");
        assert_eq!(fogged_for([0.4; 3], air, 1, false), [0.2; 3], "the glow is dimmed by the extinction");
        for mode in [0, 3, 5] {
            assert_eq!(fogged_for([0.0; 3], air, mode, false), air.1, "mode {mode} is fogged");
        }
        assert_eq!(fogged_for([0.4; 3], air, 1, true), [0.2; 3], "the additive halogram: extinction alone");
        assert_eq!(fogged_for([0.4; 3], air, 0, true), fogged([0.4; 3], air), "the opaque halogram keeps its inscatter");
        assert_eq!(fogged_for([0.4; 3], air, 0, false), fogged([0.4; 3], air));
    }

    /// At one height the path's optical depth is the distance times the
    /// layers' density there (the betas stored times log2(e)); the
    /// inscatter is the sun over the betas times the phases times
    /// (1 - extinction).
    #[test]
    fn a_level_path_is_extinguished_by_its_density() {
        let l2e = std::f32::consts::LOG2_E;
        let (bm, bp) = (0.002f32, 0.001f32);
        let (hm, hp) = (150.0f32, 5.0f32);
        let a: h3_tags::shader::Atmosphere = [
            [0.0, 0.0, 1.0, 0.0],
            [1.0 / (bm + bp), 2.0 / (bm + bp), 0.0, 65536.0],
            [bm * l2e, bm * l2e, bm * l2e, 1.1],
            [bp * l2e, bp * l2e, bp * l2e, 0.0],
            [0.5, 0.5, 0.5, hp],
            [0.25, 0.25, 0.25, hm],
            [0.2; 4],
        ];
        let (ext, insc) = atmosphere(&a, [0.0, 0.0, 10.0], [300.0, 0.0, 10.0]);
        let tau = 300.0 * (bm * (-10.0 / hm).exp() + bp * (-10.0 / hp).exp());
        assert!((ext[0] - (-tau).exp()).abs() < 1e-5, "{ext:?}");
        // Along the horizon: cos 0, Rayleigh phase 1, Mie 1.1^-1.5.
        let phase = 0.5 + 0.25 * 1.1f32.powf(-1.5);
        assert!((insc[0] - phase * (1.0 - ext[0]) / (bm + bp)).abs() < 1e-3, "{insc:?}");
        assert!((insc[1] - 2.0 * insc[0]).abs() < 1e-3);
        assert_eq!(insc[2], 0.0);
    }

    /// A rising path integrates the layer between the heights: the mean
    /// of `e^-h/H` over them, not either end's.
    #[test]
    fn a_rising_path_takes_the_mean_density() {
        let l2e = std::f32::consts::LOG2_E;
        let mut a = h3_tags::shader::ATMOSPHERE_OFF;
        a[1] = [0.0, 0.0, 0.0, 65536.0];
        a[2] = [0.0, 0.0, 0.0, 1.0];
        a[3] = [0.01 * l2e, 0.0, 0.0, 0.0];
        a[4][3] = 50.0;
        a[5][3] = 1.0;
        let (ext, _) = atmosphere(&a, [0.0, 0.0, 100.0], [0.0, 0.0, 0.0]);
        let mean = 50.0 * (1.0 - (-2.0f32).exp()) / 100.0;
        assert!((ext[0] - (-0.01 * 100.0 * mean).exp()).abs() < 1e-5, "{ext:?}");
    }

    /// Valhalla's (`riverworld`) setting 0, `haze_level`, as `0x8216ca48`
    /// builds it (docs/games/h3/objects.md, "The sky's atmosphere"): the
    /// setting every Valhalla level surface with `shader_flags` 0 draws
    /// under. From the disc's `skya` (flags 3, pitch 45, heading 25,
    /// colour (0.541176, 0.584314, 0.964706) at intensity 4, sea level 0,
    /// Rayleigh height 150, Mie height 6, g 0.2, bias -15, thickness
    /// 65536, `beta_m` (2.946603e-4, 5.024257e-4, 1.058603e-3), `beta_p`
    /// (1.434321e-3, 1.849472e-3, 2.627869e-3), `beta_m_theta_prefix`
    /// (1.788872e-5, 3.050209e-5, 6.426741e-5), `beta_p_theta_prefix`
    /// (3.334733e-4, 4.336488e-4, 6.244543e-4)), worked by hand: the sun
    /// colour scaled to luminance 4 over `beta_m + beta_p`, the betas
    /// times log2(e), `beta_p_theta_prefix` times `1 - g^2`.
    #[allow(clippy::approx_constant)] // values worked by hand from the disc's skya, kept as computed
    fn haze_level() -> h3_tags::shader::Atmosphere {
        [
            [0.640_856_4, 0.298_836_2, 0.707_106_8, -15.0],
            [2077.686, 1649.147, 1737.063, 65536.0],
            [4.251_049e-4, 7.248_47e-4, 1.527_241e-3, 1.2],
            [2.069_287e-3, 2.668_224e-3, 3.791_213e-3, 0.0],
            [1.788_872e-5, 3.050_209e-5, 6.426_741e-5, 6.0],
            [3.201_344e-4, 4.163_029e-4, 5.994_762e-4, 150.0],
            [0.4; 4],
        ]
    }

    fn close(got: [f32; 3], want: [f32; 3]) -> bool {
        got.iter().zip(want).all(|(g, w)| (g - w).abs() <= 2e-4 * w.abs().max(1.0e-3))
    }

    /// A level path on Valhalla, 2 units above sea level from the eye at
    /// the origin to (200, 100): 223.607 units less the bias 15 is the
    /// path, cos -0.706843 to the sun. The Mie layer (height 6) gives an
    /// optical depth of 149.473, the Rayleigh layer (height 150) 205.844;
    /// a far wall keeps about three quarters of its red and half its blue,
    /// and takes a blue haze.
    #[test]
    fn valhalla_s_haze_level_fogs_a_level_path() {
        let (ext, insc) = atmosphere(&haze_level(), [200.0, 100.0, 2.0], [0.0, 0.0, 2.0]);
        assert!(close(ext, [0.759_536_7, 0.683_951_8, 0.542_969]), "{ext:?}");
        assert!(close(insc, [0.195_465_1, 0.270_832_3, 0.618_255_1]), "{insc:?}");
        // A surface at grey 0.5, before the exposure.
        let lit = fogged([0.5; 3], (ext, insc));
        assert!(close(lit, [0.575_233_5, 0.612_808_2, 0.889_739_6]), "{lit:?}");
    }

    /// A falling path on Valhalla: from 30 units up to (400, -300) at sea
    /// level, 485.899 units of path; the layers integrated between the
    /// heights (Mie 96.525, Rayleigh 440.393), not at either end.
    #[test]
    fn valhalla_s_haze_level_fogs_a_falling_path() {
        let (ext, insc) = atmosphere(&haze_level(), [400.0, -300.0, 0.0], [0.0, 0.0, 30.0]);
        assert!(close(ext, [0.764_744, 0.670_464_2, 0.486_822_2]), "{ext:?}");
        assert!(close(insc, [0.148_161_3, 0.218_482_9, 0.535_726_6]), "{insc:?}");
    }

    /// Within the bias nothing is fogged: the path is `max(dist + bias, 0)`.
    #[test]
    fn the_bias_clears_the_near_path() {
        let (ext, insc) = atmosphere(&haze_level(), [10.0, 0.0, 2.0], [0.0, 0.0, 2.0]);
        assert_eq!(ext, [1.0; 3]);
        assert_eq!(insc, [0.0; 3]);
    }

    /// A decal's change_color: each channel of the map mixes its colour in,
    /// the map's alpha is the decal's.
    #[test]
    fn a_decals_change_color_mixes_three_colours_by_the_map() {
        use h3_tags::shader::Albedo;
        let colours: ChangeColours = [[0.5, 0.25, 1.0], [0.2, 0.4, 0.6], [1.0, 0.5, 0.0], [0.0; 3]];
        // Each channel of the map fades its colour in; its alpha is the alpha.
        let (c, a) = decal_albedo(Albedo::DecalChangeColor, [0.0; 4], [1.0, 0.0, 0.0, 0.75], [1.0; 3], 1.0, &colours).unwrap();
        assert_eq!((c, a), ([0.5, 0.25, 1.0], 0.75));
        let (c, _) = decal_albedo(Albedo::DecalChangeColor, [0.0; 4], [0.0, 0.0, 1.0, 1.0], [1.0; 3], 1.0, &colours).unwrap();
        assert_eq!(c, [1.0, 0.5, 0.0]);
        let (c, _) = decal_albedo(Albedo::DecalChangeColor, [0.0; 4], [0.0; 4], [1.0; 3], 1.0, &colours).unwrap();
        assert_eq!(c, [1.0; 3], "an empty map leaves the base white");
        let (c, _) = decal_albedo(Albedo::DecalChangeColor, [0.0; 4], [0.5, 0.5, 0.0, 1.0], [1.0; 3], 1.0, &colours).unwrap();
        assert!((c[0] - 0.75 * 0.6).abs() < 1e-6 && (c[2] - 1.0 * 0.8).abs() < 1e-6, "{c:?}");
    }

    /// tinting=fully_modulated: a dark texel takes the tint, a bright one
    /// goes toward white, the intensity scales all.
    #[test]
    fn a_decals_fully_modulated_tint_fades_to_white_with_the_texel() {
        use h3_tags::shader::Albedo;
        let none = [[0.0; 3]; 4];
        let of = |base: [f32; 4], intensity| decal_albedo(Albedo::DecalFullyModulated, base, [0.0; 4], [0.5; 3], intensity, &none).unwrap();
        let (c, a) = of([0.0, 0.0, 0.0, 0.5], 1.0);
        assert_eq!((c, a), ([0.0; 3], 0.5));
        // A white texel's length over sqrt 3 is 1: the tint is white.
        let (c, _) = of([1.0, 1.0, 1.0, 1.0], 1.0);
        assert!(c.iter().all(|v| (v - 1.0).abs() < 1e-6), "{c:?}");
        // A grey one: the tint lerped by 0.5, times the base and the intensity.
        let (c, _) = of([0.5, 0.5, 0.5, 1.0], 2.0);
        assert!(c.iter().all(|v| (v - 0.5 * 0.75 * 2.0).abs() < 1e-6), "{c:?}");
        assert_eq!(decal_albedo(Albedo::Default, [0.0; 4], [0.0; 4], [1.0; 3], 1.0, &none), None);
    }

    /// four_change_color: each channel of the map mixes its colour in,
    /// alpha the quaternary's, the alpha read linear whatever the curve.
    #[test]
    fn four_change_color_tints_by_each_channel() {
        let colors = [[0.5, 1.0, 1.0], [1.0, 0.5, 1.0], [1.0, 1.0, 0.5], [0.25, 0.25, 0.25]];
        let bd = [0.2, 0.2, 0.2];
        let of = |mask: [f32; 4], curve| albedo(&PixelAlbedo::FourChangeColor { mask, curve, colors }, bd, [0.0; 3]);
        let k = 0.2 * DETAIL_MULTIPLIER;
        let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
        assert!(close(of([0.0; 4], Curve::Linear), [k; 3]), "no mask: untinted");
        assert!(close(of([1.0, 0.0, 0.0, 0.0], Curve::Linear), [k * 0.5, k, k]), "red: the primary");
        assert!(close(of([0.0, 0.0, 1.0, 0.0], Curve::Linear), [k, k, k * 0.5]), "blue: the tertiary");
        assert!(close(of([0.0, 0.0, 0.0, 1.0], Curve::Linear), [k * 0.25; 3]), "alpha: the quaternary");
        // Gamma 2 squares red, green and blue, never alpha.
        assert!(close(of([0.5, 0.0, 0.0, 0.5], Curve::Gamma2), [k * (0.25 * 0.5 + 0.75) * 0.625, k * 0.625, k * 0.625]));
    }

    /// An animated parameter loops from its first value to its second over
    /// its period and holds still at a period of 0.
    #[test]
    fn an_animated_parameter_loops_over_its_period() {
        let r = [0.0, 1.0, 4.0];
        assert_eq!(ramp(r, 0.0, 9.0), 0.0);
        assert_eq!(ramp(r, 1.0, 9.0), 0.25);
        assert_eq!(ramp(r, 5.0, 9.0), 0.25, "it loops");
        assert_eq!(ramp([2.0, 0.0, 2.0], 1.0, 9.0), 1.0, "downward");
        assert_eq!(ramp([0.0, 1.0, 0.0], 3.0, 9.0), 9.0, "period 0: the still value");
    }

    /// self_illum_times_diffuse: where the map's green is under 0.9 the
    /// glow is the albedo's; at 1 it is the map's alone; the blend takes
    /// the colour to the primary change colour.
    #[test]
    fn self_illumination_times_diffuse_follows_the_map_s_green() {
        let s = |map: [f32; 3], blend: f32| PixelSelfIllum {
            map,
            detail: None,
            curves: [Curve::Linear; 2],
            color: [1.0, 1.0, 1.0],
            intensity: 2.0,
            times_diffuse: Some((blend, [0.0, 0.5, 1.0])),
        };
        let albedo = [0.25, 0.5, 0.75];
        assert_eq!(self_illumination(&s([0.5, 0.5, 0.5], 0.0), albedo, 1.0), [0.25, 0.5, 0.75], "t 0: map * albedo * 2");
        assert_eq!(self_illumination(&s([1.0, 1.0, 1.0], 0.0), albedo, 1.0), [2.0, 2.0, 2.0], "t 1: the map alone");
        let half = self_illumination(&s([1.0, 0.95, 1.0], 0.0), albedo, 1.0);
        assert!((half[0] - 2.0 * 0.625).abs() < 1e-5 && (half[2] - 2.0 * 0.875).abs() < 1e-5, "{half:?}");
        assert_eq!(self_illumination(&s([1.0, 1.0, 1.0], 1.0), albedo, 0.5), [0.0, 0.5, 1.0], "blend 1: the primary, at the alt exposure");
        let plain = PixelSelfIllum { times_diffuse: None, ..s([0.5, 0.5, 0.5], 0.0) };
        assert_eq!(self_illumination(&plain, albedo, 1.0), [1.0, 1.0, 1.0], "simple ignores the albedo");
    }

    /// from_diffuse: the albedo times the colour, the intensity and the
    /// alt exposure, whatever the maps hold.
    #[test]
    fn from_diffuse_glows_the_albedo() {
        assert_eq!(from_diffuse([0.25, 0.5, 1.0], [1.0, 0.5, 0.0], 2.0, 0.5), [0.25, 0.25, 0.0]);
    }

    /// The three self-illumination options with maths of their own, at
    /// hand-worked points (docs/tools/h3/notes/2026-12-06-self-illumination-
    /// families-evidence.md).
    #[test]
    fn plasma_three_channel_and_multilayer_glows_follow_their_shaders() {
        let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
        // d = 0.5; thinness medium 2, wide 1, sharp 4: P = 0.25, 0.5, 0.0625.
        let colors = [[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 0.5], [0.0, 0.0, 1.0, 1.0]];
        let g = plasma(0.75, 0.25, 0.5, colors, [2.0, 1.0, 4.0], 2.0, 1.0);
        assert!(close(g, [0.1875, 0.125, 0.0625]), "{g:?}");
        assert!(close(plasma(0.25, 0.75, 0.5, colors, [2.0, 1.0, 4.0], 2.0, 1.0), g), "the order of the maps does not matter");
        assert_eq!(plasma(0.7, 0.7, 0.0, colors, [2.0, 1.0, 4.0], 2.0, 1.0), [0.0; 3], "no mask, no glow");
        // Equal noise: d 1, every band 1: the wide minus the medium and the
        // medium minus the sharp vanish, the sharp colour is left.
        assert!(close(plasma(0.3, 0.3, 1.0, colors, [2.0, 1.0, 4.0], 1.0, 1.0), [0.0, 0.0, 1.0]));
        // Opposite noise: d 0, every band 0.
        assert_eq!(plasma(1.0, 0.0, 1.0, colors, [2.0, 1.0, 4.0], 1.0, 1.0), [0.0; 3]);

        let channels = [[1.0, 0.0, 0.0, 0.5], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]];
        assert!(close(three_channel([1.0, 0.5, 0.0], channels, 2.0, 0.5), [0.5, 0.5, 0.0]));
        assert_eq!(three_channel([0.0; 3], channels, 2.0, 1.0), [0.0; 3]);

        let step = multilayer_step([2.0, 3.0], 0.5, 0.25, 4.0, 0.1, 2.0);
        assert!((step[0] - 0.05).abs() < 1e-7 && (step[1] - 0.009375).abs() < 1e-7, "{step:?}");
        let sum: f32 = (0..8).map(|k| 0.5f32.powi(k)).sum();
        let g = multilayer(&[[1.0; 3]; 8], 0.5, 1.0, [1.0, 0.5, 0.0], 2.0, 1.0);
        assert!(close(g, [2.0 * sum / 8.0, sum / 8.0, 0.0]), "{g:?}");
        // Contrast squares the mean; no darkening is the plain mean.
        let g = multilayer(&[[0.5; 3]; 4], 1.0, 2.0, [1.0; 3], 1.0, 1.0);
        assert!(close(g, [0.25; 3]), "{g:?}");
    }

    /// The foliage sway of a vertex at u 0.5, the first phase, clock 0
    /// (worked by hand from the microcode's constants), no weight at the
    /// trunk (u a whole number), none without amplitude, and bounded.
    #[test]
    fn the_foliage_sway_follows_the_vertex_shaders_formula() {
        let o = sway_offset([0.5, 0.0], 0.0, 1.0);
        for (got, want) in o.iter().zip([-0.0997, -0.1104, 0.0595]) {
            assert!((got - want).abs() < 1e-3, "{o:?}");
        }
        assert_eq!(sway_offset([2.0, 1.0], 0.7, 1.0), [0.0; 3], "the fraction of u weighs it");
        assert_eq!(sway_offset([0.5, 0.0], 0.7, 0.0), [0.0; 3]);
        assert_eq!(sway_offset([0.5, 0.0], 0.0, 0.04), o.map(|v| v * 0.04));
        for k in 0..64 {
            let o = sway_offset([k as f32 * 0.37, (k % 5) as f32 + 0.25], k as f32 * 0.13, 1.0);
            assert!(o[0].abs() <= 0.5 && o[1].abs() <= 0.5 && o[2].abs() <= 0.3, "{o:?}");
        }
        // It moves with the clock.
        assert_ne!(sway_offset([0.5, 0.0], 0.0, 1.0), sway_offset([0.5, 0.0], 0.2, 1.0));
    }

    #[test]
    fn vertex_colour_lights_the_albedo_and_adds_self_illumination() {
        assert_eq!(vertex_colour_lit([0.5, 1.0, 0.25], [0.5, 0.5, 1.0], [0.1, 0.0, 0.0]), [0.35, 0.5, 0.25]);
    }

    #[test]
    fn a_terrains_environment_is_the_cube_times_irradiance_by_fresnel() {
        let pi = std::f32::consts::PI;
        // Head on, the Fresnel is the specular tint alone.
        let head_on = terrain_environment([pi; 3], [0.5; 3], 1.0, [1.0; 3], 0.5, 5.0, [0.2; 3], 1.0);
        assert!(head_on.iter().all(|c| (c - 0.05).abs() < 1e-6), "{head_on:?}");
        // At grazing it is 1, whatever the tint.
        let grazing = terrain_environment([pi; 3], [0.5; 3], 1.0, [1.0; 3], 0.5, 5.0, [0.2; 3], 0.0);
        assert!(grazing.iter().all(|c| (c - 0.25).abs() < 1e-6), "{grazing:?}");
        // No contribution, no reflection.
        assert_eq!(terrain_environment([pi; 3], [1.0; 3], 1.0, [1.0; 3], 0.0, 5.0, [1.0; 3], 0.5), [0.0; 3]);
    }
}

#[cfg(test)]
mod bump_parallax_tests {
    use super::*;

    /// A flat detail leaves the bump's normal; a tilted one tilts it; a
    /// bump longer than the unit disc is scaled back to it.
    #[test]
    fn a_detail_bump_adds_to_the_bump() {
        let flat = detail_bump_normal([0.5, 0.5], [0.5, 0.5]);
        assert!((flat[2] - 1.0).abs() < 1e-6 && flat[0].abs() < 1e-6, "{flat:?}");
        // The bump alone, as `tangent_normal` has it, when the detail is flat.
        let bump = [0.75, 0.5];
        let n = detail_bump_normal(bump, [0.5, 0.5]);
        let t = tangent_normal(Some(bump));
        assert!((0..3).all(|k| (n[k] - t[k]).abs() < 1e-6), "{n:?} {t:?}");
        // A detail tilting +x adds to the bump's tilt.
        let tilted = detail_bump_normal(bump, [0.75, 0.5]);
        assert!(tilted[0] > n[0] + 0.1, "{tilted:?} {n:?}");
        let unit = tilted.iter().map(|c| c * c).sum::<f32>().sqrt();
        assert!((unit - 1.0).abs() < 1e-5);
        // Bump xy of length 1.2: scaled to the disc, z 0 (sqrt of 0).
        let steep = detail_bump_normal([0.5 + 0.6, 0.5], [0.5, 0.5]);
        assert!((steep[0] - 1.0).abs() < 1e-6 && steep[2].abs() < 1e-6, "{steep:?}");
    }

    /// A flat height (0.5) moves nothing; a higher one shifts the
    /// coordinates along the view; `interpolated` agrees with `simple`
    /// where the two samples are the same height and the eye is overhead.
    #[test]
    fn parallax_shifts_the_coordinates_along_the_view() {
        let xf = [2.0, 2.0, 0.25, 0.0];
        let uv = [0.3, 0.6];
        let oblique = [0.6, 0.0, 0.8];
        for mode in [false, true] {
            let at = parallax_uv(mode, uv, xf, 0.1, oblique, |_| 0.5);
            assert!((at[0] - uv[0]).abs() < 1e-6 && (at[1] - uv[1]).abs() < 1e-6, "interpolated {mode}: {at:?}");
        }
        let h = |_: [f32; 2]| 1.0;
        let simple = parallax_uv(false, uv, xf, 0.1, oblique, h);
        // s0 = 0.1 * 0.5, offset s0 * (VT, VB) over the scale.
        assert!((simple[0] - (0.3 + 0.05 * 0.6 / 2.0)).abs() < 1e-6 && (simple[1] - 0.6).abs() < 1e-6, "{simple:?}");
        // Looking straight down: no tangent shift, whatever the height.
        let down = parallax_uv(true, uv, xf, 0.1, [0.0, 0.0, 1.0], h);
        assert!((down[0] - uv[0]).abs() < 1e-6 && (down[1] - uv[1]).abs() < 1e-6, "{down:?}");
        // The two samples on the same side of the plane: past the second
        // sample by B along the view, in the uv space.
        let tall = parallax_uv(true, uv, xf, 0.1, oblique, h);
        let (s0, vn) = (0.05f32, 0.8f32);
        let b = s0 - s0 * vn;
        let p1 = [0.3 * 2.0 + 0.25 + s0 * 0.6, 0.6 * 2.0];
        assert!((tall[0] - (p1[0] + b * 0.6 - 0.25) / 2.0).abs() < 1e-5, "{tall:?}");
        // Samples either side of the plane cross at s0 / (s0 + s0 VN - s1).
        let step_at = |p: [f32; 2]| if p[0] < 0.31 { 1.0 } else { 0.0 };
        let c = parallax_uv(true, [0.3, 0.6], [1.0, 1.0, 0.0, 0.0], 0.1, [0.6, 0.0, 0.8], step_at);
        // s0 = 0.05, VT 0.6 -> p1.x = 0.33 (h 0, s1 = -0.05); A = 0.01, B = -0.05 - 0.04 = -0.09.
        let t = 0.05 / (0.05 * 0.8 + 0.05 + 0.05);
        assert!((c[0] - (0.3 + t * 0.05 * 0.6)).abs() < 1e-5, "{c:?}");
    }
}
