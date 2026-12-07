//! The view's render options (docs/engine/native-render/post/graphics-options.md, "The
//! rows" and "Interfaces"): one field per Graphics row, read by the render
//! thread at a frame's start and passed to `frame_graph::walk`. Every
//! option is render-only: nothing of it reaches the guest, the scene or
//! the simulation.
//!
//! [`RenderOptions::default`] is retail everywhere. A value whose stage is
//! not built panics by name in the walk (`frame_graph::walk`), so the
//! Graphics page offers only the built ones (Reflections: Planar is
//! built, `frame_graph::mirror`, and Full, `frame_graph::reflections`;
//! Ambient Occlusion: Contact, `frame_graph::contact`).

use crate::lighting::{Lighting, lighting_from};

/// Defines a row's value enum: its variants in menu order (the first is
/// the default), the name each is spelt with in the file, the environment
/// and `render.capture`, and the variable.
macro_rules! row_values {
    ($(#[$doc:meta])* $name:ident, $var:literal, [$($variant:ident = $text:literal),+ $(,)?]) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub enum $name {
            #[default]
            $($variant),+
        }

        impl $name {
            /// The variable that locks the row.
            pub const VAR: &'static str = $var;
            /// Every value, in menu order.
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// The name the file, the variable and `render.capture` spell it with.
            pub fn name(self) -> &'static str {
                match self {
                    $($name::$variant => $text),+
                }
            }

            /// The value `text` names (case and surrounding space ignored).
            pub fn parse(text: &str) -> Option<Self> {
                let text = text.trim();
                Self::ALL.iter().copied().find(|v| v.name().eq_ignore_ascii_case(text))
            }

            /// `expected a, b or c`, for a refusal.
            pub fn expected() -> String {
                let names: Vec<&str> = Self::ALL.iter().map(|v| v.name()).collect();
                match names.split_last() {
                    Some((last, rest)) if !rest.is_empty() => format!("expected {} or {last}", rest.join(", ")),
                    _ => format!("expected {}", names.join("")),
                }
            }
        }
    };
}

row_values!(
    /// The Shadows row. Off draws no object shadow
    /// (`frame_graph::shadows`) and the lights' maps as Retail.
    Shadows, "H2_SHADOWS", [Retail = "retail", High = "high", Ultra = "ultra", Off = "off"]
);
row_values!(
    /// The Reflections row.
    Reflections, "H2_REFLECTIONS", [Retail = "retail", Planar = "planar", Full = "full"]
);
row_values!(
    /// The Anti-Aliasing row.
    AntiAliasing, "H2_AA", [Off = "off", Edge = "edge"]
);
row_values!(
    /// The Texture Filtering row.
    TextureFiltering, "H2_ANISO", [Retail = "retail", X4 = "4x", X8 = "8x", X16 = "16x"]
);
row_values!(
    /// The Ambient Occlusion row.
    AmbientOcclusion, "H2_AO", [Off = "off", Contact = "contact"]
);
row_values!(
    /// The Glamour row: On draws the post layer of `crate::glamour` (bloom,
    /// sun glare, highlight shoulder, contrast and saturation) before the
    /// HUD; Off is the retail look. The player's setting defaults to On
    /// (`game::graphics_options::GLAMOUR`); a host with no settings runs
    /// the launch value, Off.
    Glamour, "H2_GLAMOUR", [Off = "off", On = "on"]
);
row_values!(
    /// The Clouds row: On draws the volumetric cloud layer of
    /// `crate::clouds` over the sky of a map whose content names one
    /// (`frame_types::sky_clouds`), before Edge and Glamour. An experiment:
    /// Off in every preset and by default.
    Clouds, "H2_CLOUDS", [Off = "off", On = "on"]
);

