//! Natural cover and fractured beds along the drive. Each fragment
//! lands on the same half-unit surface sent to the game.

use super::{Kind, Kit, Layout, MAX_INDEX, Opening, Patch, site};
use crate::director::live::place::{Environment, Exit};
use crate::director::{templates, terrain::Ground};
use forge_shapes::noise::Stream;
use std::f32::consts::TAU;

mod causeway;
mod cove;
mod gorge;
mod island;
pub(super) mod overhang;
mod shorefront;
mod strand;
pub(in crate::director::live::place) use shorefront::fragment;

/// Split stone. All rings use the same irregular angles, so the sides
/// between the broad waist and each narrower end stay planar. Shear the
/// whole solid to give a sloping fracture plane and an off-centre crown.
fn shard(rng: &mut Stream, width: f32, height: f32) -> [[[f32; 3]; 6]; 3] {
    let (sin, cos) = (rng.unit() * TAU).sin_cos();
    let depth = width * rng.range(0.49, 0.89);
    let lean = rng.range(-0.16, 0.16);
    let tilt = rng.range(-0.31, 0.31);
    let points: [_; 6] =
        std::array::from_fn(|i| ((i as f32 + rng.signed() * 0.21) * (TAU / 6.)).sin_cos());
    let ring = |r: f32, h: f32| {
        points.map(|(v, u)| {
            let x = width * (r * u + h * lean);
            let y = depth * r * v;
            [
                x * cos - y * sin,
                x * sin + y * cos,
                height * (h + r * (tilt * u + 0.14 * v)),
            ]
        })
    };
    let base = ring(0.75, -0.68);
    let waist = ring(1., 0.11);
    let cap = ring(rng.range(0.28, 0.68), 0.94);
    [base, waist, cap]
}

// Every terrain triangle under the toe uses lattice vertices inside this
// outward-rounded rectangle. The highest point of the inclined toe plane
// is a corner. Translate the entire ring to keep the sides planar.
fn bury_toe(ground: &Ground, at: [f32; 3], toe: &mut [[f32; 3]; 6]) -> Result<(), String> {
    seat_toe(ground, at, toe, 0.)
}

// As `bury_toe`, but sink the toe's highest corner a tenth of the rock's
// height below the lowest ground, and at least half a unit, so a tall
// rock is seated in the ground rather than set down on it.
fn seat_toe(
    ground: &Ground,
    at: [f32; 3],
    toe: &mut [[f32; 3]; 6],
    height: f32,
) -> Result<(), String> {
    let mut lo = ground.size;
    let mut hi = [0usize; 2];
    let mut top = f32::NEG_INFINITY;
    for p in toe.iter() {
        for i in 0..2 {
            let t = (at[i] + p[i] - ground.at[i]) / ground.step;
            if !(0.0..=(ground.size[i] - 1) as f32).contains(&t) {
                return Err(format!("cliff toe beyond terrain at {at:?}"));
            }
            lo[i] = lo[i].min(t.floor() as usize);
            hi[i] = hi[i].max(t.ceil() as usize);
        }
        top = top.max(at[2] + p[2]);
    }
    let mut floor = f32::INFINITY;
    for y in lo[1]..=hi[1] {
        let row = y * ground.size[0];
        for z in &ground.z[row + lo[0]..=row + hi[0]] {
            floor = floor.min(z.ok_or_else(|| format!("missing terrain below cliff at {at:?}"))?);
        }
    }
    let drop = (top - floor + (0.1 * height).max(0.5)).max(0.);
    for p in toe {
        p[2] -= drop;
    }
    Ok(())
}

// The full shelf footprint belongs to the buried toe. Above it the
// fracture recedes into the bank towards the high end of the bed.
fn ledge(
    rng: &mut Stream,
    ground: &Ground,
    at: [f32; 3],
    span: f32,
    rise: f32,
    mat: &str,
) -> Result<site::Hull, String> {
    ledge_crowned(rng, ground, at, span, rise, mat, [0.17, 0.39])
}

// A cliff rib's ledge keeps a broad tilted crest: a bench, not a cone.
fn bench(
    rng: &mut Stream,
    ground: &Ground,
    at: [f32; 3],
    span: f32,
    rise: f32,
    mat: &str,
) -> Result<site::Hull, String> {
    ledge_crowned(rng, ground, at, span, rise, mat, [0.36, 0.58])
}

fn ledge_crowned(
    rng: &mut Stream,
    ground: &Ground,
    at: [f32; 3],
    span: f32,
    rise: f32,
    mat: &str,
    [narrow, broad]: [f32; 2],
) -> Result<site::Hull, String> {
    let side = at[1].signum();
    let skew = rng.range(-0.18, 0.18);
    let dip = rng.range(-0.15, 0.15);
    let lean = rng.range(-0.16, 0.16);
    let points: [_; 6] = std::array::from_fn(|i| {
        let angle = (i as f32 + rng.signed() * 0.16) * (TAU / 6.);
        angle.sin_cos()
    });
    let reach = rng.range(0.66, 0.87);
    let crown = rng.range(narrow, broad);
    // Shrink about one eccentric point inside the hexagon. The closest
    // possible edge is cos(1.32 * pi/6) from the centre, beyond this pivot.
    // Every section thus stays inside the same projected route clearance.
    let strike = dip.signum();
    let ring = |r: f32, z: f32| {
        points.map(|(v, u)| {
            let along = r * u + (1. - r) * strike * 0.48;
            let across = r * v + (1. - r) * side * 0.4;
            [
                span * (along + reach * lean),
                span * (0.51 * across + skew * along - side * reach * 0.14),
                z + span.min(rise) * r * ((dip + strike * 0.23) * u + side * 0.24 * v),
            ]
        })
    };
    let mut toe = ring(1., -0.5 * rise);
    seat_toe(ground, at, &mut toe, 1.5 * rise)?;
    let shoulder = ring(0.79, rise * (2. * reach - 1.));
    let crest = ring(crown, rise);
    Ok(loft(at, [toe, shoulder, crest], mat))
}

