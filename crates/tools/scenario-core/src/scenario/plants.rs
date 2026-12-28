//! The plants laid on the open level (docs/tools/scenario-edit/plants-document.md).
//! They are no rows of the scenario: a package's plants document keeps
//! them, and its build bakes them into the structure. A save of the whole
//! map does not write them.
use content::plants_doc::{Plants, PlantsDoc};

use super::*;

impl Scenario {
    /// The plants laid on the level, besides the map's own.
    pub fn plants(&self) -> &Plants {
        &self.plants
    }

    /// The decorator set tag `id` of the map is, as [`Plants`] names it;
    /// `None` for any other tag.
    pub fn plant_set(&self, id: TagId) -> Option<String> {
        let tag = self.tags.get(&id).filter(|t| t.group.0 == *b"DECR")?;
        Some(format!("{}{}", content::plants_doc::SET, tag.name.as_deref()?))
    }

    /// Make the laid plants `next`, and return what they were, for an undo.
    /// Refused, with [`Plants::problem`]'s sentence, for plants no build
    /// lays.
    pub(crate) fn set_plants(&mut self, next: Plants) -> Result<Plants> {
        if let Some(why) = next.problem() {
            return Err(Error::Declined(why));
        }
        Ok(std::mem::replace(&mut self.plants, next))
    }

    /// The plants document for map `map`: none with no plants laid.
    pub fn plants_doc(&self, map: &str) -> Result<Option<PlantsDoc>> {
        if self.plants.is_empty() {
            return Ok(None);
        }
        Ok(Some(PlantsDoc {
            map: map.to_owned(),
            scenario: self.level_tag()?,
            plants: self.plants.clone(),
            whole: false,
        }))
    }

    /// Lay what `doc` says on a level nobody laid plants on. A document for
    /// another scenario is refused, and changes nothing.
    pub fn load_plants(&mut self, doc: &PlantsDoc) -> Result<()> {
        if !self.plants.is_empty() {
            return Err(Error::Declined("the level has plants already".into()));
        }
        let tag = self.level_tag()?;
        if !doc.scenario.eq_ignore_ascii_case(&tag) {
            return Err(Error::Declined(format!(
                "the plants are for {}, and the map's scenario is {tag}",
                doc.scenario
            )));
        }
        self.set_plants(doc.plants.clone()).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use content::plants_doc::PlantRow;
    use map::Map;

    use super::*;
    use crate::edit::{Command, History, Op};
    use crate::fixture::fixture_with_volumes;

    fn read() -> Scenario {
        Scenario::read(&mut Map::from_reader(Cursor::new(fixture_with_volumes())).unwrap()).unwrap()
    }

    fn row(x: f32) -> PlantRow {
        PlantRow {
            at: [x, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            turn: 0.0,
            size: 1.0,
            tint: 0.0,
        }
    }

    fn lay(next: Plants) -> Command {
        Command {
            label: "Plants".into(),
            ops: vec![Op::Plants(next)],
            merge: None,
        }
    }

    #[test]
    fn plants_are_laid_undone_and_read_back() {
        let (mut s, mut h) = (read(), History::default());
        assert_eq!(s.plants_doc("example").unwrap(), None);
        let one = s.plants().with("DECR:reeds", &[row(1.0)]);
        h.apply(&mut s, lay(one.clone())).unwrap();
        let two = s.plants().with("DECR:moss", &[row(2.0)]);
        h.apply(&mut s, lay(two.clone())).unwrap();
        assert!(!s.is_modified(), "a save of the whole map writes none of them");
        assert_eq!(s.edits_beyond_lines(), ["plants"]);

        let doc = s.plants_doc("example").unwrap().unwrap();
        let doc = PlantsDoc::parse(&doc.to_toml().unwrap()).unwrap();
        let mut back = read();
        back.load_plants(&doc).unwrap();
        assert_eq!(back.plants(), &two);
        assert!(back.load_plants(&doc).is_err(), "they would be laid twice");
        let other = PlantsDoc {
            scenario: "scnr:elsewhere".into(),
            ..doc
        };
        assert!(read().load_plants(&other).is_err());

        h.undo(&mut s).unwrap();
        assert_eq!(s.plants(), &one);
        h.undo(&mut s).unwrap();
        assert!(s.plants().is_empty());
        h.redo(&mut s).unwrap();
        assert_eq!(s.plants(), &one);
    }

    #[test]
    fn plants_no_build_lays_are_refused() {
        let (mut s, mut h) = (read(), History::default());
        let set = s.expect_tag(map::FourCC(*b"DECR"), r"plants\reeds");
        assert_eq!(s.plant_set(set).as_deref(), Some(r"DECR:plants\reeds"));
        let other = s.expect_tag(map::FourCC(*b"scen"), r"plants\reeds");
        assert_eq!(s.plant_set(other), None);
        let next = s.plants().with("scen:rock", &[row(1.0)]);
        assert!(h.apply(&mut s, lay(next)).is_err());
        assert!(s.plants().is_empty());
    }
}
