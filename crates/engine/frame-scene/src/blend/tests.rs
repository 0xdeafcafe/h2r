use std::ops::Range;

use super::*;
use crate::light::Light;
use crate::object::ItemKey;
use crate::scene::{Instance, PartDraw, PartFlags, SceneId};
use crate::test_camera::camera;
use crate::InstanceKey;

fn close(a: V3, b: V3) -> bool {
    dist(a, b) < 1e-4
}

fn key(kind: ViewKind) -> ViewKey {
    ViewKey { kind, player: 0, view: 0 }
}

fn node(position: V3, yaw: f32) -> NodeMatrix {
    let (s, c) = yaw.sin_cos();
    NodeMatrix { scale: 1.0, forward: [c, s, 0.0], left: [-s, c, 0.0], up: [0.0, 0.0, 1.0], position }
}

fn rows_of(n: &NodeMatrix) -> [Row; 3] {
    Affine::from_node(n).to_rows()
}

fn view(kind: ViewKind, camera: Camera, instances: Range<u32>, lights: Range<u32>) -> View {
    View {
        key: key(kind),
        cut: false,
        camera,
        eyes: None,
        clusters: 0..0,
        instances,
        order: 0..0,
        world: Default::default(),
        remainder: 0,
        display_transparents: None,
        aux_depth: None,
        structure_parameters: None,
        lights,
        layers: 0..0,
        decorators: 0..0,
        decorator_remainder: 0,
        decals: 0..0,
        decal_remainder: 0,
        effects: Default::default(),
        fog: None,
        view_fog: None,
        water: None,
        water_composite: None,
        ocean: None,
        post: None,
    }
}

fn looking(yaw: f32, position: V3) -> Camera {
    Camera { position, forward: [yaw.cos(), yaw.sin(), 0.0], ..camera() }
}

fn part_key() -> ItemKey {
    ItemKey { record: 1, shader: 2, section: 0, part: 0, implementation: 0 }
}

/// One view with one object of one node and one part of one palette row.
fn scene(kind: ViewKind, cam: Camera, n: NodeMatrix, tick: u32) -> FrameScene {
    let mut s = FrameScene::default();
    s.id = SceneId { map_epoch: 1, frame: tick as u64, tick };
    s.stamp.ticks_run = 1;
    s.views.push(view(kind, cam, 0..1, 0..0));
    s.nodes.push(n);
    s.rows.extend(rows_of(&n));
    s.instances.push(Instance {
        key: InstanceKey(7),
        definition: 1,
        model: 2,
        nodes: 0..1,
        sphere: ([0.0; 3], 1.0),
        lighting: None,
        defaults: None,
        parts: 0..1,
        teleported: false,
    });
    s.parts.push(PartDraw {
        slot: 0,
        key: part_key(),
        layer: 3,
        instance: 0,
        rows: 0..3,
        // The first person's arms and weapon draw through the view's rows.
        flags: if kind == ViewKind::FirstPerson { PartFlags::AUX_DEPTH } else { PartFlags::NONE },
        subparts: None,
        emissions: None,
        level: 0,
    });
    s
}

fn world(a: NodeMatrix, b: NodeMatrix) -> (FrameScene, FrameScene) {
    (
        scene(ViewKind::Game, camera(), a, 1),
        scene(ViewKind::Game, camera(), b, 2),
    )
}

#[test]
fn the_plan_is_alpha_over_the_publish_gap_with_one_tick_of_delay() {
    let base = Instant::now();
    let (mut a, mut b) = world(node([0.0; 3], 0.0), node([1.0; 3], 0.0));
    a.stamp.published = Some(base);
    b.stamp.published = Some(base + Duration::from_millis(33));
    let at = |ms: u64| plan(&a, &b, base + Duration::from_millis(33 + ms));
    assert_eq!(at(0), Plan::Blend(0.0));
    let Plan::Blend(half) = at(16) else { panic!() };
    assert!((half - 16.0 / 33.0).abs() < 1e-3);
    assert_eq!(at(33), Plan::Newest, "alpha 1 draws B itself");
    assert_eq!(at(80), Plan::Newest, "a late next scene holds at 1");
    assert_eq!(plan(&a, &b, base), Plan::Blend(0.0), "never before B");
}

#[test]
fn no_blend_on_a_pause_a_cut_a_gap_or_another_map() {
    let base = Instant::now();
    let fresh = || {
        let (mut a, mut b) = world(node([0.0; 3], 0.0), node([1.0; 3], 0.0));
        a.stamp.published = Some(base);
        b.stamp.published = Some(base + Duration::from_millis(33));
        (a, b)
    };
    let due = base + Duration::from_millis(40);
    let (a, mut b) = fresh();
    b.stamp.ticks_run = 0;
    assert_eq!(plan(&a, &b, due), Plan::Newest);
    let (a, mut b) = fresh();
    b.cut = crate::Cut::LOAD;
    assert_eq!(plan(&a, &b, due), Plan::Newest);
    let (mut a, mut b) = fresh();
    b.stamp.published = Some(base + Duration::from_millis(46));
    assert_eq!(plan(&a, &b, due), Plan::Newest, "45 ms apart is the limit");
    a.stamp.published = None;
    assert_eq!(plan(&a, &b, due), Plan::Newest, "unstamped");
    let (mut a, b) = fresh();
    a.id.map_epoch = 0;
    assert_eq!(plan(&a, &b, due), Plan::Newest);
    let (a, mut b) = fresh();
    b.stamp.published = Some(base);
    assert_eq!(plan(&a, &b, due), Plan::Newest, "no gap");
}

