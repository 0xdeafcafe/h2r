//! The toolbar's Play menu and what it plays the level as
//! (docs/apps/studio/editor-play.md, "Walk here and Launch") as pictures,
//! at 1440x900 and 1100x760, in `<temp>/studio-package-shots/`:
//! `launch-forge-<w>.png` (the open map variant's Forge row) and
//! `launch-bots-<w>.png` (three bots, and how well they play).
use super::package_shots::{SIZES, click, label_of, shots};
use super::*;
use crate::app::play_way::Way;
use crate::app::forge_variants::{Open, Origin, tests::doc};
use crate::app::{Action, App};
use crate::play::pair::Request;
use crate::play::testing::Temp;
use crate::script::Step;

#[test]
fn the_play_menu_offers_forge_in_the_open_variant_and_the_setup_has_bots() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let w = size[0];
        let t = Temp::new(&format!("launch-shots-{w}"));
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(t.map("example")));
        h.frames(&mut app, 12).unwrap();
        let mut variant = doc("Castle");
        variant.base.map = app.loaded_map().expect("the example map is loaded").into();
        app.forge_variants.open = Some(Open::new("castle", Origin::Store, variant));

        click(&mut h, &mut app, "##bar-play-more");
        h.screenshot(&mut app, 4, &shots().join(format!("launch-forge-{w}.png"))).unwrap();
        assert_eq!(label_of(&h, "###menu-way-forge"), "Forge: Castle###menu-way-forge", "{w}");
        h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();

        // A round is played as a game type, so its box stands beside Play.
        app.set_play_way(Way::Round).unwrap();
        app.pairing.requests.push(Request::Bots(boot::editor_bots::Request::new(3, Default::default()).ok()));
        h.frames(&mut app, 3).unwrap();
        let setup = label_of(&h, "###bar-setup");
        assert!(setup.contains("3 bots"), "{w}: {setup}");
        click(&mut h, &mut app, "###bar-setup");
        let ([_, _, _, foot], _) = h.scene.find("###menu-bar-skill").unwrap();
        assert!(foot <= size[1] as f32, "{w}: the bots stand under the game types, in the window: {foot}");
        click(&mut h, &mut app, "###menu-bar-skill");
        h.screenshot(&mut app, 4, &shots().join(format!("launch-bots-{w}.png"))).unwrap();
        assert!(h.scene.find("###menu-Heroic").is_ok(), "{w}: bots have a skill");
    }
}
