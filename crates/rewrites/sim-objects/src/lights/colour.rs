//! The light colour curve `131d60` and its blend `131c20`, with the two
//! colour-space helpers the blend calls, `1318d0` (RGB to HSV) and `131a00`
//! (HSV to RGB): pure single-precision SSE in retail's operand order, with
//! one x87 comparison (the hue distance). The float environment is the
//! default one (round to nearest, no flush, every exception masked), as in
//! [`super::record`]. Floats cross as binary32 bits, as there.
//!
//! | Function | Rust |
//! |---|---|
//! | `1318d0` | [`to_hsv`] |
//! | `131a00` | [`to_rgb`] |
//! | `131c20` | [`blend`] |
//! | `131d60` | [`curve`] |
//!
//! The constants are the image's: [`Consts`], read once by the host.

/// The image floats the four functions read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Consts {
    /// `45dbc0`: 1.0.
    pub one: u32,
    /// `45dbd8`: 0.0, the saturation test's.
    pub zero: u32,
    /// `45dbdc`: the curve's "near zero" weight.
    pub small: u32,
    /// `45dbbc`: the hue distance past which the blend takes the short way.
    pub half: u32,
    /// `45dbfc`: the sector count, 6.0.
    pub six: u32,
    /// `45dc0c` and `45dc10`: the hue offsets of the green and blue sectors.
    pub green: u32,
    pub blue: u32,
    /// `45dca8`: 1/6.
    pub sixth: u32,
}

fn f(bits: u32) -> f32 {
    f32::from_bits(bits)
}

fn b(v: f32) -> u32 {
    v.to_bits()
}

/// `1318d0 (ecx rgb, edx out)`: hue, saturation and value of a colour.
/// Retail's comparisons are `comiss` and `ucomiss`; an unordered one takes
/// the branch `jbe` or `jp` takes.
pub fn to_hsv(k: &Consts, rgb: [u32; 3]) -> [u32; 3] {
    let (r, g, bl) = (f(rgb[0]), f(rgb[1]), f(rgb[2]));
    // The largest: `g > b ? g : b`, then `r` if it is larger than that.
    let gb_max = if g > bl { g } else { bl };
    let max = if r > gb_max {
        r
    } else if g > bl {
        g
    } else {
        bl
    };
    // The smallest: `g > b ? b : g`, then `r` unless it is larger than that.
    let gb_min = if g > bl { bl } else { g };
    let min = if r > gb_min { gb_min } else { r };
    let delta = max - min;
    // `jp` after `ucomiss max, 0`: taken unless max is an ordered zero.
    let s = if max == 0.0 { 0.0 } else { delta / max };
    if s == 0.0 {
        return [b(0.0), b(s), b(max)];
    }
    let h = if r == max {
        (g - bl) / delta
    } else if g == max {
        (bl - r) / delta + f(k.green)
    } else {
        (r - g) / delta + f(k.blue)
    };
    let mut h = h * f(k.sixth);
    if 0.0 > h {
        h += f(k.one);
    }
    [b(h), b(s), b(max)]
}

/// `131a00 (edx hsv, ecx out)`: the colour of a hue, saturation and value.
/// Retail jumps through a six-entry table on `floor(h * 6)`; a hue that
/// puts the sector outside it jumps to no code, so it panics by name.
pub fn to_rgb(k: &Consts, hsv: [u32; 3]) -> [u32; 3] {
    let (h, s, v) = (f(hsv[0]), f(hsv[1]), f(hsv[2]));
    let scaled = h * f(k.six);
    // `jp` after `ucomiss s, 0`: taken unless s is an ordered zero.
    if s == f(k.zero) {
        return [b(v); 3];
    }
    // `cvttss2si`: truncation, with the integer indefinite out of range or
    // for a NaN; then one less if the float of it is above the value.
    let mut sector = if scaled.is_nan() || scaled >= 2147483648.0 || scaled < -2147483648.0 {
        i32::MIN
    } else {
        scaled as i32
    };
    if sector as f32 > scaled {
        sector = sector.wrapping_sub(1);
    }
    let frac = scaled - sector as f32;
    let one = f(k.one);
    let q = (one - s * frac) * v;
    let p = (one - s) * v;
    let t = (one - (one - frac) * s) * v;
    let (p, q, t, v) = (b(p), b(q), b(t), b(v));
    match sector {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        5 => [v, p, q],
        _ => panic!("lights: the colour blend's hue {h} is in sector {sector}, outside retail's table of six"),
    }
}

/// `131c20 (eax function, ecx a, esi b, edi out, xmm5 weight)`: the colour
/// between `a` and `b` at `weight`. Function bit 0 blends in HSV space; bit 1
/// says which way round the hue circle a distant pair goes.
pub fn blend(k: &Consts, function: u32, a: [u32; 3], c: [u32; 3], weight: u32) -> [u32; 3] {
    let one = f(k.one);
    let w = f(weight);
    let rest = one - w;
    if function & 1 == 0 {
        return [0, 1, 2].map(|i| b(f(a[i]) * rest + f(c[i]) * w));
    }
    let [ha, sa, va] = to_hsv(k, a).map(f);
    let [hb, sb, vb] = to_hsv(k, c).map(f);
    // `fld, fsub, fabs` on the x87 at 53 bits, then `fcomip` against the
    // half: the difference of two binary32 values is exact in binary64.
    let distance = (f64::from(ha) - f64::from(hb)).abs();
    let far = u32::from(distance > f64::from(f(k.half)));
    let (mut ha, mut hb) = (ha, hb);
    if far != (function >> 1) & 1 {
        if hb > ha {
            ha += one;
        } else {
            hb += one;
        }
    }
    let mut h = ha * rest + hb * w;
    if h > one {
        h -= one;
    }
    let s = sa * rest + sb * w;
    let v = va * rest + vb * w;
    to_rgb(k, [b(h), b(s), b(v)])
}

