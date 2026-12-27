//! The Changes screen (docs/apps/studio/design/changes.md) as pictures, at
//! 1440x900 and 1100x760, in `<temp>/studio-package-shots/`:
//! `changes-<w>.png` (the list, a change picked), `changes-many-<w>.png` (two, and
//! the question of where they go), `changes-levels-<w>.png` (a level that
//! skips a change), `changes-empty-<w>.png` (nothing saved yet) and
//! `changes-history-<w>.png` (what a save did).
use super::package_shots::{SIZES, changes_app, click, shots};
use super::*;
use crate::app::changes_rows::RowKey;
use crate::app::changes_view::View;
use crate::app::patch_store::SCRATCH;

#[test]
fn the_changes_screen_and_its_three_views() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let w = size[0];
        let t = crate::app::graph::tests::Temp::new(&format!("changes-screen-{w}"));
        let mut app = changes_app(&t);
        let shot = |h: &mut Headless, app: &mut App, name: &str| h.screenshot(app, 5, &shots().join(format!("{name}-{w}.png"))).unwrap();
        app.open_page("packages").unwrap();
        h.frames(&mut app, 4).unwrap();
        app.changes_show(SCRATCH).unwrap();
        app.changes_page.list = true;
        app.changes_page.pick(Some(RowKey::Patch("p-0001".into())));
        shot(&mut h, &mut app, "changes");
        for part in ["changes-table>##changes-row-p-0001-0", "changes-table>##changes-row-p-0002-0", "changes-packs>##changes-pack-br", "pane-changes-properties"] {
            let found = if part.contains('>') { h.scene.find(part) } else { h.scene.find(&format!("win:{part}")) };
            assert!(found.is_ok(), "{w}: {part}");
        }
        app.changes_page.pick_also(RowKey::Patch("p-0002".into()));
        h.frames(&mut app, 3).unwrap();
        click(&mut h, &mut app, "tools-changes>##changes-move-to");
        shot(&mut h, &mut app, "changes-many");
        click(&mut h, &mut app, "##changes-move-cancel");
        app.changes_page.view = View::Levels;
        // The campaign's levels hold 6.0, so the change made for 8.0 skips them.
        app.changes_page.find = "05a".into();
        shot(&mut h, &mut app, "changes-levels");
        assert!(h.scene.find("changes-levels>##changes-level-05a-0").is_ok(), "{w}: what 05a skips");
        app.changes_page.find.clear();
        app.changes_page.view = View::Changes;
        app.changes_show("lockout-night").unwrap();
        shot(&mut h, &mut app, "changes-empty");
        assert!(h.scene.find("##changes-save-here").is_ok(), "{w}: an empty package can be saved to");
        app.changes_show(SCRATCH).unwrap();
        app.changes_page.view = View::History;
        shot(&mut h, &mut app, "changes-history");
        assert!(h.scene.find("win:pane-changes-did").is_ok(), "{w}: what the newest save did");
    }
}
