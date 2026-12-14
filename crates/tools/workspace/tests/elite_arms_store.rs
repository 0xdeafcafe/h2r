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
fn node_names(repo: &mut dyn TagSource, key: &TagKey) -> Result<BTreeSet<String>, String> {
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

#[test]
#[ignore = "reads the CE, Halo 2 and Halo 3 loose tags ($H2_TAGS) including A10"]
fn ported_first_person_graphs_bind_both_ce_hands_without_changing_the_originals() {
    use tags::repo::Value;
    use workspace::sandbox::{Row, resolve_in};
    use workspace::sandbox_globals::{child, ref_at};
    use workspace::sandbox_source::SandboxSource;

    let root = PathBuf::from(std::env::var_os("H2_TAGS").expect("set H2_TAGS"));
    let h2 = include_str!("../../../../content/core/sandboxes/halo2.sandbox.yaml");
    let h3 = include_str!("../../../../content/halo3/sandboxes/halo3.sandbox.yaml");
    let set = [("halo1", H1), ("halo2", h2), ("halo3", h3)]
        .map(|(id, text)| Sandbox::parse(id, text).unwrap());
    let resolved = resolve_in(set.into(), &root).unwrap();
    let target = resolved.for_cache(map::CacheType::Campaign);
    let ce = target.get("halo1").unwrap();
    let mut repo = TagRepo::open(&root).unwrap();
    let cyborg = node_names(&mut repo, ce.player_arms.as_ref().unwrap()).unwrap();
    let elite = node_names(&mut repo, &ce.player_elite.as_ref().unwrap().arms).unwrap();
    assert_eq!(cyborg, elite);
    let mut view = SandboxSource::new(
        repo,
        target.clone(),
        "halo1",
        TagKey::new(FourCC(*b"scnr"), r"halo1\levels\a10\a10"),
        TagKey::new(FourCC(*b"matg"), r"globals\globals"),
    ).unwrap();
    for role in ["weapon.brute.shot", "weapon.spiker", "weapon.gravity.hammer"] {
        let Some(Row::Tag(pick)) = ce.roles.get(role) else { panic!("missing port {role}") };
        let original = view.inner_mut().read(&pick.key).unwrap().unwrap();
        let built = view.read(&pick.key).unwrap().unwrap();
        // A model swap can look correct while losing an effect on a particular
        // animation or hand. Compare each event slot, including repeated links.
        let events = |tag: &tags::repo::LooseTag| {
            let mut slots = Vec::new();
            for (node, row) in tag.tree().unwrap().nodes.iter().enumerate() {
                for (offset, value) in &row.fields {
                    if let Value::Ref(key) = value
                        && matches!(&key.group.0, b"effe" | b"jpt!" | b"snd!" | b"lsnd" | b"proj" | b"ligh" | b"lens")
                    {
                        slots.push((node, *offset, key.clone()));
                    }
                }
            }
            slots
        };
        let source_slots = events(&original);
        assert!(!source_slots.is_empty(), "{role} source has no effect or projectile links");
        assert_eq!(events(&built), source_slots, "{role} changed event slots");
        for (_, _, link) in &source_slots {
            assert!(view.read(link).unwrap().is_some(), "{role} lacks {link}");
        }
        println!("{role}: {} effect, audio and projectile slots retained", source_slots.len());
        if role == "weapon.gravity.hammer" {
            let src = original.tree().unwrap();
            let target = built.tree().unwrap();
            assert_eq!(target.format, src.format);
            // The CE HUD supplies a panel but retains all three smash slots and lunge.
            assert!(ref_at(&target.nodes[0], 0x2b0).unwrap().path.starts_with(r"halo1\"));
            for offset in [0x1bc, 0x1cc, 0x1dc, 0x1ec] {
                let effect = ref_at(&src.nodes[0], offset).unwrap();
                assert_eq!(ref_at(&target.nodes[0], offset), Some(effect));
            }
        }
        let fp = |tag: &tags::repo::LooseTag| {
            let t = tag.tree().unwrap();
            t.nodes[child(t, 0, 0x2a8).unwrap()].clone()
        };
        let before = fp(&original);
        let after = fp(&built);
        assert_eq!(after.count, 2);
        for at in [0, 16] {
            let private = ref_at(&after, at + 8).unwrap();
            let src = if private.path.ends_with("_fp_hands_1") || ref_at(&before, 8).is_none() {
                16
            } else {
                0
            };
            let model = ref_at(&after, at).unwrap();
            assert_eq!(Some(model.clone()), ref_at(&before, src));
            let old = ref_at(&before, src + 8).unwrap();
            assert_ne!(private, old);
            let source = view.inner_mut().read(&old).unwrap().unwrap();
            assert_eq!(view.read(&old).unwrap().unwrap(), source);
            let copy = view.read(&private).unwrap().unwrap();
            let mut expected = source.tree().unwrap().clone();
            let i = child(&expected, 0, 0xc).unwrap();
            expected.nodes[i].fields.clone_from(&copy.tree().unwrap().nodes[i].fields);
            let resources = child(&expected, 0, 0xac).unwrap();
            for field in expected.nodes.iter_mut().flat_map(|n| &mut n.fields) {
                if let Value::Ref(k) = &mut field.1 {
                    for slot in [8, 24] {
                        if ref_at(&before, slot).as_ref() == Some(&*k) {
                            let n = if slot == 24 && ref_at(&before, 8).is_some() && ref_at(&before, 8) != ref_at(&before, slot) { 1 } else { 0 };
                            *k = TagKey::new(FourCC(*b"jmad"), format!("{}_fp_hands_{n}", pick.key.path));
                            break;
                        }
                    }
                }
            }
            assert!(expected.nodes[resources].fields.contains(&(0, Value::Ref(private.clone()))));
            assert_eq!(copy.tree().unwrap(), &expected, "clips or resources changed in {role}");
            let joints = node_names(&mut view, &private).unwrap();
            let item = node_names(&mut view, &model).unwrap();
            assert!(item.is_subset(&joints));
            assert!(cyborg.is_subset(&joints), "{private} leaves CE fingers unbound");
            for name in joints {
                assert!(cyborg.contains(&name) || item.contains(&name) || name == "camera_control", "{name} in {private}");
            }
        }
    }
    let local = TagKey::new(FourCC(*b"jmad"), r"halo1\weapons\assault rifle\fp\fp");
    assert_eq!(view.read(&local).unwrap().unwrap(), view.inner_mut().read(&local).unwrap().unwrap());
}
