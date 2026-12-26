//! Invented meshes for the tests. Nothing here is from a disc.

use std::sync::LazyLock;

use crate::Settings;
use crate::crowd::walls_of;
use crate::geom::{Transform, Vec3, cross, normalize, sub};
use crate::make::Stand;
use crate::modules::ModuleId;
use crate::need::{Need, Stood};
use crate::pieces::Library;
use crate::plan::{Placed, Plan};
use crate::role::Role;
use crate::structure::{Corner, Face, Material, Opening, Part, Structure};
use crate::style::Style;

pub static STYLE: LazyLock<Style> =
    LazyLock::new(|| Style::new("invented", "Invented", &["invented"], &["panel"]));

/// Materials by their place in [`Sketch::new`]'s structure.
pub const STONE: u16 = 0;
pub const OTHER_STONE: u16 = 1;
pub const ROCK: u16 = 2;
pub const LAMP: u16 = 3;
pub const GLASS: u16 = 4;
pub const PANEL: u16 = 5;

/// A structure drawn a rectangle at a time. Textures lie flat on the
/// world, a repeat every 4 units.
pub struct Sketch {
    pub structure: Structure,
    /// What the next faces belong to.
    pub part: Part,
}

impl Sketch {
    pub fn new() -> Sketch {
        let names = [
            "plain_stone",
            "temple_plain",
            "rough_rock",
            "lamp",
            "glass",
            "panel",
        ];
        let materials = names.iter().map(|n| Material::new(n, false)).collect();
        let structure = Structure {
            level: "invented".into(),
            materials,
            ..Structure::default()
        };
        Sketch {
            structure,
            part: Part::Room(0),
        }
    }

    /// Four corners, counter-clockwise from the side that shows.
    pub fn quad(&mut self, p: [Vec3; 4], material: u16) {
        let normal = normalize(cross(sub(p[1], p[0]), sub(p[2], p[0])));
        let corner = |p: Vec3| {
            let uv = if normal[2].abs() > 0.5 {
                [p[0], p[1]]
            } else if normal[1].abs() > 0.5 {
                [p[0], p[2]]
            } else {
                [p[1], p[2]]
            };
            Corner {
                position: p,
                normal,
                uv: uv.map(|x| 0.25 * x),
            }
        };
        for t in [[0, 1, 2], [0, 2, 3]] {
            self.structure.faces.push(Face {
                corners: t.map(|i| corner(p[i])),
                material,
                part: self.part,
            });
        }
    }

    /// Faces up.
    pub fn floor(&mut self, x: [f32; 2], y: [f32; 2], z: f32, material: u16) {
        self.quad(
            [
                [x[0], y[0], z],
                [x[1], y[0], z],
                [x[1], y[1], z],
                [x[0], y[1], z],
            ],
            material,
        );
    }

    /// Faces down.
    pub fn ceiling(&mut self, x: [f32; 2], y: [f32; 2], z: f32, material: u16) {
        self.quad(
            [
                [x[0], y[0], z],
                [x[0], y[1], z],
                [x[1], y[1], z],
                [x[1], y[0], z],
            ],
            material,
        );
    }

    /// Stands across y and faces along it.
    pub fn wall_y(&mut self, y: f32, x: [f32; 2], z: [f32; 2], forwards: bool, material: u16) {
        let [a, b] = if forwards { [x[1], x[0]] } else { x };
        self.quad(
            [[a, y, z[0]], [b, y, z[0]], [b, y, z[1]], [a, y, z[1]]],
            material,
        );
    }

    /// Stands across x and faces along it.
    pub fn wall_x(&mut self, x: f32, y: [f32; 2], z: [f32; 2], forwards: bool, material: u16) {
        let [a, b] = if forwards { y } else { [y[1], y[0]] };
        self.quad(
            [[x, a, z[0]], [x, b, z[0]], [x, b, z[1]], [x, a, z[1]]],
            material,
        );
    }

    /// A closed room seen from inside.
    pub fn room(&mut self, x: [f32; 2], y: [f32; 2], z: [f32; 2]) {
        self.floor(x, y, z[0], STONE);
        self.ceiling(x, y, z[1], STONE);
        self.wall_y(y[0], x, z, true, STONE);
        self.wall_y(y[1], x, z, false, STONE);
        self.wall_x(x[0], y, z, true, STONE);
        self.wall_x(x[1], y, z, false, STONE);
    }

    /// A block seen from outside, open below.
    pub fn block(&mut self, x: [f32; 2], y: [f32; 2], z: [f32; 2], top: u16) {
        self.floor(x, y, z[1], top);
        self.wall_y(y[0], x, z, false, STONE);
        self.wall_y(y[1], x, z, true, STONE);
        self.wall_x(x[0], y, z, false, STONE);
        self.wall_x(x[1], y, z, true, STONE);
    }

    /// `count` steps up along x from the origin, 3 wide.
    pub fn steps(&mut self, count: usize) {
        for i in 0..count {
            let (x, z) = (0.5 * i as f32, 0.25 * i as f32);
            self.wall_x(x, [0.0, 3.0], [z, z + 0.25], false, STONE);
            self.floor([x, x + 0.5], [0.0, 3.0], z + 0.25, STONE);
        }
    }

