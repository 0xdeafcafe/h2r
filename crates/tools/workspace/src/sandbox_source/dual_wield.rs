//! Dual wield is the weapon set's (docs/dev/game-capabilities.md, "Dual
//! wielding"): a build dual wields when the Weapons axis's game answers
//! `weapon.dual_wield` other than `off` (`game_registry`), and then every
//! player biped of the build must hold two.
//!
//! | The biped's graph | The build |
//! |---|---|
//! | has a `dual` class in some mode | its own modes ([`DualModes::Own`]) |
//! | has none (Halo 1's converted graphs) | the Weapons axis's player biped's `dual` classes, each clip retargeted onto its skeleton by node role ([`retarget`], [`DualModes::Retargeted`]) |
//! | has none, and the skeletons do not map | a build error naming the nodes |
//! | there is none | listed ([`DualModes::NoGraph`]): the biped plays nothing, single or dual |
//!
//! The donor's clips come from its own graph or the graphs it inherits
//! (`graph_index`), each skeleton mapped by role. A `dual` class goes only
//! into a mode the biped's graph has (`combat`, `crouch`); a donor mode it
//! lacks (an Elite's `patrol`) is listed and left out. A clip that is an
//! aim grid (codec 8: its frames are cells picked by aim, not times) is not
//! resampled: the class takes the biped's own aim overlay ([`own_overlay`]),
//! as its other classes aim. Root movement (`frame_info_type`) is not
//! carried.
//!
//! First person needs nothing here: each slot plays its own weapon's
//! first-person graph, class `dual` when dual wielding
//! (docs/extensions/game/notes/2026-12-03-first-person-rig-facts.md, "Dual
//! wield"), and the arms are the Weapons axis's (`player.arms`), whose
//! nodes those graphs bind by name.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use anim_edit::{AnimDoc, ClipKind, Node, NodeMapping};
use game_registry::{Answer, Capability};
use map::FourCC;
use tags::StringId;
use tags::anim::{Animation, AnimationType, DataSizes};
use tags::anim_keys::{self, Tolerance};
use tags::anim_sample::{AnimationClip, NodeDefault, Pose};
use tags::defs::{RawVal, Record, Str, Val, decode, encode_as};
use tags::repo::{Body, LooseTag, Origin, RawRes, TagKey, TagSource};

use super::sheets::ref_at;
use crate::edit::def_of;
use crate::sandbox::Sandbox;

const HLMT: FourCC = FourCC(*b"hlmt");
const JMAD: FourCC = FourCC(*b"jmad");
const MODE: FourCC = FourCC(*b"mode");
/// The class a dual-wielding unit's graph is looked up with.
const DUAL: &str = "dual";

/// The nodes of a biped's body by role ([`role`]): each one the biped has
/// must find a node of the donor's, with the same parent's role, or the
/// skeletons do not map.
const BODY: &[&str] = &[
    "pelvis",
    "spine",
    "spine1",
    "neck",
    "neck1",
    "head",
    "l_thigh",
    "r_thigh",
    "l_calf",
    "r_calf",
    "l_horselink",
    "r_horselink",
    "l_foot",
    "r_foot",
    "l_clavicle",
    "r_clavicle",
    "l_upperarm",
    "r_upperarm",
    "l_forearm",
    "r_forearm",
    "l_hand",
    "r_hand",
];

/// The build's dual wield, as the Weapons axis's game answers it
/// ([`crate::sandbox_source::Applied::dual_wield`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DualWield {
    /// The Weapons axis's sandbox.
    pub weapons: String,
    /// The game that sandbox's weapons are (its model word, `halo1`).
    pub game: &'static str,
    /// That game's `weapon.dual_wield` answer; `None` when no game of the
    /// word is registered and no biped of the build needed the answer.
    pub answer: Option<Answer>,
    /// Whether the build dual wields: the answer is not `off`.
    pub on: bool,
    /// Each player biped of the build, when it dual wields.
    pub bipeds: Vec<DualBiped>,
}

/// How one player biped holds two.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DualBiped {
    pub unit: TagKey,
    /// Its animation graph; `None` for [`DualModes::NoGraph`].
    pub graph: Option<TagKey>,
    pub modes: DualModes,
}

/// Where a biped's dual modes come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DualModes {
    /// Its own graph's `dual` classes.
    Own,
    /// The donor graph's `dual` classes, retargeted ([`retarget`]). The
    /// counts are filled when the build reads the graph.
    Retargeted {
        /// The Weapons axis's player biped's graph.
        from: TagKey,
        /// Its nodes no node of the biped's takes (fingers, toes): their
        /// channels are dropped.
        unmapped: Vec<String>,
        /// The biped's nodes no donor node drives (an Elite's mandibles):
        /// they hold their own pose.
        unmoved: Vec<String>,
        done: Retargeted,
    },
    /// The biped has no animation graph: it plays nothing, single or dual.
    NoGraph,
}

