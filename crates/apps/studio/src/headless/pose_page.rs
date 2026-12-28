//! The Rig screen on real characters (the disc's lockout Master Chief, a
//! vehicle, the longest-named object), drawn headless at 1440x900,
//! 1100x760, 900x640 and 760x640 (docs/apps/studio/design/rig.md): the
//! first open picking Master Chief, the tools (Turn, the hand dragged by
//! itself and its elbow, Look at), nothing picked, the panes, the states
//! (no source, the catalogue reading, the picker, no match, another map),
//! Cmd+Z taking back a turned arm (a step of the graph's document) and a
//! stranger's clip matched to him.
//! PNGs in `<temp>/studio-frame-shots/pose/`.
use std::path::{Path, PathBuf};

use dear_imgui_rs::Key;

use super::*;
use crate::ToolKind;
use crate::app::pose::{RigBench, RigPane, Tool};
use crate::app::rig::bones::BoneEdit;
use crate::app::shell::{LinkPage, Page};
use crate::app::{Action, App};

/// A turn of `degrees` about `axis` (unit).
fn turn(axis: [f32; 3], degrees: f32) -> [f32; 4] {
    let (s, c) = (degrees.to_radians() * 0.5).sin_cos();
    [axis[0] * s, axis[1] * s, axis[2] * s, c]
}

/// Press `key` with Cmd (Ctrl in the headless frame, as the keys resolve
/// either), and Shift when `shift`.
fn chord(h: &mut Headless, app: &mut App, key: Key, shift: bool) {
    h.ctx.io_mut().add_key_event(Key::ModCtrl, true);
    if shift {
        h.ctx.io_mut().add_key_event(Key::ModShift, true);
    }
    h.step(app, &Step::Key(key, 1)).unwrap();
    if shift {
        h.ctx.io_mut().add_key_event(Key::ModShift, false);
    }
    h.ctx.io_mut().add_key_event(Key::ModCtrl, false);
    h.frames(app, 2).unwrap();
}

/// The disc the shots read.
fn disc() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    std::env::var_os("H2_DISC").map_or_else(|| root.join("disc/halo2.iso"), PathBuf::from)
}

/// An app on the disc with lockout shown in the Tags tool, settled.
fn on_lockout(t: &crate::app::shell_tests::Temp, h: &mut Headless, open: bool) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.session.build_scenes = false;
    if open {
        app.dispatch(Action::OpenSource(disc()));
        app.dispatch(Action::SelectMap("lockout".into()));
        app.dispatch(Action::SetTool(ToolKind::Tags));
    }
    // The map settles (its World page comes forward) before Pose opens,
    // as when a person opens it.
    h.frames(&mut app, 6).unwrap();
    app.open_link_page(LinkPage::Pose);
    app
}

/// Draw until `done`, up to a minute.
fn until(h: &mut Headless, app: &mut App, what: &str, done: impl Fn(&mut App) -> bool) {
    for _ in 0..3000 {
        if done(app) {
            return;
        }
        h.frames(app, 1).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("{what} did not happen in a minute");
}

/// The first bone whose name has every one of `words`.
fn bone(app: &App, words: &[&str]) -> usize {
    let nodes = app.pose_nodes().unwrap();
    let named = |n: &anim_edit::Node| n.name.as_deref().unwrap_or("").to_ascii_lowercase();
    nodes
        .iter()
        .position(|n| {
            let name = named(n);
            let parts: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).collect();
            words.iter().all(|w| parts.contains(w))
        })
        .unwrap_or_else(|| panic!("no bone {words:?} among {:?}", nodes.iter().map(named).collect::<Vec<_>>()))
}

/// Where the picture is, `[x0, y0, x1, y1]`.
fn stage_rect(h: &Headless) -> [f32; 4] {
    h.scene.items.iter().find(|i| i.label.contains("rig-picture")).map(|i| i.rect).expect("the picture is drawn")
}

/// Brings `pane` in front.
fn show(h: &mut Headless, app: &mut App, pane: RigPane) {
    app.pose.asked = Some(pane);
    h.frames(app, 3).unwrap();
}

/// Write the frame as `pose/<name>.png`.
fn shot(h: &mut Headless, app: &mut App, name: &str) {
    let dir = super::frame_shots::out_dir().join("pose");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.png"));
    h.screenshot(app, 8, &path).unwrap();
    assert_eq!(app.front_page(), Page::Link(LinkPage::Pose), "{name}: Pose stays in front");
    eprintln!("pose shot: {}", path.display());
}

