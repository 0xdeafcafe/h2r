//! A map's own sky in its build: no disc.

use content_kit::stage::Player;

use super::{Dressed, FILE, Loaded, Worn, dress, from_package, keep, kept, lamp, lay_weather, load, picture_file, read, read_worn, shown};
use crate::disc::{Opened, Whole};
use crate::template::{Kind, Template};
use sky_edit::{Backdrop, Clock, Cut, GameCut, Kind as Layer, Orb, Path, Picture, Piece, Place, Sky, presets};

const EYE: [f32; 3] = [0.0, 0.0, 1.0];

fn small(sky: &Sky) -> Dressed {
    dress(sky, &Loaded::default(), EYE, 32).expect("a sky")
}

#[test]
fn a_face_in_the_sun_and_one_in_the_shade_look_as_the_sky_has_them() {
    let sky = Sky::default();
    let now = sky.at(13.0, 0.0, None).expect("a sky");
    let (light, own) = (now.light(), small(&sky).worn.lamp);
    let sun = light.sun.expect("a sun");
    for i in 0..3 {
        let lit = own.fill[i] + own.colour[i] * own.power;
        assert!((lit - shown(sun.colour[i] + light.above[i])).abs() < 1e-3, "part {i}: {lit}");
        assert!((own.fill[i] - shown(light.above[i])).abs() < 1e-3, "part {i}");
    }
    let [azimuth, up] = sky_edit::angles(sky.day.sun(13.0));
    assert!((own.azimuth - azimuth).abs() < 1e-3 && (own.up - up).abs() < 1e-3);
}

#[test]
fn every_preset_makes_a_layout_the_kit_takes() {
    let t = Template::builtin().expect("the template");
    let player = Player { height: 0.7, radius: 0.2 };
    for (name, sky) in presets::all() {
        let t = t.clone().with_sky(Some(small(&sky)));
        let l = t.lit_layout(player).unwrap_or_else(|e| panic!("{name}: {e}"));
        let sun = l.lights.sun;
        assert!(sun.elevation > 0.0 && sun.elevation <= 90.0 && sun.power > 0.0, "{name}: {sun:?}");
        assert!(sun.color.iter().chain(&l.lights.fill).all(|v| v.is_finite() && *v >= 0.0), "{name}: {sun:?}");
        let dome = l.dome.expect("its own sky");
        assert_eq!((dome.picture.width, dome.picture.height), (64, 32), "{name}");
        assert!(t.sky_for(Kind::Multiplayer).is_none(), "{name}: the base's sky would hide it");
    }
}

#[test]
fn a_sky_that_did_not_change_is_drawn_once() {
    let drawn = std::cell::Cell::new(0);
    let evening = presets::named("golden evening").expect("a preset");
    let draw = |sky: &Sky, eye| {
        let make = || {
            drawn.set(drawn.get() + 1);
            Ok(small(sky))
        };
        kept(sky, eye, make).expect("a sky").worn.key
    };
    let first = draw(&evening, [1.0, 2.0, 3.0]);
    assert_eq!((draw(&evening, [1.0, 2.0, 3.0]), drawn.get()), (first.clone(), 1));
    // From another place its fog is another, and so is another sky.
    draw(&evening, [1.0, 2.0, 4.0]);
    assert_ne!(draw(&Sky::default(), [1.0, 2.0, 3.0]), first);
    assert_eq!(drawn.get(), 3);
}

#[test]
fn a_sun_that_is_down_leaves_light_and_says_so() {
    let mut sky = Sky::default();
    sky.day.clock = Clock::Still { hour: 0.0 };
    let (dark, notes) = lamp(&sky, 0.0, Loaded::default().pictures()).expect("a sky");
    assert!(dark.power <= 1e-3 && notes.len() == 1, "{dark:?} {notes:?}");
    // A sun fixed under a map in space.
    sky.horizon = false;
    sky.day.path = Path::Fixed { azimuth: 40.0, up: -30.0 };
    let (low, notes) = lamp(&sky, 0.0, Loaded::default().pictures()).expect("a sky");
    assert!((low.up - 1.0).abs() < 1e-6 && low.power > 0.1 && notes.len() == 1, "{low:?} {notes:?}");
}

