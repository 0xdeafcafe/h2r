//! The concept rules on an invented block-out: the passes' pixels and
//! legend, adherence on known pictures, and what a request may send.

use std::collections::BTreeMap;

use blockout_build::{Document, Starter};
use reference_kit::brief::{Brief, For};

use super::adherence;
use super::passes::{self, BACKGROUND, BACKGROUND_RGB, Eye, id_of};
use super::*;

/// A floor plate and a block on it.
pub(crate) const YARD: &str = "map: yard\nbase: coagulation\ngrid: 16\nbrushes:\n  - {id: floor, shape: floor_plate, size: [1000, 1000, 16], at: [-5, -5, -0.16]}\n  - {id: block, shape: block, size: [128, 128, 128], at: [0, 0, 0]}\n";

fn yard() -> (Document, blockout_build::Built) {
    let doc = Document::parse(YARD).unwrap();
    let built = blockout_build::build(&doc, &Starter::builtin().unwrap()).unwrap();
    (doc, built)
}

/// Looking at the block's -y face from in front of it and above.
fn eye(w: u32, h: u32) -> Eye {
    let from = [0.64, -6.0, 3.0];
    let at = [0.64, 0.64, 0.64];
    Eye::new(from, [at[0] - from[0], at[1] - from[1], at[2] - from[2]], 60.0, w, h).unwrap()
}

#[test]
fn the_id_pass_names_the_front_face_and_the_clay_draws_it_in_its_role_grey() {
    let (doc, built) = yard();
    let p = passes::render(&doc, &built, &eye(64, 64));
    let at = |x: usize, y: usize| p.ids[y * 64 + x];
    // The middle sees the block's front wall; the bottom middle the floor
    // plate in front of it; the top corner the sky, which is background.
    assert_eq!(at(32, 32), id_of(1, "wall"));
    assert_eq!(at(32, 63), id_of(0, "floor"));
    assert_eq!(at(0, 0), BACKGROUND);
    assert_eq!(&p.clay[0..3], &BACKGROUND_RGB);
    assert_ne!(&p.clay[(32 * 64 + 32) * 4..(32 * 64 + 32) * 4 + 3], &BACKGROUND_RGB);
    // The legend names every ID drawn, by brush and role, and no other.
    let named: Vec<(String, &str)> = p.legend.iter().map(|l| (l.brush.clone(), l.role)).collect();
    assert!(named.contains(&("block".into(), "wall")), "{named:?}");
    assert!(named.contains(&("block".into(), "floor")), "the block's top: {named:?}");
    assert!(named.contains(&("floor".into(), "floor")), "{named:?}");
    let drawn: u64 = p.legend.iter().map(|l| l.pixels).sum();
    assert_eq!(drawn as usize, p.ids.iter().filter(|&&i| i != BACKGROUND).count());
    // The PNG form reads back to the same IDs.
    assert_eq!(passes::ids_of_rgba(&p.id_rgba()), p.ids);
    // The same view of the same document draws the same pixels.
    assert_eq!(passes::render(&doc, &built, &eye(64, 64)), p);
}

#[test]
fn the_top_view_is_a_plan_of_the_bounds_and_each_view_draws_its_own_passes() {
    let (doc, built) = yard();
    let (lo, hi) = passes::bounds(&built).expect("the yard has faces");
    let top = Eye::top(lo, hi, 64, 64).unwrap();
    assert!(top.ortho.is_some());
    assert_eq!(top.json()["projection"], "ortho");
    let p = passes::render(&doc, &built, &top);
    // Straight down: the tops are drawn, no wall faces the camera.
    assert!(p.legend.iter().all(|l| l.role != "wall"), "{:?}", p.legend);
    let named: Vec<(&str, &str)> = p.legend.iter().map(|l| (l.brush.as_str(), l.role)).collect();
    assert!(named.contains(&("floor", "floor")) && named.contains(&("block", "floor")), "{named:?}");
    // Fitted to the bounds: the middle is drawn.
    assert_ne!(p.ids[32 * 64 + 32], BACKGROUND);
    // Each view's passes are byte-stable and its own.
    assert_eq!(passes::render(&doc, &built, &top), p);
    let front = passes::render(&doc, &built, &eye(64, 64));
    assert_eq!(passes::render(&doc, &built, &eye(64, 64)), front);
    assert_ne!(front.clay, p.clay);
    assert_ne!(front.ids, p.ids);
    // The fitted three-quarter view sees the block's walls from above.
    let over = Eye::overview(lo, hi, 64, 64).unwrap();
    assert_eq!(over.json()["projection"], "perspective");
    let o = passes::render(&doc, &built, &over);
    assert!(o.legend.iter().any(|l| l.brush == "block" && l.role == "wall"), "{:?}", o.legend);
    assert_ne!(o.clay, p.clay);
    assert!(Eye::top([0.0; 3], [f32::NAN, 0.0, 0.0], 64, 64).is_err());
    assert!(Eye::top(lo, hi, 8, 64).is_err(), "too small");
}

