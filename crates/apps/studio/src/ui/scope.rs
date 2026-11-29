//! The scope bar and the breadcrumb on the bar's first row
//! (docs/editor/studio-redesign.md, "The shell").
//!
//! The scope bar is five buttons, one a scope, the shown one in the accent
//! colour; it never changes with the selection. Cmd+1 to Cmd+5 pick the
//! same five. The Level button names the level open; pressed while its
//! scope is shown it lists the source's levels. The breadcrumb beside it
//! is the way down to the document in front ([`App::shown_breadcrumb`]),
//! without the segments the buttons already say; a segment goes up to its
//! scope or to its document.
//!
//! Nothing here changes the app while the frame draws: a click is handed
//! back as an [`Asked`], which the shell runs once the frame's windows are
//! built ([`run`]), so a frame draws one scope from start to end.

use dear_imgui_rs::{MouseButton, StyleColor, Ui};

use crate::app::shell::{CrumbTo, Scope};
use crate::app::{Action, App};
use crate::theme;

/// What the scope bar, the breadcrumb or a shortcut asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Asked {
    Scope(Scope),
    Crumb(CrumbTo),
}

/// Run what was asked. `shell.scope` runs the same [`App::set_scope`].
pub(super) fn run(app: &mut App, asked: Asked) {
    match asked {
        Asked::Scope(scope) => app.set_scope(scope),
        Asked::Crumb(to) => app.follow_crumb(to),
    }
}

/// The shortcut's text for tooltips and the View menu, from the one
/// table (`app::shortcuts`).
pub(super) fn shortcut_text(scope: Scope) -> String {
    crate::app::shortcuts::text(crate::app::shortcuts::Command::Scope(scope.index() as u8))
}

/// A scope's button label: Level names the level that is open.
pub(super) fn label(app: &App, scope: Scope) -> String {
    let level = app.loaded_map().or_else(|| app.loaded_halo1());
    match (scope, level) {
        (Scope::Level, Some(name)) => format!("Level: {name}###scope-level"),
        _ => format!("{}###scope-{}", scope.title(), scope.id()),
    }
}

/// The text that keeps room for the Level button's chevron.
const CHEVRON_ROOM: &str = "    ";
/// The right end of the Level button that opens the level list.
const CHEVRON_WIDTH: f32 = 22.0;

/// A small down chevron at the right end of the button spanning `lo..hi`,
/// drawn as lines so it needs no glyph from the icon font.
fn chevron(ui: &Ui, lo: [f32; 2], hi: [f32; 2]) {
    let mid = [hi[0] - 12.0, (lo[1] + hi[1]) * 0.5];
    let draw = ui.get_window_draw_list();
    let colour = if ui.is_mouse_hovering_rect([hi[0] - CHEVRON_WIDTH, lo[1]], hi) {
        theme::TEXT
    } else {
        theme::DIM
    };
    draw.add_line([mid[0] - 3.5, mid[1] - 1.5], [mid[0], mid[1] + 2.0], colour).thickness(1.5).build();
    draw.add_line([mid[0], mid[1] + 2.0], [mid[0] + 3.5, mid[1] - 1.5], colour).thickness(1.5).build();
}

/// How many frames the project's name is kept before it is read again.
const NAME_FRAMES: u32 = 120;

/// The scope bar's own state.
#[derive(Default)]
pub(super) struct ScopeBar {
    /// The project's name: the edit target's, which is read from the data
    /// root, so it is kept for [`NAME_FRAMES`] frames.
    project: Option<String>,
    age: u32,
}

impl ScopeBar {
    fn project(&mut self, app: &App) -> Option<&str> {
        if self.age == 0 {
            self.project = app.edit_target();
        }
        self.age = (self.age + 1) % NAME_FRAMES;
        self.project.as_deref()
    }

