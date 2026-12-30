//! A cinematic put in an invented map: tags of invented names, no disc
//! bytes.
use std::io::Cursor;

use cine_edit::timeline::{
    Actor, Body, Camera, Clip, Effect, Event, Kind, Line, Sound, SoundSource, Spot, Stand,
    Timeline, Track, What,
};
use map::build::{Block, FixupKind, TagPayload, TagSet};
use map::{CacheType, Map, TagId};
use sound_edit::{Project, Wave};
use tags::localization::{Language, Localization, StringId};

use super::*;
use crate::build::Report;
use crate::tests::{cc, pkg, target};
use crate::{build, builder, check_package};

mod subtitle;

const HERO: &str = "invented\\hero\\hero";
const LINE: &str = "invented\\snd\\line";
const SPARK: &str = "invented\\fx\\spark";
const GRAPH: &str = "invented\\hero\\moves";
const GUN: &str = "invented\\gun\\gun";

fn add(set: &mut TagSet, group: &[u8; 4], name: &str, block: Block) -> TagId {
    set.add_group(cc(group), None, None);
    set.add_tag(cc(group), name, TagPayload::Built(block))
        .unwrap()
}

/// A map with a scenario of nothing, and the tags a scene names.
fn empty_map() -> TagSet {
    let name = "invented\\scenarios\\tiny";
    let mut set = TagSet::new(CacheType::Multiplayer, "tiny", name);
    set.globals = add(&mut set, b"matg", "globals\\globals", Block::zeroed(0x284));
    set.scenario = add(&mut set, b"scnr", name, Block::zeroed(0x3e0));
    add(&mut set, b"bipd", HERO, Block::zeroed(0x200));
    add(&mut set, b"snd!", LINE, Block::zeroed(0x20));
    add(&mut set, b"effe", SPARK, Block::zeroed(0x40));
    let mut animation = Block::zeroed(0x6c);
    animation.string_id(0, "walk");
    let mut nodes = Block::zeroed(0x40);
    nodes.string_id(0, "hips").string_id(0x20, "leg");
    // Parents: none, and the first.
    nodes.put_u16(8, u16::MAX).put_u16(0x28, 0);
    let mut graph = Block::zeroed(0xbc);
    graph
        .tag_ref(0, TagId::NULL)
        .block(0x0c, 2, nodes)
        .block(0x2c, 1, animation);
    add(&mut set, b"jmad", GRAPH, graph);
    set
}

fn scene(script: &str) -> Cinematic {
    let mut doc = Cinematic::new("The scene", "tiny");
    doc.script = script.into();
    doc.points = vec![Point {
        name: format!("{script}_wide"),
        position: [1.0, 2.0, 3.0],
        orientation: [0.5, 0.25, 0.0],
    }];
    doc.flags = vec![Flag {
        name: format!("{script}_mark"),
        position: [4.0, 5.0, 6.0],
        facing: [1.5, 0.0],
    }];
    let mut line = Timeline::new();
    line.cast.push(Actor {
        name: "hero".into(),
        object: format!("{script}_hero"),
        tag: Some(format!("bipd:{HERO}")),
        position: [7.0, 8.0, 9.0],
        yaw: 0.75,
    });
    doc = doc.with_timeline(line);
    put(
        &mut doc,
        0,
        90,
        What::Camera(Camera::new(Stand::Point {
            point: format!("{script}_wide"),
        })),
    );
    doc
}

/// Adds a clip on a track of its own.
fn put(doc: &mut Cinematic, at: u32, len: u32, what: What) {
    let line = doc.timeline.as_mut().unwrap();
    let kind = what.kind();
    let mut track = Track::new(line.new_id(), kind.name(), kind);
    if matches!(
        kind,
        Kind::Body | Kind::Dialogue | Kind::Face | Kind::Move | Kind::Weapon
    ) {
        track.actor = Some("hero".into());
    }
    let clip = Clip::new(line.new_id(), kind.name(), at, len, what);
    track.clips.push(clip);
    line.main.tracks.push(track);
}

fn walk(animation: &str) -> What {
    What::Body(Body::Animation {
        graph: GRAPH.into(),
        animation: animation.into(),
        looped: false,
        anchor: None,
    })
}

fn say(sound: &str) -> What {
    What::Dialogue(Line {
        sound: sound.into(),
        speaker: None,
        subtitle: String::new(),
    })
}

fn spark(script: &str) -> What {
    What::Effect(Effect {
        effect: SPARK.into(),
        spot: Spot::Flag {
            flag: format!("{script}_mark"),
        },
    })
}

fn package(docs: &[&Cinematic]) -> Loaded {
    package_with(docs, &[])
}

/// The cinematics, and other files of the package by path.
fn package_with(docs: &[&Cinematic], extra: &[(&str, Vec<u8>)]) -> Loaded {
    let texts: Vec<(String, String)> = docs
        .iter()
        .map(|d| (d.source_path(), d.to_yaml()))
        .collect();
    let items: Vec<_> = texts
        .iter()
        .map(|(path, _)| ("cinematic", path.as_str(), None, "all"))
        .chain(extra.iter().map(|(path, _)| ("data", *path, None, "all")))
        .collect();
    let files: Vec<_> = texts
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_bytes()))
        .chain(extra.iter().map(|(path, bytes)| (*path, bytes.as_slice())))
        .collect();
    pkg("scenes", &[], &items, &files)
}

fn put_in(set: &mut TagSet, docs: &[&Cinematic]) -> Result<Report, String> {
    build(set, &[package(docs)], &target(), None).map_err(|e| e.why)
}

fn block(set: &TagSet, id: TagId) -> &Block {
    match &set.tag(id).unwrap().payload {
        TagPayload::Built(block) => block,
        _ => panic!("not built"),
    }
}

/// The rows of the scenario's block at `at`, and how many.
fn rows(set: &TagSet, at: u32) -> (u32, &Block) {
    let root = block(set, set.scenario);
    match &root.fixups.iter().find(|f| f.offset == at).unwrap().kind {
        FixupKind::Block { count, child } => (*count, child),
        _ => panic!("no block at {at:#x}"),
    }
}

fn named(row: &[u8], at: usize, name: &str) -> bool {
    row[at..].starts_with(name.as_bytes()) && row[at + name.len()] == 0
}

