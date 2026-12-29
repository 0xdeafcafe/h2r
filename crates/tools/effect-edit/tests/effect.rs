//! An effect as a document, over invented tags.

use effect_edit::{
    Carries, Combine, CurveId, CurveName, Drive, EFFE, Edit, EffectTag, INPUTS, ItemId, Kind, List,
    Modifier, Place, Plain, Reference, Shape, TICK, Template, Timeline, Wave,
};
use key_curves::{Curve, Ease, Handle, Key, Keyed, Value};
use map::FourCC;
use tags::defs::{self, Defs, Record, StructDef, Target, Val};
use tags::effects::function::{Function, FunctionType, HEADER_LEN, Key as Ramp, Set};
use tags::repo::{Body, LooseTag, Region, TagKey};

tag_defs_data::install_for_tests!();

fn def(path: &str) -> &'static StructDef {
    let d = Defs::builtin().group(EFFE).expect("a definition");
    if path.is_empty() {
        d
    } else {
        d.child(path).expect("a block")
    }
}

fn row(path: &str, fields: &[(&str, Val)]) -> Record {
    let mut r = defs::default_record(def(path));
    for (name, v) in fields {
        r.set(name, v.clone())
            .unwrap_or_else(|e| panic!("{path}: {e}"));
    }
    r
}

fn named(group: &[u8; 4], path: &str) -> Val {
    let group = FourCC(*group);
    Val::Ref {
        group: group.as_u32(),
        target: Target::Key(TagKey::new(group, path)),
    }
}

fn function(kind: FunctionType, flags: u8, range: [f32; 2], sets: &[Set]) -> Vec<u8> {
    let mut f = Function::parse(&[0; HEADER_LEN])
        .and_then(|f| f.with_kind(kind))
        .expect("a function");
    f.flags = flags;
    f.range = range;
    for (i, set) in sets.iter().enumerate() {
        f.write_set(i, set).expect("a set");
    }
    f.to_bytes()
}

fn constant(v: f32) -> Vec<u8> {
    function(FunctionType::Constant, 0, [v; 2], &[])
}

fn property(input: i64, range: i64, bytes: Vec<u8>) -> Val {
    let mut r = defs::default_record(def("events.particle_systems.emitters.lifespan"));
    for (name, v) in [
        ("input", Val::Int(input)),
        ("range_input", Val::Int(range)),
        ("modifier_input", Val::Int(-1)),
        ("function", Val::Data(bytes)),
    ] {
        r.set(name, v).expect("a property's field");
    }
    Val::Struct(r)
}

fn linear_key() -> Vec<u8> {
    let keys = [
        Ramp {
            value: 1.0,
            position: 0.0,
            inverse_span: 4.0,
        },
        Ramp {
            value: -1.0,
            position: 0.5,
            inverse_span: 2.0,
        },
        Ramp {
            value: 0.0,
            position: 1.0,
            inverse_span: 1.0,
        },
    ];
    let mut bytes = function(
        FunctionType::LinearKey,
        0,
        [0.0, 0.5],
        &[Set::LinearKey { base: 0.0, keys }],
    );
    // Words the game never reads, which are still the tag's own.
    bytes[HEADER_LEN..HEADER_LEN + 4].copy_from_slice(&7.5_f32.to_le_bytes());
    bytes[0x0c..0x10].copy_from_slice(&[1, 2, 3, 4]);
    bytes
}

fn tint() -> Vec<u8> {
    function(
        FunctionType::Constant,
        0x10,
        [f32::from_bits(0xff33_6699), 0.0],
        &[],
    )
}

fn emitter() -> Record {
    let spline = Set::Spline {
        points: [[0.0; 2]; 4],
        coefficients: [0.0, 1.0, 0.0, 0.0],
    };
    let wave = Set::Periodic {
        frequency: 2.0,
        phase: 0.25,
        minimum: 0.0,
        maximum: 1.0,
    };
    row(
        "events.particle_systems.emitters",
        &[
            ("movement", named(b"pmov", "moves\\drift")),
            ("spawn_rate", property(0, 0, constant(2.0))),
            (
                "lifespan",
                property(0, 2, function(FunctionType::Constant, 1, [1.0, 2.0], &[])),
            ),
            (
                "initial_speed",
                property(
                    0,
                    0,
                    function(FunctionType::Spline, 0, [0.0, 3.0], &[spline]),
                ),
            ),
            (
                "spin_rate",
                property(
                    0,
                    0,
                    function(FunctionType::Periodic, 0, [-90.0, 90.0], &[wave]),
                ),
            ),
            (
                "particle_size",
                property(4, 0, function(FunctionType::Identity, 0, [0.1, 1.0], &[])),
            ),
            ("particle_tint", property(0, 0, tint())),
            ("particle_alpha", property(0, 0, linear_key())),
            ("shape_input", property(0, 0, constant(0.0))),
            ("velocity_input", property(0, 0, constant(20.0))),
            ("property_evaluation_mask", Val::Int(4)),
            ("input_mask", Val::Int(0b1_0101)),
        ],
    )
}

fn part(group: &[u8; 4], path: &str, marker: i64) -> Record {
    row(
        "events.parts",
        &[
            ("location", Val::Int(marker)),
            ("type_group", Val::Int(i64::from(FourCC(*group).as_u32()))),
            ("reference", named(group, path)),
        ],
    )
}

fn event(wait: [f32; 2], length: f32, lists: &[(&str, Vec<Record>)]) -> Record {
    let mut fields = vec![
        ("delay_bounds", Val::floats(&wait)),
        ("duration_bounds", Val::floats(&[length; 2])),
    ];
    for (name, list) in lists {
        fields.push((*name, Val::Block(list.clone())));
    }
    row("events", &fields)
}

