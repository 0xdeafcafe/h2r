//! The renderer's settings in the browser build (docs/apps/studio-web/
//! viewport-desk.md, "The tools"): the part of the native `Engine` that the
//! level's light and air are set through. No game runs beside the page, so
//! what is set goes to the page's own renderer and to nothing else.

use serde_json::Value;

use super::Lighting;
use crate::play::{local, sun::Sun};

#[derive(Debug, Default)]
pub struct Engine {
    pub lighting: Option<Lighting>,
    pub sun: Sun,
    /// Every dial, as [`local::rows`] lists them; read by the first that is
    /// set.
    pub params: Option<Vec<Value>>,
    /// Why the last dial was not set.
    pub note: Option<String>,
}

impl Engine {
    pub fn choose_lighting(&mut self, mode: Lighting) {
        self.lighting = Some(mode);
    }

    pub fn lighting_shown(&self) -> Lighting {
        self.lighting.unwrap_or_else(Lighting::game_default)
    }

    pub fn param(&self, name: &str) -> Option<&Value> {
        self.params.iter().flatten().find(|p| p["name"].as_str() == Some(name))
    }

    pub fn set_param(&mut self, name: &str, value: Option<f64>) {
        match local::set(name, value) {
            Ok(row) => {
                self.note = None;
                let list = self.params.get_or_insert_with(local::rows);
                match list.iter_mut().find(|p| p["name"].as_str() == Some(name)) {
                    Some(p) => *p = row,
                    None => list.push(row),
                }
            }
            Err(why) => self.note = Some(why),
        }
    }

    pub fn reset_to_game(&mut self) {
        let set: Vec<String> = local::hub().params().iter().filter(|p| p.set).map(|p| p.name.clone()).collect();
        for name in set {
            self.set_param(&name, None);
        }
        self.sun.reset_game();
        self.lighting = None;
    }
}
