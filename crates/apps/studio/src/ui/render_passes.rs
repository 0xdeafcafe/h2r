//! The Render Passes panel (docs/apps/studio/game-view.md, "Render
//! passes"): the paired game's executed frame graph as a tree, with Off and
//! Solo on each pass and op and a Reset for all of them. The rows come from
//! `play::render_passes::rows`; the switches are the game's private view
//! overrides and change no package.
use std::time::Instant;

use dear_imgui_rs::{StyleColor, Ui};

use crate::app::App;
use crate::app::panel_state::Panel;
use crate::play::Play;
use crate::play::render_passes::{Row, RowKind, rows};
use crate::theme;
use crate::ui::states;

pub fn draw(ui: &Ui, app: &mut App, play: &mut Play) {
    let offered = play.render_passes_offered();
    if offered {
        play.render_passes_poll(Instant::now());
    }
    if !states::panel(ui, app, Panel::RenderPasses) {
        return;
    }
    if !offered {
        ui.text_disabled("The paired game does not offer render.passes");
        return;
    }
    // The Engine bench's boxes and timing rows (`bench.engine`) come first.
    crate::ui::engine::draw(ui, app);
    if ui.button("Reset all##render-passes-reset") {
        play.render_pass_reset();
    }
    let held = play.render_passes.overrides();
    ui.same_line();
    if held.is_empty() {
        ui.text_disabled("no overrides");
    } else {
        ui.text_disabled(format!("{} override(s)", held.len()));
        ui.set_item_tooltip(held.join(", "));
    }
    if let Some(why) = play.render_passes.refusal.clone() {
        let _c = ui.push_style_color(StyleColor::Text, theme::WARN);
        ui.text_wrapped(&why);
    }
    ui.separator();
    let Some(answer) = play.render_passes.answer.clone() else {
        ui.text_disabled(play.render_passes.note.as_deref().unwrap_or("Waiting for the game's next frame"));
        return;
    };
    let mut set: Option<(String, &'static str)> = None;
    theme::panel_body(ui, "##render-passes-rows", || {
        for r in rows(&answer) {
            if let Some(s) = row(ui, &r) {
                set = Some(s);
            }
        }
    });
    if let Some((id, mode)) = set {
        play.render_pass_set(&id, mode);
    }
}

/// One row; the button pressed, as the id and the mode to send.
fn row(ui: &Ui, r: &Row) -> Option<(String, &'static str)> {
    ui.indent_by(r.depth as f32 * 12.0);
    let mut pressed = None;
    match r.kind {
        RowKind::Heading => ui.text_disabled(&r.label),
        RowKind::Group | RowKind::Op => {
            let skipped = r.effective == "skipped";
            let label = match r.eye {
                Some(eye) => format!("{} (eye {eye})", r.label),
                None => r.label.clone(),
            };
            if skipped {
                let _c = ui.push_style_color(StyleColor::Text, theme::WARN);
                ui.text(&label);
            } else {
                ui.text(&label);
            }
            if let Some(why) = &r.reason {
                ui.set_item_tooltip(why);
            }
            if r.mandatory {
                ui.same_line();
                ui.text_disabled("mandatory");
            }
            if r.settable() {
                for (mode, text) in [("off", "Off"), ("solo", "Solo")] {
                    ui.same_line();
                    let active = r.requested == mode;
                    // A button of the mode in force releases it.
                    let label = format!("{}{}##{mode}-{}", text, if active { " *" } else { "" }, r.id);
                    if ui.small_button(label) {
                        pressed = Some((r.id.clone(), if active { "on" } else { mode }));
                    }
                }
            }
        }
    }
    ui.unindent_by(r.depth as f32 * 12.0);
    pressed
}
