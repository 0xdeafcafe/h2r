use tags::collision::{Edge, Plane, Surface, Vertex};

use super::*;

const TAG: u32 = 0xe100_0001;
const BITMAP: u32 = 7;

/// One square floor through the origin, 8 units a side, facing up.
fn floor() -> Solid {
    let corners = [[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0]];
    let edge = |i: u16| Edge {
        start_vertex: i,
        end_vertex: (i + 1) % 4,
        forward_edge: (i + 1) % 4,
        reverse_edge: u16::MAX,
        left_surface: 0,
        right_surface: u16::MAX,
    };
    Solid::new(Bsp {
        planes: vec![Plane([0.0, 0.0, 1.0, 0.0])],
        surfaces: vec![Surface {
            plane: 0,
            first_edge: 0,
            flags: 0,
            breakable_surface: 0xff,
            material: 0,
        }],
        edges: (0..4).map(edge).collect(),
        vertices: corners
            .map(|[x, y]| Vertex {
                point: [x, y, 0.0],
                edge: 0,
            })
            .to_vec(),
        ..Bsp::default()
    })
}

/// A decal between half a unit and one across, on a square picture.
fn tags() -> Tags {
    let tag = DecalTag {
        radius: bits([0.5, 1.0]),
        bitmap: BITMAP,
        maximum_sprite_extent: 32.0f32.to_bits(),
        next: NONE,
        ..DecalTag::default()
    };
    let bitmap = Bitmap {
        layout: 0,
        sequences: vec![Sequence::default()],
        images: vec![Image {
            width: 64,
            height: 64,
        }],
    };
    Tags {
        decals: HashMap::from([(TAG, tag)]),
        bitmaps: HashMap::from([(BITMAP, bitmap)]),
    }
}

fn down(position: [f32; 3]) -> Shot {
    Shot {
        position,
        direction: [0.0, 0.0, -1.0],
        tag: TAG,
        cluster: 0,
    }
}

fn built(level: &Level, shots: &[Shot]) -> (Arc<FrameScene>, Tally) {
    let mut scene = SceneBuilder::default();
    scene.begin(SceneId::default());
    let tally = build_view(0, level, &tags(), shots, 1, &mut scene).unwrap();
    (scene.seal(Stamp::default()).unwrap(), tally)
}

fn points(scene: &FrameScene) -> Vec<[f32; 3]> {
    scene
        .decals
        .iter()
        .flat_map(|item| scene.decal_vertices_of(item))
        .map(|v| v.position())
        .collect()
}

fn is_near(a: [f32; 3], b: [f32; 3]) -> bool {
    let off = sub(a, b);
    dot(off, off).sqrt() < 1e-3
}

#[test]
fn decal_views_keep_their_scenario_bsp_across_empty_structures() {
    let level = Level::new(Some(floor()), Vec::new(), Vec::new());
    let mut scene = SceneBuilder::default();
    scene.begin(SceneId::default());
    for bsp in [1, 4] {
        let shots = [down([1.0, 2.0, 0.5])];
        build_view(bsp, &level, &tags(), &shots, 1, &mut scene).unwrap();
    }
    let scene = scene.seal(Stamp::default()).unwrap();
    let bsps: Vec<_> = scene.views.iter().map(|view| view.key.view).collect();
    assert_eq!(bsps, [1, 4]);
}

#[test]
fn a_yaw_and_a_pitch_are_a_direction() {
    assert!(is_near(direction(0, 0), [1.0, 0.0, 0.0]));
    assert!(is_near(direction(127, 0), [-1.0, 0.0, 0.0]));
    assert!(is_near(direction(0, 127), [0.0, 0.0, 1.0]));
    assert!(is_near(direction(64, -127), [0.0, 0.0, -1.0]));
}

#[test]
fn a_decal_thrown_at_a_floor_is_one_quad_on_it() {
    let level = Level::new(Some(floor()), Vec::new(), Vec::new());
    let (scene, tally) = built(&level, &[down([1.0, 2.0, 0.5])]);
    assert_eq!(tally, Tally::default());
    assert_eq!(scene.decals.len(), 1);
    let points = points(&scene);
    assert_eq!(points.len(), 4);
    for [x, y, z] in points {
        assert!(z.abs() < 0.02, "on the floor: {z}");
        let across = f32::hypot(x - 1.0, y - 2.0);
        assert!((0.3..=1.5).contains(&across), "{across} from its middle");
    }
}

#[test]
fn a_decal_that_meets_no_surface_is_counted() {
    let level = Level::new(Some(floor()), Vec::new(), Vec::new());
    let up = Shot {
        direction: [0.0, 0.0, 1.0],
        ..down([0.0, 0.0, -0.5])
    };
    let shots = [
        // From behind the floor, past its edge, and too far from it.
        up,
        down([5.0, 0.0, 0.5]),
        down([0.0, 0.0, 3.0]),
    ];
    let (scene, tally) = built(&level, &shots);
    assert!(scene.decals.is_empty());
    assert_eq!(tally.missed, 3);
    assert_eq!(tally.gaps(), ["3 are not drawn: no surface is there"]);
}

/// Instanced geometry has a space of its own: here the floor stands half
/// as large, turned a quarter about up, over the structure's.
#[test]
fn a_decal_lies_on_the_nearest_of_a_structure_and_its_instances() {
    let placement = InstancedGeometryInstance {
        scale: 0.5,
        basis: [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        position: [10.0, 0.0, 0.25],
        definition: 0,
        raw: Vec::new(),
    };
    let level = Level::new(None, vec![Some(floor())], vec![placement.clone()]);
    let (scene, tally) = built(&level, &[down([11.0, 1.0, 0.5])]);
    assert_eq!(tally, Tally::default());
    for [x, y, z] in points(&scene) {
        assert!((z - 0.25).abs() < 0.02, "on the instance: {z}");
        assert!(f32::hypot(x - 11.0, y - 1.0) <= 1.5, "{x}, {y}");
    }

    let over = InstancedGeometryInstance {
        position: [0.0, 0.0, 0.25],
        ..placement
    };
    let both = Level::new(Some(floor()), vec![Some(floor())], vec![over]);
    let landing = both.land(&down([0.0, 0.0, 0.5])).unwrap();
    assert!(landing.matrix.is_some() && is_near(landing.hit, [0.0, 0.0, 0.25]));
    let landing = both.land(&down([3.0, 0.0, 0.5])).unwrap();
    assert!(landing.matrix.is_none() && is_near(landing.hit, [3.0, 0.0, 0.0]));
}
