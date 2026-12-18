//! Ick brief bfe84520e83a (valley-landmarks, forerunner-architecture,
//! forerunner-terrain, articles only). The structure consumes a reserved
//! flight and lower door. Never move a tread to fit its silhouette.
use super::super::{Part, human, slab};
use super::{FLOOR, Kit, Layout, MASS, PANEL, SLOT, Section};
use crate::director::live::place::Environment;
use architecture::{LIGHT, TRIM};

// The station's cheeks and the basement walls: the generator panels, not
// the grey tech wall, whose vertical grain reads as streaks on a tall
// face. Its every face is this material (`Section::cut` maps only the
// wall and panel picks).
const WALL: &str = "starter/forerunner_tech";

mod architecture;
mod interior;
mod summits;

// The return stands less than one unit from the launch. Face the steep
// bank with a single battered wall, flared under the three slab bearings.
// The cap slopes into the slab underside. Its ends run into the sand
// more steeply than the fill, so the seaward end disappears below grade.
fn return_abutment(kit: &mut Kit, side: f32) {
    let mut wall = Section::default();
    super::blade(
        &mut wall,
        MASS,
        [-0.435, 0.05],
        [0.09, 0.],
        side,
        &[
            [34., -4.25],
            [76.5, -4.25],
            [76.5, -4.05],
            // Start the fall under the slab. At v=68 the inner edge
            // still bears on its underside and just clears the sand below.
            [67.8, -0.46],
            [46., -0.46],
            [34., -1.38],
        ],
    );
    for v in [48., 57., 66.] {
        super::blade(
            &mut wall,
            PANEL,
            [-0.58, 0.03],
            [0.07, 0.],
            side,
            &[
                [v - 0.95, -3.6],
                [v + 0.95, -3.6],
                [v + 0.6, -0.8],
                [v + 0.37, -0.49],
                [v - 0.37, -0.49],
                [v - 0.6, -0.8],
            ],
        );
    }
    wall.on_grade(kit, "return_abutment", [106., 0., 0.], [0., 0.8]);
}

// A convex solid swept from the ring `ring` along `run`: both ends are the
// ring, the sides parallelograms, so every face is flat whatever the
// direction. Points are local (u, v, z) with v towards the station side
// `s`; faces are wound outwards whichever way the ring turns.
fn sweep(section: &mut Section, mat: &str, s: f32, ring: &[[f32; 3]], run: [f32; 3]) {
    let at = |p: [f32; 3]| [p[0], s * p[1], p[2]];
    let low: Vec<[f32; 3]> = ring.iter().map(|&p| at(p)).collect();
    let high: Vec<[f32; 3]> = ring.iter().map(|&p| at([p[0] + run[0], p[1] + run[1], p[2] + run[2]])).collect();
    let n = low.len() as f32;
    let centre: [f32; 3] = std::array::from_fn(|k| {
        (low.iter().map(|p| p[k]).sum::<f32>() + high.iter().map(|p| p[k]).sum::<f32>()) / (2. * n)
    });
    let mut faces = Vec::new();
    let mut planes = Vec::new();
    let mut face = |mut ring: Vec<[f32; 3]>| {
        let mut w = [0f32; 3];
        for (p, q) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            w[0] += (p[1] - q[1]) * (p[2] + q[2]);
            w[1] += (p[2] - q[2]) * (p[0] + q[0]);
            w[2] += (p[0] - q[0]) * (p[1] + q[1]);
        }
        let len = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
        let mut nrm = w.map(|c| c / len);
        let p = ring[0];
        let out = (0..3).map(|k| nrm[k] * (p[k] - centre[k])).sum::<f32>();
        if out < 0. {
            ring.reverse();
            nrm = nrm.map(|c| -c);
        }
        planes.push([nrm[0], nrm[1], nrm[2], (0..3).map(|k| nrm[k] * p[k]).sum()]);
        faces.push(crate::director::site::Face { material: mat.into(), ring });
    };
    face(low.clone());
    face(high.clone());
    for i in 0..low.len() {
        let j = (i + 1) % low.len();
        face(vec![low[i], low[j], high[j], high[i]]);
    }
    section.0.push(crate::director::site::Hull { faces, planes });
}

