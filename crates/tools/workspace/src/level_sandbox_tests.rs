//! Slice 6 of docs/games/h1/asset-store.md, "Build on load": levels built
//! from the store for a sandbox, on an invented store. Two invented sandboxes
//! (`aa`, Halo 2's shape; `bb`, Halo 1's) over invented tags; no game data.
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;

use map::{CacheType, FourCC, Map};
use tags::defs::{Record, StructDef, Target, Val, default_record, encode};
use tags::repo::{Body, LooseTag, Node, Region, TagKey, TagRepo, Tree, Value};

use crate::edit::def_of;
use crate::level_sandbox::*;
use crate::level_sandbox::level_of_stem;
use content::LevelId;
use crate::builders::BUILDERS_VERSION;
use crate::level::image_paths;
use crate::level_tests::temp;
use crate::sandbox::{Resolved, Sandbox, resolve};

const AA: &str = r"
sandbox: aa
name: A
prefix: ''
health: halo2
hud: halo2
player:
  multiplayer: { group: bipd, path: 'a\mp' }
  campaign:    { group: bipd, path: 'a\camp' }
roles:
  rifle: { group: weap, path: 'a\smg' }
  extra: { group: weap, path: 'a\extra' }
  gone:  none
  car:   { group: vehi, path: 'a\car' }
characters:
  elite: { biped: 'a\elite', char: 'a\ai\elite' }
starting: [rifle]
keep: [scripted]
";

const BB: &str = r"
sandbox: bb
name: B
prefix: 'b\'
health: halo1
hud: halo1
player:
  multiplayer: { group: bipd, path: 'b\mp' }
  campaign:    { group: bipd, path: 'b\camp' }
  arms:        { group: mode, path: 'b\fp' }
  elite:
    unit:      { group: bipd, path: 'b\mpelite' }
    arms:      { group: mode, path: 'b\fpelite' }
homes:
  unit.hud: [halo1, halo2]
donors:
  unit: player.multiplayer
roles:
  rifle: { group: weap, path: 'b\ar' }
  gone:  { group: weap, path: 'b\health' }
  car:   { group: vehi, path: 'b\hog' }
characters:
  elite: { biped: 'b\elite' }
starting: [rifle]
keep: [scripted]
";

fn k(group: &str, path: &str) -> TagKey {
    TagKey::new(group.parse::<FourCC>().unwrap(), path)
}

/// A tag with nothing in it but references.
fn plain(key: &TagKey, refs: &[&TagKey]) -> LooseTag {
    let n = refs.len().max(1);
    LooseTag {
        key: key.clone(),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![Node {
                bytes: vec![0; 4 * n],
                count: 1,
                size: 4 * n as u32,
                align: 4,
                fields: refs
                    .iter()
                    .enumerate()
                    .map(|(i, r)| (4 * i as u32, Value::Ref((*r).clone())))
                    .collect(),
            }],
            raws: Vec::new(),
            losses: Vec::new(),
        }),
    }
}

fn as_ref(key: &TagKey) -> Val {
    Val::Ref {
        group: key.group.as_u32(),
        target: Target::Key(key.clone()),
    }
}

/// `n` default elements of the block `field` of `def`, each set by `f`.
fn block(def: &StructDef, field: &str, n: usize, mut f: impl FnMut(usize, &mut Record)) -> Val {
    let el = def.child(field).unwrap_or_else(|| panic!("no block {field}"));
    Val::Block(
        (0..n)
            .map(|i| {
                let mut r = default_record(el);
                f(i, &mut r);
                r
            })
            .collect(),
    )
}

fn place(r: &mut Record, palette: i64, name: i64) {
    let Some(Val::Struct(p)) = r.get_mut("placement") else {
        panic!("no placement struct");
    };
    p.set("palette_index", Val::Int(palette)).unwrap();
    p.set("name_index", Val::Int(name)).unwrap();
}

fn tag_of(key: &TagKey, rec: &Record) -> LooseTag {
    encode(def_of(key.group).unwrap(), key.clone(), rec, Region::Metadata).unwrap()
}

struct Fx {
    root: PathBuf,
    images: PathBuf,
    set: Resolved,
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = hostfs::remove_dir_all(self.root.parent().unwrap());
    }
}

/// Every key the store holds, as the sandbox resolution needs it.
fn keys(root: &std::path::Path) -> BTreeSet<TagKey> {
    tags::repo::TagRepo::open(root)
        .unwrap()
        .scan()
        .unwrap()
        .into_iter()
        .collect()
}

const A10: &str = "halo1\\levels\\a10\\a10";

/// Record the level and the revision of this fixture's empty index.
fn write_entry(root: &std::path::Path, stem: &str, scenario: TagKey, source: level_store::SourceKind) {
    use level_store::{LevelEntry, LevelKind, key::Game};

    let entry = LevelEntry {
        stem: stem.into(),
        kind: LevelKind::Multiplayer,
        source,
        sandbox: "bb".into(),
        scenario,
        variants: Default::default(),
        info: Default::default(),
    };
    let dir = root.join(Game::Halo1.dir());
    hostfs::create_dir_all(dir.join("levels")).unwrap();
    hostfs::write(dir.join("levels").join(format!("{stem}.toml")), entry.to_toml()).unwrap();
    let levels = LevelEntry::list_in(Game::Halo1, root).into_iter().map(|e| (e.stem.clone(), e)).collect();
    hostfs::write(dir.join("revision"), level_store::revision("", &levels)).unwrap();
}

/// An invented store: the sandboxes' tags; Halo 2's globals (the units of
/// both modes, the multiplayer globals' lists); a Halo 1 level `a10`
/// (weapons, a vehicle, a biped, one scripted weapon, a sky), a level `mix`
/// that places a Halo 2 item `bb` has no row for, and a level `bad` whose
/// weapon is missing from the store.
fn fixture(name: &str) -> Fx {
    #[cfg(not(target_arch = "wasm32"))]
    let dir = temp(name);
    #[cfg(target_arch = "wasm32")]
    let dir = PathBuf::from("/data").join(name);
    let root = dir.join("tags");
    let mut repo = tags::repo::TagRepo::create(&root).unwrap();
    for (g, p) in [
        ("weap", "a\\smg"),
        ("weap", "a\\extra"),
        ("vehi", "a\\car"),
        ("bipd", "a\\elite"),
        ("char", "a\\ai\\elite"),
        ("bipd", "a\\mpa"),
        ("weap", "b\\health"),
        ("vehi", "b\\hog"),
        ("bipd", "b\\elite"),
        ("mode", "b\\fp"),
        ("bipd", "b\\mpelite"),
        ("mode", "b\\fpelite"),
        ("mode", "a\\fpa"),
    ] {
        repo.put(&plain(&k(g, p), &[])).unwrap();
    }
    // aa's player units are whole bipeds: a mix under bb's HUD gives them
    // bb's units' HUD interfaces (`unit.hud`, rung 2).
    for path in [r"a\mp", r"a\camp", r"b\camp"] {
        let key = k("bipd", path);
        repo.put(&tag_of(&key, &default_record(def_of(key.group).unwrap()))).unwrap();
    }
    // Distinct standing heights catch a cross-species copy of either
    // field (the two retail standing heights happen to match).
    for (path, standing, crouching) in [(r"b\mp", 0.6, 0.3), (r"a\mpb", 0.7, 0.45)] {
        let key = k("bipd", path);
        let mut unit = default_record(def_of(key.group).unwrap());
        unit.set("standing_camera_height", Val::Float(standing)).unwrap();
        unit.set("crouching_camera_height", Val::Float(crouching)).unwrap();
        repo.put(&tag_of(&key, &unit)).unwrap();
    }
    // `b\ar` names a sound, a string list and the level's BSP, so the
    // closure reaches them; the BSP's bounds give the sky its scale.
    let snd = k("snd!", "halo1\\sound\\boom");
    let unic = k("unic", "halo1\\text\\hello");
    let sbsp = k("sbsp", "halo1\\levels\\a10\\a10");
    repo.put(&plain(&k("weap", "b\\ar"), &[&snd, &unic, &sbsp]))
        .unwrap();
    let sbsp_def = def_of(sbsp.group).unwrap();
    let mut rec = default_record(sbsp_def);
    for (field, hi) in [("x_bounds", 100.0), ("y_bounds", 100.0), ("z_bounds", 0.0)] {
        rec.set(field, Val::floats(&[0.0, hi])).unwrap();
    }
    repo.put(&tag_of(&sbsp, &rec)).unwrap();
    // The stored sound, string list and sky carry their payloads.
    let sound = tag_writers::sounds::convert::ConvertedSound {
        header: [0; 20],
        playback: [0; 0x38],
        scale: [0; 0x14],
        ranges: vec![tag_writers::sounds::convert::RangeOut {
            name: "r".into(),
            parameters: [0; 10],
            permutations: vec![tag_writers::sounds::convert::PermutationOut {
                name: "p".into(),
                skip_fraction: 0,
                gain: 0,
                time_ms: 100,
                mouth: Vec::new(),
                facial: Vec::new(),
                chunks: vec![vec![7; 0x48]],
            }],
        }],
        promotion: None,
    };
    let payloads = [
        (snd.clone(), 20, sound.to_payload()),
        (
            unic.clone(),
            0x34,
            tag_writers::locales::rows_payload(&[(
                "halo1\\text\\hello\\0".into(),
                "hello".into(),
            )]),
        ),
        (
            k("sky ", "halo1\\sky\\a10"),
            0xac,
            tag_writers::sky::nearest_payload(Some(10.0)),
        ),
    ];
    for (key, size, payload) in payloads {
        repo.put_raw(&payload).unwrap();
        let tree = Tree {
            format: tags::repo::TagFormat::Halo1,
            nodes: vec![Node { bytes: vec![0; size], count: 1, size: size as u32, align: 4, fields: vec![] }],
            raws: vec![tags::repo::RawRes {
                origin: tags::repo::Origin::Local,
                len: payload.len() as u32,
                hash: tags::repo::sha256(&payload),
            }],
            ..Tree::default()
        };
        repo.put(&LooseTag { key, body: Body::Tree(tree) }).unwrap();
    }
    // The multiplayer globals' lists name Halo 2's rifle and vehicle.
    let mulg = k("mulg", "globals\\multiplayer_globals");
    let list = |bytes: Vec<u8>, refs: &[&TagKey]| Node {
        count: refs.len() as u32,
        size: 8,
        align: 4,
        bytes,
        fields: refs
            .iter()
            .enumerate()
            .map(|(i, r)| (8 * i as u32 + 4, Value::Ref((*r).clone())))
            .collect(),
    };
    let word = |g: FourCC| g.as_u32().to_le_bytes();
    let mut universal = vec![0u8; 0x568];
    universal[0x68..0x6c].copy_from_slice(&1u32.to_le_bytes());
    universal[0x70..0x74].copy_from_slice(&1u32.to_le_bytes());
    let mut root_bytes = vec![0u8; 0x10];
    root_bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
    let (smg, car) = (k("weap", "a\\smg"), k("vehi", "a\\car"));
    let mut weapons = vec![0u8; 8];
    weapons[..4].copy_from_slice(&word(smg.group));
    let mut vehicles = vec![0u8; 8];
    vehicles[..4].copy_from_slice(&word(car.group));
    // The main files are the main menu's, as extraction leaves them (the
    // first map to hold a key): multiplayer globals with no lists, globals
    // with no player units. Halo 2's multiplayer levels read the variants
    // `shared` lists.
    repo.put(&LooseTag {
        key: mulg.clone(),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![Node {
                bytes: vec![0u8; 0x10],
                count: 1,
                size: 0x10,
                align: 4,
                fields: Vec::new(),
            }],
            raws: Vec::new(),
            losses: Vec::new(),
        }),
    })
    .unwrap();
    let matg = k("matg", "globals\\globals");
    let def = def_of(matg.group).unwrap();
    let mut menu = default_record(def);
    menu.set("multiplayer_globals", as_ref(&mulg)).unwrap();
    // Every build reads the globals' material names, the main menu's too.
    menu.set(
        "materials",
        block(def, "materials", 1, |_, material| {
            material.set("name", Val::String(tags::defs::Str::Text("default".into()))).unwrap();
        }),
    )
    .unwrap();
    repo.put(&tag_of(&matg, &menu)).unwrap();
    let variant = |s: tags::repo::store::Stored| match s {
        tags::repo::store::Stored::Variant(v) => v,
        other => panic!("not a variant: {other:?}"),
    };
    let mulg_v = variant(repo.put(&LooseTag {
        key: mulg.clone(),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![
                Node {
                    bytes: root_bytes,
                    count: 1,
                    size: 0x10,
                    align: 4,
                    fields: vec![(0x8, Value::Block(1))],
                },
                Node {
                    bytes: universal,
                    count: 1,
                    size: 0x568,
                    align: 4,
                    fields: vec![(0x68, Value::Block(2)), (0x70, Value::Block(3))],
                },
                list(weapons, &[&smg]),
                list(vehicles, &[&car]),
            ],
            raws: Vec::new(),
            losses: Vec::new(),
        }),
    })
    .unwrap());
    // Halo 2's globals: the units of the campaign (0, 1) and multiplayer (2, 3).
    let mut rec = default_record(def);
    let units = [None, None, Some(k("bipd", "a\\mpa")), Some(k("bipd", "a\\mpb"))];
    rec.set(
        "player_representations",
        block(def, "player_representations", 4, |i, r| {
            if let Some(u) = &units[i] {
                r.set("unit", as_ref(u)).unwrap();
                r.set("first_person_hands", as_ref(&k("mode", "a\\fpa"))).unwrap();
            }
        }),
    )
    .unwrap();
    rec.set("multiplayer_globals", as_ref(&mulg)).unwrap();
    // An imported cast remaps material indices against the shared palette.
    rec.set(
        "materials",
        block(def, "materials", 1, |_, material| {
            material.set("name", Val::String(tags::defs::Str::Text("default".into()))).unwrap();
        }),
    )
    .unwrap();
    let matg_v = variant(repo.put(&tag_of(&matg, &rec)).unwrap());
    repo.put_manifest(
        &tags::repo::store::Manifest {
            map: "shared".into(),
            cache_type: 3,
            name: "shared".into(),
            globals: Some(matg.clone()),
            tags: vec![(matg.clone(), Some(matg_v)), (mulg.clone(), Some(mulg_v))],
            ..Default::default()
        },
        &[],
    )
    .unwrap();
    // The scenarios.
    let scnr_def = def_of(FourCC(*b"scnr")).unwrap();
    let scenario = |path: &str, weapons: &[&str], extra: &dyn Fn(&mut Record)| {
        let key = k("scnr", path);
        let mut rec = default_record(scnr_def);
        rec.set("scenario_type", Val::Int(1)).unwrap();
        rec.set(
            "weapons_palette",
            block(scnr_def, "weapons_palette", weapons.len(), |i, r| {
                r.set("object", as_ref(&k("weap", weapons[i]))).unwrap();
            }),
        )
        .unwrap();
        extra(&mut rec);
        tag_of(&key, &rec)
    };
    let a10 = scenario(A10, &["halo1\\weapons\\x"], &|_| {});
    drop(a10);
    let a10 = scenario(A10, &["b\\ar", "b\\health"], &|rec| {
        // Weapons: three of `b\ar` (the second named), one of `b\health`.
        let table = [(0, -1), (0, 3), (1, -1), (0, -1)];
        rec.set(
            "weapons",
            block(scnr_def, "weapons", table.len(), |i, r| {
                place(r, table[i].0, table[i].1)
            }),
        )
        .unwrap();
        rec.set(
            "vehicles_palette",
            block(scnr_def, "vehicles_palette", 1, |_, r| {
                r.set("object", as_ref(&k("vehi", "b\\hog"))).unwrap()
            }),
        )
        .unwrap();
        rec.set(
            "vehicles",
            block(scnr_def, "vehicles", 1, |_, r| {
                place(r, 0, -1);
                r.set("body_vitality_percentage", Val::Float(3.0)).unwrap();
                r.set("unit_flags", Val::Flags(6)).unwrap(); // closed, no player entry
            }),
        )
        .unwrap();
        rec.set(
            "bipeds_palette",
            block(scnr_def, "bipeds_palette", 1, |_, r| {
                r.set("object", as_ref(&k("bipd", "b\\elite"))).unwrap()
            }),
        )
        .unwrap();
        rec.set(
            "bipeds",
            block(scnr_def, "bipeds", 1, |_, r| {
                place(r, 0, -1);
                r.set("unit_flags", Val::Flags(1)).unwrap(); // dead
            }),
        )
        .unwrap();
        rec.set(
            "character_palette",
            block(scnr_def, "character_palette", 1, |_, r| {
                r.set("character", as_ref(&k("char", "a\\ai\\elite"))).unwrap()
            }),
        )
        .unwrap();
        rec.set(
            "object_names",
            block(scnr_def, "object_names", 1, |_, r| {
                r.set("object_type", Val::Int(2)).unwrap();
                r.set("placement_index", Val::Int(1)).unwrap();
            }),
        )
        .unwrap();
        rec.set(
            "skies",
            block(scnr_def, "skies", 1, |_, r| {
                r.set("sky", as_ref(&k("sky ", "halo1\\sky\\a10"))).unwrap()
            }),
        )
        .unwrap();
    });
    repo.put(&a10).unwrap();
    let mix = scenario("halo1\\levels\\mix\\mix", &["a\\extra"], &|rec| {
        rec.set(
            "weapons",
            block(scnr_def, "weapons", 1, |_, r| place(r, 0, -1)),
        )
        .unwrap();
    });
    repo.put(&mix).unwrap();
    let bad = scenario("halo1\\levels\\bad\\bad", &["b\\broken"], &|_| {});
    repo.put(&bad).unwrap();
    repo.put(&plain(&k("weap", "b\\broken"), &[])).unwrap();
    for (stem, scenario) in [
        ("a10", A10),
        ("mix", "halo1\\levels\\mix\\mix"),
        ("bad", "halo1\\levels\\bad\\bad"),
    ] {
        write_entry(&root, stem, k("scnr", scenario), level_store::SourceKind::Disc);
    }
    // `bad`'s weapon goes missing after the import.
    let gone = repo.path_of(&k("weap", "b\\broken"), None);
    hostfs::remove_file(gone).unwrap();
    let set = resolve(
        vec![
            Sandbox::parse("aa.sandbox.yaml", AA).unwrap(),
            Sandbox::parse("bb.sandbox.yaml", BB).unwrap(),
        ],
        &keys(&root),
    )
    .unwrap();
    Fx {
        images: dir.join("images"),
        root,
        set,
    }
}

