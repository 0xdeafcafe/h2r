//! What is done to many colours at once, and what a colour comes to with
//! it: warmer, round the wheel, richer, lighter, starker, then pulled towards one
//! colour, then laid along a gradient from dark to light, then stronger.

use key_curves::{Ease, Keyed};

use crate::ui::kit::colour::value::{Colour, display, from_hsv, light, to_hsv, warmth};

/// White light, and the ends the warmth bar pulls it to, in kelvin.
const WHITE: f32 = 6_600.0;
const PULL: [f32; 2] = [2_200.0, 20_000.0];
/// A whole bar of brightness is this many times lighter or darker.
const LIGHTER: f32 = 4.0;
/// A whole bar of contrast is this many times further from the middle.
const STARKER: f32 = 4.0;
/// The gradient's places go to this: a share of white, in hundredths.
pub(crate) const BRIGHTEST: f64 = 100.0;
/// The most stops a gradient is kept with.
pub(crate) const STOPS: usize = 16;

/// A colour the others are pulled towards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Toward {
    /// As the display shows it.
    pub colour: [f32; 3],
    /// 0 is not at all, 1 all the way.
    pub how_far: f32,
    /// Each stays as bright as it was.
    pub keep_brightness: bool,
}

impl Default for Toward {
    fn default() -> Self {
        Self { colour: [1.0; 3], how_far: 0.0, keep_brightness: true }
    }
}

/// Colours laid by how bright each was.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Ramp {
    /// How bright (0 black, 1 white), and the colour there, the darkest
    /// first.
    pub stops: Vec<(f32, [f32; 3])>,
    pub how_far: f32,
}

/// How far to shift them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shift {
    /// Degrees round the wheel.
    pub hue: f32,
    /// -1 is grey, 1 as strong a colour as there is.
    pub saturation: f32,
    /// -1 is a quarter as bright, 1 four times.
    pub brightness: f32,
    /// -1 is all one grey level, 1 four times as far from the middle.
    pub contrast: f32,
    /// -1 is cooler, 1 warmer.
    pub warmth: f32,
    pub toward: Toward,
    pub ramp: Ramp,
    /// How many times as strong a light is that can go over white.
    pub strength: f32,
}

impl Default for Shift {
    fn default() -> Self {
        Self { hue: 0.0, saturation: 0.0, brightness: 0.0, contrast: 0.0, warmth: 0.0, toward: Toward::default(), ramp: Ramp::default(), strength: 1.0 }
    }
}