row_values!(
    /// The Sun Glare row: On adds the glare around the sun to Glamour's
    /// post layer (`crate::glamour`); it has no effect with Glamour Off.
    SunGlare, "H2_SUN_GLARE", [Off = "off", On = "on"]
);
row_values!(
    /// The Lightmap Filtering row: Bicubic reads the world's lightmap with
    /// four bilinear taps in place of one (`shaders::psh::PixelOptions::bicubic`),
    /// the same colours without the texel blocks.
    LightmapFiltering, "H2_LIGHTMAP", [Retail = "retail", Bicubic = "bicubic"]
);
row_values!(
    /// The Lightmaps row: Rebaked draws our own lightmap bundle where a BSP
    /// has one that matches it (`shaders::psh::PixelOptions::lightmap_arm`,
    /// docs/engine/native-render/lighting/gpu-lightmaps.md); Retail, and a
    /// BSP without a bundle, draw the map's lightmap. The player's setting
    /// defaults to Rebaked (`game::graphics_options::LIGHTMAPS`); a host with
    /// no settings runs the launch value, Retail.
    Lightmaps, "H2_LIGHTMAPS", [Retail = "retail", Rebaked = "rebaked"]
);
row_values!(
    /// The Sharpen row: On adds a mild luma-only sharpen to Glamour's
    /// composite (`glamour.wgsl`, `fs_composite`); it has no effect with
    /// Glamour Off.
    Sharpen, "H2_SHARPEN", [Off = "off", On = "on"]
);

impl TextureFiltering {
    /// The anisotropy clamp the row raises plain fetches to (`None`: the
    /// guest's own).
    pub fn clamp(self) -> Option<u16> {
        match self {
            Self::Retail => None,
            Self::X4 => Some(4),
            Self::X8 => Some(8),
            Self::X16 => Some(16),
        }
    }
}

/// The Texture Filtering row of the frame being drawn, set by
/// `frame_graph::walk` and read where a stage's sampler is bound
/// (`program::Gpu`): samplers are bind-group state, so a change reaches
/// the next bind group and creates no pipeline.
static TEXTURE_FILTERING: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Makes `value` the row the next bindings read.
pub fn set_texture_filtering(value: TextureFiltering) {
    TEXTURE_FILTERING.store(value as u8, std::sync::atomic::Ordering::Relaxed);
}

/// The clamp of the row now drawing.
pub fn texture_filtering_clamp() -> Option<u16> {
    match TEXTURE_FILTERING.load(std::sync::atomic::Ordering::Relaxed) {
        1 => TextureFiltering::X4,
        2 => TextureFiltering::X8,
        3 => TextureFiltering::X16,
        _ => TextureFiltering::Retail,
    }
    .clamp()
}

/// The Lightmap Filtering row of the frame being drawn, set by
/// `frame_graph::walk` and written into each material's pixel block per
/// frame (`program::frame_pixel`): a change reaches the next frame and
/// recompiles nothing.
static LIGHTMAP_BICUBIC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Makes `value` the row the next frame's blocks carry.
pub fn set_lightmap_filtering(value: LightmapFiltering) {
    LIGHTMAP_BICUBIC.store(value == LightmapFiltering::Bicubic, std::sync::atomic::Ordering::Relaxed);
}

/// The live `lightmap.scale` render param, as f32 bits (1.0).
static LIGHTMAP_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000);