// Shore. Studio reference.brief (articles only, no approved cards):
// fa28600575a19f7908b07d0fd20d34785f1f7c20e8eb029efd6fc08009c440f7
// forerunner-terrain, valley-landmarks
// 401960e4a47290f06ab65e4cb7e35a3df834a0670df2ebfeaa778d2949e83ff2
// forerunner-architecture, forerunner-scale
//
// The same joint direction runs through the headland and its broken
// shelves. Keep a broad sloping top, with a steep scarp below the worn
// edge. Eleven draws, as for both shard and ledge.
fn shore_bed(
    rng: &mut Stream,
    ground: &Ground,
    at: [f32; 3],
    span: f32,
    rise: f32,
    mat: &str,
) -> Result<site::Hull, String> {
    joint(rng, ground, at, span, rise, mat, Profile::Shelf)
}

#[derive(Clone, Copy)]
enum Profile {
    Shelf,
    Crest,
}

fn joint(
    rng: &mut Stream,
    ground: &Ground,
    at: [f32; 3],
    span: f32,
    rise: f32,
    mat: &str,
    profile: Profile,
) -> Result<site::Hull, String> {
    let side = at[1].signum();
    let strike = side * rng.range(0.08, 0.19);
    let depth = rng.range(0.32, 0.44);
    let dip = rng.range(-0.2, 0.08);
    // Keep the strike, footprint and random stream intact. The exposed
    // crest loses most of its width above a much lower break in slope.
    let (shoulder, lip) = match profile {
        Profile::Shelf => (0.94, rng.range(0.61, 0.84)),
        Profile::Crest => (0.8, rng.range(0.22, 0.38)),
    };
    let points: [_; 6] =
        std::array::from_fn(|i| ((i as f32 + 0.24 + rng.signed() * 0.15) * (TAU / 6.)).sin_cos());
    let crown = match profile {
        Profile::Shelf => rng.range(0.61, 0.83),
        Profile::Crest => rng.range(0.14, 0.32),
    };
    // Contract towards an interior point on the high side. Applying the
    // dip to all three sections keeps the joint faces planar after burial.
    let ring = |r: f32, h: f32| {
        points.map(|(v, u)| {
            let x = r * u - (1. - r) * 0.34;
            let y = r * v + (1. - r) * side * 0.42;
            [
                span * x,
                span * (depth * y + strike * x),
                rise * (h + dip * x + side * 0.19 * y),
            ]
        })
    };
    let mut toe = ring(1., -0.22);
    seat_toe(ground, at, &mut toe, 1.22 * rise)?;
    Ok(loft(at, [toe, ring(shoulder, lip), ring(crown, 1.)], mat))
}

