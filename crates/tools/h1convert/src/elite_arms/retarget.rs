//! Fit the two retail Elite sections to the cyborg's first-person bind pose.
//! Both rigs point +X down each phalanx. Their artist-authored local Y/Z axes
//! differ by up to a quarter turn, even on fingers pointing the same way.
//! Align the bones by direction, preserving the roll of the visible claws.

use h1_assets::models::{
    h1::{Node, Vertex},
    mode::{quat_matrix, world_transforms},
};
use tags::model::{RenderModelGeometry, Section};

type Vec3 = [f32; 3];
type Rotation = [[f32; 3]; 3];
type World = (Rotation, Vec3);

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Vec3, b: Vec3) -> f32 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn unit(a: Vec3) -> Result<Vec3, String> {
    let len = dot(a, a).sqrt();
    if !(len.is_finite() && len > 1e-8) {
        return Err("non-finite or zero-length bind vector".into());
    }
    Ok(a.map(|x| x / len))
}

/// The minimum rotation taking the measured source bone to its target axis.
fn align(a: Vec3, b: Vec3) -> Result<Rotation, String> {
    let (a, b) = (unit(a)?, unit(b)?);
    let q = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
        1.0 + dot(a, b),
    ];
    let norm = q.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm < 1e-5 {
        return Err("opposite bind axes have ambiguous roll".into());
    }
    Ok(quat_matrix(q.map(|x| x / norm)))
}

struct Joint {
    from: Vec3,
    to: Vec3,
    rotation: Rotation,
    scale: f32,
}

impl Joint {
    fn vector(&self, v: Vec3) -> Vec3 {
        self.rotation.map(|row| dot(row, v))
    }
    fn point(&self, v: Vec3) -> Vec3 {
        let local = self.vector(sub(v, self.from));
        std::array::from_fn(|i| self.to[i] + local[i] * self.scale)
    }
}

// Source segments carry a continuously varying bind deformation. Retail skin
// weights can jump from 100% index to 100% ring across the same webbing. They
// control animation, but applying them directly to fit differently sized
// knuckles pulls that short edge apart before animation even starts.
struct Segment {
    joint: Joint,
    axis: Vec3,
    length2: f32,
}

struct Hand {
    segments: Vec<Segment>,
    radius2: f32,
}

impl Hand {
    fn point(&self, p: Vec3) -> Vec3 {
        let mut sum = [0.; 3];
        let mut total = 0.;
        for seg in &self.segments {
            let rel = sub(p, seg.joint.from);
            let t = (dot(rel, seg.axis) / seg.length2).clamp(0., 1.);
            let perpendicular = std::array::from_fn(|i| rel[i] - seg.axis[i] * t);
            let d2 = dot(perpendicular, perpendicular) + self.radius2;
            let w = 1. / (d2 * d2 * d2.sqrt());
            let at = seg.joint.point(p);
            for i in 0..3 {
                sum[i] += w * at[i];
            }
            total += w;
        }
        sum.map(|x| x / total)
    }