// Retail Forerunner decks never end in a bare slab edge or a bare pier
// face. A canted skirt overhangs both walking edges with a trim band and a
// light line on its face; the pier ends carry an inset panel; two raked
// pylons stand off the far edge, lit above the deck so the station reads
// from the yard; light lines run under the soffit. The deck top, the beam
// and the cheeks keep their places, so the landing, the walk and both
// reaches are unchanged. The skirt hangs only 0.15 below the beam.
fn dress_station(kit: &mut Kit, s: f32, d: f32, x: f32, east: f32, rise: f32) {
    let mut fascia = Section::default();
    for sign in [-1., 1.] {
        let e = sign * d + 5.;
        fascia.cut(
            SLOT,
            [x - 12., x + 12.],
            s * sign,
            &[
                [e - 0.02, rise - 1.15],
                [e + 0.35, rise - 1.15],
                [e + 0.9, rise - 0.6],
                [e + 0.9, rise - 0.1],
                [e - 0.02, rise - 0.02],
            ],
        );
        fascia.cut(
            TRIM,
            [x - 11.8, x + 11.8],
            s * sign,
            &[[e + 0.88, rise - 0.36], [e + 0.95, rise - 0.36], [e + 0.95, rise - 0.15], [e + 0.88, rise - 0.15]],
        );
    }
    // An inset panel on each end of each cheek, its edges clear of the
    // cheek's raked inner face and its outer face.
    for a in [x - 8., x + east] {
        for sign in [-1., 1.] {
            let e = sign * d;
            let plate = [
                [e + 3.55, 0.4],
                [e + 4.75, 0.4],
                [e + 4.6, rise - 0.9],
                [e + 3.0, rise - 0.9],
            ];
            fascia.cut(PANEL, [a - 0.06, a + 0.02], s * sign, &plate);
            fascia.cut(PANEL, [a + 0.98, a + 1.06], s * sign, &plate);
        }
    }
    fascia.place(kit, "fascia", [0.; 3], 0.);
    // Two pylons off the far edge, raked in, their heads canted, rising
    // 3.7 above the deck. Their feet are buried.
    let e = d + 5.;
    let outer = |z: f32| e + 1.5 - 0.4 * (z + 3.) / (rise + 6.2);
    let mut pylons = Section::default();
    for u in [[x - 11.8, x - 10.4], [x + 10.4, x + 11.8]] {
        pylons.cut(
            SLOT,
            u,
            s,
            &[[e + 0.2, -3.], [e + 1.5, -3.], [outer(rise + 3.2), rise + 3.2], [e + 0.7, rise + 3.7], [e + 0.2, rise + 2.9]],
        );
    }
    pylons.place(kit, "pylons", [0.; 3], 0.);
    // Light lines under the soffit between the cheeks, up each cheek's
    // inner end, along both skirts and up both faces of each pylon: the
    // lamps that light the stores (game-render built_light, `Scene::glow`)
    // and that mark the station from the yard.
    let mut lamps = Section::default();
    for v in [d - 1.7, d + 1.3] {
        for u in [[x - 6.5, x - WELL - 0.2], [x + WELL + 0.2, x + east - 0.5]] {
            lamps.cut(
                LIGHT,
                u,
                s,
                &[[v, rise - 1.06], [v + 0.4, rise - 1.06], [v + 0.4, rise - 0.98], [v, rise - 0.98]],
            );
        }
    }
    for (a, b) in [(x - 7., x - 6.91), (x + east - 0.09, x + east)] {
        for sign in [-1., 1.] {
            let e = sign * d;
            lamps.cut(
                LIGHT,
                [a, b],
                s * sign,
                &[[e + 3.95, 0.8], [e + 4.15, 0.8], [e + 3.95, rise - 1.3], [e + 3.75, rise - 1.3]],
            );
        }
    }
    for sign in [-1., 1.] {
        let e = sign * d + 5.;
        lamps.cut(
            LIGHT,
            [x - 11., x + 11.],
            s * sign,
            &[[e + 0.88, rise - 0.56], [e + 0.94, rise - 0.56], [e + 0.94, rise - 0.44], [e + 0.88, rise - 0.44]],
        );
    }
    for [a, _] in [[x - 11.8, x - 10.4], [x + 10.4, x + 11.8]] {
        let (lo, hi) = (rise + 0.3, rise + 2.7);
        lamps.cut(LIGHT, [a + 0.45, a + 0.95], s, &[[e + 0.14, lo], [e + 0.22, lo], [e + 0.22, hi], [e + 0.14, hi]]);
        lamps.cut(
            LIGHT,
            [a + 0.45, a + 0.95],
            s,
            &[[outer(lo) - 0.02, lo], [outer(lo) + 0.05, lo], [outer(hi) + 0.05, hi], [outer(hi) - 0.02, hi]],
        );
    }
    lamps.place(kit, "lamps", [0.; 3], 0.);
}

/// Half the light well's length: the beam stops this far either side of the
/// stores' middle, and the ceiling there is the deck's underside.
const WELL: f32 = 1.2;