// Matching convex rings, wound outwards at the last section.
fn loft<const N: usize, const M: usize>(
    at: [f32; 3],
    rings: [[[f32; 3]; N]; M],
    mat: &str,
) -> site::Hull {
    let mut faces = Vec::with_capacity(2 + N * (M - 1));
    let mut planes = Vec::with_capacity(faces.capacity());
    let mut face = |mut ring: Vec<[f32; 3]>| {
        // Compute the normal before translating into the distant slots.
        let p = ring[0];
        let delta = |q: [f32; 3]| [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
        let [a, b, c] = delta(ring[1]);
        let [d, e, f] = delta(ring[2]);
        let n = [b * f - c * e, c * d - a * f, a * e - b * d];
        let len = n[0].hypot(n[1]).hypot(n[2]);
        let [x, y, z] = n.map(|v| v / len);
        for q in &mut ring {
            *q = std::array::from_fn(|i| q[i] + at[i]);
        }
        let [u, v, w] = ring[0];
        planes.push([x, y, z, x * u + y * v + z * w]);
        faces.push(site::Face {
            ring,
            material: mat.into(),
        });
    };
    face(rings[0].into_iter().rev().collect());
    face(rings[M - 1].to_vec());
    for pair in rings.windows(2) {
        let (low, high) = (&pair[0], &pair[1]);
        for i in 0..N {
            let j = (i + 1) % N;
            face(vec![low[i], low[j], high[j], high[i]]);
        }
    }
    site::Hull { faces, planes }
}

// One buried mechanism in the north wall of the opening canyon. Both
// exposures follow a single 30-degree cut. The tooth of rock at x=118
// hides the missing section. Only the upper end retains its inner rail.
fn buried_arc() -> Vec<site::Hull> {
    // Counterclockwise in the cliff elevation, extruded towards the road.
    // Heights are offsets from the bottom edge of the dark channel.
    fn cut<const N: usize>(mat: &str, front: f32, back: f32, profile: [[f32; 2]; N]) -> site::Hull {
        let rings =
            [back, front].map(|y| profile.map(|[x, h]| [x, y, 28. + (x - 98.) / 3_f32.sqrt() + h]));
        loft([0.; 3], rings, mat)
    }
    // Both broken ends expose the same dark bed. Keep the lip and surviving
    // rail in the shell finish so only the recessed cut separates the faces.
    const CORE: &str = "starter/forerunner_metal";
    const SHELL: &str = "starter/forerunner_wall";
    vec![
        // The lower end disappears into the talus behind the lookout.
        cut(
            CORE,
            52.,
            72.,
            [[74., -8.], [114., -8.], [111., 8.], [74., 8.]],
        ),
        cut(
            SHELL,
            47.6,
            66.,
            [[77., -13.], [115., -13.], [112., 0.], [77., 0.]],
        ),
        cut(
            SHELL,
            47.,
            65.,
            [[71., 7.], [110., 7.], [107., 12.], [71., 12.]],
        ),
        // The far bank has sheared away below the channel. Its buried
        // root reaches back into the ridge. The lip projects over the
        // shadow slot, exposing its stepped end on the return drive.
        cut(
            CORE,
            52.,
            82.,
            [[123., -24.], [148., -32.], [154., 9.], [123., 9.]],
        ),
        cut(
            SHELL,
            48.,
            74.,
            [
                [121., -27.],
                [146., -35.],
                [156., -8.],
                [152., 0.],
                [125., 0.],
            ],
        ),
        cut(
            SHELL,
            47.,
            71.,
            [[126., 7.], [151., 7.], [147., 13.], [130., 13.]],
        ),
        cut(
            SHELL,
            51.1,
            52.4,
            [[128., 5.4], [147., 5.4], [146.5, 6.2], [128., 6.2]],
        ),
    ]
}

impl Layout {
    // The veranda, rock arches, road cuts and tall ribs expose the same
    // warm stone as the terrain's rock layer on every route. The pale,
    // cold starter/covenant_rock the ridge and opening used to take
    // clashed with the tan strata beside it (look-7 tour, 2026-12-18).
    pub(super) fn bank_rock(&self) -> Result<String, String> {
        templates::roles_for("incursion").resolve(self.rock_roles()[0])
    }

    // The outcrops' earth and cliff stone: the biome's, so Delta's
    // granite never meets Coagulation's red sandstone.
    pub(super) fn rock_roles(&self) -> [&'static str; 2] {
        match self.design.biome {
            Some(crate::director::live::place::Biome::Delta) => ["role:delta.rock", "role:delta.cliff"],
            None => ["role:ground.rock", "role:cliff.rock"],
        }
    }

    // Local u, signed setback, half-length and rise. Leave breaks between
    // overlapping runs of cliff. Positive is the station side, negative
    // the far shore. Keep tall stone off the pier's line to the horizon.
    fn walls(&self) -> &'static [(f32, f32, f32, f32)] {
        if self.index == 0 {
            return &[
                (18., 29., 12., 13.),
                (40., 38., 16., 17.),
                (53., 63., 17., 24.),
                (81., 56., 17., 10.),
                (118., 53., 14., 21.),
                (130., 73., 13., 14.),
                (22., -34., 18., 9.),
                (52., -41., 14., 18.),
                (66., -53., 12., 12.),
                (87., -72., 19., 28.),
                (88., -50., 11., 9.),
                (112., -46., 15., 13.),
                (126., -38., 10., 9.),
            ];
        }
        match self.design.kind {
            Kind::Freight => &[
                (34., 35., 13., 21.),
                (52., 63., 16., 16.),
                (85., 64., 13., 13.),
                (109., 64., 17., 18.),
                (130., 69., 19., 31.),
                (151., 61., 14., 12.),
                (160., 23., 9., 14.),
                (35., -50., 16., 15.),
                (69., -69., 19., 30.),
                (86., -61., 14., 19.),
                (102., -63., 16., 13.),
                (142., -62., 15., 16.),
                (158., -64., 18., 23.),
            ],
            Kind::Shore => &[
                (32., 42., 14., 10.),
                (54., 64., 18., 19.),
                (81., 59., 12., 12.),
                (98., 65., 14., 21.),
                (122., 71., 19., 27.),
                (139., 61., 14., 15.),
                (158., 46., 10., 9.),
                (159., 24., 10., 8.),
                (34., -51., 16., 22.),
                (58., -64., 16., 10.),
                (76., -73., 10., 6.),
                (148., -71., 12., 13.),
                (164., -54., 15., 19.),
            ],
            Kind::Landing => &[
                (32., 49., 18., 7.),
                (65., 66., 20., 9.),
                (105., 63., 16., 11.),
                (133., 64., 18., 15.),
                (154., 72., 20., 23.),
                (163., 22., 8., 6.),
                (30., -62., 17., 27.),
                (55., -63., 16., 16.),
                (73., -68., 19., 12.),
                (117., -66., 19., 7.),
                (145., -62., 15., 6.),
            ],
        }
    }

    pub(super) fn rocks(&self, kit: &mut Kit, patches: &[Patch]) -> Result<(), String> {
        let left = if self.index == 0 { -32. } else { self.x };
        let width = ((self.x + self.len - left) * 2.) as usize + 1;
        let mut ground = Ground {
            at: [left, -96.],
            size: [width, 385],
            step: 0.5,
            z: vec![None; width * 385],
        };
        // Only the mainland participates in the cliff-foot height raster.
        for p in patches.iter().filter(|p| (-3..3).contains(&p.at[1])) {
            let x = (p.at[0] * 32 - left as i32) as usize * 2;
            let y = (p.at[1] * 32 + 96) as usize * 2;
            for j in 0..=64 {
                for i in 0..=64 {
                    ground.z[(y + j) * width + x + i] = Some(p.z(i, j));
                }
            }
        }

        if self.design.environment == Some(Environment::Gorge) {
            gorge::dress(self, kit, &ground)?;
        }
        if let Some(env) = self.design.environment.filter(|env| env.is_coast()) {
            shorefront::dress(self, kit, &ground)?;
            strand::dress(self, kit, &ground)?;
            if env == Environment::Island {
                island::dress(self, kit, patches)?;
                if self.design.shape.is_some_and(crate::director::live::place::ground::peninsula) {
                    causeway::dress(self, kit)?;
                }
            }
        }
        let shore = self.index != 0 && self.design.kind == Kind::Shore;
        let mut parts = Vec::new();
        let mut strand = 0..0;
        if self.index == 0 {
            // Leave the crest open on the lookout side. The lower wash
            // runs between successive tongues of rock and the centre fin.
            match self.opening() {
                Some(Opening::Facility | Opening::Terrace) => {}
                Some(Opening::Beach) => {
                    parts.extend([(-9., -21., 4.), (11., -25., 3.3)]);
                    strand = 0..parts.len();
                }
                _ => parts.extend([(-8., -15., 4.3), (6., 13.6, 5.1), (8., -11., 3.3)]),
            }
            parts.extend([
                (30., -12., 3.5),
                (32., 14., 4.),
                (46., 37., 5.9),
                (57., -4., 5.6),
                (61., 31., 4.3),
                (73., -38., 4.5),
                (80., 15., 2.9),
                (92., -17., 4.8),
                (102., -39., 3.2),
                (108., -37., 4.2),
            ]);
            // A wide line over the beach crest runs out along y=29. Seat
            // the whole cluster beyond it, including its little inside toe.
            if self.opening() == Some(Opening::Beach) {
                parts.push((115., 35., 5.2));
            } else {
                parts.push((116., 31., 5.2));
            }
            parts.extend([
                (127., -28.5, 5.4),
                (135., 17., 3.8),
                (144., -35., 5.7),
            ]);
        } else {
            // Bind the shoulders to the chosen switchback rather than a
            // fixed axis. Mirroring the base also mirrors its approach.
            let s = self.side();
            for (u, dir, size) in [
                (23., -1., 3.5),
                (29., 1., 3.9),
                (46., -1., 5.1),
                (47., 1., 4.5),
            ] {
                let a = self.line(u, false)[1] * s;
                let b = self.line(u, true)[1] * s;
                let outside = if dir > 0. { a.max(b) } else { a.min(b) };
                parts.push((u, (outside + dir * 12.) * s, size));
            }
            // Keep the yard, ramp, pier and arrival volumes untouched.
            // The loose line at the water's edge follows the strand.
            let far = match self.design.kind {
                Kind::Freight => &[(63., 58., 4.3), (100., 54., 5.5), (131., 58., 4.)][..],
                // Two interlocking runs taper into the inlet. Leave a
                // detached reef and a long bare reach opposite the pier.
                Kind::Shore => &[
                    (61., 55., 10.),
                    (72., 52., 7.),
                    (93., 55., 5.2),
                    (141., 54., 8.5),
                    (153., 56., 11.),
                ][..],
                Kind::Landing => &[(72., 55., 5.2), (118., 55., 5.7)][..],
            };
            if shore {
                strand = parts.len()..parts.len() + far.len();
            }
            for &(u, v, size) in far {
                parts.push((u, -s * v, size));
            }
            if self.design.environment.is_none() {
            parts.push((71., s * 56., 5.4));
            parts.push((149., s * 39., 4.5));
            }
            // Two low ends leave room to enter or leave the sheltered
            // recess in both directions, on foot or in a vehicle.
            parts.push((152., s * 10., 2.4));
            parts.push((168., s * 11., 3.3));
            parts.push((169., -s * 33., 5.2));
            if self.index == MAX_INDEX && self.design.environment.is_none() {
                parts.push((190., s * 24., 3.7));
                parts.push((217., -s * 24., 5.));
            }
        }
        let mut rng = Stream::new(2103 + self.index);
        let roles = templates::roles_for("incursion");
        let [earth, sandstone] = self.rock_roles();
        let (earth, sandstone) = (roles.resolve(earth)?, roles.resolve(sandstone)?);
        if let (Some(Opening::Beach), Some(shape)) = (self.opening(), self.design.shape) {
            cove::dress(kit, &ground, shape, &sandstone, &earth)?;
        }
        let cap = self.bank_rock()?;
        let anchor = |u: f32, y: f32| {
            let x = self.x + u;
            ground
                .sample(x, y)
                .map(|z| [x, y, z])
                .ok_or_else(|| format!("outcrop beyond terrain at {x},{y}"))
        };
        for (i, (u, y, size)) in parts.into_iter().enumerate() {
            let rise = size * rng.range(0.42, 0.76);
            // Each fragment lands independently on the actual collision
            // surface, including where a cluster straddles two shelves.
            let mut hulls = Vec::new();
            let drift = rng.range(-0.12, 0.12);
            let beach = strand.contains(&i);
            let fragments = if beach {
                // A joint along the waterline, its broken step and a thin
                // fan of warmer sediment feathering into the beach.
                [
                    (0., 0., 0.91, 0.55, &sandstone),
                    (0.54, -0.19 + drift, 0.66, 0.33, &sandstone),
                    (-0.12 + drift, -0.49, 0.82, 0.085, &earth),
                ]
            } else {
                [
                    (0., 0., 0.48, 1., &sandstone),
                    (0.37, -0.2 + drift, 0.32, 0.67, &earth),
                    (0.07 + drift, -0.48, 0.19, 0.19, &earth),
                ]
            };
            for (dx, dy, width, height, mat) in fragments {
                let at = anchor(u + size * dx, y + y.signum() * size * dy)?;
                hulls.push(if beach {
                    shore_bed(&mut rng, &ground, at, width * size, height * rise, mat)?
                } else {
                    // Seat every shard: on a slope its base ring would
                    // otherwise stand clear of the low side.
                    let mut rings = shard(&mut rng, width * size, height * rise);
                    seat_toe(&ground, at, &mut rings[0], 1.62 * height * rise)?;
                    loft(at, rings, mat)
                });
            }
            // Replace the wash cluster after drawing its fragments. Every
            // other outcrop keeps its stream and the hull count stays fixed.
            if self.index != 0 && self.design.kind == Kind::Freight && u == 47.
                && let Some(shape) = self.design.shape
                && shape[7] < 170
            {
                let wall = anchor(u, y)?;
                kit.items.push(site::Instance {
                    id: format!("{}.overhang:0", kit.prefix),
                    hulls: overhang::wash(wall, shape, &sandstone, &cap),
                });
            } else {
                kit.items.push(site::Instance {
                    id: format!("{}.stone:{i}", kit.prefix),
                    hulls,
                });
            }
        }
        // A deep rib, its lower spur and the taller backing stone.
        // The exit cheeks enclose the gallery approaches.
        let end = self.len;
        let cheeks = [
            (end - 86., 31., 11., 12.),
            (end - 73., 41., 14., 18.),
            (end - 49., 59., 18., 15.),
            (end - 32., 75., 14., 20.),
            (end - 80., -33., 12., 17.),
            (end - 58., -54., 18., 11.),
            (end - 40., -65., 16., 24.),
        ];
        let walls = self.walls();
        for (i, &(u, v, span, rise)) in walls.iter().chain(&cheeks).enumerate() {
            if self.design.environment.is_some() && v > 0. && (65. ..=206.).contains(&u) {
                continue;
            }
            // The cliff bank is fixed north. Only the exit cheeks mirror
            // with the gate. Leave the opposite horizon open over water.
            let opening = self.opening().filter(|_| i < walls.len());
            if v < 0. && matches!(opening, Some(Opening::Beach | Opening::Terrace)) {
                continue;
            }
            let y = if opening.is_some() {
                v
            } else {
                self.side() * v
            };
            let s = y.signum();
            let alpine = matches!(opening, Some(Opening::Alpine));
            let rise = if i >= walls.len() && self.index != MAX_INDEX
                && self.design.exit == Exit::Pass
                && let Some(kind) = self.design.environment
            {
                // Continue the station's beds over the bend, leaving the
                // inside rib high to screen the approaching drive. Keep the
                // toes, hull count and random stream fixed for the return.
                rise * match kind {
                    Environment::Island | Environment::Seafront if v > 0. => 0.42,
                    Environment::Gorge if v < 0. => 1.24,
                    Environment::Ridge if v > 0. => 1.36,
                    _ => 1.,
                }
            } else if let (Some(Opening::Alpine), Some(shape)) = (opening, self.design.shape) {
                rise * (1.25 + 0.55 * f32::from(shape[3]) / 255.)
            } else if i < walls.len()
                && let Some((weight, target)) = self.vista(u, v)
            {
                // Follow the same shelf as the terrain. Shorten the
                // existing ribs in a cleft without widening their toes
                // or changing the sequence of rocks at the exit.
                let scale = (target / 36.).clamp(0.35, 1.15);
                rise * (1. + weight * (scale - 1.))
            } else {
                rise
            };
            // The sandstone has horizontal bedding that repeats visibly
            // on tall ribs. Keep it on low outcrops and the shore apron.
            let tall = self.design.shape.is_some() && rise > 8.;
            let mat = if alpine || tall || v.abs() >= 65. {
                &cap
            } else {
                &sandstone
            };
            let main = anchor(u, y)?;
            let foot = anchor(u - span * 0.19, y - s * span * 0.32)?;
            let back = anchor(u + span * 0.53, y + s * span * 0.24)?;
            let hulls = if self.design.environment.is_some_and(|kind| {
                (kind == Environment::Gorge && self.design.kind == Kind::Freight)
                    || (kind.is_coast() && shore)
            }) && u < 65. && v > 0.
            {
                // The western bluff drops through the entire height of a
                // cliff rib. Seat each bed on its own step down to the pool
                // so the exposed end broadens at the foot of the wall.
                let (middle, low, bed) = if v > 50. {
                    // This face exposes a whole vertical section. The
                    // sandstone bands repeat up its full height.
                    (
                        anchor(u + 0.72 * span, y - 3. * s)?,
                        anchor(u + span, y + 3. * s)?,
                        &earth,
                    )
                } else {
                    (back, foot, &sandstone)
                };
                vec![
                    shore_bed(&mut rng, &ground, main, span, rise * 0.52, bed)?,
                    shore_bed(&mut rng, &ground, middle, span * 0.64, rise * 0.45, bed)?,
                    shore_bed(&mut rng, &ground, low, span * 0.51, rise * 0.30, &earth)?,
                ]
            } else if i >= walls.len() && y < 0. && self.opening() == Some(Opening::Beach)
                && let Some(shape) = self.design.shape
            {
                // Studio briefs bfe84520e83a / 6bdfd9ea182e. From the
                // cove these exit cheeks overlap in profile. Raise one
                // ridge above the saddle and taper away on both sides.
                let divide = 161. + 14. * f32::from(shape[4]) / 255.;
                let peak = (1. - (u - divide).abs() / 23.).max(0.);
                let relief = rise.min(span * 0.76);
                let mut crest = |at, scale, height, mat: &str| {
                    joint(&mut rng, &ground, at, span * scale, relief * height, mat, Profile::Crest)
                };
                vec![
                    crest(main, 1., 0.39 + 0.57 * peak, &sandstone)?,
                    crest(foot, 0.83, 0.20, &earth)?,
                    crest(back, 0.68, 0.36 + 0.27 * peak, &sandstone)?,
                ]
            } else if self.opening() == Some(Opening::Beach) {
                // A headland weathered into broad beds, including at the
                // mouth of the pass. Keep the highest bed back from the
                // strand. Isolated vertical shards hide the next valley.
                let relief = rise.min(span * 0.76);
                vec![
                    shore_bed(&mut rng, &ground, main, span, relief * 0.62, &sandstone)?,
                    shore_bed(&mut rng, &ground, foot, span * 0.83, relief * 0.26, &earth)?,
                    shore_bed(&mut rng, &ground, back, span * 0.68, relief, &sandstone)?,
                ]
            } else if shore && v < 0. && i < walls.len() {
                vec![
                    shore_bed(&mut rng, &ground, main, span, rise * 0.68, &sandstone)?,
                    shore_bed(
                        &mut rng,
                        &ground,
                        foot,
                        span * 0.83,
                        rise * 0.23,
                        &sandstone,
                    )?,
                    shore_bed(&mut rng, &ground, back, span * 0.59, rise, mat)?,
                ]
            } else {
                // A rib, its lower spur and a backing mass that steps up
                // behind them. The backing is a broad block no taller than
                // the rib, so no column of bedded stone stands proud of the
                // cliff.
                let rib = bench(&mut rng, &ground, main, span, rise, mat)?;
                let spur = bench(&mut rng, &ground, foot, span * 0.83, rise * 0.48, mat)?;
                let mut block = shard(&mut rng, span * 0.68, rise * 0.92);
                seat_toe(&ground, back, &mut block[0], 1.5 * rise)?;
                vec![rib, spur, loft(back, block, mat)]
            };
            kit.items.push(site::Instance {
                id: format!("{}.wall:{i}", kit.prefix),
                hulls,
            });
        }
        if self.index == 0 && !matches!(self.opening(), Some(Opening::Beach | Opening::Alpine)) {
            kit.items.push(site::Instance {
                id: format!("{}.buried_arc:0", kit.prefix),
                hulls: buried_arc(),
            });
        }
        Ok(())
    }
}

