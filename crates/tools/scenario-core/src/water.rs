//! The water a level comes with, read from its structure BSPs
//! (docs/tools/scenario-edit/scenario-editor.md, "The level's own water"):
//!
//! | Water | In the map | Here |
//! |---|---|---|
//! | open water | a BSP's first water definition (`sbsp +0x214`), drawn round the camera at one height | [`Open`]: that height over the floor the BSP covers |
//! | pools and lakes | drawn parts whose shader's template is a water one | their triangles that lie level enough to be a surface, and a [`Body`] for each see-through part, under the ID the game gives it |
//!
//! The game draws no more than the first definition of a BSP
//! (docs/engine/render-bridge/display.md, "The water end").

use std::collections::HashMap;
use std::io::{Read, Seek};

use map::{Map, TagId};
use tags::bytes::{f32_at, u32_at};
use tags::geometry::{RawSource, TagView};
use tags::structure::StructureRender;

use crate::geometry::{self, Bounds, LitWorld, Ray, Tri, Vec3, WorldPart};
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
/// How the names of an imported Halo 3 level's water shaders start. The game
/// draws that water from the level's pack, and numbers it there.
const HALO3: &str = "halo3\\";

/// Open water at `height` over the floor `rect` (`[x0, y0, x1, y1]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Open {
    pub rect: [f32; 4],
    pub height: f32,
}

/// A pool or lake: one see-through part of a BSP.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    /// `bsp:<structure checksum>:<index>`, as the game names it: the key of
    /// its style in the level's water document. The index counts the water of
    /// one BSP in the order it is drawn.
    pub id: String,
    /// The name of its shader's tag.
    pub look: String,
    /// The middle of its bounds.
    pub centre: Vec3,
    pub tris: Vec<Tri>,
    /// The part it is, in the [`LitWorld::parts`] it was read from.
    pub part: usize,
}

/// A level's own water.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LevelWater {
    pub open: Vec<Open>,
    pub surfaces: Vec<Tri>,
    pub bodies: Vec<Body>,
    /// How many parts are a Halo 3 level's water. Only its pack has their
    /// IDs, so they are not in `bodies`.
    pub in_pack: usize,
}

impl LevelWater {
    /// The nearest body `ray` meets, no further along it than `limit`.
    pub fn hit(&self, ray: &Ray, limit: Option<f32>) -> Option<&Body> {
        self.bodies
            .iter()
            .filter_map(|body| {
                let met = body.tris.iter().filter_map(|t| ray.triangle(&t.p));
                Some((met.min_by(f32::total_cmp)?, body))
            })
            .filter(|(t, _)| limit.is_none_or(|limit| *t <= limit + 0.01))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, body)| body)
    }

    /// Adds the bodies of the BSP whose checksum is `checksum` and whose
    /// parts are `parts`, `first` of the world's before them. `look` names a
    /// shader that draws water.
    fn add_bodies<'a>(
        &mut self,
        checksum: u32,
        first: usize,
        parts: &[WorldPart],
        look: impl Fn(TagId) -> Option<&'a str>,
    ) {
        let mut index = 0;
        for (at, part) in (first..).zip(parts) {
            if !part.transparent || part.tris.is_empty() {
                continue;
            }
            let Some(look) = look(part.shader) else {
                continue;
            };
            let start = look.get(..HALO3.len());
            if start.is_some_and(|s| s.eq_ignore_ascii_case(HALO3)) {
                self.in_pack += 1;
                continue;
            }
            let tris: Vec<Tri> = triangles(part).collect();
            let mut bounds = Bounds::EMPTY;
            tris.iter().flat_map(|t| t.p).for_each(|p| bounds.add(p));
            self.bodies.push(Body {
                id: format!("bsp:{checksum:08x}:{index}"),
                look: look.to_owned(),
                centre: std::array::from_fn(|n| (bounds.min[n] + bounds.max[n]) / 2.0),
                tris,
                part: at,
            });
            index += 1;
        }
    }
}

/// What the BSP whose checksum is `checksum` draws, and its water: what a game
/// playing in that BSP reads. `None` when the map has no such BSP.
pub fn read_bsp<R: Read + Seek>(
    map: &mut Map<R>,
    raw: &mut dyn RawSource,
    checksum: u32,
) -> crate::Result<Option<(LitWorld, LevelWater)>> {
    let world = geometry::world_parts_of(map, raw, checksum)?;
    if world.bsps.is_empty() {
        return Ok(None);
    }
    let water = read(map, &world)?;
    Ok(Some((world, water)))
}

