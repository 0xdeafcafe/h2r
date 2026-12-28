use crate::app::changes_disc::CoverageNote;
use crate::app::changes_rows::RowKey;
use crate::app::graph::tests::Temp;
use crate::app::patch_store::tests::guarded;
use crate::app::{Action, App};
use crate::headless::package_shots::changes_app;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};
use crate::ui::kit::audit::Kind;
use content::package::Maps;

fn click(h: &mut Headless, app: &mut App, target: &str) {
    h.step(app, &Step::Click(target.into(), Button::Left))
        .unwrap();
    h.frames(app, 3).unwrap();
}

fn says(h: &Headless, prefix: &str) -> bool {
    h.controls.iter().any(|item| {
        item.kind == Kind::Readout
            && item.window.contains("changes-side")
            && item.shown.starts_with(prefix)
    })
}

#[test]
fn selected_change_level_results_fold_and_follow_the_change_switch() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("selected-change-levels");
    let mut app = changes_app(&t);
    app.patches_write("br", &[guarded("p-0001", Maps::default())])
        .unwrap();
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    app.dispatch(Action::OpenAsset {
        asset: "package:br".into(),
        map: None,
    });
    h.frames(&mut app, 4).unwrap();
    let key = RowKey::Patch("p-0001".into());
    app.changes_page.pick(Some(key.clone()));
    h.frames(&mut app, 3).unwrap();

    assert!(says(&h, "Skipped · Original value differs"));
    click(&mut h, &mut app, "changes-side>##changes-skips");
    assert!(!says(&h, "Skipped"));
    click(&mut h, &mut app, "changes-side>##changes-skips");
    assert!(says(&h, "Skipped"));

    click(&mut h, &mut app, "changes-side>##changes-turn-row");
    assert!(!app.patches_read("br").unwrap()[0].on);
    assert_eq!(app.changes_page.lead(), Some(&key));
    let disc = app.changes_disc();
    let coverage = disc.as_ref().as_ref().unwrap().coverage(&key).unwrap();
    assert_eq!(coverage.note, Some(CoverageNote::Off));
    assert!(!says(&h, "Skipped"));
    assert!(!says(&h, "In the game"));
    assert!(h.scene.items.iter().any(
        |item| item.label.starts_with("Turn on") && item.label.ends_with("##changes-turn-row")
    ));
}
