//! The mist over the whole open level
//! (docs/tools/scenario-edit/mist-document.md). It is no field of the
//! scenario: a package's mist document keeps it, and its build lays it in
//! the structures. A save of the whole map does not write it.
use content::mist_doc::{DRIFTS, LevelMist, MistDoc};

use super::*;

impl Scenario {
    /// The mist over the level, besides any the map has.
    pub fn mist(&self) -> Option<&LevelMist> {
        self.mist.as_ref()
    }

    /// The map's own drifting fogs, as [`content::mist_doc::DriftSheets`]
    /// names one, by name.
    pub fn drifting_fogs(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .tags
            .values()
            .filter(|t| t.group.0 == *b"fpch")
            .filter_map(|t| Some(format!("{DRIFTS}{}", t.name.as_deref()?)))
            .collect();
        out.sort();
        out
    }

    /// Make the mist `next`, and return what it was, for an undo. Refused,
    /// with [`LevelMist::problem`]'s sentence, for one no build lays.
    pub(crate) fn set_mist(&mut self, next: Option<LevelMist>) -> Result<Option<LevelMist>> {
        if let Some(why) = next.as_ref().and_then(LevelMist::problem) {
            return Err(Error::Declined(why));
        }
        Ok(std::mem::replace(&mut self.mist, next.map(LevelMist::rounded)))
    }

    /// The mist document for map `map`: none with no mist.
    pub fn mist_doc(&self, map: &str) -> Result<Option<MistDoc>> {
        let Some(mist) = &self.mist else { return Ok(None) };
        Ok(Some(MistDoc {
            map: map.to_owned(),
            scenario: self.level_tag()?,
            mist: mist.clone(),
        }))
    }

    /// Lay what `doc` says over a level with no mist. A document for another
    /// scenario is refused, and changes nothing.
    pub fn load_mist(&mut self, doc: &MistDoc) -> Result<()> {
        if self.mist.is_some() {
            return Err(Error::Declined("the level has a mist already".into()));
        }
        let tag = self.level_tag()?;
        if !doc.scenario.eq_ignore_ascii_case(&tag) {
            return Err(Error::Declined(format!(
                "the mist is for {}, and the map's scenario is {tag}",
                doc.scenario
            )));
        }
        self.set_mist(Some(doc.mist.clone())).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use map::Map;

    use super::*;
    use crate::edit::{Command, History, Op};
    use crate::fixture::fixture_with_volumes;

    fn read() -> Scenario {
        Scenario::read(&mut Map::from_reader(Cursor::new(fixture_with_volumes())).unwrap()).unwrap()
    }

    fn mist(height: f32) -> LevelMist {
        LevelMist {
            height,
            colour: [0.4, 0.6, 0.2],
            thickest: 0.75,
            sight: 9.0,
            deep: 2.5,
            sheets: None,
        }
    }

    fn lay(next: Option<LevelMist>, merge: Option<u64>) -> Command {
        Command {
            label: "Mist".into(),
            ops: vec![Op::Mist(next)],
            merge,
        }
    }

    #[test]
    fn a_mist_is_laid_undone_and_read_back() {
        let (mut s, mut h) = (read(), History::default());
        assert_eq!(s.mist_doc("example").unwrap(), None);
        h.apply(&mut s, lay(Some(mist(1.0)), Some(7))).unwrap();
        h.apply(&mut s, lay(Some(mist(2.0)), Some(7))).unwrap();
        assert!(!s.is_modified(), "a save of the whole map does not write it");
        assert_eq!(s.edits_beyond_lines(), ["mist"]);

        let doc = s.mist_doc("example").unwrap().unwrap();
        let doc = MistDoc::parse(&doc.to_toml().unwrap()).unwrap();
        let mut back = read();
        back.load_mist(&doc).unwrap();
        assert_eq!(back.mist(), Some(&mist(2.0)));
        assert!(back.load_mist(&doc).is_err(), "a level has one");
        let other = MistDoc {
            scenario: "scnr:elsewhere".into(),
            ..doc
        };
        assert!(read().load_mist(&other).is_err());

        h.undo(&mut s).unwrap();
        assert_eq!(s.mist(), None, "a drag is one step");
        h.redo(&mut s).unwrap();
        assert_eq!(s.mist(), Some(&mist(2.0)));
        assert!(h.apply(&mut s, lay(Some(mist(f32::NAN)), None)).is_err());
        h.apply(&mut s, lay(None, None)).unwrap();
        assert_eq!(s.edits_beyond_lines(), [""; 0]);
    }
}
