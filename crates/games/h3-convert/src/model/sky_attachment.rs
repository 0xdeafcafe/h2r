//! Static sky scenery becomes additional regions of the sky's strip model.
//! The scenario attachment names two marker frames, never a world position.

use super::{RenderModel, Result, invalid, sub};
use h1_assets::models::mode::quat_matrix;
use h1_objects::physics::Transform;

fn rigid(t: [f32; 3], q: [f32; 4]) -> Result<Transform> {
    let length = q.iter().map(|x| x * x).sum::<f32>();
    if !t.iter().all(|x| x.is_finite()) || !length.is_finite() || (length - 1.0).abs() > 0.001 {
        return Err(invalid("invalid sky attachment frame"));
    }
    Ok(Transform {
        r: quat_matrix(q.map(|x| x / length.sqrt())),
        t,
    })
}

/// An unrestricted, unambiguous marker in the render model's bind space.
/// Walk just its ancestry. A node can appear before its parent.
fn frame(model: &RenderModel, name: &str) -> Result<(i16, Transform)> {
    let mut markers = model
        .markers
        .iter()
        .filter(|g| g.name == name)
        .flat_map(|g| &g.markers);
    let Some(m) = markers.next() else {
        return Err(invalid(format!("missing sky attachment marker {name:?}")));
    };
    if name.is_empty() || markers.next().is_some() || m.region != -1 || m.permutation != -1 {
        return Err(invalid(format!(
            "ambiguous or filtered sky attachment marker {name:?}"
        )));
    }
    if m.scale != 0.0 && m.scale != 1.0 {
        return Err(invalid(format!("unsupported sky marker scale {}", m.scale)));
    }
    let bind = i16::from(m.node);
    Ok((
        bind,
        in_model(model, bind, rigid(m.translation, m.rotation)?)?,
    ))
}

fn in_model(model: &RenderModel, mut i: i16, mut at: Transform) -> Result<Transform> {
    for _ in 0..model.nodes.len() {
        let node = model
            .nodes
            .get(i as usize)
            .ok_or_else(|| invalid(format!("invalid sky marker node {i}")))?;
        at = rigid(node.translation, node.rotation)?.then(&at);
        if node.parent == -1 {
            return Ok(at);
        }
        i = node.parent;
    }
    Err(invalid("missing or cyclic sky node chain"))
}

/// Attach one static, rigid model. Source positions are in model bind
/// space, so the inverse bind of the child's rigid mesh node is *not* a
/// second transform. Map the connection frame onto the parent's marker,
/// scaling about the connection point. Only the owned child is mutated
/// until all references and transformed vertices have passed validation.
pub(crate) fn attach_sky_child(
    parent: &mut RenderModel,
    mut child: RenderModel,
    parent_marker: &str,
    connection_marker: &str,
    variant: &str,
    scale: f32,
) -> Result<()> {
    if !variant.is_empty() || !scale.is_finite() || scale <= 0.0 {
        return Err(invalid(format!(
            "unsupported sky variant {variant:?} or placement scale {scale}"
        )));
    }
    let (node, target) = frame(parent, parent_marker)?;
    let source = if connection_marker.is_empty() {
        Transform::IDENTITY
    } else if child.markers.iter().any(|g| g.name == connection_marker) {
        frame(&child, connection_marker)?.1
    } else {
        // Retail writes node zero's matrix if a named socket is absent
        // (default.xex 0x820fd06c..0x820fd148). Attachment consumes this
        // matrix even for a zero match count (0x8231aff8..0x8231b01c).
        // A blank socket above instead uses the object's own frame.
        in_model(&child, 0, Transform::IDENTITY)?
    };
    let rotate = target.then(&Transform {
        r: std::array::from_fn(|i| std::array::from_fn(|j| source.r[j][i])),
        t: [0.0; 3],
    });
    let offset = |a: usize, b: usize| -> Result<i16> {
        a.checked_add(b)
            .and_then(|n| i16::try_from(n).ok())
            .ok_or_else(|| invalid("sky attachment exceeds signed model index range"))
    };
    let mesh_base = offset(parent.meshes.len(), 0)?;
    let material_base = offset(parent.materials.len(), 0)?;
    offset(parent.meshes.len(), child.meshes.len())?;
    offset(parent.materials.len(), child.materials.len())?;
    offset(parent.regions.len(), child.regions.len())?;

    if child.regions.is_empty() {
        return Err(invalid("sky attachment has no render region"));
    }
    for (index, region) in child.regions.iter_mut().enumerate() {
        let [p] = region.permutations.as_mut_slice() else {
            return Err(invalid(
                "sky attachment requires one permutation per region",
            ));
        };
        if p.mesh < 0 || p.count <= 0 || p.mesh as usize + p.count as usize > child.meshes.len() {
            return Err(invalid("sky attachment permutation has invalid mesh range"));
        }
        p.mesh += mesh_base;
        // Numeric region names repeat across independent sky models.
        if parent.regions.iter().any(|r| r.name == region.name) {
            region.name = format!("sky_{}_{}", parent.regions.len() + index, region.name);
        }
    }
    for section in &mut child.meshes {
        let mesh = &mut section.mesh;
        if child.nodes.get(section.node as usize).is_none()
            || mesh.vertices.iter().any(|v| v.skin.is_some())
            || !mesh.water.is_empty()
            || (!mesh.colours.is_empty() && mesh.colours.len() != mesh.vertices.len())
        {
            return Err(invalid(
                "sky attachment requires rigid meshes with complete streams",
            ));
        }
        section.node = node;
        for part in &mut mesh.parts {
            if child.materials.get(part.material as usize).is_none()
                || part
                    .triangles
                    .iter()
                    .flatten()
                    .any(|&i| i as usize >= mesh.vertices.len())
            {
                return Err(invalid("invalid sky attachment material or vertex index"));
            }
            part.material += material_base;
        }
        for v in &mut mesh.vertices {
            v.position = rotate.point(sub(v.position, source.t).map(|x| x * scale));
            v.normal = rotate.vector(v.normal);
            v.tangent = rotate.vector(v.tangent);
            v.binormal = rotate.vector(v.binormal);
            if [v.position, v.normal, v.tangent, v.binormal]
                .into_iter()
                .flatten()
                .any(|x| !x.is_finite())
            {
                return Err(invalid("non-finite sky attachment vertex"));
            }
        }
    }
    parent.regions.extend(child.regions);
    parent.meshes.extend(child.meshes);
    parent.materials.extend(child.materials);
    parent.losses.extend(child.losses);
    Ok(())
}