// The stores were one dark room under a flat soffit. Give it a Forerunner
// interior (encyclopedia: forerunner-architecture, forerunner-scale,
// forerunner-lighting, holograms; no reference card covers an interior
// yet). A run of prism ribs coffers the soffit; the beam breaks into a
// light well over the middle; a lit column under the well on the far side
// is the room's one focal point, framed by two pilasters with their
// capitals under the beam; trim inlays run in the floor; both doorways get
// trim jambs up the raked cheeks and a lintel. The long sides stay open:
// the sightline out. The stores' centreline (its spawns), the stores
// point and 2.15 of headroom stay clear.
fn furnish_stores(kit: &mut Kit, s: f32, d: f32, x: f32, east: f32, rise: f32) {
    let h = rise;
    // The stores floor's top (`stores_floor`: a slab whose top is at 0.03).
    let floor = 0.03;
    let mut fit = Section::default();
    let mut lamps = Section::default();
    // Coffer ribs: prisms hanging 0.3 under the soffit, across its flat.
    for u in [x - 5.6, x - 3.4, x + 3.4, x + 5.6] {
        if u + 0.25 > x + east {
            continue;
        }
        let ring = [[u - 0.25, d - 3., h - 0.98], [u + 0.25, d - 3., h - 0.98], [u + 0.1, d - 3., h - 1.3], [u - 0.1, d - 3., h - 1.3]];
        sweep(&mut fit, SLOT, s, &ring, [0., 6., 0.]);
    }
    // The well: a light panel let into the deck's underside, a trim frame
    // round its mouth on the beam's two cut ends.
    lamps.cut(LIGHT, [x - WELL + 0.3, x + WELL - 0.3], s, &[[d - 2.2, h - 0.48], [d + 2.2, h - 0.48], [d + 2.2, h - 0.4], [d - 2.2, h - 0.4]]);
    for u in [[x - WELL - 0.12, x - WELL + 0.02], [x + WELL - 0.02, x + WELL + 0.12]] {
        fit.cut(TRIM, u, s, &[[d - 3., h - 1.12], [d + 3., h - 1.12], [d + 3., h - 0.98], [d - 3., h - 0.98]]);
    }
    // The focal column on the far side, under the well: a light core
    // between two dark fins, floor to deck.
    let (a, b) = (d + 4.25, d + 4.95);
    lamps.cut(LIGHT, [x - 0.3, x + 0.3], s, &[[a + 0.15, floor], [b - 0.1, floor], [b - 0.1, h - 0.42], [a + 0.15, h - 0.42]]);
    for u in [[x - 0.62, x - 0.3], [x + 0.3, x + 0.62]] {
        fit.cut(SLOT, u, s, &[[a, 0.], [b, 0.], [b, h - 0.4], [a + 0.2, h - 0.4], [a, h - 0.7]]);
    }
    // Two pilasters on the far side framing the column, their heads under
    // the beam's chamfered edge, each with a trim capital.
    let beam = |v: f32| h - 1. + 0.4 * (v - 3.) / 2.;
    for u in [[x - 4.6, x - 4.0], [x + 2.9, x + 3.5]] {
        fit.cut(WALL, u, s, &[[d + 4.35, 0.], [d + 5., 0.], [d + 5., beam(5.) + 0.02], [d + 4.35, beam(4.35) + 0.02]]);
        let cap = [u[0] - 0.06, u[1] + 0.06];
        fit.cut(TRIM, cap, s, &[[d + 4.29, beam(4.29) - 0.25], [d + 5.0, beam(5.) - 0.25], [d + 5.0, beam(5.) + 0.01], [d + 4.29, beam(4.29) + 0.01]]);
    }
    // Floor inlays: a border either side of the spawns' line, a centimetre
    // proud, clear of the native navigation strip down the middle (its
    // support must be the one floor slab).
    let inlay = |v: f32, w: f32| [[v - w, floor - 0.01], [v + w, floor - 0.01], [v + w, floor + 0.01], [v - w, floor + 0.01]];
    for v in [d - 2.4, d + 2.4] {
        fit.cut(TRIM, [x - 6.5, x + east - 0.5], s, &inlay(v, 0.1));
    }
    // The doorways at either end between the cheeks: a trim jamb up each
    // cheek's raked inner face and a lintel under the beam.
    let inner = |z: f32| 3.4 - 0.8 * (z + 0.75) / (h + 0.35);
    let top = h - 1.2;
    for door in [[x - 8.05, x - 6.95], [x + east - 0.05, x + east + 1.05]] {
        fit.cut(TRIM, door, s, &[[d - 2.7, top], [d + 2.7, top], [d + 2.7, h - 0.98], [d - 2.7, h - 0.98]]);
        for sign in [-1., 1.] {
            let e = sign * d;
            let jamb = [door[0], door[0] + 0.3];
            let jamb2 = [door[1] - 0.3, door[1]];
            for j in [jamb, jamb2] {
                fit.cut(
                    TRIM,
                    j,
                    s * sign,
                    &[[e + inner(floor) - 0.06, floor], [e + inner(floor) + 0.04, floor], [e + inner(top) + 0.04, top], [e + inner(top) - 0.06, top]],
                );
            }
        }
    }
    fit.place(kit, "stores_fit", [0.; 3], 0.);
    lamps.place(kit, "stores_lamps", [0.; 3], 0.);
}