fn floats<const N: usize>(row: &[u8], at: usize) -> [f32; N] {
    std::array::from_fn(|i| tags::bytes::f32_at(row, at + 4 * i))
}

/// The scripts of the finished map, read as the game's tools read them.
fn scripts(set: &TagSet) -> hs::Scenario {
    let bytes = set.build().unwrap().0;
    let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
    let scripts = hs::Scenario::read(&mut map).unwrap();
    let catalog = hs::Catalog::of_map(&scripts).unwrap();
    scripts.validate(&catalog).unwrap();
    scripts
}

fn script_names(scripts: &hs::Scenario) -> Vec<(&str, u16)> {
    let all = scripts.scripts().iter();
    all.map(|s| (s.name().unwrap(), s.kind())).collect()
}

const STARTUP: u16 = 0;
const STATIC: u16 = 3;

#[test]
fn a_scene_goes_into_a_map_that_has_no_scripts() {
    let mut set = empty_map();
    let mut doc = scene("scene");
    put(&mut doc, 0, 40, walk("walk"));
    put(&mut doc, 10, 30, say(LINE));
    put(&mut doc, 20, 10, spark("scene"));
    let report = put_in(&mut set, &[&doc]).unwrap();
    assert_eq!(report.changed.len(), 1, "{:?}", report.changed);
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);

    let (count, points) = rows(&set, 0x1e8);
    assert_eq!(count, 1);
    assert!(named(&points.bytes, 4, "scene_wide"));
    assert_eq!(
        floats::<6>(&points.bytes, 0x28),
        [1.0f32, 2.0, 3.0, 0.5, 0.25, 0.0]
    );
    // The document's flag, and one where the hero stands.
    let (count, flags) = rows(&set, 0x1e0);
    assert_eq!(count, 2);
    assert!(named(&flags.bytes, 4, "scene_mark"));
    assert_eq!(
        floats::<5>(&flags.bytes, 0x24),
        [4.0f32, 5.0, 6.0, 1.5, 0.0]
    );

    let found = scripts(&set);
    assert_eq!(
        script_names(&found),
        [("scene", STATIC), ("scene_end", STATIC)]
    );
    // Each tag the script names is in its list, and in the literal itself.
    let id = |group, path: &str| set.find(cc(group), path).unwrap();
    let mut want = [id(b"snd!", LINE), id(b"effe", SPARK), id(b"jmad", GRAPH)];
    let mut listed: Vec<TagId> = found.references().iter().map(|r| r.id()).collect();
    want.sort();
    listed.sort();
    assert_eq!(listed, want);
    let mut literals = found.nodes().iter().filter(|n| n.atom() && !n.global());
    let said = literals.find(|n| n.opcode() == 32).unwrap();
    assert_eq!(said.data(), id(b"snd!", LINE).0);
    let (_, nodes) = rows(&set, 0x238);
    let strings = nodes
        .fixups
        .iter()
        .filter(|f| f.kind == FixupKind::StringId("walk".into()));
    assert_eq!(strings.count(), 1);
}

#[test]
fn an_actor_is_placed_and_waits_for_the_script() {
    let mut set = empty_map();
    put_in(&mut set, &[&scene("one"), &scene("two")]).unwrap();
    let hero = set.find(cc(b"bipd"), HERO).unwrap();
    // One choice of biped for the two of them.
    let (count, palette) = rows(&set, 0x68);
    assert_eq!(count, 1);
    assert_eq!(palette.fixups[0].kind, FixupKind::TagRef(hero));

    let (count, placed) = rows(&set, 0x60);
    let (names, objects) = rows(&set, 0x48);
    assert_eq!((count, names), (2, 2));
    let u16_at = |b: &[u8], at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
    let u32_at = tags::bytes::u32_at;
    for (i, name) in ["one_hero", "two_hero"].iter().enumerate() {
        let row = &placed.bytes[i * 0x54..][..0x54];
        assert_eq!((u16_at(row, 0), u16_at(row, 2)), (0, i as u16));
        assert_eq!(u32_at(row, 4), 1, "not there by itself");
        assert_eq!(floats::<4>(row, 8), [7.0f32, 8.0, 9.0, 0.75]);
        assert_eq!(u32_at(row, 0x28), i as u32 + 1, "a number of its own");
        let row = &objects.bytes[i * 0x24..][..0x24];
        assert!(named(row, 0, name));
        assert_eq!((u16_at(row, 0x20), u16_at(row, 0x22)), (0, i as u16));
    }
    scripts(&set);
}

#[test]
fn everything_the_map_has_not_got_is_named_at_once() {
    let mut set = empty_map();
    let mut doc = scene("scene");
    put(&mut doc, 0, 40, say("invented\\snd\\absent"));
    let recording = "absent_walk".to_owned();
    put(&mut doc, 0, 40, What::Body(Body::Recording { recording }));
    let call = "(object_create absent_door)".to_owned();
    put(&mut doc, 5, 1, What::Event(Event { call }));
    let call = "(absent_call)".to_owned();
    put(&mut doc, 6, 1, What::Event(Event { call }));
    let line = doc.timeline.as_mut().unwrap();
    line.cast.push(Actor {
        name: "other".into(),
        object: "scene_other".into(),
        tag: Some("bipd:invented\\absent\\absent".into()),
        position: [0.0; 3],
        yaw: 0.0,
    });
    doc.start = Start::Script {
        script: "absent_intro".into(),
    };
    let before = block(&set, set.scenario).clone();
    let why = put_in(&mut set, &[&doc]).unwrap_err();
    for says in [
        "no sound \"invented\\\\snd\\\\absent\"",
        "no recording \"absent_walk\"",
        "no object \"absent_door\"",
        "`absent_call`",
        "no tag invented\\absent\\absent.bipd",
        "no script \"absent_intro\"",
        "goes in the same package",
    ] {
        assert!(why.contains(says), "{says} isn't in: {why}");
    }
    assert_eq!(*block(&set, set.scenario), before);
}

#[test]
fn a_name_the_map_has_is_not_taken_twice() {
    let doc = scene("scene");
    let mut set = empty_map();
    let mut other = scene("other");
    other.points[0].name = "scene_wide".into();
    other.points[0].position[0] = 9.0;
    // Its shot goes by the point's name.
    let line = other.timeline.as_mut().unwrap();
    line.main.tracks[0].clips[0].what = What::Camera(Camera::new(Stand::Point {
        point: "scene_wide".into(),
    }));
    let why = put_in(&mut set, &[&doc, &other]).unwrap_err();
    assert!(why.contains("camera point \"scene_wide\" already"), "{why}");

    let mut set = empty_map();
    put_in(&mut set, &[&doc]).unwrap();
    let why = put_in(&mut set, &[&doc]).unwrap_err();
    for says in ["script \"scene\" already", "object \"scene_hero\" already"] {
        assert!(why.contains(says), "{says} isn't in: {why}");
    }
}

