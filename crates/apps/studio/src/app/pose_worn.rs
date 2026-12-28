//! Which of its model's looks a posed character wears
//! (docs/apps/studio/pose-studio.md, "Controls"): `default`, `default_nrl`,
//! an elite's rank. Without one he wears what his own tag says.
//!
//! It says how he is drawn and changes no tag, so it is no step of Undo,
//! as the light he stands in is none.

use std::collections::BTreeMap;

use map::TagId;

use super::App;

/// The looks picked, by the object that wears each. What was read of a
/// graph's models is read again when these differ.
pub(crate) type Worn = BTreeMap<TagId, String>;

/// The looks a character's model has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Looks {
    pub names: Vec<String>,
    /// The one his tag gives him.
    pub own: usize,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The looks picked for the objects of the map the Tags tool shows.
    pub(crate) fn pose_worn(&self) -> Worn {
        let map = self.shown_map_name();
        let here = self.pose.worn.iter().filter(|((on, _), _)| on.as_deref() == map);
        here.map(|((_, object), look)| (*object, look.clone())).collect()
    }

    /// The character's looks, and which of them he is in.
    pub fn pose_looks(&self) -> Result<(Looks, usize), String> {
        let object = self.pose_character().map_err(|e| e.to_string())?.object;
        let looks = self.object_looks(object).ok_or("His tag names no model")?;
        let key = (self.shown_map_name().map(str::to_owned), object);
        let picked = self.pose.worn.get(&key).and_then(|name| looks.names.iter().position(|n| n == name));
        let on = picked.unwrap_or(looks.own);
        Ok((looks, on))
    }

    /// Put the character in the look `name`.
    pub fn pose_wear(&mut self, name: &str) -> Result<(), String> {
        let object = self.pose_character().map_err(|e| e.to_string())?.object;
        let (looks, _) = self.pose_looks()?;
        let at = looks.names.iter().position(|n| n == name).ok_or_else(|| format!("he has no look {name:?}: {}", looks.names.join(", ")))?;
        let key = (self.shown_map_name().map(str::to_owned), object);
        if at == looks.own {
            self.pose.worn.remove(&key);
        } else {
            self.pose.worn.insert(key, name.to_owned());
        }
        Ok(())
    }
}
