//! The World strip's **Launch round** dialog (docs/apps/studio/editor-play.md,
//! "Walk here and Launch") as pictures, at 1440x900 and 1100x760, in
//! `<temp>/studio-package-shots/`: `launch-forge-<w>.png` (the open map
//! variant's Forge row, no bots) and `launch-bots-<w>.png` (three bots, with
//! their difficulty).
use super::package_shots::{SIZES, click, shots};
use super::*;
use crate::app::forge_variants::{Open, Origin, tests::doc};
use crate::app::{Action, App};
use crate::play::pair::Request;
use crate::play::testing::Temp;

#[test]
fn the_launch_dialog_offers_forge_in_the_open_variant_and_bots() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let w = size[0];
        let t = Temp::new(&format!("launch-shots-{w}"));
        // A combo reports no label of its own: name it to the probe.
        crate::probe::want(vec!["Difficulty##bots".to_owned()]);
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(t.map("example")));
        h.frames(&mut app, 12).unwrap();
        let mut variant = doc("Castle");
        variant.base.map = app.loaded_map().expect("the example map is loaded").into();
        app.forge_variants.open = Some(Open::new("castle", Origin::Store, variant));

        click(&mut h, &mut app, "###launch-level");
        h.screenshot(&mut app, 4, &shots().join(format!("launch-forge-{w}.png"))).unwrap();
        let row = |h: &Headless| h.scene.items.iter().any(|i| i.label.contains("##launch-forge"));
        assert!(row(&h), "{w}: the dialog has the Forge row");

        app.pairing.requests.push(Request::Bots(boot::editor_bots::Request::new(3, Default::default()).ok()));
        h.screenshot(&mut app, 4, &shots().join(format!("launch-bots-{w}.png"))).unwrap();
        assert!(h.scene.items.iter().any(|i| i.label.contains("Difficulty##bots")), "{w}: bots have a difficulty");
    }
}
