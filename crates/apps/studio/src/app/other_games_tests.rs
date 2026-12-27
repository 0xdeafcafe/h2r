//! A Halo 1 shelf over a store that holds `bloodgulch` and part of `beaver`,
//! and an invented disc that also has `a30`.

use h1_map::testing::{Opts, Spec, build_with_extra_tags, compress, disc_image};
use level_sources::{Found as Listing, Level, Mode};

use super::*;
use crate::app::content_sources::Found;
use crate::app::graph::tests::Temp;

const DISC: &str = "halo1-xbox";

fn line(group: &str, path: &str, level: &str) -> String {
    format!("{group}\thalo1\\{path}\t00\tdisc\t{level}\t61\t-\n")
}

/// The store's files: two levels, and a gun that did not convert.
fn store(root: &std::path::Path) {
    let dir = root.join("halo1");
    std::fs::create_dir_all(dir.join("levels")).unwrap();
    for stem in ["beaver", "bloodgulch"] {
        let entry = format!(
            "stem = \"{stem}\"\nkind = \"multiplayer\"\nsource = \"disc\"\nsandbox = \"halo1\"\nscenario = 'scnr:halo1\\levels\\test\\{stem}\\{stem}'\n"
        );
        std::fs::write(dir.join(format!("levels/{stem}.toml")), entry).unwrap();
    }
    let index = [
        line("weap", "weapons\\pistol\\pistol", "beaver"),
        line("weap", "weapons\\pistol\\pistol", "bloodgulch"),
        line("vehi", "vehicles\\warthog\\warthog", "bloodgulch"),
        line("bipd", "characters\\cyborg\\cyborg", "bloodgulch"),
        line("bitm", "bitmaps\\floor", "bloodgulch"),
    ];
    std::fs::write(dir.join("index"), index.concat()).unwrap();
    std::fs::write(dir.join("errors.txt"), "error\tbloodgulch\tweap\thalo1\\weapons\\needler\\needler\tno Halo 2 form\t61\n").unwrap();
}

/// A disc whose `a30` has a Warthog the store holds and a grunt it does not.
/// Its `bloodgulch` has a tank the import left out.
fn disc(path: PathBuf) -> Listing {
    let spec = |group, name| Spec { group, parent: None, name, data: Some(vec![0; 0x10]) };
    let map = |extra| compress(&build_with_extra_tags(&Opts::default(), extra).file);
    let a30 = map(vec![spec(b"vehi", "vehicles\\warthog\\warthog"), spec(b"actv", "characters\\grunt\\grunt minor")]);
    let gulch = map(vec![spec(b"vehi", "vehicles\\scorpion\\scorpion")]);
    std::fs::write(&path, disc_image(h1_map::disc::HALO1_TITLE_ID, &[("a30.map", a30), ("bloodgulch.map", gulch)])).unwrap();
    let level = |stem: &str, mode| Level { stem: stem.to_owned(), mode };
    let levels = vec![level("a30", Mode::Campaign), level("bloodgulch", Mode::Multiplayer)];
    Listing { game: "halo1", slug: DISC, edition: "Xbox", path, levels }
}

fn app(t: &Temp, levels: Vec<Listing>) -> App {
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    store(&app.tags_root());
    let folder = t.path("discs");
    std::fs::create_dir_all(&folder).unwrap();
    app.set_content_for_shot(Found::for_test(folder, cmd_import::Scan::default(), levels));
    app
}

