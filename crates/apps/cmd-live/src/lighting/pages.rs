//! Which lightmap pages of a level a placed light falls on
//! (docs/apps/studio/level-lights.md, "Partial bakes"): the lamp as the bake
//! takes it against the triangles on each page. A page holding any triangle
//! the lamp's shape touches counts, facing away or behind a wall, so the
//! answer is never narrower than the light.
//!
//! The page numbers are the bake's (`h2 lighting lightmaps --pages`): both
//! read them from the same charts. Geometry lit per vertex has no page and a
//! bake of ours holds no light for it.
use super::solver::lamp::{Definition, PlacedLamp, Placement};
use super::solver::{gi_inputs, placement_in_bsp};
use anyhow::{Context, Result};
use assets::ResourceFiles;
use light_bake::{Cone, V3, dot};
use map::{Map, TagId};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};
use tags::structure::StructureRender;

/// How far past a light's own reach still counts, world units: a texel at a
/// triangle's edge takes light from beside it.
const MARGIN: f32 = 0.1;

/// One BSP's lightmapped triangles, each with its page.
#[derive(Debug, Default)]
pub struct Pages {
    tris: Vec<([V3; 3], u32)>,
}

impl Pages {
    /// The pages of `tris`, each triangle with its page.
    pub fn new(tris: Vec<([V3; 3], u32)>) -> Self {
        Self { tris }
    }

    /// BSP `bsp`'s, a scenario index. A BSP with no lightmap has none.
    pub fn read<R: Read + Seek>(
        map: &mut Map<R>,
        files: &mut ResourceFiles,
        bsp: u16,
    ) -> Result<Self> {
        let bsps = tags::lighting::bsp_lightmaps(map)?;
        let &(tag, lightmap) = bsps
            .get(usize::from(bsp))
            .with_context(|| format!("no BSP {bsp}: the level has {}", bsps.len()))?;
        let Some(lightmap) = lightmap else {
            return Ok(Self::default());
        };
        let structure = StructureRender::read(map, tag)?;
        let charts = gi_inputs::load(map, files, &structure, lightmap)
            .with_context(|| format!("BSP {bsp}'s lightmap charts"))?;
        let input = gi_inputs::gi_mesh_input(&charts);
        let tris = input
            .pages
            .iter()
            .zip(0..)
            .flat_map(|(page, index)| page.triangles.iter().map(move |t| (t.position, index)));
        Ok(Self::new(tris.collect()))
    }

    /// The pages `lamp` falls on.
    fn under(&self, lamp: &PlacedLamp) -> BTreeSet<u32> {
        let mut out = BTreeSet::new();
        for (tri, page) in &self.tris {
            if !out.contains(page) && touches(lamp, tri) {
                out.insert(*page);
            }
        }
        out
    }
}

/// Where scenario light row `row` lights: the BSP and its pages. `light` is
/// the `ligh` part the bake's state holds of its tag
/// (`tags::bake_lights::read`), `levels` each BSP's pages, `None` for one
/// that did not read.
///
/// No pages for a light the bake leaves out: one drawn live only, one of a
/// kind it does not model, one it refuses. `None` where the answer is not
/// known, or is in more than one BSP.
pub fn lit_by(
    row: &[u8],
    light: &[u8],
    levels: &BTreeMap<u16, Option<Pages>>,
) -> Option<(u16, BTreeSet<u32>)> {
    let definition = Definition::of_record(&tags::bake_lights::light_record(light)?);
    let lamp = Placement::of_row(TagId::NULL, row)
        .ok()?
        .lamp("the light".into(), &definition);
    let mut found = (0, BTreeSet::new());
    let Ok(lamp) = lamp else { return Some(found) };
    if levels.is_empty() {
        return None;
    }
    for (bsp, level) in levels {
        if !placement_in_bsp(row, usize::from(*bsp)).ok()? {
            continue;
        }
        let pages = level.as_ref()?.under(&lamp);
        if pages.is_empty() {
            continue;
        }
        if !found.1.is_empty() {
            return None;
        }
        found = (*bsp, pages);
    }
    Some(found)
}

/// Whether `lamp`'s shape may touch `tri`: false only when a plane or the
/// triangle's box keeps them apart.
fn touches(lamp: &PlacedLamp, tri: &[V3; 3]) -> bool {
    let from = tri.map(|p| std::array::from_fn(|k| p[k] - lamp.position[k]));
    match &lamp.cone {
        Some(cone) => !outside(cone, &from),
        None => {
            let away: V3 = std::array::from_fn(|k| {
                let (lo, hi) = from
                    .iter()
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                        (lo.min(p[k]), hi.max(p[k]))
                    });
                lo.max(-hi).max(0.0)
            });
            dot(away, away).sqrt() < lamp.radius + MARGIN
        }
    }
}

