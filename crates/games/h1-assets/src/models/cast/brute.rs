//! Original CE Jiralhanae. Studio reference.brief (model), article jiralhanae, no cards.
//! sha256 a280bd0c4a2c1cd2b3ef7479ca38846c28d74d6aa7d461d5f3a8dfcfc88eb887
//! index e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855
//! Coordinates below are thousandths of a world unit in the supplied 48-node
//! bind pose. +X is the muzzle, +Y the left side. Mirror *after* skin lookup.

use super::{Material, Point, Rig, Triangle};
use Material::{Accent, Bone, Dark, Eye, Fur, Hide, Metal, Mouth, Rank, Trim};

type V = [f32; 3];
type Coord = [i32; 3];
const X: V = [1., 0., 0.];
const Y: V = [0., 1., 0.];
const Z: V = [0., 0., 1.];

fn v(p: Coord) -> V {
    p.map(|a| a as f32)
}
fn add(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn mul(a: V, s: f32) -> V {
    a.map(|x| x * s)
}
fn lerp(a: V, b: V, t: f32) -> V {
    add(a, mul(sub(b, a), t))
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: V) -> V {
    mul(a, dot(a, a).sqrt().recip())
}
fn cross([x, y, z]: V, [a, b, c]: V) -> V {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}

#[derive(Clone, Copy)]
struct Skin(i16, i16, f32);

impl Skin {
    fn blend(self, other: Self, t: f32) -> Self {
        Self(self.0, other.0, 1. - t)
    }
}

struct Mesh<'a> {
    rig: &'a Rig,
    side: f32,
    tris: Vec<Triangle>,
}

// Each station has its own skin, including the common rings through bending joints.
type Ring = (Skin, V, f32, f32);

impl Mesh<'_> {
    fn both(&mut self, mut draw: impl FnMut(&mut Self)) {
        for side in [1., -1.] {
            self.side = side;
            draw(self);
        }
        self.side = 1.;
    }

    fn bone(&self, name: &str) -> Skin {
        let i = self
            .rig
            .names
            .iter()
            .position(|n| n == name)
            .unwrap_or_else(|| panic!("missing Brute bind node {name}")) as i16;
        Skin(i, i, 1.)
    }
    fn limb(&self, name: &str) -> Skin {
        self.bone(&format!(
            "{}_{name}",
            if self.side > 0. { "l" } else { "r" }
        ))
    }
    fn face(&self, name: &str) -> Skin {
        self.bone(&format!(
            "f_{}_{name}",
            if self.side > 0. { "l" } else { "r" }
        ))
    }
    fn at(&self, bone: Skin) -> V {
        let [x, y, z] = self.rig.positions[bone.0 as usize];
        mul([x, y * self.side, z], 1000.)
    }
    fn point(&self, Skin(a, b, w): Skin, [x, y, z]: V, u: f32, t: f32) -> Point {
        Point {
            pos: mul([x, y * self.side, z], 0.001),
            nodes: [a, b],
            weight: w,
            uv: [u, t],
        }
    }
    fn tri(&mut self, material: Material, mut vertices: [Point; 3]) {
        if self.side < 0. {
            vertices.swap(1, 2);
        }
        self.tris.push(Triangle { material, vertices });
    }
    fn quad(&mut self, m: Material, [a, b, c, d]: [Point; 4]) {
        self.tri(m, [a, b, c]);
        self.tri(m, [a, c, d]);
    }

    // Fixed normals suit horizontal anatomical contours. With a free axis the
    // section normal bisects successive spans, keeping wrists and elbows round.
    fn loft(&mut self, m: Material, n: usize, guide: V, axis: Option<V>, rings: &[Ring]) {
        let mut prev = Vec::new();
        for (i, &(skin, p, a, b)) in rings.iter().enumerate() {
            let last = rings.len() - 1;
            let normal = axis.unwrap_or_else(|| {
                unit(sub(
                    rings[(i + 1).min(last)].1,
                    rings[i.saturating_sub(1)].1,
                ))
            });
            let across = unit(cross(normal, guide));
            let along = cross(across, normal);
            let mut row = Vec::with_capacity(n + 1);
            let mut cap = Vec::with_capacity(n);
            for j in 0..=n {
                // Duplicate just the texture seam, with identical positions.
                let (s, c) = (std::f32::consts::TAU * (j % n) as f32 / n as f32).sin_cos();
                let q = add(p, add(mul(along, c * a), mul(across, s * b)));
                row.push(self.point(skin, q, j as f32 / n as f32, 1. - i as f32 / last as f32));
                if (i == 0 || i == last) && j < n {
                    cap.push(self.point(skin, q, 0.5 + 0.5 * c, 0.5 + 0.5 * s));
                }
            }
            if i > 0 {
                for j in 0..n {
                    self.quad(m, [prev[j], prev[j + 1], row[j + 1], row[j]]);
                }
            }
            for j in 2..cap.len() {
                let mut points = [cap[0], cap[j - 1], cap[j]];
                if i == 0 {
                    points.swap(1, 2);
                }
                self.tri(m, points);
            }
            prev = row;
        }
    }

    fn contour(&mut self, m: Material, n: usize, rows: &[(Skin, Coord, i32, i32)]) {
        let rings: Vec<_> = rows
            .iter()
            .map(|&(k, p, a, b)| (k, v(p), a as f32, b as f32))
            .collect();
        self.loft(m, n, X, Some(Z), &rings);
    }

    // A forged face with a chamfered edge. Outline is the buried perimeter,
    // rise points out of the body. Project both layers into one UV island.
    fn plate(&mut self, k: Skin, m: Material, edge: Material, rise: Coord, outline: &[Coord]) {
        let d = v(rise);
        let center = mul(
            outline.iter().map(|&p| v(p)).fold([0.; 3], add),
            1. / outline.len() as f32,
        );
        let u = unit(sub(v(outline[1]), v(outline[0])));
        let t = unit(cross(d, u));
        let mut base = Vec::new();
        let mut crown = Vec::new();
        let mut area = 0.;
        for (i, &p) in outline.iter().enumerate() {
            let r = sub(v(p), center);
            let next = sub(v(outline[(i + 1) % outline.len()]), center);
            area += dot(cross(r, next), d);
            let vertex = |s, h| {
                self.point(
                    k,
                    add(center, add(mul(r, s), mul(d, h))),
                    0.5 + dot(r, u) * s / 160.,
                    0.5 + dot(r, t) * s / 160.,
                )
            };
            base.push(vertex(1., 0.));
            crown.push(vertex(0.79, 1.));
        }
        if area < 0. {
            base.reverse();
            crown.reverse();
        }
        let apex = self.point(k, add(center, mul(d, 1.26)), 0.5, 0.5);
        for i in 0..base.len() {
            let j = (i + 1) % base.len();
            self.quad(edge, [base[i], base[j], crown[j], crown[i]]);
            self.tri(m, [crown[i], crown[j], apex]);
            if i >= 2 {
                self.tri(edge, [base[0], base[i], base[i - 1]]);
            }
        }
    }

    // Four ridges running to one tip. Broad, shallow for locks and narrow
    // for teeth, hobnails and the barbs along the pauldron.
    fn point_tuft(
        &mut self,
        k: Skin,
        m: Material,
        base: Coord,
        tip: Coord,
        width: Coord,
        depth: f32,
    ) {
        let a = v(base);
        let b = v(tip);
        let w = v(width);
        let h = mul(unit(cross(sub(b, a), w)), depth);
        let end = self.point(k, b, 0.5, 1.);
        let row = [w, h, mul(w, -1.), mul(h, -1.)].map(|r| add(a, r));
        let p = |i: usize| self.point(k, row[i % 4], i as f32 * 0.25, 0.);
        let ring = [p(0), p(1), p(2), p(3), p(4)];
        for i in 0..4 {
            self.tri(m, [ring[i], ring[i + 1], end]);
        }
        let bottom = [(0., 0.5), (0.5, 1.), (1., 0.5), (0.5, 0.)];
        self.quad(
            m,
            std::array::from_fn(|i| self.point(k, row[3 - i], bottom[i].0, bottom[i].1)),
        );
    }
}

