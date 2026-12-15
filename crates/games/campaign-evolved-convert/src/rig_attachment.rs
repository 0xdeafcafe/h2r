//! Explicitly owed rigid attachment of actual weapon rest geometry to a
//! source first-person arm marker. This does not pretend the arm rig contains
//! the weapon's mechanical bones or convert the weapon's UE animation graph.

use std::collections::BTreeSet;

use campaign_evolved_map::{
    reference_skeleton::Bone,
    skeletal_mesh::{Influence, Section, Streams, mapped_weights},
};

use crate::{
    markers::{Group, Marker, SourceMarkers, UnsupportedPolicy},
    visual::TransformOptions,
};

/// A caller-proven attachment anchor, named by an actual source field.
#[derive(Clone, Copy, Debug)]
pub enum Anchor<'a> {
    /// Source weapon `handle node` or another explicitly declared node FName.
    Node(&'a str),
    /// Source player's preferred gun marker, on the source weapon model.
    Marker(&'a str),
    /// Unit preferred gun marker takes precedence when found; the weapon's
    /// declared handle node is the explicit fallback when it is absent.
    PreferredMarker {
        marker: &'a str,
        fallback_node: Option<&'a str>,
    },
}

/// Whether replacing independent mechanical skinning is allowed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Policy {
    /// Refuse to attach a different rig by changing its skin bindings.
    #[default]
    Refuse,
    /// Freeze actual weapon geometry/mechanical poses and move it rigidly
    /// with the proved source arm marker node. Report the missing animation.
    FrozenMechanicalPose,
}

/// Every approximation requires an explicit policy selection.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Source Blam units/axes to UE geometry convention.
    pub transform: TransformOptions,
    /// Whether this explicitly owed rest-shape profile may be built.
    pub policy: Policy,
    /// Source marker direction/scale have no verified host matrix equivalent.
    /// ReportOnly composes its declared quaternion/translation and reports it.
    pub marker_semantics: UnsupportedPolicy,
}

/// Proven binding and the mechanics intentionally not represented.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// Exact caller-supplied source handle/marker name.
    pub weapon_anchor: String,
    /// Exact proved source arm marker name.
    pub target_marker: String,
    /// Actual source Blam arm node carrying the attachment.
    pub target_node: String,
    /// Vertices retained from the actual weapon mesh.
    pub rigid_vertices: usize,
    /// Source triangles retained.
    pub triangles: usize,
    /// Source weapon bones that carried positive weights before freezing.
    pub frozen_mechanical_bones: Vec<String>,
    /// Explicit unconverted mechanics and marker semantics.
    pub gaps: Vec<String>,
}

/// Actual rest geometry and marker positions, rebound onto the arm rig.
#[derive(Clone, Debug)]
pub struct Attached {
    /// UE-axis/cm geometry positioned at the actual source arm marker.
    pub streams: Streams,
    /// Material/range definitions retained; each palette names the arm node.
    pub sections: Vec<Section>,
    /// Source weapon markers rebound into the actual arm rig. Their source
    /// cosmetic filters remain explicit and require canonical region mapping.
    /// Merging these with arm marker groups is the caller's separate action.
    pub weapon_markers: SourceMarkers,
    /// Explicitly owed mechanics and binding provenance.
    pub report: Report,
}