#[test]
fn buried_arc_reserves_dark_metal_for_the_recessed_channel() {
    let arc = buried_arc();
    assert_eq!(arc.len(), 7);
    let mut cores = 0;
    for hull in arc {
        let front = &hull.faces[1].ring;
        let finish = if front.iter().all(|p| p[1] == 52.) {
            cores += 1;
            "starter/forerunner_metal"
        } else {
            "starter/forerunner_wall"
        };
        assert!(hull.faces.iter().all(|face| face.material == finish));
    }
    assert_eq!(cores, 2);
}

#[test]
fn cliff_toe_covers_dips_inside_and_between_corners() {
    let mut ground = Ground {
        at: [240., -62.],
        size: [9, 9],
        step: 0.5,
        z: vec![Some(12.); 81],
    };
    let at = [242., -60., 12.];
    // First the centre, then the midpoint of the southern edge.
    for low in [4 + 4 * 9, 4 + 9] {
        ground.z[low] = Some(3.);
        let mut toe = [
            [-1., -1.5],
            [1., -1.5],
            [1.5, 0.],
            [1., 1.5],
            [-1., 1.5],
            [-1.5, 0.],
        ]
        .map(|[x, y]| [x, y, x - 2.]);
        let original = toe;
        bury_toe(&ground, at, &mut toe).unwrap();
        for (p, q) in toe.iter().zip(original) {
            assert_eq!(p[..2], q[..2]);
            assert!(at[2] + p[2] <= 2.5);
            assert_eq!(p[2] - q[2], toe[0][2] - original[0][2]);
        }
        ground.z[low] = Some(12.);
    }
}

