//! A map's volumetric cloud layer, as the map's `clds` tag holds it
//! (docs/engine/native-render/post/clouds.md, "The cloud tag").
//!
//! A map with no `clds` tag has no clouds: [`get`] is `None` and the
//! renderer's cloud passes draw nothing even with the Graphics row on. Every
//! field shapes what one player sees, none is read by the simulation. The
//! loader (`game_core::sky_tag_store`) installs the map's tag with [`set`] at a
//! map load and again whenever a live edit writes the tag; the renderer
//! reads [`get`] once a frame, so a changed value reaches it at its next
//! frame. A tuning session sets single fields over it with
//! [`set_override`] (`render.param`'s `clouds.<field>`, [`FIELDS`]); they
//! hold across map loads until reset. [`tag`] is the group's byte layout.
//!
//! [`SkyClouds::parse`] reads the same fields as a YAML document: the form
//! a converted store level's `clouds.yaml` and a Halo 3 level's `[clouds]`
//! take, and what `render.clouds` dumps.
//!
//! Lengths are world units (z up; one unit is about 3 m).

use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

pub mod tag;

// The tag definitions for `tag`'s test of the `clds` file.
#[cfg(test)]
tag_defs_data::install_for_tests!();

/// The first and only format of the YAML document.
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
    /// How far the detail curls round the shape, 0 to 2, so frayed edges
    /// swirl into strands.
    pub curl: f32,
    /// March every pixel rather than one in four, for a thin wispy layer
    /// whose fine strands the half-size march and its upsample blur (about
    /// four times the march's cost).
    pub full_res: bool,
    /// Keep the sky's painted cloud layers ([`painted`]) while this layer
    /// draws: they have the low sky, by the blend band, and this layer the
    /// rest. Off, they give way to it at every elevation.
    pub keep_painted: bool,
    /// The world units one tile of the shape noise, the detail noise and the
    /// weather map spans.
    pub shape_size: f32,
    pub detail_size: f32,
    pub weather_size: f32,
    /// The sun's light on the clouds: a tint and a strength, under the
    /// Dynamic lighting's sun and the tag's own alike (the map's sky cube
    /// never sets the sun).
    pub sun_tint: [f32; 3],
    pub sun_strength: f32,
    /// The sky's light on the clouds (at a cloud's top) where the map's sky
    /// cube is not drawn (the cube's upper hemisphere otherwise), and the
    /// share of it left at a cloud's base, 0 to 1.
    pub ambient: [f32; 3],
    pub ambient_bottom: f32,
    /// Where the sun is when the Dynamic lighting gives none: azimuth from
    /// +x towards +y and elevation above the horizon, degrees.
    /// `render.clouds` reports the map's sky cube's brightest lobe (its
    /// painted glow) to set them by.
    pub sun_azimuth_deg: f32,
    pub sun_elevation_deg: f32,
    /// How far the march goes; the coverage ends from 35% to 80% of it
    /// across the ground, and the haze thins a cloud with distance.
    pub max_distance: f32,
    /// The elevation, degrees (0 to 90), below which the layer fades into
    /// the sky towards the horizon, so the painted horizon stays.
    pub horizon_fade_deg: f32,
    /// The stored depth at and above which a pixel is sky (no surface stops
    /// the march).
    pub sky_depth: f32,
    /// The strength of the sun's shafts through the gaps, 0 (none) to 4.
    pub shafts: f32,
    /// The edge erosion, 0 to 1: a finer octave of the detail eats a
    /// cloud where it is thin, more at its base than its top, so rims and
    /// bases fray into wisps and a core keeps its shape.
    pub edge: f32,
    /// The edge noise's tile over the detail's, 0.05 to 4 (smaller: finer
    /// strands, seen up close).
    pub edge_size: f32,
    /// How many times longer the detail and the edge noise are drawn out
    /// along the wind than across it, 1 to 16: torn strands streaming
    /// downwind.
    pub streak: f32,
    /// How much thinner the cloud is where the weather's coverage is low
    /// (a sheet's rim, a small cloud), 0 to 1: thin cloud is see-through
    /// and only the fuller banks are solid.
    pub thin: f32,
    /// The powder term's darkening of the single scattering in the cracks
    /// between billows, 0 to 1.
    pub powder: f32,
    /// Each multiple-scattering octave's light over the last's, 0 to 0.95:
    /// higher lifts a thick cloud's shadowed body and lets a sunward edge
    /// glow.
    pub multi: f32,
    /// The light bounced up from the ground and the lower sky at the
    /// layer's base, over the sky cube's horizon ring, 0 to 2.
    pub bounce: f32,
    /// The forward lobe's weight in the phase (the silver lining round a
    /// cloud in front of the sun), 0 to 1; the rest is the broad back lobe.
    pub silver: f32,
    /// The sky cube's light on the clouds, times, 0 to 8: a cloud lit by the
    /// whole painted dome reads about as bright as the dome at 3.
    pub sky_strength: f32,
    /// The cirrus, a thin sheet of streaks above the layer: the share of the
    /// sky it covers, 0 (none) to 1.
    pub cirrus: f32,
    /// The cirrus's world z.
    pub cirrus_altitude: f32,
    /// The world units one tile of the cirrus's streaks spans.
    pub cirrus_size: f32,
    /// How many times longer the cirrus's streaks are along the wind than
    /// across it, 1 to 16.
    pub cirrus_stretch: f32,
    /// The edge's softness, 0.1 to 1: the share of the eroded cloud over
    /// which the density rises to full. Low is a solid body with a crisp
    /// rim; high (0.8 to 1) a soft shell that thins into the sky, Halo
    /// 2's veil.
    pub softness: f32,
    /// The contrast, 0 to 1: the volumetric light's luma pulled towards
    /// [`Self::mid_tone`]'s (`L' = m + contrast (L - m)`); 1 leaves it, a
    /// painted veil's spread is about 0.4.
    pub contrast: f32,
    /// The opacity a full column of the layer reaches, 0 to 0.95: the
    /// march's density is set from it and the thickness
    /// (`native_render::clouds::light::density_of`). 0 leaves
    /// [`Self::density`] in force.
    pub opacity: f32,
    /// The paint grade, 0 to 1: the volumetric light (0) blended to the
    /// painted tones (1), [`Self::shadow_tone`] through
    /// [`Self::mid_tone`] to [`Self::lit_tone`] by how lit each part is.
    pub paint: f32,
    /// How far the sky tints the painted tones, 0 to 1: the lit tone
    /// warmed by the sky's glow on the sun's side, the shadow tone cooled
    /// by the sky opposite the sun on the far side.
    pub side: f32,
    /// The painted layer's tones as display colours: the mean of its
    /// darkest, middle and brightest thirds of texels
    /// (docs/engine/native-render/notes/2026-12-07-halo-style-volumetric-clouds.md).
    pub shadow_tone: [f32; 3],
    pub mid_tone: [f32; 3],
    pub lit_tone: [f32; 3],
    /// The crossfade with the sky's painted cloud layers ([`painted`]),
    /// degrees of elevation: below `blend_low_deg` the painted layer alone,
    /// above `blend_high_deg` the volumetric layer alone, a blend between.
    /// Read only with [`Self::keep_painted`], for a tag that lists painted
    /// layers.
    pub blend_low_deg: f32,
    pub blend_high_deg: f32,
    /// The painted mask, 0 to 1: how much the sky's painted cloud layers
    /// (the ones [`painted`] lists, captured into the clouds' paint cube)
    /// place the cloud, their cover standing in for the procedural
    /// weather's broad field, the shape noise the pattern within it. Over
    /// a sky whose painted layers draw nothing this frame the procedural
    /// weather stays (docs/engine/native-render/post/clouds.md, "The
    /// painted mask").
    pub paint_shape: f32,
    /// A typical painted cloud's cover, 0.02 to 0.95: the layer's coverage
    /// where the painted value is the painting's mean over its cloud. Low
    /// is separate puffs, high a veil with few gaps.
    pub paint_mean: f32,
    /// How far the cover spreads from [`Self::paint_mean`], 0 to 1: at 1
    /// the brightest painted patches are full and the thin edges run to
    /// nothing; at 0 every painted cloud is the mean.
    pub paint_spread: f32,
    /// The painted value's gain before the cover, 0.1 to 4: above 1 more
    /// of the painting reads full.
    pub paint_gain: f32,
    /// How much the painting's own fine texture (its value over its blurred
    /// value) carves the cover, 0 to 2.
    pub paint_detail: f32,
    /// How much the layer's top follows the painted cover, 0 to 1: at 0
    /// the layer keeps its own top everywhere; at 1 it falls to 0.3 of it
    /// where the painting is thin. The blurred painting's cover sets it,
    /// so a painted bank is deepest in its middle.
    pub paint_height: f32,
    /// How much the masked density follows the elevation's sine from the
    /// map's origin, 0 to 1: at 1 a slant ray's longer path through the
    /// slab is taken out, so the layer is as see-through at every
    /// elevation; at 0 the slab's own depth, denser towards the horizon.
    pub paint_slant: f32,
    /// The share of the painting's cloud, its faintest, that is clear, 0
    /// to 0.3 (times [`Self::paint_spread`]): gaps inside the painted
    /// banks, whatever the painting's own histogram.
    pub paint_clear_share: f32,
    /// The share of the painting's cloud, its brightest, that is full
    /// cover, 0 to 0.3 (times [`Self::paint_spread`]).
    pub paint_opaque_share: f32,
    /// The painting's full-resolution grain over the half-resolution
    /// cloud at the composite, 0 to 2: the cloud's opacity times the
    /// painting's value over its blurred value to this power. 0 is off.
    pub paint_grain: f32,
    /// Where the weather stands at time 0, world units (x, y): the whole
    /// layer slid across the ground, so a bank sits where the map wants it.
    /// The wind's drift adds to it.
    pub offset: [f32; 2],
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
            keep_painted: false,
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
            shafts: 1.0,
            edge: 0.5,
            edge_size: 0.35,
            streak: 1.0,
            thin: 0.5,
            powder: 0.3,
            multi: 0.7,
            bounce: 0.35,
            silver: 0.5,
            sky_strength: 3.0,
            cirrus: 0.0,
            cirrus_altitude: 4000.0,
            cirrus_size: 12000.0,
            cirrus_stretch: 6.0,
            softness: 0.3,
            contrast: 1.0,
            opacity: 0.0,
            paint: 0.0,
            side: 0.0,
            shadow_tone: [0.6, 0.62, 0.66],
            mid_tone: [0.76, 0.78, 0.8],
            lit_tone: [0.88, 0.9, 0.91],
            blend_low_deg: 15.0,
            blend_high_deg: 30.0,
            paint_shape: 0.0,
            paint_mean: 0.35,
            paint_spread: 1.0,
            paint_gain: 1.0,
            paint_detail: 0.5,
            paint_height: 0.6,
            paint_slant: 1.0,
            paint_clear_share: 0.1,
            paint_opaque_share: 0.05,
            paint_grain: 0.0,
            offset: [0.0, 0.0],
        }
    }
}