/// What [`retarget`] added to a graph.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Retargeted {
    /// `dual` classes added, one per mode of the biped's where the donor has one.
    pub classes: usize,
    /// The donor's modes with a `dual` class the biped's graph has no mode
    /// of (an Elite's `patrol`): left out, as the biped's single classes are.
    pub skipped_modes: Vec<String>,
    /// Clips resampled onto the biped's skeleton.
    pub clips: usize,
    /// Aim grids answered with the biped's own aim overlay ([`own_overlay`]).
    pub aliased: usize,
    /// Clips whose root movement (`frame_info_type`) was left out.
    pub root_motion: usize,
}

/// A graph the build gives the donor's dual modes ([`retarget`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    /// The biped's render model, for its nodes' rest pose.
    pub model: TagKey,
    pub donor_graph: TagKey,
    pub donor_model: TagKey,
    pub mapping: Vec<NodeMapping>,
}

/// Which player of the build a unit is: it takes the dual modes of the
/// Weapons axis's unit of the same place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seat {
    Multiplayer,
    Campaign,
    Elite,
}

/// The model word of the game a sandbox's tags are: the host's for no
/// prefix, else the registered game whose store holds its prefix
/// (`game_registry`); empty for a prefix no registered game holds.
pub(crate) fn game_of(sandbox: &Sandbox) -> &'static str {
    let game = if sandbox.prefix.is_empty() {
        game_registry::host()
    } else {
        sandbox.store_game().and_then(|g| game_registry::of_store_dir(g.dir()))
    };
    game.map_or("", |g| g.key())
}

fn seat_unit(sandbox: &Sandbox, seat: Seat) -> &TagKey {
    match seat {
        Seat::Multiplayer => &sandbox.player_multiplayer,
        Seat::Campaign => &sandbox.player_campaign,
        Seat::Elite => sandbox
            .player_elite
            .as_ref()
            .map_or(&sandbox.player_multiplayer, |e| &e.unit),
    }
}

/// A unit's render model and graph through its model (`obje +0x34`,
/// `hlmt +0x0` and `+0x10`).
enum Found {
    /// The source has no such unit: it is not in this build.
    Absent,
    NoGraph,
    Graph {
        model: Option<TagKey>,
        graph: TagKey,
    },
}

fn found<S: TagSource>(src: &mut S, unit: &TagKey) -> Result<Found, String> {
    let read = |src: &mut S, key: &TagKey| src.read(key).map_err(|e| format!("{key}: {e}"));
    let Some(tag) = read(src, unit)? else {
        return Ok(Found::Absent);
    };
    let first = |t: &LooseTag, at: usize, group: FourCC| {
        t.tree()
            .and_then(|t| t.nodes.first())
            .and_then(|n| ref_at(n, at))
            .filter(|k| k.group == group)
    };
    let Some(hlmt) = first(&tag, 0x34, HLMT) else {
        return Ok(Found::NoGraph);
    };
    let Some(model) = read(src, &hlmt)? else {
        return Ok(Found::NoGraph);
    };
    let Some(graph) = first(&model, 0x10, JMAD) else {
        return Ok(Found::NoGraph);
    };
    Ok(Found::Graph {
        model: first(&model, 0x0, MODE),
        graph,
    })
}

fn record<S: TagSource>(src: &mut S, key: &TagKey) -> Result<Record, String> {
    let tag = src
        .read(key)
        .map_err(|e| format!("{key}: {e}"))?
        .ok_or_else(|| format!("{key} is not in the store"))?;
    decode(def_of(key.group)?, &tag).map_err(|e| format!("{key}: {e}"))
}