impl Fx {
    fn request<'a>(&'a self, level: &'a str, sandbox: &'a str) -> Request<'a> {
        Request {
            store: &self.root,
            images: &self.images,
            level,
            sandbox,
            sandboxes: &self.set,
            packages: &[],
        }
    }

    fn assemble(&self, level: &str, sandbox: &str) -> Result<Assembled, String> {
        assemble_sandbox(&self.request(level, sandbox))
    }

    /// The built map of an image, parsed.
    fn map(&self, a: &Assembled) -> Map<Cursor<Vec<u8>>> {
        use std::io::Read;
        let (_, mut f) = crate::level::open_image(&self.images, &self.root.join("raw"), &a.id)
            .expect("the image opens");
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes).unwrap();
        Map::from_reader(Cursor::new(bytes)).expect("a map")
    }
}

fn names(m: &Map<Cursor<Vec<u8>>>) -> BTreeSet<String> {
    m.tags()
        .iter()
        .filter_map(|t| t.name.clone())
        .collect()
}

/// Exercise the same loose scenario read that determines the image's tag closure.
fn profile_swap(
    set: &Resolved,
    target: &str,
    rec: &Record,
) -> tags::repo::Result<(Record, crate::sandbox_source::Applied)> {
    use crate::authored::InMemory;
    use crate::sandbox_source::SandboxSource;
    use tags::repo::TagSource;

    let scenario = k("scnr", r"halo3\levels\solo\010_jungle\010_jungle");
    let mut inner = InMemory(BTreeMap::from([(scenario.clone(), tag_of(&scenario, rec))]));
    let globals = k("matg", r"globals\globals");
    let mode = match rec.get("scenario_type") {
        Some(Val::Int(0)) => CacheType::Campaign,
        _ => CacheType::Multiplayer,
    };
    // The multiplayer control also resolves the Elite's vitality model.
    if matches!(mode, CacheType::Multiplayer)
        && let Some(elite) = &set.get(target).unwrap().player_elite
    {
        let key = &elite.unit;
        let mut unit = default_record(def_of(key.group).unwrap());
        unit.set("unit.obje.model", as_ref(&k("hlmt", &key.path))).unwrap();
        inner.0.insert(key.clone(), tag_of(key, &unit));
    }
    let mut source = SandboxSource::new(
        inner,
        set.for_cache(mode).clone(),
        target,
        scenario.clone(),
        globals,
    )?;
    let tag = source.read(&scenario)?.unwrap();
    let out = tags::defs::decode(def_of(scenario.group).unwrap(), &tag).unwrap();
    Ok((out, source.applied().clone()))
}

#[test]
fn campaign_profiles_swap_sierra_slots_without_moving_script_indices() {
    let sandboxes = [
        (
            "halo1",
            include_str!("../../../../content/halo1/sandboxes/halo1.sandbox.yaml"),
        ),
        (
            "halo2",
            include_str!("../../../../content/core/sandboxes/halo2.sandbox.yaml"),
        ),
        (
            "halo3",
            include_str!("../../../../content/halo3/sandboxes/halo3.sandbox.yaml"),
        ),
    ]
    .map(|(id, text)| Sandbox::parse(&format!("{id}.sandbox.yaml"), text).unwrap());
    let store: BTreeSet<TagKey> = sandboxes
        .iter()
        .flat_map(Sandbox::named)
        .map(|(_, k)| k)
        .collect();
    let set = resolve(sandboxes.into(), &store).unwrap();
    let def = def_of(FourCC(*b"scnr")).unwrap();
    let mut rec = default_record(def);
    rec.set("scenario_type", Val::Int(0)).unwrap();
    rec.set(
        "scripts",
        block(def, "scripts", 1, |_, r| {
            r.set("root_node", Val::Word(0x1234_0000)).unwrap();
        }),
    )
    .unwrap();
    let ar = k("weap", r"halo3\objects\weapons\rifle\assault_rifle\assault_rifle");
    let magnum = k("weap", r"halo3\objects\weapons\pistol\magnum\magnum");
    let battle = k("weap", r"halo3\objects\weapons\rifle\battle_rifle\battle_rifle");
    let turret = k(
        "weap",
        r"halo3\objects\weapons\turret\machinegun_turret\machinegun_turret",
    );
    let profiles = block(def, "player_starting_profiles", 13, |i, r| {
        match i {
            0 => {
                r.set("name", Val::Bytes(b"chief_initial".to_vec())).unwrap();
                r.set("primary_weapon", as_ref(&ar)).unwrap();
                r.set("secondary_weapon", as_ref(&magnum)).unwrap();
                r.set("rounds_loaded", Val::Int(32)).unwrap();
                r.set("rounds_total", Val::Int(512)).unwrap();
                r.set("rounds_loaded_2", Val::Int(8)).unwrap();
                r.set("rounds_total_2", Val::Int(48)).unwrap();
                r.set("starting_health_damage", Val::Float(0.25)).unwrap();
                r.set("starting_fragmentation_grenade_count", Val::Int(2))
                    .unwrap();
            }
            // A synthetic explicit drop before the co-op profile.
            5 => {
                r.set("primary_weapon", as_ref(&turret)).unwrap();
                r.set("rounds_loaded", Val::Int(-1)).unwrap();
            }
            11 => {
                r.set("name", Val::Bytes(b"chief_coop_initial".to_vec())).unwrap();
                r.set("primary_weapon", as_ref(&ar)).unwrap();
                r.set("secondary_weapon", as_ref(&battle)).unwrap();
            }
            _ => {}
        }
    });
    rec.set("player_starting_profiles", profiles).unwrap();

    let (native, applied) = profile_swap(&set, "halo3", &rec).unwrap();
    assert_eq!((applied.swapped, applied.dropped), (0, 0));
    assert_eq!(native, rec);
    let (out, applied) = profile_swap(&set, "halo1", &rec).unwrap();
    assert_eq!((applied.swapped, applied.dropped), (4, 1));
    let mut expected = rec.clone();
    let rifle = as_ref(&k("weap", r"halo1\weapons\assault rifle\assault rifle"));
    let pistol = as_ref(&k("weap", r"halo1\weapons\pistol\pistol"));
    expected.set("player_starting_profiles[0].primary_weapon", rifle.clone()).unwrap();
    expected.set("player_starting_profiles[0].secondary_weapon", pistol).unwrap();
    expected
        .set(
            "player_starting_profiles[5].primary_weapon",
            Val::Ref {
                group: turret.group.as_u32(),
                target: Target::Null,
            },
        )
        .unwrap();
    expected.set("player_starting_profiles[11].primary_weapon", rifle.clone()).unwrap();
    expected.set("player_starting_profiles[11].secondary_weapon", rifle).unwrap();
    assert_eq!(out, expected);

    rec.set("scenario_type", Val::Int(1)).unwrap();
    assert_eq!(profile_swap(&set, "halo1", &rec).unwrap().0, rec);
}

#[test]
fn campaign_named_pickups_keep_script_names_and_squad_palette_indices() {
    let fx = fixture("campaign-pickups");
    let def = def_of(FourCC(*b"scnr")).unwrap();
    let mut rec = default_record(def);
    rec.set("scenario_type", Val::Int(0)).unwrap();
    // Two rifles share a role. The last slot is used only by a squad.
    let weapons = [r"b\ar", r"b\health", r"b\ar"];
    let palette = block(def, "weapons_palette", weapons.len(), |i, r| {
        r.set("object", as_ref(&k("weap", weapons[i]))).unwrap();
    });
    rec.set("weapons_palette", palette).unwrap();
    let pickups = block(def, "weapons", 3, |i, r| {
        place(r, [0, 1, 0][i], [81, 82, 117][i]);
    });
    rec.set("weapons", pickups).unwrap();
    // As on the first mission, the cafeteria pickup is created by script.
    rec.set("weapons[2].placement.placement_flags", Val::Int(1)).unwrap();
    let squads = block(def, "squads", 1, |_, r| {
        r.set("initial_weapon", Val::Int(2)).unwrap();
    });
    rec.set("squads", squads).unwrap();
    let vehicles = block(def, "vehicles_palette", 1, |_, r| {
        r.set("object", as_ref(&k("vehi", r"b\hog"))).unwrap();
    });
    rec.set("vehicles_palette", vehicles).unwrap();
    rec.set("vehicles", block(def, "vehicles", 1, |_, r| place(r, 0, 37))).unwrap();

    let (out, applied) = profile_swap(&fx.set, "aa", &rec).unwrap();
    assert_eq!((applied.swapped, applied.kept, applied.dropped), (2, 2, 0));
    // The named explicit drop and the scripted vehicle stay intact.
    let smg = as_ref(&k("weap", r"a\smg"));
    rec.set("weapons_palette[0].object", smg.clone()).unwrap();
    rec.set("weapons_palette[2].object", smg).unwrap();
    assert_eq!(out, rec);
}

#[test]
fn campaign_profiles_require_a_role_in_the_target() {
    let fx = fixture("profile-missing-role");
    let def = def_of(FourCC(*b"scnr")).unwrap();
    let mut rec = default_record(def);
    rec.set("scenario_type", Val::Int(0)).unwrap();
    let profiles = block(def, "player_starting_profiles", 1, |_, r| {
        r.set("secondary_weapon", as_ref(&k("weap", r"a\extra"))).unwrap();
    });
    rec.set("player_starting_profiles", profiles).unwrap();
    let err = profile_swap(&fx.set, "bb", &rec).unwrap_err().to_string();
    assert!(err.contains("extra") && err.contains("bb.sandbox.yaml"), "{err}");
}