fn close(a: [f32; 3], b: [f32; 3], within: f32) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() <= within)
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_pose_page_tools_layouts_and_cmd_z_on_master_chief() {
    let turn_lock = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("pose-page");
    let mut app: Option<App> = None;
    for size in [[1440.0, 900.0], [1100.0, 760.0], [900.0, 640.0]] {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let w = size[0] as u32;
        let app = app.get_or_insert_with(|| on_lockout(&t, &mut h, true));
        // The first open picks Master Chief by itself.
        until(&mut h, app, "the first open's pick", |a| a.pose.character.is_some());
        let c = app.pose.character.clone().unwrap();
        assert!(c.name.contains("masterchief"), "the first open picked {}", c.name);
        app.pose_reset(None).unwrap();

        // Rotate on the left forearm.
        let forearm = bone(app, &["l", "forearm"]);
        app.pose.tool = Tool::Rotate;
        app.pose.selected = Some(forearm);
        app.pose_set(forearm, Some(turn([0.0, 0.0, 1.0], 40.0)), None).unwrap();
        shot(&mut h, app, &format!("pose-chief-bones-{w}"));

        // The IK handle on the right hand: one step, the hand where it was
        // sent, the picture's hand where the IK's is.
        let hand = bone(app, &["r", "hand"]);
        app.pose.tool = Tool::Move;
        app.pose.selected = Some(hand);
        // In reach: three quarters of the arm's length from the shoulder,
        // forward and up.
        let limb = app.pose_limb(hand).expect("the right hand ends an arm");
        let world = app.pose_world().unwrap();
        let (a, b, c) = (world[limb.upper].1, world[limb.lower].1, world[limb.end].1);
        let length = |p: [f32; 3], q: [f32; 3]| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
        let reach = 0.75 * (length(a, b) + length(b, c));
        let (fx, fz) = (0.8f32, 0.6f32);
        let target = [a[0] + fx * reach, a[1], a[2] + fz * reach];
        app.pose_ik(hand, target, None, None).unwrap();
        assert_eq!(app.edit_menu_text(true), format!("Undo Move {} (IK)", app.pose_bone_name(hand)));
        let now = app.pose_world().unwrap()[hand].1;
        assert!(close(now, target, 0.02), "the hand reached {now:?}, not {target:?}");
        let drawn = app.pose_picture().unwrap().pose.nodes[hand].world.unwrap()[3];
        assert!(close([drawn[0], drawn[1], drawn[2]], now, 0.01), "the picture's hand {drawn:?} is the IK's {now:?}");
        shot(&mut h, app, &format!("pose-chief-ik-{w}"));
        // The tree brought the hand's row to view, whole.
        {
            let list = h.scene.windows.iter().find(|l| l.name.contains("##rig-bones")).expect("the tree of bones").clone();
            let id = format!("rig-bone-{hand}");
            let row = h.scene.items.iter().find(|i| i.window == list.name && i.label.ends_with(&id)).expect("the hand's row").rect;
            assert!(row[1] >= list.inner[1] - 0.5 && row[3] <= list.inner[3] + 0.5, "{w}: the hand's row {row:?} is in the list {:?}", list.inner);
        }

        // Look: the head and neck turn to a point off to the side.
        let (head, _) = crate::app::pose_ik::head_and_neck(app.pose_nodes().unwrap()).expect("Master Chief has a head");
        app.pose.tool = Tool::Look;
        app.pose.selected = Some(head);
        let from = app.pose_look_point().unwrap();
        app.pose_look([from[0], from[1] + 0.3, from[2] + 0.1], None).unwrap();
        shot(&mut h, app, &format!("pose-chief-look-{w}"));

        // Nothing picked, then the light and what he stands against.
        app.pose.tool = Tool::Rotate;
        app.pose.selected = None;
        show(&mut h, app, RigPane::Properties);
        shot(&mut h, app, &format!("pose-no-selection-{w}"));
        show(&mut h, app, RigPane::Setting);
        shot(&mut h, app, &format!("pose-setting-{w}"));
        show(&mut h, app, RigPane::Properties);

        if w == 1440 {
            wide_only(&mut h, app, forearm);
        }
    }
    // A small window.
    let app = app.as_mut().unwrap();
    let Some(mut h) = super::gate::renderer([760.0, 640.0], 1.0) else {
        return;
    };
    h.frames(app, 4).unwrap();
    show(&mut h, app, RigPane::Bones);
    app.pose.selected = Some(bone(app, &["l", "forearm"]));
    shot(&mut h, app, "pose-bones-760");
    drop(turn_lock);
}

/// His bones, and one added under his forearm that Cmd+Z takes out.
fn bones_changed(h: &mut Headless, app: &mut App, forearm: usize) {
    let c = app.pose.character.clone().unwrap();
    let mode = app.body_of(c.graph, c.object).expect("his body was read");
    let had = app.rest_bones(mode).unwrap().len();
    app.pose.bench = RigBench::Bones;
    show(h, app, RigPane::Properties);
    shot(h, app, "rig-bones");
    let parent = anim_edit::Bone::Number(forearm);
    let new = BoneEdit::Add { name: "l_blade".into(), parent, at: [0.05, 0.0, 0.05], turn: [0.0, 0.0, 0.0, 1.0] };
    app.edit_bones(mode, &[new], None).unwrap();
    app.pose.selected = Some(had);
    app.pose.tool = Tool::Move;
    shot(h, app, "rig-bone-added");
    assert_eq!((app.rest_bones(mode).unwrap().len(), app.pose_nodes().unwrap().len()), (had + 1, had + 1));
    chord(h, app, Key::Z, false);
    assert_eq!((app.rest_bones(mode).unwrap().len(), app.pose_nodes().unwrap().len()), (had, had), "Cmd+Z took the bone out");
    app.pose.bench = RigBench::Pose;
    app.pose.tool = Tool::Rotate;
    app.pose.selected = Some(forearm);
    h.frames(app, 3).unwrap();
}

