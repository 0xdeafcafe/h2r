//! Lighting shared by the native and browser object previews.

#[cfg(any(test, not(feature = "native")))]
use level_objects::host;
#[cfg(feature = "native")]
use level_objects::host::{FloorTexels, HostLight};
use level_objects::host::ObjectLight;
use scenario_edit::geometry::{Camera, cross, normalize};
#[cfg(any(test, feature = "native"))]
use scenario_edit::geometry::dot;
use scenario_edit::native_view::preview::{self, Lamp, ShapeLight};

#[cfg(any(test, not(feature = "native")))]
use super::App;

pub(crate) const STUDIO: &str = "Studio";
pub(crate) const DAYLIGHT: &str = "Daylight";

/// Brightness as a percentage, as shown in the field and the API.
pub(crate) const BRIGHTNESS: [f32; 2] = [25.0, 400.0];
pub(crate) const DEFAULT_BRIGHTNESS: f32 = 100.0;

pub(crate) fn checked_brightness(value: f32) -> Result<f32, &'static str> {
    (BRIGHTNESS[0]..=BRIGHTNESS[1]).contains(&value).then_some(value)
        .ok_or("brightness must be between 25 and 400 percent")
}

/// Preview brightness as selected in the window or in a render request.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Brightness {
    #[default]
    Auto,
    Manual(f32),
}

impl Brightness {
    pub(crate) fn resolve(self, metered: f32) -> f32 {
        match self {
            Self::Auto => metered,
            Self::Manual(value) => value,
        }
    }

    #[cfg(feature = "native")]
    pub(crate) fn json(self) -> serde_json::Value {
        match self {
            Self::Auto => serde_json::json!("auto"),
            Self::Manual(value) => serde_json::json!(value),
        }
    }

    fn from_ini(value: &str) -> Self {
        let manual = value.strip_prefix("manual:");
        let Ok(value) = manual.unwrap_or(value).parse() else { return Self::Auto };
        match checked_brightness(value) {
            // The old layout always wrote 100, including at the default.
            Ok(value) if manual.is_some() || value != DEFAULT_BRIGHTNESS => Self::Manual(value),
            _ => Self::Auto,
        }
    }
}

/// Display value around 0.30 is already readable under the Studio rig.
/// A very dark base map gets at most three times the shadow exposure.
pub(crate) fn auto_brightness(value: Option<f32>) -> f32 {
    let Some(value) = value.filter(|v| v.is_finite()) else { return DEFAULT_BRIGHTNESS };
    let dark = ((0.31 - value) / 0.18).clamp(0.0, 1.0);
    (100.0 + 200.0 * dark * dark * (3.0 - 2.0 * dark)).round()
}

/// Meter the same default piece that its thumbnail uses. This runs on the
/// object's read, so turning it or playing a material never meters it again.
pub(crate) fn read_auto_brightness<R: std::io::Read + std::io::Seek>(
    map: &mut map::Map<R>,
    files: &mut assets::ResourceFiles,
    tags: &tags::object::Context,
    object: map::TagId,
) -> f32 {
    let group = tags.catalog.get(object).map(|t| t.group.0);
    let bare_model = match group.as_ref() {
        Some(b"mode") => Some(object),
        Some(b"hlmt") => tags.resolve_model(object, tags::localization::StringId(0))
            .ok().and_then(|model| model.render_model).map(|tag| tag.id),
        _ => None,
    };
    let piece = match bare_model {
        Some(mode) => preview::render_model(map, files, mode),
        None => preview::object(map, tags, files, object, None),
    };
    auto_brightness(piece.ok().and_then(|piece| piece.base_value()))
}

/// The one choice shared by every preview in the window.
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewLight {
    pub(crate) picked: Option<String>,
    pub(crate) brightness: Brightness,
}

impl Default for PreviewLight {
    fn default() -> Self {
        Self { picked: None, brightness: Brightness::Auto }
    }
}

impl PreviewLight {
    pub fn from_ini(ini: &str) -> Self {
        let mut settings = Self::default();
        let mut section = false;
        for line in ini.lines().map(str::trim) {
            if line.starts_with('[') {
                section = line == "[Studio][Preview]";
            } else if section {
                if let Some(name) = line.strip_prefix("Light=") {
                    // Names are quoted so even a saved spot with spaces survives.
                    settings.picked = serde_json::from_str(name).unwrap_or_default();
                }
                if let Some(value) = line.strip_prefix("Brightness=") {
                    settings.brightness = Brightness::from_ini(value);
                }
            }
        }
        settings
    }

    pub fn restore_ini(&mut self, ini: &str) {
        *self = Self::from_ini(ini);
    }

