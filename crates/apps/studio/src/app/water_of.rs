//! Whose water a level has (docs/apps/studio/water-and-sky.md, "Water of"):
//! Halo 1's, Halo 2's or Halo 3's, for one water, for all of it, and for
//! what is made next.
//!
//! The level's own water (`water.json`) says it for each body
//! (`water_edit::Halo`). Water the level came with and placed rectangles have
//! a style in `water/<map>.water.yaml` ([`super::water`]). Both change in one
//! step of Undo.
//!
//! What is made next is the one that was picked last, on any level. Until one
//! is, it is the usual one of the level (`Halo::usual_on`).

use water_edit::{Body, LEVEL, Level, Look, Op, Waters};

pub use water_edit::Halo;

use super::App;
use super::environment::level_water;
use super::water::{placed_key, put_style};

/// The file what is made next is remembered in, for every level.
pub(super) const FILE: &str = "water-of.json";

/// Whose water one is; none for water that is drawn as it was made.
type Whose = Option<Halo>;

/// Why whose water it is cannot be said: a look that is drawn with a material
/// of the level's own.
pub fn own_material(look: &Look) -> Option<&'static str> {
    look.material.is_some().then_some("It is drawn with one of the level's own materials: set Drawn with to These numbers first")
}

/// The changes that make all of `waters` water of `of`. `level` is whether
/// the ground has a water level. A look drawn with a material goes back to
/// its numbers, or nothing would change.
fn all_ops(waters: &Waters, level: bool, of: Halo) -> Vec<Op> {
    let mut ops = Vec::new();
    let mut looks: Vec<&str> = Vec::new();
    if level {
        looks.push(&waters.level.look);
        if waters.level.of != of {
            ops.push(Op::Level { level: Level { of, ..waters.level.clone() } });
        }
    }
    for body in &waters.bodies {
        looks.push(&body.look);
        if body.of != of {
            ops.push(Op::Put { body: Body { of, ..body.clone() }, at: None });
        }
    }
    looks.sort_unstable();
    looks.dedup();
    let drawn = looks.into_iter().filter_map(|name| waters.look(name)).filter(|look| look.material.is_some());
    ops.extend(drawn.map(|look| Op::PutLook { look: Look { material: None, ..look }, at: None }));
    ops
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Whose water is made next.
    pub fn water_next_of(&self) -> Halo {
        self.water_of.now().unwrap_or_else(|| self.water_usual_of())
    }

    /// Whose new water is on this level until somebody picks.
    pub fn water_usual_of(&self) -> Halo {
        self.session.source_identity().map_or_else(Halo::default, |(_, scenario)| Halo::usual_on(scenario))
    }

    /// The next water is `of`'s, in this level and in the ones opened after.
    pub fn water_next_is(&mut self, of: Halo) -> Result<(), String> {
        self.water_of.change(|kept| *kept = Some(of)).map_err(|e| format!("What new water is could not be kept: {e}"))?;
        if self.water_off().is_none() {
            self.desk_mut().water_set_new_style(of.id())?;
        }
        Ok(())
    }

    /// Whose each water of the level is.
    fn water_whose(&self) -> Vec<Whose> {
        let style = |key: &str| Halo::known(self.water.style_of(key));
        let level = self.water_everywhere().then(|| self.level_water().map_or_else(Halo::default, |w| w.level.of));
        let bodies = self.level_water().map_or(&[][..], |w| &w.bodies);
        let placed = self.water.doc().surfaces.iter().map(|s| style(&placed_key(&s.id)));
        let came = self.water.built_in.iter().map(|b| Halo::known(self.water_drawn_as(b)));
        level.into_iter().chain(bodies.iter().map(|b| b.of)).map(Some).chain(placed).chain(came).collect()
    }

    /// Whether ground is under water to a height.
    fn water_everywhere(&self) -> bool {
        self.terrain.sheet().is_some_and(|sheet| sheet.ground().water().is_some())
    }

    /// Whose all of the level's water is; none when it is of more than one,
    /// as it was made, or there is none.
    pub fn water_all_of(&self) -> Option<Halo> {
        let whose = self.water_whose();
        let first = whose.first().copied().flatten()?;
        whose.iter().all(|w| *w == Some(first)).then_some(first)
    }

    /// Makes all water in the level `of`'s, with what is made next: one step
    /// of Undo. Answers how many waters there are.
    pub fn water_all_is(&mut self, of: Halo) -> Result<usize, String> {
        if !self.session.is_open() {
            return Err("Open a level first".to_owned());
        }
        if let Some(why) = self.water_off() {
            return Err(why);
        }
        self.desk_mut().water_follow()?;
        let waters = self.level_water().cloned().unwrap_or_default();
        let ops = all_ops(&waters, self.water_everywhere(), of);
        let mut placed = self.water.doc().clone();
        for surface in placed.surfaces.clone() {
            put_style(&mut placed, placed_key(&surface.id), of.id());
        }
        for own in &self.water.built_in {
            put_style(&mut placed, own.id.clone(), of.id());
        }
        placed.check()?;
        let placed = (placed != *self.water.doc()).then_some(placed);
        self.level_waters_change(self.environment_run(), &ops, placed)?;
        self.water_next_is(of)?;
        Ok(self.water_whose().len())
    }

    /// What [`Self::water_all_is`] did, for the status line.
    pub fn water_all_said(&self, of: Halo, count: usize) -> String {
        let name = of.name();
        let short = self.water.short().map(|why| format!(". Water the level came with is not in it. {why}")).unwrap_or_default();
        if count == 0 {
            return format!("The next water is {name} water{short}");
        }
        format!("All water in this level is {name} water{short}")
    }

    /// Dry low ground was put under water, by the Water tool, the Ground tool or
    /// an agent: that water is what is made next too. It is no step of its own:
    /// the ground has the step the water came with. Once a frame, and at once
    /// where the answer says whose it is.
    pub(crate) fn water_flooded(&mut self) -> Result<(), String> {
        if !std::mem::take(&mut self.water.flooded) {
            return Ok(());
        }
        let of = self.water_next_of();
        let level = self.level_water().map(|w| w.level.clone()).unwrap_or_default();
        if level.of == of {
            return Ok(());
        }
        level_water::unlisted(self, &[Op::Level { level: Level { of, ..level } }]).map(drop)
    }

    /// Whose the picked water is, or the next one's; none for water drawn as
    /// it was made.
    pub fn water_picked_of(&self) -> Option<Halo> {
        let own = self.water.builtin_selected.as_ref();
        if let Some(own) = own.and_then(|id| self.water.built_in.iter().find(|b| b.id == *id)) {
            return Halo::known(self.water_drawn_as(own));
        }
        if let Some(key) = self.water.selected_key() {
            return Halo::known(self.water.style_of(&key));
        }
        match self.water.pools.picked.as_deref() {
            Some(LEVEL) => Some(self.level_water().map_or_else(Halo::default, |w| w.level.of)),
            Some(_) => self.pool().map(|b| b.of),
            None => Some(self.water_next_of()),
        }
    }

    /// Makes the picked water `of`'s, or the next one when none is picked.
    pub fn water_picked_is(&mut self, of: Halo) -> Result<(), String> {
        if self.water.selected_key().is_some() {
            return self.desk_mut().water_set_style(of.id());
        }
        if self.pool_level() {
            let level = self.level_water().map(|w| w.level.clone()).unwrap_or_default();
            return self.level_water_once(Op::Level { level: Level { of, ..level } });
        }
        if let Some(body) = self.pool().cloned() {
            return self.level_water_once(Op::Put { body: Body { of, ..body }, at: None });
        }
        self.water_next_is(of)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use water_edit::Shape;

    #[test]
    fn all_water_changes_together_and_a_material_does_not_stay_over_it() {
        let shape = Shape::Rectangle { at: [0.0; 2], size: [8.0; 2], turn: 0.0, z: 1.0 };
        let body = |id: &str, look: &str| Body { id: id.into(), look: look.into(), of: Halo::Halo2, shape: shape.clone(), floats: true, flow: [0.0; 2], deep: 4.0, under: Default::default() };
        let mut waters = Waters::default();
        let own = Look { material: Some("lake".into()), name: "own".into(), ..waters.look("lake").unwrap() };
        for op in [Op::PutLook { look: own, at: None }, Op::Put { body: body("a", "sea"), at: None }, Op::Put { body: body("b", "own"), at: None }] {
            waters.apply(&op).unwrap();
        }
        assert_eq!(all_ops(&waters, true, Halo::Halo1).len(), 4, "the low ground, two bodies and the look");
        for op in all_ops(&waters, true, Halo::Halo1) {
            waters.apply(&op).unwrap();
        }
        assert!(waters.level.of == Halo::Halo1 && waters.bodies.iter().all(|b| b.of == Halo::Halo1));
        assert!(own_material(&waters.look("own").unwrap()).is_none());
        assert!(all_ops(&waters, true, Halo::Halo1).is_empty(), "and again changes nothing");
        assert!(all_ops(&Waters::default(), false, Halo::Halo1).is_empty(), "no low ground, no water to change");
    }

    #[test]
    fn what_is_made_next_is_halo_3_s_until_it_is_said() {
        let mut app = App::new();
        assert_eq!((app.water_next_of(), app.water_picked_of(), app.water_all_of()), (Halo::Halo3, Some(Halo::Halo3), None));
        app.water_picked_is(Halo::Halo1).unwrap();
        assert_eq!(app.water_next_of(), Halo::Halo1);
        assert_eq!(app.water_all_is(Halo::Halo2), Err("Open a level first".to_owned()));
        assert_eq!(app.water_next_of(), Halo::Halo1, "refused, it changes nothing");
    }
}