/// A clip of an invented skeleton, named as the usual tools name theirs, that
/// raises its left arm for a second and lets it down again. Written in `dir`.
fn wave(dir: &Path) -> PathBuf {
    let mut nodes: Vec<(String, Option<usize>, [f32; 3])> = vec![("Hips".into(), None, [0.0, 1.0, 0.0])];
    for (name, at) in [("Spine", [0.0, 0.1, 0.0]), ("Spine1", [0.0, 0.12, 0.0]), ("Neck", [0.0, 0.27, 0.0]), ("Head", [0.0, 0.1, 0.02])] {
        nodes.push((name.into(), Some(nodes.len() - 1), at));
    }
    for (side, x) in [("Left", 1.0f32), ("Right", -1.0)] {
        let mut limb = |on: usize, parts: &[(&str, [f32; 3])]| {
            let mut above = on;
            for (name, at) in parts {
                nodes.push((format!("{side}{name}"), Some(above), [at[0] * x, at[1], at[2]]));
                above = nodes.len() - 1;
            }
            above
        };
        let hand = limb(2, &[("Shoulder", [0.05, 0.2, 0.0]), ("Arm", [0.12, 0.0, 0.0]), ("ForeArm", [0.28, 0.0, 0.0]), ("Hand", [0.26, 0.0, 0.0])]);
        for (name, at) in [("Index1", [0.09, 0.0, 0.03]), ("Ring1", [0.09, 0.0, -0.02]), ("Pinky1", [0.08, 0.0, -0.04]), ("Thumb1", [0.03, -0.01, 0.03])] {
            limb(hand, &[(format!("Hand{name}").as_str(), at)]);
        }
        limb(0, &[("UpLeg", [0.09, -0.05, 0.0]), ("Leg", [0.0, -0.42, 0.0]), ("Foot", [0.0, -0.42, -0.01]), ("ToeBase", [0.0, -0.08, 0.12])]);
    }
    let (s, c) = 30f32.to_radians().sin_cos();
    let still = [0.0, 0.0, 0.0, 1.0];
    let times = [0.0f32, 1.0, 2.0];
    let turns = [[still; 3], [still, [0.0, 0.0, s, c], still]];
    let floats = times.iter().chain(turns.iter().flatten().flatten());
    std::fs::write(dir.join("wave.bin"), floats.flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
    let below = |n: usize| nodes.iter().enumerate().filter(|(_, b)| b.1 == Some(n)).map(|(i, _)| i).collect::<Vec<_>>();
    let written: Vec<serde_json::Value> = nodes
        .iter()
        .enumerate()
        .map(|(n, (name, _, at))| match below(n) {
            none if none.is_empty() => serde_json::json!({"name": name, "translation": at}),
            below => serde_json::json!({"name": name, "translation": at, "children": below}),
        })
        .collect();
    let channels: Vec<serde_json::Value> = nodes
        .iter()
        .enumerate()
        .map(|(n, (name, ..))| serde_json::json!({"sampler": usize::from(name == "LeftArm"), "target": {"node": n, "path": "rotation"}}))
        .collect();
    let file = serde_json::json!({
        "asset": {"version": "2.0"},
        "nodes": written,
        "buffers": [{"uri": "wave.bin", "byteLength": 108}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 12}, {"buffer": 0, "byteOffset": 12, "byteLength": 48}, {"buffer": 0, "byteOffset": 60, "byteLength": 48}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "SCALAR"},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC4"},
            {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC4"},
        ],
        "animations": [{"name": "wave", "samplers": [{"input": 0, "output": 1}, {"input": 0, "output": 2}], "channels": channels}],
    });
    let path = dir.join("wave.gltf");
    std::fs::write(&path, file.to_string()).unwrap();
    path
}

/// The stranger's clip matched to him: nothing open, then its arm up.
fn clip_matched(h: &mut Headless, app: &mut App) {
    app.pose.bench = RigBench::Match;
    show(h, app, RigPane::Properties);
    shot(h, app, "rig-match-none");
    let dir = super::frame_shots::out_dir().join("pose");
    app.match_open(&wave(&dir)).unwrap();
    let worked = app.match_worked().unwrap();
    let open = app.pose.matching.open().unwrap().clone();
    for (name, words) in [("Hips", &["pelvis"][..]), ("LeftArm", &["l", "upperarm"]), ("LeftHand", &["l", "hand"]), ("RightLeg", &["r", "calf"])] {
        let source = open.labels.iter().position(|l| l == name).unwrap();
        let his = worked.row(source).and_then(|m| m.target).map(|n| app.pose_bone_name(n));
        assert_eq!(his, Some(app.pose_bone_name(bone(app, words))), "{name}");
    }
    let pinky = open.labels.iter().position(|l| l == "LeftHandPinky1").unwrap();
    app.match_pick(pinky);
    app.pose.matching.play.scrub(30.0, open.frames());
    shot(h, app, "rig-match");
    app.pose.bench = RigBench::Pose;
}

/// R turns the forearm with the pointer over him, as in the World: it is
/// captured under way, Escape takes it back, and a number with Return keeps
/// it.
fn turned_by_keys(h: &mut Headless, app: &mut App, forearm: usize) {
    app.pose_reset(None).unwrap();
    let r = stage_rect(h);
    let at = |x: f32, y: f32| [r[0] + (r[2] - r[0]) * x, r[1] + (r[3] - r[1]) * y];
    // A press beside him gives the picture the keys.
    for down in [false, true, false] {
        h.mouse(at(0.04, 0.5), down);
        h.frames(app, 2).unwrap();
    }
    app.pose.selected = Some(forearm);
    let press = |h: &mut Headless, app: &mut App, key: Key| {
        h.step(app, &Step::Key(key, 1)).unwrap();
        h.frames(app, 2).unwrap();
    };
    h.mouse(at(0.7, 0.4), false);
    h.frames(app, 2).unwrap();
    press(h, app, Key::R);
    press(h, app, Key::Z);
    h.mouse(at(0.7, 0.7), false);
    h.frames(app, 4).unwrap();
    assert_eq!((app.pose.tool, app.pose_keyed(forearm).unwrap()), (Tool::Rotate, [true, false]), "it follows the pointer");
    shot(h, app, "rig-turn-under-way");
    press(h, app, Key::Escape);
    assert_eq!(app.pose_keyed(forearm).unwrap(), [false, false], "Escape takes it back");
    assert_eq!(app.pose.selected, Some(forearm), "and lets go of nothing");
    for key in [Key::X, Key::Key4, Key::Key5, Key::Enter] {
        press(h, app, key);
    }
    assert_eq!(app.pose_keyed(forearm).unwrap(), [true, false], "X, a number and Return turn it");
    chord(h, app, Key::Z, false);
    assert_eq!(app.pose_keyed(forearm).unwrap(), [false, false], "in one step");
}

