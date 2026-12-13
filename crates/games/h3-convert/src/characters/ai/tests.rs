use super::*;
use h1_store::key::Game;
use h3_map::tag::{TagMemory, read_root};

struct Memory(Vec<u8>);

impl TagMemory for Memory {
    fn read_addr(&mut self, addr: u32, len: usize) -> h3_map::Result<Vec<u8>> {
        let start = addr as usize;
        self.0
            .get(start..start + len)
            .map(|x| x.to_vec())
            .ok_or_else(|| h3_map::Error::Invalid("test field out of bounds".into()))
    }
}

fn source(actor: u16, body: f32) -> Struct {
    let mut bytes = vec![0; 0x300];
    for (at, addr) in [(0x6c, 0x200_u32), (0x78, 0x240)] {
        bytes[at..at + 4].copy_from_slice(&1_u32.to_be_bytes());
        bytes[at + 4..at + 8].copy_from_slice(&addr.to_be_bytes());
    }
    bytes[0x200..0x204].copy_from_slice(&0x284_u32.to_be_bytes());
    bytes[0x204..0x206].copy_from_slice(&actor.to_be_bytes());
    bytes[0x214..0x218].copy_from_slice(&4_f32.to_be_bytes());
    bytes[0x244..0x248].copy_from_slice(&body.to_be_bytes());
    bytes[0x294..0x298].copy_from_slice(&2_f32.to_be_bytes());
    bytes[0x298..0x29c].copy_from_slice(&3_f32.to_be_bytes());
    let def = h3_map::def::group(FourCc::new("char").unwrap()).unwrap();
    read_root(&mut Memory(bytes), TagId::new(0, 1), 0, def).unwrap().root
}

#[test]
fn properties_translate_the_source_offsets_and_leave_empty_blocks_inherited() {
    let h2 = Defs::builtin().group(CHAR).unwrap();
    let src = source(7, 123.0);
    let mut lost = Vec::new();
    let general = properties(&src, h2.child("general").unwrap(), "general", None, &mut lost).unwrap();
    assert_eq!(general[0].at("flags"), Some(&Val::Int(4)));
    assert_eq!(general[0].at("actor_type"), Some(&Val::Int(7)));
    assert_eq!(general[0].at("scariness"), Some(&Val::Float(4.0)));
    assert!(lost.iter().any(|s| s.contains("0x280")));
    let vitality = properties(&src, h2.child("vitality").unwrap(), "vitality", None, &mut lost).unwrap();
    assert_eq!(vitality[0].at("body"), Some(&Val::Float(123.0)));
    assert_eq!(vitality[0].at("stun_time_bounds"), Some(&Val::floats(&[2.0, 3.0])));
    assert!(
        properties(&src, h2.child("look").unwrap(), "look", None, &mut lost)
            .unwrap()
            .is_empty()
    );
    let bad = source(20, f32::NAN);
    for field in ["general", "vitality"] {
        assert!(properties(&bad, h2.child(field).unwrap(), field, None, &mut lost).is_err());
    }
}

fn style_template(k: &TagKey) -> std::result::Result<LooseTag, String> {
    let d = Defs::builtin().group(CHAR).unwrap();
    let mut r = defs::default_record(d);
    link(&mut r, "style", Some(TagKey::new(FourCC(*b"styl"), r"ai\all"))).unwrap();
    link(&mut r, "major", Some(TagKey::new(CHAR, "stale"))).unwrap();
    defs::encode(d, k.clone(), &r, Region::Metadata).map_err(|e| e.to_string())
}

#[test]
fn template_must_be_the_exact_exported_halo_two_character() {
    let d = Defs::builtin().group(CHAR).unwrap();
    let k = TagKey::new(CHAR, MARINE);
    let mut t = style_template(&k).unwrap();
    assert!(template(&k, &t, d).is_ok());
    assert!(template(&TagKey::new(CHAR, ELITE), &t, d).is_err());
    let Body::Tree(tree) = &mut t.body else { unreachable!() };
    tree.format = TagFormat::Halo3;
    assert!(template(&k, &t, d).is_err());
}