#[test]
fn quaternions_round_trip_and_slerp_by_angle() {
    for yaw in [0.0f32, 0.4, 1.6, 3.0, -2.5] {
        let cols = Affine::from_node(&node([0.0; 3], yaw)).columns;
        let back = Quat::from_columns(cols).columns();
        for j in 0..3 {
            assert!(close(cols[j], back[j]), "yaw {yaw} axis {j}");
        }
    }
    let q0 = Quat::from_columns(Affine::from_node(&node([0.0; 3], 0.0)).columns);
    let q1 = Quat::from_columns(Affine::from_node(&node([0.0; 3], 1.0)).columns);
    let mid = q0.slerp(q1, 0.5).columns();
    assert!(close(mid[0], [0.5f32.cos(), 0.5f32.sin(), 0.0]));
    let long = Quat::from_columns(Affine::from_node(&node([0.0; 3], 3.1)).columns);
    let wrap = Quat::from_columns(Affine::from_node(&node([0.0; 3], -3.1)).columns);
    let across = long.slerp(wrap, 0.5).columns();
    assert!(close(across[0], [-1.0, 0.0, 0.0]), "the short way, through pi: {:?}", across[0]);
}

#[test]
fn the_camera_blends_position_and_fov_linearly_and_orientation_by_slerp() {
    let a = looking(0.0, [0.0, 0.0, 1.0]);
    let b = Camera { fov: a.fov + 0.2, ..looking(std::f32::consts::FRAC_PI_2, [4.0, 0.0, 1.0]) };
    let c = blend_camera(&a, &b, 0.5).unwrap();
    assert!(close(c.position, [2.0, 0.0, 1.0]));
    assert!(close(c.forward, [0.5f32.sqrt(), 0.5f32.sqrt(), 0.0]));
    assert!(close(c.up, [0.0, 0.0, 1.0]));
    assert!((c.fov - (a.fov + 0.1)).abs() < 1e-6);
    assert_eq!((c.near, c.far, c.viewport), (b.near, b.far, b.viewport));
    assert!(c.is_usable());
    let bad = Camera { forward: [f32::NAN; 3], ..a };
    assert!(blend_camera(&a, &bad, 0.5).is_none());
}

#[test]
fn a_camera_that_jumped_between_scenes_is_not_blended() {
    let (mut a, mut b) = world(node([0.0; 3], 0.0), node([1.0, 0.0, 0.0], 0.0));
    // A cutscene's next shot: far away and facing another way.
    a.views[0].camera = looking(0.0, [0.0; 3]);
    b.views[0].camera = looking(std::f32::consts::PI, [40.0, 0.0, 0.0]);
    let out = blend(&a, &b, 0.5);
    assert_eq!(out.cameras[0], b.views[0].camera);
    assert_eq!((out.counts.cameras_blended, out.counts.cameras_snapped), (0, 1));
    // The same place, a turn past the limit.
    b.views[0].camera = looking(std::f32::consts::FRAC_PI_2 * 1.5, [0.0; 3]);
    assert_eq!(blend(&a, &b, 0.5).cameras[0], b.views[0].camera);
    // A turn and a move inside the limits still blend.
    b.views[0].camera = looking(0.3, [1.0, 0.0, 0.0]);
    let out = blend(&a, &b, 0.5);
    assert_eq!(out.counts.cameras_blended, 1);
    assert!(close(out.cameras[0].position, [0.5, 0.0, 0.0]));
}

#[test]
fn views_blend_unless_cut_or_new_and_the_rest_is_b() {
    let (mut a, mut b) = world(node([0.0; 3], 0.0), node([1.0, 0.0, 0.0], 0.0));
    a.views[0].camera = looking(0.0, [0.0; 3]);
    b.views[0].camera = looking(0.0, [2.0, 0.0, 0.0]);
    let out = blend(&a, &b, 0.25);
    assert!(close(out.cameras[0].position, [0.5, 0.0, 0.0]));
    assert_eq!(out.counts.cameras_blended, 1);
    b.views[0].cut = true;
    let out = blend(&a, &b, 0.25);
    assert_eq!(out.cameras[0], b.views[0].camera);
    assert_eq!(out.counts.cameras_snapped, 1);
    b.views[0].cut = false;
    b.views[0].key.view = 3;
    let out = blend(&a, &b, 0.25);
    assert_eq!(out.cameras[0], b.views[0].camera, "no view of the key in A");
}

#[test]
fn nodes_and_rows_blend_translation_linear_and_rotation_by_slerp() {
    let (a, b) = world(node([0.0, 0.0, 0.0], 0.0), node([2.0, 2.0, 0.0], 1.0));
    let out = blend(&a, &b, 0.5);
    let n = out.nodes[0];
    assert!(close(n.position, [1.0, 1.0, 0.0]));
    assert!(close(n.forward, [0.5f32.cos(), 0.5f32.sin(), 0.0]));
    assert!((n.scale - 1.0).abs() < 1e-5);
    let r = Affine::from_rows(&out.rows[0..3]).unwrap();
    assert!(close(r.t, n.position));
    assert!(close(r.columns[0], n.forward));
    assert_eq!((out.counts.instances_blended, out.counts.parts_blended), (1, 1));
}

fn caster_of(handle: u32, nodes: Vec<NodeMatrix>) -> crate::NearbyCaster {
    crate::NearbyCaster {
        handle,
        definition: 1,
        nodes,
        sphere: ([0.0; 3], 1.0),
        towards_light: [0.0, 0.0, 1.0],
        strength: 0.8,
    }
}

#[test]
fn a_shadow_caster_that_is_an_instance_takes_the_blended_nodes() {
    let (a, mut b) = world(node([0.0; 3], 0.0), node([2.0, 2.0, 0.0], 0.0));
    // The instance's object (key 7), one off-screen object (key 9) and a
    // caster whose nodes are not its instance's (camera-space rows).
    b.nearby_casters.push((0, caster_of(7, vec![node([2.0, 2.0, 0.0], 0.0)])));
    b.nearby_casters.push((0, caster_of(9, vec![node([5.0, 5.0, 0.0], 0.0)])));
    b.nearby_casters.push((0, caster_of(7, vec![node([8.0, 8.0, 0.0], 0.0)])));
    let shown = blend(&a, &b, 0.5).apply(&b);
    assert!(close(shown.nearby_casters[0].1.nodes[0].position, [1.0, 1.0, 0.0]), "the blended pose");
    assert!(close(shown.nearby_casters[1].1.nodes[0].position, [5.0, 5.0, 0.0]), "no instance: the tick pose");
    assert!(close(shown.nearby_casters[2].1.nodes[0].position, [8.0, 8.0, 0.0]), "another frame: the tick pose");
}

