//! Skin the Elite biped's shoulder-cut arms to the cyborg first-person rig.
//! The biped has a rigid wrist and four already-curled digits. Their welded
//! mesh rings supply the joints that are absent from its node palette.

use std::collections::{BTreeMap, BTreeSet};

use h1_assets::models::{
    h1::{self, Model, Node, Part, Vertex},
    mode::world_transforms,
};

type Vec3 = [f32; 3];
type World = ([[f32; 3]; 3], Vec3);
type Point = [i32; 3];

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn add(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i])
}
fn mul(a: Vec3, s: f32) -> Vec3 {
    a.map(|v| v * s)
}
fn dot(a: Vec3, b: Vec3) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn length(v: Vec3) -> f32 {
    dot(v, v).sqrt()
}
fn unit(v: Vec3) -> Result<Vec3, String> {
    let len = length(v);
    if !len.is_finite() || len < 1e-7 {
        return Err("invalid Elite bind axis".into());
    }
    Ok(mul(v, 1. / len))
}
fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn axes(forward: Vec3, across: Vec3) -> Result<[Vec3; 3], String> {
    let x = unit(forward)?;
    let y = unit(cross(across, x))?;
    Ok([x, y, cross(x, y)])
}
fn key(p: Vec3) -> Point {
    p.map(|x| (x * 1e6).round() as i32)
}

#[derive(Clone, Copy)]
struct Fit {
    source: Vec3,
    target: Vec3,
    source_axes: [Vec3; 3],
    target_axes: [Vec3; 3],
    scale: f32,
}
impl Fit {
    fn vector(&self, v: Vec3) -> Vec3 {
        let local = self.source_axes.map(|axis| dot(axis, v));
        std::array::from_fn(|i| (0..3).map(|j| self.target_axes[j][i] * local[j]).sum())
    }
    fn point(&self, p: Vec3) -> Vec3 {
        add(
            self.target,
            mul(self.vector(sub(p, self.source)), self.scale),
        )
    }
}

fn node(nodes: &[Node], name: &str) -> Result<usize, String> {
    let mut found = nodes.iter().enumerate().filter(|(_, n)| n.name == name);
    match (found.next(), found.next()) {
        (Some((i, _)), None) => Ok(i),
        _ => Err(format!("expected one rig node {name:?}")),
    }
}
fn checked_node(nodes: &[Node], name: &str, parent: i16) -> Result<usize, String> {
    let i = node(nodes, name)?;
    if nodes[i].parent != parent {
        return Err(format!("unexpected parent of {name}"));
    }
    Ok(i)
}
fn frames(nodes: &[Node]) -> Result<Vec<World>, String> {
    for node in nodes {
        let q2 = node.rotation.iter().map(|q| q * q).sum::<f32>();
        if !node.translation.iter().all(|v| v.is_finite()) || !(0.999..=1.001).contains(&q2) {
            return Err(format!("invalid bind transform for {}", node.name));
        }
        let mut parent = node.parent;
        let mut depth = 0;
        while parent != -1 {
            let ancestor = usize::try_from(parent)
                .ok()
                .and_then(|i| nodes.get(i))
                .ok_or_else(|| format!("invalid bind parent of {}", node.name))?;
            depth += 1;
            if depth >= nodes.len() {
                return Err(format!("cyclic bind pose at {}", node.name));
            }
            parent = ancestor.parent;
        }
    }
    Ok(world_transforms(
        &nodes
            .iter()
            .map(|n| (n.parent, n.rotation, n.translation))
            .collect::<Vec<_>>(),
    ))
}

const DIGITS: [&str; 4] = ["thumb", "index", "ring", "pinky"];
// Artist landmarks on the end of each closed claw, in the left wrist frame,
// thousandths of one world unit. The right hand mirrors wrist Z. The long
// central digits terminate in an edge; the opposing short digits in a point.
// Positions identify these six vertices. Each ring and its center come
// from the selected retail section on that side.
const CLAW_ENDS: [&[[i16; 3]]; 4] = [
    &[[92, 31, -20]],
    &[[75, 45, -5], [75, 43, -12]],
    &[[75, 45, 7], [76, 44, 12]],
    &[[88, 31, 24]],
];

struct Ring {
    points: BTreeSet<Point>,
    center: Vec3,
}