#[test]
fn fractured_faces_match_their_collision_even_in_the_last_slot() {
    let mut rng = Stream::new(313);
    let ground = Ground {
        at: [1180., -100.],
        size: [2, 3],
        step: 100.,
        z: [6., 30., 38., 60., 8., 45.].map(Some).to_vec(),
    };
    for _ in 0..64 {
        let radius = rng.range(0.35, 9.2);
        let rise = rng.range(0.15, 28.);
        let rock = loft([1240., -76., 48.], shard(&mut rng, radius, rise), "stone");
        let mut next = rng.clone();
        let ribs = [
            ledge(&mut rng, &ground, [1220., 62., 35.], 20., 6., "stone").unwrap(),
            ledge(&mut rng, &ground, [1220., -70., 42.], 12., 31., "stone").unwrap(),
            shore_bed(&mut rng, &ground, [1220., 62., 35.], 16., 22., "stone").unwrap(),
            shore_bed(&mut rng, &ground, [1220., -70., 42.], 5., 0.19, "stone").unwrap(),
            joint(&mut rng, &ground, [1220., -70., 42.], 16., 12., "stone", Profile::Crest).unwrap(),
        ];
        for rib in &ribs {
            for &[x, y, z] in &rib.faces[0].ring {
                assert!(z <= ground.sample(x, y).unwrap() - 0.49);
            }
            // Eleven draws per rib keep the next wall's seed sequence intact.
            for _ in 0..11 {
                next.next_u32();
            }
        }
        assert_eq!(next.next_u32(), rng.clone().next_u32());
        for hull in std::iter::once(rock).chain(ribs) {
            assert_eq!(hull.planes.len(), hull.faces.len());
            for (face, &[a, b, c, d]) in hull.faces.iter().zip(&hull.planes) {
                let distance = |&[x, y, z]: &[f32; 3]| a * x + b * y + c * z - d;
                assert!(face.ring.iter().all(|p| distance(p).abs() < 0.002));
                assert!(
                    hull.faces
                        .iter()
                        .flat_map(|f| &f.ring)
                        .all(|p| distance(p) < 0.002)
                );
            }
        }
    }
}

