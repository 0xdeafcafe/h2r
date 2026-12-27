//! The World menu and the shortcuts shared by docked and separate game views.
use dear_imgui_rs::{Key, Ui};

use crate::App;
use crate::play::possession::{Op, request};
use crate::theme::{self, icon};
use crate::ui::controls::{self, MenuItem};
use crate::ui::kit::tips;

const KEYS: [Key; 4] = [Key::F6, Key::F7, Key::F8, Key::F9];

fn send(app: &mut App, op: Op) {
    if let Err(why) = request(app, op) {
        app.error(why);
    }
}

/// Only called with keyboard capture and focus. The ordinary input map
/// doesn't send these keys to the game. Escape still frees the mouse.
pub(in crate::ui) fn shortcuts(ui: &Ui, app: &mut App) {
    let state = &app.pairing.possession;
    if state.busy() || state.held().is_none() || ui.io().want_text_input() {
        return;
    }
    let pressed = |key| ui.is_key_pressed_with_repeat(key, false);
    if pressed(Key::F10) {
        send(app, Op::Release);
    } else if let Some(snapshot) = &state.snapshot
        && let Some(i) = KEYS.iter().position(|&key| pressed(key))
        && let Some(ability) = snapshot.abilities.get(i)
    {
        let id = ability.id.clone();
        send(app, Op::Ability(id));
    }
}

pub(super) fn menu(ui: &Ui, app: &mut App, playing: bool) {
    let state = &app.pairing.possession;
    let label = state
        .label()
        .map_or_else(|| "Possess".to_owned(), |name| theme::fit_middle(ui, name, 112.0));
    ui.same_line();
    let Some(_popup) = controls::menu(
        ui,
        &label,
        "world-possess",
        "Control a live actor, use its abilities or return to your body",
    ) else {
        return;
    };
    if ui.is_window_appearing() && !app.pairing.possession.busy() {
        send(app, Op::Refresh);
    }
    let state = &app.pairing.possession;
    let width = (ui.main_viewport().work_size()[0] - 56.0).clamp(144.0, 360.0);
    let busy = state.busy();
    let off = if busy {
        Some("Waiting for the game")
    } else if !playing {
        Some("Resume Play first (F6)")
    } else {
        None
    };
    let mut choice = None;
    if let Some(why) = &state.error {
        ui.text_colored(theme::WARN, theme::fit_middle(ui, why, width));
        tips::says(ui, why);
    }
    if let Some(name) = state.label() {
        theme::section(ui, theme::fit_middle(ui, &format!("Controlling {name}"), width - 10.0));
        if let Some(snapshot) = &state.snapshot {
            for (i, ability) in snapshot.abilities.iter().enumerate() {
                let shortcut = if i < KEYS.len() {
                    format!("F{}", i + 6)
                } else {
                    String::new()
                };
                let item = MenuItem::new((), format!("power-{i}"), icon::ZAP, &ability.label, "")
                    .shortcut(shortcut)
                    .off(off);
                if controls::rich_row(ui, &item, width) {
                    choice = Some(Op::Ability(ability.id.clone()));
                }
            }
        }
        let release = MenuItem::new((), "return-player", icon::UNDO, "Return to player", "")
            .shortcut("F10")
            .off(off);
        if controls::rich_row(ui, &release, width) {
            choice = Some(Op::Release);
        }
        ui.separator();
    }
    if tips::told(ui, controls::action_off(ui, "Refresh", "refresh-actors", busy.then_some("Reading live actors")), "Reads which units the running game has again") {
        choice = Some(Op::Refresh);
    }
    ui.same_line();
    ui.text_disabled(if busy {
        "Reading live actors…"
    } else if playing {
        "Live actors"
    } else {
        "Resume Play to take control (F6)"
    });
    if let Some(snapshot) = &state.snapshot {
        let selected = crate::play::select::selected_object(app);
        let mut rows: Vec<_> = snapshot
            .targets
            .iter()
            .filter(|t| state.held().is_none_or(|held| held.unit != t.unit))
            .collect();
        let picked = |unit: &str| selected.is_some() && selected == u32::from_str_radix(unit, 16).ok();
        if selected.is_some() {
            rows.sort_by_key(|t| !picked(&t.unit));
        }
        if rows.is_empty() && !busy {
            ui.text_disabled("No other live actors nearby");
        }
        theme::bounded_list(
            ui,
            "##possess-units",
            width,
            theme::MENU_ROW_H,
            rows.len(),
            7,
            || {
                for t in rows {
                    let details = t
                        .abilities
                        .iter()
                        .map(|a| a.label.as_str())
                        .collect::<Vec<_>>()
                        .join(" · ");
                    let focus = picked(&t.unit);
                    let title = if focus {
                        format!("{} · Selected", t.name)
                    } else {
                        t.name.clone()
                    };
                    let note = if details.is_empty() {
                        format!("Team {} · {}", t.team, t.unit)
                    } else {
                        format!("Team {} · {details}", t.team)
                    };
                    let row = MenuItem::new(
                        (),
                        format!("actor-{}", t.unit),
                        if focus { icon::CROSSHAIR } else { icon::USERS },
                        title,
                        note,
                    )
                    .shortcut(format!("{:.1} wu", t.distance));
                    // Keep distance and abilities legible while browsing in Edit.
                    let _disabled = theme::off(ui, off);
                    if controls::rich_row(ui, &row, width - 16.0) && off.is_none() {
                        choice = Some(Op::Possess(t.unit.clone()));
                    }
                }
            },
        );
    }
    if let Some(op) = choice {
        if op != Op::Refresh {
            ui.close_current_popup();
        }
        send(app, op);
    }
}
