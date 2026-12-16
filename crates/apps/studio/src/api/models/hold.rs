//! The third-person holding pose (`model.render {view: third_person,
//! pose: "hold"}`, docs/apps/studio/agent-api/agent-api-models.md,
//! "`model.*`"): the biped posed with its graph's idle for the weapon,
//! the weapon at the posed hand marker.
//!
//! **What the game does (E).** A unit takes a weapon only when its graph
//! has an `idle` action for the weapon's class and type (`weap +0x288`,
//! `+0x28c`): `0x000cd6a0` passes them with the unit's mode to
//! `0x0010fcd0`, which asks `0x001cc3f0` for `idle` and refuses on none
//! (`h1_objects::arsenal::WEAPON_CLASS`). The lookup tries mode, class
//! and type each exact and then `any` (`0x2963f0`;
//! `crate::app::anim::face::find`).
//!
//! **What the preview does (Design).** The mode is `combat`, the stance a
//! standing player holds a weapon in; frame 0 of the action found. An
//! action that lives in an inherited graph is followed when that graph's
//! nodes are the biped graph's by name and order, and refused by name
//! otherwise.

use map::{FourCC, TagId};
use scenario_edit::native_view::posed_nodes;
use scenario_edit::native_view::preview::{Matrix, Piece};
use tags::anim::{AnimationGraph, AnimationType};
use tags::object::Context;

use crate::app::anim::face::{self, TreeEntry};

/// The mode a standing player holds a weapon in.
pub(super) const MODE: &str = "combat";
/// The action the engine asks for when a unit takes a weapon.
pub(super) const ACTION: &str = "idle";

/// `weap +0x288`: the weapon class the holder's graph is looked up by.
const WEAPON_CLASS: usize = 0x288;
/// `weap +0x28c`: the weapon type (the tag's `weapon_name`).
const WEAPON_TYPE: usize = 0x28c;

/// Why a holding pose was not built.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Refused {
    /// The graph has no idle for the weapon (`no_animation_for_weapon_class`).
    NoClip(String),
    /// The clip or graph does not pose the biped (`pose_fails`).
    Fails(String),
}

/// The weapon's class and type, as the lookup takes them: the type is
/// `any` when the weapon names none.
pub(super) fn labels(ctx: &Context, weap: TagId) -> Result<(String, String), String> {
    let data = super::tag_data(ctx, weap).ok_or("the weap has no tag data")?;
    let class = super::string_at(ctx, data, WEAPON_CLASS)
        .filter(|s| !s.is_empty())
        .ok_or("the weapon names no weapon class (weap weapon_class, +0x288): no unit's graph can hold it")?;
    let kind = super::string_at(ctx, data, WEAPON_TYPE)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "any".to_owned());
    Ok((class, kind))
}

/// The `idle` action the engine's lookup finds for `class` and `kind` in
/// `tree`, or why there is none (the label asked for, and the classes
/// the graph has under the mode).
pub(super) fn pick<'t>(
    tree: &'t [TreeEntry],
    class: &str,
    kind: &str,
) -> Result<&'t TreeEntry, String> {
    if let Some(e) = face::find(tree, [MODE, class, kind], ACTION, false) {
        return Ok(e);
    }
    let mut classes: Vec<&str> = tree
        .iter()
        .filter(|e| !e.overlay && e.mode == MODE && e.name == ACTION)
        .map(|e| e.class.as_str())
        .collect();
    classes.sort_unstable();
    classes.dedup();
    Err(format!(
        "no {MODE}:{class}:{kind}:{ACTION} (nor with any for the class or type): the graph's {MODE} idles are for {}",
        if classes.is_empty() {
            "no class".to_owned()
        } else {
            classes.join(", ")
        }
    ))
}

/// A holding pose: the body's posed nodes and where the action was found.
pub(super) struct Held {
    pub nodes: Vec<Matrix>,
    /// `mode:class:type:idle` as found.
    pub path: String,
    /// Where the action was found differs from the weapon's own labels.
    pub fallback: bool,
}