/// Decides the build's dual wield from the Weapons axis's game and plans
/// each player biped's dual modes. `multiplayer`: the level's players are
/// its multiplayer unit and Elite, else its campaign unit.
pub(crate) fn plan<S: TagSource>(
    src: &mut S,
    weapons: &Sandbox,
    target: &Sandbox,
    multiplayer: bool,
) -> Result<(DualWield, BTreeMap<TagKey, Plan>), String> {
    // This crate's tests register the games as the composition roots do.
    #[cfg(test)]
    crate::register_games();
    let game = game_of(weapons);
    let answer = game_registry::find(game).map(|g| g.answer(Capability::WeaponDualWield).answer);
    let mut out = DualWield {
        weapons: weapons.id.clone(),
        game,
        answer,
        on: answer.is_some_and(|a| a != Answer::Off),
        bipeds: Vec::new(),
    };
    let mut plans = BTreeMap::new();
    if answer == Some(Answer::Off) {
        return Ok((out, plans));
    }
    let seats: &[Seat] = if multiplayer {
        if target.player_elite.is_some() {
            &[Seat::Multiplayer, Seat::Elite]
        } else {
            &[Seat::Multiplayer]
        }
    } else {
        &[Seat::Campaign]
    };
    let mut bipeds = Vec::new();
    for &seat in seats {
        let unit = seat_unit(target, seat).clone();
        if bipeds.iter().any(|b: &DualBiped| b.unit == unit) {
            continue;
        }
        let (graph, modes) = match found(src, &unit)? {
            Found::Absent => continue,
            Found::NoGraph => (None, DualModes::NoGraph),
            Found::Graph { model, graph } => {
                if has_dual(&record(src, &graph)?) {
                    (Some(graph), DualModes::Own)
                } else if answer.is_none() {
                    return Err(format!(
                        "{unit}: its graph {graph} has no dual modes, and no game {game} (the Weapons axis's, {}) is registered to say whether the match dual wields (game_registry::register)",
                        weapons.id
                    ));
                } else {
                    let model = model.ok_or_else(|| format!("{unit}: its model names no render model, so its graph {graph} cannot take dual modes"))?;
                    let (plan, unmapped, unmoved) =
                        plan_one(src, weapons, seat, &unit, &graph, model)?;
                    let from = plan.donor_graph.clone();
                    plans.insert(graph.clone(), plan);
                    (
                        Some(graph),
                        DualModes::Retargeted {
                            from,
                            unmapped,
                            unmoved,
                            done: Retargeted::default(),
                        },
                    )
                }
            }
        };
        bipeds.push(DualBiped { unit, graph, modes });
    }
    if out.on {
        out.bipeds = bipeds;
    }
    Ok((out, plans))
}

fn plan_one<S: TagSource>(
    src: &mut S,
    weapons: &Sandbox,
    seat: Seat,
    unit: &TagKey,
    graph: &TagKey,
    model: TagKey,
) -> Result<(Plan, Vec<String>, Vec<String>), String> {
    let donor = seat_unit(weapons, seat);
    let (donor_model, donor_graph) = match found(src, donor)? {
        Found::Graph {
            model: Some(m),
            graph,
        } => (m, graph),
        _ => {
            return Err(format!(
                "{unit}: its graph {graph} has no dual modes, and the Weapons axis's ({}) unit {donor} has no graph and render model to give them",
                weapons.id
            ));
        }
    };
    let donor_rec = record(src, &donor_graph)?;
    if !has_dual(&donor_rec) {
        return Err(format!(
            "{unit}: its graph {graph} has no dual modes, and the Weapons axis's ({}) graph {donor_graph} has none to give",
            weapons.id
        ));
    }
    let from = nodes(&donor_rec)?;
    let to = nodes(&record(src, graph)?)?;
    let (mapping, unmapped, unmoved) = map_nodes(&from, &to).map_err(|why| {
        format!("{unit}: the skeletons of {graph} and {donor_graph} do not map: {why}")
    })?;
    // The rest poses must be there now, not when the graph is read.
    rest(&record(src, &model)?, &to).map_err(|why| format!("{unit}: {model}: {why}"))?;
    rest(&record(src, &donor_model)?, &from)
        .map_err(|why| format!("{unit}: {donor_model}: {why}"))?;
    Ok((
        Plan {
            model,
            donor_graph,
            donor_model,
            mapping,
        },
        unmapped,
        unmoved,
    ))
}

/// A node's role: Halo 2's spelling (`l_upperarm`), with a 3ds Max Biped
/// name that converted Halo 1 graphs keep (`bip01 l upperarm`) read as it.
pub(crate) fn role(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("bip01 ") else {
        return lower.replace(' ', "_");
    };
    match rest.split_at_checked(2) {
        Some((side @ ("l " | "r "), tail)) => format!("{}_{}", &side[..1], tail.replace(' ', "_")),
        _ => rest.replace(' ', "_"),
    }
}

