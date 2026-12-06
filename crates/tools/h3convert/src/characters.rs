//! The Halo 3 Spartan as Halo 2 tags: its third-person render model, its
//! first-person hands and body, its animation graph and the first-person
//! weapon graphs (docs/tools/h3/animation.md, "The Spartan").
//!
//! The first-person keys a weapon names are [`first_person_hands`],
//! [`first_person_body`] and [`first_person_graph`].

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use h1store::Refs;
use h3map::resource::MapSet;
use h3map::{FourCc, TagId as H3Id};
use h1_assets::models::h1 as h1m;
use map::FourCC;
use map::build::Block;
use tags::defs::{self, Defs, Record, Target, Val};
use tags::repo::{LooseTag, TagFormat, TagKey};

use crate::objects::{
    Collision, Header, ModelRefs, Object, Out, coll_root, h3_key, hlmt_root_animated, mode_out, read_collision,
    render_model,
};
use crate::structure::key;
use crate::{Result, animation, invalid, model};

/// The Spartan's third-person render model.
pub const SPARTAN_MODEL: &str = "objects\\characters\\masterchief\\mp_masterchief\\mp_masterchief";
/// The first-person hands (and arms) model.
pub const SPARTAN_FP_HANDS: &str = "objects\\characters\\masterchief\\mp_masterchief\\fp\\fp";
/// The first-person body model.
pub const SPARTAN_FP_BODY: &str = "objects\\characters\\masterchief\\mp_masterchief\\fp_body\\fp_body";
/// The Spartan's third-person animation graph.
pub const SPARTAN_GRAPH: &str = "objects\\characters\\masterchief\\masterchief";
/// Where the first-person weapon graphs are: `<dir><kind>\fp_<weapon>\fp_<weapon>`.
pub const FIRST_PERSON_GRAPHS: &str = "objects\\characters\\masterchief\\fp\\weapons\\";

/// The stored key of the first-person hands model under `prefix`.
pub fn first_person_hands(prefix: &str) -> TagKey {
    key(prefix, FourCC(*b"mode"), SPARTAN_FP_HANDS)
}

/// The stored key of the first-person body model under `prefix`.
pub fn first_person_body(prefix: &str) -> TagKey {
    key(prefix, FourCC(*b"mode"), SPARTAN_FP_BODY)
}

/// The stored key of the first-person graph of a weapon, by the Halo 3
/// graph's path (`objects\characters\masterchief\fp\weapons\rifle\fp_battle_rifle\fp_battle_rifle`).
pub fn first_person_graph(prefix: &str, path: &str) -> TagKey {
    key(prefix, FourCC(*b"jmad"), path)
}

/// The graph `id` as a Halo 2 `jmad` under `prefix`, and what it loses.
pub fn graph_out<R: Read + Seek>(set: &mut MapSet<R>, id: H3Id, prefix: &str) -> Result<(Out, Vec<String>)> {
    let k = h3_key(&set.main, id, prefix)?;
    let g = animation::read(set, id)?;
    let (root, raw) = animation::convert(&g)?;
    Ok((Out { key: k, root, raw, refs: Refs::new() }, g.losses))
}

/// The render model `id` as a Halo 2 `mode`, skinned vertices kept.
fn model_tag<R: Read + Seek>(
    set: &mut MapSet<R>,
    id: H3Id,
    prefix: &str,
    losses: &mut Vec<(TagKey, String)>,
    materials: &mut BTreeSet<TagKey>,
) -> Result<Out> {
    let (k, m) = render_model(set, id, prefix, losses)?;
    let (h1, extra) = model::to_halo1_skinned(&m, false)?;
    materials.extend(m.materials.iter().map(|x| x.key.clone()));
    mode_out(&m, k, &h1, &extra, false)
}

