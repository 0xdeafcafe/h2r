//! A trigger volume of the map as an area (`super::super::world::zones`),
//! over invented guest memory: one named volume and its name in the map
//! file's strings, two players whose units the test moves, and the script a
//! list of events makes.

use std::collections::BTreeMap;

use ::rules::events::{Action, Condition, Event, EventList, Kind, Thing, Trigger, Who, build};
use ::rules::show::{Cue, WALLS};

use super::world::{SCNR, body_of, global, tick, world};
use super::*;
use crate::rules::census::{Table, VOLUME_BASE, volumes};
use crate::rules::world::map_tags::TagIndex;
use crate::rules::world::zones::Zones;
use crate::rules::world::{objects, walls};

const VOLUMES_AT: u32 = SCNR + 0x800;
const YARD: u32 = VOLUME_BASE;
const BASE: &str = r#"rules "Yard" 1
type slayer
global var came: int = 0
global var went: int = 0
global var both: int = 0
"#;

/// A box turned a quarter: 4 along its forward (+y), 2 to its left (-x) and
/// 3 up, so it covers x 8 to 10, y 0 to 4 and z 0 to 3.
fn put_yard(m: &mut FakeGuest) {
    m.put_u32(SCNR + 0x108, 1).put_u32(SCNR + 0x10c, VOLUMES_AT);
    m.put_u32(VOLUMES_AT, 4 << 24 | 1).put_u16(VOLUMES_AT + 4, u16::MAX);
    let parts = [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [10.0, 0.0, 0.0], [4.0, 2.0, 3.0]];
    for (i, v) in parts.concat().into_iter().enumerate() {
        m.put_f32(VOLUMES_AT + 0xc + 4 * i as u32, v);
    }
}

fn strings() -> TagIndex {
    TagIndex::default().with_strings(vec![Some(String::new()), Some("Yard".into())])
}

/// A game of `ir` on the map with the yard, player 0 at `at` and player 1
/// far off, not started.
fn game(ir: &Ir, at: [f32; 3], tags: TagIndex) -> (FakeGuest, Arc<Shared>) {
    let (mut m, s, _) = world(ir, &[], [at, [90.0, 90.0, 0.0]]);
    put_yard(&mut m);
    stand(&mut m, 0, at);
    stand(&mut m, 1, [90.0, 90.0, 0.0]);
    s.lock().tags = Box::new(move || Arc::new(tags.clone()));
    (m, s)
}

/// Puts player `i`'s feet at `at` and the middle of its unit 0.5 over them.
fn stand(m: &mut FakeGuest, i: usize, at: [f32; 3]) {
    body_of(i).set_position(m, at).unwrap();
    let middle = body_of(i).addr + guest_layout::Object::BOUND_CENTER.offset;
    for (k, v) in [at[0], at[1], at[2] + 0.5].into_iter().enumerate() {
        m.put_f32(middle + 4 * k as u32, v);
    }
}

fn script(lines: &str) -> Vec<Action> {
    vec![Action::Script { lines: lines.into() }]
}

/// The script of a list that hears who enters and leaves the yard.
fn events() -> Ir {
    let area = || "The yard".to_string();
    let enters = Trigger::Enters { area: area(), who: Who::Players };
    let mut both = Event::new("Both in", enters.clone(), script("both = both + 1"));
    both.conditions = vec![Condition::PlayersIn { area: area(), at_least: 2 }];
    let events = vec![
        Event::new("Comes", enters, script("came = came + 1")),
        Event::new("Goes", Trigger::Leaves { area: area(), who: Who::Players }, script("went = went + 1")),
        both,
    ];
    let names = BTreeMap::from([(area(), Thing { kind: Kind::Area, label: "yard".into() })]);
    build(BASE, &EventList { events }, &names)
        .unwrap_or_else(|f| panic!("{}", f.iter().map(|f| format!("{f}\n")).collect::<String>()))
        .0
}

