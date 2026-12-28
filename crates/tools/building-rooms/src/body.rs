//! A building as faces: for its picture, for its checks and for the level.

use std::collections::BTreeMap;

use building_chunks::stand::{self, Frame, Standing};
use building_chunks::{Mass, Palette, Skin};
use building_kit::geom::{EMPTY, Vec3, grow, scale};
use building_kit::modules::Across;
use building_kit::{Corner, Library, Material, Role};
use structure_pack::pack::Drawn;
use structure_pack::recipe::{Kind, Leave, Recipe, State, Style, Volume};

use crate::doc::Building;
use crate::stood::Stood;
use crate::{Error, FACES, Result};

/// A face that looks up more than this is walked on.
const UP: f32 = 0.7;

/// A building's faces, and what each is made of.
pub struct Body {
    pub mass: Mass,
    pub materials: Vec<Material>,
    /// The piece each face of `mass` is of.
    pub piece: Vec<u32>,
}

impl Body {
    /// All of it. A glowing strip is built in the material beside it, and a
    /// room's floors in the room's own.
    pub fn new(building: &Building, stood: &Stood, library: &Library) -> Result<Body> {
        let mut palette = Palette::default();
        let mut mass = Mass::default();
        let mut piece = Vec::new();
        // A room's floor by its name; one the style does not have is let be.
        let mut grounds: BTreeMap<u32, u16> = BTreeMap::new();
        for room in &building.rooms {
            let named = |name: &String| library.materials.iter().find(|(m, _)| m.name == *name);
            if let Some((material, _)) = room.ground.as_ref().and_then(named) {
                grounds.insert(room.id, palette.id(material));
            }
        }
        for own in &stood.stands {
            let module = &library.modules[own.module];
            let ground = own.room.and_then(|r| grounds.get(&r)).copied();
            let ground = ground.filter(|_| module.role == Role::Floor);
            for (i, face) in module.faces.iter().enumerate() {
                let corner = |c: Corner| Corner {
                    position: own.at.point(c.position),
                    normal: own.at.vector(c.normal),
                    uv: c.uv,
                };
                let [a, b, c] = face.corners.map(corner);
                let made = module.unlit.get(&(i as u32)).unwrap_or(&face.material);
                let skin = Skin {
                    corners: if own.at.mirror { [a, c, b] } else { [a, b, c] },
                    material: palette.id(&module.materials[usize::from(*made)]),
                    object: None,
                };
                let is_up = building_kit::geom::normalize(skin.normal())[2] >= UP;
                mass.skins.push(Skin {
                    material: ground.filter(|_| is_up).unwrap_or(skin.material),
                    ..skin
                });
                piece.push(own.id);
            }
            for join in module.joins.iter().filter(|j| j.across == Across::Ground) {
                mass.foot.extend(join.segments.iter().map(|s| s.ends.map(|p| own.at.point(p))));
            }
        }
        for edge in stood.open(building) {
            mass.open.extend(edge.segments.iter().map(|s| s.ends));
        }
        if mass.skins.len() > FACES {
            return Err(Error::Faces(mass.skins.len()));
        }
        Ok(Body {
            mass,
            materials: palette.materials,
            piece,
        })
    }

    pub fn bounds(&self) -> [Vec3; 2] {
        let mut out = EMPTY;
        self.mass.skins.iter().flat_map(Skin::points).for_each(|p| grow(&mut out, p));
        out
    }

    /// The materials it is made of, by number.
    pub fn used(&self) -> Vec<u16> {
        (0..self.materials.len() as u16).collect()
    }

    /// Its middle over 0,0 and +x its front.
    pub fn frame(&self) -> Frame {
        let [low, high] = self.bounds();
        let middle = scale([low[0] + high[0], low[1] + high[1], 0.0], 0.5);
        Frame {
            middle: [middle[0], middle[1]],
            front: [1.0, 0.0],
        }
    }

    /// As the player's pack holds a structure. `level` and `people` are the
    /// style's first level and who built it.
    pub fn standing(
        &self,
        [key, name]: [&str; 2],
        level: &str,
        people: Style,
        picture: &dyn Fn(u16) -> Option<Drawn>,
    ) -> Standing {
        let [low, high] = self.bounds();
        let size = [0, 1, 2].map(|k| high[k] - low[k]);
        let recipe = Recipe {
            key: key.into(),
            name: name.into(),
            part_of: None,
            level: level.into(),
            bsp: 0,
            style: people,
            kind: Kind::Building,
            tags: Vec::new(),
            state: State::default(),
            ground: 0.0,
            front: 0.0,
            keep_ground: false,
            placements: None,
            cut: vec![Volume::Box {
                centre: [0.0, 0.0, 0.5 * size[2]],
                size,
                turn: 0.0,
            }],
            leave: Leave::default(),
            capped: false,
            close: Vec::new(),
            note: String::new(),
        };
        stand::packed(&self.mass, &self.materials, &self.frame(), recipe, picture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{begun, library};

    #[test]
    fn a_building_has_the_faces_of_its_pieces_and_nothing_else() {
        let library = library();
        let mut building = begun(&library);
        let stood = Stood::new(&building, &library).unwrap();
        let body = Body::new(&building, &stood, &library).unwrap();
        assert_eq!(body.mass.skins.len(), stood.faces());
        assert_eq!(body.piece.len(), stood.faces());
        assert_eq!(body.materials.len(), 1);
        assert!(!body.mass.open.is_empty());
        // A floor the style does not have changes nothing.
        building.rooms[0].ground = Some("no_such_floor".into());
        let same = Body::new(&building, &stood, &library).unwrap();
        assert_eq!(same.mass, body.mass);
        let out = body.standing(["hall-1", "hall"], "invented", Style::Forerunner, &|_| None);
        assert_eq!(out.packed.faces.len(), stood.faces());
        assert_eq!(out.packed.summary.recipe.key, "hall-1");
        let low = out.packed.faces.iter().flat_map(|f| f.corners).map(|c| c.position[0]);
        assert!((low.fold(f32::INFINITY, f32::min) + 4.0).abs() < 1e-3, "its middle is over 0,0");
    }
}