/// The water of the BSPs `world` was read from.
pub fn read<R: Read + Seek>(map: &mut Map<R>, world: &LitWorld) -> crate::Result<LevelWater> {
    let mut out = LevelWater::default();
    let mut names: HashMap<TagId, Option<String>> = HashMap::new();
    for part in &world.parts {
        let name = names
            .entry(part.shader)
            .or_insert_with(|| water_name(map, part.shader));
        if name.is_some() {
            out.surfaces.extend(surface(part));
        }
    }
    for (bsp, parts) in &world.bsp_parts {
        let Some(location) = map.tag(*bsp)?.location else {
            continue;
        };
        let first = parts.start;
        let parts = &world.parts[parts.clone()];
        let bytes = map.read_tag_bytes(*bsp)?;
        if let Some(height) = open_height(&TagView::new(&bytes, location.address))? {
            out.open
                .extend(covered(parts).map(|rect| Open { rect, height }));
        }
        let checksum = StructureRender::read_checksum(map, *bsp)?;
        out.add_bodies(checksum, first, parts, |shader| names.get(&shader)?.as_deref());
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

/// The name of `shader` if it draws water, which its template's name says. A
/// null shader, or one that does not read, draws none.
fn water_name<R: Read + Seek>(map: &mut Map<R>, shader: TagId) -> Option<String> {
    let bytes = map.read_tag_bytes(shader).ok()?;
    let template = TagId(u32_at(bytes.get(..TEMPLATE + 4)?, TEMPLATE));
    let named = |id: TagId| map.tag(id).ok().and_then(|t| t.name.as_deref());
    named(template)
        .is_some_and(is_water_template)
        .then(|| named(shader).unwrap_or_default().to_owned())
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
    triangles(part).filter(|t| t.n[2].abs() >= LEVEL)
}

fn triangles(part: &WorldPart) -> impl Iterator<Item = Tri> + '_ {
    part.tris.iter().map(move |t| {
        let p = t.map(|i| part.positions[i as usize]);
        let n = geometry::normalize(geometry::cross(
            geometry::sub(p[1], p[0]),
            geometry::sub(p[2], p[0]),
        ));
        Tri { p, n }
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

    /// A see-through square of `shader` at `height`.
    fn sheet(shader: u32, height: f32) -> WorldPart {
        WorldPart {
            shader: TagId(shader),
            transparent: true,
            positions: vec![
                [0.0, 0.0, height],
                [4.0, 0.0, height],
                [4.0, 2.0, height],
                [0.0, 2.0, height],
            ],
            tris: vec![[0, 1, 2], [0, 2, 3]],
            ..WorldPart::default()
        }
    }

    #[test]
    fn a_body_has_the_id_the_game_gives_it() {
        let look = |shader: TagId| match shader.0 {
            1 => Some("scenarios\\shaders\\lake"),
            2 => Some("halo3\\levels\\river"),
            _ => None,
        };
        let opaque = WorldPart {
            transparent: false,
            ..sheet(1, 0.0)
        };
        let empty = WorldPart {
            tris: Vec::new(),
            ..sheet(1, 0.0)
        };
        // Glass, two that are not drawn see-through, a pack's, two lakes.
        let parts = [
            sheet(9, 5.0),
            opaque,
            empty,
            sheet(2, 1.0),
            sheet(1, 3.0),
            sheet(1, 1.0),
        ];
        let mut water = LevelWater::default();
        water.add_bodies(0xaf, 0, &parts, look);
        water.add_bodies(0xb0, 4, &parts[4..5], look);
        let ids: Vec<&str> = water.bodies.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids, ["bsp:000000af:0", "bsp:000000af:1", "bsp:000000b0:0"]);
        assert_eq!(water.bodies[0].look, "scenarios\\shaders\\lake");
        assert_eq!(water.bodies[0].centre, [2.0, 1.0, 3.0]);
        assert_eq!(water.in_pack, 1);
    }

    #[test]
    fn a_ray_meets_the_nearest_water_that_nothing_hides() {
        let mut water = LevelWater::default();
        water.add_bodies(1, 0, &[sheet(1, 1.0), sheet(1, 3.0)], |_| Some("lake"));
        let down = Ray {
            origin: [1.0, 0.5, 5.0],
            dir: [0.0, 0.0, -1.0],
        };
        let hit = |limit| water.hit(&down, limit).map(|b| b.id.as_str());
        assert_eq!(hit(None), Some("bsp:00000001:1"));
        assert_eq!(
            hit(Some(2.0)),
            Some("bsp:00000001:1"),
            "water can be the level's own surface"
        );
        assert_eq!(hit(Some(1.0)), None, "a roof is over it");
        let aside = Ray {
            origin: [9.0, 9.0, 5.0],
            ..down
        };
        assert!(water.hit(&aside, None).is_none());
    }
}
