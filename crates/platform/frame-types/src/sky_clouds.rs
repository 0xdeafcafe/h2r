//! A map's volumetric cloud layer, as data a content package's `sky-clouds`
//! item sets per map (docs/rewrites/native-render/post/clouds.md, "The
//! content item").
//!
//! A map whose package names no item has no clouds: [`get`] is `None` and the
//! renderer's cloud passes draw nothing even with the Graphics row on. Every
//! field shapes what one player sees, none is read by the simulation, so the
//! item has client scope. The loader (`game::sky_clouds_package`) installs the
//! map's item with [`set`] at a map load; the renderer reads [`get`] once a
//! frame, so a changed value reaches it at its next frame.
//!
//! Lengths are world units (z up; one unit is about 3 m).

use std::sync::RwLock;

use serde::{Deserialize, Serialize};

/// The first and only `sky-clouds` format.
pub const FORMAT: u32 = 1;

/// Every tunable of a map's cloud layer.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SkyClouds {
    /// [`FORMAT`].
    pub format: u32,
    /// How much of the sky the layer covers, 0 (clear) to 1 (overcast):
    /// about that share of the sky is cloud, the rest clear.
    pub coverage: f32,
    /// The world z of the layer's base.
    pub altitude: f32,
    /// The layer's depth above its base.
    pub thickness: f32,
    /// Extinction per world unit inside a full cloud.
    pub density: f32,
    /// The wind's drift across the weather map, world units a second (x, y).
    pub wind: [f32; 2],
    /// How much the detail noise erodes the shapes' edges, 0 to 1.
    pub detail: f32,
    /// The layer's cloud type, 0 (stratus, low and flat) through 0.5
    /// (cumulus) to 1 (cumulonimbus, the full thickness); the weather map
    /// varies it a quarter either way.
    pub cloud_type: f32,
    /// The look, 0 (cumulus: dense billows whose detail eats the edges
    /// only) to 1 (wispy: the detail frays the whole cloud into strands),
    /// or a blend; chosen per map to match its retail sky.
    pub style: f32,
    /// The layer's mix of decks and towers, 0 (towers: separate cumulus from
    /// the weather map's cells, the `coverage` share of the sky) to 1
    /// (decks: wide stratocumulus sheets from its broad field, torn by gaps,
    /// with towers standing in the gaps), or a blend.
    pub deck: f32,
    /// How many times longer the clouds are drawn out along the wind than
    /// across it, 1 or more (wisps: 3 to 4).
    pub stretch: f32,
    /// How far the detail curls round the shape, 0 to 1, so frayed edges
    /// swirl into strands.
    pub curl: f32,
    /// March every pixel rather than one in four, for a thin wispy layer
    /// whose fine strands the half-size march and its upsample blur (about
    /// four times the march's cost).
    pub full_res: bool,
    /// The world units one tile of the shape noise, the detail noise and the
    /// weather map spans.
    pub shape_size: f32,
    pub detail_size: f32,
    pub weather_size: f32,
    /// The sun's light on the clouds: a tint and a strength.
    pub sun_tint: [f32; 3],
    pub sun_strength: f32,
    /// The sky's light on the clouds (at a cloud's top), and the share of it
    /// left at a cloud's base, 0 to 1.
    pub ambient: [f32; 3],
    pub ambient_bottom: f32,
    /// Where the sun is when the frame has none of its own (the Dynamic
    /// lighting's sun is used when it runs): azimuth from +x towards +y and
    /// elevation above the horizon, degrees.
    pub sun_azimuth_deg: f32,
    pub sun_elevation_deg: f32,
    /// How far the march goes; the layer fades out over its far half.
    pub max_distance: f32,
    /// The elevation, degrees (0 to 90), below which the layer fades into
    /// the sky towards the horizon.
    pub horizon_fade_deg: f32,
    /// The stored depth at and above which a pixel is sky (no surface stops
    /// the march).
    pub sky_depth: f32,
}

impl Default for SkyClouds {
    fn default() -> Self {
        Self {
            format: FORMAT,
            coverage: 0.35,
            altitude: 600.0,
            thickness: 450.0,
            density: 0.1,
            wind: [2.0, 0.6],
            detail: 0.5,
            cloud_type: 0.6,
            style: 0.0,
            deck: 0.0,
            stretch: 1.0,
            curl: 0.0,
            full_res: false,
            shape_size: 700.0,
            detail_size: 70.0,
            weather_size: 12000.0,
            sun_tint: [1.0, 0.96, 0.9],
            sun_strength: 1.0,
            ambient: [0.5, 0.56, 0.66],
            ambient_bottom: 0.4,
            sun_azimuth_deg: 45.0,
            sun_elevation_deg: 40.0,
            max_distance: 8000.0,
            horizon_fade_deg: 5.0,
            sky_depth: 0.999,
        }
    }
}

impl SkyClouds {
    /// Reads one `sky-clouds` item's text: every field known by name, a field
    /// left out keeps its default, and the values pass [`Self::check`].
    pub fn parse(text: &str) -> Result<Self, String> {
        let c: Self = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
        c.check()?;
        Ok(c)
    }