/// A bang and a scorch mark at 0, a second of smoke at about 0.23 s, and a
/// light at about 1.73 s.
fn record() -> Record {
    let system = row(
        "events.particle_systems",
        &[
            ("particle", named(b"prt3", "particles\\smoke")),
            ("location", Val::Int(1)),
            ("fade", Val::floats(&[0.0, 0.0, 1.0])),
            ("lod", Val::floats(&[99999.0, 10.0, 0.1])),
            ("emitters", Val::Block(vec![emitter()])),
        ],
    );
    let marker = |name| row("locations", &[("marker", Val::text(name))]);
    row(
        "",
        &[
            ("loop_start_event", Val::Int(1)),
            ("locations", Val::Block(vec![marker(""), marker("muzzle")])),
            (
                "events",
                Val::Block(vec![
                    event(
                        [0.0; 2],
                        TICK as f32,
                        &[(
                            "parts",
                            vec![
                                part(b"snd!", "sounds\\bang", 0),
                                part(b"deca", "decals\\scorch", 1),
                            ],
                        )],
                    ),
                    event([0.1, 0.3], 1.0, &[("particle_systems", vec![system])]),
                    event(
                        [0.5; 2],
                        TICK as f32,
                        &[("parts", vec![part(b"ligh", "lights\\glow", 1)])],
                    ),
                ]),
            ),
        ],
    )
}

fn tag() -> LooseTag {
    defs::encode(
        def(""),
        TagKey::new(EFFE, "effects\\test"),
        &record(),
        Region::Metadata,
    )
    .expect("a tag")
}

fn open() -> EffectTag {
    EffectTag::open(tag()).expect("an effect")
}

const SOUND: ItemId = id(0, List::Parts, 0);
const DECAL: ItemId = id(0, List::Parts, 1);
const SMOKE: ItemId = id(1, List::Particles, 0);
const LIGHT: ItemId = id(2, List::Parts, 0);

const fn id(event: usize, list: List, index: usize) -> ItemId {
    ItemId { event, list, index }
}

fn curve(curve: CurveName) -> CurveId {
    CurveId {
        item: SMOKE,
        emitter: Some(0),
        curve,
    }
}

fn time(e: &EffectTag) -> Timeline {
    e.timeline(&|_| None).expect("a timeline")
}

fn starts(e: &EffectTag) -> Vec<f64> {
    time(e).events.iter().map(|e| e.start).collect()
}

fn start_of(e: &EffectTag, id: ItemId) -> f64 {
    time(e)
        .items
        .iter()
        .find(|i| i.id == id)
        .expect("the item")
        .start
}

#[track_caller]
fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-4, "{a} is not {b}");
}

#[track_caller]
fn all_close(a: &[f64], b: &[f64]) {
    assert_eq!(a.len(), b.len(), "{a:?} is not {b:?}");
    for (a, b) in a.iter().zip(b) {
        close(*a, *b);
    }
}

fn keys(list: &[(f64, f64)]) -> Keyed<f64> {
    keyed(list.iter().map(|(at, v)| Key::new(*at, *v)).collect())
}

fn keyed<V: Value>(keys: Vec<Key<V>>) -> Keyed<V> {
    Keyed::Curve(Curve::new(keys).expect("a curve"))
}

fn numbers(value: Keyed<f64>) -> Shape {
    Shape::Number { value, to: None }
}

const TIMES: [f64; 4] = [0.0, TICK + 0.2, TICK + 1.7, 2.0 * TICK + 1.7];

// ------------------------------------------------------------------- bytes

#[test]
fn an_untouched_effect_writes_back_the_same_bytes() {
    let e = open();
    assert_eq!(e.write().expect("a tag"), tag());
    assert!(e.changes().is_empty());
}

#[test]
fn undoing_everything_writes_back_the_same_bytes() {
    let mut e = open();
    e.apply(&Edit::Move {
        items: vec![SOUND],
        to: Place::Time(0.1),
    })
    .expect("a move");
    e.apply(&Edit::Remove { items: vec![DECAL] })
        .expect_err("the decal is alone now");
    e.apply(&Edit::Curve {
        at: CurveId {
            item: id(2, List::Particles, 0),
            ..curve(CurveName::Size)
        },
        shape: Shape::number(2.0),
    })
    .expect("a curve");
    assert_ne!(e.write().expect("a tag"), tag());
    assert!(e.undo() && e.undo() && !e.undo());
    assert_eq!(e.write().expect("a tag"), tag());
    assert!(e.redo() && e.redo() && !e.redo());
    assert_ne!(e.write().expect("a tag"), tag());
}

#[test]
fn a_changed_effect_reads_back_as_it_was_left() {
    let mut e = open();
    e.apply(&Edit::Add {
        kind: Kind::Decal,
        reference: None,
        marker: Some("tip".into()),
        at: Place::Time(3.0),
    })
    .expect("an item");
    let again = EffectTag::open(e.write().expect("a tag")).expect("an effect");
    assert!(defs::diff(def(""), again.record(), e.record()).is_empty());
    assert_eq!(time(&again), time(&e));
}

#[test]
fn a_curve_nobody_changed_keeps_its_bytes() {
    let mut e = open();
    let alpha = curve(CurveName::Alpha);
    let shape = e.curve(alpha).expect("a curve").shape;
    e.apply(&Edit::Curve { at: alpha, shape }).expect("a curve");
    assert!(!e.can_undo(), "the same keys are no change");
    e.apply(&Edit::Curve {
        at: curve(CurveName::Size),
        shape: Shape::number(1.0),
    })
    .expect("a curve");
    assert_eq!(e.function(alpha).expect("bytes").to_bytes(), linear_key());
}

#[test]
fn other_tags_and_shared_bytes_are_refused() {
    let other = LooseTag {
        key: TagKey::new(FourCC(*b"prt3"), "particles\\smoke"),
        body: tag().body,
    };
    assert!(EffectTag::open(other).is_err());
    let alias = LooseTag {
        key: TagKey::new(EFFE, "effects\\same"),
        body: Body::Alias {
            owner: tag().key,
            offset: 0,
        },
    };
    let why = EffectTag::open(alias).expect_err("an alias").to_string();
    assert!(why.contains("effects\\test"), "{why}");
}

// ---------------------------------------------------------------- timeline

