//! The map data shared by the game's and standalone level's cluster lighting.
//! The application selects a conversion marker. A registered source decides
//! how that level's bounds, sky and lights become cluster records.

use std::io::{Read, Seek};

use crate::cluster_light::{
    self, AuthoredSky, ClusterFixed, ClusterGeom, ClusterInputs, LevelFacts, PlacedLight, SkyFollow,
};
use crate::world::{Owner, World};

/// Read the fixed cluster inputs and the daylight colours before upload.
/// `world` is the BSP's drawn world, whose geometry measures each cluster's
/// sky view ([`super::sky_view::measure`]).
#[allow(clippy::too_many_arguments)]
pub fn read<R: Read + Seek>(
    map: &mut map::Map<R>,
    world: &World,
    name: &str,
    bsp_tag: map::TagId,
    index: usize,
    marker: Option<u32>,
    sun: [f32; 3],
) -> Result<(&'static str, ClusterInputs), String> {
    let bsp = tags::structure::StructureRender::read(map, bsp_tag).map_err(|e| format!("the BSP's clusters do not read ({e})"))?;
    let seen = super::sky_view::measure(world, bsp.clusters.len());
    let geoms: Vec<ClusterGeom> = bsp
        .clusters
        .iter()
        .zip(seen)
        .map(|(c, sky_view)| ClusterGeom {
            bounds: c.bounds.iter().all(|v| v.is_finite()).then_some(c.bounds),
            sees_sky: c.sky_index >= 0,
            sky_view,
        })
        .collect();
    let sky = super::scenario_sky(map, index);
    let lights = placed_lights(map, index);
    let facts = LevelFacts {
        map: name,
        marker,
        clusters: &geoms,
        // The portal graph reads from guest memory only; the neutral build
        // takes touching bounds for portals.
        portals: &[],
        lights: &lights,
        sky: authored_sky(sky.as_ref(), sun),
    };
    Ok(cluster_light::inputs_for(&facts))
}

/// A standalone mesh or a level with unreadable cluster tags still needs
/// a record at each cluster index the shader reads.
pub fn open(world: &World, light: [f32; 3]) -> ClusterInputs {
    let count = world.draws.iter().filter_map(|d| match d.owner {
        Owner::Cluster(i) if i < cluster_light::OUTDOOR => Some(i as usize + 1),
        _ => None,
    }).max().unwrap_or(0);
    let sky = authored_sky(None, light);
    ClusterInputs {
        clusters: vec![ClusterFixed { openness: 1.0, ..Default::default() }; count],
        day: SkyFollow { light, hemisphere: sky.hemisphere, fog_tint: sky.fog_tint, exposure: 1.0 },
    }
}

/// How bright the authored open sky is: [`crate::sky_visibility::OPEN_SKY`]'s
/// luminance, which the day's scale ([`crate::sky_visibility::day_scale`])
/// is relative to.
fn open_luma() -> f32 {
    let s = crate::sky_visibility::OPEN_SKY;
    0.2126 * s[0] + 0.7152 * s[1] + 0.0722 * s[2]
}

/// `colour`'s hue at the open sky's brightness; the open sky itself where the
/// colour is black or broken.
fn at_open_sky(colour: [f32; 3]) -> [f32; 3] {
    let l = 0.2126 * colour[0] + 0.7152 * colour[1] + 0.0722 * colour[2];
    if colour.iter().all(|v| v.is_finite() && *v >= 0.0) && l > 1e-4 {
        colour.map(|v| v * open_luma() / l)
    } else {
        crate::sky_visibility::OPEN_SKY
    }
}

/// The authored sky from a sky tag: its fallback colour's hue is the
/// upper hemisphere's, a warm share of it the lower's. A shut cluster's
/// ambient leans to the sky light's hue (`fog_tint`), the light a bake
/// bounces into rooms: Midship's is purple, Old Mombasa's warm. A black
/// fallback (a sky in space) takes the sky light's hue for the upper
/// hemisphere too. The first fog tint, where a sky has one, stands before
/// the light's. `sun` is the sun's colour times power.
pub fn authored_sky(sky: Option<&map::sky::Sky>, sun: [f32; 3]) -> AuthoredSky {
    let light = sky.and_then(|s| s.lights.iter().find_map(|l| l.params.as_ref())).map(|p| p.color).filter(|c| lit(*c)).map(at_open_sky);
    let upper = match sky {
        Some(s) if lit(s.fallback_rgb) => at_open_sky(s.fallback_rgb),
        _ => light.unwrap_or(crate::sky_visibility::OPEN_SKY),
    };
    let lum = 0.2126 * upper[0] + 0.7152 * upper[1] + 0.0722 * upper[2];
    // Sunlit ground returns a warm, restrained share of the sky's brightness.
    let lower = [1.0, 0.85, 0.65].map(|w| w * lum * 0.45);
    let fog = sky.and_then(|s| s.tints.first()).map(|t| at_open_sky(t.color)).or(light).unwrap_or(upper);
    AuthoredSky { hemisphere: [upper, lower], fog_tint: fog, sun }
}