/// Whether the triangle of corners `tri`, from the light, lies wholly past
/// one of the frustum's six sides.
fn outside(cone: &Cone, tri: &[V3; 3]) -> bool {
    let side = |way: V3, i: usize, sign: f32| {
        tri.iter().all(|p| {
            let edge = cone.slopes[i] * dot(*p, cone.axis) + cone.near_extent[i];
            sign * dot(*p, way) > edge + MARGIN * (1.0 + cone.slopes[i])
        })
    };
    tri.iter().all(|p| dot(*p, cone.axis) < -MARGIN)
        || tri
            .iter()
            .all(|p| dot(*p, cone.axis) > cone.cutoff + MARGIN)
        || [1.0, -1.0]
            .into_iter()
            .any(|s| side(cone.right, 0, s) || side(cone.up, 1, s))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Floor tiles of 2 by 2 along `x` from 0, a page each.
    fn floor(tiles: u32) -> Pages {
        let tile = |page: u32| {
            let x = page as f32 * 2.0;
            let p = [
                [x, 0.0, 0.0],
                [x + 2.0, 0.0, 0.0],
                [x + 2.0, 2.0, 0.0],
                [x, 2.0, 0.0],
            ];
            [[0, 1, 2], [0, 2, 3]].map(|t| (t.map(|i: usize| p[i]), page))
        };
        Pages::new((0..tiles).flat_map(tile).collect())
    }

    /// A light row at `at`, facing down, in BSP `bsp`.
    fn row(at: V3, bsp: u8) -> Vec<u8> {
        let mut row = vec![0u8; 0x6c];
        for (k, v) in at.into_iter().enumerate() {
            row[8 + 4 * k..12 + 4 * k].copy_from_slice(&v.to_le_bytes());
        }
        row[0x18..0x1c].copy_from_slice(&(-std::f32::consts::FRAC_PI_2).to_le_bytes());
        row[0x2c] = bsp;
        row
    }

    /// A `ligh` part: its kind, its lightmap setting and its `radius`, which
    /// is a frustum's cutoff.
    fn light(kind: u8, lightmap: u8, radius: f32) -> Vec<u8> {
        let mut part = vec![0u8; 0xac];
        part[4] = kind;
        for (at, v) in [
            (0x18, radius),
            (0x20, 0.0),
            (0x24, 1.0),
            (0x28, std::f32::consts::FRAC_PI_2),
            (0x2c, 1.0),
            (0x30, radius),
        ] {
            part[at..at + 4].copy_from_slice(&f32::to_le_bytes(v));
        }
        part[0x8c] = lightmap;
        part
    }

    fn levels() -> BTreeMap<u16, Option<Pages>> {
        [(0, Some(floor(8))), (1, Some(floor(2)))].into()
    }

    #[test]
    fn a_sphere_falls_on_the_pages_within_its_radius() {
        let levels = levels();
        let at =
            |x, z, radius| lit_by(&row([x, 1.0, z], 0), &light(0, 1, radius), &levels).unwrap();
        assert_eq!(at(5.0, 1.0, 1.2), (0, [2].into()));
        assert_eq!(at(5.0, 1.0, 2.5), (0, [1, 2, 3].into()));
        assert_eq!(
            at(5.0, 4.0, 2.0).1,
            BTreeSet::new(),
            "over everything it could light"
        );
        // The other BSP is its own.
        assert_eq!(
            lit_by(&row([1.0, 1.0, 1.0], 1), &light(0, 2, 1.2), &levels),
            Some((1, [0].into()))
        );
    }

    #[test]
    fn a_frustum_falls_on_the_pages_inside_its_sides() {
        let levels = levels();
        // 45 degrees each way, straight down: as wide as it is high.
        let at = |x, z, cutoff| {
            lit_by(&row([x, 1.0, z], 0), &light(2, 1, cutoff), &levels)
                .unwrap()
                .1
        };
        assert_eq!(at(5.0, 0.6, 4.0), [2].into());
        assert_eq!(at(5.0, 2.0, 4.0), [1, 2, 3].into());
        assert_eq!(
            at(5.0, 2.0, 1.5),
            BTreeSet::new(),
            "its cutoff is over the floor"
        );
    }

    #[test]
    fn a_light_the_bake_leaves_out_falls_on_nothing_and_an_unread_one_is_not_known() {
        let levels = levels();
        let r = row([5.0, 1.0, 1.0], 0);
        for left_out in [
            light(0, 0, 4.0),
            light(1, 1, 4.0),
            light(3, 1, 4.0),
            light(0, 1, 0.0),
        ] {
            assert_eq!(lit_by(&r, &left_out, &levels), Some((0, BTreeSet::new())));
        }
        assert_eq!(lit_by(&r, b"unreadable: no such tag", &levels), None);
        assert_eq!(lit_by(&r, &light(0, 1, 4.0), &BTreeMap::new()), None);
        let unread = BTreeMap::from([(0, None), (1, Some(floor(2)))]);
        assert_eq!(
            lit_by(&r, &light(0, 1, 4.0), &unread),
            None,
            "its BSP did not read"
        );
        assert_eq!(
            lit_by(&row([1.0, 1.0, 1.0], 1), &light(0, 1, 1.2), &unread),
            Some((1, [0].into()))
        );
        assert_eq!(lit_by(&r[..8], &light(0, 1, 4.0), &levels), None);
        // Placed in every BSP, and lighting two of them.
        let mut both = row([1.0, 1.0, 1.0], 0);
        both[0x30] = 1;
        assert_eq!(lit_by(&both, &light(0, 1, 1.2), &levels), None);
        both[8..12].copy_from_slice(&13.0f32.to_le_bytes());
        assert_eq!(
            lit_by(&both, &light(0, 1, 1.2), &levels),
            Some((0, [6].into())),
            "only one of them has a floor there"
        );
    }
}
