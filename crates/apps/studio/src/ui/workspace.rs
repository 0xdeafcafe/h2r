//! What the Games page keeps from one visit to the next.

/// Its state.
#[derive(Default)]
pub struct WorkspaceUi {
    /// The Games page's own state (`ui::games_page`).
    pub(crate) games: super::games_page::GamesUi,
}

#[cfg(test)]
mod tests {
    use crate::headless::Headless;
    use crate::script::{Button, Step};

    /// The Games page shows the disc folder by game: a source's header
    /// row with Install, and its maps as cards; a kind Studio does not open
    /// keeps its cards, dimmed, with the reason.
    #[test]
    fn home_shows_the_disc_folder_by_game() {
        let _turn = crate::headless::ONE_CONTEXT
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 1400.0], 2.0) else {
            return;
        };
        let t = crate::app::map_cards_tests::Temp::new("ws-content");
        let disc = t.0.join("disc");
        let head = |version: u32, build: &str| {
            let mut b = vec![0u8; 0x800];
            b[0..4].copy_from_slice(b"daeh");
            b[4..8].copy_from_slice(&version.to_le_bytes());
            b[0x120..0x120 + build.len()].copy_from_slice(build.as_bytes());
            b
        };
        std::fs::create_dir_all(disc.join("ce")).unwrap();
        std::fs::create_dir_all(disc.join("vista")).unwrap();
        std::fs::write(disc.join("ce/alpha.map"), head(h1_map::CE_VERSION, "")).unwrap();
        std::fs::write(disc.join("vista/lockout.map"), head(8, "11081.07.04.30.0934.main")).unwrap();
        let mut app = crate::App::new();
        app.set_data_root(t.0.join("data"));
        app.set_content_folder(disc.clone());
        assert!(app.content_wait(std::time::Duration::from_secs(10)));
        h.capture(&mut app, 2).unwrap();
        app.open_page("games").unwrap();
        h.capture(&mut app, 2).unwrap();
        assert_eq!(app.front_page(), crate::app::shell::Page::Link(crate::app::shell::LinkPage::Games));
        // The first source that needs something is picked: the Custom Edition.
        assert!(h.scene.find("###content-0-alpha").is_ok(), "the Custom Edition map's card");
        assert!(h.scene.find("###content-install-ce:").is_ok(), "Install on a new source");
        assert!(
            h.scene.items.iter().any(|i| i.label.contains("###games-row-source-") && i.label.contains("vista")),
            "the Vista source is a row of the list"
        );
    }

    /// The Games page's package rows split the content by who made it: a
    /// package ick made is My content, one that came from elsewhere is
    /// Downloaded, and a Halo 1 map converted from a disc has a row of its
    /// own.
    #[test]
    fn the_games_page_rows_show_each_package_list() {
        let _turn = crate::headless::ONE_CONTEXT
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 1400.0], 2.0) else {
            return;
        };
        let t = crate::app::map_cards_tests::Temp::new("ws-tabs");
        let data = t.0.join("data");
        crate::app::content_library_tests::write_packages(&data);
        let mut app = crate::App::new();
        app.set_data_root(data);
        app.load_session_snapshot();
        h.capture(&mut app, 6).unwrap();
        let click = |label: &str| Step::Click(label.into(), Button::Left);
        app.open_page("games").unwrap();
        h.capture(&mut app, 2).unwrap();
        assert!(h.scene.find("###games-row-mine").is_ok(), "the package rows");
        h.step(&mut app, &click("###games-row-converted")).unwrap();
        h.capture(&mut app, 2).unwrap();
        assert!(h.scene.find("###home-level:package:h1_bloodgulch").is_ok(), "the converted map");
        assert!(h.scene.find("###home-level:package:my-yard").is_err());
        h.step(&mut app, &click("###games-row-downloaded")).unwrap();
        h.capture(&mut app, 2).unwrap();
        assert!(h.scene.find("###home-level:package:their-pack").is_ok());
        assert!(h.scene.find("###home-level:package:my-yard").is_err());
        h.step(&mut app, &click("###games-row-mine")).unwrap();
        h.capture(&mut app, 2).unwrap();
        h.step(&mut app, &click("###home-level:package:my-yard")).unwrap();
        assert!(!app.home_front(), "a card leaves Home for the editor");
        assert!(app.strip_pages().contains(&crate::app::shell::Page::Link(crate::app::shell::LinkPage::Games)), "Games stays in the strip");
    }
}
