//! The plants laid on the open map (docs/tools/scenario-edit/plants-document.md):
//! laid and taken off as undo steps, and read from and written to a
//! package's plants document.
use content::plants_doc::{Plants, PlantsDoc};

use super::*;

impl Session {
    /// The plants laid on the open map, besides its own; none with no map.
    pub fn plants(&self) -> Option<&Plants> {
        self.doc.as_ref().map(|d| d.scenario.plants())
    }

    /// The plants document of the open map: none with no plants laid.
    pub fn plants_doc(&self) -> Result<Option<PlantsDoc>> {
        let doc = self.doc.as_ref().ok_or(Error::Save("no map is open"))?;
        doc.scenario.plants_doc(&doc.name)
    }

    /// Whether the laid plants differ from those last saved.
    pub fn plants_unsaved(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| *d.scenario.plants() != d.saved_plants)
    }

    /// Lay what `plants` says on the map just opened. It counts as saved,
    /// and undo stops at it. A document that does not fit the map is
    /// refused and the map stays as it opened.
    pub fn open_plants(&mut self, plants: &PlantsDoc) -> Result<()> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        doc.scenario.load_plants(plants)?;
        doc.saved_plants = doc.scenario.plants().clone();
        doc.opened_plants = doc.saved_plants.clone();
        Ok(())
    }

    /// The plants [`Self::open_plants`] laid, whatever was done with them
    /// since. A map built with their document has them of its own too, so
    /// a picture of it leaves its own out where these stand.
    pub fn opened_plants(&self) -> Option<&Plants> {
        self.doc.as_ref().map(|d| &d.opened_plants)
    }

    /// Take off the laid plants `gone` says, by set and place, as one undo
    /// step. Answers how many: with none there is no step.
    pub fn take_plants(&mut self, gone: impl Fn(&str, [f32; 3]) -> bool) -> Result<usize> {
        let was = self.plants().ok_or(Error::Save("no map is open"))?;
        let next = was.without(gone);
        let n = was.count() - next.count();
        if n > 0 {
            self.apply(Command {
                label: format!("Take off {n} plant{}", if n == 1 { "" } else { "s" }),
                ops: vec![crate::edit::Op::Plants(next)],
                merge: None,
            })?;
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use content::plants_doc::PlantRow;

    use super::*;
    use crate::edit::Op;
    use crate::fixture::fixture;

    fn row(x: f32) -> PlantRow {
        PlantRow {
            at: [x, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            turn: 0.0,
            size: 0.0,
            tint: 0.0,
        }
    }

    #[test]
    fn a_map_with_plants_is_unsaved_until_a_package_has_them() {
        let dir = std::env::temp_dir().join(format!("scenario-edit-plants-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("source.map");
        std::fs::write(&path, fixture()).unwrap();
        let mut ed = Session::new();
        ed.build_scenes = false;
        ed.open(MapSource::file(&path)).unwrap();
        assert_eq!(ed.plants_doc().unwrap(), None);
        let next = ed.plants().unwrap().with("DECR:reeds", &[row(1.0), row(9.0)]);
        ed.apply(Command {
            label: "Plants".into(),
            ops: vec![Op::Plants(next)],
            merge: None,
        })
        .unwrap();
        assert!(ed.is_dirty());
        // The whole map does not write them, so they are still unsaved.
        ed.save_as(dir.join("out.map")).unwrap();
        assert!(ed.is_dirty());
        // A save that lays them in what it wrote has them.
        let was = ed.plants().unwrap().clone();
        let job = ed.file_save(dir.join("with.map")).unwrap().with_finish(std::sync::Arc::new(|bytes: Vec<u8>| Ok::<_, String>(bytes)));
        let job = job.with_plants();
        ed.take_plants(|_, at| at[0] > 5.0).unwrap();
        let saved = job.write().unwrap();
        assert!(ed.landed(&job, &saved));
        assert!(ed.is_dirty(), "one was taken off since");
        assert!(ed.undo());
        assert_eq!(ed.plants(), Some(&was));
        assert!(!ed.is_dirty());
        ed.take_plants(|_, at| at[0] > 5.0).unwrap();
        assert!(ed.undo());
        let doc = ed.plants_doc().unwrap().unwrap();
        ed.mark_saved();
        assert!(!ed.is_dirty());
        assert_eq!(ed.take_plants(|_, at| at[0] > 100.0).unwrap(), 0);
        assert!(!ed.is_dirty(), "none taken off is no step");
        assert_eq!(ed.take_plants(|_, at| at[0] < 5.0).unwrap(), 1);
        assert!(ed.is_dirty());
        assert!(ed.undo());
        assert!(!ed.is_dirty());

        ed.open(MapSource::file(&path)).unwrap();
        assert_eq!(ed.plants().unwrap().count(), 0);
        ed.open_plants(&doc).unwrap();
        assert!(!ed.is_dirty());
        assert!(!ed.undo(), "undo stops at the level as it opened");
        assert_eq!(ed.plants().unwrap().count(), 2);
        assert_eq!(ed.opened_plants().unwrap(), &doc.plants);
        ed.take_plants(|_, _| true).unwrap();
        ed.mark_saved();
        assert_eq!(ed.opened_plants().unwrap(), &doc.plants, "a map built with it still has them");
        ed.open(MapSource::file(&path)).unwrap();
        assert!(ed.opened_plants().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
