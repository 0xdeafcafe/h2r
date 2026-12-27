//! The open level's own air and the mist over it
//! (docs/tools/scenario-edit/fog-document.md). They are no fields of the
//! scenario: a package's fog document keeps them, and its build writes them
//! in the skies and the structures. A save of the whole map does not.
use content::fog_doc::{DRIFTS, FogDoc, LevelFog};

use super::*;

impl Scenario {
    /// The fog the level has besides the map's own.
    pub fn fog(&self) -> &LevelFog {
        &self.fog
    }

    /// The map's own drifting fogs, as [`content::fog_doc::DriftSheets`]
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

    /// Make the level's own fog `next`, and return what it was, for an undo.
    /// Refused, with [`LevelFog::problem`]'s sentence, for one no build
    /// writes. A change with an undo of its own is [`crate::edit::Op::Fog`].
    pub fn set_fog(&mut self, next: LevelFog) -> Result<LevelFog> {
        if let Some(why) = next.problem() {
            return Err(Error::Declined(why));
        }
        Ok(std::mem::replace(&mut self.fog, next.rounded()))
    }

    /// The fog document for map `map`: none with no fog of its own.
    pub fn fog_doc(&self, map: &str) -> Result<Option<FogDoc>> {
        if self.fog.is_empty() {
            return Ok(None);
        }
        Ok(Some(FogDoc {
            map: map.to_owned(),
            scenario: self.level_tag()?,
            fog: self.fog.clone(),
        }))
    }

    /// Give a level with no fog of its own what `doc` says. A document for
    /// another scenario is refused, and changes nothing.
    pub fn load_fog(&mut self, doc: &FogDoc) -> Result<()> {
        if !self.fog.is_empty() {
            return Err(Error::Declined(
                "the level has a fog of its own already".into(),
            ));
        }
        let tag = self.level_tag()?;
        if !doc.scenario.eq_ignore_ascii_case(&tag) {
            return Err(Error::Declined(format!(
                "the fog is for {}, and the map's scenario is {tag}",
                doc.scenario
            )));
        }
        self.set_fog(doc.fog.clone()).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use content::fog_doc::LevelMist;
    use map::Map;

    use super::*;
    use crate::edit::{Command, History, Op};
    use crate::fixture::fixture_with_volumes;

    fn read() -> Scenario {
        Scenario::read(&mut Map::from_reader(Cursor::new(fixture_with_volumes())).unwrap()).unwrap()
    }

    fn mist(height: f32) -> LevelFog {
        let mist = LevelMist {
            hidden: false,
            height: height.into(),
            colour: [0.4, 0.6, 0.2].into(),
            thickest: 0.75,
            sight: 9.0.into(),
            amount: 1.0.into(),
            deep: 2.5,
            sheets: None,
            body: Default::default(),
        };
        LevelFog {
            mist: Some(mist),
            ..LevelFog::default()
        }
    }

    fn give(next: LevelFog, merge: Option<u64>) -> Command {
        Command {
            label: "Mist".into(),
            ops: vec![Op::Fog(next)],
            merge,
        }
    }

    #[test]
    fn a_fog_is_given_undone_and_read_back() {
        let (mut s, mut h) = (read(), History::default());
        assert_eq!(s.fog_doc("example").unwrap(), None);
        h.apply(&mut s, give(mist(1.0), Some(7))).unwrap();
        h.apply(&mut s, give(mist(2.0), Some(7))).unwrap();
        assert!(
            !s.is_modified(),
            "a save of the whole map does not write it"
        );
        assert_eq!(s.edits_beyond_lines(), ["fog"]);

        let doc = s.fog_doc("example").unwrap().unwrap();
        let doc = FogDoc::parse(&doc.to_toml().unwrap()).unwrap();
        let mut back = read();
        back.load_fog(&doc).unwrap();
        assert_eq!(back.fog(), &mist(2.0));
        assert!(back.load_fog(&doc).is_err(), "it has one");
        let other = FogDoc {
            scenario: "scnr:elsewhere".into(),
            ..doc
        };
        assert!(read().load_fog(&other).is_err());

        h.undo(&mut s).unwrap();
        assert!(s.fog().is_empty(), "a drag is one step");
        h.redo(&mut s).unwrap();
        assert_eq!(s.fog(), &mist(2.0));
        assert!(h.apply(&mut s, give(mist(f32::NAN), None)).is_err());
        h.apply(&mut s, give(LevelFog::default(), None)).unwrap();
        assert!(s.edits_beyond_lines().is_empty());
    }
}