    /// Draw the scope bar and the breadcrumb from the cursor on one row,
    /// `avail` points wide. A level picked from the Level button's list
    /// is an [`Action::SelectMap`], as a click on its card is.
    pub(super) fn draw(
        &mut self,
        ui: &Ui,
        app: &App,
        actions: &mut Vec<Action>,
        avail: f32,
    ) -> Option<Asked> {
        let [start, row] = ui.cursor_pos();
        let end = start + avail;
        let next = |gap: f32| {
            ui.same_line_with_spacing(0.0, gap);
            ui.set_cursor_pos([ui.cursor_pos()[0], row]);
        };
        let shown = app.scope();
        let mut asked = None;
        for (i, scope) in Scope::ALL.into_iter().enumerate() {
            if i > 0 {
                next(4.0);
            }
            // The shown scope is filled; the others are flat, so the bar
            // reads as tabs, five and nothing else.
            let fill = if scope == shown { theme::ACCENT } else { theme::FLAT_BUTTON };
            let tone = ui.push_style_color(StyleColor::Button, fill);
            let levels = scope == Scope::Level && !app.maps().is_empty();
            let mut text = label(app, scope);
            if levels {
                // Room inside the button for its chevron.
                text = text.replacen("###", &format!("{CHEVRON_ROOM}###"), 1);
            }
            let clicked = ui.button(text);
            drop(tone);
            let [lo, hi] = [ui.item_rect_min(), ui.item_rect_max()];
            let on_chevron = levels && ui.is_mouse_hovering_rect([hi[0] - CHEVRON_WIDTH, lo[1]], hi);
            if levels {
                chevron(ui, lo, hi);
            }
            if clicked {
                if levels && (scope == shown || on_chevron) {
                    ui.open_popup("##scope-levels");
                }
                if scope != shown && !on_chevron {
                    asked = Some(Asked::Scope(scope));
                }
            } else if levels && ui.is_item_hovered() && ui.is_mouse_clicked(MouseButton::Right) {
                ui.open_popup("##scope-levels");
            }
            let more = if levels { "; the arrow or a right click lists the source's levels" } else { "" };
            ui.set_item_tooltip(format!("{} ({}){more}", scope.title(), shortcut_text(scope)));
        }
        if let Some(_popup) = ui.begin_popup("##scope-levels") {
            let open = app.loaded_map();
            for name in app.maps() {
                let on = open == Some(name.as_str());
                if ui.menu_item_enabled_selected_no_shortcut(name, on, true) && !on {
                    actions.push(Action::SelectMap(name.clone()));
                }
            }
        }

        // The breadcrumb takes what is left of the row.
        let crumbs = app.shown_breadcrumb(self.project(app));
        let _flat = ui.push_style_color(StyleColor::Button, theme::FLAT_BUTTON);
        next(16.0);
        for (i, crumb) in crumbs.iter().enumerate() {
            if i > 0 {
                next(2.0);
                ui.align_text_to_frame_padding();
                ui.text_colored(theme::DIM, ">");
                next(2.0);
            }
            let room = end - ui.cursor_pos()[0];
            if room < 24.0 {
                break;
            }
            match crumb.to {
                Some(to) => {
                    let _dim = ui.push_style_color(StyleColor::Text, theme::DIM);
                    if ui.button(format!("{}###crumb-{i}", crumb.text)) {
                        asked = Some(Asked::Crumb(to));
                    }
                }
                None => {
                    ui.align_text_to_frame_padding();
                    theme::clipped_text(ui, &crumb.text, theme::TEXT, room);
                }
            }
        }
        asked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shortcuts_count_the_scopes_in_bar_order() {
        let texts: Vec<String> = Scope::ALL.into_iter().map(shortcut_text).collect();
        assert_eq!(texts, ["Cmd+1", "Cmd+2", "Cmd+3", "Cmd+4", "Cmd+5"]);
    }

    #[test]
    fn the_level_button_names_the_open_level_and_keeps_its_id() {
        let app = App::new();
        assert_eq!(label(&app, Scope::Level), "Level###scope-level");
        assert_eq!(label(&app, Scope::Disc), "Disc###scope-disc");
        let t = crate::play::testing::Temp::new("scope-label");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        app.dispatch(Action::OpenSource(t.map("example")));
        let name = app.loaded_map().expect("the map opened").to_owned();
        assert_eq!(label(&app, Scope::Level), format!("Level: {name}###scope-level"));
        assert_eq!(label(&app, Scope::Engine), "Engine###scope-engine");
    }

    #[test]
    fn a_click_and_the_agent_call_run_the_same_scope_switch() {
        let t = crate::play::testing::Temp::new("scope-asked");
        let mut app = App::new();
        app.set_data_root(t.0.join("data"));
        run(&mut app, Asked::Scope(Scope::Engine));
        assert_eq!(app.scope(), Scope::Engine);
        run(&mut app, Asked::Crumb(CrumbTo::Scope(Scope::Project)));
        assert_eq!(app.scope(), Scope::Project);
    }
}
