//! Estimate a room's indirect daylight from its painted walls once at load.
//! A page can cover several clusters and contain mostly unused texels.
//! Sample the triangles that use it, weighted by area, so neither the
//! atlas padding nor a densely tessellated trim sets the room's colour.

use super::gi_volume::INTERIOR_OPENNESS;
use super::sky_view::{cross, sub};
use crate::cluster_light::ClusterSet;
use crate::gpu::Image;
use crate::world::{LightmapKey, Owner, World, WorldVertex};
use std::collections::HashMap;

/// Share left for diffuse fill after reserving light for the live sun,
/// probes and lamps. Measured against the Retail and Dynamic daylight
/// views with the default ambient and exposure dials.
const INDIRECT_SHARE: f32 = 0.4;

#[derive(Clone, Copy)]
struct Sample {
    rgb: [u8; 3],
    area: f32,
}

fn sample(page: &Image, [a, b, c]: [&WorldVertex; 3]) -> Option<Sample> {
    // Floors are often in direct sun. Ceilings pick up ground bounce.
    let z = (a.normal[2] + b.normal[2] + c.normal[2]) / 3.0;
    if !z.is_finite() || z.abs() >= 0.5 || page.width == 0 || page.height == 0 {
        return None;
    }
    let n = cross(sub(b.position, a.position), sub(c.position, a.position));
    let area = n.iter().map(|v| v * v).sum::<f32>().sqrt();
    if !area.is_finite() || area <= 0.0 {
        return None;
    }
    let [u, v] = [0, 1].map(|i| (a.lightmap_uv[i] + b.lightmap_uv[i] + c.lightmap_uv[i]) / 3.0);
    if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
        return None;
    }
    let x = (u * page.width as f32) as usize;
    let y = (v * page.height as f32) as usize;
    let offset = (y * page.width as usize + x).checked_mul(4)?;
    let rgb = page.rgba.get(offset..offset + 3)?.try_into().ok()?;
    Some(Sample { rgb, area })
}

/// Use the colour at the area median, keeping the channels together.
/// Bright lamp patches and dark seams should not steer the whole room.
fn median(samples: &mut [Sample]) -> Option<[f32; 3]> {
    samples.sort_unstable_by_key(|s| {
        let [r, g, b] = s.rgb.map(u32::from);
        213 * r + 715 * g + 72 * b
    });
    let mut remaining = samples.iter().map(|s| s.area).sum::<f32>() * 0.5;
    let s = samples.iter().find(|s| {
        remaining -= s.area;
        remaining <= 0.0
    })?;
    (s.rgb != [0; 3]).then(|| s.rgb.map(|v| f32::from(v) * (INDIRECT_SHARE / 255.0)))
}

pub fn install(set: &mut ClusterSet, world: &World, pages: &HashMap<LightmapKey, Image>) {
    let mut rooms: HashMap<_, Vec<Sample>> = set
        .interiors(INTERIOR_OPENNESS)
        .into_iter()
        .map(|(id, _)| (id, Vec::new()))
        .collect();
    for draw in &world.draws {
        let Owner::Cluster(id) = draw.owner else {
            continue;
        };
        let Some(samples) = rooms.get_mut(&id) else {
            continue;
        };
        let Some(key) = draw.lightmap else { continue };
        // Direct-colour pages can have a different transfer function.
        if key.palette.is_none() || draw.inputs & (1 << 6) == 0 {
            continue;
        }
        let Some(page) = pages.get(&key) else {
            continue;
        };
        let start = draw.first_index as usize;
        let Some(indices) = world.indices.get(start..start + draw.index_count as usize) else {
            continue;
        };
        samples.extend(indices.chunks_exact(3).filter_map(|t| {
            let vertex = |i: usize| world.vertices.get(t[i] as usize);
            sample(page, [vertex(0)?, vertex(1)?, vertex(2)?])
        }));
    }
    let mut light = vec![None; rooms.keys().max().map_or(0, |id| *id as usize + 1)];
    for (id, mut samples) in rooms {
        light[id as usize] = median(&mut samples);
    }
    set.set_wall_light(light);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_wall_texels_contribute_and_area_beats_triangle_count() {
        let page = Image::from_rgba(2, 1, vec![255, 255, 255, 255, 51, 60, 89, 255], vec![]);
        let a = WorldVertex {
            normal: [1., 0., 0.],
            lightmap_uv: [0.75, 0.5],
            ..Default::default()
        };
        let b = WorldVertex {
            position: [0., 2., 0.],
            ..a
        };
        let c = WorldVertex {
            position: [0., 0., 2.],
            ..a
        };
        let wall = sample(&page, [&a, &b, &c]).unwrap();
        assert_eq!(wall.rgb, [51, 60, 89]);
        let trim = Sample {
            rgb: [255; 3],
            area: 0.01,
        };
        let mut samples = vec![trim; 100];
        samples.push(wall);
        assert_eq!(
            median(&mut samples),
            Some(wall.rgb.map(|v| f32::from(v) * (INDIRECT_SHARE / 255.)))
        );
        let floor = [a, b, c].map(|v| WorldVertex {
            normal: [0., 0., 1.],
            ..v
        });
        assert!(sample(&page, floor.each_ref()).is_none());
        assert!(sample(&page, [&a, &a, &a]).is_none());
        assert!(median(&mut []).is_none());
        assert!(
            median(&mut [Sample {
                rgb: [0; 3],
                area: 1.
            }])
            .is_none()
        );
    }
}