/// `body` (the biped's model, drawn from `graph`) posed at frame 0 of the
/// idle for `class` and `kind`.
pub(super) fn sample(
    ctx: &Context,
    files: &mut assets::ResourceFiles,
    graph_id: TagId,
    class: &str,
    kind: &str,
    body: &Piece,
) -> Result<Held, Refused> {
    let graph = decode(ctx, graph_id).map_err(Refused::Fails)?;
    let strings = &ctx.catalog.strings;
    let tree = face::tree(&graph, strings);
    let entry = pick(&tree, class, kind).map_err(Refused::NoClip)?;
    let fallback = entry.class != class || entry.kind != kind;
    let path = entry.path();
    let index = usize::try_from(entry.animation)
        .map_err(|_| Refused::NoClip(format!("{path} names no animation")))?;
    let inherited;
    let owner = if entry.graph_index < 0 {
        &graph
    } else {
        let parent = graph
            .inheritance
            .get(entry.graph_index as usize)
            .map(|i| i.graph.id)
            .filter(|id| *id != TagId::NULL)
            .ok_or_else(|| {
                Refused::Fails(format!(
                    "{path} is in inherited graph {}, which the graph does not name",
                    entry.graph_index
                ))
            })?;
        inherited = decode(ctx, parent).map_err(Refused::Fails)?;
        let names = |g: &AnimationGraph| -> Vec<Option<String>> {
            g.nodes
                .iter()
                .map(|n| n.name.resolve(strings).ok().flatten().map(str::to_owned))
                .collect()
        };
        if names(&inherited) != names(&graph) {
            return Err(Refused::Fails(format!(
                "{path} is in inherited graph {}, whose nodes are not the biped graph's",
                entry.graph_index
            )));
        }
        &inherited
    };
    let animation = owner.animations.get(index).ok_or_else(|| {
        Refused::Fails(format!(
            "{path} names animation {index}, past the graph's {}",
            owner.animations.len()
        ))
    })?;
    if animation.anim_type != AnimationType::Base {
        return Err(Refused::Fails(format!("{path} is not a base animation")));
    }
    let clip = owner
        .load_clip(index, &mut sound_clips::Raw(files))
        .map_err(|e| Refused::Fails(format!("{path}: {e}")))?;
    let pose = clip
        .sample_frame(0)
        .map_err(|e| Refused::Fails(format!("{path}: {e}")))?;
    let nodes = posed_nodes(&body.skeleton, &pose, &Matrix::IDENTITY)
        .map_err(|e| Refused::Fails(format!("{path} on the biped's model: {e}")))?;
    Ok(Held {
        nodes,
        path,
        fallback,
    })
}

/// The `jmad` tag `id`, decoded in the map's metadata.
fn decode(ctx: &Context, id: TagId) -> Result<AnimationGraph, String> {
    let tag = ctx
        .catalog
        .get(id)
        .ok_or("the animation graph is not in the map")?;
    if tag.group != FourCC(*b"jmad") {
        return Err("the model's animation is not a jmad".into());
    }
    let (address, _) = tag.location.ok_or("the animation graph has no tag data")?;
    AnimationGraph::decode_in(&ctx.meta.bytes, ctx.meta.base, address).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, animation: i16) -> TreeEntry {
        let p: Vec<&str> = path.split(':').collect();
        TreeEntry {
            mode: p[0].into(),
            class: p[1].into(),
            kind: p[2].into(),
            name: p[3].into(),
            overlay: false,
            graph_index: -1,
            animation,
        }
    }

    fn tree() -> Vec<TreeEntry> {
        vec![
            entry("combat:rifle:any:idle", 0),
            entry("combat:rifle:smg:idle", 1),
            entry("combat:pistol:any:idle", 2),
            entry("crouch:missile:any:idle", 3),
            entry("combat:missile:any:fire_1", 4),
        ]
    }

    #[test]
    fn the_idle_is_looked_up_by_class_then_type_with_any_after_exact() {
        let t = tree();
        assert_eq!(
            pick(&t, "rifle", "smg").unwrap().animation,
            1,
            "exact type first"
        );
        assert_eq!(
            pick(&t, "rifle", "br").unwrap().animation,
            0,
            "then any for the type"
        );
        assert_eq!(pick(&t, "pistol", "any").unwrap().animation, 2);
    }

    #[test]
    fn a_class_with_no_combat_idle_names_the_missing_label() {
        let t = tree();
        let why = pick(&t, "missile", "rl").unwrap_err();
        assert!(why.contains("combat:missile:rl:idle"), "{why}");
        assert!(why.contains("pistol, rifle"), "{why}");
        // An `any` class answers for every class, as the engine's lookup does.
        let mut t = t;
        t.push(entry("combat:any:any:idle", 5));
        let found = pick(&t, "missile", "rl").unwrap();
        assert_eq!(found.path(), "combat:any:any:idle");
    }
}