impl SkyClouds {
    /// Reads the layer as a YAML document: every field known by name, a
    /// field left out keeps its default, and the values pass
    /// [`Self::check`].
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
            ("cirrus_size", self.cirrus_size),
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
            ("deck", self.deck),
            ("ambient_bottom", self.ambient_bottom),
            ("sky_depth", self.sky_depth),
            ("edge", self.edge),
            ("thin", self.thin),
            ("powder", self.powder),
            ("silver", self.silver),
            ("cirrus", self.cirrus),
            ("contrast", self.contrast),
            ("paint", self.paint),
            ("side", self.side),
            ("paint_shape", self.paint_shape),
            ("paint_spread", self.paint_spread),
            ("paint_height", self.paint_height),
            ("paint_slant", self.paint_slant),
        ];
        for (name, v) in unit {
            if !(0.0..=1.0).contains(&v) {
                return Err(format!("{name} must be in 0..=1, not {v}"));
            }
        }
        let finite = [self.altitude, self.wind[0], self.wind[1], self.sun_azimuth_deg, self.cirrus_altitude, self.offset[0], self.offset[1]];
        if finite.iter().any(|v| !v.is_finite()) {
            return Err("altitude, wind, sun_azimuth_deg, cirrus_altitude and offset must be finite".into());
        }
        let ranged = [
            ("edge_size", self.edge_size, 0.05, 4.0),
            ("streak", self.streak, 1.0, 16.0),
            ("cirrus_stretch", self.cirrus_stretch, 1.0, 16.0),
            ("multi", self.multi, 0.0, 0.95),
            ("bounce", self.bounce, 0.0, 2.0),
            ("sky_strength", self.sky_strength, 0.0, 8.0),
            ("softness", self.softness, 0.1, 1.0),
            ("opacity", self.opacity, 0.0, 0.95),
            ("blend_low_deg", self.blend_low_deg, 0.0, 90.0),
            ("blend_high_deg", self.blend_high_deg, 0.0, 90.0),
            ("paint_mean", self.paint_mean, 0.02, 0.95),
            ("paint_gain", self.paint_gain, 0.1, 4.0),
            ("paint_detail", self.paint_detail, 0.0, 2.0),
            ("paint_clear_share", self.paint_clear_share, 0.0, 0.3),
            ("paint_opaque_share", self.paint_opaque_share, 0.0, 0.3),
            ("paint_grain", self.paint_grain, 0.0, 2.0),
        ];
        for (name, v, lo, hi) in ranged {
            if !(lo..=hi).contains(&v) {
                return Err(format!("{name} must be in {lo}..={hi}, not {v}"));
            }
        }
        if !(0.0..=2.0).contains(&self.curl) {
            return Err(format!("curl must be in 0..=2, not {}", self.curl));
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
        if !(0.0..=4.0).contains(&self.shafts) {
            return Err(format!("shafts must be in 0..=4, not {}", self.shafts));
        }
        let light = self.sun_tint.iter().chain(&self.ambient).chain([&self.sun_strength]);
        if light.copied().any(|v| !(v.is_finite() && v >= 0.0)) {
            return Err("sun_tint, sun_strength and ambient must be finite and not below 0".into());
        }
        let tones = self.shadow_tone.iter().chain(&self.mid_tone).chain(&self.lit_tone);
        if tones.copied().any(|v| !(0.0..=1.0).contains(&v)) {
            return Err("shadow_tone, mid_tone and lit_tone must be in 0..=1".into());
        }
        if self.blend_low_deg >= self.blend_high_deg {
            return Err(format!(
                "blend_low_deg {} must be below blend_high_deg {}",
                self.blend_low_deg, self.blend_high_deg
            ));
        }
        Ok(())
    }

    /// The flag `name` names.
    fn flag(&mut self, name: &str) -> Option<&mut bool> {
        match name {
            "full_res" => Some(&mut self.full_res),
            "keep_painted" => Some(&mut self.keep_painted),
            _ => None,
        }
    }

    /// The value of the field `name` names ([`FIELDS`]): a scalar field by
    /// its name, a vector's part as `wind.x`, `sun_tint.r` and the like,
    /// a flag ([`tag::FLAG_NAMES`]) as 0 or 1. `None` for a name no field has.
    pub fn field(&self, name: &str) -> Option<f32> {
        let mut c = *self;
        if let Some(on) = c.flag(name) {
            return Some(if *on { 1.0 } else { 0.0 });
        }
        c.slot(name).map(|v| *v)
    }

    /// Sets the field `name` names to `value` (a flag: on at 0.5 and
    /// over). False for a name no field has; the value is not checked.
    pub fn set_field(&mut self, name: &str, value: f32) -> bool {
        if let Some(on) = self.flag(name) {
            *on = value >= 0.5;
            return true;
        }
        match self.slot(name) {
            Some(v) => {
                *v = value;
                true
            }
            None => false,
        }
    }

    fn slot(&mut self, name: &str) -> Option<&mut f32> {
        Some(match name {
            "coverage" => &mut self.coverage,
            "altitude" => &mut self.altitude,
            "thickness" => &mut self.thickness,
            "density" => &mut self.density,
            "wind.x" => &mut self.wind[0],
            "wind.y" => &mut self.wind[1],
            "detail" => &mut self.detail,
            "cloud_type" => &mut self.cloud_type,
            "style" => &mut self.style,
            "deck" => &mut self.deck,
            "stretch" => &mut self.stretch,
            "curl" => &mut self.curl,
            "shape_size" => &mut self.shape_size,
            "detail_size" => &mut self.detail_size,
            "weather_size" => &mut self.weather_size,
            "sun_tint.r" => &mut self.sun_tint[0],
            "sun_tint.g" => &mut self.sun_tint[1],
            "sun_tint.b" => &mut self.sun_tint[2],
            "sun_strength" => &mut self.sun_strength,
            "ambient.r" => &mut self.ambient[0],
            "ambient.g" => &mut self.ambient[1],
            "ambient.b" => &mut self.ambient[2],
            "ambient_bottom" => &mut self.ambient_bottom,
            "sun_azimuth_deg" => &mut self.sun_azimuth_deg,
            "sun_elevation_deg" => &mut self.sun_elevation_deg,
            "max_distance" => &mut self.max_distance,
            "horizon_fade_deg" => &mut self.horizon_fade_deg,
            "sky_depth" => &mut self.sky_depth,
            "shafts" => &mut self.shafts,
            "edge" => &mut self.edge,
            "edge_size" => &mut self.edge_size,
            "streak" => &mut self.streak,
            "thin" => &mut self.thin,
            "powder" => &mut self.powder,
            "multi" => &mut self.multi,
            "bounce" => &mut self.bounce,
            "silver" => &mut self.silver,
            "sky_strength" => &mut self.sky_strength,
            "cirrus" => &mut self.cirrus,
            "cirrus_altitude" => &mut self.cirrus_altitude,
            "cirrus_size" => &mut self.cirrus_size,
            "cirrus_stretch" => &mut self.cirrus_stretch,
            "softness" => &mut self.softness,
            "contrast" => &mut self.contrast,
            "opacity" => &mut self.opacity,
            "paint" => &mut self.paint,
            "side" => &mut self.side,
            "shadow_tone.r" => &mut self.shadow_tone[0],
            "shadow_tone.g" => &mut self.shadow_tone[1],
            "shadow_tone.b" => &mut self.shadow_tone[2],
            "mid_tone.r" => &mut self.mid_tone[0],
            "mid_tone.g" => &mut self.mid_tone[1],
            "mid_tone.b" => &mut self.mid_tone[2],
            "lit_tone.r" => &mut self.lit_tone[0],
            "lit_tone.g" => &mut self.lit_tone[1],
            "lit_tone.b" => &mut self.lit_tone[2],
            "blend_low_deg" => &mut self.blend_low_deg,
            "blend_high_deg" => &mut self.blend_high_deg,
            "paint_shape" => &mut self.paint_shape,
            "paint_mean" => &mut self.paint_mean,
            "paint_spread" => &mut self.paint_spread,
            "paint_gain" => &mut self.paint_gain,
            "paint_detail" => &mut self.paint_detail,
            "paint_height" => &mut self.paint_height,
            "paint_slant" => &mut self.paint_slant,
            "paint_clear_share" => &mut self.paint_clear_share,
            "paint_opaque_share" => &mut self.paint_opaque_share,
            "paint_grain" => &mut self.paint_grain,
            "offset.x" => &mut self.offset[0],
            "offset.y" => &mut self.offset[1],
            _ => return None,
        })
    }

    /// The layer as a YAML document: every field.
    pub fn to_yaml(&self) -> String {
        serde_yaml_ng::to_string(self).unwrap_or_default()
    }

    /// The unit vector towards the fallback sun ([`Self::sun_azimuth_deg`],
    /// [`Self::sun_elevation_deg`]), z up.
    pub fn fallback_sun(&self) -> [f32; 3] {
        let (a, e) = (self.sun_azimuth_deg.to_radians(), self.sun_elevation_deg.to_radians());
        [e.cos() * a.cos(), e.cos() * a.sin(), e.sin()]
    }
}