#[test]
fn a_timeline_has_starts_lengths_and_lives() {
    let e = open();
    let line = e
        .timeline(&|r| (r.group == "snd!").then_some(0.8))
        .expect("a timeline");
    all_close(
        &line.events.iter().map(|e| e.start).collect::<Vec<_>>(),
        &TIMES[..3],
    );
    close(line.events[2].end, TIMES[3]);
    assert_eq!(line.events[1].wait.map(|v| v as f32), [0.1, 0.3]);
    let names: Vec<_> = line
        .items
        .iter()
        .map(|i| (i.id, i.kind, &*i.name))
        .collect();
    assert_eq!(
        names,
        [
            (SOUND, Kind::Sound, "bang"),
            (DECAL, Kind::Decal, "scorch"),
            (SMOKE, Kind::Particles, "smoke"),
            (LIGHT, Kind::Light, "glow"),
        ]
    );
    let [sound, decal, smoke, _] = &line.items[..] else {
        panic!("four items");
    };
    assert_eq!((sound.length, decal.length), (Some(0.8), None));
    close(smoke.length.expect("a length"), 1.0);
    close(smoke.after, 2.0);
    close(line.length, TIMES[1] + 1.0 + 2.0);
    assert_eq!(smoke.marker.as_deref(), Some("muzzle"));
    assert_eq!(sound.marker, None);
    assert_eq!(line.loops_to, 1);
}

#[test]
fn an_event_changes_and_the_rest_can_hold() {
    let change = |hold| Edit::Event {
        event: 1,
        wait: None,
        length: Some([0.5; 2]),
        chance: Some(0.25),
        hold,
    };
    let mut e = open();
    e.apply(&change(true)).expect("a change");
    all_close(&starts(&e), &TIMES[..3]);
    close(time(&e).events[1].chance, 0.25);
    e.undo();
    e.apply(&change(false)).expect("a change");
    all_close(&starts(&e), &[TIMES[0], TIMES[1], TIMES[2] - 0.5]);
    // Longer than there is room for, the rest moves only as far as it must.
    e.undo();
    e.apply(&Edit::Event {
        event: 1,
        wait: None,
        length: Some([2.0; 2]),
        chance: None,
        hold: true,
    })
    .expect("a change");
    all_close(&starts(&e), &[TIMES[0], TIMES[1], TIMES[1] + 2.0]);
    for (wait, chance) in [(Some([-1.0, 0.0]), None), (None, Some(2.0))] {
        e.apply(&Edit::Event {
            event: 1,
            wait,
            length: None,
            chance,
            hold: false,
        })
        .expect_err("out of range");
    }
}

#[test]
fn events_come_go_and_change_places_with_the_loop() {
    let mut e = open();
    e.apply(&Edit::AddEvent {
        before: 0,
        wait: 0.5,
        length: 0.5,
    })
    .expect("an event");
    assert_eq!(time(&e).loops_to, 2, "it is still the smoke");
    all_close(&starts(&e)[..2], &[0.5, 1.0]);
    e.apply(&Edit::MoveEvent { event: 2, to: 0 })
        .expect("a move");
    assert_eq!(time(&e).loops_to, 0);
    assert_eq!(time(&e).items[0].kind, Kind::Particles);
    e.apply(&Edit::RemoveEvent {
        event: 0,
        hold: false,
    })
    .expect("a removal");
    assert_eq!(time(&e).events.len(), 3);
    e.apply(&Edit::LoopTo { event: 2 }).expect("a loop");
    e.apply(&Edit::LoopTo { event: 3 }).expect_err("no event");
    e.apply(&Edit::MoveEvent { event: 0, to: 3 })
        .expect_err("no event");
}

// ------------------------------------------------------------------ moving

#[test]
fn an_item_dropped_on_an_events_start_joins_it() {
    let mut e = open();
    let now = e
        .apply(&Edit::Move {
            items: vec![SOUND],
            to: Place::Time(TIMES[1] + 0.01),
        })
        .expect("a move");
    assert_eq!(now, [id(1, List::Parts, 0)]);
    all_close(&starts(&e), &TIMES[..3]);
}

#[test]
fn an_item_dropped_in_a_gap_gets_an_event_and_the_rest_stay() {
    let mut e = open();
    let now = e
        .apply(&Edit::Move {
            items: vec![DECAL],
            to: Place::Time(0.1),
        })
        .expect("a move");
    assert_eq!(now, [id(1, List::Parts, 0)]);
    all_close(&starts(&e), &[TIMES[0], 0.1, TIMES[1], TIMES[2]]);
    let line = time(&e);
    assert_eq!(line.loops_to, 2);
    let [least, most] = line.events[2].wait;
    close(most - least, 0.2);
}

#[test]
fn an_item_dropped_past_the_end_gets_the_last_event() {
    let mut e = open();
    let now = e
        .apply(&Edit::Move {
            items: vec![SMOKE],
            to: Place::Time(2.5),
        })
        .expect("a move");
    // The event it left had nothing else in it.
    assert_eq!(now, [id(2, List::Particles, 0)]);
    all_close(&starts(&e), &[TIMES[0], TIMES[2], 2.5]);
    let line = time(&e);
    close(line.items[3].length.expect("a length"), 1.0);
    assert_eq!(line.items[3].marker.as_deref(), Some("muzzle"));
}

#[test]
fn an_event_nothing_goes_on_in_can_be_cut() {
    let mut e = EffectTag::new("effects\\cut", Template::Blank).expect("an effect");
    e.apply(&Edit::Event {
        event: 0,
        wait: None,
        length: Some([1.0; 2]),
        chance: None,
        hold: false,
    })
    .expect("a length");
    e.apply(&Edit::Add {
        kind: Kind::Sound,
        reference: None,
        marker: None,
        at: Place::Event(0),
    })
    .expect("a sound");
    let now = e
        .apply(&Edit::Add {
            kind: Kind::Light,
            reference: None,
            marker: None,
            at: Place::Time(0.4),
        })
        .expect("a light");
    assert_eq!(now, [id(1, List::Parts, 0)]);
    all_close(&starts(&e), &[0.0, 0.4]);
    close(time(&e).events[1].end, 1.0);
}

