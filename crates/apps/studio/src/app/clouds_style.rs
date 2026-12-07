//! The Clouds editor's styles (docs/apps/studio/clouds-editor.md,
//! "Styles"): the cloud genera as sets of `clds` field values, each a tile
//! along the editor's top and `clouds.style {name}`.
//!
//! A style sets the layer's shape: its cover, height, depth, cloud type,
//! billows or wisps, towers or decks, stretch, softness and its noise
//! tiles, every one of [`SHAPE`] in every style, so a style replaces the
//! last one whole. It keeps the layer's light (the sun's tint and
//! strength, the sky's light, the painted tones), its wind, its offset
//! and its reach: those are the map's, not the cloud's. Lengths are world
//! units at the scale of the shipped maps' layers
//! (`content/sky/tags/*.clds.yaml`: bases 700 to 2600, slabs 1400 to
//! 2900 deep, shape tiles 3000 to 6000). **Clear** sets the cover and the
//! cirrus to none and keeps the rest.
use sky_clouds::SkyClouds;

use crate::app::App;
use crate::app::clouds::{self, Wrote};

/// The fields a style sets, in this order in [`Style::values`].
pub const SHAPE: [&str; 17] = [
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
    "cirrus",
    "cirrus_altitude",
    "cirrus_stretch",
];

/// One style: its `clouds.style` name, the tile's words, and the values
/// of [`SHAPE`] (`None` for Clear: only the cover and the cirrus).
#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub name: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    pub values: Option<[f32; 17]>,
}

/// The styles, in tile order.
pub const STYLES: [Style; 8] = [
    Style {
        name: "cumulus",
        label: "Cumulus",
        about: "Fair-weather heaps: separate billowed towers with clear sky between",
        //            cover  alt     thick   dens  opac type  style deck  strch curl det   soft  shape   detail cirr alt     strch
        values: Some([0.4, 900.0, 1400.0, 0.04, 0.0, 0.55, 0.15, 0.1, 1.2, 0.4, 0.8, 0.4, 3000.0, 450.0, 0.0, 6000.0, 6.0]),
    },
    Style {
        name: "cumulonimbus",
        label: "Nimbus",
        about: "Cumulonimbus: tall, dense storm towers, dark bases, an anvil's veil of cirrus above",
        values: Some([0.5, 600.0, 3600.0, 0.06, 0.0, 1.0, 0.05, 0.0, 1.0, 0.3, 0.9, 0.3, 4000.0, 500.0, 0.2, 6000.0, 4.0]),
    },
    Style {
        name: "stratus",
        label: "Stratus",
        about: "A low, flat, grey sheet drawn out along the wind",
        values: Some([0.9, 500.0, 500.0, 0.03, 0.0, 0.0, 0.3, 1.0, 3.0, 0.2, 0.4, 0.8, 6000.0, 800.0, 0.0, 6000.0, 6.0]),
    },
    Style {
        name: "stratocumulus",
        label: "Stratocumulus",
        about: "Low rolls and patches in a broken deck",
        values: Some([0.65, 800.0, 900.0, 0.035, 0.0, 0.3, 0.2, 0.7, 1.8, 0.4, 0.7, 0.5, 4000.0, 600.0, 0.0, 6000.0, 6.0]),
    },
    Style {
        name: "altocumulus",
        label: "Altocumulus",
        about: "Small high puffs in rows, a mackerel sky",
        values: Some([0.55, 3000.0, 600.0, 0.03, 0.0, 0.35, 0.3, 0.5, 1.3, 0.5, 0.8, 0.45, 1500.0, 250.0, 0.0, 6000.0, 6.0]),
    },
    Style {
        name: "cirrus",
        label: "Cirrus",
        about: "High, thin, wispy streaks; little body below",
        values: Some([0.1, 5000.0, 400.0, 0.01, 0.0, 0.1, 1.0, 0.2, 6.0, 1.2, 1.0, 0.9, 6000.0, 800.0, 0.8, 6500.0, 10.0]),
    },
    Style {
        name: "overcast",
        label: "Overcast",
        about: "The whole sky one thick deck",
        values: Some([1.0, 600.0, 1800.0, 0.05, 0.0, 0.45, 0.1, 1.0, 1.5, 0.3, 0.6, 0.5, 5000.0, 700.0, 0.0, 6000.0, 6.0]),
    },
    Style { name: "clear", label: "Clear", about: "No cloud: the cover and the cirrus at none, the rest kept", values: None },
];

/// The style `name` names.
pub fn style(name: &str) -> Option<&'static Style> {
    STYLES.iter().find(|s| s.name == name)
}

/// Every style's name, for a refusal.
pub fn names() -> Vec<&'static str> {
    STYLES.iter().map(|s| s.name).collect()
}

/// `base` in style `s`: its [`SHAPE`] fields set, the rest kept.
pub fn styled(base: &SkyClouds, s: &Style) -> SkyClouds {
    let mut out = *base;
    match &s.values {
        Some(values) => {
            for (field, v) in SHAPE.iter().zip(values) {
                out.set_field(field, *v);
            }
        }
        None => {
            out.coverage = 0.0;
            out.cirrus = 0.0;
        }
    }
    out
}

/// The style `base` is in, if its shape is one's exactly.
pub fn matching(base: &SkyClouds) -> Option<&'static str> {
    STYLES
        .iter()
        .find(|s| match &s.values {
            Some(values) => SHAPE.iter().zip(values).all(|(f, v)| base.field(f) == Some(*v)),
            None => base.coverage == 0.0 && base.cirrus == 0.0,
        })
        .map(|s| s.name)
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
        assert!(style("nimbus").is_none(), "the tile reads Nimbus; the name is cumulonimbus");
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
