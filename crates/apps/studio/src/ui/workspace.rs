//! What the Devices and the Games pages keep from one visit to the next.
mod devices;

use dear_imgui_rs::{StyleVar, Ui};

use crate::app::{Action, App};
use crate::theme::{self, Fonts};

/// Their state.
#[derive(Default)]
pub struct WorkspaceUi {
    devices: devices::Panel,
    /// The Games page's own state (`ui::games_page`).
    pub(crate) games: super::games_page::GamesUi,
}

impl WorkspaceUi {
    /// The Devices page in front: a page of the strip, one of it, over
    /// whatever was in front, which stays as it was
    /// (docs/apps/studio/frame.md, "Pages and focus").
    pub(super) fn device_builds(&mut self, app: &mut App) {
        use crate::app::shell::{LinkPage, Page};
        if app.front_page() == Page::Link(LinkPage::Devices) {
            return;
        }
        if app.pairing.input.captured() && !app.game_window.popped() {
            app.pairing.input.request_release();
        }
        app.dispatch(Action::OpenPage(LinkPage::Devices.key().into()));
        self.devices.open();
    }

    pub(super) fn open_target(&mut self, app: &mut App, target: crate::device_build::Target) {
        self.device_builds(app);
        self.devices.select(target);
    }
}

/// The Devices page (`LinkPage::Devices`): the whole work area, the device
/// list at its left and the selected device's steps beside it, each pane
/// with a scroll of its own. It needs no document, level or device: the
/// page says what is missing.
pub(super) fn devices_page(ui: &Ui, app: &mut App, st: &mut WorkspaceUi, fonts: &Fonts, dialogs: bool) {
    st.devices.open_once();
    // The head across the page, as every page has it; the panes under it.
    let refresh = st.devices.head(ui, app);
    let _flush = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
    theme::fixed_pane(ui, "##devices-content", [0.0, 0.0], || {
        st.devices.draw(ui, app, fonts, dialogs, refresh);
    });
}

#[cfg(test)]
mod tests {
    use crate::app::Action;
    use crate::headless::Headless;
    use crate::script::{Button, Step};

    /// Devices is a page of the strip, one of it: the bar's Devices opens
    /// it over the dirty tag in front, which keeps its edits, and the tag's
    /// tab brings the tag back as it was (docs/apps/studio/frame.md,
    /// "Pages and focus").
    #[test]
    fn global_devices_preserves_the_unsaved_editor_and_the_active_document() {
        use crate::app::shell::{LinkPage, Page};
        use crate::app::{Doc, shell_tests};

        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1440.0, 960.0], 1.0) else {
            return;
        };
        let t = shell_tests::Temp::new("devices-dirty");
        let mut app = shell_tests::app(&t.0);
        let kit = Doc::Tag(shell_tests::kit_id());
        app.dispatch(Action::OpenDoc(kit));
        shell_tests::set(&mut app, shell_tests::kit_id(), "count", serde_json::json!(9));
        h.capture(&mut app, 3).unwrap();
        assert!(app.doc_dirty(kit));
        let before = (app.scope(), app.front_doc());
        let click = |label: &str| Step::Click(label.into(), Button::Left);
        let tools = "##menu-row>###menus-head-7";
        let devices = "###menu-device-builds";
        assert!(h.scene.find("##document-tabs>###page-devices").is_err());
        h.step(&mut app, &click(tools)).unwrap();
        h.step(&mut app, &click(devices)).unwrap();
        h.capture(&mut app, 2).unwrap();
        assert_eq!(app.front_page(), Page::Link(LinkPage::Devices));
        assert!(h.scene.find("##document-tabs>###page-devices").is_ok());
        assert_eq!(app.frame_view()["body"], "page:devices");
        assert_eq!(app.front_doc(), Some(kit));
        assert!(app.doc_dirty(kit));

        // Twice is still one page.
        h.step(&mut app, &click(tools)).unwrap();
        h.step(&mut app, &click(devices)).unwrap();
        let pages = app.strip_pages();
        assert_eq!(pages.iter().filter(|p| **p == Page::Link(LinkPage::Devices)).count(), 1);

        // The tag's tab brings it back; Devices stays in the strip.
        app.dispatch(Action::FocusDoc(kit));
        h.capture(&mut app, 2).unwrap();
        assert_eq!(app.front_page(), Page::Doc(kit));
        assert_eq!((app.scope(), app.front_doc()), before);
        assert!(app.doc_dirty(kit));
        assert!(h.scene.find("##document-tabs>###page-devices").is_ok());

        // Closed, the page under it shows again.
        app.open_page("devices").unwrap();
        app.close_link_page(LinkPage::Devices);
        assert_eq!(app.front_page(), Page::Doc(kit));
        app.dispatch(Action::ShowHome);
        h.capture(&mut app, 2).unwrap();
        assert!(h.scene.find("###start-devices").is_ok());
    }

    /// Devices opens with nothing open at all, and a target request opens
    /// it once.
    #[test]
    fn global_devices_opens_without_a_document_and_consumes_target_requests_once() {
        use crate::app::shell::{LinkPage, Page};
        use crate::device_build::{State, Target};

        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1100.0, 920.0], 1.0) else {
            return;
        };
        let t = crate::app::map_cards_tests::Temp::new("devices-home");
        let mut app = crate::App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::ShowHome);
        h.capture(&mut app, 3).unwrap();
        assert!(app.tabs().is_empty());
        assert_eq!(app.strip_pages(), [Page::Link(LinkPage::Home)]);
        h.scene.find("##document-tabs>###page-home").expect("Home stays in the empty workspace");
        let click = |label: &str| Step::Click(label.into(), Button::Left);
        h.step(&mut app, &click("##menu-row>###menus-head-7")).unwrap();
        h.step(&mut app, &click("###menu-device-builds")).unwrap();
        h.capture(&mut app, 2).unwrap();
        assert_eq!(app.front_page(), Page::Link(LinkPage::Devices));
        assert!(app.tabs().is_empty());
        assert_eq!(app.strip_pages(), [Page::Link(LinkPage::Home), Page::Link(LinkPage::Devices)]);
        h.scene.find("##document-tabs>###page-devices").expect("Devices has its own tab");
        assert!(h.scene.find("##devices-content").is_ok() || h.scene.find("win:##devices-content").is_ok());
        app.close_link_page(LinkPage::Devices);
        assert!(app.home_front());
        app.device_build.open_target = Some(Target::Quest);
        h.capture(&mut app, 3).unwrap();
        assert_eq!(app.front_page(), Page::Link(LinkPage::Devices));
        assert!(app.device_build.open_target.is_none());
        assert_eq!(app.device_build.state, State::Idle);
        app.dispatch(Action::ShowHome);
        h.capture(&mut app, 2).unwrap();
        assert_eq!(app.front_page(), Page::Link(LinkPage::Home));
        assert!(h.scene.find("###start-devices").is_ok());
    }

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