/// A colour with some light in it (finite, not black).
fn lit(c: [f32; 3]) -> bool {
    c.iter().all(|v| v.is_finite() && *v >= 0.0) && 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2] > 1e-4
}

/// Convert the value of a fixture swatch to page intensity. Treat the
/// brightest channel as display brightness (an approximation), preserving
/// the authored channel ratios. A fully saturated lamp keeps its power.
/// The same value feeds direct light, room fill and the probe tracer.
fn fixture_colour(rgb: [f32; 3], power: f32) -> [f32; 3] {
    let peak = rgb.into_iter().fold(0.0_f32, f32::max).min(1.0);
    let gain = power * peak.powf(1.2);
    rgb.map(|c| c * gain)
}

/// The baked light placements of BSP `bsp` in the scenario: where each is,
/// how far it reaches and its colour times intensity, `bake_only` for a
/// placement the lightmap bake counts (the definition's or the placement's
/// lightmap setting is 1 or 2) and the live passes do not draw. A placement
/// that does not read is left out.
pub fn placed_lights<R: Read + Seek>(map: &mut map::Map<R>, bsp: usize) -> Vec<PlacedLight> {
    use tags::effects::{self, Ctx, Rec, light::Light};
    let Some(address) = map.scenario().and_then(|s| s.location).map(|l| l.address) else { return Vec::new() };
    let (rows, palette) = {
        let mut ctx = Ctx::new(map);
        let Ok(head) = ctx.mem.read(address, 0xf8) else { return Vec::new() };
        let (Ok(rows), Ok(palette)) = (ctx.block(Rec(&head).block(0xe8), 0x6c), ctx.block(Rec(&head).block(0xf0), 0x28)) else {
            return Vec::new();
        };
        (rows, palette)
    };
    let mut definitions: std::collections::HashMap<map::TagId, Option<(Light, [f32; 3])>> = Default::default();
    let mut out = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        if row.len() < 0x6c || !in_bsp(row, bsp) {
            continue;
        }
        let row = Rec(row);
        let Some(entry) = usize::try_from(row.i16(0)).ok().and_then(|i| palette.get(i)) else { continue };
        let reference = Rec(entry).tag_ref(0);
        if reference.is_null() || reference.group != map::FourCC(*b"ligh") {
            continue;
        }
        let def = definitions.entry(reference.id).or_insert_with(|| {
            let light: Light = effects::read(map, reference.id).ok()?;
            let k = light.brightness[1];
            let k = if k.is_finite() && k > 0.0 { k } else { 1.0 };
            let colour = fixture_colour(light.colour(), k);
            Some((light, colour))
        });
        let Some((light, colour)) = def else { continue };
        let setting = match row.u16(0x40) {
            0 => Rec(&light.raw).u16(0xa4),
            other => other.wrapping_sub(1),
        };
        let scale = match row.f32(0x20) {
            s if s.is_finite() && s > 0.0 => s,
            _ => 1.0,
        };
        let custom = row.u16(0x3e) & 1 != 0;
        let range = if custom { row.f32(0x58 + 4 * 4) } else { light.range() } * scale;
        out.push(PlacedLight {
            id: u32::try_from(index).unwrap_or(u32::MAX),
            position: [row.f32(8), row.f32(12), row.f32(16)],
            colour: *colour,
            range,
            bake_only: matches!(setting, 1 | 2),
        });
    }
    out
}