#[test]
fn the_level_can_start_it() {
    let mut set = empty_map();
    let mut first = scene("first");
    first.start = Start::Level;
    let mut second = scene("second");
    second.start = Start::Script {
        script: "first_start".into(),
    };
    put_in(&mut set, &[&first, &second]).unwrap();
    let found = scripts(&set);
    assert_eq!(
        script_names(&found),
        [
            ("first", STATIC),
            ("first_end", STATIC),
            ("first_start", STARTUP),
            ("second", STATIC),
            ("second_end", STATIC),
        ]
    );
    let root = found.script("first_start").unwrap().root();
    let calls: Vec<u16> = found
        .reachable([root])
        .unwrap()
        .into_iter()
        .filter_map(|d| found.node(d).ok())
        .filter(|n| n.script_call())
        .map(|n| n.opcode())
        .collect();
    // Script 0 is the first, 3 the second.
    assert!(calls.contains(&0) && calls.contains(&3), "{calls:?}");
}

#[test]
fn what_is_not_played_is_said() {
    let mut set = empty_map();
    let mut doc = scene("scene");
    put(&mut doc, 0, 40, walk("run"));
    let title = cine_edit::timeline::TitleCard {
        title: "chapter".into(),
        text: String::new(),
    };
    put(&mut doc, 30, 40, What::Title(title));
    let report = put_in(&mut set, &[&doc]).unwrap();
    let [why] = &report.skipped[..] else {
        panic!("{:?}", report.skipped);
    };
    assert!(why.contains("no animation \"run\""), "{why}");
    assert!(why.contains("the title \"chapter\" isn't shown"), "{why}");
    let names = scripts(&set).builtin_names().unwrap();
    assert!(!names.values().any(|n| n == "cinematic_set_title"));
}

#[test]
fn a_map_it_is_not_for_is_left_alone() {
    let mut doc = scene("scene");
    doc.map = "elsewhere".into();
    let mut set = empty_map();
    let before = block(&set, set.scenario).clone();
    put_in(&mut set, &[&doc]).unwrap();
    assert_eq!(*block(&set, set.scenario), before);
    assert!(list(&[package(&[&doc])], &target()).is_empty());
}

#[test]
fn a_package_check_reads_the_script_with_no_map() {
    let mut doc = scene("scene");
    let call = "(level_only_call 1 2)".to_owned();
    put(&mut doc, 5, 1, What::Event(Event { call }));
    assert!(check_package(&package(&[&doc])).is_empty());
    let call = "(camera_control)".to_owned();
    put(&mut doc, 6, 1, What::Event(Event { call }));
    let found = check_package(&package(&[&doc]));
    assert_eq!(found.len(), 1);
    assert!(builder(content::package::Kind::Cinematic).is_some());
}

#[test]
fn the_cinematics_of_a_map_are_listed() {
    let mut picture = scene("picture");
    picture.timeline.as_mut().unwrap().cast.clear();
    let mut acted = scene("acted");
    acted.start = Start::Level;
    let listed = list(&[package(&[&picture, &acted])], &target());
    let short: Vec<_> = listed
        .iter()
        .map(|l| (l.script.as_str(), l.ticks, l.world, l.starts_itself))
        .collect();
    assert_eq!(
        short,
        [("picture", 90, false, false), ("acted", 90, true, true)]
    );
    assert_eq!(listed[0].end_script, "picture_end");
}

const SCORE: &str = "sounds/score";

/// Two seconds of a tone, one channel at 44,100 Hz.
fn tone() -> Wave {
    let step = std::f32::consts::TAU * 440.0 / 44_100.0;
    let sample = |i: u32| ((i as f32 * step).sin() * 12_000.0) as i16;
    Wave {
        channels: 1,
        rate: 44_100,
        pcm: (0..88_200).map(sample).collect(),
    }
}

/// A sound project that plays the tone, which it calls `file`.
fn score(file: &str) -> Vec<u8> {
    let (project, _) = Project::from_sound(file, &tone(), &[]).unwrap();
    project.to_yaml().into_bytes()
}

/// A scene that plays a second of the score, from half a second in.
fn scored() -> Cinematic {
    let mut doc = scene("scene");
    let source = SoundSource::Mix { mix: SCORE.into() };
    put(&mut doc, 10, 30, What::Sound(Sound::new(source)));
    let line = doc.timeline.as_mut().unwrap();
    line.main.tracks.last_mut().unwrap().clips[0].from = 15.0;
    doc
}

#[test]
fn a_mix_becomes_a_sound_of_the_map() {
    let mut set = empty_map();
    let sidecar = b"class: cinematic_music\n".to_vec();
    let pkg = package_with(
        &[&scored()],
        &[
            ("sounds/score.mix.yaml", score("tone.wav")),
            ("sounds/score.mix.sound.yaml", sidecar),
            ("sounds/tone.wav", tone().to_wav()),
        ],
    );
    let found: Vec<String> = check_package(&pkg).into_iter().map(|f| f.what).collect();
    assert!(found.is_empty(), "{found:?}");
    let report = build(&mut set, &[pkg], &target(), None).unwrap();
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);

    let id = set.find(cc(b"snd!"), r"cinematics\scene\score").unwrap();
    let header = tags::sound::SoundHeader::decode(&block(&set, id).bytes).unwrap();
    assert_eq!(header.class, 38, "the sidecar's");
    assert_eq!(header.max_play_time, 1000, "as long as the clip");

    let found = scripts(&set);
    let mut literals = found.nodes().iter().filter(|n| n.atom() && !n.global());
    let played = literals.find(|n| n.opcode() == 32).unwrap();
    assert_eq!(played.data(), id.0);
    assert!(found.references().iter().any(|r| r.id() == id));
}