/// Attach actual weapon rest geometry to an explicitly named source arm
/// marker. Inputs use exact source Blam bone orders expressed in UE cm/axes,
/// e.g. [`crate::rig::source_bones`]. Marker tables use the same source rigs,
/// in Blam world units. Missing/ambiguous anchors are errors, never aliases.
pub fn attach(
    streams: &Streams,
    sections: &[Section],
    weapon_bones: &[Bone],
    weapon_markers: &SourceMarkers,
    anchor: Anchor<'_>,
    arm_bones: &[Bone],
    arm_markers: &SourceMarkers,
    target_marker: &str,
    options: Options,
) -> Result<Attached, String> {
    if options.policy != Policy::FrozenMechanicalPose {
        return Err("independent weapon rig requires explicit FrozenMechanicalPose policy; mechanical animation remains owed".into());
    }
    if !options.transform.centimetres_per_unit.is_finite()
        || options.transform.centimetres_per_unit <= 0.
    {
        return Err("rig attachment unit scale must be finite and positive".into());
    }
    validate_rig(weapon_bones, weapon_markers)?;
    validate_rig(arm_bones, arm_markers)?;
    if streams.indices.is_empty()
        || streams.indices.len() % 3 != 0
        || streams.positions.len() != streams.normals.len()
        || streams.bone_weights.iter().any(|vertex| {
            vertex
                .iter()
                .any(|w| !w.weight.is_finite() || w.weight < 0.)
                || !vertex.iter().any(|w| w.weight > 0.)
        })
    {
        return Err("source rest attachment requires valid triangle/normal/weight streams".into());
    }
    let weapon_world = world(weapon_bones)?;
    let arm_world = world(arm_bones)?;
    let mut gaps = vec!["actual weapon geometry is attached in its source rest shape; independent mechanical bone deformation, reload motion and UE weapon animation sequences remain owed".into()];
    let anchor = resolve_anchor(anchor, weapon_markers)?;
    let (anchor_name, handle) = match anchor {
        Anchor::Node(name) => {
            let index = unique_node(weapon_bones, name)?;
            gaps.push(format!("attachment handle node {name:?}: declared bone frame supplies forward +X and up +Z; no marker direction is substituted"));
            (name, weapon_world[index])
        }
        Anchor::Marker(name) => {
            let marker = unique_marker(weapon_markers, name)?;
            let pose = attachment_marker_world(marker, &weapon_world, options, name, &mut gaps)?;
            (name, pose)
        }
        Anchor::PreferredMarker { .. } => unreachable!("resolved source anchor"),
    };
    let target = unique_marker(arm_markers, target_marker)?;
    let node = usize::from(target.node.ok_or(
        "source first-person attachment marker has no node; no node-zero fallback is allowed",
    )?);
    let target_pose =
        attachment_marker_world(target, &arm_world, options, target_marker, &mut gaps)?;
    let attachment = compose(target_pose, inverse(handle)?)?;
    let original_weights = mapped_weights(streams, sections, weapon_bones.len())?;
    let used = original_weights
        .iter()
        .flatten()
        .filter(|w| w.weight > 0.)
        .map(|w| usize::from(w.bone))
        .collect::<BTreeSet<_>>();
    let mut output = streams.clone();
    output.positions = streams
        .positions
        .iter()
        .map(|&position| point(attachment, position))
        .collect::<Result<_, _>>()?;
    output.normals = streams
        .normals
        .iter()
        .map(|&normal| direction(attachment.rotation, normal))
        .collect::<Result<_, _>>()?;
    output.bone_weights = vec![
        vec![Influence {
            bone: 0,
            weight: 1.
        }];
        output.positions.len()
    ];
    let mut sections = sections.to_vec();
    for section in &mut sections {
        section.bone_map = vec![
            u16::try_from(node)
                .map_err(|_| "first-person attachment node exceeds section bone index")?,
        ];
    }
    let relative = compose(inverse(arm_world[node])?, attachment)?;
    let mut rebound = Vec::new();
    for group in &weapon_markers.groups {
        let mut instances = Vec::with_capacity(group.instances.len());
        for marker in &group.instances {
            let parent = marker.node.map_or(Ok(Pose::IDENTITY), |node| {
                weapon_world
                    .get(usize::from(node))
                    .copied()
                    .ok_or("source weapon marker node exceeds its rig")
            })?;
            let local = marker_pose(marker, options, &group.name, &mut gaps)?;
            let new_local = compose(relative, compose(parent, local)?)?;
            let mut marker = marker.clone();
            marker.node = Some(
                u8::try_from(node)
                    .map_err(|_| "first-person marker node exceeds canonical byte")?,
            );
            marker.translation = to_blam_vector(new_local.translation, options.transform, true)?;
            marker.rotation = reflect_quaternion(new_local.rotation, options.transform);
            let original_direction = to_ue_vector(marker.direction, options.transform, false)?;
            let transformed_direction = direction(
                relative.rotation,
                direction(parent.rotation, original_direction)?,
            )?;
            marker.direction = to_blam_vector(transformed_direction, options.transform, false)?;
            instances.push(marker);
        }
        rebound.push(Group {
            name: group.name.clone(),
            instances,
        });
    }
    gaps.push("rebound weapon marker source cosmetic filters need explicit canonical region/permutation bindings; source arm and weapon marker name conflicts require an explicit merge policy".into());
    Ok(Attached {
        report: Report {
            weapon_anchor: anchor_name.into(),
            target_marker: target_marker.into(),
            target_node: arm_bones[node].name.clone(),
            rigid_vertices: output.positions.len(),
            triangles: output.indices.len() / 3,
            frozen_mechanical_bones: used
                .into_iter()
                .map(|index| weapon_bones[index].name.clone())
                .collect(),
            gaps,
        },
        streams: output,
        sections,
        weapon_markers: SourceMarkers {
            node_names: arm_markers.node_names.clone(),
            groups: rebound,
        },
    })
}

