//! The Bench screen for the game (docs/apps/studio/frame.md, "The game"):
//! the paired game's render pass groups and its frame timing, the rows
//! `bench.engine` answers. The pass tree with Off and Solo on each op stays
//! in Render passes.
use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::panel_state::{Panel, State};
use crate::ui::{engine, states};

pub fn draw(ui: &Ui, app: &mut App) {
    if ready(ui, app, Panel::Bench) {
        engine::draw(ui, app);
    }
}

/// Both live inspectors need a session before they can ask about frames.
/// A missing link says nothing about which calls the game supports.
pub(super) fn ready(ui: &Ui, app: &App, panel: Panel) -> bool {
    let state = app.panel_state(panel);
    states::draw(ui, &state, panel.roomy());
    state == State::Ready
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disconnected_inspectors_stop_at_the_link_state() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut ctx, _fonts) = crate::context(None);
        ctx.font_atlas().try_claim_legacy_renderer().unwrap().build();
        ctx.io_mut().set_display_size([760.0, 420.0]);
        ctx.io_mut().set_delta_time(1.0 / 60.0);
        let mut app = App::new();
        let ui = ctx.frame();
        ui.window("Session")
            .size([720.0, 380.0], dear_imgui_rs::Condition::Always)
            .build(|| {
                draw(ui, &mut app);
                assert!(!app.pairing.engine.wanted);
                assert!(!ready(ui, &app, Panel::RenderPasses));
                app.pairing.start_failure = Some("Test launch failed".into());
                assert!(!ready(ui, &app, Panel::Bench));
            });
        let _ = ctx.render_legacy();
    }
}
