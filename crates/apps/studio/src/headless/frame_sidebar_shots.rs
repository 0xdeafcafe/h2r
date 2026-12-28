//! Home as a tab and the Library as a pane beside the page in front
//! (docs/apps/studio/frame.md, "Pages and focus" and "The Library"), drawn headless in each state at 1440x900 and 1100x760. One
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
    let mut mine: Vec<String> = crate::ui::kit::audit::check(&items, &h.controls);
    mine.extend(crate::ui::kit::audit::check_id_conflicts(&std::mem::take(&mut h.id_conflicts)));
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
    assert_eq!(home["pinned"], false, "Home closes as any tab does");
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
        // A level's first frame brings the World forward.
        h.frames(&mut app, 1).unwrap();
        app.open_page("games").unwrap();
        h.frames(&mut app, 4).unwrap();
        app.frame.tags_home.search_tree = true;
        app.show_library(None);
        h.frames(&mut app, 3).unwrap();
        h.step(&mut app, &Step::Type("blaster".into())).unwrap();
        for (scope, shot, path) in [(LibraryScope::Scenario, "scenario", "objects\\test\\blaster"), (LibraryScope::Everything, "everything", "blaster")] {
            app.show_library(Some(scope));
            let [w, height] = size;
            h.screenshot(&mut app, 6, &dir().join(format!("path-namesakes-{shot}-{w}x{height}.png"))).unwrap();
            for class in ["weap", "itmc"] {
                let id = format!("##lib-here-tag:{class}:{path}");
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
        h.frames(&mut app, 1).unwrap();
        app.open_page("games").unwrap();
        h.frames(&mut app, 4).unwrap();
        for (scope, shot) in [(LibraryScope::Everything, "everything"), (LibraryScope::Scenario, "scenario")] {
            app.show_library(Some(scope));
            h.frames(&mut app, 3).unwrap();
            h.step(&mut app, &Step::Click("##library-filter".into(), Button::Left)).unwrap();
            let [w, height] = size;
            h.screenshot(&mut app, 6, &dir().join(format!("library-arrangements-{shot}-{w}x{height}.png"))).unwrap();
            for id in ["###menu-library-by-path", "###menu-library-by-type"] {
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

/// Home is the first tab at the start and beside a level, and closes as any
/// tab does: a middle-click and Cmd+W take it away and leave the level. With
/// no tab left the window is empty, and View > Home brings it back.
#[test]
fn home_is_first_until_it_is_closed_in_each_state() {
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
        // No tag tree: Home says so itself, under Needs you.
        h.scene.find("win:pane-home-library").expect("the Library stands beside every page, Home too");
        h.scene.find("###home-tags-setup").expect("no tag tree: a row under Needs you");
        assert_eq!(app.frame.body_drawn, Some("page:home"));
        app.close_front_page().unwrap();
        snap(&mut h, &mut app, &mut found, "home-closed");
        assert_eq!(app.frame_view()["strip"], serde_json::json!([]));
        assert!(!app.home_open(), "nothing is open");
        assert!(app.close_front_page().is_err());

        // A level open: World in front, Home's tab before it.
        let mut app = opened_level(&t);
        snap(&mut h, &mut app, &mut found, "level-open-tab-behind");
        let (keys, front) = strip(&app);
        assert_eq!(front, "world");
        assert_eq!(keys[1], "world");
        assert_eq!(keys.iter().filter(|k| *k == "home").count(), 1);
        let target = "##document-tabs>###page-home";
        h.scene.find(target).unwrap();
        h.scene.find("##document-tabs>###document-Map").unwrap();
        assert!(!app.home_front());

        // Go > Home: the page comes forward and the level stays open.
        app.dispatch(Action::ShowHome);
        snap(&mut h, &mut app, &mut found, "home-with-a-level-open");
        assert_eq!(strip(&app).1, "home");
        assert!(app.session.is_open());
        let home = h.scene.find(target).unwrap().0;
        let world = h.scene.find("##document-tabs>###document-Map").unwrap().0;
        assert!(home[2] <= world[0], "Home {home:?} precedes World {world:?}");
        h.aim(target).unwrap();
        h.frames(&mut app, 2).unwrap();
        h.button(MouseButton::Middle, true);
        h.frames(&mut app, 1).unwrap();
        h.button(MouseButton::Middle, false);
        h.frames(&mut app, 2).unwrap();
        let gone = |app: &App| app.frame_view()["strip"].as_array().unwrap().iter().all(|p| p["key"] != "home");
        assert!(gone(&app), "middle-click closes Home");
        assert_eq!(app.front_page(), crate::app::shell::Page::World);
        app.dispatch(Action::ShowHome);
        h.frames(&mut app, 2).unwrap();
        assert_eq!(strip(&app).1, "home", "View > Home brings it back, first");
        h.ctx.io_mut().add_key_event(Key::ModCtrl, true);
        h.step(&mut app, &Step::Key(Key::W, 1)).unwrap();
        h.ctx.io_mut().add_key_event(Key::ModCtrl, false);
        h.frames(&mut app, 2).unwrap();
        assert!(gone(&app), "Cmd+W closes Home");
        assert!(app.session.is_open());
        assert_eq!(app.front_page(), crate::app::shell::Page::World);
        assert!(app.close_front_page().unwrap_err().contains("pinned"), "the level is closed by name");
        app.dispatch(Action::ShowHome);
        app.open_page("world").unwrap();
        assert_eq!(strip(&app).1, "world");

        // The level closed: Home, still open behind it, is in front.
        app.dispatch(Action::CloseDoc(Doc::Map));
        if app.pending().is_some() {
            app.resolve(crate::app::Answer::Discard);
        }
        snap(&mut h, &mut app, &mut found, "last-tab-closed");
        assert_eq!(strip(&app).1, "home");
        app.close_front_page().unwrap();
        assert!(!app.home_open(), "nothing is open");
    }
    drop(turn);
    found.done();
}

/// Scrolls `page` until `target` is in the window it is in, as the wheel does.
fn into_sight(h: &mut Headless, app: &mut App, page: &str, target: &str) {
    for _ in 0..40 {
        let ([_, a, _, b], _) = h.scene.find(target).unwrap();
        let held = h.scene.items.iter().find(|i| i.label.ends_with(target)).unwrap().window.clone();
        let [_, top, _, foot] = h.scene.windows.iter().find(|w| w.name == held).unwrap().inner;
        if a >= top && b <= foot {
            return;
        }
        h.step(app, &Step::Move(format!("win:{page}"))).unwrap();
        h.step(app, &Step::Wheel(if a < top { 1.0 } else { -1.0 })).unwrap();
    }
    panic!("{target} never came into sight");
}

/// The same Home at both widths, with and without a conversion failure.
/// The repair button must leave any old search behind and show the cause.
/// With no disc the page asks for one, with the repair beside it.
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
        // The words of a row are a button too, and so is its other answer.
        let repairs = |h: &Headless| {
            let rows = h.scene.items.iter().filter(|i| i.label.contains("###home-attention-"));
            rows.filter(|i| !i.label.ends_with("-go") && !i.label.ends_with("-other")).count()
        };
        assert_eq!(repairs(&h), 0);
        h.scene.find("##start-disc").expect("nothing to open: the page asks for the disc");
        assert!(h.scene.find("###home-tags-setup").is_err(), "it asks once");
        crate::app::home_attention::failed_import_fixture(&mut app);
        app.imports.query = "old search".into();
        snap(&mut h, &mut app, &mut found, "home-failed-import");
        assert_eq!(repairs(&h), 1);
        h.scene.find("##start-disc").expect("there is still no disc");
        let target = "###home-attention-0";
        assert!(h.scene.find(target).is_ok());
        // With the Library beside it a narrow Home has the column under its
        // middle, and it is scrolled to.
        into_sight(&mut h, &mut app, "home-page", target);
        h.step(&mut app, &Step::Click(target.into(), Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert!(app.imports_visible());
        assert_eq!(h1_store::key::Game::all()[app.imports.tab].dir(), "halo3");
        assert_eq!(app.imports.picked.as_deref(), Some("010_jungle"));
        assert_eq!(app.imports.show, crate::app::games::Show::Needs);
        assert!(app.imports.query.is_empty());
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
        h.scene.find("###home-conversions").expect("a row of what can be brought in");
        let cards: Vec<_> = h.scene.items.iter().filter(|i| i.label.contains("###home-was-")).collect();
        assert_eq!(cards.len(), 1, "{cards:?}");
        assert!(cards[0].label.ends_with("|ascension"));
        let page = h.scene.find("win:screen-home").unwrap().0;
        for id in ["###get-started-open", "###home-new-sound", "###start-devices", "###workspace-resume", "###start-shown"] {
            let at = h.scene.find(id).unwrap().0;
            assert!(at[1] >= page[1] && at[3] <= page[3], "{id} {at:?} outside {page:?}");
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
        let target = "###home-conversions";
        h.scene.find(target).unwrap();
        assert_eq!(app.conversion_sources().map(source_id).collect::<Vec<_>>(), ids[1..3]);
        assert!(app.session.is_open());
        h.step(&mut app, &Step::Click(target.into(), Button::Left)).unwrap();
        snap(&mut h, &mut app, &mut found, "games-from-home");
        assert_eq!(strip(&app).1, "games");
        let rows = app.games_rows();
        assert_eq!(app.games_picked(&rows).map(|r| &r.id), Some(&ids[1]), "the first that can be converted");
        for id in &ids {
            h.scene.find(&format!("##games-row-{id}")).unwrap();
        }
        assert!(app.session.is_open() && app.content_progress().is_none());
    }
    found.done();
}

/// Whether the Library is a pane of page `screen`, and where it ends.
fn library_of(h: &Headless, screen: &str) -> Option<f32> {
    h.scene.find(&format!("win:###pane-{screen}-library")).ok().map(|r| r.0[2])
}

/// The Library is one pane, whatever page is in front: beside the World, a
/// tag's tab and the tag tools from the start, and beside Home, Games and
/// Devices while it is asked for there. Closing it gives the page the room
/// back. With no tag store it says so. The front page never changes by it.
#[test]
fn the_library_is_one_pane_beside_every_page() {
    use crate::app::frame::LibraryScope;
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("sidebar-beside");
    let mut found = Findings::default();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };

        // Nothing open, no tag store: Home with the whole width. Shown, the
        // Library stands beside it and says so.
        let mut bare = App::new();
        bare.set_data_root(t.0.join("bare"));
        bare.load_session_snapshot();
        let home = crate::app::shell::Page::Link(crate::app::shell::LinkPage::Home);
        snap(&mut h, &mut bare, &mut found, "nothing-open-no-store");
        assert_eq!(bare.front_page(), home);
        assert_eq!(library_of(&h, "home"), None);
        let whole = h.scene.find("win:screen-home").unwrap().0[0];
        bare.show_library(None);
        snap(&mut h, &mut bare, &mut found, "nothing-open-beside-home");
        assert!(library_of(&h, "home").is_some() && h.scene.find("win:screen-home").unwrap().0[0] > whole);
        assert_eq!(bare.front_page(), home);
        bare.close_library();
        snap(&mut h, &mut bare, &mut found, "nothing-open-closed");
        assert_eq!((library_of(&h, "home"), h.scene.find("win:screen-home").unwrap().0[0]), (None, whole));

        let mut app = opened_level(&t);
        app.show_library(Some(LibraryScope::Scenario));
        let front = app.front_page();
        snap(&mut h, &mut app, &mut found, "beside-world");
        assert_eq!(app.front_page(), front, "showing the Library changes no page");
        assert!(library_of(&h, "world").is_some() && h.scene.find("win:screen-world").is_ok());

        // Every level's tags.
        app.show_library(Some(LibraryScope::Everything));
        snap(&mut h, &mut app, &mut found, "everything-scope");
        assert!(!h.studio.library.shown().is_empty(), "the tree lists the store");

        app.dispatch(Action::OpenDoc(Doc::Tag(crate::app::shell_tests::kit_id())));
        app.show_library(None);
        snap(&mut h, &mut app, &mut found, "beside-a-tag-tab");
        assert!(library_of(&h, "tag").is_some());

        // Home, Games and Devices have the whole width until it is asked for.
        app.dispatch(Action::ShowHome);
        snap(&mut h, &mut app, &mut found, "app-home");
        assert_eq!(library_of(&h, "home"), None);
        for key in ["games", "devices"] {
            app.open_page(key).unwrap();
            snap(&mut h, &mut app, &mut found, &format!("app-{key}"));
            let left = |h: &Headless| h.scene.find(&format!("win:screen-{key}")).unwrap().0[0];
            assert_eq!(library_of(&h, key), None, "{key} is without it");
            let whole = left(&h);
            // Devices has a pane of its own at the left: the Library comes in
            // that place, in front of it, so the page starts past a pane
            // before and after.
            let own = |h: &Headless| h.scene.find(&format!("win:###pane-{key}-{key}")).is_ok();
            let had = own(&h);
            assert_eq!(had, key == "devices", "{key}");
            app.show_library(None);
            snap(&mut h, &mut app, &mut found, &format!("beside-{key}"));
            let end = library_of(&h, key).unwrap_or_else(|| panic!("shown beside {key}"));
            assert!(left(&h) >= end - 0.5 && (had || left(&h) > whole), "{key} starts where the Library ends");
            assert!(!own(&h), "{key}: the Library is in front");
            assert!(app.library_open() && app.frame.panes.rect("library").is_some());
            app.close_library();
            snap(&mut h, &mut app, &mut found, &format!("closed-{key}"));
            assert_eq!((library_of(&h, key), left(&h), own(&h)), (None, whole, had));
        }

        // A tag tool starts with it, and closed there it stays closed there.
        app.open_page("strings").unwrap();
        snap(&mut h, &mut app, &mut found, "beside-strings");
        assert!(app.library_open(), "Strings opens tags");
        app.close_library();
        h.frames(&mut app, 2).unwrap();
        assert!(!app.library_open());
        app.open_page("world").unwrap();
        snap(&mut h, &mut app, &mut found, "world-again");
        assert!(library_of(&h, "world").is_some(), "the World keeps its own");
    }
    drop(turn);
    found.done();
}

/// Cmd+L shows the Library, switches between search and page keys, and
/// leaves closing to the pane's title. Cmd+W closes pages, never the pane.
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
        h.frames(&mut app, 3).unwrap();
        app.close_library();
        h.frames(&mut app, 3).unwrap();
        snap(&mut h, &mut app, &mut found, "cmd-l-hidden");
        assert!(!app.library_open());

        let cmd_l = |h: &mut Headless, app: &mut App| {
            h.ctx.io_mut().add_key_event(Key::ModCtrl, true);
            h.step(app, &Step::Key(Key::L, 1)).unwrap();
            h.ctx.io_mut().add_key_event(Key::ModCtrl, false);
            h.frames(app, 3).unwrap();
        };
        let page = app.front_page();
        cmd_l(&mut h, &mut app);
        assert!(app.library_open() && app.frame.library.inside);
        assert!(!app.frame.library.focus, "the search took the ask");
        snap(&mut h, &mut app, &mut found, "cmd-l-shown-search-focused");
        h.step(&mut app, &Step::Type("blaster".into())).unwrap();
        h.scene.find("##library-text-here-clear").expect("Cmd+L sends typing into the Everything search");

        // Back to the page, then back to the search, without moving the page.
        cmd_l(&mut h, &mut app);
        assert!(app.library_open() && !app.frame.library.inside);
        assert_eq!(app.front_page(), page);
        cmd_l(&mut h, &mut app);
        assert!(app.library_open() && app.frame.library.inside);
        cmd_l(&mut h, &mut app);
        assert!(!app.frame.library.inside);

        h.step(&mut app, &Step::Click("##library-text-here".into(), Button::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert!(app.frame.library.inside, "a click in the pane gives it the keyboard");
        h.step(&mut app, &Step::Click("###library-scope".into(), Button::Left)).unwrap();
        h.step(&mut app, &Step::Click("###menu-library-scope-3".into(), Button::Left)).unwrap();
        assert_eq!(app.library_scope(), LibraryScope::Scenario);
        h.step(&mut app, &Step::Click("##library-text-here-clear".into(), Button::Left)).unwrap();
        assert!(h.scene.find("##library-text-here-clear").is_err(), "the search is empty");
        h.ctx.io_mut().add_key_event(Key::ModCtrl, true);
        h.step(&mut app, &Step::Key(Key::F, 1)).unwrap();
        h.ctx.io_mut().add_key_event(Key::ModCtrl, false);
        h.frames(&mut app, 2).unwrap();
        h.step(&mut app, &Step::Type("test".into())).unwrap();
        h.scene.find("##library-text-here-clear").expect("Cmd+F in the level's scope reaches the search");
        cmd_l(&mut h, &mut app);
        assert!(app.library_open() && !app.frame.library.inside);
        assert_eq!(app.front_page(), page);

        // Cmd+W closes pages, never the pane.
        app.show_library(None);
        let _ = app.close_front_page();
        assert!(app.library_open());
    }
    drop(turn);
    found.done();
}

/// The native shortcut opens New on both Home and World. A click on a
/// specific item opens its dialog directly.
#[test]
fn the_menus_new_key_on_home_opens_the_new_list() {
    use dear_imgui_rs::Key;
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("sidebar-menu-key");
    let Some(mut h) = super::gate::renderer(SIZES[0], 1.0) else { return };
    let mut app = opened_level(&t);
    h.frames(&mut app, 2).unwrap();
    app.dispatch(Action::ShowHome);
    h.frames(&mut app, 3).unwrap();
    assert!(app.home_front());

    for (world, key) in [(false, true), (false, false), (true, true)] {
        if world {
            app.open_page("world").unwrap();
            h.frames(&mut app, 3).unwrap();
        }
        let front = app.front_page();
        h.pick_menu_item(&app, "new-map", key);
        h.frames(&mut app, 3).unwrap();
        h.scene.find("##new-map-name").expect("Home and World share New");
        assert_eq!(app.dialogs.new_map.as_ref().unwrap().route, 0);
        assert!(h.scene.find("###menu-new-map").is_err(), "no second choice list");
        h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert!(app.dialogs.new_map.is_none());
        assert_eq!(app.front_page(), front);
    }
}
