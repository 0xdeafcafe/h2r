use native_render::world_pick::WorldHit;
use render_bridge::native_world::StructureHit;

use super::*;

/// A camera at the origin looking down +x, z up, 640x480, 90 degrees.
fn camera() -> RenderCamera {
    RenderCamera {
        position: [0.0; 3],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        fov: std::f32::consts::FRAC_PI_2,
        projection_xy: None,
        viewport: [0, 0, 480, 640],
        near: 0.1,
        far: 100.0,
    }
}

#[test]
fn world_camera_pick_follows_the_live_eye_between_seals() {
    use frame_scene::{ViewKey, ViewKind};
    let key = ViewKey { kind: ViewKind::Game, player: 0, view: 0 };
    let sealed = camera();
    let eye = native_render::live_view::Eye {
        position: [1., 0., 0.],
        forward: [0., 1., 0.],
        up: [0., 0., 1.],
    };
    let live = pick_camera(key, sealed, Some(eye));
    assert_eq!(sealed.ray([0., 0.]), ([0.; 3], [1., 0., 0.]));
    assert_eq!(live.ray([0., 0.]), (eye.position, eye.forward));
    // At the edge the same lens turns the ray by exactly the same yaw.
    let (_, [x, y, z]) = sealed.ray([0.75, -0.5]);
    assert_eq!(live.ray([0.75, -0.5]), (eye.position, [-y, x, z]));
    assert_eq!(pick_camera(key, sealed, None), sealed);
    assert_eq!(pick_camera(ViewKey { view: 1, ..key }, sealed, Some(eye)), sealed);
}

fn params(x: f32, y: f32) -> RenderPickParams {
    RenderPickParams {
        x,
        y,
        ..Default::default()
    }
}

fn pose(dir: [f32; 3]) -> Pose {
    Pose {
        frame: 9,
        view: "game:0:0".into(),
        window: [1280, 960],
        origin: [0.0; 3],
        dir,
        camera: camera(),
    }
}

fn wall_hit(
    owner: Owner,
    part: u32,
    material: u16,
    shader: u32,
    distance: f32,
    same: &[(u8, u32)],
) -> StructureHit {
    StructureHit {
        hit: WorldHit {
            owner,
            part,
            material,
            transparent: false,
            triangle: 4,
            distance,
            point: [distance, 0.0, 0.0],
            bary: [0.2, 0.3, 0.5],
            vertices: [4, 5, 6],
        },
        shader: Some(shader),
        same_material: same.to_vec(),
    }
}

fn object(handle: u32, centre: [f32; 3], radius: f32) -> Candidate {
    Candidate {
        handle,
        facts: ObjectFacts {
            header_flags: 0,
            kind: 6,
            cluster: 3,
            body_flags: 0,
            parent: u32::MAX,
            definition: 0xe3d0_0042,
            render_model: None,
            position: centre,
            bound_centre: centre,
            bound_radius: radius,
            placement: -1,
            scene_lights: None,
            halo1_lighting: false,
            structure_light: u16::MAX,
            holds_sample: false,
        },
    }
}

fn names(index: u32) -> Option<String> {
    match index {
        0x0042 => Some("scenery\\rock_large".into()),
        0x0123 => Some("levels\\a30\\shaders\\wall".into()),
        _ => None,
    }
}

#[test]
fn a_point_is_taken_from_the_windows_top_left_in_pixels_or_as_a_fraction() {
    let window = [1280, 960];
    // The centre, however it is said.
    assert_eq!(ndc_of(&params(640.0, 480.0), window), Ok([0.0, 0.0]));
    assert_eq!(ndc_of(&params(0.5, 0.5), window), Ok([0.0, 0.0]));
    // Top left is (-1, +1); bottom right (+1, -1).
    assert_eq!(ndc_of(&params(0.0, 0.0), window), Ok([-1.0, 1.0]));
    assert_eq!(ndc_of(&params(1280.0, 960.0), window), Ok([1.0, -1.0]));
    // A pixel position of 1 is a pixel when the unit says so.
    let one = RenderPickParams {
        unit: Some("pixels".into()),
        ..params(1.0, 1.0)
    };
    let [x, y] = ndc_of(&one, window).unwrap();
    assert!(
        (x + 0.99844).abs() < 1e-4 && (y - 0.99792).abs() < 1e-4,
        "{x} {y}"
    );
    assert!(
        ndc_of(&params(1300.0, 10.0), window)
            .unwrap_err()
            .contains("outside the 1280x960 window")
    );
    assert!(
        ndc_of(&params(10.0, 10.0), [0, 0])
            .unwrap_err()
            .contains("not known")
    );
}