/// A placement's BSP policy (`+0x30`): the origin BSP (`+0x2c`, none: every
/// BSP), every BSP, or the mask at `+0x26`.
fn in_bsp(row: &[u8], bsp: usize) -> bool {
    let origin = i16::from_le_bytes([row[0x2c], row[0x2d]]);
    let mask = u16::from_le_bytes([row[0x26], row[0x27]]);
    match row[0x30] {
        0 => origin < 0 || origin as usize == bsp,
        1 => true,
        2 => bsp < 16 && mask & (1 << bsp) != 0,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dim_fixtures_keep_their_hue_without_washing_out_a_room() {
        let swatch = [0.396, 0.451, 0.588];
        let [r, g, b] = fixture_colour(swatch, 1.2);
        assert!((b - 1.2 * 0.588_f32.powf(2.2)).abs() < 1e-6);
        assert!((r / b - swatch[0] / swatch[2]).abs() < 1e-6);
        assert!((g / b - swatch[1] / swatch[2]).abs() < 1e-6);
        assert_eq!(fixture_colour([1.0, 0.5, 0.0], 2.0), [2.0, 1.0, 0.0]);
        assert_eq!(fixture_colour([0.0; 3], 2.0), [0.0; 3]);
    }

    #[test]
    fn the_authored_sky_keeps_the_skys_hue_at_the_open_skys_brightness() {
        let warm = map_sky([0.9, 0.5, 0.2]);
        let a = authored_sky(Some(&warm), [1.0; 3]);
        assert!(a.hemisphere[0][0] > a.hemisphere[0][2], "a warm sky is warm");
        let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        assert!((luma(a.hemisphere[0]) - open_luma()).abs() < 1e-4);
        assert!(luma(a.hemisphere[1]) < luma(a.hemisphere[0]), "the ground is dimmer");
        let none = authored_sky(None, [0.0; 3]);
        assert_eq!(none.hemisphere[0], crate::sky_visibility::OPEN_SKY, "no sky: the open sky");
        let black = authored_sky(Some(&map_sky([0.0; 3])), [0.0; 3]);
        assert_eq!(black.hemisphere[0], crate::sky_visibility::OPEN_SKY);
    }

    #[test]
    fn rooms_lean_to_the_sky_lights_hue_and_a_black_sky_takes_it() {
        let mut space = map_sky([0.0; 3]);
        space.lights.push(sky_light([0.65, 0.42, 0.7]));
        let a = authored_sky(Some(&space), [1.0; 3]);
        let purple = |c: [f32; 3]| c[0] > c[1] && c[2] > c[1];
        assert!(purple(a.hemisphere[0]), "Midship's black sky is its light's purple: {:?}", a.hemisphere[0]);
        assert!(purple(a.fog_tint), "and its rooms lean to it: {:?}", a.fog_tint);
        let mut day = map_sky([0.5, 0.6, 0.9]);
        day.lights.push(sky_light([0.8, 0.6, 0.5]));
        let d = authored_sky(Some(&day), [1.0; 3]);
        assert!(d.hemisphere[0][2] > d.hemisphere[0][0], "a blue sky keeps its own hue above");
        assert!(d.fog_tint[0] > d.fog_tint[2], "and rooms lean to the warm light: {:?}", d.fog_tint);
    }

    fn sky_light(color: [f32; 3]) -> map::sky::SkyLight {
        map::sky::SkyLight {
            head: [0; 3],
            yaw: 0.0,
            pitch: 0.6,
            lens_flare: map::sky::Ref { group: 0, id: map::TagId::NULL },
            mid: [0; 4],
            params: Some(map::sky::LightParams {
                flags: 0xc,
                word_04: 0,
                color,
                power: 50.0,
                falloff_distance: 0.0,
                word_1c: 0.0,
                word_20: 0.0,
                cutoff_angle: 0.01,
            }),
        }
    }

    #[test]
    fn a_placement_is_in_its_bsp_by_policy() {
        let mut row = vec![0u8; 0x6c];
        row[0x2c..0x2e].copy_from_slice(&1i16.to_le_bytes());
        assert!(in_bsp(&row, 1) && !in_bsp(&row, 0), "the origin BSP");
        row[0x2c..0x2e].copy_from_slice(&(-1i16).to_le_bytes());
        assert!(in_bsp(&row, 5), "no origin: every BSP");
        row[0x30] = 2;
        row[0x26] = 0b100;
        assert!(in_bsp(&row, 2) && !in_bsp(&row, 1), "the mask");
    }

    fn map_sky(fallback_rgb: [f32; 3]) -> map::sky::Sky {
        map::sky::Sky {
            model: map::sky::Ref { group: 0, id: map::TagId::NULL },
            unused_ref: map::sky::Ref { group: 0, id: map::TagId::NULL },
            word_10: 0,
            model_scale: 1.0,
            camera_translation_scale: 1.0,
            bitmap_layers: Vec::new(),
            fallback_rgb,
            word_44: 0.0,
            gradients_a: Vec::new(),
            gradients_b: Vec::new(),
            tints: Vec::new(),
            lights: Vec::new(),
            rotation: 0.0,
        }
    }
}
