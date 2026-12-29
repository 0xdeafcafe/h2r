use super::*;
use level_packs::water_sheets::{Sheet, SheetLook};
use scenario_core::geometry::Tri;
use scenario_core::water::{Body, Sea};
use sim_core::water::Bodies;
use sim_objects::buoyancy::{Floater, step_in};
use sim_objects::vehicle_behaviour::Motion;

const PLAYING: Playing<'static> = Playing { map: "zanzibar", bsp: 0, checksum: 0xaf };
const DT: f32 = 1.0 / 30.0;
const G: f32 = 4.1712;
/// The height of the level's own sea, and of its bed.
const SEA: f32 = 1.0;
const BED: f32 = -5.0;

fn quad(z: f32, transparent: bool) -> WorldPart {
    WorldPart {
        transparent,
        positions: vec![[-40.0, -40.0, z], [40.0, -40.0, z], [40.0, 40.0, z], [-40.0, 40.0, z]],
        normals: vec![[0.0, 0.0, 1.0]; 4],
        uvs: vec![[0.0, 0.0], [7.0, 0.0], [7.0, 7.0], [0.0, 7.0]],
        tris: vec![[0, 1, 2], [0, 2, 3]],
        ..WorldPart::default()
    }
}

/// A Halo 2 level: a sea on its bed, and a bank just under its surface.
fn halo2_level() -> (LitWorld, LevelWater) {
    let mut bank = quad(SEA - 0.2, false);
    bank.positions.iter_mut().for_each(|p| (p[0], p[1]) = (p[0] * 0.05 + 30.0, p[1] * 0.05));
    let world = LitWorld { parts: vec![quad(BED, false), quad(SEA, true), bank], ..LitWorld::default() };
    let sea = Body {
        id: "bsp:000000af:0".into(),
        look: "scenarios\\shaders\\sea".into(),
        centre: [0.0, 0.0, SEA],
        tris: Vec::<Tri>::new(),
        part: Some(1),
    };
    (world, LevelWater { bodies: vec![sea], ..LevelWater::default() })
}

fn styled(style: &str) -> Doc {
    let mut doc = Doc::default();
    doc.styles.insert("bsp:000000af:0".into(), style.into());
    doc
}

fn bodies_of(doc: &Doc) -> Bodies {
    let bodies = Bodies::default();
    if let Some(laid) = lay(doc, PLAYING, None, || Some(halo2_level())) {
        laid.register(&bodies, PLAYING);
    }
    bodies
}

/// A crate half as dense as water, dropped at `at`: where it is after ten
/// seconds, and how fast it goes.
fn drop_crate(bodies: &Bodies, mut at: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let of = Floater { mass: 20.0, density: 0.5, drag: [4.0, 0.0, 0.0], min: [-0.3; 3], max: [0.3; 3], center_of_mass: [0.0; 3] };
    let mut m = Motion { linear: [0.0; 3], angular: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
    for tick in 0..300 {
        m = step_in(bodies, tick, &of, at, m, DT, G);
        m.linear[2] -= G * DT;
        for (p, v) in at.iter_mut().zip(m.linear) {
            *p += v * DT;
        }
        // It keeps level: this asks how high it floats, not how it tips.
        m.angular = [0.0; 3];
    }
    (at, m.linear)
}

#[test]
fn a_crate_floats_on_a_halo_2_level_s_sea_in_halo_3_s_style_and_not_in_halo_2_s() {
    let (at, _) = drop_crate(&bodies_of(&styled("halo3")), [0.0, 0.0, 3.0]);
    assert!((at[2] - SEA).abs() < 0.5, "it floats at the sea's height: {at:?}");
    for doc in [Doc::default(), styled("halo2"), styled("halo1")] {
        let bodies = bodies_of(&doc);
        assert!(bodies.is_empty(), "{doc:?}");
        assert!(drop_crate(&bodies, [0.0, 0.0, 3.0]).0[2] < BED, "it falls as it always did");
    }
    let sea = bodies_of(&styled("halo3"));
    assert!(sea.sample([0.0, 0.0, 0.0], 0).is_some());
    assert!(sea.sample([0.0, 0.0, BED - 1.0], 0).is_none(), "a room under the bed is dry");
}

/// The picture's pack, laid as the renderer lays it, answers the same height
/// as the simulation's at every place and tick: from a whole document, and
/// with the rest of Halo 3's maps, which the simulation has no use for.
#[test]
fn the_simulated_height_is_the_drawn_height() {
    let (world, water) = halo2_level();
    let mut doc = styled("halo3");
    doc.sheets.push(sheet("tarn", [0.0; 2], true));
    let mut drawn = Pack { structure_checksum: PLAYING.checksum, ..Pack::default() };
    own_water(&mut drawn, &world, &water);
    let ground = ground_of(&world.parts);
    let (_, _, textures) = surfaces::apply_from(&mut drawn, &doc, &|| flat(PLAIN), Some(&ground), None, &mut Pictures::none());
    let textures = Textures { structure_checksum: drawn.structure_checksum, textures };
    let (picture, skipped) = super::super::body(&drawn.surfaces, &drawn.looks, &drawn.underwater, &textures);
    assert_eq!((picture.surfaces.len(), skipped), (2, 0));
    let bodies = bodies_of(&doc);
    let mut heights = Vec::new();
    for tick in [0, 1, 17, 300, 40_000] {
        for (x, y) in [(0.0, 0.0), (3.3, -7.1), (-20.0, 11.5), (29.0, 0.4), (28.6, 0.0)] {
            let at = [x, y, 0.0];
            let height = sim_core::water::WaveSurfaces::sample(&picture, at, tick).expect("water is drawn there").height;
            assert_eq!(bodies.sample(at, tick).expect("and is wet").height, height, "at {x}, {y}, tick {tick}");
            heights.push(height);
        }
    }
    let (lo, hi) = heights.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &h| (lo.min(h), hi.max(h)));
    assert!(hi - lo > 0.05, "the sea has waves: {lo} to {hi}");
}

