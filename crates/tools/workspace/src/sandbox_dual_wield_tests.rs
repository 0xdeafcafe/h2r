//! Dual wield is the weapon set's (`sandbox_source::dual_wield`,
//! docs/dev/game-capabilities.md, "Dual wielding"): Halo 1's bipeds under
//! Halo 2's weapons take the Halo 2 player's dual modes retargeted onto
//! their skeleton; Halo 2's bipeds under Halo 1's weapons stay single. On
//! invented tags, and (ignored) on the machine's real store.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use anim_edit::{AnimDoc, ClipKind, Node};
use game_registry::Answer;
use map::FourCC;
use tags::anim_keys::{Channel, Key, Keys, Kind, Tolerance};
use tags::anim_sample::AnimationClip;
use tags::defs::{RawVal, Record, Str, Target, Val, decode, default_record, encode};
use tags::repo::{LooseTag, Origin, RawRes, Region, TagKey, TagSource};
use vfs::level_map::Mix;

use crate::edit::def_of;
use crate::sandbox::{Sandbox, resolve};
use crate::sandbox_source::dual_wield::{animation, map_nodes, role};
use crate::sandbox_source::{DualModes, SandboxSource};

fn k(group: &[u8; 4], path: &str) -> TagKey {
    TagKey::new(FourCC(*group), path)
}

#[derive(Default, Clone)]
struct Mem {
    tags: Vec<LooseTag>,
    raws: HashMap<[u8; 32], Vec<u8>>,
}

impl TagSource for Mem {
    fn keys(&self) -> Vec<TagKey> {
        self.tags.iter().map(|t| t.key.clone()).collect()
    }
    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        Ok(self.tags.iter().find(|t| &t.key == key).cloned())
    }
    fn raw(&mut self, raw: &RawRes) -> tags::repo::Result<Vec<u8>> {
        self.raws
            .get(&raw.hash)
            .cloned()
            .ok_or_else(|| tags::repo::Error::Invalid("no raw".into()))
    }
    fn groups(&self) -> Vec<map::TagGroup> {
        Vec::new()
    }
}

fn set(r: &mut Record, field: &str, v: Val) {
    r.set(field, v).unwrap_or_else(|e| panic!("{field}: {e}"));
}

fn text(s: &str) -> Val {
    Val::String(Str::Text(s.into()))
}

fn row(group: &[u8; 4], path: &str) -> Record {
    default_record(
        def_of(FourCC(*group))
            .unwrap()
            .child(path)
            .unwrap_or_else(|| panic!("{path}")),
    )
}

fn reference(key: &TagKey) -> Val {
    Val::Ref {
        group: key.group.as_u32(),
        target: Target::Key(key.clone()),
    }
}

