//! What a list of events may name on a level: the resolver of
//! `rules::events` over the open scenario (docs/formats/rules/rules-events.md,
//! "Names of the level").
//!
//! A name answers with what the running game's script finds by it, so the
//! labels are read by the census the host reads them by
//! ([`forge_doc::labelled`], [`VolumeRow`]): an object or a trigger volume by
//! the name the scenario gives it, a netgame flag by its type's own label. A
//! squad is one of the Firefight kit's slots, or one of the level's own by
//! its name, as its orders are. A name the host cannot reach is not offered,
//! and [`Resolver::why_not`] says why.

use std::collections::{BTreeMap, BTreeSet};

use forge_doc::{CENSUS_FLAG_LIMIT, FlagRow, MapRows, VolumeFault, VolumeRow, labelled};
use map::scenario_layout::flag_rules::FLAGS;
use rules::caps::ai_name_fault;
use rules::events::{Kind, Resolver, Thing};
use rules::labels::{Class, of_name};
use tags::bytes::{i16_at, u16_at};

use crate::encounters::name32;
use crate::volumes::VolumeKind;
use crate::{BlockKind, NameKind, Scenario, layout};

/// The prefix of the squads a script spawns into, `ff_slot_00` to
/// `ff_slot_15`, which the map's Firefight kit holds.
const SLOT_PREFIX: &str = "ff_slot_";
const SLOTS: u8 = 16;
/// What every squad of the kit begins with, those it keeps its characters
/// in among them.
const KIT_PREFIX: &str = "ff_";

const SPELLING: &str = "a name no script can spell, which has only letters, digits, _, - and .";
const MOVES: &str = "a trigger volume that moves with an object, and an area of an event stands still";
const SWITCH: &str = "a trigger volume that switches the level's parts, and no area";
const NO_SIZE: &str = "a trigger volume with no size, which nobody can be in";
const TAKEN: &str = "a trigger volume with the name of another thing, which a script finds first: give it its own";
const KEPT: &str = "a squad the Firefight kit keeps for itself: use ff_slot_00 to ff_slot_15";
const NO_START: &str = "a squad with no starting location, so it cannot come out: give it one";
const SQUAD_SPELLING: &str = "a squad with a name no script can spell, which is 1 to 31 plain characters";
const SQUAD_TWICE: &str = "a squad with the name of one before it, which a script finds first: give it its own";
const SQUADS: &str = "a group of squads, and an event has one squad at a time: name the squad";
const GROUP: &str = "a device group: name the door or the lift itself";

/// The names of one scenario, as it is when they are read. Read them again
/// after an edit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LevelNames {
    things: BTreeMap<String, Thing>,
    refused: BTreeMap<String, &'static str>,
    /// Those of `things` that are a netgame flag's label.
    flags: BTreeSet<String>,
    orders: Vec<String>,
}

