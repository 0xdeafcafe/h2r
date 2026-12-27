//! A line's words put in an invented map: names made up here, no disc bytes.
use hs::type_names as ty;
use tag_writers::sounds::gestalt::{SoundGestalt, blocks};

use super::*;
use crate::cinematic::install::Scripts;
use crate::import_tests::{sines, wav_of};

/// The invented map, with room for a sound to be written over.
fn map_with_sounds() -> TagSet {
    let mut set = empty_map();
    let mut g = SoundGestalt::default();
    g.push(blocks::PLAYBACKS, &[7; 0x38], false);
    g.push(blocks::PITCH_RANGES, &[9; 12], false);
    g.push(blocks::PERMUTATIONS, &[5; 16], false);
    g.install(&mut set, "invented\\gestalt").unwrap();
    set
}

/// Half a second over the map's [`LINE`], with `words`.
fn over(id: &str, words: &str) -> Loaded {
    let wav = wav_of(&sines(1, 22_050, 11_025));
    let yaml = format!("replace: true\nsubtitle: {words}\n");
    pkg(
        id,
        &[],
        &[
            ("sound", "sounds/a.wav", Some(LINE), "all"),
            ("data", "sounds/a.sound.yaml", None, "all"),
        ],
        &[("sounds/a.wav", wav.as_slice()), ("sounds/a.sound.yaml", yaml.as_bytes())],
    )
}

fn source(set: &TagSet) -> String {
    let all = scripts(set);
    let text = all.decompile(&hs::Catalog::of_map(&all).unwrap(), None).unwrap().source;
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What the map's list of subtitles has for the string `name`.
fn shown(set: &TagSet, name: &str) -> Option<String> {
    let root = block(set, set.scenario);
    let list = root.fixups.iter().find(|f| f.offset == 0x358)?;
    let FixupKind::TagRef(list) = list.kind else {
        panic!("no list");
    };
    let mut map = Map::from_reader(Cursor::new(set.build().unwrap().0)).unwrap();
    let locales = Localization::read(&mut map).unwrap();
    let list = locales.unic(&mut map, list).unwrap();
    let id = StringId(set.clone().intern(name).unwrap());
    locales.text_in(&list, id, Language::English).unwrap()
}

/// Puts a script in the map that has a unit say the line `name` of the
/// mission's dialogue, which is any of `sounds`.
fn say_by_name(set: &mut TagSet, name: &str, sounds: &[&str]) {
    let mut variants = Block::zeroed(0x10 * sounds.len());
    for (i, sound) in sounds.iter().enumerate() {
        let sound = set.find(cc(b"snd!"), sound).unwrap();
        variants.tag_ref(0x10 * i as u32 + 4, sound);
    }
    let mut line = Block::zeroed(0x10);
    line.string_id(0, name).block(4, sounds.len() as u32, variants);
    let mut dialogue = Block::zeroed(8);
    dialogue.block(0, 1, line);
    let dialogue = add(set, b"mdlg", "invented\\lines", dialogue);

    // The compiler has no name for the call that says a line, so one it
    // has, given the same two things, is made into it.
    let source = format!("(script static void talk (effect_new_on_object_marker none none {name}))");
    let empty = Scripts::read(block(set, set.scenario)).unwrap();
    let find = |t: u16, _: &str, _: &[u8]| Some(if t == ty::STRING_ID { 0 } else { u32::MAX });
    let options = hs::Options { resolve: Some(&find), ..Default::default() };
    let catalog = hs::Catalog::of_map(&empty.all).unwrap();
    let made = hs::compile(&empty.all, &catalog, &source, &options).unwrap().scenario;
    let [mut nodes, mut strings, scripts, globals, references] = made.table_bytes().map(|t| t.2);
    let called = strings.len() as u32;
    strings.extend(b"ai_play_line_on_object\0");
    for node in nodes.chunks_exact_mut(hs::Node::SIZE) {
        if node[2..4] == 41u16.to_le_bytes() {
            node[2..4].copy_from_slice(&361u16.to_le_bytes());
            if node[4..6] == 2u16.to_le_bytes() {
                node[12..16].copy_from_slice(&called.to_le_bytes());
            }
        }
    }
    let made = hs::Scenario::from_tables(&nodes, strings, &scripts, &globals, &references).unwrap();
    let id = set.scenario;
    let mut root = block(set, id).clone();
    empty.write(&made, &|_, _| None, &mut root).unwrap();
    let mut row = Block::zeroed(8);
    row.tag_ref(0, dialogue);
    root.block(0x3b0, 1, row);
    set.tag_mut(id).unwrap().payload = TagPayload::Built(root);
}

#[test]
fn a_line_a_script_plays_shows_its_words() {
    let mut set = map_with_sounds();
    let mut doc = scene("scene");
    put(&mut doc, 0, 30, say(LINE));
    put_in(&mut set, &[&doc]).unwrap();
    assert!(!source(&set).contains("cinematic_subtitle"));

    let report = build(&mut set, &[over("first", "Get down.")], &target(), None).unwrap();
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    let text = source(&set);
    assert_eq!(text.matches("(begin (cinematic_subtitle line 0.5) (sound_impulse_start").count(), 1, "{text}");
    assert_eq!(shown(&set, "line").as_deref(), Some("Get down."));

    // Other words for a line that shows some: the same subtitle.
    build(&mut set, &[over("second", "Stay down.")], &target(), None).unwrap();
    assert_eq!(source(&set).matches("cinematic_subtitle").count(), 1);
    assert_eq!(shown(&set, "line").as_deref(), Some("Stay down."));
}

#[test]
fn a_line_said_by_its_name_shows_its_words() {
    let mut set = map_with_sounds();
    say_by_name(&mut set, "l_010", &[LINE]);
    let report = build(&mut set, &[over("p", "Get down.")], &target(), None).unwrap();
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    let text = source(&set);
    assert!(text.contains("(begin (cinematic_subtitle line 0.5) (ai_play_line_on_object none none l_010))"), "{text}");
    assert_eq!(shown(&set, "line").as_deref(), Some("Get down."));
}

/// What can't be shown is said, and the line is heard all the same.
#[test]
fn a_line_with_nowhere_to_show_its_words_is_in_the_map_without_them() {
    let other = "invented\\snd\\other";
    let mut nobody = map_with_sounds();
    let mut either = map_with_sounds();
    add(&mut either, b"snd!", other, Block::zeroed(0x20));
    say_by_name(&mut either, "l_010", &[LINE, other]);
    for (set, why) in [(&mut nobody, "no script of the map plays it"), (&mut either, "\"l_010\"")] {
        let report = build(set, &[over("p", "Get down.")], &target(), None).unwrap();
        assert_eq!(report.skipped.len(), 1, "{:?}", report.skipped);
        assert!(report.skipped[0].contains(LINE) && report.skipped[0].contains(why), "{:?}", report.skipped);
        assert_eq!(report.replaced.len(), 1);
        assert_eq!(shown(set, "line"), None);
        let id = set.find(cc(b"snd!"), LINE).unwrap();
        assert_eq!(tags::sound::SoundHeader::decode(&block(set, id).bytes).unwrap().max_play_time, 500);
    }
}
