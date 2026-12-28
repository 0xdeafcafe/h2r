use super::*;

/// A disc with nothing on it.
fn empty() -> Skies {
    Skies::new(Box::new(|map: &str| Err(format!("the disc has no {map}"))))
}

fn sky_with(from: sky_edit::Cut) -> Sky {
    let mut sky = Sky::default();
    let layer = Layer::new("far", Kind::Piece(Piece::new(from, [1_000.0, 0.0, 0.0])));
    sky.apply(&Op::PutLayer { layer, at: None }).unwrap();
    sky
}

#[test]
fn a_piece_the_disc_does_not_have_is_named_and_the_paint_stays() {
    let cut = GameCut { map: "nowhere".into(), model: "m".into(), section: 0, part: 0, bit: None, shader: "s".into() };
    let sky = sky_with(sky_edit::Cut::Game(cut));
    let paint = Picture { width: 8, height: 4, rgba: [1, 2, 3, 255].repeat(32) };
    let Over { picture, notes, reading } = empty().over(&sky, &Arc::default(), 12.0, &paint);
    assert!(picture == paint && reading.is_empty());
    assert!(notes.len() == 1 && notes[0].contains("far") && notes[0].contains("nowhere"), "{notes:?}");
}

#[test]
fn a_mesh_that_was_changed_is_read_again() {
    let files = |wide: f32| {
        let point = |y: f32, z: f32| skybox::Point { at: [0.0, y, z], normal: [-1.0, 0.0, 0.0], uv: [0.0; 2] };
        let points = vec![point(-wide, 0.0), point(wide, 0.0), point(0.0, wide)];
        let shape = skybox::Shape { points, triangles: vec![[0, 1, 2]] };
        let mut out = Files::default();
        out.meshes.insert("spire".into(), skybox::Mesh { shape, picture: None });
        Arc::new(out)
    };
    let (skies, sky) = (empty(), sky_with(sky_edit::Cut::Own { mesh: "spire".into() }));
    let wide = |files: &Arc<Files>| {
        let shown = skies.shown(&sky, files, 12.0);
        assert_eq!((shown.scene.missing.len(), shown.paints.len()), (0, 1));
        let [lo, hi] = shown.scene.pieces[0].shape.bounds().unwrap();
        hi[1] - lo[1]
    };
    assert_eq!((wide(&files(10.0)), wide(&files(25.0))), (20.0, 50.0));
}

#[test]
fn a_piece_whose_level_is_still_read_is_not_left_out_of_the_sky() {
    let skies = Skies::new(Box::new(|_: &str| Err(super::super::art_reads::READING.to_owned())));
    let cut = GameCut { map: "yard".into(), model: "m".into(), section: 0, part: 0, bit: None, shader: "s".into() };
    let sky = sky_with(sky_edit::Cut::Game(cut.clone()));
    let paint = Picture { width: 8, height: 4, rgba: [1, 2, 3, 255].repeat(32) };
    let over = skies.over(&sky, &Arc::default(), 12.0, &paint);
    assert_eq!((over.reading, over.notes), (vec!["far".to_owned()], Vec::new()));
    let why = skies.at_home(&cut).unwrap_err();
    assert!(is_reading(&why), "what is done with it waits: {why}");
}

#[cfg(feature = "native")]
#[test]
fn a_piece_that_is_put_in_has_its_level_read_off_the_windows_thread() {
    use crate::perf::{reads_files, watched::watch};
    let mut app = App::new();
    app.loads.background = true;
    app.sky_scene.skies = Some(Arc::new(Skies::new(Box::new(|map: &str| {
        reads_files("a whole level");
        Err(format!("the disc has no {map}"))
    }))));
    let cut = GameCut { map: "yard".into(), model: "m".into(), section: 0, part: 0, bit: None, shader: "s".into() };
    let add = Deed::Add { new: New::Game(cut), goes: Goes::default() };
    let click = watch(|| app.sky_do(add).expect("it waits for its level"));
    assert_eq!(click.reads, [""; 0], "the click reads nothing itself");
    assert!(app.sky_waits());
    for _ in 0..5_000 {
        let tick = watch(|| app.sky_waits_tick());
        assert_eq!(tick.reads, [""; 0], "nor does a frame after it");
        if !app.sky_waits() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the level was never read");
}