/// One player has imported Halo 3 and has all it was drawn with, the other has
/// nothing but the map: neither goes into what is asked for.
#[test]
fn two_players_get_the_same_bodies_from_the_same_map() {
    let mut doc = styled("halo3");
    doc.sheets.push(sheet("beck", [0.0, -0.5], true));
    let one = |doc: &Doc| lay(doc, PLAYING, None, || Some(halo2_level())).expect("water");
    let (a, b) = (one(&doc), one(&Doc::parse(&doc.to_yaml().expect("text")).expect("the same document")));
    assert_eq!(a.pack, b.pack);
    assert_eq!(a.textures, b.textures);
}

/// A square of water ten units above the sea.
fn sheet(id: &str, drift: [f32; 2], floats: bool) -> Sheet {
    let corner = |x: f32, y: f32| [x, y, 11.0, 2.0, 1.0, 0.0, x * 0.5, y * 0.5];
    let look = SheetLook {
        material: None,
        style: None,
        colour: [0.02, 0.08, 0.1],
        clarity: 4.0,
        waves: [0.1, 4.0, 1.0],
        ripples: 0.5,
        crests: 0.0,
        shine: 0.04,
    };
    let corners = vec![corner(-9.0, -9.0), corner(9.0, -9.0), corner(9.0, 9.0), corner(-9.0, 9.0)];
    Sheet { id: id.into(), look, drift, shore: None, floats, under: None, corners, triangles: vec![[0, 1, 2], [0, 2, 3]] }
}

#[test]
fn a_flow_carries_a_crate_and_water_that_holds_nothing_up_does_not() {
    let of = |drift, floats| bodies_of(&Doc { sheets: vec![sheet("beck", drift, floats)], ..Doc::default() });
    // The pattern goes against v, as a river's does.
    let (at, v) = drop_crate(&of([0.0, -0.5], true), [0.0, 6.0, 11.0]);
    assert!(at[1] < 4.0 && at[0].abs() < 1.0, "carried south: {at:?}");
    assert!((v[1] + 0.5).abs() < 0.2, "at the water's own speed: {v:?}");
    let (at, _) = drop_crate(&of([0.0; 2], true), [0.0, 6.0, 11.0]);
    assert!((at[1] - 6.0).abs() < 1.0 && at[2] > 10.0, "still water keeps it: {at:?}");
    assert!(of([0.0, -0.5], false).is_empty(), "floats is off");
}

#[test]
fn water_picked_on_another_bsp_or_as_another_game_s_reads_no_file() {
    let mut elsewhere = Doc::default();
    elsewhere.styles.insert("bsp:000000b0:0".into(), "halo3".into());
    let mut flat = sheet("pool", [0.0; 2], true);
    flat.look.style = Some("halo2".into());
    elsewhere.sheets.push(flat);
    assert!(lay(&elsewhere, PLAYING, None, || panic!("the level is not opened")).is_none());
}