impl LevelNames {
    pub fn of(s: &Scenario) -> Self {
        let names = s.script_names();
        let flags = s.block(BlockKind::NetgameFlags);
        let rows = MapRows {
            flags: (0..flags.len().min(CENSUS_FLAG_LIMIT as usize))
                .filter_map(|i| flags.entry(i))
                // As the host's census: one no setting uses has no label.
                .map(|e| FlagRow::of(u16_at(e, 0x10), u16_at(e, 0x12), i16_at(e, 0x14), u16_at(e, FLAGS as usize)))
                .collect(),
            names: names
                .iter()
                .filter_map(|n| {
                    let (block, index) = n.of?;
                    Some(forge_doc::NameRow { text: of_name(&n.name)?, block, index: u32::try_from(index).ok()? })
                })
                .collect(),
            ..MapRows::default()
        };
        // Only a document's edits can be refused, and there is none.
        let found = labelled(&rows, None).unwrap_or_default();
        let mut of_label: BTreeMap<&str, usize> = BTreeMap::new();
        for t in &found {
            *of_label.entry(&t.label.text).or_default() += 1;
        }
        let mut areas = BTreeMap::new();
        for n in names.iter().filter(|n| n.kind == NameKind::Volume) {
            let entry = s.volume_block(VolumeKind::Trigger).entry(n.index).unwrap_or_default();
            areas.insert(n.index, area(entry, &n.name, n.index as u32, &of_label));
        }
        let mut of_area: BTreeMap<&str, usize> = BTreeMap::new();
        for label in areas.values().flatten() {
            *of_area.entry(label).or_default() += 1;
        }
        let mut things = BTreeMap::new();
        let mut refused = BTreeMap::new();
        let mut placed = BTreeMap::new();
        let mut flagged = Vec::new();
        for t in &found {
            let kind = match t.class {
                // A script has the things of one label only as a set.
                _ if of_label[t.label.text.as_str()] > 1 => Kind::SquadPlace,
                Class::Flag => Kind::Area,
                _ if t.block == BlockKind::Machines && travels(s, t.index as usize) => Kind::Machine,
                _ => Kind::Object,
            };
            let thing = Thing { kind, label: t.label.text.clone() };
            if t.class == Class::Flag {
                flagged.push(thing);
            } else {
                placed.insert((t.block, t.index as usize), thing);
            }
        }
        let encounters = &s.encounters().now;
        let mut squads = Vec::new();
        for n in names {
            let why = match n.kind {
                NameKind::Object => match n.of {
                    Some(of) => match placed.get(&of) {
                        Some(thing) => {
                            things.entry(n.name).or_insert_with(|| thing.clone());
                            continue;
                        }
                        None => SPELLING,
                    },
                    None => continue,
                },
                NameKind::Squad => {
                    // The host takes the first of a name, whatever its case.
                    let first = !squads.contains(&n.name.to_ascii_lowercase());
                    squads.push(n.name.to_ascii_lowercase());
                    let starts = encounters.squads.get(n.index).is_some_and(|q| !q.starts.is_empty());
                    let kind = match slot(&n.name) {
                        Some(slot) => Ok(Kind::Squad(slot)),
                        None if n.name.starts_with(KIT_PREFIX) => Err(KEPT),
                        None if !spelled(&n.name) => Err(SQUAD_SPELLING),
                        None if !first => Err(SQUAD_TWICE),
                        None if !starts => Err(NO_START),
                        None => Ok(Kind::LevelSquad),
                    };
                    match kind {
                        Ok(kind) => {
                            things.entry(n.name).or_insert(Thing { kind, label: String::new() });
                            continue;
                        }
                        Err(why) => why,
                    }
                }
                NameKind::Volume => match &areas[&n.index] {
                    Ok(label) => {
                        let kind = if of_area[label.as_str()] > 1 { Kind::SquadPlace } else { Kind::Area };
                        things.entry(n.name).or_insert_with(|| Thing { kind, label: label.clone() });
                        continue;
                    }
                    Err(why) => *why,
                },
                NameKind::SquadGroup => SQUADS,
                NameKind::DeviceGroup => GROUP,
            };
            refused.entry(n.name).or_insert(why);
        }
        // A flag has no name of its own: its label is what a person picks.
        let mut flags = BTreeSet::new();
        for thing in flagged {
            if !things.contains_key(&thing.label) {
                flags.insert(thing.label.clone());
                things.insert(thing.label.clone(), thing);
            }
        }
        let mut orders: Vec<String> =
            encounters.orders.iter().map(|o| name32(&o.raw, 0)).filter(|n| spelled(n)).collect();
        orders.sort_unstable_by_key(|n| n.to_ascii_lowercase());
        orders.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        Self { things, refused, flags, orders }
    }

    /// Whether `name` is a netgame flag's label, and no name that somebody
    /// gave a thing of the level.
    pub fn is_flag(&self, name: &str) -> bool {
        self.flags.contains(name)
    }

    /// The level's orders a squad can be given, each name once.
    pub fn orders(&self) -> &[String] {
        &self.orders
    }
}

