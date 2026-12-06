//! The Spartan's biped over an invented Halo 2 template, the collision's
//! global materials by the `hlmt` table, and the disc tier on Guardian
//! (docs/tools/h3/animation.md, "The Spartan").

use map::FourCC;
use tags::defs::{self, Defs, Str, Target, Val};
use tags::repo::{Region, TagKey};

use super::characters::*;
use crate::tests::{disc_halo2_globals, iso_path};

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn collision_materials_take_the_hlmt_s_global_material() {
    let halo2 = names(&["default_material", "hard_metal_thin_hum_masterchief"]);
    let table = vec![
        ("head".to_owned(), "hard_metal_thin_hum_masterchief".to_owned()),
        ("body".to_owned(), "hard_metal_thin_hum_masterchief".to_owned()),
    ];
    let got = collision_globals(&names(&["head", "body", ""]), &table, &halo2).unwrap();
    assert_eq!(got, vec![
        ("hard_metal_thin_hum_masterchief".to_owned(), 1),
        ("hard_metal_thin_hum_masterchief".to_owned(), 1),
        ("default_material".to_owned(), 0),
    ]);
    let e = collision_globals(&names(&["visor"]), &[("visor".into(), "glass_unknown".into())], &halo2).unwrap_err();
    assert!(e.contains("visor") && e.contains("glass_unknown"), "{e}");
}

fn source() -> BipedSource {
    let k = |g: &[u8; 4], p: &str| TagKey::new(FourCC(*g), p);
    BipedSource {
        key: k(b"bipd", "halo3\\objects\\characters\\masterchief\\mp_masterchief\\mp_masterchief"),
        hlmt: k(b"hlmt", "halo3\\objects\\characters\\masterchief\\mp_masterchief\\mp_masterchief"),
        mode: k(b"mode", "halo3\\objects\\characters\\masterchief\\mp_masterchief\\mp_masterchief"),
        bounding_radius: 0.75,
        bounding_offset: [0.0, 0.0, 0.4],
        nodes: names(&["pelvis", "spine", "head"]),
        markers: names(&["head", "right_hand", "left_hand"]),
        hud: Some(k(b"nhdt", "halo3\\ui\\chud\\spartan_h3_hud")),
    }
}

/// The biped takes the Spartan's model chain, bounds and node indices over
/// the template, keeps the template's other fields, and names a marker the
/// model lacks.
#[test]
fn spartan_biped_takes_its_model_over_the_template() {
    let d = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
    let mut r = defs::default_record(d);
    r.set("unit.camera_marker_name", Val::text("head")).unwrap();
    r.set("unit.right_hand_node", Val::text("right_hand")).unwrap();
    r.set("unit.left_hand_node", Val::text("left_hand_halo2")).unwrap();
    r.set("unit.camera_field_of_view", Val::Float(1.2)).unwrap();
    let template = defs::encode(d, TagKey::new(FourCC(*b"bipd"), HALO2_PLAYER), &r, Region::Metadata).unwrap();
    let src = source();
    let (tag, losses) = spartan_biped(&template, &src).unwrap();
    assert_eq!(tag.key, src.key);
    let out = defs::decode(d, &tag).unwrap();
    match out.at("unit.obje.model") {
        Some(Val::Ref { target: Target::Key(k), .. }) => assert_eq!(*k, src.hlmt),
        v => panic!("model {v:?}"),
    }
    match out.at("unit.obje.predicted_resources") {
        Some(Val::Block(b)) => assert_eq!(b.len(), 1),
        v => panic!("predicted {v:?}"),
    }
    assert!(matches!(out.at("pelvis_node_index"), Some(Val::Int(0))));
    assert!(matches!(out.at("head_node_index"), Some(Val::Int(2))));
    assert!(matches!(out.at("unit.camera_field_of_view"), Some(Val::Float(f)) if *f == 1.2));
    assert!(matches!(out.at("unit.camera_marker_name"), Some(Val::String(Str::Text(m))) if m == "head"));
    assert_eq!(losses, vec!["unit.left_hand_node: the model has no marker left_hand_halo2".to_owned()]);
}