#[test]
fn cove_upper_bend_leaves_space_to_recover_after_the_crest() {
    use crate::director::live::place::{Approach, Design, Scale, Side};
    use pathfind::incursion::intersects;

    // Seated drive, seed 4080944140. Follow the wide line down from the
    // crest, then leave room to steer back in before the exit cheek.
    let shape = [159, 183, 137, 141, 79, 140, 164, 199];
    for side in [Side::North, Side::South] {
        let layout = Layout::start(Design {
            approach: Approach::Switchback,
            exit: Exit::Pass,
            kind: Kind::Shore,
            scale: Scale::Wide,
            shape: Some(shape),
            side,
            ..Design::default()
        });
        let place = layout.solve().unwrap();
        let cluster = place
            .instances
            .iter()
            .find(|p| p.id == "live.0.stone:12")
            .unwrap();
        assert_eq!(cluster.hulls.len(), 3);
        for hull in &cluster.hulls {
            for &[x, y, z] in &hull.faces[0].ring {
                assert!(z < layout.ground_height(x, y));
            }
        }
        let stall = [117.58, 27.62, 4.52];
        let line = [
            (106.68, 29.31),
            (112.09, 29.11),
            (116.58, 28.85),
            (stall[0], stall[1]),
            (123., 24.),
        ]
        .map(|(x, y)| [x, y, layout.ground_height(x, y)]);
        for item in &place.instances {
            for hull in &item.hulls {
                assert!(!intersects(&hull.planes, stall, stall, 0., 2.5, 1.5), "{}", item.id);
                for pair in line.windows(2) {
                    assert!(
                        !intersects(&hull.planes, pair[0], pair[1], 0., 2.5, 1.5),
                        "{} at {pair:?}", item.id
                    );
                }
            }
        }
    }
}

