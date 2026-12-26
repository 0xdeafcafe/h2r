//! What lights one spot of a level (docs/apps/studio/level-lights.md, "What
//! reaches a spot"): the bake's own triangles, cutouts, placed-light shapes
//! and suns, asked about a single surface point. The sums are the bake's
//! (`light_bake::transport`); only the question is new.
//!
//! The scene is the saved map's. The lights come from the caller, a scenario
//! row and its definition at a time, so an editor asks about the ones it has
//! open.
use super::gi::disc::{clustered, sky_sources};
use super::solver::{ClusterLookup, GiGeometry, bsp_sky_lights, gi_geometry, lamp, placement_in_bsp};
use anyhow::{Context, Result, ensure};
use assets::ResourceFiles;
use light_bake::bvh::Bvh;
use light_bake::transport::{self, Reach};
use light_bake::{Gel, PointLight, Tri, V3};
use map::{Map, TagId};
use scenario_edit::geometry::on_triangle;
use std::collections::HashMap;
use std::io::{Read, Seek};
use std::sync::Arc;
use tags::effects::light::LightKind;
use tags::structure::StructureRender;

pub use lamp::Definition;

/// How far off a surface a spot given by its point may lie, world units.
pub const TOUCH: f32 = 0.05;

/// A point of a surface and the way the surface faces there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub point: V3,
    pub normal: V3,
}

/// Something in the way of a light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blocker {
    pub at: V3,
    pub shader: Option<TagId>,
}

/// What a light does at a spot.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Lights,
    /// It would light the spot, but a surface is in the way.
    Blocked(Blocker),
    OutOfReach,
    OutsideCone,
    FacingAway,
    /// An orthogonal or a pyramid light: the bake leaves it out.
    NotModelled,
    /// Its row or its definition does not make a light, and why.
    Unread(String),
}

impl State {
    pub fn name(&self) -> &'static str {
        match self {
            State::Lights => "lights",
            State::Blocked(_) => "blocked",
            State::OutOfReach => "out_of_reach",
            State::OutsideCone => "outside_cone",
            State::FacingAway => "facing_away",
            State::NotModelled => "not_modelled",
            State::Unread(_) => "unread",
        }
    }
}

/// A light's answer at a spot.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub state: State,
    /// The part of its full strength that falls on the spot, or would with
    /// nothing in the way: facing times falloff. 0 where it does not reach.
    pub share: f32,
    /// From the light to the spot; none for a sun.
    pub distance: Option<f32>,
}

impl Answer {
    fn none(state: State, distance: Option<f32>) -> Self {
        Self { state, share: 0.0, distance }
    }
}

/// A placed light as the bake takes it, or why it does not.
pub struct Fixture {
    /// 0 drawn live only, 1 live and baked, 2 baked only.
    pub lightmap: u16,
    pub light: std::result::Result<PointLight, State>,
    /// What was approximated: a gel that is not in the scene lights flat.
    pub note: Option<String>,
}

/// A sun of the BSP: a light of one of its skies.
#[derive(Clone, Debug, PartialEq)]
pub struct Sun {
    /// The sky's index in the scenario, and the light's in the sky.
    pub sky: usize,
    pub within: usize,
    /// The sky's tag.
    pub name: String,
    /// Towards the sun.
    pub direction: V3,
    /// Colour times power, as the bake takes it.
    pub colour: V3,
}

/// One BSP as the bake sees it.
pub struct Scene {
    pub bsp: usize,
    pub suns: Vec<Sun>,
    /// What the read approximated or left out.
    pub warnings: Vec<String>,
    geometry: GiGeometry,
    tris: Vec<Tri>,
    bvh: Bvh,
    lookup: ClusterLookup,
    gels: HashMap<TagId, Option<Arc<Gel>>>,
}