#[test]
fn the_ray_through_a_window_point_is_the_cameras() {
    let c = camera();
    let ndc = ndc_of(&params(0.5, 0.5), [1280, 960]).unwrap();
    let (o, d) = c.ray(ndc);
    assert_eq!((o, d), ([0.0; 3], [1.0, 0.0, 0.0]));
    // The top of the window looks 45 degrees up: z is up, the lens 90.
    let (_, up) = c.ray(ndc_of(&params(0.5, 0.0), [1280, 960]).unwrap());
    assert!((up[2] - up[0]).abs() < 1e-5 && up[2] > 0.0, "{up:?}");
    // The left of the window looks to the camera's left, +y.
    let (_, left) = c.ray(ndc_of(&params(0.0, 0.5), [1280, 960]).unwrap());
    assert!(left[1] > 0.0, "{left:?}");
}

#[test]
fn hits_come_back_nearest_first_across_structure_and_objects() {
    let wall = StructurePick {
        map: "a30".into(),
        bsp: 1,
        hits: vec![
            wall_hit(Owner::Cluster(7), 2, 5, 0x0123, 12.0, &[(3, 2)]),
            wall_hit(Owner::Cluster(8), 0, 6, 0x0999, 40.0, &[(3, 0)]),
        ],
    };
    // A rock between the wall and the camera, a crate behind the far wall,
    // one off the ray.
    let objects = [
        object(0xe3d0_0001, [5.0, 0.0, 0.0], 1.0),
        object(0xe3d0_0002, [60.0, 0.0, 0.0], 2.0),
        object(0xe3d0_0003, [5.0, 9.0, 0.0], 1.0),
    ];
    let out = assemble(pose([1.0, 0.0, 0.0]), Ok(wall), &objects, &[], &names, 8);
    let order: Vec<(&str, f32)> = out
        .hits
        .iter()
        .map(|h| (h.kind.as_str(), (h.distance * 10.0).round() / 10.0))
        .collect();
    assert_eq!(
        order,
        [
            ("object", 4.0),
            ("structure", 12.0),
            ("structure", 40.0),
            ("object", 58.0)
        ]
    );
    assert_eq!(
        (out.frame, out.view.as_str(), out.window),
        (9, "game:0:0", [1280, 960])
    );

    let rock = &out.hits[0];
    assert_eq!(rock.handle.as_deref(), Some("0xe3d00001"));
    assert_eq!(rock.id, rock.handle, "the id render.object takes");
    assert_eq!(rock.definition.as_deref(), Some("scenery\\rock_large"));
    assert_eq!(
        (rock.cluster, rock.tested.as_str()),
        (Some(3), "bounding_sphere")
    );
    assert!(rock.point[0] > 3.9 && rock.point[0] < 4.1);

    // A limit keeps the nearest.
    let two = assemble(
        pose([1.0, 0.0, 0.0]),
        Err("x".into()),
        &objects,
        &[],
        &names,
        1,
    );
    assert_eq!(two.hits.len(), 1);
    assert_eq!(two.hits[0].handle.as_deref(), Some("0xe3d00001"));
}

#[test]
fn a_structure_hit_names_its_cluster_material_shader_and_togglable_parts() {
    let pick = StructurePick {
        map: "a30".into(),
        bsp: 1,
        hits: vec![wall_hit(
            Owner::Cluster(7),
            2,
            5,
            0x0123,
            12.0,
            &[(3, 2), (15, 4)],
        )],
    };
    // Layer 1 also draws part 2 of cluster 7 with the same shader (a layer
    // item), another cluster's item and another shader's do not count.
    let layers = [
        LayerPart {
            layer: 1,
            owner: Owner::Cluster(7),
            part: 2,
            shader: 0x0123,
        },
        LayerPart {
            layer: 1,
            owner: Owner::Cluster(7),
            part: 3,
            shader: 0x0777,
        },
        LayerPart {
            layer: 1,
            owner: Owner::Cluster(9),
            part: 2,
            shader: 0x0123,
        },
        LayerPart {
            layer: 3,
            owner: Owner::Cluster(7),
            part: 2,
            shader: 0x0123,
        },
    ];
    let out = assemble(pose([1.0, 0.0, 0.0]), Ok(pick), &[], &layers, &names, 8);
    let h = &out.hits[0];
    assert_eq!(h.kind, "structure");
    assert_eq!((h.cluster, h.instance, h.bsp), (Some(7), None, Some(1)));
    assert_eq!(
        (h.material, h.part, h.triangle),
        (Some(5), Some(2), Some(4))
    );
    assert_eq!(h.shader.as_deref(), Some("levels\\a30\\shaders\\wall"));
    let parts: Vec<(u8, u32, &str)> = h
        .parts
        .iter()
        .map(|p| (p.layer, p.part, p.toggle.as_str()))
        .collect();
    assert_eq!(
        parts,
        [
            (1, 2, "structure.cluster7.part2"),
            (3, 2, "structure.cluster7.part2"),
            (15, 4, "structure.cluster7.part4"),
        ],
        "layer 3 once though two sources say it"
    );
    assert_eq!(h.tested, "triangles");
    assert_eq!((h.bary, h.vertices), (Some([0.2, 0.3, 0.5]), Some([4, 5, 6])));
}

