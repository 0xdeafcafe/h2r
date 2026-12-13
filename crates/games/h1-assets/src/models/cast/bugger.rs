//! Original Yanme'e for the no-donor import. Studio model brief
//! a280bd0c4a2c1cd2b3ef7479ca38846c28d74d6aa7d461d5f3a8dfcfc88eb887
//! (index e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855).
//! Article `yanmee`, no approved cards. Dimensions below are thousandths
//! of a world unit, +X forward, +Y left, +Z up, relative to the bind joints.

use super::{Material, Point, Rig, Triangle};
use Material::{Accent, Bone, Dark, Eye, Hide, Metal, Mouth, Rank, Trim, Wing};
use std::f32::consts::TAU;

type V = [f32; 3];
const X: V = [1., 0., 0.];
const Y: V = [0., 1., 0.];
const Z: V = [0., 0., 1.];

fn add(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] + b[i])
}
fn scale(a: V, s: f32) -> V {
    a.map(|v| v * s)
}
fn sub(a: V, b: V) -> V {
    add(a, scale(b, -1.))
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross([a, b, c]: V, [x, y, z]: V) -> V {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}
fn unit(a: V) -> V {
    scale(a, dot(a, a).sqrt().recip())
}

/// A point in the design with its own attachment. Moving the point does
/// not slide the attachment along the bone (important on overlapping plates).
#[derive(Clone, Copy)]
struct Pin {
    p: V,
    nodes: [i16; 2],
    weight: f32,
}

fn joint(rig: &Rig, name: &str) -> Pin {
    let i = rig
        .names
        .iter()
        .position(|s| s == name)
        .unwrap_or_else(|| panic!("bugger rig missing {name}"));
    Pin {
        p: scale(rig.positions[i], 1000.),
        nodes: [i as i16; 2],
        weight: 1.,
    }
}

impl Pin {
    fn offset(self, d: V) -> Self {
        Self {
            p: add(self.p, d),
            ..self
        }
    }

    fn toward(self, end: Self, t: f32) -> Self {
        self.offset(scale(sub(end.p, self.p), t))
    }

    fn blend(self, other: Self, fraction: f32) -> Self {
        Self {
            nodes: [self.nodes[0], other.nodes[0]],
            weight: 1. - fraction,
            ..self
        }
    }

    fn ring(self, width: f32, depth: f32) -> Ring {
        Ring {
            center: self,
            width,
            depth,
        }
    }

    fn at(self, d: V, width: f32, depth: f32) -> Ring {
        self.offset(d).ring(width, depth)
    }

    fn point(self, uv: [f32; 2]) -> Point {
        Point {
            pos: scale(self.p, 0.001),
            nodes: self.nodes,
            weight: self.weight,
            uv,
        }
    }
}

struct Ring {
    center: Pin,
    width: f32,
    depth: f32,
}

#[derive(Default)]
struct Mesh(Vec<Triangle>);

impl Mesh {
    fn tri(&mut self, material: Material, a: Point, b: Point, c: Point) {
        self.0.push(Triangle {
            material,
            vertices: [a, b, c],
        });
    }

    /// Closed sections, in travel order. Transport the short axis through
    /// bends to keep the texture seam on the same side of a hooked talon.
    /// A zero-radius end is a single fan apex. Blunt ends get planar UVs.
    fn loft(&mut self, mat: Material, sides: usize, across: V, rings: &[Ring]) {
        let last = rings.len() - 1;
        let dir = |i: usize| unit(sub(rings[i + 1].center.p, rings[i].center.p));
        let mut u = across;
        let mut prev = Vec::with_capacity(sides + 1);
        let mut row = Vec::with_capacity(sides + 1);
        for (i, r) in rings.iter().enumerate() {
            let axis = if i == 0 {
                dir(0)
            } else if i == last {
                dir(i - 1)
            } else {
                unit(add(dir(i - 1), dir(i)))
            };
            let v = unit(cross(axis, u));
            u = cross(v, axis);
            let rim = |j: usize| {
                let a = TAU * (j % sides) as f32 / sides as f32;
                let (s, c) = a.sin_cos();
                let p = r
                    .center
                    .offset(add(scale(u, c * r.width), scale(v, s * r.depth)));
                (p, [0.5 + 0.5 * c, 0.5 + 0.5 * s])
            };
            row.clear();
            for j in 0..=sides {
                row.push(
                    rim(j)
                        .0
                        .point([j as f32 / sides as f32, i as f32 / last as f32]),
                );
            }
            for j in 0..sides {
                if i > 0 {
                    if rings[i - 1].width > 0. {
                        self.tri(mat, prev[j], prev[j + 1], row[j]);
                    }
                    if r.width > 0. {
                        self.tri(mat, row[j], prev[j + 1], row[j + 1]);
                    }
                }
                if (i == 0 || i == last) && r.width > 0. {
                    let cap = |k| {
                        let (p, uv) = rim(k);
                        p.point(uv)
                    };
                    let mid = r.center.point([0.5, 0.5]);
                    if i == 0 {
                        self.tri(mat, mid, cap(j + 1), cap(j));
                    } else {
                        self.tri(mat, mid, cap(j), cap(j + 1));
                    }
                }
            }
            std::mem::swap(&mut prev, &mut row);
        }
    }

    fn spur(&mut self, mat: Material, base: Pin, bend: Pin, tip: Pin, radius: f32) {
        let d = unit(sub(bend.p, base.p));
        let across = if d[2].abs() < 0.8 { Z } else { X };
        self.loft(
            mat,
            5,
            across,
            &[
                base.ring(radius, radius * 0.8),
                bend.ring(radius * 0.58, radius * 0.42),
                tip.ring(0., 0.),
            ],
        );
    }
}

/// The supplied model has a single body/base section, including the wings.
pub(super) fn build(rig: &Rig, region: &str, permutation: &str) -> Vec<Triangle> {
    if (region, permutation) != ("body", "base") {
        return Vec::new();
    }
    let mut mesh = Mesh::default();
    let pelvis = joint(rig, "pelvis");
    let torso = joint(rig, "torso");
    let neck = joint(rig, "neck");
    let head = joint(rig, "head");
    trunk(&mut mesh, pelvis, torso, joint(rig, "tail"));
    mask(&mut mesh, torso, neck, head);
    for (prefix, s) in [("l_", 1.), ("r_", -1.)] {
        let side = |name: &str| joint(rig, &format!("{prefix}{name}"));
        face(&mut mesh, s, head, side("ant"));
        harness(&mut mesh, s, torso, side("upperarm"));
        flight(&mut mesh, s, torso, side("wing"), side("wing_shell"));
        arm(
            &mut mesh,
            s,
            torso,
            side("upperarm"),
            side("forearm"),
            side("hand"),
        );
        leg(
            &mut mesh,
            s,
            pelvis,
            [
                side("hip_joint"),
                side("thigh"),
                side("shin"),
                side("foot"),
                side("claw"),
            ],
        );
        hind_leg(&mut mesh, s, pelvis, side("hind_thigh"), side("hind_leg"));
    }
    mesh.0
}

// The thorax leans far forward in bind. Work along its keel and dorsal
// normal so breast plates, collar and shoulder straps follow the same arc.
fn chest(t: Pin, along: f32, left: f32, dorsal: f32) -> Pin {
    t.offset([
        0.823 * along - 0.568 * dorsal,
        left,
        0.568 * along + 0.823 * dorsal,
    ])
}

fn trunk(m: &mut Mesh, p: Pin, t: Pin, tail: Pin) {
    // A narrow petiole between the two masses. The hip sockets are on
    // the lower mass, including the rear pair well behind the tail pivot.
    m.loft(
        Dark,
        10,
        Y,
        &[
            p.at([-105., 0., -42.], 0., 0.),
            p.at([-82., 0., -39.], 41., 31.),
            p.at([-42., 0., -38.], 53., 43.),
            p.at([5., 0., -33.], 54., 50.),
            p.at([42., 0., -22.], 35., 32.),
            p.at([58., 0., -14.], 0., 0.),
        ],
    );
    m.loft(
        Hide,
        12,
        Y,
        &[
            chest(p, -43., 0., 0.).ring(27., 26.),
            chest(p.blend(t, 0.25), -14., 0., 0.).ring(42., 37.),
            chest(t.blend(p, 0.32), 20., 0., 0.).ring(46., 43.),
            chest(t, 61., 0., 0.).ring(67., 62.),
            chest(t, 107., 0., 0.).ring(81., 68.),
            chest(t, 142., 0., 0.).ring(74., 58.),
            chest(t, 170., 0., 0.).ring(45., 38.),
            chest(t, 182., 0., 0.).ring(0., 0.),
        ],
    );
    // Nested pale sternites climb out of the dark flexure.
    for (a, d, w) in [
        (14., 37., 32.),
        (40., 48., 41.),
        (69., 57., 48.),
        (100., 62., 51.),
    ] {
        let s = if a < 20. { t.blend(p, 0.35) } else { t };
        m.loft(
            Bone,
            8,
            Y,
            &[
                chest(s, a - 24., 0., -d + 3.).ring(0., 0.),
                chest(s, a - 7., 0., -d).ring(w * 0.86, 12.),
                chest(s, a + 10., 0., -d - 3.).ring(w, 15.),
                chest(s, a + 22., 0., -d - 5.).ring(w * 0.68, 6.),
            ],
        );
    }
    // Abdomen bends down at the end. Each tergite has a high overlapping
    // lip and narrows to a point along the dorsal midline.
    m.loft(
        Dark,
        9,
        Y,
        &[
            tail.blend(p, 0.65).ring(32., 34.),
            tail.at([-51., 0., -3.], 43., 38.),
            tail.at([-102., 0., -17.], 32., 30.),
            tail.at([-144., 0., -43.], 0., 0.),
        ],
    );
    for (x, z, w) in [
        (-28., 3., 54.),
        (-62., -1., 51.),
        (-94., -10., 40.),
        (-120., -23., 28.),
    ] {
        let b = tail.offset([x, 0., z]);
        m.loft(
            Hide,
            9,
            Y,
            &[
                b.at([19., 0., 2.], w * 0.80, w * 0.69),
                b.ring(w, w * 0.92),
                b.at([-21., 0., -3.], w * 0.90, w * 0.80),
                b.at([-39., 0., -7.], 0., 0.),
            ],
        );
    }
    m.spur(
        Hide,
        tail.offset([-124., 0., -27.]),
        tail.offset([-154., 0., -48.]),
        tail.offset([-166., 0., -79.]),
        17.,
    );
    // A forked metallic collar around the throat, with a recessed lamp.
    m.loft(
        Metal,
        8,
        Y,
        &[
            chest(t, 37., 0., -59.).ring(0., 0.),
            chest(t, 98., 0., -74.).ring(20., 11.),
            chest(t, 133., 0., -66.).ring(35., 15.),
            chest(t, 159., 0., -42.).ring(19., 8.),
        ],
    );
    m.loft(
        Trim,
        6,
        Y,
        &[
            chest(t, 76., 0., -82.).ring(0., 0.),
            chest(t, 115., 0., -83.).ring(13., 5.),
            chest(t, 134., 0., -79.).ring(0., 0.),
        ],
    );
    m.loft(
        Accent,
        6,
        Y,
        &[
            chest(t, 92., 0., -87.).ring(0., 0.),
            chest(t, 115., 0., -88.).ring(5., 2.5),
            chest(t, 124., 0., -85.).ring(0., 0.),
        ],
    );
}

fn harness(m: &mut Mesh, s: f32, t: Pin, shoulder: Pin) {
    let c = |a, y: f32, d| chest(t, a, s * y, d);
    // Swept wishbone from the breast clasp around the shoulder socket.
    m.loft(
        Metal,
        7,
        X,
        &[
            c(109., 9., -69.).ring(14., 9.),
            c(126., 46., -58.).ring(19., 11.),
            c(137., 70., -30.).ring(24., 13.),
            c(130., 77., 7.).ring(20., 12.),
            c(119., 59., 43.).ring(16., 12.),
            c(102., 26., 62.).ring(13., 8.),
        ],
    );
    m.loft(
        Trim,
        5,
        X,
        &[
            c(112., 16., -79.).ring(0., 0.),
            c(126., 50., -68.).ring(4., 4.),
            c(136., 80., -33.).ring(4., 4.),
            c(131., 90., -6.).ring(0., 0.),
        ],
    );
    // Two backswept overlapping vanes, with the lower extremity pulled
    // into the waist. Leave the pale central keel exposed between them.
    for (a, w, d) in [(14., 45., -8.), (44., 61., -7.)] {
        m.loft(
            Hide,
            6,
            Z,
            &[
                c(a - 25., w - 16., d - 3.).ring(0., 0.),
                c(a + 6., w, d).ring(21., 8.),
                c(a + 30., w + 5., d).ring(26., 12.),
                c(a + 58., w + 2., d + 3.).ring(0., 0.),
            ],
        );
    }
    let b = shoulder.blend(t, 0.70);
    m.loft(
        Rank,
        8,
        X,
        &[
            b.at([8., -24. * s, 9.], 21., 24.),
            b.at([1., 3. * s, 10.], 34., 31.),
            b.at([-8., 22. * s, 12.], 26., 21.),
            b.at([-22., 48. * s, 15.], 0., 0.),
        ],
    );
    m.spur(
        Trim,
        b.offset([16., -s, 34.]),
        b.offset([5., 19. * s, 34.]),
        b.offset([-14., 43. * s, 22.]),
        4.,
    );
}

// The head pitches down from the neck. Build the mask in its own plane,
// including the two socket centres at the rig's eye-flare markers.
fn skull(h: Pin, f: f32, left: f32, up: f32) -> Pin {
    h.offset([0.899 * f + 0.437 * up, left, -0.437 * f + 0.899 * up])
}

fn mask(m: &mut Mesh, t: Pin, n: Pin, h: Pin) {
    m.loft(
        Dark,
        9,
        Y,
        &[
            n.blend(t, 0.72).at([-21., 0., -5.], 37., 39.),
            n.blend(t, 0.35).ring(42., 37.),
            n.toward(h, 0.57).ring(29., 26.),
            h.blend(n, 0.55).ring(30., 25.),
        ],
    );
    for a in [0.19, 0.47] {
        let b = n.toward(h, a);
        m.loft(
            Hide,
            8,
            Y,
            &[
                b.at([-10., 0., 5.], 35., 35.),
                b.at([1., 0., 5.], 41., 40.),
                b.at([18., 0., 5.], 33., 28.),
            ],
        );
    }
    let c = |f, z| skull(h, f, 0., z);
    m.loft(
        Dark,
        10,
        Y,
        &[
            c(-32., 0.).ring(0., 0.),
            c(-8., -2.).ring(49., 41.),
            c(24., -3.).ring(57., 47.),
            c(52., -6.).ring(42., 38.),
            c(74., -13.).ring(0., 0.),
        ],
    );
    // Raised occipital hood, narrowing down between the compound eyes.
    m.loft(
        Hide,
        10,
        Y,
        &[
            c(-74., 24.).ring(0., 0.),
            c(-32., 25.).ring(46., 21.),
            c(2., 25.).ring(62., 30.),
            c(30., 23.).ring(53., 28.),
            c(56., 18.).ring(25., 18.),
            c(76., 4.).ring(0., 0.),
        ],
    );
    m.loft(
        Hide,
        6,
        Y,
        &[
            c(-58., 43.).ring(0., 0.),
            c(-2., 53.).ring(17., 10.),
            c(35., 45.).ring(15., 8.),
            c(62., 25.).ring(0., 0.),
        ],
    );
    m.loft(
        Mouth,
        8,
        Y,
        &[
            c(42., -22.).ring(21., 22.),
            c(59., -24.).ring(26., 19.),
            c(69., -26.).ring(15., 11.),
            c(73., -27.).ring(0., 0.),
        ],
    );
    m.loft(
        Bone,
        6,
        Y,
        &[
            c(54., 6.).ring(14., 8.),
            c(69., -2.).ring(16., 10.),
            c(78., -13.).ring(0., 0.),
        ],
    );
}

fn face(m: &mut Mesh, s: f32, h: Pin, ant: Pin) {
    let c = |f, y: f32, z| skull(h, f, y * s, z);
    // Recessed dark orbit and a convex lens. Slope the inner canthus
    // down and forward enough to be legible in a head-on silhouette.
    let slope = [0.20, 0.56 * s, 0.81];
    m.loft(
        Dark,
        10,
        slope,
        &[
            c(26., 28., 2.).ring(23., 26.),
            c(38., 40., 3.).ring(29., 31.),
            c(47., 48., 3.).ring(24., 25.),
            c(55., 54., 3.).ring(0., 0.),
        ],
    );
    m.loft(
        Eye,
        10,
        slope,
        &[
            c(42., 44., 3.).ring(23., 25.),
            c(51., 52., 3.).ring(22., 23.),
            c(58., 57., 3.).ring(14., 16.),
            c(62., 60., 3.).ring(0., 0.),
        ],
    );
    m.loft(
        Hide,
        6,
        Z,
        &[
            c(-45., 53., 26.).ring(0., 0.),
            c(-6., 55., 24.).ring(14., 13.),
            c(27., 53., 26.).ring(12., 11.),
            c(50., 40., 26.).ring(7., 9.),
            c(67., 14., 13.).ring(0., 0.),
        ],
    );
    // Blade-like palps and an inner, counter-curved pair of teeth.
    m.loft(
        Hide,
        6,
        Y,
        &[
            c(2., 35., -16.).ring(10., 12.),
            c(27., 40., -25.).ring(17., 17.),
            c(51., 43., -33.).ring(13., 14.),
            c(70., 37., -38.).ring(8., 9.),
        ],
    );
    m.spur(
        Bone,
        c(63., 39., -36.),
        c(84., 30., -40.),
        c(94., 10., -28.),
        9.,
    );
    m.spur(
        Bone,
        c(49., 15., -37.),
        c(66., 12., -45.),
        c(80., 6., -37.),
        6.,
    );
    m.spur(
        Hide,
        c(20., 41., -26.),
        c(4., 52., -32.),
        c(-22., 55., -33.),
        9.,
    );
    // Antennal scapes leave the skull above the orbit. The two actual
    // antenna joints carry everything past the flexible root.
    m.loft(
        Dark,
        6,
        X,
        &[
            ant.blend(h, 0.6).at([-5., 15. * s, 14.], 10., 8.),
            ant.at([-12., 32. * s, 30.], 8., 7.),
            ant.at([-23., 47. * s, 45.], 5., 5.),
            ant.at([-53., 65. * s, 65.], 3., 3.),
            ant.at([-101., 79. * s, 77.], 1.2, 1.2),
            ant.at([-140., 87. * s, 79.], 0., 0.),
        ],
    );
    m.spur(
        Hide,
        ant.offset([-13., 32. * s, 30.]),
        ant.offset([-21., 45. * s, 46.]),
        ant.offset([-44., 60. * s, 68.]),
        7.,
    );
}

// Each station describes the costa (span, sweep, rise) and the local
// chord. A much shorter, more swept fan opens behind the long first pair.
type Station = (f32, f32, f32, f32);

const FORE: &[Station] = &[
    (7., 5., 3., 14.),
    (64., 9., 14., 52.),
    (136., 4., 29., 78.),
    (211., -6., 49., 106.),
    (306., -18., 77., 119.),
    (403., -33., 106., 126.),
    (481., -52., 130., 112.),
    (542., -78., 144., 79.),
    (572., -108., 148., 45.),
    (585., -133., 146., 9.),
];
const AFT: &[Station] = &[
    (6., -7., -3., 10.),
    (56., -40., 0., 35.),
    (115., -86., 6., 76.),
    (177., -123., 13., 108.),
    (235., -153., 19., 119.),
    (296., -179., 24., 120.),
    (346., -204., 29., 103.),
    (394., -236., 32., 62.),
    (414., -267., 32., 12.),
];

fn membrane(m: &mut Mesh, s: f32, w: Pin, stations: &[Station], stigma: bool) {
    let last = stations.len() - 1;
    let span = stations[last].0;
    let rib = |i: usize, v: f32| {
        let (y, x, z, chord) = stations[i];
        let camber = v * (1. - v) * 0.28 - 0.19 * v;
        w.offset([x - v * chord, y * s, z + camber * chord])
    };
    // Separate surfaces and a rolled edge so thin film still has valid
    // normals after vertex welding. Both faces use the same spanwise UVs.
    let film = |i: usize, v: f32, side: f32| {
        rib(i, v)
            .offset([0., 0., 0.32 * side])
            .point([stations[i].0 / span, v])
    };
    let chords = [0., 0.18, 0.53, 1.];
    let mut quad = |a, b, c, d| {
        if s > 0. {
            m.tri(Wing, a, b, c);
            m.tri(Wing, a, c, d);
        } else {
            m.tri(Wing, a, c, b);
            m.tri(Wing, a, d, c);
        }
    };
    for i in 0..last {
        for &[v, u] in chords.array_windows() {
            quad(
                film(i, v, 1.),
                film(i + 1, v, 1.),
                film(i + 1, u, 1.),
                film(i, u, 1.),
            );
            quad(
                film(i, v, -1.),
                film(i, u, -1.),
                film(i + 1, u, -1.),
                film(i + 1, v, -1.),
            );
        }
    }
    // Run the perimeter in the same order as the upper surface. Unwrap
    // the narrow edge separately so the tangent never has zero UV area.
    let mut edge = |i, v, j, u| {
        let a = rib(i, v);
        let b = rib(j, u);
        quad(
            a.offset([0., 0., 0.32]).point([0., 0.]),
            a.offset([0., 0., -0.32]).point([0., 1.]),
            b.offset([0., 0., -0.32]).point([1., 1.]),
            b.offset([0., 0., 0.32]).point([1., 0.]),
        );
    };
    for i in 0..last {
        edge(i, 0., i + 1, 0.);
        edge(i + 1, 1., i, 1.);
    }
    for c in chords.windows(2) {
        edge(last, c[0], last, c[1]);
        edge(0, c[1], 0, c[0]);
    }

    // The stiff leading spar fades to a fine point. Smaller longitudinal
    // veins follow the exact film vertices, with staggered cross-veins.
    for (v, r, mat) in [
        (0., 5.8, Hide),
        (0.18, 2.5, Dark),
        (0.53, 2.1, Hide),
        (1., 1.2, Dark),
    ] {
        let rings: Vec<_> = (0..=last)
            .map(|i| {
                let width = 0.5 + (1. - stations[i].0 / span) * r;
                rib(i, v).ring(width, width)
            })
            .collect();
        m.loft(mat, 4, Z, &rings);
    }
    // The pterostigma fills one long cell near each forewing tip.
    // Keep a slit of clear film between its inside edge and the radius.
    if stigma {
        m.loft(
            Dark,
            6,
            X,
            &[
                rib(5, 0.02).ring(0., 0.),
                rib(6, 0.07).ring(8., 2.1),
                rib(7, 0.07).ring(5.5, 1.6),
                rib(8, 0.01).ring(0., 0.),
            ],
        );
    }
    for i in 1..last - 1 {
        let (v, u) = if i % 2 == 0 { (0.18, 0.53) } else { (0.53, 1.) };
        let a = rib(i, v);
        let b = rib(i + 1, u);
        m.loft(Hide, 4, Z, &[a.ring(1.1, 1.1), b.ring(0.65, 0.65)]);
    }
}

fn flight(m: &mut Mesh, s: f32, t: Pin, w: Pin, shell: Pin) {
    m.loft(
        Dark,
        8,
        X,
        &[
            w.blend(t, 0.75).at([0., -3. * s, -27.], 19., 17.),
            w.blend(t, 0.35).ring(21., 18.),
            w.at([-5., 23. * s, 2.], 15., 12.),
            w.at([-12., 44. * s, 3.], 0., 0.),
        ],
    );
    membrane(m, s, w, FORE, true);
    membrane(m, s, w, AFT, false);

    // The raised elytron has its own hinge. A hollow-looking dark reveal
    // runs down the inboard edge, with a ridged shell over it.
    let b = |x, y: f32, z| shell.offset([x, y * s, z]);
    m.loft(
        Metal,
        8,
        Y,
        &[
            b(0., -13., -31.).blend(t, 0.75).ring(22., 23.),
            shell.blend(t, 0.4).ring(24., 28.),
            b(-14., 3., 24.).ring(14., 19.),
        ],
    );
    m.loft(
        Dark,
        6,
        Y,
        &[
            b(1., 0., -7.).ring(13., 16.),
            b(-26., -4., 44.).ring(25., 19.),
            b(-65., -8., 92.).ring(19., 13.),
            b(-108., -14., 137.).ring(0., 0.),
        ],
    );
    m.loft(
        Hide,
        8,
        Y,
        &[
            b(1., 0., -8.).ring(16., 18.),
            b(-4., 6., 26.).ring(29., 27.),
            b(-25., 9., 70.).ring(30., 24.),
            b(-62., 9., 116.).ring(19., 15.),
            b(-117., 4., 164.).ring(0., 0.),
        ],
    );
    m.loft(
        Hide,
        5,
        Y,
        &[
            b(22., 7., 13.).ring(0., 0.),
            b(8., 9., 56.).ring(9., 10.),
            b(-25., 10., 100.).ring(7., 7.),
            b(-84., 9., 144.).ring(0., 0.),
        ],
    );
    // Recess the axial bearing into the cover. The dark socket and
    // stepped rim frame a small lens on the exposed end of the spindle.
    m.loft(
        Dark,
        8,
        X,
        &[b(0., 15., 4.).ring(18., 18.), b(0., 27., 4.).ring(16., 16.)],
    );
    m.loft(
        Trim,
        8,
        X,
        &[b(0., 26., 4.).ring(13., 13.), b(0., 30., 4.).ring(10., 10.)],
    );
    m.loft(
        Accent,
        6,
        X,
        &[b(0., 29., 4.).ring(6., 6.), b(0., 33., 4.).ring(0., 0.)],
    );
    m.spur(
        Trim,
        b(-2., 28., 14.),
        b(-18., 40., 54.),
        b(-53., 31., 107.),
        4.,
    );
}

// A continuous flexible core runs through each joint. Shells stop short
// of the crease and stay on their own segment as the limb folds.
fn arm(m: &mut Mesh, s: f32, t: Pin, a: Pin, e: Pin, h: Pin) {
    m.loft(
        Dark,
        7,
        X,
        &[
            a.blend(t, 0.8).at([-4., -23. * s, 2.], 20., 23.),
            a.blend(t, 0.4).ring(26., 27.),
            a.toward(e, 0.26).ring(19., 19.),
            a.toward(e, 0.76).ring(12., 12.),
            e.blend(a, 0.5).ring(16., 17.),
            e.toward(h, 0.21).ring(14., 16.),
            e.toward(h, 0.79).ring(10., 11.),
            h.blend(e, 0.5).ring(13., 13.),
            h.at([3., -8. * s, -24.], 13., 12.),
        ],
    );
    m.loft(
        Hide,
        7,
        X,
        &[
            a.toward(e, 0.09).ring(21., 21.),
            a.toward(e, 0.30).ring(26., 24.),
            a.toward(e, 0.59).at([-4., 0., 1.], 19., 18.),
            a.toward(e, 0.83).ring(12., 13.),
        ],
    );
    m.spur(
        Hide,
        a.toward(e, 0.49).offset([-13., 0., 9.]),
        a.toward(e, 0.71).offset([-24., 4. * s, 16.]),
        a.toward(e, 1.).offset([-44., 9. * s, 30.]),
        10.,
    );
    // A fluted vambrace with a long elbow horn, lip and inset light.
    let f = |t, x, y: f32| e.toward(h, t).offset([x, y * s, 0.]);
    m.loft(
        Metal,
        8,
        X,
        &[
            f(-0.22, -15., 14.).ring(0., 0.),
            f(0.08, -6., 6.).ring(22., 22.),
            f(0.27, -3., 4.).ring(26., 25.),
            f(0.66, 0., 0.).ring(18., 18.),
            f(0.86, 0., 0.).ring(14., 14.),
        ],
    );
    m.loft(
        Trim,
        8,
        X,
        &[
            f(0.73, 0., 0.).ring(18., 18.),
            f(0.80, 0., 0.).ring(17., 17.),
        ],
    );
    m.loft(
        Rank,
        6,
        X,
        &[
            f(-0.33, -18., 34.).ring(0., 0.),
            f(0.12, -7., 26.).ring(15., 9.),
            f(0.34, -1., 24.).ring(17., 8.),
            f(0.70, 2., 17.).ring(0., 0.),
        ],
    );
    m.spur(
        Accent,
        f(0.19, -3., 34.),
        f(0.31, -1., 32.),
        f(0.56, 1., 24.),
        3.4,
    );

    // Cup three fingers around the grip marker (+8, -24, -52), leaving
    // daylight between the index and the opposed inner hook.
    let palm = |x, y: f32, z| h.offset([x, s * y, z]);
    m.loft(
        Hide,
        7,
        X,
        &[
            palm(0., 0., 0.).ring(11., 12.),
            palm(3., -5., -19.).ring(21., 16.),
            palm(4., -11., -38.).ring(24., 12.),
            palm(5., -15., -47.).ring(16., 9.),
        ],
    );
    for (x, len) in [(-12., 61.), (4., 69.), (19., 60.)] {
        m.loft(
            Dark,
            5,
            X,
            &[
                palm(x, -10., -34.).ring(7., 7.),
                palm(x + 1., -8., -48.).ring(6., 7.),
                palm(x + 3., -16., -len).ring(5., 5.),
                palm(x + 5., -27., -len - 2.).ring(3., 3.),
            ],
        );
        m.spur(
            Bone,
            palm(x + 4., -21., -len),
            palm(x + 6., -30., -len - 1.),
            palm(x + 6., -39., -len + 10.),
            4.2,
        );
    }
    m.loft(
        Hide,
        6,
        X,
        &[
            palm(-9., -9., -12.).ring(9., 10.),
            palm(-16., -25., -24.).ring(9., 9.),
            palm(-10., -39., -37.).ring(6., 6.),
        ],
    );
    m.spur(
        Bone,
        palm(-12., -36., -34.),
        palm(-5., -43., -44.),
        palm(7., -42., -50.),
        6.,
    );
}

fn leg(m: &mut Mesh, s: f32, p: Pin, [hip, thigh, knee, foot, claw]: [Pin; 5]) {
    m.loft(
        Dark,
        7,
        X,
        &[
            hip.blend(p, 0.7).at([-6., -20. * s, 11.], 19., 21.),
            hip.blend(p, 0.4).ring(23., 22.),
            thigh.blend(hip, 0.54).ring(20., 19.),
            thigh.toward(knee, 0.33).ring(20., 16.),
            thigh.toward(knee, 0.81).ring(13., 12.),
            knee.blend(thigh, 0.5).ring(16., 15.),
            knee.toward(foot, 0.21).ring(15., 13.),
            knee.toward(foot, 0.78).ring(9., 9.),
            foot.blend(knee, 0.5).ring(12., 12.),
            foot.toward(claw, 0.29).ring(10., 10.),
        ],
    );
    m.loft(
        Hide,
        7,
        X,
        &[
            hip.toward(thigh, -0.1).ring(20., 21.),
            hip.toward(thigh, 0.40).ring(28., 25.),
            hip.toward(thigh, 0.96).ring(20., 19.),
        ],
    );
    m.loft(
        Hide,
        8,
        X,
        &[
            thigh.toward(knee, 0.06).ring(17., 18.),
            thigh.toward(knee, 0.26).at([-3., 3. * s, 0.], 32., 27.),
            thigh.toward(knee, 0.51).at([-2., 5. * s, 0.], 26., 21.),
            thigh.toward(knee, 0.85).ring(13., 13.),
        ],
    );
    m.spur(
        Hide,
        thigh.offset([-12., 11. * s, -17.]),
        thigh.offset([-33., 25. * s, -5.]),
        thigh.offset([-56., 38. * s, 20.]),
        12.,
    );
    // Knife-edged shin, with a backwards-facing saw at the outer crest.
    let k = |t, x, y: f32| knee.toward(foot, t).offset([x, y * s, 0.]);
    m.loft(
        Hide,
        7,
        Y,
        &[
            k(-0.16, 19., 4.).ring(0., 0.),
            k(0.09, 5., 3.).ring(22., 26.),
            k(0.30, -3., 3.).ring(21., 25.),
            k(0.64, -3., 1.).ring(13., 17.),
            k(0.89, 0., 0.).ring(9., 9.),
        ],
    );
    for t in [0.21, 0.40, 0.56] {
        m.spur(
            Hide,
            k(t, -12., 9.),
            k(t - 0.03, -26., 16.),
            k(t - 0.12, -45., 22.),
            8.,
        );
    }
    m.loft(
        Hide,
        6,
        Y,
        &[
            foot.toward(claw, -0.19).ring(0., 0.),
            foot.toward(claw, 0.11).ring(16., 18.),
            foot.toward(claw, 0.57).ring(11., 12.),
            foot.toward(claw, 0.82).ring(16., 15.),
            claw.blend(foot, 0.6).ring(15., 13.),
        ],
    );
    // Plant the three tarsal hooks and a short rear spur at the foot
    // marker plane, with a flexible bridge across the claw pivot.
    let toe = |x, y: f32, z| claw.offset([x, s * y, z]);
    for (d, length) in [(-1., 42.), (0., 57.), (1., 40.)] {
        m.loft(
            Dark,
            5,
            Y,
            &[
                toe(-11., 8. * d, 9.).blend(foot, 0.38).ring(7., 8.),
                toe(7., 14. * d, 2.).ring(9., 8.),
                toe(length * 0.59, 23. * d, -5.).ring(6., 6.),
            ],
        );
        m.spur(
            Bone,
            toe(length * 0.5, 21. * d, -4.),
            toe(length * 0.83, 29. * d, -9.),
            toe(length, 31. * d, -23.),
            6.5,
        );
    }
    m.spur(
        Hide,
        toe(-6., 0., 7.),
        toe(-29., -6., -4.),
        toe(-49., -9., -22.),
        9.,
    );
}

fn hind_leg(m: &mut Mesh, s: f32, p: Pin, a: Pin, b: Pin) {
    m.loft(
        Dark,
        6,
        X,
        &[
            a.blend(p, 0.7).at([18., -10. * s, 6.], 15., 17.),
            a.blend(p, 0.42).ring(18., 16.),
            a.toward(b, 0.55).ring(11., 11.),
            b.blend(a, 0.5).ring(12., 11.),
            b.at([-9., -16. * s, -25.], 9., 9.),
        ],
    );
    m.loft(
        Hide,
        7,
        X,
        &[
            a.toward(b, 0.06).ring(14., 14.),
            a.toward(b, 0.33).ring(21., 20.),
            a.toward(b, 0.59).ring(19., 15.),
            a.toward(b, 0.90).ring(10., 10.),
        ],
    );
    let j = |x, y: f32, z| b.offset([x, y * s, z]);
    m.loft(
        Hide,
        6,
        X,
        &[
            j(12., 13., 18.).ring(0., 0.),
            j(-6., -4., -9.).ring(16., 17.),
            j(-26., -27., -48.).ring(14., 13.),
            j(-40., -52., -89.).ring(9., 8.),
            j(-42., -62., -116.).ring(6., 6.),
        ],
    );
    m.spur(
        Hide,
        j(-19., -20., -39.),
        j(-44., -18., -36.),
        j(-66., -13., -19.),
        9.,
    );
    m.spur(
        Bone,
        j(-42., -61., -110.),
        j(-36., -65., -134.),
        j(-16., -62., -151.),
        7.,
    );
    m.spur(
        Hide,
        j(-40., -56., -100.),
        j(-54., -58., -117.),
        j(-53., -61., -137.),
        6.,
    );
}