    /// The local derivative of the bind deformation sends tangents along
    /// the fitted surface. The normal comes from their cross product with
    /// the source tangent frame's handedness (including mirrored islands).
    fn basis(&self, p: Vec3, n: Vec3, b: Vec3, t: Vec3) -> Result<[Vec3; 3], String> {
        let derivative = |v: Vec3| {
            let step = self.radius2.sqrt() * 0.01;
            let lo = self.point(std::array::from_fn(|i| p[i] - step * v[i]));
            let hi = self.point(std::array::from_fn(|i| p[i] + step * v[i]));
            unit(sub(hi, lo))
        };
        let tangent = derivative(t)?;
        let binormal = derivative(b)?;
        let determinant = dot(cross(t, b), n);
        if !(determinant.is_finite() && determinant.abs() > 1e-5) {
            return Err("invalid Elite tangent frame".into());
        }
        let handedness = determinant.signum();
        let normal = unit(cross(tangent, binormal))?.map(|x| x * handedness);
        let binormal = cross(normal, tangent).map(|x| x * handedness);
        Ok([normal, binormal, tangent])
    }
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(super) struct Rig {
    // Source node index -> target index and the hand it can deform.
    binding: Vec<(i16, Option<usize>)>,
    hands: [Hand; 2],
}

/// Retail spellings in the 37-node cyborg first-person model. `validate`
/// checks the entire expected name set before looking up influences.
fn target_name(name: &str) -> String {
    match name {
        "base" => "frame bone24".into(),
        "l_hand" => "frame l wriste".into(),
        "r_hand" => "frame r wriste".into(),
        "l_middle_low" => "frame l middlelow".into(),
        _ => format!("frame {}", name.replace('_', " ")),
    }
}

fn forward(frame: World) -> Vec3 {
    frame.0.map(|row| row[0])
}

/// Check the exact parent of every joint, including the unweighted middle
/// finger. This also excludes cycles and extra/missing nodes before composing
/// world transforms, whose shared helper otherwise accepts broken parents.
fn validate(nodes: &[Node], cyborg: bool) -> Result<(), String> {
    let mut skeleton = vec![("base".to_owned(), None)];
    for side in ["l", "r"] {
        for (joint, parent) in [
            ("upperarm", "base"),
            ("forearm", "upperarm"),
            ("hand", "forearm"),
        ] {
            let parent = if parent == "base" {
                parent.to_owned()
            } else {
                format!("{side}_{parent}")
            };
            skeleton.push((format!("{side}_{joint}"), Some(parent)));
        }
        for finger in ["thumb", "index", "middle", "ring", "pinky"] {
            if finger == "middle" && !cyborg {
                continue;
            }
            let mut parent = format!("{side}_hand");
            for link in ["low", "mid", "tip"] {
                let name = format!("{side}_{finger}_{link}");
                skeleton.push((name.clone(), Some(parent)));
                parent = name;
            }
        }
    }
    if nodes.len() != skeleton.len() {
        return Err(format!(
            "expected {} first-person nodes, found {}",
            skeleton.len(),
            nodes.len()
        ));
    }
    let native_name = |n: &str| if cyborg { target_name(n) } else { n.to_owned() };
    for (name, parent) in skeleton {
        let name = native_name(&name);
        let matches: Vec<_> = nodes.iter().filter(|n| n.name == name).collect();
        let [node] = matches.as_slice() else {
            return Err(format!("expected exactly one first-person joint {name}"));
        };
        let expected = parent.as_deref().map(native_name);
        let actual = if node.parent == -1 {
            None
        } else {
            let p = usize::try_from(node.parent)
                .ok()
                .and_then(|i| nodes.get(i))
                .ok_or_else(|| format!("invalid parent {} for {name}", node.parent))?;
            Some(p.name.as_str())
        };
        if expected.as_deref() != actual {
            return Err(format!(
                "wrong parent of {name}: {actual:?}, expected {expected:?}"
            ));
        }
        let norm: f32 = node.rotation.iter().map(|x| x * x).sum();
        if !node.translation.iter().all(|x| x.is_finite()) || !(0.999..=1.001).contains(&norm) {
            return Err(format!("invalid bind transform of {name}"));
        }
    }
    Ok(())
}

impl Rig {
    pub(super) fn new(elite: &RenderModelGeometry, target: &[Node]) -> Result<Self, String> {
        let source = elite
            .nodes
            .iter()
            .map(|n| {
                if n.wire.unknown_028[0] != 1.0 {
                    return Err(format!("non-unit Elite bind scale on {:?}", n.name));
                }
                Ok(Node {
                    name: n
                        .name
                        .clone()
                        .ok_or_else(|| "unnamed Elite node".to_owned())?,
                    parent: n.wire.parent_index,
                    first_child: n.wire.first_child_index,
                    next_sibling: n.wire.next_sibling_index,
                    translation: n.wire.translation,
                    rotation: n.wire.orientation,
                    distance_from_parent: 0.,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        validate(&source, false)?;
        validate(target, true)?;
        let frames = |nodes: &[Node]| {
            world_transforms(
                &nodes
                    .iter()
                    .map(|n| (n.parent, n.rotation, n.translation))
                    .collect::<Vec<_>>(),
            )
        };
        let (from, to) = (frames(&source), frames(target));
        let index = |name: &str| {
            source
                .iter()
                .position(|n| n.name == name)
                .ok_or_else(|| format!("missing Elite joint {name}"))
        };
        let binding = source
            .iter()
            .map(|n| {
                let wanted = target_name(&n.name);
                target
                    .iter()
                    .position(|n| n.name == wanted)
                    .map(|i| {
                        (
                            i as i16,
                            match n.name.as_bytes()[0] {
                                b'l' => Some(0),
                                b'r' => Some(1),
                                _ => None,
                            },
                        )
                    })
                    .ok_or_else(|| format!("missing cyborg joint {wanted}"))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let hand = |side: &str| -> Result<Hand, String> {
            let mut segments = Vec::new();
            let mut add = |name: &str, end: &str, tip: bool| -> Result<(), String> {
                let i = index(&format!("{side}_{name}"))?;
                let j = index(&format!("{side}_{end}"))?;
                let target_i = binding[i].0 as usize;
                let a = sub(from[j].1, from[i].1);
                let b = sub(to[binding[j].0 as usize].1, to[target_i].1);
                let (length2, target_len2) = (dot(a, a), dot(b, b));
                let scale = (target_len2 / length2).sqrt();
                if !(scale.is_finite() && scale > 0.) {
                    return Err(format!("invalid bind length at {name}"));
                }
                // A terminal claw continues down its own +X. It takes its
                // length ratio from the preceding (mid -> tip) phalanx.
                let (axis, b) = if tip {
                    (
                        forward(from[i]).map(|x| x * length2.sqrt()),
                        forward(to[target_i]),
                    )
                } else {
                    (a, b)
                };
                let rotation = align(axis, b)?;
                segments.push(Segment {
                    joint: Joint {
                        from: from[i].1,
                        to: to[target_i].1,
                        rotation,
                        scale,
                    },
                    length2: dot(axis, axis),
                    axis,
                });
                Ok(())
            };
            add("upperarm", "forearm", false)?;
            add("forearm", "hand", false)?;
            for finger in ["thumb", "index", "ring", "pinky"] {
                let (low, mid, tip) = (
                    format!("{finger}_low"),
                    format!("{finger}_mid"),
                    format!("{finger}_tip"),
                );
                add("hand", &low, false)?;
                add(&low, &mid, false)?;
                add(&mid, &tip, false)?;
                add(&tip, &mid, true)?;
            }
            // Blend over the width between the two long knuckles. This keeps
            // the webbing smooth while each distal segment follows its claw.
            let width = sub(
                from[index(&format!("{side}_index_low"))?].1,
                from[index(&format!("{side}_ring_low"))?].1,
            );
            let radius2 = dot(width, width);
            if !(radius2.is_finite() && radius2 > 1e-8) {
                return Err(format!("invalid {side} knuckle spacing"));
            }
            Ok(Hand { segments, radius2 })
        };
        let hands = [hand("l")?, hand("r")?];
        Ok(Self { binding, hands })
    }

    pub(super) fn model_node(&self, source: u8) -> Result<u8, String> {
        self.binding
            .get(usize::from(source))
            .map(|&(target, _)| target as u8)
            .ok_or_else(|| format!("invalid Elite model node {source}"))
    }

    pub(super) fn bind_point(&self, side: usize, pos: Vec3) -> Result<Vec3, String> {
        let hand = self
            .hands
            .get(side)
            .ok_or_else(|| format!("invalid Elite arm section {side}"))?;
        if !pos.iter().all(|v| v.is_finite()) {
            return Err("non-finite Elite part centroid".into());
        }
        Ok(hand.point(pos))
    }

    pub(super) fn vertex(&self, section: &Section, i: usize) -> Result<Vertex, String> {
        let v = &section.vertices;
        let missing = || format!("missing Elite vertex attributes at {i}");
        let p = *v.positions.get(i).ok_or_else(missing)?;
        let n = *v.normals.get(i).ok_or_else(missing)?;
        let b = *v.binormals.get(i).ok_or_else(missing)?;
        let t = *v.tangents.get(i).ok_or_else(missing)?;
        let uv = *v.texcoords.get(i).ok_or_else(missing)?;
        let nodes = v.node_indices.get(i).ok_or_else(missing)?;
        let weights = normalized(*v.node_weights.get(i).ok_or_else(missing)?)?;
        if weights[2..] != [0., 0.] {
            return Err(format!("vertex {i}: expected retail two-node arms skin"));
        }
        let mut out_nodes = [-1; 2];
        let mut side = None;
        for k in 0..2 {
            if weights[k] == 0. {
                continue;
            }
            let local = nodes[k];
            let source = if section.node_map.is_empty() {
                local
            } else {
                *section
                    .node_map
                    .get(usize::from(local))
                    .ok_or_else(|| format!("vertex {i}: invalid Elite palette index {local}"))?
            };
            let &(target, Some(hand)) = self.binding.get(usize::from(source)).ok_or_else(|| {
                format!("vertex {i}: invalid Elite joint or unsupported blend row {source}")
            })?
            else {
                return Err(format!("vertex {i}: weighted to Elite base"));
            };
            if side.replace(hand).is_some_and(|s| s != hand) {
                return Err(format!("vertex {i}: mixed left and right hand influences"));
            }
            out_nodes[k] = target;
        }
        let hand =
            &self.hands[side.ok_or_else(|| format!("vertex {i}: no Elite skin influence"))?];
        let [normal, binormal, tangent] = hand
            .basis(p, n, b, t)
            .map_err(|e| format!("vertex {i}: {e}"))?;
        Ok(Vertex {
            position: hand.point(p),
            normal,
            binormal,
            tangent,
            texcoord: uv,
            nodes: out_nodes,
            weights: [weights[0], weights[1]],
        })
    }
}

/// Retail quantizes weights independently. The 1,376 source vertices total
/// 254, 255 or 256 byte units. Normalize before emitting the two-node skin stream.
fn normalized(w: [f32; 4]) -> Result<[f32; 4], String> {
    let sum = w.iter().sum::<f32>();
    if w.iter().any(|v| !v.is_finite() || !(0.0..=1.0).contains(v)) || sum <= 0.0 {
        return Err("invalid Elite skin weights".into());
    }
    Ok(w.map(|x| x / sum))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phalanx_maps_both_joints_and_preserves_a_claws_roll() {
        let joint = Joint {
            from: [2., 3., 1.],
            to: [-2., 1., 0.],
            rotation: align([1., 0., 0.], [0., 1., 0.]).unwrap(),
            scale: 0.5,
        };
        for (p, want) in [
            ([2., 3., 1.], [-2., 1., 0.]),
            ([4., 3., 1.], [-2., 2., 0.]),
            ([2., 3., 2.], [-2., 1., 0.5]),
        ] {
            assert!(
                joint
                    .point(p)
                    .into_iter()
                    .zip(want)
                    .all(|(a, b)| (a - b).abs() < 1e-6)
            );
        }
    }

    #[test]
    fn independently_quantized_retail_weights_sum_to_one() {
        for pair in [[126, 128], [127, 128], [128, 128], [0, 255]] {
            let w = normalized([pair[0] as f32 / 255., pair[1] as f32 / 255., 0., 0.]).unwrap();
            assert!((w.iter().sum::<f32>() - 1.).abs() < 1e-6);
            assert_eq!(w[2..], [0., 0.]);
        }
        assert!(normalized([0.; 4]).is_err());
    }
}
