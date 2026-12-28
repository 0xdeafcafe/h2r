//! The `skybox` item on an invented level: a sky document painted, built and
//! worn by the level's own sky tag.

use map::build::{Block, TagPayload, TagSet};
use sky_edit::{Cut, GameCut, Kind, Layer, Piece};

use super::*;
use crate::tests::{base, cc, pkg, target};
use crate::{Loaded, build, check_package};

const SCENARIO: &str = r"invented\scenarios\tiny";
const DUSK: &str = r"invented\skies\dusk";
const DAWN: &str = r"invented\skies\dawn";
/// A `sky ` tag's size.
const SKY: usize = 0xac;

/// A level with so many skies, each turned by 90 degrees with one light.
fn level(skies: &[&str]) -> TagSet {
    let mut set = base();
    for g in [b"scnr", b"sky ", b"stem", b"bitm", b"shad", b"mode"] {
        set.add_group(cc(g), None, None);
    }
    for key in skybox::build::needs() {
        set.add_tag(key.group, &key.path, TagPayload::Empty).unwrap();
    }
    let mut list = Block::zeroed(skies.len() * SKIES.1 as usize);
    for (i, name) in skies.iter().enumerate() {
        let mut sky = Block::zeroed(SKY);
        let mut light = Block::zeroed(at::LIGHT);
        light.put_f32(at::LIGHT_YAW, 10.0);
        sky.put_f32(at::ROTATION, 90.0).put_f32(at::MODEL_SCALE, 7.0);
        sky.block(at::LIGHTS, 1, light);
        let id = set.add_tag(cc(b"sky "), name, TagPayload::Built(sky)).unwrap();
        list.tag_ref(i as u32 * SKIES.1, id);
    }
    let mut root = Block::zeroed(0x3e0);
    root.block(SKIES.0, skies.len() as u32, list);
    set.scenario = set.add_tag(cc(b"scnr"), SCENARIO, TagPayload::Built(root)).unwrap();
    set.globals = set.find(cc(b"matg"), "globals\\globals").unwrap();
    set
}

fn package(id: &str, sky: &Sky, tag: Option<&str>) -> Loaded {
    let text = serde_json::to_vec(sky).unwrap();
    pkg(id, &[], &[("skybox", "sources/tiny/sky.json", tag, "[\"tiny\"]")], &[("sources/tiny/sky.json", &text)])
}

fn worn(set: &TagSet, name: &str) -> Block {
    let id = set.find(cc(b"sky "), name).unwrap();
    let TagPayload::Built(block) = &set.tag(id).unwrap().payload else { panic!("a tag of blocks") };
    block.clone()
}

fn float(block: &Block, at: usize) -> f32 {
    f32::from_le_bytes(block.bytes[at..at + 4].try_into().unwrap())
}

/// The one block at `at` of `block`.
fn inside(block: &Block, at: u32) -> &Block {
    let child = block.fixups.iter().find_map(|f| match &f.kind {
        FixupKind::Block { child, .. } if f.offset == at => Some(child),
        _ => None,
    });
    child.expect("a block there")
}

#[test]
fn the_levels_sky_tag_draws_the_document() {
    let mut set = level(&[DUSK]);
    let mine = package("mine", &Sky::default(), None);
    assert!(check_package(&mine).is_empty());
    let report = build(&mut set, &[mine], &target(), None).unwrap();
    let sky = worn(&set, DUSK);
    let model = set.find(cc(b"mode"), &format!(r"{DUSK}\skybox\sky")).expect("a model of its own");
    assert!(sky.fixups.iter().any(|f| f.offset == at::MODEL && matches!(f.kind, FixupKind::TagRef(id) if id == model)));
    assert!(float(&sky, at::MODEL_SCALE) * 1_000.0 >= PAST_ANY_LEVEL * 0.99, "behind any level");
    assert_eq!(float(&sky, at::FOLLOWS), 1.0);
    assert_eq!(float(&sky, at::ROTATION), 0.0);
    // Its light is the document's.
    let own = Files::default().light(&Sky::default(), Sky::default().day.hour(0.0)).unwrap();
    let own = LevelLight::of(&own);
    let light = inside(&sky, at::LIGHTS);
    assert!((float(light, at::LIGHT_YAW) - own.azimuth.to_radians()).abs() < 1e-5);
    assert!((float(inside(light, at::PARAMETERS), 0x10) - own.power).abs() < 1e-5);
    assert!((float(&sky, at::FALLBACK) - own.fill[0].min(1.0)).abs() < 1e-5);
    // With no tag tree nobody can tell what the level was baked under.
    assert!(report.skipped.iter().any(|s| s.contains("baked light stays")), "{:?}", report.skipped);
}

