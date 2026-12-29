//! Imported levels in an invented store. No disc and no game.

use super::*;

fn import(data: &Path, game: StoreGame, stem: &str, kind: &str) {
    let at = entry(data, game, stem);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, format!("stem = \"{stem}\"\nkind = \"{kind}\"\n\n[variants]\n")).unwrap();
}

struct Shut;

impl StoreLevels for Shut {
    fn holds(&self, _: &Path, _: StoreGame, _: &str) -> bool {
        true
    }

    fn store_file(&self, _: &Path, _: StoreGame, stem: &str) -> Result<tags::repo::StoreFile, String> {
        Err(format!("{stem} was opened"))
    }
}

fn app(data: &Path) -> App {
    let mut app = App::new();
    app.set_data_root(data.to_owned());
    app
}

#[test]
fn the_levels_of_each_game_are_there_by_the_name_a_recipe_has_them_by() {
    let t = tempfile::tempdir().unwrap();
    import(t.path(), StoreGame::Halo3, "guardian", "multiplayer");
    import(t.path(), StoreGame::Halo1, "bloodgulch", "multiplayer");
    let brought = app(t.path()).brought_levels();
    let names: Vec<&str> = brought.iter().map(|(_, row)| row.name.as_str()).collect();
    assert!(names.contains(&"halo3_guardian") && names.contains(&"halo1_bloodgulch"), "{names:?}");
}

#[test]
fn only_a_level_of_several_parts_is_opened_to_be_listed() {
    let t = tempfile::tempdir().unwrap();
    import(t.path(), StoreGame::Halo3, "guardian", "multiplayer");
    import(t.path(), StoreGame::Halo3, "005_intro", "campaign");
    let own = Imported {
        data: t.path().to_owned(),
        levels: Arc::new(Shut),
        rows: app(t.path()).brought_levels(),
        shared: Some((t.path().join("shared.map"), None)),
    };
    assert_eq!(own.parts("halo3_guardian").unwrap(), ["guardian"]);
    let why = own.parts("halo3_005_intro").unwrap_err().to_string();
    assert_eq!(why, "005_intro was opened");
    assert!(own.open("halo3_nowhere").is_err());
}

#[test]
fn with_no_disc_the_list_ends_and_says_why() {
    let t = tempfile::tempdir().unwrap();
    let mut app = app(t.path());
    assert_eq!(app.whole_level("tower", true), Ok(None), "a structure is none");
    let why = app.whole_level("whole-lockout-0", true).unwrap_err();
    assert!(why.contains("no whole level whole-lockout-0") && why.contains(NO_DISC), "{why}");
    assert!(app.whole_levels().rows.is_empty() && !app.whole_levels().is_reading());
}