/// Each donor node to the biped's node of its role ([`role`]), and the
/// names of the donor's nodes that map to none and the biped's that no
/// donor node drives. Fails when a [`BODY`] node of the biped's has no
/// donor node, or its parent's role is not its donor node's parent's.
pub(crate) fn map_nodes(
    from: &[Node],
    to: &[Node],
) -> Result<(Vec<NodeMapping>, Vec<String>, Vec<String>), String> {
    let name = |n: &Node| n.name.clone().unwrap_or_default();
    let roles_to: Vec<String> = to.iter().map(|n| role(&name(n))).collect();
    let roles_from: Vec<String> = from.iter().map(|n| role(&name(n))).collect();
    let unique = |roles: &[String], r: &str| {
        let mut it = roles.iter().enumerate().filter(|(_, x)| x.as_str() == r);
        match (it.next(), it.next()) {
            (Some((i, _)), None) => Some(i),
            _ => None,
        }
    };
    let mapping: Vec<NodeMapping> = roles_from
        .iter()
        .enumerate()
        .map(|(source, r)| NodeMapping {
            source,
            target: (unique(&roles_from, r) == Some(source))
                .then(|| unique(&roles_to, r))
                .flatten(),
        })
        .collect();
    let mut missing = Vec::new();
    let mut parents = Vec::new();
    for (t, r) in roles_to.iter().enumerate() {
        if !BODY.contains(&r.as_str()) {
            continue;
        }
        let Some(m) = mapping.iter().find(|m| m.target == Some(t)) else {
            missing.push(name(&to[t]));
            continue;
        };
        let parent_role = |nodes: &[Node], roles: &[String], i: usize| {
            usize::try_from(nodes[i].parent)
                .ok()
                .map(|p| roles[p].clone())
        };
        let (a, b) = (
            parent_role(to, &roles_to, t),
            parent_role(from, &roles_from, m.source),
        );
        if a != b {
            parents.push(format!(
                "{} under {} against {} under {}",
                name(&to[t]),
                a.as_deref().unwrap_or("nothing"),
                name(&from[m.source]),
                b.as_deref().unwrap_or("nothing")
            ));
        }
    }
    if !roles_to.iter().any(|r| r == "pelvis")
        || !["l_hand", "r_hand"]
            .iter()
            .all(|h| roles_to.iter().any(|r| r == h))
    {
        return Err("the biped's graph has no pelvis and two hands by name".into());
    }
    if !missing.is_empty() {
        return Err(format!("no donor node for {}", missing.join(", ")));
    }
    if !parents.is_empty() {
        return Err(format!("parents differ: {}", parents.join("; ")));
    }
    let unmapped = mapping
        .iter()
        .filter(|m| m.target.is_none())
        .map(|m| name(&from[m.source]))
        .collect();
    let unmoved = (0..to.len())
        .filter(|t| !mapping.iter().any(|m| m.target == Some(*t)))
        .map(|t| name(&to[t]))
        .collect();
    Ok((mapping, unmapped, unmoved))
}

fn text<'a>(r: &'a Record, field: &str) -> Option<&'a str> {
    match r.get(field) {
        Some(Val::String(Str::Text(s))) => Some(s),
        _ => None,
    }
}

fn int(r: &Record, field: &str) -> Result<i64, String> {
    match r.get(field) {
        Some(Val::Int(n)) => Ok(*n),
        Some(Val::Enum(n) | Val::Word(n) | Val::Flags(n)) => Ok(i64::from(*n)),
        _ => Err(format!("missing {field}")),
    }
}

fn put(r: &mut Record, field: &str, value: i64) -> Result<(), String> {
    let slot = r.get_mut(field).ok_or_else(|| format!("missing {field}"))?;
    *slot = match slot {
        Val::Int(_) => Val::Int(value),
        Val::Enum(_) => Val::Enum(value as u32),
        Val::Word(_) => Val::Word(value as u32),
        Val::Flags(_) => Val::Flags(value as u32),
        _ => return Err(format!("{field} is not a number")),
    };
    Ok(())
}

fn block<'a>(r: &'a Record, field: &str) -> &'a [Record] {
    match r.get(field) {
        Some(Val::Block(rows)) => rows,
        _ => &[],
    }
}

fn rows<'a>(r: &'a mut Record, field: &str) -> Result<&'a mut Vec<Record>, String> {
    match r.get_mut(field) {
        Some(Val::Block(rows)) => Ok(rows),
        _ => Err(format!("missing block {field}")),
    }
}

fn floats<const N: usize>(r: &Record, field: &str) -> Result<[f32; N], String> {
    let Some(Val::List(items)) = r.get(field) else {
        return Err(format!("missing {field}"));
    };
    let got: Vec<f32> = items
        .iter()
        .filter_map(|v| match v {
            Val::Float(f) => Some(*f),
            _ => None,
        })
        .collect();
    got.try_into()
        .map_err(|_| format!("{field} is not {N} floats"))
}

/// Whether some mode of the graph has a `dual` class.
pub(crate) fn has_dual(graph: &Record) -> bool {
    block(graph, "modes").iter().any(|m| {
        block(m, "classes")
            .iter()
            .any(|c| text(c, "name") == Some(DUAL))
    })
}