/// An imported level keeps its own water in its own volumes, and what is laid
/// beside it is wet too.
#[test]
fn an_import_and_what_is_laid_on_it_each_have_their_own_volumes() {
    let own = lay(&styled("halo3"), PLAYING, None, || Some(halo2_level())).expect("water");
    let doc = Doc { sheets: vec![sheet("tarn", [0.0; 2], true)], ..Doc::default() };
    let both = lay(&doc, PLAYING, Some((own.pack.clone(), own.textures.clone())), || None).expect("water");
    assert_eq!((both.own, both.settings, both.pack.surfaces.len()), (1, 1, 2));
    let bodies = Bodies::default();
    both.register(&bodies, PLAYING);
    assert_eq!(bodies.len(), 2);
    assert!(bodies.sample([20.0, 0.0, 0.0], 0).is_some(), "the import's sea");
    assert!(bodies.sample([0.0, 0.0, 10.0], 0).is_some_and(|s| s.height > 10.0), "the tarn");
    let bare = lay(&Doc::default(), PLAYING, Some((own.pack, own.textures)), || panic!("nothing to lay")).expect("the import");
    assert_eq!(bare.own, bare.pack.surfaces.len());
}

/// The four walls of a box over the bed, which face `out`.
fn walls(lo: f32, hi: f32, out: f32) -> WorldPart {
    let mut part = WorldPart::default();
    for (a, b, facing) in [
        ([lo, lo], [hi, lo], [0.0, -out, 0.0]),
        ([lo, hi], [hi, hi], [0.0, out, 0.0]),
        ([lo, lo], [lo, hi], [-out, 0.0, 0.0]),
        ([hi, lo], [hi, hi], [out, 0.0, 0.0]),
    ] {
        let n = part.positions.len() as u32;
        part.positions.extend([[a[0], a[1], BED], [b[0], b[1], BED], [b[0], b[1], SEA + 4.0], [a[0], a[1], SEA + 4.0]]);
        part.normals.extend([facing; 4]);
        part.tris.extend([[n, n + 1, n + 2], [n, n + 2, n + 3]]);
    }
    part
}

/// A bed out in open water, with a hall on it that no water comes to.
fn open_level() -> (LitWorld, LevelWater) {
    let world = LitWorld { parts: vec![quad(BED, false), walls(5.0, 19.0, 1.0), walls(6.0, 18.0, -1.0)], ..LitWorld::default() };
    let sea = Sea { checksum: PLAYING.checksum, look: "scenarios\\shaders\\ocean".into(), height: SEA, far: 256.0, fog: None };
    let body = Body { id: sea.id(), look: sea.look.clone(), centre: [0.0, 0.0, SEA], tris: Vec::new(), part: None };
    (world, LevelWater { bodies: vec![body], seas: vec![sea], ..LevelWater::default() })
}

#[test]
fn a_crate_floats_in_a_level_s_open_sea_in_halo_3_s_style_and_not_in_a_hall_under_its_height() {
    let of = |style: &str| {
        let mut doc = Doc::default();
        doc.styles.insert(level_packs::water_authored::sea_id(PLAYING.checksum), style.into());
        let bodies = Bodies::default();
        if let Some(laid) = lay(&doc, PLAYING, None, || Some(open_level())) {
            laid.register(&bodies, PLAYING);
        }
        bodies
    };
    let sea = of("halo3");
    assert_eq!(sea.len(), 1, "one body of water, however many boxes it is in");
    for at in [[0.0, 0.0, 3.0], [30.0, -20.0, 3.0], [-20.0, 25.0, 3.0]] {
        let (at, v) = drop_crate(&sea, at);
        assert!((at[2] - SEA).abs() < 0.5, "it floats at the sea's height: {at:?}");
        assert!(v[0].hypot(v[1]) < 0.3, "still water: {v:?}");
    }
    assert!(sea.sample([12.0, 12.0, 0.0], 0).is_none(), "the hall is dry");
    assert!(drop_crate(&sea, [12.0, 12.0, 3.0]).0[2] < BED);
    for style in ["original", "halo2", "halo1"] {
        assert!(of(style).is_empty(), "{style}");
    }
}