impl Mesh<'_> {
    fn trunk(&mut self) {
        let hip = self.bone("pelvis");
        let waist = self.bone("spine");
        let ribs = self.bone("spine1");
        let neck = self.bone("neck");
        let head = self.bone("head");
        self.contour(
            Fur,
            12,
            &[
                (hip, [0, 0, 373], 48, 69),
                (hip, [-3, 0, 410], 85, 118),
                (hip, [5, 0, 452], 90, 122),
                (hip.blend(waist, 0.6), [7, 0, 492], 78, 101),
                (waist, [7, 0, 531], 77, 96),
                (waist.blend(ribs, 0.7), [8, 0, 577], 91, 118),
                (ribs, [10, 0, 634], 111, 151),
                (ribs, [12, 0, 674], 107, 157),
                (ribs, [8, 0, 705], 94, 132),
                (ribs.blend(neck, 0.32), [7, 0, 735], 80, 91),
                (neck, [25, 0, 761], 62, 62),
                (neck.blend(head, 0.72), [64, 0, 779], 44, 49),
            ],
        );
        // Belt, shield-shaped buckle and hanging split fauld.
        self.contour(
            Dark,
            10,
            &[(hip, [5, 0, 450], 94, 127), (hip, [6, 0, 490], 86, 110)],
        );
        self.contour(
            Trim,
            10,
            &[(hip, [5, 0, 473], 92, 121), (hip, [5, 0, 483], 90, 117)],
        );
        self.plate(
            hip,
            Metal,
            Trim,
            [17, 0, 0],
            &[
                [83, -42, 482],
                [83, 0, 506],
                [83, 42, 482],
                [91, 34, 454],
                [94, 0, 431],
                [91, -34, 454],
            ],
        );
        self.plate(
            hip,
            Rank,
            Dark,
            [14, 0, 0],
            &[[100, 0, 489], [98, 19, 479], [102, 0, 451], [98, -19, 479]],
        );
        // The two harness halves meet at a high sternum keystone.
        self.plate(
            ribs,
            Metal,
            Trim,
            [16, 0, 0],
            &[
                [115, 0, 668],
                [114, 38, 637],
                [104, 27, 593],
                [96, 0, 571],
                [104, -27, 593],
                [114, -38, 637],
            ],
        );
        self.plate(
            ribs,
            Rank,
            Dark,
            [9, 0, 0],
            &[
                [135, 0, 656],
                [132, 20, 636],
                [123, 0, 600],
                [132, -20, 636],
            ],
        );
        self.plate(
            ribs,
            Accent,
            Dark,
            [10, 0, 0],
            &[[139, -9, 638], [139, 9, 638], [133, 0, 620]],
        );
        self.plate(
            ribs,
            Metal,
            Dark,
            [-17, 0, 2],
            &[
                [-77, 0, 729],
                [-83, 72, 678],
                [-80, 52, 617],
                [-85, 0, 581],
                [-80, -52, 617],
                [-83, -72, 678],
            ],
        );
        for z in [622, 650, 678] {
            self.plate(
                ribs,
                Trim,
                Dark,
                [-21, 0, 1],
                &[
                    [-100, 0, z - 8],
                    [-92, 32, z + 6],
                    [-91, 30, z + 12],
                    [-91, -30, z + 12],
                    [-92, -32, z + 6],
                ],
            );
        }
    }

    fn harness(&mut self) {
        let hip = self.bone("pelvis");
        let ribs = self.bone("spine1");
        let shoulder = ribs.blend(self.limb("clavicle"), 0.35);
        self.plate(
            hip,
            Metal,
            Dark,
            [14, 4, -3],
            &[[87, 7, 452], [68, 74, 451], [73, 64, 400], [89, 16, 361]],
        );
        self.plate(
            hip,
            Metal,
            Trim,
            [3, 15, 0],
            &[
                [41, 108, 484],
                [-28, 108, 489],
                [-48, 113, 446],
                [9, 129, 410],
                [56, 111, 446],
            ],
        );
        // Shorter locks at the flanks break up the sweep of the rib cage.
        let flank = self.bone("spine").blend(ribs, 0.45);
        self.plate(
            flank,
            Fur,
            Dark,
            [12, 7, 0],
            &[
                [87, 5, 571],
                [66, 78, 587],
                [43, 99, 565],
                [58, 78, 537],
                [79, 12, 523],
            ],
        );
        self.point_tuft(flank, Fur, [19, 98, 576], [5, 114, 507], [31, 0, 5], 16.);
        self.point_tuft(ribs, Dark, [53, 93, 610], [31, 123, 552], [25, 0, 13], 19.);
        // Pectoral planes slope away from the chest, leaving fur between the straps.
        self.plate(
            ribs,
            Hide,
            Fur,
            [16, 5, 0],
            &[
                [111, 5, 670],
                [91, 85, 683],
                [61, 123, 656],
                [68, 110, 614],
                [97, 46, 601],
                [111, 7, 619],
            ],
        );
        self.plate(
            shoulder,
            Metal,
            Dark,
            [13, 8, 6],
            &[
                [114, 16, 651],
                [80, 86, 716],
                [43, 132, 695],
                [80, 112, 654],
                [115, 39, 615],
            ],
        );
        self.plate(
            shoulder,
            Trim,
            Metal,
            [6, 3, 4],
            &[
                [113, 53, 675],
                [88, 93, 710],
                [76, 114, 696],
                [106, 74, 661],
            ],
        );
        self.point_tuft(
            shoulder,
            Bone,
            [109, 78, 688],
            [118, 83, 694],
            [0, 6, -4],
            6.,
        );
        self.plate(
            shoulder,
            Metal,
            Dark,
            [-12, 6, 8],
            &[
                [-80, 28, 649],
                [-68, 85, 704],
                [-29, 125, 696],
                [-48, 124, 649],
                [-76, 65, 611],
            ],
        );
        for (p, q) in [
            ([-27, 72, 724], [-88, 107, 715]),
            ([-36, 104, 697], [-91, 147, 659]),
            ([-31, 112, 660], [-78, 152, 594]),
            ([-41, 104, 611], [-52, 123, 554]),
        ] {
            self.point_tuft(shoulder, Fur, p, q, [34, 12, 0], 24.);
        }
    }

    fn leg(&mut self) {
        let hip = self.bone("pelvis");
        let upper = self.limb("thigh");
        let lower = self.limb("calf");
        let foot = self.limb("foot");
        let toe = self.limb("toe");
        let a = self.at(upper);
        let b = self.at(lower);
        let c = self.at(foot);
        self.loft(
            Fur,
            9,
            Y,
            None,
            &[
                (hip.blend(upper, 0.45), lerp(a, b, -0.12), 52., 64.),
                (upper, lerp(a, b, 0.17), 74., 82.),
                (upper, lerp(a, b, 0.46), 69., 79.),
                (upper.blend(lower, 0.17), lerp(a, b, 0.72), 52., 56.),
                (upper.blend(lower, 0.5), b, 49., 52.),
                (lower.blend(upper, 0.18), lerp(b, c, 0.3), 50., 50.),
                (lower, add(lerp(b, c, 0.44), [-10., 0., 0.]), 51., 56.),
                (lower, lerp(b, c, 0.82), 34., 39.),
                (lower.blend(foot, 0.45), c, 34., 33.),
            ],
        );
        self.plate(
            upper,
            Fur,
            Hide,
            [20, 8, 8],
            &[
                [92, 80, 413],
                [87, 125, 413],
                [80, 151, 381],
                [122, 135, 309],
                [144, 94, 294],
                [137, 70, 334],
            ],
        );
        self.plate(
            upper.blend(lower, 0.42),
            Metal,
            Dark,
            [16, 0, 2],
            &[
                [151, 99, 307],
                [134, 148, 275],
                [134, 145, 235],
                [149, 103, 205],
                [134, 60, 229],
                [137, 57, 271],
            ],
        );
        self.plate(
            upper.blend(lower, 0.42),
            Trim,
            Metal,
            [19, 0, 0],
            &[
                [155, 101, 284],
                [150, 132, 263],
                [155, 102, 239],
                [150, 72, 263],
            ],
        );
        self.point_tuft(upper, Fur, [54, 138, 376], [98, 160, 294], [20, 4, 1], 16.);
        self.point_tuft(upper, Fur, [17, 134, 400], [20, 163, 328], [22, 6, 0], 18.);
        self.point_tuft(lower, Fur, [45, 121, 158], [8, 133, 82], [20, 4, 3], 17.);
        self.point_tuft(lower, Fur, [29, 89, 143], [-28, 101, 86], [0, 24, 0], 17.);
        // Broad plantigrade foot, turning out with the toe bone.
        self.contour(
            Hide,
            8,
            &[
                (foot, [54, 85, 1], 91, 54),
                (foot, [54, 85, 23], 95, 59),
                (foot, [41, 81, 58], 80, 52),
                (foot.blend(lower, 0.32), [17, 76, 92], 44, 40),
            ],
        );
        for (i, y) in [63, 99, 135].into_iter().enumerate() {
            let x = [138, 147, 130][i];
            self.contour(
                Dark,
                6,
                &[
                    (toe, [x, y, 1], 44, 21),
                    (toe, [x, y, 18], 45, 23),
                    (foot.blend(toe, 0.74), [x - 9, y, 36], 29, 18),
                ],
            );
            self.point_tuft(
                toe,
                Bone,
                [x + 35, y, 18],
                [x + 57, y + 3, 5],
                [0, 13, 0],
                9.,
            );
        }
    }

    fn arm(&mut self) {
        let collar = self.limb("clavicle");
        let upper = self.limb("upperarm");
        let lower = self.limb("forearm");
        let hand = self.limb("hand");
        let a = self.at(upper);
        let b = self.at(lower);
        let c = self.at(hand);
        self.loft(
            Fur,
            9,
            Y,
            None,
            &[
                (collar.blend(upper, 0.38), lerp(a, b, -0.27), 51., 55.),
                (collar.blend(upper, 0.7), lerp(a, b, 0.03), 79., 80.),
                (upper, lerp(a, b, 0.27), 78., 76.),
                (upper, lerp(a, b, 0.48), 69., 68.),
                (upper.blend(lower, 0.24), lerp(a, b, 0.69), 51., 51.),
                (upper.blend(lower, 0.48), b, 48., 48.),
                (lower.blend(upper, 0.24), lerp(b, c, 0.39), 53., 54.),
                (lower, lerp(b, c, 0.69), 43., 44.),
                (lower.blend(hand, 0.24), c, 32., 33.),
            ],
        );
        self.plate(
            upper,
            Fur,
            Hide,
            [22, 7, 0],
            &[
                [106, 127, 651],
                [96, 198, 641],
                [108, 216, 604],
                [123, 195, 561],
                [120, 151, 580],
            ],
        );
        self.point_tuft(upper, Fur, [15, 196, 609], [-12, 241, 540], [24, 6, 0], 23.);
        self.point_tuft(
            lower,
            Fur,
            [65, 237, 521],
            [15, 264, 481],
            [25, 6, -10],
            21.,
        );
        self.loft(
            Dark,
            8,
            Y,
            None,
            &[
                (lower, lerp(b, c, 0.37), 58., 59.),
                (lower, lerp(b, c, 0.93), 39., 39.),
            ],
        );
        self.loft(
            Trim,
            8,
            Y,
            None,
            &[
                (lower, lerp(b, c, 0.76), 48., 46.),
                (lower, lerp(b, c, 0.88), 44., 44.),
            ],
        );

        self.plate(
            lower,
            Metal,
            Dark,
            [4, 10, 10],
            &[
                [67, 235, 565],
                [128, 237, 557],
                [166, 265, 510],
                [135, 281, 485],
                [85, 263, 510],
            ],
        );
        self.point_tuft(
            lower,
            Trim,
            [115, 261, 543],
            [116, 271, 555],
            [7, 0, -3],
            6.,
        );

        // Palm fans out to the index and shared ring/little-finger pivots.
        let index = self.at(self.limb("index1"));
        let ring = self.at(self.limb("ring1"));
        let knuckles = lerp(index, ring, 0.56);
        self.loft(
            Hide,
            7,
            sub(index, ring),
            None,
            &[
                (lower.blend(hand, 0.65), lerp(c, knuckles, -0.28), 29., 27.),
                (hand, lerp(c, knuckles, 0.56), 40., 29.),
                (hand, knuckles, 36., 22.),
                (hand, lerp(c, knuckles, 1.18), 30., 15.),
            ],
        );
        for (first, second, offset, reach, r) in [
            ("index1", "index2", [0, 0, 0], [11, -21, -33], 12.),
            ("ring1", "ring2", [12, -12, 11], [25, -14, -33], 12.5),
            ("ring1", "ring2", [-3, 4, -4], [23, -5, -22], 11.),
            ("thumb1", "thumb2", [0, 0, 0], [24, 0, -17], 14.),
        ] {
            let root = self.limb(first);
            let end = self.limb(second);
            let p = add(self.at(root), v(offset));
            let q = add(self.at(end), v(offset));
            let tip = add(q, v(reach));
            self.loft(
                Hide,
                5,
                Y,
                None,
                &[
                    (
                        hand.blend(root, 0.35),
                        lerp(p, q, -0.48),
                        r * 1.21,
                        r * 1.21,
                    ),
                    (root, p, r * 1.12, r * 1.12),
                    (root.blend(end, 0.5), q, r, r),
                    (end, lerp(q, tip, 0.72), r * 0.91, r * 0.91),
                    (end, tip, r * 0.63, r * 0.63),
                ],
            );
            self.loft(
                Dark,
                4,
                Y,
                None,
                &[
                    (end, lerp(q, tip, 0.86), r * 0.78, r * 0.78),
                    (end, lerp(q, tip, 1.17), r * 0.35, r * 0.38),
                ],
            );
        }
    }
}