    /// A wall 8 by 3 facing +y with a doorway 1.5 by 2 through it, half a
    /// unit deep, the room opening on its far side.
    pub fn doorway(&mut self) {
        let (left, door, right) = ([0.0, 3.0], [3.0, 4.5], [4.5, 8.0]);
        for (x, z) in [
            (left, [0.0, 2.0]),
            (right, [0.0, 2.0]),
            (left, [2.0, 3.0]),
            (door, [2.0, 3.0]),
            (right, [2.0, 3.0]),
        ] {
            self.wall_y(0.0, x, z, true, STONE);
        }
        let deep = [-0.5, 0.0];
        self.wall_x(3.0, deep, [0.0, 2.0], true, STONE);
        self.wall_x(4.5, deep, [0.0, 2.0], false, STONE);
        self.ceiling(door, deep, 2.0, STONE);
        let points = vec![
            [3.0, -0.5, 0.0],
            [4.5, -0.5, 0.0],
            [4.5, -0.5, 2.0],
            [3.0, -0.5, 2.0],
        ];
        self.structure.openings.push(Opening { points });
    }

    /// `count` bays of a wall half a unit thick, 3 high and facing +y, each
    /// 2 wide with a pilaster half a unit wide at its end, from `x` on.
    pub fn bays(&mut self, count: usize, x: f32, y: f32) {
        let high = [0.0, 3.0];
        for i in 0..count {
            let a = x + 2.5 * i as f32;
            let (b, c) = (a + 2.0, a + 2.5);
            self.wall_y(y, [a, b], high, true, STONE);
            self.wall_x(b, [y, y + 0.3], high, false, STONE);
            self.wall_y(y + 0.3, [b, c], high, true, STONE);
            self.wall_x(c, [y, y + 0.3], high, true, STONE);
            self.wall_y(y - 0.5, [a, c], high, false, STONE);
        }
    }

    /// A slab half a unit thick with its lowest corner at `x`, `y`, 0.
    pub fn slab(&mut self, x: f32, y: f32, [wide, deep]: [f32; 2]) {
        self.floor([x, x + wide], [y, y + deep], 0.5, STONE);
        self.ceiling([x, x + wide], [y, y + deep], 0.0, STONE);
    }

    /// Bays that go on from each other, and slabs that tile a floor of
    /// their size: what a room 10 by 7.5 and 3 high needs.
    pub fn plain_set(&mut self) {
        self.bays(4, 0.0, 50.0);
        self.slab(0.0, 100.0, [5.0, 2.5]);
        self.slab(20.0, 100.0, [2.5, 2.5]);
    }

    /// A wall facing +y whose top runs through `tops`, one every `step`
    /// along x.
    pub fn wall_to(&mut self, step: f32, tops: &[f32]) {
        for (i, z) in tops.windows(2).enumerate() {
            let (a, b) = (step * i as f32, step * (i + 1) as f32);
            self.quad(
                [[b, 0.0, 0.0], [a, 0.0, 0.0], [a, 0.0, z[0]], [b, 0.0, z[1]]],
                STONE,
            );
        }
    }

    pub fn library(&self) -> Library {
        Library::read(
            &STYLE,
            std::slice::from_ref(&self.structure),
            &Settings::default(),
        )
        .unwrap()
    }
}

/// The plain set with a doorway 1.5 by 2, more widths of wall and a flight
/// that climbs 3.5 over 7.
pub fn full_set() -> Library {
    let mut set = Sketch::new();
    set.plain_set();
    set.doorway();
    set.wall_y(80.0, [0.0, 1.0], [0.0, 3.0], true, STONE);
    let mut stairs = Sketch::new();
    stairs.structure.bsp = 1;
    stairs.steps(14);
    let both = [set.structure, stairs.structure];
    Library::read(&STYLE, &both, &Settings::default()).unwrap()
}

/// One room `wide` by `deep` from the origin, 3 high under a slab.
pub fn one_room(wide: f32, deep: f32) -> Plan {
    Plan::parse(&format!(
        "
version: 1
style: invented
seed: 7
outside: false
floors:
  - name: Ground floor
    height: 3.5
    rooms:
      - name: Hall
        outline: [[0, 0], [{wide}, 0], [{wide}, {deep}], [0, {deep}]]
"
    ))
    .unwrap()
}

/// The pieces of one drawing.
pub fn drawn(draw: impl FnOnce(&mut Sketch)) -> Library {
    let mut sketch = Sketch::new();
    draw(&mut sketch);
    sketch.library()
}

/// The sides and the top of a box, seen from outside.
pub fn box_faces(low: Vec3, high: Vec3) -> Vec<Stood> {
    let ring = [
        [low[0], low[1]],
        [high[0], low[1]],
        [high[0], high[1]],
        [low[0], high[1]],
    ];
    let up = |[x, y]: [f32; 2], z: f32| [x, y, z];
    let mut quads = vec![ring.map(|p| up(p, high[2]))];
    for i in 0..4 {
        let (a, b) = (ring[i], ring[(i + 1) % 4]);
        quads.push([up(a, low[2]), up(b, low[2]), up(b, high[2]), up(a, high[2])]);
    }
    quads
        .into_iter()
        .flat_map(|[a, b, c, d]| [[a, b, c], [a, c, d]])
        .collect()
}

/// A box standing in a building, put there for `closes`.
pub fn box_stand(needs: &[Need], low: Vec3, high: Vec3, closes: &str) -> Stand {
    let mut stand = Stand {
        module: 0,
        faces: box_faces(low, high),
        bounds: [low, high],
        role: Role::Wall,
        placed: Placed {
            module: ModuleId("invented.m0".into()),
            at: Transform::default(),
            closes: closes.into(),
            locked: false,
            lit: false,
        },
        on: Vec::new(),
    };
    stand.on = walls_of(needs, &stand);
    stand
}