/// How much light a colour gives, 0 to 1.
pub(crate) fn luminance(c: [f32; 3]) -> f32 {
    let [r, g, b] = c.map(light);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

impl Toward {
    fn of(&self, c: [f32; 3]) -> [f32; 3] {
        let to = if self.keep_brightness { as_bright(self.colour, luminance(c)) } else { self.colour };
        mix(c, to, self.how_far)
    }
}

/// `c` giving as much light as `want`.
fn as_bright(c: [f32; 3], want: f32) -> [f32; 3] {
    let have = luminance(c);
    let lights = if have > 0.0 { c.map(|v| light(v) * want / have) } else { [want; 3] };
    let most = lights.into_iter().fold(0.0, f32::max);
    // Too bright for the colour: towards white, which has room.
    let lights = if most > 1.0 {
        let k = (1.0 - want) / (most - want).max(1e-6);
        lights.map(|l| want + (l - want) * k)
    } else {
        lights
    };
    lights.map(display)
}

impl Ramp {
    /// Of a gradient as its field edits it, along [`BRIGHTEST`].
    pub(crate) fn along(k: &Keyed<[f32; 3]>, how_far: f32) -> Ramp {
        let place = |at: f64| (at / BRIGHTEST) as f32;
        let keys = k.curve().map_or(&[][..], |c| c.keys());
        let straight = keys.iter().all(|k| k.ease == Ease::Linear) && (1..=STOPS).contains(&keys.len());
        let stops = if straight {
            keys.iter().map(|k| (place(k.at), k.value)).collect()
        } else {
            // One that eases is read at as many places as are kept.
            let ats = (0..STOPS).map(|n| BRIGHTEST * n as f64 / (STOPS - 1) as f64);
            ats.map(|at| (place(at), k.at(at).map(|v| v.clamp(0.0, 1.0)))).collect()
        };
        Ramp { stops, how_far }
    }

    /// The colour laid where one is `bright`.
    fn at(&self, bright: f32) -> Option<[f32; 3]> {
        let after = self.stops.iter().position(|(p, _)| *p > bright);
        let (a, b) = match after {
            Some(0) => return self.stops.first().map(|s| s.1),
            None => return self.stops.last().map(|s| s.1),
            Some(k) => (&self.stops[k - 1], &self.stops[k]),
        };
        Some(mix(a.1, b.1, (bright - a.0) / (b.0 - a.0).max(1e-6)))
    }

    fn of(&self, c: [f32; 3]) -> [f32; 3] {
        self.at(display(luminance(c))).map_or(c, |to| mix(c, to, self.how_far))
    }

    fn is_nothing(&self) -> bool {
        self.how_far <= 0.0 || self.stops.is_empty()
    }
}

/// `c` `by` times as bright, no stronger than `most`.
fn brighter(c: Colour, by: f32, most: f32) -> Colour {
    let [h, s, v] = to_hsv(c.shown);
    let bright = v * c.strength * by;
    // Past what a screen shows, one that can be is stronger.
    let strength = bright.clamp(1.0, most.max(1.0));
    Colour { shown: from_hsv([h, s, (bright / strength).min(1.0)]), strength, ..c }
}

impl Shift {
    /// Whether every colour stays as it was.
    pub(crate) fn is_nothing(&self) -> bool {
        self.hue.rem_euclid(360.0) == 0.0
            && [self.saturation, self.brightness, self.contrast, self.warmth].iter().all(|v| *v == 0.0)
            && self.toward.how_far <= 0.0
            && self.ramp.is_nothing()
            && self.strength == 1.0
    }

    /// `c` shifted, no stronger than `most`. No shift is `c` to the bit,
    /// and how much of it there is never changes.
    pub(crate) fn of(&self, c: Colour, most: f32) -> Colour {
        let mut out = c;
        if self.warmth != 0.0 {
            let to = if self.warmth > 0.0 { PULL[0] } else { PULL[1] };
            let kelvin = WHITE * (to / WHITE).powf(self.warmth.abs().min(1.0));
            let (tint, white) = (warmth(kelvin), warmth(WHITE));
            let [_, _, v] = to_hsv(out.shown);
            let pulled = [0, 1, 2].map(|i| out.shown[i] * tint[i] / white[i].max(1e-3));
            let [h, s, _] = to_hsv(pulled);
            // As bright as it was: the bar under it is for that.
            out.shown = from_hsv([h, s, v]);
        }
        if self.hue != 0.0 || self.saturation != 0.0 {
            let [h, s, v] = to_hsv(out.shown);
            let k = self.saturation.clamp(-1.0, 1.0);
            // A grey has no hue to be stronger in.
            let s = if k < 0.0 { s * (1.0 + k) } else if s > 0.0 { s + (1.0 - s) * k } else { 0.0 };
            out.shown = from_hsv([h + self.hue / 360.0, s, v]);
        }
        if self.brightness != 0.0 {
            out = brighter(out, LIGHTER.powf(self.brightness.clamp(-1.0, 1.0)), most);
        }
        if self.contrast != 0.0 {
            // As `bitmap_edit::Recolour` has it, so a card is its pixels.
            let k = self.contrast.clamp(-1.0, 1.0);
            let by = if k < 0.0 { 1.0 + k } else { 1.0 + (STARKER - 1.0) * k };
            out.shown = out.shown.map(|v| (0.5 + (v - 0.5) * by).clamp(0.0, 1.0));
        }
        if self.toward.how_far > 0.0 {
            out.shown = self.toward.of(out.shown);
        }
        if !self.ramp.is_nothing() {
            out.shown = self.ramp.of(out.shown);
        }
        // A colour that stops at white has no strength to change.
        if self.strength != 1.0 && most > 1.0 {
            out = brighter(out, self.strength.max(0.0), most);
        }
        out
    }
}

/// What a picture is of, as far as a gradient minds: leaves turn another
/// colour than the rock behind them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Stuff {
    /// Colours, and pictures of anything else.
    #[default]
    Other,
    Ground,
    Rock,
    Leaves,
    Bark,
    /// A building, or a thing that stands in the level.
    Made,
    /// The fine grain laid over another picture.
    Detail,
}