/// A skeleton: (name, parent).
type Bones<'a> = &'a [(&'a str, i16)];

/// A biped `unit` whose model names render model and graph of the same path.
fn biped(mem: &mut Mem, path: &str, bones: Bones<'_>, classes: &[&str]) -> TagKey {
    let (unit, hlmt, mode, jmad) = (
        k(b"bipd", path),
        k(b"hlmt", path),
        k(b"mode", path),
        k(b"jmad", path),
    );
    let def = def_of(FourCC(*b"bipd")).unwrap();
    let mut rec = default_record(def);
    set(&mut rec, "unit.obje.model", reference(&hlmt));
    mem.tags
        .push(encode(def, unit.clone(), &rec, Region::Metadata).unwrap());

    let def = def_of(FourCC(*b"hlmt")).unwrap();
    let mut rec = default_record(def);
    set(&mut rec, "render_model", reference(&mode));
    set(
        &mut rec,
        "animation_group",
        Val::Int(i64::from(FourCC(*b"jmad").as_u32())),
    );
    set(&mut rec, "animation", Val::Datum(Target::Key(jmad.clone())));
    mem.tags
        .push(encode(def, hlmt, &rec, Region::Metadata).unwrap());

    let def = def_of(FourCC(*b"mode")).unwrap();
    let mut rec = default_record(def);
    let nodes = bones
        .iter()
        .map(|(name, parent)| {
            let mut n = row(b"mode", "nodes");
            set(&mut n, "name", text(name));
            set(&mut n, "parent_index", Val::Int(i64::from(*parent)));
            let t = if *parent < 0 { 0.0 } else { 0.1 };
            set(
                &mut n,
                "translation",
                Val::List(vec![Val::Float(t), Val::Float(0.0), Val::Float(0.0)]),
            );
            set(
                &mut n,
                "orientation",
                Val::List(vec![
                    Val::Float(0.0),
                    Val::Float(0.0),
                    Val::Float(0.0),
                    Val::Float(1.0),
                ]),
            );
            n
        })
        .collect();
    set(&mut rec, "nodes", Val::Block(nodes));
    mem.tags
        .push(encode(def, mode, &rec, Region::Metadata).unwrap());

    let graph = graph(mem, &jmad, bones, classes);
    mem.tags.push(graph);
    unit
}

/// The donor's turn of its spine node at the clip's last frame.
const TURN: [f32; 4] = [0.0, 0.0, 0.382_683_43, 0.923_879_5];
const FRAMES: usize = 3;

/// A graph whose mode `combat` has each of `classes`, each with type
/// `any`'s `idle` naming clip 0: the spine turning by [`TURN`].
fn graph(mem: &mut Mem, key: &TagKey, bones: Bones<'_>, classes: &[&str]) -> LooseTag {
    let def = def_of(FourCC(*b"jmad")).unwrap();
    let mut rec = default_record(def);
    let nodes: Vec<Node> = bones
        .iter()
        .map(|(n, p)| Node {
            name: Some((*n).into()),
            parent: *p,
        })
        .collect();
    set(
        &mut rec,
        "nodes",
        Val::Block(
            nodes
                .iter()
                .map(|n| {
                    let mut r = row(b"jmad", "nodes");
                    set(&mut r, "name", text(n.name.as_deref().unwrap()));
                    set(&mut r, "parent", Val::Int(i64::from(n.parent)));
                    r
                })
                .collect(),
        ),
    );
    let spine = bones.iter().position(|(n, _)| role(n) == "spine").unwrap();
    let keys = Keys {
        frames: FRAMES,
        nodes: bones.len(),
        tolerance: Tolerance::DEFAULT,
        channels: vec![Channel {
            node: spine,
            kind: Kind::Rotation,
            keys: vec![
                Key {
                    frame: 0,
                    value: [0.0, 0.0, 0.0, 1.0],
                },
                Key {
                    frame: FRAMES - 1,
                    value: TURN,
                },
            ],
        }],
    };
    let doc = AnimDoc::from_reduced("idle".into(), nodes, keys).unwrap();
    let baked = anim_edit::encode(&doc, ClipKind::Base).unwrap();
    let raw = RawRes {
        origin: Origin::Local,
        len: baked.bytes.len() as u32,
        hash: tags::repo::sha256(&baked.bytes),
    };
    mem.raws.insert(raw.hash, baked.bytes.clone());
    let mut clip = row(b"jmad", "animations");
    set(&mut clip, "name", text("combat:any:idle"));
    for (f, v) in [
        ("node_count", bones.len() as i64),
        ("frame_count", FRAMES as i64),
        ("flags", 0x10),
        ("resource_index", 0),
        ("data_offset", 0),
        ("static_flag_set_size", i64::from(baked.flag_size)),
        ("animated_flag_set_size", i64::from(baked.flag_size)),
        ("static_stream_size", i64::from(baked.static_size)),
        ("animated_stream_size", i64::from(baked.animated_size)),
        ("blend_screen_index", -1),
        ("static_pose", -1),
        ("linked_animation_a", -1),
        ("linked_animation_b", -1),
    ] {
        set(&mut clip, f, Val::Int(v));
    }
    set(&mut rec, "animations", Val::Block(vec![clip]));
    let mut res = row(b"jmad", "data_resources");
    set(&mut res, "owner", Val::Datum(Target::Key(key.clone())));
    set(&mut res, "size", Val::Int(i64::from(raw.len)));
    set(&mut res, "data", Val::Raw(RawVal::Res(raw)));
    set(&mut rec, "data_resources", Val::Block(vec![res]));

    let mut action = row(b"jmad", "modes.classes.types.actions");
    set(&mut action, "name", text("idle"));
    set(&mut action, "graph_index", Val::Int(-1));
    set(&mut action, "animation_index", Val::Int(0));
    let mut ty = row(b"jmad", "modes.classes.types");
    set(&mut ty, "name", text("any"));
    set(&mut ty, "actions", Val::Block(vec![action]));
    let classes = classes
        .iter()
        .map(|c| {
            let mut class = row(b"jmad", "modes.classes");
            set(&mut class, "name", text(c));
            set(&mut class, "types", Val::Block(vec![ty.clone()]));
            class
        })
        .collect();
    let mut mode = row(b"jmad", "modes");
    set(&mut mode, "name", text("combat"));
    set(&mut mode, "classes", Val::Block(classes));
    set(&mut rec, "modes", Val::Block(vec![mode]));
    encode(def, key.clone(), &rec, Region::Metadata).unwrap()
}

const CYBORG: Bones<'static> = &[
    ("bip01 pelvis", -1),
    ("bip01 spine", 0),
    ("bip01 l hand", 1),
    ("bip01 r hand", 1),
];

const CHIEF: Bones<'static> = &[
    ("pelvis", -1),
    ("spine", 0),
    ("l_hand", 1),
    ("r_hand", 1),
    ("l_index1", 2),
];

