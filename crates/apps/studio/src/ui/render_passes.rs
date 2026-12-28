//! The Render Passes panel (docs/apps/studio/game-view.md, "Render
//! passes"): the paired game's executed frame graph as a tree, with Off and
//! Solo on each pass and op and a Reset for all of them. The rows come from
//! `play::render_passes::rows`; the switches are the game's private view
//! overrides and change no package.
use crate::ui::kit::words;
use crate::ui::kit::{bar::action_group, tips};
use std::time::Instant;

use dear_imgui_rs::{StyleColor, Ui};

use crate::app::App;
use crate::app::panel_state::Panel;
use crate::play::Play;
use crate::play::render_passes::{Row, RowKind, rows};
use crate::theme;

pub fn draw(ui: &Ui, app: &mut App, play: &mut Play) {
    if !super::bench::ready(ui, app, Panel::RenderPasses) {
        return;
    }
    if !play.render_passes_offered() {
        crate::ui::kit::words::note(ui, "This game build does not expose render passes.", None);
        return;
    }
    play.render_passes_poll(Instant::now());
    let held = play.render_passes.overrides();
    if !held.is_empty() {
        action_group(ui, |row| {
            if row.action_off("Reset all", "render-passes-reset", None) {
                play.render_pass_reset();
            }
            let count = crate::app::frame::plural(held.len(), "override", "overrides");
            row.item(ui.calc_text_size(&count)[0], |ui| {
                words::muted(ui, &count);
                tips::says(ui, held.join(", "));
            });
        });
        ui.separator();
    }
    if let Some(why) = play.render_passes.refusal.clone() {
        let _c = ui.push_style_color(StyleColor::Text, theme::look_colour(theme::WARN));
        words::wrapped(ui, crate::plain::shown(&why));
    }
    let Some(answer) = play.render_passes.answer.clone() else {
        words::muted(ui, play.render_passes.note.as_deref().unwrap_or("Waiting for the game's next frame"));
        return;
    };
    let mut set: Option<(String, &'static str)> = None;
    crate::ui::kit::pane::window::body(ui, "##render-passes-rows", || {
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
        RowKind::Heading => words::muted(ui, &r.label),
        RowKind::Group | RowKind::Op => {
            let skipped = r.effective == "skipped";
            let label = match r.eye {
                Some(eye) => format!("{} (eye {eye})", r.label),
                None => r.label.clone(),
            };
            action_group(ui, |row| {
                row.item(ui.calc_text_size(&label)[0], |ui| {
                    if skipped {
                        words::warning(ui, &label);
                    } else {
                        words::body(ui, &label);
                    }
                    if let Some(why) = &r.reason {
                        tips::says(ui, why);
                    }
                });
                if r.mandatory {
                    row.item(ui.calc_text_size("mandatory")[0], |ui| words::muted(ui, "mandatory"));
                }
                if r.settable() {
                    for (mode, text) in [("off", "Off"), ("solo", "Solo")] {
                        let active = r.requested == mode;
                        // A button of the mode in force releases it.
                        let label = format!("{}{}##{mode}-{}", text, if active { " *" } else { "" }, r.id);
                        let why = if mode == "off" {
                            "Leaves this pass out of the game's picture. Press again to draw it"
                        } else {
                            "Draws this pass alone. Press again to draw them all"
                        };
                        if tips::told(ui, row.ghost(&label, &label), why) {
                            pressed = Some((r.id.clone(), if active { "on" } else { mode }));
                        }
                    }
                }
            });
        }
    }
    ui.unindent_by(r.depth as f32 * 12.0);
    pressed
}
