//! The Game window's frame: the game's picture popped out of the dock with
//! a slim bar over it (Snap back, the camera, Pause, Take control)
//! (docs/apps/studio/game-view.md, "Pop out").
//!
//! `h2studio` draws it in the Game window's own Dear ImGui context
//! (`main.rs`, `GameWin`), right after the main window's frame, so it uses
//! the same kit controls with the detached context's body font.
//! The picture is the one subscription the dock reads (`Bridge.picture`),
//! uploaded to this window's own texture; the input goes to the same
//! capture (`play::input`) through the panel's own code
//! (`game_view::play_input`), and only while this window has the focus
//! (`GameWindow::feeds`).

use std::time::Instant;

use dear_imgui_rs::{Condition, Ui, WindowFlags};

use super::Studio;
use super::game_view::{self, GameViewUi};
use super::play::{PAUSE, STOP};
use crate::app::App;
use crate::app::game_window::{Placement, Surface};
use crate::play::camera::Mode;
use crate::play::pair::Request;
use crate::play::picture::State;
use crate::ui::kit::{self, bar, button::Tool, icon::Icon, menu::{self, MenuRow}, tips::Bound};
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
        crate::ui::kit::anchored::anchored_window(ui, "##game-window", crate::ui::kit::anchored::Host { pos: [0.0, 0.0], size }, crate::ui::kit::anchored::Anchor::TopLeft, [0.0, 0.0], flags)
            .size(size, Condition::Always)
            .build(|| {
                kit::begin_frame(ui);
                toolbar(ui, app, studio);
                self.show(ui, app, gpu, &studio.play.play);
                kit::end_frame(ui);
            });
        // F5, Shift+F5 and F6 run from here too, unless the game holds the
        // keys.
        if !app.pairing.input.captured() {
            studio.play.shortcuts(ui, app);
        }
    }

    fn show(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, play: &crate::play::Play) {
        use kit::feedback::{self, PictureNotice};
        let now = Instant::now();
        let still = game_view::intentionally_still(app, play);
        let [x, y] = ui.cursor_screen_pos();
        let room = ui.content_region_avail();
        let rect = [x, y, room[0], room[1]];
        self.picture.retain_feed(app.pairing.picture.as_ref(), gpu);
        let Some(picture) = app.pairing.picture.as_mut() else {
            feedback::empty(ui, "detached-no-picture", Icon::Play, "No game picture", "Press F5 to start playing the open level", None, room);
            return;
        };
        picture.show(now);
        picture.poll(now);
        let stats = picture.stats(now);
        match &stats.state {
            State::Failed(why) => {
                feedback::empty(ui, "detached-picture-failed", Icon::Warning, "The game's picture did not open",
                    &crate::plain::said(why), None, room);
                return;
            }
            State::Connecting => {
                feedback::picture_notice(ui, rect, "Opening the game's picture…", PictureNotice::Waiting);
                return;
            }
            _ => {}
        }
        let texture = self.picture.upload(picture, gpu);
        let frame = picture.frame().map(|f| (f.width, f.height));
        let line = self.picture.frame_line(picture.serial(), &stats, still, play.game_load(), now);
        let (Some(texture), Some((w, h))) = (texture, frame) else {
            let message = if line.is_empty() { "Waiting for the game's first frame…" } else { &line };
            feedback::picture_notice(ui, rect, message, PictureNotice::Waiting);
            return;
        };
        // The whole game frame stays centred while the window resizes.
        let scale = ui.io().display_framebuffer_scale();
        let px = app.xbox_picture().unwrap_or([(room[0] * scale[0]) as u32, (room[1] * scale[1]) as u32]);
        app.pairing.pane.want(Some(px), now);
        let size = crate::play::pane_size::letterbox(room, [w, h]);
        let origin = [x + (room[0] - size[0]) * 0.5, y + (room[1] - size[1]) * 0.5];
        ui.set_cursor_screen_pos(origin);
        ui.image(texture, size);
        let hovered = ui.is_item_hovered();
        if app.game_window.feeds(Surface::Window) {
            game_view::play_input(ui, app, hovered, origin, size);
        } else if app.pairing.input.captured() {
            // The window lost the focus: nobody holds the keys.
            app.pairing.input.request_release();
        }
        game_view::notice(ui, rect, &line, app.pairing.input.captured());
    }
}

