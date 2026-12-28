//! Pictures and physical controls coming into Cursors and buttons.

use std::path::Path;

use crate::App;
use crate::app::picture_files;
use crate::app::shell::{LinkPage, Page};
use crate::control_input;

use super::{Desk, View};

impl Desk {
    pub(crate) fn drop_hint(&self) -> &'static str {
        match self.view {
            View::Headset => "Switch to Screen to replace the cursor picture.",
            _ if self.stock() => super::COPY,
            View::Screen if self.pressed => "Drop on the cursor to replace Pressed.",
            View::Screen => "Drop on the cursor to replace Rest.",
            View::Buttons => "Drop on a button picture to replace it.",
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// A drop only edits a picture under the pointer. In particular a file
    /// dropped on another tile must not change the selected button instead.
    pub(crate) fn controls_drop_file(&mut self, path: &Path) -> bool {
        if self.front_page() != Page::Link(LinkPage::Controls) {
            return false;
        }
        let old = self.controls.unit;
        match (self.controls.view, self.controls.hover) {
            (View::Buttons, Some(unit)) => self.controls.unit = unit,
            (View::Screen | View::Buttons, _) if self.controls.over_picture => {}
            _ => {
                self.controls.error = Some(self.controls.drop_hint().into());
                return true;
            }
        }
        self.controls_cancel();
        self.controls_file(path);
        if self.controls.error.is_some() {
            self.controls.unit = old;
        }
        true
    }

    fn controls_file(&mut self, path: &Path) {
        let read = hostfs::read(path).map_err(|_| "Could not read the file. Choose a picture you can open".to_owned());
        self.controls.error = read.and_then(|bytes| self.controls_picture(&bytes)).err();
    }

    fn controls_picture(&mut self, bytes: &[u8]) -> Result<(), String> {
        // Keep PNG validation and fitting in the same path as the agent API.
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return self.controls_import(bytes);
        }
        let clip = picture_files::read(bytes).map_err(|_| "Could not open that picture. Try a PNG")?;
        let png = bitmap_edit::encode_png(clip.width, clip.height, &clip.rgba)
            .map_err(|_| "Could not convert that picture. Try a PNG")?;
        self.controls_import(&png)
    }

    pub fn controls_replace(&mut self) {
        self.controls_cancel();
        if self.controls.stock() {
            self.controls.error = Some(super::COPY.into());
            return;
        }
        if let Some(path) = control_input::choose(self) {
            self.controls_file(&path);
        }
    }

    pub fn controls_make(&mut self) {
        self.controls_cancel();
        if self.controls.stock() {
            self.controls.error = Some(super::COPY.into());
            return;
        }
        self.controls.error = control_input::make(self).err();
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Capture one fresh press from a single pad, even if a different pad
    /// was last used. A second click is the mouse equivalent of Escape.
    pub fn controls_listen(&mut self) {
        if self.controls.listening {
            self.controls_cancel();
            return;
        }
        if self.controls.stock() || self.controls.view != View::Buttons {
            self.controls.error = Some("Select a button in your own set first.".into());
            return;
        }
        self.controls.error = None;
        self.controls.listening = true;
        input::control_sets::listen(true);
        crate::perf::keep_drawing("controller");
    }

    pub fn controls_cancel(&mut self) {
        let stand_in = std::mem::take(&mut self.controls.tour_listen);
        if std::mem::take(&mut self.controls.listening) && !stand_in {
            input::control_sets::listen(false);
        }
    }

    /// The window polls pads before drawing. The browser has no window
    /// event for an analogue input, so it takes its sample here instead.
    pub fn controls_poll(&mut self) {
        if self.controls.tour_listen {
            return;
        }
        if let Some(bytes) = control_input::picked(self) {
            self.controls.error = self.controls_picture(&bytes).err();
        }
        if !self.controls.listening {
            return;
        }
        if !matches!(self.controls.view, View::Buttons) {
            self.controls_cancel();
        } else if let Err(why) = control_input::sample() {
            self.controls_cancel();
            self.controls.error = Some(why);
        } else if let Some((device, physical)) = input::control_sets::physical_press() {
            self.controls_cancel();
            self.controls.error = self.controls_assign(device, physical).err();
        } else {
            crate::perf::keep_drawing("controller");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::level_file::tests::Temp;

    fn start(name: &str, view: View) -> (Temp, App) {
        let temp = Temp::with(name, &scenario_edit::fixture::fixture_at_end());
        let mut app = temp.open();
        app.open_page("controls").unwrap();
        app.controls_open(view).unwrap();
        app.controls_new("My set").unwrap();
        (temp, app)
    }

    fn picture() -> Vec<u8> {
        bitmap_edit::encode_png(2, 2, &[255; 16]).unwrap()
    }

    #[test]
    fn dropping_on_a_tile_targets_it_and_a_bad_drop_leaves_the_selection_alone() {
        let (temp, mut app) = start("control-tile-drop", View::Buttons);
        let path = temp.data().join("button.png");
        std::fs::write(&path, picture()).unwrap();
        app.controls.hover = Some(2);
        app.take_file(path.clone());
        assert_eq!(app.controls.unit, 2);
        let set = app.controls.button_set();
        assert!(set.pictures[2].is_some());
        assert!(set.pictures[0].is_none());
        app.controls.hover = Some(3);
        std::fs::write(&path, b"unreadable").unwrap();
        app.take_file(path);
        assert!(app.controls.error.is_some());
        assert_eq!(app.controls.unit, 2);
        assert_eq!(app.controls.button_set(), set);
        app.controls_undo(false).unwrap();
        assert!(app.controls.button_set().pictures[2].is_none());
    }

    #[test]
    fn cursor_drop_and_make_edit_one_state_and_keep_checks_its_destination() {
        let (temp, mut app) = start("control-pointer-drop", View::Screen);
        let path = temp.data().join("pointer.png");
        std::fs::write(&path, picture()).unwrap();
        let initial = app.controls.cursor_set().clone();
        app.controls.over_picture = true;
        app.take_file(path);
        assert_ne!(app.controls.cursor_set().rest, initial.rest);
        assert_eq!(app.controls.cursor_set().pressed, initial.pressed);
        app.controls.pressed = true;
        app.controls_make();
        let draft = app.maker.ui.picture.as_ref().unwrap();
        assert!(draft.run.is_none() && draft.references.is_empty());
        assert_eq!(draft.size, Some((128, 128)));
        let destination = draft.control.clone().unwrap();
        app.controls.pressed = false;
        assert!(destination.keep(&mut app, &picture()).is_err());
        assert_eq!(app.controls.cursor_set().pressed, initial.pressed);
        app.controls.pressed = true;
        destination.keep(&mut app, &picture()).unwrap();
        assert_eq!(app.front_page(), Page::Link(LinkPage::Controls));
        assert_ne!(app.controls.cursor_set().pressed, initial.pressed);
    }
}