impl Mesh<'_> {
    fn head(&mut self) {
        let h = self.bone("head");
        let jaw = self.bone("jaw");
        let nose = h.blend(self.bone("f_nose"), 0.68);
        // A low, swept vault. The short muzzle sits forward of the eye sockets.
        self.contour(
            Hide,
            12,
            &[
                (h, [112, 0, 717], 38, 37),
                (h, [112, 0, 748], 57, 58),
                (h, [105, 0, 774], 69, 64),
                (h, [101, 0, 800], 73, 61),
                (h, [90, 0, 825], 62, 52),
                (h, [78, 0, 840], 40, 33),
            ],
        );
        self.contour(
            Mouth,
            10,
            &[
                (jaw, [158, 0, 718], 36, 42),
                (h.blend(jaw, 0.5), [164, 0, 736], 34, 46),
                (h, [164, 0, 754], 35, 41),
            ],
        );
        self.contour(
            Hide,
            10,
            &[
                (jaw, [144, 0, 690], 32, 31),
                (jaw, [151, 0, 697], 48, 45),
                (jaw, [158, 0, 716], 53, 52),
                (jaw, [161, 0, 728], 45, 48),
            ],
        );
        self.contour(
            Hide,
            10,
            &[
                (h, [169, 0, 746], 36, 44),
                (h, [170, 0, 756], 39, 46),
                (h, [170, 0, 770], 33, 35),
                (h, [158, 0, 782], 25, 25),
            ],
        );
        self.plate(
            nose,
            Dark,
            Hide,
            [12, 0, 3],
            &[
                [191, -10, 788],
                [191, 10, 788],
                [196, 27, 774],
                [205, 13, 765],
                [205, -13, 765],
                [196, -27, 774],
            ],
        );
        self.point_tuft(jaw, Fur, [152, 0, 700], [137, 0, 659], [0, 32, 0], 26.);
        self.point_tuft(jaw, Dark, [174, 0, 700], [161, 0, 671], [0, 18, 0], 15.);
    }

    fn expression(&mut self) {
        let h = self.bone("head");
        let jaw = self.bone("jaw");
        let cheek = h.blend(self.face("cheek"), 0.65);
        let nose = h.blend(self.bone("f_nose"), 0.68);
        let upper = h.blend(self.face("lip_upper"), 0.62);
        let lower = jaw.blend(self.face("lip_lower"), 0.58);
        let corner = h.blend(self.face("mouth"), 0.75);
        // Slit eyes under an interrupted supraorbital ridge. These facets
        // slope up and back to the temple instead of facing straight ahead.
        self.plate(
            h,
            Dark,
            Dark,
            [9, 4, 0],
            &[
                [175, 10, 783],
                [159, 39, 795],
                [146, 54, 785],
                [160, 41, 766],
                [176, 16, 770],
            ],
        );
        self.plate(
            h,
            Eye,
            Dark,
            [5, 2, 0],
            &[
                [184, 16, 779],
                [169, 38, 786],
                [165, 43, 784],
                [173, 35, 777],
                [181, 22, 776],
            ],
        );
        self.plate(
            h,
            Dark,
            Dark,
            [4, 2, 0],
            &[[183, 25, 781], [180, 29, 782], [181, 27, 777]],
        );
        self.plate(
            h.blend(self.face("brow_inner"), 0.8),
            Hide,
            Dark,
            [13, 3, 3],
            &[
                [170, -1, 798],
                [158, 33, 808],
                [167, 34, 791],
                [181, 12, 780],
                [181, 0, 784],
            ],
        );
        self.plate(
            h.blend(self.face("brow_outer"), 0.76),
            Fur,
            Hide,
            [11, 8, 4],
            &[
                [158, 25, 801],
                [128, 53, 814],
                [127, 62, 798],
                [149, 54, 786],
                [168, 29, 789],
            ],
        );
        self.plate(
            cheek,
            Hide,
            Fur,
            [11, 8, -1],
            &[
                [166, 30, 769],
                [148, 57, 781],
                [126, 61, 762],
                [141, 54, 733],
                [168, 40, 749],
            ],
        );
        self.plate(
            nose,
            Dark,
            Mouth,
            [10, 2, 1],
            &[
                [211, 4, 774],
                [203, 20, 779],
                [204, 22, 773],
                [211, 10, 768],
            ],
        );
        self.plate(
            upper,
            Hide,
            Dark,
            [8, 2, 1],
            &[
                [208, -1, 762],
                [205, 21, 762],
                [188, 37, 750],
                [197, 25, 744],
                [206, 0, 748],
            ],
        );
        self.plate(
            corner,
            Dark,
            Mouth,
            [5, 5, -1],
            &[
                [179, 39, 750],
                [147, 45, 744],
                [170, 43, 730],
                [192, 35, 735],
            ],
        );
        self.plate(
            lower,
            Hide,
            Dark,
            [8, 3, 0],
            &[
                [207, -1, 729],
                [201, 26, 731],
                [188, 41, 720],
                [198, 27, 710],
                [208, 0, 716],
            ],
        );
        // The lower tusks curl forward past the lips, then back and out.
        self.loft(
            Bone,
            6,
            Y,
            None,
            &[
                (jaw, [191., 31., 713.], 9., 9.),
                (jaw, [205., 35., 729.], 8., 8.),
                (jaw, [212., 39., 747.], 5., 5.),
                (jaw, [208., 44., 765.], 1., 1.),
            ],
        );
        self.point_tuft(h, Bone, [202, 17, 749], [207, 19, 734], [0, 6, 0], 5.);
        self.point_tuft(h, Bone, [204, 6, 750], [205, 6, 742], [0, 5, 0], 4.);
        self.point_tuft(jaw, Bone, [206, 9, 724], [209, 10, 736], [0, 7, 0], 5.);
        self.point_tuft(jaw, Fur, [145, 35, 708], [119, 41, 670], [21, 0, 5], 16.);
        self.point_tuft(h, Fur, [102, 50, 759], [63, 72, 698], [21, 3, 7], 19.);
        self.point_tuft(h, Fur, [112, 43, 743], [78, 65, 674], [19, 0, 4], 15.);
        self.point_tuft(h, Hide, [102, 54, 764], [74, 79, 789], [14, 1, 8], 14.);
    }

    fn mane(&mut self) {
        let h = self.bone("head");
        let n = self.bone("neck");
        self.contour(
            Fur,
            10,
            &[
                (n, [18, 0, 696], 74, 80),
                (n.blend(h, 0.4), [27, 0, 743], 88, 99),
                (h, [51, 0, 789], 81, 86),
                (h, [66, 0, 821], 69, 70),
                (h, [75, 0, 842], 47, 42),
            ],
        );
        for x in [16, 49, 82] {
            self.point_tuft(
                h,
                Fur,
                [x, 0, 818],
                [x - 54, 0, 833 + (x - 16) / 3],
                [0, 37, 0],
                20.,
            );
        }
    }

    fn locks(&mut self) {
        let h = self.bone("head");
        let n = self.bone("neck");
        for (p, q, w) in [
            ([112, 41, 810], [55, 76, 846], 22),
            ([76, 53, 810], [-5, 81, 824], 24),
            ([33, 56, 789], [-48, 88, 795], 28),
            ([7, 57, 765], [-72, 101, 750], 29),
            ([93, 62, 785], [26, 103, 768], 23),
            ([75, 68, 761], [3, 115, 727], 25),
            ([117, 50, 766], [79, 85, 705], 20),
            ([116, 46, 740], [85, 71, 682], 17),
            ([89, 61, 733], [42, 98, 678], 25),
        ] {
            self.point_tuft(h, Fur, p, q, [w, 0, w / 2], w as f32 * 0.84);
        }
        self.point_tuft(n, Fur, [-13, 69, 730], [-84, 118, 681], [4, 26, 9], 29.);
        self.point_tuft(n, Dark, [-21, 46, 730], [-102, 62, 691], [0, 29, 0], 30.);
    }
}

