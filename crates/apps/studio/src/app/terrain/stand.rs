//! What stands on the ground goes up and down with it, and the floor plate a
//! ground takes the place of (docs/apps/studio/ground.md, "What stands on
//! it"). Placements are the scenario's, so this is an edit of the level, saved
//! with it, beside the step in the ground's own file.

#[cfg(feature = "native")]
use blockout_build::{Brush, Document, Form};
#[cfg(feature = "native")]
use forge_shapes::Shape;
use ground_edit::{Edit, Ground, Look};

#[cfg(feature = "native")]
use super::sheet::Recipe;
use crate::app::App;
use crate::viewport::desk::DeskMut;

/// A floor plate is at least this long and wide, in world units: a smaller
/// one is a step or a roof.
#[cfg(feature = "native")]
const PLATE: f32 = 16.0;
/// How far over the plate it takes the place of a ground is laid. The running
/// game draws the plate until the map is built, and two floors at one height
/// flicker.
#[cfg(feature = "native")]
const OVER: f32 = 0.02;

/// What things stood on before the ground under them was another.
#[derive(Clone, Debug)]
pub(super) enum Stood {
    Ground(Box<Ground>),
    /// Floor plates, by their bounds.
    Plates(Vec<[[f32; 2]; 3]>),
}

impl Stood {
    pub(super) fn on(ground: &Ground) -> Stood {
        Stood::Ground(Box::new(ground.clone()))
    }

    fn height(&self, at: [f32; 2]) -> Option<f32> {
        match self {
            Stood::Ground(ground) => ground.at_place(at).map(|p| p.z),
            Stood::Plates(plates) => {
                let under = |b: &&[[f32; 2]; 3]| (0..2).all(|a| (b[a][0]..=b[a][1]).contains(&at[a]));
                plates.iter().filter(under).map(|b| b[2][1]).reduce(f32::max)
            }
        }
    }
}

/// The floor plates of a block-out: the lowest level floors that are too
/// large to be a part of something.
#[cfg(feature = "native")]
fn plates(doc: &Document) -> Vec<&Brush> {
    let flat = |b: &&Brush| {
        let floor = b.shape == Shape::FloorPlate || b.kind.as_deref() == Some("floor");
        floor && b.form == Form::Structure && b.yaw == 0.0 && b.size[..2].iter().all(|s| f32::from(*s) / 100.0 >= PLATE)
    };
    let top = |b: &Brush| b.bounds()[2][1];
    let Some(lowest) = doc.brushes.iter().filter(flat).map(top).reduce(f32::min) else { return Vec::new() };
    doc.brushes.iter().filter(flat).filter(|b| top(b) - lowest <= 0.05).collect()
}

impl DeskMut<'_> {
    /// Whatever stood on `was` stands on the ground as it is now.
    fn terrain_carry(&mut self, was: &Stood) {
        if self.session.scenario().is_none() {
            return;
        }
        let key = match self.terrain.carry {
            Some(key) => key,
            None => self.session.new_key(),
        };
        self.terrain.carry = Some(key);
        let Some(sheet) = &self.terrain.sheet else { return };
        let now = |at: [f32; 2]| sheet.ground().at_place(at).map(|p| p.z);
        if let Err(why) = self.session.carry(&|at| was.height(at), &now, Some(key)) {
            self.error(format!("what stands on the ground stays where it was: {why}"));
        }
    }

    /// What was kept of the ground or the plates before is stood on what is
    /// there now. While a sheet is opening it waits for it.
    pub(super) fn terrain_stand(&mut self) {
        if self.terrain.sheet.is_none() {
            return;
        }
        if let Some(was) = self.terrain.stood.take() {
            self.terrain_carry(&was);
        }
    }

    /// The ground was changed, and `back` takes the change back: what stood on
    /// it goes along.
    pub(super) fn terrain_moved(&mut self, back: &Edit) {
        let Some(sheet) = &self.terrain.sheet else { return };
        let mut was = sheet.ground().clone();
        match was.replay(back) {
            Ok(_) => self.terrain_carry(&Stood::Ground(Box::new(was))),
            Err(why) => self.error(format!("what stands on the ground stays where it was: {why}")),
        }
    }
}

#[cfg(feature = "native")]
impl App {
    /// Reads the open map's block-out, which says whether it has a floor
    /// plate. A level that is no map made here has none.
    pub(crate) fn terrain_see_plates(&mut self) -> Result<(), String> {
        if self.opened_package().is_none() {
            return Ok(());
        }
        self.blockout_follow(None).map_err(|e| e.message)
    }