// The walk's flight is a long plain wedge: from the yard its side reads
// as one featureless wall. Rib both sides with raked buttresses, capped by
// a chamfer, each lit on its face, and run a trim band under both edges.
// Everything stays below the walking surface and outside its width, so
// the walk and its sight lines are unchanged.
fn dress_walk(kit: &mut Kit, s: f32, d: f32, [u0, u1]: [f32; 2], rise: f32) {
    let surface = |u: f32| rise * (u - u0) / (u1 - u0);
    let mut ribs = Section::default();
    let mut lamps = Section::default();
    let mut u = u0 + 4.;
    while u + 0.7 <= u1 - 1. {
        let top = surface(u) - 0.06;
        if top > -1. {
            for sign in [-1., 1.] {
                let e = sign * d + 2.5;
                ribs.cut(
                    SLOT,
                    [u, u + 0.7],
                    s * sign,
                    &[[e - 0.05, -3.], [e + 0.8, -3.], [e + 0.8, top - 0.9], [e + 0.3, top], [e - 0.05, top]],
                );
                lamps.cut(
                    LIGHT,
                    [u + 0.2, u + 0.5],
                    s * sign,
                    &[[e + 0.78, top - 1.7], [e + 0.84, top - 1.7], [e + 0.84, top - 1.05], [e + 0.78, top - 1.05]],
                );
            }
        }
        u += 6.;
    }
    let (a, b) = (u0 + 0.5, u1 - 0.5);
    for (lo, hi) in [(d - 2.62, d - 2.48), (d + 2.48, d + 2.62)] {
        let z = surface(a);
        let ring = [[a, lo, z - 0.4], [a, hi, z - 0.4], [a, hi, z - 0.06], [a, lo, z - 0.06]];
        sweep(&mut ribs, TRIM, s, &ring, [b - a, 0., surface(b) - z]);
    }
    ribs.place(kit, "walk_ribs", [0.; 3], 0.);
    lamps.place(kit, "walk_lamps", [0.; 3], 0.);
}

// The ridge undercroft's roof slab and its two walls (`station`, Ridge).
// The roof's top runs 7 to 12 and its soffit 3 to 9.2 over v 25 to 57.
const CROFT: [f32; 2] = [25., 57.];
fn croft_top(v: f32) -> f32 {
    7. + 5. * (v - CROFT[0]) / (CROFT[1] - CROFT[0])
}
fn croft_soffit(v: f32) -> f32 {
    3. + 6.2 * (v - CROFT[0]) / (CROFT[1] - CROFT[0])
}

// The undercroft read as a plain slab box. Its roof now carries a canted
// cornice overhanging both eaves and a raised, lit spine; a canted hood
// stands over the passage mouth facing the yard with a wide light band on
// its face; the walls carry inset panels and the passage light lines on
// its wall heads and soffit. The hood keeps 3 units over the mouth and
// nothing reaches more than a few centimetres into the passage.
fn dress_undercroft(kit: &mut Kit, s: f32) {
    let strip = |a: f32, b: f32, lo: f32, hi: f32, at: fn(f32) -> f32| {
        [[a, at(a) + lo], [b, at(b) + lo], [b, at(b) + hi], [a, at(a) + hi]]
    };
    let (a, b) = (CROFT[0] + 0.3, CROFT[1] - 0.3);
    let t = croft_top(a);
    let run = [0., b - a, croft_top(b) - t];
    let mut trim = Section::default();
    // The cornices, swept up the roof's slope: each leans out from the
    // eave and is chamfered at its head.
    for (eave, out) in [(151.02, -1.), (161.98, 1.)] {
        let ring = [
            [eave, a, t - 0.9],
            [eave + out * 0.6, a, t - 0.9],
            [eave + out * 1.0, a, t - 0.25],
            [eave + out * 0.5, a, t + 0.15],
            [eave, a, t + 0.15],
        ];
        sweep(&mut trim, TRIM, s, &ring, run);
    }
    // The spine, stepped up on the roof's crown.
    let spine = [[154.5, a, t - 0.05], [158.5, a, t - 0.05], [158.1, a, t + 0.7], [154.9, a, t + 0.7]];
    sweep(&mut trim, SLOT, s, &spine, run);
    for u in [[150.94, 151.02], [160.98, 161.06]] {
        trim.cut(
            PANEL,
            u,
            s,
            &[[27., -0.5], [55., -0.5], [55., croft_soffit(55.) - 0.6], [27., croft_soffit(27.) - 0.6]],
        );
    }
    // The hood over the mouth, across the roof's full width.
    trim.cut(
        SLOT,
        [150.6, 162.4],
        s,
        &[[25.2, 3.0], [25.2, 7.3], [24.4, 7.3], [22.4, 5.2], [22.4, 4.2], [23.4, 3.0]],
    );
    trim.place(kit, "undercroft_trim", [0.; 3], 0.);
    let mut lamps = Section::default();
    for (eave, out) in [(151.02, -1.), (161.98, 1.)] {
        let ring = [
            [eave + out * 0.05, a + 0.5, t - 0.96],
            [eave + out * 0.55, a + 0.5, t - 0.96],
            [eave + out * 0.55, a + 0.5, t - 0.88],
            [eave + out * 0.05, a + 0.5, t - 0.88],
        ];
        let lift = croft_top(a + 0.5) - t;
        let ring = ring.map(|[u, v, z]| [u, v, z + lift]);
        sweep(&mut lamps, LIGHT, s, &ring, [0., run[1] - 1., run[2] * (run[1] - 1.) / run[1]]);
    }
    let crest = [[156.2, a, t + 0.68], [156.8, a, t + 0.68], [156.8, a, t + 0.76], [156.2, a, t + 0.76]];
    sweep(&mut lamps, LIGHT, s, &crest, run);
    lamps.cut(LIGHT, [152.5, 160.5], s, &[[22.34, 4.35], [22.42, 4.35], [22.42, 5.05], [22.34, 5.05]]);
    for u in [[153., 153.05], [158.95, 159.]] {
        lamps.cut(LIGHT, u, s, &strip(26., 56., -0.35, -0.25, croft_soffit));
    }
    lamps.cut(LIGHT, [155.8, 156.2], s, &strip(26., 56., -0.06, 0.02, croft_soffit));
    lamps.place(kit, "undercroft_lamps", [0.; 3], 0.);
}