fn sandbox(id: &str, prefix: &str) -> Sandbox {
    let text = format!(
        "sandbox: {id}\nname: {id}\nprefix: '{prefix}'\nhealth: halo2\nhud: halo2\nplayer:\n  \
         multiplayer: {{ group: bipd, path: '{prefix}unit' }}\n  campaign: {{ group: bipd, path: '{prefix}unit' }}\n"
    );
    Sandbox::parse(&format!("{id}.sandbox.yaml"), &text).unwrap()
}

fn mix(bipeds: &str, weapons: &str) -> Mix {
    Mix {
        weapons: weapons.into(),
        bipeds: bipeds.into(),
        ..Mix::uniform(bipeds)
    }
}

struct Fixture {
    mem: Mem,
    set: Vec<Sandbox>,
    h1: TagKey,
    h2: TagKey,
}

fn fixture(cyborg: Bones<'_>) -> Fixture {
    let mut mem = Mem::default();
    biped(&mut mem, r"halo1\unit", cyborg, &["pistol"]);
    biped(&mut mem, "unit", CHIEF, &["pistol", "dual"]);
    Fixture {
        mem,
        set: vec![sandbox("halo1", r"halo1\"), sandbox("halo2", "")],
        h1: k(b"jmad", r"halo1\unit"),
        h2: k(b"jmad", "unit"),
    }
}

impl Fixture {
    fn build(&self, m: &Mix) -> tags::repo::Result<SandboxSource<Mem>> {
        let held: BTreeSet<TagKey> = self.mem.tags.iter().map(|t| t.key.clone()).collect();
        let mut r = resolve(self.set.clone(), &held).unwrap();
        r.add_mix(m).unwrap();
        let (scnr, matg) = (
            k(b"scnr", r"levels\test\test"),
            k(b"matg", r"globals\globals"),
        );
        SandboxSource::new(self.mem.clone(), r, &m.id(), scnr, matg)
    }

    fn stored(&self, key: &TagKey) -> LooseTag {
        self.mem
            .tags
            .iter()
            .find(|t| &t.key == key)
            .unwrap()
            .clone()
    }
}

fn block<'a>(r: &'a Record, f: &str) -> &'a [Record] {
    match r.get(f) {
        Some(Val::Block(b)) => b,
        _ => &[],
    }
}

fn named<'a>(rows: &'a [Record], name: &str) -> Option<&'a Record> {
    rows.iter().find(|r| r.get("name") == Some(&text(name)))
}

/// Halo 1's player under Halo 2's weapons: the graph gains mode `combat`'s
/// `dual` class, its clip baked onto the cyborg's four nodes, turning the
/// cyborg's spine as it turns the Chief's; its own `pistol` class is
/// untouched. The record names Halo 2's answer and the retarget.
#[test]
fn halo1_bipeds_under_halo2_weapons_take_the_halo2_players_dual_modes() {
    let fx = fixture(CYBORG);
    let mut src = fx.build(&mix("halo1", "halo2")).unwrap();
    let record = src.applied().dual_wield.clone().unwrap();
    assert_eq!(
        (
            record.weapons.as_str(),
            record.game,
            record.answer,
            record.on
        ),
        ("halo2", "halo2", Some(Answer::Own), true)
    );
    assert_eq!(record.bipeds.len(), 1);
    assert_eq!(record.bipeds[0].unit, k(b"bipd", r"halo1\unit"));
    let DualModes::Retargeted {
        from,
        unmapped,
        unmoved,
        ..
    } = &record.bipeds[0].modes
    else {
        panic!("{:?}", record.bipeds[0].modes)
    };
    assert_eq!(
        (from, unmapped.as_slice(), unmoved.is_empty()),
        (&fx.h2, &["l_index1".to_owned()][..], true)
    );

    let tag = src.read(&fx.h1).unwrap().unwrap();
    let rec = decode(def_of(fx.h1.group).unwrap(), &tag).unwrap();
    let combat = named(block(&rec, "modes"), "combat").unwrap();
    let names: Vec<_> = block(combat, "classes")
        .iter()
        .map(|c| c.get("name").cloned())
        .collect();
    assert_eq!(names, [Some(text("pistol")), Some(text("dual"))]);
    let dual = named(block(combat, "classes"), "dual").unwrap();
    let idle = &block(&block(dual, "types")[0], "actions")[0];
    let Some(Val::Int(index)) = idle.get("animation_index") else {
        panic!()
    };
    assert_eq!(*index, 1, "a new clip after the graph's own");
    let clip = &block(&rec, "animations")[*index as usize];
    let anim = animation(clip).unwrap();
    assert_eq!(anim.node_count, 4);
    let res = &block(&rec, "data_resources")[anim.resource_index as usize];
    let Some(Val::Raw(RawVal::Res(raw))) = res.get("data") else {
        panic!()
    };
    let bytes = src.raw(raw).unwrap();
    let sampled = AnimationClip::from_shared(&anim, Arc::from(bytes), 0).unwrap();
    let pose = sampled.sample_frame(FRAMES - 1).unwrap();
    let spine = pose.nodes[1].rotation;
    let dot: f32 = spine.iter().zip(TURN).map(|(a, b)| a * b).sum();
    assert!(
        dot.abs() > 0.9999,
        "the cyborg's spine turns as the Chief's: {spine:?}"
    );
    // Its own class's clip is as stored.
    let pistol = named(block(combat, "classes"), "pistol").unwrap();
    assert_eq!(
        block(&block(pistol, "types")[0], "actions")[0].get("animation_index"),
        Some(&Val::Int(0))
    );

    let record = src.applied().dual_wield.clone().unwrap();
    let DualModes::Retargeted { done, .. } = &record.bipeds[0].modes else {
        panic!()
    };
    assert_eq!((done.classes, done.clips, done.aliased), (1, 1, 0));
}

