//! A colour: how its three numbers are kept, and how a person sees them.
//!
//! | [`Kept`] | The three numbers are | Over 1 |
//! |---|---|---|
//! | `Screen` | what the display is sent, as the game blends and stores them | the colour, that many times |
//! | `Light` | shares of light, before the display's curve | light brighter than white |
//!
//! A person always picks a [`Colour`]: what the display shows, how strong
//! it is over white, and how much of it there is. [`Kept::read`] and
//! [`Kept::write`] go between the two and nothing else in Studio does.

/// Which way a stored colour's numbers are to be read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Kept {
    /// As the display is sent them (sRGB). The game's tags are: its
    /// combiners blend the stored numbers and write them to the frame.
    #[default]
    Screen,
    /// In linear light: a map's own sky, water and fog, and baked light.
    Light,
}

/// A colour as a person picks it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Colour {
    /// Red, green and blue as the display shows them, 0 to 1.
    pub shown: [f32; 3],
    /// How many times as strong as `shown` it is; 1 for anything a display
    /// can show.
    pub strength: f32,
    /// How much of it there is, 0 to 1.
    pub alpha: f32,
}

impl Default for Colour {
    fn default() -> Self {
        Self { shown: [1.0; 3], strength: 1.0, alpha: 1.0 }
    }
}

