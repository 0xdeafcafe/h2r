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

use crate::ui::kit::words;
use std::time::Instant;

use dear_imgui_rs::{Condition, Ui, WindowFlags};

use super::Studio;
use super::game_view::{self, GameViewUi};
use super::play::PAUSE;
use crate::app::App;
use crate::app::game_window::{Placement, Surface};
use crate::play::camera::Mode;
use crate::play::pair::Request;
use crate::play::picture::State;
use crate::ui::kit::tips::Bound;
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
                bar(ui, app, studio);
                self.show(ui, app, gpu, &studio.play.play);
            });
        // F5, Shift+F5 and F6 run from here too, unless the game holds the
        // keys.
        if !app.pairing.input.captured() {
            studio.play.shortcuts(ui, app);
        }
    }

    fn show(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, play: &crate::play::Play) {
        let now = Instant::now();
        let still = game_view::intentionally_still(app, play);
        self.picture.retain_feed(app.pairing.picture.as_ref(), gpu);
        let Some(picture) = app.pairing.picture.as_mut() else {
            words::muted(ui, "Start a game to see its picture (F5).");
            return;
        };
        picture.show(now);
        picture.poll(now);
        let stats = picture.stats(now);
        match &stats.state {
            State::Failed(why) => {
                words::wrapped(ui, format!("The game's picture did not open: {}", crate::plain::said(why)));
                return;
            }
            State::Connecting => {
                words::muted(ui, "Opening the game's picture...");
                return;
            }
            _ => {}
        }
        let texture = self.picture.upload(picture, gpu);
        let frame = picture.frame().map(|f| (f.width, f.height));
        let (line, _) = self.picture.frame_line(picture.serial(), &stats, still, play.game_load(), now);
        let (Some(texture), Some((w, h))) = (texture, frame) else {
            words::muted(ui, "Waiting for the game's first frame...");
            return;
        };
        // The picture's aspect, as large as fits above the status line,
        // centred.
        let avail = ui.content_region_avail();
        let info = ui.text_line_height_with_spacing();
        let room = [avail[0], (avail[1] - info).max(1.0)];
        let scale = ui.io().display_framebuffer_scale();
        let px = app.xbox_picture().unwrap_or([(room[0] * scale[0]) as u32, (room[1] * scale[1]) as u32]);
        app.pairing.pane.want(Some(px), now);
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
            words::muted(ui, line);
        }
    }
}

/// Snap back, the camera, Pause and Take control: the Game panel's own
/// controls for the session, in plain widgets.
fn bar(ui: &Ui, app: &mut App, studio: &mut Studio) {
    use crate::ui::kit::bar::action_group;
    use crate::ui::kit::button::{Button, ButtonKind};

    action_group(ui, |row| {
        let snap = Button::from_label("Snap back", ButtonKind::Secondary)
            .does("Back into ick's level view; closing this window does the same");
        if row.show(snap) {
            let _ = app.game_window.request(Placement::Docked);
        }
        let view = studio.play.play.displayed_link(app);
        let captured = app.pairing.input.captured();
        if view.own.is_some() {
            let mode = app.pairing.view.mode();
            // Play's cameras only: outside Play the editor camera is the one.
            if super::toolbar::in_play(app) {
                for choice in Mode::PLAY {
                    let label = format!("{}##game-window-camera-{}", choice.label(), choice.name());
                    let off = if captured {
                        Some("Release the keyboard first: the game has it")
                    } else {
                        (choice == mode).then_some("This camera is already in use")
                    };
                    if row.show(Button::from_label(&label, ButtonKind::Secondary).does(choice.does()).off(off)) {
                        app.pairing.view.choose(choice, None);
                    }
                }
            }
            if captured {
                let release = Button::from_label("Release##game-window-capture", ButtonKind::Secondary)
                    .does("Escape also releases the keyboard, mouse and gamepad to ick");
                if row.show(release) {
                    app.pairing.input.request_release();
                }
            } else {
                let capture = Button::from_label("Take control##game-window-capture", ButtonKind::Secondary)
                    .does("Play in this window: the keyboard, mouse and gamepad go to the game");
                if row.show(capture) {
                    app.pairing.input.request_capture();
                }
            }
        }
        if view.paired {
            let ask = studio.play.pause_ask(app, &view, false);
            let why = match &ask {
                Some(request) => request.refusal(&view),
                None if view.paused => view.controls.resume,
                None => view.controls.pause,
            };
            let (words, does) = pause_words(ask.as_ref(), view.paused);
            let label = format!("{words}##game-window-pause");
            let pause = Button::from_label(&label, ButtonKind::Secondary).does(does).off(why).key(Bound::Panel(PAUSE));
            if row.show(pause) {
                studio.play.pause_or_resume(app, false);
            }
        }
    });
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
