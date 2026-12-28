//! The characters of the open map, for the Rig screen of a page: it holds
//! the tags of one map, so nobody of another is listed
//! (docs/apps/studio/design/rig.md, "In the browser").

use map::TagId;

use super::{Catalog, MapCharacters};
use crate::app::App;
use crate::app::anim::AnimError;
use crate::app::pose::Character;
use crate::app::pose_ask::Ask;

impl App {
    /// Whether there is a map to take a character of.
    pub(crate) fn pose_has_game(&self) -> bool {
        self.shown_map_name().is_some()
    }

    /// The open map's characters, read once a map.
    pub fn pose_catalog(&mut self) -> &Catalog {
        let of = self.shown_map_name().map(|map| (map.to_owned(), self.level, self.shown_tags().tags().len()));
        if self.pose.catalog.of != of {
            let maps: Vec<MapCharacters> = of.iter().map(|(map, ..)| MapCharacters { map: map.clone(), rows: self.pose_characters() }).collect();
            self.pose.catalog = Catalog { of, total: maps.len(), maps };
        }
        &self.pose.catalog
    }

    /// Put a picked character on the page, as soon as he is read.
    pub(crate) fn pose_show(&mut self, map: &str, object: TagId) {
        self.pose_ask(Ask::Show { map: map.to_owned(), object });
    }

    /// Put character `object` of `map`, the open one, on the page.
    pub fn pose_pick(&mut self, map: &str, object: TagId) -> Result<&Character, AnimError> {
        if !self.shown_map_name().is_some_and(|n| n.eq_ignore_ascii_case(map)) {
            return Err(AnimError::Refused(format!("he is in {map}: open it first")));
        }
        self.pose_open(object)
    }
}
