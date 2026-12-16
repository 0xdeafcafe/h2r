//! Get Started (Home) and the tag repository's first-run setup
//! (docs/apps/studio/home.md, "Get Started";
//! docs/tools/workspace/tag-workspace.md, "First start").
mod devices;
mod get_started;

use std::path::PathBuf;

use dear_imgui_rs::{StyleVar, Ui, WindowFlags};

use super::controls;
use crate::app::{Action, App};
use crate::theme::{self, Fonts};

/// The view in Get Started, until the user enters an editor.
#[derive(Clone, Copy, Default)]
enum Page {
    #[default]
    Home,
    Extract,
    Maps,
}

/// A destination for the shell to open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HomeExit {
    Repository,
    Packages,
    /// The game type workspace: variants, rules scripts and playlists,
    /// which work on any map.
    GameTypes,
    Editor,
    NewScenario,
}

/// Input kept across frames and visits to Home.
#[derive(Default)]
pub struct WorkspaceUi {
    page: Page,
    devices: devices::Panel,
    /// The disc path typed or picked.
    disc: String,
    /// The disc's maps and bytes, as last read for the path shown.
    summary: Option<(String, Result<(Vec<String>, u64), String>)>,
    /// Why the last Extract would not start, if it would not.
    note: Option<String>,
    map_filter: String,
    /// The Maps page's library tab (`app::content_library`); Official, the
    /// disc folder, until the user picks another.
    library: crate::app::content_library::Section,
    source_path: String,
    /// Why the last Continue was refused, until the next one.
    continue_note: Option<String>,
    /// A loose map opens as part of opening its source.
    opening_map: Option<PathBuf>,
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

    pub(super) fn home(&mut self) {
        self.page = Page::Home;
        self.opening_map = None;
    }

    /// Home opens on Set up tag library: the empty bench's action with no tags
    /// tree to list.
    pub(super) fn set_up_tags(&mut self) {
        self.page = Page::Extract;
    }
}

/// A Map Pack image beside the disc, if one is there.
fn map_pack_beside(disc: &std::path::Path) -> Option<PathBuf> {
    let dir = disc.parent()?;
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p != disc
                && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    n.to_lowercase().contains("mappack") && n.to_lowercase().ends_with(".iso")
                })
        })
}

