//! The open map's flocks (docs/tools/scenario-edit/creatures-document.md):
//! changed as undo steps, and read from and written to a package's
//! creatures document. What a flock's area is, a trigger volume, is drawn
//! and moved with it here.
use content::creatures_doc::{CreaturesDoc, Flock};

use super::*;
use crate::edit::Op;
use crate::volumes::{self, Frame, VolumeKind};

const NO_BOX: Error = Error::Value(
    "frame",
    "needs a finite origin, a positive size and two directions that are not parallel",
);

impl Session {
    /// The open map's flocks, its own among them; none with no map.
    pub fn flocks(&self) -> &[Flock] {
        self.doc.as_ref().map_or(&[], |d| d.scenario.flocks())
    }

    /// The creatures document of the open map: none while the flocks are
    /// the map's own.
    pub fn creatures_doc(&self) -> Result<Option<CreaturesDoc>> {
        let doc = self.doc.as_ref().ok_or(Error::Save("no map is open"))?;
        doc.scenario.creatures_doc(&doc.name)
    }

    /// Make the flocks of the map just opened what `creatures` says. It
    /// counts as saved, and undo stops at it. A document that does not fit
    /// the map is refused and the map stays as it opened.
    pub fn open_creatures(&mut self, creatures: &CreaturesDoc) -> Result<()> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        doc.scenario.load_creatures(creatures)?;
        doc.saved_flocks = doc.scenario.flocks().to_vec();
        Ok(())
    }

    /// The flocks as they are now are in a file: what else was changed stays
    /// unsaved.
    pub fn mark_flocks_saved(&mut self) {
        if let Some(doc) = self.doc.as_mut() {
            doc.saved_flocks = doc.scenario.flocks().to_vec();
        }
    }

    /// Edit the flocks as one undo step, or merged into the last with the
    /// same `merge` key (one drag). `edit` changes a copy; an edit that
    /// changes nothing is no step.
    pub fn edit_flocks<T>(&mut self, label: &str, merge: Option<u64>, edit: impl FnOnce(&mut Vec<Flock>) -> Result<T>) -> Result<T> {
        let was = self.scenario_or_closed()?.flocks();
        let mut next = was.to_vec();
        let out = edit(&mut next)?;
        if next != was {
            self.apply(Command {
                label: label.to_owned(),
                ops: vec![Op::Flocks(next)],
                merge,
            })?;
        }
        Ok(out)
    }

    /// Give flock `index` the box `frame` to stay in, as one undo step: its
    /// area takes it, and a flock with none gets a trigger volume of its
    /// own. Answers the volume.
    pub fn flock_area(&mut self, index: usize, frame: &Frame, merge: Option<u64>) -> Result<usize> {
        let s = self.scenario_or_closed()?;
        let flock = s
            .flocks()
            .get(index)
            .ok_or_else(|| Error::Declined(format!("no flock {index}")))?;
        let count = s.volume_block(VolumeKind::Trigger).len();
        if let Some(area) = usize::try_from(flock.area).ok().filter(|a| *a < count) {
            self.edit_volume_frame(area, frame, merge)?;
            return Ok(area);
        }
        let mut next = s.flocks().to_vec();
        let mut ops = self.area_ops(&next[index].name, frame)?;
        next[index].area = i16::try_from(count).map_err(|_| Error::Declined("the trigger volume block is full".into()))?;
        ops.push(Op::Flocks(next));
        self.apply(Command {
            label: "Flock area".into(),
            ops,
            merge: None,
        })?;
        Ok(count)
    }

    /// Add `flock`, with a trigger volume at `area` of its own to stay in
    /// when there is one, as one undo step. Answers its index.
    pub fn add_flock(&mut self, mut flock: Flock, area: Option<&Frame>) -> Result<usize> {
        let s = self.scenario_or_closed()?;
        let mut next = s.flocks().to_vec();
        let index = next.len();
        let mut ops = Vec::new();
        if let Some(frame) = area {
            let count = s.volume_block(VolumeKind::Trigger).len();
            flock.area = i16::try_from(count).map_err(|_| Error::Declined("the trigger volume block is full".into()))?;
            ops = self.area_ops(&flock.name, frame)?;
        }
        let label = format!("Add flock {}", flock.name);
        next.push(flock);
        ops.push(Op::Flocks(next));
        self.apply(Command {
            label,
            ops,
            merge: None,
        })?;
        Ok(index)
    }

    /// What adds the area of flock `name`: a trigger volume at `frame`,
    /// named after it when the name is free.
    fn area_ops(&self, name: &str, frame: &Frame) -> Result<Vec<Op>> {
        if let Some(why) = self.volume_add_refusal(VolumeKind::Trigger) {
            return Err(Error::Declined(why));
        }
        let frame = frame.squared().ok_or(NO_BOX)?;
        let s = self.scenario_or_closed()?;
        let index = s.volume_block(VolumeKind::Trigger).len();
        let mut ops = vec![Op::VolumeAdd {
            kind: VolumeKind::Trigger,
            entry: volumes::trigger_entry(None, &frame),
        }];
        let name = format!("{name}_area");
        let taken = |v: &volumes::TriggerVolume| v.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&name));
        if name.len() <= 31 && !s.volumes.triggers.iter().any(taken) {
            ops.push(Op::VolumeName { index, name: Some(name) });
        }
        Ok(ops)
    }
}

