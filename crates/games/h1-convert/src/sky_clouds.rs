//! A Halo 1 level's cloud layer as Halo 2's volumetric clouds
//! (docs/games/h1/assets/sky.md, "Clouds"; the layer:
//! docs/engine/native-render/post/clouds.md).
//!
//! Halo 1 paints its clouds on the sky model: a `schi` shader of two maps,
//! a cloud mask drawn once over the dome then a cloud picture tiled over
//! it ([`Recipe::Clouds`]), the tile scrolled by a slide animation
//! ([`crate::sky_shaders::slide`]). The import reads that shader of the
//! level's first sky (the sky every converted cluster draws) and writes a
//! `sky-clouds` document beside the level's entry
//! ([`h1_store::CLOUDS_FILE`]); the game draws it when the Graphics row
//! Clouds is On. A sky with no such shader gives no document, and the level
//! draws no volumetric clouds.
//!
//! | Field | From | Rule |
//! |---|---|---|
//! | `coverage` | the level's look | [`VIBE_COVERAGE`], judged once per level by its look (**Design**, the owner's call); a level not in it takes the mask's mean alpha inside its inscribed circle (the mask is a top-down picture of the dome, horizon at the circle) |
//! | `ambient` | the tile's colour | alpha-weighted mean RGB times [`AMBIENT_SHARE`] |
//! | `wind` | the tile's slide | [`wind`]: the dome's arc a second, at the layer's height above the ground |
//! | `stretch` | the tile's u and v scale | the larger over the smaller |
//! | `sun_*` | the sky's first light | yaw and pitch as azimuth and elevation; colour over its largest channel |
//! | `altitude`, `thickness` | the structure BSPs' bounds | [`CLEARANCE`] over the level's top; three quarters of the clearance deep |
//! | lengths, `density` | Halo 2's multiplayer item | scaled by `altitude / 600`, so the layer looks the same from under it |
//!
//! Everything not in the table keeps `SkyClouds::default`.
use frame_types::sky_clouds::SkyClouds;
use h1_assets::bitmaps::BitmapExt;
use h1_map::H1Map;

use crate::shad::Slide;
use crate::sky_shaders::{H1SkyShader, Recipe, read_h1, recipe};
use crate::{Error, Result};

/// The least height of the layer's base over the level's highest point,
/// world units (**Design**); a level wider than this lifts it to its
/// reach ([`h1_assets::sky::convert::level_reach`]).
pub const CLEARANCE: f32 = 250.0;
/// The share of the tile's colour that lights a cloud's top (**Design**:
/// Halo 2's multiplayer item's ambient is about 0.6 of white).
pub const AMBIENT_SHARE: f32 = 0.75;
/// The altitude Halo 2's multiplayer item (`content/sky/multiplayer.clouds.yaml`)
/// is tuned at: lengths scale from it.
pub const REFERENCE_ALTITUDE: f32 = 600.0;

/// One cloud layer of a Halo 1 sky.
#[derive(Debug, Clone, PartialEq)]
pub struct CloudLayer {
    /// The `schi` shader's path.
    pub shader: String,
    /// The mask's and the tile's bitmap paths.
    pub mask: String,
    pub tile: String,
    /// The tile's u and v scale.
    pub tile_scale: [f32; 2],
    /// The tile's u and v slide.
    pub scroll: [Option<Slide>; 2],
    /// Mean alpha inside the mask's inscribed circle, 0 to 1.
    pub coverage: f32,
    /// The tile's alpha-weighted mean colour, 0 to 1.
    pub colour: [f32; 3],
}

/// The sky light the clouds take their sun from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sun {
    /// Yaw and pitch, radians (`sky ` light `+0x68`, `+0x6c`).
    pub direction: [f32; 2],
    pub colour: [f32; 3],
}

/// What [`clouds`] reads off a level.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inputs {
    /// The first sky's cloud layers, in material order.
    pub layers: Vec<CloudLayer>,
    /// The box around every structure BSP: min x, max x, min y, max y,
    /// min z, max z.
    pub bounds: Option<[f32; 6]>,
    /// The first sky's first light.
    pub sun: Option<Sun>,
}

