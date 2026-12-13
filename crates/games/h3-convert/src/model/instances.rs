//! Convert rigid actor attachments to an ordinary render region. Each distinct
//! mask is one permutation. The hlmt chooses it through the normal H2 variant
//! table, so no runtime code needs to interpret H3 instance groups.

use super::*;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const REGION: &str = "armor_attachments";

#[derive(Default)]
pub(crate) struct Plan {
    pub masks: Vec<u64>,
    pub choices: Vec<Vec<(usize, f32)>>,
}

type Choices = BTreeMap<u64, f32>;

fn expand(groups: &[Struct], index: usize, active: &mut BTreeSet<usize>) -> Result<Choices> {
    let group = groups
        .get(index)
        .ok_or_else(|| invalid("missing actor instance group"))?;
    if !active.insert(index) || active.len() > 32 {
        return Err(invalid("recursive actor instance group"));
    }
    let all = match int(group, "choice")? {
        0 => false,
        1 => true,
        _ => return Err(invalid("unknown actor group choice")),
    };
    let mut choices = if all {
        Choices::from([(0, 1.0)])
    } else {
        Choices::new()
    };
    for row in block(group, "member_list")? {
        let mask = u64::from(int(row, "instance_flags_0")? as u32)
            | (u64::from(int(row, "instance_flags_1")? as u32) << 32);
        let nested = match int(row, "subgroup_index")? {
            -1 => Choices::from([(mask, 1.0)]),
            n if n >= 0 && mask == 0 => expand(groups, n as usize, active)?,
            _ => return Err(invalid("invalid actor instance subgroup")),
        };
        if all {
            let prior = std::mem::take(&mut choices);
            for (left, a) in prior {
                for (&right, b) in &nested {
                    *choices.entry(left | right).or_default() += a * b;
                }
                if choices.len() > 127 {
                    return Err(invalid(
                        "actor instance choice count exceeds signed permutation index",
                    ));
                }
            }
        } else {
            let w = row
                .float("probability")
                .filter(|v| v.is_finite() && *v >= 0.0)
                .ok_or_else(|| invalid("invalid actor instance weight"))?;
            for (mask, value) in nested {
                *choices.entry(mask).or_default() += w * value;
            }
        }
    }
    active.remove(&index);
    let total: f32 = choices.values().sum();
    if !total.is_finite() || total <= 0.0 {
        return Err(invalid("empty actor instance distribution"));
    }
    for v in choices.values_mut() {
        *v /= total;
    }
    Ok(choices)
}

impl Plan {
    pub fn read(root: &Struct) -> Result<Self> {
        let mut plan = Self::default();
        let groups = block(root, "instance_groups")?;
        for row in block(root, "variants")? {
            let weights = match int(row, "instance_group_index")? {
                -1 => Choices::from([(0, 1.0)]),
                i => expand(groups, i as usize, &mut BTreeSet::new())?,
            };
            let mut choices = Vec::new();
            for (mask, w) in weights {
                let i = plan
                    .masks
                    .iter()
                    .position(|&m| m == mask)
                    .unwrap_or_else(|| {
                        plan.masks.push(mask);
                        plan.masks.len() - 1
                    });
                if i > i8::MAX as usize {
                    return Err(invalid("too many actor attachment permutations"));
                }
                choices.push((i, w));
            }
            plan.choices.push(choices);
        }
        Ok(plan)
    }
}

fn placement(row: &Struct, mesh: &geometry::Mesh, part: geometry::Part) -> Result<ModelMesh> {
    let scale = row
        .float("scale")
        .filter(|s| s.is_finite() && *s != 0.0)
        .ok_or_else(|| invalid("invalid actor instance scale"))?;
    let basis: [[f32; 3]; 3] = [
        floats(row, "forward")?,
        floats(row, "left")?,
        floats(row, "up")?,
    ];
    let offset: [f32; 3] = floats(row, "position")?;
    let apply = |v: [f32; 3], factor: f32| -> [f32; 3] {
        std::array::from_fn(|i| {
            factor * (v[0] * basis[0][i] + v[1] * basis[1][i] + v[2] * basis[2][i])
        })
    };
    let mut out = geometry::Mesh::default();
    let mut ids = BTreeMap::new();
    let mut part = part;
    for t in &mut part.triangles {
        for index in t.iter_mut() {
            let i = *index as usize;
            let mut v = *mesh
                .vertices
                .get(i)
                .ok_or_else(|| invalid("invalid attachment vertex"))?;
            *index = *ids.entry(i).or_insert_with(|| {
                let n = out.vertices.len() as u32;
                let point = apply(v.position, scale);
                v.position = std::array::from_fn(|j| point[j] + offset[j]);
                for dir in [&mut v.normal, &mut v.tangent, &mut v.binormal] {
                    *dir = apply(*dir, scale.signum());
                }
                out.vertices.push(v);
                if let Some(&c) = mesh.colours.get(i) {
                    out.colours.push(c);
                }
                n
            });
        }
        if scale < 0.0 {
            t.swap(1, 2);
        }
    }
    out.parts.push(part);
    Ok(ModelMesh {
        node: int(row, "node_index")? as i16,
        mesh: out,
    })
}

