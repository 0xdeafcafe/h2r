//! The package chip, its menu and the Save receipt's **Applies to** as
//! pictures (docs/apps/studio/frame.md, "The package chip"), at 1440x900
//! and 1100x760, one PNG each in `<temp>/studio-package-shots/`:
//! `chip-<w>.png`, `chip-menu-<w>.png`, `receipt-<w>.png`,
//! `receipt-reach-<w>.png`.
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
        assert!(h.scene.items.iter().any(|i| i.label.contains("Saved 3 changes to Reach BR")), "{w}: the receipt names the package");
        let words = h.studio.tags.drawn.chip.clone().expect("the chip").1;
        assert_eq!(words, "Package: Reach BR", "{w}: the head's chip names the package alone");
        h.screenshot(&mut app, 4, &shots().join(format!("receipt-{w}.png"))).unwrap();
        click(&mut h, &mut app, "###tag-receipt-reach");
        assert!(h.scene.find("tag-reach-all").is_ok(), "{w}: every map is offered");
        h.screenshot(&mut app, 4, &shots().join(format!("receipt-reach-{w}.png"))).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
