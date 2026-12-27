use super::*;

const LAMP: &str = r"ligh:lights\lamp";
const TORCH: &str = r"ligh:lights\torch";
const NEW: &str = r"ligh:lights\new";

fn at(kind: &str) -> usize {
    shape_at(kind).unwrap()
}

fn put(e: &mut Element, offset: usize, bytes: &[u8]) {
    e.bytes[offset..offset + bytes.len()].copy_from_slice(bytes);
}

fn element(kind: &str) -> Element {
    let mut e = Element {
        bytes: vec![0; shapes()[at(kind)].stride as usize],
        ..Element::default()
    };
    if shapes()[at(kind)]
        .kind
        .is_some_and(|k| layout::block(k).field("name index").is_some())
    {
        put(&mut e, 2, &(-1i16).to_le_bytes());
    }
    e
}

fn placed(kind: &str, palette: i16, x: f32) -> Element {
    let mut e = element(kind);
    put(&mut e, 0, &palette.to_le_bytes());
    put(&mut e, 8, &x.to_le_bytes());
    e
}

fn name(text: &str, ty: i16, place: i16) -> Vec<u8> {
    let mut e = BLANK_NAME.to_vec();
    e[..text.len()].copy_from_slice(text.as_bytes());
    e[0x20..0x22].copy_from_slice(&ty.to_le_bytes());
    e[0x22..0x24].copy_from_slice(&place.to_le_bytes());
    e
}

/// An invented level: three lights of two tags, two machines, one of them
/// named, two pieces of scenery, the second with an inner list, a device
/// group, a trigger volume and an item on a spawn.
fn level() -> Level {
    let mut l = Level {
        names: vec![name("door", 7, 1)],
        blocks: vec![Rows::default(); shapes().len()],
    };
    let lights = (0..3)
        .map(|i| placed("light_fixtures", i % 2, f32::from(i)))
        .collect();
    l.blocks[at("light_fixtures")] =
        Rows::shipped(lights, vec![Some(LAMP.into()), Some(TORCH.into())]);
    let mut machines = vec![placed("machines", 0, 1.0), placed("machines", 0, 2.0)];
    put(&mut machines[1], 2, &0i16.to_le_bytes());
    for m in &mut machines {
        put(m, 0x34, &(-1i16).to_le_bytes());
        put(m, 0x36, &(-1i16).to_le_bytes());
    }
    l.blocks[at("machines")] = Rows::shipped(machines, vec![Some(r"mach:doors\door".into())]);
    let mut scenery = vec![placed("scenery", 0, 0.0), placed("scenery", 0, 5.0)];
    scenery[1].lists.insert(0x50, 1);
    l.blocks[at("scenery")] = Rows::shipped(scenery, vec![Some(r"scen:rocks\rock".into())]);
    l.blocks[at("device_groups")] = Rows::shipped(vec![element("device_groups")], Vec::new());
    let mut volume = element("trigger_volumes");
    volume.texts.insert(0, "arena".into());
    l.blocks[at("trigger_volumes")] = Rows::shipped(vec![volume], Vec::new());
    let mut spawn = element("netgame_equipment");
    spawn.refs.insert(0x58, r"itmc:items\sword".into());
    l.blocks[at("netgame_equipment")] = Rows::shipped(vec![spawn], Vec::new());
    l
}

fn doc(source: &Level, now: &Level) -> LevelDoc {
    LevelDoc::of("example", r"scnr:scenarios\test\example", source, now, 9)
        .unwrap()
        .expect("the level changed")
}

/// The document as text, read back over the map's own level, is the level
/// it was made of.
fn round(source: &Level, now: &Level) -> LevelDoc {
    let made = doc(source, now);
    let text = made.to_toml().unwrap();
    let read = LevelDoc::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert_eq!(read, made, "{text}");
    read.check_source(source).unwrap();
    assert_eq!(read.apply(source).unwrap(), *now, "{text}");
    read
}

#[test]
fn a_level_nobody_changed_has_no_document() {
    let l = level();
    assert_eq!(LevelDoc::of("example", "scnr:x", &l, &l, 1).unwrap(), None);
}