pub(super) fn append(
    model: &mut RenderModel,
    root: &Struct,
    defs: &[MeshDef],
    buffers: &geometry::Buffers,
    plan: &Plan,
) -> Result<()> {
    let index = int(root, "instance_mesh_index")? as usize;
    let source = model
        .meshes
        .get(index)
        .ok_or_else(|| invalid("actor instance mesh missing"))?;
    let def = &defs[index];
    let indices = &buffers
        .index
        .get(def.index_buffer as usize)
        .ok_or_else(|| invalid("actor instance index buffer missing"))?
        .indices;
    let placements = block(root, "instance_placements")?;
    let subs = block(&block(root, "meshes")?[index], "subparts")?;
    if placements.len() != subs.len() || placements.len() > 64 || source.node < 0 {
        return Err(invalid("invalid rigid instance mesh layout"));
    }
    let mut pieces = Vec::new();
    for (p, sub) in placements.iter().zip(subs) {
        if int(p, "node_index")? as usize >= model.nodes.len() {
            return Err(invalid("invalid actor instance node"));
        }
        let part = def
            .parts
            .get(int(sub, "part_index")? as usize)
            .ok_or_else(|| invalid("invalid instance part"))?;
        let start = int(sub, "index_start")? as usize;
        let count = int(sub, "index_count")? as usize;
        if start < part.index_start as usize
            || start + count > part.index_start as usize + part.index_count as usize
        {
            return Err(invalid("instance subpart outside its material range"));
        }
        let triangles = geometry::triangles(indices, def.primitive, start, count)?;
        pieces.push(placement(
            p,
            &source.mesh,
            geometry::Part {
                material: part.material,
                kind: part.kind,
                triangles,
            },
        )?);
    }
    let mut region = Region {
        name: REGION.into(),
        permutations: Vec::new(),
    };
    for &mask in &plan.masks {
        if pieces.len() < 64 && (mask >> pieces.len()) != 0 {
            return Err(invalid("actor instance mask outside placement table"));
        }
        let first =
            i16::try_from(model.meshes.len()).map_err(|_| invalid("actor mesh overflow"))?;
        let count = mask.count_ones() as i16;
        first
            .checked_add(count)
            .ok_or_else(|| invalid("actor mesh span overflow"))?;
        for (i, piece) in pieces.iter().enumerate() {
            if mask & (1 << i) != 0 {
                model.meshes.push(piece.clone());
            }
        }
        region.permutations.push(Permutation {
            name: format!("attachments_{mask:x}"),
            mesh: if count > 0 { first } else { -1 },
            count,
        });
    }
    model.regions.push(region);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires Halo 3 disc"]
    fn disc_sierra_armor_keeps_rank_masks_and_mirrored_bones() {
        let path = crate::tests::iso_path().expect("set H3_ISO");
        let mut set = h3_map::disc::open_set(
            || std::fs::File::open(&path).map(std::io::BufReader::new),
            "010_jungle",
        )
        .unwrap();
        let hlmt = set
            .main
            .find_tag(
                r"objects\characters\brute\brute",
                FourCc::new("hlmt").unwrap(),
            )
            .unwrap();
        let tag = set.main.read_typed(hlmt).unwrap();
        let plan = Plan::read(&tag.root).unwrap();
        let render = tag.root.tag_ref("render_model").unwrap().datum;
        let mut model = read_with_attachments(&mut set, render, "halo3\\", Some(hlmt)).unwrap();
        wind(&mut model.meshes);
        let region = model.regions.last().unwrap();
        assert_eq!(region.name, REGION);
        assert_eq!(plan.choices.len(), 12);
        for (index, count) in [(0, 2), (1, 11), (7, 8), (8, 8), (11, 11)] {
            let [(key, 1.0)] = plan.choices[index][..] else {
                panic!("unexpected armor at {index}")
            };
            assert_eq!(region.permutations[key].count, count);
        }
        assert_eq!(plan.choices[2].len(), 3);
        let captain = &region.permutations[plan.choices[1][0].0];
        let first = captain.mesh as usize;
        let [left, right] = [&model.meshes[first], &model.meshes[first + 1]];
        assert_eq!((left.node, right.node), (34, 37));
        // Disc translations differ by 0.000235 on Y and 0.000152 on Z.
        // Compare the mirrored offsets from each authored translation.
        let placements = set.main.read_typed(render).unwrap();
        let rows = block(&placements.root, "instance_placements").unwrap();
        let a = floats(&rows[0], "position").unwrap();
        let b = floats(&rows[1], "position").unwrap();
        assert_eq!(left.mesh.vertices.len(), right.mesh.vertices.len());
        for (l, r) in left.mesh.vertices.iter().zip(&right.mesh.vertices) {
            let lhs = sub(l.position, a);
            let rhs = sub(r.position, b);
            assert!((lhs[0] - rhs[0]).abs() < 0.0001);
            assert!((lhs[1] + rhs[1]).abs() < 0.0001);
            assert!((lhs[2] - rhs[2]).abs() < 0.0001);
        }
        for (l, r) in left.mesh.parts[0]
            .triangles
            .iter()
            .zip(&right.mesh.parts[0].triangles)
        {
            assert_eq!(*l, [r[0], r[2], r[1]]);
        }
        assert!(!left.mesh.vertices.is_empty());
        let bounds = |m: &ModelMesh| -> [f32; 3] {
            std::array::from_fn(|i| {
                m.mesh.vertices.iter().map(|v| v.position[i]).sum::<f32>()
                    / m.mesh.vertices.len() as f32
            })
        };
        let center = bounds(left);
        assert!(
            center[1].abs() < 0.8 && center[2] > 0.15 && center[2] < 1.2,
            "hand guard centre {center:?}"
        );
        let (h1, _) = to_halo1_skinned(&model, false).unwrap();
        let (variants, losses) =
            crate::characters::actor_variants::convert(&mut set.main, hlmt, &h1).unwrap();
        assert_eq!(variants.len(), 12);
        assert!(!losses.iter().any(|s| s.contains("instance group")));
    }
}