#[test]
fn a_level_may_keep_its_own_light() {
    let mut set = level(&[DUSK]);
    let mut sky = Sky::default();
    sky.light.keeps_level = true;
    let report = build(&mut set, &[package("mine", &sky, None)], &target(), None).unwrap();
    let tag = worn(&set, DUSK);
    // Turned with the sky it was turned by.
    assert_eq!(float(inside(&tag, at::LIGHTS), at::LIGHT_YAW), 100.0);
    assert_eq!(float(&tag, at::FALLBACK), 0.0);
    assert!(!report.skipped.iter().any(|s| s.contains("baked light")), "{:?}", report.skipped);
}

#[test]
fn a_level_with_two_skies_is_asked_which() {
    let mut set = level(&[DUSK, DAWN]);
    let e = build(&mut set, &[package("mine", &Sky::default(), None)], &target(), None).unwrap_err();
    assert!(e.why.contains("name the one to change") && e.why.contains(DAWN), "{e}");
    let mut set = level(&[DUSK, DAWN]);
    let named = format!("sky :{DAWN}");
    build(&mut set, &[package("mine", &Sky::default(), Some(&named))], &target(), None).unwrap();
    assert_eq!(float(&worn(&set, DUSK), at::MODEL_SCALE), 7.0, "the other is left alone");
    assert_eq!(float(&worn(&set, DAWN), at::ROTATION), 0.0);
}

#[test]
fn a_sky_that_cannot_be_built_says_why() {
    let refused = |mut set: TagSet, packages: &[Loaded], why: &str| {
        let e = build(&mut set, packages, &target(), None).unwrap_err();
        assert!(e.why.contains(why), "{e}");
    };
    let plain = Sky::default();
    let two = [package("mine", &plain, None), package("theirs", &plain, None)];
    refused(level(&[DUSK]), &two, "a sky is one document");
    refused(level(&[]), &[package("mine", &plain, None)], "no sky to change");
    refused(level(&[DUSK]), &[package("mine", &plain, Some("sky :invented\\none"))], "does not have");
    let mut own = plain.clone();
    own.layers.push(Layer::new("spire", Kind::Piece(Piece::new(Cut::Own { mesh: "spire".into() }, [900.0, 0.0, 0.0]))));
    refused(level(&[DUSK]), &[package("mine", &own, None)], "spire.glb");
}

/// A level without the game's sky template, on a machine with no tag tree to
/// bring it from, has the sky on the surfaces' template, and the build says
/// what that does.
#[test]
fn a_sky_the_levels_fog_dims_is_said() {
    let mut set = level(&[DUSK]);
    let report = build(&mut set, &[package("mine", &Sky::default(), None)], &target(), None).unwrap();
    assert!(!report.skipped.iter().any(|s| s.contains("fog dims")), "{:?}", report.skipped);

    let mut set = level(&[DUSK]);
    let stem = h1_convert::shad::SKY_PICTURE.stem;
    let had = set.slots.iter_mut().find(|s| s.name.as_deref() == Some(stem)).expect("the level has it");
    had.name = Some(h1_convert::shad::ONE_ALPHA_ENV.stem.into());
    let report = build(&mut set, &[package("mine", &Sky::default(), None)], &target(), None).unwrap();
    assert!(report.skipped.iter().any(|s| s.contains("fog dims")), "{:?}", report.skipped);
}

/// With no tag tree the pieces cut from other levels are left out, and the
/// build says which.
#[test]
fn a_piece_that_is_not_there_is_left_out_and_said() {
    let (map, model, shader) = ("harbour".into(), DAWN.into(), r"invented\skies\shaders\moon".into());
    let cut = GameCut { map, model, section: 0, part: 0, bit: None, shader };
    let mut sky = Sky::default();
    sky.layers.push(Layer::new("far-moon", Kind::Piece(Piece::new(Cut::Game(cut), [900.0, 0.0, 0.0]))));
    let report = build(&mut level(&[DUSK]), &[package("mine", &sky, None)], &target(), None).unwrap();
    assert!(report.skipped.iter().any(|s| s.contains("far-moon is left out")), "{:?}", report.skipped);
}
