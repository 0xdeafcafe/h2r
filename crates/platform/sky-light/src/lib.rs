//! A map's sky light and atmosphere, as data a content package's `sky-light`
//! item sets per map (docs/engine/native-render/lighting/dynamic-live-gi.md,
//! "Sky light" and "Dials").
//!
//! The item is one YAML document of [`SkyLight`]: the painted sky's share
//! against the model, how far clouds dim the sky's light, the repaint share,
//! the air's Rayleigh and Mie scattering, the ground's albedo, the km of air
//! a world unit stands for and the aerial perspective. A map no item takes
//! has the defaults. Every field shapes what one player sees and none is read
//! by the simulation, so the item has client scope. The loader
//! (`game_render::sky_light_package`) hands the map's item to the renderer
//! (`native_render::atmosphere::set_look`); a tuning session sets single
//! fields over it with `render.param` ([`FIELDS`]).

use serde::{Deserialize, Serialize};

pub mod environment;
pub mod exposure;
pub mod far;
pub mod grade;
pub mod night;
pub mod own_light;
pub mod preset;
pub mod selection;
pub mod sky3d;
pub mod sun;
pub mod world;

// The tag definitions for `world::tag`'s test of the `wrld` file.
#[cfg(test)]
tag_defs_data::install_for_tests!();

/// The first and only `sky-light` format.
pub const FORMAT: u32 = 1;

/// Every dial of a map's sky light and atmosphere.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SkyLight {
    /// [`FORMAT`].
    pub format: u32,
    /// The painted sky's share against the model's own light, 0 to 1.
    pub authored: f32,
    /// How far the clouds dim the sky's light, 0 to 1.
    pub cloud: f32,
    /// The repaint share, 0 to 1.
    pub repaint: f32,
    /// The air's Rayleigh scattering over Earth's, 0 to 8.
    pub rayleigh: f32,
    /// The air's Mie scattering over Earth's, 0 to 8.
    pub mie: f32,
    /// The ground's albedo, 0 to 1.
    pub albedo: f32,
    /// Kilometres of air one world unit stands for, 0.001 to 2.
    pub scale: f32,
    /// The aerial perspective's strength, 0 to 1.
    pub aerial: f32,
}

impl Default for SkyLight {
    fn default() -> Self {
        Self {
            format: FORMAT,
            authored: 0.6,
            cloud: 0.5,
            repaint: 0.5,
            rayleigh: 1.0,
            mie: 1.0,
            albedo: 0.3,
            scale: 0.05,
            aerial: 0.5,
        }
    }
}

/// One dial a tuning session can set alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    /// The game's `render.param` name.
    pub param: &'static str,
    /// The item's YAML key.
    pub key: &'static str,
    /// The least and the most [`SkyLight::check`] takes.
    pub min: f32,
    pub max: f32,
    pub about: &'static str,
}

/// Every dial of the document but `format`, by its `render.param` name.
pub const FIELDS: &[Field] = &[
    Field { param: "sky.authored", key: "authored", min: 0.0, max: 1.0, about: "the painted sky against the model, 0 to 1" },
    Field { param: "sky.cloud", key: "cloud", min: 0.0, max: 1.0, about: "how far clouds dim the sky's light, 0 to 1" },
    Field { param: "sky.repaint", key: "repaint", min: 0.0, max: 1.0, about: "the repaint share, 0 to 1" },
    Field { param: "atmo.rayleigh", key: "rayleigh", min: 0.0, max: 8.0, about: "Rayleigh scattering over Earth's, 0 to 8" },
    Field { param: "atmo.mie", key: "mie", min: 0.0, max: 8.0, about: "Mie scattering over Earth's, 0 to 8" },
    Field { param: "atmo.albedo", key: "albedo", min: 0.0, max: 1.0, about: "the ground's albedo, 0 to 1" },
    Field { param: "atmo.scale", key: "scale", min: 0.001, max: 2.0, about: "km of air per world unit" },
    Field { param: "fog.aerial", key: "aerial", min: 0.0, max: 1.0, about: "the aerial perspective's strength, 0 to 1" },
];

impl SkyLight {
    /// Reads one `sky-light` item's text: every field known by name, a field
    /// left out keeps its default, and the values pass [`Self::check`].
    pub fn parse(text: &str) -> Result<Self, String> {
        let s: Self = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
        s.check()?;
        Ok(s)
    }

    /// The value of the dial the YAML key `key` names.
    pub fn get(&self, key: &str) -> Option<f32> {
        Some(match key {
            "authored" => self.authored,
            "cloud" => self.cloud,
            "repaint" => self.repaint,
            "rayleigh" => self.rayleigh,
            "mie" => self.mie,
            "albedo" => self.albedo,
            "scale" => self.scale,
            "aerial" => self.aerial,
            _ => return None,
        })
    }

    /// Whether every dial is a finite number in its range ([`FIELDS`]).
    pub fn check(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("format {} is not {FORMAT}", self.format));
        }
        for f in FIELDS {
            let v = self.get(f.key).unwrap_or(f32::NAN);
            if !(v.is_finite() && (f.min..=f.max).contains(&v)) {
                return Err(format!("{} must be a number from {} to {}, not {v}", f.key, f.min, f.max));
            }
        }
        Ok(())
    }

    /// The document as an item's YAML.
    pub fn to_yaml(&self) -> String {
        serde_yaml_ng::to_string(self).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_pass_their_checks_and_read_back() {
        let d = SkyLight::default();
        assert_eq!(d.check(), Ok(()));
        assert_eq!(
            (d.authored, d.cloud, d.repaint, d.rayleigh, d.mie, d.albedo, d.scale, d.aerial),
            (0.6, 0.5, 0.5, 1.0, 1.0, 0.3, 0.05, 0.5)
        );
        assert_eq!(SkyLight::parse(&d.to_yaml()), Ok(d));
    }

    #[test]
    fn a_field_left_out_keeps_its_default_and_an_empty_item_is_the_defaults() {
        let s = SkyLight::parse("format: 1\nrayleigh: 2.5\nmie: 0.0\n").unwrap();
        assert_eq!((s.rayleigh, s.mie, s.authored, s.scale), (2.5, 0.0, 0.6, 0.05));
        assert_eq!(SkyLight::parse("{}"), Ok(SkyLight::default()));
    }

    #[test]
    fn an_unknown_field_is_refused() {
        assert!(SkyLight::parse("format: 1\nhaze: 1\n").is_err());
    }

    #[test]
    fn each_field_is_checked_against_its_range() {
        for f in FIELDS {
            for bad in [f.min - 0.5, f.max + 0.5, f32::NAN] {
                let text = format!("{}: {bad}\n", f.key);
                assert!(SkyLight::parse(&text).is_err(), "{} = {bad}", f.key);
            }
            for edge in [f.min, f.max] {
                let text = format!("{}: {edge}\n", f.key);
                assert!(SkyLight::parse(&text).is_ok(), "{} = {edge}", f.key);
            }
        }
        assert!(SkyLight::parse("format: 2\n").is_err());
    }

    #[test]
    fn the_fields_name_every_dial_once() {
        for f in FIELDS {
            assert!(SkyLight::default().get(f.key).is_some(), "{}", f.key);
        }
        let mut params: Vec<_> = FIELDS.iter().map(|f| f.param).collect();
        params.sort_unstable();
        params.dedup();
        assert_eq!(params.len(), 8);
    }
}
