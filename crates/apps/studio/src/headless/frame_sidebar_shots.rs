//! Home as a tab and the tag library as the window's left sidebar
//! (docs/apps/studio/frame.md, "Pages and focus" and "The tag library
//! sidebar"), drawn headless in each state at 1440x900 and 1100x760. One
//! PNG each in `<temp>/studio-frame-shots/frame-sidebar/<state>-<w>x<h>.png`.
//! The gate's geometry, text and control checks run on every state; they
//! are collected, so every PNG is written before a finding fails the test.
use std::path::PathBuf;

use super::*;
use crate::app::{Action, App, Doc};

mod inspector;

/// The window sizes (points) each state is drawn at.
const SIZES: [[f32; 2]; 2] = [[1440.0, 900.0], [1100.0, 760.0]];

/// Where the states are written.
fn dir() -> PathBuf {
    let dir = super::frame_shots::out_dir().join("frame-sidebar");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// What the gate found, with the state and size it was found at.
#[derive(Default)]
struct Findings(Vec<String>);

impl Findings {
    fn done(self) {
        assert!(self.0.is_empty(), "{:#?}", self.0);
    }
}

/// Draw `app`, write its PNG and keep what the gate finds.
fn snap(h: &mut Headless, app: &mut App, found: &mut Findings, name: &str) {
    let size = h.size;
    let widths = super::gate::measured_shot(h, app, &dir().join(format!("{name}-{}x{}.png", size[0], size[1])));
    let (items, windows) = (h.scene.items.clone(), h.scene.windows.clone());
    let mut mine: Vec<String> = crate::ui::controls::check(&items, &h.controls);
    mine.extend(crate::ui::controls::check_chips(&h.chips));
    mine.extend(crate::ui::controls::check_id_conflicts(&std::mem::take(&mut h.id_conflicts)));
    mine.extend(
        crate::layout_check::check(&items, &windows, size)
            .into_iter()
            .chain(crate::layout_check::check_items(&items, &windows))
            .chain(crate::layout_check::check_text(&items, |t| widths.get(t).copied()))
            .map(|f| f.line()),
    );
    found.0.extend(mine.into_iter().map(|f| format!("{name} at {size:?}: {f}")));
}

/// The strip's keys, in order, and the one in front, as `shell.tabs` answers
/// them under `frame`.
fn strip(app: &App) -> (Vec<String>, String) {
    let view = app.frame_view();
    let home = &view["strip"][0];
    assert_eq!(home["key"], "home");
    assert_eq!(home["title"], "Home");
    assert_eq!(home["pinned"], true);
    let keys = view["strip"].as_array().unwrap().iter().map(|p| p["key"].as_str().unwrap().to_owned()).collect();
    (keys, view["front"].as_str().unwrap().to_owned())
}

pub(super) fn opened_level(t: &crate::app::shell_tests::Temp) -> App {
    super::tests::browser_tree(&t.0.join("data"));
    let (app, _, _) = crate::app::tag_tests::opened_with_registry(
        &t.0,
        crate::app::tag_tests::map(),
        crate::app::shell_tests::registry(),
    );
    app
}

#[test]
fn path_rows_show_class_codes_for_namesakes_in_both_scopes() {
    use crate::app::frame::LibraryScope;
    use crate::app::map_tags::Arrange;
    use tags::repo::{TagKey, TagRepo, store::Manifest};

    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("sidebar-path-namesakes");
    let mut repo = TagRepo::create(t.0.join("data/tags")).unwrap();
    let keys = [*b"weap", *b"itmc"].map(|group| TagKey::new(map::FourCC(group), "blaster"));
    for key in &keys {
        let path = repo.path_of(key, None);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"placeholder").unwrap();
    }
    repo.put_manifest(
        &Manifest {
            map: "example".into(),
            name: "example".into(),
            tags: keys.into_iter().map(|key| (key, None)).collect(),
            ..Default::default()
        },
        b"header",
    ).unwrap();

    let mut source = crate::app::tag_tests::map();
    // The fixture's fourth name uses the third name's offset in the tag name table.
    source.copy_within(0x908..0x90c, 0x90c);
    let mut missing = Vec::new();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let (mut app, ..) = crate::app::tag_tests::opened_with_registry(
            &t.0, source.clone(), crate::app::shell_tests::registry(),
        );
        app.start_index();
        app.wait_index();
        app.dispatch(Action::ShowHome);
        h.frames(&mut app, 4).unwrap();
        app.frame.map_tags.arrange = Arrange::Path;
        app.frame.map_tags.text = "blaster".into();
        for (scope, shot, prefix, path) in [
            (LibraryScope::Scenario, "scenario", "##sidebar-tags", "objects\\test\\blaster"),
            (LibraryScope::Everything, "everything", "##lib-here", "blaster"),
        ] {
            app.show_library(Some(scope));
            let [w, height] = size;
            h.screenshot(&mut app, 6, &dir().join(format!("path-namesakes-{shot}-{w}x{height}.png"))).unwrap();
            for class in ["weap", "itmc"] {
                let id = format!("{prefix}-tag:{class}:{path}");
                if h.scene.find(&id).is_err() {
                    missing.push(format!("{shot} at {size:?}: {id}"));
                }
            }
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn both_library_scopes_use_path_and_type() {
    use crate::app::frame::LibraryScope;

    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("sidebar-arrangement-labels");
    let mut missing = Vec::new();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let mut app = opened_level(&t);
        app.start_index();
        app.wait_index();
        app.dispatch(Action::ShowHome);
        h.frames(&mut app, 4).unwrap();
        for (scope, shot, options) in [
            (LibraryScope::Everything, "everything", ["###menu-library-by-path", "###menu-library-by-type"]),
            (LibraryScope::Scenario, "scenario", ["###menu-sidebar-tags-view-1", "###menu-sidebar-tags-view-0"]),
        ] {
            app.show_library(Some(scope));
            h.frames(&mut app, 3).unwrap();
            h.step(&mut app, &Step::Click("##tag-explorer-filter".into(), Button::Left)).unwrap();
            let [w, height] = size;
            h.screenshot(&mut app, 6, &dir().join(format!("library-arrangements-{shot}-{w}x{height}.png"))).unwrap();
            for id in options {
                if h.scene.find(id).is_err() {
                    missing.push(format!("{shot} at {size:?}: {id}"));
                }
            }
            h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
            h.frames(&mut app, 2).unwrap();
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
}

/// Home stays first with a level open, even when the user tries to close
/// it. Closing the last other tab returns to Home.
#[test]
fn home_is_pinned_first_in_each_state() {
    use dear_imgui_rs::{Key, MouseButton};
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("sidebar-home");
    let mut found = Findings::default();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };

        // Launch: nothing open, Home is the one tab and in front.
        let mut app = App::new();
        app.set_data_root(t.0.join("empty"));
        app.load_session_snapshot();
        snap(&mut h, &mut app, &mut found, "home-launch");
        assert_eq!(strip(&app), (vec!["home".to_owned()], "home".to_owned()));
        assert!(app.home_front());
        assert!(h.scene.find("###workspace-resume").is_err(), "Home alone has no editor to return to");
        assert!(h.scene.find("###home-repository").is_err(), "the library lives in the sidebar");
        assert!(h.scene.find("###tags-open-level").is_err(), "Open level belongs to the page");
        // No tag tree: Home itself offers its setup page, in a notice above the hero.
        assert!(!window(&h, "tag-library"), "the library does not stand beside Home");
        h.scene.find("Set up tag library###home-tags-setup").expect("no tag tree: a notice on Home");
        // The wordmark is painted directly, so check the captured pixels
        // against the first tile's content edge at both sidebar widths.
        let (rgba, [stride, _]) = h.shot().unwrap();
        let edge = ["###get-started-open", "###get-started-new"]
            .map(|id| h.scene.find(id).unwrap().0[0] as usize)
            .into_iter().min().unwrap();
        let page = h.scene.find("win:##first-start").unwrap().0;
        let top = h.scene.find("win:##home-content").unwrap().0[1] as usize;
        let left = (page[0] as usize..edge + 48).find(|&x| {
            (top..top + 48).any(|y| {
                let p = (y * stride as usize + x) * 4;
                rgba[p..p + 3].iter().all(|&channel| channel > 190)
            })
        }).expect("the ick wordmark is visible");
        assert!((edge..=edge + 4).contains(&left), "wordmark starts at {left}, content at {edge}");
        assert_eq!(app.frame.body_drawn, Some("page:home"));
        assert!(app.close_front_page().is_err(), "Home stays while it is the only page");

        // A level open: World in front, Home still first.
        let mut app = opened_level(&t);
        snap(&mut h, &mut app, &mut found, "level-open-tab-behind");
        let (keys, front) = strip(&app);
        assert_eq!(front, "world");
        assert_eq!(keys[1], "world");
        assert_eq!(keys.iter().filter(|k| *k == "home").count(), 1);
        let target = "##document-tabs>###page-home";
        let home = h.scene.find(target).unwrap().0;
        let world = h.scene.find("##document-tabs>###document-Map").unwrap().0;
        assert!(home[2] <= world[0], "Home {home:?} precedes World {world:?}");
        assert!(!app.home_front());

        // Go > Home: the page comes forward and the level stays open.
        app.dispatch(Action::ShowHome);
        snap(&mut h, &mut app, &mut found, "home-with-a-level-open");
        assert_eq!(strip(&app).1, "home");
        assert!(app.session.is_open());
        assert!(app.close_front_page().unwrap_err().contains("pinned"));
        h.aim(target).unwrap();
        h.frames(&mut app, 2).unwrap();
        h.button(MouseButton::Middle, true);
        h.frames(&mut app, 1).unwrap();
        h.button(MouseButton::Middle, false);
        h.frames(&mut app, 2).unwrap();
        assert_eq!(strip(&app).1, "home", "middle-click keeps Home");
        h.ctx.io_mut().add_key_event(Key::ModCtrl, true);
        h.step(&mut app, &Step::Key(Key::W, 1)).unwrap();
        h.ctx.io_mut().add_key_event(Key::ModCtrl, false);
        h.frames(&mut app, 2).unwrap();
        assert_eq!(strip(&app).1, "home", "Cmd+W keeps Home");
        assert!(app.session.is_open());
        app.open_page("world").unwrap();
        assert_eq!(strip(&app).1, "world");

        // The last tab closed: Home again, and it will not close.
        app.dispatch(Action::CloseDoc(Doc::Map));
        if app.pending().is_some() {
            app.resolve(crate::app::Answer::Discard);
        }
        snap(&mut h, &mut app, &mut found, "last-tab-closed");
        assert_eq!(strip(&app).1, "home");
        assert!(app.close_front_page().is_err());
    }
    drop(turn);
    found.done();
}

/// The same Home at both widths, with and without a conversion failure.
/// The repair button must leave any old search behind and show the cause.
/// With no tag tree a notice above the hero opens Home's Set up tag
/// library page: the sidebar that used to offer it does not stand beside
/// Home, and it is not a repair.
#[test]
fn home_shows_only_current_repairs_and_opens_the_failed_import() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("home-attention");
    let mut found = Findings::default();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let mut app = App::new();
        app.set_data_root(t.0.join(format!("data-{}", size[0])));
        let folder = app.data_root().join("disc");
        std::fs::create_dir_all(&folder).unwrap();
        app.set_content_for_shot(crate::app::content_sources::Found::for_test(folder, Default::default(), vec![]));
        snap(&mut h, &mut app, &mut found, "home-ready");
        let repairs = |h: &Headless| h.controls.iter().filter(|c| c.label.contains("###home-attention-")).count();
        assert_eq!(repairs(&h), 0);
        h.scene.find("Set up tag library###home-tags-setup").expect("no tag tree: a notice on Home");
        assert!(!window(&h, "tag-library"), "nothing of the library stands beside Home");
        crate::app::home_attention::failed_import_fixture(&mut app);
        app.imports.query = "old search".into();
        snap(&mut h, &mut app, &mut found, "home-failed-import");
        assert_eq!(repairs(&h), 1);
        let target = "Open Imports###home-attention-0";
        let repair = h.controls.iter().find(|c| c.label == target).unwrap();
        assert_eq!(repair.field.as_deref(), Some("Open Imports · Halo 3 disc: 3 maps could not be converted"));
        h.step(&mut app, &Step::Click(target.into(), Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert!(app.imports_visible());
        assert_eq!(h1_store::key::Game::all()[app.imports.tab].dir(), "halo3");
        assert_eq!(app.imports.picked.as_deref(), Some("010_jungle"));
        assert!(app.imports.only_problems);
        assert!(app.imports.query.is_empty());

        // Home's notice opens its Set up tag library page.
        app.dispatch(Action::ShowHome);
        snap(&mut h, &mut app, &mut found, "home-back-from-imports");
        h.step(&mut app, &Step::Click("Set up tag library###home-tags-setup".into(), Button::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert!(h.scene.find("Extract every map").is_ok(), "Home's Set up tag library page");
    }
    found.done();
}

#[test]
fn home_keeps_the_open_level_out_of_recents_and_start_in_view() {
    use crate::app::content_sources::Found;
    use crate::app::tags_side::{Opened, resolve};
    use cmd_import::{Kind, Scan, Source};
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("home-recent");
    let mut found = Findings::default();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else { return };
        let mut app = opened_level(&t);
        let path = app.source().unwrap().path().to_owned();
        let kind = Kind::Halo2Xbox;
        let maps = ["lockout", "ascension"];
        let source = Source {
            kind, path: path.clone(), maps: maps.map(String::from).to_vec(), bytes: 42, mtime: 1,
        };
        let levels = level_sources::Found {
            game: kind.game().key(), slug: kind.slug(), edition: "Xbox", path: path.clone(),
            levels: maps.map(|stem| level_sources::Level {
                stem: stem.into(), mode: level_sources::Mode::Multiplayer,
            }).to_vec(),
        };
        let scan = Scan { sources: vec![source], unknown: vec![] };
        app.set_content_for_shot(Found::for_test(t.0.clone(), scan, vec![levels]));
        app.set_loaded_map("lockout");
        // A level's first frame brings its scenario forward: let it, before Home is asked for.
        h.frames(&mut app, 1).unwrap();
        for map in ["ascension", "lockout"] {
            app.remember_level(Opened::Content {
                slug: kind.slug().into(), path: path.display().to_string(), map: map.into(),
            });
        }
        let recent = app.recent_levels();
        let catalog = app.level_catalog("");
        let both = resolve(&recent, &catalog);
        assert_eq!(both.len(), 2);
        assert!(both[0].entry.current && !both[1].entry.current);
        app.dispatch(Action::ShowHome);
        snap(&mut h, &mut app, &mut found, "home-open-and-recent");
        h.scene.find("###workspace-resume").unwrap();
        h.scene.find("###home-conversions").expect("the conversion notice takes its normal space");
        let cards: Vec<_> = h.scene.items.iter().filter(|i| i.label.contains("###get-started-recent-")).collect();
        assert_eq!(cards.len(), 1, "{cards:?}");
        assert!(cards[0].label.ends_with("-ascension"));
        let page = h.scene.windows.iter().find(|w| w.name.contains("##home-content")).unwrap();
        for id in ["###get-started-open", "###get-started-new", "###home-devices"] {
            let tile = h.scene.find(id).unwrap().0;
            assert!(tile[1] >= page.inner[1] && tile[3] <= page.inner[3], "{id} {tile:?} outside {:?}", page.inner);
        }
    }
    found.done();
}

#[test]
fn home_names_unconverted_sources_and_opens_just_those_in_games() {
    use crate::app::content_sources::{Found, source_id};
    use cmd_import::{Install, Kind, Scan, Source};
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("home-conversions");
    let mut found = Findings::default();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else { return };
        let mut app = opened_level(&t);
        // A level's first frame brings its scenario forward: let it, before Home is asked for.
        h.frames(&mut app, 1).unwrap();
        let folder = app.data_root().join("disc");
        let source = |kind, file: &str, map: &str| Source {
            kind, path: folder.join(file), maps: vec![map.into()], bytes: 42, mtime: 1,
        };
        let sources = vec![
            source(Kind::Halo2Xbox, "halo2.iso", "lockout"),
            source(Kind::Halo1Ce, "custom", "timberland"),
            source(Kind::Halo3Xbox, "halo3.iso", "010_jungle"),
            source(Kind::Halo2Vista, "vista", "zanzibar"),
        ];
        let ids = sources.iter().map(source_id).collect::<Vec<_>>();
        let scan = Scan { sources, unknown: vec![] };
        app.set_content_for_shot(Found::for_test(folder, scan, vec![]).with_state(Kind::Halo2Xbox, Install::UpToDate));
        app.dispatch(Action::ShowHome);
        snap(&mut h, &mut app, &mut found, "home-conversions");
        let target = "View in Games###home-conversions";
        let band = h.controls.iter().find(|c| c.label == target).unwrap();
        assert_eq!(band.field.as_deref(), Some("View in Games · 2 sources available to convert · Custom Edition, Halo 3 disc"));
        assert!(app.session.is_open());
        h.step(&mut app, &Step::Click(target.into(), Button::Left)).unwrap();
        snap(&mut h, &mut app, &mut found, "games-from-home");
        assert_eq!(strip(&app).1, "games");
        assert_eq!(h.studio.workspace.games.probe().3, Some(format!("source-{}", ids[1])));
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(h.scene.find(&format!("###games-row-source-{id}")).is_ok(), matches!(i, 1 | 2));
        }
        h.step(&mut app, &Step::Click("###games-show-all-sources".into(), Button::Left)).unwrap();
        h.scene.find(&format!("###games-row-source-{}", ids[0])).unwrap();
        assert!(app.session.is_open() && app.content_progress().is_none());
    }
    found.done();
}

