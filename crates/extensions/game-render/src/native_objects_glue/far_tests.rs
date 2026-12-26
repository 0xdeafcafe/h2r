//! A far model loaded from the disc's own map (`level_objects::far`), which
//! only the game opens by name.
use super::*;
use level_objects::far::KEY_BASE;
use native_render::sky_far;
use sky_light::far::{FarItem, FarKind};
use frame_scene::SceneBuilder;

/// Carrier of Delta Halo: the disc's 05a_deltaapproach holds the
/// object; loaded with the map's loader, its pipelines built by the
/// load, a frame's plan with the inputs' defaults and time records a
/// draw packet for it (the stage holds draws, no part is left out and
/// nothing is warming).
#[test]
#[ignore = "needs H2_DISC, H2_XBE and a GPU"]
fn the_carrier_reaches_a_recorded_draw_packet() {
    let Ok(ctx) = gfx::GfxContext::headless() else { return };
    let disc = std::env::var_os("H2_DISC").expect("H2_DISC");
    let mut vfs = vfs::Vfs::new();
    vfs.mount(vfs::CDROM_DEVICE, vfs::open_disc(disc).unwrap()).unwrap();
    let map = "05a_deltaapproach";
    let (native, files) = native_map::open_from_vfs(&std::sync::Mutex::new(vfs), map)
        .expect("05a_deltaapproach on disc");
    let path = r"scenarios\objects\covenant\military\capital_ship\capital_ship";
    let definition = native
        .tags()
        .iter()
        .find(|t| tags::object::is_object_group(t.group) && t.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(path)))
        .map(|t| t.id)
        .expect("05a holds the capital ship");
    use native_render::object_streams::{STREAM_FORMATS, STREAM_FORMAT_SIZE, STREAM_TYPES};
    let image = std::fs::read(std::env::var_os("H2_XBE").expect("H2_XBE")).unwrap();
    let xbe = xbe::Xbe::parse(&image).unwrap();
    let table = xbe.bytes_at(STREAM_FORMATS, STREAM_TYPES * STREAM_FORMAT_SIZE).unwrap();
    let formats = StreamFormats::from_bytes(table);
    // Scene reset binds the XBE palette on stages 0..2. Stage 3 belongs to the lightmap.
    let palette = tags::lighting::scene_palette(|va, len| xbe.bytes_at(va, len).ok())
        .expect("the rasterizer's default scene palette");
    let palettes = [Some(palette.to_vec()), Some(palette.to_vec()), Some(palette.to_vec()), None];
    let objects = host::HostObjects::load(
        native, files, palettes, Some(formats), &[definition], &ctx.device, &ctx.queue, SEAMS,
    ).expect("the ship loads");
    assert_eq!(objects.loaded(), 1, "{:?}", objects.gaps());
    use native_render::frame_graph::targets::{COLOUR_FORMAT, DEPTH_FORMAT};
    let target = (ctx.device.clone(), COLOUR_FORMAT, DEPTH_FORMAT);
    let defaults = frame_scene::Defaults { vector: [0; 3], colour: [1.0f32.to_bits(); 3] };
    let parts = objects.prewarm(definition, defaults, Some(0.0), target.clone()).expect("its pipelines build at the load");
    assert!(parts > 0, "the ship has layer-3 parts");
    // A frame: the same plan with the frame's own inputs gets a stage of
    // draws, none warming, none left out.
    let mut scene = SceneBuilder::default();
    scene.begin(frame_scene::SceneId { map_epoch: 1, frame: 1, tick: 1 });
    let camera = frame_scene::Camera {
        position: [0.0; 3],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        fov: 1.2,
        projection_xy: None,
        viewport: [0, 0, 480, 640],
        near: 0.0625,
        far: 1024.0,
    };
    scene.open_view(frame_scene::ViewKey { kind: frame_scene::ViewKind::Game, player: 0, view: 0 }, camera).unwrap();
    let (centre, radius) = objects.sphere_of(definition).unwrap();
    let item = FarItem {
        index: 0,
        kind: FarKind::Model { path: path.to_owned(), map: map.to_owned() },
        replaces: vec![],
        yaw: 0.0,
        pitch: 10.0,
        roll: 0.0,
        distance: sky_light::far::FarDistance::Subtends(0.05),
        scale: 1.0,
        lod: 0,
        anchors: None,
    };
    let pose = sky_far::pose(&item, camera.position, camera.far, centre, radius).expect("it has a pose");
    let placement = host::HostPlacement {
        key: KEY_BASE,
        definition,
        placement: frame_scene::NodeMatrix { scale: pose.scale, forward: pose.forward, left: pose.left, up: pose.up, position: pose.position },
        light: None,
        nodes: None,
        colours: None,
    };
    let drawn = objects.stage_as(&mut scene, &[placement], Some(defaults), Some(1.0), target, true).unwrap();
    assert!(!drawn.warming && drawn.stage.is_some(), "left out: {:?}", drawn.placed.left_out);
    assert!(drawn.placed.parts > 0);
}
