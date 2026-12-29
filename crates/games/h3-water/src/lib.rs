//! Halo 3's water on a level that is not Halo 3's
//! (docs/engine/native-render/water.md, "Halo 3's water elsewhere").
//!
//! ```text
//!  looks::ALL ─ the settings, a row a water ─┐
//!  the player's imported Halo 3 ─> Pictures ─┼─> Settings::placed ─> a look, its maps,
//!  stand_in ─ maps made in code ─────────────┘                       what a vertex carries
//!  ripple::RIPPLES ─ the three ripples ──────────> ripple::packed
//! ```
//!
//! The numbers and the maps' names are Halo 3's and are here. The maps are
//! not: they come from the player's own Halo 3, and what is missing is made in
//! code and said ([`Pictures::why`]). Halo 3's own levels do not come here:
//! `h3-convert` reads their tags.

use level_packs::texture_pack::Texture;
use level_packs::water_authored::UV_PER_UNIT;
use level_packs::water_pack::{self, Layout, Look, MapRef, Options, map, param};

pub mod looks;
mod pictures;
pub mod ripple;
pub mod stand_in;
#[cfg(test)]
mod tests;

pub use pictures::Pictures;

/// The option each of the water shader's categories picks, by the names of
/// Halo 3's own render method definition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picks {
    pub waveshape: &'static str,
    pub watercolor: &'static str,
    pub reflection: &'static str,
    pub refraction: &'static str,
    pub bankalpha: &'static str,
    pub appearance: &'static str,
    pub global_shape: &'static str,
    pub foam: &'static str,
}

/// The waves. Under `waveshape` `bump` the two arrays are two flat normal
/// maps, and [`Self::slope_range`] is the first one's scroll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Waves {
    pub slope_range: [f32; 2],
    /// Scale and offset of the first array's coordinates.
    pub displacement: [f32; 4],
    pub displacement_scroll: [f32; 2],
    /// Scale and offset of the second array's coordinates.
    pub slope: [f32; 4],
    pub slope_scroll: [f32; 2],
    pub detail_slope_scale: [f32; 3],
    pub detail_slope_steepness: f32,
    pub displacement_range: [f32; 3],
    pub height: f32,
    pub height_aux: f32,
    /// Forward, backward and to the side.
    pub choppiness: [f32; 3],
    pub visual_damping_distance: f32,
    pub minimal_disturbance: f32,
    /// Seconds through the arrays, for the main wave and the second.
    pub period: f32,
    pub period_aux: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Foam {
    pub texture: [f32; 4],
    pub scroll: [f32; 2],
    pub detail: [f32; 4],
    pub detail_scroll: [f32; 2],
    pub height: f32,
    pub pow: f32,
}

/// Every number of a water. A scroll is a second's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Values {
    pub waves: Waves,
    pub global_shape_influence_depth: f32,
    pub water_color_pure: [f32; 3],
    pub watercolor_coefficient: f32,
    pub reflection_coefficient: f32,
    pub sunspot_cut: f32,
    pub shadow_intensity_mark: f32,
    pub refraction_texcoord_shift: f32,
    pub murkiness: f32,
    pub refraction_extinct_distance: f32,
    pub refraction_depth_dominant_ratio: f32,
    pub bankalpha_influence_depth: f32,
    pub fresnel_coefficient: f32,
    pub water_diffuse: [f32; 3],
    pub foam: Foam,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrap {
    Wrap,
    Clamp,
}

/// The bitmaps a water names.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Maps {
    pub displacement: &'static str,
    pub slope: &'static str,
    pub shape: (&'static str, Wrap),
    pub watercolor: (&'static str, Wrap),
    pub environment: &'static str,
    pub foam: &'static str,
    pub foam_detail: &'static str,
}

/// A water of Halo 3's, as its `rmw ` tag has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// The level's name as Halo 3 shows it.
    pub name: &'static str,
    /// The level's map file, which its maps are imported with.
    pub level: &'static str,
    /// The tag.
    pub method: &'static str,
    pub picks: Picks,
    pub values: Values,
    pub maps: Maps,
    /// The wave amplitude (water value 0) every vertex of its level carries.
    pub amplitude: f32,
    /// The mean of its colour map, linear, for a level the map is not painted
    /// for. `None` where only the map's alpha is read.
    pub painted_colour: Option<[f32; 3]>,
}