/// Every field a tuning session can set alone, by the name
/// [`SkyClouds::field`] reads (`render.param` lists each as
/// `clouds.<name>`), and what it does: every field of the document but
/// `format`, a vector field by its parts.
pub const FIELDS: &[(&str, &str)] = &[
    ("coverage", "the share of the sky that is cloud, 0 to 1"),
    ("altitude", "the layer's base, world z"),
    ("thickness", "the layer's depth, world units"),
    ("density", "extinction per world unit in a full cloud"),
    ("wind.x", "the drift along x, world units a second"),
    ("wind.y", "the drift along y, world units a second"),
    ("detail", "how much the detail erodes the edges, 0 to 1"),
    ("cloud_type", "0 stratus, 0.5 cumulus, 1 cumulonimbus"),
    ("style", "0 cumulus billows to 1 wisps"),
    ("deck", "0 towers to 1 decks"),
    ("stretch", "drawn out along the wind, 1 to 16"),
    ("curl", "how far the detail and the shape curl, 0 to 2"),
    ("full_res", "march every pixel: 1 on, 0 off"),
    ("keep_painted", "keep the sky's painted clouds low in it: 1 on, 0 off"),
    ("shape_size", "world units a tile of the shape noise"),
    ("detail_size", "world units a tile of the detail noise"),
    ("weather_size", "world units a tile of the weather map"),
    ("sun_tint.r", "the sun's tint, red"),
    ("sun_tint.g", "the sun's tint, green"),
    ("sun_tint.b", "the sun's tint, blue"),
    ("sun_strength", "the sun's strength on the clouds"),
    ("ambient.r", "the sky's light on the clouds without a sky cube, red"),
    ("ambient.g", "the sky's light on the clouds, green"),
    ("ambient.b", "the sky's light on the clouds, blue"),
    ("ambient_bottom", "the share of the sky's light at a cloud's base, 0 to 1"),
    ("sun_azimuth_deg", "the fallback sun's azimuth, degrees"),
    ("sun_elevation_deg", "the fallback sun's elevation, degrees"),
    ("max_distance", "how far the march reaches, world units"),
    ("horizon_fade_deg", "the elevation below which the layer fades, degrees"),
    ("sky_depth", "the stored depth that counts as sky"),
    ("shafts", "the sun's shafts through the gaps, 0 to 4"),
    ("edge", "the edge erosion fraying thin rims and bases, 0 to 1"),
    ("edge_size", "the edge noise's tile over the detail's, 0.05 to 4"),
    ("streak", "the detail drawn out along the wind, 1 to 16"),
    ("thin", "how see-through thin cloud is, 0 to 1"),
    ("powder", "the powder's darkening of the cracks, 0 to 1"),
    ("multi", "each multiple-scattering octave over the last, 0 to 0.95"),
    ("bounce", "the bounce at the layer's base over the horizon's light, 0 to 2"),
    ("silver", "the forward lobe's weight, 0 to 1"),
    ("sky_strength", "the sky cube's light on the clouds, times, 0 to 8"),
    ("cirrus", "the cirrus's share of the sky, 0 to 1"),
    ("cirrus_altitude", "the cirrus's world z"),
    ("cirrus_size", "world units a tile of the cirrus's streaks"),
    ("cirrus_stretch", "the cirrus drawn out along the wind, 1 to 16"),
    ("softness", "the edge's soft shell, 0.1 crisp to 1 a veil"),
    ("contrast", "the light's luma pulled towards the mid tone's, 0 to 1 (1: none)"),
    ("opacity", "a full column's opacity, 0 to 0.95 (0: density rules)"),
    ("paint", "the light blended to the painted tones, 0 to 1"),
    ("side", "the sky's warm sun side and cool far side on the tones, 0 to 1"),
    ("shadow_tone.r", "the painted shadow tone, red"),
    ("shadow_tone.g", "the painted shadow tone, green"),
    ("shadow_tone.b", "the painted shadow tone, blue"),
    ("mid_tone.r", "the painted middle tone, red"),
    ("mid_tone.g", "the painted middle tone, green"),
    ("mid_tone.b", "the painted middle tone, blue"),
    ("lit_tone.r", "the painted lit tone, red"),
    ("lit_tone.g", "the painted lit tone, green"),
    ("lit_tone.b", "the painted lit tone, blue"),
    ("blend_low_deg", "the painted layer alone below this elevation, degrees"),
    ("blend_high_deg", "the volumetric layer alone above this elevation, degrees"),
    ("paint_shape", "the shape from the painted cloud layers (1) or the procedural weather (0)"),
    ("paint_mean", "a typical painted cloud's opacity, 0.02 to 0.95"),
    ("paint_spread", "the opacity's spread from the mean: opaque cores, clear edges, 0 to 1"),
    ("paint_gain", "the painted value's gain before the opacity, 0.1 to 4"),
    ("paint_detail", "the painting's fine texture carving the cloud, 0 to 2"),
    ("paint_height", "how much a painted column's top follows its opacity, 0 to 1"),
    ("paint_slant", "how much the painted density follows the elevation's sine (opacity held at every angle), 0 to 1"),
    ("paint_clear_share", "the faintest share of the painted cloud that is clear, 0 to 0.3"),
    ("paint_opaque_share", "the brightest share of the painted cloud that is opaque, 0 to 0.3"),
    ("paint_grain", "the painting's full-resolution grain at the composite, 0 (off) to 2"),
    ("offset.x", "where the weather stands at time 0 along x, world units"),
    ("offset.y", "where the weather stands at time 0 along y, world units"),
];