/// Places in hundredths of white and their colours.
pub(crate) type Stops = &'static [(f64, u32)];

/// Gradients to begin from, one for each kind of picture, dark to light.
pub(crate) struct Ready {
    pub name: &'static str,
    /// Where the three under it say nothing.
    pub all: Stops,
    rock: Stops,
    leaves: Stops,
    bark: Stops,
}

impl Ready {
    const fn new(name: &'static str, all: Stops) -> Self {
        Self { name, all, rock: &[], leaves: &[], bark: &[] }
    }

    const fn with(mut self, [rock, leaves, bark]: [Stops; 3]) -> Self {
        (self.rock, self.leaves, self.bark) = (rock, leaves, bark);
        self
    }

    /// The one for pictures of `stuff`.
    pub(crate) fn on(&self, stuff: Stuff) -> Stops {
        let own = match stuff {
            Stuff::Rock => self.rock,
            Stuff::Leaves => self.leaves,
            Stuff::Bark => self.bark,
            Stuff::Other | Stuff::Ground | Stuff::Made | Stuff::Detail =>| Stuff::Ground | Stuff::Made => &[],
        };
        if own.is_empty() { self.all } else { own }
    }
}

/// They are ick's own.
pub(crate) const READY: [Ready; 12] = [
    Ready::new("Moonlit", &[(0.0, 0x070B16), (45.0, 0x2B4663), (100.0, 0xB4CEDF)]).with([
        &[(0.0, 0x080A14), (45.0, 0x33455F), (100.0, 0xBCC8DA)],
        &[(0.0, 0x050C12), (45.0, 0x21444C), (100.0, 0x9CC6C6)],
        &[(0.0, 0x05070E), (45.0, 0x22323F), (100.0, 0x8295A2)],
    ]),
    Ready::new("Dusk", &[(0.0, 0x23304F), (50.0, 0xA5695A), (100.0, 0xE0703A)]).with([
        &[(0.0, 0x23274A), (50.0, 0x8A6070), (100.0, 0xE08A5A)],
        &[(0.0, 0x1E2A2E), (50.0, 0x6B5A3C), (100.0, 0xD08A4A)],
        &[(0.0, 0x1C1E2E), (50.0, 0x5E4440), (100.0, 0xA86A4E)],
    ]),
    Ready::new("Autumn", &[(0.0, 0x24160E), (50.0, 0x7A4A22), (100.0, 0xD9A45A)]).with([
        &[(0.0, 0x2A2026), (50.0, 0x6E5652), (100.0, 0xC9A99A)],
        &[(0.0, 0x2E120A), (50.0, 0xA8431A), (100.0, 0xF0A63C)],
        &[(0.0, 0x1A1210), (50.0, 0x4E3A30), (100.0, 0x9C8670)],
    ]),
    Ready::new("Snow", &[(0.0, 0x4A5A70), (45.0, 0xB4C4D4), (100.0, 0xF4F8FC)]).with([
        &[(0.0, 0x2E3640), (50.0, 0x7C8894), (100.0, 0xDCE4EA)],
        &[(0.0, 0x24343A), (45.0, 0x8CA4AA), (100.0, 0xEAF2F4)],
        &[(0.0, 0x22262C), (50.0, 0x5C6268), (100.0, 0xB8C0C6)],
    ]),
    Ready::new("Cold morning", &[(0.0, 0x30405C), (50.0, 0x8CA3BC), (100.0, 0xDDE6EE)]),
    Ready::new("Dry grass", &[(0.0, 0x2B2414), (50.0, 0x8A7440), (100.0, 0xE6D8A4)]).with([
        &[(0.0, 0x2A2620), (50.0, 0x7E7260), (100.0, 0xD8CDB8)],
        &[(0.0, 0x26240E), (50.0, 0x86803A), (100.0, 0xD8D08A)],
        &[(0.0, 0x1E1A14), (50.0, 0x5C5040), (100.0, 0xAA9C84)],
    ]),
    Ready::new("Burnt", &[(0.0, 0x0C0A0A), (50.0, 0x3A2E28), (100.0, 0x8A7668)]).with([
        &[(0.0, 0x100E10), (50.0, 0x3E3838), (100.0, 0x867C78)],
        &[(0.0, 0x0A0808), (50.0, 0x2E221C), (100.0, 0x6E5240)],
        &[(0.0, 0x060505), (50.0, 0x1E1A18), (100.0, 0x4E4642)],
    ]),
    Ready::new("Covenant", &[(0.0, 0x2A2350), (50.0, 0x7464FF), (100.0, 0x41FAF5)]).with([
        &[(0.0, 0x1C1838), (50.0, 0x5C4A9A), (100.0, 0xB4A8F0)],
        &[(0.0, 0x1A1040), (50.0, 0x8A3CC8), (100.0, 0xF07CE8)],
        &[(0.0, 0x140E24), (50.0, 0x3E2C64), (100.0, 0x8E7AC0)],
    ]),
    Ready::new("Forerunner", &[(0.0, 0x3C4468), (50.0, 0x657396), (100.0, 0xCBCCE7)]),
    Ready::new("Washed out", &[(0.0, 0x6C6C70), (50.0, 0xA5A5A8), (100.0, 0xDADADA)]),
    Ready::new("Wet", &[(0.0, 0x0B1012), (55.0, 0x3A4A48), (100.0, 0xA8BCB8)]).with([
        &[(0.0, 0x0C1014), (55.0, 0x3C464C), (100.0, 0xAEBCC4)],
        &[(0.0, 0x08140C), (55.0, 0x2C5230), (100.0, 0x9CC48C)],
        &[(0.0, 0x0C0A08), (55.0, 0x3A3028), (100.0, 0x8C7C6C)],
    ]),
    Ready::new("Alien", &[(0.0, 0x140A26), (50.0, 0x2E7A6A), (100.0, 0xC8F08A)]).with([
        &[(0.0, 0x1A1030), (50.0, 0x5A4A8A), (100.0, 0xC4B0E8)],
        &[(0.0, 0x26082C), (50.0, 0xB03A7A), (100.0, 0xFFB45A)],
        &[(0.0, 0x0E1020), (50.0, 0x2C4A5A), (100.0, 0x7EB0A8)],
    ]),
];

