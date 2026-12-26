//! What a list of events may name on a level: the resolver of
//! `rules::events` over the open scenario (docs/formats/rules/rules-events.md,
//! "Names of the level").
//!
//! A name answers with what the running game's script finds by it, so the
//! labels are read by the census the host reads them by
//! ([`forge_doc::labelled`]): an object by the name the scenario gives it, a
//! netgame flag by its type's own label. A name the host cannot reach is not
//! offered, and [`Resolver::why_not`] says why.

use std::collections::BTreeMap;

use forge_doc::{CENSUS_FLAG_LIMIT, FlagRow, MapRows, labelled};
use rules::events::{Kind, Resolver, Thing};
use rules::labels::{Class, of_name};
use tags::bytes::{i16_at, u16_at};

use crate::{BlockKind, NameKind, Scenario, layout};

/// The prefix of the squads a script spawns into, `ff_slot_00` to
/// `ff_slot_15`, which the map's Firefight kit holds.
const SLOT_PREFIX: &str = "ff_slot_";
const SLOTS: u8 = 16;

const SPELLING: &str = "a name no script can spell, which has only letters, digits, _, - and .";
const VOLUME: &str = "a trigger volume, and a script finds only netgame flags as areas";
const SQUAD: &str = "a squad of the map's own, and events have only the Firefight kit's, ff_slot_00 to ff_slot_15";
const GROUP: &str = "a device group: name the door or the lift itself";

/// The names of one scenario, as it is when they are read. Read them again
/// after an edit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LevelNames {
    things: BTreeMap<String, Thing>,
    refused: BTreeMap<String, &'static str>,
}

impl LevelNames {
    pub fn of(s: &Scenario) -> Self {
        let names = s.script_names();
        let flags = s.block(BlockKind::NetgameFlags);
        let rows = MapRows {
            flags: (0..flags.len().min(CENSUS_FLAG_LIMIT as usize))
                .filter_map(|i| flags.entry(i))
                .map(|e| FlagRow { kind: u16_at(e, 0x10), team: u16_at(e, 0x12), identifier: i16_at(e, 0x14) })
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
                NameKind::Squad => match slot(&n.name) {
                    Some(slot) => {
                        let squad = Thing { kind: Kind::Squad(slot), label: String::new() };
                        things.entry(n.name).or_insert(squad);
                        continue;
                    }
                    None => SQUAD,
                },
                NameKind::Volume => VOLUME,
                NameKind::SquadGroup => SQUAD,
                NameKind::DeviceGroup => GROUP,
            };
            refused.entry(n.name).or_insert(why);
        }
        // A flag has no name of its own: its label is what a person picks.
        for thing in flagged {
            things.entry(thing.label.clone()).or_insert(thing);
        }
        Self { things, refused }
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
}

/// Whether a machine has a travel a script can set: it goes to the value of
/// its position group.
fn travels(s: &Scenario, machine: usize) -> bool {
    let group = s.get(BlockKind::Machines, machine, layout::POSITION_GROUP_FIELD);
    group.ok().and_then(|v| v.as_int()).is_some_and(|g| g >= 0)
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
        encounters_at, fixture, fixture_with_encounters, fixture_with_named_volumes, fixture_with_spare, sfile,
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
        assert_eq!(names.find("elites"), None);
        assert_eq!(names.why_not("elites").as_deref(), Some(SQUAD));
        for other in ["ff_slot_3", "ff_slot_16", "ff_slot_003", "ff_slot_+3", "ff_drop_03"] {
            assert_eq!(slot(other), None, "{other}");
        }
    }

    #[test]
    fn a_name_the_game_cannot_reach_says_why() {
        let door = |name: &str| at_start(Action::Door { door: name.into(), to: Door::Open });
        let names = LevelNames::of(&level());
        let found = check(BASE, &door("odd#one"), &names);
        let why = SPELLING.to_string();
        assert_eq!(found[0].problem, Problem::OutOfReach { name: "odd#one".into(), why });

        let volumes = LevelNames::of(&read(fixture_with_named_volumes()));
        let enters = Trigger::Enters { area: "yard".into(), who: Who::Players };
        let list = EventList { events: vec![Event::new("In", enters, vec![Action::StopMusic])] };
        let found = check(BASE, &list, &volumes);
        assert_eq!(
            found[0].to_string(),
            "event \"In\", trigger: \"yard\" is a trigger volume, and a script finds only netgame flags as areas"
        );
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