impl Mesh<'_> {
    fn shoulder(&mut self, perm: &str) {
        let k = self.limb("upperarm");
        let guard = perm == "honor_on";
        let trophy = perm == "skull" && self.side > 0.;
        let chief = perm == "tartarus" || perm == "skull";
        let rim = if chief || guard { Trim } else { Dark };
        let panel = if guard { Rank } else { Metal };
        // Overlapping lames leave the inside of the arm free.
        self.contour(
            rim,
            8,
            &[(k, [41, 151, 635], 85, 78), (k, [35, 145, 655], 91, 90)],
        );
        self.contour(
            panel,
            8,
            &[
                (k, [37, 146, 647], 94, 88),
                (k, [26, 146, 693], 91, 82),
                (k, [14, 131, 731], 70, 65),
                (k, [8, 122, 742], 40, 44),
            ],
        );
        self.plate(
            k,
            panel,
            rim,
            [14, 10, 3],
            &[
                [92, 86, 715],
                [93, 141, 730],
                [93, 196, 691],
                [103, 198, 636],
                [109, 173, 612],
                [114, 120, 647],
            ],
        );
        for p in [[107, 145, 713], [117, 181, 655], [120, 134, 660]] {
            self.point_tuft(k, Trim, p, [p[0] + 9, p[1] + 3, p[2] + 1], [0, 6, 0], 6.);
        }
        self.plate(
            k,
            Metal,
            rim,
            [-2, 13, 2],
            &[
                [-31, 195, 712],
                [30, 210, 708],
                [85, 211, 667],
                [71, 222, 618],
                [15, 228, 589],
                [-35, 209, 640],
            ],
        );
        if chief {
            let extra = if self.side > 0. { 28 } else { 0 };
            for (p, q) in [
                ([32, 160, 722], [33, 190, 780 + extra]),
                ([-11, 167, 712], [-43, 219, 749 + extra]),
                ([7, 210, 677], [-14, 269 + extra, 704]),
            ] {
                self.point_tuft(k, Bone, p, q, [21, 0, 1], 17.);
            }
        }
        if guard {
            self.plate(
                k,
                Trim,
                Metal,
                [0, 17, 3],
                &[
                    [75, 191, 686],
                    [6, 164, 813],
                    [-42, 178, 790],
                    [-58, 204, 665],
                    [10, 225, 620],
                ],
            );
            self.plate(
                k,
                Accent,
                Dark,
                [0, 8, 2],
                &[
                    [26, 208, 708],
                    [4, 199, 767],
                    [-16, 212, 703],
                    [6, 231, 666],
                ],
            );
        }
        if trophy {
            self.plate(
                k,
                Bone,
                Bone,
                [17, 12, 1],
                &[
                    [114, 109, 704],
                    [102, 152, 725],
                    [107, 187, 696],
                    [117, 182, 663],
                    [124, 147, 624],
                    [119, 116, 660],
                ],
            );
            for y in [134, 164] {
                self.plate(
                    k,
                    Dark,
                    Bone,
                    [17, 5, 1],
                    &[
                        [121, y - 11, 692],
                        [119, y + 10, 694],
                        [124, y + 6, 677],
                        [125, y - 5, 674],
                    ],
                );
                self.point_tuft(k, Bone, [137, y, 660], [136, y, 610], [0, 9, 1], 8.);
            }
        }
    }

    fn vambrace(&mut self) {
        let k = self.limb("forearm");
        self.plate(
            k,
            Metal,
            Trim,
            [0, 15, 12],
            &[
                [31, 230, 554],
                [80, 253, 568],
                [171, 278, 512],
                [157, 289, 464],
                [77, 261, 472],
            ],
        );
        self.plate(
            k,
            Rank,
            Dark,
            [1, 10, 5],
            &[
                [55, 257, 551],
                [95, 274, 549],
                [159, 298, 503],
                [119, 291, 502],
            ],
        );
        self.point_tuft(k, Trim, [80, 262, 525], [13, 313, 561], [7, 0, 26], 16.);
        self.point_tuft(k, Accent, [115, 287, 518], [114, 297, 521], [9, 1, -6], 6.);
    }

    fn greave(&mut self) {
        let k = self.limb("calf");
        self.plate(
            k,
            Metal,
            Trim,
            [18, 3, -6],
            &[
                [140, 60, 237],
                [157, 100, 209],
                [137, 146, 239],
                [85, 146, 156],
                [54, 112, 68],
                [63, 68, 75],
                [91, 40, 147],
            ],
        );
        self.plate(
            k,
            Rank,
            Dark,
            [10, 1, -5],
            &[
                [162, 100, 205],
                [133, 133, 184],
                [90, 97, 100],
                [134, 66, 182],
            ],
        );
        self.plate(
            k,
            Accent,
            Metal,
            [18, 0, -7],
            &[
                [144, 99, 169],
                [129, 112, 155],
                [106, 97, 119],
                [129, 83, 155],
            ],
        );
        self.point_tuft(k, Trim, [99, 134, 187], [127, 175, 275], [20, 1, -4], 16.);
    }

    fn helmet(&mut self, perm: &str) {
        let h = self.bone("head");
        if perm == "tartarus" {
            // Swept crest with broken tips and a narrow bound root.
            self.plate(
                h,
                Trim,
                Dark,
                [0, 0, 12],
                &[
                    [143, -14, 817],
                    [150, 0, 816],
                    [143, 14, 817],
                    [64, 18, 839],
                    [10, 0, 828],
                    [64, -18, 839],
                ],
            );
            for (x, z, height) in [
                (138, 822, 58),
                (119, 834, 66),
                (95, 841, 62),
                (68, 841, 52),
                (39, 832, 44),
                (15, 822, 33),
            ] {
                self.point_tuft(
                    h,
                    Fur,
                    [x, 0, z - 6],
                    [x - 40, 0, z + height],
                    [19, 0, 0],
                    16.,
                );
            }
            return;
        }
        let guard = perm == "honor_on";
        self.contour(
            Metal,
            10,
            &[
                (h, [91, 0, 806], 76, 72),
                (h, [83, 0, 827], 81, 75),
                (h, [68, 0, 848], 58, 56),
                (h, [54, 0, 853], 27, 30),
            ],
        );
        self.plate(
            h,
            if guard { Rank } else { Metal },
            Trim,
            [10, 0, 8],
            &[
                [164, 0, 791],
                [147, 46, 815],
                [97, 36, 850],
                [62, 0, 857],
                [97, -36, 850],
                [147, -46, 815],
            ],
        );
        self.plate(
            h,
            Trim,
            Dark,
            [9, 0, 6],
            &[
                [178, 0, 804],
                [154, 15, 835],
                [107, 0, 863],
                [154, -15, 835],
            ],
        );
    }

    fn ear_guard(&mut self, guard: bool) {
        let h = self.bone("head");
        self.plate(
            h,
            Metal,
            Trim,
            [6, 10, 1],
            &[
                [140, 49, 816],
                [79, 74, 833],
                [64, 78, 780],
                [115, 67, 744],
                [139, 56, 776],
            ],
        );
        if guard {
            self.plate(
                h,
                Rank,
                Trim,
                [3, 12, 4],
                &[
                    [144, 48, 807],
                    [49, 80, 904],
                    [7, 91, 908],
                    [30, 95, 833],
                    [103, 81, 764],
                ],
            );
            self.plate(
                h,
                Trim,
                Metal,
                [6, 7, 4],
                &[[146, 59, 815], [47, 93, 907], [36, 99, 892], [113, 86, 805]],
            );
        }
    }

    fn sensor(&mut self, guard: bool) {
        let h = self.bone("head");
        let y = if guard { 98 } else { 82 };
        self.loft(
            Dark,
            6,
            Z,
            None,
            &[
                (h, [98., 47., 782.], 18., 20.),
                (h, [98., y as f32 - 7., 782.], 14., 15.),
            ],
        );
        self.plate(
            h,
            Metal,
            Dark,
            [0, 13, 0],
            &[
                [81, y - 11, 798],
                [112, y - 11, 799],
                [124, y - 11, 780],
                [109, y - 11, 765],
                [84, y - 11, 771],
            ],
        );
        self.plate(
            h,
            Accent,
            Trim,
            [2, 6, 0],
            &[
                [94, y + 4, 793],
                [111, y + 4, 786],
                [107, y + 4, 775],
                [90, y + 4, 781],
            ],
        );
    }

    fn standard(&mut self) {
        let k = self.bone("spine1");
        // Continue the flag_attach marker line over the left shoulder.
        self.loft(
            Metal,
            6,
            Y,
            None,
            &[
                (k, [-86., 55., 625.], 14., 14.),
                (k, [-58., 78., 791.], 9., 9.),
                (k, [-30., 100., 947.], 7., 7.),
            ],
        );
        self.point_tuft(k, Trim, [-31, 100, 943], [-24, 107, 984], [0, 16, 0], 11.);
        self.plate(
            k,
            Rank,
            Trim,
            [7, 1, 0],
            &[
                [-29, 98, 943],
                [-49, 197, 935],
                [-70, 246, 909],
                [-78, 227, 869],
                [-78, 188, 846],
                [-43, 90, 869],
            ],
        );
        self.plate(
            k,
            Trim,
            Metal,
            [5, 1, 0],
            &[
                [-39, 130, 909],
                [-48, 169, 928],
                [-64, 210, 898],
                [-61, 172, 865],
            ],
        );
        self.plate(
            k,
            Dark,
            Rank,
            [4, 0, 0],
            &[
                [-39, 155, 906],
                [-43, 170, 915],
                [-50, 190, 899],
                [-47, 171, 885],
            ],
        );
        self.point_tuft(k, Rank, [-70, 212, 866], [-93, 247, 798], [0, 18, 0], 5.);
        self.point_tuft(k, Rank, [-58, 155, 862], [-76, 182, 817], [0, 19, 0], 5.);
    }
}