fn find<R: Read + Seek>(set: &MapSet<R>, group: &str, path: &str) -> Result<H3Id> {
    set.main
        .find_tag(path, FourCc::new(group).expect("fourcc"))
        .ok_or_else(|| invalid(format!("{path}.{group}: not in the map")))
}

/// The Spartan's biped (`bipd`).
pub const SPARTAN_BIPED: &str = SPARTAN_MODEL;
/// The Halo 2 player biped whose `bipd` the Spartan's is written over
/// ([`spartan_biped`]).
pub const HALO2_PLAYER: &str = "objects\\characters\\masterchief\\masterchief_mp";
/// The player's HUD (`chdt`): the one with the shield, motion sensor and
/// grenade collections (V: Guardian's `ui\chud\spartan`, docs/tools/h3/hud.md).
pub const SPARTAN_HUD: &str = "ui\\chud\\spartan";

/// Halo 3 `hlmt +0x7c`: the materials (`0x14` each): the collision
/// material's name at `+0`, its global material's name at `+0xc` (V: the
/// Spartan's `head` and `body`, both `hard_metal_thin_hum_masterchief`).
pub const H3_HLMT_MATERIALS: usize = 0x7c;
pub const H3_HLMT_MATERIAL: usize = 0x14;

/// What the Spartan's `bipd` takes from its Halo 3 tags.
#[derive(Debug, Clone, PartialEq)]
pub struct BipedSource {
    pub key: TagKey,
    pub hlmt: TagKey,
    pub mode: TagKey,
    pub bounding_radius: f32,
    pub bounding_offset: [f32; 3],
    /// The render model's node names, in order.
    pub nodes: Vec<String>,
    /// The render model's marker group names.
    pub markers: Vec<String>,
    /// The HUD step's `nhdt` for the player's `chdt` ([`SPARTAN_HUD`],
    /// `arsenal::hud_key`), which the biped names in its HUD interfaces;
    /// `None` when the map has no such `chdt` (the template's HUD stays,
    /// a named loss).
    pub hud: Option<TagKey>,
}

/// Where one Halo 3 multiplayer player character's tags are, and the Halo
/// 2 player biped its `bipd` is written over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Player {
    pub biped: &'static str,
    pub fp_hands: &'static str,
    pub fp_body: &'static str,
    /// The folder of its first-person weapon graphs.
    pub fp_graphs: &'static str,
    pub hud: &'static str,
    pub halo2_template: &'static str,
}

/// The Spartan.
pub const SPARTAN: Player = Player {
    biped: SPARTAN_BIPED,
    fp_hands: SPARTAN_FP_HANDS,
    fp_body: SPARTAN_FP_BODY,
    fp_graphs: FIRST_PERSON_GRAPHS,
    hud: SPARTAN_HUD,
    halo2_template: HALO2_PLAYER,
};

/// The multiplayer Elite (V: every multiplayer map on the disc holds
/// these, scripts/h3-sandbox-inventory.py): `mp_elite`, its hands and body
/// models, the first-person graphs under the Arbiter's (`dervish`) folder,
/// the `elite` HUD; written over Halo 2's `elite_mp`.
pub const ELITE: Player = Player {
    biped: "objects\\characters\\elite\\mp_elite\\mp_elite",
    fp_hands: "objects\\characters\\elite\\mp_elite\\fp\\fp",
    fp_body: "objects\\characters\\elite\\mp_elite\\fp_body\\fp_body",
    fp_graphs: ELITE_FIRST_PERSON_GRAPHS,
    hud: "ui\\chud\\elite",
    halo2_template: "objects\\characters\\elite\\elite_mp",
};

/// Where the Elite's first-person weapon graphs are.
pub const ELITE_FIRST_PERSON_GRAPHS: &str = "objects\\characters\\dervish\\fp\\weapons\\";

/// The Spartan converted: its tags and what its `bipd` takes.
#[derive(Debug, Clone)]
pub struct Spartan {
    pub object: Object,
    pub biped: BipedSource,
}

fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes(b[o..o + 4].try_into().expect("4 bytes"))
}

/// Each collision material's global material and its element of `halo2`
/// (the conversion's list, `crate::materials::index`: Halo 3's own, ported,
/// else its Halo 2 alias), by the Halo 3 `hlmt`'s material table (`table`:
/// collision material, global material), or the names that have none.
pub fn collision_globals(
    names: &[String],
    table: &[(String, String)],
    halo2: &[String],
) -> std::result::Result<Vec<(String, i16)>, String> {
    let mut out = Vec::new();
    let mut missing = Vec::new();
    for n in names {
        let global = table.iter().find(|(m, _)| m == n).map_or(n.as_str(), |(_, g)| g.as_str());
        match crate::materials::index(global, halo2) {
            Some(i) => out.push((halo2[i as usize].clone(), i)),
            None => missing.push(format!("{n:?} ({global:?})")),
        }
    }
    if missing.is_empty() { Ok(out) } else { Err(missing.join(", ")) }
}

/// The Halo 3 `hlmt`'s material table: (collision material, global
/// material) names.
pub fn hlmt_materials<R: Read + Seek>(set: &mut MapSet<R>, hlmt: H3Id) -> Result<Vec<(String, String)>> {
    let bytes = set.main.read_tag(hlmt)?;
    if bytes.len() < H3_HLMT_MATERIALS + 8 {
        return Err(invalid("the hlmt ends before its materials"));
    }
    let n = be32(&bytes, H3_HLMT_MATERIALS) as usize;
    if n == 0 {
        return Ok(Vec::new());
    }
    let addr = be32(&bytes, H3_HLMT_MATERIALS + 4);
    let e = set.main.read_tag_addr(addr, n * H3_HLMT_MATERIAL)?;
    let m = &set.main;
    let name = |id: u32| m.string_id(id).unwrap_or("").to_owned();
    Ok((0..n)
        .map(|k| (name(be32(&e, k * H3_HLMT_MATERIAL)), name(be32(&e, k * H3_HLMT_MATERIAL + 0xc))))
        .collect())
}

/// A biped's Halo 2 physics model from its converted collision: one rigid
/// body per model node whose collision BSPs (each region's first
/// permutation) have solid cells, the cells in that node's space, joined
/// as a ragdoll (`h1objects::convert::biped_ragdoll`) with retail's biped
/// body words (`h1objects::rebuild::BIPED_BODY`), as the Halo 1 import
/// builds a biped's. Over `h1objects::physics::MAX_PIECES` cells in all,
/// each body keeps one enclosing piece. The second value says what it
/// built.
pub fn biped_physics(c: &Collision, h1: &h1m::Model) -> Result<(Block, String)> {
    use h1objects::physics::{self as cells, MAX_PIECES};
    let mut by_node: BTreeMap<usize, Vec<cells::Hull>> = BTreeMap::new();
    for g in &c.regions {
        let Some((_, bsps)) = g.permutations.first() else { continue };
        for (node, bsp) in bsps {
            let found = cells::solid_cells(bsp);
            if found.is_empty() {
                continue;
            }
            let by_name = c.nodes.get(*node as usize).and_then(|n| h1.nodes.iter().position(|m| m.name == n.0));
            let by_index = (*node >= 0 && (*node as usize) < h1.nodes.len()).then_some(*node as usize);
            let at = by_name.or(by_index).ok_or_else(|| invalid(format!("collision node {node} has no model node")))?;
            by_node.entry(at).or_default().extend(found);
        }
    }
    if by_node.len() < 3 {
        return Err(invalid(format!("{} collision nodes with solid cells: too few for a ragdoll", by_node.len())));
    }
    let total: usize = by_node.values().map(Vec::len).sum();
    let bodies: Vec<h1objects::rebuild::Body> = by_node
        .into_iter()
        .map(|(node, found)| {
            let pieces = if total > MAX_PIECES { cells::enclosing(&found).map_or(found, |h| vec![h]) } else { found };
            let mass = pieces.iter().map(|h| h.volume).sum::<f32>() * h1objects::convert::DENSITY;
            h1objects::rebuild::Body { node: node as i16, pieces, mass }
        })
        .collect();
    let nodes: Vec<h1objects::rebuild::PhysNode> = h1
        .nodes
        .iter()
        .map(|n| h1objects::rebuild::PhysNode {
            name: n.name.clone(),
            parent: n.parent,
            next_sibling: n.next_sibling,
            first_child: n.first_child,
        })
        .collect();
    let joints = h1objects::convert::biped_ragdoll(&h1.nodes, &bodies);
    let pieces: usize = bodies.iter().map(|b| b.pieces.len()).sum();
    let how = format!(
        "built from the collision: {} rigid bodies, {pieces} convex pieces{}, ragdoll of {} constraints",
        bodies.len(),
        if total > MAX_PIECES { " (one enclosing piece a body)" } else { "" },
        joints.len()
    );
    let root = h1objects::rebuild::physics_model(&bodies, &nodes, h1objects::rebuild::BIPED_BODY, &joints)
        .map_err(|e| invalid(format!("phmo: {e}")))?;
    Ok((root, how))
}

