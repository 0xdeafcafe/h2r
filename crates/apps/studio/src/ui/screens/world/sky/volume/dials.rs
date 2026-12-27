//! The numbers and colours of the clouds with depth, each a row of the pane
//! under the band it is in.

use sky_clouds::SkyClouds;

use crate::app::clouds_hands::{self, WIND_MAX};
use crate::ui::screens::world::gauges;

/// Which fields a number stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Of {
    Field(&'static str),
    /// The cover, and the light its weather lets through.
    Cover,
    /// All the parts of a cloud at once.
    Size,
    Towards,
    Speed,
}

/// Whether a number is there and can be changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum When {
    Always,
    /// While the painted sky does not place the clouds.
    Own,
    /// While it does.
    Painted,
    /// While the painted clouds are kept.
    Kept,
}

#[derive(Debug, PartialEq)]
pub(super) struct Dial {
    pub id: &'static str,
    pub name: &'static str,
    pub does: &'static str,
    pub of: Of,
    /// As they are shown.
    pub ends: [f32; 2],
    pub unit: &'static str,
    /// The number shown for a field of 1.
    pub times: f32,
    pub when: When,
}

pub(super) struct Tint {
    pub id: &'static str,
    pub name: &'static str,
    pub does: &'static str,
    pub fields: [&'static str; 3],
    /// A light, that can be stronger than white. The others are paint.
    pub light: bool,
}

/// A yes or no.
pub(super) struct Tick {
    pub id: &'static str,
    pub name: &'static str,
    pub words: &'static str,
    pub does: &'static str,
    pub field: &'static str,
}

pub(super) enum Line {
    Dial(Dial),
    Tint(Tint),
    Tick(Tick),
}

pub(super) struct Band {
    pub id: &'static str,
    pub name: &'static str,
    pub lines: &'static [Line],
}

const PERCENT: &str = "%";
const UNITS: &str = "units";
const DEGREES: &str = "\u{b0}";
const TIMES: &str = "\u{d7}";

const fn dial(id: &'static str, field: &'static str, name: &'static str, does: &'static str, ends: [f32; 2], unit: &'static str, times: f32) -> Dial {
    Dial { id, name, does, of: Of::Field(field), ends, unit, times, when: When::Always }
}

const fn share(id: &'static str, field: &'static str, name: &'static str, does: &'static str) -> Line {
    Line::Dial(dial(id, field, name, does, [0.0, 100.0], PERCENT, 100.0))
}

const fn number(id: &'static str, field: &'static str, name: &'static str, does: &'static str, ends: [f32; 2], unit: &'static str) -> Line {
    Line::Dial(dial(id, field, name, does, ends, unit, 1.0))
}

const fn percent(id: &'static str, field: &'static str, name: &'static str, does: &'static str, ends: [f32; 2]) -> Line {
    Line::Dial(dial(id, field, name, does, ends, PERCENT, 100.0))
}

const fn painted(id: &'static str, field: &'static str, name: &'static str, does: &'static str, ends: [f32; 2], unit: &'static str, times: f32) -> Line {
    Line::Dial(Dial { when: When::Painted, ..dial(id, field, name, does, ends, unit, times) })
}

/// A number of the painted clouds that are kept.
const fn kept(id: &'static str, field: &'static str, name: &'static str, does: &'static str) -> Line {
    Line::Dial(Dial { when: When::Kept, ..dial(id, field, name, does, [0.0, 90.0], DEGREES, 1.0) })
}

const fn tint(id: &'static str, name: &'static str, does: &'static str, fields: [&'static str; 3], light: bool) -> Line {
    Line::Tint(Tint { id, name, does, fields, light })
}

pub(super) const COVER: &str = "clouds-cover";
/// How solid they are, by the one or the other: a layer has a density, or how
/// much a whole cloud hides.
pub(super) const DENSITY: &str = "clouds-density";
pub(super) const OPACITY: &str = "clouds-solid";