/// One call per source region/permutation pair. Bare slots intentionally
/// have no section. In particular the head, jaw and eyes survive helmet loss.
pub(super) fn build(rig: &Rig, region: &str, permutation: &str) -> Vec<Triangle> {
    let mut mesh = Mesh {
        rig,
        side: 1.,
        tris: Vec::new(),
    };

    match (region, permutation) {
        ("body", "default") => {
            mesh.trunk();
            mesh.both(|m| {
                m.harness();
                m.leg();
                m.arm();
            });
        }
        ("head", "default") => {
            mesh.head();
            mesh.both(Mesh::expression);
        }
        ("hair", "default") => {
            mesh.mane();
            mesh.both(Mesh::locks);
        }
        ("helmet", "default" | "honor_on" | "tartarus") => {
            mesh.helmet(permutation);
            if permutation != "tartarus" {
                mesh.both(|m| m.ear_guard(permutation == "honor_on"));
            }
        }
        ("sh_armor", "default" | "honor_on" | "tartarus" | "skull") => {
            mesh.both(|m| m.shoulder(permutation))
        }
        ("hg_arm", "honor_on") => mesh.both(Mesh::vambrace),
        ("hg_legs", "honor_on") => mesh.both(Mesh::greave),
        ("sensors", "default" | "honor_on") => mesh.both(|m| m.sensor(permutation == "honor_on")),
        ("flag", "captain") => mesh.standard(),
        _ => {}
    }
    mesh.tris
}