#[test]
fn a_view_is_refused_when_it_cannot_be_drawn() {
    assert!(Eye::new([0.0; 3], [0.0; 3], 60.0, 64, 64).is_err(), "no direction");
    assert!(Eye::new([0.0; 3], [1.0, 0.0, 0.0], 170.0, 64, 64).is_err(), "fov");
    assert!(Eye::new([0.0; 3], [1.0, 0.0, 0.0], 60.0, 8, 64).is_err(), "too small");
    assert!(Eye::new([f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], 60.0, 64, 64).is_err());
}

#[test]
fn adherence_scores_the_clay_itself_above_a_shifted_copy_and_refuses_a_crop() {
    let (doc, built) = yard();
    let (w, h) = (96u32, 64u32);
    let p = passes::render(&doc, &built, &eye(w, h));
    let own = adherence::score(&p.clay, &p.ids, w, h, &p.clay, w, h);
    assert!(own.registered);
    let s = own.score.expect("the clay has contours");
    assert!(own.painting_matched > 0.8, "{own:?}");
    assert!(s > 0.5, "{own:?}");

    // The same picture moved a fifth of the way across and down.
    let (dx, dy) = ((w / 5) as usize, (h / 5) as usize);
    let mut shifted = vec![0u8; p.clay.len()];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let from = (y.saturating_sub(dy) * w as usize + x.saturating_sub(dx)) * 4;
            shifted[(y * w as usize + x) * 4..(y * w as usize + x) * 4 + 4].copy_from_slice(&p.clay[from..from + 4]);
        }
    }
    let moved = adherence::score(&p.clay, &p.ids, w, h, &shifted, w, h);
    assert!(moved.score.unwrap_or(0.0) < s, "{moved:?} against {own:?}");

    // Twice the size, the same aspect: one uniform resize, still registered.
    let mut big = Vec::with_capacity(p.clay.len() * 4);
    for y in 0..h * 2 {
        for x in 0..w * 2 {
            let i = (((y / 2) * w + x / 2) * 4) as usize;
            big.extend_from_slice(&p.clay[i..i + 4]);
        }
    }
    let resized = adherence::score(&p.clay, &p.ids, w, h, &big, w * 2, h * 2);
    assert!(resized.registered && resized.score.is_some(), "{resized:?}");

    // Another aspect is a crop or a letterbox: no score.
    let square = adherence::score(&p.clay, &p.ids, w, h, &p.clay[..(h * h * 4) as usize], h, h);
    assert!(!square.registered && square.score.is_none());
    assert!(square.why.unwrap().contains("not registered"));

    // A flat painting has no contours: insufficient evidence.
    let flat = vec![128u8; p.clay.len()];
    let none = adherence::score(&p.clay, &p.ids, w, h, &flat, w, h);
    assert!(none.registered && none.score.is_none());
    assert!(none.why.unwrap().contains("insufficient evidence"));
}

fn brief(proposed: &[&str], index: &str, text: &str) -> Brief {
    let mut b = Brief {
        for_: For::Image,
        index_revision: index.into(),
        allow_proposed: !proposed.is_empty(),
        budget: 1600,
        cards: vec!["forerunner-wall".into()],
        proposed: proposed.iter().map(|s| s.to_string()).collect(),
        text: text.into(),
        bindings: BTreeMap::new(),
        params: BTreeMap::new(),
        dropped: Vec::new(),
        articles: Vec::new(),
        sha256: String::new(),
    };
    b.sha256 = b.digest();
    b
}