/// Mean alpha of the texels whose centres lie inside the circle inscribed
/// in a `width` by `height` RGBA8 image.
pub fn disc_coverage(width: u32, height: u32, rgba: &[u8]) -> f32 {
    let (w, h) = (width as f32, height as f32);
    let (mut sum, mut n) = (0f64, 0u64);
    for y in 0..height {
        for x in 0..width {
            let u = (x as f32 + 0.5) / w - 0.5;
            let v = (y as f32 + 0.5) / h - 0.5;
            if u * u + v * v > 0.25 {
                continue;
            }
            let i = ((y * width + x) * 4 + 3) as usize;
            if let Some(&a) = rgba.get(i) {
                sum += f64::from(a);
                n += 1;
            }
        }
    }
    if n == 0 { 0.0 } else { (sum / n as f64 / 255.0) as f32 }
}

/// The alpha-weighted mean colour of RGBA8 texels, 0 to 1; white when no
/// texel has alpha.
pub fn mean_colour(rgba: &[u8]) -> [f32; 3] {
    let mut sum = [0f64; 3];
    let mut weight = 0f64;
    for t in rgba.chunks_exact(4) {
        let a = f64::from(t[3]);
        for c in 0..3 {
            sum[c] += f64::from(t[c]) * a;
        }
        weight += a;
    }
    if weight == 0.0 {
        return [1.0; 3];
    }
    sum.map(|s| (s / weight / 255.0) as f32)
}

/// The layer's wind, world units a second, from the tile's slide: the
/// slide moves the tile `to - from` of its own width every `period`
/// seconds, the tile spans `1 / scale` of the mask, and the mask spans the
/// dome from horizon to horizon, half a turn of arc. That arc a second at
/// `height` over the ground is the speed. Map u is world x and v world y
/// (**Design**: the sky model's own axes are not traced); a rising offset
/// moves the picture towards minus u.
pub fn wind(scroll: [Option<Slide>; 2], scale: [f32; 2], height: f32) -> [f32; 2] {
    std::array::from_fn(|k| match scroll[k] {
        Some(s) if s.period > 0.0 && scale[k] != 0.0 => {
            let tiles_a_second = (s.to - s.from) / s.period / scale[k].abs();
            -tiles_a_second * std::f32::consts::PI * height
        }
        _ => 0.0,
    })
}

/// The `sky-clouds` document for a level, or `None` when its sky has no
/// cloud layer (module docs). Of several layers the one covering most of
/// the sky gives the shape and the wind.
pub fn clouds(inputs: &Inputs) -> Option<SkyClouds> {
    let layer = inputs
        .layers
        .iter()
        .max_by(|a, b| a.coverage.total_cmp(&b.coverage))?;
    let d = SkyClouds::default();
    let (ground, top, reach) = match inputs.bounds {
        Some(b) if b.iter().all(|x| x.is_finite()) && b[0] <= b[1] && b[2] <= b[3] && b[4] <= b[5] => {
            let size = [b[1] - b[0], b[3] - b[2], b[5] - b[4]];
            (b[4], b[5], size.iter().map(|s| s * s).sum::<f32>().sqrt())
        }
        _ => (0.0, 0.0, 0.0),
    };
    let clearance = CLEARANCE.max(reach);
    let altitude = top + clearance;
    let k = (altitude - ground).max(1.0) / REFERENCE_ALTITUDE;
    let [su, sv] = layer.tile_scale.map(f32::abs);
    let stretch = if su > 0.0 && sv > 0.0 { (su.max(sv) / su.min(sv)).clamp(1.0, 16.0) } else { 1.0 };
    let mut out = SkyClouds {
        coverage: layer.coverage.clamp(0.05, 0.95),
        altitude,
        thickness: 0.75 * clearance,
        density: d.density / k,
        wind: wind(layer.scroll, layer.tile_scale, altitude - ground),
        stretch,
        shape_size: d.shape_size * k,
        detail_size: d.detail_size * k,
        weather_size: d.weather_size * k,
        max_distance: d.max_distance * k,
        ambient: layer.colour.map(|c| (c * AMBIENT_SHARE).clamp(0.0, 1.0)),
        ..d
    };
    if let Some(sun) = inputs.sun {
        out.sun_azimuth_deg = sun.direction[0].to_degrees().rem_euclid(360.0);
        out.sun_elevation_deg = sun.direction[1].to_degrees().clamp(0.0, 90.0);
        let max = sun.colour.iter().copied().fold(0.0f32, f32::max);
        if max > 0.0 {
            out.sun_tint = sun.colour.map(|c| (c / max).clamp(0.0, 1.0));
        }
    }
    out.check().ok()?;
    Some(out)
}

