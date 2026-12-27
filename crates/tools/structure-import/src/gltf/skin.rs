//! The bones of a glTF file, and which of them each vertex follows
//! (docs/apps/studio/structure-import.md, "A model of its own").
//!
//! A skinned mesh is given where its bones stand in the file, so its
//! vertices and [`Skin::bones`] are of one pose.

use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;

use super::{
    Doc, FLOAT, IDENTITY, M4, MAX_DEPTH, Read, Taken, U8, U16, array, local, mul, nodes_of_children, normal_matrix, read_as, read_err, transform_normal,
    transform_point, uint,
};
use crate::Result;
use crate::scene::Scene;

/// A bone, in the scene's space.
#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    /// Its name in the file; may be empty.
    pub name: String,
    /// The bone it hangs from, which is before it.
    pub parent: Option<usize>,
    /// Its place: rows of a 3 by 4 matrix.
    pub place: [[f64; 4]; 3],
}

/// What moves a mesh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Follows {
    /// The names of the node the mesh is of and of those above it, its own
    /// first.
    pub names: Vec<String>,
    /// The bone above it, for a mesh with no skin.
    pub bone: Option<usize>,
    /// Up to four bones a vertex and how much each moves it, most first;
    /// empty for a mesh with no skin.
    pub weights: Vec<[(usize, f32); 4]>,
}

/// The bones of a file. One [`Follows`] a mesh of its scene.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skin {
    pub bones: Vec<Joint>,
    pub meshes: Vec<Follows>,
}

/// [`super::read`] with the file's bones.
pub fn read_skinned(bytes: &[u8], dir: Option<&Path>) -> Result<(Scene, Skin)> {
    let (scene, _, skin) = read_as(bytes, dir, read)?;
    Ok((scene, skin))
}

/// The nodes in the order they are walked, with the one above each and where
/// each is.
struct Tree {
    order: Vec<usize>,
    above: HashMap<usize, usize>,
    worlds: HashMap<usize, M4>,
}

impl Tree {
    fn of(doc: &Doc<'_>) -> Self {
        let nodes = array(doc.json, "nodes");
        let mut tree = Tree { order: Vec::new(), above: HashMap::new(), worlds: HashMap::new() };
        let mut next: Vec<(usize, M4, usize)> = doc.roots().into_iter().rev().map(|n| (n, IDENTITY, 0)).collect();
        while let Some((at, parent, depth)) = next.pop() {
            let Some(node) = nodes.get(at).filter(|_| depth <= MAX_DEPTH && !tree.worlds.contains_key(&at)) else { continue };
            let world = mul(&parent, &local(node));
            tree.order.push(at);
            tree.worlds.insert(at, world);
            for child in nodes_of_children(node).into_iter().rev() {
                tree.above.entry(child).or_insert(at);
                next.push((child, world, depth + 1));
            }
        }
        tree
    }

    /// `node` and those above it.
    fn up(&self, node: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(node), |n| self.above.get(n).copied()).take(MAX_DEPTH)
    }
}