/// A water as a surface of another level takes it.
pub struct Placed {
    /// Its maps are keyed `first_key + slot` (`water_pack::map`).
    pub look: Look,
    pub textures: Vec<Texture>,
    /// The nine water values of every vertex.
    pub water: [f32; 9],
}

/// The depth below the surface a placed vertex carries: past every
/// [`Values::global_shape_influence_depth`], so its waves are whole.
pub const DEPTH: f32 = 4.0;

impl Picks {
    /// Each category's name and pick.
    pub fn rows(&self) -> [(&'static str, &'static str); 8] {
        [
            ("waveshape", self.waveshape),
            ("watercolor", self.watercolor),
            ("reflection", self.reflection),
            ("refraction", self.refraction),
            ("bankalpha", self.bankalpha),
            ("appearance", self.appearance),
            ("global_shape", self.global_shape),
            ("foam", self.foam),
        ]
    }

    /// As the water pack holds them (`h3_convert::water::build`'s).
    pub fn options(&self) -> Options {
        let at = |names: &[&str], pick: &str| names.iter().position(|n| *n == pick).unwrap_or(0) as u8;
        Options {
            global_shape: at(&["none", "paint", "depth"], self.global_shape),
            foam: at(&["none", "auto", "paint", "both"], self.foam),
            reflection: at(&["none", "static"], self.reflection),
            refraction: at(&["none", "dynamic"], self.refraction),
            bank_alpha: at(&["none", "depth", "paint"], self.bankalpha),
            watercolor: at(&["pure", "texture"], self.watercolor),
            no_dynamic_lights: false,
            cube_reflection: false,
        }
    }
}

impl Values {
    /// As the water pack holds them.
    pub fn params(&self) -> [f32; param::COUNT] {
        let mut out = [0.0; param::COUNT];
        let (waves, foam) = (&self.waves, &self.foam);
        let rows: [(usize, &[f32]); 34] = [
            (param::SLOPE_RANGE, &waves.slope_range),
            (param::DISPLACEMENT_XFORM, &waves.displacement),
            (param::DISPLACEMENT_SCROLL, &waves.displacement_scroll),
            (param::SLOPE_XFORM, &waves.slope),
            (param::SLOPE_SCROLL, &waves.slope_scroll),
            (param::DETAIL_SLOPE_SCALE, &waves.detail_slope_scale),
            (param::DETAIL_SLOPE_STEEPNESS, &[waves.detail_slope_steepness]),
            (param::DISPLACEMENT_RANGE, &waves.displacement_range),
            (param::WAVE_HEIGHT, &[waves.height]),
            (param::WAVE_HEIGHT_AUX, &[waves.height_aux]),
            (param::CHOPPINESS, &waves.choppiness),
            (param::WAVE_VISUAL_DAMPING_DISTANCE, &[waves.visual_damping_distance]),
            (param::MINIMAL_WAVE_DISTURBANCE, &[waves.minimal_disturbance]),
            (param::TIME_WARP_PERIOD, &[waves.period]),
            (param::TIME_WARP_AUX_PERIOD, &[waves.period_aux]),
            (param::GLOBALSHAPE_INFLUENCE_DEPTH, &[self.global_shape_influence_depth]),
            (param::WATER_COLOR_PURE, &self.water_color_pure),
            (param::WATERCOLOR_COEFFICIENT, &[self.watercolor_coefficient]),
            (param::REFLECTION_COEFFICIENT, &[self.reflection_coefficient]),
            (param::SUNSPOT_CUT, &[self.sunspot_cut]),
            (param::SHADOW_INTENSITY_MARK, &[self.shadow_intensity_mark]),
            (param::REFRACTION_TEXCOORD_SHIFT, &[self.refraction_texcoord_shift]),
            (param::WATER_MURKINESS, &[self.murkiness]),
            (param::REFRACTION_EXTINCT_DISTANCE, &[self.refraction_extinct_distance]),
            (param::REFRACTION_DEPTH_DOMINANT_RATIO, &[self.refraction_depth_dominant_ratio]),
            (param::BANKALPHA_INFLUENCE_DEPTH, &[self.bankalpha_influence_depth]),
            (param::FRESNEL_COEFFICIENT, &[self.fresnel_coefficient]),
            (param::WATER_DIFFUSE, &self.water_diffuse),
            (param::FOAM_XFORM, &foam.texture),
            (param::FOAM_SCROLL, &foam.scroll),
            (param::FOAM_DETAIL_XFORM, &foam.detail),
            (param::FOAM_DETAIL_SCROLL, &foam.detail_scroll),
            (param::FOAM_HEIGHT, &[foam.height]),
            (param::FOAM_POW, &[foam.pow]),
        ];
        for (at, values) in rows {
            out[at..at + values.len()].copy_from_slice(values);
        }
        out
    }
}