fn resolve_anchor<'a>(anchor: Anchor<'a>, markers: &SourceMarkers) -> Result<Anchor<'a>, String> {
    match anchor {
        Anchor::PreferredMarker {
            marker,
            fallback_node,
        } => {
            let found = markers
                .groups
                .iter()
                .any(|g| g.name.eq_ignore_ascii_case(marker));
            if found {
                // Ambiguity or unsupported cosmetic filtering is an error,
                // never a reason to silently choose the fallback node.
                unique_marker(markers, marker)?;
                Ok(Anchor::Marker(marker))
            } else {
                fallback_node.map(Anchor::Node).ok_or_else(|| format!("source preferred gun marker {marker:?} is absent and weapon declares no handle node"))
            }
        }
        anchor => Ok(anchor),
    }
}

fn validate_rig(bones: &[Bone], markers: &SourceMarkers) -> Result<(), String> {
    if bones.is_empty()
        || bones.len() > 255
        || bones.len() != markers.node_names.len()
        || bones
            .iter()
            .zip(&markers.node_names)
            .any(|(bone, name)| !bone.name.eq_ignore_ascii_case(name))
    {
        return Err("source attachment marker table does not match the actual named rig".into());
    }
    let names = bones
        .iter()
        .map(|bone| bone.name.to_ascii_lowercase())
        .collect::<BTreeSet<_>>();
    if names.len() != bones.len() {
        return Err("source attachment rig has ambiguous bone names".into());
    }
    Ok(())
}

fn unique_node(bones: &[Bone], name: &str) -> Result<usize, String> {
    let matched = bones
        .iter()
        .enumerate()
        .filter(|(_, bone)| bone.name.eq_ignore_ascii_case(name))
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    match matched.as_slice() {
        [index] => Ok(*index),
        _ => Err(format!(
            "source attachment handle node {name:?} is missing or ambiguous"
        )),
    }
}

fn unique_marker<'a>(markers: &'a SourceMarkers, name: &str) -> Result<&'a Marker, String> {
    let groups = markers
        .groups
        .iter()
        .filter(|group| group.name.eq_ignore_ascii_case(name))
        .collect::<Vec<_>>();
    let [group] = groups.as_slice() else {
        return Err(format!(
            "source attachment marker {name:?} is missing or ambiguous"
        ));
    };
    let [instance] = group.instances.as_slice() else {
        return Err(format!(
            "source attachment marker {name:?} needs a uniquely selected source cosmetic instance"
        ));
    };
    if instance.region.is_some() || instance.permutation.is_some() {
        return Err(format!(
            "source attachment marker {name:?} is cosmetic-filtered; explicit source selection is required"
        ));
    }
    Ok(instance)
}