/// The 1440 captures of one kind: his bones changed, a clip matched, Cmd+Z, the poses, the picker, a vehicle, the longest name and another map.
fn wide_only(h: &mut Headless, app: &mut App, forearm: usize) {
    // Cmd+Z takes a turned bone back; Shift+Cmd+Z turns it again.
    app.pose_reset(None).unwrap();
    app.pose.selected = Some(forearm);
    app.pose_set(forearm, Some(turn([0.0, 0.0, 1.0], 75.0)), None).unwrap();
    assert_eq!(app.edit_menu_text(true), format!("Undo Rotate {}", app.pose_bone_name(forearm)));
    chord(h, app, Key::Z, false);
    assert_eq!(app.pose_keyed(forearm).unwrap(), [false, false], "Cmd+Z took the turn back");
    assert_eq!(app.edit_menu_text(false), format!("Redo Rotate {}", app.pose_bone_name(forearm)));
    chord(h, app, Key::Z, true);
    assert_eq!(app.pose_keyed(forearm).unwrap(), [true, false], "Shift+Cmd+Z turned it again");

    turned_by_keys(h, app, forearm);
    bones_changed(h, app, forearm);
    clip_matched(h, app);
    app.pose.selected = Some(forearm);

    // The poses, one of them being named.
    app.pose.save_asked = true;
    show(h, app, RigPane::Poses);
    shot(h, app, "pose-poses");
    h.step(app, &Step::Key(Key::Escape, 1)).unwrap();

    // The name of the bone under the pointer.
    let r = stage_rect(h);
    h.mouse([(r[0] + r[2]) * 0.5, (r[1] + r[3]) * 0.5], false);
    h.frames(app, 4).unwrap();
    shot(h, app, "pose-bone-named");
    h.mouse([r[0] + 4.0, r[1] + 120.0], false);

    // The picker, once every map is read; then a search with no match.
    until(h, app, "the catalogue", |a| !a.pose_catalog().reading());
    app.pose_open_picker();
    // Its rows' pictures are drawn as the rows are seen.
    h.frames(app, 2).unwrap();
    until(h, app, "the picker's pictures", |a| !a.pose.thumbs.waiting());
    shot(h, app, "pose-picker");
    app.pose.characters.query = "zzqx".into();
    shot(h, app, "pose-picker-no-match");
    app.pose.characters.query.clear();
    app.pose.characters.open = false;

    // A vehicle: no limbs, no head.
    let (rows, longest) = {
        let cat = app.pose_catalog();
        let rows: Vec<(String, crate::app::pose::CharacterRow)> = cat
            .maps
            .iter()
            .flat_map(|m| m.rows.iter().flatten().map(|r| (m.map.clone(), r.clone())))
            .collect();
        let longest = rows.iter().max_by_key(|(_, r)| r.name.len()).cloned().expect("the disc has characters");
        (rows, longest)
    };
    let warthog = rows
        .iter()
        .find(|(_, r)| r.group == "vehi" && r.name.contains("warthog"))
        .or_else(|| rows.iter().find(|(_, r)| r.group == "vehi"))
        .cloned()
        .expect("a vehicle on the disc");
    app.pose_pick(&warthog.0, warthog.1.object).unwrap();
    shot(h, app, "pose-warthog");

    // A human face: its brows raised from the Face's sliders.
    let marine = rows.iter().find(|(_, r)| r.group == "bipd" && r.name.contains("marine")).cloned().expect("a marine on the disc");
    app.pose_pick(&marine.0, marine.1.object).unwrap();
    let brows: Vec<(usize, f32)> = app.pose_brows().unwrap().iter().map(|(b, _)| (b.node, 1.0)).collect();
    assert_eq!(brows.len(), 4, "{} has an inner and an outer brow a side", marine.1.name);
    let head = app.pose_nodes().map(|n| crate::app::pose_ik::head_and_neck(n).expect("a head").0).unwrap();
    let at = app.pose_world().unwrap()[head].1;
    app.pose.view.turn_to(crate::app::pose::Angle::Front);
    app.pose.view.frame_on(at, 0.12);
    shot(h, app, "pose-marine-brows-rest");
    app.pose_brow(&brows, None).unwrap();
    shot(h, app, "pose-marine-brows-raised");
    app.pose_undo(false).unwrap();
    assert!(app.pose_brows().unwrap().iter().all(|(_, w)| *w == 0.0), "one undo lowers all four");

    // The longest name, cut in the Properties.
    app.pose_pick(&longest.0, longest.1.object).unwrap();
    eprintln!("the longest name: {} on {}", longest.1.name, longest.0);
    shot(h, app, "pose-long-name");

    // Master Chief again, then another map shown in the Tags tool.
    let chief = rows.iter().find(|(m, r)| m == "lockout" && r.group == "bipd" && r.name.contains("masterchief")).cloned().unwrap();
    app.pose_pick("lockout", chief.1.object).unwrap();
    let other = rows.iter().map(|(m, _)| m.clone()).find(|m| m != "lockout").expect("another map");
    app.browse_tags(Some(&other));
    shot(h, app, "pose-other-map");
    app.pose_pick("lockout", chief.1.object).unwrap();

    // What the long-name stage drew, part by part (`model.parts`), for
    // whoever reads the shot: the runner swallows what a passing test
    // prints. Last, as the call opens the character's map.
    let params = serde_json::json!({"tag": longest.1.name, "map": longest.0});
    let parts = crate::api::Api::new().call(app, studio_proto::method::MODEL_PARTS, params).expect("model.parts");
    let out = std::env::temp_dir().join("model-parts-pose-long-name.txt");
    std::fs::write(&out, crate::api::models::parts_table(&parts)).unwrap();
    eprintln!("wrote {}", out.display());
}

