//! The water a level comes with, read from its structure BSPs
//! (docs/tools/scenario-edit/scenario-editor.md, "The level's own water"):
//!
//! | Water | In the map | Here |
//! |---|---|---|
//! | open water | a BSP's first water definition (`sbsp +0x214`, `tags::ocean`), drawn round the camera at one height | [`Open`]: that height over the floor the BSP covers. A [`Sea`], and a [`Body`] over all of where it is (`water_shore::sea`), under the ID the game gives it |
//! | pools and lakes | drawn parts whose shader's template is a water one | their triangles that lie level enough to be a surface, and a [`Body`] for each see-through part, under the ID the game gives it |
//!
//! The game draws no more than the first definition of a BSP
//! (docs/engine/render-bridge/display.md, "The water end").

use std::collections::HashMap;
use std::io::{Read, Seek};

use map::{Map, TagId};
use tags::bytes::u32_at;
use tags::geometry::RawSource;
use tags::ocean::{self, Fog};
use tags::structure::StructureRender;
use water_shore::Ground;

use crate::geometry::{self, Bounds, LitWorld, Ray, Tri, Vec3, WorldPart};
use crate::scene::is_water_template;

/// A shader's template (`shad +0x0`, its tag ID).
const TEMPLATE: usize = 0x4;
/// The least of a triangle's normal that is up for it to be a surface: a
/// waterfall is not one.
const LEVEL: f32 = 0.7;
/// How the names of an imported Halo 3 level's tags start. Its import takes the
/// water out of the structure into a pack, which the game draws and numbers.
const HALO3: &str = "halo3\\";

/// Open water at `height` over the floor `rect` (`[x0, y0, x1, y1]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Open {
    pub rect: [f32; 4],
    pub height: f32,
}

/// The open water of a BSP as its tags have it.
#[derive(Clone, Debug, PartialEq)]
pub struct Sea {
    /// The structure checksum of its BSP.
    pub checksum: u32,
    /// The name of its shader's tag.
    pub look: String,
    pub height: f32,
    /// How far from the eye the game draws it, world units.
    pub far: f32,
    pub fog: Option<Fog>,
}

impl Sea {
    /// `bsp:<structure checksum>:sea`, as the game names it.
    pub fn id(&self) -> String {
        format!("bsp:{:08x}:sea", self.checksum)
    }
}

/// How much further along a ray than the ground water may be and still be what
/// it meets, straight down. The strips a level blends its beach with lie a
/// little over the open sea.
const OVER_SEA: f32 = 0.25;

/// A pool or lake: one see-through part of a BSP. Or its open sea.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    /// `bsp:<structure checksum>:<index>`, as the game names it: the key of
    /// its style in the level's water document. The index counts the water of
    /// one BSP in the order it is drawn; the open sea has `sea` in its place.
    pub id: String,
    /// The name of its shader's tag.
    pub look: String,
    /// The middle of its bounds. A place in it for the open sea, whose bounds
    /// the level is in the middle of.
    pub centre: Vec3,
    pub tris: Vec<Tri>,
    /// The part it is, in the [`LitWorld::parts`] it was read from; none for
    /// the open sea.
    pub part: Option<usize>,
}

/// A level's own water.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LevelWater {
    pub open: Vec<Open>,
    pub surfaces: Vec<Tri>,
    /// The pools and lakes of each BSP, and after them its open sea.
    pub bodies: Vec<Body>,
    pub seas: Vec<Sea>,
    /// The BSPs of a Halo 3 level. What water they have is in their packs
    /// only, so it is not in `bodies`.
    pub in_packs: Vec<InPack>,
}

/// A BSP whose water, if it has any, a Halo 3 import wrote to a pack
/// (`level_packs::imported_structure::water`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InPack {
    /// Which of the level's BSPs it is, counted from 0.
    pub index: u16,
    /// Its structure checksum.
    pub checksum: u32,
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
            .filter(|(t, body)| {
                let down = ray.dir[2].abs();
                let over = if body.part.is_none() && down > 0.0 { OVER_SEA / down } else { 0.0 };
                limit.is_none_or(|limit| *t <= limit + over.max(0.01))
            })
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
            if is_halo3(look) {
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
                part: Some(at),
            });
            index += 1;
        }
    }

    /// Adds the open sea of a BSP that draws `parts`.
    fn add_sea(&mut self, sea: Sea, parts: &[WorldPart]) {
        let found = water_shore::sea::Sea::of(&ground_of(parts), sea.height, &[]);
        let corner = |x: f32, y: f32| [x, y, sea.height];
        let tris = found.cover().into_iter().flat_map(|[lo, hi]| {
            let (a, b, c, d) = (corner(lo[0], lo[1]), corner(hi[0], lo[1]), corner(hi[0], hi[1]), corner(lo[0], hi[1]));
            [[a, b, c], [a, c, d]].map(|p| Tri { p, n: [0.0, 0.0, 1.0] })
        });
        self.bodies.push(Body { id: sea.id(), look: sea.look.clone(), centre: found.middle(), tris: tris.collect(), part: None });
        self.seas.push(sea);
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
        if map.tag(*bsp)?.location.is_none() {
            continue;
        }
        let first = parts.start;
        let parts = &world.parts[parts.clone()];
        let checksum = StructureRender::read_checksum(map, *bsp)?;
        out.add_bodies(checksum, first, parts, |shader| names.get(&shader)?.as_deref());
        let index = world.bsps.iter().position(|b| b.bsp == *bsp).and_then(|at| u16::try_from(at).ok());
        let is_imported = map.tag(*bsp)?.name.as_deref().is_some_and(is_halo3);
        if let Some(index) = index.filter(|_| is_imported) {
            out.in_packs.push(InPack { index, checksum });
        }
        if let Some(sea) = sea_of(map, *bsp, checksum)? {
            out.open
                .extend(covered(parts).map(|rect| Open { rect, height: sea.height }));
            out.add_sea(sea, parts);
        }
    }
    Ok(out)
}