#[test]
fn cove_exit_crests_taper_and_break_the_skyline_from_the_wash() {
    use crate::director::live::place::{Approach, Design, Scale, Side};

    let cove = [161, 132, 44, 111, 65, 153, 25, 211];
    for (side, shape) in [(Side::North, cove), (Side::South, [0; 8]), (Side::North, [255; 8])] {
        let layout = Layout::start(Design {
            approach: Approach::Switchback,
            exit: Exit::Pass,
            kind: Kind::Shore,
            scale: Scale::Wide,
            shape: Some(shape),
            side,
            ..Design::default()
        });
        // Also checks all collision planes and both drives past the cheeks.
        let place = layout.solve().unwrap();
        let walls = layout.walls().len();
        let mut peaks = Vec::new();
        for i in walls..walls + 7 {
            let id = format!("live.0.wall:{i}");
            let cheek = place.instances.iter().find(|p| p.id == id).unwrap();
            assert_eq!(cheek.hulls.len(), 3);
            for h in &cheek.hulls {
                let toe = &h.faces[0].ring;
                let crown = &h.faces[1].ring;
                let width = |ring: &[[f32; 3]]| {
                    let xs = ring.iter().map(|p| p[0]);
                    xs.clone().fold(f32::NEG_INFINITY, f32::max) - xs.fold(f32::INFINITY, f32::min)
                };
                let ratio = width(crown) / width(toe);
                if toe[0][1] > 0. {
                    assert!(ratio > 0.6, "inland shelf changed on {id}");
                    continue;
                }
                assert!(ratio < 0.33, "wide cap on {id}");
                // Elevation above the horizon at the beach camera.
                let slope = crown.iter().map(|&[x, y, z]| (z - 1.25) / (x - 41.).hypot(y + 51.));
                peaks.push(slope.fold(f32::NEG_INFINITY, f32::max));
            }
        }
        assert_eq!(peaks.len(), if side == Side::North { 9 } else { 12 });
        if shape == cove {
            peaks.sort_by(|a, b| b.total_cmp(a));
            assert!(peaks[0] - peaks[1] > 0.04, "level row of caps: {peaks:?}");
        }
    }
}