#[test]
fn a_moved_row_is_its_number_and_the_field_that_changed() {
    let (source, mut now) = (level(), level());
    put(
        &mut now.blocks[at("light_fixtures")].elements[1],
        8,
        &7.1f32.to_le_bytes(),
    );
    let d = round(&source, &now);
    assert_eq!(d.blocks.len(), 1, "only the list that changed");
    let b = &d.blocks[0];
    assert_eq!(
        (b.kind.as_str(), b.rows, b.order.as_deref()),
        ("light_fixtures", 3, None)
    );
    assert_eq!(b.changed.len(), 1);
    assert_eq!(b.changed[0].id, "1");
    assert_eq!(
        b.changed[0].set,
        BTreeMap::from([("position".to_owned(), Val::Vec([7.1, 0.0, 0.0]))])
    );
    assert!(b.changed[0].raw.is_empty());
}

/// Removed as the editor removes (the last row takes the slot), added with
/// a palette entry of its own: the order names each row by its id, and the
/// new row names its tag by path.
#[test]
fn rows_added_and_removed_keep_their_ids_and_places() {
    let (source, mut now) = (level(), level());
    let b = &mut now.blocks[at("light_fixtures")];
    b.ids.swap_remove(0);
    b.elements.swap_remove(0);
    b.palette.push(Some(NEW.into()));
    b.ids.push(RowId::Added(4));
    b.elements.push(placed("light_fixtures", 2, 30.0));
    let d = round(&source, &now);
    let b = &d.blocks[0];
    assert_eq!(b.order.as_deref(), Some("2 1 +4"));
    assert_eq!(
        (b.listed, b.palette.as_slice()),
        (Some(2), &[NEW.to_owned()][..])
    );
    assert_eq!(b.changed.len(), 1);
    assert_eq!(b.changed[0].set["palette_index"], Val::Text(NEW.into()));
    assert_eq!(d.added().collect::<Vec<_>>(), [("light_fixtures", 4)]);
}

/// A name, a device group and an object are found by what they are, not
/// where: the text says `door`, `machines:+1` and the group's id.
#[test]
fn names_and_groups_are_said_by_name_and_id() {
    let (source, mut now) = (level(), level());
    let groups = &mut now.blocks[at("device_groups")];
    groups.ids.push(RowId::Added(1));
    groups.elements.push(element("device_groups"));
    now.names.push(name("lift", 7, 2));
    let mut lift = placed("machines", 0, 9.0);
    put(&mut lift, 2, &1i16.to_le_bytes());
    put(&mut lift, 0x34, &1i16.to_le_bytes());
    put(&mut lift, 0x36, &(-1i16).to_le_bytes());
    let machines = &mut now.blocks[at("machines")];
    machines.ids.push(RowId::Added(1));
    machines.elements.push(lift);
    let d = round(&source, &now);
    assert_eq!(
        d.named,
        [NameLine {
            at: 1,
            name: "lift".into(),
            of: Some("machines:+1".into()),
            raw: None
        }]
    );
    let row = &d
        .blocks
        .iter()
        .find(|b| b.kind == "machines")
        .unwrap()
        .changed[0];
    assert_eq!(row.set["name_index"], Val::Text("lift".into()));
    assert_eq!(row.set["power_group"], Val::Text("+1".into()));
    assert_eq!(row.set["position_group"], Val::Int(-1));
}

/// The first of a list is index 0, as a blank row has it: an added row
/// still says which tag, name and group it means.
#[test]
fn an_added_row_names_the_first_of_a_list_too() {
    let (source, mut now) = (level(), level());
    let machines = &mut now.blocks[at("machines")];
    machines.ids.push(RowId::Added(1));
    machines.elements.push(placed("machines", 0, 9.0));
    let d = round(&source, &now);
    let set = &d.blocks[0].changed[0].set;
    assert_eq!(set["palette_index"], Val::Text(r"mach:doors\door".into()));
    assert_eq!(set["power_group"], Val::Text("0".into()));
    assert_eq!(set["position_group"], Val::Text("0".into()));
}

