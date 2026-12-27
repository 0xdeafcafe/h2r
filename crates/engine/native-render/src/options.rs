//! The view's render options (docs/engine/native-render/post/graphics-options.md, "The
//! rows" and "Interfaces"): one field per Graphics row ([`ROW_FIELDS`]) and
//! the two the Lighting row drives ([`LIGHTING_KNOBS`]: Shadows,
//! Lightmaps), read by the render thread at a frame's
//! start and passed to `frame_graph::walk`. Every option is render-only:
//! nothing of it reaches the guest, the scene or the simulation.
//!
//! [`RenderOptions::default`] is retail everywhere. A value whose stage is
//! not built panics by name in the walk (`frame_graph::walk`), so the
//! Graphics page offers only the built ones (Reflections: Planar is
//! built, `frame_graph::mirror`, and Full, `frame_graph::reflections`).

use crate::lighting::{Lighting, lighting_from};

/// Defines a row's value enum: its variants in menu order (the first is
/// the default), the name each is spelt with in the file, the environment
/// and `render.capture`, and the variable (none for a knob the Lighting row
/// drives).
macro_rules! row_values {
    ($(#[$doc:meta])* $name:ident, $($var:literal,)? [$($variant:ident = $text:literal),+ $(,)?]) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub enum $name {
            #[default]
            $($variant),+
        }

        impl $name {
            $(
            /// The variable that locks the row.
            pub const VAR: &'static str = $var;
            )?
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
    /// The shadows the Lighting row picks (Retail: Retail,
    /// Dynamic: Ultra; [`RenderOptions::set_lighting`]). Off draws no object
    /// shadow (`frame_graph::shadows`) and the lights' maps as Retail; no
    /// Lighting value picks it. The `shadows.source` render param forces it
    /// live ([`set_shadows_source`]).
    Shadows, [Retail = "retail", High = "high", Ultra = "ultra", Off = "off"]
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
    /// The Glamour row: On draws the post layer of `crate::glamour` (bloom,
    /// sun glare, highlight shoulder, contrast and saturation) before the
    /// HUD; Off is the retail look. The player's setting defaults to On
    /// (`game::graphics_options::GLAMOUR`); a host with no settings runs
    /// the launch value, Off.
    Glamour, "H2_GLAMOUR", [Off = "off", On = "on"]
);
row_values!(
    /// The Clouds row: On draws the cloud layer of `crate::clouds` in place
    /// of a sky's painted clouds, on a map whose content names one
    /// (`sky_clouds`), before Edge and Glamour. Fast draws it, and a level's
    /// mist, from fewer texels (`crate::clouds::fast`). Off draws the
    /// painted clouds whole, and so does Lighting Retail
    /// (`crate::clouds::drawn_with`). [`RenderOptions`] starts it On.
    Clouds, "H2_CLOUDS", [Off = "off", On = "on", Fast = "fast"]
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
    /// The lightmaps the Lighting row picks (Retail and Dynamic: Retail;
    /// [`RenderOptions::set_lighting`]): Rebaked, which only the knob or the
    /// `lightmap.source` render param picks, draws our
    /// own lightmap bundle where a BSP has one that matches it
    /// (`shaders::psh::PixelOptions::lightmap_arm`,
    /// docs/engine/native-render/lighting/gpu-lightmaps.md); Retail, and a
    /// BSP without a bundle, draw the map's lightmap. The `lightmap.source`
    /// render param forces it live ([`set_lightmap_source`]).
    Lightmaps, [Retail = "retail", Rebaked = "rebaked"]
);
row_values!(
    /// The Sharpen row: On adds a mild luma-only sharpen to Glamour's
    /// composite (`glamour.wgsl`, `fs_composite`); it has no effect with
    /// Glamour Off.
    Sharpen, "H2_SHARPEN", [Off = "off", On = "on"]
);
row_values!(
    /// The Soft Particles row: On fades each particle's fragment by the depth
    /// between it and the scene behind it, over a share of the particle's
    /// radius (`particle_draw.wgsl`, `soft_k`), so a sprite meets a floor or
    /// a wall without a hard seam. Off is the hard depth test Halo 2 drew
    /// with; retail had no such fade.
    SoftParticles, "H2_SOFT_PARTICLES", [Off = "off", On = "on"]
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

/// The knob values the `*.source` render params force over the Lighting
/// row ([`RenderOptions::with_forced_knobs`];
/// docs/engine/native-render/post/graphics-options.md, "Internal knobs"),
/// for an A/B on one running game: per knob, 0 follows the row and `n`
/// forces the knob's `ALL[n - 1]`. Slots: shadows, lightmaps.
static FORCED: [std::sync::atomic::AtomicU8; 2] = [std::sync::atomic::AtomicU8::new(0), std::sync::atomic::AtomicU8::new(0)];

/// Stores `value` for the knob in `slot` with `len` values: a whole number
/// from 1 to `len` forces that value; anything else follows the row.
fn force(slot: usize, len: usize, value: f32) {
    let n = value.round();
    let n = if n.is_finite() && n >= 1.0 && n <= len as f32 { n as u8 } else { 0 };
    FORCED[slot].store(n, std::sync::atomic::Ordering::Relaxed);
}

/// The value forced in `slot`, as an index into the knob's `ALL`.
fn forced(slot: usize) -> Option<usize> {
    FORCED[slot].load(std::sync::atomic::Ordering::Relaxed).checked_sub(1).map(usize::from)
}

/// The `shadows.source` param: 0 the Lighting row's, 1 Retail, 2 High, 3
/// Ultra, 4 Off.
pub fn set_shadows_source(value: f32) {
    force(0, Shadows::ALL.len(), value);
}

/// The `lightmap.source` param: 0 the Lighting row's, 1 Retail, 2 Rebaked.
pub fn set_lightmap_source(value: f32) {
    force(1, Lightmaps::ALL.len(), value);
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

/// The Soft Particles row of the frame being drawn, set by
/// `frame_graph::walk` and read by the particle stage
/// (`frame_graph::particles`), which picks its pipelines and its depth
/// attachment by it.
static SOFT_PARTICLES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Makes `value` the row the next particle draws read.
pub fn set_soft_particles(value: SoftParticles) {
    SOFT_PARTICLES.store(value == SoftParticles::On, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the row now drawing is On.
pub fn soft_particles() -> bool {
    SOFT_PARTICLES.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether the planar mirrors (the ocean's and the lakes') replay the
/// view's own player: the first person leaves its owner's body out of the
/// view, so a mirror shows it only when the row draws mirrors at all
/// (Planar and Full; Retail draws none). The screen-space march and the
/// live probe cannot show it (docs/engine/native-render/post/graphics-options.md,
/// "The player in the mirrors").
pub fn mirrors_draw_own_body(row: Reflections) -> bool {
    row != Reflections::Retail
}

/// The variable of the Lighting row (`H2_LIGHTING`): its review values
/// `relight-on` and `relight-off` stay launch values with no row.
pub const LIGHTING_VAR: &str = "H2_LIGHTING";

/// The Graphics page's rows by the field each feeds, in the page's order
/// (`game::graphics_options::ROWS`).
pub const ROW_FIELDS: [&str; 10] = [
    "lighting",
    "reflections",
    "anti_aliasing",
    "texture_filtering",
    "glamour",
    "clouds",
    "sun_glare",
    "lightmap_filtering",
    "sharpen",
    "soft_particles",
];

/// The fields the Lighting row sets ([`RenderOptions::set_lighting`]) and
/// no page row names: internal knobs that `render.capture {options}`,
/// `RenderOptions::apply` after the Lighting row, and tests can set apart.
pub const LIGHTING_KNOBS: [&str; 2] = ["shadows", "lightmaps"];

/// The keys a field is named by in [`RenderOptions::apply`] and
/// `render.capture {options}`: every row and knob, Lighting first, so a
/// knob named after it overrides what it set.
pub const FIELDS: [&str; 12] = [
    "lighting",
    "shadows",
    "reflections",
    "anti_aliasing",
    "texture_filtering",
    "glamour",
    "clouds",
    "sun_glare",
    "lightmap_filtering",
    "lightmaps",
    "sharpen",
    "soft_particles",
];

/// What the render thread draws a frame with: one value per Graphics row
/// and per knob the Lighting row drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RenderOptions {
    pub lighting: Lighting,
    pub shadows: Shadows,
    pub reflections: Reflections,
    pub anti_aliasing: AntiAliasing,
    pub texture_filtering: TextureFiltering,
    pub glamour: Glamour,
    pub clouds: Clouds,
    pub sun_glare: SunGlare,
    pub lightmap_filtering: LightmapFiltering,
    pub lightmaps: Lightmaps,
    pub sharpen: Sharpen,
    pub soft_particles: SoftParticles,
}

/// The Retail preset: every row at its first value but Clouds, which
/// Lighting Retail never draws, so raising Lighting alone gives the clouds
/// their depth.
impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            lighting: Lighting::default(),
            shadows: Shadows::default(),
            reflections: Reflections::default(),
            anti_aliasing: AntiAliasing::default(),
            texture_filtering: TextureFiltering::default(),
            glamour: Glamour::default(),
            clouds: Clouds::On,
            sun_glare: SunGlare::default(),
            lightmap_filtering: LightmapFiltering::default(),
            lightmaps: Lightmaps::default(),
            sharpen: Sharpen::default(),
            soft_particles: SoftParticles::default(),
        }
    }
}

impl RenderOptions {
    /// What the Enhanced preset writes ("The preset"): Lighting Dynamic
    /// (and the knobs it sets), drawn sharply.
    pub const ENHANCED: RenderOptions = RenderOptions {
        lighting: Lighting::Dynamic,
        shadows: Shadows::Ultra,
        reflections: Reflections::Retail,
        anti_aliasing: AntiAliasing::Edge,
        texture_filtering: TextureFiltering::X16,
        glamour: Glamour::On,
        clouds: Clouds::On,
        sun_glare: SunGlare::On,
        lightmap_filtering: LightmapFiltering::Bicubic,
        lightmaps: Lightmaps::Retail,
        sharpen: Sharpen::On,
        soft_particles: SoftParticles::On,
    };

    /// Sets the row named `field` (one of [`FIELDS`]) to the value `text`
    /// names; a named error for an unknown row or value.
    pub fn apply(&mut self, field: &str, text: &str) -> Result<(), String> {
        fn pick<T>(field: &str, text: &str, parsed: Option<T>, expected: String) -> Result<T, String> {
            parsed.ok_or_else(|| format!("{field}: {text:?}: {expected}"))
        }
        match field {
            "lighting" => self.set_lighting(lighting_from(Some(text)).map_err(|e| format!("{field}: {e}"))?),
            "shadows" => self.shadows = pick(field, text, Shadows::parse(text), Shadows::expected())?,
            "reflections" => self.reflections = pick(field, text, Reflections::parse(text), Reflections::expected())?,
            "anti_aliasing" => self.anti_aliasing = pick(field, text, AntiAliasing::parse(text), AntiAliasing::expected())?,
            "texture_filtering" => {
                self.texture_filtering = pick(field, text, TextureFiltering::parse(text), TextureFiltering::expected())?
            }
            "glamour" => self.glamour = pick(field, text, Glamour::parse(text), Glamour::expected())?,
            "clouds" => self.clouds = pick(field, text, Clouds::parse(text), Clouds::expected())?,
            "sun_glare" => self.sun_glare = pick(field, text, SunGlare::parse(text), SunGlare::expected())?,
            "lightmap_filtering" => {
                self.lightmap_filtering = pick(field, text, LightmapFiltering::parse(text), LightmapFiltering::expected())?
            }
            "lightmaps" => self.lightmaps = pick(field, text, Lightmaps::parse(text), Lightmaps::expected())?,
            "sharpen" => self.sharpen = pick(field, text, Sharpen::parse(text), Sharpen::expected())?,
            "soft_particles" => {
                self.soft_particles = pick(field, text, SoftParticles::parse(text), SoftParticles::expected())?
            }
            _ => return Err(format!("no render option {field:?}; one of {}", FIELDS.join(", "))),
        }
        Ok(())
    }

    /// Sets the Lighting row and the knobs it drives
    /// (docs/engine/native-render/post/graphics-options.md, "Lighting"):
    ///
    /// | Lighting | `lighting` | Shadows | Lightmaps |
    /// |---|---|---|---|
    /// | Retail | Retail | Retail | Retail |
    /// | Dynamic | Dynamic | Ultra | Retail |
    ///
    /// The relight review values set `lighting` alone.
    pub fn set_lighting(&mut self, lighting: Lighting) {
        self.lighting = lighting;
        let (shadows, lightmaps) = match lighting {
            Lighting::Retail => (Shadows::Retail, Lightmaps::Retail),
            Lighting::Dynamic => (Shadows::Ultra, Lightmaps::Retail),
            Lighting::RelightOn | Lighting::RelightOff => return,
        };
        self.shadows = shadows;
        self.lightmaps = lightmaps;
    }

    /// These options with the knobs the `*.source` render params force
    /// ([`set_shadows_source`], [`set_lightmap_source`])
    /// in place of the Lighting row's; a knob no param forces keeps its
    /// value. The frame owner's options read through it
    /// (`game::render_glue::render_options`), so `render.frame` names the
    /// forced values.
    pub fn with_forced_knobs(mut self) -> Self {
        if let Some(i) = forced(0) {
            self.shadows = Shadows::ALL[i];
        }
        if let Some(i) = forced(1) {
            self.lightmaps = Lightmaps::ALL[i];
        }
        self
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
            Ok(lighting) => o.set_lighting(lighting),
            Err(e) => bad.push(e),
        }
        let rows: [(&str, &str); 9] = [
            (Reflections::VAR, "reflections"),
            (AntiAliasing::VAR, "anti_aliasing"),
            (TextureFiltering::VAR, "texture_filtering"),
            (Glamour::VAR, "glamour"),
            (Clouds::VAR, "clouds"),
            (SunGlare::VAR, "sun_glare"),
            (LightmapFiltering::VAR, "lightmap_filtering"),
            (Sharpen::VAR, "sharpen"),
            (SoftParticles::VAR, "soft_particles"),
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
                Lighting::Dynamic => "dynamic",
                Lighting::RelightOn => "relight-on",
                Lighting::RelightOff => "relight-off",
            },
            "shadows" => self.shadows.name(),
            "reflections" => self.reflections.name(),
            "anti_aliasing" => self.anti_aliasing.name(),
            "texture_filtering" => self.texture_filtering.name(),
            "glamour" => self.glamour.name(),
            "clouds" => self.clouds.name(),
            "sun_glare" => self.sun_glare.name(),
            "lightmap_filtering" => self.lightmap_filtering.name(),
            "lightmaps" => self.lightmaps.name(),
            "sharpen" => self.sharpen.name(),
            "soft_particles" => self.soft_particles.name(),
            _ => return None,
        })
    }

    /// Each row and the name it holds, in [`FIELDS`] order.
    pub fn names(&self) -> [(&'static str, &'static str); 12] {
        FIELDS.map(|f| (f, self.name_of(f).expect("a field of FIELDS")))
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

    #[test]
    fn the_mirrors_draw_the_players_body_at_planar_and_full_only() {
        assert!(!mirrors_draw_own_body(Reflections::Retail));
        assert!(mirrors_draw_own_body(Reflections::Planar));
        assert!(mirrors_draw_own_body(Reflections::Full));
    }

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
            ("H2_LIGHTING", " Dynamic "),
            ("H2_REFLECTIONS", "planar"),
            ("H2_AA", "edge"),
            ("H2_ANISO", "8x"),
            ("H2_GLAMOUR", "On"),
            ("H2_CLOUDS", "on"),
            ("H2_SUN_GLARE", "on"),
            ("H2_LIGHTMAP", "bicubic"),
            ("H2_SHARPEN", "on"),
            ("H2_SOFT_PARTICLES", "on"),
        ];
        let o = RenderOptions::from_vars(&vars(&all)).unwrap();
        assert_eq!(
            o,
            RenderOptions {
                lighting: Lighting::Dynamic,
                shadows: Shadows::Ultra,
                reflections: Reflections::Planar,
                anti_aliasing: AntiAliasing::Edge,
                texture_filtering: TextureFiltering::X8,
                glamour: Glamour::On,
                clouds: Clouds::On,
                sun_glare: SunGlare::On,
                lightmap_filtering: LightmapFiltering::Bicubic,
                lightmaps: Lightmaps::Retail,
                sharpen: Sharpen::On,
                soft_particles: SoftParticles::On,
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
            ("H2_REFLECTIONS", "typo"),
            ("H2_LIGHTING", "bright"),
            ("H2_AA", "edge"),
        ]));
        assert_eq!(o, RenderOptions { anti_aliasing: AntiAliasing::Edge, ..RenderOptions::default() });
        assert_eq!(bad.len(), 2, "{bad:?}");
        assert!(bad.iter().any(|b| b.contains("H2_REFLECTIONS")) && bad.iter().any(|b| b.contains("H2_LIGHTING")), "{bad:?}");
    }

    #[test]
    fn the_relight_review_values_stay_launch_values() {
        let o = RenderOptions::from_vars(&vars(&[("H2_LIGHTING", "relight-off")])).unwrap();
        assert_eq!(o.lighting, Lighting::RelightOff);
        assert_eq!(o.name_of("lighting"), Some("relight-off"));
        assert_eq!(o, RenderOptions { lighting: Lighting::RelightOff, ..Default::default() }, "the knobs stay Retail");
    }

    /// Each Lighting value sets the knobs of its row in the table
    /// (graphics-options.md, "Lighting"); a knob named after it overrides
    /// it, and `evolved` and `vibey`, removed names, read as Dynamic.
    #[test]
    fn the_lighting_row_sets_its_knobs() {
        let knobs = |o: &RenderOptions| (o.lighting, o.shadows, o.lightmaps);
        let mut o = RenderOptions::ENHANCED;
        o.apply("lighting", "retail").unwrap();
        assert_eq!(knobs(&o), (Lighting::Retail, Shadows::Retail, Lightmaps::Retail));
        o.apply("lighting", "dynamic").unwrap();
        assert_eq!(knobs(&o), (Lighting::Dynamic, Shadows::Ultra, Lightmaps::Retail));
        for old in ["evolved", "vibey"] {
            o.apply("lighting", old).unwrap();
            assert_eq!(o.name_of("lighting"), Some("dynamic"), "{old} reads as Dynamic");
        }
        o.apply("lightmaps", "rebaked").unwrap();
        assert_eq!(knobs(&o), (Lighting::Dynamic, Shadows::Ultra, Lightmaps::Rebaked));
        // The `*.source` params force a knob over the row; 0 and a value
        // out of range follow it again. The one test that sets them.
        let mut dynamic_row = RenderOptions::default();
        dynamic_row.set_lighting(Lighting::Dynamic);
        assert_eq!(dynamic_row.with_forced_knobs(), dynamic_row, "nothing forced");
        set_shadows_source(3.0);
        set_lightmap_source(2.0);
        let forced = dynamic_row.with_forced_knobs();
        assert_eq!(knobs(&forced), (Lighting::Dynamic, Shadows::Ultra, Lightmaps::Rebaked));
        set_shadows_source(9.0);
        set_lightmap_source(0.0);
        set_lightmap_source(f32::NAN);
        assert_eq!(dynamic_row.with_forced_knobs(), dynamic_row, "following the row again");
        assert_eq!(FIELDS[0], "lighting", "the row first, so a knob after it overrides it");
        let mut both: Vec<&str> = ROW_FIELDS.iter().chain(&LIGHTING_KNOBS).copied().collect();
        both.sort_unstable();
        let mut all = FIELDS.to_vec();
        all.sort_unstable();
        assert_eq!(both, all);
    }

    #[test]
    fn apply_and_name_of_round_trip_every_value() {
        for field in FIELDS {
            let mut o = RenderOptions::default();
            assert!(o.apply(field, "bogus").is_err(), "{field}");
            let names = match field {
                "lighting" => vec!["retail", "dynamic"],
                "shadows" => Shadows::ALL.iter().map(|v| v.name()).collect(),
                "reflections" => Reflections::ALL.iter().map(|v| v.name()).collect(),
                "anti_aliasing" => AntiAliasing::ALL.iter().map(|v| v.name()).collect(),
                "texture_filtering" => TextureFiltering::ALL.iter().map(|v| v.name()).collect(),
                "glamour" => Glamour::ALL.iter().map(|v| v.name()).collect(),
                "clouds" => Clouds::ALL.iter().map(|v| v.name()).collect(),
                "sun_glare" => SunGlare::ALL.iter().map(|v| v.name()).collect(),
                "lightmap_filtering" => LightmapFiltering::ALL.iter().map(|v| v.name()).collect(),
                "lightmaps" => Lightmaps::ALL.iter().map(|v| v.name()).collect(),
                "soft_particles" => SoftParticles::ALL.iter().map(|v| v.name()).collect(),
                _ => Sharpen::ALL.iter().map(|v| v.name()).collect(),
            };
            for name in names {
                o.apply(field, name).unwrap();
                assert_eq!(o.name_of(field), Some(name), "{field}");
            }
        }
        assert!(RenderOptions::default().apply("bloom", "on").unwrap_err().contains("no render option"));
        assert_eq!(RenderOptions::default().names()[1], ("shadows", "retail"));
        assert_eq!(RenderOptions::ENHANCED.names()[0], ("lighting", "dynamic"));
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

    /// The Lightmaps knob: Retail in the launch options and in Enhanced
    /// (Lighting Dynamic reads no lightmap), and the one the walk sets is the
    /// one the world's groups read.
    #[test]
    fn lightmaps_are_retail_at_launch_and_in_enhanced() {
        assert_eq!(RenderOptions::default().lightmaps, Lightmaps::Retail);
        assert_eq!(RenderOptions::ENHANCED.lightmaps, Lightmaps::Retail);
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
    fn clouds_have_depth_in_every_preset_and_retail_lighting_draws_none() {
        assert_eq!(RenderOptions::default().clouds, Clouds::On);
        assert_eq!(RenderOptions::ENHANCED.clouds, Clouds::On);
        assert!(!crate::clouds::drawn_with(&RenderOptions::default()), "Lighting Retail keeps the painted clouds");
        assert!(crate::clouds::drawn_with(&RenderOptions::ENHANCED));
        let mut o = RenderOptions::default();
        o.apply("clouds", "off").unwrap();
        assert_eq!(o.name_of("clouds"), Some("off"));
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
    fn every_option_has_its_stage() {
        let o = RenderOptions { reflections: Reflections::Full, ..Default::default() };
        assert_eq!(o.unbuilt(), None, "Full has its stage (frame_graph::reflections)");
        let o = RenderOptions { anti_aliasing: AntiAliasing::Edge, ..Default::default() };
        assert_eq!(o.unbuilt(), None, "Edge has its stage");
        let o = RenderOptions { shadows: Shadows::Ultra, ..Default::default() };
        assert_eq!(o.unbuilt(), None, "Ultra has its stage");
        let o = RenderOptions { lighting: Lighting::Dynamic, shadows: Shadows::High, ..Default::default() };
        assert_eq!(o.unbuilt(), None, "Dynamic and High are drawn");
    }
}