#[test]
fn a_list_of_events_hears_who_enters_and_leaves_a_trigger_volume() {
    let ir = events();
    assert_eq!(host_refusal(&ir), None);
    let (mut m, s) = game(&ir, [9.0, 5.0, 0.0], strings());
    let line = s.lock().start(&m, false);
    assert!(s.lock().state().running, "{line}");
    let counts = |s: &Arc<Shared>| [global(s, "came"), global(s, "went"), global(s, "both")];
    tick(&s, &mut m, 1);
    assert_eq!(counts(&s), [0, 0, 0], "it stands past the end of the box");
    stand(&mut m, 0, [9.0, 3.5, 0.0]);
    tick(&s, &mut m, 2);
    tick(&s, &mut m, 3);
    assert_eq!(counts(&s), [1, 0, 0], "told once");
    stand(&mut m, 1, [8.5, 0.5, 0.0]);
    tick(&s, &mut m, 4);
    assert_eq!(counts(&s), [2, 0, 1]);
    // The middle of the unit counts, as in the game's own test: here the
    // feet are in the box and the middle is over it.
    stand(&mut m, 0, [9.0, 3.5, 2.75]);
    tick(&s, &mut m, 5);
    assert_eq!(counts(&s), [2, 1, 1]);
}

#[test]
fn a_map_whose_file_gave_no_strings_blocks_a_script_of_its_volume() {
    let (m, s) = game(&events(), [9.0, 2.0, 0.0], TagIndex::default());
    s.lock().start(&m, false);
    let blocked = s.lock().blocked().unwrap().to_vec();
    assert_eq!(blocked.len(), 1, "{blocked:?}");
    assert!(blocked[0].contains("yard"), "{blocked:?}");
}

/// The volume is in the match's census, so a script swapped in names it as
/// the first one does.
#[test]
fn a_script_swapped_in_finds_the_maps_volume() {
    let plain = ::rules::compile(&format!("{BASE}on tick {{ }}\n")).unwrap();
    let (mut m, s) = game(&plain, [9.0, 2.0, 0.0], strings());
    let line = s.lock().start(&m, false);
    assert!(s.lock().state().running, "{line}");
    tick(&s, &mut m, 1);
    s.lock().swap(events()).unwrap();
    tick(&s, &mut m, 2);
    assert_eq!(global(&s, "came"), 1, "who stands in it is told to the new script");
}

/// `rules.zones` and the wall a script shows are the volume's box, and a
/// client that hears of the wall draws the same one from its own map.
#[test]
fn a_shown_volume_is_the_same_wall_on_a_client() {
    const SHOWS: &str = r#"rules "Shows" 1
type slayer
teams 2
label yard: zone
on round_start { show_area(yard, team 1) }
"#;
    let ir = ::rules::compile(SHOWS).unwrap();
    let (mut m, s) = game(&ir, [90.0, 90.0, 0.0], strings());
    let line = s.lock().start(&m, false);
    assert!(s.lock().state().running, "{line}");
    tick(&s, &mut m, 1);
    let report = s.lock().zones();
    let z = &report.zones[0];
    assert_eq!((report.zones.len(), z.label.as_str(), z.shape.as_str()), (1, "yard", "volume"));

    let host = s.lock().walls();
    assert_eq!(host.len(), 1);
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
    assert!([9.0, 2.0, 0.0].into_iter().zip(host[0].at).all(|(a, b)| near(a, b)), "{:?}", host[0].at);
    let game_markers::Shape::Box { half } = host[0].area.shape else { panic!("a box") };
    assert!(near(half[0], 2.0) && near(half[1], 1.0) && near(host[0].area.above, 3.0), "{:?}", host[0].area);

    let shown = s.lock().running().unwrap().vm.shown_areas().to_vec();
    assert_eq!(shown, [(YARD, Some(1))]);
    let bytes = Cue::Walls(shown).encode().unwrap();
    let Cue::Walls(received) = Cue::decode(WALLS, &bytes, &[]).unwrap() else { panic!("a walls cue") };
    let table = Table::of_map(&[], &volumes(&m, &strings()));
    assert_eq!(walls::of(&received, &Zones::read(&m, &table)), host);
}

#[test]
fn a_squad_comes_to_the_middle_of_a_volume_facing_its_way() {
    let (mut m, _) = game(&events(), [90.0, 90.0, 0.0], strings());
    let table = Table::of_map(&[], &volumes(&m, &strings()));
    assert_eq!(table.labelled("yard").iter().map(|p| p.object).collect::<Vec<_>>(), [YARD]);
    assert_eq!(objects::position(&m, Some(&table), YARD), Some([9.0, 2.0, 1.5]));
    assert!((objects::yaw(&m, YARD).unwrap() - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    assert_eq!(objects::live(&m, YARD), None, "it is no object");
    // A tall one's place stays near its floor, where the ground is.
    m.put_f32(VOLUMES_AT + 0x38, 40.0);
    assert_eq!(objects::position(&m, Some(&table), YARD), Some([9.0, 2.0, 3.0]));
}