fn read(doc: &Doc<'_>, taken: &mut Taken) -> Result<Skin> {
    let nodes = array(doc.json, "nodes");
    let tree = Tree::of(doc);
    let name = |n: usize| nodes.get(n).and_then(|n| n.get("name")).and_then(Value::as_str).unwrap_or("").to_owned();
    let joints = |skin: &Value| -> Vec<usize> { array(skin, "joints").iter().filter_map(Value::as_u64).map(|n| n as usize).collect() };
    let skins = array(doc.json, "skins");
    let is_bone: Vec<usize> = skins.iter().flat_map(joints).collect();
    // Above before below, whatever order the skins name them in.
    let order: Vec<usize> = tree.order.iter().copied().filter(|n| is_bone.contains(n)).collect();
    let bone_of: HashMap<usize, usize> = order.iter().enumerate().map(|(i, n)| (*n, i)).collect();
    let bones = order.iter().map(|n| Joint {
        name: name(*n),
        parent: tree.up(*n).skip(1).find_map(|p| bone_of.get(&p).copied()),
        place: std::array::from_fn(|r| tree.worlds[n][r]),
    });
    let bones = bones.collect();
    let mut meshes = Vec::new();
    let mut clipped = false;
    for (mesh, node) in taken.meshes.iter_mut().zip(&taken.nodes) {
        let mut follows = Follows {
            names: tree.up(*node).map(name).filter(|n| !n.is_empty()).collect(),
            bone: tree.up(*node).find_map(|p| bone_of.get(&p).copied()),
            weights: Vec::new(),
        };
        let skin = nodes.get(*node).and_then(|n| uint(n, "skin")).and_then(|s| skins.get(s));
        if let Some(skin) = skin {
            let joints = joints(skin);
            let at_rest = inverses(doc, skin, joints.len())?;
            // Each joint's matrix: from the mesh as it is stored to where it is.
            let moves: Vec<M4> = joints.iter().zip(&at_rest).map(|(j, rest)| mul(tree.worlds.get(j).unwrap_or(&IDENTITY), rest)).collect();
            let index = uint(&nodes[*node], "mesh").unwrap_or(usize::MAX);
            let whole = array(doc.json, "meshes").get(index).ok_or_else(|| read_err(format!("mesh {index} does not exist")))?;
            let mut at = 0;
            for (k, p) in array(whole, "primitives").iter().enumerate() {
                let what = format!("mesh {index} primitive {k}");
                let Read::Prim(prim) = doc.primitive(p, &what, &mut Vec::new())? else { continue };
                let attributes = p.get("attributes").unwrap_or(&Value::Null);
                clipped |= attributes.get("JOINTS_1").is_some();
                let count = prim.positions.len();
                let held = weights(doc, attributes, count, &what)?;
                for v in 0..count {
                    let held: Vec<(usize, f32)> = held.get(v).into_iter().flatten().copied().filter(|(j, w)| *w > 0.0 && *j < moves.len()).collect();
                    let all: f32 = held.iter().map(|(_, w)| w).sum();
                    let mut of = [(follows.bone.unwrap_or(0), 0.0); 4];
                    let to = at + v;
                    if all > 0.0 {
                        let m: M4 = std::array::from_fn(|r| std::array::from_fn(|c| held.iter().map(|(j, w)| f64::from(w / all) * moves[*j][r][c]).sum()));
                        mesh.positions[to] = transform_point(&m, prim.positions[v]);
                        if let (Some(n), Some(out)) = (prim.normals.as_ref().and_then(|n| n.get(v)), mesh.normals.get_mut(to)) {
                            *out = transform_normal(&normal_matrix(&m).0, *n);
                        }
                        for (slot, (j, w)) in of.iter_mut().zip(&held) {
                            *slot = (joints.get(*j).and_then(|n| bone_of.get(n)).copied().unwrap_or(0), w / all);
                        }
                    } else {
                        of[0].1 = 1.0;
                    }
                    follows.weights.push(of);
                }
                at += count;
            }
            // A skinned mesh does not stand where its node does, so a mirror
            // there turned nothing over.
            if tree.worlds.get(node).is_some_and(|w| normal_matrix(w).1 < 0.0) {
                mesh.triangles.iter_mut().for_each(|t| t.vertices.swap(1, 2));
            }
        }
        meshes.push(follows);
    }
    if clipped {
        taken.notes.push("some vertices follow more than four bones: the four first are kept".to_owned());
    }
    Ok(Skin { bones, meshes })
}

/// A skin's inverse bind matrices, the identity for those it gives none.
fn inverses(doc: &Doc<'_>, skin: &Value, joints: usize) -> Result<Vec<M4>> {
    let Some(at) = uint(skin, "inverseBindMatrices") else { return Ok(vec![IDENTITY; joints]) };
    let all = doc.accessor(at, 16, &[FLOAT])?;
    let mut out: Vec<M4> = all.chunks_exact(16).map(|m| std::array::from_fn(|r| std::array::from_fn(|c| m[c * 4 + r]))).collect();
    out.resize(joints.max(out.len()), IDENTITY);
    Ok(out)
}

/// The joints of each of `count` vertices and their weights, most first.
fn weights(doc: &Doc<'_>, attributes: &Value, count: usize, what: &str) -> Result<Vec<[(usize, f32); 4]>> {
    let (Some(j), Some(w)) = (uint(attributes, "JOINTS_0"), uint(attributes, "WEIGHTS_0")) else { return Ok(Vec::new()) };
    let (joints, weights) = (doc.accessor(j, 4, &[U8, U16])?, doc.accessor(w, 4, &[FLOAT, U8, U16])?);
    if joints.len() != count * 4 || weights.len() != count * 4 {
        return Err(read_err(format!("{what}: its bones are not one row a position")));
    }
    let rows = joints.chunks_exact(4).zip(weights.chunks_exact(4)).map(|(j, w)| {
        let mut row: [(usize, f32); 4] = std::array::from_fn(|k| (j[k] as usize, w[k] as f32));
        row.sort_by(|a, b| b.1.total_cmp(&a.1));
        row
    });
    Ok(rows.collect())
}
