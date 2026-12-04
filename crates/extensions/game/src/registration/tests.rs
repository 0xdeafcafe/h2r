//! Plans that name more than one leaf: the façade builds them, because core
//! names no leaf (docs/dev/crate-structure.md, "The `game` split").

use crate::pause_menu::{Mode, Settings};

#[test]
fn the_forge_driver_leaves_the_multiplayer_row_text_to_player_settings() {
    // GAME MENU keeps the retail rows in a Forge game: the Forge driver
    // names none of them (forge_screens' game_menu_has_the_retail_rows),
    // so Player Settings is the only plan entry at MP_MENU_ROW_TEXT and
    // the plan needs no order between the two.
    let mut registry = hooks::Registry::new(hooks::Switches::defaults());
    assert!(registry.add(&Settings(Mode::Multiplayer)).unwrap());
    crate::forge_screens::install(&mut registry).unwrap();
    let plan = registry.build(&hooks::Base).unwrap().text();
    let line = plan
        .lines()
        .find(|l| l.contains(" MP_MENU_ROW_TEXT: "))
        .unwrap_or_else(|| panic!("no MP_MENU_ROW_TEXT line\n{plan}"));
    assert!(line.contains("pause-mp-rows:"), "{line}");
    assert!(!line.contains("forge-screens:"), "{line}");
}

#[test]
fn the_row_and_its_screens_plan_with_the_other_game_menu_rows() {
    let mut registry = hooks::Registry::new(hooks::Switches::defaults());
    assert!(registry.add(&Settings(Mode::Multiplayer)).unwrap());
    crate::forge_screens::install(&mut registry).unwrap();
    assert!(crate::pause_change_map::install(&mut registry, None).unwrap());
    let plan = registry.build(&hooks::Base).unwrap().text();
    for (point, label) in [
        ("MP_MENU_LIST_CTOR", "pause-change-map:add the Game Setup row"),
        ("MP_MENU_ROW_TEXT", "pause-change-map:name the Game Setup row"),
        ("MP_MENU_ROW_CHOSEN", "pause-change-map:open Game Setup"),
        ("UI_UPDATE", "pause-change-map:pause change map: start the next game"),
    ] {
        let line = plan
            .lines()
            .find(|l| l.contains(&format!(" {point}: ")) && l.contains(label))
            .unwrap_or_else(|| panic!("no {point} line with {label}\n{plan}"));
        if let Some(forge) = line.find("forge-screens:") {
            assert!(forge < line.find(label).unwrap(), "inside Forge's Leave Game hook: {line}");
        }
    }
}
