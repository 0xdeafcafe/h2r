use mocap::{FPS, Skeleton, Solved};
use tags::anim_keys::{Kind, Tolerance, reduce};
use tags::anim_sample::{NodeTransform, Pose};

use crate::{AnimDoc, Node, clean_value, skeleton::tree_order};

/// Make a base animation document from a 30 fps take on the target graph.
/// Bone transforms are parent-local. The first root adds the solved
/// displacement to its rest translation in the graph's axes and units.
/// An empty bone name represents an unnamed graph node.
pub fn to_clip(solved: &Solved, skeleton: &Skeleton) -> Result<AnimDoc, String> {
    let frames = solved.rotations.len();
    let bones = &skeleton.bones;
    if solved.fps != FPS {
        return Err(format!(
            "a captured animation needs {FPS} frames per second"
        ));
    }
    if !(1..=i16::MAX as usize).contains(&frames) {
        return Err(format!(
            "a captured animation needs 1 to {} frames",
            i16::MAX
        ));
    }
    if !(1..=usize::from(u8::MAX)).contains(&bones.len()) {
        return Err(format!("a jmad animation needs 1 to {} bones", u8::MAX));
    }
    if solved.root.len() != frames
        || solved
            .rotations
            .iter()
            .any(|frame| frame.len() != bones.len())
    {
        return Err("the take has a different frame or bone count from the animation".into());
    }
    let nodes = bones
        .iter()
        .enumerate()
        .map(|(node, bone)| {
            let parent = match bone.parent {
                Some(parent) if parent < bones.len() && parent != node => parent as i16,
                Some(parent) => return Err(format!("bone {node} has invalid parent {parent}")),
                None => -1,
            };
            if !bone.translation.into_iter().all(f32::is_finite) {
                return Err(format!("bone {node} has a non-finite rest translation"));
            }
            Ok(Node {
                name: (!bone.name.is_empty()).then(|| bone.name.clone()),
                parent,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    if tree_order(&nodes)
        .iter()
        .any(|&(node, depth)| depth == 0 && nodes[node].parent >= 0)
    {
        return Err("the skeleton's bones form a parent cycle".into());
    }
    let root = nodes
        .iter()
        .position(|node| node.parent < 0)
        .expect("a nonempty acyclic skeleton has a root");
    let poses = solved
        .rotations
        .iter()
        .zip(&solved.root)
        .enumerate()
        .map(|(frame, (rotations, displacement))| {
            let mut transforms = bones
                .iter()
                .zip(rotations)
                .enumerate()
                .map(|(node, (bone, &rotation))| {
                    let rotation = clean_value(Kind::Rotation, rotation)
                        .map_err(|why| format!("frame {frame}, bone {node}: {why}"))?;
                    Ok(NodeTransform {
                        rotation,
                        translation: bone.translation,
                        has_rotation: true,
                        has_translation: true,
                        ..NodeTransform::default()
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            let translation =
                std::array::from_fn(|axis| bones[root].translation[axis] + displacement[axis]);
            if !translation.into_iter().all(f32::is_finite) {
                return Err(format!("frame {frame} has non-finite root motion"));
            }
            transforms[root].translation = translation;
            Ok(Pose { nodes: transforms })
        })
        .collect::<Result<Vec<_>, String>>()?;
    AnimDoc::from_reduced(
        solved.name.clone(),
        nodes,
        reduce(&poses, Tolerance::DEFAULT),
    )
}
