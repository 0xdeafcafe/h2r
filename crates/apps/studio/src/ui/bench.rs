//! The Bench screen for the game (docs/apps/studio/frame.md, "The game"):
//! the paired game's render pass groups and its frame timing, the rows
//! `bench.engine` answers. The pass tree with Off and Solo on each op stays
//! in Render passes.
use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::panel_state::Panel;
use crate::ui::{engine, states};

pub fn draw(ui: &Ui, app: &mut App) {
    if !states::panel(ui, app, Panel::Bench) {
        return;
    }
    engine::draw(ui, app);
}