#[test]
fn custom_level_resolves_new_references_without_changing_the_store() {
    use crate::edits::{EditFile, Origin, key_text};
    let fx = fixture("custom-closure");
    let level = level_ref(&fx.root, "a10").unwrap();
    let make = |path: &str| {
        let text = format!(
            "- tag: '{}'\n  block:\n    - {{path: scenery_palette, op: add}}\n  set:\n    - {{path: 'scenery_palette[0].object', value: 'scen:{path}'}}",
            key_text(&level.scenario)
        );
        EditFile::parse("scenario", Origin::Local, PathBuf::new(), text).unwrap()
    };
    let key = k("scen", "courtyard");
    let mut repo = TagRepo::open(&fx.root).unwrap();
    repo.put(&plain(&key, &[])).unwrap();
    let built = build_custom_file(&fx.root, &fx.set, &level, "bb", "valley", make("courtyard")).unwrap();
    let map = Map::from_reader(Cursor::new(built.bytes)).unwrap();
    assert_eq!(map.header().name, "valley");
    let path = r"halo1\levels\a10\valley";
    assert_eq!(map.header().scenario_path, path);
    assert!(map.tags().iter().any(|t| t.group == map::FourCC(*b"scnr") && t.name.as_deref() == Some(path)));
    assert!(names(&map).contains("courtyard"));
    let clean = build_file(&fx.root, &fx.set, &level, "bb").unwrap();
    let original = Map::from_reader(Cursor::new(clean.bytes)).unwrap();
    assert_eq!(original.header().scenario_path, A10);
    assert!(!names(&original).contains("courtyard"));
    assert!(build_custom_file(&fx.root, &fx.set, &level, "bb", "broken", make("missing")).is_err());
}

#[test]
fn level_sandbox_a_miss_builds_and_a_hit_is_the_same_image() {
    let fx = fixture("hit");
    let first = fx.assemble("a10", NATIVE).unwrap();
    assert!(first.built, "the first open builds");
    assert!(first.image.is_some() && first.map_id.is_none());
    assert_eq!(first.sandbox, "bb", "native is the level's own game");
    let entry = first.entry.clone().unwrap();
    assert_eq!((entry.health.as_str(), entry.hud.as_str()), ("halo1", "halo1"));
    assert_eq!(entry.level, "a10");
    let second = fx.assemble("a10", NATIVE).unwrap();
    assert!(!second.built, "the second open is a hit");
    assert_eq!(second.id, first.id);
    assert_eq!(second.entry, first.entry);
    // Asking for the sandbox by name is the same pair.
    assert_eq!(fx.assemble("a10", "bb").unwrap().id, first.id);
    // The map has the level's own Halo 1 weapons, the Halo 1 player for the
    // mode (the globals were Halo 2's), and the globals' lists as Halo 1's.
    let m = fx.map(&first);
    let n = names(&m);
    for want in ["b\\ar", "b\\health", "b\\hog", "b\\elite", "b\\mp"] {
        assert!(n.contains(want), "{want} in {n:?}");
    }
    assert!(!n.contains("a\\mpa") && !n.contains("a\\mpb"), "{n:?}");
    assert!(!n.contains("a\\smg"), "the list's rifle became b\\ar: {n:?}");
    assert_eq!(first.applied.players, 2);
    assert_eq!(first.applied.list_entries, 2);
    // The entry's format table names the converted Halo 1 tags by the
    // datum the image gave them (the sound and string list `b\ar` reaches)
    // and no Halo 2 tag.
    let table = entry.format_table().unwrap();
    let datum = |group: &[u8; 4], name: &str| {
        m.tags()
            .iter()
            .find(|t| t.group == FourCC(*group) && t.name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("{name} in the map"))
            .id
            .0
    };
    let snd = datum(b"snd!", "halo1\\sound\\boom");
    assert_eq!(table.of(snd), tags::repo::TagFormat::Halo1);
    assert_eq!(entry.formats.get(&snd).map(String::as_str), Some("halo1"));
    assert_eq!(table.of(datum(b"unic", "halo1\\text\\hello")), tags::repo::TagFormat::Halo1);
    assert_eq!(table.of(datum(b"weap", "b\\ar")), tags::repo::TagFormat::Halo2);
    assert!(table.iter().all(|(_, f)| f == tags::repo::TagFormat::Halo1), "{table:?}");
}

#[test]
fn level_sandbox_halo2_swaps_replace_drop_and_keep_scripted() {
    let fx = fixture("swap");
    let a = fx.assemble("a10", "aa").unwrap();
    assert!(a.built);
    assert_eq!(a.sandbox, "aa");
    let e = a.entry.clone().unwrap();
    assert_eq!((e.health.as_str(), e.hud.as_str()), ("halo2", "halo2"));
    // Three `b\ar` (one named: kept), one `b\health` (aa: none, dropped),
    // one vehicle, one biped.
    assert_eq!(a.applied.swapped, 2 + 1 + 1, "rifles, vehicle, biped");
    assert_eq!(a.applied.dropped, 1);
    assert_eq!(a.applied.kept, 1);
    assert_eq!(a.applied.characters, 0, "a\\ai\\elite is aa's own");
    assert_eq!(a.applied.players, 2, "the units are aa's already: a\\mpa, a\\mpb");
    let m = fx.map(&a);
    let n = names(&m);
    for want in ["a\\smg", "a\\car", "a\\elite", "b\\ar"] {
        assert!(n.contains(want), "{want} in {n:?}");
    }
    for gone in ["b\\health", "b\\hog", "b\\elite"] {
        assert!(!n.contains(gone), "{gone} still in {n:?}");
    }
}

#[test]
fn level_sandbox_unit_swaps_preserve_authored_death_and_vitality() {
    use tags::bytes::{f32_at, u32_at};

    let fx = fixture("unit-placement");
    let a = fx.assemble("a10", "aa").unwrap();
    let mut m = fx.map(&a);
    let n = names(&m);
    assert!(n.contains("a\\elite") && n.contains("a\\car"));
    assert!(!n.contains("b\\elite") && !n.contains("b\\hog"));
    let id = m.scenario().unwrap().id;
    let scnr = m.read_tag_bytes(id).unwrap();
    // Read the bytes consumed by the biped and vehicle post-create callbacks.
    for (block, vitality, flags) in [(0x60, 0.0, 1), (0x70, 3.0, 6)] {
        assert_eq!(u32_at(&scnr, block), 1);
        let offset = m.file_offset(u32_at(&scnr, block + 4), 0x54).unwrap();
        let row = m.read_file_range(offset, 0x54).unwrap();
        assert_eq!(f32_at(&row, 0x4c), vitality);
        assert_eq!(u32_at(&row, 0x50), flags);
    }
}

/// A Halo 1 level reads Halo 2's tags as Halo 2's shared map of its kind
/// has them, not as the main files (the main menu's): its globals have the
/// player units and its multiplayer globals the weapon and vehicle lists.
#[test]
fn level_sandbox_a_halo1_level_takes_the_shared_maps_globals() {
    let fx = fixture("shared-globals");
    let l = level_ref(&fx.root, "a10").unwrap();
    let shared = tags::repo::TagRepo::open(&fx.root)
        .unwrap()
        .manifest("shared")
        .unwrap();
    for (key, v) in &shared.tags {
        assert_eq!(l.variants.get(key), v.as_ref(), "{key}");
    }
    // (sandbox, its multiplayer unit, the other's, its list rifle, lists swapped)
    // (sandbox, its multiplayer unit, the other's, its list rifle, lists
    // swapped, the arms drawn, the arms gone): bb names its arms, aa keeps
    // the globals' own.
    for (sandbox, unit, gone, rifle, lists, arms, no_arms) in [
        ("bb", "b\\mp", "a\\mpa", "b\\ar", 2, "b\\fp", "a\\fpa"),
        ("aa", "a\\mpa", "b\\mp", "a\\smg", 0, "a\\fpa", "b\\fp"),
    ] {
        let built = build_file(&fx.root, &fx.set, &l, sandbox).unwrap();
        assert_eq!(built.applied.players, 2, "{sandbox}: the multiplayer units");
        assert_eq!(built.applied.list_entries, lists, "{sandbox}");
        let n = names(&Map::from_reader(Cursor::new(built.bytes)).unwrap());
        assert!(n.contains(unit) && !n.contains(gone), "{sandbox}: {n:?}");
        assert!(n.contains(rifle), "{sandbox}: {n:?}");
        assert!(n.contains(arms) && !n.contains(no_arms), "{sandbox}: the first-person arms: {n:?}");
        // bb names its Elite: matg's element 3 is it, with its own hands;
        // aa names none, so element 3 keeps the globals' unit and arms.
        let elite = ["b\\mpelite", "b\\fpelite"].map(|p| n.contains(p));
        assert_eq!(elite, [sandbox == "bb"; 2], "{sandbox}: the Elite: {n:?}");
        assert_eq!(n.contains("a\\mpb"), sandbox == "aa", "{sandbox}: the globals' Elite: {n:?}");
    }
}

/// The names of each player representation's unit and first-person arms
/// in a built map's globals (`h1_convert::globals`).
fn representations(m: &mut Map<Cursor<Vec<u8>>>) -> Vec<(Option<String>, Option<String>)> {
    use h1_convert::globals::{
        PLAYER_REPRESENTATION, PLAYER_REPRESENTATION_SIZE, REPRESENTATION_HANDS, REPRESENTATION_UNIT,
    };
    let g = m.globals().unwrap().clone();
    let base = g.location.unwrap().address;
    let b = m.read_tag_bytes(g.id).unwrap();
    let w = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let first = (w(PLAYER_REPRESENTATION + 4) - base) as usize;
    let name = |id: u32| {
        m.tags()
            .iter()
            .find(|t| t.id == map::TagId(id))
            .and_then(|t| t.name.clone())
    };
    (0..w(PLAYER_REPRESENTATION) as usize)
        .map(|e| {
            let at = first + e * PLAYER_REPRESENTATION_SIZE;
            (name(w(at + REPRESENTATION_UNIT + 4)), name(w(at + REPRESENTATION_HANDS + 4)))
        })
        .collect()
}

/// A sandbox with an Elite (`player.elite`) gives representation element 3
/// (a profile that picks the Elite) its own unit and arms, element 2 the
/// multiplayer unit and arms. Without the Elite's arms in the store the
/// Elite is dropped by name and element 3 is the multiplayer unit again.
#[test]
fn level_sandbox_the_elite_takes_element_3_with_its_own_arms() {
    let fx = fixture("elite");
    let elite_arms = k("mode", "b\\efp");
    tags::repo::TagRepo::open(&fx.root)
        .unwrap()
        .put(&plain(&elite_arms, &[]))
        .unwrap();
    // bb with an Elite: Halo 2's own unit (a\mpb, the shared globals'
    // element 3) and arms of its own.
    let cc = BB.replace("sandbox: bb", "sandbox: cc").replace(
        "    unit:      { group: bipd, path: 'b\\mpelite' }\n    arms:      { group: mode, path: 'b\\fpelite' }\n",
        "    unit: { group: bipd, path: 'a\\mpb' }\n    arms: { group: mode, path: 'b\\efp' }\n",
    );
    assert!(cc.contains("a\\mpb"), "{cc}");
    let set_with = |store: &BTreeSet<TagKey>| {
        resolve(
            vec![
                Sandbox::parse("aa.sandbox.yaml", AA).unwrap(),
                Sandbox::parse("cc.sandbox.yaml", &cc).unwrap(),
            ],
            store,
        )
        .unwrap()
    };
    let l = level_ref(&fx.root, "a10").unwrap();
    let set = set_with(&keys(&fx.root));
    assert!(set.get("cc").unwrap().player_elite.is_some(), "{cc}");
    let built = build_file(&fx.root, &set, &l, "cc").unwrap();
    assert_eq!(built.applied.players, 2);
    let mut map = Map::from_reader(Cursor::new(built.bytes)).unwrap();
    let reps = representations(&mut map);
    let pair = |u: &str, a: &str| (Some(u.to_owned()), Some(a.to_owned()));
    assert_eq!(reps[2], pair("b\\mp", "b\\fp"), "the Chief: the multiplayer unit");
    assert_eq!(reps[3], pair("a\\mpb", "b\\efp"), "the Elite: its own unit and arms");
    for (species, expected) in [(2, [0.6, 0.3]), (3, [0.7, 0.45])] {
        let unit = reps[species].0.as_deref().unwrap();
        let biped = map.read_tag_bytes(map::TagQuery::NameInGroup(unit, FourCC(*b"bipd"))).unwrap();
        let heights = [0x218, 0x21c].map(|i| f32::from_le_bytes(biped[i..i + 4].try_into().unwrap()));
        assert_eq!(heights, expected, "{unit}: standing and crouching camera heights");
    }
    // The store without the Elite's arms: dropped, named, element 3 the
    // multiplayer unit.
    let mut store = keys(&fx.root);
    assert!(store.remove(&elite_arms));
    let set = set_with(&store);
    assert!(set.unavailable.iter().any(|(_, row, key)| row == "player.elite.arms" && *key == elite_arms));
    let bytes = build_file(&fx.root, &set, &l, "cc").unwrap().bytes;
    let reps = representations(&mut Map::from_reader(Cursor::new(bytes)).unwrap());
    assert_eq!(reps[2], pair("b\\mp", "b\\fp"));
    assert_eq!(reps[3], pair("b\\mp", "b\\fp"), "no Elite: element 3 is the cyborg");
}

