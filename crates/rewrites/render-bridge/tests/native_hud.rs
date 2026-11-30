//! The `native-hud` feature (docs/rewrites/native-render/post/native-post-hud.md, stage 5):
//! its plan (context-only hooks).
#![cfg(feature = "native-render")]

use render_bridge::native_hud::{self, CampaignLoading, NativeHud};
use hooks::plan::Base;
use hooks::{Registry, Switches};

fn plan(switches: &str) -> hooks::plan::Plan {
    let mut registry = Registry::new(Switches::parse(switches).unwrap());
    registry.add(&NativeHud).unwrap();
    registry.build(&Base).unwrap()
}

#[test]
fn the_native_ui_defaults_on() {
    for (spec, expected) in [("", true), ("impl.render=off", true)] {
        assert_eq!(native_hud::on(&Switches::parse(spec).unwrap()), expected);
    }
}

#[test]
fn campaign_loading_cannot_be_switched_to_a_guest_body() {
    let mut registry = Registry::new(Switches::parse("-campaign-loading").unwrap());
    assert!(registry.add(&CampaignLoading).unwrap_err().to_string().contains("has no switch"));
}

/// The Rust HUD material is always placed: its setup hook comes with the
/// native UI, and so do the sensor and the screen rectangles the black
/// overlay draws with. No quad goes past the setup to the guest's draw,
/// so the native UI has no hook there.
#[test]
fn the_rust_hud_material_is_always_placed() {
    let chains = plan("").chains;
    for point in ["HUD_QUAD_SETUP", "HUD_SENSOR_DRAW", "SCREEN_RECTS_BEGIN", "SCREEN_RECT"] {
        assert!(chains.values().any(|c| c.point.name == point), "{point}");
    }
}

/// The definitions and their walks are the HUD draw's Rust
/// (`one_frame`'s HUD), not hooks: their one guest caller never runs.
#[test]
fn the_hud_definitions_and_walk_have_no_hook() {
    let chains = plan("").chains;
    for point in ["HUD_DEFINITIONS", "HUD_WALK", "UI_HUD_DRAW"] {
        assert!(!chains.values().any(|c| c.point.name == point), "{point}");
    }
}

/// The string draw in Rust is the walk's: placed with it, off with it.
#[test]
fn the_string_draw_and_the_screen_quads_are_rusts_with_the_native_hud() {
    for point in ["STRING_DRAW", "SCREEN_QUADS_BEGIN", "SCREEN_QUAD", "SCREEN_STATE_RESET"] {
        let placed = |spec| plan(spec).chains.values().any(|c| c.point.name == point);
        assert!(placed(""), "{point}");
    }
}

#[test]
fn the_ui_hooks_can_run_on_the_render_thread() {
    let plan = plan("");
    let points = [
        "UI_RENDER_LAYERS", "UI_ITEM_CALL", "UI_ITEM_RETURN",
        "HUD_QUAD_SETUP",
        "UI_LIST_READY", "UI_LIST_DONE",
    ];
    for point in points {
        let chain = plan.chains.values().find(|c| c.point.name == point)
            .unwrap_or_else(|| panic!("placed at {point}"));
        assert!(!chain.needs_shadow(), "{point}: nothing after the body");
        assert!(chain.render_thread().is_ok(), "{point}");
    }
}

#[test]
fn ui_shares_the_loading_and_effect_points_with_other_features() {
    use guest_layout::points::ui_render::LOADING_DRAW;
    use render_bridge::native_particles::{DYNAMIC_QUAD_READY, NativeParticles};
    use render_bridge::render_timing::RenderTiming;

    let mut registry = Registry::new(Switches::parse("render-timing").unwrap());
    registry.add(&NativeHud).unwrap();
    registry.add(&CampaignLoading).unwrap();
    registry.add(&NativeParticles).unwrap();
    registry.add(&RenderTiming::new()).unwrap();
    let plan = registry.build(&Base).unwrap();
    let loading = &plan.chains[&LOADING_DRAW.base];
    assert!(std::ptr::eq(loading.point, &LOADING_DRAW));
    assert!(loading.implement.as_ref().unwrap().replaces_guest());
    assert!(std::ptr::eq(
        plan.chains[&DYNAMIC_QUAD_READY.base].point,
        &DYNAMIC_QUAD_READY,
    ));
    let text = plan.text();
    assert!(text.contains("native_ui_inline_rect"));
    assert!(text.contains("native_effects_walk_quad"));
}