#[test]
fn the_package_s_document_and_pictures_are_what_is_worn() {
    let dir = tempfile::tempdir().expect("a folder");
    let at = dir.path();
    assert!(from_package(at, EYE).expect("no document is no fault").is_none());
    let mut sky = Sky { backdrop: Backdrop::Picture(Picture::new("dusk")), ..Sky::default() };
    let moon = Orb { lit: false, art: Some("face".into()), ..Orb::new(Place::At { azimuth: 0.0.into(), up: 40.0.into() }, 20.0) };
    sky.layers = vec![sky_edit::Layer::new("moon", Layer::Moon(moon))];
    std::fs::write(at.join(FILE), serde_json::to_vec(&sky).expect("JSON")).expect("written");
    assert_eq!(read(at).expect("read").as_ref(), Some(&sky));
    // Both pictures are named as missing, and the build is refused without
    // its backdrop.
    let loaded = load(at, &sky);
    assert!(loaded.missing.len() == 2 && loaded.missing[0].contains("dusk"), "{:?}", loaded.missing);
    assert!(from_package(at, EYE).is_err());
    let write = |name: &str, w: u32, h: u32, colour: [u8; 4]| {
        let file = picture_file(at, name).expect("a name");
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("made");
        let mut encoder = png::Encoder::new(std::fs::File::create(file).expect("a file"), w, h);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().expect("a header");
        writer.write_image_data(&colour.repeat((w * h) as usize)).expect("pixels");
    };
    write("dusk", 32, 16, [0, 0, 128, 255]);
    write("face", 8, 8, [255, 0, 0, 255]);
    let loaded = load(at, &sky);
    assert!(loaded.missing.is_empty(), "{:?}", loaded.missing);
    let worn = dress(&sky, &loaded, EYE, 64).expect("a sky");
    // The moon's face is red, 40 degrees up in the north; the rest is blue.
    let middle = worn.dome.picture.get(64, 17);
    assert!(middle[0] > 200 && middle[1] < 160, "{middle:?}");
    let west = worn.dome.picture.get(32, 40);
    assert!(west[2] > west[0], "{west:?}");
    assert!(picture_file(at, "../face").is_err() && picture_file(at, "").is_err());
}

#[test]
fn what_a_map_wears_is_written_down_and_taken_away() {
    let dir = tempfile::tempdir().expect("a folder");
    let worn = small(&Sky::default()).worn;
    keep(dir.path(), Some(&worn)).expect("written");
    assert_eq!(read_worn(dir.path()).as_ref(), Some(&worn));
    keep(dir.path(), None).expect("taken away");
    keep(dir.path(), None).expect("nothing to take away");
    assert_eq!(read_worn(dir.path()), None::<Worn>);
    // The same sky has the same key, and another its own.
    assert_eq!(small(&Sky::default()).worn.key, worn.key);
    let evening = presets::named("golden evening").expect("a preset");
    assert_ne!(small(&evening).worn.key, worn.key);
}

#[test]
fn pieces_are_cut_from_the_disc_and_what_is_not_there_is_said() {
    let dir = tempfile::tempdir().expect("a folder");
    let at = dir.path();
    let cut = GameCut {
        map: "harbour".into(),
        model: r"invented\harbour".into(),
        section: 0,
        part: 0,
        bit: None,
        shader: r"invented\moon".into(),
    };
    let mut sky = Sky::default();
    let stands = |to: [f32; 3]| Layer::Piece(Piece::new(Cut::Game(cut.clone()), to));
    sky.layers = vec![sky_edit::Layer::new("far-moon", stands([900.0, 0.0, 0.0]))];
    std::fs::write(at.join(FILE), serde_json::to_vec(&sky).expect("JSON")).expect("written");
    let mut worn = from_package(at, EYE).expect("read").expect("a sky");
    assert!(worn.parts.is_some() && worn.dome.sky.is_none() && worn.notes.is_empty(), "{:?}", worn.notes);
    let none = |name: &str| -> Opened<Vec<u8>> { Err(format!("{name} is not on the disc")) };
    worn.cut(r"maps\new\sky\own", &Whole::new(&none)).expect("cut");
    assert!(worn.notes.iter().any(|n| n.contains("far-moon") && n.contains("not on the disc")), "{:?}", worn.notes);
    // What is painted still goes in.
    let own = worn.dome.sky.as_ref().expect("the painted sky");
    assert!(own.triangles() > 0 && own.clear.is_none());
    // A piece that moved is another sky, whatever is painted.
    let here = small(&sky).worn.key;
    sky.layers = vec![sky_edit::Layer::new("far-moon", stands([900.0, 50.0, 0.0]))];
    assert_ne!(small(&sky).worn.key, here);
}