/// A sandbox whose Elite is another sandbox's unit (Halo 1's: Halo 2's
/// `elite_mp`) gives every HUD interface of the Elite biped its kind
/// donor's (`donors: { unit: player.multiplayer }`, rung 4 of `unit.hud`)
/// in a multiplayer build, with the Elite's arms in representation element
/// 3; the unit's own HUD is left out of the map. Without a kind donor the
/// Elite's HUD is a gap: the build fails naming the Elite, the facet and
/// the axis.
#[test]
fn level_sandbox_the_elite_draws_the_sandboxs_unit_hud() {
    let fx = fixture("elite_hud");
    let (elite, own, hud) = (k("bipd", "a\\mpe"), k("nhdt", "a\\hude"), k("nhdt", "b\\hud"));
    let (donor, elite_arms) = (k("bipd", "b\\mp"), k("mode", "b\\efp"));
    {
        let mut repo = tags::repo::TagRepo::open(&fx.root).unwrap();
        let def = def_of(elite.group).unwrap();
        // The Elite names its own HUD; the multiplayer unit, the kind
        // donor, names bb's in both interfaces.
        for (unit_key, h) in [(&elite, &own), (&donor, &hud)] {
            let mut unit = default_record(def);
            unit.set(
                "unit.hud_interfaces",
                block(def, "unit.hud_interfaces", 2, |_, r| r.set("hud_interface", as_ref(h)).unwrap()),
            )
            .unwrap();
            // The fixture holds the donor already (with camera heights): a
            // put of other bytes would only be a variant no read picks, so
            // the main file goes first.
            let main = repo.path_of(unit_key, None);
            if main.exists() {
                std::fs::remove_file(main).unwrap();
            }
            repo.put(&tag_of(unit_key, &unit)).unwrap();
        }
        for h in [&own, &hud] {
            repo.put(&tag_of(h, &default_record(def_of(h.group).unwrap()))).unwrap();
        }
        repo.put(&plain(&elite_arms, &[])).unwrap();
    }
    // Halo 2's health keeps the invented HUDs as they are: they have no
    // shield meter for Halo 1's health widget to follow.
    let cc = BB.replace("sandbox: bb", "sandbox: cc").replace("health: halo1", "health: halo2").replace(
        "    unit:      { group: bipd, path: 'b\\mpelite' }\n    arms:      { group: mode, path: 'b\\fpelite' }\n",
        "    unit: { group: bipd, path: 'a\\mpe' }\n    arms: { group: mode, path: 'b\\efp' }\n",
    );
    assert!(cc.contains("a\\mpe") && cc.contains("unit: player.multiplayer"), "{cc}");
    let set_with = |cc: &str| {
        resolve(
            vec![
                Sandbox::parse("aa.sandbox.yaml", AA).unwrap(),
                Sandbox::parse("cc.sandbox.yaml", cc).unwrap(),
            ],
            &keys(&fx.root),
        )
        .unwrap()
    };
    let l = level_ref(&fx.root, "a10").unwrap();
    // The Elite biped's HUD interfaces (`unit +0x1a0`, 8 bytes each, the
    // datum at `+4`) by name.
    let huds = |m: &mut Map<Cursor<Vec<u8>>>| {
        let tag = m
            .tags()
            .iter()
            .find(|t| t.group == FourCC(*b"bipd") && t.name.as_deref() == Some("a\\mpe"))
            .expect("the Elite biped is in the map")
            .clone();
        let b = m.read_tag_bytes(tag.id).unwrap();
        let w = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        // The block's elements are where the map's address space puts them:
        // the build shares identical blocks between tags, so they need not
        // lie inside the tag's own bytes.
        let (count, at) = (w(0x1a0), w(0x1a4));
        let rows = m.file_offset(at, 8 * count).and_then(|o| m.read_file_range(o, u64::from(8 * count))).unwrap();
        (0..count as usize)
            .map(|i| {
                let id = map::TagId(u32::from_le_bytes(rows[8 * i + 4..8 * i + 8].try_into().unwrap()));
                m.tags().iter().find(|t| t.id == id).and_then(|t| t.name.clone())
            })
            .collect::<Vec<_>>()
    };
    let set = set_with(&cc);
    let built = build_file(&fx.root, &set, &l, "cc").unwrap();
    let fill = built.applied.fills.iter().find(|f| f.object == elite).expect("the Elite's HUD is filled");
    assert_eq!((fill.facet.as_str(), fill.rung, fill.donor.clone()), ("unit.hud", crate::facets::Rung::Donor, Some(donor.clone())));
    let mut map = Map::from_reader(Cursor::new(built.bytes)).unwrap();
    let reps = representations(&mut map);
    assert_eq!(reps[3], (Some("a\\mpe".to_owned()), Some("b\\efp".to_owned())), "the Elite and its arms");
    assert_eq!(huds(&mut map), vec![Some("b\\hud".to_owned()); 2], "every HUD interface the sandbox's");
    let n = names(&map);
    assert!(n.contains("b\\hud") && !n.contains("a\\hude"), "{n:?}");
    // The home table names the Elite's datum: unit.hud at home in cc's model.
    let datum = map.tags().iter().find(|t| t.name.as_deref() == Some("a\\mpe")).unwrap().id.0;
    assert_eq!(built.homes.get(&datum).and_then(|h| h.get("unit.hud")).map(String::as_str), Some("halo1"));
    // Without a kind donor the Elite's HUD is a gap: the build names it.
    let set = set_with(&cc.replace("donors:\n  unit: player.multiplayer\n", ""));
    let why = build_file(&fx.root, &set, &l, "cc").unwrap_err();
    for want in ["a\\mpe", "player.elite", "unit.hud", "axis hud", "sandbox cc"] {
        assert!(why.contains(want), "{want}: {why}");
    }
}

/// No quiet fallback: without the shared map a Halo 1 level is not built,
/// and globals with no player unit for the mode (the main menu's) are an
/// error naming them.
#[test]
fn level_sandbox_no_player_unit_is_a_named_error() {
    let fx = fixture("no-unit");
    let repo = tags::repo::TagRepo::open(&fx.root).unwrap();
    let mut shared = repo.manifest("shared").unwrap();
    std::fs::remove_file(fx.root.join("maps").join("shared.txt")).unwrap();
    let why = level_ref(&fx.root, "a10").unwrap_err();
    assert!(why.contains("shared") && why.contains("a10"), "{why}");
    // The shared map with the main files: the main menu's globals.
    for (_, v) in &mut shared.tags {
        *v = None;
    }
    repo.write_manifest(&shared).unwrap();
    let l = level_ref(&fx.root, "a10").unwrap();
    assert!(l.variants.is_empty(), "{:?}", l.variants);
    for sandbox in ["bb", "aa"] {
        let why = build_file(&fx.root, &fx.set, &l, sandbox).unwrap_err();
        assert!(
            why.contains("no player unit") && why.contains("globals\\globals"),
            "{why}"
        );
    }
}

#[test]
fn level_sandbox_character_palette_takes_the_targets_char() {
    let fx = fixture("chars");
    // `a\ai\elite` under bb is the elite role: bb has a biped and no char,
    // so the palette keeps the level's own.
    let a = fx.assemble("a10", "bb").unwrap();
    assert_eq!(a.applied.characters, 0);
    assert!(names(&fx.map(&a)).contains("a\\ai\\elite"));
}

#[test]
fn level_sandbox_multiplayer_with_no_squads_can_clear_an_unused_character() {
    let fx = fixture("no-squads");
    let bb = BB.replace(r"elite: { biped: 'b\elite' }", "elite: none");
    assert_ne!(bb, BB);
    let set = resolve(
        vec![Sandbox::parse("aa.sandbox.yaml", AA).unwrap(), Sandbox::parse("bb.sandbox.yaml", &bb).unwrap()],
        &keys(&fx.root),
    ).unwrap();
    let level = level_ref(&fx.root, "a10").unwrap();
    let image = build_file(&fx.root, &set, &level, "bb").unwrap();
    let map = Map::from_reader(Cursor::new(image.bytes)).unwrap();
    assert!(!names(&map).contains(r"a\ai\elite"));
}

#[test]
fn level_sandbox_a_role_with_no_row_names_role_and_file() {
    let fx = fixture("norow");
    let why = fx.assemble("mix", "bb").unwrap_err();
    assert!(why.contains("extra"), "{why}");
    assert!(why.contains("bb.sandbox.yaml"), "{why}");
    assert!(
        std::fs::read_dir(&fx.images).map(|d| d.count()).unwrap_or(0) == 0,
        "no image kept"
    );
}

#[test]
fn level_sandbox_a_missing_key_fails_with_its_name() {
    let fx = fixture("missing");
    let why = fx.assemble("bad", "bb").unwrap_err();
    assert!(why.contains("b\\broken.weap"), "{why}");
    assert!(why.contains("halo1\\levels\\bad\\bad"), "names who needs it: {why}");
    assert!(std::fs::read_dir(&fx.images).map(|d| d.count()).unwrap_or(0) == 0);
    let unknown = fx.assemble("nope", "bb").unwrap_err();
    assert!(unknown.contains("nope"), "{unknown}");
    let sandbox = fx.assemble("a10", "cc").unwrap_err();
    assert!(sandbox.contains("cc"), "{sandbox}");
}