impl Resolver for LevelNames {
    fn find(&self, name: &str) -> Option<Thing> {
        self.things.get(name).cloned()
    }

    fn names(&self) -> Vec<String> {
        self.things.keys().cloned().collect()
    }

    fn why_not(&self, name: &str) -> Option<String> {
        self.refused.get(name).map(|why| (*why).to_string())
    }

    fn has_order(&self, name: &str) -> bool {
        self.orders.iter().any(|o| o.eq_ignore_ascii_case(name))
    }
}

/// The label a script finds the trigger volume `entry` by, or why it cannot.
/// `of_label` has the labels of the level's other things, which win.
fn area(entry: &[u8], name: &str, index: u32, of_label: &BTreeMap<&str, usize>) -> Result<String, &'static str> {
    match VolumeRow::of_entry(entry, Some(name), index) {
        Ok(v) if of_label.contains_key(v.text.as_str()) => Err(TAKEN),
        Ok(v) => Ok(v.text),
        Err(VolumeFault::NoName | VolumeFault::Spelling) => Err(SPELLING),
        Err(VolumeFault::Moves) => Err(MOVES),
        Err(VolumeFault::Switch) => Err(SWITCH),
        Err(VolumeFault::Size) => Err(NO_SIZE),
    }
}

/// Whether a machine has a travel a script can set: it goes to the value of
/// its position group.
fn travels(s: &Scenario, machine: usize) -> bool {
    let group = s.get(BlockKind::Machines, machine, layout::POSITION_GROUP_FIELD);
    group.ok().and_then(|v| v.as_int()).is_some_and(|g| g >= 0)
}

/// Whether a script can write the name of a squad or an order.
fn spelled(name: &str) -> bool {
    name.is_ascii() && ai_name_fault(name).is_none()
}