#[test]
fn a_mix_plays_the_stretch_its_clip_has() {
    let files: Files = [
        ("sounds/score.mix.yaml".to_owned(), score("sounds/tone.wav")),
        ("sounds/tone.wav".to_owned(), tone().to_wav()),
    ]
    .into();
    let sound = |from: f64, gains: Vec<f64>| Mixed {
        tag: "a".into(),
        mix: SCORE.into(),
        from,
        gains,
    };
    let (project, pool) = Project::from_sound("tone", &tone(), &[]).unwrap();
    let output = sound_edit::mixdown::Output::default();
    let whole = sound_edit::mixdown::mixdown(&project, &pool, None, &output)
        .unwrap()
        .wave;

    // Two ticks from half a second in, faded to nothing.
    let made = mixes::made(&[sound(0.5, vec![1.0, 0.5, 0.0])], &files).unwrap();
    let clip = &made[0].clip;
    assert_eq!((clip.channels, clip.rate, clip.frames()), (2, 44_100, 2940));
    assert!(made[0].note.is_none(), "{:?}", made[0].note);
    for (i, frame) in clip.pcm.chunks_exact(2).enumerate() {
        let gain = 1.0 - i as f64 / 2940.0;
        for (c, &got) in frame.iter().enumerate() {
            let want = f64::from(whole.pcm[(22_050 + i) * 2 + c]) * gain;
            let off = (f64::from(got) - want).abs();
            assert!(off <= 0.51, "frame {i}: {got}, not {want}");
        }
    }

    // A clip longer than the mix ends with it.
    let made = mixes::made(&[sound(1.9, vec![1.0; 31])], &files).unwrap();
    assert_eq!(made[0].clip.frames(), 88_200 - 83_790);
    let made = mixes::made(&[sound(0.0, vec![100.0; 31])], &files).unwrap();
    let note = made[0].note.as_deref().unwrap_or_default();
    assert!(note.contains("too loud"), "{note:?}");
    let Err(why) = mixes::made(&[sound(3.0, vec![1.0; 31])], &files) else {
        panic!("it starts after the mix is over");
    };
    assert!(why[0].contains("is over before"), "{why:?}");
}

#[test]
fn a_mix_without_its_files_says_which() {
    let score = score("sounds/tone.wav");
    let cases: [(Vec<(&str, Vec<u8>)>, &str); 2] = [
        (Vec::new(), "no sound project \"sounds/score.mix.yaml\""),
        (
            vec![("sounds/score.mix.yaml", score)],
            "no file \"sounds/tone.wav\"",
        ),
    ];
    for (files, says) in cases {
        let found = check_package(&package_with(&[&scored()], &files));
        assert_eq!(found.len(), 1);
        assert!(found[0].what.contains(says), "{}", found[0].what);

        let mut set = empty_map();
        let before = block(&set, set.scenario).clone();
        let pkg = package_with(&[&scored()], &files);
        let why = build(&mut set, &[pkg], &target(), None).unwrap_err().why;
        assert!(why.contains(says), "{why}");
        assert_eq!(*block(&set, set.scenario), before);
        assert!(set.find(cc(b"snd!"), r"cinematics\scene\score").is_none());
    }
}

/// A scene with a title and a line, each with its own words.
fn worded(script: &str) -> Cinematic {
    let mut doc = scene(script);
    let title = cine_edit::timeline::TitleCard {
        title: "chapter".into(),
        text: format!("{script}, a chapter"),
    };
    put(&mut doc, 30, 90, What::Title(title));
    let line = doc.timeline.as_mut().unwrap();
    let clip = &mut line.main.tracks.last_mut().unwrap().clips[0];
    clip.fade_in.ticks = 15;
    clip.fade_out.ticks = 30;
    let line = Line {
        sound: LINE.into(),
        speaker: None,
        subtitle: format!("{script} says so."),
    };
    put(&mut doc, 10, 45, What::Dialogue(line));
    doc
}

#[test]
fn titles_and_subtitles_are_words_of_the_map() {
    let mut set = empty_map();
    let report = put_in(&mut set, &[&worded("one"), &worded("two")]).unwrap();
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);

    let (count, titles) = rows(&set, 0x1f0);
    assert_eq!(count, 2);
    for row in titles.bytes.chunks_exact(0x24) {
        // Fades in over half a second, starts to go at two, for one more.
        assert_eq!(floats::<3>(row, 0x18), [0.5f32, 2.0, 1.0]);
        assert_eq!([4, 6, 8, 10].map(|at| i16::from_le_bytes([row[at], row[at + 1]])), [422, 0, 480, 590], "where the campaign has its own");
        assert_eq!((row[0xc], row[0xe]), (1, 9));
    }
    let list = |at: u32| {
        let root = block(&set, set.scenario);
        let found = root.fixups.iter().find(|f| f.offset == at).unwrap();
        match found.kind {
            FixupKind::TagRef(id) => id,
            _ => panic!("no list at {at:#x}"),
        }
    };
    let lists = [list(0x200), list(0x358)];
    let found = scripts(&set);
    let literals = |t: u16| -> Vec<u32> {
        let nodes = found.nodes().iter();
        nodes
            .filter(|n| n.live() && n.atom() && !n.global() && n.opcode() == t)
            .map(|n| n.data())
            .collect()
    };
    assert_eq!(literals(16), [0, 1], "each its own title");

    let bytes = set.build().unwrap().0;
    let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
    let locales = Localization::read(&mut map).unwrap();
    let [titles, subtitles] = lists.map(|id| locales.unic(&mut map, id).unwrap());
    for script in ["one", "two"] {
        let mut text = |list, name: String| {
            let id = StringId(set.intern(&name).unwrap());
            (id, locales.text_in(list, id, Language::English).unwrap())
        };
        let (_, title) = text(&titles, format!("{script}_chapter"));
        assert_eq!(title, Some(format!("{script}, a chapter")));
        let (id, said) = text(&subtitles, format!("{script}_line_1"));
        assert_eq!(said, Some(format!("{script} says so.")));
        assert!(literals(11).contains(&id.0), "the script names it");
    }
}

/// Goes four along y from tick 0 to 20.
fn go() -> What {
    let text = r#"{"travel": {
        "path": [
            {"position": [2.0, 1.0, 0.0], "handle_out": [0.0, 1.3333333, 0.0]},
            {"position": [2.0, 5.0, 0.0], "handle_in": [0.0, -1.3333333, 0.0]}
        ],
        "along": {"keys": [{"at": 0, "value": 0}, {"at": 20, "value": 1}]}
    }}"#;
    What::Move(serde_json::from_str(text).unwrap())
}

