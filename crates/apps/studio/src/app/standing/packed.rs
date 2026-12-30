//! What stands in the map read again with its materials: a shape has only
//! corners. The Join tool takes the edges and the materials from it
//! ([`crate::app::join`]).

use starter_map::placed::Wear;

use super::*;

/// One of them, as it is left, in its own space.
pub(crate) struct Whole {
    pub packed: Packed,
    /// What each of its materials is worn as, in the same order.
    pub wears: Vec<Wear>,
}

impl App {
    /// What reads number `id`. A whole level takes a while, so that is for
    /// another thread than the window's.
    pub(crate) fn packed_reader(&mut self, id: u32) -> Result<impl FnOnce() -> Result<Whole, String> + Send + use<>, String> {
        self.follow_structures();
        let pack = self.structure_shelf().ok().flatten();
        let s = &self.standing;
        let p = s.get(id).ok_or_else(|| gone(id))?.clone();
        let made = s.made_by_hand(&p.key).cloned();
        let is_own = s.building(id).is_some();
        let read = s.shape(&p.key).and_then(|shape| shape.whole.clone());
        let has = pack.as_ref().is_some_and(|pack| pack.index.get(&p.key).is_some());
        let recipe = s.recipe(&p.key).filter(|r| r.is_whole() && !has).cloned();
        #[cfg(feature = "native")]
        let whole = recipe.map(|recipe| {
            let levels = self.levels_here();
            move || levels.read(&recipe)
        });
        // A page reads a whole level with its shape.
        #[cfg(not(feature = "native"))]
        let whole = recipe.map(|recipe| move || Err::<Packed, String>(format!("{} is still being read", recipe.name)));
        let data = self.data_root();
        Ok(move || {
            let packed = if let Some(read) = read {
                p.of(&read)
            } else if let Some(made) = &made {
                p.of(&made.packed())
            } else if is_own {
                p.of(&starter_map::placed::building(&data, &p.key).map_err(|e| e.to_string())?)
            } else if let Some(whole) = whole {
                p.of(&whole()?)
            } else {
                let pack = pack.ok_or("There is no pack of structures")?;
                p.of(&pack.read(&p.key).map_err(|e| e.to_string())?)
            };
            let wear = |look: &structure_pack::pack::Look| {
                let known = made.iter().flat_map(|m| &m.looks).find(|w| w.shader == look.shader);
                known.cloned().unwrap_or_else(|| Wear::of(look, is_own))
            };
            Ok(Whole { wears: packed.materials.iter().map(wear).collect(), packed })
        })
    }

    /// Number `id` as it stands now.
    pub(crate) fn placed_thing(&mut self, id: u32) -> Result<Placed, String> {
        self.follow_structures();
        self.standing.get(id).cloned().ok_or_else(|| gone(id))
    }
}