impl Scene {
    /// Reads the BSP around `point`, or BSP `bsp`. `palette` is the disc
    /// executable's scene palette, which palettised cutouts are read with.
    pub fn read<R: Read + Seek>(
        map: &mut Map<R>,
        files: &mut ResourceFiles,
        point: V3,
        bsp: Option<usize>,
        palette: Option<&[u32; 256]>,
    ) -> Result<Self> {
        let bsps: Vec<TagId> = tags::lighting::bsp_lightmaps(map)?.iter().map(|(tag, _)| *tag).collect();
        let index = match bsp {
            Some(i) => i,
            None => {
                let mut found = None;
                for (i, &tag) in bsps.iter().enumerate() {
                    if around(&ClusterLookup::read(map, tag)?, point) {
                        found = Some(i);
                        break;
                    }
                }
                found.with_context(|| format!("{point:?} is in none of the level's {} BSPs", bsps.len()))?
            }
        };
        let tag = *bsps.get(index).with_context(|| format!("no BSP {index}: the level has {}", bsps.len()))?;
        let structure = StructureRender::read(map, tag)?;
        let lookup = ClusterLookup::read(map, tag)?;
        let geometry = gi_geometry(map, files, &structure, palette)?;
        let mut warnings = geometry.warnings.clone();
        let (tris, unplaced) = clustered(&geometry.tris, &lookup);
        if unplaced > 0 {
            warnings.push(format!("{unplaced} placement triangles lie in no cluster; the bake leaves them out"));
        }
        let skies = bsp_sky_lights(map, &structure, index)?;
        let sources = sky_sources(&skies, &mut warnings);
        let suns = (sources.suns.iter().zip(&sources.sun_colours).zip(&sources.sun_records))
            .map(|((sun, &colour), &record)| {
                let from = &skies.lights[record];
                Sun { sky: from.sky_index, within: from.within, name: from.name.clone(), direction: sun.direction, colour }
            })
            .collect();
        let gels = lamp::gels(map, files, &mut warnings)?;
        Ok(Self { bsp: index, suns, warnings, bvh: Bvh::new(&tris), geometry, tris, lookup, gels })
    }

    /// Whether `point` is in this BSP, or on a wall of it.
    pub fn holds(&self, point: V3) -> bool {
        around(&self.lookup, point)
    }

    /// The nearest surface within [`TOUCH`] of `point`. Of two back to back,
    /// the one that faces `toward`.
    pub fn surface_at(&self, point: V3, toward: Option<V3>) -> Option<Spot> {
        let mut best: Option<(f32, Spot)> = None;
        for tri in &self.tris {
            let Some((off, _, normal)) = on_triangle(&tri.p, point, TOUCH) else { continue };
            if toward.is_some_and(|t| light_bake::dot(t, normal) <= 0.0) {
                continue;
            }
            if best.is_none_or(|(least, _)| off < least) {
                best = Some((off, Spot { point, normal }));
            }
        }
        best.map(|(_, spot)| spot)
    }

    /// Row `row` of the level's lights as the bake takes it: `light` is what
    /// its light tag says, `gel` that tag's bitmap. `None` for a light that
    /// is not placed in this BSP.
    pub fn fixture(&self, row: &[u8], light: &Definition, gel: Option<TagId>) -> Result<Option<Fixture>> {
        if !placement_in_bsp(row, self.bsp)? {
            return Ok(None);
        }
        let placement = lamp::Placement::of_row(TagId::NULL, row)?;
        let lightmap = placement.lightmap(light);
        ensure!(lightmap <= 2, "unknown lightmap setting {lightmap}");
        let modelled = matches!(placement.light_kind(light), LightKind::Sphere | LightKind::Frustum);
        if !modelled {
            return Ok(Some(Fixture { lightmap, light: Err(State::NotModelled), note: None }));
        }
        let mut lamp = match placement.shape("the light".into(), light) {
            Ok(lamp) => lamp,
            Err(why) => return Ok(Some(Fixture { lightmap, light: Err(State::Unread(format!("{why:#}"))), note: None })),
        };
        let mut note = None;
        if let (Some(cone), Some(id)) = (lamp.cone.as_mut(), gel) {
            match self.gels.get(&id) {
                Some(gel) => cone.gel = gel.clone(),
                None => note = Some("its gel is not one the saved level places: lit as if it had none".to_owned()),
            }
        }
        let light = PointLight { position: lamp.position, radius: lamp.radius, definition: 0, cone: lamp.cone };
        Ok(Some(Fixture { lightmap, light: Ok(light), note }))
    }

