//! Invented meshes for the tests. Nothing here is from a disc.

use building_kit::{Corner, Face, Material, Part, Structure};
use mesh_edit::math::{Vec3, cross, length, normalize, sub};

use crate::along::{Thing, ThingKind};
use crate::collide::{INVISIBLE, Solid};
use crate::level::{Cluster, Level, placement, points};
use crate::recipe::{Kind, Leave, LevelRow, Recipe, State, Style, Volume};
use crate::{Packed, Proposal, Taken, Words};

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

/// Ground with a tree, a building, glass and a crate across the middle, a wall
/// along the middle, and walls nobody sees round it.
pub fn everything() -> Level {
    let mut s = Sketch::new();
    s.ground([-20.0, -16.0], [20.0, 16.0], 0.0);
    s.cuboid([-7.0, -5.0, -0.5], [9.0, 5.0, 4.0], STONE);
    let pane = [[-3.0, 0.1], [3.7, 0.1]].map(|[x, y]| [[x, y, 1.0], [x, y, 2.0]]);
    let [[a, b], [c, d]] = pane;
    s.quad([a, c, d, b], GLASS);
    // In the plane at x of 1.
    s.quad(
        [
            [1.0, 6.0, 0.0],
            [1.0, 9.0, 0.0],
            [1.0, 9.0, 3.0],
            [1.0, 6.0, 3.0],
        ],
        STONE,
    );
    s.part = Part::Object(3);
    s.cuboid([0.5, -12.0, 0.0], [1.9, -10.0, 1.0], STONE);
    s.part = Part::Object(4);
    s.cuboid([-12.0, -12.0, -0.5], [-10.0, -10.0, 2.0], GROUND);
    let mut level = s.level();

    level.collision.materials = level
        .structure
        .materials
        .iter()
        .map(|m| m.name.clone())
        .collect();
    let faces = level.structure.faces.iter();
    level.collision.solids = faces
        .map(|f| Solid {
            ring: points(f).to_vec(),
            material: Some(f.material),
            flags: 0,
            placement: placement(f),
        })
        .collect();
    // Far from anything that is drawn.
    let unseen = [[-20.0, 15.0], [20.0, 15.0]].map(|[x, y]| [[x, y, 5.0], [x, y, 40.0]]);
    let [[a, b], [c, d]] = unseen;
    level.collision.solids.push(Solid {
        ring: vec![a, c, d, b],
        material: None,
        flags: INVISIBLE,
        placement: None,
    });
    level.things = vec![
        thing(ThingKind::Scenery, [-15.0, 14.0, 30.0]),
        thing(ThingKind::Light, [15.0, 0.0, 9.0]),
        thing(ThingKind::Start, [-8.0, 8.0, 0.2]),
        thing(ThingKind::Weapon, [8.0, 8.0, 0.4]),
        // In the plane at x of 1 itself.
        thing(ThingKind::Machine, [1.0, 0.0, 0.0]),
    ];
    level.played = vec![[-8.0, 8.0, 0.2], [8.0, 8.0, 0.4]];
    level
}

fn thing(kind: ThingKind, at: Vec3) -> Thing {
    Thing {
        kind,
        index: 0,
        tag: r"objects\it".into(),
        at,
        turn: [0.0; 3],
        scale: 1.0,
        fields: Vec::new(),
    }
}

/// All of `level` as the pack holds it.
pub fn packed_whole(level: &Level) -> Packed {
    packed_as(level, |recipe| recipe)
}

/// The same by what `change` makes of its recipe.
pub fn packed_as(level: &Level, change: impl Fn(crate::Recipe) -> crate::Recipe) -> Packed {
    let row = LevelRow {
        name: "invented".into(),
        title: "Invented".into(),
        style: Style::Human,
        ground: Vec::new(),
        built: Vec::new(),
        rock: Vec::new(),
    };
    let mut p = Proposal::new(change(crate::whole::recipe(&row, 0, None)), Taken::default());
    let library = building_kit::Library::of_modules(
        &building_kit::Style::new("invented", "Invented", &["invented"], &[]),
        Vec::new(),
    );
    p.close(level, &Words::default(), &library);
    Packed::new(level, &p, "Invented", &|_| None)
}

/// The area of a flat convex way round.
pub fn ring_area(ring: &[Vec3]) -> f32 {
    let fan = (1..ring.len() - 1).map(|k| cross(sub(ring[k], ring[0]), sub(ring[k + 1], ring[0])));
    fan.map(|c| 0.5 * length(c)).sum()
}
