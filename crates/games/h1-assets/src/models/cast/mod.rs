//! Campaign bodies authored for the CE cast, on the installed characters'
//! animation skeletons. The import supplies names, bones and markers. Only
//! the original geometry below supplies surfaces.
//! See docs/games/h1/ai/ai-conversion.md.

use super::{Converted, h1, mode};
use std::collections::BTreeMap;
use std::io::{Error, Result};

mod brute;
mod bugger;
#[cfg(test)]
mod tests;

type V = [f32; 3];

struct Rig {
    names: Vec<String>,
    positions: Vec<V>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Material {
    Hide,
    Fur,
    Dark,
    Mouth,
    Bone,
    Eye,
    Metal,
    Trim,
    Rank,
    Accent,
    Wing,
}

#[derive(Clone, Copy)]
struct Point {
    pos: V,
    nodes: [i16; 2],
    weight: f32,
    uv: [f32; 2],
}

#[derive(Clone, Copy)]
struct Triangle {
    material: Material,
    vertices: [Point; 3],
}

/// Shader references in Material order. These are resolved against the
/// gameplay store, without a level, at import time.
pub fn shader_paths(role: &str) -> [&'static str; 11] {
    if role == "bugger" {
        let shell = r"objects\characters\bugger\shaders\bugger_exoskeleton";
        let spikes = r"objects\characters\bugger\shaders\bugger_spikes";
        let eye = r"objects\characters\bugger\shaders\bugger_eye";
        let dark = r"objects\characters\bugger\shaders\bugger_antennae";
        [
            shell,
            dark,
            dark,
            dark,
            spikes,
            eye,
            shell,
            spikes,
            shell,
            eye,
            r"objects\characters\bugger\shaders\bugger_wings",
        ]
    } else {
        let dark = r"objects\characters\brute\shaders\brute_hair";
        let iron = r"objects\characters\brute\shaders\brute_shoulder_armor";
        [
            r"objects\characters\brute\shaders\brute",
            dark,
            dark,
            r"objects\characters\brute\shaders\brute_head",
            r"objects\characters\brute\shaders\elite_skull",
            r"objects\characters\brute\shaders\tartarus_eyes",
            iron,
            r"objects\characters\brute\shaders\brute_honor_armor",
            r"objects\characters\brute\shaders\captain_flag",
            r"objects\characters\brute\shaders\brute_honor_inset_lights",
            iron,
        ]
    }
}

fn invalid(s: impl Into<String>) -> Error {
    Error::new(std::io::ErrorKind::InvalidData, s.into())
}

// The artist addresses joints by name. A malformed or different rig must
// fail the import before any part can attach to a different joint.
const BRUTE: &str = "pelvis l_thigh physics_control r_thigh spine l_calf r_calf spine1 l_foot r_foot l_clavicle neck r_clavicle l_toe r_toe l_upperarm head r_upperarm l_forearm f_l_brow_inner f_l_brow_outer f_l_cheek f_l_lip_upper f_l_mouth f_nose f_r_brow_inner f_r_brow_outer f_r_cheek f_r_lip_upper f_r_mouth jaw r_forearm l_hand f_l_lip_lower f_r_lip_lower r_hand l_index1 l_ring1 l_thumb1 r_index1 r_ring1 r_thumb1 l_index2 l_ring2 l_thumb2 r_index2 r_ring2 r_thumb2";
const BUGGER: &str = "pelvis l_hind_thigh l_hip_joint physics_control r_hind_thigh r_hip_joint tail torso l_hind_leg l_thigh r_hind_leg r_thigh l_upperarm l_wing l_wing_shell neck r_upperarm r_wing r_wing_shell l_shin r_shin l_forearm head r_forearm l_foot r_foot l_hand l_ant r_ant r_hand l_claw r_claw";

impl Rig {
    fn read(role: &str, nodes: &[h1::Node]) -> Result<Self> {
        let expected = match role {
            "brute" => BRUTE,
            "bugger" => BUGGER,
            _ => return Err(invalid(format!("unknown cast role {role}"))),
        };
        let names: Vec<_> = nodes.iter().map(|n| n.name.clone()).collect();
        for bone in expected.split_whitespace() {
            if names.iter().filter(|name| *name == bone).count() != 1 {
                return Err(invalid(format!("{role} requires exactly one {bone} joint")));
            }
        }
        if nodes.len() != expected.split_whitespace().count() {
            return Err(invalid(format!("unexpected {role} skeleton size")));
        }
        for node in nodes {
            if !node
                .rotation
                .iter()
                .chain(&node.translation)
                .all(|v| v.is_finite())
            {
                return Err(invalid(format!(
                    "{role} has non-finite joint {}",
                    node.name
                )));
            }
            let mut parent = node.parent;
            for _ in 0..nodes.len() {
                if parent == -1 {
                    break;
                }
                parent = nodes
                    .get(parent as usize)
                    .ok_or_else(|| invalid(format!("{role} has invalid parent of {}", node.name)))?
                    .parent;
            }
            if parent != -1 {
                return Err(invalid(format!("{role} has a cycle at {}", node.name)));
            }
        }
        let local: Vec<_> = nodes
            .iter()
            .map(|n| (n.parent, n.rotation, n.translation))
            .collect();
        let positions = mode::world_transforms(&local)
            .into_iter()
            .map(|(_, p)| p)
            .collect();
        Ok(Self { names, positions })
    }
}

fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross([a, b, c]: V, [x, y, z]: V) -> V {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}
fn unit(v: V) -> Option<V> {
    let len = dot(v, v).sqrt();
    (len > 1e-12 && len.is_finite()).then(|| v.map(|x| x / len))
}

/// UV derivatives define the frame, including handedness at mirrored
/// islands. At a collapsed UV tip, the longest available edge suffices.
fn frame([a, b, c]: [Point; 3]) -> Result<[V; 3]> {
    let x = sub(b.pos, a.pos);
    let y = sub(c.pos, a.pos);
    let normal = unit(cross(x, y)).ok_or_else(|| invalid("zero-area cast triangle"))?;
    let [du, dv] = [b.uv[0] - a.uv[0], b.uv[1] - a.uv[1]];
    let [eu, ev] = [c.uv[0] - a.uv[0], c.uv[1] - a.uv[1]];
    let det = du * ev - dv * eu;
    let hand = if det < 0. { -1. } else { 1. };
    let tangent = unit(std::array::from_fn(|i| hand * (ev * x[i] - dv * y[i])))
        .or_else(|| unit(if dot(x, x) > dot(y, y) { x } else { y }))
        .ok_or_else(|| invalid("invalid cast tangent"))?;
    Ok([normal, tangent, cross(normal, tangent).map(|x| x * hand)])
}

fn geometry(tris: Vec<Triangle>, bones: usize) -> Result<h1::Geometry> {
    if tris.len() > u16::MAX as usize / 3 {
        return Err(invalid("cast section exceeds the index limit"));
    }
    let mut groups = BTreeMap::<Material, Vec<_>>::new();
    for tri in tris {
        groups.entry(tri.material).or_default().push(tri.vertices);
    }
    let mut parts = Vec::new();
    for (material, faces) in groups {
        let mut vertices = Vec::with_capacity(3 * faces.len());
        let mut indices = Vec::with_capacity(faces.len());
        let mut sum = [0.; 3];
        let mut influence = vec![0.; bones];
        for face in faces {
            let [normal, tangent, binormal] = frame(face)?;
            let first = vertices.len() as u16;
            indices.push([first, first + 1, first + 2]);
            for point in face {
                let [a, b] = point.nodes;
                if a as usize >= bones
                    || (b != -1 && b as usize >= bones)
                    || (b == -1 && point.weight != 1.)
                    || !(0.0..=1.0).contains(&point.weight)
                    || !point.pos.into_iter().chain(point.uv).all(f32::is_finite)
                {
                    return Err(invalid(format!("invalid cast vertex in {material:?}")));
                }
                let weights = [point.weight, 1. - point.weight];
                influence[a as usize] += weights[0];
                if b >= 0 {
                    influence[b as usize] += weights[1];
                }
                sum = std::array::from_fn(|i| sum[i] + point.pos[i]);
                vertices.push(h1::Vertex {
                    position: point.pos,
                    normal,
                    tangent,
                    binormal,
                    texcoord: point.uv,
                    nodes: point.nodes,
                    weights,
                });
            }
        }
        let dominant = influence
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        parts.push(h1::Part {
            flags: 0,
            shader: material as i16,
            centroid_nodes: [dominant as i16, -1],
            centroid_weights: [1., 0.],
            centroid: sum.map(|v| v / vertices.len() as f32),
            vertices,
            strip: h1::triangles_strip(&indices),
        });
    }
    Ok(h1::Geometry { flags: 0, parts })
}

/// Emit a new model with the source's region and permutation ordering.
/// Deliberately bare options have no section at any detail level.
pub fn build(
    role: &str,
    name: &str,
    source: &h1::Model,
    shaders: [map::TagId; 11],
) -> Result<Converted> {
    let rig = Rig::read(role, &source.nodes)?;
    let mut model = source.clone();
    model.geometries.clear();
    model.base_map_scale = [1., 1.];
    model.shaders = (0..shaders.len())
        .map(|i| h1::ShaderRef {
            group: h1_map::Group::new(if i == Material::Wing as usize {
                b"sotr"
            } else {
                b"soso"
            }),
            tag: h1_map::TagId::NONE,
            permutation: 0,
        })
        .collect();
    let mut body = false;
    for region in &mut model.regions {
        for perm in &mut region.permutations {
            let faces = if role == "brute" {
                brute::build(&rig, &region.name, &perm.name)
            } else {
                bugger::build(&rig, &region.name, &perm.name)
            };
            perm.lods = [-1; 5];
            if faces.is_empty() {
                if role != "brute"
                    || !matches!(region.name.as_str(), "helmet" | "hg_arm" | "hg_legs")
                    || perm.name != "honor_off"
                {
                    return Err(invalid(format!(
                        "{role} has no mesh for {}/{}",
                        region.name, perm.name
                    )));
                }
                continue;
            }
            body |= region.name == "body";
            let section = geometry(faces, rig.names.len())
                .map_err(|e| invalid(format!("{role}/{}/{}: {e}", region.name, perm.name)))?;
            perm.lods = [model.geometries.len() as i16; 5];
            model.geometries.push(section);
        }
    }
    if !body {
        return Err(invalid(format!("{role} has no body surface")));
    }
    let opts = mode::ModelOptions {
        shaders: shaders.into(),
        strips: false,
    };
    mode::convert_model(&model, name, &opts).map_err(|e| invalid(format!("{name}: {e}")))
}