/// The document's text: a header naming where each value came from, then
/// the fields.
pub fn to_yaml(c: &SkyClouds, inputs: &Inputs) -> String {
    let mut text = String::from(
        "# A Halo 1 level's cloud layer, converted at import from its sky\n\
         # (docs/games/h1/assets/sky.md, \"Clouds\"). Rewritten by every import.\n",
    );
    for l in &inputs.layers {
        text.push_str(&format!(
            "# layer: {} (mask {}, tile {} at {}x{}), coverage {:.3}\n",
            l.shader, l.mask, l.tile, l.tile_scale[0], l.tile_scale[1], l.coverage
        ));
    }
    text.push_str(&serde_yaml_ng::to_string(c).expect("a sky-clouds document serializes"));
    text
}

/// The cloud layers of a sky shader: one when it is a cloud recipe whose
/// mask and tile decode.
fn layer(h1: &H1Map, s: &H1SkyShader) -> Result<Option<CloudLayer>> {
    let Some(Recipe::Clouds { mask, tile }) = recipe(s) else {
        return Ok(None);
    };
    let decode = |k: usize| -> Result<(String, h1_assets::bitmaps::Rgba8Image)> {
        let tag = h1.tag(s.maps[k].bitmap)?;
        let b = h1_map::bitmap::Bitmap::read(h1, tag)
            .map_err(|e| Error::Sky(format!("{}: {}: {e}", s.name, tag.name)))?;
        let img = b
            .decode(h1, 0, 0)
            .map_err(|e| Error::Sky(format!("{}: {}: {e}", s.name, tag.name)))?;
        Ok((tag.name.clone(), img))
    };
    let (mask_name, m) = decode(mask)?;
    let (tile_name, t) = decode(tile)?;
    Ok(Some(CloudLayer {
        shader: s.name.clone(),
        mask: mask_name,
        tile: tile_name,
        tile_scale: s.maps[tile].scale,
        scroll: s.maps[tile].scroll,
        coverage: disc_coverage(m.width, m.height, &m.rgba),
        colour: mean_colour(&t.rgba),
    }))
}

/// Reads the inputs off the level `h1`: the first scenario sky's cloud
/// layers and first light, and the structure BSPs' bounds.
pub fn read(h1: &H1Map) -> Result<Inputs> {
    let mut out = Inputs::default();
    let Some(first) = h1.multiplayer()?.skies.into_iter().find(|r| !r.id.is_none()) else {
        return Ok(out);
    };
    let tag = h1.tag(first.id)?;
    let sky = h1_assets::sky::convert::sky_from_map(h1, tag)
        .map_err(|e| Error::Sky(format!("{}: {e}", tag.name)))?;
    out.sun = sky.sky.lights.first().map(|l| Sun { direction: l.direction, colour: l.color });
    let mut seen = std::collections::HashSet::new();
    for &id in &sky.shaders {
        if !seen.insert(id) {
            continue;
        }
        if let Some(s) = read_h1(h1, id)
            && let Some(l) = layer(h1, &s)?
        {
            out.layers.push(l);
        }
    }
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for r in h1.structure_bsps()? {
        let b = h1.structure_bsp(&r)?.world_bounds();
        for a in 0..3 {
            if b[2 * a].is_finite() && b[2 * a + 1].is_finite() && b[2 * a] <= b[2 * a + 1] {
                lo[a] = lo[a].min(b[2 * a]);
                hi[a] = hi[a].max(b[2 * a + 1]);
            }
        }
    }
    if (0..3).all(|a| lo[a] <= hi[a]) {
        out.bounds = Some([lo[0], hi[0], lo[1], hi[1], lo[2], hi[2]]);
    }
    Ok(out)
}

/// The level's `sky-clouds` document, or `None` when its sky has no cloud
/// layer.
/// Each Halo 1 level's cloud coverage, judged once by the level's look
/// (**Design**: the owner's call, 2026-12-06; Blood Gulch is a clear
/// desert day at 5%). `None`: an interior, space or underground level
/// draws no volumetric clouds even when its sky paints some. A level not
/// listed takes the mask's coverage ([`disc_coverage`]).
pub const VIBE_COVERAGE: &[(&str, Option<f32>)] = &[
    // Multiplayer, Xbox disc.
    ("beavercreek", Some(0.10)),
    ("bloodgulch", Some(0.05)),
    ("boardingaction", None),
    ("carousel", None),
    ("chillout", None),
    ("damnation", Some(0.35)),
    ("hangemhigh", None),
    ("longest", None),
    ("prisoner", Some(0.55)),
    ("putput", None),
    ("ratrace", None),
    ("sidewinder", Some(0.60)),
    ("wizard", Some(0.15)),
    // Multiplayer, Halo PC.
    ("dangercanyon", Some(0.10)),
    ("deathisland", Some(0.30)),
    ("gephyrophobia", Some(0.25)),
    ("icefields", Some(0.70)),
    ("infinity", Some(0.20)),
    ("timberland", Some(0.20)),
    // Campaign.
    ("a10", None),
    ("a30", Some(0.20)),
    ("a50", Some(0.30)),
    ("b30", Some(0.15)),
    ("b40", Some(0.55)),
    ("c10", Some(0.85)),
    ("c20", None),
    ("c40", Some(0.60)),
    ("d20", None),
    ("d40", None),
];