/// Tag references, string IDs and an inner list are kept by what they
/// name, and bytes with no field as they are.
#[test]
fn references_texts_lists_and_unnamed_bytes_are_kept() {
    let (source, mut now) = (level(), level());
    let spawn = &mut now.blocks[at("netgame_equipment")].elements[0];
    spawn.refs.insert(0x58, r"itmc:items\sniper".into());
    put(spawn, 0x70, &[1, 2, 3]);
    let volumes = &mut now.blocks[at("trigger_volumes")].elements[0];
    volumes.texts.insert(0, "yard".into());
    let scenery = &mut now.blocks[at("scenery")];
    let mut copy = scenery.elements[1].clone();
    copy.texts.insert(0x34, "broken".into());
    scenery.ids.push(RowId::Added(1));
    scenery.elements.push(copy);
    // An empty reference as the disc writes one.
    let start = &mut now.blocks[at("starting_equipment")];
    let mut e = element("starting_equipment");
    put(&mut e, 0x3c, &[0xff; 8]);
    start.ids.push(RowId::Added(1));
    start.elements.push(e);
    let d = round(&source, &now);
    let row = |kind: &str| &d.blocks.iter().find(|b| b.kind == kind).unwrap().changed[0];
    assert_eq!(
        row("netgame_equipment").raw,
        BTreeMap::from([("0x70".to_owned(), "010203".to_owned())])
    );
    assert_eq!(row("trigger_volumes").set["name"], Val::Text("yard".into()));
    assert_eq!(row("scenery").like, Some(1));
    assert_eq!(row("scenery").set["variant"], Val::Text("broken".into()));
    assert_eq!(row("starting_equipment").raw["0x3c"], "ff".repeat(8));
}

/// A number with bits no decimal says stays bits.
#[test]
fn a_nan_and_a_negative_zero_keep_their_bits() {
    let (source, mut now) = (level(), level());
    let rows = &mut now.blocks[at("light_fixtures")].elements;
    put(&mut rows[0], 0x20, &0x7fc0_1234u32.to_le_bytes());
    put(&mut rows[1], 0x20, &(-0.0f32).to_le_bytes());
    let d = round(&source, &now);
    assert!(d.blocks[0].changed[0].set.is_empty() && !d.blocks[0].changed[0].raw.is_empty());
}

#[test]
fn another_map_is_refused() {
    let (source, mut now) = (level(), level());
    put(
        &mut now.blocks[at("light_fixtures")].elements[1],
        8,
        &7.0f32.to_le_bytes(),
    );
    let d = doc(&source, &now);
    let mut other = level();
    other.blocks[at("light_fixtures")].elements.pop();
    assert!(d.apply(&other).unwrap_err().contains("light_fixtures"));
    let mut moved = level();
    put(
        &mut moved.blocks[at("light_fixtures")].elements[2],
        8,
        &1.5f32.to_le_bytes(),
    );
    assert!(
        d.check_source(&moved)
            .unwrap_err()
            .contains("light_fixtures")
    );
}

#[test]
fn a_document_that_does_not_hold_together_is_refused() {
    let (source, mut now) = (level(), level());
    let b = &mut now.blocks[at("light_fixtures")];
    b.ids.push(RowId::Added(1));
    b.elements.push(placed("light_fixtures", 0, 3.0));
    let good = doc(&source, &now);
    let refused = |f: &dyn Fn(&mut LevelDoc)| {
        let mut d = good.clone();
        f(&mut d);
        LevelDoc::parse(&d.to_toml().unwrap())
            .and_then(|d| d.apply(&source))
            .unwrap_err()
    };
    assert!(refused(&|d| d.version = VERSION + 1).contains("version"));
    assert!(refused(&|d| d.blocks[0].kind = "chairs".into()).contains("chairs"));
    assert!(refused(&|d| d.blocks[0].order = Some("0-3 +1".into())).contains("order"));
    assert!(refused(&|d| d.blocks[0].order = Some("0 0 1 2 +1".into())).contains("twice"));
    assert!(refused(&|d| d.blocks[0].order = Some("0-2 +2".into())).contains("+2"));
    assert!(refused(&|d| d.blocks[0].order = Some("0-2".into())).contains("+1"));
    assert!(
        refused(&|d| {
            d.blocks[0].changed[0]
                .set
                .insert("colour".into(), Val::Int(1));
        })
        .contains("colour")
    );
    assert!(
        refused(&|d| {
            d.blocks[0].changed[0]
                .set
                .insert("palette_index".into(), Val::Text(NEW.into()));
        })
        .contains(NEW)
    );
}