#[test]
fn what_the_game_cannot_play_at_once_is_refused() {
    let mut e = open();
    let before = e.record().clone();
    let why = e
        .apply(&Edit::Move {
            items: vec![SOUND],
            to: Place::Time(0.7),
        })
        .expect_err("the smoke is going on");
    assert!(why.0.contains("one event at a time"), "{why}");
    let why = e
        .apply(&Edit::Move {
            items: vec![SMOKE],
            to: Place::Time(1.0),
        })
        .expect_err("the light comes first");
    assert!(why.0.contains("1.00 s"), "{why}");
    e.apply(&Edit::Move {
        items: vec![SMOKE],
        to: Place::Time(-1.0),
    })
    .expect_err("before the effect");
    assert_eq!(e.record(), &before);
    assert!(!e.can_undo());
}

#[test]
fn a_drag_is_one_step_and_leaves_no_trail() {
    let mut e = open();
    let drag = |to| Edit::Move {
        items: vec![SMOKE],
        to: Place::Time(to),
    };
    for to in [0.3, 0.5, 2.0, 0.6] {
        e.apply_run(&drag(to), 1).expect("a move");
    }
    e.apply_run(&drag(1.0), 1).expect_err("no room");
    all_close(&starts(&e), &[TIMES[0], 0.6, TIMES[2]]);
    e.end_run();
    assert!(e.undo() && !e.can_undo());
    assert_eq!(e.write().expect("a tag"), tag());

    // Back where it began, it was no change at all.
    e.apply_run(&drag(0.5), 2).expect("a move");
    e.apply_run(
        &Edit::Move {
            items: vec![SMOKE],
            to: Place::Event(1),
        },
        2,
    )
    .expect("a move");
    assert!(!e.can_undo());
    assert_eq!(e.write().expect("a tag"), tag());
}

#[test]
fn removing_the_last_item_of_an_event_keeps_the_time() {
    let mut e = open();
    e.apply(&Edit::Remove { items: vec![SMOKE] })
        .expect("a removal");
    all_close(&starts(&e), &[TIMES[0], TIMES[2]]);
    e.apply(&Edit::Remove {
        items: vec![id(1, List::Parts, 0), SOUND, DECAL],
    })
    .expect("a removal");
    assert!(time(&e).items.is_empty());
    assert!(!time(&e).events.is_empty());
    assert_eq!(e.notes().expect("notes").len(), 1);
}

// ------------------------------------------------------------------ curves

#[test]
fn every_curve_of_the_game_reads_as_a_person_draws_it() {
    let e = open();
    let view = e.emitter(SMOKE, 0).expect("an emitter");
    assert_eq!(view.movement.as_deref(), Some("moves\\drift"));
    let shape = |name| {
        let c = view.curves.iter().find(|c| c.id.curve == name);
        let c = c.expect("a curve");
        assert!(c.off < 1e-3, "{name:?} is {} off", c.off);
        c.shape.clone()
    };
    assert_eq!(shape(CurveName::SpawnRate), Shape::number(2.0));
    assert_eq!(shape(CurveName::Lifespan), Shape::between(1.0, 2.0));
    let ends = |s: Shape| match s {
        Shape::Number {
            value: Keyed::Curve(c),
            to: None,
        } => c
            .keys()
            .iter()
            .map(|k| (k.at, k.value, k.ease))
            .collect::<Vec<_>>(),
        other => panic!("{other:?} has no keys"),
    };
    assert_eq!(
        ends(shape(CurveName::Speed)),
        [(0.0, 0.0, Ease::EaseIn), (1.0, 3.0, Ease::Linear)]
    );
    assert_eq!(ends(shape(CurveName::Size)).len(), 2);
    assert_eq!(
        ends(shape(CurveName::Alpha)),
        [
            (0.0, 0.0, Ease::Linear),
            (0.25, 0.5, Ease::Linear),
            (0.5, 0.5, Ease::Linear),
            (1.0, 0.0, Ease::Linear),
        ]
    );
    assert_eq!(
        shape(CurveName::Spin),
        Shape::Wave {
            value: Wave {
                wave: 2,
                frequency: 2.0,
                phase: 0.25,
                low: -90.0,
                high: 90.0,
            },
            to: None,
        }
    );
    let Shape::Colour {
        value: Keyed::Fixed(c),
        to: None,
    } = shape(CurveName::Tint)
    else {
        panic!("a fixed colour");
    };
    assert_eq!(c, [0.2, 0.4, 0.6, 1.0]);
    let each = |name| view.curves.iter().any(|c| c.id.curve == name && c.each);
    assert!(each(CurveName::Alpha) && each(CurveName::Lifespan));
    assert!(!each(CurveName::Size) && !each(CurveName::SpawnRate));
}

#[test]
fn the_games_other_formulas_read_close() {
    let mut e = open();
    let at = curve(CurveName::Size);
    let transition = |shape: u8| {
        let mut f = function(
            FunctionType::Transition,
            0,
            [0.0, 2.0],
            &[Set::Transition { from: 0.0, to: 1.0 }],
        );
        f[2] = shape;
        f
    };
    let power = Set::Exponent {
        minimum: 0.0,
        maximum: 1.0,
        power: 3.0,
    };
    // A line the game cuts off at both ends.
    let steep = Set::Linear {
        slope: 4.0,
        intercept: -1.0,
    };
    let tests = [
        (transition(0), 2),
        (transition(3), 2),
        (transition(5), 2),
        (function(FunctionType::Linear, 0, [0.0, 2.0], &[steep]), 2),
        (function(FunctionType::Exponent, 0, [0.0, 2.0], &[power]), 0),
        (transition(1), 0),
    ];
    for (bytes, count) in tests {
        e.apply(&Edit::Function {
            at,
            bytes: bytes.clone(),
        })
        .expect("a function");
        let c = e.curve(at).expect("a curve");
        assert!(c.off < 0.04, "{:?} is {} off", c.shape, c.off);
        let Shape::Number {
            value: Keyed::Curve(keys),
            ..
        } = &c.shape
        else {
            panic!("{:?} has no keys", c.shape);
        };
        if count > 0 {
            assert_eq!(keys.keys().len(), count);
        }
        assert_eq!(e.function(at).expect("bytes").to_bytes(), bytes);
    }
    e.apply(&Edit::Function {
        at,
        bytes: vec![1, 2, 3],
    })
    .expect_err("not a curve");
}