/// Whether a window of the scene has `part` in its name.
fn window(h: &Headless, part: &str) -> bool {
    h.scene.windows.iter().any(|w| w.name.contains(part))
}

/// The window's width as the sidebar's body drew it, if it did.
fn body_width(h: &Headless) -> Option<f32> {
    h.scene.windows.iter().find(|w| w.name == "Tags###tag-library").map(|w| w.rect[2] - w.rect[0])
}

/// Whether the page window `title` starts at the window's left edge.
fn page_is_whole(h: &Headless, title: &str) -> bool {
    h.scene.windows.iter().find(|w| w.name == title).is_some_and(|w| w.rect[0] < 1.0)
}

/// The tag library stands beside the document: World and a tag's tab. Folded
/// it is a strip; in a window under 1200 points it starts folded and a click
/// on the strip opens it over the page. Home, Games and Devices are app
/// pages: they take the whole width with no library, and showing it opens the
/// library over the page's left edge until a click on the page. With no tag
/// store or nothing open it says so. The front page never changes by it.
#[test]
fn the_tag_library_stands_beside_the_document_and_opens_over_an_app_page() {
    use crate::app::frame::{LibraryMode, LibraryScope};
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("sidebar-beside");
    let mut found = Findings::default();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let narrow = size[0] < 1200.0;

        // Nothing open, no tag store: Home with the whole width. Shown, the
        // library lies over it and says so.
        let mut bare = App::new();
        bare.set_data_root(t.0.join("bare"));
        bare.load_session_snapshot();
        snap(&mut h, &mut bare, &mut found, "nothing-open-no-store");
        assert_eq!(bare.front_page(), crate::app::shell::Page::Link(crate::app::shell::LinkPage::Home));
        assert!(body_width(&h).is_none() && !window(&h, "tag-library-strip"), "Home has the whole width");
        assert!(page_is_whole(&h, "##first-start"), "{:?}", h.scene.windows.iter().map(|w| &w.name).take(8).collect::<Vec<_>>());
        bare.show_library(None);
        snap(&mut h, &mut bare, &mut found, "nothing-open-over-home");
        assert!(matches!(bare.frame.library.mode(), LibraryMode::Overlay(_)), "shown over Home at any width");
        assert!(body_width(&h).is_some());
        assert_eq!(bare.front_page(), crate::app::shell::Page::Link(crate::app::shell::LinkPage::Home));
        bare.frame.library.fold();
        snap(&mut h, &mut bare, &mut found, "nothing-open-closed");
        assert!(body_width(&h).is_none(), "closing the overlay leaves nothing over Home");

        let mut app = opened_level(&t);
        // The strip is the way in a narrow window; show the body to draw the pages with it.
        app.show_library(Some(LibraryScope::Scenario));
        let front = app.front_page();
        snap(&mut h, &mut app, &mut found, "beside-world");
        assert_eq!(app.front_page(), front, "showing the sidebar changes no page");
        assert!(body_width(&h).is_some());
        assert!(h.scene.find("win:viewport").is_ok(), "the World keeps the rest");

        // Everything: the library's tree.
        app.show_library(Some(LibraryScope::Everything));
        snap(&mut h, &mut app, &mut found, "everything-scope");
        assert!(!h.studio.library.shown().is_empty(), "the tree lists the store");

        // A tag's tab keeps it beside.
        app.dispatch(Action::OpenDoc(Doc::Tag(crate::app::shell_tests::kit_id())));
        app.show_library(None);
        snap(&mut h, &mut app, &mut found, "beside-a-tag-tab");
        assert!(body_width(&h).is_some());

        // Home, Games and Devices take the whole width; shown, the library
        // lies over each until a click on the page.
        app.frame.library.fold();
        app.dispatch(Action::ShowHome);
        snap(&mut h, &mut app, &mut found, "app-home");
        assert!(body_width(&h).is_none() && !window(&h, "tag-library-strip"), "Home has the whole width");
        assert!(page_is_whole(&h, "##first-start"));
        app.show_library(None);
        snap(&mut h, &mut app, &mut found, "over-home");
        assert!(matches!(app.frame.library.mode(), LibraryMode::Overlay(_)) && body_width(&h).is_some());
        app.frame.library.fold();
        for (key, title) in [("games", "Games###page-body-games"), ("devices", "Devices###page-body-devices")] {
            app.open_page(key).unwrap();
            snap(&mut h, &mut app, &mut found, &format!("app-{key}"));
            assert!(!app.frame.library.overlay, "nothing asked for the library on {key}");
            assert!(body_width(&h).is_none() && !window(&h, "tag-library-strip"), "{key} has the whole width");
            assert!(page_is_whole(&h, title), "{title} does not start at the window's edge");
            app.show_library(None);
            snap(&mut h, &mut app, &mut found, &format!("over-{key}"));
            assert!(matches!(app.frame.library.mode(), LibraryMode::Overlay(_)), "shown over {key}");
            assert!(body_width(&h).is_some_and(|w| (w - 280.0).abs() < 1.0), "280 over the page: {:?}", body_width(&h));
            assert!(page_is_whole(&h, title), "{title} keeps the whole width under the library");
            // A click on the page just past the library's edge closes it.
            let away = format!("{},{}", 287.0_f32.round(), (size[1] * 0.62).round());
            h.step(&mut app, &Step::Move(away)).unwrap();
            h.step(&mut app, &Step::Down).unwrap();
            h.step(&mut app, &Step::Up).unwrap();
            snap(&mut h, &mut app, &mut found, &format!("closed-{key}"));
            assert!(!app.frame.library.overlay, "a click on {key} closes the library");
            assert!(body_width(&h).is_none());
        }

        // Folded on World: a rail 40 points wide; narrow, a click on it opens it over the page.
        app.open_page("world").unwrap();
        app.frame.library.fold();
        snap(&mut h, &mut app, &mut found, "folded");
        assert!(window(&h, "tag-library-strip"));
        assert!(body_width(&h).is_none());
        if narrow {
            h.step(&mut app, &Step::Click("##tag-library-open".into(), Button::Left)).unwrap();
            snap(&mut h, &mut app, &mut found, "overlay-over-the-page");
            assert!(matches!(app.frame.library.mode(), LibraryMode::Overlay(_)));
            assert!(body_width(&h).is_some());
            assert!(window(&h, "tag-library-strip"), "the strip stays under the overlay");
            app.frame.library.fold();
        }
    }
    drop(turn);
    found.done();
}