/// Guardian's Spartan: the `hlmt`, `coll` and `phmo` beside its models and
/// graphs, the physics model a ragdoll over several bodies, the collision's
/// materials Halo 2's, and the biped's node and marker names on its model.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO) and the Halo 2 disc ($H2_DISC)"]
fn disc_spartan_converts_with_its_collision_and_physics() {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let halo2 = disc_halo2_globals();
    let mut set =
        h3map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap();
    let s = convert_spartan(&mut set, "halo3\\", &halo2).unwrap();
    let groups: Vec<[u8; 4]> = s.object.tags.iter().map(|t| t.key.group.0).collect();
    for g in [b"mode", b"hlmt", b"coll", b"phmo", b"jmad"] {
        assert!(groups.contains(g), "{}: {groups:?}", FourCC(*g));
    }
    assert_eq!(s.object.tags.iter().filter(|t| &t.key.group.0 == b"mode").count(), 3);
    assert!(s.object.tags.iter().filter(|t| &t.key.group.0 == b"jmad").count() >= 20);
    let physics = s.object.losses.iter().find(|(_, w)| w.contains("physics model built")).unwrap();
    assert!(!physics.1.contains("ragdoll of 0 constraints"), "{}", physics.1);
    for (_, name) in BIPED_NODES {
        assert!(s.biped.nodes.iter().any(|n| n == name), "{name}");
    }
    for m in ["head", "right_hand", "left_hand"] {
        assert!(s.biped.markers.iter().any(|x| x == m), "{m}: {:?}", s.biped.markers);
    }
    assert_eq!(s.biped.hud.as_ref().map(|k| k.path.as_str()), Some("halo3\\ui\\chud\\spartan_h3_hud"), "the player HUD");
    eprintln!("{:#?}", s.object.losses);
}

/// The multiplayer Elite converts on Guardian by the same chain as the
/// Spartan, from its own tags: its biped, hands and body models, collision,
/// physics and graphs; its weapons' first-person graphs are the Arbiter's
/// (`dervish`) folder, and it names the `elite` HUD.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO) and the Halo 2 disc ($H2_DISC)"]
fn disc_elite_converts_from_its_own_tags() {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let halo2 = disc_halo2_globals();
    let mut set =
        h3map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), "guardian").unwrap();
    let s = convert_player(&mut set, "halo3\\", &halo2, &ELITE).unwrap();
    let groups: Vec<[u8; 4]> = s.object.tags.iter().map(|t| t.key.group.0).collect();
    for g in [b"mode", b"hlmt", b"coll", b"phmo", b"jmad"] {
        assert!(groups.contains(g), "{}: {groups:?}", FourCC(*g));
    }
    let modes: Vec<&str> = s.object.tags.iter().filter(|t| &t.key.group.0 == b"mode").map(|t| t.key.path.as_str()).collect();
    for m in [ELITE.biped, ELITE.fp_hands, ELITE.fp_body] {
        assert!(modes.contains(&format!("halo3\\{m}").as_str()), "{m}: {modes:?}");
    }
    let graphs: Vec<&str> = s.object.tags.iter().filter(|t| &t.key.group.0 == b"jmad").map(|t| t.key.path.as_str()).collect();
    assert!(
        graphs.iter().any(|p| p.starts_with(&format!("halo3\\{ELITE_FIRST_PERSON_GRAPHS}"))),
        "no Arbiter first-person graph: {graphs:?}"
    );
    assert!(!graphs.iter().any(|p| p.starts_with(&format!("halo3\\{FIRST_PERSON_GRAPHS}"))), "a Spartan graph: {graphs:?}");
    assert_eq!(s.biped.hud.as_ref().map(|k| k.path.as_str()), Some("halo3\\ui\\chud\\elite_h3_hud"), "the Elite's HUD");
    eprintln!("{:#?}", s.object.losses);
}
