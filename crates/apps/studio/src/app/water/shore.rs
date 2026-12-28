//! How the picked water meets its bank (docs/apps/studio/water.md, "The
//! shore"): measured from the ground, as it was made, or not at all, with how
//! much foam lies there and how far down one sees. Only water drawn as Halo
//! 3's has one.

use level_packs::water_authored::{Doc, Shore};

use super::{BuiltIn, ORIGINAL, Water, placed_key};
use crate::app::App;
use crate::viewport::desk::DeskMut;

/// Why other water has none.
const NOT_HALO3: &str = "Only water drawn as Halo 3's has a shore";

/// What a water's shore can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bank {
    /// It has no painted one: it can be measured.
    Ours,
    /// Its level came with a painted one, which is kept or left out.
    Painted,
}

impl Bank {
    /// `style` is what it is drawn as, and `look` its shader.
    fn of(style: &str, look: &str) -> Result<Bank, &'static str> {
        let halo3 = look.get(..6).is_some_and(|start| start.eq_ignore_ascii_case("halo3\\"));
        match style {
            "halo3" => Ok(Bank::Ours),
            ORIGINAL if halo3 => Ok(Bank::Painted),
            _ => Err(NOT_HALO3),
        }
    }
}

fn put(doc: &mut Doc, key: String, shore: Shore) {
    if shore == Shore::default() {
        doc.shores.remove(&key);
    } else {
        doc.shores.insert(key, shore);
    }
}

impl Water {
    /// The shore of the water with this key of the document's.
    pub fn shore_of(&self, key: &str) -> Shore {
        self.doc().shores.get(key).copied().unwrap_or_default()
    }
}

impl App {
    /// What the shore of one of the level's own waters can be, or why it has
    /// none, as it is drawn now.
    pub fn water_own_bank(&self, own: &BuiltIn) -> Result<Bank, &'static str> {
        Bank::of(self.water_drawn_as(own), &own.look)
    }

    /// The same of placed water, which never has a painted one.
    pub fn water_placed_bank(&self, id: &str) -> Result<Bank, &'static str> {
        Bank::of(self.water.style_of(&placed_key(id)), "")
    }

    /// The same of the picked water.
    pub fn water_picked_bank(&self) -> Result<Bank, &'static str> {
        if let Some(id) = &self.water.selected {
            return self.water_placed_bank(id);
        }
        let id = self.water.builtin_selected.as_ref().ok_or("Pick a water first: a shore is one water's")?;
        let own = self.water.built_in.iter().find(|b| b.id == *id).ok_or("Pick a water first: a shore is one water's")?;
        self.water_own_bank(own)
    }

    /// Gives the picked water a shore, or with `all` every water of the level
    /// that was placed or came with it and is drawn as Halo 3's, in one step.
    pub fn water_set_shore(&mut self, shore: Shore, all: bool) -> Result<(), String> {
        shore.check()?;
        self.desk_mut().water_follow()?;
        let keys: Vec<String> = if all {
            let own = self.water.built_in.iter().filter(|b| self.water_own_bank(b).is_ok()).map(|b| b.id.clone());
            let placed = self.water.doc().surfaces.iter().filter(|s| self.water_placed_bank(&s.id).is_ok()).map(|s| placed_key(&s.id));
            own.chain(placed).collect()
        } else {
            self.water_picked_bank()?;
            self.water.selected_key().into_iter().collect()
        };
        if keys.is_empty() {
            return Err(NOT_HALO3.to_owned());
        }
        let what = match &keys[..] {
            [one] => format!("shore of {}", one.strip_prefix("placed:").unwrap_or(one)),
            _ => "shore of the level's water".to_owned(),
        };
        self.desk_mut().water_put_shores(keys, shore, what)
    }
}

impl DeskMut<'_> {
    fn water_put_shores(&mut self, keys: Vec<String>, shore: Shore, what: String) -> Result<(), String> {
        let mut next = self.water.doc.clone();
        for key in keys {
            put(&mut next, key, shore);
        }
        if next == self.water.doc {
            return Ok(());
        }
        next.check()?;
        self.water_commit(next, what)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_halo_3_s_water_has_a_shore_and_its_own_is_painted() {
        assert_eq!(Bank::of("halo3", "scenarios\\shaders\\lake"), Ok(Bank::Ours));
        assert_eq!(Bank::of(ORIGINAL, "HALO3\\levels\\chill\\water"), Ok(Bank::Painted));
        for (style, look) in [(ORIGINAL, "scenarios\\shaders\\lake"), ("halo2", "halo3\\levels\\sea"), ("halo1", "")] {
            assert_eq!(Bank::of(style, look), Err(NOT_HALO3), "{style} {look}");
        }
    }

    #[test]
    fn the_usual_shore_is_no_entry() {
        let mut doc = Doc::default();
        put(&mut doc, "bsp:000000af:0".into(), Shore { foam: 0.2, ..Shore::default() });
        assert_eq!(doc.shores.len(), 1);
        put(&mut doc, "bsp:000000af:0".into(), Shore::default());
        assert_eq!(doc, Doc::default());
    }
}