/// Home fills the work area and leaves the existing editor state to the shell.
pub(super) fn first_start(
    ui: &Ui,
    app: &mut App,
    st: &mut WorkspaceUi,
    fonts: &Fonts,
    dialogs: bool,
    actions: &mut Vec<Action>,
    can_resume: bool,
    pictures: &mut super::map_list::MapListUi,
    gpu: &mut crate::viewport::Gpu<'_>,
) -> Option<HomeExit> {
    if std::mem::take(&mut app.frame.home_extract) {
        st.page = Page::Extract;
    }
    if std::mem::take(&mut app.frame.home_maps) {
        st.page = Page::Maps;
    }
    // Get Started spreads its hero and galleries across a wide column; the
    // setup and Maps pages keep a reading column.
    let home = matches!(st.page, Page::Home);
    let width = ui.content_region_avail()[0];
    let column = if home {
        use theme::welcome::{HOME_MARGIN, HOME_MAX_W};
        (width - 2.0 * HOME_MARGIN).clamp(width.min(320.0), HOME_MAX_W)
    } else {
        width.min(680.0)
    };
    let [x, y] = ui.cursor_pos();
    ui.set_cursor_pos([x + (width - column) / 2.0, y + if home { 6.0 } else { 20.0 }]);
    let _spacing = ui.push_style_var(StyleVar::ItemSpacing([10.0, 10.0]));
    let mut exit = None;
    theme::panel_pane(ui, "##home-content", column, WindowFlags::empty(), || {
        if home {
            exit = get_started::draw(ui, app, st, actions, can_resume, pictures, gpu);
            return;
        }
        let title = if matches!(st.page, Page::Maps) { "Maps" } else { "Set up tag library" };
        let title_h = {
            let _font = ui.push_font(fonts.title);
            ui.text(title);
            ui.item_rect_size()[1]
        };
        // The link centred on the title's line, not hung from its top.
        ui.same_line();
        let [x, y] = ui.cursor_pos();
        ui.set_cursor_pos([x, y + ((title_h - theme::control_h()) * 0.5).round()]);
        if controls::breadcrumb(ui, "Get Started", "workspace-home-back", false) {
            st.home();
            return;
        }
        ui.spacing();
        exit = match st.page {
            Page::Maps => maps(ui, app, st, dialogs, actions, pictures, gpu),
            Page::Home | Page::Extract => extract(ui, app, st, dialogs),
        };
    });
    exit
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

/// Set up the tag store from an image, a loose map, or a folder of maps.
fn extract(ui: &Ui, app: &mut App, st: &mut WorkspaceUi, dialogs: bool) -> Option<HomeExit> {
    if st.disc.is_empty() && st.summary.is_none() {
        let open = app.source().map(|source| source.path().to_owned());
        if let Some(path) = editor_core::default_disc(open) {
            st.disc = path.display().to_string();
        }
    }
    // What the setup is for, and what already works without it.
    controls::note(
        ui,
        "The tag library holds every map's tags, extracted once, so the Tags page can browse and search them. New tag already works without it.",
        None,
    );
    theme::section(ui, "Halo 2 source");
    ui.set_next_item_width(ui.content_region_avail()[0]);
    ui.input_text("##workspace-disc", &mut st.disc)
        .hint("Path to a disc image, map file, or maps folder")
        .build();
    if dialogs {
        let mut picked = None;
        if controls::picker(ui, "Choose file", "workspace-browse") {
            picked = rfd::FileDialog::new()
                .set_title("Choose the Halo 2 source")
                .add_filter("Disc image or map", &["iso", "xiso", "map"])
                .pick_file();
        }
        ui.same_line();
        if controls::picker(ui, "Choose folder", "workspace-disc-folder") {
            picked = rfd::FileDialog::new()
                .set_title("Choose a folder of maps")
                .pick_folder();
        }
        if let Some(p) = picked {
            st.disc = p.display().to_string();
        }
    }
    let path = PathBuf::from(st.disc.trim());
    if st.summary.as_ref().is_none_or(|(p, _)| p != &st.disc) {
        st.note = None;
        st.summary = Some((st.disc.clone(), crate::app::workspace::disc_summary(&path)));
    }
    let info = if st.disc.trim().is_empty() {
        None
    } else {
        st.summary.as_ref().map(|(_, result)| result)
    };
    match info {
        Some(Ok((maps, bytes))) => ui.text_disabled(format!(
            "{} · {:.1} GB to read",
            crate::app::frame::plural(maps.len(), "map", "maps"),
            *bytes as f64 / 1_073_741_824.0,
        )),
        Some(Err(e)) => {
            let _warn = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::WARN);
            ui.text_wrapped(e);
        }
        None => (),
    }
    if info.is_some_and(Result::is_ok)
        && let Some(pack) = map_pack_beside(&path)
    {
        ui.text_wrapped(format!(
            "Map Pack · {}",
            pack.file_name().unwrap_or_default().to_string_lossy()
        ));
    }
    theme::section(ui, "Repository location");
    ui.text_wrapped(app.tags_root().display().to_string());
    if let Some(e) = &st.note {
        super::states::failed(ui, "The extraction did not start", e);
    }
    if let Some((fraction, status)) = app.workspace.progress() {
        ui.progress_bar(fraction)
            .size([ui.content_region_avail()[0], 0.0])
            .build();
        ui.text_wrapped(status);
        if controls::action(ui, "Open Tags", "workspace-open-repository") {
            return Some(HomeExit::Repository);
        }
    } else {
        let off = (!info.is_some_and(Result::is_ok)).then_some("Choose a readable Halo 2 source");
        if controls::primary_action_off(ui, "Extract every map", "workspace-extract", off) {
            match app.workspace_extract(Some(path), None, false, None) {
                Ok(_) => return Some(HomeExit::Repository),
                Err(e) => st.note = Some(e.to_string()),
            }
        }
    }
    None
}