    /// The fields within the preview section, alongside Backdrop.
    pub fn ini_fields(&self) -> String {
        let name = serde_json::to_string(&self.picked).expect("a light name is a string");
        let brightness = match self.brightness {
            Brightness::Auto => "auto".to_owned(),
            Brightness::Manual(value) => format!("manual:{value}"),
        };
        format!("Light={name}\nBrightness={brightness}\n")
    }
}

/// The actual lighting inputs of a picture, held bit for bit so a repeated
/// frame or an asynchronous material read keeps the exact same values.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum LightKey {
    Flat,
    Studio(u32),
    #[cfg(feature = "native")]
    Floor([[u32; 3]; 3], u32),
    #[cfg(not(feature = "native"))]
    Direct([[u32; 3]; 5], u32),
}

impl Default for LightKey {
    fn default() -> Self {
        Self::studio(DEFAULT_BRIGHTNESS)
    }
}

impl LightKey {
    pub(crate) const fn studio(brightness: f32) -> Self {
        Self::Studio(brightness.to_bits())
    }

    #[cfg(feature = "native")]
    pub(crate) fn floor(floor: FloorTexels, brightness: f32) -> Self {
        Self::Floor([floor.page, floor.base, floor.way].map(|v| v.map(f32::to_bits)), brightness.to_bits())
    }

    /// Dimming still changes the lamps. Brightening lifts the dark pixels
    /// after shading, with the original highlights available to the shoulder.
    pub(crate) fn for_preview(self) -> (Self, f32) {
        let split = |bits: u32| {
            let percent = f32::from_bits(bits);
            (percent.min(100.0).to_bits(), percent.max(100.0) / 100.0)
        };
        match self {
            Self::Flat => (Self::Flat, 1.0),
            Self::Studio(bits) => {
                let (base, gain) = split(bits);
                (Self::Studio(base), gain)
            }
            #[cfg(feature = "native")]
            Self::Floor(texels, bits) => {
                let (base, gain) = split(bits);
                (Self::Floor(texels, base), gain)
            }
            #[cfg(not(feature = "native"))]
            Self::Direct(record, bits) => {
                let (base, gain) = split(bits);
                (Self::Direct(record, base), gain)
            }
        }
    }

    #[cfg(feature = "native")]
    pub(crate) fn resolve(self, camera: &Camera, over: impl FnOnce(&FloorTexels) -> HostLight) -> HostLight {
        match self {
            Self::Floor([page, base, way], brightness) => {
                let read = |v: [u32; 3]| v.map(f32::from_bits);
                let mut host = over(&FloorTexels { page: read(page), base: read(base), way: read(way) });
                host.light = scaled(host.light, f32::from_bits(brightness));
                host
            }
            Self::Studio(brightness) => scaled(studio_light(camera), f32::from_bits(brightness)).into(),
            Self::Flat => by_its_colours().into(),
        }
    }

    #[cfg(not(feature = "native"))]
    pub(crate) fn direct(light: ObjectLight, brightness: f32) -> Self {
        let ObjectLight { ambient, primary, primary_direction, secondary, secondary_direction } = light;
        Self::Direct([ambient, primary, primary_direction, secondary, secondary_direction].map(|v| v.map(f32::to_bits)), brightness.to_bits())
    }

    #[cfg(not(feature = "native"))]
    pub(crate) fn resolve(self, camera: &Camera) -> ObjectLight {
        match self {
            Self::Direct(bits, brightness) => {
                let [ambient, primary, primary_direction, secondary, secondary_direction] = bits.map(|v| v.map(f32::from_bits));
                scaled(ObjectLight { ambient, primary, primary_direction, secondary, secondary_direction }, f32::from_bits(brightness))
            }
            Self::Studio(brightness) => scaled(studio_light(camera), f32::from_bits(brightness)),
            Self::Flat => by_its_colours(),
        }
    }
}

/// Neutral fill, a broad key from above camera left and a rim from the far
/// side. Halo's object pass doubles these colours. Even a surface receiving
/// both lamps in full stays below 1.0 at the standard brightness.
pub(crate) fn studio_light(camera: &Camera) -> ObjectLight {
    let [forward, mut right, mut up] = camera.basis();
    if right == [0.0; 3] {
        let (sine, cosine) = camera.yaw.sin_cos();
        right = [-sine, cosine, 0.0];
        up = cross(right, forward);
    }
    let travels = |along: f32, across: f32, height: f32| {
        normalize(std::array::from_fn(|i| along * forward[i] + across * right[i] - height * up[i]))
    };
    ObjectLight {
        ambient: [0.30; 3],
        primary: [0.125; 3],
        primary_direction: travels(0.82, 0.43, 0.48),
        secondary: [0.055; 3],
        secondary_direction: travels(-0.88, -0.41, 0.26),
    }
}