fn hero_nodes() -> Vec<anim_edit::Node> {
    let node = |name: &str, parent| anim_edit::Node {
        name: Some(name.into()),
        parent,
    };
    vec![node("hips", -1), node("leg", 0)]
}

/// The animation "stride" for the hero's graph: 11 frames in place, hips
/// half up, and a leg that swings a tenth a frame.
fn stride() -> (String, Vec<u8>) {
    stride_by(0.0)
}

/// The same, with the hips `along` by its last frame.
fn stride_by(along: f32) -> (String, Vec<u8>) {
    use anim_edit::{AnimDoc, ClipKind, Operation, Source};
    use tags::anim_keys::Kind;
    let mut doc = AnimDoc::new("stride".into(), 11, hero_nodes()).unwrap();
    for (node, kind, frame, value) in [
        (0, Kind::Rotation, 0, [0.0, 0.0, 0.0, 1.0]),
        (0, Kind::Translation, 0, [0.0, 0.0, 0.5, 0.0]),
        (1, Kind::Translation, 0, [0.0; 4]),
        (1, Kind::Translation, 10, [1.0, 0.0, 0.0, 0.0]),
    ] {
        doc.set_key(node, kind, frame, value, None).unwrap();
    }
    if along != 0.0 {
        let there = [along, 0.0, 0.5, 0.0];
        doc.set_key(0, Kind::Translation, 10, there, None).unwrap();
    }
    let operation = Operation::Add {
        mode: "combat".into(),
        class: "any".into(),
        weapon_type: "any".into(),
        action: "stride".into(),
        kind: ClipKind::Base,
    };
    let source = Source::from_doc(GRAPH.to_owned(), operation, &doc);
    let yaml = source.to_yaml().unwrap();
    ("stride.anim.yaml".to_owned(), yaml.into_bytes())
}

/// A package that brings "stride", and then a scene.
fn striding(doc: &Cinematic) -> Loaded {
    let (path, stride) = stride();
    let (source, text) = (doc.source_path(), doc.to_yaml());
    pkg(
        "scenes",
        &[],
        &[
            ("animation", &path, Some(GRAPH), "all"),
            ("cinematic", &source, None, "all"),
        ],
        &[(&path, &stride), (&source, text.as_bytes())],
    )
}

#[test]
fn an_actor_goes_its_way_in_an_animation_of_the_map() {
    use tags::anim::AnimationGraph;

    let mut doc = scene("scene");
    let stride = What::Body(Body::Animation {
        graph: GRAPH.into(),
        animation: "stride".into(),
        looped: true,
        anchor: None,
    });
    put(&mut doc, 0, 60, stride);
    put(&mut doc, 10, 20, go());
    let mut set = empty_map();
    let report = build(&mut set, &[striding(&doc)], &target(), None).unwrap();
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);

    let id = set
        .find(cc(b"jmad"), r"cinematics\scene\hero_walk")
        .expect("the walk's own graph");
    let named = scripts(&set)
        .nodes()
        .iter()
        .any(|n| n.live() && n.opcode() == hs::type_names::ANIMATION_GRAPH && n.data() == id.0);
    assert!(named, "the script plays it");

    let mut map = Map::from_reader(Cursor::new(set.build().unwrap().0)).unwrap();
    let graph = AnimationGraph::read(&mut map, id).unwrap();
    assert_eq!((graph.nodes.len(), graph.animations.len()), (2, 1));
    assert!(graph.modes.is_empty() && graph.inheritance.is_empty());
    let resource = &graph.resources[0];
    let offset = resource.pointer.unwrap().offset;
    let data = map
        .read_file_range(offset.into(), resource.size.into())
        .unwrap();
    assert_eq!(graph.engine_problems(0, &data), Vec::<String>::new());
    let clip = graph.clip_from_resource(0, &data).unwrap();
    // The way's 21 places, and two more so that the script ends it.
    assert_eq!(clip.frame_count(), 23);
    // It starts at the scene's tick 10, so the leg is ten frames in, and
    // starts over a frame later. It faces y, the way it goes.
    for (frame, along, leg) in [
        (0, 0.0, 1.0),
        (1, 0.2, 0.0),
        (5, 1.0, 0.4),
        (20, 4.0, 0.8),
        (22, 4.0, 0.8),
    ] {
        let pose = clip.sample_frame(frame).unwrap();
        for (node, want) in [[along, 0.0, 0.5], [leg, 0.0, 0.0]].iter().enumerate() {
            let made = pose.nodes[node].translation;
            let off = made
                .iter()
                .zip(want)
                .map(|(a, b): (&f32, &f32)| (a - b).abs());
            let off = off.fold(0.0, f32::max);
            assert!(
                off <= 0.003,
                "frame {frame} node {node}: {made:?}, want {want:?} within 0.003"
            );
        }
        let turn = pose.nodes[0].rotation[3].abs();
        assert!(turn > 0.999, "frame {frame}: turned, w {turn}");
    }
}

/// A turn about z.
fn about(degrees: f32) -> [f32; 4] {
    let (s, c) = (degrees.to_radians() / 2.0).sin_cos();
    [0.0, 0.0, s, c]
}

/// The overlay "talk" for the hero's graph. His leg does for a jaw: it turns
/// 20 degrees further.
fn talk() -> (String, Vec<u8>) {
    use anim_edit::{AnimDoc, ClipKind, Operation, Source};
    use tags::anim_keys::Kind;
    let mut doc = AnimDoc::new("talk".into(), 1, hero_nodes()).unwrap();
    doc.set_key(1, Kind::Rotation, 0, about(20.0), None)
        .unwrap();
    let operation = Operation::Add {
        mode: "any".into(),
        class: "any".into(),
        weapon_type: "any".into(),
        action: "talk".into(),
        kind: ClipKind::Overlay,
    };
    let source = Source::from_doc(GRAPH.to_owned(), operation, &doc);
    let yaml = source.to_yaml().unwrap();
    ("talk.anim.yaml".to_owned(), yaml.into_bytes())
}