#[test]
fn a_brief_must_be_approved_and_current_and_opens_the_prompt() {
    let ok = brief(&[], "rev1", "Forerunner walls: tall, grey, banded.");
    check_brief(&ok, Some("rev1")).expect("approved and current");
    let e = check_brief(&ok, Some("rev2")).unwrap_err();
    assert!(e.contains("cut it again"), "{e}");
    assert!(check_brief(&ok, None).is_err(), "an index that does not read");
    let proposed = brief(&["forerunner-wall"], "rev1", "Forerunner walls.");
    assert!(check_brief(&proposed, Some("rev1")).unwrap_err().contains("approved cards only"));
    let leaky = brief(&[], "rev1", "Like /Users/me/reference/shot.png");
    assert!(check_brief(&leaky, Some("rev1")).is_err());

    let steering = Steering { biome: "desert canyon".into(), mood: "overcast".into(), time: "dusk".into() };
    let p = prompt(&Briefing::of(&ok), &steering);
    assert!(p.starts_with("Forerunner walls: tall, grey, banded.\n\n"), "{p}");
    assert!(p.contains(FRAMING));
    assert!(p.contains("Mood: overcast.") && p.contains("Time of day: dusk."), "{p}");
    // The clay is the edit input, never called a style reference.
    assert!(!p.contains("style reference"), "{p}");
    let un = prompt(&Briefing::Unbriefed, &Steering::default());
    assert!(un.starts_with("Unbriefed"), "{un}");
    assert!(un.ends_with(FRAMING), "{un}");
    // A top view's prompt says it is a plan; an eye view's is the set's.
    assert_eq!(view_prompt(&un, false), un);
    let plan = view_prompt(&un, true);
    assert!(plan.starts_with(&un) && plan.ends_with(TOP_FRAMING), "{plan}");
}

#[test]
fn steering_is_short_words_and_the_count_is_bounded() {
    let long = Steering { mood: "x".repeat(STEER_MAX + 1), ..Steering::default() };
    assert!(long.check().is_err());
    let path = Steering { biome: "like ~/Pictures/halo.jpg".into(), ..Steering::default() };
    assert!(path.check().is_err());
    assert!(Steering { biome: "jungle".into(), ..Steering::default() }.check().is_ok());

    assert_eq!(count_check(1, false), Ok(()));
    assert_eq!(count_check(UNCONFIRMED, false), Ok(()));
    assert_eq!(count_check(UNCONFIRMED + 1, false), Err(CountError::Confirm));
    assert_eq!(count_check(UNCONFIRMED + 1, true), Ok(()));
    assert_eq!(count_check(MOST, true), Ok(()));
    assert_eq!(count_check(MOST + 1, true), Err(CountError::Bound));
    assert_eq!(count_check(0, true), Err(CountError::Bound));
}

#[test]
fn sibling_samples_are_distinct_and_the_lfs_rule_is_added_once() {
    let k = |s: &str| sample_key("codex", "p", "c", "m", (1536, 1024), None, s);
    assert_ne!(k("s1"), k("s2"), "siblings never collapse into one cache hit");
    assert_eq!(k("s1"), k("s1"));
    assert_ne!(k("s1"), sample_key("codex", "p", "c", "m", (1536, 1024), Some("b"), "s1"));
    assert_eq!(generator_size(768, 512), (1536, 1024));
    assert_eq!(generator_size(64, 64), (1024, 1024));
    assert_eq!(generator_size(512, 768), (1024, 1536));

    let added = with_lfs_rule("*.wav filter=lfs diff=lfs merge=lfs -text").unwrap();
    assert!(added.starts_with("*.wav filter=lfs diff=lfs merge=lfs -text\n"));
    assert!(added.lines().any(|l| l == LFS_RULE));
    assert_eq!(with_lfs_rule(&added), None, "kept, not added twice");
    assert!(request_id_ok("quarry-1") && !request_id_ok("") && !request_id_ok("a/b"));
}
