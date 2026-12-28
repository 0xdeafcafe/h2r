//! First-person graphs contain one hierarchy for both the gun and the arms.
//! Compose that hierarchy before gathering each render model's rows by name
//! (retail 0x001dd4c0: per `mode` node, the first graph node with the same
//! name, failing when any is missing). Gun nodes can have a hand as their
//! graph parent.

use map::{FourCC, TagId};
use scenario_edit::native_view::preview::{Matrix, Piece};
use scenario_edit::native_view::{SkeletonNode, posed_nodes};
use tags::anim::{AnimationGraph, AnimationType};
use tags::object::Context;

/// For each model node, the first graph node with the same name.
fn bind<T: PartialEq + std::fmt::Debug>(
    graph_names: &[T],
    model_names: &[T],
) -> Result<Vec<usize>, String> {
    model_names
        .iter()
        .map(|name| {
            graph_names
                .iter()
                .position(|g| g == name)
                .ok_or_else(|| format!("the graph lacks model node {name:?}"))
        })
        .collect()
}

/// The nodes of each piece in one frame.
pub(crate) type Frame = Vec<Vec<Matrix>>;

pub(crate) fn sample(
    ctx: &Context,
    files: &mut assets::ResourceFiles,
    graph_id: TagId,
    animation: &str,
    frame: usize,
    pieces: &[(Piece, Matrix)],
) -> Result<Frame, String> {
    let (_, mut frames) = frames(ctx, files, graph_id, Pick::Named(animation, frame), pieces)?;
    frames.pop().ok_or_else(|| format!("{animation:?} has no frame {frame}"))
}

/// Every frame of the first base clip whose name after `first_person:`
/// begins with one of `moves`, the first of those the graph has; its name.
pub(crate) fn play(ctx: &Context, files: &mut assets::ResourceFiles, graph_id: TagId, moves: &[&str], pieces: &[(Piece, Matrix)]) -> Result<(String, Vec<Frame>), String> {
    frames(ctx, files, graph_id, Pick::Move(moves), pieces)
}

enum Pick<'a> {
    /// One frame of the clip of this name.
    Named(&'a str, usize),
    /// All of the clip of one of these movements.
    Move(&'a [&'a str]),
}

/// The first of `names` that is one of `moves`, the first move first.
fn movement<'n>(names: impl Iterator<Item = &'n str> + Clone, moves: &[&str]) -> Option<&'n str> {
    let is = |name: &str, one: &str| name.strip_prefix("first_person:").is_some_and(|rest| rest.starts_with(one));
    moves.iter().find_map(|one| names.clone().find(|n| is(n, one)))
}