/// The layer of the map loaded now; `None`: the map has no clouds.
static CURRENT: RwLock<Option<SkyClouds>> = RwLock::new(None);

/// The fields a tuning session set over the loaded layer, in the order
/// set.
static OVERRIDES: RwLock<Vec<(&'static str, f32)>> = RwLock::new(Vec::new());

/// The loaded layer is shown as it is, without the session's overrides.
static ALONE: AtomicBool = AtomicBool::new(false);

/// The layer in force: the loaded one with the session's [`overrides`]
/// over it, each kept only while the layer still passes
/// [`SkyClouds::check`] with it. None is over it while it is shown
/// [`set_alone`].
pub fn get() -> Option<SkyClouds> {
    let layer = loaded()?;
    Some(if ALONE.load(Ordering::Relaxed) { layer } else { with_overrides(layer, &overrides()) })
}

/// Shows the loaded layer without the session's overrides, which are kept:
/// for an editor that shows another layer for a moment.
pub fn set_alone(on: bool) {
    ALONE.store(on, Ordering::Relaxed);
}

/// The layer the map load installed, without the session's overrides.
pub fn loaded() -> Option<SkyClouds> {
    *CURRENT.read().unwrap_or_else(|e| e.into_inner())
}

/// `layer` with each of `overrides` over it that keeps it checking.
pub fn with_overrides(layer: SkyClouds, overrides: &[(&str, f32)]) -> SkyClouds {
    let mut out = layer;
    for (name, value) in overrides {
        let mut next = out;
        if next.set_field(name, *value) && next.check().is_ok() {
            out = next;
        }
    }
    out
}

/// The session's overrides: each field set and its value.
pub fn overrides() -> Vec<(&'static str, f32)> {
    OVERRIDES.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Sets the field `name` ([`FIELDS`]) over the loaded layer, live, or
/// (`None`) puts the loaded value back. Refused by name for a field the
/// layer has not, and for a value the layer in force would not pass
/// [`SkyClouds::check`] with.
pub fn set_override(name: &str, value: Option<f32>) -> Result<(), String> {
    let Some(&(key, _)) = FIELDS.iter().find(|(n, _)| *n == name) else {
        return Err(format!("no cloud field {name:?} (sky_clouds::FIELDS)"));
    };
    if let Some(v) = value {
        let mut probe = get().unwrap_or_default();
        probe.set_field(key, v);
        probe.check().map_err(|e| format!("{key} {v}: {e}"))?;
    }
    let mut o = OVERRIDES.write().unwrap_or_else(|e| e.into_inner());
    o.retain(|(n, _)| *n != key);
    if let Some(v) = value {
        o.push((key, v));
    }
    Ok(())
}

/// Makes `clouds` the layer in force (`None`: no clouds); the renderer sees
/// it at its next frame.
pub fn set(clouds: Option<SkyClouds>) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = clouds;
}

/// Whether the shader tag `shader` (its datum) is one of `painted`: the
/// same tag index (a datum's low half), as the map's tags are matched
/// elsewhere (`tags_material::Material::uses`).
pub fn lists_painted(painted: &[u32], shader: u32) -> bool {
    shader != u32::MAX && painted.iter().any(|p| *p != u32::MAX && p & 0xffff == shader & 0xffff)
}

/// The map's painted cloud layers: the datums of the `shad` tags the map's
/// `clds` tag lists ([`tag::PAINTED_BLOCK`]), installed with the layer.
static PAINTED: RwLock<Vec<u32>> = RwLock::new(Vec::new());

/// Whether the last frame drew the volumetric layer (the Clouds row On and
/// a layer in force); the frame graph notes it each frame.
static DRAWN: AtomicBool = AtomicBool::new(false);

/// The `clouds.crossfade` toggle: on (the default), the painted cloud
/// layers give way to the volumetric layer, wholly or over the blend band
/// ([`SkyClouds::keep_painted`]); off, both draw whole.
static CROSSFADE: AtomicBool = AtomicBool::new(true);

/// Makes `painted` (shader datums) the map's painted cloud layers; none is
/// faded until the sky next draws ([`note_fading`]).
pub fn set_painted(painted: Vec<u32>) {
    *PAINTED.write().unwrap_or_else(|e| e.into_inner()) = painted;
    note_fading(false);
}

/// The map's painted cloud layers, as shader datums.
pub fn painted() -> Vec<u32> {
    PAINTED.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Notes whether this frame draws the volumetric layer.
pub fn note_drawn(drawn: bool) {
    DRAWN.store(drawn, Ordering::Relaxed);
}

/// Whether the last frame drew the volumetric layer.
pub fn drawn() -> bool {
    DRAWN.load(Ordering::Relaxed)
}

/// Sets the `clouds.crossfade` toggle.
pub fn set_crossfade(on: bool) {
    CROSSFADE.store(on, Ordering::Relaxed);
}

/// The `clouds.crossfade` toggle.
pub fn crossfade() -> bool {
    CROSSFADE.load(Ordering::Relaxed)
}

/// The blend band of `layer` as the sines of its two elevations
/// ([`SkyClouds::blend_low_deg`], [`SkyClouds::blend_high_deg`]): what the
/// painted layer's fade and the volumetric layer's cover read.
pub fn band_sines(layer: &SkyClouds) -> [f32; 2] {
    [layer.blend_low_deg.to_radians().sin(), layer.blend_high_deg.to_radians().sin()]
}

/// The share of a painted cloud layer kept at elevation sine `up` under
/// the band `band` ([`band_sines`]): all of it below the band, none
/// above, a smoothstep between (`xps_sky_fade` in the sky pass). The
/// volumetric layer's cover takes the rest (`1 -` this), so the two meet
/// without a seam.
pub fn painted_share(band: [f32; 2], up: f32) -> f32 {
    let t = ((up - band[0]) / (band[1] - band[0]).max(1e-4)).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// Whether the volumetric layer crossfades with the painted layers: it
/// draws (`drawn`), the toggle is on and the map's tag lists painted
/// layers. Otherwise the volumetric layer covers every elevation and the
/// painted layers draw whole.
pub fn crossfades(drawn: bool, toggle: bool, painted: &[u32]) -> bool {
    drawn && toggle && !painted.is_empty()
}

/// A band under every direction: [`painted_share`] is 0 all over the sky.
const NOWHERE: [f32; 2] = [-3.0, -2.0];

/// The band a sky part drawn with the shader tag `shader` (its datum)
/// fades over, or `None` for a part drawn whole. It has one when the layers
/// crossfade ([`crossfades`]) and the tag lists the shader as a painted cloud
/// layer: `layer`'s own ([`band_sines`]) when it keeps the painted clouds
/// low in the sky, else [`NOWHERE`].
pub fn fade_band(drawn: bool, toggle: bool, painted: &[u32], layer: Option<&SkyClouds>, shader: u32) -> Option<[f32; 2]> {
    let layer = layer?;
    (crossfades(drawn, toggle, painted) && lists_painted(painted, shader)).then(|| if layer.keep_painted { band_sines(layer) } else { NOWHERE })
}

/// Whether the sky drew a painted cloud layer faded this frame: the sky
/// notes it where it records its parts, before the clouds draw.
static FADING: AtomicBool = AtomicBool::new(false);

/// Notes whether the sky faded a painted cloud layer this frame (a part of
/// its model took a [`fade_band_now`]).
pub fn note_fading(fading: bool) {
    FADING.store(fading, Ordering::Relaxed);
}

/// Whether the sky keeps a painted cloud layer low in it this frame: the
/// volumetric layer's cover then fades in over the band (`1 -`
/// [`painted_share`]). Otherwise the cover is at every elevation.
pub fn fading() -> bool {
    FADING.load(Ordering::Relaxed) && get().is_some_and(|layer| layer.keep_painted)
}

/// Whether the painted cloud layers gave way wholly this frame: the sky has
/// one the tag lists, and the layer does not keep it.
pub fn gave_way() -> bool {
    FADING.load(Ordering::Relaxed) && !fading()
}

/// [`fade_band`] for this frame: the last frame's [`drawn`], the toggle,
/// the map's [`painted`] list and the layer in force ([`get`]).
pub fn fade_band_now(shader: u32) -> Option<[f32; 2]> {
    let layer = get();
    fade_band(drawn(), crossfade(), &PAINTED.read().unwrap_or_else(|e| e.into_inner()), layer.as_ref(), shader)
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
        assert!(SkyClouds::parse("curl: 2.5\n").unwrap_err().contains("curl"));
        assert_eq!(SkyClouds::parse("curl: 1.6\n").map(|c| c.curl), Ok(1.6));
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

    /// Every field the tuning names reads and writes the document's own,
    /// and no other name does.
    #[test]
    fn every_field_reads_and_writes_by_its_name() {
        let base = SkyClouds::default();
        for (name, _) in FIELDS {
            let mut c = base;
            let was = c.field(name).unwrap_or_else(|| panic!("{name} reads"));
            let to = if tag::FLAG_NAMES.contains(name) { 1.0 } else { was + 0.25 };
            assert!(c.set_field(name, to), "{name} writes");
            assert_eq!(c.field(name), Some(to), "{name}");
            assert_ne!(c, base, "{name} changes the document");
        }
        assert_eq!(base.field("format"), None);
        assert!(!SkyClouds::default().set_field("nope", 1.0));
        let yaml = base.to_yaml();
        assert_eq!(SkyClouds::parse(&yaml), Ok(base), "the dump reads back: {yaml}");
    }

    /// An override is applied over the loaded layer, a bad one is refused
    /// by name, and a reset puts the loaded value back.
    #[test]
    fn an_override_sets_one_field_over_the_layer_and_a_reset_clears_it() {
        let layer = SkyClouds { coverage: 0.4, ..Default::default() };
        let o = [("coverage", 0.8), ("thickness", -5.0), ("wind.x", 7.0)];
        let c = with_overrides(layer, &o);
        assert_eq!((c.coverage, c.thickness, c.wind[0]), (0.8, layer.thickness, 7.0), "a value that fails the check is skipped");
        assert!(set_override("coverag", Some(0.5)).unwrap_err().contains("coverag"));
        assert!(set_override("coverage", Some(1.5)).unwrap_err().contains("coverage"));
    }

    /// The YAML document holds the layer only: a painted list is the tag's
    /// block, not a document field.
    #[test]
    fn the_document_has_no_painted_list() {
        assert!(SkyClouds::parse("painted_clouds: []\ncoverage: 0.5\n").is_err());
    }

    /// A painted layer gives way only while the volumetric layer draws and
    /// the toggle is on, matched by its tag index (the datum's low half):
    /// all over the sky, or over the band where the layer keeps it. The
    /// painted share runs from whole below the band to none above it.
    #[test]
    fn a_painted_layer_fades_only_under_the_volumetric_layer_with_the_toggle_on() {
        let painted = vec![0xe1a4_0123];
        let cover = 0xe1a4_0123;
        let layer = SkyClouds { keep_painted: true, ..SkyClouds::default() };
        let band = band_sines(&layer);
        let gone = fade_band(true, true, &painted, Some(&SkyClouds::default()), cover).expect("it gives way");
        assert!([-1.0, 0.0, 0.1, 1.0].iter().all(|up| painted_share(gone, *up) == 0.0), "none of it is left");
        let at = |drawn, toggle, painted: &[u32], shader| fade_band(drawn, toggle, painted, Some(&layer), shader);
        assert_eq!(at(true, true, &painted, cover), Some(band));
        assert_eq!(at(true, true, &painted, 0x0000_0123), Some(band), "the tag index decides");
        assert_eq!(at(false, true, &painted, cover), None, "no volumetric layer: the painted one draws whole");
        assert_eq!(at(true, false, &painted, cover), None, "toggle off: both draw whole");
        assert_eq!(at(true, true, &painted, 0xe1a4_0124), None, "another shader");
        assert_eq!(at(true, true, &painted, u32::MAX), None, "no shader");
        assert_eq!(at(true, true, &[u32::MAX], 0xffff), None, "a null reference lists nothing");
        assert_eq!(at(true, true, &[], cover), None);
        assert_eq!(fade_band(true, true, &painted, None, cover), None, "no layer in force");
        assert!(!crossfades(true, true, &[]), "an item with no painted layers covers every elevation");
        // 15 and 30 degrees: the painted layer whole below, gone above.
        assert_eq!(painted_share(band, 0.0), 1.0);
        assert_eq!(painted_share(band, band[0]), 1.0);
        assert_eq!(painted_share(band, band[1]), 0.0);
        assert_eq!(painted_share(band, 1.0), 0.0);
        let mid = painted_share(band, 0.5 * (band[0] + band[1]));
        assert!((mid - 0.5).abs() < 1e-5, "{mid}");
        assert!(painted_share(band, 0.3) > painted_share(band, 0.4));
    }

    /// The veil and grade fields' bounds: the tones are display colours,
    /// the band's low edge below its high one.
    #[test]
    fn the_veil_and_grade_fields_are_checked() {
        assert_eq!(SkyClouds::default().check(), Ok(()));
        assert!(SkyClouds::parse("softness: 0.05\n").unwrap_err().contains("softness"));
        assert!(SkyClouds::parse("opacity: 0.99\n").unwrap_err().contains("opacity"));
        assert!(SkyClouds::parse("paint: 1.5\n").unwrap_err().contains("paint"));
        assert!(SkyClouds::parse("contrast: -0.1\n").unwrap_err().contains("contrast"));
        assert!(SkyClouds::parse("side: 2\n").unwrap_err().contains("side"));
        assert!(SkyClouds::parse("lit_tone: [1.2, 0.9, 0.9]\n").unwrap_err().contains("lit_tone"));
        assert!(SkyClouds::parse("blend_low_deg: 40\n").unwrap_err().contains("blend_low_deg"));
        let c = SkyClouds::parse("softness: 0.9\nopacity: 0.3\npaint: 1\nblend_low_deg: 10\nblend_high_deg: 25\n").unwrap();
        assert_eq!((c.softness, c.opacity, c.paint, c.blend_low_deg, c.blend_high_deg), (0.9, 0.3, 1.0, 10.0, 25.0));
    }

    /// The painted mask's fields: off by default, each refused by name
    /// out of its range, and read from an item.
    #[test]
    fn the_painted_shape_fields_are_checked() {
        let d = SkyClouds::default();
        assert_eq!((d.paint_shape, d.paint_mean, d.paint_spread), (0.0, 0.35, 1.0), "off by default; a veil 65% clear");
        assert_eq!((d.paint_slant, d.paint_clear_share, d.paint_opaque_share, d.paint_grain), (1.0, 0.1, 0.05, 0.0), "opacity held at every angle; grain off");
        for bad in [
            "paint_shape: 1.2",
            "paint_mean: 0.0",
            "paint_mean: 0.99",
            "paint_spread: -0.1",
            "paint_gain: 0.0",
            "paint_detail: 3",
            "paint_height: 2",
            "paint_slant: 1.5",
            "paint_clear_share: 0.4",
            "paint_opaque_share: -0.1",
            "paint_grain: 3",
        ] {
            let name = bad.split(':').next().unwrap();
            assert!(SkyClouds::parse(&format!("{bad}\n")).unwrap_err().contains(name), "{bad}");
        }
        let c = SkyClouds::parse("paint_shape: 1\npaint_mean: 0.3\npaint_gain: 1.5\npaint_height: 0.8\n").unwrap();
        assert_eq!((c.paint_shape, c.paint_gain, c.paint_height), (1.0, 1.5, 0.8));
    }

    #[test]
    fn set_and_get_round_trip_and_none_is_no_clouds() {
        set(Some(SkyClouds::default()));
        assert_eq!(get(), Some(SkyClouds::default()));
        set(None);
        assert_eq!(get(), None);
    }
}
