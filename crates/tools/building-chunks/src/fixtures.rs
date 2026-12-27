//! Invented buildings for the tests. Nothing here is from a disc.

use building_kit::Corner;
use building_kit::geom::{Vec3, cross, normalize, sub};

use structure_pack::recipe::{Kind, Leave, Recipe, State, Style};

use crate::mass::{Mass, Skin};
use crate::source::Source;

/// The length of one bay of [`hall`].
pub const BAY: f32 = 2.5;

/// Four corners, counter-clockwise from the side that shows.
pub fn quad(mass: &mut Mass, p: [Vec3; 4]) {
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
        mass.skins.push(Skin {
            corners: t.map(corner),
            material: 0,
            object: None,
        });
    }
}

/// A closed hall 6 deep and 3 high on the ground, from the origin along x.
/// Its front has `bays` bays: 2 of wall, then a pilaster 0.5 wide that
/// stands 0.3 out.
pub fn hall(bays: usize) -> Mass {
    let mut m = Mass::default();
    let (deep, high, out) = (6.0, 3.0, -0.3);
    let long = BAY * bays as f32;
    for i in 0..bays {
        let a = BAY * i as f32;
        let (b, c) = (a + 2.0, a + BAY);
        let front = |m: &mut Mass, x: [f32; 2], y: f32| {
            let [p, q] = x;
            quad(m, [[p, y, 0.0], [q, y, 0.0], [q, y, high], [p, y, high]]);
        };
        front(&mut m, [a, b], 0.0);
        front(&mut m, [b, c], out);
        quad(
            &mut m,
            [[b, 0.0, 0.0], [b, out, 0.0], [b, out, high], [b, 0.0, high]],
        );
        quad(
            &mut m,
            [[c, out, 0.0], [c, 0.0, 0.0], [c, 0.0, high], [c, out, high]],
        );
        quad(
            &mut m,
            [
                [b, out, high],
                [c, out, high],
                [c, 0.0, high],
                [b, 0.0, high],
            ],
        );
    }
    let (d, h, l) = (deep, high, long);
    quad(
        &mut m,
        [[0.0, d, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, h], [0.0, d, h]],
    );
    quad(&mut m, [[l, 0.0, 0.0], [l, d, 0.0], [l, d, h], [l, 0.0, h]]);
    quad(&mut m, [[l, d, 0.0], [0.0, d, 0.0], [0.0, d, h], [l, d, h]]);
    quad(&mut m, [[0.0, 0.0, h], [l, 0.0, h], [l, d, h], [0.0, d, h]]);
    m
}

/// A closed body 10 by 4 and 3 high from the origin, with two wings 3 wide on
/// its far side: one at x 0 that ends at y 12, one at x 7 that ends at 9.
pub fn comb() -> Mass {
    let mut m = Mass::default();
    let ring = [
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 9.0],
        [7.0, 9.0],
        [7.0, 4.0],
        [3.0, 4.0],
        [3.0, 12.0],
        [0.0, 12.0],
    ];
    let high = 3.0;
    for i in 0..ring.len() {
        let ([a, b], [c, d]) = (ring[i], ring[(i + 1) % ring.len()]);
        quad(
            &mut m,
            [[a, b, 0.0], [c, d, 0.0], [c, d, high], [a, b, high]],
        );
    }
    for ([a, b], [c, d]) in [
        ([0.0, 0.0], [10.0, 4.0]),
        ([0.0, 4.0], [3.0, 12.0]),
        ([7.0, 4.0], [10.0, 9.0]),
    ] {
        quad(
            &mut m,
            [[a, b, high], [c, b, high], [c, d, high], [a, d, high]],
        );
    }
    m
}

/// Steps up along x, each as high as `rises` says, 0.3 deep and 2 wide. The
/// last leads to a landing 3 deep when there is one.
pub fn flight(rises: &[f32], landing: bool) -> Mass {
    let mut m = Mass::default();
    let mut z = 0.0;
    for (i, rise) in rises.iter().enumerate() {
        let x = 0.3 * i as f32;
        let top = z + rise;
        quad(
            &mut m,
            [[x, 2.0, z], [x, 0.0, z], [x, 0.0, top], [x, 2.0, top]],
        );
        let deep = if landing && i + 1 == rises.len() {
            3.0
        } else {
            0.3
        };
        let far = x + deep;
        quad(
            &mut m,
            [
                [x, 0.0, top],
                [far, 0.0, top],
                [far, 2.0, top],
                [x, 2.0, top],
            ],
        );
        z = top;
    }
    m
}

/// A building as if it had been cut off a level.
pub fn source(key: &str, mass: Mass) -> Source {
    let recipe = Recipe {
        key: key.into(),
        name: key.into(),
        part_of: None,
        level: "invented".into(),
        bsp: 0,
        style: Style::Forerunner,
        kind: Kind::Building,
        state: State::Named,
        ground: 0.0,
        front: -90.0,
        keep_ground: false,
        placements: None,
        cut: Vec::new(),
        leave: Leave::default(),
        tags: Vec::new(),
        capped: false,
        close: Vec::new(),
        note: String::new(),
    };
    Source::of(recipe, mass, [0.0, -1.0], false)
}