#[test]
fn scale_blends_linearly() {
    let mut big = node([0.0; 3], 0.0);
    big.scale = 3.0;
    let (a, b) = world(node([0.0; 3], 0.0), big);
    let out = blend(&a, &b, 0.5);
    assert!((out.nodes[0].scale - 2.0).abs() < 1e-5);
}

#[test]
fn blending_at_zero_gives_a_and_the_ends_are_not_extrapolated() {
    let (a, b) = world(node([0.0, 0.0, 0.0], 0.2), node([1.0, 0.0, 0.0], 0.9));
    let out = blend(&a, &b, 0.0);
    assert!(close(out.nodes[0].position, a.nodes[0].position));
    assert!(close(out.nodes[0].forward, a.nodes[0].forward));
    let past = blend(&a, &b, 7.0);
    assert!(close(past.nodes[0].position, b.nodes[0].position), "alpha is clamped");
}

#[test]
fn an_instance_snaps_to_b_when_teleported_moved_far_changed_or_new() {
    let far = |a: &FrameScene, b: &FrameScene| blend(a, b, 0.5);
    let (a, b) = world(node([0.0; 3], 0.0), node([MAX_MOVE + 1.0, 0.0, 0.0], 0.0));
    let out = far(&a, &b);
    assert_eq!(out.nodes, b.nodes);
    assert_eq!(out.rows, b.rows);
    assert_eq!((out.counts.instances_snapped, out.counts.parts_snapped), (1, 1));

    let (a, mut b) = world(node([0.0; 3], 0.0), node([1.0, 0.0, 0.0], 0.0));
    b.instances[0].teleported = true;
    assert_eq!(far(&a, &b).nodes, b.nodes);

    let (a, mut b) = world(node([0.0; 3], 0.0), node([1.0, 0.0, 0.0], 0.0));
    b.instances[0].model = 99;
    let out = far(&a, &b);
    assert_eq!((out.nodes, out.rows), (b.nodes.clone(), b.rows.clone()));

    let (a, mut b) = world(node([0.0; 3], 0.0), node([1.0, 0.0, 0.0], 0.0));
    b.instances[0].key = InstanceKey(8);
    assert_eq!(far(&a, &b).nodes, b.nodes, "no match in A");

    let (mut a, b) = world(node([0.0; 3], 0.0), node([1.0, 0.0, 0.0], 0.0));
    a.nodes.push(node([0.0; 3], 0.0));
    a.instances[0].nodes = 0..2;
    assert_eq!(far(&a, &b).nodes, b.nodes, "another node count");
}

#[test]
fn a_part_snaps_alone_when_its_rows_do_not_match() {
    let (mut a, b) = world(node([0.0; 3], 0.0), node([2.0, 0.0, 0.0], 0.0));
    a.parts[0].key.part = 5;
    let out = blend(&a, &b, 0.5);
    assert_eq!(out.rows, b.rows, "no part of the key");
    assert_eq!(out.nodes[0].position, [1.0, 0.0, 0.0], "the nodes still blend");
    let (mut a, b) = world(node([0.0; 3], 0.0), node([2.0, 0.0, 0.0], 0.0));
    a.rows.pop();
    a.parts[0].rows = 0..2;
    assert_eq!(blend(&a, &b, 0.5).rows, b.rows, "another row count");
}

#[test]
fn a_sheared_or_mirrored_row_snaps() {
    let mut sheared = rows_of(&node([0.0; 3], 0.0));
    sheared[0][1] = 0.5;
    let ok = rows_of(&node([1.0, 0.0, 0.0], 0.0));
    assert!(blend_rows(&sheared, &ok, 0.5, None).is_none());
    let mut mirrored = rows_of(&node([0.0; 3], 0.0));
    mirrored[0][0] = -1.0;
    assert!(blend_rows(&ok, &mirrored, 0.5, None).is_none());
    assert!(blend_rows(&ok[..2], &ok[..2], 0.5, None).is_none(), "not whole rows");
}

/// Appends a native first-person part (the Halo 3 family's, drawn outside
/// the scene's parts) of `owner` holding `n`'s rows to `s`.
fn with_native(mut s: FrameScene, owner: u32, n: &NodeMatrix, flags: PartFlags) -> FrameScene {
    let start = s.rows.len() as u32;
    s.rows.extend(rows_of(n));
    s.native_parts.push(crate::NativePart {
        view: s.views[0].key,
        owner: InstanceKey(owner),
        model: 5,
        section: 1,
        part: 0,
        flags,
        rows: start..start + 3,
    });
    s
}