/// Walk inward from the nail. Weld positions across UV and normal seams.
/// This separates the bent-back nail from the finger base even where the
/// two are close in bind space.
fn digit_rings(part: &Part, wrist: World, side: usize) -> Result<Vec<Vec<Ring>>, String> {
    let mut pos = BTreeMap::new();
    let mut adjacent = BTreeMap::<Point, BTreeSet<Point>>::new();
    for tri in h1::strip_triangles(&part.strip) {
        let mut points = [[0; 3]; 3];
        for (i, j) in tri.into_iter().enumerate() {
            let p = part
                .vertices
                .get(j as usize)
                .ok_or("Elite arm index out of bounds")?
                .position;
            if p.iter().any(|v| !v.is_finite()) {
                return Err("invalid Elite vertex".into());
            }
            points[i] = key(p);
            pos.insert(points[i], p);
        }
        for p in points {
            adjacent.entry(p).or_default().extend(points);
        }
    }

    let mut digits = Vec::new();
    for (finger, landmarks) in CLAW_ENDS.iter().enumerate() {
        let mut front = BTreeSet::new();
        for mark in *landmarks {
            let local = mark.map(|v| f32::from(v) * 0.001);
            let local = [
                local[0],
                local[1],
                local[2] * if side == 0 { 1. } else { -1. },
            ];
            let world = add(wrist.1, wrist.0.map(|axis| dot(axis, local)));
            let matches: Vec<_> = pos
                .iter()
                .filter(|(_, p)| length(sub(**p, world)) < 0.002)
                .collect();
            let [candidate] = matches.as_slice() else {
                return Err(format!(
                    "unresolved Elite {} claw landmark {mark:?} on side {side}",
                    DIGITS[finger]
                ));
            };
            front.insert(*candidate.0);
        }
        let expected: &[usize] = if landmarks.len() == 1 {
            &[1, 3, 4]
        } else {
            &[2, 4, 4, 4]
        };
        let mut rings = Vec::new();
        let mut seen = front.clone();
        for &count in expected {
            if front.len() != count {
                return Err(format!(
                    "Elite {} claw ring has {} points, expected {count}",
                    DIGITS[finger],
                    front.len()
                ));
            }
            let center = mul(
                front.iter().fold([0.; 3], |sum, p| add(sum, pos[p])),
                1. / count as f32,
            );
            let next = front
                .iter()
                .flat_map(|p| &adjacent[p])
                .filter(|p| !seen.contains(*p))
                .copied()
                .collect::<BTreeSet<_>>();
            rings.push(Ring {
                points: front,
                center,
            });
            seen.extend(&next);
            front = next;
        }
        rings.reverse();
        digits.push(rings);
    }
    Ok(digits)
}

#[derive(Clone, Copy)]
struct FingerBind {
    fit: Fit,
    nodes: [i16; 2],
    weights: [f32; 2],
}
struct Hand {
    // upper arm, forearm, wrist in both palettes
    source: [usize; 3],
    target: [usize; 3],
    limb_fit: [Fit; 3],
    fingers: BTreeMap<Point, Vec<FingerBind>>,
}

