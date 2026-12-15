//! The shot's BSP over sources shaped as 08b_deltacontrol's decompile reads
//! (`h2 hs 08b_deltacontrol`): the parent script switches, then calls the
//! scenes.

use super::*;
use crate::app::rendered_bsp::ScenarioBsp;
use map::TagId;

const PARENT: &str = "(script static void c08_intra3
  (begin
    (texture_cache_flush)
    (geometry_cache_flush)
    (switch_bsp_by_name deltacontrolroom_bsp3)
    (sleep 1)
    (c08_intra3_scene_01)
    (c08_intra3_scene_03)
    (rasterizer_bloom_override false)))";

const SCENE: &str = "(script static void c08_intra3_scene_03
  (begin
    (c08_intra3_03_setup)
    (camera_set_animation_relative \"objects\\\\characters\\\\cinematic_camera\\\\08_intra3\\\\08_intra3\" 08_intra3_03 none anchor_flag_intra3)
    (sleep (camera_time))))";

fn list() -> Vec<ScenarioBsp> {
    ["deltacontrolroom_bsp0", "deltacontrolroom_bsp1", "deltacontrolroom_bsp2", "deltacontrolroom_bsp3"]
        .iter()
        .enumerate()
        .map(|(i, n)| ScenarioBsp {
            index: i as u16,
            tag: TagId(0xe000_0000 + i as u32),
            name: (*n).to_owned(),
            bounds: Some(([i as f32 * 100.0, 0.0, 0.0], [i as f32 * 100.0 + 90.0, 50.0, 50.0])),
        })
        .collect()
}

#[test]
fn a_scene_plays_in_the_bsp_its_caller_switches_to_first() {
    assert_eq!(switches(PARENT), [(PARENT.find("(switch_bsp_by_name").unwrap(), BspRef::Name("deltacontrolroom_bsp3".into()))]);
    let scripts = [("c08_intra3", PARENT), ("c08_intra3_scene_03", SCENE)];
    let r = inherited(&scripts, "c08_intra3_scene_03", 3).unwrap();
    assert_eq!(r, BspRef::Name("deltacontrolroom_bsp3".into()));
    assert_eq!(resolve(&r, &list()), Some(3));
    // The scene's own definition is not a call of it; a longer name is not it.
    assert_eq!(call_at(SCENE, "c08_intra3_scene_03"), None);
    assert_eq!(call_at(PARENT, "c08_intra3_scene"), None);
    assert!(call_at(PARENT, "c08_intra3_scene_01").is_some());
    // A switch after the call is not the scene's.
    let late = "(script static void p (begin (scene) (switch_bsp 2)))";
    assert_eq!(inherited(&[("p", late)], "scene", 3), None);
    // Two levels up: the grandparent's switch before it calls the parent.
    let top = "(script startup mission (begin (switch_bsp 1) (sleep 30) (c08_intra3_quiet)))";
    let quiet = "(script static void c08_intra3_quiet (begin (c08_intra3_scene_03)))";
    let scripts = [("mission", top), ("c08_intra3_quiet", quiet), ("c08_intra3_scene_03", SCENE)];
    assert_eq!(inherited(&scripts, "c08_intra3_scene_03", 3), Some(BspRef::Index(1)));
    assert_eq!(inherited(&scripts, "c08_intra3_scene_03", 1), None, "one level only");
}

#[test]
fn only_literal_switches_count_and_names_resolve_to_the_scenarios_list() {
    let s = "(begin (switch_bsp 2) (switch_bsp (structure_bsp_index)) (switch_bsp_by_name \"high_0\") (switch_bsp_by_name))";
    let found: Vec<BspRef> = switches(s).into_iter().map(|(_, r)| r).collect();
    assert_eq!(found, [BspRef::Index(2), BspRef::Name("high_0".into())]);
    assert_eq!(last_before(s, s.len()), Some(BspRef::Name("high_0".into())));
    assert_eq!(last_before(s, 1), None);
    assert_eq!(resolve(&BspRef::Index(2), &list()), Some(2));
    assert_eq!(resolve(&BspRef::Index(9), &list()), None, "a BSP the level lacks");
    assert_eq!(resolve(&BspRef::Name("DeltaControlRoom_Bsp1".into()), &list()), Some(1));
    assert_eq!(resolve(&BspRef::Name("high_0".into()), &list()), None);
}

#[test]
fn a_shot_without_a_switch_goes_by_where_its_camera_is_put() {
    use crate::app::cinematics::set_piece;
    let piece = set_piece::read(SCENE, "c08_intra3_scene_03", &|_| false).unwrap();
    let shot = &piece.shots[0];
    let flags = [Flag { name: "anchor_flag_intra3".into(), position: [310.0, 10.0, 5.0], facing: [0.5, 0.0] }];
    let (at, flag) = anchor(&piece, shot, &[], &flags).unwrap();
    assert_eq!((at, flag.map(|f| f.name.as_str())), ([310.0, 10.0, 5.0], Some("anchor_flag_intra3")));
    assert_eq!(holding(&list(), at), Some(3));
    assert_eq!(holding(&list(), [1000.0, 0.0, 0.0]), None);
    // A camera point's shot is where the point is.
    let points = [CameraPoint { name: "platform_01a".into(), position: [120.0, 1.0, 1.0], orientation: [0.0; 3] }];
    let cut = set_piece::read("(script static void s (begin (camera_set platform_01a 0) (sleep 30)))", "s", &|_| false).unwrap();
    let (at, flag) = anchor(&cut, &cut.shots[0], &points, &flags).unwrap();
    assert_eq!((holding(&list(), at), flag.is_none()), (Some(1), true));
    // The scene's own switch before a shot wins over the caller's.
    let own = set_piece::read("(script static void s (begin (switch_bsp 2) (camera_set platform_01a 0) (sleep 30)))", "s", &|_| false).unwrap();
    assert_eq!(own_switch(&own, 0), Some(BspRef::Index(2)));
    assert_eq!(own_switch(&cut, 0), None);
}
