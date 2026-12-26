//! The water a level comes with, read from its structure BSPs
//! (docs/tools/scenario-edit/scenario-editor.md, "The level's own water"):
//!
//! | Water | In the map | Here |
//! |---|---|---|
//! | open water | a BSP's first water definition (`sbsp +0x214`), drawn round the camera at one height | [`Open`]: that height over the floor the BSP covers |
//! | pools and lakes | drawn parts whose shader's template is a water one | their triangles that lie level enough to be a surface |
//!
//! The game draws no more than the first definition of a BSP
//! (docs/engine/render-bridge/display.md, "The water end").

use std::collections::HashMap;
use std::io::{Read, Seek};

use map::{Map, TagId};
use tags::bytes::{f32_at, u32_at};
use tags::geometry::TagView;

use crate::geometry::{self, Bounds, LitWorld, Tri, WorldPart};
use crate::scene::is_water_template;

/// The water definitions block of a structure BSP, and a definition's size.
const DEFINITIONS: usize = 0x214;
const DEFINITION: usize = 0xac;
/// A definition's shader, its grid's angle and its height. The game draws
/// nothing with the angle zero (`0x0003ca90`) or the shader null
/// (`0x0003c42c`).
const SHADER: usize = 0x4;
const ANGLE: usize = 0x7c;
const HEIGHT: usize = 0x84;
/// A shader's template (`shad +0x0`, its tag ID).
const TEMPLATE: usize = 0x4;
/// The least of a triangle's normal that is up for it to be a surface: a
/// waterfall is not one.
const LEVEL: f32 = 0.7;

/// Open water at `height` over the floor `rect` (`[x0, y0, x1, y1]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Open {
    pub rect: [f32; 4],
    pub height: f32,
}

/// A level's own water.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LevelWater {
    pub open: Vec<Open>,
    pub surfaces: Vec<Tri>,
}

/// The water of the BSPs `world` was read from.
pub fn read<R: Read + Seek>(map: &mut Map<R>, world: &LitWorld) -> crate::Result<LevelWater> {
    let mut out = LevelWater::default();
    for (bsp, parts) in &world.bsp_parts {
        let Some(location) = map.tag(*bsp)?.location else {
            continue;
        };
        let bytes = map.read_tag_bytes(*bsp)?;
        if let Some(height) = open_height(&TagView::new(&bytes, location.address))? {
            out.open
                .extend(covered(&world.parts[parts.clone()]).map(|rect| Open { rect, height }));
        }
    }
    let mut known: HashMap<TagId, bool> = HashMap::new();
    for part in &world.parts {
        let water = *known
            .entry(part.shader)
            .or_insert_with(|| is_water(map, part.shader));
        if water {
            out.surfaces.extend(surface(part));
        }
    }
    Ok(out)
}

/// The height of a BSP's open water, if the game draws any.
fn open_height(bsp: &TagView<'_>) -> crate::Result<Option<f32>> {
    // A tag that ends before the block has none.
    let Ok(record) = bsp.at(0, DEFINITIONS + 8) else {
        return Ok(None);
    };
    let block = bsp.block(record, DEFINITIONS, DEFINITION)?;
    Ok(block
        .first()
        .filter(|d| u32_at(d, SHADER) != TagId::NULL.0 && f32_at(d, ANGLE) != 0.0)
        .map(|d| f32_at(d, HEIGHT))
        .filter(|height| height.is_finite()))
}

/// Whether `shader` draws water, by its template's name. A null shader, or
/// one that does not read, does not.
fn is_water<R: Read + Seek>(map: &mut Map<R>, shader: TagId) -> bool {
    let Ok(bytes) = map.read_tag_bytes(shader) else {
        return false;
    };
    let Some(template) = bytes
        .get(..TEMPLATE + 4)
        .map(|b| TagId(u32_at(b, TEMPLATE)))
    else {
        return false;
    };
    map.tag(template)
        .ok()
        .and_then(|t| t.name.as_deref())
        .is_some_and(is_water_template)
}

/// The floor `parts` cover.
fn covered(parts: &[WorldPart]) -> Option<[f32; 4]> {
    let mut b = Bounds::EMPTY;
    parts
        .iter()
        .flat_map(|p| &p.positions)
        .for_each(|p| b.add(*p));
    (!b.is_empty()).then(|| [b.min[0], b.min[1], b.max[0], b.max[1]])
}

/// The triangles of `part` that lie level enough to be a surface of water.
fn surface(part: &WorldPart) -> impl Iterator<Item = Tri> + '_ {
    part.tris.iter().filter_map(move |t| {
        let p = t.map(|i| part.positions[i as usize]);
        let n = geometry::normalize(geometry::cross(
            geometry::sub(p[1], p[0]),
            geometry::sub(p[2], p[0]),
        ));
        (n[2].abs() >= LEVEL).then_some(Tri { p, n })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u32 = 0x1000;

    /// A BSP of `n` definitions, the first with this shader, angle and height.
    fn bsp(n: u32, shader: u32, angle: f32, height: f32) -> Vec<u8> {
        let first = DEFINITIONS + 8;
        let mut b = vec![0; first + DEFINITION * 2];
        b[DEFINITIONS..DEFINITIONS + 4].copy_from_slice(&n.to_le_bytes());
        b[DEFINITIONS + 4..first].copy_from_slice(&(BASE + first as u32).to_le_bytes());
        for (at, bits) in [
            (SHADER, shader),
            (ANGLE, angle.to_bits()),
            (HEIGHT, height.to_bits()),
        ] {
            b[first + at..first + at + 4].copy_from_slice(&bits.to_le_bytes());
        }
        b
    }

    fn height(bytes: &[u8]) -> Option<f32> {
        open_height(&TagView::new(bytes, BASE)).expect("the BSP reads")
    }

    #[test]
    fn open_water_is_the_first_definition_the_game_draws() {
        assert_eq!(height(&bsp(1, 7, 0.8, -3.5)), Some(-3.5));
        assert_eq!(height(&bsp(2, 7, 0.8, 2.0)), Some(2.0));
        assert_eq!(height(&bsp(0, 7, 0.8, 2.0)), None);
        assert_eq!(height(&bsp(1, u32::MAX, 0.8, 2.0)), None, "no shader");
        assert_eq!(height(&bsp(1, 7, 0.0, 2.0)), None, "no angle");
        assert_eq!(height(&[0; 0x40]), None, "a tag that ends before the block");
    }

    #[test]
    fn a_waterfall_is_no_surface() {
        let part = WorldPart {
            positions: vec![
                [0.0, 0.0, 1.0],
                [4.0, 0.0, 1.0],
                [0.0, 4.0, 1.0],
                [0.0, 0.0, 9.0],
            ],
            // Level, level but wound the other way, and upright.
            tris: vec![[0, 1, 2], [0, 2, 1], [0, 1, 3]],
            ..WorldPart::default()
        };
        let found: Vec<Tri> = surface(&part).collect();
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|t| t.p.iter().all(|p| p[2] == 1.0)));
        assert_eq!(
            covered(std::slice::from_ref(&part)),
            Some([0.0, 0.0, 4.0, 4.0])
        );
        assert_eq!(covered(&[]), None);
    }
}
