//! The 3D scene behind the game's menus, which the page does not draw: the
//! native build's (`app/ui_screens/scene_stage.rs`) reads the menu's level
//! into the game's own renderer, on a device of its own. The names here are
//! the ones [`super::scene`] asks for.

use super::menu::Scene;
use crate::App;
use crate::app::screen_kit::ui_kit::preview::Image;

/// Why there is none, for the screen's switch.
pub(crate) const OFF: &str = "The page does not read the menu's level as the game does. h2studio draws it";

pub(super) enum Subject {
    Backdrop(u32),
    Model(Scene),
}

/// No value of it is made: [`Stage::start`] says why.
pub(super) enum Stage {}

impl Stage {
    pub fn start(_app: &App) -> Result<Self, String> {
        Err(OFF.to_owned())
    }

    pub fn poll(&mut self) -> Result<bool, String> {
        match *self {}
    }

    pub fn length(&mut self) -> Option<u32> {
        match *self {}
    }

    pub fn camera(&mut self, _tick: u32) -> Option<[[f32; 3]; 2]> {
        match *self {}
    }

    pub fn gaps(&mut self) -> Vec<String> {
        match *self {}
    }

    pub fn missing(&mut self, _scene: &Scene) -> Vec<String> {
        match *self {}
    }

    pub fn step(&mut self, _subject: &Subject) -> Result<Option<Image>, String> {
        match *self {}
    }
}