#[test]
fn the_first_persons_native_parts_blend_in_the_blended_camera() {
    // A native part one unit ahead of the camera in both scenes while the
    // camera turns a quarter circle: it stays ahead of the blended camera,
    // as the scene's own first-person parts do, and counts as blended.
    let quarter = std::f32::consts::FRAC_PI_2;
    let ahead = |yaw: f32| node([yaw.cos(), yaw.sin(), 0.0], yaw);
    let a = with_native(scene(ViewKind::FirstPerson, looking(0.0, [0.0; 3]), ahead(0.0), 1), 9, &ahead(0.0), PartFlags::AUX_DEPTH);
    let b = with_native(scene(ViewKind::FirstPerson, looking(quarter, [0.0; 3]), ahead(quarter), 2), 9, &ahead(quarter), PartFlags::AUX_DEPTH);
    let out = blend(&a, &b, 0.5);
    let range = b.native_parts[0].rows.start as usize..b.native_parts[0].rows.end as usize;
    let r = Affine::from_rows(&out.rows[range]).unwrap();
    assert!(close(r.t, out.cameras[0].forward), "ahead of the blended camera, not {:?}", r.t);
    assert_eq!(out.counts.parts_blended, 2, "the scene's own part and the native one");
    assert_eq!(out.counts.parts_snapped, 0);

    assert_eq!(out.counts.native_parts_blended, 1);
    assert_eq!(out.counts.native_parts_snapped, 0);

    // `apply` puts the blended rows where the family's stage reads them.
    let drawn = out.apply(&b);
    assert_ne!(drawn.rows_of_native(&drawn.native_parts[0]), b.rows_of_native(&b.native_parts[0]));
}

#[test]
fn a_native_palette_is_checked_and_identifies_the_captured_frame() {
    let pose = node([1., 0., 0.], 0.);
    let mut s = with_native(scene(ViewKind::FirstPerson, camera(), pose, 1), 9, &pose, PartFlags::AUX_DEPTH);
    s.order.push(0);
    s.views[0].order = 0..1;
    s.check().unwrap();
    let hash = crate::summary_hash(&s);
    s.rows[3][3] += 0.5;
    assert_ne!(hash, crate::summary_hash(&s));
    s.native_parts[0].rows.end += 1;
    assert!(s.check().unwrap_err().contains("native part 0 rows"));
}

#[test]
fn a_native_part_with_no_earlier_twin_draws_at_the_newer_tick() {
    let ahead = |yaw: f32| node([yaw.cos(), yaw.sin(), 0.0], yaw);
    let a = scene(ViewKind::FirstPerson, looking(0.0, [0.0; 3]), ahead(0.0), 1);
    let b = with_native(scene(ViewKind::FirstPerson, looking(0.3, [0.0; 3]), ahead(0.3), 2), 9, &ahead(0.3), PartFlags::AUX_DEPTH);
    let out = blend(&a, &b, 0.5);
    let r = b.native_parts[0].rows.clone();
    assert_eq!(out.rows[r.start as usize..r.end as usize], b.rows[r.start as usize..r.end as usize]);
    assert_eq!(out.counts.native_parts_blended, 0);
    assert_eq!(out.counts.native_parts_snapped, 1);
    assert_eq!(out.counts.native_parts_unmatched, 1);
    assert_eq!(out.counts.parts_snapped, 1);
}

#[test]
fn the_first_person_stays_locked_to_the_blended_camera() {
    // The weapon is one unit ahead of its camera in both scenes; the
    // camera turns a quarter circle. In world space the midpoint would
    // sit 0.71 from the eye; in camera space it stays 1 ahead.
    let ahead = |yaw: f32| node([yaw.cos(), yaw.sin(), 0.0], yaw);
    let mut a = scene(ViewKind::FirstPerson, looking(0.0, [0.0; 3]), ahead(0.0), 1);
    let mut b = scene(
        ViewKind::FirstPerson,
        looking(std::f32::consts::FRAC_PI_2, [0.0; 3]),
        ahead(std::f32::consts::FRAC_PI_2),
        2,
    );
    for s in [&mut a, &mut b] {
        s.views[0].camera.position = [0.0; 3];
    }
    let out = blend(&a, &b, 0.5);
    let cam = out.cameras[0];
    let n = out.nodes[0];
    assert!((len(n.position) - 1.0).abs() < 1e-4, "{:?}", n.position);
    assert!(close(n.position, cam.forward), "ahead of the blended camera");
    assert!(close(n.forward, cam.forward));
    let r = Affine::from_rows(&out.rows[0..3]).unwrap();
    assert!(close(r.t, cam.forward), "the rows follow too");

    // The same pair as a world view blends in world space.
    let (mut a, mut b) = (a, b);
    a.views[0].key.kind = ViewKind::Game;
    b.views[0].key.kind = ViewKind::Game;
    let out = blend(&a, &b, 0.5);
    assert!((len(out.nodes[0].position) - 0.5f32.sqrt()).abs() < 1e-4);
}

#[test]
fn the_first_person_body_blends_in_world_space() {
    // A still look-down body (world-space rows, no auxiliary-row bit) under
    // a camera yawing 60 degrees a tick stays put at the midpoint; the arms
    // (AUX_DEPTH) in the same view follow the camera.
    let yaw = std::f32::consts::FRAC_PI_3;
    let body = node([2.0, 0.0, 0.0], 0.0);
    let mut a = scene(ViewKind::FirstPerson, looking(0.0, [0.0; 3]), body, 1);
    let mut b = scene(ViewKind::FirstPerson, looking(yaw, [0.0; 3]), body, 2);
    for s in [&mut a, &mut b] {
        s.parts[0].flags = PartFlags::NONE;
    }
    let out = blend(&a, &b, 0.5);
    assert!(close(out.nodes[0].position, body.position), "{:?}", out.nodes[0].position);
    let r = Affine::from_rows(&out.rows[0..3]).unwrap();
    assert!(close(r.t, body.position), "the rows stay too");
    assert_eq!(out.counts.instances_snapped, 0);

    // The arms, one unit ahead of the eye, stay one ahead of the blended camera.
    let ahead = |yaw: f32| node([yaw.cos(), yaw.sin(), 0.0], yaw);
    let a = scene(ViewKind::FirstPerson, looking(0.0, [0.0; 3]), ahead(0.0), 1);
    let b = scene(ViewKind::FirstPerson, looking(yaw, [0.0; 3]), ahead(yaw), 2);
    let out = blend(&a, &b, 0.5);
    assert!(close(out.nodes[0].position, out.cameras[0].forward));
}

