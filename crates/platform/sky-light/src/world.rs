//! A map's world, as the map's `wrld` tag holds it
//! (docs/engine/native-render/lighting/day-night.md, "How it works";
//! the tag: docs/engine/native-render/post/clouds.md, "The cloud tag"):
//! what the map stands on, so how its sun moves through a day.
//!
//! | Kind | The sun's path | Fields read |
//! |---|---|---|
//! | `planet` | the solar position by latitude, axial tilt and day of the year | `latitude`, `tilt`, `day`, `day_length_hours`, `axis` (north's yaw) |
//! | `ring` | a Halo installation's spin: a circle about the spin axis, the star `tilt` off the spin plane | `tilt`, `day_length_hours`, `axis` (the spin axis's yaw), `ring_shadow`, `ring_width` |
//! | `fixed` | none: a station, a ship, an interior keeps the tag's sun | none |
//!
//! An angle left out comes from the sky tag's sun, so that sun stands at
//! noon. The loader (`game_core::sky_tag_store`) hands the map's `wrld` tag to
//! the renderer (`native_render::day_cycle::set_world`) at the map's load
//! and whenever a live edit writes it; a map with no `wrld` tag is a
//! planet whose noon sun is the sky tag's. [`tag`] is the group's layout.

use serde::{Deserialize, Serialize};

pub mod tag;

/// The first and only format of the YAML form.
pub const FORMAT: u32 = 1;

/// What a map stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorldKind {
    Planet,
    Ring,
    Fixed,
}

/// One map's world.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkyWorld {
    /// [`FORMAT`].
    #[serde(default = "format")]
    pub format: u32,
    pub kind: WorldKind,
    /// Planet: degrees north (-90 to 90). Left out: the latitude whose
    /// noon sun is the tag's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latitude: Option<f32>,
    /// Planet: the axial tilt, degrees (0 to 90; left out Earth's 23.44).
    /// Ring: the star's angle off the spin plane, degrees (-90 to 90; left
    /// out 90 less the tag's pitch).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt: Option<f32>,
    /// Planet: the day of the year from 1 January, 0 to 366 (left out the
    /// spring equinox's, 79).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day: Option<f32>,
    /// One day, real hours (left out a planet's 24, a ring's 1.25): what
    /// `sun.time.real` runs the clock at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day_length_hours: Option<f32>,
    /// The yaw, degrees, of a planet's north or a ring's spin axis. Left
    /// out: from the tag's sun.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<f32>,
    /// Ring: the far side of the ring eclipses the sun as it passes behind
    /// the arch.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ring_shadow: bool,
    /// Ring: its width over its radius (left out Installation 04's, 0.064).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ring_width: Option<f32>,
}

fn format() -> u32 {
    FORMAT
}

impl SkyWorld {
    /// A kind's defaults: every angle from the tag's sun.
    pub fn of(kind: WorldKind) -> Self {
        Self { format: FORMAT, kind, latitude: None, tilt: None, day: None, day_length_hours: None, axis: None, ring_shadow: false, ring_width: None }
    }

    /// Reads the world as YAML and checks it.
    pub fn parse(text: &str) -> Result<Self, String> {
        let s: Self = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
        s.check()?;
        Ok(s)
    }

    /// Whether every field is a finite number in its range.
    pub fn check(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("format {} is not {FORMAT}", self.format));
        }
        let tilt = match self.kind {
            WorldKind::Ring => (-90.0, 90.0),
            _ => (0.0, 90.0),
        };
        for (name, v, (lo, hi)) in [
            ("latitude", self.latitude, (-90.0, 90.0)),
            ("tilt", self.tilt, tilt),
            ("day", self.day, (0.0, 366.0)),
            ("day_length_hours", self.day_length_hours, (0.01, 10_000.0)),
            ("axis", self.axis, (-360.0, 360.0)),
            ("ring_width", self.ring_width, (0.0, 1.0)),
        ] {
            if let Some(v) = v
                && !(v.is_finite() && (lo..=hi).contains(&v))
            {
                return Err(format!("{name} must be a number from {lo} to {hi}, not {v}"));
            }
        }
        let planet_only = [("latitude", self.latitude.is_some()), ("day", self.day.is_some())];
        let ring_only = [("ring_shadow", self.ring_shadow), ("ring_width", self.ring_width.is_some())];
        let stray: Vec<&str> = match self.kind {
            WorldKind::Planet => ring_only.iter().filter(|f| f.1).map(|f| f.0).collect(),
            WorldKind::Ring => planet_only.iter().filter(|f| f.1).map(|f| f.0).collect(),
            WorldKind::Fixed => planet_only.iter().chain(&ring_only).filter(|f| f.1).map(|f| f.0).collect(),
        };
        if let Some(name) = stray.first() {
            return Err(format!("{name} means nothing on a {} world", self.kind_word()));
        }
        Ok(())
    }

    pub fn kind_word(&self) -> &'static str {
        match self.kind {
            WorldKind::Planet => "planet",
            WorldKind::Ring => "ring",
            WorldKind::Fixed => "fixed",
        }
    }

    /// The world as YAML.
    pub fn to_yaml(&self) -> String {
        serde_yaml_ng::to_string(self).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_reads_with_its_fields() {
        let p = SkyWorld::parse("kind: planet\nlatitude: -4.0\nday: 200\n").unwrap();
        assert_eq!((p.kind, p.latitude, p.day, p.format), (WorldKind::Planet, Some(-4.0), Some(200.0), FORMAT));
        let r = SkyWorld::parse("kind: ring\nring_shadow: true\nday_length_hours: 1.25\n").unwrap();
        assert!(r.ring_shadow && r.tilt.is_none());
        assert_eq!(SkyWorld::parse("kind: fixed\n"), Ok(SkyWorld::of(WorldKind::Fixed)));
        assert_eq!(SkyWorld::parse(&r.to_yaml()), Ok(r));
    }

    #[test]
    fn a_field_out_of_range_or_of_another_kind_is_refused() {
        assert!(SkyWorld::parse("kind: planet\nlatitude: 91\n").is_err());
        assert!(SkyWorld::parse("kind: planet\ntilt: -5\n").is_err());
        assert!(SkyWorld::parse("kind: ring\ntilt: -5\n").is_ok());
        assert!(SkyWorld::parse("kind: ring\nlatitude: 10\n").is_err());
        assert!(SkyWorld::parse("kind: planet\nring_shadow: true\n").is_err());
        assert!(SkyWorld::parse("kind: fixed\nday: 3\n").is_err());
        assert!(SkyWorld::parse("kind: moon\n").is_err());
        assert!(SkyWorld::parse("kind: planet\nseason: 1\n").is_err());
        assert!(SkyWorld::parse("format: 2\nkind: planet\n").is_err());
        assert!(SkyWorld::parse("latitude: 3\n").is_err(), "the kind is needed");
    }
}