/// Diffuse lighting for the lightweight painted thumbnails, in full units.
#[cfg(any(test, feature = "native"))]
pub(crate) fn diffuse_at(light: &ObjectLight, normal: [f32; 3]) -> [f32; 3] {
    let key = (-dot(normal, light.primary_direction)).max(0.0);
    let rim = (-dot(normal, light.secondary_direction)).max(0.0);
    std::array::from_fn(|c| 2.0 * (light.ambient[c] + key * light.primary[c] + rim * light.secondary[c]))
}

/// The same display-space shoulder as the backdrop pass. All channels
/// share one factor so that brightening a saturated base keeps its hue.
#[cfg(any(test, feature = "native"))]
pub(crate) fn brighten(colour: [f32; 3], gain: f32) -> [f32; 3] {
    let headroom = 1.0 - colour.into_iter().fold(0.0, f32::max).clamp(0.0, 1.0);
    let factor = 1.0 + (gain - 1.0) * headroom * headroom;
    colour.map(|c| c * factor)
}

fn scaled(mut light: ObjectLight, brightness: f32) -> ObjectLight {
    let gain = brightness / DEFAULT_BRIGHTNESS;
    for colour in [&mut light.ambient, &mut light.primary, &mut light.secondary] {
        *colour = colour.map(|c| c * gain);
    }
    light
}

/// The sun of a map with none, or of one that is only browsed: a bright
/// late morning.
#[cfg(any(test, not(feature = "native")))]
const SUN: ([f32; 3], [f32; 3]) = ([1.0, 0.95, 0.87], [0.45, -0.45, 0.77]);

/// The light of the open level's sun and sky on an object in the open, as
/// the World lights one with no floor under it.
#[cfg(any(test, not(feature = "native")))]
pub(crate) fn level_light(app: &App) -> ObjectLight {
    let open = app.browsing().is_none();
    let sun = app
        .session
        .scene()
        .filter(|_| open)
        .and_then(|s| s.atmosphere.sun);
    sun.map_or_else(daylight, |sun| host::floor_light(None, Some(sun.light())).unwrap_or_else(daylight))
}

#[cfg(any(test, not(feature = "native")))]
pub(crate) fn daylight() -> ObjectLight {
    host::floor_light(None, Some(SUN)).unwrap_or_else(by_its_colours)
}

/// The light that shows an object by its colours: as much from everywhere as
/// draws a base map whole, and none from anywhere.
pub(crate) fn by_its_colours() -> ObjectLight {
    let down = [0.0, 0.0, -1.0];
    ObjectLight {
        ambient: [0.5; 3],
        primary: [0.0; 3],
        primary_direction: down,
        secondary: [0.0; 3],
        secondary_direction: down,
    }
}