/// Sets the lightmap page multiplier (`lightmap.scale`); not finite or
/// negative: 1.
pub fn set_lightmap_scale(scale: f32) {
    let scale = if scale.is_finite() && scale >= 0.0 { scale } else { 1.0 };
    LIGHTMAP_SCALE.store(scale.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// The live `lightmap.view` render param, as f32 bits (0).
static LIGHTMAP_VIEW: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Sets which term of the bundle's light the arm draws (`lightmap.view`):
/// 0 the light, 1 ambient with vectors, 2 sun, 3 shade, 4 baked `V`, 5
/// ambient alone; anything else (or not finite): 0.
pub fn set_lightmap_view(view: f32) {
    let view = view.round();
    let view = if view.is_finite() && (0.0..=5.0).contains(&view) { view } else { 0.0 };
    LIGHTMAP_VIEW.store(view.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// The arm's view (0: the bundle's light).
pub fn lightmap_view() -> f32 {
    f32::from_bits(LIGHTMAP_VIEW.load(std::sync::atomic::Ordering::Relaxed))
}

/// The lightmap page multiplier (1: retail's page).
pub fn lightmap_scale() -> f32 {
    f32::from_bits(LIGHTMAP_SCALE.load(std::sync::atomic::Ordering::Relaxed))
}

/// 1 when the row now drawing is Bicubic, else 0.
pub fn lightmap_bicubic() -> u8 {
    u8::from(LIGHTMAP_BICUBIC.load(std::sync::atomic::Ordering::Relaxed))
}

/// The Lightmaps row of the frame being drawn, set by `frame_graph::walk`
/// and read where a world batch picks its texture group
/// (`program::ProgramSet::lit_batch_binding`): both sets of groups are
/// resident, so a change is the next draw's binding and recompiles nothing.
static LIGHTMAPS_REBAKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Makes `value` the row the next draws bind.
pub fn set_lightmaps(value: Lightmaps) {
    LIGHTMAPS_REBAKED.store(value == Lightmaps::Rebaked, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the row now drawing is Rebaked.
pub fn lightmaps_rebaked() -> bool {
    LIGHTMAPS_REBAKED.load(std::sync::atomic::Ordering::Relaxed)
}

/// The Reflections row the frame now drawing was planned under
/// ([`set_reflections`]): what the water reads (`crate::water::Mode`).
static REFLECTIONS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Makes `value` the Reflections row the next draws read.
pub fn set_reflections(value: Reflections) {
    let v = match value {
        Reflections::Retail => 0,
        Reflections::Planar => 1,
        Reflections::Full => 2,
    };
    REFLECTIONS.store(v, std::sync::atomic::Ordering::Relaxed);
}

/// The Reflections row now drawing.
pub fn reflections() -> Reflections {
    match REFLECTIONS.load(std::sync::atomic::Ordering::Relaxed) {
        2 => Reflections::Full,
        1 => Reflections::Planar,
        _ => Reflections::Retail,
    }
}

/// The variable of the Lighting row (`H2_LIGHTING`): its review values
/// `relight-on` and `relight-off` stay launch values with no row.
pub const LIGHTING_VAR: &str = "H2_LIGHTING";

/// The keys a row is named by in [`RenderOptions::apply`] and
/// `render.capture {options}`, in the page's order.
pub const FIELDS: [&str; 12] = [
    "lighting",
    "shadows",
    "reflections",
    "anti_aliasing",
    "texture_filtering",
    "ambient_occlusion",
    "glamour",
    "clouds",
    "sun_glare",
    "lightmap_filtering",
    "lightmaps",
    "sharpen",
];

/// What the render thread draws a frame with: one value per Graphics row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RenderOptions {
    pub lighting: Lighting,
    pub shadows: Shadows,
    pub reflections: Reflections,
    pub anti_aliasing: AntiAliasing,
    pub texture_filtering: TextureFiltering,
    pub ambient_occlusion: AmbientOcclusion,
    pub glamour: Glamour,
    pub clouds: Clouds,
    pub sun_glare: SunGlare,
    pub lightmap_filtering: LightmapFiltering,
    pub lightmaps: Lightmaps,
    pub sharpen: Sharpen,
}

impl RenderOptions {
    /// What the Enhanced preset writes ("The preset"): Bungie's lighting,
    /// drawn more sharply and more faithfully.
    pub const ENHANCED: RenderOptions = RenderOptions {
        lighting: Lighting::Retail,
        shadows: Shadows::High,
        reflections: Reflections::Planar,
        anti_aliasing: AntiAliasing::Edge,
        texture_filtering: TextureFiltering::X16,
        ambient_occlusion: AmbientOcclusion::Off,
        glamour: Glamour::On,
        clouds: Clouds::Off,
        sun_glare: SunGlare::On,
        lightmap_filtering: LightmapFiltering::Bicubic,
        lightmaps: Lightmaps::Rebaked,
        sharpen: Sharpen::On,
    };

    /// Sets the row named `field` (one of [`FIELDS`]) to the value `text`
    /// names; a named error for an unknown row or value.
    pub fn apply(&mut self, field: &str, text: &str) -> Result<(), String> {
        fn pick<T>(field: &str, text: &str, parsed: Option<T>, expected: String) -> Result<T, String> {
            parsed.ok_or_else(|| format!("{field}: {text:?}: {expected}"))
        }
        match field {
            "lighting" => self.lighting = lighting_from(Some(text)).map_err(|e| format!("{field}: {e}"))?,
            "shadows" => self.shadows = pick(field, text, Shadows::parse(text), Shadows::expected())?,
            "reflections" => self.reflections = pick(field, text, Reflections::parse(text), Reflections::expected())?,
            "anti_aliasing" => self.anti_aliasing = pick(field, text, AntiAliasing::parse(text), AntiAliasing::expected())?,
            "texture_filtering" => {
                self.texture_filtering = pick(field, text, TextureFiltering::parse(text), TextureFiltering::expected())?
            }
            "ambient_occlusion" => {
                self.ambient_occlusion = pick(field, text, AmbientOcclusion::parse(text), AmbientOcclusion::expected())?
            }
            "glamour" => self.glamour = pick(field, text, Glamour::parse(text), Glamour::expected())?,
            "clouds" => self.clouds = pick(field, text, Clouds::parse(text), Clouds::expected())?,
            "sun_glare" => self.sun_glare = pick(field, text, SunGlare::parse(text), SunGlare::expected())?,
            "lightmap_filtering" => {
                self.lightmap_filtering = pick(field, text, LightmapFiltering::parse(text), LightmapFiltering::expected())?
            }
            "lightmaps" => self.lightmaps = pick(field, text, Lightmaps::parse(text), Lightmaps::expected())?,
            "sharpen" => self.sharpen = pick(field, text, Sharpen::parse(text), Sharpen::expected())?,
            _ => return Err(format!("no render option {field:?}; one of {}", FIELDS.join(", "))),
        }
        Ok(())
    }

    /// The options a variable lookup gives, and what each bad variable
    /// said: a value unset or empty is the row's default, and so is a bad
    /// one (named in the second list by its variable), so one typo never
    /// stops the others or the launch.
    pub fn from_vars_lenient(var: &dyn Fn(&str) -> Option<String>) -> (Self, Vec<String>) {
        let var = |name: &str| var(name).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        let mut o = Self::default();
        let mut bad = Vec::new();
        match lighting_from(var(LIGHTING_VAR).as_deref()) {
            Ok(lighting) => o.lighting = lighting,
            Err(e) => bad.push(e),
        }
        let rows: [(&str, &str); 11] = [
            (Shadows::VAR, "shadows"),
            (Reflections::VAR, "reflections"),
            (AntiAliasing::VAR, "anti_aliasing"),
            (TextureFiltering::VAR, "texture_filtering"),
            (AmbientOcclusion::VAR, "ambient_occlusion"),
            (Glamour::VAR, "glamour"),
            (Clouds::VAR, "clouds"),
            (SunGlare::VAR, "sun_glare"),
            (LightmapFiltering::VAR, "lightmap_filtering"),
            (Lightmaps::VAR, "lightmaps"),
            (Sharpen::VAR, "sharpen"),
        ];
        for (name, field) in rows {
            if let Some(text) = var(name) {
                if let Err(e) = o.apply(field, &text) {
                    bad.push(format!("{name}: {e}"));
                }
            }
        }
        (o, bad)
    }

    /// [`Self::from_vars_lenient`], refused naming the first bad variable.
    pub fn from_vars(var: &dyn Fn(&str) -> Option<String>) -> Result<Self, String> {
        match Self::from_vars_lenient(var) {
            (o, bad) if bad.is_empty() => Ok(o),
            (_, mut bad) => Err(bad.swap_remove(0)),
        }
    }

    /// The process environment's options, read once (a later call is the
    /// same value): each bad variable is logged once and its row runs its
    /// default (docs/engine/native-render/post/graphics-options.md,
    /// "Known values").
    pub fn from_env() -> Self {
        static LAUNCH: std::sync::OnceLock<RenderOptions> = std::sync::OnceLock::new();
        *LAUNCH.get_or_init(|| {
            let (o, bad) = Self::from_vars_lenient(&|name| std::env::var(name).ok());
            for why in bad {
                logging::error_once!(target: "graphics", "render options: {why}; the row runs its default");
            }
            o
        })
    }

    /// The name of the row `field` now holds (the inverse of [`Self::apply`]).
    pub fn name_of(&self, field: &str) -> Option<&'static str> {
        Some(match field {
            "lighting" => match self.lighting {
                Lighting::Retail => "retail",
                Lighting::Vibey => "vibey",
                Lighting::Dynamic => "dynamic",
                Lighting::RelightOn => "relight-on",
                Lighting::RelightOff => "relight-off",
            },
            "shadows" => self.shadows.name(),
            "reflections" => self.reflections.name(),
            "anti_aliasing" => self.anti_aliasing.name(),
            "texture_filtering" => self.texture_filtering.name(),
            "ambient_occlusion" => self.ambient_occlusion.name(),
            "glamour" => self.glamour.name(),
            "clouds" => self.clouds.name(),
            "sun_glare" => self.sun_glare.name(),
            "lightmap_filtering" => self.lightmap_filtering.name(),
            "lightmaps" => self.lightmaps.name(),
            "sharpen" => self.sharpen.name(),
            _ => return None,
        })
    }

    /// Each row and the name it holds, in [`FIELDS`] order.
    pub fn names(&self) -> [(&'static str, &'static str); 12] {
        FIELDS.map(|f| (f, self.name_of(f).expect("a field of FIELDS")))
    }

    /// Whether the renderer shadows the cones it chose
    /// (docs/engine/native-render/lighting/vibey-lighting-cones.md): Vibey lighting, whose chosen
    /// lights exist, with Shadows Ultra.
    pub fn cones_shadowed(&self) -> bool {
        self.lighting == Lighting::Vibey && self.shadows == Shadows::Ultra
    }

    /// The first option whose stage is not built, as the walk names it
    /// (`None` when every value is drawn).
    pub fn unbuilt(&self) -> Option<String> {
        // Every value of every row has its stage; a row whose next value
        // has none lists it here as `(row, set, value name)`.
        let rows: [(&str, bool, &str); 0] = [];
        rows.into_iter()
            .find(|(_, set, _)| *set)
            .map(|(row, _, value)| format!("{row} {value}: no stage draws it yet (docs/engine/native-render/post/graphics-options.md, \"Slices\")"))
    }
}

/// The Graphics page's top row: derived from the rows below it, never
/// stored apart from them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Preset {
    #[default]
    Retail,
    Enhanced,
    Custom,
}

impl Preset {
    /// The preset `options` are: Retail or Enhanced when every row is, else Custom.
    pub fn of(options: &RenderOptions) -> Self {
        if *options == RenderOptions::default() {
            Self::Retail
        } else if *options == RenderOptions::ENHANCED {
            Self::Enhanced
        } else {
            Self::Custom
        }
    }

    /// What choosing the preset writes to every row; `None` for Custom,
    /// which changes nothing.
    pub fn options(self) -> Option<RenderOptions> {
        match self {
            Self::Retail => Some(RenderOptions::default()),
            Self::Enhanced => Some(RenderOptions::ENHANCED),
            Self::Custom => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| (*v).to_owned())
    }

    #[test]
    fn nothing_set_is_retail_everywhere() {
        assert_eq!(RenderOptions::from_vars(&vars(&[])).unwrap(), RenderOptions::default());
        assert_eq!(RenderOptions::from_vars(&vars(&[("H2_AA", "  ")])).unwrap(), RenderOptions::default());
        assert_eq!(RenderOptions::default().unbuilt(), None);
    }

    #[test]
    fn every_variable_parses_and_a_bad_one_is_refused_by_name() {
        let all = [
            ("H2_LIGHTING", "vibey"),
            ("H2_SHADOWS", "Ultra"),
            ("H2_REFLECTIONS", "planar"),
            ("H2_AA", "edge"),
            ("H2_ANISO", "8x"),
            ("H2_AO", " contact "),
            ("H2_GLAMOUR", "On"),
            ("H2_CLOUDS", "on"),
            ("H2_SUN_GLARE", "on"),
            ("H2_LIGHTMAP", "bicubic"),
            ("H2_LIGHTMAPS", "rebaked"),
            ("H2_SHARPEN", "on"),
        ];
        let o = RenderOptions::from_vars(&vars(&all)).unwrap();
        assert_eq!(
            o,
            RenderOptions {
                lighting: Lighting::Vibey,
                shadows: Shadows::Ultra,
                reflections: Reflections::Planar,
                anti_aliasing: AntiAliasing::Edge,
                texture_filtering: TextureFiltering::X8,
                ambient_occlusion: AmbientOcclusion::Contact,
                glamour: Glamour::On,
                clouds: Clouds::On,
                sun_glare: SunGlare::On,
                lightmap_filtering: LightmapFiltering::Bicubic,
                lightmaps: Lightmaps::Rebaked,
                sharpen: Sharpen::On,
            }
        );
        for (name, _) in all {
            let bad = [(name, "sideways")];
            let e = RenderOptions::from_vars(&vars(&bad)).unwrap_err();
            assert!(e.contains(name), "{e}");
        }
        let e = RenderOptions::from_vars(&vars(&[("H2_ANISO", "2x")])).unwrap_err();
        assert!(e.contains("expected retail, 4x, 8x or 16x"), "{e}");
    }

    /// A bad variable runs its own row at the default and is named; the
    /// other rows keep what they were given.
    #[test]
    fn a_bad_variable_runs_its_row_at_the_default_and_the_rest_hold() {
        let (o, bad) = RenderOptions::from_vars_lenient(&vars(&[
            ("H2_SHADOWS", "typo"),
            ("H2_LIGHTING", "bright"),
            ("H2_AA", "edge"),
        ]));
        assert_eq!(o, RenderOptions { anti_aliasing: AntiAliasing::Edge, ..RenderOptions::default() });
        assert_eq!(bad.len(), 2, "{bad:?}");
        assert!(bad.iter().any(|b| b.contains("H2_SHADOWS")) && bad.iter().any(|b| b.contains("H2_LIGHTING")), "{bad:?}");
    }

    #[test]
    fn the_relight_review_values_stay_launch_values() {
        let o = RenderOptions::from_vars(&vars(&[("H2_LIGHTING", "relight-off")])).unwrap();
        assert_eq!(o.lighting, Lighting::RelightOff);
        assert_eq!(o.name_of("lighting"), Some("relight-off"));
    }

    #[test]
    fn apply_and_name_of_round_trip_every_value() {
        for field in FIELDS {
            let mut o = RenderOptions::default();
            assert!(o.apply(field, "bogus").is_err(), "{field}");
            let names = match field {
                "lighting" => vec!["retail", "vibey", "dynamic"],
                "shadows" => Shadows::ALL.iter().map(|v| v.name()).collect(),
                "reflections" => Reflections::ALL.iter().map(|v| v.name()).collect(),
                "anti_aliasing" => AntiAliasing::ALL.iter().map(|v| v.name()).collect(),
                "texture_filtering" => TextureFiltering::ALL.iter().map(|v| v.name()).collect(),
                "ambient_occlusion" => AmbientOcclusion::ALL.iter().map(|v| v.name()).collect(),
                "glamour" => Glamour::ALL.iter().map(|v| v.name()).collect(),
                "clouds" => Clouds::ALL.iter().map(|v| v.name()).collect(),
                "sun_glare" => SunGlare::ALL.iter().map(|v| v.name()).collect(),
                "lightmap_filtering" => LightmapFiltering::ALL.iter().map(|v| v.name()).collect(),
                "lightmaps" => Lightmaps::ALL.iter().map(|v| v.name()).collect(),
                _ => Sharpen::ALL.iter().map(|v| v.name()).collect(),
            };
            for name in names {
                o.apply(field, name).unwrap();
                assert_eq!(o.name_of(field), Some(name), "{field}");
            }
        }
        assert!(RenderOptions::default().apply("bloom", "on").unwrap_err().contains("no render option"));
        assert_eq!(RenderOptions::default().names()[1], ("shadows", "retail"));
    }

    #[test]
    fn the_preset_is_derived_from_the_rows() {
        let mut o = RenderOptions::default();
        assert_eq!(Preset::of(&o), Preset::Retail);
        o.shadows = Shadows::High;
        assert_eq!(Preset::of(&o), Preset::Custom);
        assert_eq!(Preset::of(&RenderOptions::ENHANCED), Preset::Enhanced);
        assert_eq!(Preset::Enhanced.options(), Some(RenderOptions::ENHANCED));
        assert_eq!(Preset::Retail.options(), Some(RenderOptions::default()));
        assert_eq!(Preset::Custom.options(), None);
    }

    #[test]
    fn texture_filtering_is_built_and_names_its_clamp() {
        for v in TextureFiltering::ALL {
            let o = RenderOptions { texture_filtering: *v, ..Default::default() };
            assert_eq!(o.unbuilt(), None, "{}", v.name());
        }
        let clamps: Vec<_> = TextureFiltering::ALL.iter().map(|v| v.clamp()).collect();
        assert_eq!(clamps, [None, Some(4), Some(8), Some(16)]);
        for v in TextureFiltering::ALL {
            set_texture_filtering(*v);
            assert_eq!(texture_filtering_clamp(), v.clamp());
        }
        set_texture_filtering(TextureFiltering::Retail);
    }

    /// The Lightmaps row: Retail in the launch options, Rebaked in Enhanced,
    /// and the row the walk sets is the one the world's groups read.
    #[test]
    fn lightmaps_are_retail_at_launch_and_rebaked_in_enhanced() {
        assert_eq!(RenderOptions::default().lightmaps, Lightmaps::Retail);
        assert_eq!(RenderOptions::ENHANCED.lightmaps, Lightmaps::Rebaked);
        assert_eq!(Lightmaps::ALL.iter().map(|v| v.name()).collect::<Vec<_>>(), ["retail", "rebaked"]);
        set_lightmaps(Lightmaps::Rebaked);
        assert!(lightmaps_rebaked());
        set_lightmaps(Lightmaps::Retail);
        assert!(!lightmaps_rebaked());
        assert_eq!(RenderOptions { lightmaps: Lightmaps::Rebaked, ..Default::default() }.unbuilt(), None);
    }

    #[test]
    fn glamour_is_off_in_the_launch_options_and_on_in_enhanced() {
        assert_eq!(RenderOptions::default().glamour, Glamour::Off, "the retail look");
        assert_eq!(RenderOptions::ENHANCED.glamour, Glamour::On);
        let mut o = RenderOptions::default();
        o.apply("glamour", "ON").unwrap();
        assert_eq!(o.name_of("glamour"), Some("on"));
        assert!(o.apply("glamour", "max").unwrap_err().contains("expected off or on"));
        assert_eq!(o.unbuilt(), None, "On has its stage (glamour)");
    }

    #[test]
    fn clouds_are_off_in_every_preset_while_an_experiment() {
        assert_eq!(RenderOptions::default().clouds, Clouds::Off);
        assert_eq!(RenderOptions::ENHANCED.clouds, Clouds::Off);
        let mut o = RenderOptions::default();
        o.apply("clouds", "on").unwrap();
        assert_eq!(o.name_of("clouds"), Some("on"));
        assert_eq!(Preset::of(&o), Preset::Custom);
        assert_eq!(o.unbuilt(), None, "On has its stage (clouds)");
    }

    #[test]
    fn the_crisp_set_is_off_in_the_launch_options_and_on_in_enhanced() {
        let launch = RenderOptions::default();
        assert_eq!((launch.sun_glare, launch.lightmap_filtering, launch.sharpen), (SunGlare::Off, LightmapFiltering::Retail, Sharpen::Off));
        let e = RenderOptions::ENHANCED;
        assert_eq!((e.sun_glare, e.lightmap_filtering, e.sharpen), (SunGlare::On, LightmapFiltering::Bicubic, Sharpen::On));
        assert_eq!((e.anti_aliasing, e.texture_filtering), (AntiAliasing::Edge, TextureFiltering::X16));
        let mut o = RenderOptions::default();
        o.apply("lightmap_filtering", "BICUBIC").unwrap();
        assert_eq!(o.name_of("lightmap_filtering"), Some("bicubic"));
        assert!(o.apply("sharpen", "max").unwrap_err().contains("expected off or on"));
        assert_eq!(o.unbuilt(), None);
        set_lightmap_filtering(LightmapFiltering::Bicubic);
        assert_eq!(lightmap_bicubic(), 1);
        set_lightmap_filtering(LightmapFiltering::Retail);
        assert_eq!(lightmap_bicubic(), 0);
    }

    #[test]
    fn contact_is_built() {
        let o = RenderOptions { ambient_occlusion: AmbientOcclusion::Contact, ..Default::default() };
        assert_eq!(o.unbuilt(), None, "Contact has its stage (frame_graph::contact)");
    }

    #[test]
    fn every_option_has_its_stage() {
        let o = RenderOptions { reflections: Reflections::Full, ..Default::default() };
        assert_eq!(o.unbuilt(), None, "Full has its stage (frame_graph::reflections)");
        let o = RenderOptions { anti_aliasing: AntiAliasing::Edge, ..Default::default() };
        assert_eq!(o.unbuilt(), None, "Edge has its stage");
        let o = RenderOptions { shadows: Shadows::Ultra, ..Default::default() };
        assert_eq!(o.unbuilt(), None, "Ultra has its stage");
        let o = RenderOptions { lighting: Lighting::Vibey, shadows: Shadows::High, ..Default::default() };
        assert_eq!(o.unbuilt(), None, "Vibey and High are drawn");
    }
}
