//! A folder looked in, over invented heads of maps.

use std::time::Duration;

use super::*;
use crate::app::games::tests::custom_edition;
use crate::app::map_cards_tests::Temp;

fn app(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.set_content_folder(t.0.join("disc"));
    app
}

#[test]
fn only_what_is_ticked_goes_on_the_list_and_what_is_there_says_so() {
    let t = Temp::new("games-look");
    let mut app = app(&t);
    let folder = t.0.join("shelf");
    let [one, two] = [("one", "timberland"), ("two", "gephyrophobia")].map(|(dir, map)| custom_edition(&folder.join(dir), &[map]));
    app.games_look_in(&folder);
    assert_eq!(app.games_looking(), Some(folder.as_path()));
    app.wait_games_look();
    assert!(app.games_looking().is_none());
    let found = app.games_found().unwrap();
    let words: Vec<_> = found.held.iter().map(|h| (h.name.as_str(), h.says(), h.on)).collect();
    assert_eq!(words, [("one", "Halo Custom Edition, 1 level", true), ("two", "Halo Custom Edition, 1 level", true)]);
    found.flip(1);
    assert_eq!((found.count(), found.add_off()), (1, None));
    app.games_add_found().unwrap();
    assert!(app.games_found().is_none());
    assert!(app.content_wait(Duration::from_secs(10)));
    let paths = |app: &mut App| app.games_rows().iter().map(|r| r.path.clone()).collect::<Vec<_>>();
    assert!(paths(&mut app).contains(&one) && !paths(&mut app).contains(&two));

    app.games_look_in(&folder);
    app.wait_games_look();
    let found = app.games_found().unwrap();
    assert_eq!((found.held[0].says(), found.held[0].on, found.held[1].on), ("Added already", false, true));
    found.flip(0);
    assert!(!found.held[0].on, "it can't be added twice");
    found.flip(1);
    assert_eq!(found.add_off(), Some("Tick one first"));
    assert!(app.games_add_found().is_err());
    app.games_look_stop();
    assert!(app.games_found().is_none());
}

#[test]
fn a_folder_with_no_game_says_so_and_nothing_is_listed() {
    let t = Temp::new("games-look-none");
    let mut app = app(&t);
    let empty = t.0.join("holiday");
    std::fs::create_dir_all(&empty).unwrap();
    app.games_look_in(&empty);
    app.wait_games_look();
    assert!(app.games_found().is_none());
    assert!(matches!(&app.games.said, Some(Said::NoGame(path, why)) if *path == empty && why == NOTHING), "{:?}", app.games.said);
    app.games_look_in(&t.0.join("nowhere"));
    assert!(app.games_looking().is_none() && matches!(&app.games.said, Some(Said::NoGame(..))));
}
