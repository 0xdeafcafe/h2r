use crate::fixture::Tables;
use crate::{Catalog, HOST_BUILTINS, Node, Options, RETAIL_BUILTINS, Scenario, compile};

const VOID: u16 = 4;
const SHORT: u16 = 7;

fn empty() -> Scenario {
    Tables::new().scenario()
}

fn problems(on: &Scenario, source: &str) -> Vec<&'static str> {
    let catalog = Catalog::of_map(on).unwrap();
    compile(on, &catalog, source, &Options::default())
        .unwrap_err()
        .iter()
        .map(|m| m.code)
        .collect()
}

#[test]
fn a_map_with_no_scripts_takes_a_cutscene() {
    let on = empty();
    let catalog = Catalog::of_map(&on).unwrap();
    assert_eq!(
        catalog.functions().len(),
        RETAIL_BUILTINS + HOST_BUILTINS.len()
    );
    assert_eq!(
        (catalog.types().len(), catalog.script_kinds().len()),
        (62, 6)
    );
    let source = "(script static void scene
        (cinematic_start)
        (camera_control true)
        (cinematic_show_letterbox true)
        (player_enable_input false)
        (object_hide (list_get (players) 0) true)
        (fade_in 0 0 0 30)
        (camera_set_field_of_view 40.5 15)
        (sleep 30)
        (time_of_day_set 12)
        (camera_control false)
        (cinematic_stop)
    )";
    let out = compile(&on, &catalog, source, &Options::default()).unwrap();
    assert_eq!(out.scenario.scripts().len(), 1);
    let names = out.scenario.builtin_names().unwrap();
    for (index, name) in [
        (0, "begin"),
        (19, "sleep"),
        (552, "fade_in"),
        (554, "cinematic_start"),
    ] {
        assert_eq!(names.get(&index).map(String::as_str), Some(name));
    }
    // Retail's `sleep` reads a short.
    let nodes = out.scenario.nodes();
    let wait = nodes
        .iter()
        .find(|n| !n.atom() && n.opcode() == 19)
        .unwrap();
    let head = out.scenario.node(crate::Datum(wait.data())).unwrap();
    let ticks: &Node = out.scenario.node(head.next()).unwrap();
    assert_eq!((ticks.value_type(), ticks.data()), (SHORT, 30));
}

#[test]
fn a_call_is_checked_with_no_executable() {
    let on = empty();
    let script = |call: &str| format!("(script static void s {call})");
    assert_eq!(problems(&on, &script("(camera_control)")), ["call.arity"]);
    assert_eq!(
        problems(&on, &script("(camera_set nowhere 0)")),
        ["name.unresolved"]
    );
    assert_eq!(problems(&on, &script("(invented_call)")), ["call.unknown"]);
}

#[test]
fn the_maps_own_calls_teach_theirs() {
    let mut t = Tables::new();
    let (a, b) = (t.value(SHORT, 3), t.value(SHORT, 4));
    let first = t.call(300, "invented_pair", VOID, &[a, b]);
    t.script("first", 3, VOID, first);
    // One builtin called two ways: any arguments.
    let one = t.value(SHORT, 1);
    let loose = t.call(301, "invented_loose", VOID, &[one]);
    t.script("second", 3, VOID, loose);
    let loose = t.call(301, "invented_loose", VOID, &[]);
    t.script("third", 3, VOID, loose);
    let on = t.scenario();

    let catalog = Catalog::of_map(&on).unwrap();
    let pair = catalog.function(300).unwrap();
    assert_eq!(pair.name(), Some("invented_pair"));
    assert_eq!((pair.flags(), pair.parameters()), (0, &[SHORT, SHORT][..]));
    assert_eq!(catalog.function(301).unwrap().flags(), 2);
    on.validate(&catalog).unwrap();

    let source = "(script static void s (invented_pair 1 2))";
    compile(&on, &catalog, source, &Options::default()).unwrap();
    assert_eq!(
        problems(&on, "(script static void s (invented_pair 1))"),
        ["call.arity"]
    );
}