/// The graph's skeleton (`jmad +0xc`).
fn nodes(graph: &Record) -> Result<Vec<Node>, String> {
    block(graph, "nodes")
        .iter()
        .map(|n| {
            Ok(Node {
                name: text(n, "name").map(str::to_owned),
                parent: int(n, "parent")? as i16,
            })
        })
        .collect()
}

/// Each graph node's rest pose: the render model's node of its name
/// (`mode +0x48`), under the graph's parent.
fn rest(model: &Record, graph: &[Node]) -> Result<Vec<NodeDefault>, String> {
    rest_of(model, graph, &[])
}

/// [`rest`], with each node `loose` marks (one whose channels are dropped)
/// at identity when the render model has no node of its name: an
/// inherited graph can name nodes its user's model lacks.
fn rest_of(model: &Record, graph: &[Node], loose: &[bool]) -> Result<Vec<NodeDefault>, String> {
    let nodes = block(model, "nodes");
    graph
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let name = g.name.as_deref().unwrap_or_default();
            let found = nodes
                .iter()
                .find(|n| text(n, "name").is_some_and(|m| m.eq_ignore_ascii_case(name)));
            let n = match found {
                Some(n) => n,
                None if loose.get(i) == Some(&true) => {
                    let identity = [0.0, 0.0, 0.0, 1.0];
                    return Ok(NodeDefault {
                        parent: g.parent,
                        rotation: identity,
                        translation: [0.0; 3],
                        scale: 1.0,
                    });
                }
                None => return Err(format!("no render model node {name:?}")),
            };
            let scale = match n.get("default_scale") {
                Some(Val::Float(s)) if *s != 0.0 => *s,
                _ => 1.0,
            };
            Ok(NodeDefault {
                parent: g.parent,
                rotation: floats(n, "orientation")?,
                translation: floats(n, "translation")?,
                scale,
            })
        })
        .collect()
}

/// The sampling reader's view of a clip record.
pub(crate) fn animation(r: &Record) -> Result<Animation, String> {
    let small = |f: &str| int(r, f).map(|n| n as u8);
    Ok(Animation {
        name: StringId(0),
        node_list_checksum: 0,
        checksums: [0; 2],
        anim_type: AnimationType::from_u8(small("animation_type")?),
        frame_info_type: small("frame_info_type")?,
        unknown_12: 0,
        node_count: small("node_count")?,
        frame_count: int(r, "frame_count")? as i16,
        flags: int(r, "flags")? as u16,
        unknown_18: [0; 8],
        unknown_20: 0,
        resource_index: int(r, "resource_index")? as u32,
        data_offset: int(r, "data_offset")? as u32,
        static_pose: -1,
        unknown_2e: 0,
        link_a: -1,
        link_b: -1,
        inline_size: 0,
        inline_address: 0,
        sizes: DataSizes {
            static_flags: small("static_flag_set_size")?,
            animated_flags: small("animated_flag_set_size")?,
            unknown: [0; 2],
            unknown_4: 0,
            static_size: int(r, "static_stream_size")? as u16,
            unknown_8: 0,
            animated_size: int(r, "animated_stream_size")? as u32,
        },
        frame_events: Vec::new(),
        sound_events: Vec::new(),
        effect_events: Vec::new(),
        extra_block_count: 0,
    })
}

/// Gives `graph` (the biped's, without dual modes) a `dual` class in each
/// mode where the plan's donor graph has one, every clip it names
/// retargeted onto the graph's skeleton (`anim_edit::retarget`) and baked
/// in a resource of its own, whose bytes go in `raws` by hash. The donor's
/// sounds and effects the clips name are added to the graph's lists.
pub(crate) fn retarget<S: TagSource>(
    src: &mut S,
    plan: &Plan,
    graph: &mut LooseTag,
    raws: &mut HashMap<[u8; 32], Vec<u8>>,
) -> Result<Retargeted, String> {
    let def = def_of(JMAD)?;
    let base = graph.tree().ok_or("the graph is an alias")?.clone();
    let mut build = decode(def, graph).map_err(|e| e.to_string())?;
    let donor = record(src, &plan.donor_graph)?;
    let donor_model = record(src, &plan.donor_model)?;
    let to = nodes(&build)?;
    let to_rest = rest(&record(src, &plan.model)?, &to)?;
    let own = build.clone();
    let mut copy = Graft {
        src,
        donor: &donor,
        donor_key: &plan.donor_graph,
        donor_model: &donor_model,
        own: &own,
        build: &mut build,
        key: &graph.key,
        to: &to,
        to_rest: &to_rest,
        raws,
        sources: BTreeMap::new(),
        memo: BTreeMap::new(),
        refs: BTreeMap::new(),
        done: Retargeted::default(),
        mode: String::new(),
    };
    for mode in block(&donor, "modes") {
        let Some(class) = block(mode, "classes")
            .iter()
            .find(|c| text(c, "name") == Some(DUAL))
        else {
            continue;
        };
        let name = text(mode, "name").unwrap_or_default().to_owned();
        let Some(at) = block(copy.build, "modes")
            .iter()
            .position(|m| text(m, "name") == Some(name.as_str()))
        else {
            copy.done.skipped_modes.push(name);
            continue;
        };
        copy.mode = name.clone();
        let mut class = class.clone();
        copy.walk(&mut class)?;
        rows(&mut rows(copy.build, "modes")?[at], "classes")?.push(class);
        copy.done.classes += 1;
    }
    let done = copy.done;
    let mut merged = encode_as(def, graph.key.clone(), &build, base.region, base.format)
        .map_err(|e| e.to_string())?;
    if let Body::Tree(tree) = &mut merged.body {
        tree.losses = base.losses.clone();
    }
    *graph = merged;
    Ok(done)
}

