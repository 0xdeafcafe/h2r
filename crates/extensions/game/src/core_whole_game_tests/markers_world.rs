//! The play markers of a variants map (moved from `game-core`'s
//! `markers_world::tests`): the map's record comes from a leaf's registration.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use forge::tool::Show;
use forge::{BlockKind, Endpoint, Thing, ThingKind, Value};
use game_markers::{Area, Form, Kind, Palette};
use serde_json::json;

use crate::markers_world::*;

static GUARD: Mutex<()> = Mutex::new(());

fn frame(position: [f32; 3], yaw: f32) -> forge::Frame {
    forge::Frame {
        position,
        rotation: [yaw, 0., 0.],
    }
}

fn thing(
    block: BlockKind,
    index: u32,
    kind: ThingKind,
    fields: Vec<(&'static str, Value)>,
    at: [f32; 3],
) -> Thing {
    Thing {
        id: Endpoint::base(block, index),
        block,
        kind,
        own: true,
        frame: frame(at, 0.5),
        fields,
        changed: false,
    }
}

fn spawn(index: u32, team: i64, at: [f32; 3]) -> Thing {
    thing(
        BlockKind::StartingLocations,
        index,
        ThingKind::StartingPoint,
        vec![("team", Value::Int(team))],
        at,
    )
}

fn facts<'a>(things: &'a [Thing]) -> Facts<'a> {
    static LABELS: BTreeMap<Endpoint, forge_doc::Label> = BTreeMap::new();
    static AREAS: BTreeMap<Endpoint, forge_doc::Area> = BTreeMap::new();
    Facts {
        monitor: true,
        things,
        ground: &[],
        labels: &LABELS,
        areas: &AREAS,
        problems: &[],
        game: None,
        show: Show::ThisGameType,
    }
}

fn lined(n: usize, spacing: f32) -> Vec<Entry> {
    let things: Vec<Thing> = (0..n)
        .map(|i| spawn(i as u32, 0, [i as f32 * spacing, 0., 0.]))
        .collect();
    entries(&facts(&things))
}

#[cfg(feature = "rules")]
#[test]
fn a_match_on_a_variants_map_lists_the_capture_plate_with_the_monitor_off() {
    use guest_layout::{points, testing::FakeGuest};
    use game_markers::record::Row;
    use map::scenario_layout::flag_rules;

    const SCNR: u32 = 0x1006_0000;
    const FLAGS_AT: u32 = SCNR + 0x1000;
    let _one = GUARD.lock().unwrap_or_else(|e| e.into_inner());
    clear();
    publish_play(Vec::new());
    // A scenario with one CTF flag return (type 1).
    let mut m = FakeGuest::new();
    m.put_u32(points::SCENARIO.base, SCNR);
    m.map(SCNR, 0x2000);
    m.put_u32(SCNR + engine::objectives::NETGAME_FLAGS, 1)
        .put_u32(SCNR + engine::objectives::NETGAME_FLAGS + 4, FLAGS_AT);
    m.put_f32(FLAGS_AT, 1.0)
        .put_f32(FLAGS_AT + 4, 2.0)
        .put_f32(FLAGS_AT + 8, 0.5)
        .put_u16(FLAGS_AT + engine::objectives::FLAG_TYPE, 1)
        .put_u16(FLAGS_AT + flag_rules::FLAGS, flag_rules::needed(1, 0));
    let row = |show| Row {
        index: 0,
        flag_type: 1,
        identifier: 0,
        at: [1.0, 2.0, 0.5],
        area: None,
        show,
    };

    // The map's record shows the flag: the capture plate is a row of
    // `render.markers`, in its play form, with no session and no monitor.
    crate::map_areas::set(vec![row(true)]);
    play_stale();
    assert!(PLAY_STALE.load(Ordering::Acquire));
    assert!(refresh_play(&m));
    assert!(!PLAY_STALE.load(Ordering::Acquire));
    assert!(PLAY_ACTIVE.load(Ordering::Acquire));
    let drawn = frame_entries(Arc::new(Vec::new()));
    let (groups, report) = draw(&drawn, [&None, &None], None, &Palette::default(), BUDGET);
    assert_eq!(groups.len(), 1);
    let rows = report_json(&report, None, Some(Form::Play));
    assert_eq!(rows["shown"], 1);
    assert_eq!(rows["markers"][0]["kind"], Kind::FlagReturn(Area::plate()).name());
    assert_eq!(rows["markers"][0]["form"], "play");
    assert_eq!(rows["markers"][0]["thing"], "netgame_flags:0");
    // The edit form's rows are none: it is a match.
    assert_eq!(report_json(&report, None, Some(Form::Edit))["markers"], json!([]));
    // A Forge session's own markers come first when it has any.
    let session = Arc::new(lined(1, 1.));
    assert_eq!(*frame_entries(session.clone()), *session);

    // A retail map with no record draws nothing.
    crate::map_areas::set(Vec::new());
    play_stale();
    assert!(refresh_play(&m));
    assert!(!PLAY_ACTIVE.load(Ordering::Acquire));
    assert!(frame_entries(Arc::new(Vec::new())).is_empty());
    // A record that does not show the flag draws nothing either.
    crate::map_areas::set(vec![row(false)]);
    play_stale();
    assert!(refresh_play(&m));
    assert!(frame_entries(Arc::new(Vec::new())).is_empty());
    // Nothing to read twice: the next frame reads nothing.
    assert!(!refresh_play(&m));
    crate::map_areas::set(Vec::new());
    publish_play(Vec::new());
}