/// The Spartan: its models (third person, first-person hands and body),
/// its `hlmt`, `coll` and `phmo`, its graph and every first-person weapon
/// graph of the map, and what its `bipd` takes ([`spartan_biped`] writes
/// it over Halo 2's player biped). `halo2` are Halo 2's global material
/// names. The object's key is the `bipd`'s. A first-person graph that does
/// not convert is a loss under its key; the rest is an error.
pub fn convert_spartan<R: Read + Seek>(set: &mut MapSet<R>, prefix: &str, halo2: &[String]) -> Result<Spartan> {
    convert_player(set, prefix, halo2, &SPARTAN)
}

/// [`convert_spartan`] for any multiplayer player character `p` (the
/// Spartan, the Elite): the same chain from its own tags.
pub fn convert_player<R: Read + Seek>(set: &mut MapSet<R>, prefix: &str, halo2: &[String], p: &Player) -> Result<Spartan> {
    let mut losses = Vec::new();
    let mut materials = BTreeSet::new();
    let mut tags = Vec::new();

    let bipd = find(set, "bipd", p.biped)?;
    let bipd_key = h3_key(&set.main, bipd, prefix)?;
    let what = bipd_key.to_string();
    let h = Header::read(&set.main.read_tag(bipd)?, &what)?;
    let hlmt = h.model.ok_or_else(|| invalid(format!("{what}: no model (hlmt)")))?;
    let hlmt_key = h3_key(&set.main, hlmt, prefix)?;
    let refs3 = ModelRefs::read(&set.main.read_tag(hlmt)?, &hlmt_key.to_string())?;
    let render = refs3.render.ok_or_else(|| invalid(format!("{hlmt_key}: no render model")))?;
    let coll = refs3.collision.ok_or_else(|| invalid(format!("{hlmt_key}: no collision model")))?;
    let graph = refs3.animation.ok_or_else(|| invalid(format!("{hlmt_key}: no animation graph")))?;
    if let Some(p) = refs3.physics {
        let k = h3_key(&set.main, p, prefix)?;
        losses.push((k, "Halo 3's physics model is not read: the biped's is built from its collision".to_owned()));
    }

    let (mode_key, m) = render_model(set, render, prefix, &mut losses)?;
    let (h1, extra) = model::to_halo1_skinned(&m, false)?;
    materials.extend(m.materials.iter().map(|x| x.key.clone()));
    let source = BipedSource {
        key: bipd_key.clone(),
        hlmt: hlmt_key.clone(),
        mode: mode_key.clone(),
        bounding_radius: h.bounding_radius,
        bounding_offset: h.bounding_offset,
        nodes: m.nodes.iter().map(|n| n.name.clone()).collect(),
        markers: m.markers.iter().map(|g| g.name.clone()).collect(),
        hud: match find(set, "chdt", p.hud) {
            Ok(id) => Some(crate::arsenal::hud_key(&set.main, id, prefix)?),
            Err(e) => {
                losses.push((bipd_key.clone(), format!("HUD: Halo 2's player's kept: {e}")));
                None
            }
        },
    };
    tags.push(mode_out(&m, mode_key.clone(), &h1, &extra, false)?);

    let coll_key = h3_key(&set.main, coll, prefix)?;
    let col = read_collision(&mut set.main, coll)?;
    let table = hlmt_materials(set, hlmt)?;
    let globals = collision_globals(&col.materials, &table, halo2)
        .map_err(|names| invalid(format!("{coll_key}: collision materials with no global material: {names}")))?;
    if col.dropped.slip + col.dropped.plane_negated > 0 {
        losses.push((
            coll_key.clone(),
            format!(
                "surface flags Halo 2 has no field for: slip on {}, plane negated on {}",
                col.dropped.slip, col.dropped.plane_negated
            ),
        ));
    }
    let (phmo_root, how) = biped_physics(&col, &h1).map_err(|e| invalid(format!("{what}: {e}")))?;
    losses.push((coll_key.clone(), format!("{what}: physics model {how}")));
    let phmo_key = TagKey::new(FourCC(*b"phmo"), coll_key.path.clone());

    let (graph_tag, lost) = graph_out(set, graph, prefix)?;
    let graph_key = graph_tag.key.clone();
    losses.extend(lost.into_iter().map(|l| (graph_key.clone(), l)));

    let mut hlmt_refs = Refs::new();
    let mode_id = hlmt_refs.id(&mode_key);
    let coll_id = hlmt_refs.id(&coll_key);
    let phmo_id = hlmt_refs.id(&phmo_key);
    let graph_id = hlmt_refs.id(&graph_key);
    let hlmt_root =
        hlmt_root_animated(&h1, mode_id, Some((coll_id, &col, globals.as_slice())), Some(phmo_id), Some(graph_id))?;
    tags.push(Out { key: hlmt_key, root: hlmt_root, raw: Vec::new(), refs: hlmt_refs });
    tags.push(Out { key: coll_key, root: coll_root(&col, false), raw: Vec::new(), refs: Refs::new() });
    tags.push(Out { key: phmo_key, root: phmo_root, raw: Vec::new(), refs: Refs::new() });
    tags.push(graph_tag);

    for path in [p.fp_hands, p.fp_body] {
        let id = find(set, "mode", path)?;
        tags.push(model_tag(set, id, prefix, &mut losses, &mut materials)?);
    }
    let jmad = FourCc::new("jmad").expect("fourcc");
    let first_person: Vec<H3Id> = set
        .main
        .tags_of_group(jmad)
        .into_iter()
        .filter(|&id| set.main.tag_name(id).is_some_and(|n| n.starts_with(p.fp_graphs)))
        .collect();
    for id in first_person {
        let k = h3_key(&set.main, id, prefix)?;
        match graph_out(set, id, prefix) {
            Ok((out, lost)) => {
                losses.extend(lost.into_iter().map(|l| (k.clone(), l)));
                tags.push(out);
            }
            Err(e) => losses.push((k, format!("not converted: {e}"))),
        }
    }
    let object = Object { key: source.key.clone(), tags, materials, losses };
    Ok(Spartan { object, biped: source })
}