fn shelf(app: &mut App, game: Game) -> Arc<Shelf> {
    assert!(matches!(app.other_game(game), Stand::Reading));
    app.other_games_wait_for_test();
    match app.other_game(game) {
        Stand::Here(shelf) => shelf,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_shelf_has_what_is_converted_and_what_is_still_on_the_disc() {
    let t = Temp::new("other-games-shelf");
    let listing = disc(t.path("halo1.iso"));
    let source = SourceKind::from_slug(DISC).unwrap().source_id(&listing.path);
    let mut app = app(&t, vec![listing]);
    let shelf = shelf(&mut app, Game::Halo1);
    assert!(shelf.problems.is_empty(), "{:?}", shelf.problems);
    let row = |path: &str| shelf.things.iter().find(|t| t.key.path == format!("halo1\\{path}"));
    let (hog, pistol) = (row("vehicles\\warthog\\warthog").unwrap(), row("weapons\\pistol\\pistol").unwrap());
    assert_eq!((&hog.state, hog.kind), (&State::Ready, Kind::Vehicles));
    assert_eq!(hog.levels, ["bloodgulch"], "a converted thing is told by the levels it converted in");
    assert_eq!(pistol.levels, ["bloodgulch", "beaver"], "the level with the most of them is read first");
    let grunt = row("characters\\grunt\\grunt minor").unwrap();
    assert_eq!((&grunt.state, grunt.kind), (&State::OnDisc(source), Kind::Characters));
    assert_eq!(grunt.levels, ["a30"]);
    assert!(matches!(&row("weapons\\needler\\needler").unwrap().state, State::Broken(why) if why.contains("no Halo 2 form")));
    assert!(row("vehicles\\scorpion\\scorpion").is_none(), "a level that is converted is told by the store");
    assert!(row("characters\\cyborg\\cyborg").is_none(), "a body on its own is not placed");
    let kinds: Vec<Kind> = shelf.things.iter().map(|t| t.kind).collect();
    assert!(kinds.is_sorted(), "{kinds:?}");
    assert!(hog.fits("wart VEHICLES") && !hog.fits("wart weapon"));
}

#[test]
fn a_disc_that_does_not_read_is_named_and_the_rest_is_there() {
    let t = Temp::new("other-games-broken");
    let mut listing = disc(t.path("halo1.iso"));
    listing.path = t.path("gone.iso");
    let mut app = app(&t, vec![listing]);
    let shelf = shelf(&mut app, Game::Halo1);
    assert_eq!(shelf.problems.len(), 1, "only the level that is not converted is read");
    assert!(shelf.problems[0].contains("a30"), "{:?}", shelf.problems);
    assert!(!shelf.things.is_empty());
}

#[test]
fn with_no_disc_and_nothing_converted_the_reason_says_what_to_do() {
    let t = Temp::new("other-games-none");
    let mut app = app(&t, Vec::new());
    assert!(matches!(app.other_game(Game::Halo3), Stand::Reading));
    app.other_games_wait_for_test();
    let Stand::Missing(why) = app.other_game(Game::Halo3) else { panic!("there is no Halo 3") };
    assert!(why.contains("Halo 3 disc") && why.contains("discs"), "{why}");
}

#[test]
fn a_shelf_is_read_again_when_the_folder_changes_and_stands_meanwhile() {
    let t = Temp::new("other-games-again");
    let mut app = app(&t, Vec::new());
    let first = shelf(&mut app, Game::Halo1);
    assert_eq!(first.things.iter().filter(|t| matches!(t.state, State::OnDisc(_))).count(), 0);
    let listing = disc(t.path("halo1.iso"));
    app.set_content_for_shot(Found::for_test(t.path("discs"), cmd_import::Scan::default(), vec![listing]));
    app.other_games.changed();
    assert!(matches!(app.other_game(Game::Halo1), Stand::Here(s) if s == first), "the old one is there while it reads");
    app.other_games_wait_for_test();
    let Stand::Here(again) = app.other_game(Game::Halo1) else { panic!("it reads") };
    assert!(again.things.iter().any(|t| matches!(t.state, State::OnDisc(_))));
}

#[test]
fn the_level_a_model_is_read_from_is_the_one_with_the_most() {
    let t = Temp::new("other-games-home");
    let mut app = app(&t, Vec::new());
    let pistol = TagKey::new(FourCC(*b"weap"), "halo1\\weapons\\pistol\\pistol");
    assert_eq!(app.converted_home(&pistol).unwrap().1, "beaver", "with no shelf, the first that has it");
    shelf(&mut app, Game::Halo1);
    assert_eq!(app.converted_home(&pistol).unwrap(), (Game::Halo1, "bloodgulch".to_owned()));
    let needler = TagKey::new(FourCC(*b"weap"), "halo1\\weapons\\needler\\needler");
    assert!(app.converted_home(&needler).unwrap_err().contains("no Halo 2 form"));
}