fn slot(squad: &str) -> Option<u8> {
    let digits = squad.strip_prefix(SLOT_PREFIX)?;
    let two = digits.len() == 2 && digits.bytes().all(|b| b.is_ascii_digit());
    digits.parse().ok().filter(|&s| two && s < SLOTS)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use rules::events::{Action, Door, Event, EventList, Placing, Problem, Trigger, Who, build, check};

    use super::*;
    use crate::Value;
    use crate::fixture::{
        VOLUMES_AT, encounters_at, fixture, fixture_with_encounters, fixture_with_named_volumes, fixture_with_spare,
        sfile,
    };

    const BASE: &str = "rules \"Arena\" 1\ntype slayer\n";

    fn read(bytes: Vec<u8>) -> Scenario {
        Scenario::read(&mut map::Map::from_reader(Cursor::new(bytes)).unwrap()).unwrap()
    }

    /// A door on a device group, a machine on none and a weapon, and the
    /// fixture's one flag.
    fn level() -> Scenario {
        let mut s = read(fixture_with_spare(*b"mach"));
        for kind in [BlockKind::DeviceGroups, BlockKind::Machines, BlockKind::Machines] {
            let entry = s.new_entry(kind, None, None).unwrap();
            s.add(kind, entry).unwrap();
        }
        s.set(BlockKind::Machines, 0, layout::POSITION_GROUP_FIELD, Value::Int(0)).unwrap();
        s.name_object(BlockKind::Machines, 0, Some("Main_Gate")).unwrap();
        s.name_object(BlockKind::Machines, 1, Some("fan")).unwrap();
        s.name_object(BlockKind::Weapons, 0, Some("sword")).unwrap();
        s.name_object(BlockKind::Weapons, 1, Some("odd#one")).unwrap();
        s
    }

    fn thing(kind: Kind, label: &str) -> Option<Thing> {
        Some(Thing { kind, label: label.into() })
    }

    /// The one netgame flag of the level: its name, which is its label.
    fn flag(names: &LevelNames) -> String {
        names.names().into_iter().find(|n| names.find(n).unwrap().kind == Kind::Area).unwrap()
    }

    fn at_start(action: Action) -> EventList {
        EventList { events: vec![Event::new("Start", Trigger::RoundStart, vec![action])] }
    }

    #[test]
    fn a_name_answers_with_the_label_the_running_game_reads() {
        let names = LevelNames::of(&level());
        assert_eq!(names.find("Main_Gate"), thing(Kind::Machine, "main_gate"));
        assert_eq!(names.find("fan"), thing(Kind::Object, "fan"), "it is on no group, so nothing moves it");
        assert_eq!(names.find("sword"), thing(Kind::Object, "sword"));
        assert_eq!(names.find("main_gate"), None, "the list has the level's spelling");
        let flag = flag(&names);
        assert_eq!(names.find(&flag), thing(Kind::Area, &flag));
    }

    #[test]
    fn a_flag_no_setting_uses_is_not_offered() {
        let mut s = level();
        let flag = flag(&LevelNames::of(&s));
        s.set(BlockKind::NetgameFlags, 0, "flags", Value::Int(0)).unwrap();
        assert_eq!(LevelNames::of(&s).find(&flag), None);
    }

    #[test]
    fn things_of_one_label_are_a_squad_place() {
        // The fixture's three names all read `nm`.
        let names = LevelNames::of(&read(fixture()));
        assert_eq!(names.find("nm"), thing(Kind::SquadPlace, "nm"));
    }

    #[test]
    fn a_name_follows_an_edit_of_the_scenario() {
        let mut s = level();
        s.name_object(BlockKind::Weapons, 0, Some("blade")).unwrap();
        let names = LevelNames::of(&s);
        assert_eq!((names.find("sword"), names.find("blade")), (None, thing(Kind::Object, "blade")));
        s.name_object(BlockKind::Weapons, 0, None).unwrap();
        assert_eq!(LevelNames::of(&s).find("blade"), None, "it names nothing");
    }

    #[test]
    fn a_squad_is_one_of_the_kits_slots() {
        let mut bytes = fixture_with_encounters();
        let at = sfile(encounters_at::SQUADS);
        bytes[at..at + 10].copy_from_slice(b"ff_slot_03");
        let names = LevelNames::of(&read(bytes));
        assert_eq!(names.find("ff_slot_03"), thing(Kind::Squad(3), ""));
        for other in ["ff_slot_3", "ff_slot_16", "ff_slot_003", "ff_slot_+3", "ff_drop_03"] {
            assert_eq!(slot(other), None, "{other}");
        }
    }

    #[test]
    fn a_squad_of_the_levels_own_comes_by_its_name_with_an_order() {
        let names = LevelNames::of(&read(fixture_with_encounters()));
        assert_eq!(names.find("grunts"), thing(Kind::LevelSquad, ""));
        assert_eq!(names.find("elites"), thing(Kind::LevelSquad, ""));
        assert_eq!(names.orders(), ["advance"]);
        assert_eq!(names.why_not("assault").as_deref(), Some(SQUADS));
        let out = |order: &str| at_start(Action::SpawnSquad { squad: "elites".into(), order: Some(order.into()) });
        // The host reads a name whatever its case.
        for order in ["advance", "Advance"] {
            if let Err(found) = build(BASE, &out(order), &names) {
                panic!("{}", found[0]);
            }
        }
        let found = check(BASE, &out("retreat"), &names);
        assert_eq!(found[0].problem, Problem::NoOrder("retreat".into()));
    }

    #[test]
    fn a_squad_that_cannot_come_out_says_why() {
        let why = |squad: usize, at: usize, bytes: &[u8]| {
            let mut b = fixture_with_encounters();
            b[sfile(encounters_at::SQUADS + squad * 0x74) + at..][..bytes.len()].copy_from_slice(bytes);
            LevelNames::of(&read(b))
        };
        assert_eq!(why(1, 0x48, &0u32.to_le_bytes()).why_not("elites").as_deref(), Some(NO_START));
        assert_eq!(why(1, 0, b"ff_class_elite").why_not("ff_class_elite").as_deref(), Some(KEPT));
        let twice = why(1, 0, b"Grunts");
        assert_eq!(twice.find("grunts"), thing(Kind::LevelSquad, ""));
        assert_eq!(twice.why_not("Grunts").as_deref(), Some(SQUAD_TWICE));
    }

    #[test]
    fn a_name_the_game_cannot_reach_says_why() {
        let door = |name: &str| at_start(Action::Door { door: name.into(), to: Door::Open });
        let names = LevelNames::of(&level());
        let found = check(BASE, &door("odd#one"), &names);
        let why = SPELLING.to_string();
        assert_eq!(found[0].problem, Problem::OutOfReach { name: "odd#one".into(), why });
    }

    /// Someone enters and someone leaves the area `area`.
    fn comes_and_goes(area: &str) -> EventList {
        let (enters, leaves) = (
            Trigger::Enters { area: area.into(), who: Who::Players },
            Trigger::Leaves { area: area.into(), who: Who::Players },
        );
        let event = |name: &str, when| Event::new(name, when, vec![Action::StopMusic]);
        EventList { events: vec![event("In", enters), event("Out", leaves)] }
    }

    #[test]
    fn a_trigger_volume_is_an_area_by_its_name() {
        let mut s = read(fixture_with_named_volumes());
        let names = LevelNames::of(&s);
        assert_eq!(names.find("yard"), thing(Kind::Area, "yard"));
        assert!(names.names().contains(&"yard".to_string()));
        // The fixture's one flag has its type's label, which nobody typed.
        assert!(names.is_flag("assault_bomb_spawn") && !names.is_flag("yard"));
        if let Err(found) = build(BASE, &comes_and_goes("yard"), &names) {
            panic!("{}", found[0]);
        }
        // A name given in the editor and not saved yet counts.
        s.name_volume(1, Some("back#yard")).unwrap();
        assert_eq!(LevelNames::of(&s).why_not("back#yard").as_deref(), Some(SPELLING));
        s.name_volume(1, Some("Back_Yard")).unwrap();
        assert_eq!(LevelNames::of(&s).find("Back_Yard"), thing(Kind::Area, "back_yard"));
    }

    #[test]
    fn a_trigger_volume_an_event_cannot_use_says_why() {
        let mut bytes = fixture_with_named_volumes();
        bytes[sfile(VOLUMES_AT) + 4..][..2].copy_from_slice(&0i16.to_le_bytes());
        let names = LevelNames::of(&read(bytes));
        assert_eq!(names.find("yard"), None);
        let found = check(BASE, &comes_and_goes("yard"), &names);
        assert_eq!(
            found[0].to_string(),
            "event \"In\", trigger: \"yard\" is a trigger volume that moves with an object, \
             and an area of an event stands still"
        );

        let mut s = read(fixture_with_named_volumes());
        s.name_object(BlockKind::Weapons, 0, Some("Yard")).unwrap();
        let names = LevelNames::of(&s);
        assert_eq!(names.find("Yard"), thing(Kind::Object, "yard"));
        assert_eq!(names.why_not("yard").as_deref(), Some(TAKEN));
    }

    /// A list written with a real scenario's names builds: a squad comes at
    /// one named object and at a flag's area, and a machine is worked.
    #[test]
    fn a_list_of_the_levels_names_builds() {
        let mut names = LevelNames::of(&level());
        names.things.insert("ff_slot_00".into(), Thing { kind: Kind::Squad(0), label: String::new() });
        let placing = |at: &str| Placing { squad: "ff_slot_00".into(), class: "elite".into(), count: 2, at: at.into() };
        let flag = flag(&names);
        for action in [
            Action::Spawn { squads: vec![placing("sword")] },
            Action::DropShip { squad: placing(&flag) },
            Action::moving("Main_Gate", &flag, rules::events::Ticks(0), &names),
            Action::moving("fan", &flag, rules::events::Ticks(30), &names),
        ] {
            if let Err(found) = build(BASE, &at_start(action.clone()), &names) {
                panic!("{action:?}: {}", found[0]);
            }
        }
    }
}
