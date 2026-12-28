//! A package's own page (docs/apps/studio/design/package.md) in every state,
//! at 1440x900 and 1000x700, each one PNG in `<temp>/studio-package-shots/`:
//! `page-<state>-<w>.png`. What it changes is invented
//! (`ui::past_sample::holds`). Each is checked for what
//! overlaps, is cut or is out of reach.
use super::narrow_pages::checked_to;
use super::package_shots::{changes_app, click, dirty, open_weapon, shots, weapon_app};
use super::*;
use crate::app::changes_view::View;
use crate::app::package_doc::{self, method as m};
use crate::app::past::Holds;
use crate::app::patch_store::tests::guarded;
use crate::app::Action;
use crate::ui::past_sample as sample;
use content::package::Maps;

const SIZES: [[f32; 2]; 2] = [[1440.0, 900.0], [1000.0, 700.0]];
/// The page's own windows.
const PAGE: [&str; 2] = ["screen-package", "pane-package"];
/// The package shown, which saves go to.
const SHOWN: &str = "br";

/// The page of [`SHOWN`], which holds what the sample says it changes.
fn app(t: &crate::app::graph::tests::Temp) -> App {
    let mut app = changes_app(t);
    let holds = sample::holds();
    let patches: Vec<_> = holds
        .iter()
        .filter(|h| h.item.is_none())
        .map(|h| {
            let mut patch = guarded(&h.keys[0].word(), Maps::default());
            patch.label = Some(h.thing.name.clone());
            patch
        })
        .collect();
    app.patches_write(SHOWN, &patches).unwrap();
    let data = app.data_root();
    let dir = data.join("packages").join(SHOWN).join("rules");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("slayer_pro.rules"), "rules slayer_pro {}\n").unwrap();
    package_doc::item_add(&data, SHOWN, &serde_json::json!({"kind": "rules", "source": sample::RULES}), None).unwrap();
    app.packages_changed();
    app.past.holds = Holds::invented(SHOWN, holds);
    app
}

/// Draw the page of `package` at both sizes, after `also`, and look for
/// `parts` on it.
fn state(name: &str, package: &str, parts: &[&str], also: impl Fn(&mut Headless, &mut App)) {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else { return };
        let t = crate::app::graph::tests::Temp::new(&format!("package-page-{name}-{}", size[0]));
        let mut app = app(&t);
        if package != SHOWN {
            app.past.holds = Holds::default();
        }
        app.dispatch(Action::OpenAsset { asset: format!("package:{package}"), map: None });
        h.frames(&mut app, 4).unwrap();
        also(&mut h, &mut app);
        h.frames(&mut app, 3).unwrap();
        look(&mut h, &mut app, name, parts);
    }
}

fn look(h: &mut Headless, app: &mut App, name: &str, parts: &[&str]) {
    let size = h.size;
    let mut down = false;
    for part in parts {
        // In a low window the values are under the picture, a scroll away.
        if h.scene.find(part).is_err() && h.scene.find("###history-compare").is_ok() {
            h.step(app, &Step::Move("###history-compare".into())).unwrap();
            h.step(app, &Step::Wheel(-8.0)).unwrap();
            h.step(app, &Step::Wait(3)).unwrap();
            down = true;
        }
        assert!(h.scene.find(part).is_ok(), "{name} at {size:?}: no {part}");
    }
    if down {
        h.step(app, &Step::Wheel(8.0)).unwrap();
        h.step(app, &Step::Wait(3)).unwrap();
    }
    // Last: its check measures words in a frame of their own, which closes
    // an open dialog.
    checked_to(h, app, &shots().join(format!("page-{name}-{}.png", size[0])), &PAGE, |_| {});
}

/// Pick thing `n` of the sample.
fn pick(h: &mut Headless, app: &mut App, n: usize) {
    let hold = app.past.holds.things()[n].clone();
    app.changes_page.thing = Some(hold.thing.id.clone());
    app.changes_page.pick_set(&hold.keys);
    app.changes_page.sought += 1;
    h.frames(app, 3).unwrap();
}

#[test]
fn what_it_changes_as_cards() {
    state("cards", SHOWN, &["win:changes-cards", "###changes-card-0", "win:pane-package-packages", "win:pane-package-compare"], |_, _| {});
}

#[test]
fn a_level_a_model_a_picture_a_sound_and_a_script_before_and_after() {
    for (name, n) in [("level", 0), ("model", 3), ("values", 4), ("texture", 5), ("menu", 6)] {
        state(name, SHOWN, &["###history-compare", "###history-value-0"], |h, app| pick(h, app, n));
    }
    state("sound", SHOWN, &["###history-value-0"], |h, app| pick(h, app, 7));
    state("script", SHOWN, &["win:history-text"], |h, app| pick(h, app, 8));
}

#[test]
fn several_picked_and_the_question_of_where_they_go() {
    state("move", SHOWN, &["win:###changes-moving", "###changes-moving>##changes-move-ok"], |h, app| {
        for n in [3, 4] {
            let keys = app.past.holds.things()[n].keys.clone();
            app.changes_page.pick_set_also(&keys);
        }
        h.frames(app, 3).unwrap();
        click(h, app, "##changes-move-to");
    });
}

#[test]
fn as_a_list_its_levels_and_what_it_is_made_of() {
    state("list", SHOWN, &["win:changes-table"], |_, app| app.changes_page.list = true);
    state("levels", SHOWN, &["win:changes-levels"], |_, app| app.changes_page.view = View::Levels);
    state("made-of", SHOWN, &["###package-item-0"], |_, app| app.changes_page.view = View::Files);
}

#[test]
fn a_search_an_empty_package_and_one_that_is_off() {
    state("search", SHOWN, &["###changes-card-3"], |_, app| app.changes_page.find = "rifle".into());
    state("empty", "lockout-night", &["##changes-save-here"], |_, _| {});
    state("off", SHOWN, &["###changes-card-0"], |_, app| {
        app.dispatch(Action::PackageCommand { method: m::PACKAGE_ENABLE, params: serde_json::json!({"id": SHOWN, "on": false}) });
    });
}

#[test]
fn what_is_not_saved_stands_over_the_cards() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else { return };
        let t = crate::app::graph::tests::Temp::new(&format!("package-page-unsaved-{}", size[0]));
        let mut app = weapon_app(&t.path("."));
        h.frames(&mut app, 4).unwrap();
        open_weapon(&mut h, &mut app);
        dirty(&mut app);
        app.dispatch(Action::OpenAsset { asset: "package:reach-br".into(), map: None });
        h.frames(&mut app, 4).unwrap();
        look(&mut h, &mut app, "unsaved", &["win:changes-cards"]);
    }
}

#[test]
fn a_package_that_comes_with_the_game_shows_what_it_is_made_of() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else { return };
        let t = crate::app::graph::tests::Temp::new(&format!("package-page-built-in-{}", size[0]));
        let mut app = changes_app(&t);
        let theirs = app.package_set().listed.iter().map(|l| l.id.clone()).find(|id| !app.changes_local(id));
        let Some(theirs) = theirs else { return };
        app.dispatch(Action::OpenAsset { asset: format!("package:{theirs}"), map: None });
        h.frames(&mut app, 4).unwrap();
        look(&mut h, &mut app, "built-in", &["win:package-items"]);
        assert!(h.scene.find("##changes-view-0").is_err(), "it has no changes of its own to list");
    }
}