/// Gives the hero a model, whose leg rests turned by 30 degrees.
fn give_model(set: &mut TagSet) {
    let mut bones = Block::zeroed(0xc0);
    for (at, name, parent, turn) in [(0, "hips", u16::MAX, 0.0), (0x60, "leg", 0, 30.0)] {
        bones.string_id(at, name).put_u16(at as usize + 4, parent);
        for (k, v) in about(turn).into_iter().enumerate() {
            bones.put_f32(at as usize + 0x18 + 4 * k, v);
        }
        bones.put_f32(at as usize + 0x28, 1.0);
    }
    let mut drawn = Block::zeroed(0x84);
    drawn.block(0x48, 2, bones);
    let drawn = add(set, b"mode", HERO, drawn);
    let mut model = Block::zeroed(0xfc);
    let graph = set.find(cc(b"jmad"), GRAPH).unwrap();
    model.tag_ref(0, drawn).tag_ref(0x10, graph);
    let model = add(set, b"hlmt", HERO, model);
    let hero = set.find(cc(b"bipd"), HERO).unwrap();
    let TagPayload::Built(hero) = &mut set.tag_mut(hero).unwrap().payload else {
        panic!("not built");
    };
    hero.tag_ref(0x34, model);
}

/// A scene in which the hero strides for 60 ticks, goes his way from 10 to
/// 30, and opens his mouth from 15 to 25 and again from 40 to 50.
fn talking() -> Cinematic {
    let mut doc = scene("scene");
    let stride = What::Body(Body::Animation {
        graph: GRAPH.into(),
        animation: "stride".into(),
        looped: true,
        anchor: None,
    });
    put(&mut doc, 0, 60, stride);
    put(&mut doc, 10, 20, go());
    let open = r#"{"mouth": {"open": {"keys": [{"at": 0, "value": 0}, {"at": 10, "value": 1}]}}}"#;
    for at in [15, 40] {
        put(
            &mut doc,
            at,
            10,
            What::Face(serde_json::from_str(open).unwrap()),
        );
    }
    doc
}

/// The package of `doc`, with "stride" and maybe "talk" before it.
fn talking_package(doc: &Cinematic, with_talk: bool) -> Loaded {
    let (path, stride) = stride();
    let (talk_path, talk) = talk();
    let (source, text) = (doc.source_path(), doc.to_yaml());
    let mut items = vec![("animation", path.as_str(), Some(GRAPH), "all")];
    if with_talk {
        items.push(("animation", talk_path.as_str(), Some(GRAPH), "all"));
    }
    items.push(("cinematic", source.as_str(), None, "all"));
    pkg(
        "scenes",
        &[],
        &items,
        &[
            (&path, &stride),
            (&talk_path, &talk),
            (&source, text.as_bytes()),
        ],
    )
}

/// The one clip of a graph of the built map.
fn only_clip(set: &TagSet, path: &str) -> tags::anim_sample::AnimationClip {
    let (graph, data) = only(set, path);
    graph.clip_from_resource(0, &data).unwrap()
}

/// A graph of the built map with one clip, and the clip's bytes.
fn only(set: &TagSet, path: &str) -> (tags::anim::AnimationGraph, Vec<u8>) {
    let id = set.find(cc(b"jmad"), path).expect(path);
    let mut map = Map::from_reader(Cursor::new(set.build().unwrap().0)).unwrap();
    let graph = tags::anim::AnimationGraph::read(&mut map, id).unwrap();
    assert_eq!(graph.animations.len(), 1);
    let resource = &graph.resources[0];
    let offset = resource.pointer.unwrap().offset;
    let data = map
        .read_file_range(offset.into(), resource.size.into())
        .unwrap();
    assert_eq!(graph.engine_problems(0, &data), Vec::<String>::new());
    (graph, data)
}

/// Has "stride", the last clip of the hero's graph, move him a tenth a
/// frame, as a clip of the game's own does.
fn give_moves(set: &mut TagSet) {
    use tags::anim::{ANIMATION_SIZE, RESOURCE_SIZE, hdr};
    fn child(block: &mut Block, at: usize) -> &mut Block {
        let row = block.fixups.iter_mut().find(|f| f.offset as usize == at);
        match &mut row.unwrap().kind {
            FixupKind::Block { child, .. } => child,
            _ => panic!("no block at {at:#x}"),
        }
    }
    let (kind, moves) = tags::anim_move::write(&[[0.1, 0.0, 0.0, 0.0]; 11]);
    let id = set.find(cc(b"jmad"), GRAPH).unwrap();
    let TagPayload::Built(graph) = &mut set.tag_mut(id).unwrap().payload else {
        panic!("not built");
    };
    let clips = child(graph, hdr::ANIMATIONS);
    let at = clips.bytes.len() - ANIMATION_SIZE;
    clips.bytes[at + 0x11] = kind;
    clips.put_u16(at + 0x3e, moves.len() as u16);
    let resources = child(graph, hdr::RESOURCES);
    let at = resources.bytes.len() - RESOURCE_SIZE;
    let raw = resources
        .fixups
        .iter()
        .find(|f| f.offset as usize == at + 8);
    let FixupKind::Raw(map::build::RawRef::Local(raw)) = raw.unwrap().kind else {
        panic!("its bytes are not this build\x27s");
    };
    let bytes = &mut set.raw[raw.0].bytes;
    bytes.extend(moves);
    let size = bytes.len() as u32;
    let TagPayload::Built(graph) = &mut set.tag_mut(id).unwrap().payload else {
        panic!("not built");
    };
    child(graph, hdr::RESOURCES).put_u32(at + 4, size);
}

#[test]
fn an_actors_mouth_moves_as_he_goes_and_as_he_stands() {
    let mut set = empty_map();
    give_model(&mut set);
    let report = build(
        &mut set,
        &[talking_package(&talking(), true)],
        &target(),
        None,
    )
    .unwrap();
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    // No animation of the Body track turns the leg, so it is at rest, 30
    // degrees round, under what the mouth adds.
    let goes = only_clip(&set, r"cinematics\scene\hero_walk");
    let stands = only_clip(&set, r"cinematics\scene\hero_walk_2");
    assert_eq!((goes.frame_count(), stands.frame_count()), (23, 33));
    for (what, clip, frame, along, want) in [
        ("on his way, before", &goes, 5, 1.0, 30.0),
        ("on his way, half open", &goes, 10, 2.0, 40.0),
        ("on his way, after", &goes, 15, 3.0, 30.0),
        ("standing, before", &stands, 10, 0.0, 30.0),
        ("standing, half open", &stands, 15, 0.0, 40.0),
        ("standing, after", &stands, 20, 0.0, 30.0),
    ] {
        let nodes = clip.sample_frame(frame).unwrap().nodes;
        let [_, _, z, w] = nodes[1].rotation;
        let turned = 2.0 * z.atan2(w).to_degrees();
        // Both ways to write a turn are one.
        let off = (turned - want + 180.0).rem_euclid(360.0) - 180.0;
        assert!(
            off.abs() < 0.5,
            "{what}: turned {turned}, want {want} within 0.5"
        );
        let x = nodes[0].translation[0];
        assert!(
            (x - along).abs() < 0.01,
            "{what}: at {x}, want {along} within 0.01"
        );
    }
}

