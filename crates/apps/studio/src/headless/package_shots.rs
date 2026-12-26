//! The package chip, its menu, the Save receipt's **Applies to**
//! (docs/apps/studio/frame.md, "The package chip") and the Changes page's
//! Now tab with ticked rows and the Move dialog
//! (docs/apps/studio/changes-page.md) as pictures, at 1440x900 and
//! 1100x760, one PNG each in `<temp>/studio-package-shots/`:
//! `chip-<w>.png`, `chip-menu-<w>.png`, `receipt-<w>.png`,
//! `receipt-reach-<w>.png`, `changes-now-<w>.png`, `changes-move-<w>.png`,
//! `changes-moved-<w>.png`.
use super::*;
use crate::app::frame::{Link, Scope};
use crate::app::tag_changes::SaveReceipt;
use crate::app::{Action, App, Doc, TagAction, TagWrite};
use crate::script::{Button, Step};

/// The two window sizes every shot is taken at.
pub(super) const SIZES: [[f32; 2]; 2] = [[1440.0, 900.0], [1100.0, 760.0]];

pub(super) fn shots() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("studio-package-shots");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("h2studio-package-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(super) fn click(h: &mut Headless, app: &mut App, target: &str) {
    h.step(app, &Step::Click(target.into(), Button::Left)).unwrap();
    h.frames(app, 3).unwrap();
}

/// The fixtures' weapon page in front, with an unsaved change, and three
/// packages besides Unsorted, `reach-br` the working one.
fn weapon_app(dir: &std::path::Path) -> App {
    let (app, ..) = crate::app::tag_tests::app(dir);
    let data = app.data_root();
    for (id, name) in [("lockout-night", "Lockout night"), ("ui-tweaks", "UI tweaks"), ("reach-br", "Reach BR")] {
        crate::app::package_doc::new(&data, id, name).unwrap();
    }
    crate::app::package_doc::set(&data, "reach-br", "credit.release", &serde_json::json!("2")).unwrap();
    crate::app::package_doc::edit_target(&data, Some("reach-br"), false).unwrap();
    app.packages_changed();
    app
}

fn open_weapon(h: &mut Headless, app: &mut App) {
    app.frame.world_beside = Some(false);
    let id = crate::app::tag_tests::weap_id();
    let address = app.tag_address(id).expect("the weapon");
    app.frame.chain.restore(None);
    app.frame.chain.hop(Link { address, lens: "primary".into(), selection: None, scope: Scope::Level("example".into()) });
    h.frames(app, 2).unwrap();
    if app.front_doc() != Some(Doc::Tag(id)) {
        app.dispatch(Action::OpenDoc(Doc::Tag(id)));
    }
    h.frames(app, 4).unwrap();
}

/// The label of the item whose ID is `id`, as drawn last frame.
pub(super) fn label_of(h: &Headless, id: &str) -> String {
    h.scene.items.iter().find(|i| i.label.ends_with(id)).map(|i| i.label.clone()).unwrap_or_else(|| panic!("no item {id}"))
}

fn dirty(app: &mut App) {
    app.dispatch(Action::Tag(TagAction::Write(TagWrite {
        tag: crate::app::tag_tests::weap_id(),
        address: crate::app::tag_tests::WEAP,
        bytes: 3.0f32.to_le_bytes().to_vec(),
        label: "speed".into(),
        merge: None,
    })));
    app.dispatch(Action::Tag(TagAction::Seal));
}