#[test]
fn a_script_of_the_level_calls_another_at_its_end() {
    let mut t = Tables::new();
    let body = t.call(554, "cinematic_start", VOID, &[]);
    t.script("intro", 0, VOID, body);
    let body = t.call(555, "cinematic_stop", VOID, &[]);
    t.script("scene", 3, VOID, body);
    let body = t.call(555, "cinematic_stop", VOID, &[]);
    t.script("always", 2, VOID, body);
    t.free();
    let on = t.scenario();
    let before = on.nodes().len();
    let after = on.calling_after("Intro", "scene").unwrap();
    // The free slot is used first.
    assert_eq!(after.nodes().len(), before + 3);
    after.verify_written().unwrap();
    after.validate(&Catalog::of_map(&after).unwrap()).unwrap();

    let same = compile(
        &on,
        &Catalog::of_map(&on).unwrap(),
        "(script startup intro (begin (cinematic_start) (scene)))",
        &Options::default(),
    )
    .unwrap()
    .scenario;
    let root = |s: &Scenario| s.script("intro").unwrap().root();
    assert_eq!(
        crate::first_difference(&after, root(&after), &same, root(&same)).unwrap(),
        None
    );

    for (caller, called) in [
        ("nobody", "scene"),
        ("intro", "nobody"),
        ("scene", "scene"),
        ("always", "scene"),
    ] {
        assert!(on.calling_after(caller, called).is_err(), "{caller}");
    }
}

#[test]
fn a_subtitle_goes_in_beside_the_call_that_plays_the_line() {
    const REAL: u16 = 6;
    let mut t = Tables::new();
    let line = |t: &mut Tables| {
        let none = t.literal(crate::type_names::OBJECT, "none", u32::MAX);
        let name = t.literal(crate::type_names::STRING_ID, "0370", 0);
        t.call(361, "ai_play_line_on_object", REAL, &[none, name])
    };
    // By itself, and as what a sleep waits for.
    let alone = line(&mut t);
    let waited = line(&mut t);
    t.retype(waited, SHORT);
    let wait = t.call(19, "sleep", VOID, &[waited]);
    let body = t.call(0, "begin", VOID, &[alone, wait]);
    t.script("talk", 3, VOID, body);
    let on = t.scenario();

    let after = on.with_subtitle(&[alone, waited], "0370", 2.5).unwrap();
    after.verify_written().unwrap();
    after.validate(&Catalog::of_map(&after).unwrap()).unwrap();
    // The source on one line, to read what is in what.
    let source = |s: &Scenario| {
        let text = s.decompile(&Catalog::of_map(s).unwrap(), None).unwrap().source;
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let both = "(begin (cinematic_subtitle 0370 2.5) (ai_play_line_on_object none 0370))";
    let text = source(&after);
    assert_eq!(text.matches(both).count(), 2, "{text}");
    assert!(text.contains(&format!("(sleep {both})")), "{text}");
    // What waited for the line still does: the begin answers as it did.
    assert_eq!(after.node(waited).unwrap().value_type(), SHORT);
    assert_eq!(after.node(waited).unwrap().opcode(), 0);

    // Shown already, it is given its new time and nothing is added.
    let (timed, shown) = after.with_subtitle_time("0370", 4.0).unwrap();
    assert_eq!((shown, timed.nodes().len()), (2, after.nodes().len()));
    assert_eq!(source(&timed).matches("(cinematic_subtitle 0370 4.0)").count(), 2);
    assert_eq!(on.with_subtitle_time("0370", 4.0).unwrap().1, 0);
    // A subtitle has no place at a number.
    let nodes = after.nodes();
    let slot = nodes.iter().position(|n| n.live() && n.atom()).unwrap();
    let atom = crate::Datum((u32::from(nodes[slot].salt()) << 16) | slot as u32);
    assert!(after.with_subtitle(&[atom], "0370", 1.0).is_err());
}

#[test]
fn respelling_a_level_symbol_keeps_its_value_and_other_users_of_the_token() {
    let mut t = Tables::new();
    let zone = t.literal(crate::type_names::TRIGGER_VOLUME, "hall", 4);
    let text = t.literal(crate::type_names::STRING_ID, "hall", 0x0400_0007);
    let on = t.scenario();

    let edits = std::collections::BTreeMap::from([(zone, "upper_hall".to_owned())]);
    let after = on.with_symbol_spellings(&edits).unwrap();
    assert_eq!(after.word_of(zone).unwrap(), Some("upper_hall"));
    assert_eq!(after.node(zone).unwrap().data(), 4);
    assert_eq!(after.word_of(text).unwrap(), Some("hall"));
    assert_eq!(after.node(text).unwrap(), on.node(text).unwrap());
    assert_eq!(on.word_of(zone).unwrap(), Some("hall"));
    after.verify_written().unwrap();
}