impl Hand {
    fn new(
        model: &Model,
        target: &[Node],
        src: &[World],
        dst: &[World],
        part: &Part,
        side: usize,
    ) -> Result<Self, String> {
        let s = ["l", "r"][side];
        let mut source = [0; 3];
        let mut target_ids = [0; 3];
        let mut parent = node(&model.nodes, &format!("bip01 {s} clavicle"))? as i16;
        let mut parent_fp = checked_node(target, "frame bone24", -1)? as i16;
        for (i, (a, b)) in [
            ("upperarm", "upperarm"),
            ("forearm", "forearm"),
            ("hand", "wriste"),
        ]
        .into_iter()
        .enumerate()
        {
            source[i] = checked_node(&model.nodes, &format!("bip01 {s} {a}"), parent)?;
            target_ids[i] = checked_node(target, &format!("frame {s} {b}"), parent_fp)?;
            parent = source[i] as i16;
            parent_fp = target_ids[i] as i16;
        }

        let mut chains = [[0; 3]; 4];
        for name in ["thumb", "index", "middle", "ring", "pinky"] {
            let mut ids = [0; 3];
            let mut parent = target_ids[2] as i16;
            for (j, link) in ["low", "mid", "tip"].into_iter().enumerate() {
                let name = if (s, name, link) == ("l", "middle", "low") {
                    "frame l middlelow".into()
                } else {
                    format!("frame {s} {name} {link}")
                };
                ids[j] = checked_node(target, &name, parent)?;
                parent = ids[j] as i16;
            }
            if let Some(i) = DIGITS.iter().position(|&n| n == name) {
                chains[i] = ids;
            }
        }

        let rings = digit_rings(part, src[source[2]], side)?;
        let across = sub(rings[2][0].center, rings[1][0].center);
        let fp_across = sub(dst[chains[2][0]].1, dst[chains[1][0]].1);
        let fit = |from: Vec3, to: Vec3, a: Vec3, b: Vec3, scale: f32| -> Result<Fit, String> {
            Ok(Fit {
                source: from,
                target: to,
                source_axes: axes(a, across)?,
                target_axes: axes(b, fp_across)?,
                scale,
            })
        };
        let wrist = src[source[2]].1;
        let fp_wrist = dst[target_ids[2]].1;
        let palm = sub(mul(add(rings[1][0].center, rings[2][0].center), 0.5), wrist);
        let fp_palm = sub(
            mul(add(dst[chains[1][0]].1, dst[chains[2][0]].1), 0.5),
            fp_wrist,
        );
        let palm_scale = length(fp_palm) / length(palm);
        let mut limb_fit = [fit(wrist, fp_wrist, palm, fp_palm, palm_scale)?; 3];
        for i in 0..2 {
            let a = sub(src[source[i + 1]].1, src[source[i]].1);
            let b = sub(dst[target_ids[i + 1]].1, dst[target_ids[i]].1);
            limb_fit[i] = fit(
                src[source[i]].1,
                dst[target_ids[i]].1,
                a,
                b,
                length(b) / length(a),
            )?;
        }

        let mut fingers = BTreeMap::<Point, Vec<FingerBind>>::new();
        for (finger, rings) in rings.iter().enumerate() {
            let chain = chains[finger];
            let [low, mid, tip] = chain.map(|j| dst[j].1);
            let direction = dst[chain[2]].0.map(|row| row[0]);
            let source_points = rings.iter().map(|ring| ring.center).collect::<Vec<_>>();
            // The low ring is part of the continuous palm. Its 50/50 wrist
            // and finger weights also determine the center in the bind fit.
            // Pulling this whole ring to the human knuckle folds the web.
            let low_ring = mul(add(low, limb_fit[2].point(source_points[0])), 0.5);
            let mut radial_scale = palm_scale;
            let dst_points = if rings.len() == 3 {
                // Short opposing claws have only a base, a nail-base ring
                // and an apex. Fit the original cone's aspect ratio. The
                // tip joint sits three quarters of the way along the cone,
                // giving it a lever without adding a full extra phalanx.
                let first = length(sub(source_points[1], source_points[0]));
                let cone = length(sub(source_points[2], source_points[1]));
                let proximal = length(sub(mid, low));
                let distal = length(sub(tip, mid));
                radial_scale = (proximal + distal) / (first + 0.75 * cone);
                let along = first * radial_scale;
                let nail_base = if along <= proximal {
                    add(low, mul(unit(sub(mid, low))?, along))
                } else {
                    add(mid, mul(unit(sub(tip, mid))?, along - proximal))
                };
                let end = add(tip, mul(direction, 0.25 * cone * radial_scale));
                vec![low_ring, nail_base, end]
            } else {
                let nail = length(sub(source_points[3], source_points[2]));
                vec![
                    low_ring,
                    mid,
                    tip,
                    add(tip, mul(direction, nail * palm_scale)),
                ]
            };
            let tangent = |a: &[Vec3], i: usize| -> Result<Vec3, String> {
                if i == 0 {
                    unit(sub(a[1], a[0]))
                } else if i + 1 == a.len() {
                    unit(sub(a[i], a[i - 1]))
                } else {
                    unit(add(unit(sub(a[i], a[i - 1]))?, unit(sub(a[i + 1], a[i]))?))
                }
            };
            for (i, ring) in rings.iter().enumerate() {
                let terminal = i + 1 == rings.len();
                let (nodes, weights) = if terminal {
                    ([chain[2] as i16, -1], [1., 0.])
                } else {
                    (
                        [
                            if i == 0 {
                                target_ids[2] as i16
                            } else {
                                chain[i - 1] as i16
                            },
                            chain[i] as i16,
                        ],
                        [0.5, 0.5],
                    )
                };
                let bind = FingerBind {
                    fit: fit(
                        ring.center,
                        dst_points[i],
                        tangent(&source_points, i)?,
                        tangent(&dst_points, i)?,
                        radial_scale,
                    )?,
                    nodes,
                    weights,
                };
                for &p in &ring.points {
                    fingers.entry(p).or_default().push(bind);
                }
            }
        }
        Ok(Self {
            source,
            target: target_ids,
            limb_fit,
            fingers,
        })
    }
}

pub(super) struct Rig {
    hands: [Hand; 2],
}
impl Rig {
    pub(super) fn new(model: &Model, target: &[Node], parts: [&Part; 2]) -> Result<Self, String> {
        if target.len() != 37 {
            return Err(format!(
                "expected 37 first-person joints, found {}",
                target.len()
            ));
        }
        let (src, dst) = (frames(&model.nodes)?, frames(target)?);
        let hand = |side| Hand::new(model, target, &src, &dst, parts[side], side);
        Ok(Self {
            hands: [hand(0)?, hand(1)?],
        })
    }