/// Cmd+L shows the library, switches between search and page keys, and
/// leaves folding to the pane's title. Cmd+W closes pages, never the sidebar.
#[test]
fn cmd_l_shows_and_focuses_the_library_and_returns_keys_to_the_page() {
    use crate::app::frame::LibraryScope;
    use dear_imgui_rs::Key;
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("sidebar-keys");
    let mut found = Findings::default();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let mut app = opened_level(&t);
        app.set_library_scope(LibraryScope::Everything);
        app.frame.library.fold();
        h.frames(&mut app, 3).unwrap();
        snap(&mut h, &mut app, &mut found, "cmd-l-hidden");
        assert!(!app.frame.library.showing());

        let cmd_l = |h: &mut Headless, app: &mut App| {
            h.ctx.io_mut().add_key_event(Key::ModCtrl, true);
            h.step(app, &Step::Key(Key::L, 1)).unwrap();
            h.ctx.io_mut().add_key_event(Key::ModCtrl, false);
            h.frames(app, 3).unwrap();
        };
        let page = app.front_page();
        cmd_l(&mut h, &mut app);
        assert!(app.frame.library.showing() && app.frame.library.inside);
        assert!(!app.frame.library.focus, "the search took the ask");
        snap(&mut h, &mut app, &mut found, "cmd-l-shown-search-focused");
        h.step(&mut app, &Step::Type("blaster".into())).unwrap();
        h.scene.find("##library-text-here-clear").expect("Cmd+L sends typing into the Everything search");

        // Back to the page, then back to the search, without moving the page.
        cmd_l(&mut h, &mut app);
        assert!(app.frame.library.showing() && !app.frame.library.inside);
        assert_eq!(app.front_page(), page);
        cmd_l(&mut h, &mut app);
        assert!(app.frame.library.showing() && app.frame.library.inside);
        cmd_l(&mut h, &mut app);
        assert!(!app.frame.library.inside);

        h.step(&mut app, &Step::Click("##library-text-here".into(), Button::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert!(app.frame.library.inside, "a click in the sidebar gives it the keyboard");
        h.step(&mut app, &Step::Click("###tag-library-scope-1".into(), Button::Left)).unwrap();
        h.ctx.io_mut().add_key_event(Key::ModCtrl, true);
        h.step(&mut app, &Step::Key(Key::F, 1)).unwrap();
        h.ctx.io_mut().add_key_event(Key::ModCtrl, false);
        h.frames(&mut app, 2).unwrap();
        h.step(&mut app, &Step::Type("test".into())).unwrap();
        assert_eq!(app.frame.map_tags.text, "test", "Cmd+F in the level's scope reaches the search");
        cmd_l(&mut h, &mut app);
        assert!(app.frame.library.showing() && !app.frame.library.inside);
        assert_eq!(app.front_page(), page);
        h.step(&mut app, &Step::Click("##tag-library-Hide".into(), Button::Left)).unwrap();
        assert!(!app.frame.library.showing());
        h.frames(&mut app, 3).unwrap();
        snap(&mut h, &mut app, &mut found, "folded-by-its-title");

        // Cmd+W closes pages, never the sidebar.
        app.show_library(None);
        let _ = app.close_front_page();
        assert!(app.frame.library.showing());
    }
    drop(turn);
    found.done();
}