    /// What `light` does at `spot`.
    pub fn light_at(&self, light: &PointLight, spot: &Spot) -> Answer {
        let d: V3 = std::array::from_fn(|k| light.position[k] - spot.point[k]);
        let distance = light_bake::dot(d, d).sqrt();
        self.answer(transport::light_reach(light, spot.point, spot.normal), Some(distance))
    }

    /// What `sun` does at `spot`.
    pub fn sun_at(&self, sun: &Sun, spot: &Spot) -> Answer {
        self.answer(transport::sun_reach(sun.direction, spot.point, spot.normal), None)
    }

    fn answer(&self, reach: Reach, away: Option<f32>) -> Answer {
        match reach {
            Reach::OutOfReach => Answer::none(State::OutOfReach, away),
            Reach::OutsideCone => Answer::none(State::OutsideCone, away),
            Reach::FacingAway => Answer::none(State::FacingAway, away),
            Reach::Lit { origin, toward, distance, share } => {
                let hit = self.bvh.closest(&self.tris, &self.geometry, origin, toward, distance);
                let state = match hit {
                    None => State::Lights,
                    Some(hit) => State::Blocked(Blocker {
                        at: std::array::from_fn(|k| origin[k] + toward[k] * hit.t),
                        shader: self.geometry.shaders.get(self.tris[hit.tri as usize].material as usize).copied(),
                    }),
                };
                Answer { state, share, distance: away }
            }
        }
    }
}

/// Whether `point` lies in a cluster: itself, or a step along an axis, as a
/// point of a wall is on the edge of one.
fn around(lookup: &ClusterLookup, point: V3) -> bool {
    lookup.cluster(point).is_some()
        || (0..6).any(|i| {
            let mut p = point;
            p[i / 2] += if i % 2 == 0 { TOUCH } else { -TOUCH };
            lookup.cluster(p).is_some()
        })
}

#[cfg(test)]
mod tests {
    use super::super::solver::GiTri;
    use super::*;

    /// A floor at `z = 0` (shader 0) from `x = 0` to 10, and a shelf at
    /// `z = 2` (shader 1) over `x` 6 to 10.
    fn scene() -> Scene {
        let sheet = |x0: f32, z: f32, material: usize| {
            let p = [[x0, 0.0, z], [10.0, 0.0, z], [10.0, 10.0, z], [x0, 10.0, z]];
            [[0, 1, 2], [0, 2, 3]].map(|t| GiTri { positions: t.map(|i: usize| p[i]), uv: [[0.0; 2]; 3], material, cluster: Some(0) })
        };
        let geometry = GiGeometry::solid(sheet(0.0, 0.0, 0).into_iter().chain(sheet(6.0, 2.0, 1)).collect(), 2);
        let lookup = ClusterLookup::half();
        let (tris, unplaced) = clustered(&geometry.tris, &lookup);
        assert_eq!(unplaced, 0);
        Scene { bsp: 0, suns: Vec::new(), warnings: Vec::new(), bvh: Bvh::new(&tris), geometry, tris, lookup, gels: HashMap::new() }
    }

    /// A light row at `at`: its own shape `kind` pointed straight down when
    /// it is given, else its tag's.
    fn row(at: V3, kind: Option<u16>) -> Vec<u8> {
        let mut row = vec![0u8; 0x6c];
        for (k, v) in at.into_iter().enumerate() {
            row[8 + 4 * k..12 + 4 * k].copy_from_slice(&v.to_le_bytes());
        }
        row[0x18..0x1c].copy_from_slice(&(-std::f32::consts::FRAC_PI_2).to_le_bytes());
        if let Some(kind) = kind {
            row[0x3c..0x3e].copy_from_slice(&kind.to_le_bytes());
            row[0x3e] = 1;
            for (k, v) in [0.0, 1.0, std::f32::consts::FRAC_PI_2, 2.0, 6.0f32].into_iter().enumerate() {
                row[0x58 + 4 * k..0x5c + 4 * k].copy_from_slice(&v.to_le_bytes());
            }
        }
        row
    }