#[test]
fn the_package_chip_and_its_menu_at_both_sizes() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let w = size[0];
        let dir = temp(&format!("chip-{w}"));
        let mut app = weapon_app(&dir);
        h.frames(&mut app, 4).unwrap();
        open_weapon(&mut h, &mut app);
        dirty(&mut app);
        h.frames(&mut app, 3).unwrap();
        let chip = label_of(&h, "###bar-writes");
        assert!(chip.starts_with("Package: Reach BR \u{b7} 0"), "{w}: {chip}");
        assert!(chip.contains("1 unsaved"), "{w}: the unsaved count: {chip}");
        h.screenshot(&mut app, 4, &shots().join(format!("chip-{w}.png"))).unwrap();

        click(&mut h, &mut app, "###bar-writes");
        for id in ["writes-reach-br", "writes-scratch", "writes-lockout-night", "writes-all", "writes-new", "writes-save-to", "writes-changes"] {
            assert!(h.scene.find(id).is_ok(), "{w}: the menu has {id}");
        }
        click(&mut h, &mut app, "writes-save-to");
        assert!(h.scene.find("writes-save-to-lockout-night").is_ok(), "{w}: Save to lists the other packages");
        h.screenshot(&mut app, 4, &shots().join(format!("chip-menu-{w}.png"))).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn the_save_receipt_says_where_the_save_applies() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let w = size[0];
        let dir = temp(&format!("receipt-{w}"));
        let mut app = weapon_app(&dir);
        h.frames(&mut app, 4).unwrap();
        open_weapon(&mut h, &mut app);
        app.set_save_receipt(SaveReceipt { package: "reach-br".into(), reach: "example only".into(), applied: 3, ..SaveReceipt::default() });
        h.frames(&mut app, 3).unwrap();
        let reach = label_of(&h, "###tag-receipt-reach");
        assert!(reach.starts_with("Applies to: this map (example)"), "{w}: {reach}");
        // The receipt's lines are text, not items: it names the package as
        // `App::package_name` does (`receipt_lines`' own test).
        assert_eq!(app.package_name("reach-br"), "Reach BR", "{w}: the receipt names the package");
        let words = h.studio.tags.drawn.chip.clone().expect("the chip").1;
        assert_eq!(words, "Package: Reach BR · example only", "{w}: the head's chip names the package and reach");
        h.screenshot(&mut app, 4, &shots().join(format!("receipt-{w}.png"))).unwrap();
        click(&mut h, &mut app, "###tag-receipt-reach");
        assert!(h.scene.find("tag-reach-all").is_ok(), "{w}: every map is offered");
        h.screenshot(&mut app, 4, &shots().join(format!("receipt-reach-{w}.png"))).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn the_tag_package_chip_keeps_map_scope_when_the_package_is_long() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut labels = Vec::new();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let w = size[0];
        let dir = temp(&format!("tag-scope-{w}"));
        let (mut app, ..) = crate::app::tag_tests::app(&dir);
        open_weapon(&mut h, &mut app);
        h.screenshot(&mut app, 4, &shots().join(format!("tag-scope-{w}.png"))).unwrap();
        let unsorted = h.studio.tags.drawn.chip.as_ref().map(|(_, label)| label.clone());

        let data = app.data_root();
        let name = "Balance changes for the example map ".repeat(7).trim_end().to_owned();
        crate::app::package_doc::new(&data, "balance", &name).unwrap();
        crate::app::package_doc::edit_target(&data, Some("balance"), false).unwrap();
        app.packages_changed();
        h.screenshot(&mut app, 4, &shots().join(format!("tag-scope-long-package-{w}.png"))).unwrap();
        let long = h.studio.tags.drawn.chip.as_ref().map(|(_, label)| label.clone());
        labels.push((w, unsorted, long));
        let _ = std::fs::remove_dir_all(&dir);
    }
    for (w, unsorted, long) in labels {
        assert_eq!(unsorted.as_deref(), Some("Package: Unsorted · example only"), "{w}");
        let long = long.expect("the package chip");
        assert!(long.starts_with("Package: ") && long.contains('…') && long.ends_with(" · example only"), "{w}: {long}");
    }
}


/// An app over the patch store's invented tree: Unsorted holds two
/// patches of one tag and an item, `br` (Reach BR) one; Reach BR is the
/// working package.
pub(super) fn changes_app(t: &crate::app::graph::tests::Temp) -> App {
    use crate::app::patch_store::tests::{guarded, names, tree};
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    tree(&app.tags_root());
    app.start_index();
    app.wait_index();
    let data = app.data_root();
    crate::app::package_doc::new(&data, "br", "Reach BR").unwrap();
    crate::app::package_doc::new(&data, "lockout-night", "Lockout night").unwrap();
    app.patches_write(crate::app::patch_store::SCRATCH, &[guarded("p-0001", content::package::Maps::default()), guarded("p-0002", names(&["lockout"]))]).unwrap();
    app.patches_write("br", &[guarded("p-0001", names(&["midship"]))]).unwrap();
    let dir = data.join("packages").join(crate::app::patch_store::SCRATCH);
    std::fs::create_dir_all(dir.join("rules")).unwrap();
    std::fs::write(dir.join("rules/slayer_pro.rules"), "rules slayer_pro {}\n").unwrap();
    crate::app::package_doc::item_add(&data, crate::app::patch_store::SCRATCH, &serde_json::json!({"kind": "rules", "source": "rules/slayer_pro.rules"}), None).unwrap();
    crate::app::package_doc::edit_target(&data, Some("br"), false).unwrap();
    app.packages_changed();
    app
}