#[test]
fn keys_the_game_can_hold_come_back_as_they_went() {
    let eased = |ease| numbers(keyed(vec![Key::eased(0.0, 0.5, ease), Key::new(1.0, 3.0)]));
    let mut from = Key::eased(0.0, 0.0, Ease::Free);
    from.after = Some(Handle {
        at: 1.0 / 3.0,
        value: 2.0,
    });
    let mut to = Key::new(1.0, 1.0);
    to.before = Some(Handle {
        at: -1.0 / 3.0,
        value: 1.0,
    });
    let shapes = [
        Shape::number(-4.0),
        Shape::between(3.0, 1.0),
        numbers(keys(&[(0.0, 5.0), (1.0, 2.0)])),
        numbers(keys(&[(0.25, 5.0), (0.5, 2.0)])),
        numbers(keys(&[(0.0, 0.0), (0.2, 1.0), (0.7, 0.5), (1.0, 4.0)])),
        numbers(keyed(vec![
            Key::eased(0.0, 1.0, Ease::Step),
            Key::eased(0.25, 2.0, Ease::Step),
            Key::new(0.625, 0.0),
        ])),
        eased(Ease::EaseIn),
        eased(Ease::EaseOut),
        eased(Ease::EaseInOut),
        numbers(keyed(vec![from, to])),
        Shape::Number {
            value: keys(&[(0.0, 1.0), (1.0, 0.0)]),
            to: Some(keys(&[(0.0, 2.0), (0.5, 3.0), (1.0, 0.0)])),
        },
        Shape::Wave {
            value: Wave {
                wave: 9,
                frequency: 3.0,
                phase: 0.0,
                low: 0.5,
                high: 1.5,
            },
            to: Some(Wave {
                wave: 4,
                frequency: 1.0,
                phase: 0.5,
                low: 0.0,
                high: 2.0,
            }),
        },
    ];
    let at = curve(CurveName::Speed);
    for shape in shapes {
        let mut e = open();
        e.apply(&Edit::Curve {
            at,
            shape: shape.clone(),
        })
        .expect("a curve");
        let back = e.curve(at).expect("a curve");
        assert!(back.off < 1e-4, "{shape:?} is {} off", back.off);
        assert_same(&back.shape, &shape);
    }
}

#[track_caller]
fn assert_same(a: &Shape, b: &Shape) {
    let numbers = |a: &Keyed<f64>, b: &Keyed<f64>| {
        let count = |k: &Keyed<f64>| k.curve().map_or(0, |c| c.keys().len());
        assert_eq!(count(a), count(b), "{a:?} is not {b:?}");
        for i in 0..=200 {
            let x = f64::from(i) / 200.0;
            assert!(
                (a.at(x) - b.at(x)).abs() < 1e-4,
                "at {x}: {a:?} is not {b:?}"
            );
        }
    };
    match (a, b) {
        (Shape::Number { value: a, to: c }, Shape::Number { value: b, to: d }) => {
            numbers(a, b);
            match (c, d) {
                (Some(c), Some(d)) => numbers(c, d),
                (None, None) => {}
                _ => panic!("{a:?} is not {b:?}"),
            }
        }
        (Shape::Wave { value: a, to: c }, Shape::Wave { value: b, to: d }) => {
            for (a, b) in [(Some(a), Some(b)), (c.as_ref(), d.as_ref())] {
                let (Some(a), Some(b)) = (a, b) else {
                    panic!("two waves");
                };
                assert_eq!(a.wave, b.wave);
                all_close(
                    &[a.frequency, a.phase, a.low, a.high],
                    &[b.frequency, b.phase, b.low, b.high],
                );
            }
        }
        _ => panic!("{a:?} is not {b:?}"),
    }
}

#[test]
fn more_keys_than_the_game_holds_say_how_far_off_they_are() {
    let mut e = open();
    let at = curve(CurveName::Alpha);
    let zigzag: Vec<_> = (0..9)
        .map(|i| (f64::from(i) / 8.0, f64::from(i % 2)))
        .collect();
    let shape = numbers(keys(&zigzag));
    let written = effect_edit::fit(
        &shape,
        &e.function(at).expect("a function"),
        Carries::Number,
    )
    .expect("a curve");
    assert!(written.off > 0.2, "{} off", written.off);
    e.apply(&Edit::Curve { at, shape }).expect("a curve");
    assert_eq!(e.function(at).expect("a function"), written.function);
}