    /// Whether the values are ones the march can run on.
    pub fn check(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("format {} is not {FORMAT}", self.format));
        }
        let positive = [
            ("thickness", self.thickness),
            ("density", self.density),
            ("shape_size", self.shape_size),
            ("detail_size", self.detail_size),
            ("weather_size", self.weather_size),
            ("max_distance", self.max_distance),
            ("sky_depth", self.sky_depth),
        ];
        for (name, v) in positive {
            if !(v.is_finite() && v > 0.0) {
                return Err(format!("{name} must be a number above 0, not {v}"));
            }
        }
        let unit = [
            ("coverage", self.coverage),
            ("detail", self.detail),
            ("cloud_type", self.cloud_type),
            ("style", self.style),
            ("curl", self.curl),
            ("deck", self.deck),
            ("ambient_bottom", self.ambient_bottom),
            ("sky_depth", self.sky_depth),
        ];
        for (name, v) in unit {
            if !(0.0..=1.0).contains(&v) {
                return Err(format!("{name} must be in 0..=1, not {v}"));
            }
        }
        let finite = [self.altitude, self.wind[0], self.wind[1], self.sun_azimuth_deg];
        if finite.iter().any(|v| !v.is_finite()) {
            return Err("altitude, wind and sun_azimuth_deg must be finite".into());
        }
        if !(1.0..=16.0).contains(&self.stretch) {
            return Err(format!("stretch must be in 1..=16, not {}", self.stretch));
        }
        if !(0.0..=90.0).contains(&self.horizon_fade_deg) {
            return Err(format!("horizon_fade_deg must be in 0..=90, not {}", self.horizon_fade_deg));
        }
        if !(-90.0..=90.0).contains(&self.sun_elevation_deg) {
            return Err(format!("sun_elevation_deg must be in -90..=90, not {}", self.sun_elevation_deg));
        }
        let light = self.sun_tint.iter().chain(&self.ambient).chain([&self.sun_strength]);
        if light.copied().any(|v| !(v.is_finite() && v >= 0.0)) {
            return Err("sun_tint, sun_strength and ambient must be finite and not below 0".into());
        }
        Ok(())
    }

    /// The unit vector towards the fallback sun ([`Self::sun_azimuth_deg`],
    /// [`Self::sun_elevation_deg`]), z up.
    pub fn fallback_sun(&self) -> [f32; 3] {
        let (a, e) = (self.sun_azimuth_deg.to_radians(), self.sun_elevation_deg.to_radians());
        [e.cos() * a.cos(), e.cos() * a.sin(), e.sin()]
    }
}

/// The layer of the map loaded now; `None`: the map has no clouds.
static CURRENT: RwLock<Option<SkyClouds>> = RwLock::new(None);

/// The layer in force.
pub fn get() -> Option<SkyClouds> {
    *CURRENT.read().unwrap_or_else(|e| e.into_inner())
}

/// Makes `clouds` the layer in force (`None`: no clouds); the renderer sees
/// it at its next frame.
pub fn set(clouds: Option<SkyClouds>) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = clouds;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_check_and_a_field_left_out_keeps_its_default() {
        assert_eq!(SkyClouds::default().check(), Ok(()));
        let c = SkyClouds::parse("format: 1\ncoverage: 0.7\n").unwrap();
        assert_eq!(c.coverage, 0.7);
        assert_eq!(c.altitude, SkyClouds::default().altitude);
        assert_eq!(SkyClouds::parse("").unwrap_or_default(), SkyClouds::default());
    }

    #[test]
    fn a_bad_value_or_an_unknown_field_is_refused_by_name() {
        assert!(SkyClouds::parse("coverag: 0.5\n").is_err());
        assert!(SkyClouds::parse("coverage: 1.5\n").unwrap_err().contains("coverage"));
        assert!(SkyClouds::parse("thickness: 0\n").unwrap_err().contains("thickness"));
        assert!(SkyClouds::parse("format: 2\n").unwrap_err().contains("format"));
        assert!(SkyClouds::parse("sun_elevation_deg: 120\n").unwrap_err().contains("sun_elevation_deg"));
        assert!(SkyClouds::parse("cloud_type: 1.2\n").unwrap_err().contains("cloud_type"));
        assert!(SkyClouds::parse("style: 2\n").unwrap_err().contains("style"));
        assert!(SkyClouds::parse("curl: -1\n").unwrap_err().contains("curl"));
        assert!(SkyClouds::parse("deck: 1.5\n").unwrap_err().contains("deck"));
        assert!(SkyClouds::parse("stretch: 0.5\n").unwrap_err().contains("stretch"));
        assert!(SkyClouds::parse("ambient_bottom: -0.1\n").unwrap_err().contains("ambient_bottom"));
        assert!(SkyClouds::parse("horizon_fade_deg: 95\n").unwrap_err().contains("horizon_fade_deg"));
        assert!(SkyClouds::parse("ambient: [0.5, -1, 0.5]\n").unwrap_err().contains("ambient"));
    }

    #[test]
    fn the_fallback_sun_is_a_unit_vector_up_by_its_elevation() {
        let c = SkyClouds { sun_azimuth_deg: 90.0, sun_elevation_deg: 30.0, ..Default::default() };
        let s = c.fallback_sun();
        assert!((s.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 1e-6);
        assert!(s[0].abs() < 1e-6 && (s[2] - 0.5).abs() < 1e-6 && s[1] > 0.0, "{s:?}");
    }

    #[test]
    fn set_and_get_round_trip_and_none_is_no_clouds() {
        set(Some(SkyClouds::default()));
        assert_eq!(get(), Some(SkyClouds::default()));
        set(None);
        assert_eq!(get(), None);
    }
}