/// The same on a shape that is not an object.
pub(crate) fn shape_light(light: &ObjectLight) -> ShapeLight {
    let lamp = |colour, from: [f32; 3]| Lamp {
        colour,
        toward: from.map(|v| -v),
    };
    ShapeLight {
        ambient: light.ambient,
        lamps: [
            lamp(light.primary, light.primary_direction),
            lamp(light.secondary, light.secondary_direction),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_keeps_white_in_range_and_every_side_lit_as_the_camera_turns() {
        for yaw in [0.0, 0.7, 1.6, 3.2, 4.5, 6.1] {
            for pitch in [-1.57, -0.5, 0.0, 0.75, 1.57] {
                let camera = Camera { yaw, pitch, ..Camera::default() };
                let [forward, right, up] = camera.basis();
                let light = studio_light(&camera);
                let key = light.primary_direction.map(|v| -v);
                let rim = light.secondary_direction.map(|v| -v);
                assert!(dot(key, up) > 0.4 && dot(key, right) < -0.4 && dot(key, forward) < -0.75);
                assert!(dot(rim, forward) > 0.85);
                for c in 0..3 {
                    // Every Lambertian normal receives at least ambient and
                    // at most both lamps in full, in Halo's doubled units.
                    assert!(2.0 * light.ambient[c] >= 0.60);
                    assert!(2.0 * (light.ambient[c] + light.primary[c] + light.secondary[c]) < 1.0);
                }
                for normal in [forward, right, up].into_iter().flat_map(|n| [n, n.map(|v| -v)]) {
                    assert!(diffuse_at(&light, normal).iter().all(|v| (0.60..1.0).contains(v)));
                }
            }
        }
    }

    #[test]
    fn brightness_scales_the_colours_and_keeps_the_directions() {
        let standard = studio_light(&Camera::default());
        let dim = scaled(standard, 25.0);
        let bright = scaled(standard, 400.0);
        for (original, at_quarter, at_four) in [
            (standard.ambient, dim.ambient, bright.ambient),
            (standard.primary, dim.primary, bright.primary),
            (standard.secondary, dim.secondary, bright.secondary),
        ] {
            assert_eq!(at_quarter, original.map(|v| v * 0.25));
            assert_eq!(at_four, original.map(|v| v * 4.0));
        }
        assert_eq!(dim.primary_direction, standard.primary_direction);
        assert_eq!(bright.secondary_direction, standard.secondary_direction);
    }

    #[test]
    fn auto_lifts_dark_bases_and_leaves_readable_bases_near_standard() {
        for value in [0.13, 0.16, 0.20, 0.22] {
            let percent = auto_brightness(Some(value));
            assert!((200.0..=300.0).contains(&percent), "{value}: {percent}%");
        }
        for value in [0.28, 0.30, 0.34, 0.44] {
            let percent = auto_brightness(Some(value));
            assert!((100.0..=125.0).contains(&percent), "{value}: {percent}%");
        }
        assert_eq!(auto_brightness(None), 100.0);
        assert_eq!(auto_brightness(Some(f32::NAN)), 100.0);
    }

    #[test]
    fn the_shadow_boost_keeps_shiny_trim_below_white() {
        let barrel = [33.0 / 255.0; 3];
        let stock = [57.0 / 255.0; 3];
        let bright_trim = [0.78, 0.74, 0.70];
        for (percent, gain) in [(200.0, 2.0), (300.0, 3.0), (400.0, 4.0)] {
            assert_eq!(LightKey::studio(percent).for_preview(), (LightKey::studio(100.0), gain));
            let barrel_gain = brighten(barrel, gain)[0] / barrel[0];
            let stock_gain = brighten(stock, gain)[0] / stock[0];
            let trim = brighten(bright_trim, gain);
            assert!(barrel_gain > stock_gain && stock_gain > trim[0] / bright_trim[0]);
            assert!(trim[0] < 0.90, "{percent}% burns the trim: {trim:?}");
            assert_eq!(brighten([1.0; 3], gain), [1.0; 3]);
        }
        assert_eq!(LightKey::Flat.for_preview(), (LightKey::Flat, 1.0));
        assert_eq!(LightKey::studio(25.0).for_preview(), (LightKey::studio(25.0), 1.0));
    }

    #[test]
    fn preview_lighting_survives_reload_of_the_layout() {
        let old_ini = "[Studio][Preview]\nBackdrop=plain\n";
        assert_eq!(PreviewLight::from_ini(old_ini), PreviewLight::default());
        assert_eq!(PreviewLight::from_ini("[Studio][Preview]\nBrightness=100\n").brightness, Brightness::Auto);
        let explicit = PreviewLight { brightness: Brightness::Manual(100.0), ..PreviewLight::default() };
        assert_eq!(PreviewLight::from_ini(&format!("{old_ini}{}", explicit.ini_fields())), explicit);
        let saved = PreviewLight { picked: Some("My saved spot".into()), brightness: Brightness::Manual(137.5) };
        let ini = format!("{old_ini}{}\n[Other][Window]\nBrightness=25\n", saved.ini_fields());
        let mut restarted = PreviewLight::default();
        restarted.restore_ini(&ini);
        assert_eq!(restarted, saved);
        assert_eq!(crate::app::pose_background::Backdrop::from_ini(&ini), crate::app::pose_background::Backdrop::Plain);
        assert_eq!(PreviewLight::from_ini("[Studio][Preview]\nBrightness=NaN\n"), PreviewLight::default());
    }

    /// By its colours alone an object has the same light on every side.
    #[test]
    fn an_object_by_its_colours_has_no_lamp() {
        let light = by_its_colours();
        assert_eq!((light.primary, light.secondary), ([0.0; 3], [0.0; 3]));
        assert_eq!(light.ambient, [0.5; 3], "half range is a base map whole");
    }

    /// With no level open an object is lit as by day, from above, and a
    /// shape takes the very same light.
    #[test]
    fn with_no_level_it_is_a_bright_morning() {
        let light = level_light(&App::new());
        let shape = shape_light(&light);
        let brightest = shape.lamps[0];
        assert!(brightest.toward[2] > 0.2, "{brightest:?} is above");
        let whole =
            |c: usize| shape.ambient[c] + shape.lamps.iter().map(|l| l.colour[c]).sum::<f32>();
        assert!(
            (0..3).all(|c| whole(c) > 0.4 && whole(c) < 1.0),
            "{shape:?} draws the base map near whole"
        );
        assert_eq!(shape.ambient, light.ambient);
    }
}