/// A view-projection's rows for `c`: camera-space forward, left and up,
/// then w as the depth along forward, as `AuxDepth::rows` hold `B`'s.
fn aux_rows(c: &Camera) -> [Row; 4] {
    let inv = camera_frame(c).unwrap().rigid_inverse().to_rows();
    [inv[1], inv[2], [0.0, 0.0, 0.0, 0.25], inv[0]]
}

fn clip(rows: &[Row; 4], p: V3) -> [f32; 4] {
    rows.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3])
}

#[test]
fn the_first_persons_aux_rows_follow_the_blended_camera() {
    // The weapon's parts draw through the view's auxiliary rows, `B`'s
    // view-projection. Placed by the blended camera, the weapon must
    // project where `B`'s own weapon does through `B`'s rows; `B`'s rows
    // as they are see it from `B`'s eye, a quarter turn away.
    let ahead = |yaw: f32, at: V3| node([at[0] + yaw.cos(), at[1] + yaw.sin(), 0.0], yaw);
    let (eye_a, eye_b) = ([0.0, 0.0, 0.0], [0.4, 0.0, 0.0]);
    let quarter = std::f32::consts::FRAC_PI_2;
    let mut a = scene(ViewKind::FirstPerson, looking(0.0, eye_a), ahead(0.0, eye_a), 1);
    let mut b = scene(ViewKind::FirstPerson, looking(quarter, eye_b), ahead(quarter, eye_b), 2);
    for s in [&mut a, &mut b] {
        let rows = aux_rows(&s.views[0].camera);
        s.views[0].aux_depth = Some(AuxDepth { at_hand: false, scale: 0.15, rows, clip: [1.0, 2.0], rest_rows: rows, rest_clip: [3.0, 4.0] });
    }
    let out = blend(&a, &b, 0.5);
    let drawn = out.apply(&b);
    let aux = drawn.views[0].aux_depth.expect("the view keeps its auxiliary state");
    let weapon = drawn.nodes[0].position;
    let want = clip(&b.views[0].aux_depth.unwrap().rows, b.nodes[0].position);
    for got in [clip(&aux.rows, weapon), clip(&aux.rest_rows, weapon)] {
        assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-4), "{got:?} != {want:?}");
    }
    assert_eq!((aux.scale, aux.clip, aux.rest_clip), (0.15, [1.0, 2.0], [3.0, 4.0]), "only the rows move");

    // The world through the rebased rows is seen from the blended eye.
    let cam = drawn.views[0].camera;
    let p = [cam.position[0] + 3.0 * cam.forward[0], cam.position[1] + 3.0 * cam.forward[1], 0.0];
    let at = clip(&aux.rows, p);
    assert!(at[0].abs() < 1e-4 && at[1].abs() < 1e-4 && (at[3] - 3.0).abs() < 1e-4, "{at:?}");

    // A cut view draws `B`'s rows.
    b.views[0].cut = true;
    assert_eq!(blend(&a, &b, 0.5).apply(&b).views[0].aux_depth, b.views[0].aux_depth);
}

#[test]
fn first_person_hand_rows_blend_in_world_and_snap_on_release() {
    let a_node = node([1., 0., 0.], 0.);
    let b_node = node([1., 0., 0.], 0.);
    let mut a = with_layer_item(scene(ViewKind::FirstPerson, looking(0., [0.; 3]), a_node, 1));
    let mut b = with_layer_item(scene(ViewKind::FirstPerson, looking(1.1, [0.; 3]), b_node, 2));
    a = with_native(a, 9, &a_node, PartFlags::AUX_DEPTH);
    b = with_native(b, 9, &b_node, PartFlags::AUX_DEPTH);
    let placed = crate::AuxDepth { at_hand: true, rows: [[0.; 4]; 4], rest_rows: [[0.; 4]; 4],
        scale: 0.125, clip: [0.1, 100.], rest_clip: [0.8, 100.] };
    a.views[0].aux_depth = Some(placed);
    b.views[0].aux_depth = Some(placed);
    let held = blend(&a, &b, 0.5);
    assert!(close(held.nodes[0].position, [1., 0., 0.]));
    assert_eq!(held.rows, b.rows);
    let rows = aux_rows(&b.views[0].camera);
    b.views[0].aux_depth = Some(AuxDepth { at_hand: false, rows, rest_rows: rows, ..placed });
    b.nodes[0] = node([0.3, 0.2, 0.1], 0.4);
    for chunk in b.rows.chunks_exact_mut(3) { chunk.copy_from_slice(&rows_of(&b.nodes[0])); }
    let released = blend(&a, &b, 0.5);
    assert_eq!(released.counts.parts_snapped, 2);
    assert_eq!(released.nodes, b.nodes);
    assert_eq!(released.rows, b.rows);
    assert_eq!(released.apply(&b).views[0].aux_depth, b.views[0].aux_depth);
}

/// `s` with a layer-1 item of its object over the part's rows, as the
/// first person's arms take one (`viewmodels::extract`).
fn with_layer_item(mut s: FrameScene) -> FrameScene {
    use crate::layer::{LayerInputs, LayerItem, LayerOwner, LayerPass};
    let rows = s.rows[0..3].to_vec();
    s.layer_passes.push(LayerPass {
        layer: 1, stencil_off: true, texaccum: true, items: 0..1, remainder: 0, inputs: LayerInputs::default(),
    });
    s.views[0].layers = 0..1;
    let r = s.rows.len() as u32;
    s.rows.extend(rows);
    s.layer_items.push(LayerItem {
        slot: 0,
        key: part_key(),
        level: 0,
        pass: 0,
        owner: LayerOwner::Object(InstanceKey(7)),
        model: 2,
        rows: r..r + 3,
        lighting: None,
        flags: s.parts[0].flags,
        subparts: None,
        refusal: None,
        prt: None,
    });
    s
}

