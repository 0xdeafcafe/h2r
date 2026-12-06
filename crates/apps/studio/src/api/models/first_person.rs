//! First-person arms and the weapon share the animation graph's hierarchy.
//! Compose that hierarchy before gathering each model's palette by name:
//! the weapon root's parent can belong to the hands rather than the weapon.

use std::collections::BTreeMap;

use map::{FourCC, TagId};
use scenario_edit::native_view::preview::{Matrix, Piece};
use scenario_edit::native_view::{SkeletonNode, posed_nodes};
use tags::anim::{AnimationGraph, AnimationType};
use tags::object::Context;

pub(super) fn sample(
    ctx: &Context,
    files: &mut assets::ResourceFiles,
    graph_id: TagId,
    animation: &str,
    frame: usize,
    pieces: &[(Piece, Matrix)],
) -> Result<Vec<Vec<Matrix>>, String> {
    let tag = ctx
        .catalog
        .get(graph_id)
        .ok_or("missing first-person graph")?;
    if tag.group != FourCC(*b"jmad") {
        return Err("first-person animations must name a jmad".into());
    }
    let (address, _) = tag.location.ok_or("first-person graph has no tag data")?;
    // Converted maps can share graph blocks outside the tag's own payload.
    let graph = AnimationGraph::decode_in(&ctx.meta.bytes, ctx.meta.base, address)
        .map_err(|e| e.to_string())?;
    let strings = &ctx.catalog.strings;
    let index = graph.find_animation(strings, animation).ok_or_else(|| {
        let names: Vec<_> = graph
            .animations
            .iter()
            .filter_map(|a| a.name.resolve(strings).ok().flatten())
            .collect();
        format!(
            "no clip {animation:?}; available clips: {}",
            names.join(", ")
        )
    })?;
    if graph.animations[index].anim_type != AnimationType::Base {
        return Err(format!("{animation:?} is not a base clip"));
    }
    let clip = graph
        .load_clip(index, &mut sound_clips::Raw(files))
        .map_err(|e| e.to_string())?;
    if frame >= clip.frame_count() {
        return Err(format!(
            "{animation:?} has {} frames, requested {frame}",
            clip.frame_count()
        ));
    }
    let pose = clip.sample_frame(frame).map_err(|e| e.to_string())?;
    let mut defaults = BTreeMap::new();
    for (piece, _) in pieces {
        for (name, node) in piece.node_names.iter().zip(&piece.skeleton) {
            let name = name
                .as_deref()
                .ok_or("first-person model has an unnamed node")?;
            defaults.entry(name).or_insert(*node);
        }
    }
    let mut indices = BTreeMap::new();
    let mut skeleton = Vec::with_capacity(graph.nodes.len());
    for (i, n) in graph.nodes.iter().enumerate() {
        let name = n
            .name
            .resolve(strings)
            .map_err(|e| e.to_string())?
            .ok_or("first-person graph has an unnamed node")?;
        if indices.insert(name, i).is_some() {
            return Err(format!("ambiguous first-person graph node {name:?}"));
        }
        // Graph-only nodes (e.g. camera_control) have no model default.
        // An unauthored channel on one of these has its identity value.
        let mut node = defaults.get(name).copied().unwrap_or(SkeletonNode {
            parent: -1,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: 1.0,
        });
        node.parent = n.parent;
        skeleton.push(node);
    }
    let worlds = posed_nodes(&skeleton, &pose, &Matrix::IDENTITY)?;
    pieces
        .iter()
        .map(|(piece, _)| {
            piece
                .node_names
                .iter()
                .map(|name| {
                    let name = name
                        .as_deref()
                        .ok_or("first-person model has an unnamed node")?;
                    indices.get(name).map(|&i| worlds[i]).ok_or_else(|| {
                        format!(
                            "first-person graph lacks model node {name:?} (mode {:#x})",
                            piece.mode.0
                        )
                    })
                })
                .collect()
        })
        .collect()
}