struct Graft<'a, S> {
    src: &'a mut S,
    donor: &'a Record,
    donor_key: &'a TagKey,
    /// The donor's render model: the rest pose of its graph's nodes and of
    /// the graphs it inherits.
    donor_model: &'a Record,
    /// The biped's graph as it was, for its own aim overlays.
    own: &'a Record,
    build: &'a mut Record,
    key: &'a TagKey,
    to: &'a [Node],
    to_rest: &'a [NodeDefault],
    raws: &'a mut HashMap<[u8; 32], Vec<u8>>,
    /// The graphs the donor's clips are in, by the clips' `graph_index`:
    /// -1 the donor's own, else an entry of its inheritance list.
    sources: BTreeMap<i64, Source>,
    /// (graph index, clip index) to the graph's clip.
    memo: BTreeMap<(i64, i64), i64>,
    /// A source graph's list row (`sound_references`, `effect_references`,
    /// `blend_screens`) to the graph's.
    refs: BTreeMap<(i64, &'static str, i64), i64>,
    done: Retargeted,
    /// The donor mode being copied.
    mode: String,
}

/// A graph clips are retargeted from: its record, skeleton, rest pose and
/// node mapping onto the biped's ([`map_nodes`]).
struct Source {
    rec: Record,
    nodes: Vec<Node>,
    rest: Vec<NodeDefault>,
    mapping: Vec<NodeMapping>,
}