#[test]
fn the_unsorted_release_guidance_at_both_sizes() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut move_buttons = Vec::new();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let w = size[0];
        let t = crate::app::graph::tests::Temp::new(&format!("unsorted-release-{w}"));
        let mut app = changes_app(&t);
        crate::ui::changes_page::reset();
        app.frame.world_beside = Some(false);
        app.open_page("packages").unwrap();
        h.frames(&mut app, 4).unwrap();
        crate::ui::changes_page::show(crate::app::patch_store::SCRATCH);
        h.screenshot(&mut app, 8, &shots().join(format!("unsorted-release-{w}.png"))).unwrap();
        move_buttons.push((w, h.scene.find("###changes-move-to").is_ok()));
        crate::ui::changes_page::reset();
    }
    for (w, drawn) in move_buttons {
        assert!(drawn, "{w}: Now offers the move named in the guidance");
    }
}

#[test]
fn the_changes_panes_use_the_standard_content_inset() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut findings = Vec::new();
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let w = size[0];
        let t = crate::app::graph::tests::Temp::new(&format!("changes-inset-{w}"));
        let mut app = changes_app(&t);
        crate::ui::changes_page::reset();
        app.frame.world_beside = Some(false);
        app.open_page("packages").unwrap();
        h.screenshot(&mut app, 8, &shots().join(format!("changes-inset-{w}.png"))).unwrap();
        for (pane, control, headings) in [
            ("##changes-packages", "##changes-filter", &["Packages"][..]),
            ("##changes-body", "###changes-move-to", &["Unsaved → Reach BR", "In this package"][..]),
        ] {
            let inset = h.scene.find(&format!("win:{pane}")).ok()
                .zip(h.scene.find(control).ok())
                .map(|((pane, _), (control, _))| control[0] - pane[0]);
            if !inset.is_some_and(|x| (x - crate::theme::WINDOW_PADDING[0]).abs() <= 0.5) {
                findings.push(format!("{w}: {control} inset in {pane} is {inset:?}"));
            }
            for heading in headings {
                if !h.controls.iter().any(|c| c.label == *heading && c.window.contains(pane)) {
                    findings.push(format!("{w}: {heading} is absent from {pane}"));
                }
            }
        }
        crate::ui::changes_page::reset();
    }
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn the_changes_page_now_tab_with_ticked_rows_and_the_move_dialog() {
    use crate::app::changes_rows::RowKey;
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let w = size[0];
        let t = crate::app::graph::tests::Temp::new(&format!("changes-page-{w}"));
        let mut app = changes_app(&t);
        h.frames(&mut app, 4).unwrap();
        app.frame.world_beside = Some(false);
        app.frame.chain.restore(None);
        app.frame.chain.hop(Link { address: crate::app::graph::Address::Other { kind: "pkg".into(), rest: "br".into() }, lens: String::new(), selection: None, scope: Scope::Everywhere });
        h.frames(&mut app, 4).unwrap();
        assert!(h.scene.find("##changes-filter").is_ok(), "{w}: the package list's filter");
        // Unsorted shown, its tag open, two rows ticked.
        crate::ui::changes_page::show(crate::app::patch_store::SCRATCH);
        crate::ui::changes_page::tick(&[RowKey::Patch("p-0002".into()), RowKey::Item("rules/slayer_pro.rules".into())], &[crate::app::patch_store::tests::TAG]);
        h.frames(&mut app, 4).unwrap();
        assert!(h.scene.items.iter().any(|i| i.label.contains("##changes-patch")), "{w}: the tag is open");
        h.screenshot(&mut app, 4, &shots().join(format!("changes-now-{w}.png"))).unwrap();
        click(&mut h, &mut app, "###changes-move-to");
        h.frames(&mut app, 3).unwrap();
        assert!(h.scene.items.iter().any(|i| i.label.contains("###move-go")), "{w}: the Move dialog");
        h.screenshot(&mut app, 4, &shots().join(format!("changes-move-{w}.png"))).unwrap();
        click(&mut h, &mut app, "###move-go");
        h.frames(&mut app, 3).unwrap();
        let moved = app.patches_read("br").unwrap();
        assert!(moved.iter().any(|p| p.maps == crate::app::patch_store::tests::names(&["lockout"])), "{w}: the lockout patch moved to Reach BR: {moved:?}");
        assert_eq!(app.patches_read(crate::app::patch_store::SCRATCH).unwrap().len(), 1, "{w}: and left Unsorted");
        h.screenshot(&mut app, 4, &shots().join(format!("changes-moved-{w}.png"))).unwrap();
        crate::ui::changes_page::reset();
    }
}