pub(super) static BANDS: [Band; 7] = [
    Band {
        id: "clouds-shape",
        name: "Shape",
        lines: &[
            Line::Dial(Dial { of: Of::Cover, when: When::Own, ..dial(COVER, "coverage", "Cover", "How much of the sky is cloud. The sun is dimmer under more of it", [0.0, 100.0], PERCENT, 100.0) }),
            Line::Dial(Dial { of: Of::Size, when: When::Own, ..dial("clouds-size", "shape_size", "Size", "How large a cloud is, with all its parts", [300.0, 8_000.0], UNITS, 1.0) }),
            share("clouds-kind", "cloud_type", "Heaped", "0 is flat sheets, 50 is heaps, and 100 is towers"),
            share("clouds-joined", "deck", "Joined up", "0 is separate clouds, and 100 is one sheet with gaps in it"),
            percent(OPACITY, "opacity", "Solid", "How much of the sky a whole cloud hides", [5.0, 95.0]),
            Line::Dial(dial(DENSITY, "density", "Solid", "How soon they hide what is behind them", [1.0, 100.0], "", 1_000.0)),
            share("clouds-wisps", "style", "Wispy", "0 is round and billowed, and 100 is wisps"),
            number("clouds-stretch", "stretch", "Drawn out", "How many times longer than wide they are, along the wind", [1.0, 16.0], TIMES),
        ],
    },
    Band {
        id: "clouds-place",
        name: "Height and wind",
        lines: &[
            number("clouds-height", "altitude", "Height", "How far up their undersides are", [-3_000.0, 8_000.0], UNITS),
            number("clouds-depth", "thickness", "Depth", "From their undersides to the highest tops", [50.0, 5_000.0], UNITS),
            Line::Dial(Dial { of: Of::Towards, ..dial("clouds-towards", "wind.x", "Blow towards", "0 is north, and 90 is west", [0.0, 360.0], DEGREES, 1.0) }),
            Line::Dial(Dial { of: Of::Speed, ..dial("clouds-speed", "wind.x", "Speed", "How far they go in a second", [0.0, WIND_MAX], UNITS, 1.0) }),
        ],
    },
    Band {
        id: "clouds-light",
        name: "Light",
        lines: &[
            tint("clouds-sun-colour", "Sunlit side", "The colour the sun gives them. The hour colours it as well", ["sun_tint.r", "sun_tint.g", "sun_tint.b"], true),
            percent("clouds-sun", "sun_strength", "Sunlight", "How bright the side to the sun is", [0.0, 300.0]),
            percent("clouds-sky", "sky_strength", "Light of the sky", "How much they take of the colours round them: the sides away from the sun", [0.0, 800.0]),
            share("clouds-under", "ambient_bottom", "Underneath", "How much of the sky's light gets to their undersides"),
            percent("clouds-ground", "bounce", "From the ground", "The light the ground and the horizon send up to them", [0.0, 200.0]),
            share("clouds-rim", "silver", "Bright rims", "How the edges of those in front of the sun light up"),
            percent("clouds-inside", "multi", "Glow inside", "How far the light gets into them. Less is darker middles", [0.0, 95.0]),
            share("clouds-cracks", "powder", "Dark creases", "How dark it is between the billows"),
            percent("clouds-beams", "shafts", "Sunbeams", "The light that comes down through the gaps", [0.0, 400.0]),
            share("clouds-contrast", "contrast", "Contrast", "How far apart their light and dark sides are"),
            tint("clouds-shade", "Shade", "The light on them where the sky is not drawn", ["ambient.r", "ambient.g", "ambient.b"], true),
        ],
    },
    Band {
        id: "clouds-edges",
        name: "Edges",
        lines: &[
            percent("clouds-soft", "softness", "Soft", "10 is a crisp edge, and 100 is a veil", [10.0, 100.0]),
            share("clouds-broken", "detail", "Broken up", "How much is eaten out of their edges"),
            share("clouds-frayed", "edge", "Frayed", "How torn the thinnest parts are"),
            number("clouds-pulled", "streak", "Pulled", "How far the torn parts are drawn out along the wind", [1.0, 16.0], TIMES),
            percent("clouds-curl", "curl", "Curled", "How far the wisps turn in on themselves", [0.0, 200.0]),
            share("clouds-thin", "thin", "See through", "How much shows through the thinnest parts"),
            number("clouds-detail", "detail_size", "Size of the detail", "How large the small billows are", [50.0, 2_000.0], UNITS),
            number("clouds-fray-size", "edge_size", "Size of the fraying", "Of the small billows", [0.05, 4.0], TIMES),
        ],
    },
    Band {
        id: "clouds-high",
        name: "High streaks",
        lines: &[
            share("clouds-high-cover", "cirrus", "Cover", "How much of the sky has thin streaks high over the clouds"),
            number("clouds-high-height", "cirrus_altitude", "Height", "How far up they are", [1_000.0, 15_000.0], UNITS),
            number("clouds-high-size", "cirrus_size", "Size", "How large they are", [2_000.0, 40_000.0], UNITS),
            number("clouds-high-stretch", "cirrus_stretch", "Drawn out", "How many times longer than wide they are, along the wind", [1.0, 16.0], TIMES),
        ],
    },
    Band {
        id: "clouds-painted",
        name: "The painted sky",
        lines: &[
            Line::Tick(Tick {
                id: "clouds-paint-keep",
                name: "Painted clouds",
                words: "Keep them too",
                does: "They stay low in the sky, under these. Off, only these are in the sky while the game draws them",
                field: "keep_painted",
            }),
            kept("clouds-paint-low", "blend_low_deg", "All paint under", "Lower than this the painted clouds are seen and not these"),
            kept("clouds-paint-high", "blend_high_deg", "None over", "Higher than this these are seen and not the painted ones"),
            painted("clouds-paint-cover", "paint_mean", "Cover", "How full a painted cloud is", [2.0, 95.0], PERCENT, 100.0),
            painted("clouds-paint-spread", "paint_spread", "Unlike", "How much fuller the brightest are than the faintest", [0.0, 100.0], PERCENT, 100.0),
            painted("clouds-paint-gain", "paint_gain", "Read as", "How bright the painting is taken to be", [10.0, 400.0], PERCENT, 100.0),
            painted("clouds-paint-top", "paint_height", "Tops follow it", "How much lower the thin parts are than the full ones", [0.0, 100.0], PERCENT, 100.0),
            painted("clouds-paint-detail", "paint_detail", "Its detail", "How much its small marks cut into them", [0.0, 200.0], PERCENT, 100.0),
            painted("clouds-paint-grain", "paint_grain", "Its grain", "How much of its finest marks are on them", [0.0, 200.0], PERCENT, 100.0),
            painted("clouds-paint-even", "paint_slant", "Even all over", "0 is thicker towards the horizon, and 100 is the same everywhere", [0.0, 100.0], PERCENT, 100.0),
            painted("clouds-paint-gaps", "paint_clear_share", "Left clear", "How much of the painted cloud is gaps", [0.0, 30.0], PERCENT, 100.0),
            painted("clouds-paint-full", "paint_opaque_share", "Left full", "How much of it is as full as can be", [0.0, 30.0], PERCENT, 100.0),
            share("clouds-paint-tones", "paint", "Painted colours", "How far their light goes to the three colours under this"),
            share("clouds-paint-side", "side", "Warm to the sun", "How much warmer those colours are on the sun's side"),
            tint("clouds-tone-lit", "Lit", "The painted colour of the brightest parts", ["lit_tone.r", "lit_tone.g", "lit_tone.b"], false),
            tint("clouds-tone-mid", "Middle", "The painted colour between them", ["mid_tone.r", "mid_tone.g", "mid_tone.b"], false),
            tint("clouds-tone-dark", "Dark", "The painted colour of the darkest parts", ["shadow_tone.r", "shadow_tone.g", "shadow_tone.b"], false),
        ],
    },
    Band {
        id: "clouds-far",
        name: "Far off",
        lines: &[
            number("clouds-apart", "weather_size", "Banks", "How far it is from one bank of clouds to the next", [4_000.0, 60_000.0], UNITS),
            number("clouds-reach", "max_distance", "Seen as far as", "Further off than this none are drawn", [5_000.0, 80_000.0], UNITS),
            number("clouds-horizon", "horizon_fade_deg", "Fade out under", "They thin out from this far over the horizon down to it", [0.0, 30.0], DEGREES),
        ],
    },
];

