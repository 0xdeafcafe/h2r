//! The Bench screen for the game (docs/apps/studio/frame.md, "The game"):
//! the paired game's render pass groups and its frame timing, the rows
//! `bench.engine` answers. The pass tree with Off and Solo on each op stays
//! in Render passes.
use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::panel_state::{Kind, Panel};
use crate::ui::{engine, states};

pub fn draw(ui: &Ui, app: &mut App) {
    // While the game starts the one status line stands alone: its
    // sections come with their data.
    if !states::panel(ui, app, Panel::Bench) || app.panel_state(Panel::Bench).kind() == Kind::Loading {
        return;
    }
    engine::draw(ui, app);
}