    /// The floor plates of the open map a ground can take the place of, as
    /// its block-out was last read ([`Self::terrain_see_plates`]).
    pub fn terrain_plates(&self) -> Vec<&Brush> {
        let open = self.opened_package().is_some() && self.blockout.map() == self.opened_package();
        self.blockout.doc().filter(|_| open).map_or_else(Vec::new, plates)
    }

    /// The sheet a level without one starts with. When it is to take the place
    /// of the floor plate it lies where that is.
    pub(crate) fn terrain_first_sheet(&mut self, take_plate: bool) -> Recipe {
        let mut first = self.desk_mut().terrain_first();
        if take_plate && let Some(top) = self.terrain_plates().iter().map(|b| b.bounds()[2][1]).reduce(f32::max) {
            first.z = top + OVER;
        }
        first
    }

    /// Takes the floor plate away, as one step of the block-out, and stands
    /// what was on it on the ground. Returns the brushes that went.
    pub(crate) fn terrain_take_plates(&mut self) -> Result<Vec<String>, String> {
        self.terrain_see_plates()?;
        let found = self.terrain_plates();
        let ids: Vec<String> = found.iter().map(|b| b.id.clone()).collect();
        let bounds: Vec<_> = found.iter().map(|b| b.bounds()).collect();
        if ids.is_empty() {
            return Err("this level has no floor plate".into());
        }
        if self.terrain.opening().is_none() {
            self.desk_mut().terrain_ready()?;
        }
        self.blockout.edit(&self.tool_store(), |doc| {
            let mut next = doc.clone();
            next.brushes.retain(|b| !ids.contains(&b.id));
            Ok((next, "take the floor plate away".into(), ()))
        })?;
        if self.blockout.selected.as_ref().is_some_and(|id| ids.contains(id)) {
            self.blockout.selected = None;
        }
        self.terrain.stood = Some(Stood::Plates(bounds));
        self.desk_mut().terrain_stand();
        Ok(ids)
    }

    /// Lays a level's first ground, in place of its floor plate when it has
    /// one and `take_plate` says so.
    pub(crate) fn terrain_lay_first(&mut self, take_plate: bool) -> Result<(), String> {
        self.terrain_see_plates()?;
        let take = take_plate && !self.terrain_plates().is_empty();
        let first = self.terrain_first_sheet(take).dressed(Look::FIRST).map_err(|e| e.to_string())?;
        self.desk_mut().terrain_lay(first)?;
        if take {
            self.terrain_take_plates()?;
        }
        Ok(())
    }
}

/// The browser's: only a map made here has a block-out, and one is made
/// where the whole disc is read.
#[cfg(not(feature = "native"))]
impl App {
    pub fn terrain_plates(&self) -> [&'static str; 0] {
        []
    }

    pub(crate) fn terrain_take_plates(&mut self) -> Result<Vec<String>, String> {
        Err("this level has no floor plate".into())
    }