fn clouded(cover: f32) -> Sky {
    let clouds = sky_edit::Clouds { cover: cover.into(), ..Default::default() };
    Sky { layers: vec![sky_edit::Layer::new("high", Layer::Clouds(clouds))], ..Sky::default() }
}

/// One set of clouds: a part of the sky that is painted, and the layer that
/// stands in for that very part where clouds have depth.
#[test]
fn a_build_lays_a_sky_s_clouds_with_depth_over_its_painted_ones() {
    let dir = tempfile::tempdir().expect("a folder");
    let at = dir.path();
    let none = |name: &str| -> Opened<Vec<u8>> { Err(format!("{name} is not on the disc")) };
    let built = |sky: &Sky| {
        std::fs::write(at.join(FILE), serde_json::to_vec(sky).expect("JSON")).expect("written");
        let mut worn = from_package(at, EYE).expect("read").expect("a sky");
        worn.cut(r"maps\new\sky\own", &Whole::new(&none)).expect("made");
        worn
    };
    let worn = built(&clouded(0.5));
    let own = worn.dome.sky.as_ref().expect("a sky of its own");
    let [painted] = &own.clouds[..] else { panic!("{:?}", own.clouds) };
    assert!(painted.starts_with(r"maps\new\sky\own"), "{painted}");
    assert!(worn.clouds.as_ref().expect("a layer").contains(&format!("shad:{painted}'")), "{:?}", worn.clouds);
    // One with no clouds is the dome that any other is, and has no layer.
    let bare = built(&Sky { layers: Vec::new(), ..Sky::default() });
    assert!(bare.dome.sky.is_none() && bare.clouds.is_none());
    let t = Template::builtin().expect("the template").with_sky(Some(bare));
    assert_eq!(super::lay_clouds(vec![7; 3], &t, "yard").expect("nothing to lay"), [7; 3]);
}

#[test]
fn a_map_is_built_again_for_clouds_of_another_height() {
    let mut higher = clouded(0.5);
    let Layer::Clouds(clouds) = &mut higher.layers[0].kind else { panic!("clouds") };
    clouds.height = 480.0.into();
    assert_ne!(small(&clouded(0.5)).worn.key, small(&higher).worn.key);
}

/// A map is built again for its rain and for where it is dry.
#[test]
fn rain_and_where_it_is_dry_are_part_of_what_is_worn() {
    let clear = small(&Sky::default()).worn.key;
    let mut sky = Sky::default();
    sky.weather.rain.amount = 0.5.into();
    let wet = small(&sky).worn.key;
    let shape = sky_edit::Shape::Round { at: [0.0; 2], size: [4.0; 2], turn: 0.0 };
    sky.weather.dry.push(sky_edit::Volume { shape, floor: 0.0, ceiling: 3.0 });
    let hut = small(&sky).worn.key;
    assert!(clear != wet && wet != hut);
    sky.weather.lightning.often = 3.0.into();
    assert_ne!(small(&sky).worn.key, hut, "lightning is in the map too");
}

/// With nothing brought from a disc a map stays as it is.
#[test]
fn a_map_with_no_weather_brought_is_not_touched() {
    let mut sky = Sky::default();
    sky.weather.snow.amount = 0.5.into();
    let template = Template::builtin().expect("the template").with_sky(Some(small(&sky)));
    let (bytes, said) = lay_weather(vec![1, 2, 3], &template, "tiny").expect("nothing to lay");
    assert_eq!((bytes, said.len()), (vec![1, 2, 3], 0));
}
