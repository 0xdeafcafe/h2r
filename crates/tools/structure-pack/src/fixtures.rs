//! Invented meshes for the tests. Nothing here is from a disc.

use building_kit::{Corner, Face, Material, Part, Structure};
use mesh_edit::math::{Vec3, cross, normalize, sub};

use crate::level::{Cluster, Level};
use crate::recipe::{Kind, Leave, Recipe, State, Style, Volume};

/// Materials by their place in [`Sketch::new`]'s level.
pub const STONE: u16 = 0;
pub const GROUND: u16 = 1;
pub const GLASS: u16 = 2;

/// A level drawn a rectangle at a time. A texture's coordinates are the two
/// axes a face runs along.
pub struct Sketch {
    level: Level,
    /// What the next faces belong to.
    pub part: Part,
}

impl Sketch {
    pub fn new() -> Sketch {
        let names = [
            r"shaders\human\stone_wall",
            r"shaders\rough_ground",
            r"shaders\window_glass",
        ];
        Sketch {
            level: Level {
                structure: Structure {
                    level: "invented".into(),
                    materials: names.iter().map(|n| Material::new(n, false)).collect(),
                    ..Structure::default()
                },
                ..Level::default()
            },
            part: Part::Room(0),
        }
    }

    /// Four corners, counter-clockwise from the side that shows.
    pub fn quad(&mut self, p: [Vec3; 4], material: u16) {
        let normal = normalize(cross(sub(p[1], p[0]), sub(p[2], p[0])));
        let corner = |p: Vec3| Corner {
            position: p,
            normal,
            uv: if normal[2].abs() > 0.5 {
                [p[0], p[1]]
            } else if normal[1].abs() > 0.5 {
                [p[0], p[2]]
            } else {
                [p[1], p[2]]
            },
        };
        for t in [[p[0], p[1], p[2]], [p[0], p[2], p[3]]] {
            self.level.structure.faces.push(Face {
                corners: t.map(corner),
                material,
                part: self.part,
            });
        }
    }

    /// A closed box, seen from outside.
    pub fn cuboid(&mut self, low: Vec3, high: Vec3, material: u16) {
        let [[x, y, z], [u, v, w]] = [low, high];
        self.quad([[x, y, z], [u, y, z], [u, y, w], [x, y, w]], material);
        self.quad([[u, v, z], [x, v, z], [x, v, w], [u, v, w]], material);
        self.quad([[x, v, z], [x, y, z], [x, y, w], [x, v, w]], material);
        self.quad([[u, y, z], [u, v, z], [u, v, w], [u, y, w]], material);
        self.quad([[x, y, w], [u, y, w], [u, v, w], [x, v, w]], material);
        self.quad([[x, v, z], [u, v, z], [u, y, z], [x, y, z]], material);
    }

    /// Level ground over all of a box.
    pub fn ground(&mut self, low: [f32; 2], high: [f32; 2], z: f32) {
        let ([x, y], [u, v]) = (low, high);
        self.quad([[x, y, z], [u, y, z], [u, v, z], [x, v, z]], GROUND);
    }

    pub fn cluster(&mut self, bounds: [f32; 6], sky: bool) {
        self.level.clusters.push(Cluster { bounds, sky });
    }

    pub fn level(&self) -> Level {
        self.level.clone()
    }
}

/// A recipe of the invented level.
pub fn recipe(cut: Vec<Volume>) -> Recipe {
    Recipe {
        key: "invented".into(),
        name: "Invented".into(),
        part_of: None,
        level: "invented".into(),
        bsp: 0,
        style: Style::Human,
        kind: Kind::Building,
        state: State::Proposed,
        ground: 0.0,
        front: 0.0,
        keep_ground: false,
        placements: None,
        cut,
        leave: Leave::default(),
        tags: Vec::new(),
        capped: false,
        close: Vec::new(),
        note: String::new(),
    }
}
