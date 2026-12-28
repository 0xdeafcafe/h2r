use std::sync::mpsc::channel;

use super::read::{Ask, Told, work};
use super::*;
use crate::app::sky_scene::Skies;

fn cut(shader: &str) -> GameCut {
    GameCut { map: "yard".into(), model: "sky".into(), section: 0, part: 0, bit: None, shader: shader.into() }
}

#[test]
fn what_was_read_is_on_the_shelf_and_what_was_not_is_said() {
    let (tell, told) = channel();
    let mut app = App::new();
    app.sky_shelf.reader.told = Some(told);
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
    tell.send(Told::Tile(entry.cut.clone(), Picture { width: 1, height: 1, rgba: vec![0; 4] }, vec![[512, 256]])).unwrap();
    tell.send(Told::Read("yard".into(), Ok(()))).unwrap();
    assert!(app.sky_shelf_tick() && app.sky_shelf.is_reading());
    assert!(app.sky_shelf.piece(&entry.cut).unwrap().tile.is_some());
    assert_eq!(picture_sizes(&app.sky_shelf.piece(&entry.cut).unwrap().pictures), "512 by 256");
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
    ask.send(Ask::Look { map: "tower".into(), path: None, hour: Some(18) }).unwrap();
    let thread = std::thread::spawn(move || work(skies, &asked, &tell));
    let first = told.recv().unwrap();
    assert!(matches!(first, Told::Looked(map, Some(18), Err(_)) if map == "tower"));
    let rest: Vec<String> = (0..2).map(|_| if let Told::Read(map, Err(_)) = told.recv().unwrap() { map } else { panic!() }).collect();
    assert_eq!(rest, ["yard", "pier"]);
    drop(ask);
    thread.join().unwrap();
}