    fn sphere(radius: f32) -> Definition {
        Definition {
            kind: LightKind::Sphere,
            lightmap: 1,
            radius,
            near_width: 0.0,
            height_stretch: 1.0,
            field_of_view: 0.0,
            falloff: 0.0,
            cutoff: 0.0,
        }
    }

    fn answer(scene: &Scene, row: &[u8], light: &Definition, spot: Spot) -> Answer {
        let fixture = scene.fixture(row, light, None).unwrap().unwrap();
        scene.light_at(&fixture.light.unwrap(), &spot)
    }

    #[test]
    fn a_spot_says_what_each_light_does_and_what_is_in_the_way() {
        let s = scene();
        let spot = s.surface_at([8.0, 4.0, 0.01], None).unwrap();
        assert_eq!(spot.normal, [0.0, 0.0, 1.0]);
        // Under the shelf: a light below it lights, one above is blocked by it.
        let low = answer(&s, &row([8.0, 4.0, 1.0], None), &sphere(4.0), spot);
        assert_eq!(low.state, State::Lights);
        assert!((low.share - 0.75).abs() < 1e-2, "{low:?}");
        let high = answer(&s, &row([8.0, 4.0, 3.0], None), &sphere(6.0), spot);
        let State::Blocked(by) = high.state else { panic!("{high:?}") };
        assert!((by.at[2] - 2.0).abs() < 1e-3 && by.shader == Some(TagId(1)), "{by:?}");
        assert!(high.share > 0.4, "what it would add with the shelf gone");
        // Too small to reach, and behind the surface.
        assert_eq!(answer(&s, &row([8.0, 4.0, 1.0], None), &sphere(0.5), spot).state, State::OutOfReach);
        assert_eq!(answer(&s, &row([8.0, 4.0, -1.0], None), &sphere(4.0), spot).state, State::FacingAway);
        assert!(s.surface_at([8.0, 4.0, 1.0], None).is_none(), "nothing within touch");
    }

    #[test]
    fn a_cone_lights_inside_its_sides_and_the_other_shapes_are_named() {
        let s = scene();
        let at = |x| Spot { point: [x, 4.0, 0.0], normal: [0.0, 0.0, 1.0] };
        let spot = row([2.0, 4.0, 1.5], Some(2));
        assert_eq!(answer(&s, &spot, &sphere(1.0), at(2.0)).state, State::Lights);
        assert_eq!(answer(&s, &spot, &sphere(1.0), at(5.0)).state, State::OutsideCone);
        for kind in [1, 3] {
            let f = s.fixture(&row([2.0, 4.0, 1.5], Some(kind)), &sphere(1.0), None).unwrap().unwrap();
            assert_eq!(f.light.err(), Some(State::NotModelled));
        }
        let gel = s.fixture(&spot, &sphere(1.0), Some(TagId(9))).unwrap().unwrap();
        assert!(gel.note.is_some_and(|n| n.contains("gel")));
    }

    #[test]
    fn a_light_of_another_bsp_is_left_out_and_a_wall_point_is_in_its_own() {
        let s = scene();
        let mut other = row([2.0, 4.0, 1.5], None);
        other[0x2c] = 1;
        assert!(s.fixture(&other, &sphere(4.0), None).unwrap().is_none());
        assert!(s.holds([0.0, 4.0, 0.0]) && s.holds([-0.01, 4.0, 0.0]));
        assert!(!s.holds([-1.0, 4.0, 0.0]));
    }

    #[test]
    fn a_sun_is_the_surfaces_facing_until_something_covers_it() {
        let s = scene();
        let up = [0.0, 0.0, 1.0];
        let sun = Sun { sky: 0, within: 0, name: "sky".into(), direction: up, colour: [1.0; 3] };
        let open = s.sun_at(&sun, &Spot { point: [2.0, 4.0, 0.0], normal: up });
        assert_eq!((open.state, open.share, open.distance), (State::Lights, 1.0, None));
        let covered = s.sun_at(&sun, &Spot { point: [8.0, 4.0, 0.0], normal: up });
        assert!(matches!(covered.state, State::Blocked(_)));
    }
}
