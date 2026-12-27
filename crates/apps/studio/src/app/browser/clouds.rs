//! The clouds with depth, which the page has none of: they are a tag of the
//! game's (`clds`) that only the native build's renderer draws. A level's list
//! of its sky has no row for them here (`App::sky_has_volume`), so nothing of
//! this is ever asked with clouds in hand.

#[path = "../clouds/weather.rs"]
mod weather;

pub use weather::Weather;

use super::App;

pub fn hidden(_app: &App) -> bool {
    false
}

pub fn set_hidden(_app: &mut App, _hidden: bool) {}

/// What a drag in the sky has hold of (`app::clouds_hands`).
pub mod hands {
    use super::App;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CloudGrip {
        Body,
    }

    impl App {
        pub fn clouds_hold(&mut self, _grip: CloudGrip, _eye: [f32; 3], _way: [f32; 3], _middle: [f32; 3]) -> Result<(), String> {
            Err("The browser has no clouds with depth".to_owned())
        }

        pub fn clouds_held(&self) -> Option<CloudGrip> {
            None
        }

        pub fn clouds_pull(&mut self, _way: [f32; 3], _level: bool) -> Result<(), String> {
            Ok(())
        }

        pub fn clouds_let_go(&mut self, _put_back: bool) {}
    }
}