fn maps(
    ui: &Ui,
    app: &App,
    st: &mut WorkspaceUi,
    dialogs: bool,
    actions: &mut Vec<Action>,
    pictures: &mut super::map_list::MapListUi,
    gpu: &mut crate::viewport::Gpu<'_>,
) -> Option<HomeExit> {
    let opened =st.opening_map.as_ref().is_some_and(|path| {
        app.source().is_some_and(|source| source.path() == path)
            && (app.loaded_map().is_some() || app.session.reference().is_some())
            && app.pending().is_none()
    });
    if opened {
        st.opening_map = None;
        return Some(HomeExit::Editor);
    }
    if controls::picker(ui, "New scenario", "workspace-new-map") {
        return Some(HomeExit::NewScenario);
    }
    if dialogs {
        ui.same_line();
        if controls::picker(ui, "Open file", "workspace-open") {
            let count = actions.len();
            super::open_source_dialog(actions);
            if let Some(Action::OpenSource(p)) = actions.get(count) {
                st.opening_map = loose_map(p);
            }
        }
        ui.same_line();
        if controls::picker(ui, "Open folder", "workspace-open-folder")
            && let Some(p) = rfd::FileDialog::new()
                .set_title("Open a folder of maps")
                .pick_folder()
        {
            st.opening_map = None;
            actions.push(Action::OpenSource(p));
        }
    }
    ui.set_next_item_width((ui.content_region_avail()[0] - 100.0).max(64.0));
    let enter = ui
        .input_text("##workspace-source-path", &mut st.source_path)
        .hint("Path to a map, disc image, or maps folder")
        .enter_returns_true(true)
        .build();
    ui.same_line();
    let path = st.source_path.trim();
    let off = path.is_empty().then_some("Enter a path");
    if (controls::action_off(ui, "Open path", "workspace-open-path", off) || enter)
        && !path.is_empty()
    {
        let path = PathBuf::from(path);
        st.opening_map = loose_map(&path);
        actions.push(Action::OpenSource(path));
    }
    ui.spacing();
    ui.set_next_item_width(ui.content_region_avail()[0]);
    ui.input_text("##workspace-map-filter", &mut st.map_filter)
        .hint("Search content")
        .build();
    let filter = st.map_filter.to_lowercase();
    // My, Official and Downloaded content (`app::content_library`).
    use super::content_home::{self as home, Picked};
    use crate::app::content_library::{Go, Section};
    home::tabs(ui, app, &mut st.library, &filter);
    if st.library != Section::Official {
        return match home::library_cards(ui, app, st.library, &filter, actions, pictures, gpu)? {
            Picked::Go(Go::Editor) => Some(HomeExit::Editor),
            Picked::Go(Go::GameTypes) => Some(HomeExit::GameTypes),
            Picked::Go(Go::Packages) => Some(HomeExit::Packages),
            Picked::NewScenario => Some(HomeExit::NewScenario),
        };
    }
    // What the disc folder holds, one section per game (`h2 import`'s
    // scan), and the Halo 1 maps converted from it.
    if home::draw(ui, app, &filter, actions, pictures, gpu) || home::converted(ui, app, &filter, actions, pictures, gpu) {
        return Some(HomeExit::Editor);
    }
    theme::section(ui, "Open in ick");
    draw_map_rows(ui, app, &filter, actions)
}

fn loose_map(path: &std::path::Path) -> Option<PathBuf> {
    path.extension()
        .and_then(|ext| ext.to_str())
        .filter(|ext| ext.eq_ignore_ascii_case("map"))
        .map(|_| path.to_owned())
}

