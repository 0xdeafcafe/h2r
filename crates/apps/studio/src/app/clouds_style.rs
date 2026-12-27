//! The Clouds pane's ready-made skies (docs/apps/studio/clouds-editor.md,
//! "Ready-made"): the kinds of cloud as sets of `clds` field values, each a
//! card of the pane and `clouds.style {name}`.
//!
//! A style sets the layer's shape: its cover, height, depth, kind, billows
//! or wisps, towers or decks, stretch, edges and its noise tiles, every one
//! of [`SHAPE`] in every style, so a style replaces the last one whole. It
//! places the clouds itself, so the painted sky no longer does
//! (`paint_shape` 0). It keeps the layer's light (the sun's tint and
//! strength, the sky's light, the painted tones), its wind, its offset
//! and its reach: those are the map's, not the cloud's. A style made for one
//! light ([`Style::light`]) brings that, and the next one puts daylight back.
//! Lengths are world units. **Clear** sets the cover and the cirrus to none and
//! keeps the rest.
use sky_clouds::SkyClouds;

use crate::app::App;
use crate::app::clouds::{self, Wrote};

/// The fields a style sets, in this order in [`Style::values`].
pub const SHAPE: [&str; 24] = [
    "coverage",
    "altitude",
    "thickness",
    "density",
    "opacity",
    "cloud_type",
    "style",
    "deck",
    "stretch",
    "curl",
    "detail",
    "softness",
    "shape_size",
    "detail_size",
    "weather_size",
    "edge",
    "edge_size",
    "streak",
    "thin",
    "cirrus",
    "cirrus_altitude",
    "cirrus_size",
    "cirrus_stretch",
    PAINTED,
];

/// Whether the painted sky places the clouds.
const PAINTED: &str = "paint_shape";

/// One style: its `clouds.style` name, the card's words, and the values
/// of [`SHAPE`] (`None` for Clear: only the cover and the cirrus).
#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub name: &'static str,
    pub label: &'static str,
    /// What it looks like, in a word or two under its name.
    pub looks: &'static str,
    pub about: &'static str,
    pub values: Option<[f32; 24]>,
    /// The light it is made for, in place of the map's: the sun's or moon's
    /// tint on it, and how strong that is.
    pub light: Option<([f32; 3], f32)>,
}