/// Halo 2's player under Halo 1's weapons stays single: Halo 1 answers
/// `weapon.dual_wield` off, so no biped is asked to hold two and its graph
/// is as stored. Under Halo 2's own weapons it dual wields by its own modes.
#[test]
fn halo2_bipeds_under_halo1_weapons_stay_single() {
    let fx = fixture(CYBORG);
    let mut src = fx.build(&mix("halo2", "halo1")).unwrap();
    let record = src.applied().dual_wield.clone().unwrap();
    assert_eq!(
        (record.game, record.answer, record.on),
        ("halo1", Some(Answer::Off), false)
    );
    assert!(record.bipeds.is_empty());
    assert_eq!(src.read(&fx.h2).unwrap().unwrap(), fx.stored(&fx.h2));
    // Halo 1's own player under Halo 1's weapons: single, as stored.
    let mut src = fx.build(&mix("halo1", "halo1")).unwrap();
    assert!(!src.applied().dual_wield.as_ref().unwrap().on);
    assert_eq!(src.read(&fx.h1).unwrap().unwrap(), fx.stored(&fx.h1));
    // Halo 2's player under Halo 2's weapons: its own dual modes.
    let src = fx.build(&mix("halo2", "halo2")).unwrap();
    let record = src.applied().dual_wield.clone().unwrap();
    assert!(record.on);
    assert_eq!(record.bipeds[0].modes, DualModes::Own);
}

/// A biped body node no donor node takes fails the build, naming it: it is
/// never left single in silence.
#[test]
fn a_skeleton_that_does_not_map_fails_the_dual_wield_build() {
    let fx = fixture(&[
        ("bip01 pelvis", -1),
        ("bip01 spine", 0),
        ("bip01 l forearm", 1),
        ("bip01 l hand", 2),
        ("bip01 r hand", 1),
    ]);
    let Err(e) = fx.build(&mix("halo1", "halo2")) else {
        panic!("built")
    };
    let e = e.to_string();
    assert!(
        e.contains("do not map") && e.contains("no donor node for bip01 l forearm"),
        "{e}"
    );
}