fn frames(
    ctx: &Context,
    files: &mut assets::ResourceFiles,
    graph_id: TagId,
    pick: Pick<'_>,
    pieces: &[(Piece, Matrix)],
) -> Result<(String, Vec<Frame>), String> {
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
    let of_move = match pick {
        Pick::Named(..) => String::new(),
        Pick::Move(moves) => {
            let base = graph.animations.iter().filter(|a| a.anim_type == AnimationType::Base);
            let names: Vec<&str> = base.filter_map(|a| a.name.resolve(strings).ok().flatten()).collect();
            movement(names.into_iter(), moves).ok_or("The original does not do this with it")?.to_owned()
        }
    };
    let animation = match pick {
        Pick::Named(name, _) => name,
        Pick::Move(_) => of_move.as_str(),
    };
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
    let count = clip.frame_count();
    let wanted = match pick {
        Pick::Named(_, frame) if frame >= count => {
            return Err(format!("{animation:?} has {count} frames, requested {frame}"));
        }
        Pick::Named(_, frame) => frame..frame + 1,
        Pick::Move(_) => 0..count,
    };
    let names: Vec<Option<&str>> = graph
        .nodes
        .iter()
        .map(|n| n.name.resolve(strings).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    let mut defaults = vec![None; names.len()];
    let mut mappings = Vec::with_capacity(pieces.len());
    for (piece, _) in pieces {
        let model_names: Vec<Option<&str>> = piece
            .node_names
            .iter()
            .map(|n| n.as_deref().ok_or("first-person model has an unnamed node"))
            .map(|n| n.map(Some))
            .collect::<Result<_, _>>()?;
        let indices =
            bind(&names, &model_names).map_err(|e| format!("mode {:#x}: {e}", piece.mode.0))?;
        for (&i, rest) in indices.iter().zip(&piece.skeleton) {
            defaults[i].get_or_insert(*rest);
        }
        mappings.push(indices);
    }
    // A clip may fully animate a helper carried by neither model (e.g.
    // camera_control). Only an ancestor of a drawn node that the clip
    // leaves without rotation or translation needs a model default.
    // Scale defaults to one on render models.
    let mut needed = vec![false; names.len()];
    for &index in mappings.iter().flatten() {
        let mut current = index;
        while !needed[current] {
            needed[current] = true;
            let parent = graph.nodes[current].parent;
            if parent < 0 {
                break;
            }
            current = parent as usize;
            if current >= names.len() {
                return Err("graph parent index outside node list".into());
            }
        }
    }
    let mut out = Vec::with_capacity(wanted.len());
    for frame in wanted {
        let pose = clip.sample_frame(frame).map_err(|e| e.to_string())?;
        if pose.nodes.len() != graph.nodes.len() {
            return Err("sampled clip and graph have different node counts".into());
        }
        let skeleton = defaults
            .iter()
            .enumerate()
            .map(|(i, default)| {
                let n = &pose.nodes[i];
                if needed[i] && default.is_none() && !(n.has_translation && n.has_rotation) {
                    return Err(format!(
                        "graph node {i} {:?} needs rest channels from a model",
                        names[i]
                    ));
                }
                let mut rest = default.unwrap_or(SkeletonNode {
                    parent: -1,
                    rotation: [0., 0., 0., 1.],
                    translation: [0.; 3],
                    scale: 1.,
                });
                rest.parent = graph.nodes[i].parent;
                Ok(rest)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let world = posed_nodes(&skeleton, &pose, &Matrix::IDENTITY)?;
        out.push(mappings.iter().map(|indices| indices.iter().map(|&i| world[i]).collect()).collect());
    }
    Ok((animation.to_owned(), out))
}

/// Changes in triangle edge length under skinning, measured in model space.
/// Count shared edges once per triangle, so the percentile has the same
/// sampling density as the mesh. Coincident rest endpoints have no ratio.
pub(crate) fn deformation(piece: &Piece, nodes: &[Matrix]) -> serde_json::Value {
    let model = &piece.model.model;
    let points: Vec<_> = model
        .vertices
        .iter()
        .map(|v| model.skin(v, nodes))
        .collect();
    let distance =
        |p: [f32; 3], q: [f32; 3]| (0..3).map(|k| (p[k] - q[k]).powi(2)).sum::<f32>().sqrt();
    let mut ratios = Vec::with_capacity(model.indices.len());
    for face in model.indices.chunks_exact(3) {
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let (a, b) = (face[i] as usize, face[j] as usize);
            let rest = distance(model.vertices[a].position, model.vertices[b].position);
            if rest > 0.0 {
                ratios.push(distance(points[a], points[b]) / rest);
            }
        }
    }
    ratios.sort_unstable_by(f32::total_cmp);
    serde_json::json!({
        "nonfinite_vertices": points.iter().filter(|p| p.iter().any(|v| !v.is_finite())).count(),
        "edges": ratios.len(),
        "edge_ratio_p99": ratios.get((ratios.len().saturating_sub(1) * 99) / 100),
        "edge_ratio_max": ratios.last(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags::StringId;

    #[test]
    fn binds_model_order_to_first_graph_match_and_requires_every_name() {
        let names = [StringId(4), StringId(8), StringId(6), StringId(8)];
        assert_eq!(bind(&names, &[StringId(6), StringId(8)]).unwrap(), [2, 1]);
        assert!(bind(&names, &[StringId(9)]).is_err());
    }

    #[test]
    fn a_movement_is_the_first_clip_of_the_first_name_there_is() {
        let names = ["first_person:idle", "first_person:reload_empty", "first_person:reload_full", "first_person:dual:reload_full"];
        let of = |moves: &[&str]| movement(names.into_iter(), moves);
        assert_eq!(of(&["reload_full", "reload"]), Some("first_person:reload_full"));
        assert_eq!(of(&["reload"]), Some("first_person:reload_empty"));
        assert_eq!(of(&["melee"]), None);
    }
}
