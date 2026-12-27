use super::*;

fn cut(shader: &str) -> GameCut {
    GameCut { map: "yard".into(), model: "sky".into(), section: 0, part: 0, bit: None, shader: shader.into() }
}

fn piece(id: &str, at: [f32; 3]) -> Layer {
    Layer::new(id, Kind::Piece(Piece::new(Cut::Game(cut(id)), at)))
}

fn theirs() -> Sky {
    let mut sky = Sky { layers: vec![piece("hills", [1_000.0, 0.0, 0.0]), piece("tower", [0.0, 500.0, 100.0])], turn: 0.0, ..Sky::default() };
    sky.day.clock = sky_edit::Clock::Still { hour: 3.0 };
    sky
}

#[test]
fn only_what_is_ticked_comes_and_its_light_when_it_is_asked_for() {
    let (theirs, mine) = (theirs(), Sky::default());
    let keep = vec!["tower".to_owned()];
    let dark = brought(&theirs, Some(&mine), &Bring { keep: keep.clone(), light: false });
    assert_eq!(dark.layers.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["tower"]);
    assert_eq!((&dark.day, &dark.sun, &dark.light), (&mine.day, &mine.sun, &mine.light));
    let lit = brought(&theirs, Some(&mine), &Bring { keep, light: true });
    assert_eq!(lit.day, theirs.day);
}

#[test]
fn pieces_put_over_a_turned_sky_are_seen_where_their_own_sky_has_them() {
    let theirs = theirs();
    let mut mine = Sky { turn: 40.0, layers: vec![piece("tower", [100.0, 0.0, 0.0])], ..Sky::default() };
    let was = theirs.way_to("tower", 0.0).unwrap();
    let (ops, made) = over(&mine, &theirs).unwrap();
    ops.iter().for_each(|op| mine.apply(op).unwrap());
    assert_eq!(made.len(), 2);
    assert_ne!(made[1], "tower", "the name is taken");
    let is = mine.way_to(&made[1], 0.0).unwrap();
    assert!(sky_edit::apart(was, is) < 0.1, "{was:?} {is:?}");
}

#[test]
fn what_was_read_is_on_the_shelf_and_what_was_not_is_said() {
    let (tell, told) = channel();
    let mut app = App::new();
    app.sky_shelf.told = Some(told);
    (app.sky_shelf.shelving, app.sky_shelf.read) = (true, [0, 2]);
    let entry = Entry {
        cut: cut("far_hills"),
        name: "far_hills".into(),
        sort: Sort::Hills,
        triangles: 2,
        bits: 1,
        size: [1.0; 3],
        at: [0.0; 3],
        adds: false,
        moves: false,
        picture: None,
    };
    tell.send(Told::Pieces(vec![entry.clone()])).unwrap();
    tell.send(Told::Tile(entry.cut.clone(), Picture { width: 1, height: 1, rgba: vec![0; 4] })).unwrap();
    tell.send(Told::Read("yard".into(), Ok(()))).unwrap();
    assert!(app.sky_shelf_tick() && app.sky_shelf.is_reading());
    assert!(app.sky_shelf.piece(&entry.cut).unwrap().tile.is_some());
    assert_eq!(piece_name(&entry), "Far hills");
    tell.send(Told::Read("pier".into(), Err("it is cut short".into()))).unwrap();
    assert!(app.sky_shelf_tick() && !app.sky_shelf.is_reading());
    assert_eq!(app.sky_shelf.trouble, ["pier: it is cut short"]);
    assert!(!app.sky_shelf_tick(), "nothing more came");
}

#[test]
fn the_thread_reads_what_somebody_waits_for_first_and_ends_with_the_window() {
    let skies = Skies::new(Box::new(|map: &str| Err(format!("the disc has no {map}"))));
    let ((ask, asked), (tell, told)) = (channel(), channel());
    ask.send(Ask::Shelve(vec!["yard".into(), "pier".into()])).unwrap();
    ask.send(Ask::Look { map: "tower".into(), path: None }).unwrap();
    let thread = std::thread::spawn(move || work(&skies, &asked, &tell));
    let first = told.recv().unwrap();
    assert!(matches!(first, Told::Looked(map, Err(_)) if map == "tower"));
    let rest: Vec<String> = (0..2).map(|_| if let Told::Read(map, Err(_)) = told.recv().unwrap() { map } else { panic!() }).collect();
    assert_eq!(rest, ["yard", "pier"]);
    drop(ask);
    thread.join().unwrap();
}