/// Layer 3's `Equal` passes test the depth layer 1 wrote: an object's
/// layer item draws the very rows its part does at every display time,
/// in the first person's camera space too.
#[test]
fn a_layer_item_blends_to_the_same_rows_as_its_part() {
    let ahead = |yaw: f32| node([yaw.cos(), yaw.sin(), 0.0], yaw);
    let quarter = std::f32::consts::FRAC_PI_2;
    for kind in [ViewKind::FirstPerson, ViewKind::Game] {
        let a = with_layer_item(scene(kind, looking(0.0, [0.0; 3]), ahead(0.0), 1));
        let b = with_layer_item(scene(kind, looking(quarter, [0.0; 3]), ahead(quarter), 2));
        for t in [0.0, 0.25, 0.5, 0.9] {
            let out = blend(&a, &b, t);
            assert_ne!(out.rows[3..6], b.rows[3..6], "{kind:?} at {t}: the item blended");
            assert_eq!(out.rows[3..6], out.rows[0..3], "{kind:?} at {t}: bit for bit the part's");
        }
    }
    // A teleported owner snaps its items to B with its parts.
    let a = with_layer_item(scene(ViewKind::Game, camera(), ahead(0.0), 1));
    let mut b = with_layer_item(scene(ViewKind::Game, camera(), ahead(quarter), 2));
    b.instances[0].teleported = true;
    let out = blend(&a, &b, 0.5);
    assert_eq!(out.rows, b.rows);
}

/// The first person's owner draws its arms (model 2) and its look-down
/// body (model 3) as two instances under one key. Each blends with its
/// own model's instance in A, so the body blends in world space and the
/// arms in camera space, rather than the body matching the arms, failing
/// the model test and snapping to B's pose while the camera is between.
#[test]
fn two_models_under_one_key_each_blend_with_their_own() {
    let ahead = |yaw: f32, d: f32| node([d * yaw.cos(), d * yaw.sin(), 0.0], yaw);
    let make = |yaw: f32, tick| {
        let mut s = scene(ViewKind::FirstPerson, looking(yaw, [0.0; 3]), ahead(yaw, 1.0), tick);
        s.views[0].camera.position = [0.0; 3];
        let body = ahead(yaw, 2.0);
        s.nodes.push(body);
        s.rows.extend(rows_of(&body));
        s.instances.push(Instance { model: 3, nodes: 1..2, parts: 1..2, ..s.instances[0].clone() });
        s.parts.push(PartDraw { instance: 1, rows: 3..6, flags: PartFlags::NONE, ..s.parts[0].clone() });
        s.views[0].instances = 0..2;
        s
    };
    let (a, b) = (make(0.0, 1), make(std::f32::consts::FRAC_PI_2, 2));
    let out = blend(&a, &b, 0.5);
    let cam = out.cameras[0];
    assert_eq!((out.counts.instances_blended, out.counts.instances_snapped), (2, 0));
    assert_eq!((out.counts.parts_blended, out.counts.parts_snapped), (2, 0));
    // The body (no auxiliary-row bit) blends in world space.
    let twice = [1.0, 1.0, 0.0];
    assert!(close(out.nodes[1].position, twice), "the body in world space: {:?}", out.nodes[1].position);
    assert!(close(Affine::from_rows(&out.rows[3..6]).unwrap().t, twice), "its rows too");
    assert!(close(out.nodes[0].position, cam.forward), "the arms as before");

    // A second instance of the same key and model matches A's second.
    let (mut a, mut b) = (a, b);
    for s in [&mut a, &mut b] {
        s.instances[1].model = 2;
    }
    let out = blend(&a, &b, 0.5);
    assert!(close(out.nodes[1].position, twice), "the second, not the first: {:?}", out.nodes[1].position);
}

/// The first person's arms and look-down body hold layer items of one
/// owner with one key and different models. Each item blends with its own
/// model's item of A, and so draws the rows its part does; keyed without
/// the model, the arms' item paired with the body's rows and drew the
/// body's pose.
#[test]
fn layer_items_of_two_models_under_one_key_blend_with_their_own() {
    use crate::layer::{LayerInputs, LayerItem, LayerOwner, LayerPass};
    let ahead = |yaw: f32, d: f32| node([d * yaw.cos(), d * yaw.sin(), 0.0], yaw);
    let make = |yaw: f32, tick| {
        let mut s = scene(ViewKind::FirstPerson, looking(yaw, [0.0; 3]), ahead(yaw, 1.0), tick);
        let body = ahead(yaw, 2.0);
        s.nodes.push(body);
        s.rows.extend(rows_of(&body));
        s.instances.push(Instance { model: 3, nodes: 1..2, parts: 1..2, ..s.instances[0].clone() });
        s.parts.push(PartDraw { instance: 1, rows: 3..6, flags: PartFlags::NONE, ..s.parts[0].clone() });
        s.views[0].instances = 0..2;
        s.layer_passes.push(LayerPass {
            layer: 1, stencil_off: true, texaccum: true, items: 0..2, remainder: 0, inputs: LayerInputs::default(),
        });
        s.views[0].layers = 0..1;
        for (model, part_rows) in [(2, 0u32), (3, 3)] {
            let rows = s.rows[part_rows as usize..part_rows as usize + 3].to_vec();
            let r = s.rows.len() as u32;
            s.rows.extend(rows);
            s.layer_items.push(LayerItem {
                slot: model,
                key: part_key(),
                level: 0,
                pass: 0,
                owner: LayerOwner::Object(InstanceKey(7)),
                model,
                rows: r..r + 3,
                lighting: None,
                flags: if model == 2 { PartFlags::AUX_DEPTH } else { PartFlags::NONE },
                subparts: None,
                refusal: None,
                prt: None,
            });
        }
        s
    };
    let (a, b) = (make(0.0, 1), make(std::f32::consts::FRAC_PI_2, 2));
    let out = blend(&a, &b, 0.5);
    assert_eq!(out.rows[6..9], out.rows[0..3], "the arms' item draws the arms' part rows");
    assert_eq!(out.rows[9..12], out.rows[3..6], "the body's item draws the body's part rows");
    assert_ne!(out.rows[6..9], out.rows[9..12]);
}