/// A share of light as a display is sent it, 0 to 1.
pub(crate) fn display(v: f32) -> f32 {
    if v >= 1.0 {
        return 1.0;
    }
    let v = v.max(0.0);
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// The light of what a display is sent.
pub(crate) fn light(v: f32) -> f32 {
    if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

impl Kept {
    /// The stored numbers as a person sees them. One stronger than white is
    /// white's share of it, that many times.
    pub(crate) fn read(self, raw: [f32; 4]) -> Colour {
        let clean = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let [r, g, b, a] = raw.map(clean);
        let strength = r.max(g).max(b).max(1.0);
        let shown = [r, g, b].map(|v| match self {
            Kept::Screen => v / strength,
            Kept::Light => display(v / strength),
        });
        Colour { shown, strength, alpha: a.min(1.0) }
    }

    /// The numbers `c` is stored as.
    pub(crate) fn write(self, c: Colour) -> [f32; 4] {
        let [r, g, b] = c.shown.map(|v| match self {
            Kept::Screen => v * c.strength,
            Kept::Light => light(v) * c.strength,
        });
        [r, g, b, c.alpha]
    }

    /// [`Self::write`] over the numbers there now, which stay to the bit
    /// when `c` is the colour they already are.
    pub(crate) fn put(self, was: [f32; 4], c: Colour) -> [f32; 4] {
        let now = self.read(was);
        let [r, g, b, _] = if now.shown == c.shown && now.strength == c.strength { was } else { self.write(c) };
        [r, g, b, if now.alpha == c.alpha { was[3] } else { c.alpha }]
    }

    /// The numbers of `raw`, kept `from` another way, kept this way.
    pub(crate) fn from(self, from: Kept, raw: [f32; 4]) -> [f32; 4] {
        if self == from { raw } else { self.write(from.read(raw)) }
    }

    /// What it says of the numbers, in a tooltip.
    pub(crate) fn says(self) -> &'static str {
        match self {
            Kept::Screen => "Kept as the screen shows it",
            Kept::Light => "Kept as light",
        }
    }
}

impl Colour {
    /// One a display can show, whole.
    pub(crate) fn plain(shown: [f32; 3]) -> Self {
        Self { shown, ..Self::default() }
    }

    /// As a fill: strength does not show in it.
    pub(crate) fn ink(self) -> [f32; 4] {
        let [r, g, b] = self.shown;
        [r, g, b, 1.0]
    }

    /// `#RRGGBB`, without its strength.
    pub(crate) fn hex(self) -> String {
        let [r, g, b] = self.bytes();
        format!("#{r:02X}{g:02X}{b:02X}")
    }

    pub(crate) fn bytes(self) -> [u8; 3] {
        self.shown.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
    }

    /// Its words: `#4A7F9C`, `#FFD9A0, 6 times`, `#FFFFFF, 40%`.
    pub(crate) fn words(self) -> String {
        let mut words = self.hex();
        if self.strength > 1.0 {
            let strength = format!("{:.2}", self.strength);
            words.push_str(&format!(", {} times", strength.trim_end_matches('0').trim_end_matches('.')));
        }
        if self.alpha < 1.0 {
            words.push_str(&format!(", {:.0}%", self.alpha * 100.0));
        }
        words
    }

    /// What a person would call it: `dark blue`, `pale orange`, `grey`.
    pub(crate) fn name(self) -> String {
        let [h, s, v] = to_hsv(self.shown);
        // Pale and washed out are told apart from grey by how much colour
        // there is, not by its share: near black has none to see.
        if s * v < 0.05 || s < 0.06 {
            return match v {
                v if v < 0.05 => "black",
                v if v < 0.3 => "dark grey",
                v if v < 0.7 => "grey",
                v if v < 0.95 => "light grey",
                _ => "white",
            }
            .to_owned();
        }
        let hue = match h * 360.0 {
            h if h < 15.0 => "red",
            h if h < 45.0 => "orange",
            h if h < 70.0 => "yellow",
            h if h < 165.0 => "green",
            h if h < 195.0 => "cyan",
            h if h < 255.0 => "blue",
            h if h < 290.0 => "purple",
            h if h < 340.0 => "pink",
            _ => "red",
        };
        let hue = if hue == "orange" && v < 0.6 { "brown" } else { hue };
        match (s, v) {
            (_, v) if v < 0.35 && hue != "brown" => format!("dark {hue}"),
            (s, _) if s < 0.35 => format!("pale {hue}"),
            _ => hue.to_owned(),
        }
    }
}

/// Hue, saturation and brightness, each 0 to 1. A grey's hue is 0.
pub(crate) fn to_hsv([r, g, b]: [f32; 3]) -> [f32; 3] {
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    let d = hi - lo;
    if hi <= 0.0 || d <= 0.0 {
        return [0.0, 0.0, hi.max(0.0)];
    }
    let h = if hi == r {
        (g - b) / d
    } else if hi == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [(h / 6.0).rem_euclid(1.0), d / hi, hi]
}

pub(crate) fn from_hsv([h, s, v]: [f32; 3]) -> [f32; 3] {
    let at = |n: f32| {
        let k = (n + h.rem_euclid(1.0) * 6.0) % 6.0;
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [at(5.0), at(3.0), at(1.0)]
}

/// The warmest and the coolest light there is a colour for, in kelvin.
pub(crate) const WARMTH: [f32; 2] = [1_700.0, 20_000.0];

/// The colour of what glows at `kelvin`, as a display shows it: 1,900 is a
/// candle, 5,500 noon, 10,000 a clear sky. As bright as a display goes.
pub(crate) fn warmth(kelvin: f32) -> [f32; 3] {
    glow(kelvin).map(display)
}

/// [`warmth`] as light: the Planckian locus of Kim and others (2002), then
/// sRGB's primaries.
fn glow(kelvin: f32) -> [f32; 3] {
    let t = kelvin.clamp(WARMTH[0], WARMTH[1]);
    let (i, i2) = (1e3 / t, 1e6 / (t * t));
    let i3 = i * i2;
    let x = if t <= 4_000.0 {
        -0.266_123_9 * i3 - 0.234_358_9 * i2 + 0.877_695_6 * i + 0.179_91
    } else {
        -3.025_846_9 * i3 + 2.107_037_9 * i2 + 0.222_634_7 * i + 0.240_39
    };
    let (x2, x3) = (x * x, x * x * x);
    let y = if t <= 2_222.0 {
        -1.106_381_4 * x3 - 1.348_110_2 * x2 + 2.185_558_3 * x - 0.202_196_8
    } else if t <= 4_000.0 {
        -0.954_947_6 * x3 - 1.374_185_9 * x2 + 2.091_37 * x - 0.167_488_67
    } else {
        3.081_758 * x3 - 5.873_387 * x2 + 3.751_13 * x - 0.370_014_83
    };
    let (cx, cz) = (x / y, (1.0 - x - y) / y);
    let rgb = [
        3.240_97 * cx - 1.537_383_2 - 0.498_610_76 * cz,
        -0.969_243_65 * cx + 1.875_967_5 + 0.041_555_06 * cz,
        0.055_630_08 * cx - 0.203_976_96 + 1.056_971_5 * cz,
    ];
    let most = rgb.into_iter().fold(f32::MIN, f32::max);
    rgb.map(|v| (v / most).max(0.0))
}

/// How warm `shown` is, in kelvin, when it is a colour something glows in.
/// `None` for a green, a purple, black, and anything as strong as paint.
pub(crate) fn kelvin(shown: [f32; 3]) -> Option<f32> {
    let most = shown.into_iter().fold(0.0, f32::max);
    if most <= 0.01 {
        return None;
    }
    let of = shown.map(|v| light(v) / light(most));
    // This only rises as it gets cooler, also where there is no blue yet.
    let cool = |c: [f32; 3]| c[2] + 0.5 * c[1] - c[0];
    let [mut lo, mut hi] = WARMTH;
    for _ in 0..24 {
        let mid = (lo * hi).sqrt();
        if cool(glow(mid)) < cool(of) { lo = mid } else { hi = mid }
    }
    let near = (lo * hi).sqrt();
    let off = glow(near).into_iter().zip(of).map(|(a, b)| (display(a) - display(b)).abs()).fold(0.0, f32::max);
    (off < 0.05).then_some(near)
}

/// A colour typed or pasted: `#RRGGBB`, `RGB`, `255 128 0`, `1.0, 0.5, 0`.
/// Three numbers are out of 255 when one is over 1 and none has a point.
pub(crate) fn parse(words: &str) -> Option<[f32; 3]> {
    let words = words.trim();
    let hex = words.strip_prefix('#').unwrap_or(words);
    if hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        let n = u32::from_str_radix(hex, 16).ok()?;
        return match hex.len() {
            6 => Some([16, 8, 0].map(|by| ((n >> by) & 0xFF) as f32 / 255.0)),
            3 => Some([8, 4, 0].map(|by| ((n >> by) & 0xF) as f32 / 15.0)),
            _ => None,
        };
    }
    let parts: Vec<f32> = words
        .trim_start_matches("rgb")
        .trim_matches(|c| c == '(' || c == ')')
        .split([',', ' ', ';', '\t'])
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().ok().filter(|v: &f32| v.is_finite() && *v >= 0.0))
        .collect::<Option<_>>()?;
    let [r, g, b] = parts.try_into().ok()?;
    let whole = !words.contains('.') && [r, g, b].into_iter().any(|v| v > 1.0);
    let of = [r, g, b].map(|v| if whole { v / 255.0 } else { v });
    of.into_iter().all(|v| v <= 1.0).then_some(of)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: [Kept; 2] = [Kept::Screen, Kept::Light];

    /// Every byte a packed colour can hold is the same byte after a person
    /// saw it, picked it and put it back, either way it is kept.
    #[test]
    fn every_byte_comes_back_as_it_was() {
        for byte in 0..=255u8 {
            let v = f32::from(byte) / 255.0;
            for kept in BOTH {
                let raw = [v, 1.0 - v, f32::from(byte / 2) / 255.0, v];
                let back = kept.write(kept.read(raw));
                for (a, b) in raw.into_iter().zip(back) {
                    assert_eq!((a * 255.0).round(), (b * 255.0).round(), "{kept:?} {byte}");
                }
            }
        }
    }

    /// A float colour nobody changed keeps its bits: over white, below
    /// nought and with a share that no display has.
    #[test]
    fn numbers_nobody_changed_keep_their_bits() {
        for raw in [[0.1, 0.2, 0.3, 1.0], [6.25, 0.013, 1.7, 0.4], [-0.5, 0.2, 0.0, 1.5], [0.0, -0.0, f32::MIN_POSITIVE, 1.0]] {
            for kept in BOTH {
                assert_eq!(kept.put(raw, kept.read(raw)).map(f32::to_bits), raw.map(f32::to_bits), "{kept:?} {raw:?}");
                // One part changed leaves the other's bits.
                let faint = kept.put(raw, Colour { alpha: 0.25, ..kept.read(raw) });
                assert_eq!((faint[0].to_bits(), faint[3]), (raw[0].to_bits(), 0.25));
            }
        }
    }

    #[test]
    fn light_over_white_is_a_colour_and_how_strong() {
        let c = Kept::Light.read([4.0, 2.0, 0.0, 1.0]);
        assert_eq!((c.strength, c.shown[0], c.shown[2]), (4.0, 1.0, 0.0));
        assert!((c.shown[1] - 0.735).abs() < 1e-3, "half the light is not half the number: {}", c.shown[1]);
        assert_eq!(Kept::Screen.read([4.0, 2.0, 0.0, 1.0]).shown, [1.0, 0.5, 0.0]);
        assert_eq!(c.words(), "#FFBC00, 4 times");
    }

    #[test]
    fn a_colour_kept_one_way_is_seen_the_same_kept_the_other() {
        let raw = [0.8, 0.3, 0.05, 1.0];
        let light = Kept::Light.from(Kept::Screen, raw);
        let (a, b) = (Kept::Screen.read(raw).shown, Kept::Light.read(light).shown);
        assert!(a.into_iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5), "{a:?} {b:?}");
        assert_eq!(Kept::Light.from(Kept::Light, raw), raw);
    }

    #[test]
    fn hue_saturation_and_brightness_go_there_and_back() {
        for shown in [[1.0, 0.0, 0.0], [0.2, 0.7, 0.4], [0.1, 0.1, 0.9], [0.9, 0.2, 0.8], [0.4, 0.4, 0.4], [0.0; 3]] {
            let back = from_hsv(to_hsv(shown));
            assert!(shown.into_iter().zip(back).all(|(a, b)| (a - b).abs() < 1e-5), "{shown:?} {back:?}");
        }
    }

    #[test]
    fn a_warm_light_is_orange_and_a_cool_one_blue() {
        let [r, _, b] = warmth(2_000.0);
        assert!(r == 1.0 && b < 0.3);
        let [r, _, b] = warmth(12_000.0);
        assert!(b == 1.0 && r < 0.9);
        assert!(warmth(6_600.0).into_iter().all(|v| v > 0.95), "daylight is white");
        for k in [1_900.0, 2_700.0, 4_000.0, 5_500.0, 9_000.0] {
            let back = kelvin(warmth(k)).unwrap();
            assert!((back / k - 1.0).abs() < 0.03, "{k} {back}");
        }
        assert_eq!((kelvin([0.1, 0.8, 0.1]), kelvin([0.0; 3])), (None, None));
    }

    #[test]
    fn a_colour_is_typed_three_ways() {
        assert_eq!(parse("#FF8000"), parse("255 128 0"));
        assert_eq!(parse("f80"), Some([1.0, 8.0 / 15.0, 0.0]));
        assert_eq!(parse("1.0, 0.5, 0"), Some([1.0, 0.5, 0.0]));
        assert_eq!(parse("rgb(0, 0, 1)"), Some([0.0, 0.0, 1.0]));
        for bad in ["", "#12", "1 2", "300 0 0", "1.5 0 0", "-1 0 0", "red"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_colour_has_a_plain_name() {
        for (shown, name) in [
            ([0.0; 3], "black"),
            ([0.5; 3], "grey"),
            ([1.0; 3], "white"),
            ([1.0, 0.0, 0.0], "red"),
            ([0.45, 0.25, 0.1], "brown"),
            ([0.05, 0.08, 0.25], "dark blue"),
            ([0.75, 0.85, 1.0], "pale blue"),
        ] {
            assert_eq!(Colour::plain(shown).name(), name);
        }
    }
}