#[test]
fn colours_keep_up_to_four_keys() {
    let red = [1.0, 0.0, 0.0, 1.0];
    let gold = [1.0, 0.8, 0.0, 1.0];
    let blue = [0.0, 0.0, 1.0, 1.0];
    let dark = [0.0, 0.0, 0.0, 0.0];
    let at = curve(CurveName::Tint);
    let set = |shape: Shape| {
        let mut e = open();
        e.apply(&Edit::Curve { at, shape }).expect("a colour");
        let c = e.curve(at).expect("a colour");
        let Shape::Colour { value, to } = c.shape else {
            panic!("a colour");
        };
        (value, to, c.off)
    };
    let of =
        |list: &[(f64, [f64; 4])]| keyed(list.iter().map(|(at, v)| Key::new(*at, *v)).collect());
    for list in [
        vec![(0.0, red), (1.0, blue)],
        vec![(0.0, red), (0.5, gold), (1.0, blue)],
        vec![(0.0, red), (0.1, gold), (0.6, blue), (1.0, dark)],
    ] {
        let want = of(&list);
        let (value, to, off) = set(Shape::Colour {
            value: want.clone(),
            to: None,
        });
        assert!(to.is_none() && off < 0.004, "{off} off");
        assert_eq!(value.curve().map(|c| c.keys().len()), Some(list.len()));
        for i in 0..=20 {
            let x = f64::from(i) / 20.0;
            for (a, b) in value.at(x).iter().zip(want.at(x)) {
                assert!((a - b).abs() < 0.004, "at {x}: {value:?}");
            }
        }
    }
    let (value, to, off) = set(Shape::Colour {
        value: red.into(),
        to: Some(blue.into()),
    });
    assert_eq!((value, to), (Keyed::Fixed(red), Some(Keyed::Fixed(blue))));
    assert!(off < 0.004);

    let many = of(&[
        (0.0, red),
        (0.2, gold),
        (0.4, blue),
        (0.6, dark),
        (0.8, gold),
        (1.0, red),
    ]);
    let many = Shape::Colour {
        value: many,
        to: None,
    };
    let was = open().function(at).expect("a colour");
    let off = effect_edit::fit(&many, &was, Carries::Colour)
        .expect("a colour")
        .off;
    assert!(off > 0.05, "{off} off");
    let (value, ..) = set(many);
    assert!(value.curve().is_some_and(|c| c.keys().len() <= 4));
}

#[test]
fn a_curve_the_game_has_no_form_for_is_refused() {
    let mut e = open();
    let mut no = |name, shape| {
        e.apply(&Edit::Curve {
            at: curve(name),
            shape,
        })
        .expect_err("a curve the game can't hold");
    };
    let red = [1.0, 0.0, 0.0, 1.0];
    no(CurveName::Size, numbers(keys(&[(0.0, 1.0), (1.5, 2.0)])));
    no(CurveName::Size, Shape::number(1e60));
    no(CurveName::Size, Shape::colour(red));
    no(CurveName::Tint, Shape::number(1.0));
    no(
        CurveName::Tint,
        Shape::Colour {
            value: keyed(vec![Key::new(0.0, red), Key::new(1.0, [0.0; 4])]),
            to: Some(red.into()),
        },
    );
    no(
        CurveName::Spin,
        Shape::Wave {
            value: Wave {
                wave: 40,
                frequency: 1.0,
                phase: 0.0,
                low: 0.0,
                high: 1.0,
            },
            to: None,
        },
    );
    no(CurveName::BeamWidth, Shape::number(1.0));
    assert!(!e.can_undo());
}

#[test]
fn a_curve_moved_by_the_particle_is_worked_out_for_each() {
    let mut e = open();
    let at = curve(CurveName::Size);
    let mask = |e: &EffectTag, name: &str| {
        let path = format!("events[1].particle_systems[0].emitters[0].{name}");
        match e.record().at(&path) {
            Some(Val::Int(v)) => *v,
            other => panic!("{path} is {other:?}"),
        }
    };
    let by = Drive {
        input: 5,
        range: 0,
        modifier: Some(Modifier {
            how: Combine::Multiply,
            input: 9,
        }),
    };
    e.apply(&Edit::Drive { at, by }).expect("a drive");
    let c = e.curve(at).expect("a curve");
    assert_eq!((c.drive, c.each), (Some(by), false));
    assert_eq!(mask(&e, "input_mask"), 0b1_0101 | 1 << 5 | 1 << 9);
    assert_eq!(mask(&e, "property_evaluation_mask"), 4);

    e.apply(&Edit::Drive {
        at,
        by: Drive::by(3),
    })
    .expect("a drive");
    assert!(e.curve(at).expect("a curve").each);
    assert_eq!(mask(&e, "property_evaluation_mask"), 0);
    let input = u8::try_from(INPUTS.len()).expect("a few");
    e.apply(&Edit::Drive {
        at,
        by: Drive::by(input),
    })
    .expect_err("no such input");
}

// ------------------------------------------------------------------- items

#[test]
fn an_item_takes_a_tag_of_its_kind() {
    let mut e = open();
    let give = |item, group: &str, path: &str| Edit::Reference {
        item,
        reference: Some(Reference {
            group: group.into(),
            path: path.into(),
        }),
    };
    e.apply(&give(SOUND, "snd!", "sounds\\boom"))
        .expect("a sound");
    assert_eq!(time(&e).items[0].name, "boom");
    // A part's kind follows its tag.
    e.apply(&give(SOUND, "jpt!", "damage\\boom"))
        .expect("damage");
    assert_eq!(e.kind(SOUND).expect("a kind"), Kind::Damage);
    e.apply(&give(SOUND, "bloc", "objects\\crate"))
        .expect("an object");
    assert_eq!(e.kind(SOUND).expect("a kind"), Kind::Object);
    e.apply(&give(SOUND, "bitm", "bitmaps\\sky"))
        .expect_err("a picture is no part");
    e.apply(&give(SMOKE, "snd!", "sounds\\boom"))
        .expect_err("a sound is no particle");
    e.apply(&Edit::Reference {
        item: SMOKE,
        reference: None,
    })
    .expect("nothing");
    let notes = e.notes().expect("notes");
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].item, Some(SMOKE));
    let needs: Vec<_> = e
        .needs()
        .expect("tags")
        .into_iter()
        .map(|k| k.path)
        .collect();
    assert_eq!(
        needs,
        [
            "objects\\crate",
            "decals\\scorch",
            "moves\\drift",
            "lights\\glow"
        ]
    );
}

#[test]
fn markers_are_named_and_added_once() {
    let mut e = open();
    let at = |marker: Option<&str>| Edit::Marker {
        item: SMOKE,
        marker: marker.map(Into::into),
    };
    e.apply(&at(Some("tip"))).expect("a marker");
    e.apply(&at(None)).expect("the effect's own place");
    e.apply(&at(Some("tip"))).expect("a marker");
    let line = time(&e);
    assert_eq!(
        line.markers,
        [None, Some("muzzle".into()), Some("tip".into())]
    );
    assert_eq!(line.items[2].marker.as_deref(), Some("tip"));
}