#[test]
fn jump_display_frames_use_the_observer_eye_height_for_world_and_weapon() {
    // Sealed observer samples for standing, rising, the apex, falling and landing.
    let heights = [1.0, 1.25, 1.375, 1.25, 1.0, 1.0];
    let make = |tick, eye| {
        let camera = looking(0.0, [1.0, 2.0, eye]);
        let weapon = node([1.5, 2.0, eye - 0.125], 0.0);
        let mut s = scene(ViewKind::FirstPerson, camera, weapon, tick);
        s.views.insert(0, view(ViewKind::Game, camera, 0..0, 0..0));
        s
    };
    for (tick, pair) in heights.windows(2).enumerate() {
        let a = make(tick as u32, pair[0]);
        let b = make(tick as u32 + 1, pair[1]);
        for alpha in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let displayed = blend(&a, &b, alpha).apply(&b);
            let eye = (1.0 - alpha) * pair[0] + alpha * pair[1];
            for v in &displayed.views {
                assert_eq!(v.camera.position, [1.0, 2.0, eye]);
            }
            assert_eq!(displayed.rows[2][3], eye - 0.125);
        }
    }
}

#[test]
fn lights_blend_by_datum_and_definition() {
    let candidate = |x: f32, intensity: f32| LightCandidate {
        position: [x, 0.0, 0.0],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        colour_a: [0.0; 3],
        colour_b: [1.0; 3],
        intensity,
        bounds: ([0.0; 3], 1.0),
        owner: None,
        definition_kind: 0,
        volume: None,
        view_eligible: None,
        priority: None,
        weight: 1.0,
        gel_bitmap: None,
        gel_shader: None,
        constants: None,
    };
    let light = |handle, definition, c| Light {
        handle,
        definition,
        candidate: Some(c),
        ..Light::default()
    };
    let (mut a, mut b) = world(node([0.0; 3], 0.0), node([0.0; 3], 0.0));
    a.lights.push(light(5, 9, candidate(0.0, 1.0)));
    b.lights.push(light(5, 9, candidate(4.0, 3.0)));
    b.lights.push(light(6, 9, candidate(4.0, 3.0)));
    b.views[0].lights = 0..2;
    a.views[0].lights = 0..1;
    let out = blend(&a, &b, 0.5);
    let l = out.lights[0].as_ref().unwrap();
    assert!(close(l.position, [2.0, 0.0, 0.0]));
    assert_eq!(l.intensity, 2.0);
    assert!(close(l.colour_b, [1.0; 3]));
    assert!(out.lights[1].is_none(), "a new light has no earlier value");
    assert_eq!(out.counts.lights_blended, 1);
    b.lights[0].definition = 10;
    assert!(blend(&a, &b, 0.5).lights[0].is_none(), "another definition");
}

#[test]
fn the_blended_camera_is_found_by_key() {
    let (a, b) = world(node([0.0; 3], 0.0), node([0.0; 3], 0.0));
    let out = blend(&a, &b, 0.5);
    assert!(out.camera(&b, key(ViewKind::Game)).is_some());
    assert!(out.camera(&b, key(ViewKind::Alternate)).is_none());
}

#[test]
fn the_display_frames_scene_is_b_with_the_blended_values() {
    let (a, b) = world(node([0.0; 3], 0.0), node([2.0, 0.0, 0.0], 1.0));
    let blended = blend(&a, &b, 0.5);
    let s = blended.apply(&b);
    assert!(close(s.nodes[0].position, [1.0, 0.0, 0.0]), "the node is half way");
    assert_eq!(s.rows, blended.rows);
    assert_ne!(s.rows, b.rows);
    assert_eq!(s.views[0].camera, blended.cameras[0]);
    assert_eq!(s.instances, b.instances, "lists and keys stay B's");
    assert_eq!(s.parts, b.parts);
    // At zero it is A's pose in B's lists.
    let at_zero = blend(&a, &b, 0.0).apply(&b);
    assert!(close(at_zero.nodes[0].position, a.nodes[0].position));
    // A teleport and a new object draw as B.
    let (a, mut b) = world(node([0.0; 3], 0.0), node([2.0, 0.0, 0.0], 0.0));
    b.instances[0].teleported = true;
    let s = blend(&a, &b, 0.5).apply(&b);
    assert_eq!((s.nodes, s.rows), (b.nodes.clone(), b.rows.clone()));
    let (a, mut b) = world(node([0.0; 3], 0.0), node([2.0, 0.0, 0.0], 0.0));
    b.instances[0].key = InstanceKey(9);
    let s = blend(&a, &b, 0.5).apply(&b);
    assert_eq!((s.nodes, s.rows), (b.nodes.clone(), b.rows.clone()));
}

/// A node folded away, as the VR own body folds its head, neck and the
/// arms the IK draws: no axes, scale 0.
fn folded_node(position: V3) -> NodeMatrix {
    NodeMatrix { scale: 0.0, forward: [0.0; 3], left: [0.0; 3], up: [0.0; 3], position }
}

