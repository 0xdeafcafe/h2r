use super::*;

const SWORD: &str = r"weap:weapons\sword";
const BRUTE: &str = r"char:objects\brute";
const GRUNT: &str = r"char:objects\grunt";

fn at(name: &str) -> usize {
    named(lists(), name).unwrap().0
}

fn put(row: &mut Row, offset: usize, bytes: &[u8]) {
    row.element.bytes[offset..offset + bytes.len()].copy_from_slice(bytes);
}

/// A row called `name`, its indices naming nothing.
fn row(list: &List, id: RowId, name: &str) -> Row {
    let mut out = list.blank(id);
    for f in list.shape.fields.iter().filter(|f| f.ty == FieldType::I16) {
        put(&mut out, f.offset as usize, &(-1i16).to_le_bytes());
    }
    if !name.is_empty() {
        out.element.texts.insert(0, name.to_owned());
    }
    out
}

/// An invented level: a group, two squads (the first of two starting
/// locations), a zone of one area and two positions, and an order whose goal
/// is the area, and an AI trigger with one condition.
fn level() -> Encounters {
    let all = lists();
    let (squads, zones, orders) = (&all[at("squads")], &all[at("zones")], &all[at("orders")]);
    let source = |list: &List, n: u32, name: &str| row(list, RowId::Source(n), name);
    let mut first = source(squads, 0, "grunts");
    put(&mut first, 0x36, &0i16.to_le_bytes());
    first.nested[0] = vec![
        source(&squads.nested[0], 0, "door"),
        source(&squads.nested[0], 1, ""),
    ];
    put(&mut first.nested[0][1], 0x4, &2.5f32.to_le_bytes());
    let mut zone = source(zones, 0, "yard");
    zone.nested[0] = vec![
        source(&zones.nested[0], 0, ""),
        source(&zones.nested[0], 1, ""),
    ];
    put(&mut zone.nested[0][1], 0x0, &4.0f32.to_le_bytes());
    zone.nested[1] = vec![source(&zones.nested[1], 0, "front")];
    let mut order = source(orders, 0, "advance");
    order.nested[0] = vec![source(&orders.nested[0], 0, "")];
    let triggers = &all[at("triggers")];
    let mut trigger = source(triggers, 0, "seen");
    trigger.nested[0] = vec![source(&triggers.nested[0], 0, "")];
    trigger.nested[0][0].element.texts.insert(0x10, "hold_line".into());
    Encounters {
        characters: vec![Some(GRUNT.into())],
        lists: vec![
            vec![source(&all[0], 0, "assault")],
            vec![first, source(squads, 1, "elites")],
            vec![zone],
            vec![order],
            vec![trigger],
        ],
    }
}

const WEAPONS: [Option<String>; 2] = [None, None];

fn round(source: &Encounters, now: &Encounters) -> LevelDoc {
    let mut weapons = WEAPONS;
    weapons[1] = Some(SWORD.into());
    let names = Palettes {
        characters: &[],
        weapons: &weapons,
        vehicles: &[],
    };
    let mut made = LevelDoc::blank("example", r"scnr:scenarios\test\example", 0);
    assert!(made.is_empty());
    made.encounters = EncountersDoc::of(source, now, names).unwrap();
    assert!(!made.is_empty());
    let text = made.to_toml().unwrap();
    let read = LevelDoc::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert_eq!(read, made, "{text}");
    let doc = read.encounters.as_ref().unwrap();
    doc.check_source(source).unwrap();
    assert_eq!(doc.apply(source, names).unwrap(), *now, "{text}");
    read
}

#[test]
fn the_maps_own_encounters_say_nothing() {
    let names = Palettes {
        characters: &[],
        weapons: &[],
        vehicles: &[],
    };
    assert_eq!(EncountersDoc::of(&level(), &level(), names).unwrap(), None);
}

#[test]
fn a_triggers_script_reads_back_and_only_then_is_a_trigger_in_the_hash() {
    let source = level();
    let mut now = source.clone();
    now.lists[at("triggers")][0].nested[0][0].element.texts.insert(0x10, "fall_back".into());
    let doc = round(&source, &now).encounters.unwrap();
    let mut other = source.clone();
    other.lists[at("triggers")][0].element.texts.insert(0, "heard".into());
    assert!(doc.check_source(&other).is_err());

    let mut named = source.clone();
    named.lists[at("squads")][1].element.texts.insert(0, "hunters".into());
    let doc = round(&source, &named).encounters.unwrap();
    doc.check_source(&other).unwrap();
}

