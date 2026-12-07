//! The Halo 1 sandbox's first-person arms against Halo 1's first-person
//! weapon graphs, on the owner's store
//! (docs/games/h1/multiplayer/multiplayer-sandbox.md, "The Elite").
//!
//! The engine binds the arms' nodes and the weapon's first-person model's
//! nodes to the held weapon's first-person graph by name (E `0x001dd4c0`,
//! from `0x00168083` for the arms and `0x001680eb` for the weapon model); a
//! graph node neither model has animates nothing. So every node of every
//! Halo 1 first-person graph (`halo1\weapons\...\fp\fp`) must be a node of
//! the weapon's own first-person model or of the arms the sandbox puts in
//! the player representation. The cyborg's arms (`player.arms`, element 2)
//! are the control: they pass, or the check itself is wrong.
//!
//! ```sh
//! H2_TAGS=<data>/tags cargo xtask test -p workspace --test elite_arms_store -- --ignored --nocapture
//! ```

// The tag definitions for these tests (`tags::defs::install`).
tag_defs_data::install_for_tests!();

use std::collections::BTreeSet;
use std::path::PathBuf;

use map::FourCC;
use tags::defs::{Defs, Str, Val, decode};
use tags::repo::{TagKey, TagRepo, TagSource};
use workspace::sandbox::Sandbox;

const H1: &str = include_str!("../../../../content/halo1/sandboxes/halo1.sandbox.yaml");

/// The names of the `nodes` block (`mode +0x48`, `jmad +0xc`) of a stored tag.
fn node_names(repo: &mut TagRepo, key: &TagKey) -> Result<BTreeSet<String>, String> {
    let tag = repo
        .read(key)
        .map_err(|e| format!("{key}: {e}"))?
        .ok_or_else(|| format!("{key} is not in the store"))?;
    let def = Defs::builtin()
        .group(key.group)
        .ok_or_else(|| format!("{key}: no definition"))?;
    let rec = decode(def, &tag).map_err(|e| format!("{key}: {e}"))?;
    let Some(Val::Block(nodes)) = rec.get("nodes") else {
        return Err(format!("{key}: no nodes block"));
    };
    nodes
        .iter()
        .map(|n| match n.get("name") {
            Some(Val::String(Str::Text(s))) => Ok(s.clone()),
            other => Err(format!("{key}: a node with no name ({other:?})")),
        })
        .collect()
}

/// Per Halo 1 first-person graph, the nodes neither its weapon's
/// first-person model nor `arms` has.
fn unbound(repo: &mut TagRepo, graphs: &[TagKey], arms: &TagKey) -> Vec<(String, Vec<String>)> {
    let arms_nodes = node_names(repo, arms).unwrap_or_else(|e| panic!("the arms: {e}"));
    let mut out = Vec::new();
    for graph in graphs {
        let model = TagKey::new(FourCC(*b"mode"), graph.path.clone());
        let weapon = node_names(repo, &model).unwrap_or_else(|e| panic!("{e}"));
        let graph_nodes = node_names(repo, graph).unwrap_or_else(|e| panic!("{e}"));
        let missing: Vec<String> = graph_nodes
            .into_iter()
            .filter(|n| !weapon.contains(n) && !arms_nodes.contains(n))
            .collect();
        if !missing.is_empty() {
            out.push((graph.path.clone(), missing));
        }
    }
    out
}

/// Every node of every Halo 1 first-person weapon graph binds on the
/// Elite's arms (`player.elite.arms`, element 3) as on the cyborg's.
///
/// Expected to fail until the Elite arms model lands in the store at the
/// path the sandbox names (`halo1\characters\elite\fp\fp`): it then fails
/// naming that key.
#[test]
#[ignore = "reads the owner's store ($H2_TAGS); fails until the Elite arms land at player.elite.arms"]
fn every_halo1_first_person_graph_binds_on_the_elite_arms() {
    let root = std::env::var_os("H2_TAGS")
        .map(PathBuf::from)
        .unwrap_or_else(|| content::store::tags_root(&content::store::default_data_root()));
    let mut repo = TagRepo::open(&root).unwrap_or_else(|e| panic!("{}: {e}", root.display()));
    let sandbox = Sandbox::parse("halo1.sandbox.yaml", H1).unwrap();
    let cyborg = sandbox.player_arms.clone().expect("the halo1 sandbox names the cyborg's arms");
    let elite = sandbox
        .player_elite
        .clone()
        .expect("the halo1 sandbox names an Elite")
        .arms;
    let jmad = FourCC(*b"jmad");
    let graphs: Vec<TagKey> = repo
        .scan()
        .unwrap()
        .into_iter()
        .filter(|k| k.group == jmad && k.path.starts_with(r"halo1\weapons\") && k.path.ends_with(r"\fp\fp"))
        .collect();
    assert!(graphs.len() >= 8, "Halo 1's first-person graphs in the store: {graphs:?}");
    let control = unbound(&mut repo, &graphs, &cyborg);
    assert!(control.is_empty(), "the cyborg's arms leave graph nodes unbound: {control:?}");
    println!("{} first-person graphs bind on {cyborg}", graphs.len());
    let missing = unbound(&mut repo, &graphs, &elite);
    for (graph, nodes) in &missing {
        println!("{graph}: {} nodes unbound on {elite}: {nodes:?}", nodes.len());
    }
    assert!(missing.is_empty(), "{} graphs leave nodes unbound on {elite}", missing.len());
}