#[test]
fn an_instance_hit_is_a_placement_and_a_missing_name_is_the_tag_index() {
    let pick = StructurePick {
        map: "a30".into(),
        bsp: 0,
        hits: vec![wall_hit(Owner::Instance(4), 0, u16::MAX, 0x0999, 3.0, &[])],
    };
    let out = assemble(pose([1.0, 0.0, 0.0]), Ok(pick), &[], &[], &names, 8);
    let h = &out.hits[0];
    assert_eq!((h.cluster, h.instance, h.material), (None, Some(4), None));
    assert_eq!(h.shader.as_deref(), Some("tag 0x0999"));
}

#[test]
fn what_could_not_be_tested_is_said_and_deleted_objects_are_skipped() {
    let mut gone = object(0xe3d0_0005, [5.0, 0.0, 0.0], 1.0);
    gone.facts.header_flags = 0x10;
    let mut hidden = object(0xe3d0_0006, [6.0, 0.0, 0.0], 1.0);
    hidden.facts.body_flags = 1;
    let out = assemble(
        pose([1.0, 0.0, 0.0]),
        Err("the active BSP's world is not resident".into()),
        &[gone, hidden],
        &[],
        &names,
        8,
    );
    assert!(out.hits.is_empty());
    assert!(
        out.notes
            .iter()
            .any(|n| n.contains("structure not tested: the active BSP's world")),
        "{:?}",
        out.notes
    );
    assert!(
        out.notes.iter().any(|n| n.contains("2 deleted or hidden")),
        "{:?}",
        out.notes
    );
}

fn pane_hit(owner: Owner, part: u32, material: u16, shader: u32, distance: f32, transparent: bool) -> StructureHit {
    let mut h = wall_hit(owner, part, material, shader, distance, &[]);
    h.hit.transparent = transparent;
    h
}

#[test]
fn transparent_parts_in_front_of_and_behind_the_opaque_hit_are_listed_nearest_first() {
    // An opaque wall at 12; a layer-15 pane in front at 6, one behind it at
    // 20, and a layer-5 part (an opaque-list part another layer draws) at 9.
    let hits = vec![
        pane_hit(Owner::Cluster(3), 1, 5, 0x0123, 6.0, true),
        pane_hit(Owner::Instance(2), 4, 7, 0x0777, 20.0, true),
        pane_hit(Owner::Cluster(7), 3, 8, 0x0123, 9.0, false),
    ];
    let layers = [
        LayerPart { layer: 5, owner: Owner::Cluster(7), part: 3, shader: 0x0123 },
        // A layer-3 item is the world pass's, not an entry.
        LayerPart { layer: 3, owner: Owner::Cluster(7), part: 3, shader: 0x0123 },
        // A layer-8 item of the front pane puts it in two layers.
        LayerPart { layer: 8, owner: Owner::Cluster(3), part: 1, shader: 0x0123 },
    ];
    let out = transparents(Some(12.0), hits, &layers, &names);
    let rows: Vec<(u8, u32, f32, bool, &str)> = out
        .iter()
        .map(|t| (t.layer, t.part, t.distance, t.behind_opaque, t.toggle.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            (8, 1, 6.0, false, "structure.cluster3.part1"),
            (15, 1, 6.0, false, "structure.cluster3.part1"),
            (5, 3, 9.0, false, "structure.cluster7.part3"),
            (15, 4, 20.0, true, "structure.instance2.part4"),
        ]
    );
    assert_eq!((out[0].cluster, out[0].instance), (Some(3), None));
    assert_eq!((out[3].cluster, out[3].instance), (None, Some(2)));
    assert_eq!(out[0].shader.as_deref(), Some("levels\\a30\\shaders\\wall"));
    assert_eq!(out[0].point, [6.0, 0.0, 0.0]);
    // With no opaque hit nothing is behind one.
    let none = transparents(None, vec![pane_hit(Owner::Cluster(3), 1, 5, 0x0123, 6.0, true)], &[], &names);
    assert_eq!(none.len(), 1);
    assert!(!none[0].behind_opaque);
}