    pub(crate) fn terrain_lay_first(&mut self, _take_plate: bool) -> Result<(), String> {
        let mut desk = self.desk_mut();
        let first = desk.terrain_first().dressed(Look::FIRST).map_err(|e| e.to_string())?;
        desk.terrain_lay(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Action;
    use crate::app::shell_tests::{Temp, level_app};
    use crate::app::terrain::{Op, Stroke};
    use ground_edit::Brush as Bristle;
    use scenario_edit::{BlockKind, Value};

    const FLOOR: &str = "
grid: 16
brushes:
  - { id: floor, kind: floor, shape: floor_plate, size: [2048, 2048, 16], at: [-10.24, -10.24, -0.16] }
  - { id: step, kind: floor, shape: floor_plate, size: [512, 512, 16], at: [4, 4, 1] }
  - { id: roof, kind: floor, shape: floor_plate, size: [2048, 2048, 16], at: [-10, -10, 6] }
";

    fn doc() -> Document {
        Document::parse(FLOOR).unwrap()
    }

    #[test]
    fn the_plate_is_the_lowest_large_floor() {
        let doc = doc();
        assert_eq!(plates(&doc).iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["floor"]);
        assert!(plates(&Document { brushes: Vec::new(), ..doc }).is_empty());
    }

    #[test]
    fn a_plate_holds_things_up_inside_its_edges_only() {
        let stood = Stood::Plates(vec![[[-1.0, 1.0], [-2.0, 2.0], [-0.16, 0.0]], [[0.0, 1.0], [0.0, 1.0], [0.0, 3.0]]]);
        assert_eq!(
            (stood.height([-0.5, 1.5]), stood.height([0.5, 0.5]), stood.height([2.0, 0.0])),
            (Some(0.0), Some(3.0), None)
        );
    }

    /// The invented map as a map made here, with a weapon on its plate at the
    /// middle.
    fn yard(t: &Temp) -> App {
        let mut app = level_app(&t.0);
        app.opened_package = Some("yard".into());
        let at = content::store::maps_dir(&app.data_root()).join("yard").join("sources").join("yard");
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join(starter_map::BLOCKOUT_FILE), FLOOR).unwrap();
        let (field, value) = ("position".to_owned(), Value::Vec3([0.0, 0.0, 0.05]));
        app.dispatch(Action::SetField { block: BlockKind::Weapons, index: 0, field, value, merge: None });
        assert_eq!(weapon(&app), 0.05);
        app
    }

    fn weapon(app: &App) -> f32 {
        app.session.scenario().unwrap().get(BlockKind::Weapons, 0, "position").unwrap().as_vec3().unwrap()[2]
    }

    #[test]
    fn what_stands_on_ground_that_goes_is_counted_and_stays() {
        let t = Temp::new("terrain-adrift");
        let mut app = yard(&t);
        app.desk_mut().terrain_lay(Recipe { at: [-1, -1], blocks: [2, 2], z: 0.0, steps: Vec::new(), pools: Vec::new() }).unwrap();
        for _ in 0..200 {
            app.desk_mut().terrain_tick();
        }
        let size = |at, blocks| ground_edit::Resize { at, blocks };
        let things = |app: &mut App, to| app.desk_mut().terrain_loses(to).unwrap().things;
        assert_eq!(things(&mut app, size([-1, -1], [3, 2])), 0, "larger, nothing goes");
        // The weapon is at the corner the four blocks share, which any keeps.
        assert_eq!(things(&mut app, size([-1, -1], [1, 1])), things(&mut app, size([0, 0], [1, 1])));
        let (field, value) = ("position".to_owned(), Value::Vec3([-3.0, -3.0, 0.05]));
        let before = things(&mut app, size([0, -1], [1, 2]));
        app.dispatch(Action::SetField { block: BlockKind::Weapons, index: 0, field, value, merge: None });
        assert_eq!(things(&mut app, size([0, -1], [1, 2])), before + 1);
        app.desk_mut().terrain_resize(size([0, -1], [1, 2])).unwrap();
        assert_eq!(weapon(&app), 0.05, "it stays where it is");
    }

    #[test]
    fn a_ground_takes_the_plates_place_and_what_stood_there_follows_it() {
        let t = Temp::new("terrain-plate");
        let mut app = yard(&t);
        assert!(
            app.terrain_take_plates().unwrap_err().contains("no ground sheet"),
            "it would leave nothing to stand on"
        );
        let first = app.terrain_first_sheet(true);
        assert!((first.z - OVER).abs() < 1e-5, "{}", first.z);
        app.desk_mut().terrain_lay(Recipe { at: [-1, -1], blocks: [2, 2], ..first }).unwrap();
        assert_eq!(app.terrain_take_plates().unwrap(), ["floor"]);
        for _ in 0..200 {
            app.desk_mut().terrain_tick();
        }
        assert!((weapon(&app) - 0.07).abs() < 0.01, "{}", weapon(&app));
        assert_eq!(app.blockout.doc().unwrap().brushes.len(), 2, "the step and the roof are no ground");

        let hill = Stroke::new(Bristle::Raise { by: 4.0 }, vec![[0.0, 0.0]], 6.0);
        app.desk_mut().terrain_do("Raise", vec![Op::Stroke(hill)]).unwrap();
        assert!((weapon(&app) - 4.07).abs() < 0.03, "{}", weapon(&app));
        app.desk_mut().terrain_undo_redo(true);
        assert!((weapon(&app) - 0.07).abs() < 0.01, "{}", weapon(&app));
        app.desk_mut().terrain_undo_redo(false);
        assert!((weapon(&app) - 4.07).abs() < 0.03, "{}", weapon(&app));

        // Lifted by its arrow, the hill is another and still one step.
        app.desk_mut().terrain_lift(4.0);
        app.desk_mut().terrain_drag([0.0, 0.0, 6.0]);
        app.desk_mut().terrain_up();
        assert!((weapon(&app) - 6.07).abs() < 0.03, "{}", weapon(&app));
    }
}