/// The styles, in the cards' order: three across.
pub const STYLES: [Style; 10] = [
    Style {
        name: "cumulus",
        label: "Cumulus",
        looks: "Fair weather",
        about: "Separate heaps with clear sky between them",
        #[rustfmt::skip]
        values: Some([
            // cover, height, depth, density, opacity, kind, wisps, deck
            0.55, 1400.0, 1000.0, 0.04, 0.0, 0.5, 0.2, 0.1,
            // stretch, curl, detail, softness, size, detail's size, weather's size
            1.1, 0.6, 0.7, 0.45, 1800.0, 300.0, 12000.0,
            // edge, its size, streak, thin
            0.5, 0.35, 1.5, 0.4,
            // cirrus, its height, size and stretch; painted
            0.0, 6000.0, 14000.0, 6.0, 0.0,
        ]),
        light: None,
    },
    Style {
        name: "cumulonimbus",
        label: "Nimbus",
        looks: "Storm towers",
        about: "Tall and dark underneath, with a thin veil high over them",
        #[rustfmt::skip]
        values: Some([
            0.5, 600.0, 3600.0, 0.06, 0.0, 1.0, 0.05, 0.0,
            1.0, 0.3, 0.9, 0.3, 4000.0, 500.0, 20000.0,
            0.4, 0.35, 1.5, 0.4,
            0.2, 6000.0, 14000.0, 4.0, 0.0,
        ]),
        light: None,
    },
    Style {
        name: "torn",
        label: "Torn",
        looks: "Wisps on the wind",
        about: "Thin rags pulled out along the wind. They take a low sun or a moon well",
        #[rustfmt::skip]
        values: Some([
            0.5, 1200.0, 450.0, 0.018, 0.0, 0.3, 0.9, 0.4,
            2.5, 1.5, 0.95, 0.7, 1700.0, 320.0, 20000.0,
            0.7, 0.35, 3.0, 0.4,
            0.35, 6000.0, 14000.0, 6.0, 0.0,
        ]),
        light: None,
    },
    Style {
        name: "stratocumulus",
        label: "Stratocumulus",
        looks: "Broken rolls",
        about: "Low rolls and patches with some sky between them",
        #[rustfmt::skip]
        values: Some([
            0.65, 800.0, 900.0, 0.035, 0.0, 0.3, 0.2, 0.7,
            1.8, 0.4, 0.7, 0.5, 4000.0, 600.0, 20000.0,
            0.4, 0.35, 1.5, 0.4,
            0.0, 6000.0, 14000.0, 6.0, 0.0,
        ]),
        light: None,
    },
    Style {
        name: "altocumulus",
        label: "Altocumulus",
        looks: "Small and high",
        about: "Small puffs in rows, high up: a mackerel sky",
        #[rustfmt::skip]
        values: Some([
            0.72, 2600.0, 450.0, 0.03, 0.0, 0.4, 0.15, 0.4,
            1.4, 0.4, 0.7, 0.5, 1000.0, 200.0, 16000.0,
            0.4, 0.35, 1.5, 0.4,
            0.0, 6000.0, 14000.0, 6.0, 0.0,
        ]),
        light: None,
    },
    Style {
        name: "cirrus",
        label: "Cirrus",
        looks: "High streaks",
        about: "Thin streaks, high up, that hide no sun",
        #[rustfmt::skip]
        values: Some([
            0.6, 3000.0, 500.0, 0.01, 0.0, 0.2, 1.0, 0.5,
            4.0, 2.0, 0.9, 1.0, 2400.0, 500.0, 20000.0,
            1.0, 0.35, 5.0, 0.4,
            0.7, 6500.0, 24000.0, 3.0, 0.0,
        ]),
        light: None,
    },
    Style {
        name: "stratus",
        label: "Stratus",
        looks: "A pale sheet",
        about: "Low and flat over most of the sky, drawn out along the wind",
        #[rustfmt::skip]
        values: Some([
            0.9, 500.0, 500.0, 0.03, 0.0, 0.0, 0.3, 1.0,
            3.0, 0.2, 0.4, 0.8, 6000.0, 800.0, 20000.0,
            0.4, 0.35, 1.5, 0.4,
            0.0, 6000.0, 14000.0, 6.0, 0.0,
        ]),
        light: None,
    },
    Style {
        name: "overcast",
        label: "Overcast",
        looks: "All grey",
        about: "One thick deck over the whole sky",
        #[rustfmt::skip]
        values: Some([
            1.0, 700.0, 1500.0, 0.03, 0.0, 0.45, 0.2, 1.0,
            1.5, 0.5, 0.8, 0.6, 3200.0, 550.0, 20000.0,
            0.4, 0.35, 1.5, 0.4,
            0.0, 6000.0, 14000.0, 6.0, 0.0,
        ]),
        light: None,
    },
    Style {
        name: "moonlit",
        label: "Moonlit",
        looks: "Before a low moon",
        about: "Torn banks a low orange moon shines through. Made for the sky Harvest moon and the fog Graveyard",
        #[rustfmt::skip]
        values: Some([
            0.6, 1200.0, 700.0, 0.03, 0.0, 0.35, 0.9, 0.4,
            2.2, 2.0, 0.85, 0.8, 2000.0, 360.0, 14000.0,
            0.7, 0.35, 3.0, 0.4,
            0.35, 6000.0, 14000.0, 6.0, 0.0,
        ]),
        light: Some(([1.0, 0.5, 0.27], 0.3)),
    },
    Style { name: "clear", label: "Clear", looks: "No cloud", about: "No cloud at all. The rest of their numbers are kept", values: None, light: None },
];

/// The style `name` names.
pub fn style(name: &str) -> Option<&'static Style> {
    STYLES.iter().find(|s| s.name == name)
}

/// Every style's name, for a refusal.
pub fn names() -> Vec<&'static str> {
    STYLES.iter().map(|s| s.name).collect()
}

/// Whether `layer` has the light a style brought.
fn lent(layer: &SkyClouds) -> bool {
    STYLES.iter().filter_map(|s| s.light).any(|light| (layer.sun_tint, layer.sun_strength) == light)
}

