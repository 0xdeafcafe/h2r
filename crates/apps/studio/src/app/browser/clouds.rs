//! The clouds with depth, which the page has none of: they are a tag of the
//! game's (`clds`) that only the native build's renderer draws. A level's list
//! of its sky has no row for them here (`App::sky_has_volume`), so nothing of
//! this is ever asked with clouds in hand.

#[path = "../clouds/weather.rs"]
mod weather;

pub use weather::Weather;

use super::App;

/// Why the page has none.
pub const NOT_HERE: &str = "Not in the browser: the clouds with depth are a tag that h2studio puts in the map. The painted clouds are here";
pub const OFF: Option<&str> = Some(NOT_HERE);

pub fn open_editor(_app: &mut App) -> Result<(), String> {
    Err(NOT_HERE.to_owned())
}

pub fn hidden(_app: &App) -> bool {
    false
}

pub fn set_hidden(_app: &mut App, _hidden: bool) {}

/// A level's clouds with depth: there are none.
pub type Layer = std::convert::Infallible;

pub(super) fn in_style(_app: &mut App, _name: &str) -> Option<Layer> {
    None
}

pub(super) fn put_unlisted(_app: &mut App, layer: Layer) -> Result<Option<Layer>, String> {
    match layer {}
}

pub(super) fn try_on(_app: &mut App, _name: Option<&str>) {}

/// What a drag in the sky has hold of (`app::clouds_hands`).
pub mod hands {
    use super::App;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum CloudGrip {
        Body,
        Size,
        Cover,
        Depth,
        Wind,
    }

    /// The marks round them, each a way from the eye.
    #[derive(Clone, Debug, PartialEq)]
    pub struct CloudMarks {
        pub mid: [f32; 3],
        pub edge: Vec<[f32; 3]>,
        pub size: [[f32; 3]; 4],
        pub reach: Vec<[f32; 3]>,
        pub cover: [f32; 3],
        pub top: [f32; 3],
        pub wind: [f32; 3],
    }

    impl App {
        pub fn cloud_marks(&mut self, _eye: [f32; 3], _way: [f32; 3]) -> Option<CloudMarks> {
            None
        }

        pub fn clouds_stay(&mut self) -> Option<&'static str> {
            None
        }

        pub fn clouds_wheel(&mut self, _times: f32) -> Result<(), String> {
            Ok(())
        }

        pub fn clouds_hold(&mut self, _grip: CloudGrip, _eye: [f32; 3], _way: [f32; 3], _middle: [f32; 3]) -> Result<(), String> {
            Err(super::NOT_HERE.to_owned())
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
