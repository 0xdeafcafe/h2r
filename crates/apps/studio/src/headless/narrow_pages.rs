//! The pages a design review found cut or crowded in a narrow window
//! (docs/apps/studio/ui-quality-gate.md, "Narrow pages"), drawn headless
//! at 900x640 and 1280x800 with the gate's geometry, text and control
//! checks, each scoped to the page's own windows: Captures' library, Changes, UI
//! Screens with a screen picked, the World's Sky, and the document strip
//! with every link page open. One PNG each in `<temp>/studio-frame-shots/`.
use super::*;
use crate::app::level_tab::LevelTab;
use crate::app::shell::{LinkPage, Scope};
use crate::ToolKind;
use crate::app::{Action, App, Pick};

/// The window sizes (points) each page is drawn at.
const SIZES: [[f32; 2]; 2] = [[900.0, 640.0], [1280.0, 800.0]];

/// Draw `app` and fail on any finding in a window whose name holds one of
/// `windows`: overlaps, cut or out-of-reach widgets, a child past its
/// panel, a widget squeezed under the minimum, a label wider than its
/// widget, or a control not of its kind. `also` looks at the drawn frame
/// first: the text check's measuring frame replaces it.
fn checked(h: &mut Headless, app: &mut App, name: &str, windows: &[&str], also: impl FnOnce(&Headless)) {
    let size = h.size;
    let dir = super::frame_shots::out_dir();
    let _ = std::fs::create_dir_all(&dir);
    checked_to(h, app, &dir.join(format!("narrow-{name}-{}x{}.png", size[0], size[1])), windows, also);
}

/// [`checked`] with its picture written to `path`.
pub(super) fn checked_to(h: &mut Headless, app: &mut App, path: &Path, windows: &[&str], also: impl FnOnce(&Headless)) {
    let size = h.size;
    h.screenshot(app, 6, path).unwrap();
    also(h);
    let mine = |w: &str| windows.iter().any(|n| w.contains(n));
    let (items, scene_windows) = (h.scene.items.clone(), h.scene.windows.clone());
    let mut found: Vec<String> = crate::ui::kit::audit::check(&items, &h.controls).into_iter().filter(|f| mine(f.as_str())).collect();
    let widths = super::gate::text_widths(h, items.iter());
    found.extend(
        crate::layout_check::check(&items, &scene_windows, size)
            .into_iter()
            .chain(crate::layout_check::check_items(&items, &scene_windows))
            .chain(crate::layout_check::check_text(&items, |t| widths.get(t).copied()))
            .filter(|f| mine(f.window.as_str()))
            .map(|f| f.line()),
    );
    assert!(found.is_empty(), "{} at {size:?}: {found:#?}", path.display());
}

/// Captures at 900 keeps its search in the tool bar, and what the bar has
/// no room for is in its menu.
#[test]
fn captures_fits_its_kinds_order_and_search_when_narrow() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("narrow-captures");
    let root = t.0.join("data");
    std::fs::create_dir_all(root.join("films")).unwrap();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let mut app = App::new();
        app.set_data_root(root.clone());
        app.films.rescan_now(&root);
        app.dispatch(Action::OpenFilms);
        checked(&mut h, &mut app, "captures", &["captures"], |_| {});
    }
    drop(turn);
}

/// Changes at 900 keeps its search in the tool bar, and what the bar has no
/// room for is in its menu.
#[test]
fn changes_fits_its_views_tools_and_search_when_narrow() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let t = crate::app::graph::tests::Temp::new(&format!("narrow-changes-{}", size[0]));
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let mut app = super::package_shots::changes_app(&t);
        app.open_page("packages").unwrap();
        checked(&mut h, &mut app, "changes", &["changes"], |_| {});
    }
    drop(turn);
}

/// UI screens with one picked: its pictures, its list and its Properties
/// keep to their panes.
#[test]
fn ui_screens_keeps_its_pictures_and_its_properties_in_their_panes() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let (screen, states) = crate::app::UiScreens::tree().into_iter().next().expect("a native screen");
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let mut app = App::new();
        app.dispatch(Action::SetTool(ToolKind::UiScreens));
        app.set_scope(Scope::Engine);
        app.dispatch(Action::UiPick(Pick::Native { screen: screen.into(), state: states[0].clone() }));
        checked(&mut h, &mut app, "ui-screens", &["screen-menus", "pane-menus"], |h| {
            assert!(h.scene.find("win:screen-menus").is_ok());
        });
    }
    drop(turn);
}

/// The Sky tool's pane keeps its day, its clock and its bands inside its
/// width, so nothing runs under the scrollbar (the review's finding 5).
#[test]
fn the_sky_keeps_its_rows_off_the_scrollbar() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("narrow-sky");
    super::tests::browser_tree(&t.0.join("data"));
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let (mut app, _, _) = crate::app::tag_tests::opened_with_registry(
            &t.0,
            crate::app::tag_tests::map(),
            crate::app::shell_tests::registry(),
        );
        app.choose_level_tab(LevelTab::Environment);
        checked(&mut h, &mut app, "sky", &["pane-world-sky"], |_| {});
    }
    drop(turn);
}

/// With every link page open some tabs have no room on the strip. Each one
/// on it keeps its word as its name, and Open documents lists them all.
#[test]
fn every_open_page_is_named_on_the_strip_or_in_its_list() {
    use crate::script::{Button, Step};
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::app::shell_tests::Temp::new("narrow-strip");
    super::tests::browser_tree(&t.0.join("data"));
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let (mut app, _, _) = crate::app::tag_tests::opened_with_registry(
            &t.0,
            crate::app::tag_tests::map(),
            crate::app::shell_tests::registry(),
        );
        for link in LinkPage::ALL {
            app.dispatch(Action::OpenPage(link.key().into()));
        }
        // The running game's pages are one tab, on the last one opened.
        let open = |link: &LinkPage| !link.of_the_game() || *link == LinkPage::Objects;
        // The menus, the HUDs and their words are one tab, by one name.
        let name = |link: LinkPage| {
            let page = crate::app::shell::Page::Link(link);
            if app.of_menus(page) { "Menus and HUD".to_owned() } else { app.page_title(page) }
        };
        let names: Vec<_> = LinkPage::ALL.into_iter().filter(open).map(|link| (link, name(link))).collect();
        checked(&mut h, &mut app, "strip", &["##document-tabs"], |h| {
            for (link, name) in &names {
                let id = format!("###page-{}", link.key());
                if let Some(tab) = h.scene.items.iter().find(|i| i.window.contains("##document-tabs") && i.label.ends_with(&id)) {
                    assert!(tab.label.contains(name), "{size:?}: {name} is not named on its tab: {}", tab.label);
                }
            }
        });
        // The text check drew a frame of words alone.
        h.frames(&mut app, 1).unwrap();
        h.step(&mut app, &Step::Click("##document-overflow".into(), Button::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        let rows = |h: &Headless| -> Vec<String> { h.scene.items.iter().map(|i| i.label.clone()).filter(|l| l.contains("###menu-page-")).collect() };
        let mut listed = rows(&h);
        // In a low window the list scrolls.
        let row = listed.first().expect("the list is open").clone();
        h.step(&mut app, &Step::Hover(row)).unwrap();
        h.step(&mut app, &Step::Wheel(-100.0)).unwrap();
        listed.extend(rows(&h));
        for (link, name) in &names {
            let id = format!("###menu-page-{}", link.key());
            assert!(listed.iter().any(|l| l.ends_with(&id) && l.contains(name)), "{size:?}: {name} is not in the list: {listed:?}");
        }
    }
    drop(turn);
}