    pub(super) fn vertex(&self, side: usize, v: &Vertex) -> Result<Vertex, String> {
        let hand = self.hands.get(side).ok_or("invalid arm side")?;
        let mut out = *v;
        let sum = v.weights[0] + v.weights[1];
        if !sum.is_finite() || sum <= 0. || v.weights.iter().any(|&w| w < 0.) {
            return Err("invalid Elite arm skin weights".into());
        }
        let fits = if let Some(binds) = hand.fingers.get(&key(v.position)) {
            if v.nodes
                .iter()
                .zip(v.weights)
                .any(|(&n, w)| w > 0. && n != hand.source[2] as i16)
            {
                return Err("Elite claw geometry is not bound to its wrist".into());
            }
            match binds.as_slice() {
                [b] => {
                    out.nodes = b.nodes;
                    out.weights = b.weights;
                    [(b.fit, 1.), (b.fit, 0.)]
                }
                [a, b] if a.nodes[0] == hand.target[2] as i16 && a.nodes[0] == b.nodes[0] => {
                    // Shared webbing on the index/ring knuckle seam.
                    out.nodes = [a.nodes[1], b.nodes[1]];
                    out.weights = [0.5, 0.5];
                    [(a.fit, 0.5), (b.fit, 0.5)]
                }
                _ => return Err("overlapping Elite finger joints".into()),
            }
        } else {
            out.weights = v.weights.map(|w| w / sum);
            let mut fits = [(hand.limb_fit[0], 0.); 2];
            for i in 0..2 {
                if out.weights[i] == 0. {
                    out.nodes[i] = -1;
                    continue;
                }
                let j = hand
                    .source
                    .iter()
                    .position(|&s| s as i16 == v.nodes[i])
                    .ok_or_else(|| {
                        format!("unexpected arm skin node {} on side {side}", v.nodes[i])
                    })?;
                fits[i] = (hand.limb_fit[j], out.weights[i]);
                out.nodes[i] = hand.target[j] as i16;
            }
            fits
        };
        out.position = fits.iter().fold([0.; 3], |sum, (f, w)| {
            add(sum, mul(f.point(v.position), *w))
        });
        // A zero tangent/bitangent is present at some retail UV seams.
        // Leave that channel zero, as the ordinary biped converter does.
        let vector = |v: Vec3| -> Result<Vec3, String> {
            if v == [0.; 3] {
                return Ok(v);
            }
            unit(
                fits.iter()
                    .fold([0.; 3], |sum, (f, w)| add(sum, mul(f.vector(v), *w))),
            )
        };
        out.normal = vector(v.normal)?;
        out.tangent = vector(v.tangent)?;
        out.binormal = vector(v.binormal)?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phalanx_fit_preserves_the_roll_of_the_claw() {
        let fit = Fit {
            source: [1., 2., 3.],
            target: [0., 4., 0.],
            source_axes: axes([0., 0., -1.], [1., 0., 0.]).unwrap(),
            target_axes: axes([1., 0., 0.], [0., 0., 1.]).unwrap(),
            scale: 0.5,
        };
        assert_eq!(fit.point([1., 2., 3.]), [0., 4., 0.]);
        assert_eq!(fit.point([1., 2., 1.]), [1., 4., 0.]);
        assert_eq!(fit.point([3., 2., 3.]), [0., 4., 1.]);
    }

    #[test]
    fn preserves_normalized_retail_arm_blends_and_splits_the_knuckle_seam() {
        let fit = Fit {
            source: [0.; 3],
            target: [0.; 3],
            source_axes: axes([1., 0., 0.], [0., 0., 1.]).unwrap(),
            target_axes: axes([1., 0., 0.], [0., 0., 1.]).unwrap(),
            scale: 1.,
        };
        let knuckle = [1., 1., 1.];
        let hand = || Hand {
            source: [13, 18, 20],
            target: [1, 3, 5],
            limb_fit: [fit; 3],
            fingers: BTreeMap::from([(
                key(knuckle),
                [7, 10]
                    .map(|finger| FingerBind {
                        fit,
                        nodes: [5, finger],
                        weights: [0.5, 0.5],
                    })
                    .to_vec(),
            )]),
        };
        let rig = Rig {
            hands: [hand(), hand()],
        };
        let vertex = Vertex {
            position: [0.; 3],
            normal: [0., 0., 1.],
            tangent: [1., 0., 0.],
            binormal: [0., 1., 0.],
            texcoord: [0.25, 0.5],
            nodes: [18, 20],
            weights: [0.4, 0.6],
        };
        let wrist = rig.vertex(0, &vertex).unwrap();
        assert_eq!(wrist.nodes, [3, 5]);
        assert_eq!(wrist.weights, [0.4, 0.6]);
        let web = rig
            .vertex(
                0,
                &Vertex {
                    position: knuckle,
                    nodes: [20, -1],
                    weights: [1., 0.],
                    ..vertex
                },
            )
            .unwrap();
        assert_eq!(web.nodes, [7, 10]);
        assert_eq!(web.weights, [0.5, 0.5]);
        assert_eq!(web.texcoord, vertex.texcoord);
    }
}