/// `base` in style `s`: its [`SHAPE`] fields set, the rest kept. The light is
/// the style's when it has one, and daylight where another style's was.
pub fn styled(base: &SkyClouds, s: &Style) -> SkyClouds {
    let mut out = *base;
    if let Some(light) = s.light {
        (out.sun_tint, out.sun_strength) = light;
    } else if s.values.is_some() && lent(base) {
        let day = SkyClouds::default();
        (out.sun_tint, out.sun_strength) = (day.sun_tint, day.sun_strength);
    }
    match &s.values {
        Some(values) => {
            for (field, v) in SHAPE.iter().zip(values) {
                out.set_field(field, *v);
            }
        }
        None => {
            out.coverage = 0.0;
            out.cirrus = 0.0;
            // The painted sky would place them whatever the cover.
            out.paint_shape = 0.0;
        }
    }
    out
}

/// The style `base` is in, if its shape is one's exactly.
pub fn matching(base: &SkyClouds) -> Option<&'static str> {
    STYLES.iter().find(|s| styled(base, s) == *base).map(|s| s.name)
}
/// Puts style `name` on the map's layer as one undo step
/// (`clouds::set_layer`): in the tag, live on a paired game, saved with
/// the rest.
pub fn apply(app: &mut App, name: &str) -> Result<Wrote, String> {
    let s = style(name).ok_or_else(|| format!("no cloud style {name:?}: one of {}", names().join(", ")))?;
    let t = clouds::find(app)?;
    let base = clouds::now(app, &t).ok_or_else(|| format!("{} has no clds tag: clouds.save {{add: true}} makes one", t.map))?;
    clouds::set_layer(app, styled(&base, s), &format!("clouds style {}", s.label))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every style is a layer the march runs on, over the defaults and
    /// over a shipped map's layer, and reads back as itself.
    #[test]
    fn every_style_checks_and_is_recognised() {
        let delta = sky_clouds::tag::read_source(include_str!("../../../../../content/sky/tags/delta.clds.yaml")).unwrap().0;
        for base in [SkyClouds::default(), delta] {
            for s in &STYLES {
                let c = styled(&base, s);
                assert_eq!(c.check(), Ok(()), "{}", s.name);
                if s.values.is_some() {
                    assert_eq!(matching(&c), Some(s.name), "{}", s.name);
                }
            }
        }
        let painted = SkyClouds { paint_shape: 1.0, ..SkyClouds::default() };
        for s in &STYLES {
            assert_eq!(styled(&painted, s).paint_shape, 0.0, "{} places its own clouds, and Clear has none", s.name);
        }
        assert!(style("nimbus").is_none(), "the card reads Nimbus; the name is cumulonimbus");
        assert!(style("cumulonimbus").is_some());
    }

    /// A style sets the shape and keeps the light, the wind, the offset
    /// and the reach; Clear keeps everything but the cover and the cirrus.
    #[test]
    fn a_style_keeps_the_light_and_the_wind() {
        let base = SkyClouds { wind: [5.0, -1.0], offset: [300.0, 40.0], sun_tint: [1.0, 0.5, 0.4], max_distance: 30000.0, ..SkyClouds::default() };
        let c = styled(&base, style("cumulonimbus").unwrap());
        assert_eq!((c.wind, c.offset, c.sun_tint, c.max_distance), (base.wind, base.offset, base.sun_tint, base.max_distance));
        assert_eq!((c.cloud_type, c.thickness), (1.0, 3600.0));
        let clear = styled(&base, style("clear").unwrap());
        assert_eq!((clear.coverage, clear.cirrus), (0.0, 0.0));
        assert_eq!(SkyClouds { coverage: base.coverage, cirrus: base.cirrus, ..clear }, base);
    }

    /// The one made for a moon brings its light, and leaves none behind.
    #[test]
    fn a_style_made_for_a_moon_brings_its_light_and_the_next_puts_day_back() {
        let (moonlit, cumulus) = (style("moonlit").unwrap(), style("cumulus").unwrap());
        let night = styled(&SkyClouds::default(), moonlit);
        assert!(night.sun_tint[0] > 1.5 * night.sun_tint[1] && night.sun_strength < 0.5, "dim and warm");
        assert_eq!(styled(&night, cumulus), styled(&SkyClouds::default(), cumulus));
        let clear = styled(&night, style("clear").unwrap());
        assert_eq!((clear.sun_tint, clear.sun_strength), (night.sun_tint, night.sun_strength), "Clear keeps the rest");
    }

    /// The styles differ: no two share a shape.
    #[test]
    fn no_two_styles_share_a_shape() {
        for (i, a) in STYLES.iter().enumerate() {
            for b in &STYLES[i + 1..] {
                assert_ne!(a.values, b.values, "{} and {}", a.name, b.name);
            }
        }
    }
}