#[test]
#[ignore = "reads Sierra 117 from the owner's Halo 3 disc ($H3_ISO)"]
fn disc_sierra_characters() {
    let file = std::fs::File::open(crate::tests::iso_path().expect("set H3_ISO")).unwrap();
    let mut map = h3_map::disc::open_map(std::io::BufReader::new(file), "maps/010_jungle.map").unwrap();
    let prefix = Game::Halo3.prefix();
    let mut units = BTreeSet::new();
    for &(path, _, _) in ROLES {
        let source = map.find_tag(path, FourCc::new("char").unwrap()).unwrap();
        let tag = map.read_typed(source).unwrap();
        for segment in tag.segments().unwrap() {
            assert_eq!(
                map.read_tag_addr(segment.addr, segment.bytes.len()).unwrap(),
                segment.bytes
            );
        }
        if let Some((_, unit)) = reference(&map, &tag.root, "unit", "bipd").unwrap() {
            units.insert(key(prefix, BIPD, unit));
        }
    }
    assert_eq!(units.len(), 4);
    assert!(
        sierra(&mut map, prefix, &BTreeSet::new(), &mut style_template)
            .unwrap_err()
            .to_string()
            .contains("missing converted unit")
    );
    let output = sierra(&mut map, prefix, &units, &mut style_template).unwrap();
    assert_eq!(output.tags.len(), 8);
    let get = |path| {
        let t = output.tags.iter().find(|t| t.key == key(prefix, CHAR, path)).unwrap();
        assert!(matches!(&t.body, Body::Tree(tree) if tree.format == TagFormat::Halo3));
        defs::decode(Defs::builtin().group(CHAR).unwrap(), t).unwrap()
    };
    let marine = get(MARINE);
    assert_eq!(marine.at("variants[0].string_0"), Some(&Val::text("ma1")));
    assert_eq!(marine.at("variants[0].variant_index"), Some(&Val::Int(14)));
    assert_eq!(marine.at("vitality[0].body"), Some(&Val::Float(150.0)));
    let dervish = get(r"objects\characters\dervish\ai\dervish");
    assert_eq!(dervish.at("vitality[0].shield"), Some(&Val::Float(160.0)));
    assert!(
        matches!(dervish.at("unit"), Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, BIPD, r"objects\characters\dervish\dervish_ai"))
    );
    assert!(
        matches!(get(ELITE).at("major"), Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, CHAR, MAJOR))
    );
    assert!(matches!(
        get(MAJOR).at("major"),
        Some(Val::Ref {
            target: Target::Null,
            ..
        })
    ));
    assert!(
        matches!(get(MAJOR).at("parent"), Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, CHAR, ELITE))
    );
    assert!(output.losses.iter().any(|(_, l)| l.contains("auto-resurrection")));
}

#[test]
fn encounter_character_sets_have_no_external_parent_or_promotion() {
    for roles in [ROLES, JUNGLE_ROLES] {
        let paths: BTreeSet<_> = roles.iter().map(|r| r.0).collect();
        assert_eq!(paths.len(), roles.len());
        for &(path, parent, major) in roles {
            for target in [parent, major].into_iter().flatten() {
                assert!(paths.contains(target), "{path} requires {target}");
            }
        }
    }
}

#[test]
#[ignore = "reads Sierra 117 from the owner's Halo 3 disc ($H3_ISO)"]
fn disc_sierra_jungle_walk_characters() {
    let file = std::fs::File::open(crate::tests::iso_path().expect("set H3_ISO")).unwrap();
    let mut map = h3_map::disc::open_map(std::io::BufReader::new(file), "maps/010_jungle.map").unwrap();
    let prefix = Game::Halo3.prefix();
    let mut units: BTreeSet<_> = crate::characters::JUNGLE_ACTORS
        .into_iter()
        .map(|actor| key(prefix, BIPD, actor.biped()))
        .collect();
    let output = jungle_walk(&mut map, prefix, &units, &mut |k| {
        assert!(matches!(k.path.as_str(), GENERIC | GRUNT | GRUNT_MAJOR | GRUNT_ULTRA | HEAVY
            | BRUTE | BRUTE_MAJOR | CAPTAIN));
        style_template(k)
    }).unwrap();
    assert_eq!(output.tags.len(), 12);
    let get = |path| {
        let tag = output.tags.iter().find(|t| t.key == key(prefix, CHAR, path)).unwrap();
        defs::decode(Defs::builtin().group(CHAR).unwrap(), tag).unwrap()
    };
    assert_eq!(get(HEAVY).at("variants[0].variant_index"), Some(&Val::Int(4)));
    assert_eq!(get(GRUNT).at("vitality[0].body"), Some(&Val::Float(25.0)));
    let captain = get(CAPTAIN_MAJOR);
    assert_eq!(captain.at("vitality[0].shield"), Some(&Val::Float(79.0)));
    assert!(matches!(captain.at("major"),
        Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, CHAR, CAPTAIN_ULTRA)));
    let role = get(NO_GRENADE);
    assert_eq!(role.at("variants[0].variant_index"), Some(&Val::Int(11)));
    assert!(matches!(role.at("parent"),
        Some(Val::Ref { target: Target::Key(k), .. }) if *k == key(prefix, CHAR, CAPTAIN_MAJOR)));
    assert!(matches!(role.at("vitality"), Some(Val::Block(rows)) if rows.is_empty()));
    assert!(output.losses.iter().any(|(k, loss)| {
        *k == key(prefix, CHAR, NO_GRENADE) && loss.contains("grenade restriction")
    }));
    units.remove(&key(prefix, BIPD, r"objects\characters\brute\brute"));
    let error = jungle_walk(&mut map, prefix, &units, &mut style_template).unwrap_err();
    assert!(error.to_string().contains("missing converted unit"));
}