/// Halo 1's 3ds Max Biped names read as Halo 2's, and the cyborg's
/// nineteen nodes all find the Chief's with the same parents; the Chief's
/// toes and fingers map to none.
#[test]
fn the_cyborgs_skeleton_maps_onto_the_chiefs_by_role() {
    assert_eq!(role("bip01 l upperarm"), "l_upperarm");
    assert_eq!(role("Bip01 Spine1"), "spine1");
    assert_eq!(role("bip01 r horselink"), "r_horselink");
    assert_eq!(
        role("frame mandible lower left"),
        "frame_mandible_lower_left"
    );
    let skeleton = |rows: &[(&str, &str)]| -> Vec<Node> {
        rows.iter()
            .map(|(n, p)| Node {
                name: Some((*n).into()),
                parent: rows
                    .iter()
                    .position(|(m, _)| m == p)
                    .map_or(-1, |i| i as i16),
            })
            .collect()
    };
    let cyborg = skeleton(&[
        ("bip01 pelvis", ""),
        ("bip01 l thigh", "bip01 pelvis"),
        ("bip01 r thigh", "bip01 pelvis"),
        ("bip01 spine", "bip01 pelvis"),
        ("bip01 l calf", "bip01 l thigh"),
        ("bip01 r calf", "bip01 r thigh"),
        ("bip01 spine1", "bip01 spine"),
        ("bip01 l clavicle", "bip01 spine1"),
        ("bip01 l foot", "bip01 l calf"),
        ("bip01 neck", "bip01 spine1"),
        ("bip01 r clavicle", "bip01 spine1"),
        ("bip01 r foot", "bip01 r calf"),
        ("bip01 head", "bip01 neck"),
        ("bip01 l upperarm", "bip01 l clavicle"),
        ("bip01 r upperarm", "bip01 r clavicle"),
        ("bip01 l forearm", "bip01 l upperarm"),
        ("bip01 r forearm", "bip01 r upperarm"),
        ("bip01 l hand", "bip01 l forearm"),
        ("bip01 r hand", "bip01 r forearm"),
    ]);
    let chief = skeleton(&[
        ("pelvis", ""),
        ("l_thigh", "pelvis"),
        ("r_thigh", "pelvis"),
        ("spine", "pelvis"),
        ("l_calf", "l_thigh"),
        ("r_calf", "r_thigh"),
        ("spine1", "spine"),
        ("l_foot", "l_calf"),
        ("r_foot", "r_calf"),
        ("l_clavicle", "spine1"),
        ("neck", "spine1"),
        ("r_clavicle", "spine1"),
        ("l_toe", "l_foot"),
        ("r_toe", "r_foot"),
        ("l_upperarm", "l_clavicle"),
        ("head", "neck"),
        ("r_upperarm", "r_clavicle"),
        ("l_forearm", "l_upperarm"),
        ("r_forearm", "r_upperarm"),
        ("l_hand", "l_forearm"),
        ("r_hand", "r_forearm"),
        ("l_index1", "l_hand"),
        ("r_index1", "r_hand"),
    ]);
    let (mapping, unmapped, unmoved) = map_nodes(&chief, &cyborg).unwrap();
    assert_eq!(mapping.iter().filter(|m| m.target.is_some()).count(), 19);
    assert_eq!(unmapped, ["l_toe", "r_toe", "l_index1", "r_index1"]);
    assert!(unmoved.is_empty());
}

/// Blood Gulch from the machine's own tag store under Halo 1's bipeds and
/// Halo 2's weapons: the cyborg and the Elite build with the Chief's and
/// the Halo 2 Elite's dual modes; under Halo 2's bipeds and Halo 1's
/// weapons, nothing dual wields. Reads the real store (`H2_DATA`, else the
/// app data folder): `cargo xtask test -p workspace -E
/// 'test(real_store_dual_wield)' -- --ignored --nocapture`.
#[test]
#[ignore = "reads the machine's real tag store"]
fn real_store_dual_wield_follows_the_weapons() {
    let store = content::store::tags_root(&content::store::default_data_root());
    if !store
        .join("halo1")
        .join("levels")
        .join("bloodgulch.toml")
        .is_file()
    {
        eprintln!(
            "no imported Halo 1 Blood Gulch at {}; nothing to check",
            store.display()
        );
        return;
    }
    let dirs =
        crate::sandbox::checkout_dirs(&std::env::current_dir().unwrap()).expect("a checkout");
    let set =
        crate::sandbox::resolve_in(crate::sandbox::read_dirs(&dirs).unwrap(), &store).unwrap();
    let level = crate::level_sandbox::level_ref(&store, "halo1/bloodgulch").unwrap();
    for (bipeds, weapons) in [("halo1", "halo2"), ("halo2", "halo1")] {
        let target = mix(bipeds, weapons).id();
        let built = crate::level_sandbox::build_file(&store, &set, &level, &target)
            .unwrap_or_else(|e| panic!("bloodgulch under {target}: {e}"));
        let record = built.applied.dual_wield.clone().unwrap();
        println!("{target}: {record:#?}");
        assert_eq!(record.game, weapons);
        if weapons == "halo1" {
            assert!(!record.on && record.bipeds.is_empty());
            continue;
        }
        assert!(record.on);
        assert!(!record.bipeds.is_empty());
        for b in &record.bipeds {
            let DualModes::Retargeted { done, .. } = &b.modes else {
                panic!("{}: {:?}", b.unit, b.modes)
            };
            assert!(done.classes > 0 && done.clips > 0, "{}: {done:?}", b.unit);
        }
    }
}