/// The detached picture's commands use the same camera, input and session as World.
fn toolbar(ui: &Ui, app: &mut App, studio: &mut Studio) {
    let [x, y] = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0];
    let height = kit::tokens::size::toolbar();
    let view = studio.play.play.displayed_link(app);
    let captured = app.pairing.input.captured();
    bar::top(ui, bar::Top::Tools, width);
    bar::tools(ui, "game-window-more", width, 0.0, |end, _| {
        if end != bar::End::Left {
            return;
        }
        if Tool::new("game-window-dock", Icon::Undo, "Snap back", "Returns the picture to the level in ick").show(ui) {
            if let Err(why) = app.game_window.request(Placement::Docked) {
                app.error(why);
            }
        }
        if view.own.is_some() {
            if super::toolbar::in_play(app) {
                bar::gap(ui);
                let name = app.pairing.view.mode().label();
                let off = captured.then_some("Press Escape to give ick the keys");
                let open = Tool::new("game-window-view", Icon::Camera, name, "Chooses the camera in this picture").off(off).show(ui);
                kit::button::fly_out(ui, "game-window-view", open, || {
                    for choice in Mode::PLAY {
                        if MenuRow::new(choice.name(), choice.label()).does(choice.does()).radio(choice == app.pairing.view.mode()).show(ui) {
                            game_view::choose_play_camera(app, choice);
                        }
                    }
                });
            }
            bar::next(ui);
            let name = if captured { "Release controls" } else { "Take controls" };
            let tip = if captured { "Gives the keyboard, mouse and controller back to ick" } else { "Plays the game in this window" };
            if Tool::new("game-window-capture", Icon::Controller, name, tip).switch(captured).show(ui) {
                if captured {
                    app.pairing.input.request_release();
                } else {
                    app.pairing.input.request_capture();
                }
            }
        }
        if view.paired {
            bar::gap(ui);
            let ask = studio.play.pause_ask(app, &view, false);
            let why = match &ask {
                Some(request) => request.refusal(&view),
                None if view.paused => view.controls.resume,
                None => view.controls.pause,
            };
            let (words, does) = pause_words(ask.as_ref(), view.paused);
            let icon = if words == "Pause" { Icon::Pause } else { Icon::Play };
            if Tool::new("game-window-pause", icon, words, does).key(Bound::Panel(PAUSE)).off(why).show(ui) {
                studio.play.pause_or_resume(app, false);
            }
        }
        if view.can_stop {
            bar::next(ui);
            if Tool::new("game-window-stop", Icon::Stop, "Stop", "Returns to editing the level").key(Bound::Panel(STOP)).show(ui) {
                app.pairing.input.request_release();
                studio.play.play.request(Request::Stop);
            }
        }
    });
    kit::touch::end_at(ui, [x, y + height]);
}

/// The name of the button that makes `ask`, and what it does. A game held
/// at rest is not paused: it plays from where the camera is.
fn pause_words(ask: Option<&Request>, paused: bool) -> (&'static str, &'static str) {
    match ask {
        _ if paused => ("Resume", "Lets the game run on from where it stopped"),
        Some(Request::Mode { play: true, .. }) => ("Play", "Puts your character where the camera is and starts the game"),
        _ => ("Pause", "Stops the game's time where it is"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_says_what_it_asks_for() {
        let mode = |play| Request::Mode { play, here: false };
        assert_eq!(pause_words(Some(&mode(false)), false).0, "Pause");
        assert_eq!(pause_words(Some(&mode(true)), true).0, "Resume");
        assert_eq!(pause_words(Some(&mode(true)), false).0, "Play");
        assert_eq!(pause_words(Some(&Request::Pause), false).0, "Pause");
        assert_eq!(pause_words(Some(&Request::Resume), true).0, "Resume");
        assert_eq!(pause_words(None, false).0, "Pause", "off, with why");
    }
}