#[test]
fn where_the_effect_is_has_the_games_own_name() {
    let names = |r: &Record| -> Vec<Val> {
        let Some(Val::Block(rows)) = r.get("locations") else {
            panic!("no locations")
        };
        rows.iter()
            .map(|l| l.get("marker").cloned().expect("a marker"))
            .collect()
    };
    let mut e = open();
    assert_eq!(names(e.record()), [Val::text(""), Val::text("muzzle")]);
    for marker in [None, Some("up".to_owned())] {
        e.apply(&Edit::Marker {
            item: SMOKE,
            marker,
        })
        .expect("the effect's own place");
        assert_eq!(names(e.record()), [Val::text("up"), Val::text("muzzle")]);
        let line = time(&e);
        assert_eq!(line.markers, [None, Some("muzzle".into())]);
        assert_eq!(line.items[2].marker, None);
    }
}

#[test]
fn plain_fields_are_set_by_name() {
    let mut e = open();
    let set = |emitter, field: &str, value| Edit::Field {
        item: SMOKE,
        emitter,
        field: field.into(),
        value,
    };
    e.apply(&set(None, "fade", Plain::Numbers(vec![1.0, 4.0])))
        .expect("a fade");
    assert_eq!(
        e.record().at("events[1].particle_systems[0].fade"),
        Some(&Val::floats(&[1.0, 4.0, 0.25]))
    );
    e.apply(&set(Some(0), "emission_shape", Plain::Whole(2)))
        .expect("a globe");
    let shape = &e.emitter(SMOKE, 0).expect("an emitter").fields[0];
    assert_eq!(shape.value, Plain::Whole(2));
    assert_eq!(shape.choices[2], "Globe");
    e.apply(&Edit::EffectField {
        field: "never_play_distance".into(),
        value: Plain::Number(50.0),
    })
    .expect("a distance");
    for edit in [
        set(None, "emitters", Plain::Whole(1)),
        set(None, "camera_mode", Plain::Whole(9)),
        set(None, "camera_mode", Plain::Number(1.0)),
        set(None, "lod", Plain::Numbers(vec![1.0])),
        set(Some(3), "emission_shape", Plain::Whole(1)),
    ] {
        e.apply(&edit).expect_err("not a value for it");
    }
    assert!(e.fields(SMOKE).expect("fields").len() >= 8);
    assert_eq!(e.effect_fields().len(), 3);
}

#[test]
fn emitters_come_and_go() {
    let mut e = open();
    let add = |like| Edit::AddEmitter { item: SMOKE, like };
    e.apply(&add(Some(0))).expect("a copy");
    e.apply(&add(None)).expect("a new one");
    let curves = |e: &EffectTag, i| {
        let v = e.emitter(SMOKE, i).expect("an emitter");
        v.curves.into_iter().map(|c| c.shape).collect::<Vec<_>>()
    };
    assert_eq!(curves(&e, 0), curves(&e, 1));
    assert_eq!(curves(&e, 2)[0], Shape::number(1.0));
    e.apply(&Edit::RemoveEmitter {
        item: SMOKE,
        emitter: 0,
    })
    .expect("a removal");
    e.apply(&Edit::Movement {
        item: SMOKE,
        emitter: 0,
        path: None,
    })
    .expect("no movement");
    assert_eq!(e.emitter(SMOKE, 0).expect("an emitter").movement, None);
    assert_eq!(time(&e).items[2].emitters, 2);
    e.apply(&Edit::AddEmitter {
        item: SOUND,
        like: None,
    })
    .expect_err("a sound has no emitters");
}

#[test]
fn a_beam_has_its_own_curves() {
    let mut e = open();
    let now = e
        .apply(&Edit::Add {
            kind: Kind::Beam,
            reference: Some(Reference {
                group: "shad".into(),
                path: "shaders\\beam".into(),
            }),
            marker: Some("muzzle".into()),
            at: Place::Event(0),
        })
        .expect("a beam");
    let at = CurveId {
        item: now[0],
        emitter: None,
        curve: CurveName::BeamWidth,
    };
    e.apply(&Edit::Curve {
        at,
        shape: numbers(keys(&[(0.0, 0.2), (1.0, 0.0)])),
    })
    .expect("a width");
    assert_eq!(e.curve(at).expect("a curve").drive, None);
    e.apply(&Edit::Drive {
        at,
        by: Drive::by(0),
    })
    .expect_err("nothing else moves it");
}

// ------------------------------------------------------ copies, templates

#[test]
fn copies_keep_their_times_curves_and_markers() {
    let from = open();
    let clip = from.copy(&[LIGHT, SOUND, SMOKE]).expect("a copy");
    assert_eq!(clip.len(), 3);
    let mut e = EffectTag::new("effects\\other", Template::Blank).expect("an effect");
    let now = e.paste(&clip, Place::Time(1.0)).expect("a paste");
    assert_eq!(now.len(), 3);
    for (id, was) in now.iter().zip([TIMES[0], TIMES[1], TIMES[2]]) {
        close(start_of(&e, *id), 1.0 + was);
    }
    let line = time(&e);
    assert_eq!(line.markers, [None, Some("muzzle".into())]);
    close(line.items[1].length.expect("a length"), 1.0);
    let curves = |e: &EffectTag, id| e.emitter(id, 0).expect("an emitter").curves;
    for (a, b) in curves(&e, now[1]).iter().zip(curves(&from, SMOKE)) {
        assert_eq!((&a.shape, a.drive), (&b.shape, b.drive));
    }
    assert!(e.undo() && !e.can_undo());
    assert!(from.copy(&[id(9, List::Parts, 0)]).is_err());
    let nothing = from.copy(&[]).expect("nothing");
    assert!(e.paste(&nothing, Place::Event(0)).is_err());
}

#[test]
fn a_paste_with_no_room_changes_nothing() {
    let mut e = open();
    let clip = e.copy(&[SOUND, SMOKE]).expect("a copy");
    e.paste(&clip, Place::Event(1)).expect_err("no room");
    assert!(!e.can_undo());
    assert_eq!(e.write().expect("a tag"), tag());
}