/// `131d60 (eax function, ecx out, ebx colour, xmm7 weight; stack: first,
/// second)`: [`blend`] of the triples at `first + 4` and `second + 4`, then
/// the owner's colour mixed in by the two functions' leading weights
/// (`first[0]`, `second[0]`). `colour` is the owner's colour, `None` for
/// retail's null pointer (the blend alone).
pub fn curve(
    k: &Consts,
    function: u32,
    weight: u32,
    first: (u32, [u32; 3]),
    second: (u32, [u32; 3]),
    colour: Option<[u32; 3]>,
) -> [u32; 3] {
    let out = blend(k, function, first.1, second.1, weight);
    let Some(colour) = colour else { return out };
    let (small, w) = (f(k.small), f(weight));
    // `comiss`/`ja`: a NaN weight is not above the small one.
    let modulated = f(first.0) > small || f(second.0) > small;
    if !modulated {
        // Both weights are small: the owner's colour scales the blend.
        return [0, 1, 2].map(|i| b(f(colour[i]) * f(out[i])));
    }
    let one = f(k.one);
    let m = (one - w) * f(first.0) + f(second.0) * w;
    let rest = one - m;
    [0, 1, 2].map(|i| b(f(out[i]) * m + f(colour[i]) * rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k() -> Consts {
        Consts {
            one: b(1.0),
            zero: b(0.0),
            small: b(1e-4),
            half: b(0.5),
            six: b(6.0),
            green: b(2.0),
            blue: b(4.0),
            sixth: b(1.0 / 6.0),
        }
    }

    fn rgb(r: f32, g: f32, bl: f32) -> [u32; 3] {
        [b(r), b(g), b(bl)]
    }

    #[test]
    fn the_primaries_have_the_hues_of_the_sixths() {
        let hue = |c| f(to_hsv(&k(), c)[0]);
        assert_eq!(hue(rgb(1.0, 0.0, 0.0)), 0.0);
        assert_eq!(hue(rgb(0.0, 1.0, 0.0)), 2.0 * (1.0 / 6.0));
        assert_eq!(hue(rgb(0.0, 0.0, 1.0)), 4.0 * (1.0 / 6.0));
        // Magenta's red-max branch is negative and wraps up by one.
        assert!(hue(rgb(1.0, 0.0, 1.0)) > 0.8);
    }

    #[test]
    fn a_grey_has_no_saturation_and_no_hue() {
        assert_eq!(to_hsv(&k(), rgb(0.5, 0.5, 0.5)), [b(0.0), b(0.0), b(0.5)]);
        assert_eq!(to_hsv(&k(), rgb(0.0, 0.0, 0.0)), [b(0.0), b(0.0), b(0.0)]);
        assert_eq!(to_rgb(&k(), [b(0.3), b(0.0), b(0.25)]), rgb(0.25, 0.25, 0.25));
    }

    #[test]
    fn hsv_round_trips_a_colour_in_every_sector() {
        for c in [(0.9, 0.3, 0.1), (0.6, 0.9, 0.2), (0.1, 0.8, 0.5), (0.2, 0.4, 0.9), (0.7, 0.1, 0.8), (0.9, 0.1, 0.4)] {
            let back = to_rgb(&k(), to_hsv(&k(), rgb(c.0, c.1, c.2))).map(f);
            for (x, y) in back.iter().zip([c.0, c.1, c.2]) {
                assert!((x - y).abs() < 1e-5, "{c:?}: {back:?}");
            }
        }
    }

    #[test]
    #[should_panic(expected = "outside retail's table of six")]
    fn a_hue_of_one_is_a_sector_retail_has_no_code_for() {
        to_rgb(&k(), [b(1.0), b(0.5), b(0.5)]);
    }

    #[test]
    fn the_plain_blend_is_a_per_channel_lerp_in_retails_order() {
        let out = blend(&k(), 0, rgb(1.0, 0.0, 0.5), rgb(0.0, 1.0, 0.5), b(0.25));
        assert_eq!(out, rgb(0.75, 0.25, 0.5));
    }

    #[test]
    fn the_hsv_blend_goes_one_way_round_the_hue_circle_by_bit_one() {
        let (red, blue) = (rgb(1.0, 0.0, 0.0), rgb(0.0, 0.0, 1.0));
        let near = blend(&k(), 1, red, blue, b(0.5));
        let far = blend(&k(), 3, red, blue, b(0.5));
        assert_ne!(near, far);
    }

    #[test]
    fn the_curve_scales_a_small_weight_pair_by_the_owners_colour_and_mixes_otherwise() {
        let a = (b(0.0), rgb(1.0, 1.0, 1.0));
        let c = (b(0.0), rgb(1.0, 1.0, 1.0));
        let owner = Some(rgb(0.5, 0.25, 0.125));
        assert_eq!(curve(&k(), 0, b(0.5), a, c, owner), rgb(0.5, 0.25, 0.125));
        let full = (b(1.0), rgb(1.0, 1.0, 1.0));
        assert_eq!(curve(&k(), 0, b(0.5), full, full, owner), rgb(1.0, 1.0, 1.0));
        assert_eq!(curve(&k(), 0, b(0.5), full, full, None), rgb(1.0, 1.0, 1.0));
    }
}