/// Every field, text and list of a shape lies inside its element, and no
/// two answer to one key.
#[test]
fn the_shapes_hold_together() {
    for s in shapes() {
        let mut keys = BTreeSet::new();
        for f in s.fields {
            assert!(f.offset + f.ty.size() <= s.stride, "{} {}", s.name, f.name);
            assert!(keys.insert(key(f)), "{} {}", s.name, f.name);
        }
        for (at, name) in s.texts {
            assert!(
                at + 4 <= s.stride && keys.insert((*name).to_owned()),
                "{} {name}",
                s.name
            );
        }
        assert!(s.lists.iter().all(|at| at + 8 <= s.stride), "{}", s.name);
    }
}

/// Two builds of one map have the same things in other places of the lists.
#[test]
fn another_build_s_rows_are_named_by_this_one_s() {
    let source = level();
    let mut other = level();
    // The other build's palette is the other way round, with a spare entry.
    let lights = &mut other.blocks[at("light_fixtures")];
    lights.palette = vec![Some(TORCH.into()), Some(LAMP.into()), Some(r"ligh:lights\spare".into())];
    for (e, index) in lights.elements.iter_mut().zip([1i16, 0, 1]) {
        put(e, 0, &index.to_le_bytes());
    }
    assert_eq!(other.clone().over(&source).unwrap(), source, "nothing was changed");

    // One moved, the first gone, and one of a new thing.
    let lights = &mut other.blocks[at("light_fixtures")];
    lights.elements.remove(0);
    put(&mut lights.elements[0], 8, &40f32.to_le_bytes());
    lights.palette.push(Some(NEW.into()));
    lights.elements.push(placed("light_fixtures", 3, 50.0));
    lights.ids.push(RowId::Source(3));
    lights.ids.remove(0);
    let now = other.over(&source).unwrap();
    let rows = &now.blocks[at("light_fixtures")];
    assert_eq!(rows.palette, [Some(LAMP.into()), Some(TORCH.into()), Some(NEW.into())], "no spare entry");
    let d = round(&source, &now);
    assert_eq!(d.blocks.len(), 1);
    assert_eq!(d.blocks[0].palette, [NEW]);
    let places: Vec<f32> = rows.elements.iter().map(|e| f32::from_le_bytes(e.bytes[8..12].try_into().unwrap())).collect();
    assert_eq!(places, [40.0, 2.0, 50.0], "in the order the other build has them");
}

#[test]
fn an_inner_list_stays_with_its_row() {
    let source = level();
    let mut other = level();
    // The rock with the list is first now.
    let scenery = &mut other.blocks[at("scenery")];
    scenery.elements.swap(0, 1);
    scenery.elements[0].lists.insert(0x50, 0);
    let now = other.over(&source).unwrap();
    let rows = &now.blocks[at("scenery")];
    assert_eq!(rows.ids, [RowId::Source(1), RowId::Source(0)]);
    assert_eq!(rows.elements[0].lists[&0x50], 1);
    round(&source, &now);

    let mut lost = level();
    lost.blocks[at("scenery")].elements[0].lists.insert(0x50, 7);
    assert!(lost.over(&source).unwrap_err().contains("pathfinding"));
}

#[test]
fn the_flags_areas_are_said_by_row() {
    let source = level();
    let mut now = source.clone();
    let flags = &mut now.blocks[at("netgame_flags")];
    flags.ids = vec![RowId::Added(4), RowId::Added(7)];
    flags.elements = vec![element("netgame_flags"); 2];
    let mut made = doc(&source, &now);
    assert_eq!(made.flag_areas(&now).unwrap(), [], "the map's own");
    let area = |flag: &str| AreaDoc {
        flag: flag.into(),
        area: "sphere 2".into(),
    };
    let off = AreaDoc { flag: "+4".into(), area: NO_AREA.into() };
    made.areas = vec![area("+7"), off.clone()];
    let read = LevelDoc::parse(&made.to_toml().unwrap()).unwrap();
    assert_eq!(read, made);
    let level = read.apply(&source).unwrap();
    assert_eq!(read.flag_areas(&level).unwrap(), [(1, Some("sphere 2")), (0, None)]);

    made.areas = vec![area("3")];
    assert!(made.flag_areas(&now).is_err(), "no such flag");
    made.areas = vec![area("+7"), area("+7")];
    let why = LevelDoc::parse(&made.to_toml().unwrap()).unwrap_err();
    assert!(why.contains("two areas"), "{why}");
    // One taken off the map's own flag is something to say.
    let mut none = LevelDoc::blank("example", "scnr:a", 0);
    assert!(none.is_empty());
    none.areas = vec![off];
    assert!(!none.is_empty());
}