#[test]
fn shore_shelves_leave_bare_strand_across_the_pier() {
    use crate::director::live::place::{Approach, Design, Scale, Side};
    for (index, side, scale, approach) in [
        (1, Side::North, Scale::Wide, Approach::Split),
        (MAX_INDEX, Side::South, Scale::Compact, Approach::Switchback),
    ] {
        let layout = Layout::destination(
            index,
            Design {
                kind: Kind::Shore,
                side,
                scale,
                approach,
                ..Design::default()
            },
        );
        // solve also checks both drives, the walk and the native corridor.
        let place = layout.solve().unwrap();
        let rocks: Vec<_> = place
            .instances
            .iter()
            .filter(|item| item.id.contains(".stone:") || item.id.contains(".wall:"))
            .collect();
        assert_eq!(rocks.len(), if index == MAX_INDEX { 36 } else { 34 });
        assert!(rocks.iter().all(|item| item.hulls.len() == 3));
        for i in 4..=8 {
            let id = format!("live.{index}.stone:{i}");
            let shelf = rocks.iter().find(|item| item.id == id).unwrap();
            let crest = &shelf.hulls[0].faces[1].ring;
            let west = crest.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
            let east = crest.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
            assert!(east - west > 4., "pinched crest on {id}");
            for h in &shelf.hulls {
                for &[x, y, _] in &h.faces[0].ring {
                    let u = x - layout.x;
                    assert!(-layout.side() * y > 42.);
                    assert!(if i <= 6 { u < 101. } else { u > 131. });
                }
            }
        }
    }
}

#[test]
fn cliffs_fit_their_slot_and_leave_the_station_and_pier_clear() {
    use crate::director::live::place::{BED, CANYON, Design, Scale, Side};
    let canyon = Layout {
        index: 0,
        x: 0.,
        len: CANYON,
        design: Design::default(),
    };
    let destinations = [Kind::Freight, Kind::Shore, Kind::Landing].map(|kind| {
        Layout::destination(
            MAX_INDEX,
            Design {
                kind,
                scale: Scale::Wide,
                side: Side::South,
                ..Design::default()
            },
        )
    });
    for layout in std::iter::once(canyon).chain(destinations) {
        let mut kit = Kit {
            prefix: "terrain".into(),
            origin: [layout.x, 0., BED],
            items: Vec::new(),
        };
        layout.rocks(&mut kit, &layout.ground().unwrap()).unwrap();
        let hulls: usize = kit.items.iter().map(|item| item.hulls.len()).sum();
        let arc = usize::from(layout.index == 0);
        assert!(kit.items.len() <= 37 + arc && hulls <= 111 + 7 * arc);
        let relics = kit.items.iter().filter(|i| i.id == "terrain.buried_arc:0");
        assert_eq!(relics.clone().count(), arc);
        for relic in relics {
            for hull in &relic.hulls {
                for (face, &[a, b, c, d]) in hull.faces.iter().zip(&hull.planes) {
                    let distance = |&[x, y, z]: &[f32; 3]| a * x + b * y + c * z - d;
                    assert!(
                        face.ring
                            .iter()
                            .all(|p| p[1] > 46. && distance(p).abs() < 0.002)
                    );
                    assert!(
                        hull.faces
                            .iter()
                            .flat_map(|f| &f.ring)
                            .all(|p| distance(p) < 0.002)
                    );
                }
            }
        }
        for item in &kit.items {
            assert!((1..=site::MAX_HULLS).contains(&item.hulls.len()));
            if !item.id.starts_with("terrain.wall:") {
                continue;
            }
            for hull in &item.hulls {
                let mut west = f32::INFINITY;
                let mut east = f32::NEG_INFINITY;
                let mut setback = f32::INFINITY;
                for &[x, y, z] in hull.faces.iter().flat_map(|face| &face.ring) {
                    let u = x - layout.x;
                    assert!((0.0..=layout.len).contains(&u));
                    assert!(y.abs() < 96. && (-32.0..160.).contains(&z));
                    west = west.min(u);
                    east = east.max(u);
                    setback = setback.min(y.abs());
                }
                if layout.index != 0 && east >= 54. && west <= 145. {
                    assert!(setback > 48., "cliff reaches yard at {west}..{east}");
                }
            }
        }
    }
}

// The look-7 tour (2026-12-18) found pale, cold rock hulls beside the warm
// terrain strata on the ridge and in the opening. Every opening and every
// environment's rock hulls now use the terrain's own rock roles.
#[test]
fn rock_hulls_use_the_terrain_rock_on_every_route() {
    use crate::director::live::{creative, place};
    let roles = templates::roles_for("incursion");
    let rock = [
        roles.resolve("role:ground.rock").unwrap(),
        roles.resolve("role:cliff.rock").unwrap(),
    ];
    let mut places = Vec::new();
    for seed in [7, 11, 123, 4242] {
        places.push(creative::opening(seed).unwrap().0);
    }
    for (index, environment, kind) in [
        (1, Environment::Ridge, place::Kind::Landing),
        (4, Environment::Ridge, place::Kind::Landing),
        (2, Environment::Gorge, place::Kind::Freight),
        (3, Environment::Seafront, place::Kind::Shore),
    ] {
        for scale in [place::Scale::Compact, place::Scale::Wide] {
            let design = place::Design {
                environment: Some(environment),
                kind,
                scale,
                shape: Some([128; 8]),
                ..Default::default()
            };
            places.push(place::build(index, &design).unwrap());
        }
    }
    let mut stone = 0;
    for place in &places {
        for item in &place.instances {
            for face in item.hulls.iter().flat_map(|h| &h.faces) {
                assert_ne!(face.material, "starter/covenant_rock", "{}", item.id);
                stone += usize::from(rock.contains(&face.material));
            }
        }
    }
    assert!(stone > 1000, "{stone} rock faces");
}
