//! The Halo 3 Spartan as Halo 2 tags: its third-person render model, its
//! first-person hands and body, its animation graph and the first-person
//! weapon graphs (docs/tools/h3/animation.md, "The Spartan").
//!
//! The first-person keys a weapon names are [`first_person_hands`],
//! [`first_person_body`] and [`first_person_graph`].

use std::collections::BTreeSet;
use std::io::{Read, Seek};

use h1store::Refs;
use h3map::resource::MapSet;
use h3map::{FourCc, TagId as H3Id};
use map::FourCC;
use tags::repo::TagKey;

use crate::objects::{Object, Out, h3_key, mode_out, render_model};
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

/// The Spartan's models and graphs: the third-person model, the
/// first-person hands and body, the third-person graph and every
/// first-person weapon graph of the map. The object's key is the
/// third-person graph's. A first-person graph that does not convert is a
/// loss under its key; the rest is an error.
pub fn convert_spartan<R: Read + Seek>(set: &mut MapSet<R>, prefix: &str) -> Result<Object> {
    let mut losses = Vec::new();
    let mut materials = BTreeSet::new();
    let mut tags = Vec::new();
    for path in [SPARTAN_MODEL, SPARTAN_FP_HANDS, SPARTAN_FP_BODY] {
        let id = find(set, "mode", path)?;
        tags.push(model_tag(set, id, prefix, &mut losses, &mut materials)?);
    }
    let id = find(set, "jmad", SPARTAN_GRAPH)?;
    let (graph, lost) = graph_out(set, id, prefix)?;
    let graph_key = graph.key.clone();
    losses.extend(lost.into_iter().map(|l| (graph_key.clone(), l)));
    tags.push(graph);
    let jmad = FourCc::new("jmad").expect("fourcc");
    let first_person: Vec<H3Id> = set
        .main
        .tags_of_group(jmad)
        .into_iter()
        .filter(|&id| set.main.tag_name(id).is_some_and(|n| n.starts_with(FIRST_PERSON_GRAPHS)))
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
    Ok(Object { key: graph_key, tags, materials, losses })
}
