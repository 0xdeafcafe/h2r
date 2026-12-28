//! A step of the level put back on its own, whatever was done since
//! ([`crate::edit::History::put_back`]).
use crate::edit::{Command, Reach};

use super::Session;

impl Session {
    /// The steps that were put back, each with the step that did it, while
    /// both stand.
    pub fn put_back_steps(&self) -> impl Iterator<Item = (u64, u64)> {
        self.doc.iter().flat_map(|doc| doc.history.put_back_steps())
    }

    /// Why step `serial` can't be put back now.
    pub fn put_back_refusal(&self, serial: u64) -> Option<String> {
        if let Some(why) = self.held {
            return Some(why.to_owned());
        }
        let Some(doc) = &self.doc else { return Some("No level is open".into()) };
        doc.history.put_back(&doc.scenario, serial).err()
    }

    /// Puts step `serial` back as a step called `label`, which Undo takes
    /// like any other. The new step's number.
    pub fn put_back(&mut self, serial: u64, label: String) -> Result<u64, String> {
        if let Some(why) = self.put_back_refusal(serial) {
            return Err(why);
        }
        let doc = self.doc.as_ref().ok_or("No level is open")?;
        let ops = doc.history.put_back(&doc.scenario, serial)?;
        self.drag = None;
        self.gesture = None;
        self.apply(Command { label, ops, merge: None }).map_err(|e| e.to_string())?;
        let (selected, volume) = (self.selected, self.volume);
        let doc = self.doc.as_mut().ok_or("No level is open")?;
        let by = doc.history.step_serial().ok_or("Nothing was put back")?;
        doc.history.note_put_back(serial, by);
        // What was picked can be past the end now.
        if selected.is_some_and(|(kind, i)| i >= doc.scenario.block(kind).len()) {
            self.selected = None;
        }
        if volume.is_some_and(|i| i >= doc.scenario.volumes.triggers.len()) {
            self.volume = None;
        }
        Ok(by)
    }

    /// What step `serial` changed, by where that is now.
    pub fn step_reach(&self, serial: u64) -> Option<Reach> {
        let doc = self.doc.as_ref()?;
        doc.history.reach(&doc.scenario, serial)
    }

    /// The number of the newest step the last save has; 0 with none.
    pub fn saved_step(&self) -> u64 {
        self.doc.as_ref().and_then(|doc| doc.saved_step).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlockKind, MapSource, Value};

    #[test]
    fn a_step_goes_back_under_a_later_one_and_counts_as_an_edit() {
        let path = std::env::temp_dir().join(format!("put-back-{}.map", std::process::id()));
        std::fs::write(&path, crate::fixture::fixture()).unwrap();
        let mut s = Session::new();
        s.build_scenes = false;
        s.open(MapSource::file(&path)).unwrap();
        let place = |s: &Session, i| s.scenario().unwrap().get(BlockKind::Weapons, i, "position").unwrap();
        let was = place(&s, 0);
        let to = |i, at| Command::set(BlockKind::Weapons, i, "position", Value::Vec3([at; 3]));
        s.apply(to(0, 1.0)).unwrap();
        let first = s.step_serial().unwrap();
        s.apply(to(1, 2.0)).unwrap();
        assert_eq!(s.step_reach(first).unwrap().rows, [(BlockKind::Weapons, 0, Some("position"))]);

        s.hold(Some("The level is being built"));
        assert_eq!(s.put_back_refusal(first).as_deref(), Some("The level is being built"));
        s.hold(None);
        let by = s.put_back(first, "put back".into()).unwrap();
        assert_eq!((place(&s, 0), place(&s, 1)), (was, Value::Vec3([2.0; 3])));
        assert_eq!(s.put_back_steps().collect::<Vec<_>>(), [(first, by)]);
        assert!(s.undo());
        assert_eq!(place(&s, 0), Value::Vec3([1.0; 3]));
        assert!(s.put_back_refusal(first).is_none());
        let _ = std::fs::remove_file(path);
    }
}