/// One map a water names.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Named {
    pub slot: usize,
    pub path: &'static str,
    pub layout: Layout,
    pub clamp: bool,
}

impl Named {
    fn bound(&self, key: u64) -> MapRef {
        let layers = match self.layout {
            Layout::Array => 0,
            Layout::Cube => 6,
            _ => 1,
        };
        MapRef { key, layout: self.layout, layers, clamp: self.clamp }
    }
}

impl Settings {
    /// The maps its picks read, as the converter binds them.
    pub(crate) fn named(&self) -> Vec<Named> {
        let (picks, maps) = (&self.picks, &self.maps);
        let waves = if picks.waveshape == "bump" { Layout::Flat } else { Layout::Array };
        let flat = |slot, (path, wrap): (&'static str, Wrap)| Named { slot, path, layout: Layout::Flat, clamp: wrap == Wrap::Clamp };
        let mut out = vec![
            Named { slot: map::DISPLACEMENT, path: maps.displacement, layout: waves, clamp: false },
            Named { slot: map::SLOPE, path: maps.slope, layout: waves, clamp: false },
        ];
        if picks.global_shape == "paint" || matches!(picks.foam, "paint" | "both") {
            out.push(flat(map::SHAPE, maps.shape));
        }
        if picks.watercolor == "texture" || picks.bankalpha == "paint" {
            out.push(flat(map::WATERCOLOR, maps.watercolor));
        }
        out.push(Named { slot: map::ENVIRONMENT, path: maps.environment, layout: Layout::Cube, clamp: true });
        if picks.foam != "none" {
            out.push(flat(map::FOAM, (maps.foam, Wrap::Wrap)));
            out.push(flat(map::FOAM_DETAIL, (maps.foam_detail, Wrap::Wrap)));
        }
        out
    }

    /// The look its own level draws it with: what `h3-convert` makes of the
    /// tag, its maps keyed by their paths.
    pub fn look(&self) -> Look {
        let mut maps = [MapRef::default(); water_pack::MAPS];
        for named in self.named() {
            maps[named.slot] = named.bound(h3_tags::shader::map_key(named.path));
        }
        Look { name: self.method.to_owned(), options: self.picks.options(), params: self.values.params(), maps }
    }

    /// It on a level of another game.
    ///
    /// Its own level lays a tile of its coordinates over about
    /// [`Self::amplitude`] world units, and a placed surface lays
    /// [`UV_PER_UNIT`] tiles over one. Each transform and the amplitude are
    /// scaled by what lies between: the waves keep their size in the world,
    /// and their height, which is the amplitude over the transform's scale.
    ///
    /// The shape and colour maps are painted for one shoreline, so they are
    /// never taken: a texel of open water is there, until the level's own
    /// shore is measured.
    pub fn placed(&self, first_key: u64, pictures: &mut Pictures) -> Placed {
        let mut look = self.look();
        let fit = 1.0 / (self.amplitude * UV_PER_UNIT);
        for at in [param::DISPLACEMENT_XFORM, param::SLOPE_XFORM, param::FOAM_XFORM, param::FOAM_DETAIL_XFORM] {
            look.params[at] *= fit;
            look.params[at + 1] *= fit;
        }
        let mut textures = Vec::new();
        for named in self.named() {
            let key = first_key + named.slot as u64;
            look.maps[named.slot] = named.bound(key);
            textures.push(match named.slot {
                map::SHAPE => stand_in::open_shape().texture(key),
                map::WATERCOLOR => stand_in::open_colour(self.painted_colour).texture(key),
                _ => pictures.take(key, &named),
            });
        }
        Placed { look, textures, water: [self.amplitude * fit, DEPTH, 0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.0] }
    }

    /// From trough to crest of its waves on its own level, world units.
    pub fn height(&self) -> f32 {
        let waves = &self.values.waves;
        let scale = (waves.displacement[0] * waves.displacement[1]).abs().sqrt();
        self.amplitude / scale * waves.displacement_range[2] * (waves.height + waves.height_aux)
    }
}