/// A stop's colour out of its `0xRRGGBB`.
pub(crate) fn ink(word: u32) -> [f32; 3] {
    [16, 8, 0].map(|by| ((word >> by) & 0xff) as f32 / 255.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use key_curves::{Curve, Key};

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.into_iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    #[test]
    fn no_shift_is_the_colour_to_the_bit() {
        let c = Colour { shown: [0.123, 0.456, 0.789], strength: 3.3, alpha: 0.4 };
        assert_eq!(Shift::default().of(c, 10.0), c);
        assert!(Shift::default().is_nothing());
    }

    #[test]
    fn a_third_of_a_turn_is_red_to_green() {
        let red = Colour::plain([1.0, 0.0, 0.0]);
        assert!(close(Shift { hue: 120.0, ..Shift::default() }.of(red, 1.0).shown, [0.0, 1.0, 0.0]));
        assert!(close(Shift { hue: -120.0, ..Shift::default() }.of(red, 1.0).shown, [0.0, 0.0, 1.0]));
    }

    #[test]
    fn a_grey_stays_grey_however_strong_the_colours_are_made() {
        let grey = Colour::plain([0.4; 3]);
        let more = Shift { saturation: 1.0, hue: 90.0, ..Shift::default() };
        assert!(close(more.of(grey, 1.0).shown, [0.4; 3]));
        let blue = Colour::plain([0.2, 0.4, 0.8]);
        assert!(close(Shift { saturation: -1.0, ..Shift::default() }.of(blue, 1.0).shown, [0.8; 3]));
    }

    /// A light goes over white where it can, and a tag's colour stops at
    /// white.
    #[test]
    fn brighter_goes_into_strength_only_where_there_is_any() {
        let c = Colour::plain([0.5, 0.25, 0.125]);
        let up = Shift { brightness: 1.0, ..Shift::default() };
        let lamp = up.of(c, 100.0);
        assert!((lamp.strength - 2.0).abs() < 1e-4 && close(lamp.shown, [1.0, 0.5, 0.25]));
        let paint = up.of(c, 1.0);
        assert!(paint.strength == 1.0 && close(paint.shown, [1.0, 0.5, 0.25]));
        let down = Shift { brightness: -1.0, ..Shift::default() }.of(lamp, 100.0);
        assert!(down.strength == 1.0 && close(down.shown, [0.5, 0.25, 0.125]), "and back again");
    }

    #[test]
    fn strength_changes_a_light_and_leaves_a_painted_colour() {
        let c = Colour::plain([1.0, 0.5, 0.25]);
        let twice = Shift { strength: 2.0, ..Shift::default() };
        assert!((twice.of(c, 100.0).strength - 2.0).abs() < 1e-4);
        assert_eq!(twice.of(c, 1.0), c);
    }

    #[test]
    fn warmer_is_redder_and_as_bright() {
        let c = Colour { alpha: 0.5, ..Colour::plain([0.8, 0.8, 0.8]) };
        let warm = Shift { warmth: 1.0, ..Shift::default() }.of(c, 1.0);
        assert!(warm.shown[0] > warm.shown[1] && warm.shown[1] > warm.shown[2]);
        assert!((warm.shown[0] - 0.8).abs() < 1e-4 && warm.alpha == 0.5);
        let cool = Shift { warmth: -1.0, ..Shift::default() }.of(c, 1.0);
        assert!(cool.shown[2] > cool.shown[0]);
    }

    #[test]
    fn all_the_way_towards_a_colour_is_that_colour_or_as_bright_as_it_was() {
        let orange = [0.88, 0.44, 0.23];
        let was = Colour::plain([0.2, 0.3, 0.6]);
        let to = |keep_brightness| Shift { toward: Toward { colour: orange, how_far: 1.0, keep_brightness }, ..Shift::default() }.of(was, 1.0).shown;
        assert!(close(to(false), orange));
        assert!((luminance(to(true)) - luminance(was.shown)).abs() < 1e-3);
        assert!(to(true)[0] > to(true)[2], "orange: {:?}", to(true));
        let white = Shift { toward: Toward { colour: orange, how_far: 1.0, keep_brightness: true }, ..Shift::default() };
        assert!(close(white.of(Colour::plain([1.0; 3]), 1.0).shown, [1.0; 3]), "white has no room for it");
    }

    #[test]
    fn a_gradient_goes_by_how_bright_a_colour_is() {
        let stops = |ease| {
            let keys = vec![Key::eased(0.0, [0.0, 0.0, 1.0], ease), Key::eased(100.0, [1.0, 0.0, 0.0], ease)];
            Keyed::Curve(Curve::new(keys).unwrap())
        };
        let ramp = Ramp::along(&stops(Ease::Linear), 1.0);
        assert_eq!(ramp.stops, [(0.0, [0.0, 0.0, 1.0]), (1.0, [1.0, 0.0, 0.0])]);
        let laid = Shift { ramp, ..Shift::default() };
        assert!(close(laid.of(Colour::plain([0.0; 3]), 1.0).shown, [0.0, 0.0, 1.0]));
        assert!(close(laid.of(Colour::plain([1.0; 3]), 1.0).shown, [1.0, 0.0, 0.0]));
        assert_eq!(Ramp::along(&stops(Ease::Smooth), 1.0).stops.len(), STOPS, "one that eases is read all along");
    }

    #[test]
    fn the_ready_ones_go_from_dark_to_light() {
        for ready in READY {
            for stuff in [Stuff::Other, Stuff::Ground, Stuff::Rock, Stuff::Leaves, Stuff::Bark, Stuff::Made, Stuff::Detail] {
                let stops = ready.on(stuff);
                let climbs = |w: &[(f64, u32)]| w[0].0 < w[1].0 && luminance(ink(w[0].1)) < luminance(ink(w[1].1));
                assert!((2..=STOPS).contains(&stops.len()) && stops.windows(2).all(climbs), "{} on {stuff:?}", ready.name);
            }
        }
        assert_eq!(ink(0xE0703A).map(|v| (v * 255.0).round()), [224.0, 112.0, 58.0]);
    }
}