#[test]
fn level_sandbox_direct_resources_match_export_and_split_with_and_without_packages() {
    use crate::tests::{ADD_C, ADD_C_FILE, C, pkg};
    use tags::repo::skeleton::{Extents, Skeleton};
    use std::io::Read;

    let fx = fixture("resources");
    let level = level_ref(&fx.root, "a10").unwrap();
    let package = pkg(
        "one",
        &[],
        &[("tag", ADD_C_FILE, Some(C), r#"["halo1_a10"]"#)],
        &[(ADD_C_FILE, ADD_C.as_bytes())],
    );
    for packages in [&[][..], std::slice::from_ref(&package)] {
        let mut export = build_file(&fx.root, &fx.set, &level, "bb").unwrap();
        assert!(export.raw.iter().any(|&(_, len)| len > 0));
        if !packages.is_empty() {
            let target = crate::build::Target { name: "halo1_a10", scope: crate::scope_of(level.cache_type) };
            let mut assets = crate::assets::OfMap::of_map(&export.bytes);
            let patched = crate::onto::build_map_settled(
                &export.bytes, packages, &target, &BTreeSet::new(), Some(&mut assets),
            ).unwrap();
            assert_eq!(patched.report.added.len(), 1);
            export.raw.extend(patched.raw);
            export.bytes = patched.bytes;
        }
        let expected = crate::level::split(&export.bytes, &Extents::default(), &export.raw,
            &mut |b| Ok(content_hash::Sha256::of(b).to_string())).unwrap();
        let assembled = assemble_sandbox(&Request { packages, ..fx.request("a10", "bb") }).unwrap();
        let image = assembled.image.unwrap();
        let skel = Skeleton::decode(&std::fs::read(image.skeleton).unwrap()).unwrap();
        let ext = Extents::parse(&std::fs::read_to_string(image.extents).unwrap()).unwrap();
        assert_eq!((skel, ext), expected);
        let (_, mut file) = crate::level::open_image(&fx.images, &fx.root.join("raw"), &assembled.id).unwrap();
        let mut actual = Vec::new();
        file.read_to_end(&mut actual).unwrap();
        assert_eq!(actual, export.bytes);
        Map::from_reader(Cursor::new(actual)).unwrap().validate_checksum().unwrap();
    }
}

/// A level opened by the call that builds its image, by one that finds the
/// image, and from the image's files is one file.
#[test]
fn store_file_is_the_image_without_reading_it_back() {
    use std::io::Read;
    let fx = fixture("store-file");
    let mut levels = SandboxLevels::new(
        fx.root.clone(), fx.images.clone(), fx.set.clone(), Vec::<crate::Loaded>::new(),
    );
    let mut built = levels.store_file("halo1_a10", "bb").unwrap().unwrap();
    let mut hit = levels.store_file("halo1_a10", "bb").unwrap().unwrap();
    let image = vfs::level_map::LevelBuilds::image(&mut levels, "halo1_a10", "bb").unwrap().unwrap();
    let mut read = vfs::store_map::open_image("halo1_a10", &image, fx.root.join("raw")).unwrap();
    let all = [&mut built, &mut hit, &mut read].map(|file| {
        assert_eq!(file.map(), "halo1_a10");
        assert_eq!(file.image().unwrap().skeleton, image.skeleton);
        assert_eq!(file.image().unwrap().extents, image.extents);
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        assert_eq!(content_hash::Sha256::of(&bytes).to_string(), file.file_hash());
        bytes
    });
    assert!(all[0] == all[1] && all[1] == all[2]);
}

#[test]
fn multiplayer_image_applies_package_items_once_and_rebuilds_for_edits() {
    use crate::tests::{ADD_C, ADD_C_FILE, C, pkg};
    use vfs::Rewrite as _;
    use vfs::level_map::LevelBuilds as _;
    let fx = fixture("mp-package");
    let package = |path: &str| {
        pkg(
            "one",
            &[],
            &[("tag", ADD_C_FILE, Some(path), r#"["halo1_a10"]"#)],
            &[(ADD_C_FILE, ADD_C.as_bytes())],
        )
    };
    let build = |packages: &[crate::Loaded]| {
        assemble_sandbox(&Request {
            packages,
            ..fx.request("halo1/a10", "aa")
        })
        .unwrap()
    };
    let plain = build(&[]);
    let first = build(&[package(C)]);
    assert_ne!(first.id, plain.id);
    assert!(first.built && names(&fx.map(&first)).contains(C));
    assert!(!names(&fx.map(&plain)).contains(C));
    let items = first.entry.as_ref().unwrap().map_items.as_ref().unwrap();
    assert_eq!(items.packages, ["one"]);
    assert_eq!(items.added, 1);

    let mut outer = crate::PackageRewrite::new(vec![package(C)]);
    let served = outer.served();
    let mut levels = SandboxLevels::new(
        fx.root.clone(),
        fx.images.clone(),
        fx.set.clone(),
        vec![package(C)],
    )
    .package_reports(Default::default(), served.clone());
    let hit = levels.image("halo1_a10", "aa").unwrap().unwrap();
    assert_eq!(hit.id, first.id.to_string());
    // The outer DVD rewrite must leave the already prepared bytes and
    // their package report alone. Reapplying would mark the item held.
    let mut bytes = Vec::new();
    let (_, mut f) = crate::level::open_image(&fx.images, &fx.root.join("raw"), &first.id).unwrap();
    std::io::Read::read_to_end(&mut f, &mut bytes).unwrap();
    assert!(
        outer
            .rewrite_streamed(r"maps\halo1_a10.map", &mut bytes.as_slice())
            .unwrap()
            .is_none()
    );
    let record = served.lock().unwrap()["halo1_a10"].clone();
    assert_eq!(record.hits, 1);
    assert_eq!(record.packages, ["one"]);
    assert!(record.held.is_empty());

    let changed = build(&[package(r"invented\dmg\other")]);
    assert!(changed.built);
    assert_ne!(changed.id, first.id);
    let tags = names(&fx.map(&changed));
    assert!(tags.contains(r"invented\dmg\other") && !tags.contains(C));
}

#[test]
fn multiplayer_package_image_does_not_request_the_archived_level() {
    use vfs::Backend as _;
    use vfs::level_map::{ActiveSandbox, LevelMapBackend};
    use vfs::store_map::{LevelImage, Levels, SharedLevels};
    struct NoArchive;
    impl Levels for NoArchive {
        fn image(&mut self, stem: &str) -> Result<Option<LevelImage>, String> {
            panic!("a sandbox request also tried to assemble {stem} from its archive");
        }
    }

    let fx = fixture("mp-no-archive");
    let repo = TagRepo::open(&fx.root).unwrap();
    let mut mp = repo.manifest("shared").unwrap();
    mp.map = "tiny".into();
    mp.name = "tiny".into();
    mp.cache_type = 1;
    mp.scenario = Some(k("scnr", A10));
    repo.write_manifest(&mp).unwrap();
    crate::level_tests::put_store(&fx.root, "tiny", &[1; 64], (8, 8));
    let disc = vfs::HostBackend::new(fx.root.join("disc"), fx.root.join("meta")).unwrap();
    let archive = vfs::StoreMapBackend::new(disc, &fx.root).with_levels(Some(SharedLevels(
        Arc::new(std::sync::Mutex::new(NoArchive)),
    )));
    let packages = vec![crate::tests::adds_c("one")];
    let outer = crate::PackageRewrite::new(packages.clone()).levels_from_store();
    let served = outer.served();
    let levels = SandboxLevels::new(fx.root.clone(), fx.images.clone(), fx.set.clone(), packages)
        .package_reports(Default::default(), served.clone());
    let maps = LevelMapBackend::new(archive, &fx.root, levels.shared(), ActiveSandbox::default());
    let mut backend = vfs::RewriteBackend::new(maps, outer);
    let path = r"maps\tiny.map";
    let mut bytes = vec![0; backend.stat(path).unwrap().end_of_file as usize];
    assert_eq!(backend.read_at(path, 0, &mut bytes).unwrap(), bytes.len());
    let map = Map::from_reader(Cursor::new(bytes)).unwrap();
    assert!(names(&map).contains(crate::tests::C));
    assert_eq!(served.lock().unwrap()["tiny"].builds, 1);
}

#[test]
fn level_sandbox_each_key_input_moves_the_id() {
    let fx = fixture("id");
    let id = |level: &str, sandbox: &str, packages: &[crate::Loaded]| {
        let l = level_ref(&fx.root, level).unwrap();
        let target = target_of(sandbox, &l, &fx.set).unwrap();
        let inputs = built_inputs(&fx.root, &fx.set, &l, &target).unwrap();
        built_id(&l, inputs, packages)
    };
    let base = id("a10", "bb", &[]);
    assert_eq!(base, id("a10", NATIVE, &[]), "native is the level's own game");
    assert_eq!(base, id("a10", "bb", &[]), "stable");
    let mut seen = vec![base];
    let mut moved = |what: &str, v: LevelId| {
        assert!(!seen.contains(&v), "{what} did not move the id");
        seen.push(v);
    };
    moved("the sandbox", id("a10", "aa", &[]));
    moved("the scenario and level", id("mix", "bb", &[]));
    moved(
        "the package set",
        id("a10", "bb", &[crate::tests::pkg("p", &[], &[], &[])]),
    );
    // A sandbox tag's content (a row).
    let mut repo = tags::repo::TagRepo::open(&fx.root).unwrap();
    let smg = k("weap", "a\\smg");
    let extra = k("weap", "a\\extra");
    let mut t = plain(&smg, &[&extra]);
    if let Body::Tree(tr) = &mut t.body {
        tr.nodes[0].bytes[3] = 9;
    }
    std::fs::remove_file(repo.path_of(&smg, None)).unwrap();
    repo.put(&t).unwrap();
    moved("a row's tag", id("a10", "bb", &[]));
    // The store's Halo 1 revision.
    std::fs::write(fx.root.join("halo1").join("revision"), "another\n").unwrap();
    moved("the revision", id("a10", "bb", &[]));
    // Halo 2 extracted again.
    repo.put_extract_record(&tags::repo::ExtractRecord {
        extractor: 7,
        format: 1,
        maps: Default::default(),
    })
    .unwrap();
    moved("extract.toml", id("a10", "bb", &[]));
    repo.put_extract_record(&tags::repo::ExtractRecord {
        extractor: 8,
        format: 1,
        maps: Default::default(),
    })
    .unwrap();
    moved("extract.toml's versions", id("a10", "bb", &[]));
}

#[test]
fn level_sandbox_sound_gestalt_locale_and_sky_scale_are_made_per_build() {
    let fx = fixture("parts");
    let l = level_ref(&fx.root, "a10").unwrap();
    let built = build_file(&fx.root, &fx.set, &l, "bb").unwrap();
    assert_eq!((built.sounds, built.strings, built.skies), (1, 1, 1));
    let mut m = Map::from_reader(Cursor::new(built.bytes)).unwrap();
    let n = names(&m);
    assert!(
        m.tags().iter().any(|t| t.group == FourCC(*b"ugh!")),
        "a sound gestalt over the reached sounds: {n:?}"
    );
    assert!(
        m.strings()
            .iter()
            .flatten()
            .any(|s| s == "halo1\\text\\hello\\0"),
        "the row's string ID is minted"
    );
    // The globals' English locale descriptor counts the minted rows.
    let globals = m.read_tag_bytes("globals\\globals").unwrap();
    let rows = u32::from_le_bytes(globals[0x190..0x194].try_into().unwrap());
    assert_eq!(rows, 1);
    // The sky's scale: the nearest surface 10 over a level 100 by 100 wide.
    let sky = m.read_tag_bytes("halo1\\sky\\a10").unwrap();
    let scale = f32::from_le_bytes(sky[0x14..0x18].try_into().unwrap());
    let want = tag_writers::sky::model_scale(Some(10.0), (2.0f32 * 100.0 * 100.0).sqrt());
    assert!((scale - want).abs() < 1e-3 && scale > 14.0, "{scale} vs {want}");
}

#[test]
fn multiplayer_builds_from_a_scenario_with_or_without_an_archived_file() {
    check_scenario_assembly("mp-scenario", 1);
}

#[test]
fn native_campaign_builds_from_a_scenario_with_or_without_an_archived_file() {
    check_scenario_assembly("campaign-scenario", 0);
}

fn check_scenario_assembly(name: &str, cache_type: u32) {
    let fx = fixture(name);
    let repo = TagRepo::open(&fx.root).unwrap();
    let mut manifest = repo.manifest("shared").unwrap();
    manifest.map = "tiny".into();
    manifest.name = "tiny".into();
    manifest.cache_type = cache_type;
    manifest.scenario = Some(k("scnr", A10));
    repo.write_manifest(&manifest).unwrap();
    let levels = SandboxLevels::new(
        fx.root.clone(), fx.images.clone(), fx.set.clone(), Vec::<crate::Loaded>::new(),
    );
    assert_eq!(levels.built_stem("Tiny", NATIVE).unwrap().as_deref(), Some("tiny"));
    let native = fx.assemble("tiny", NATIVE).unwrap();
    assert_eq!(native.entry.as_ref().unwrap().sandbox, "aa");
    assert!(names(&fx.map(&native)).contains(A10));
    // Even with an unrelated file in the archive, only the manifest counts.
    crate::level_tests::put_store(&fx.root, "tiny", &[1; 64], (8, 8));
    assert_eq!(levels.built_stem("tiny", "aa").unwrap().as_deref(), Some("tiny"));
    let mixed = fx.assemble("tiny", "bb").unwrap();
    assert_ne!(native.id, mixed.id);
    assert!(names(&fx.map(&mixed)).contains(A10));
}

#[test]
fn level_sandbox_a_native_file_without_a_manifest_is_the_discs_bytes() {
    let s = crate::level_tests::store("retail-sandbox");
    let set = resolve(
        vec![Sandbox::parse("aa.sandbox.yaml", AA).unwrap()],
        &keys(&s.tags),
    );
    // The store has none of aa's tags: nothing is offered by prefix, but a
    // set with an empty prefix always is, so resolution refuses by row.
    drop(set);
    let aa = Sandbox::parse(
        "own.sandbox.yaml",
        &AA.replace("sandbox: aa", "sandbox: own")
            .replace("a\\", "invented\\")
            .replace("name: A", "name: Own"),
    )
    .unwrap();
    let mut store = tags::repo::TagRepo::create(&s.tags).unwrap();
    for (_, key) in aa.named() {
        store.put(&plain(&key, &[])).unwrap();
    }
    let set = resolve(vec![aa], &keys(&s.tags)).unwrap();
    let req = Request {
        store: &s.tags,
        images: &s.images,
        level: "Tiny",
        sandbox: NATIVE,
        sandboxes: &set,
        packages: &[],
    };
    let a = assemble_sandbox(&req).unwrap();
    assert!(a.image.is_none() && !a.built);
    let map_id = a.map_id.expect("the retail identity");
    assert_eq!(map_id, content::MapId::retail("tiny", content_hash::Sha256::of(&s.bytes)));
    // Its own game by name is the same.
    let own = assemble_sandbox(&Request { sandbox: "own", ..req }).unwrap();
    assert_eq!(own.id, a.id);
}

/// A copy of image `id` under another id, its entry stamped `age` seconds
/// before now and edited by `edit`.
fn copy_image(fx: &Fx, id: &LevelId, other: &str, age: u64, edit: impl FnOnce(&mut ImageEntry)) -> LevelId {
    let to: LevelId = other.parse().unwrap();
    let (sp, xp) = image_paths(&fx.images, id);
    let (tsp, txp) = image_paths(&fx.images, &to);
    hostfs::copy(&sp, &tsp).unwrap();
    hostfs::copy(&xp, &txp).unwrap();
    let mut entry = read_entry(&fx.images, id).unwrap();
    edit(&mut entry);
    let path = entry_path(&fx.images, &to);
    hostfs::write(&path, serde_json::to_vec(&entry).unwrap()).unwrap();
    let when = std::time::SystemTime::now() - std::time::Duration::from_secs(age);
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(when).unwrap();
    to
}

#[test]
fn level_sandbox_sweep_drops_images_of_another_revision() {
    let fx = fixture("sweep");
    let a = fx.assemble("a10", "bb").unwrap();
    let h2 = fx.assemble("a10", "aa").unwrap();
    let entry = a.entry.as_ref().unwrap();
    assert_eq!(entry.revision.len(), 64, "{:?}", a.entry);
    assert_eq!(entry.revisions.get("halo1"), Some(&entry.revision));
    assert_eq!((entry.builders, entry.build), (BUILDERS_VERSION, SANDBOX_BUILD_VERSION));
    // The current revision keeps both.
    assert!(sweep(&fx.images, &fx.root, std::time::Duration::ZERO).is_empty());
    // Another revision drops the images built from the old one.
    let revision = fx.root.join("halo1").join("revision");
    let old = std::fs::read_to_string(&revision).unwrap();
    std::fs::write(&revision, "not the revision").unwrap();
    assert!(sweep(&fx.images, &fx.root, std::time::Duration::from_secs(600)).is_empty(), "somebody may be opening one");
    let gone = sweep(&fx.images, &fx.root, std::time::Duration::ZERO);
    assert_eq!(gone.len(), 2, "{gone:?} for {:?} and {:?}", a.id, h2.id);
    assert!(read_entry(&fx.images, &a.id).is_none());
    std::fs::write(&revision, old).unwrap();
    assert!(fx.assemble("a10", "bb").unwrap().built, "rebuilt");
}

#[test]
fn level_sandbox_sweep_keeps_one_image_of_a_level_at_one_revision() {
    // Halo 1 levels built twice at the same revision (another id, as after
    // another package set): the newest stays.
    let fx = fixture("sweep-dupes");
    let a = fx.assemble("a10", "bb").unwrap();
    let dupe = |n: char| n.to_string().repeat(64);
    let older = copy_image(&fx, &a.id, &dupe('1'), 3600, |_| {});
    let oldest = copy_image(&fx, &a.id, &dupe('2'), 7200, |_| {});
    // Another sandbox of the level is not a duplicate.
    let other = copy_image(&fx, &a.id, &dupe('3'), 7200, |e| e.sandbox = "aa".into());
    let gone = sweep(&fx.images, &fx.root, std::time::Duration::ZERO);
    assert_eq!(gone.iter().copied().collect::<BTreeSet<_>>(), BTreeSet::from([older, oldest]));
    assert!(read_entry(&fx.images, &a.id).is_some() && read_entry(&fx.images, &other).is_some());
    assert!(!image_paths(&fx.images, &older).1.exists());
    assert!(sweep(&fx.images, &fx.root, std::time::Duration::ZERO).is_empty());
}

#[test]
fn level_sandbox_sweep_compares_each_games_revision_and_the_builder() {
    let fx = fixture("sweep-games");
    let a = fx.assemble("a10", "bb").unwrap();
    let h3 = fx.root.join("halo3");
    std::fs::create_dir_all(&h3).unwrap();
    std::fs::write(h3.join("revision"), "three").unwrap();
    let h1 = a.entry.as_ref().unwrap().revision.clone();
    // A mixed image: both games current.
    let mixed = copy_image(&fx, &a.id, &"4".repeat(64), 10, |e| {
        e.level = "mixed".into();
        e.revision = format!("{h1}+three");
        e.revisions = BTreeMap::from([("halo1".into(), h1.clone()), ("halo3".into(), "three".into())]);
    });
    // Halo 3's moved on, Halo 1's did not.
    let behind = copy_image(&fx, &a.id, &"5".repeat(64), 10, |e| {
        e.level = "behind".into();
        e.revisions = BTreeMap::from([("halo1".into(), h1.clone()), ("halo3".into(), "two".into())]);
    });
    // An old builder.
    let builder = copy_image(&fx, &a.id, &"6".repeat(64), 10, |e| {
        e.level = "builder".into();
        e.builders = BUILDERS_VERSION - 1;
    });
    let gone: BTreeSet<_> = sweep(&fx.images, &fx.root, std::time::Duration::ZERO).into_iter().collect();
    assert_eq!(gone, BTreeSet::from([behind, builder]));
    assert!(read_entry(&fx.images, &mixed).is_some() && read_entry(&fx.images, &a.id).is_some());
}

#[test]
fn level_sandbox_the_vfs_builds_give_the_ids_they_build() {
    use vfs::level_map::LevelBuilds as _;
    let fx = fixture("vfs");
    let mut levels = SandboxLevels::new(
        fx.root.clone(),
        fx.images.clone(),
        fx.set.clone(),
        Vec::<crate::Loaded>::new(),
    );
    // The game's Sandbox rows list these: the set's resolved sandboxes.
    let offered = levels.offered();
    assert_eq!(offered.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["aa", "bb"]);
    assert!(offered.iter().all(|s| s.multiplayer_player && s.campaign_player));
    let id = levels.id("a10", "aa").unwrap().unwrap();
    assert!(!fx.images.exists() || std::fs::read_dir(&fx.images).unwrap().count() == 0);
    let img = levels.image("a10", "aa").unwrap().unwrap();
    assert_eq!(img.id, id);
    assert_eq!(levels.id("a10", "aa").unwrap().unwrap(), id);
    let other = levels.id("a10", "bb").unwrap().unwrap();
    assert_ne!(other, id);
    assert!(levels.image("bad", "bb").is_err());
}

/// Exercise the same path as a page with the two sandbox definitions
/// and imported tags, but no precomputed catalogue or image.
#[test]
fn level_sandbox_reopens_a_qualified_level_through_the_vfs() {
    use std::io::Read;
    use vfs::level_map::LevelBuilds as _;

    hostfs::scoped(Arc::new(hostfs::MemFs::new()), || {
        let mut fx = fixture("vfs-reopen");
        fx.set = crate::sandbox::resolve_in(
            vec![
                Sandbox::parse("aa.sandbox.yaml", AA).unwrap(),
                Sandbox::parse("bb.sandbox.yaml", BB).unwrap(),
            ],
            &fx.root,
        )
        .unwrap();
        let mut levels = SandboxLevels::new(
            fx.root.clone(),
            fx.images.clone(),
            fx.set.clone(),
            Vec::<crate::Loaded>::new(),
        );
        let image = levels.image("halo1_a10", NATIVE).unwrap().unwrap();
        let id = image.id.parse().unwrap();
        assert_eq!(read_entry(&fx.images, &id).unwrap().sandbox, "bb");
        let hit = fx.assemble("halo1/a10", NATIVE).unwrap();
        assert_eq!(hit.id, id);
        assert!(!hit.built);
        let mut file = vfs::store_map::open_image("halo1_a10", &image, fx.root.join("raw")).unwrap();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        assert_eq!(content_hash::Sha256::of(&bytes).to_string(), file.file_hash());
        let map = Map::from_reader(Cursor::new(bytes)).unwrap();
        assert!(names(&map).contains(r"b\mp"));
    });
}

#[test]
fn level_sandbox_slot_checks_follow_content_and_retry_failed_reads() {
    use vfs::level_map::LevelBuilds as _;
    let fx = fixture("vfs-hashes");
    let repo = TagRepo::open(&fx.root).unwrap();
    let mut levels = SandboxLevels::new(
        fx.root.clone(),
        fx.images.clone(),
        fx.set.clone(),
        Vec::<crate::Loaded>::new(),
    );
    let id = |levels: &mut SandboxLevels| levels.id("a10", "bb").unwrap().unwrap();
    let first = levels.image("a10", "bb").unwrap().unwrap().id;
    assert_eq!(id(&mut levels), first);

    // A same-length edit with the old modification time must reach both
    // the slot check and the next open, even on coarse filesystems.
    let key = k("weap", r"a\smg");
    let path = repo.path_of(&key, None);
    let old = std::fs::metadata(&path).unwrap();
    let mut tag = plain(&key, &[]);
    let Body::Tree(tree) = &mut tag.body else { unreachable!() };
    tree.nodes[0].bytes[3] = 9;
    let bytes = tags::repo::format::encode(&tag);
    assert_eq!(bytes.len() as u64, old.len());
    std::fs::write(&path, &bytes).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(old.modified().unwrap())
        .unwrap();
    let edited = id(&mut levels);
    assert_ne!(first, edited);
    assert_eq!(edited, fx.assemble("a10", "bb").unwrap().id.to_string());

    std::fs::remove_file(&path).unwrap();
    assert!(levels.id("a10", "bb").is_err());
    std::fs::write(&path, b"broken").unwrap();
    assert!(levels.id("a10", "bb").is_err());
    let other = repo.file(&k("weap", r"a\extra")).unwrap().unwrap();
    std::fs::write(&path, other).unwrap();
    assert!(levels.id("a10", "bb").unwrap_err().contains("holds"));
    std::fs::write(&path, bytes).unwrap();
    assert_eq!(id(&mut levels), edited);

    let extract = fx.root.join(tags::repo::store::EXTRACT_FILE);
    std::fs::write(&extract, "extractor = 7\n").unwrap();
    let extracted = id(&mut levels);
    assert_ne!(extracted, edited);
    std::fs::write(&extract, "# comment\nextractor = 7\n").unwrap();
    assert_eq!(id(&mut levels), extracted, "canonical extraction identity");
    std::fs::write(&extract, "# comment\nextractor = 8\n").unwrap();
    assert_ne!(id(&mut levels), extracted);
    std::fs::remove_file(&extract).unwrap();
    assert_eq!(id(&mut levels), edited);
}

/// `sandbox.apply`'s build ahead: run off the lock, it writes the image the
/// level's next open hits, tells no one a level was served, and is `None`
/// for a level the store does not build.
#[test]
fn level_sandbox_a_build_job_makes_the_image_the_open_hits() {
    use vfs::level_map::LevelBuilds as _;
    let fx = fixture("vfs-job");
    let told: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&told);
    let mut levels = SandboxLevels::new(
        fx.root.clone(),
        fx.images.clone(),
        fx.set.clone(),
        Vec::<crate::Loaded>::new(),
    )
    .on_served(Arc::new(move |name, _, _| log.lock().unwrap().push(name.to_owned())));
    assert!(levels.build_job("mainmenu", "bb").unwrap().is_none());
    let job = levels.build_job("a10", "bb").unwrap().expect("a store level");
    let id = levels.id("a10", "bb").unwrap().unwrap();
    std::thread::spawn(job).join().unwrap().unwrap();
    assert!(told.lock().unwrap().is_empty(), "built, not served");
    let entry = read_entry(&fx.images, &id.parse().unwrap());
    assert!(entry.is_some(), "the image {id} is on disk");
    assert_eq!(levels.image("a10", "bb").unwrap().unwrap().id, id);
    // A level the sandbox cannot build says why, as the open would.
    let open = levels.image("bad", "bb").unwrap_err();
    let ahead = match levels.build_job("bad", "bb") {
        Err(e) => e,
        Ok(job) => job.expect("a job")().unwrap_err(),
    };
    assert_eq!(ahead, open);
}

/// What the game opens by file name: a level the store lacks, and a
/// retail level in its own game, are the inner backend's; a Halo 1 level
/// is found by its scenario's basename when its stem is another; each load
/// is told with the entry it serves.
#[test]
fn level_sandbox_the_vfs_builds_serve_store_levels_by_file_name() {
    use vfs::level_map::LevelBuilds as _;
    let fx = fixture("vfs-names");
    // A level whose stem is not its scenario's basename (a Custom Edition
    // map's file name).
    {
        let mut repo = tags::repo::TagRepo::open(&fx.root).unwrap();
        let a10 = tags::repo::TagSource::read(&mut repo, &k("scnr", A10)).unwrap().unwrap();
        let key = k("scnr", "halo1\\levels\\ce\\island");
        repo.put(&LooseTag { key: key.clone(), body: a10.body }).unwrap();
        write_entry(&fx.root, "island_v2", key, level_store::SourceKind::CustomEdition);
    }
    let seen: Arc<std::sync::Mutex<Vec<(String, Option<String>)>>> = Arc::default();
    let log = Arc::clone(&seen);
    let mut levels = SandboxLevels::new(
        fx.root.clone(),
        fx.images.clone(),
        fx.set.clone(),
        Vec::<crate::Loaded>::new(),
    )
    .on_served(Arc::new(move |name, _, entry| {
        log.lock()
            .unwrap()
            .push((name.to_owned(), entry.map(|e| e.sandbox.clone())));
    }));
    // Not a level of the store: the disc's file.
    assert_eq!(levels.id("mainmenu", "bb").unwrap(), None);
    assert!(levels.image("mainmenu", "bb").unwrap().is_none());
    // By its scenario's basename.
    assert_eq!(levels.built_stem("island", NATIVE).unwrap().as_deref(), Some("island_v2"));
    assert_eq!(levels.built_stem("ISLAND_V2", "aa").unwrap().as_deref(), Some("island_v2"));
    let img = levels.image("island", NATIVE).unwrap().expect("built");
    assert_eq!(Some(img.id), levels.id("island", NATIVE).unwrap());
    assert_eq!(
        *seen.lock().unwrap(),
        [
            ("mainmenu".to_owned(), None),
            ("island".to_owned(), Some("bb".to_owned())),
        ]
    );
}

#[test]
fn level_sandbox_a_file_without_a_manifest_is_not_built_by_the_vfs() {
    use vfs::level_map::LevelBuilds as _;
    let s = crate::level_tests::store("retail-vfs");
    let own = Sandbox::parse(
        "own.sandbox.yaml",
        &AA.replace("sandbox: aa", "sandbox: own")
            .replace("a\\", "invented\\")
            .replace("name: A", "name: Own"),
    )
    .unwrap();
    let mut store = tags::repo::TagRepo::create(&s.tags).unwrap();
    for (_, key) in own.named() {
        store.put(&plain(&key, &[])).unwrap();
    }
    let set = resolve(vec![own], &keys(&s.tags)).unwrap();
    let mut levels = SandboxLevels::new(
        s.tags.clone(),
        s.images.clone(),
        set,
        Vec::<crate::Loaded>::new(),
    );
    for sandbox in [NATIVE, "own"] {
        assert_eq!(levels.id("tiny", sandbox).unwrap(), None, "{sandbox}");
        assert!(levels.image("Tiny", sandbox).unwrap().is_none(), "{sandbox}");
    }
    // A Halo 1 level of the same stem does not take the retail map's name.
    let entries = s.tags.join("halo1").join("levels");
    std::fs::create_dir_all(&entries).unwrap();
    std::fs::write(
        entries.join("tiny.toml"),
        "stem = \"tiny\"\nkind = \"multiplayer\"\nsource = \"disc\"\nsandbox = \"own\"\nscenario = \"scnr:halo1\\\\tiny\"\n",
    )
    .unwrap();
    assert!(level_store::LevelEntry::read(&s.tags, "tiny").unwrap().is_some());
    assert_eq!(levels.built_stem("tiny", NATIVE).unwrap(), None);
    // Its map name has the game in it: that is the Halo 1 level, built
    // under its qualified stem, in any sandbox.
    assert_eq!(levels.built_stem("Halo1_Tiny", NATIVE).unwrap().as_deref(), Some("halo1/tiny"));
    assert_eq!(levels.built_stem("halo1_tiny", "own").unwrap().as_deref(), Some("halo1/tiny"));
    assert_eq!(levels.built_stem("tiny", NATIVE).unwrap(), None, "the bare name is still the retail map");
}

// ---- mixed sandboxes ----

const MIXED: &str = "mix:hud=native,weapons=aa,vehicles=aa,bipeds=native,gameplay=native,campaign=native";

fn mixed(hud: &str, weapons: &str, vehicles: &str, bipeds: &str, gameplay: &str, campaign: &str) -> String {
    format!("mix:hud={hud},weapons={weapons},vehicles={vehicles},bipeds={bipeds},gameplay={gameplay},campaign={campaign}")
}

#[test]
fn level_sandbox_mix_target_resolves_native_and_collapses_a_uniform_mix() {
    let fx = fixture("mixid");
    let l = level_ref(&fx.root, "a10").unwrap();
    // a10 is a Halo 1 import: native is bb. A multiplayer level's id carries
    // the hud's sandbox for `campaign`, which it ignores.
    assert_eq!(
        target_of(MIXED, &l, &fx.set).unwrap(),
        mixed("bb", "aa", "aa", "bb", "bb", "bb")
    );
    let other_campaign = mixed("native", "aa", "aa", "native", "native", "aa");
    assert_eq!(target_of(&other_campaign, &l, &fx.set).unwrap(), target_of(MIXED, &l, &fx.set).unwrap());
    assert_eq!(target_of(&mixed("native", "bb", "bb", "bb", "bb", "aa"), &l, &fx.set).unwrap(), "bb");
    assert_eq!(target_of(&mixed("aa", "aa", "aa", "aa", "aa", "bb"), &l, &fx.set).unwrap(), "aa");
    // A part the set does not offer names its axis.
    let why = target_of(&mixed("bb", "bb", "cc", "bb", "bb", "bb"), &l, &fx.set).unwrap_err();
    assert!(why.contains("vehicles") && why.contains("cc"), "{why}");
    let why = target_of(&mixed("bb", "bb", "bb", "bb", "dd", "bb"), &l, &fx.set).unwrap_err();
    assert!(why.contains("gameplay") && why.contains("dd"), "{why}");
    assert!(target_of("mix:hud=bb", &l, &fx.set).is_err());
}

#[test]
fn level_sandbox_a_campaign_level_takes_the_campaign_axis_and_the_mixs_gameplay() {
    let fx = fixture("mixcamp");
    let mut l = level_ref(&fx.root, "a10").unwrap();
    l.cache_type = map::CacheType::Campaign;
    // Everything from `campaign`; only the gameplay (health) is the mix's.
    assert_eq!(
        target_of(&mixed("bb", "bb", "bb", "bb", "aa", "bb"), &l, &fx.set).unwrap(),
        mixed("bb", "bb", "bb", "bb", "aa", "bb")
    );
    assert_eq!(
        target_of(&mixed("bb", "aa", "aa", "bb", "aa", "bb"), &l, &fx.set).unwrap(),
        mixed("bb", "bb", "bb", "bb", "aa", "bb"),
        "the hud, weapons, vehicles and bipeds axes are the campaign's"
    );
    assert_eq!(target_of(MIXED, &l, &fx.set).unwrap(), "bb");
    let cast = format!("{MIXED},characters=aa");
    let target = target_of(&cast, &l, &fx.set).unwrap();
    assert_eq!(target, format!("{},characters=aa", mixed("bb", "bb", "bb", "bb", "bb", "bb")));
    let unavailable = target_of(&format!("{MIXED},characters=absent"), &l, &fx.set).unwrap_err();
    assert!(unavailable.contains("characters") && unavailable.contains("absent"));
    let custom = format!("{cast},campaign_hud=aa,campaign_vehicles=aa,campaign_gameplay=aa");
    let campaign = target_of(&custom, &l, &fx.set).unwrap();
    assert_eq!(
        campaign,
        format!("{},characters=aa,campaign_hud=aa,campaign_vehicles=aa,physics=bb", mixed("aa", "bb", "aa", "bb", "aa", "bb")),
        "the match's one physics is not the campaign's gameplay"
    );
    assert_eq!(target_of(&campaign, &l, &fx.set).unwrap(), campaign);
    l.cache_type = map::CacheType::Multiplayer;
    assert_eq!(target_of(&cast, &l, &fx.set).unwrap(), target_of(MIXED, &l, &fx.set).unwrap());
    assert_eq!(target_of(&custom, &l, &fx.set).unwrap(), target_of(MIXED, &l, &fx.set).unwrap());
    assert_eq!(target_of("bb", &l, &fx.set).unwrap(), "bb");
}

#[test]
fn level_sandbox_mix_has_its_own_image_id_and_builds_each_axis_from_its_sandbox() {
    let fx = fixture("mixbuild");
    let id = |sandbox: &str| {
        let l = level_ref(&fx.root, "a10").unwrap();
        let target = target_of(sandbox, &l, &fx.set).unwrap();
        let inputs = built_inputs(&fx.root, &fx.set, &l, &target).unwrap();
        assert_eq!(inputs.sandbox, target);
        built_id(&l, inputs, &[])
    };
    let (mixed_id, other) = (id(MIXED), id(&mixed("native", "aa", "native", "native", "native", "native")));
    assert_ne!(mixed_id, other);
    assert_ne!(mixed_id, id("bb"));
    assert_ne!(mixed_id, id("aa"));
    // The fixture's roles are unprefixed, so they are the bipeds' axis's
    // (aa here): the level's Halo 1 weapons become aa's. The HUD is bb's and
    // the health model Halo 1's (gameplay bb).
    let sandbox = mixed("bb", "bb", "bb", "aa", "bb", "bb");
    let a = fx.assemble("a10", &sandbox).unwrap();
    assert!(a.built);
    // A multiplayer mix takes the character axis from its biped sandbox.
    assert_eq!(a.sandbox, format!("{sandbox},characters=aa"));
    let e = a.entry.clone().unwrap();
    assert_eq!((e.health.as_str(), e.hud.as_str()), ("halo1", "halo1"));
    let n = names(&fx.map(&a));
    for want in ["a\\smg", "a\\car", "a\\elite"] {
        assert!(n.contains(want), "{want} in {n:?}");
    }
    for gone in ["b\\hog", "b\\elite"] {
        assert!(!n.contains(gone), "{gone} still in {n:?}");
    }
    assert!(!fx.assemble("a10", &sandbox).unwrap().built);
    // Halo 2's health model with the same rows: gameplay aa.
    let b = fx.assemble("a10", &mixed("bb", "bb", "bb", "aa", "aa", "bb")).unwrap();
    assert_eq!(b.entry.unwrap().health, "halo2");
}

#[test]
fn level_sandbox_multiplayer_build_uses_a_campaign_only_hud() {
    let mut fx = fixture("campaign_only_hud");
    let donor = k("bipd", r"b\solo");
    let hud = k("nhdt", r"b\solo_hud");
    let def = def_of(donor.group).unwrap();
    let mut unit = default_record(def);
    unit.set(
        "unit.hud_interfaces",
        block(def, "unit.hud_interfaces", 1, |_, r| r.set("hud_interface", as_ref(&hud)).unwrap()),
    )
    .unwrap();
    let mut repo = TagRepo::open(&fx.root).unwrap();
    repo.put(&tag_of(&donor, &unit)).unwrap();
    repo.put(&tag_of(&hud, &default_record(def_of(hud.group).unwrap()))).unwrap();

    let bb = BB.replace(r"b\mp'", r"b\missing'").replace(r"b\camp'", r"b\solo'");
    fx.set = resolve(
        vec![Sandbox::parse("aa", AA).unwrap(), Sandbox::parse("bb", &bb).unwrap()],
        &keys(&fx.root),
    )
    .unwrap();
    assert!(fx.set.get("bb").is_none());
    let levels = SandboxLevels::new(fx.root.clone(), fx.images.clone(), fx.set.clone(), Vec::<crate::Loaded>::new());
    let bb = levels.offered().into_iter().find(|s| s.id == "bb").unwrap();
    assert!(bb.campaign_player && !bb.multiplayer_player);
    let sandbox = mixed("bb", "aa", "aa", "aa", "aa", "aa");
    let built = fx.assemble("a10", &sandbox).unwrap();
    let mut map = fx.map(&built);
    assert_eq!(representations(&mut map)[2].0.as_deref(), Some(r"a\mp"));
    assert!(names(&map).contains(r"b\solo_hud"));
    assert!(!fx.assemble("a10", &sandbox).unwrap().built);
}

/// Halo 3's Guardian built from the machine's own tag store, under Halo 2's
/// sandbox, as Studio's Open level and the game build it. Reads the real
/// store (`H2_DATA`, else the app data folder), so it is ignored in a
/// plain run: `cargo xtask test -p workspace -- --ignored halo3_guardian`.
#[test]
#[ignore = "reads the machine's real tag store"]
fn halo3_guardian_builds_from_the_real_store() {
    let store = content::store::tags_root(&content::store::default_data_root());
    if !store.join("halo3").join("levels").join("guardian.toml").is_file() {
        eprintln!("no imported Halo 3 Guardian at {}; nothing to check", store.display());
        return;
    }
    let dirs = crate::sandbox::checkout_dirs(&std::env::current_dir().unwrap()).expect("a checkout");
    let set = crate::sandbox::resolve_in(crate::sandbox::read_dirs(&dirs).unwrap(), &store).unwrap();
    let level = level_ref(&store, "halo3/guardian").unwrap();
    let sheet = TagKey::new(FourCC(*b"matg"), h1_convert::materials::sheet::PATH);
    let mut repo = tags::repo::TagRepo::open(&store).unwrap();
    let mut view = level_store::View::new(&mut repo, &level.variants);
    let read = tags::repo::TagSource::read(&mut view, &sheet).unwrap();
    assert!(read.is_some(), "the level's own reads miss {sheet}: variant {:?}", level.variants.get(&sheet));
    let target = target_of(vfs::level_map::NATIVE, &level, &set).unwrap();
    if let Err(e) = build_file(&store, &set, &level, &target) {
        panic!("halo3/guardian under {target}: {e}");
    }
}

/// Check the HUD's actual list, since a lookup over the entire locale
/// can succeed on a key outside its range. Use each installed fixture.
#[test]
#[ignore = "reads the machine's real tag store"]
fn imported_levels_resolve_halo2_hud_prompts() {
    use tags::localization::{Language, Localization, StringId};

    let store = content::store::tags_root(&content::store::default_data_root());
    let dirs =
        crate::sandbox::checkout_dirs(&std::env::current_dir().unwrap()).expect("a checkout");
    let set =
        crate::sandbox::resolve_in(crate::sandbox::read_dirs(&dirs).unwrap(), &store).unwrap();
    for (game, stem) in [("halo3", "guardian"), ("halo1", "bloodgulch")] {
        if !store
            .join(game)
            .join("levels")
            .join(format!("{stem}.toml"))
            .is_file()
        {
            eprintln!("skipping {stem}, absent from {}", store.display());
            continue;
        }
        let level = level_ref(&store, &format!("{game}/{stem}")).unwrap();
        let image = build_file(&store, &set, &level, "halo2").unwrap();
        let mut map = Map::from_reader(Cursor::new(image.bytes)).unwrap();
        let text = Localization::read(&mut map).unwrap();
        let hud = map
            .read_tag_bytes(map::TagQuery::NameInGroup(
                r"ui\hud\default",
                FourCC(*b"hudg"),
            ))
            .unwrap();
        let list = text
            .unic(&mut map, map::TagId(tags::bytes::u32_at(&hud, 0x3fc)))
            .unwrap();
        for (group, path, offset) in [
            (*b"weap", r"objects\weapons\rifle\smg\smg", 0xcc),
            (*b"vehi", r"objects\vehicles\warthog\warthog", 0x21c),
        ] {
            let object = map
                .read_tag_bytes(map::TagQuery::NameInGroup(path, FourCC(group)))
                .unwrap();
            let key = StringId(tags::bytes::u32_at(&object, offset));
            assert!(
                text.text_in(&list, key, Language::English)
                    .unwrap()
                    .is_some_and(|s| !s.is_empty()),
                "{stem}: no HUD text for {path} key {key:?}",
            );
        }
    }
}

#[test]
fn foreign_copies_are_selected_by_tag_and_mode() {
    use level_store::key::Game;
    let root = temp("foreign-variants");
    tags::repo::TagRepo::create(&root).unwrap();
    let dir = root.join("halo3");
    std::fs::create_dir_all(dir.join("levels")).unwrap();
    let graph = k("jmad", r"halo3\objects\graph");
    let shader = k("rmsh", r"halo3\objects\shader");
    let bsp = k("sbsp", r"halo3\levels\a");
    let mut index = String::new();
    for key in [&graph, &shader, &bsp] {
        index.push_str(&format!("{}\t{}\t{}\tdisc\tfirst\t1\t-\n", key.group, key.path, "0".repeat(64)));
    }
    std::fs::write(dir.join("index"), index).unwrap();
    for (stem, kind, copies) in [
        ("one", "multiplayer", vec![(&graph, "aaaaaaaaaaaa"), (&bsp, "bbbbbbbbbbbb")]),
        ("two", "multiplayer", vec![(&shader, "cccccccccccc")]),
        ("three", "campaign", vec![(&graph, "dddddddddddd")]),
    ] {
        let mut text = format!(
            "stem = '{stem}'\nkind = '{kind}'\nsource = 'disc'\nsandbox = 'halo3'\n\
             scenario = 'scnr:halo3\\levels\\{stem}'\n\n[variants]\n"
        );
        for (key, hash) in copies {
            text.push_str(&format!("'{}:{}' = '{hash}'\n", key.group, key.path));
        }
        std::fs::write(dir.join("levels").join(format!("{stem}.toml")), text).unwrap();
    }
    let get = |mode, own: &BTreeMap<_, _>| sandbox_variants(&root, Game::Halo3, None, mode, own).unwrap();
    let got = get(CacheType::Multiplayer, &Default::default());
    assert_eq!(got[&graph], "aaaaaaaaaaaa");
    assert_eq!(got[&shader], "cccccccccccc");
    assert!(!got.contains_key(&bsp));
    let own = [(shader.clone(), "own".to_owned())].into_iter().collect();
    let got = get(CacheType::Campaign, &own);
    assert_eq!(got[&graph], "dddddddddddd");
    assert!(!got.contains_key(&shader));
}

#[test]
fn same_game_sandbox_reads_the_current_vehicle_shader_without_overriding_local_choices() {
    use level_store::key::Game;
    use tags::repo::{TagSource, store::Stored};
    let root = temp("same-game-shaders");
    let mut repo = TagRepo::create(&root).unwrap();
    let dir = root.join("halo3");
    std::fs::create_dir_all(dir.join("levels")).unwrap();
    let shader = k("rmsh", r"halo3\objects\vehicles\test\wheel@none");
    let make = |size: u32| {
        let mut t = plain(&shader, &[]);
        let Body::Tree(tree) = &mut t.body else { unreachable!() };
        tree.nodes[0].size = size;
        tree.nodes[0].bytes.resize(size as usize, 0);
        t
    };
    repo.put(&make(512)).unwrap();
    let Stored::Variant(new) = repo.put(&make(2144)).unwrap() else { panic!("expected a variant") };
    let line = |v, hash: &str| format!("rmsh\t{}\t{}\tdisc\tdrive\t{v}\t{hash}\n", shader.path, "0".repeat(64));
    let mut index = line(27, "-") + &line(146, &new);
    std::fs::write(dir.join("index"), &index).unwrap();
    let mut entry = level_store::LevelEntry {
        stem: "drive".into(),
        kind: level_store::LevelKind::Multiplayer,
        source: level_store::SourceKind::Disc,
        sandbox: "halo3".into(),
        scenario: k("scnr", r"halo3\levels\drive"),
        variants: BTreeMap::from([(shader.clone(), new.clone())]),
        info: Default::default(),
    };
    std::fs::write(dir.join("levels/drive.toml"), entry.to_toml()).unwrap();
    entry.stem = "walk".into();
    entry.scenario = k("scnr", r"halo3\levels\walk");
    entry.variants.clear();
    std::fs::write(dir.join("levels/walk.toml"), entry.to_toml()).unwrap();
    let extra = |game, local: &BTreeMap<_, _>| {
        sandbox_variants(&root, Game::Halo3, game, CacheType::Multiplayer, local).unwrap()
    };
    let selected = extra(Some(Game::Halo3), &entry.variants);
    let mut view = level_store::View::new(&mut repo, &selected);
    let tag = view.read(&shader).unwrap().unwrap();
    assert_eq!(tag.tree().unwrap().nodes[0].bytes.len(), 2144);
    entry.variants.insert(shader.clone(), "local".into());
    assert!(extra(Some(Game::Halo3), &entry.variants).is_empty());
    // When the primary is also current, an implicit local choice is valid
    // even if a different variant wins the vote on foreign levels.
    index.push_str(&line(146, "-"));
    std::fs::write(dir.join("index"), index).unwrap();
    assert!(extra(Some(Game::Halo3), &BTreeMap::new()).is_empty());
    assert_eq!(extra(None, &BTreeMap::new())[&shader], new);
}

#[test]
fn mixed_sandbox_revisions_follow_store_order_once_per_game() {
    use level_store::key::Game::{Halo1, Halo3};
    use map::CacheType::Multiplayer;

    let root = temp("mixed-revisions");
    for (game, rev) in [(Halo1, "one"), (Halo3, "three")] {
        let dir = root.join(game.dir());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("revision"), rev).unwrap();
    }
    let retail = level_of(Multiplayer, None);
    let imported = level_of(Multiplayer, Some(Halo3));
    assert_eq!(revision_of(&root, &retail, &[]), "");
    assert_eq!(revision_of(&root, &imported, &[]), "three");
    assert_eq!(revision_of(&root, &retail, &[Halo3, Halo1]), "one+three");
    assert_eq!(revision_of(&root, &imported, &[Halo3, Halo1]), "one+three");
    std::fs::remove_dir_all(root).unwrap();
}

fn level_of(cache_type: map::CacheType, game: Option<level_store::key::Game>) -> LevelRef {
    let mut level = level_of_stem("b40", cache_type);
    level.halo1 = game.map(|_| "halo1".into());
    level.game = game;
    level
}

/// Both b40 and a rebuilt Cairo Station can exceed the retail campaign
/// file size. The builder and the package pass use their actual slot limit.
#[test]
fn store_campaign_levels_use_the_native_campaign_limit() {
    use map::CacheType::{Campaign, Multiplayer};
    // Slot views are on until the boot says otherwise (`set_slot_views`),
    // as `map-copy.alias` is: the campaign row is the view's 1,000 MiB.
    let native = u64::from(map::writer::VIEW_STORE_CAMPAIGN_FILE_LIMIT);
    let retail = map::writer::cache_size_limit(Campaign).unwrap();
    assert!(native > u64::from(map::writer::NATIVE_STORE_CAMPAIGN_FILE_LIMIT));
    assert_eq!(retail, 280 << 20);
    let h1 = Some(level_store::key::Game::Halo1);
    assert_eq!(file_size_limit(&level_of(Campaign, h1)), Some(native));
    // A store multiplayer level is served from slot 3, grown for it.
    let store_mp = Some(u64::from(map::writer::NATIVE_STORE_MULTIPLAYER_FILE_LIMIT));
    assert_eq!(file_size_limit(&level_of(Multiplayer, h1)), store_mp);
    assert_eq!(file_size_limit(&level_of(Multiplayer, Some(level_store::key::Game::Halo3))), store_mp);
    // A retail Halo 2 level built under another game's sandbox (Zanzibar
    // under halo3) is served from the same grown slot.
    assert_eq!(file_size_limit(&level_of(Multiplayer, None)), store_mp);
    assert!(store_mp > Some(u64::from(map::writer::NATIVE_MULTIPLAYER_FILE_LIMIT)));
    let cairo = level_of_stem("01b_spacestation", Campaign);
    assert_eq!(file_size_limit(&cairo), Some(native));
    assert_eq!(file_size_limit(&level_of(map::CacheType::MainMenu, None)), None);
    assert_eq!(file_size_limit(&level_of(map::CacheType::Shared, None)), None);
    assert_eq!(file_size_limit(&level_of(Campaign, Some(level_store::key::Game::Halo3))), Some(native));
}

/// A retail Halo 2 level's `sbsp` lost the block holding its collision BSP
/// in the store; built from loose tags it would give the game a null
/// structure BSP pointer. The build refuses it by name.
#[test]
fn a_retail_level_with_a_lossy_tag_is_refused_by_name() {
    let exact = plain(&k("weap", "a\\smg"), &[]);
    use crate::level_sandbox::refuse_lossy;
    assert!(refuse_lossy(std::slice::from_ref(&exact)).is_ok());
    let mut bsp = plain(&k("sbsp", "levels\\lockout\\lockout"), &[]);
    let Body::Tree(tree) = &mut bsp.body else { unreachable!() };
    tree.losses.push("block +0x14 (1 elements) left empty".into());
    let why = refuse_lossy(&[exact, bsp]).unwrap_err();
    assert!(why.contains("levels\\lockout\\lockout.sbsp"), "{why}");
    assert!(why.contains("left empty"), "{why}");
    assert!(why.starts_with("1 of its tags"), "{why}");
}

/// Re-read every structure descriptor through the public map reader so a
/// successfully written file with missing region data fails here too.
#[test]
#[ignore = "reads the multiplayer exports under H2_DATA"]
fn multiplayer_exports_rebuild_with_all_structure_pairs() {
    check_structure_pairs(CacheType::Multiplayer);
}

#[test]
#[ignore = "reads the campaign exports under H2_DATA"]
fn campaign_exports_rebuild_with_all_structure_pairs() {
    check_structure_pairs(CacheType::Campaign);
}

fn check_structure_pairs(kind: CacheType) {
    let store = content::store::tags_root(&content::store::default_data_root());
    let repo = TagRepo::open(&store).unwrap();
    let dirs = crate::sandbox::checkout_dirs(&std::env::current_dir().unwrap()).unwrap();
    let set = crate::sandbox::resolve_in(crate::sandbox::read_dirs(&dirs).unwrap(), &store).unwrap();
    let mut checked = 0;
    let mut failures = Vec::new();
    for stem in repo.maps().unwrap() {
        let m = repo.manifest(&stem).unwrap();
        if m.cache_type() != kind {
            continue;
        }
        let level = level_ref(&store, &stem).unwrap();
        let target = target_of(NATIVE, &level, &set).unwrap();
        let image = match build_file(&store, &set, &level, &target) {
            Ok(image) => image,
            Err(why) => {
                failures.push(why);
                continue;
            }
        };
        let mut map = Map::from_reader(Cursor::new(image.bytes)).unwrap_or_else(|e| panic!("{stem}: {e}"));
        assert_eq!(map.scenario().unwrap().name.as_ref(), Some(&level.scenario.path), "{stem}");
        assert_eq!(map.globals().unwrap().name.as_ref(), Some(&level.globals.path), "{stem}");
        let lights: Vec<_> = map.tags().iter()
            .filter(|t| t.group == FourCC(*b"ltmp") && t.location.is_some())
            .map(|t| t.id).collect();
        for id in lights {
            tags::structure::Lightmap::read(&mut map, id)
                .unwrap_or_else(|e| panic!("{stem} lightmap {id:?}: {e}"));
        }
        for group in [FourCC(*b"sbsp"), FourCC(*b"ltmp")] {
            let exported = m.tags.iter().filter(|(k, _)| k.group == group).count();
            let built = map.tags().iter().filter(|t| t.group == group && t.location.is_some()).count();
            assert!(built > 0 && built == exported, "{stem} {group}: {built} of {exported}");
        }
        checked += 1;
    }
    assert!(failures.is_empty(), "{checked} built, failures\n{}", failures.join("\n"));
    assert!(checked > 0, "no {kind:?} manifests at {}", store.display());
}

/// Joined layouts put pressure on both the tag arena and the on-disk slot.
/// Exercise the real sandbox closure, including campaign sounds and bitmaps.
#[test]
#[ignore = "reads Sierra 117, Floodgate and Tsavo Highway exports under H2_DATA"]
fn disc_joined_campaign_images_fit_their_slots() {
    let store = content::store::tags_root(&content::store::default_data_root());
    let dirs = crate::sandbox::checkout_dirs(&std::env::current_dir().unwrap()).unwrap();
    let set = crate::sandbox::resolve_in(crate::sandbox::read_dirs(&dirs).unwrap(), &store).unwrap();
    let mut failures = Vec::new();
    for stem in ["halo3/010_jungle", "halo3/050_floodvoi", "halo3/030_outskirts"] {
        let level = level_ref(&store, stem).unwrap();
        assert_eq!(level.cache_type, CacheType::Campaign);
        for sandbox in ["halo3", "halo1", "halo2"] {
            let image = match build_file(&store, &set, &level, sandbox) {
                Ok(image) => image,
                Err(why) => {
                    failures.push(why);
                    continue;
                }
            };
            let size = image.bytes.len() as u64;
            assert!(size <= file_size_limit(&level).unwrap());
            assert!(image.memory <= map::writer::max_metadata_size(level.cache_type).unwrap());
            let map = Map::from_reader(Cursor::new(image.bytes)).unwrap();
            assert_eq!(map.header().cache_type, level.cache_type);
            assert_eq!(map.scenario().unwrap().name.as_ref(), Some(&level.scenario.path));
            eprintln!("{stem} {sandbox} file {size} metadata {}", image.memory);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn level_sandbox_multiplayer_variant_pins_the_cast_without_changing_the_base() {
    use crate::tests::{ADD_C, ADD_C_FILE, C, pkg};
    use map::build::{Block, TagPayload, TagSet};
    use std::io::Read;
    use tags::repo::TagFormat;
    use vfs::level_map::{LevelBuilds as _, Mix};

    let fx = fixture("kit-cast");
    // No scenario or player reference reaches this unit.
    let unit = k("bipd", r"b\kit");
    let mut tag = plain(&unit, &[&k("mode", r"b\fpelite")]);
    let Body::Tree(tree) = &mut tag.body else {
        unreachable!()
    };
    tree.format = TagFormat::Halo1;
    TagRepo::open(&fx.root).unwrap().put(&tag).unwrap();
    let bb = BB.replace(r"b\elite", &unit.path);
    let set = resolve(
        vec![
            Sandbox::parse("aa.sandbox.yaml", AA).unwrap(),
            Sandbox::parse("bb.sandbox.yaml", &bb).unwrap(),
        ],
        &keys(&fx.root),
    )
    .unwrap();
    let package = pkg(
        "one",
        &[],
        &[("tag", ADD_C_FILE, Some(C), r#"["halo1_mix"]"#)],
        &[(ADD_C_FILE, ADD_C.as_bytes())],
    );
    let told = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = Arc::clone(&told);
    let mut levels = SandboxLevels::new(fx.root.clone(), fx.images.clone(), set, vec![package])
        .on_served(Arc::new(move |name, _, e| {
            log.lock()
                .unwrap()
                .push((name.to_owned(), e.unwrap().clone()));
        }));
    let mut mix = Mix::uniform("aa");
    mix.multiplayer_characters = Some("bb".into());
    let sandbox = mix.id();
    let key = "kit-v1:alias";
    let id = levels.variant_id("mix", &sandbox, key).unwrap();
    assert_ne!(id, levels.id("mix", &sandbox).unwrap().unwrap());
    assert_ne!(
        id,
        levels.variant_id("mix", &sandbox, "kit-v2:alias").unwrap()
    );
    assert_ne!(
        id,
        levels.variant_id("mix", &sandbox, "kit-v1:other").unwrap()
    );
    assert_ne!(id, levels.variant_id("mix", "aa", key).unwrap());
    mix.characters = "bb".into();
    assert_eq!(id, levels.variant_id("mix", &mix.id(), key).unwrap());

    let mut worker = levels.variant_worker();
    let first = worker
        .variant_image("mix", &sandbox, key, "alias", |bytes, path| {
            assert_eq!(path, unit.path);
            let mut map = Map::from_reader(Cursor::new(bytes.to_vec())).unwrap();
            let tags = names(&map);
            for name in [&unit.path[..], r"b\fpelite", C] {
                assert!(tags.contains(name), "missing {name} from {tags:?}");
            }
            let mut set = TagSet::from_map(&mut map).unwrap();
            set.add_group(FourCC(*b"char"), None, None);
            set.relocate_groups = true;
            set.add_tag(
                FourCC(*b"char"),
                r"extra\actor",
                TagPayload::Built(Block::zeroed(0x40)),
            )
            .unwrap();
            Ok(set.build().unwrap().0)
        })
        .unwrap();
    assert_eq!(first.id, id);
    assert!(told.lock().unwrap().is_empty());
    let opened = levels
        .variant_image("mix", &sandbox, key, "alias", |_, _| panic!("cache miss"))
        .unwrap();
    assert_eq!(opened.id, id);
    let (_, mut file) =
        crate::level::open_image(&fx.images, &fx.root.join("raw"), &id.parse().unwrap()).unwrap();
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).unwrap();
    let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
    assert_eq!(map.header().name, "alias");
    map.validate_checksum().unwrap();
    assert!(names(&map).contains(r"extra\actor"));
    let datum = map
        .tag(map::TagQuery::NameInGroup(&unit.path, unit.group))
        .unwrap()
        .id;
    let reports = told.lock().unwrap();
    assert_eq!(reports.len(), 1);
    let (name, entry) = &reports[0];
    assert_eq!(name, "alias");
    assert_eq!(entry.level, "alias");
    assert_eq!(entry.format_table().unwrap().of(datum.0), TagFormat::Halo1);
    assert_eq!(entry.map_items.as_ref().unwrap().packages, ["one"]);
    drop(reports);
    assert!(
        levels
            .variant_image("mix", &sandbox, key, "other", |_, _| panic!())
            .is_err()
    );
}