/// The VR own body's palette holds rows of nodes folded to scale 0. Such
/// a row blends its place and stays folded, and the palette's other rows
/// (the legs) blend: one folded row snapping the whole palette drew the
/// legs at the tick while the camera moved at the display rate. A row
/// that folds or unfolds between the scenes is `B`'s, and the rest still
/// blend.
#[test]
fn a_palette_with_a_folded_row_still_blends_its_other_rows() {
    let make = |leg: NodeMatrix, head: NodeMatrix, tick| {
        let mut s = scene(ViewKind::Game, camera(), leg, tick);
        s.nodes.push(head);
        s.instances[0].nodes = 0..2;
        s.rows.extend(rows_of(&head));
        s.parts[0].rows = 0..6;
        s
    };
    let a = make(node([0.0; 3], 0.0), folded_node([0.0, 0.0, 2.0]), 1);
    let b = make(node([2.0, 0.0, 0.0], 1.0), folded_node([2.0, 0.0, 2.0]), 2);
    let out = blend(&a, &b, 0.5);
    assert_eq!((out.counts.instances_blended, out.counts.parts_blended), (1, 1));
    assert!(close(out.nodes[0].position, [1.0, 0.0, 0.0]), "the leg node blends");
    assert_eq!(out.nodes[1], folded_node([1.0, 0.0, 2.0]), "the folded node blends its place");
    let leg = Affine::from_rows(&out.rows[0..3]).unwrap();
    assert!(close(leg.t, [1.0, 0.0, 0.0]) && close(leg.columns[0], [0.5f32.cos(), 0.5f32.sin(), 0.0]), "the leg row blends");
    let head = Affine::from_rows(&out.rows[3..6]).unwrap();
    assert!(close(head.t, [1.0, 0.0, 2.0]), "the folded row blends its place");
    assert!(head.columns.iter().all(|c| *c == [0.0; 3]), "and stays folded");

    // In the first person's camera space too.
    let fp = |leg, head, yaw: f32, tick| {
        let mut s = make(leg, head, tick);
        s.views[0].key.kind = ViewKind::FirstPerson;
        s.views[0].camera = looking(yaw, [0.0; 3]);
        s.parts[0].flags = PartFlags::AUX_DEPTH;
        s
    };
    let a = fp(node([1.0, 0.0, 0.0], 0.0), folded_node([1.0, 0.0, 1.0]), 0.0, 1);
    let b = fp(node([0.0, 1.0, 0.0], 1.0), folded_node([0.0, 1.0, 1.0]), std::f32::consts::FRAC_PI_2, 2);
    let out = blend(&a, &b, 0.5);
    assert_eq!(out.counts.parts_blended, 1);
    let ahead = out.cameras[0].forward;
    assert!(close(Affine::from_rows(&out.rows[3..6]).unwrap().t, [ahead[0], ahead[1], 1.0]), "locked to the camera");

    // A row that unfolds between the scenes is B's; the leg still blends.
    let a = make(node([0.0; 3], 0.0), folded_node([0.0, 0.0, 2.0]), 1);
    let b = make(node([2.0, 0.0, 0.0], 1.0), node([2.0, 0.0, 2.0], 0.0), 2);
    let out = blend(&a, &b, 0.5);
    assert_eq!(out.rows[3..6], b.rows[3..6]);
    assert_eq!(out.nodes[1], b.nodes[1]);
    assert!(close(Affine::from_rows(&out.rows[0..3]).unwrap().t, [1.0, 0.0, 0.0]));
    assert!(close(out.nodes[0].position, [1.0, 0.0, 0.0]));
}

/// The first person's arms (model 2) and look-down body (model 3) are two
/// instances of one owner. A layer item (the depth layer 3's `Equal`
/// passes test) blends when its own model's instance does, as that
/// instance's parts (the colour) do: gated on the owner's first instance
/// (the arms), a teleported body's depth blended while its colour drew
/// `B`, and the equal test passed only slices.
#[test]
fn a_layer_item_and_its_part_take_the_same_instances_pose() {
    use crate::layer::{LayerInputs, LayerItem, LayerOwner, LayerPass};
    let ahead = |yaw: f32, d: f32| node([d * yaw.cos(), d * yaw.sin(), 0.0], yaw);
    let make = |yaw: f32, tick| {
        let mut s = scene(ViewKind::FirstPerson, looking(yaw, [0.0; 3]), ahead(yaw, 1.0), tick);
        let body = ahead(yaw, 2.0);
        s.nodes.push(body);
        s.rows.extend(rows_of(&body));
        s.instances.push(Instance { model: 3, nodes: 1..2, parts: 1..2, ..s.instances[0].clone() });
        s.parts.push(PartDraw { instance: 1, rows: 3..6, flags: PartFlags::NONE, ..s.parts[0].clone() });
        s.views[0].instances = 0..2;
        s.layer_passes.push(LayerPass {
            layer: 1, stencil_off: true, texaccum: true, items: 0..2, remainder: 0, inputs: LayerInputs::default(),
        });
        s.views[0].layers = 0..1;
        for (model, part_rows) in [(2, 0u32), (3, 3)] {
            let rows = s.rows[part_rows as usize..part_rows as usize + 3].to_vec();
            let r = s.rows.len() as u32;
            s.rows.extend(rows);
            s.layer_items.push(LayerItem {
                slot: model,
                key: part_key(),
                level: 0,
                pass: 0,
                owner: LayerOwner::Object(InstanceKey(7)),
                model,
                rows: r..r + 3,
                lighting: None,
                flags: if model == 2 { PartFlags::AUX_DEPTH } else { PartFlags::NONE },
                subparts: None,
                refusal: None,
                prt: None,
            });
        }
        s
    };
    let quarter = std::f32::consts::FRAC_PI_2;
    for teleported in [1, 0] {
        let a = make(0.0, 1);
        let mut b = make(quarter, 2);
        b.instances[teleported].teleported = true;
        let out = blend(&a, &b, 0.5);
        assert_eq!(out.rows[6..9], out.rows[0..3], "teleported {teleported}: the arms' depth is their colour");
        assert_eq!(out.rows[9..12], out.rows[3..6], "teleported {teleported}: the body's depth is its colour");
        let (snapped, blended) = if teleported == 1 { (3..6, 0..3) } else { (0..3, 3..6) };
        assert_eq!(out.rows[snapped.clone()], b.rows[snapped], "the teleported instance draws B");
        assert_ne!(out.rows[blended.clone()], b.rows[blended], "the other blends");
    }
}