/// The hero says the same line on his way under a Face clip, and again with
/// none over it.
#[test]
fn a_line_under_a_face_clip_is_a_copy_that_moves_no_mouth() {
    let mut set = empty_map();
    give_model(&mut set);
    let line = set.find(cc(b"snd!"), LINE).unwrap();
    let mut doc = talking();
    put(&mut doc, 15, 10, say(LINE));
    put(&mut doc, 52, 8, say(LINE));
    let build_in = |set: &mut TagSet, doc: &Cinematic| {
        build(set, &[talking_package(doc, true)], &target(), None)
    };
    let report = build_in(&mut set, &doc).unwrap();
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    let quiet = set.find(cc(b"snd!"), r"cinematics\scene\line").unwrap();
    let header = |id| tags::sound::SoundHeader::decode(&block(&set, id).bytes).unwrap();
    let (of, copy) = (header(line), header(quiet));
    assert_eq!((of.extra_info, copy.extra_info), (0, u16::MAX));
    let extra_info = of.extra_info;
    assert_eq!(tags::sound::SoundHeader { extra_info, ..copy }, of);

    let found = scripts(&set);
    // The sounds a script names, in its order.
    let sounds_of = |script: &str| -> Vec<u32> {
        let root = found.script(script).unwrap().root();
        let mut nodes: Vec<_> = found.reachable([root]).unwrap().into_iter().collect();
        nodes.sort_by_key(|d| d.slot());
        nodes
            .into_iter()
            .map(|d| found.node(d).unwrap())
            .filter(|n| n.atom() && !n.global() && n.opcode() == 32)
            .map(|n| n.data())
            .collect()
    };
    assert_eq!(sounds_of("scene"), [quiet.0, line.0], "what is played");
    assert_eq!(sounds_of("scene_end"), [quiet.0, line.0], "what a stop ends");

    // A line the map hasn't got is still named.
    let mut set = empty_map();
    give_model(&mut set);
    let mut doc = talking();
    put(&mut doc, 15, 10, say("invented\\snd\\absent"));
    let why = build_in(&mut set, &doc).unwrap_err().why;
    assert!(why.contains("no sound \"invented"), "{why}");
}

/// A cinematic takes sounds and animations as the package leaves them, so
/// where it is in the manifest makes no difference.
#[test]
fn a_cinematic_goes_in_after_what_its_package_brings() {
    let mut set = empty_map();
    give_model(&mut set);
    let mut package = talking_package(&talking(), true);
    package.package.manifest.items.reverse();
    let report = build(&mut set, &[package], &target(), None).unwrap();
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    let walk = set.find(cc(b"jmad"), r"cinematics\scene\hero_walk");
    assert!(walk.is_some());
}

/// Two strides one after the other, with a mouth over them. Each takes the
/// hips one along, and the game moves him a tenth a frame besides.
#[test]
fn what_an_animation_moves_an_actor_by_is_kept_where_he_stands() {
    let mut set = empty_map();
    give_model(&mut set);
    let ((path, stride), (talk_path, talk)) = (stride_by(1.0), talk());
    let items = [&talk_path, &path].map(|p| ("animation", p.as_str(), Some(GRAPH), "all"));
    let files: [(&str, &[u8]); 2] = [(&talk_path, &talk), (&path, &stride)];
    build(
        &mut set,
        &[pkg("moves", &[], &items, &files)],
        &target(),
        None,
    )
    .unwrap();
    give_moves(&mut set);
    let open = r#"{"mouth": {"open": {"keys": [{"at": 0, "value": 0}, {"at": 10, "value": 1}]}}}"#;
    let mut stands = scene("scene");
    put(&mut stands, 0, 10, walk("stride"));
    put(&mut stands, 10, 10, walk("stride"));
    put(
        &mut stands,
        5,
        10,
        What::Face(serde_json::from_str(open).unwrap()),
    );
    let mut goes = scene("goes");
    put(&mut goes, 0, 20, walk("stride"));
    put(&mut goes, 0, 20, go());
    put_in(&mut set, &[&stands, &goes]).unwrap();

    let moved = |path: &str| {
        let (graph, data) = only(&set, path);
        let clip = &graph.animations[0];
        let steps = tags::anim_move::steps(clip, &data).unwrap();
        (clip.frame_info_type, tags::anim_move::path(&steps))
    };
    let path = r"cinematics\scene\hero_walk";
    let (kind, along) = moved(path);
    assert_eq!((kind, along.len()), (1, 23));
    let clip = only_clip(&set, path);
    // The second starts where the hips were a tick before it, 0.9 along.
    for (frame, hips, by) in [
        (0, 0.0, 0.0),
        (5, 0.5, 0.5),
        (10, 0.9, 1.0),
        (15, 1.4, 1.5),
        (22, 1.9, 2.0),
    ] {
        let x = clip.sample_frame(frame).unwrap().nodes[0].translation[0];
        assert!(
            (x - hips).abs() < 0.01,
            "frame {frame}: the hips at {x}, want {hips} within 0.01"
        );
        let x = along[frame][0];
        assert!(
            (x - by).abs() < 0.001,
            "frame {frame}: moved {x}, want {by} within 0.001"
        );
    }
    // On a way he is where the way has him.
    assert_eq!(moved(r"cinematics\goes\hero_walk"), (0, Vec::new()));
}

#[test]
fn a_mouth_needs_a_face_that_opens() {
    let doc = talking();
    let mut set = empty_map();
    let build_with = |set: &mut TagSet| {
        let package = talking_package(&doc, false);
        build(set, &[package], &target(), None).map_err(|e| e.why)
    };
    let why = build_with(&mut set).unwrap_err();
    let says = "the mouth of scene_hero: it has no model";
    assert_eq!(why.matches(says).count(), 1, "{says}, once, in {why}");
    let mut set = empty_map();
    give_model(&mut set);
    let why = build_with(&mut set).unwrap_err();
    let says = "the mouth of scene_hero: it has no animation \"talk\" or \"mouth_open\"";
    assert_eq!(why.matches(says).count(), 1, "{says}, once, in {why}");
}

