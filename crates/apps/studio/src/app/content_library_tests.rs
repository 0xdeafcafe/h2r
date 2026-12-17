//! The Games page's content library (`app::content_library`): which section a
//! package or a script lands in, and the search over all three.
use std::path::Path;

use super::App;
use super::content_library::{Go, Section, items, list_json};
use super::map_cards_tests::Temp;
use cmd_import::Game;

/// Three map packages under `data`: one ick made, one that came from
/// elsewhere, one converted from a Halo 1 disc.
pub(crate) fn write_packages(data: &Path) {
    let maps = content::store::maps_dir(data);
    let write = |dir: &str, text: &str| {
        std::fs::create_dir_all(maps.join(dir)).unwrap();
        std::fs::write(maps.join(dir).join("manifest.toml"), text).unwrap();
    };
    write(
        "my-yard",
        "[package]\nformat = 1\nname = \"My Yard\"\ntool = \"studio\"\n\n[base]\nmap = \"lockout\"\n",
    );
    write(
        "their-pack",
        "[package]\nformat = 1\nname = \"Their Pack\"\nauthor = \"Them\"\n\n[base]\nmap = \"lockout\"\n",
    );
    write(
        "h1_bloodgulch",
        "[package]\nformat = 1\nname = \"Blood Gulch\"\n\n[base]\nmap = \"h1_bloodgulch\"\nderived = true\n\n\
         [origin]\ngame = \"halo1\"\nmap = \"bloodgulch\"\nsandbox = \"h2\"\n",
    );
}

/// The titles of a section's cards, without the content packages (whatever
/// the data root's package set lists).
fn titles(app: &App, section: Section) -> Vec<String> {
    items(app, section)
        .into_iter()
        .filter(|i| i.kind != "Content package")
        .map(|i| i.title)
        .collect()
}

/// Who made a package decides its section: `[package] tool`, else a Halo 1
/// `[origin]`.
#[test]
fn a_package_lands_in_the_section_its_maker_decides() {
    let t = Temp::new("library-sections");
    let data = t.0.join("data");
    write_packages(&data);
    let mut app = App::new();
    app.set_data_root(data);
    assert_eq!(titles(&app, Section::Mine), ["My Yard"]);
    assert_eq!(titles(&app, Section::Downloaded), ["Their Pack"]);
    let official = items(&app, Section::Official);
    assert_eq!(official.len(), 1);
    assert_eq!(official[0].title, "Blood Gulch (H2 sandbox)");
    assert_eq!(official[0].source, "Converted");
    assert_eq!(official[0].game, Some(Game::Halo1));
    let mine = items(&app, Section::Mine);
    let card = mine.iter().find(|i| i.title == "My Yard").unwrap();
    assert_eq!(card.widget, "home-level:package:my-yard");
    assert_eq!((card.source.as_str(), card.go), ("ick", Go::Editor));
    assert!(card.modified.is_some(), "recent first needs a time");
}

/// One search filters every section: each word must be in the card's title,
/// kind, game, mode, source or small line.
#[test]
fn one_search_filters_every_section() {
    let t = Temp::new("library-search");
    let data = t.0.join("data");
    write_packages(&data);
    let mut app = App::new();
    app.set_data_root(data);
    let all = list_json(&app, None, "");
    assert!(all["items"].as_array().unwrap().len() >= 3, "{all}");
    let counts: Vec<u64> = all["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["count"].as_u64().unwrap())
        .collect();
    assert!(counts.iter().all(|n| *n >= 1), "{all}");
    // The author is in the small line.
    let by = list_json(&app, None, "them");
    let rows = by["items"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{by}");
    assert_eq!(rows[0]["title"], "Their Pack");
    assert_eq!(rows[0]["section"], "downloaded");
    // `section` names whose cards come back; the counts stay whole.
    let one = list_json(&app, Some(Section::Official), "");
    assert_eq!(one["items"].as_array().unwrap().len(), 1);
    assert_eq!(one["sections"].as_array().unwrap().len(), 3);
    assert_eq!(Section::parse("DOWNLOADED"), Some(Section::Downloaded));
    assert_eq!(Section::parse("mine"), None);
}

/// The open game type script's file is mine, and opens in Game Types.
#[test]
fn the_open_script_is_mine() {
    let t = Temp::new("library-script");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    assert!(titles(&app, Section::Mine).is_empty());
    let file = t.0.join("slayer-plus.rules");
    std::fs::write(&file, super::rules_edit::BLANK).unwrap();
    app.rules.open_path(&file).unwrap();
    let mine: Vec<_> = items(&app, Section::Mine).into_iter().filter(|i| i.kind != "Content package").collect();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].title, "slayer-plus.rules");
    assert_eq!((mine[0].kind, mine[0].go), ("Game type script", Go::GameTypes));
}