impl Dial {
    /// The fields it changes.
    pub(super) fn fields(&self) -> &'static [&'static str] {
        match self.of {
            Of::Field(_) | Of::Cover => std::slice::from_ref(self.field()),
            Of::Size => &["shape_size", "detail_size", "weather_size"],
            Of::Towards | Of::Speed => &["wind.x", "wind.y"],
        }
    }

    fn field(&self) -> &'static &'static str {
        let name = match self.of {
            Of::Field(name) => name,
            _ => "coverage",
        };
        sky_clouds::FIELDS.iter().map(|(field, _)| field).find(|field| **field == name).unwrap_or(&"coverage")
    }

    /// What it says of `layer`.
    pub(super) fn read(&self, layer: &SkyClouds) -> f32 {
        match self.of {
            Of::Field(name) => layer.field(name).unwrap_or(0.0) * self.times,
            Of::Cover => layer.coverage * self.times,
            Of::Size => layer.shape_size,
            Of::Towards => clouds_hands::blows(layer).0,
            Of::Speed => clouds_hands::blows(layer).1,
        }
    }

    /// The fields of `layer` that make it say `shown`.
    pub(super) fn sets(&self, layer: &SkyClouds, shown: f32) -> Vec<(&'static str, f32)> {
        let (azimuth, speed) = clouds_hands::blows(layer);
        match self.of {
            Of::Field("blend_low_deg") => vec![("blend_low_deg", shown.min(layer.blend_high_deg - 0.5).max(0.0))],
            Of::Field("blend_high_deg") => vec![("blend_high_deg", shown.max(layer.blend_low_deg + 0.5).min(90.0))],
            Of::Field(name) => vec![(name, shown / self.times)],
            Of::Cover => vec![("coverage", shown / self.times)],
            Of::Size => clouds_hands::sized(layer, shown),
            Of::Towards => clouds_hands::blown(shown, speed).to_vec(),
            Of::Speed => clouds_hands::blown(azimuth, shown).to_vec(),
        }
    }

    /// `layer` with this at `shown`.
    pub(super) fn at(&self, layer: &SkyClouds, shown: f32) -> SkyClouds {
        let mut out = *layer;
        for (field, v) in self.sets(layer, shown) {
            out.set_field(field, v);
        }
        out
    }

    /// The places it is shown with.
    pub(super) fn places(&self) -> usize {
        if self.unit == PERCENT { 0 } else { gauges::places(self.ends[0], self.ends[1]) }
    }

    /// `shown` with its unit.
    pub(super) fn says(&self, shown: f32) -> String {
        let places = self.places();
        let space = if self.unit == UNITS || self.unit == PERCENT { " " } else { "" };
        format!("{shown:.places$}{space}{}", self.unit)
    }

    /// Whether it is a row of `layer`'s: how solid they are is one number of
    /// the two.
    pub(super) fn there(&self, layer: &SkyClouds) -> bool {
        match self.id {
            DENSITY => layer.opacity <= 0.0,
            OPACITY => layer.opacity > 0.0,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dials() -> impl Iterator<Item = &'static Dial> {
        BANDS.iter().flat_map(|band| band.lines).filter_map(|line| match line {
            Line::Dial(dial) => Some(dial),
            Line::Tint(_) | Line::Tick(_) => None,
        })
    }

    /// Every number is a field the march has, and the layer runs at both its
    /// ends.
    #[test]
    fn every_number_can_go_to_both_its_ends() {
        let layer = SkyClouds { wind: [3.0, -4.0], ..SkyClouds::default() };
        for dial in dials() {
            assert!(!dial.does.is_empty() && dial.ends[0] < dial.ends[1], "{}", dial.id);
            for end in dial.ends {
                let at = dial.at(&layer, end);
                assert_eq!(at.check(), Ok(()), "{} at {end}", dial.id);
                let slack = if matches!(dial.of, Of::Field("blend_low_deg" | "blend_high_deg")) { 90.0 } else { 0.01 };
                let off = (dial.read(&at) - end).abs();
                assert!(off <= slack * end.abs().max(1.0) || (dial.of == Of::Towards && (off - 360.0).abs() < 0.1), "{} at {end}: {}", dial.id, dial.read(&at));
            }
        }
    }

    #[test]
    fn a_number_changes_the_fields_it_says_and_no_others() {
        let layer = SkyClouds { wind: [3.0, -4.0], ..SkyClouds::default() };
        for dial in dials() {
            let at = dial.at(&layer, (dial.ends[0] + dial.ends[1]) * 0.5);
            for field in crate::app::clouds::changed(&layer, &at) {
                assert!(dial.fields().contains(&field), "{} moved {field}", dial.id);
            }
        }
    }

    #[test]
    fn every_colour_is_of_fields_the_march_has_and_no_row_is_twice_there() {
        let layer = SkyClouds::default();
        let mut ids = Vec::new();
        for line in BANDS.iter().flat_map(|band| band.lines) {
            match line {
                Line::Dial(dial) => ids.push(dial.id),
                Line::Tint(tint) => {
                    assert!(tint.fields.iter().all(|f| layer.field(f).is_some()), "{}", tint.id);
                    ids.push(tint.id);
                }
                Line::Tick(tick) => {
                    assert!(sky_clouds::tag::FLAG_NAMES.contains(&tick.field), "{}", tick.id);
                    ids.push(tick.id);
                }
            }
        }
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count);
    }

    #[test]
    fn solid_is_one_number_of_the_two() {
        let there = |opacity: f32| {
            let layer = SkyClouds { opacity, ..SkyClouds::default() };
            dials().filter(|d| d.name == "Solid" && d.there(&layer)).map(|d| d.id).collect::<Vec<_>>()
        };
        assert_eq!((there(0.0), there(0.6)), (vec![DENSITY], vec![OPACITY]));
    }
}
