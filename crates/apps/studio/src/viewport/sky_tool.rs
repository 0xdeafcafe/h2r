//! The Sky tool over the level (docs/apps/studio/water-and-sky.md, "In the
//! picture"): a press on the open sky picks what is there, and a drag turns
//! what **Drag turns** says. The sun's and the moon's own handles are
//! [`super::daylight`]'s and come first; what a gesture makes of the sky is
//! `app::sky_list`'s.

use dear_imgui_rs::{MouseButton, MouseCursor, Ui};

use super::level_tools::ToolView;
use super::stage::Stage;
use super::{Pointer, Press};
use crate::app::level_tab::LevelTab;

/// How far a press moves before it turns something, in points.
const SLOP: f32 = 4.0;

/// A press on the sky.
#[derive(Clone, Copy, Debug)]
struct Held {
    pixel: [f32; 2],
    way: [f32; 3],
    /// It turns something by now.
    turns: bool,
    /// It was refused, and does nothing until it is let go of.
    refused: bool,
}

#[derive(Default)]
pub(crate) struct SkyInput {
    held: Option<Held>,
}

impl SkyInput {
    pub(super) fn dragging(&self) -> bool {
        self.held.is_some()
    }
}

impl ToolView {
    /// The pointer while the Sky tool is in hand. `open` is a pointer on the
    /// open sky. Answers whether the tool took it.
    pub(super) fn sky_input(&mut self, ui: &Ui, stage: &mut dyn Stage, pointer: &Pointer, press: Press, open: bool, size: [f32; 2]) -> bool {
        if stage.desk().level_tab != Some(LevelTab::Environment) {
            self.sky.held = None;
            return false;
        }
        let pixel: [f32; 2] = std::array::from_fn(|i| pointer.uv[i] * size[i]);
        let Some(sky) = stage.sky_mut() else { return false };
        let Some(mut held) = self.sky.held.take() else {
            if press.pressed && open {
                self.sky.held = Some(Held { pixel, way: pointer.ray.dir, turns: false, refused: false });
                return true;
            }
            return false;
        };
        crate::perf::keep_drawing("sky gesture");
        let mut done = Ok(());
        if press.cancel {
            if held.turns {
                done = sky.turn_end(true);
            }
            if let Err(why) = done {
                sky.say(why);
            }
            return true;
        }
        let far = (pixel[0] - held.pixel[0]).hypot(pixel[1] - held.pixel[1]);
        if !held.turns && !held.refused && far > SLOP {
            done = sky.turn_begin(held.way);
            (held.turns, held.refused) = (done.is_ok(), done.is_err());
        }
        if held.turns && done.is_ok() {
            done = sky.turn_to(pointer.ray.dir, ui.io().key_shift());
            ui.set_mouse_cursor(Some(MouseCursor::ResizeAll));
        }
        if let Err(why) = done {
            sky.say(why);
        }
        if ui.is_mouse_down(MouseButton::Left) && !press.released {
            self.sky.held = Some(held);
        } else if held.turns {
            if let Err(why) = sky.turn_end(false) {
                sky.say(why);
            }
        } else if !held.refused {
            sky.click(held.way, press.extend, ui.io().key_shift());
        }
        true
    }
}