/// The open source's maps and the installed Map Pack's, as rows. Packages
/// are the library's cards (My, Downloaded, Converted from Halo 1), not
/// rows here.
fn draw_map_rows(
    ui: &Ui,
    app: &App,
    filter: &str,
    actions: &mut Vec<Action>,
) -> Option<HomeExit> {
    let mut any = false;
    let mut matched = false;
    let mut picked = None;
    crate::app::commands::levels(app, |id, label, detail, action| {
        if id.starts_with("level:package:") {
            return;
        }
        any = true;
        let name = format!("{label} {detail}").to_lowercase();
        if !filter.split_whitespace().all(|word| name.contains(word)) {
            return;
        }
        matched = true;
        let width = ui.content_region_avail()[0];
        let name = controls::fit_text(
            ui,
            label,
            (width - ui.calc_text_size(&detail)[0] - 24.0).max(width * 0.45),
        );
        let height = ui.text_line_height() + 8.0;
        let _align = ui.push_style_var(StyleVar::SelectableTextAlign([0.0, 0.5]));
        if ui
            .selectable_config(format!("{name}###home-{id}"))
            .size([0.0, height])
            .build()
        {
            picked = Some(action);
        }
        let [left, top] = ui.item_rect_min();
        let [right, _] = ui.item_rect_max();
        let avail = (right - left - ui.calc_text_size(&name)[0] - 24.0).max(0.0);
        if avail > 56.0 {
            let caption = controls::fit_text(ui, &detail, avail);
            let x = right - ui.calc_text_size(&caption)[0] - 8.0;
            let y = top + (height - ui.text_line_height()) * 0.5;
            ui.get_window_draw_list()
                .add_text([x, y], theme::DIM, &caption);
        }
        if ui.is_item_hovered() {
            ui.set_item_tooltip(format!("{label} · {detail}"));
        }
    });
    if let Some(action) = picked {
        actions.push(action);
        Some(HomeExit::Editor)
    } else {
        if !any {
            ui.text_disabled("Open a map or disc to see its maps here.");
        } else if !matched {
            ui.text_disabled("No maps match your search.");
        }
        None
    }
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
        let devices = "##studio-bar>###bar-devices";
        assert!(h.scene.find("##document-tabs>###page-devices").is_err());
        h.step(&mut app, &click(devices)).unwrap();
        h.capture(&mut app, 2).unwrap();
        assert_eq!(app.front_page(), Page::Link(LinkPage::Devices));
        assert!(h.scene.find("##document-tabs>###page-devices").is_ok());
        assert_eq!(app.frame_view()["body"], "page:devices");
        assert_eq!(app.front_doc(), Some(kit));
        assert!(app.doc_dirty(kit));

        // Twice is still one page.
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
        assert!(h.scene.find("Devices###home-devices").is_ok());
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
        assert!(h.scene.find("win:##document-tabs").is_err());
        let click = |label: &str| Step::Click(label.into(), Button::Left);
        h.step(&mut app, &click("##studio-bar>###bar-devices")).unwrap();
        h.capture(&mut app, 2).unwrap();
        assert_eq!(app.front_page(), Page::Link(LinkPage::Devices));
        assert!(h.scene.find("##devices-content").is_ok() || h.scene.find("win:##devices-content").is_ok());
        app.close_link_page(LinkPage::Devices);
        assert_ne!(app.front_page(), Page::Link(LinkPage::Devices));
        app.device_build.open_target = Some(Target::Quest);
        h.capture(&mut app, 3).unwrap();
        assert_eq!(app.front_page(), Page::Link(LinkPage::Devices));
        assert!(app.device_build.open_target.is_none());
        assert_eq!(app.device_build.state, State::Idle);
        app.dispatch(Action::ShowHome);
        h.capture(&mut app, 2).unwrap();
        assert_eq!(app.front_page(), Page::Link(LinkPage::Home));
        assert!(h.scene.find("Devices###home-devices").is_ok());
    }

    /// Home's Maps page shows the disc folder by game: a source's header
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
        h.step(&mut app, &Step::Click("###home-maps".into(), Button::Left))
            .unwrap();
        h.capture(&mut app, 2).unwrap();
        assert!(h.scene.find("###content-0-alpha").is_ok(), "the Custom Edition map's card");
        assert!(h.scene.find("###content-install-ce:").is_ok(), "Install on a new source");
        assert!(h.scene.find("###content-1-lockout").is_ok(), "the Vista map's card, dimmed");
    }

    /// The Maps page's tabs split the content by who made it: a package ick
    /// made is My content, one that came from elsewhere is Downloaded, and a
    /// Halo 1 map converted from a disc is Official, under the disc folder.
    #[test]
    fn the_maps_page_tabs_show_each_section() {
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
        h.step(&mut app, &click("###home-maps")).unwrap();
        h.capture(&mut app, 2).unwrap();
        assert!(h.scene.find("###home-content-tab-1").is_ok(), "the tabs");
        assert!(h.scene.find("###home-level:package:h1_bloodgulch").is_ok(), "Official opens first");
        assert!(h.scene.find("###home-level:package:my-yard").is_err());
        h.step(&mut app, &click("###home-content-tab-2")).unwrap();
        h.capture(&mut app, 2).unwrap();
        assert!(h.scene.find("###home-level:package:their-pack").is_ok());
        assert!(h.scene.find("###home-level:package:my-yard").is_err());
        h.step(&mut app, &click("###home-content-tab-0")).unwrap();
        h.capture(&mut app, 2).unwrap();
        h.step(&mut app, &click("###home-level:package:my-yard")).unwrap();
        assert!(!app.home_front(), "a card leaves Home for the editor");
    }

    /// Studio Home can open a map from a source without a tag repository.
    #[test]
    fn the_first_start_draws_with_no_tree_and_yields_to_a_source() {
        let _turn = crate::headless::ONE_CONTEXT
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 1400.0], 2.0) else {
            return;
        };
        let t = crate::app::map_cards_tests::Temp::new("ws-start");
        let mut app = crate::App::new();
        app.set_data_root(t.0.join("data"));
        app.load_session_snapshot();
        h.capture(&mut app, 6).unwrap();
        assert!(app.workspace_start_page());
        // The first start fills Here and the Bench.
        assert!(
            h.scene.find("win:first-start").is_ok(),
            "{:?}",
            h.scene.windows
        );
        let click = |label: &str| Step::Click(label.into(), Button::Left);
        assert!(h.scene.find("Tag library###home-repository").is_ok());
        assert!(h.scene.find("Packages###home-packages").is_ok());
        assert!(h.scene.find("###get-started-new").is_ok());
        assert!(h.scene.find("###get-started-continue").is_err(), "no session, no Continue");
        assert!(h.scene.find("###home-maps").is_ok());
        // No session and nothing open: the welcome hero holds Open level,
        // and no tile repeats it.
        assert_eq!(drawn(&h, "###get-started-open"), 1);
        h.step(&mut app, &click("Packages###home-packages"))
            .unwrap();
        assert!(h.scene.find("win:bench-packages").is_ok());
        app.dispatch(Action::ShowHome);
        h.capture(&mut app, 2).unwrap();
        h.step(&mut app, &click("Tag library###home-repository"))
            .unwrap();
        assert!(h.scene.find("Extract every map").is_ok());
        h.step(&mut app, &click("Get Started###workspace-home-back"))
            .unwrap();
        h.step(&mut app, &click("###home-maps")).unwrap();
        assert!(
            h.scene
                .find("New scenario…###workspace-new-map")
                .is_ok()
        );
        let source = t.0.join("source");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("loose.map"), scenario_edit::fixture::fixture()).unwrap();
        h.step(&mut app, &click("##workspace-source-path")).unwrap();
        h.step(&mut app, &Step::Type(source.display().to_string()))
            .unwrap();
        h.step(&mut app, &click("Open path###workspace-open-path"))
            .unwrap();
        assert!(!app.workspace_start_page());
        assert!(app.home_front(), "the Maps page stays while opening a folder");
        h.step(&mut app, &click("###home-level:h2:loose")).unwrap();
        assert_eq!(app.loaded_map(), Some("loose"));
        assert!(!app.home_front());
        tags::repo::TagRepo::create(app.tags_root()).unwrap();
        app.dispatch(Action::ShowHome);
        h.capture(&mut app, 2).unwrap();
        // Back with a level open: the hero returns to it, Open level is a tile.
        assert!(h.scene.find("Return to editor###workspace-resume").is_ok());
        assert_eq!(drawn(&h, "###get-started-open"), 1);
        h.step(&mut app, &click("Tag library###home-repository"))
            .unwrap();
        assert_eq!(app.loaded_map(), Some("loose"));
        assert!(app.frame.library.showing() && app.frame.library.scope == crate::app::frame::LibraryScope::Everything);
    }

    /// How many drawn widgets carry `id`.
    fn drawn(h: &Headless, id: &str) -> usize {
        h.scene.items.iter().filter(|i| i.label.contains(id)).count()
    }

    /// A saved session under `data`, as the last run wrote it.
    fn session(data: &std::path::Path, snap: serde_json::Value) {
        let dir = data.join("studio");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("session.json"), snap.to_string()).unwrap();
    }

    /// Every ordinary start opens on Get Started. Continue says what it
    /// reopens, stays off while what it needs is gone, and applies only
    /// on the click.
    #[test]
    fn get_started_continues_only_a_session_that_checks_out() {
        use crate::app::ToolKind;

        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 1400.0], 2.0) else {
            return;
        };
        let click = |label: &str| Step::Click(label.into(), Button::Left);
        let t = crate::app::map_cards_tests::Temp::new("ws-continue");

        // Its source is gone: Continue is off and applies nothing.
        let gone = t.0.join("gone");
        session(&gone, serde_json::json!({"tool": ToolKind::Hud.title(), "source": t.0.join("gone.iso")}));
        let mut app = crate::App::new();
        app.set_data_root(gone);
        app.load_session_snapshot();
        h.capture(&mut app, 4).unwrap();
        assert!(app.home_front());
        assert!(h.scene.find("###get-started-continue").is_ok());
        assert_eq!(drawn(&h, "###get-started-open"), 1, "Open level is a tile while Continue leads");
        h.step(&mut app, &click("###get-started-continue")).unwrap();
        assert_ne!(app.tool, ToolKind::Hud);
        assert!(app.continue_check().is_some_and(|plan| !plan.ok()));

        // A session that checks out: nothing applies until Continue.
        let kept = t.0.join("kept");
        session(&kept, serde_json::json!({"tool": ToolKind::Hud.title()}));
        let mut app = crate::App::new();
        app.set_data_root(kept);
        app.load_session_snapshot();
        h.capture(&mut app, 4).unwrap();
        assert_ne!(app.tool, ToolKind::Hud, "an ordinary start applies nothing");
        h.step(&mut app, &click("###get-started-continue")).unwrap();
        assert_eq!(app.tool, ToolKind::Hud);
        assert!(app.continue_check().is_none());
    }

    /// After a run that did not end, Get Started offers Start safe beside a
    /// checked Continue; Continue restores the held session.
    #[test]
    fn get_started_after_an_interrupted_run_offers_start_safe_and_continue() {
        use crate::app::ToolKind;

        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 1400.0], 2.0) else {
            return;
        };
        let t = crate::app::map_cards_tests::Temp::new("ws-interrupted");
        let data = t.0.join("data");
        session(&data, serde_json::json!({"tool": ToolKind::Hud.title()}));
        std::fs::write(data.join("studio").join("running.marker"), "not a process").unwrap();
        let mut app = crate::App::new();
        app.set_data_root(data);
        app.begin_run(true);
        app.load_session_snapshot();
        h.capture(&mut app, 4).unwrap();
        assert!(h.scene.find("Start safe###workspace-safe-start").is_ok());
        assert!(h.scene.find("###get-started-forget").is_err(), "Start safe stands for Forget");
        h.step(&mut app, &Step::Click("###get-started-continue".into(), Button::Left)).unwrap();
        assert_eq!(app.tool, ToolKind::Hud);
        assert!(app.frame.safe_start.is_none());
        app.end_run();
    }

    /// Open level is the one level picker; with nothing to list, its empty
    /// state opens a source, so a first start reaches a level without tags,
    /// packages or the Maps page.
    #[test]
    fn open_level_is_the_level_picker_and_its_empty_state_opens_a_source() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 1400.0], 2.0) else {
            return;
        };
        let click = |label: &str| Step::Click(label.into(), Button::Left);
        let t = crate::app::map_cards_tests::Temp::new("ws-open-level");
        let mut app = crate::App::new();
        app.set_data_root(t.0.join("data"));
        app.load_session_snapshot();
        h.capture(&mut app, 4).unwrap();
        h.step(&mut app, &click("Open level###get-started-open")).unwrap();
        h.capture(&mut app, 3).unwrap();
        assert!(h.scene.find("##here-source-path").is_ok(), "the picker's empty state");
        let source = t.0.join("source");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("loose.map"), scenario_edit::fixture::fixture()).unwrap();
        h.step(&mut app, &click("##here-source-path")).unwrap();
        h.step(&mut app, &Step::Type(source.display().to_string())).unwrap();
        h.step(&mut app, &click("Open###here-source-open")).unwrap();
        app.wait_loads();
        assert_eq!(app.source().map(|s| s.path().to_owned()), Some(source));
    }

    /// The Tags home with no tags tree says one state across the list and
    /// the centre: the centre offers Set up tag library, which opens Home's
    /// Set up tag library page, and the list stays quiet.
    #[test]
    fn tags_with_no_tree_offer_set_up_tags() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 900.0], 1.0) else {
            return;
        };
        let t = crate::app::map_cards_tests::Temp::new("tags-no-tree");
        let mut app = crate::App::new();
        app.set_data_root(t.0.join("data"));
        app.show_library(Some(crate::app::frame::LibraryScope::Everything));
        h.capture(&mut app, 3).unwrap();
        assert!(h.scene.find("Set up tag library###tags-setup").is_ok());
        assert!(h.scene.find("Set up tag library###tags-setup-repository").is_err(), "the list is quiet");
        h.step(&mut app, &Step::Click("Set up tag library###tags-setup".into(), Button::Left)).unwrap();
        h.capture(&mut app, 2).unwrap();
        assert!(app.home_front());
        assert!(h.scene.find("Extract every map").is_ok(), "Home's Set up tag library page");
    }
}