/// Whether a Halo 3 import made the tag `name`.
fn is_halo3(name: &str) -> bool {
    name.get(..HALO3.len()).is_some_and(|start| start.eq_ignore_ascii_case(HALO3))
}

/// The open water of the BSP `bsp`, whose checksum is `checksum`, if the game
/// draws any.
pub fn sea_of<R: Read + Seek>(map: &mut Map<R>, bsp: TagId, checksum: u32) -> crate::Result<Option<Sea>> {
    let Some(found) = ocean::read(map, bsp)? else { return Ok(None) };
    let look = map.tag(found.shader).ok().and_then(|t| t.name.clone()).unwrap_or_default();
    Ok(Some(Sea { checksum, look, height: found.height, far: found.far, fog: found.fog }))
}

/// The faces water lies on or against: all of `parts` that is not seen
/// through.
pub fn ground_of(parts: &[WorldPart]) -> Ground {
    let mut ground = Ground::default();
    for part in parts.iter().filter(|part| !part.transparent) {
        for t in &part.tris {
            let [Some(a), Some(b), Some(c)] = t.map(|i| part.positions.get(i as usize).copied()) else { continue };
            let up = t.map(|i| part.normals.get(i as usize).copied().unwrap_or_default());
            ground.face([a, b, c], std::array::from_fn(|k| up[0][k] + up[1][k] + up[2][k]));
        }
    }
    ground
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
    }

    #[test]
    fn an_imported_level_s_structure_is_known_by_its_name() {
        assert!(is_halo3("halo3\\levels\\multi\\zanzibar\\zanzibar"));
        assert!(!is_halo3("scenarios\\multi\\halo3\\zanzibar") && !is_halo3("halo3"));
    }

    /// A shelf at `z` over the box `lo` to `hi`, seen from above.
    fn shelf(lo: [f32; 2], hi: [f32; 2], z: f32) -> WorldPart {
        WorldPart {
            positions: vec![[lo[0], lo[1], z], [hi[0], lo[1], z], [hi[0], hi[1], z], [lo[0], hi[1], z]],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            tris: vec![[0, 1, 2], [0, 2, 3]],
            ..WorldPart::default()
        }
    }

    /// A strip on the water, as a level blends its beach with, and a slope up
    /// out of it.
    #[test]
    fn the_open_sea_is_a_water_of_the_level_s_own_after_its_pools() {
        let mut slope = shelf([-20.0, -20.0], [20.0, 20.0], -3.0);
        for p in &mut slope.positions {
            p[2] += p[0] * 0.2;
        }
        let parts = [slope, shelf([-6.0, -20.0], [0.0, 20.0], -2.98), sheet(1, 1.0)];
        let sea = Sea { checksum: 0xaf, look: "scenarios\\shaders\\ocean".into(), height: -3.0, far: 512.0, fog: None };
        let mut water = LevelWater::default();
        water.add_bodies(0xaf, 0, &parts, |shader| (shader.0 == 1).then_some("lake"));
        water.add_sea(sea.clone(), &parts);
        let ids: Vec<&str> = water.bodies.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids, ["bsp:000000af:0", "bsp:000000af:sea"]);
        assert_eq!((water.bodies[1].look.as_str(), water.bodies[1].part, &water.seas[..]), (sea.look.as_str(), None, &[sea.clone()][..]));
        assert!(water.bodies[1].centre[0] < 0.0 && water.bodies[1].centre[2] == -3.0, "in the water: {:?}", water.bodies[1].centre);
        let hit = |x: f32, limit| {
            let down = Ray { origin: [x, -10.0, 5.0], dir: [0.0, 0.0, -1.0] };
            water.hit(&down, limit).map(|b| b.id.as_str())
        };
        assert_eq!(hit(-10.0, Some(10.0)), Some("bsp:000000af:sea"), "the bed is under it");
        assert_eq!(hit(-3.0, Some(7.98)), Some("bsp:000000af:sea"), "through the strip on it");
        assert_eq!(hit(-900.0, None), Some("bsp:000000af:sea"), "past the level");
        assert_eq!(hit(10.0, Some(6.0)), None, "the slope is over it");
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