impl Layout {
    pub(in super::super) fn station(&self, kit: &mut Kit, env: Environment) -> Result<(), String> {
        let s = self.side();
        let d = env.offset() as f32;
        let (turn, floor, rise) = pathfind::incursion::profile(env.offset()).unwrap();
        let x = turn + 54.;
        let shape = self.design.shape.ok_or("missing environment controls")?;
        let relief = f32::from(shape[4]) / 255.;
        let span = f32::from(shape[0]) / 255.;
        let at = |u, v| [u, s * v];
        let slope = |u, v, z, a, b, h, width| Part::Ramp {
            from: [u, s * v, z],
            to: [a, s * b, h],
            width,
        };
        let mut local = Kit {
            origin: [self.x, 0., floor],
            prefix: kit.prefix.clone(),
            items: vec![],
        };
        local.add(
            "walk",
            FLOOR,
            vec![
                slope(turn + 6., d, 0., x - 12., d, rise, 5.),
                slab(at(x, d), [24., 10.], rise, 0.42),
            ],
        )?;
        dress_walk(&mut local, s, d, [turn + 6., x - 12.], rise);
        local.add(
            "stores_floor",
            FLOOR,
            vec![slab(at(x, d), [19., 11.], 0.03, 0.22)],
        )?;
        // Raked cheeks frame the lower door. The control and supply aisle
        // overlap in plan, with a clear opening across both levels.
        let mut shell = Section::default();
        // The east cheek sits beyond the reach of the lower pickup.
        let east = if env.is_coast() { 8. } else { 7. };
        for a in [x - 8., x + east] {
            for sign in [-1., 1.] {
                shell.cut(
                    WALL,
                    [a, a + 1.],
                    s * sign,
                    &[
                        [sign * d + 3.4, -0.75],
                        [sign * d + 5.0, -0.75],
                        [sign * d + 4.8, rise - 0.4],
                        [sign * d + 2.6, rise - 0.4],
                    ],
                );
            }
        }
        // The beam breaks over the middle of the stores: a light well up to
        // the deck's underside (`furnish_stores`).
        for u in [[x - 12., x - WELL], [x + WELL, x + 12.]] {
            shell.cut(
                SLOT,
                u,
                s,
                &[
                    [d - 5., rise - 0.4],
                    [d - 5., rise - 0.6],
                    [d - 3., rise - 1.],
                    [d + 3., rise - 1.],
                    [d + 5., rise - 0.6],
                    [d + 5., rise - 0.4],
                ],
            );
        }
        shell.place(&mut local, "bearing", [0.; 3], 0.);
        dress_station(&mut local, s, d, x, east, rise);
        furnish_stores(&mut local, s, d, x, east, rise);
        if !env.is_coast() {
            human::raised(&mut local, rise, |upper| {
                if env == Environment::Gorge {
                    human::radio_bench(upper, x - 1., s * (d + 0.25), s)
                } else {
                    human::radio_bench(upper, x - 4., s * d, s)
                }
            })?;
        }
        let landing = [x, s * d, rise];
        match env {
            Environment::Gorge => {
                let h = rise + 4. + 2. * relief;
                architecture::vault(&mut local, landing, h, span);
                interior::wall_complex(&mut local, landing, h, shape);
                // The stone lintels over the descending path have independent
                // ends so the sky reappears between them.
                let rock = self.bank_rock()?;
                for (i, u) in [12., 27.].into_iter().enumerate() {
                    let top = 14. + span * 4. - i as f32 * 3.;
                    let range = [s * u, s * (u + 9.)];
                    let range = [range[0].min(range[1]), range[0].max(range[1])];
                    local.longitudinal(
                        &format!("arch{i}"),
                        &rock,
                        range,
                        &[
                            [77., top - 2.],
                            [85., top - 4.],
                            [98., top - 4.],
                            [98., top + 3.],
                            [77., top + 1.],
                        ],
                    );
                    local.longitudinal(
                        &format!("buttress{i}"),
                        &rock,
                        range,
                        &[[93., -3.], [100., -3.], [98., top + 3.], [91., top - 1.]],
                    );
                }
                local.add(
                    "return",
                    FLOOR,
                    vec![
                        slab(at(160., 46.), [4., 4.], rise, 0.42),
                        slope(160., 44., rise, 160., 12., 4. - floor, 4.),
                    ],
                )?;
            }
            Environment::Island | Environment::Seafront => {
                architecture::relay(&mut local, landing, relief, span);
                interior::relic_temple(&mut local, landing, shape);
                local.add(
                    // Stand proud of the level sand bar so neither the pier
                    // nor the return plates share a draw plane with terrain.
                    "pier",
                    FLOOR,
                    vec![slab(at(122., 30.), [12., 36.], 0.03, 0.55)],
                )?;
                local.add(
                    "return",
                    FLOOR,
                    vec![
                        // The deck already reaches 61. Overlap at 56 puts
                        // the return face under the native landing cast.
                        slab(at(182., 64.5), [4., 7.], rise, 0.45),
                        slope(146., 66., 0., 180., 66., rise, 4.),
                        slab(at(126., 66.), [40., 4.], 0.03, 0.6),
                        slab(at(108., 57.), [4., 14.], 0.03, 0.6),
                        slab(at(111., 48.), [10., 4.], 0.03, 0.6),
                    ],
                )?;
                return_abutment(&mut local, s);
                for (i, a) in [110., 126., 142.].into_iter().enumerate() {
                    local.transverse(
                        &format!("pile{i}"),
                        MASS,
                        [a, a + 2.],
                        s,
                        &[[65., -10.], [67., -10.], [68., -0.55], [64., -0.55]],
                    );
                }
            }
            Environment::Ridge => {
                summits::gates(&mut local, s, d, rise, relief, span);
                local.add(
                    "return",
                    FLOOR,
                    vec![
                        slab(at(156., 59.), [4., 6.], rise, 0.42),
                        slope(156., 28., 0., 156., 56., rise, 4.),
                    ],
                )?;
                // Travel under the eastern shoulder and emerge below the
                // ridge. The western cave crosses the outbound dogleg.
                let mut basement = Section::default();
                basement.cut(
                    SLOT,
                    [151., 162.],
                    s,
                    &[[25., 3.], [57., 9.2], [57., 12.], [25., 7.]],
                );
                for a in [151., 159.] {
                    basement.cut(
                        WALL,
                        [a, a + 2.],
                        s,
                        &[[25., -3.], [57., -3.], [57., 10.], [25., 4.]],
                    );
                }
                basement.0.extend(super::super::landscape::overhang::ridge_cave(s, shape)?);
                basement.place(&mut local, "undercroft", [0.; 3], 0.);
                dress_undercroft(&mut local, s);
            }
        }
        kit.items.extend(local.items);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::live::place::{BED, COAST_LAUNCH, Design, Kind, Side};
    use crate::director::site::Hull;

    #[test]
    fn mirrored_return_abutment_bears_the_outer_corner_and_buries_both_ends() {
        let contains = |h: &Hull, [x, y, z]: [f32; 3]| {
            h.planes
                .iter()
                .all(|&[a, b, c, d]| a * x + b * y + c * z <= d + 0.002)
        };
        for env in [Environment::Island, Environment::Seafront] {
            for side in [Side::North, Side::South] {
                let layout = Layout::destination(
                    2,
                    Design {
                        kind: Kind::Shore,
                        environment: Some(env),
                        side,
                        shape: Some([128; 8]),
                        ..Design::default()
                    },
                );
                let mut kit = Kit {
                    prefix: "coast".into(),
                    origin: [layout.x, 0., BED],
                    items: vec![],
                };
                layout.station(&mut kit, env).unwrap();
                let wall = &kit
                    .items
                    .iter()
                    .find(|i| i.id == "coast.return_abutment:0")
                    .unwrap()
                    .hulls;
                let slabs: Vec<_> = kit
                    .items
                    .iter()
                    .filter(|i| i.id.starts_with("coast.return:"))
                    .flat_map(|i| &i.hulls)
                    .collect();
                assert_eq!(wall.len(), 4);
                for hull in wall {
                    assert_eq!(hull.planes.len(), hull.faces.len());
                    for &p in hull.faces.iter().flat_map(|f| &f.ring) {
                        let [x, y, z] = p;
                        let u = x - layout.x;
                        let v = y * layout.side();
                        assert!(contains(hull, p));
                        assert!(u > COAST_LAUNCH[1] && z < BED - 0.4);
                        if !(46. ..=68.).contains(&v) || z < 0.5 {
                            assert!(z < layout.ground_height(u, y) - 0.1);
                        }
                    }
                }
                let y = layout.side() * 63.;
                assert!(layout.ground_height(105.6, y) < 3.);
                assert!(contains(&wall[0], [layout.x + 105.6, y, 3.]));
                // Include the two end corners, where an overhang would
                // be visible from either direction on the beach.
                for i in 0..=44 {
                    let y = layout.side() * (46. + 0.5 * i as f32);
                    let p = [layout.x + 106.02, y, BED - 0.54];
                    assert!(contains(&wall[0], p));
                    assert!(slabs.iter().any(|h| contains(h, p)));
                }
            }
        }
    }

    #[test]
    fn every_station_deck_carries_a_trim_band_and_lamps_under_its_top() {
        for (env, kind) in [
            (Environment::Gorge, Kind::Freight),
            (Environment::Island, Kind::Shore),
            (Environment::Seafront, Kind::Shore),
            (Environment::Ridge, Kind::Landing),
        ] {
            for side in [Side::North, Side::South] {
                let layout = Layout::destination(
                    1,
                    Design {
                        environment: Some(env),
                        kind,
                        side,
                        shape: Some([128; 8]),
                        ..Design::default()
                    },
                );
                // Solving runs the walk, stores and landing checks.
                let place = layout.solve().unwrap_or_else(|e| panic!("{env:?} {side:?}: {e}"));
                let (_, floor, rise) = pathfind::incursion::profile(env.offset()).unwrap();
                let named = |name: &str| -> Vec<&Hull> {
                    place
                        .instances
                        .iter()
                        .filter(|i| i.id.contains(&format!(".{name}:")))
                        .flat_map(|i| &i.hulls)
                        .collect()
                };
                let (fascia, lamps, pylons) = (named("fascia"), named("lamps"), named("pylons"));
                assert!(fascia.iter().flat_map(|h| &h.faces).any(|f| f.material == TRIM), "{env:?}");
                assert!(fascia.iter().flat_map(|h| &h.faces).any(|f| f.material == PANEL), "{env:?}");
                assert_eq!(lamps.len(), 14, "{env:?}");
                assert_eq!(pylons.len(), 2, "{env:?}");
                assert!(lamps.iter().flat_map(|h| &h.faces).all(|f| f.material == LIGHT));
                let deck_top = floor + rise;
                for h in fascia.iter().chain(&lamps).chain(&pylons) {
                    assert_eq!(h.planes.len(), h.faces.len());
                    for p in h.faces.iter().flat_map(|f| &f.ring) {
                        // Above the deck top only off its far edge: a
                        // pylon or the light on it.
                        let v = p[1] * layout.side() - env.offset() as f32;
                        assert!(p[2] <= deck_top - 0.01 || v > 5.1, "{env:?}: {p:?} stands on the deck");
                    }
                }
                assert!(pylons.iter().flat_map(|h| &h.faces).flat_map(|f| &f.ring).any(|p| p[2] > deck_top + 3.));
                // The stores carry ribs, pilasters, trim and a lit focal
                // column, and keep the room's middle clear: no fitting
                // stands in the box over the spawns' line, under the ribs.
                let (fit, inside) = (named("stores_fit"), named("stores_lamps"));
                for m in [TRIM, SLOT, WALL] {
                    assert!(fit.iter().flat_map(|h| &h.faces).any(|f| f.material == m), "{env:?}: no {m}");
                }
                assert!(inside.iter().flat_map(|h| &h.faces).all(|f| f.material == LIGHT));
                let (turn, _, _) = pathfind::incursion::profile(env.offset()).unwrap();
                let east = if env.is_coast() { 8. } else { 7. };
                let x = turn + 54.;
                let solid = |p: [f32; 3]| {
                    fit.iter().chain(&inside).any(|h| h.planes.iter().all(|&[a, b, c, d]| a * p[0] + b * p[1] + c * p[2] <= d))
                };
                let mut u = x - 6.4;
                while u < x + east - 0.6 {
                    for v in [-3.0, -1.5, 0., 1.5, 3.0] {
                        for z in [0.4, 1.2, rise - 1.35] {
                            let p = [layout.x + u, layout.side() * (env.offset() as f32 + v), floor + z];
                            assert!(!solid(p), "{env:?}: {p:?} is inside a fitting");
                        }
                    }
                    u += 0.25;
                }
                for h in fit.iter().chain(&inside) {
                    for p in h.faces.iter().flat_map(|f| &f.ring) {
                        assert!(p[2] <= deck_top + 0.01, "{env:?}: {p:?}");
                        for &[a, b, c, d] in &h.planes {
                            assert!(a * p[0] + b * p[1] + c * p[2] <= d + 1e-3, "{p:?}");
                        }
                    }
                }
                // The upper hall is coffered (gorge gallery, coastal nave),
                // with no rib lower than 3.5 over the deck top, and the
                // nave's mouth is framed in trim. No new light.
                let upper = named(if env == Environment::Gorge { "wall_coffers" } else { "temple_coffers" });
                if env == Environment::Ridge {
                    assert!(upper.is_empty());
                } else {
                    assert!(upper.len() >= 3, "{env:?}: {}", upper.len());
                    assert_eq!(env != Environment::Gorge, upper.iter().flat_map(|h| &h.faces).any(|f| f.material == TRIM));
                    for h in &upper {
                        // A jamb stands on the deck against a parapet;
                        // everything else is overhead.
                        let jamb = h.faces.iter().flat_map(|f| &f.ring).any(|p| p[2] < deck_top + 3.5);
                        for p in h.faces.iter().flat_map(|f| &f.ring) {
                            let v = p[1] * layout.side() - env.offset() as f32;
                            assert!(!jamb || v.abs() >= 3.99, "{env:?}: {p:?} hangs into the hall");
                            for &[a, b, c, d] in &h.planes {
                                assert!(a * p[0] + b * p[1] + c * p[2] <= d + 1e-3, "{p:?}");
                            }
                        }
                        assert!(h.faces.iter().all(|f| f.material != LIGHT));
                    }
                }
                // The flight's ribs and lights stand outside its width and
                // under its surface, on both sides.
                let (turn, _, _) = pathfind::incursion::profile(env.offset()).unwrap();
                let (u0, u1) = (turn + 6., turn + 42.);
                let (ribs, walk_lamps) = (named("walk_ribs"), named("walk_lamps"));
                assert!(ribs.len() >= 10 && walk_lamps.len() >= 8, "{env:?}: {} {}", ribs.len(), walk_lamps.len());
                assert!(ribs.iter().flat_map(|h| &h.faces).any(|f| f.material == TRIM));
                assert!(walk_lamps.iter().flat_map(|h| &h.faces).all(|f| f.material == LIGHT));
                for h in ribs.iter().chain(&walk_lamps) {
                    for p in h.faces.iter().flat_map(|f| &f.ring) {
                        let u = p[0] - layout.x;
                        let v = p[1] * layout.side() - env.offset() as f32;
                        let surface = floor + rise * ((u - u0) / (u1 - u0)).clamp(0., 1.);
                        assert!(v.abs() >= 2.44, "{env:?}: {p:?} inside the flight");
                        assert!(p[2] <= surface - 0.05, "{env:?}: {p:?} above the flight");
                    }
                    for p in h.faces.iter().flat_map(|f| &f.ring) {
                        for &[a, b, c, d] in &h.planes {
                            assert!(a * p[0] + b * p[1] + c * p[2] <= d + 1e-3, "{p:?}");
                        }
                    }
                }
                let croft = (named("undercroft_trim"), named("undercroft_lamps"));
                if env == Environment::Ridge {
                    assert!(croft.0.iter().flat_map(|h| &h.faces).any(|f| f.material == TRIM));
                    assert_eq!(croft.1.len(), 7);
                    assert!(croft.1.iter().flat_map(|h| &h.faces).all(|f| f.material == LIGHT));
                    // The swept pieces are closed convex solids with
                    // outward faces: every corner is inside every plane.
                    for h in croft.0.iter().chain(&croft.1) {
                        assert_eq!(h.planes.len(), h.faces.len());
                        for p in h.faces.iter().flat_map(|f| &f.ring) {
                            for &[a, b, c, d] in &h.planes {
                                assert!(a * p[0] + b * p[1] + c * p[2] <= d + 1e-3, "{p:?}");
                            }
                        }
                    }
                } else {
                    assert!(croft.0.is_empty() && croft.1.is_empty());
                }
            }
        }
    }
}