/// [`VIBE_COVERAGE`]'s row for `stem`: `Some(None)` draws no clouds,
/// `None` keeps the mask's coverage.
pub fn vibe_coverage(stem: &str) -> Option<Option<f32>> {
    VIBE_COVERAGE
        .iter()
        .find(|(s, _)| s.eq_ignore_ascii_case(stem))
        .map(|(_, c)| *c)
}

/// The `sky-clouds` document for the level `stem` of `h1`, or `None` when
/// its sky has no cloud layer or its look has none ([`VIBE_COVERAGE`]).
pub fn document(h1: &H1Map, stem: &str) -> Result<Option<String>> {
    let inputs = read(h1)?;
    Ok(judged(clouds(&inputs), stem).map(|c| to_yaml(&c, &inputs)))
}

/// `c` with the level's judged coverage ([`VIBE_COVERAGE`]).
pub fn judged(c: Option<SkyClouds>, stem: &str) -> Option<SkyClouds> {
    match vibe_coverage(stem) {
        Some(None) => None,
        Some(Some(coverage)) => c.map(|c| SkyClouds { coverage, ..c }),
        None => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slide(period: f32, from: f32, to: f32) -> Option<Slide> {
        Some(Slide { period, from, to })
    }

    /// Blood Gulch's `clouds puffy light` as the disc has it (V): the tile
    /// at 6x6 sliding one tile along u every 30 s, the mask about 27% cloud
    /// inside its circle, the light at yaw 10 and pitch 40 degrees, the
    /// BSP's bounds.
    fn bloodgulch() -> Inputs {
        Inputs {
            layers: vec![CloudLayer {
                shader: "sky\\clear afternoon\\shaders\\clouds puffy light".into(),
                mask: "sky\\clear afternoon\\bitmaps\\cloud mask".into(),
                tile: "sky\\clear afternoon\\bitmaps\\clouds puffy light".into(),
                tile_scale: [6.0, 6.0],
                scroll: [slide(30.0, 0.0, 1.0), None],
                coverage: 0.27,
                colour: [0.774, 0.791, 0.823],
            }],
            bounds: Some([5.91, 131.9, -190.22, -45.06, -0.35, 26.23]),
            sun: Some(Sun {
                direction: [10f32.to_radians(), 40f32.to_radians()],
                colour: [0.906, 0.894, 0.796],
            }),
        }
    }

    #[test]
    fn a_sky_without_a_cloud_layer_gives_no_clouds() {
        assert_eq!(clouds(&Inputs { layers: Vec::new(), ..bloodgulch() }), None);
    }

    #[test]
    fn blood_gulchs_clouds_sit_over_the_canyon_and_drift_along_u() {
        let c = clouds(&bloodgulch()).expect("a cloud layer");
        assert_eq!(c.coverage, 0.27);
        assert_eq!(c.altitude, 26.23 + CLEARANCE);
        assert_eq!(c.thickness, 0.75 * CLEARANCE);
        // One tile of six every 30 s: half a turn / 180 a second, at the
        // base's height over the ground.
        let height = 26.23 + CLEARANCE + 0.35;
        let speed = std::f32::consts::PI / 180.0 * height;
        assert!((c.wind[0] + speed).abs() < 1e-3, "{:?}", c.wind);
        assert_eq!(c.wind[1], 0.0);
        assert_eq!(c.stretch, 1.0);
        assert!((c.sun_azimuth_deg - 10.0).abs() < 1e-4);
        assert!((c.sun_elevation_deg - 40.0).abs() < 1e-4);
        assert_eq!(c.sun_tint[0], 1.0);
        assert!((c.ambient[2] - 0.823 * AMBIENT_SHARE).abs() < 1e-6);
        // Lengths keep the reference item's look from under the layer.
        let k = height / REFERENCE_ALTITUDE;
        assert!((c.weather_size - 12000.0 * k).abs() < 1e-2);
        assert!((c.density - 0.1 / k).abs() < 1e-6);
        assert!(c.check().is_ok());
    }

    #[test]
    fn a_wide_level_lifts_the_layer_to_its_reach() {
        let mut i = bloodgulch();
        i.bounds = Some([0.0, 600.0, 0.0, 800.0, 0.0, 50.0]);
        let c = clouds(&i).unwrap();
        let reach = (600f32 * 600.0 + 800.0 * 800.0 + 50.0 * 50.0).sqrt();
        assert_eq!(c.altitude, 50.0 + reach);
    }

    #[test]
    fn the_layer_covering_most_of_the_sky_is_the_one_drawn() {
        let mut i = bloodgulch();
        let mut thin = i.layers[0].clone();
        thin.coverage = 0.1;
        thin.tile_scale = [2.0, 8.0];
        i.layers.insert(0, thin);
        let c = clouds(&i).unwrap();
        assert_eq!((c.coverage, c.stretch), (0.27, 1.0));
        i.layers[1].coverage = 0.01;
        let c = clouds(&i).unwrap();
        assert_eq!((c.coverage, c.stretch), (0.1, 4.0));
    }

    #[test]
    fn coverage_is_the_mean_alpha_inside_the_circle() {
        // 4x4: the four centre texels and the eight edge-middle ones are
        // inside the circle (radius 2 texels), the corners are not.
        let mut rgba = vec![0u8; 4 * 4 * 4];
        for (x, y) in [(0, 0), (3, 0), (0, 3), (3, 3)] {
            rgba[(y * 4 + x) * 4 + 3] = 255;
        }
        assert_eq!(disc_coverage(4, 4, &rgba), 0.0, "the corners are outside");
        for t in rgba.chunks_exact_mut(4) {
            t[3] = 255;
        }
        assert_eq!(disc_coverage(4, 4, &rgba), 1.0);
        rgba[(1 * 4 + 1) * 4 + 3] = 0;
        assert!((disc_coverage(4, 4, &rgba) - 11.0 / 12.0).abs() < 1e-6);
    }

    #[test]
    fn the_colour_is_weighted_by_alpha() {
        let rgba = [255, 0, 0, 255, 0, 0, 255, 0];
        assert_eq!(mean_colour(&rgba), [1.0, 0.0, 0.0]);
        assert_eq!(mean_colour(&[9, 9, 9, 0]), [1.0; 3], "no alpha: white");
    }

    #[test]
    fn a_still_tile_has_no_wind_and_a_reversed_slide_blows_the_other_way() {
        assert_eq!(wind([None, None], [6.0, 6.0], 300.0), [0.0, 0.0]);
        let ahead = wind([None, slide(10.0, 0.0, 2.0)], [1.0, 4.0], 100.0);
        let back = wind([None, slide(10.0, 2.0, 0.0)], [1.0, 4.0], 100.0);
        assert_eq!(ahead[0], 0.0);
        assert!((ahead[1] + 0.05 * std::f32::consts::PI * 100.0).abs() < 1e-4);
        assert_eq!(back[1], -ahead[1]);
    }

    #[test]
    fn the_document_reads_back_as_the_layer() {
        let i = bloodgulch();
        let c = clouds(&i).unwrap();
        let text = to_yaml(&c, &i);
        assert!(text.contains("clouds puffy light"));
        assert_eq!(SkyClouds::parse(&text).unwrap(), c);
    }

    /// Blood Gulch is judged a clear day at 5%; an interior draws none; a
    /// level not judged keeps the mask's coverage.
    #[test]
    fn a_levels_coverage_is_judged_by_its_look() {
        let c = SkyClouds { coverage: 0.27, ..SkyClouds::default() };
        assert_eq!(judged(Some(c.clone()), "bloodgulch").unwrap().coverage, 0.05);
        assert_eq!(judged(Some(c.clone()), "BloodGulch").unwrap().coverage, 0.05);
        assert_eq!(judged(Some(c.clone()), "chillout"), None);
        assert_eq!(judged(Some(c.clone()), "some_ce_map").unwrap().coverage, 0.27);
        assert_eq!(judged(None, "bloodgulch"), None, "no sky layer, no clouds");
        assert!(VIBE_COVERAGE.iter().all(|(_, c)| c.is_none_or(|c| (0.0..=1.0).contains(&c))));
    }
}