/// The page with no source, and with the catalogue still reading (the
/// picker opened after the first pick, while the other maps are read).
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_pose_page_no_source_and_the_catalogue_reading() {
    let turn_lock = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("pose-states");
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let mut app = on_lockout(&t, &mut h, false);
    assert!(app.source().is_none());
    shot(&mut h, &mut app, "pose-no-source");

    let mut app = App::new();
    app.set_data_root(t.0.join("data2"));
    app.session.build_scenes = false;
    app.dispatch(Action::OpenSource(disc()));
    app.open_link_page(LinkPage::Pose);
    // The first open picks a character (and a pick closes the picker), so
    // the picker opens after it, as a person opens it: the page laid out,
    // the catalogue of the other maps still reading.
    until(&mut h, &mut app, "the first open's pick", |a| a.pose.character.is_some());
    h.frames(&mut app, 4).unwrap();
    app.pose_open_picker();
    let dir = super::frame_shots::out_dir().join("pose");
    std::fs::create_dir_all(&dir).unwrap();
    // A new dialog measures itself on its first frame and shows on the next.
    h.screenshot(&mut app, 3, &dir.join("pose-catalogue-loading.png")).unwrap();
    let cat = app.pose_catalog();
    eprintln!("catalogue at the shot: {} of {} read, reading {}", cat.maps.len(), cat.total, cat.reading());
    assert!(app.pose.characters.open, "the picker stays up while the catalogue reads");
    let in_dialog = |what: &str| {
        h.scene.items.iter().any(|i| i.window.contains("pose-characters") && i.label.contains(what))
    };
    assert!(in_dialog("pose-character-search"), "the picker draws its search while the catalogue reads");
    let tree = h.scene.windows.iter().find(|w| w.name.contains("##rig-bones")).map(|w| w.inner);
    assert!(tree.is_some_and(|r| r[3] - r[1] > 40.0), "the bones are drawn under the picker: {tree:?}");
    drop(turn_lock);
}

/// Draw until the stage is drawn by the game's renderer (`app::pose_stage`),
/// up to three minutes: the character loads and its pipelines compile off
/// the frame. Its gaps.
fn until_game(h: &mut Headless, app: &mut App, what: &str) -> Vec<String> {
    use crate::app::pose_stage::Shown;
    for _ in 0..9000 {
        if let Shown::Game(gaps) = &app.pose.shown {
            return crate::app::picture_lacks::texts(gaps);
        }
        if let Shown::Preview(why) = &app.pose.shown {
            panic!("{what}: the stage fell back to the preview: {why}");
        }
        h.frames(app, 1).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("{what}: the game's renderer did not draw the stage in three minutes ({:?})", app.pose.shown);
}

/// `pose.render` of the page's pose to `pose/<name>.png` by `renderer`
/// over the stage's flat colour (what [`tone`] measures against): its
/// answer.
fn render(app: &mut App, api: &mut crate::api::Api, name: &str, renderer: &str) -> serde_json::Value {
    render_over(app, api, name, renderer, "colour")
}

/// [`render`] over `background` (a `pose.render` background kind).
fn render_over(app: &mut App, api: &mut crate::api::Api, name: &str, renderer: &str, background: &str) -> serde_json::Value {
    let path = super::frame_shots::out_dir().join("pose").join(format!("{name}.png"));
    let params = serde_json::json!({"path": path.display().to_string(), "size": [640, 640], "view": "three_quarter", "renderer": renderer, "background": background});
    let got = api.call(app, studio_proto::method::POSE_RENDER, params).expect("pose.render");
    eprintln!("pose.render {name}: {got}");
    got
}

/// A character's tone in an RGBA picture: over the pixels that differ from
/// the top-left one (the backdrop) by more than 8 in a channel, the mean
/// luma (0 to 1) and the share that are near white (every channel 220 or
/// more).
fn tone(rgba: &[u8]) -> (f32, f32) {
    let backdrop = [rgba[0], rgba[1], rgba[2]];
    let (mut n, mut sum, mut white) = (0usize, 0.0f32, 0usize);
    for p in rgba.chunks_exact(4) {
        if p[..3].iter().zip(&backdrop).all(|(a, b)| a.abs_diff(*b) <= 8) {
            continue;
        }
        n += 1;
        sum += (0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2])) / 255.0;
        white += usize::from(p[..3].iter().all(|&c| c >= 220));
    }
    if n == 0 {
        return (0.0, 0.0);
    }
    (sum / n as f32, white as f32 / n as f32)
}

/// The share of near-white pixels (every channel 220 or more) in the top
/// eighth of a character's rows (its helmet and visor) in an RGBA picture
/// `width` pixels wide, the character being the pixels that differ from
/// the top-left one.
fn head_white(rgba: &[u8], width: u32) -> f32 {
    let backdrop = [rgba[0], rgba[1], rgba[2]];
    let on = |p: &[u8]| !p[..3].iter().zip(&backdrop).all(|(a, b)| a.abs_diff(*b) <= 8);
    let rows: Vec<usize> = rgba.chunks_exact(width as usize * 4).enumerate().filter(|(_, r)| r.chunks_exact(4).any(on)).map(|(y, _)| y).collect();
    let (Some(&top), Some(&bottom)) = (rows.first(), rows.last()) else { return 0.0 };
    let band = top..=top + (bottom - top) / 8;
    let (mut n, mut white) = (0usize, 0usize);
    for row in rgba.chunks_exact(width as usize * 4).skip(*band.start()).take(band.count()) {
        for p in row.chunks_exact(4).filter(|p| on(p)) {
            n += 1;
            white += usize::from(p[..3].iter().all(|&c| c >= 220));
        }
    }
    if n == 0 { 0.0 } else { white as f32 / n as f32 }
}

