//! The Game window's frame: the game's picture popped out of the dock with
//! a slim bar over it (Snap back, the camera, Pause, Take control)
//! (docs/apps/studio/game-view.md, "Pop out").
//!
//! `h2studio` draws it in the Game window's own Dear ImGui context
//! (`main.rs`, `GameWin`), right after the main window's frame, so it uses
//! plain widgets only: the theme's helpers push the main context's fonts.
//! The picture is the one subscription the dock reads (`Bridge.picture`),
//! uploaded to this window's own texture; the input goes to the same
//! capture (`play::input`) through the panel's own code
//! (`game_view::play_input`), and only while this window has the focus
//! (`GameWindow::feeds`).

use std::time::Instant;

use dear_imgui_rs::{Condition, Ui, WindowFlags};

use super::Studio;
use super::game_view::{self, GameViewUi};
use crate::app::App;
use crate::app::game_window::{Placement, Surface};
use crate::play::camera::Mode;
use crate::play::pair::Request;
use crate::play::picture::State;
use crate::ui::kit::tips;
use crate::viewport::Gpu;

/// The Game window's UI state: its own texture of the picture.
#[derive(Default)]
pub struct GameWindowUi {
    picture: GameViewUi,
}

impl GameWindowUi {
    /// One frame of the Game window, filling it.
    pub fn frame(&mut self, ui: &Ui, app: &mut App, studio: &mut Studio, gpu: &mut Gpu<'_>) {
        let size = ui.io().display_size();
        let flags = WindowFlags::NO_DECORATION
            | WindowFlags::NO_MOVE
            | WindowFlags::NO_SAVED_SETTINGS
            | WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS
            | WindowFlags::NO_SCROLL_WITH_MOUSE;
        crate::ui::controls::anchored_window(ui, "##game-window", crate::ui::controls::Host { pos: [0.0, 0.0], size }, crate::ui::controls::Anchor::TopLeft, [0.0, 0.0], flags)
            .size(size, Condition::Always)
            .build(|| {
                bar(ui, app, studio);
                self.show(ui, app, gpu, &studio.play.play);
            });
        // F5 plays and Shift+F5 stops from here too, unless the game holds
        // the keys.
        if !app.pairing.input.captured() {
            studio.play.shortcuts(ui, app);
        }
    }

    fn show(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, play: &crate::play::Play) {
        let now = Instant::now();
        let still = game_view::intentionally_still(app, play);
        self.picture.retain_feed(app.pairing.picture.as_ref(), gpu);
        let Some(picture) = app.pairing.picture.as_mut() else {
            ui.text_disabled("Start a game to see its picture (F5).");
            return;
        };
        picture.show(now);
        picture.poll(now);
        let stats = picture.stats(now);
        match &stats.state {
            State::Failed(why) => {
                ui.text_wrapped(format!("The game's picture did not open: {why}"));
                return;
            }
            State::Connecting => {
                ui.text_disabled("Opening the game's picture...");
                return;
            }
            _ => {}
        }
        let texture = self.picture.upload(picture, gpu);
        let frame = picture.frame().map(|f| (f.width, f.height));
        let (line, _) = self.picture.frame_line(picture.serial(), &stats, still, play.game_load(), now);
        let (Some(texture), Some((w, h))) = (texture, frame) else {
            ui.text_disabled("Waiting for the game's first frame...");
            return;
        };
        // The picture's aspect, as large as fits above the status line,
        // centred.
        let avail = ui.content_region_avail();
        let info = ui.text_line_height_with_spacing();
        let room = [avail[0], (avail[1] - info).max(1.0)];
        let scale = ui.io().display_framebuffer_scale();
        app.pairing.pane.want(Some([(room[0] * scale[0]) as u32, (room[1] * scale[1]) as u32]), now);
        let size = crate::play::pane_size::letterbox(room, [w, h]);
        let wide = size[0];
        let mut origin = ui.cursor_screen_pos();
        origin[0] += (avail[0] - wide).max(0.0) * 0.5;
        ui.set_cursor_screen_pos(origin);
        ui.image(texture, size);
        let hovered = ui.is_item_hovered();
        if app.game_window.feeds(Surface::Window) {
            game_view::play_input(ui, app, hovered, origin, size);
        } else if app.pairing.input.captured() {
            // The window lost the focus: nobody holds the keys.
            app.pairing.input.request_release();
        }
        if !line.is_empty() {
            ui.text_disabled(line);
        }
    }
}

/// Snap back, the camera, Pause and Take control: the Game panel's own
/// controls for the session, in plain widgets.
fn bar(ui: &Ui, app: &mut App, studio: &mut Studio) {
    if crate::theme::ButtonKind::Secondary.draw(ui, "Snap back") {
        let _ = app.game_window.request(Placement::Docked);
    }
    ui.set_item_tooltip("Back into ick's level view; closing this window does the same");
    let view = studio.play.play.displayed_link(app);
    let captured = app.pairing.input.captured();
    if view.own.is_some() {
        let mode = app.pairing.view.mode();
        // Play's cameras only: outside Play the editor camera is the one.
        if super::toolbar::in_play(app) {
            let _off = crate::theme::off_if(ui, captured, "Release the keyboard first: the game has it");
            for choice in Mode::PLAY {
                ui.same_line();
                let _picked = crate::theme::off_if(ui, choice == mode, "This camera is already in use");
                if tips::told(ui, crate::theme::ButtonKind::Secondary.draw(ui, format!("{}##game-window-camera-{}", choice.label(), choice.name())), choice.does()) {
                    app.pairing.view.choose(choice, None);
                }
            }
        }
        ui.same_line();
        if captured {
            if crate::theme::ButtonKind::Secondary.draw(ui, "Release##game-window-capture") {
                app.pairing.input.request_release();
            }
            ui.set_item_tooltip("Escape also releases the keyboard, mouse and gamepad to ick");
        } else {
            if crate::theme::ButtonKind::Secondary.draw(ui, "Take control##game-window-capture") {
                app.pairing.input.request_capture();
            }
            ui.set_item_tooltip("Play in this window: the keyboard, mouse and gamepad go to the game");
        }
    }
    if view.paired {
        ui.same_line();
        let paused = view.paused;
        let why = if paused { view.controls.resume } else { view.controls.pause };
        let _off = crate::theme::off(ui, why);
        if tips::told(ui, crate::theme::ButtonKind::Secondary.draw(ui, if paused { "Resume##game-window-pause" } else { "Pause##game-window-pause" }), "Stops the game's time, or lets it run on from where it stopped") {
            studio.play.play.request(if paused { Request::Resume } else { Request::Pause });
        }
    }
}