#[test]
fn a_way_needs_its_animations() {
    let mut doc = scene("scene");
    put(&mut doc, 0, 15, walk("nope"));
    let lost = What::Body(Body::Animation {
        graph: r"invented\none".into(),
        animation: "walk".into(),
        looped: false,
        anchor: None,
    });
    put(&mut doc, 15, 15, lost);
    put(&mut doc, 0, 20, go());
    let mut set = empty_map();
    let before = block(&set, set.scenario).clone();
    let why = put_in(&mut set, &[&doc]).unwrap_err();
    for says in [
        format!("no animation \"nope\" in {GRAPH}"),
        format!("no animation graph {:?}", r"invented\none"),
    ] {
        assert_eq!(why.matches(&says).count(), 1, "{says}, once, in {why}");
    }
    assert_eq!(*block(&set, set.scenario), before);
    assert!(
        set.find(cc(b"jmad"), r"cinematics\scene\hero_walk")
            .is_none()
    );
}

fn hold(weapon: &str) -> What {
    What::Weapon(cine_edit::timeline::Weapon {
        weapon: Some(weapon.into()),
    })
}

#[test]
fn a_weapon_is_placed_and_goes_in_the_hand_its_holder_has() {
    for (named_hand, want) in [
        (None, "right_hand"),
        (Some("right_hand_elite"), "right_hand_elite"),
    ] {
        let mut set = empty_map();
        let gun = add(&mut set, b"weap", GUN, Block::zeroed(0x31c));
        if let Some(name) = named_hand {
            let hero = set.find(cc(b"bipd"), HERO).unwrap();
            let TagPayload::Built(hero) = &mut set.tag_mut(hero).unwrap().payload else {
                panic!("not built");
            };
            hero.string_id(0x158, name);
        }
        let mut doc = scene("scene");
        put(&mut doc, 10, 20, hold(GUN));
        let report = put_in(&mut set, &[&doc]).unwrap();
        assert!(report.skipped.is_empty(), "{:?}", report.skipped);

        let (count, palette) = rows(&set, 0x98);
        assert_eq!(count, 1);
        assert_eq!(palette.fixups[0].kind, FixupKind::TagRef(gun));
        let (count, placed) = rows(&set, 0x90);
        assert_eq!(count, 1);
        let u32_at = tags::bytes::u32_at;
        assert_eq!(u32_at(&placed.bytes, 4), 1, "not there by itself");
        assert_eq!(placed.bytes[0x2e], 2, "a weapon");
        let (count, objects) = rows(&set, 0x48);
        assert_eq!(count, 2);
        assert!(named(&objects.bytes[0x24..], 0, "scene_held"));

        let found = scripts(&set);
        let hands = found
            .nodes()
            .iter()
            .filter(|n| n.live() && n.atom() && n.opcode() == hs::type_names::STRING_ID)
            .map(|n| found.string(n.string_offset()).unwrap())
            .filter(|s| !s.is_empty());
        assert_eq!(hands.collect::<Vec<_>>(), [want]);
    }
}

#[test]
fn a_weapon_the_map_has_not_got_is_named() {
    let mut set = empty_map();
    let mut doc = scene("scene");
    put(&mut doc, 10, 20, hold(GUN));
    let why = put_in(&mut set, &[&doc]).unwrap_err();
    assert!(why.contains(&format!("no tag {GUN}.weap")), "{why}");
}

#[test]
fn a_light_is_a_lamp_in_the_map() {
    use cine_edit::timeline::Light;
    let mut set = empty_map();
    let mut doc = scene("scene");
    let light = Light {
        spot: Spot::Flag {
            flag: "scene_mark".into(),
        },
        colour: Keyed::Fixed([1.0, 0.5, 0.0]),
        brightness: Keyed::Fixed(2.0),
        reach: Keyed::Fixed(4.0),
    };
    put(&mut doc, 30, 40, What::Light(light));
    let report = put_in(&mut set, &[&doc]).unwrap();
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);

    let compiled = doc.compiled();
    let [lamp] = &compiled.lamps[..] else {
        panic!("{:?}", compiled.lamps);
    };
    let light = set.find(cc(b"ligh"), &lamp.tag).expect("its light");
    let object = set.find(cc(b"scen"), &lamp.tag).expect("its object");
    let bytes = &block(&set, light).bytes;
    assert_eq!(bytes[4..6], [0, 0], "a sphere");
    assert_eq!(floats::<2>(bytes, 0x08), [1.0, 1.0]);
    assert_eq!(floats::<2>(bytes, 0x18), [4.0, 4.0]);
    assert_eq!(floats::<3>(bytes, 0x64), [1.0, 0.5, 0.0]);
    assert_eq!(floats::<2>(bytes, 0x70), [2.0, 2.0]);
    let attached = block(&set, object).fixups.iter().find(|f| f.offset == 0x94);
    let Some(FixupKind::Block { count: 1, child }) = attached.map(|f| &f.kind) else {
        panic!("{attached:?}");
    };
    assert!(child.fixups.iter().any(|f| f.kind == FixupKind::TagRef(light)));

    // Placed as scenery that waits for the script, under its own name.
    let (count, palette) = rows(&set, 0x58);
    assert_eq!(count, 1);
    assert_eq!(palette.fixups[0].kind, FixupKind::TagRef(object));
    let (count, placed) = rows(&set, 0x50);
    assert_eq!(count, 1);
    assert_eq!(tags::bytes::u32_at(&placed.bytes, 4), 1, "not there by itself");
    let (count, names) = rows(&set, 0x48);
    assert_eq!(count, 2, "the hero's and the lamp's");
    assert!(named(&names.bytes[0x24..], 0, &lamp.object));
    assert_eq!(names.bytes[0x24 + 0x20..][..2], [6, 0]);

    let scripts = scripts(&set);
    let calls = scripts.builtin_names().unwrap();
    for call in ["object_create", "object_teleport", "object_destroy"] {
        assert!(calls.values().any(|n| n == call), "no {call}");
    }
}
