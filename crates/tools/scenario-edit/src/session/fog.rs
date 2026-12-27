//! The open map's own fog (docs/tools/scenario-edit/fog-document.md): changed
//! as undo steps, and read from and written to a package's fog document.
use content::fog_doc::{FogDoc, LevelFog};

use super::*;

impl Session {
    /// The fog the open map has besides its own; none with no map.
    pub fn fog(&self) -> Option<&LevelFog> {
        self.doc.as_ref().map(|d| d.scenario.fog())
    }

    /// The fog document of the open map: none with no fog of its own.
    pub fn fog_doc(&self) -> Result<Option<FogDoc>> {
        let doc = self.doc.as_ref().ok_or(Error::Save("no map is open"))?;
        doc.scenario.fog_doc(&doc.name)
    }

    /// Give the map just opened what `fog` says. It counts as saved, and undo
    /// stops at it. A document that does not fit the map is refused and the
    /// map stays as it opened.
    pub fn open_fog(&mut self, fog: &FogDoc) -> Result<()> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        doc.scenario.load_fog(fog)?;
        doc.saved_fog = doc.scenario.fog().clone();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use content::fog_doc::LevelAir;

    use super::*;
    use crate::edit::Op;
    use crate::fixture::fixture;

    #[test]
    fn a_map_with_a_fog_is_unsaved_until_a_package_has_it() {
        let dir = std::env::temp_dir().join(format!("scenario-edit-fog-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("source.map");
        std::fs::write(&path, fixture()).unwrap();
        let mut ed = Session::new();
        ed.build_scenes = false;
        ed.open(MapSource::file(&path)).unwrap();
        assert!(ed.fog().unwrap().is_empty() && ed.fog_doc().unwrap().is_none());
        let clear = LevelFog {
            air: Some(LevelAir::default()),
            ..LevelFog::default()
        };
        ed.apply(Command {
            label: "Fog".into(),
            ops: vec![Op::Fog(clear.clone())],
            merge: None,
        })
        .unwrap();
        assert!(ed.is_dirty());
        let doc = ed.fog_doc().unwrap().unwrap();
        ed.mark_saved();
        assert!(!ed.is_dirty());
        assert!(ed.undo());
        assert!(ed.is_dirty(), "the package still has it");

        ed.open(MapSource::file(&path)).unwrap();
        assert!(ed.fog().unwrap().is_empty());
        ed.open_fog(&doc).unwrap();
        assert_eq!(ed.fog(), Some(&clear));
        assert!(
            !ed.is_dirty() && !ed.undo(),
            "undo stops at the level as it opened"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