#[test]
fn every_template_is_a_whole_effect_but_for_its_tags() {
    for t in Template::ALL {
        let e = EffectTag::new("effects\\new", t).expect("an effect");
        let line = time(&e);
        let wants = t.wants().expect("wants");
        assert_eq!(wants.len(), line.items.len(), "{t:?}");
        assert!(line.items.iter().all(|i| i.reference.is_none()));
        assert!(e.needs().expect("tags").is_empty());
        let notes = e.notes().expect("notes");
        assert_eq!(notes.len(), line.items.len().max(1), "{t:?}: {notes:?}");
        for item in &line.items {
            assert!(wants.iter().any(|w| w.0 == item.id));
            for i in 0..item.emitters {
                for c in e.emitter(item.id, i).expect("an emitter").curves {
                    assert!(c.off < 0.005, "{t:?} {:?}: {} off", c.id, c.off);
                }
            }
        }
        let again = EffectTag::open(e.write().expect("a tag")).expect("an effect");
        assert_eq!(time(&again), line);
    }
}

#[test]
fn a_template_pastes_into_an_effect() {
    let mut e = open();
    let now = e
        .paste_template(Template::MuzzleFlash, Place::Time(3.0))
        .expect("a paste");
    assert_eq!(now.len(), 4);
    close(start_of(&e, now[0]), 3.0);
    close(start_of(&e, now[3]), 3.0 + TICK);
    all_close(&starts(&e)[..3], &TIMES[..3]);
}

// -------------------------------------------------------------------- json

#[test]
fn edits_come_from_json() {
    let edits = r#"[
        {"edit": "move", "items": [{"event": 0, "list": "parts", "index": 0}], "to": {"time": 0.1}},
        {"edit": "event", "event": 0, "chance": 0.5},
        {"edit": "add", "kind": "flare", "marker": "muzzle", "at": {"event": 0}},
        {"edit": "curve",
         "at": {"item": {"event": 2, "list": "particles", "index": 0}, "emitter": 0, "curve": "size"},
         "shape": {"shape": "number", "value": {"keys": [
            {"at": 0.0, "value": 0.1, "ease": "ease_in"}, {"at": 1.0, "value": 2.0}]}}},
        {"edit": "curve",
         "at": {"item": {"event": 2, "list": "particles", "index": 0}, "emitter": 0, "curve": "tint"},
         "shape": {"shape": "colour", "value": [1.0, 0.5, 0.0, 1.0]}},
        {"edit": "drive",
         "at": {"item": {"event": 2, "list": "particles", "index": 0}, "emitter": 0, "curve": "size"},
         "by": {"input": 0, "range": 0, "modifier": {"how": "add", "input": 9}}}
    ]"#;
    let edits: Vec<Edit> = serde_json::from_str(edits).expect("edits");
    let mut e = open();
    for edit in &edits {
        e.apply(edit).expect("an edit");
        let text = serde_json::to_string(edit).expect("text");
        assert_eq!(&serde_json::from_str::<Edit>(&text).expect("an edit"), edit);
    }
    assert_eq!(time(&e).items.len(), 5);
    assert!(serde_json::from_str::<Edit>(r#"{"edit": "remove", "item": 1}"#).is_err());
    serde_json::to_string(&time(&e)).expect("a timeline goes out as text");
}

#[test]
fn items_lie_on_rows_that_nothing_shares_at_once() {
    let mut e = open();
    let rows = |e: &EffectTag| -> Vec<(Kind, usize)> {
        time(e).items.iter().map(|i| (i.kind, i.row)).collect()
    };
    assert_eq!(
        rows(&e),
        [
            (Kind::Sound, 0),
            (Kind::Decal, 1),
            (Kind::Particles, 2),
            (Kind::Light, 3),
        ]
    );
    // A second sound at the same time needs a row, next to the first; a
    // later one goes on the first again.
    for event in [0, 2] {
        e.apply(&Edit::Add {
            kind: Kind::Sound,
            reference: None,
            marker: None,
            at: Place::Event(event),
        })
        .expect("a sound");
    }
    assert_eq!(
        rows(&e),
        [
            (Kind::Sound, 0),
            (Kind::Decal, 2),
            (Kind::Sound, 1),
            (Kind::Particles, 3),
            (Kind::Light, 4),
            (Kind::Sound, 0),
        ]
    );
}

#[test]
fn a_curve_gives_the_games_own_line_to_draw() {
    let e = open();
    let size = e.line(curve(CurveName::Size), 5).expect("a line");
    all_close(&size.values, &[0.1, 0.325, 0.55, 0.775, 1.0]);
    assert!(size.to.is_empty() && size.colours.is_empty());
    let life = e.line(curve(CurveName::Lifespan), 2).expect("a line");
    all_close(&life.values, &[1.0; 2]);
    all_close(&life.to, &[2.0; 2]);
    let tint = e.line(curve(CurveName::Tint), 2).expect("a strip");
    assert!(tint.values.is_empty());
    all_close(&tint.colours[1], &[0.2, 0.4, 0.6, 1.0]);
}

#[test]
fn an_edit_says_what_it_does() {
    let words = |text: &str| serde_json::from_str::<Edit>(text).expect("an edit").label();
    assert_eq!(
        words(r#"{"edit": "add", "kind": "light_volume", "at": {"time": 1.0}}"#),
        "add light volume"
    );
    assert_eq!(
        words(r#"{"edit": "remove", "items": []}"#),
        "remove 0 items"
    );
    assert_eq!(
        words(r#"{"edit": "effect_field", "field": "damage_radius", "value": {"number": 2.0}}"#),
        "set damage radius"
    );
}

#[test]
fn an_effect_plays_once_or_goes_back_to_an_event() {
    let mut e = open();
    assert!(time(&e).loops);
    e.apply(&Edit::PlayOnce).expect("it can play once");
    assert!(!time(&e).loops);
    e.apply(&Edit::LoopTo { event: 0 }).expect("it can repeat");
    let line = time(&e);
    assert_eq!((line.loops, line.loops_to), (true, 0));
}