/// The pixels of two same-sized pictures that differ by more than 8 in a
/// channel.
fn differing(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(p, q)| p.iter().zip(*q).any(|(x, y)| x.abs_diff(*y) > 8)).count()
}

/// The stage by the game's renderer (docs/apps/studio/pose-studio.md,
/// "Renderer"): lockout's Master Chief with his emblem (a layer-2 part) and his
/// change colours drawn and nothing of him left out; a turned arm moving the mesh in the
/// game's picture; 04b_floodlab's containment door drawn by the game (its
/// frame no black slab); and Chief by the game beside the preview
/// (`pose-chief-vs-preview.png`). Shots and renders in
/// `<temp>/studio-frame-shots/pose/`.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_pose_stage_by_the_game_renderer() {
    use crate::app::pose_stage::Shown;
    let turn_lock = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("pose-game");
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let mut app = on_lockout(&t, &mut h, true);
    let app = &mut app;
    until(&mut h, app, "the first open's pick", |a| a.pose.character.is_some());
    assert!(app.pose.character.as_ref().unwrap().name.contains("masterchief"));
    app.pose_reset(None).unwrap();
    // The page over the flat colour pose.render draws over here, so the
    // two tones compare against one backdrop.
    app.pose.background.kind = crate::app::pose_background::Kind::Colour;
    let gaps = until_game(&mut h, app, "Master Chief");
    // The pictures first, so a failing run still leaves them.
    shot(&mut h, app, "pose-chief-game");
    let mut api = crate::api::Api::new();
    let rest = render(app, &mut api, "chief-game", "game");
    let preview = render(app, &mut api, "chief-preview", "preview");
    // Side by side: the game's picture, then the preview's.
    let read = |v: &serde_json::Value| crate::play::vr::read_png(v["png"].as_str().unwrap()).unwrap();
    let (([w, hh], game), (_, prev)) = (read(&rest), read(&preview));
    let mut both = vec![0u8; (w * 2 * hh * 4) as usize];
    for y in 0..hh as usize {
        let row = w as usize * 4;
        both[y * row * 2..y * row * 2 + row].copy_from_slice(&game[y * row..(y + 1) * row]);
        both[y * row * 2 + row..(y + 1) * row * 2].copy_from_slice(&prev[y * row..(y + 1) * row]);
    }
    let side = super::frame_shots::out_dir().join("pose").join("pose-chief-vs-preview.png");
    crate::headless::write_png(&side, &both, w * 2, hh).unwrap();
    eprintln!("pose shot: {}", side.display());
    // The page's own picture by the game's renderer, as the page shows it.
    // A few frames after `until_game` returns, the page can still show a
    // picture from before the flat colour was set (it does under the load
    // of a whole run): give it time to show the one pose.render drew.
    let want = tone(&game).0;
    let mut seen = String::new();
    let (mut page, mut pw, mut ph) = (Vec::new(), 0, 0);
    for _ in 0..900 {
        if let Ok((p, w, height)) = h.studio.pose_game_picture(&h.gfx) {
            let (luma, white) = tone(&p);
            seen = format!("page luma {luma:.3} white {white:.3}");
            if (luma - want).abs() < 0.08 && white < 0.08 {
                (page, pw, ph) = (p, w, height);
                break;
            }
        }
        h.frames(app, 1).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(!page.is_empty(), "the page's picture never took the flat colour's tone ({seen}; pose.render luma {want:.3})");
    let page_path = super::frame_shots::out_dir().join("pose").join("chief-page-game.png");
    crate::headless::write_png(&page_path, &page, pw, ph).unwrap();
    eprintln!("pose shot: {}", page_path.display());
    // Both pictures are opaque: the game keeps its own data in the colour's
    // alpha (Chief's pixels under 1, some 0), which a viewer flattening
    // onto white shows washed out and the page's panel would show through.
    let translucent = |rgba: &[u8]| rgba.chunks_exact(4).filter(|p| p[3] != 255).count();
    assert_eq!(translucent(&game), 0, "pose.render's picture is opaque");
    assert_eq!(translucent(&page), 0, "the page's picture is opaque");
    // pose.render draws what the page draws: Chief's pixels have the
    // page's tone (olive armour, a dark undersuit), and his helmet's band
    // (the visor) holds no white.
    let ((page_luma, page_white), (luma, white)) = (tone(&page), tone(&game));
    let (page_head, head) = (head_white(&page, pw), head_white(&game, w));
    eprintln!(
        "tone: page luma {page_luma:.3} white {page_white:.3} head white {page_head:.3}; pose.render luma {luma:.3} white {white:.3} head white {head:.3}; {}",
        rest["parts"]
    );
    assert!(
        (luma - page_luma).abs() < 0.1 && white < page_white + 0.05,
        "pose.render's picture has the page's tone: page luma {page_luma:.3}, white {page_white:.3}; pose.render luma {luma:.3}, white {white:.3}"
    );
    assert!(luma < 0.4 && white < 0.05, "Chief is olive with a dark undersuit, not pale: luma {luma:.3}, white {white:.3}");
    assert!(head < 0.02 && page_head < 0.02, "the visor is not white: pose.render {head:.3}, the page {page_head:.3}");
    assert!(gaps.is_empty(), "nothing of Chief is left out: {gaps:?}");
    assert_eq!(rest["quality"], "game", "{rest}");
    // Chief's emblem (`mc_emblem`) is a layer-2 shader, drawn after the
    // lights; its properties read the emblem names.
    assert!(rest["parts"]["overlay"].as_u64().unwrap() > 0, "the emblem (layer 2) draws: {rest}");
    assert!(!rest["parts"]["colours"].is_null(), "Chief draws with his change colours: {rest}");
    assert!(rest["gaps"].as_array().unwrap().is_empty(), "{rest}");
    assert_eq!(preview["quality"], "preview", "{preview}");

    // A turned arm moves the mesh in the game's picture.
    let forearm = bone(app, &["l", "forearm"]);
    app.pose.selected = Some(forearm);
    app.pose_set(forearm, Some(turn([0.0, 0.0, 1.0], 75.0)), None).unwrap();
    h.frames(app, 2).unwrap();
    until_game(&mut h, app, "the posed arm");
    shot(&mut h, app, "pose-chief-posed-arm-game");
    let posed = render(app, &mut api, "chief-posed-arm-game", "game");
    assert_eq!(posed["quality"], "game", "{posed}");
    let (_, moved) = read(&posed);
    let n = differing(&game, &moved);
    assert!(n > 640 * 640 / 200, "the turned arm moved the game's mesh: {n} pixels differ");
    app.pose_reset(None).unwrap();

    // The containment door, by the game's object shaders.
    until(&mut h, app, "the catalogue", |a| !a.pose_catalog().reading());
    let door = {
        let cat = app.pose_catalog();
        cat.maps
            .iter()
            .flat_map(|m| m.rows.iter().flatten().map(|r| (m.map.clone(), r.clone())))
            .find(|(m, r)| m == "04b_floodlab" && r.name.contains("containment_shield"))
            .expect("04b_floodlab's containment door")
    };
    app.pose_pick(&door.0, door.1.object).unwrap();
    h.frames(app, 2).unwrap();
    let gaps = until_game(&mut h, app, "the containment door");
    eprintln!("the door's gaps: {gaps:?}");
    shot(&mut h, app, "pose-door-containment-game");
    let drawn = render(app, &mut api, "door-containment-game", "game");
    assert_eq!(drawn["quality"], "game", "{drawn}");
    render(app, &mut api, "door-containment-preview", "preview");
    assert!(matches!(app.pose.shown, Shown::Game(_)));
    drop(turn_lock);
}