#[test]
fn a_new_squad_with_its_starts_reads_back() {
    let (source, mut now) = (level(), level());
    now.characters.push(Some(BRUTE.into()));
    let list = &lists()[at("squads")];
    let mut squad = row(list, RowId::Added(2), "brutes");
    put(&mut squad, 0x36, &1i16.to_le_bytes());
    put(&mut squad, 0x3c, &1i16.to_le_bytes());
    squad.nested[0] = vec![row(&list.nested[0], RowId::Added(0), "")];
    put(&mut squad.nested[0][0], 0x4, &7.25f32.to_le_bytes());
    now.lists[at("squads")].push(squad);

    let doc = round(&source, &now).encounters.unwrap();
    assert_eq!(doc.characters, [BRUTE]);
    let squads = &doc.lists["squads"];
    assert_eq!(squads.order.as_deref(), Some("0-1 +2"));
    let [said] = &squads.changed[..] else {
        panic!("{squads:?}")
    };
    assert_eq!(said.set["character"], Val::Text(BRUTE.into()));
    assert_eq!(said.set["initial_weapon"], Val::Text(SWORD.into()));
    assert_eq!(said.set["name"], Val::Text("brutes".into()));
    assert!(said.lists["starts"].changed[0].set.contains_key("position"));
    assert_eq!(doc.lists.len(), 1, "what nobody touched is not said");
}

#[test]
fn starts_and_positions_go_and_the_areas_stay() {
    let (source, mut now) = (level(), level());
    now.lists[at("squads")][0].nested[0].remove(0);
    let zone = &mut now.lists[at("zones")][0];
    zone.nested[0].remove(0);
    put(&mut zone.nested[1][0], 0x3a, &1i16.to_le_bytes());
    now.lists[at("orders")][0].nested[0].clear();
    let doc = round(&source, &now).encounters.unwrap();
    assert_eq!(
        doc.lists["squads"].changed[0].lists["starts"]
            .order
            .as_deref(),
        Some("1")
    );
    assert_eq!(
        doc.lists["orders"].changed[0].lists["primary"]
            .order
            .as_deref(),
        Some("")
    );
}

#[test]
fn rows_are_matched_by_what_they_are_where_they_may_move() {
    let list = &lists()[at("squads")];
    let starts = &list.nested[0];
    let of = |x: f32| {
        let mut r = row(starts, RowId::Source(0), "");
        put(&mut r, 0x4, &x.to_le_bytes());
        r.element
    };
    let was = [of(1.0), of(2.0), of(3.0)];
    assert_eq!(
        starts.ids(&[of(2.0), of(3.0)], &was),
        [RowId::Source(1), RowId::Source(2)]
    );
    assert_eq!(
        starts.ids(&[of(1.0), of(9.0), of(3.0), of(4.0)], &was)[1..],
        [RowId::Source(1), RowId::Source(2), RowId::Added(3)]
    );
    // A squad is named by its place.
    let squads = [
        list.blank(RowId::Source(0)).element,
        row(list, RowId::Source(1), "b").element,
    ];
    assert_eq!(
        list.ids(&[squads[1].clone(), squads[1].clone()], &squads),
        [RowId::Source(0), RowId::Source(1)]
    );
}

#[test]
fn a_label_is_text_and_one_with_more_behind_it_keeps_its_bytes() {
    let list = &lists()[at("groups")];
    let mut raw = vec![0; list.shape.stride as usize];
    raw[..4].copy_from_slice(b"wave");
    let e = list.element(&raw, &|_| None);
    assert_eq!(e.texts[&0], "wave");
    assert_eq!(list.bytes(&e).unwrap(), raw);
    raw[9] = 7;
    let e = list.element(&raw, &|_| None);
    assert!(e.texts.is_empty());
    assert_eq!(list.bytes(&e).unwrap(), raw);
    let long = Element {
        texts: [(0, "x".repeat(32))].into(),
        ..e
    };
    assert!(list.bytes(&long).is_err());
}

#[test]
fn what_does_not_fit_is_refused() {
    let (source, mut now) = (level(), level());
    now.lists[at("squads")][1]
        .element
        .texts
        .insert(0, "knights".into());
    let doc = round(&source, &now).encounters.unwrap();
    let names = Palettes {
        characters: &[],
        weapons: &[],
        vehicles: &[],
    };
    assert!(doc.check_source(&now).is_err(), "another map's");
    let mut fewer = level();
    fewer.lists[at("squads")].pop();
    assert!(doc.apply(&fewer, names).is_err());

    let bad = |edit: &dyn Fn(&mut EncountersDoc)| {
        let mut level = LevelDoc::blank("example", "scnr:a", 0);
        let mut doc = doc.clone();
        edit(&mut doc);
        level.encounters = Some(doc);
        LevelDoc::parse(&level.to_toml().unwrap()).unwrap_err()
    };
    let squads = |doc: &EncountersDoc| doc.lists["squads"].clone();
    assert!(bad(&|d| drop(d.lists.insert("tanks".into(), squads(d)))).contains("tanks"));
    let word = |d: &mut EncountersDoc| {
        let row = &mut d.lists.get_mut("squads").unwrap().changed[0];
        row.set.insert("hat".into(), Val::Int(1));
    };
    assert!(bad(&word).contains("hat"));
    // The map's squads keep their places.
    let mut moved = doc.clone();
    moved.lists.get_mut("squads").unwrap().order = Some("1 0".into());
    assert!(moved.apply(&source, names).unwrap_err().contains("places"));
}