impl<S: TagSource> Graft<'_, S> {
    /// The source graph of `graph_index`, read once.
    fn source(&mut self, graph: i64) -> Result<&Source, String> {
        if !self.sources.contains_key(&graph) {
            let (key, rec) = if graph == -1 {
                (self.donor_key.clone(), self.donor.clone())
            } else {
                let entry = usize::try_from(graph)
                    .ok()
                    .and_then(|g| block(self.donor, "inheritance").get(g))
                    .ok_or_else(|| format!("inherited graph {graph} out of range"))?;
                let Some(Val::Ref {
                    target: tags::defs::Target::Key(key),
                    ..
                }) = entry.get("graph")
                else {
                    return Err(format!("inherited graph {graph} names no graph"));
                };
                (key.clone(), record(self.src, key)?)
            };
            let nodes = nodes(&rec)?;
            let (mapping, _, _) = map_nodes(&nodes, self.to).map_err(|why| {
                format!("the skeletons of {} and {key} do not map: {why}", self.key)
            })?;
            let loose: Vec<bool> = mapping.iter().map(|m| m.target.is_none()).collect();
            let rest =
                rest_of(self.donor_model, &nodes, &loose).map_err(|why| format!("{key}: {why}"))?;
            self.sources.insert(
                graph,
                Source {
                    rec,
                    nodes,
                    rest,
                    mapping,
                },
            );
        }
        Ok(&self.sources[&graph])
    }

    /// Points every clip index under `r` at the graph's copy of it.
    fn walk(&mut self, r: &mut Record) -> Result<(), String> {
        if let Some(Val::Int(index)) = r.get("animation_index").cloned()
            && index != -1
        {
            let graph = int(r, "graph_index")?;
            let label = text(r, "label")
                .or_else(|| text(r, "name"))
                .map(str::to_owned);
            let new = self.clip(graph, index, label.as_deref())?;
            put(r, "animation_index", new)?;
            put(r, "graph_index", -1)?;
        }
        for (name, value) in &mut r.fields {
            match (name.as_str(), value) {
                // Resource indices of the donor's: the graph's are its own.
                ("preloaded_resources_a" | "preloaded_resources_b", Val::Block(rows)) => {
                    rows.clear()
                }
                (_, Val::Block(rows)) => {
                    for row in rows {
                        self.walk(row)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn clip(&mut self, graph: i64, index: i64, label: Option<&str>) -> Result<i64, String> {
        if let Some(new) = self.memo.get(&(graph, index)) {
            return Ok(*new);
        }
        let i = usize::try_from(index).map_err(|_| format!("clip index {index}"))?;
        let mode = self.mode.clone();
        let source = self.source(graph)?;
        let rec = block(&source.rec, "animations")
            .get(i)
            .ok_or_else(|| format!("clip index {i} out of range"))?
            .clone();
        let name = text(&rec, "name").unwrap_or_default().to_owned();
        let what = format!("{mode}'s clip {name:?}");
        let fail = |why: String| format!("{what}: {why}");
        let anim = animation(&rec).map_err(fail)?;
        if !anim.in_resource() {
            return Err(fail("inline data".into()));
        }
        let resource = block(&source.rec, "data_resources")
            .get(anim.resource_index as usize)
            .ok_or_else(|| fail("resource out of range".into()))?;
        let Some(Val::Raw(RawVal::Res(raw))) = resource.get("data") else {
            return Err(fail("its resource has no data".into()));
        };
        let raw = raw.clone();
        let bytes = self.src.raw(&raw).map_err(|e| fail(e.to_string()))?;
        let clip = AnimationClip::from_shared(&anim, Arc::from(bytes), anim.data_offset as usize)
            .map_err(|e| fail(e.to_string()))?;
        if clip.is_aim_grid() {
            let label = label.ok_or_else(|| fail("an aim grid with no label".into()))?;
            let own = own_overlay(self.own, &self.mode, label).ok_or_else(|| {
                fail(format!(
                    "an aim grid, and {} has no {label:?} overlay of its own to aim with",
                    self.key
                ))
            })?;
            self.memo.insert((graph, index), own);
            self.done.aliased += 1;
            return Ok(own);
        }
        let kind = ClipKind::try_from(anim.anim_type).map_err(fail)?;
        let poses = (0..clip.frame_count())
            .map(|f| clip.sample_frame(f))
            .collect::<Result<Vec<Pose>, _>>()
            .map_err(|e| fail(e.to_string()))?;
        let keys = anim_keys::reduce(&poses, Tolerance::DEFAULT);
        let source = &self.sources[&graph];
        let doc = AnimDoc::from_reduced(name.clone(), source.nodes.clone(), keys).map_err(fail)?;
        let (moved, _) = anim_edit::retarget(
            &doc,
            &source.rest,
            self.to,
            self.to_rest,
            &source.mapping,
            name.clone(),
            kind,
        )
        .map_err(fail)?;
        let encoded = anim_edit::encode(&moved, kind).map_err(fail)?;

        // The donor's record, its data the new resource's.
        let mut out = rec.clone();
        let checksum =
            block(self.own, "animations")
                .first()
                .and_then(|a| match a.get("node_list_checksum") {
                    Some(Val::Word(w)) => Some(i64::from(*w)),
                    _ => None,
                });
        if let Some(sum) = checksum {
            put(&mut out, "node_list_checksum", sum).map_err(fail)?;
        }
        if int(&rec, "frame_info_type").map_err(fail)? != 0 {
            self.done.root_motion += 1;
        }
        let resource = self.resource(encoded.bytes).map_err(fail)?;
        for (field, value) in [
            ("node_count", self.to.len() as i64),
            ("frame_info_type", 0),
            ("flags", i64::from(anim.flags | Animation::FLAG_IN_RESOURCE)),
            ("resource_index", resource),
            ("data_offset", 0),
            ("static_pose", -1),
            ("linked_animation_a", -1),
            ("linked_animation_b", -1),
            ("static_flag_set_size", i64::from(encoded.flag_size)),
            ("animated_flag_set_size", i64::from(encoded.flag_size)),
            ("static_stream_size", i64::from(encoded.static_size)),
            ("animated_stream_size", i64::from(encoded.animated_size)),
        ] {
            put(&mut out, field, value).map_err(fail)?;
        }
        // The movement and frame offset data the baked blob does not hold.
        for field in ["movement_data_size", "frame_offset_data_size"] {
            if out.get(field).is_some() {
                put(&mut out, field, 0).map_err(fail)?;
            }
        }
        let screen = int(&rec, "blend_screen_index").map_err(fail)?;
        if screen >= 0 {
            let at = self
                .list_row(graph, "blend_screens", screen)
                .map_err(fail)?;
            put(&mut out, "blend_screen_index", at).map_err(fail)?;
        }
        for (events, reference, list) in [
            ("sound_events", "sound", "sound_references"),
            ("effect_events", "effect", "effect_references"),
        ] {
            let mut evs = rows(&mut out, events).map_err(fail)?.clone();
            for e in &mut evs {
                let old = int(e, reference).map_err(fail)?;
                if old >= 0 {
                    let new = self.list_row(graph, list, old).map_err(fail)?;
                    put(e, reference, new).map_err(fail)?;
                }
            }
            *rows(&mut out, events).map_err(fail)? = evs;
        }
        // Node indices of the donor's skeleton.
        if let Ok(r) = rows(&mut out, "object_space_parent_nodes") {
            r.clear();
        }
        let clips = rows(self.build, "animations")?;
        let new = clips.len() as i64;
        clips.push(out);
        self.memo.insert((graph, index), new);
        self.done.clips += 1;
        Ok(new)
    }

    /// A resource row of the graph's holding `bytes`: a copy of its first
    /// row (or the donor's) with the new data.
    fn resource(&mut self, bytes: Vec<u8>) -> Result<i64, String> {
        let template = block(self.build, "data_resources")
            .first()
            .or_else(|| block(self.donor, "data_resources").first())
            .cloned()
            .ok_or("no data resource row to copy")?;
        let raw = RawRes {
            origin: Origin::Local,
            len: bytes.len() as u32,
            hash: tags::repo::sha256(&bytes),
        };
        let mut row = template;
        put(&mut row, "size", i64::from(raw.len))?;
        let slot = row.get_mut("data").ok_or("missing data")?;
        *slot = Val::Raw(RawVal::Res(raw.clone()));
        self.raws.insert(raw.hash, bytes);
        let list = rows(self.build, "data_resources")?;
        list.push(row);
        Ok(list.len() as i64 - 1)
    }

    /// The graph's row equal to source graph `graph`'s row `index` of
    /// `list`, added when it has none.
    fn list_row(&mut self, graph: i64, list: &'static str, index: i64) -> Result<i64, String> {
        if let Some(at) = self.refs.get(&(graph, list, index)) {
            return Ok(*at);
        }
        let row = block(&self.sources[&graph].rec, list)
            .get(usize::try_from(index).map_err(|_| format!("{list} index {index}"))?)
            .ok_or_else(|| format!("{list} index {index} out of range"))?
            .clone();
        let rows = rows(self.build, list)?;
        let at = match rows.iter().position(|r| *r == row) {
            Some(at) => at,
            None => {
                rows.push(row);
                rows.len() - 1
            }
        } as i64;
        self.refs.insert((graph, list, index), at);
        Ok(at)
    }
}

/// The graph's own aim clip for overlay `label` (`aim_still_up`): in the
/// mode `mode` first, then any; its pistol stance first, then rifle, then
/// any class; the label itself first, then one of its aim (`aim_move`),
/// then any aim overlay (a Halo 1 graph has no moving aim: it aims still
/// while it moves, as its single classes do).
fn own_overlay(graph: &Record, mode: &str, label: &str) -> Option<i64> {
    let aim = |l: &str| l.split('_').take(2).collect::<Vec<_>>().join("_");
    let modes = block(graph, "modes");
    let mode_order = modes
        .iter()
        .filter(|m| text(m, "name") == Some(mode))
        .chain(modes.iter().filter(|m| text(m, "name") != Some(mode)));
    let mode_order: Vec<&Record> = mode_order.collect();
    for rung in 0..3 {
        for m in &mode_order {
            let classes = block(m, "classes");
            let rank = |c: &&Record| match text(c, "name") {
                Some("pistol") => 0,
                Some("rifle") => 1,
                _ => 2,
            };
            let mut ordered: Vec<&Record> = classes.iter().collect();
            ordered.sort_by_key(rank);
            for class in ordered {
                for ty in block(class, "types") {
                    // A converted Halo 1 graph can list its aim clips as
                    // actions (`aim_still`) rather than overlays.
                    let rows = block(ty, "overlays").iter().chain(block(ty, "actions"));
                    for o in rows {
                        let Some(l) = text(o, "label").or_else(|| text(o, "name")) else {
                            continue;
                        };
                        let hit = match rung {
                            0 => l == label,
                            1 => l.starts_with("aim_") && aim(l) == aim(label),
                            _ => l.starts_with("aim_"),
                        };
                        if hit
                            && int(o, "graph_index").ok() == Some(-1)
                            && let Ok(i) = int(o, "animation_index")
                            && i >= 0
                        {
                            return Some(i);
                        }
                    }
                }
            }
        }
    }
    None
}