/// The kit's card in its states (`crate::ui::kit::pane::section_card::card`): open, folded, with a
/// count and commands, a body that fills, and the same at the compact
/// density, on a sidebar. `card-states.png` in the shots folder.
#[test]
fn card_states_shot() {
    card_states_at(1.0, "");
}

#[test]
fn studio_list_states_2x() {
    card_states_at(2.0, "-2x");
    thumb_row_states_at(2.0, "-2x");
}

fn card_states_at(scale: f32, suffix: &str) {
    use crate::{theme, ui::kit::{button::ButtonKind, tokens::density::Density}};
    use crate::ui::kit::pane::section_card::CardHead;
    use crate::ui::kit::drawer::Act;
    let turn_lock = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([760.0, 520.0], scale) else {
        return;
    };
    let dir = super::frame_shots::out_dir();
    std::fs::create_dir_all(&dir).unwrap();
    // The Face card shows folded: its body hidden.
    let mut folded = false;
    let mut pressed = None;
    let column = |ui: &dear_imgui_rs::Ui, id: &str, x: f32, density: Density, folded: &mut bool, pressed: &mut Option<usize>| {
        let _density = crate::ui::kit::tokens::density::density(ui, density);
        let _bg = ui.push_style_color(dear_imgui_rs::StyleColor::WindowBg, theme::SIDEBAR);
        ui.window(id)
            .position([x, 0.0], dear_imgui_rs::Condition::Always)
            .size([360.0, 520.0], dear_imgui_rs::Condition::Always)
            .flags(dear_imgui_rs::WindowFlags::NO_DECORATION)
            .build(|| {
                crate::ui::kit::pane::section_card::card(ui, "##open", CardHead::new("Bone"), || {
                    crate::ui::kit::words::readout(ui, "l_forearm under l_upperarm", Some(theme::TEXT));
                    let mut v = 0.4;
                    let bar = crate::ui::kit::number::ValueBar { label: "X", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
                    crate::ui::kit::number::value_bar(ui, "##x", &mut v, ui.content_region_avail()[0], bar);
                });
                crate::ui::kit::pane::section_card::card(ui, "##folded", CardHead::new("Face").count(2).fold(folded), || {
                    crate::ui::kit::words::readout(ui, "hidden while folded", None);
                });
                let acts = [Act::button("Reset", "card-reset", ButtonKind::Ghost), Act::button("Save", "card-save", ButtonKind::Ghost)];
                if let Some(i) = crate::ui::kit::pane::section_card::card(ui, "##acts", CardHead::new("Presets with a long title that cuts").count(12).acts(&acts), || {
                    for name in ["salute", "wave", "crouch"] {
                        crate::ui::kit::row::list_row(ui, name, name == "wave");
                    }
                }) {
                    *pressed = Some(i);
                }
                crate::ui::kit::pane::section_card::card_filling(ui, "##fill", CardHead::new("Fills the rest"), || {
                    crate::ui::kit::words::readout(ui, "A body ending in a list that scrolls", None);
                });
            });
    };
    for _ in 0..4 {
        h.draw(|ui| {
            column(ui, "##cards-comfortable", 0.0, Density::Comfortable, &mut folded, &mut pressed);
            column(ui, "##cards-compact", 380.0, Density::Compact, &mut folded, &mut pressed);
        })
        .unwrap();
    }
    let [w, hh] = Headless::pixels(h.size, h.scale);
    write_png(&dir.join(format!("card-states{suffix}.png")), &h.read(&h.target).unwrap(), w, hh).unwrap();
    assert!(!folded, "nothing clicked the fold open");
    assert_eq!(pressed, None);
    drop(turn_lock);
}

/// Draw `body` in a sidebar window `size` for four frames and write it to
/// `name` in the shots folder.
fn kit_shot(name: &str, size: [f32; 2], scale: f32, body: impl Fn(&dear_imgui_rs::Ui)) {
    let turn_lock = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer(size, scale) else {
        return;
    };
    let dir = super::frame_shots::out_dir();
    std::fs::create_dir_all(&dir).unwrap();
    for _ in 0..4 {
        h.draw(|ui| {
            let _bg = ui.push_style_color(dear_imgui_rs::StyleColor::WindowBg, crate::theme::SIDEBAR);
            let _pad = ui.push_style_var(dear_imgui_rs::StyleVar::WindowPadding([12.0, 12.0]));
            ui.window(name)
                .position([0.0, 0.0], dear_imgui_rs::Condition::Always)
                .size(size, dear_imgui_rs::Condition::Always)
                .flags(dear_imgui_rs::WindowFlags::NO_DECORATION)
                .build(|| body(ui));
        })
        .unwrap();
    }
    let [w, hh] = Headless::pixels(h.size, h.scale);
    write_png(&dir.join(format!("{name}.png")), &h.read(&h.target).unwrap(), w, hh).unwrap();
    drop(turn_lock);
}

/// The kit's scrub bar and transport (`crate::ui::kit::timeline::scrub::scrub_bar`): frame
/// ticks, a waveform, a lit range with marks, and a transport playing.
/// `scrub-bar-states.png` in the shots folder.
#[test]
fn scrub_bar_states_shot() {
    use crate::ui::kit::timeline::scrub::Scrub;
    use crate::ui::kit::timeline::scrub::Transport;
    let wave: Vec<f32> = (0..240).map(|i| ((i as f32 * 0.21).sin() * (i as f32 * 0.037).cos()).abs() * 0.9 + 0.05).collect();
    kit_shot("scrub-bar-states", [640.0, 300.0], 1.0, |ui| {
        crate::ui::kit::words::note(ui, "Frames: a tick a frame, every fifth taller", None);
        crate::ui::kit::timeline::scrub::scrub_bar(ui, "frames", Scrub { length: 30.0, position: 12.0, ticks: Some(1.0), ..Default::default() }, 600.0);
        crate::ui::kit::words::note(ui, "A line's waveform, the played part brighter", None);
        crate::ui::kit::timeline::scrub::scrub_bar(ui, "wave", Scrub { length: 3.4, position: 1.2, wave: Some(&wave), ..Default::default() }, 600.0);
        crate::ui::kit::words::note(ui, "A range lit, two marks", None);
        crate::ui::kit::timeline::scrub::scrub_bar(ui, "range", Scrub { length: 100.0, position: 64.0, range: Some((40.0, 80.0)), marks: &[20.0, 90.0], ticks: Some(5.0), ..Default::default() }, 600.0);
        crate::ui::kit::words::note(ui, "The transport, playing", None);
        let t = Transport { playing: true, looping: true, readout: "0:01.2 / 0:03.4", speed: 1.0, speeds: &[0.25, 0.5, 1.0, 2.0] };
        crate::ui::kit::timeline::scrub::transport(ui, "transport", t, Scrub { length: 3.4, position: 1.2, wave: Some(&wave), ..Default::default() });
    });
}

/// The kit's thumb row (`crate::ui::kit::tile::thumb_row`): a picture's glyph, chips,
/// a trailing command, selected, and a long title cut. `thumb-row-states.png`
/// in the shots folder.
#[test]
fn thumb_row_states_shot() {
    thumb_row_states_at(1.0, "");
}

fn thumb_row_states_at(scale: f32, suffix: &str) {
    use crate::theme::{self, icon};
    use crate::ui::kit::tile::RowThumb;
    use crate::ui::kit::tile::ThumbRow;
    kit_shot(&format!("thumb-row-states{suffix}"), [420.0, 300.0], scale, |ui| {
        let rows = [
            ThumbRow { thumb: Some(RowThumb::Glyph(icon::RUN, theme::ACCENT)), title: "Master Chief", meta: "biped \u{b7} lockout", chips: &["51 bones"], trailing: Some((icon::PLAY, "Play")), selected: false },
            ThumbRow { thumb: Some(RowThumb::Glyph(icon::SOUND, theme::DIM)), title: "\"I need a weapon.\"", meta: "see_foe \u{b7} 0:03.4", chips: &["lip sync"], trailing: Some((icon::PLAY, "Play")), selected: true },
            ThumbRow { thumb: None, title: "No picture: the title and meta from the inset", meta: "a meta line that is long enough to be cut at the row's edge", chips: &[], trailing: None, selected: false },
            ThumbRow { thumb: Some(RowThumb::Glyph(icon::CAR, theme::DIM)), title: "objects\\vehicles\\warthog\\warthog_with_a_very_long_name", meta: "vehicle \u{b7} zanzibar", chips: &["no voice", "no limbs"], trailing: None, selected: false },
        ];
        for (i, r) in rows.iter().enumerate() {
            crate::ui::kit::tile::thumb_row(ui, &format!("row-{i}"), *r);
        }
    });
}

mod background;
mod level;
mod lights;