#[derive(Clone, Copy)]
struct Pose {
    rotation: [f32; 4],
    translation: [f32; 3],
}
impl Pose {
    const IDENTITY: Self = Self {
        rotation: [0., 0., 0., 1.],
        translation: [0.; 3],
    };
}

fn marker_pose(
    marker: &Marker,
    options: Options,
    name: &str,
    gaps: &mut Vec<String>,
) -> Result<Pose, String> {
    if !marker.scale.is_finite()
        || marker.scale < 0.
        || marker.direction.iter().any(|v| !v.is_finite())
    {
        return Err("source attachment marker scale/direction is invalid".into());
    }
    if marker.flags & !1 != 0 {
        return Err(format!(
            "source attachment marker {name:?} has unknown flags"
        ));
    }
    if marker.flags != 0 || marker.scale != 1. {
        if options.marker_semantics == UnsupportedPolicy::Refuse {
            return Err(format!(
                "source attachment marker {name:?} has direction/scale semantics requiring explicit ReportOnly policy"
            ));
        }
        gaps.push(format!("attachment marker {name:?}: source direction {:?}, flags {} and scale {} require an explicit host policy; exact UE attachment and effect equivalence remains owed", marker.direction, marker.flags, marker.scale));
    }
    Ok(Pose {
        rotation: normalise(reflect_quaternion(marker.rotation, options.transform))?,
        translation: to_ue_vector(marker.translation, options.transform, true)?,
    })
}

fn marker_world(
    marker: &Marker,
    bones: &[Pose],
    options: Options,
    name: &str,
    gaps: &mut Vec<String>,
) -> Result<Pose, String> {
    let parent = marker.node.map_or(Ok(Pose::IDENTITY), |node| {
        bones
            .get(usize::from(node))
            .copied()
            .ok_or("source attachment marker node is outside its rig")
    })?;
    compose(parent, marker_pose(marker, options, name, gaps)?)
}

