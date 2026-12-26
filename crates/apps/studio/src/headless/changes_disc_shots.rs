//! The Changes page's Against disc tab (docs/apps/studio/changes-page.md)
//! as pictures, at 1440x900 and 1100x760, in `<temp>/studio-package-shots/`:
//! `changes-disc-<w>.png` (every map, a field that differs),
//! `changes-disc-skipped-<w>.png` (a map whose value the guard refused) and
//! `changes-disc-empty-<w>.png` (a package that changes nothing).
use super::package_shots::{SIZES, changes_app, click, shots};
use super::*;
use crate::app::patch_store::SCRATCH;
use crate::ui::changes_page;

#[test]
fn the_changes_page_against_disc_lists_maps_values_and_skips() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let w = size[0];
        let t = crate::app::graph::tests::Temp::new(&format!("changes-disc-{w}"));
        let mut app = changes_app(&t);
        changes_page::reset();
        app.frame.world_beside = Some(false);
        app.open_page("packages").unwrap();
        h.frames(&mut app, 4).unwrap();
        changes_page::show(SCRATCH);
        h.frames(&mut app, 3).unwrap();
        click(&mut h, &mut app, "###changes-tabs-2");
        changes_page::pick_disc_map("lockout");
        h.screenshot(&mut app, 4, &shots().join(format!("changes-disc-{w}.png"))).unwrap();
        let says = |h: &Headless, text: &str| h.controls.iter().any(|c| c.label.contains(text));
        assert!(h.scene.items.iter().any(|i| i.label.contains("##disc-map")), "{w}: the maps are listed");
        assert!(says(&h, "2 maps changed"), "{w}: lockout and midship take the change");
        // The campaign maps hold 6.0, so the change made for 8.0 skips them.
        changes_page::pick_disc_map("05a");
        h.screenshot(&mut app, 4, &shots().join(format!("changes-disc-skipped-{w}.png"))).unwrap();
        assert!(says(&h, "p-0001: was 6"), "{w}: why 05a skips it");
        changes_page::show("lockout-night");
        h.screenshot(&mut app, 4, &shots().join(format!("changes-disc-empty-{w}.png"))).unwrap();
        assert!(!h.scene.items.iter().any(|i| i.label.contains("##disc-map")), "{w}: nothing to list");
        changes_page::reset();
    }
}
