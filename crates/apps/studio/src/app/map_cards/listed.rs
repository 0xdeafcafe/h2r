//! How a list of levels has them, on the computer and in the browser: the
//! names of the files that are no level, and the order.

/// The name of a map that is not a level (the menus, the shared maps), by
/// its file stem: none of the game's level lists name it, so this does.
pub fn shared_map_name(stem: &str) -> Option<&'static str> {
    Some(match stem.to_ascii_lowercase().as_str() {
        "mainmenu" => "Main menu",
        "shared" => "Shared",
        "single_player_shared" => "Single-player shared",
        "ui" => "Menus",
        _ => return None,
    })
}

/// Where a level stands among those of its kind: a campaign's in play order,
/// which its files' names sort in, and the others by title.
pub fn place(campaign: bool, title: &str, file: &str) -> (String, String) {
    if campaign {
        return (file.to_owned(), String::new());
    }
    (title.to_lowercase(), file.to_owned())
}