/// Host frozen-pose policy only: bit zero explicitly declares a node-relative
/// direction. Use it as forward, with the marker quaternion supplying projected
/// up. This is not a claim about UE socket/animation equivalence. General
/// marker output retains its original quaternion/direction semantics.
fn attachment_marker_world(
    marker: &Marker,
    bones: &[Pose],
    options: Options,
    name: &str,
    gaps: &mut Vec<String>,
) -> Result<Pose, String> {
    let mut pose = marker_world(marker, bones, options, name, gaps)?;
    if marker.flags & 1 == 0 {
        return Ok(pose);
    }
    let local_forward = to_ue_vector(marker.direction, options.transform, false)?;
    let parent = marker
        .node
        .map_or(Pose::IDENTITY, |node| bones[usize::from(node)]);
    let forward = unit(direction(parent.rotation, local_forward)?)?;
    let up = direction(pose.rotation, [0., 0., 1.])?;
    let projection = dot(up, forward);
    let up = unit(std::array::from_fn(|i| up[i] - projection * forward[i]))?;
    // First turn +X onto the declared forward, then roll its up onto the
    // projected quaternion up. The antiparallel case has a deterministic axis.
    let initial = if forward[0] < -0.999999 {
        [0., 0., 1., 0.]
    } else {
        normalise([0., -forward[2], forward[1], 1. + forward[0]])?
    };
    let initial_up = direction(initial, [0., 0., 1.])?;
    let angle = dot(forward, cross(initial_up, up)).atan2(dot(initial_up, up));
    let s = (angle * 0.5).sin();
    pose.rotation = multiply(
        [
            forward[0] * s,
            forward[1] * s,
            forward[2] * s,
            (angle * 0.5).cos(),
        ],
        initial,
    )?;
    gaps.push(format!("attachment marker {name:?}: host FrozenMechanicalPose frame uses declared node-relative direction {:?} as forward and quaternion-projected up; exact UE weapon/socket animation equivalence remains owed", marker.direction));
    Ok(pose)
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(v: [f32; 3]) -> Result<[f32; 3], String> {
    let length = dot(v, v).sqrt();
    if !length.is_finite() || length < 1e-6 {
        return Err("source attachment declared forward/projected up is degenerate".into());
    }
    Ok(v.map(|n| n / length))
}

fn reflect_quaternion(mut q: [f32; 4], options: TransformOptions) -> [f32; 4] {
    if options.reflect_y {
        q = [-q[0], q[1], -q[2], q[3]];
    }
    q
}
fn to_ue_vector(
    mut v: [f32; 3],
    options: TransformOptions,
    position: bool,
) -> Result<[f32; 3], String> {
    if options.reflect_y {
        v[1] = -v[1];
    }
    if position {
        v = v.map(|v| v * options.centimetres_per_unit);
    }
    if v.iter().any(|v| !v.is_finite()) {
        return Err("non-finite source attachment vector".into());
    }
    Ok(v)
}
fn to_blam_vector(
    v: [f32; 3],
    options: TransformOptions,
    position: bool,
) -> Result<[f32; 3], String> {
    let v = if position {
        v.map(|v| v / options.centimetres_per_unit)
    } else {
        v
    };
    to_ue_vector(
        v,
        TransformOptions {
            centimetres_per_unit: 1.,
            ..options
        },
        false,
    )
}
fn normalise(q: [f32; 4]) -> Result<[f32; 4], String> {
    let length = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if !length.is_finite() || length < 1e-6 {
        return Err("source attachment quaternion is invalid".into());
    }
    Ok(q.map(|v| v / length))
}
fn multiply(a: [f32; 4], b: [f32; 4]) -> Result<[f32; 4], String> {
    let [x, y, z, w] = a;
    let [i, j, k, r] = b;
    normalise([
        w * i + x * r + y * k - z * j,
        w * j - x * k + y * r + z * i,
        w * k + x * j - y * i + z * r,
        w * r - x * i - y * j - z * k,
    ])
}
fn direction(q: [f32; 4], value: [f32; 3]) -> Result<[f32; 3], String> {
    if value.iter().any(|v| !v.is_finite()) {
        return Err("source attachment vector is not finite".into());
    }
    let matrix = h1_assets::models::mode::quat_matrix(q);
    Ok(std::array::from_fn(|a| {
        (0..3).map(|b| matrix[a][b] * value[b]).sum()
    }))
}
fn point(pose: Pose, value: [f32; 3]) -> Result<[f32; 3], String> {
    let value = direction(pose.rotation, value)?;
    Ok(std::array::from_fn(|a| pose.translation[a] + value[a]))
}
fn compose(parent: Pose, local: Pose) -> Result<Pose, String> {
    Ok(Pose {
        rotation: multiply(parent.rotation, local.rotation)?,
        translation: point(parent, local.translation)?,
    })
}
fn inverse(pose: Pose) -> Result<Pose, String> {
    let [x, y, z, w] = normalise(pose.rotation)?;
    let rotation = [-x, -y, -z, w];
    Ok(Pose {
        rotation,
        translation: direction(rotation, pose.translation.map(|v| -v))?,
    })
}
fn world(bones: &[Bone]) -> Result<Vec<Pose>, String> {
    let mut result = Vec::with_capacity(bones.len());
    for (index, bone) in bones.iter().enumerate() {
        if bone.translation.iter().any(|v| !v.is_finite()) {
            return Err("source attachment bone translation is not finite".into());
        }
        if bone
            .scale
            .iter()
            .any(|v| !v.is_finite() || (v - 1.).abs() > 1e-4)
        {
            return Err("source attachment bone has unsupported non-unit scale".into());
        }
        let local = Pose {
            rotation: normalise(bone.rotation)?,
            translation: bone.translation,
        };
        if index == 0 {
            if bone.parent != -1 {
                return Err("source attachment rig root has a parent".into());
            }
            result.push(local);
        } else {
            if bone.parent < 0 || bone.parent as usize >= index {
                return Err("source attachment rig parents are invalid".into());
            }
            result.push(compose(result[bone.parent as usize], local)?);
        }
    }
    Ok(result)
}

#[cfg(test)]
#[path = "rig_attachment_tests.rs"]
mod tests;