/// The node-index fields of a Halo 2 `bipd` and the Spartan node each
/// names (`h1objects::rebuild::BIPED_NODES`' fields; V: the Spartan
/// model's `pelvis` and `head`).
pub const BIPED_NODES: [(&str, &str); 3] =
    [("physics_control_node_index", "pelvis"), ("pelvis_node_index", "pelvis"), ("head_node_index", "head")];

/// The marker-name fields of a Halo 2 unit (`h1objects::rebuild::UNIT_MARKERS`).
pub const UNIT_MARKERS: [&str; 3] = ["unit.camera_marker_name", "unit.right_hand_node", "unit.left_hand_node"];

/// The Spartan's `bipd`: Halo 2's player biped `template`
/// ([`HALO2_PLAYER`], read from the store) with the Spartan's model chain
/// (`hlmt`, its `mode` the one predicted resource), bounding sphere and
/// node indices. Every other field is Halo 2's player's (movement, shapes,
/// damage, HUD, weapons): Halo 3's `bipd` and `unit` have no checked
/// layout here. Each node or marker the Spartan's model lacks is a
/// returned loss.
pub fn spartan_biped(template: &LooseTag, src: &BipedSource) -> Result<(LooseTag, Vec<String>)> {
    let d = Defs::builtin().group(FourCC(*b"bipd")).expect("a Halo 2 definition");
    let mut r = defs::decode(d, template).map_err(|e| invalid(format!("{}: {e}", template.key)))?;
    let put = |r: &mut Record, path: &str, v: Val| r.set(path, v).map_err(|e| invalid(format!("bipd {path}: {e}")));
    put(&mut r, "unit.obje.model", Val::Ref { group: FourCC(*b"hlmt").as_u32(), target: Target::Key(src.hlmt.clone()) })?;
    put(&mut r, "unit.obje.bounding_radius", Val::Float(src.bounding_radius))?;
    put(&mut r, "unit.obje.bounding_offset", Val::floats(&src.bounding_offset))?;
    let pd = d.child("unit.obje.predicted_resources").expect("bipd predicted resources");
    let mut p = defs::default_record(pd);
    put(&mut p, "type", Val::Enum(2))?;
    put(&mut p, "resource_index", Val::Int(-1))?;
    put(&mut p, "tag", Val::Datum(Target::Key(src.mode.clone())))?;
    put(&mut r, "unit.obje.predicted_resources", Val::Block(vec![p]))?;
    // Halo 3's HUD in the one interface the HUD reads (`unit +0x1a0`,
    // docs/extensions/h1-runtime/hud.md, "The switch"), as a weapon names
    // its own (`arsenal`): the biped is the `halo3` sandbox's alone, so no
    // swap is needed.
    if let Some(hud) = &src.hud {
        let hd = d.child("unit.hud_interfaces").expect("bipd HUD interfaces");
        let mut h = defs::default_record(hd);
        put(&mut h, "hud_interface", Val::Ref { group: FourCC(*b"nhdt").as_u32(), target: Target::Key(hud.clone()) })?;
        put(&mut r, "unit.hud_interfaces", Val::Block(vec![h]))?;
    }
    let mut losses = Vec::new();
    for (path, name) in BIPED_NODES {
        let at = src.nodes.iter().position(|n| n.eq_ignore_ascii_case(name));
        if at.is_none() {
            losses.push(format!("{path}: the model has no node {name}"));
        }
        put(&mut r, path, Val::Int(at.map_or(-1, |i| i as i64)))?;
    }
    for path in UNIT_MARKERS {
        if let Some(Val::String(defs::Str::Text(m))) = r.at(path)
            && !src.markers.iter().any(|x| x == m)
        {
            losses.push(format!("{path}: the model has no marker {m}"));
        }
    }
    let region = match &template.body {
        tags::repo::Body::Tree(t) => t.region,
        _ => return Err(invalid(format!("{}: an alias, not a tree", template.key))),
    };
    let tag = defs::encode_as(d, src.key.clone(), &r, region, TagFormat::Halo3).map_err(|e| invalid(format!("{}: {e}", src.key)))?;
    Ok((tag, losses))
}