#[cfg(test)]
mod tests {
    use content::creatures_doc::{MANNERS, Source};

    use super::*;
    use crate::fixture::fixture_with_volumes;

    fn gulls() -> Flock {
        let mut f = Flock {
            name: "gulls".into(),
            creature: r"crea:life\gull".into(),
            count: [2, 5],
            sources: vec![Source::default()],
            ..Flock::default()
        };
        f.go_about(&MANNERS[0]);
        f
    }

    fn gulls_in(area: i16) -> Flock {
        Flock { area, ..gulls() }
    }

    fn cube(x: f32) -> Frame {
        Frame::around([x, 0.0, 4.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [8.0, 8.0, 4.0]).unwrap()
    }

    fn open(name: &str) -> (std::path::PathBuf, Session) {
        let dir = std::env::temp_dir().join(format!("scenario-edit-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("source.map");
        std::fs::write(&path, fixture_with_volumes()).unwrap();
        let mut ed = Session::new();
        ed.build_scenes = false;
        ed.open(MapSource::file(&path)).unwrap();
        (dir, ed)
    }

    #[test]
    fn a_map_with_flocks_is_unsaved_until_a_package_has_them() {
        let (dir, mut ed) = open("flocks");
        assert_eq!(ed.creatures_doc().unwrap(), None);
        assert_eq!(ed.add_flock(gulls(), None).unwrap(), 0);
        assert!(ed.is_dirty());
        // The whole map does not write them, so they are still unsaved.
        ed.save_as(dir.join("out.map")).unwrap();
        assert!(ed.is_dirty());
        let doc = ed.creatures_doc().unwrap().unwrap();
        ed.mark_saved();
        assert!(!ed.is_dirty());
        ed.edit_flocks("none", None, |_| Ok(())).unwrap();
        assert!(!ed.is_dirty(), "nothing changed is no step");
        ed.edit_flocks("more", None, |f| {
            f[0].count = [3, 9];
            Ok(())
        })
        .unwrap();
        assert!(ed.is_dirty());
        assert!(ed.undo());
        assert!(!ed.is_dirty());

        ed.open(MapSource::file(dir.join("source.map"))).unwrap();
        assert!(ed.flocks().is_empty());
        ed.open_creatures(&doc).unwrap();
        assert!(!ed.is_dirty());
        assert!(!ed.undo(), "undo stops at the level as it opened");
        assert_eq!(ed.flocks(), [gulls()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A document that saves its tags by themselves counts the level's own
    /// edits alone, in whatever order the two were made.
    #[test]
    fn a_level_edit_undone_after_a_tag_edit_leaves_the_level_unchanged() {
        let (dir, mut ed) = open("level-dirty");
        ed.remove_entry(BlockKind::Weapons, 0).unwrap();
        assert!(ed.is_level_dirty());
        ed.set_tag_strings(vec!["a_new_name".to_owned()]).unwrap();
        assert!(ed.undo());
        assert!(ed.is_dirty() && !ed.is_level_dirty(), "the tags' edit alone is left");
        assert!(ed.redo() && ed.is_level_dirty());
        ed.mark_saved();
        assert!(!ed.is_dirty() && !ed.is_level_dirty());
        assert!(ed.undo() && ed.is_level_dirty(), "the file has it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The level's geometry and what is placed on it can be saved apart.
    #[test]
    fn geometry_and_placements_count_as_saved_by_themselves() {
        let (dir, mut ed) = open("level-geometry-dirty");
        ed.remove_entry(BlockKind::Weapons, 0).unwrap();
        let writes = crate::GeometryChanges { refusal: Some("not yet".to_owned()), ..Default::default() };
        ed.set_geometry_changes(writes.clone()).unwrap();
        ed.mark_placed_saved();
        assert!(ed.is_geometry_dirty() && ed.is_level_dirty());
        ed.mark_geometry_saved(writes);
        assert!(!ed.is_geometry_dirty() && !ed.is_level_dirty());
        assert!(ed.undo() && !ed.is_geometry_dirty() && ed.is_level_dirty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What a page keeps of a level: its flocks, and the boxes they stay in.
    #[test]
    fn flocks_come_back_with_their_boxes_and_no_other_edit() {
        let (dir, mut ed) = open("flock-volumes");
        let volumes = |ed: &Session| -> Vec<_> {
            ed.scenario().unwrap().volumes.triggers.iter().map(|v| (v.name.clone(), v.frame)).collect()
        };
        let things = ed.markers().len();
        assert_eq!(ed.volumes_doc().unwrap(), None);
        ed.remove_entry(BlockKind::Weapons, 0).unwrap();
        assert_eq!(ed.volumes_doc().unwrap(), None, "the thing that went is not in it");
        ed.add_flock(gulls(), Some(&cube(0.0))).unwrap();
        let (boxes, flocks) = (ed.volumes_doc().unwrap().unwrap(), ed.creatures_doc().unwrap().unwrap());
        let had = volumes(&ed);
        ed.mark_flocks_saved();
        assert!(ed.is_dirty(), "the rest is in no file");

        ed.open(MapSource::file(dir.join("source.map"))).unwrap();
        ed.open_level(&boxes).unwrap();
        ed.open_creatures(&flocks).unwrap();
        assert!(!ed.is_dirty());
        assert_eq!((volumes(&ed), ed.flocks()), (had, &[gulls_in(2)][..]));
        assert_eq!(ed.markers().len(), things);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_flock_and_its_area_are_one_step() {
        let (dir, mut ed) = open("flock-area");
        let count = |ed: &Session| ed.scenario().unwrap().volume_block(VolumeKind::Trigger).len();
        let was = count(&ed);
        ed.add_flock(gulls(), Some(&cube(0.0))).unwrap();
        assert_eq!((count(&ed), ed.flocks()[0].area), (was + 1, was as i16));
        let volumes = |ed: &Session| ed.scenario().unwrap().volumes.triggers.clone();
        assert_eq!(volumes(&ed)[was].name.as_deref(), Some("gulls_area"));

        assert_eq!(ed.flock_area(0, &cube(20.0), None).unwrap(), was, "it has one: that one moves");
        assert_eq!((count(&ed), volumes(&ed)[was].frame.origin[0]), (was + 1, 16.0));
        assert!(ed.undo() && ed.undo());
        assert_eq!((count(&ed), ed.flocks().len()), (was, 0));

        ed.add_flock(gulls(), None).unwrap();
        assert_eq!(ed.flock_area(0, &cube(0.0), None).unwrap(), was);
        assert_eq!(ed.flocks()[0].area, was as i16);
        assert!(ed.undo());
        assert_eq!((count(&ed), ed.flocks()[0].area), (was, -1));
        assert!(ed.flock_area(4, &cube(0.0), None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
