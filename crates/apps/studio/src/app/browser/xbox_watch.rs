//! When the check for the original Xbox runs by itself
//! (docs/apps/studio/xbox-export.md, "In the browser"): a moment after each
//! save, while it is on. It lays the whole level out in a worker, so it does
//! not follow each edit.

/// How long after a save it begins, in seconds: another save may follow, or
/// the map may be built again with what was saved.
const REST: f32 = 2.0;
/// How often the level is looked at, in seconds.
const LOOK: f32 = 0.25;

/// The open level, as it was last looked at.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Seen {
    file: String,
    /// `App::level`: the same map opened again has another.
    opened: u64,
    edited: bool,
}

/// What is to be done now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Now {
    Nothing,
    /// What it found is not of the level as it is now.
    Drop,
    Begin,
}

#[derive(Debug, Default)]
pub(super) struct Watch {
    seen: Option<Seen>,
    /// When a level that was saved is checked.
    due: Option<f32>,
    looked: Option<f32>,
}

impl Watch {
    /// Checks the level as it is saved now, not only after the next save.
    pub(super) fn soon(&mut self, at: f32) {
        self.due = Some(at);
    }

    /// Whether the level is to be looked at now, at `at` seconds.
    pub(super) fn looks(&mut self, at: f32) -> bool {
        let looks = self.looked.is_none_or(|last| at - last >= LOOK);
        if looks {
            self.looked = Some(at);
        }
        looks
    }

    /// The level `file` is open, the `opened`th, and `edited` since it was
    /// saved. `busy` is that the check has to wait for other work.
    pub(super) fn step(&mut self, at: f32, file: &str, opened: u64, edited: bool, busy: bool) -> Now {
        let now = Seen { file: file.to_owned(), opened, edited };
        let was = self.seen.replace(now);
        let same = was.as_ref().filter(|was| was.file == file);
        if was.is_some() && same.is_none() {
            // Another level: it is checked once it is saved.
            self.due = None;
            return Now::Drop;
        }
        if edited {
            self.due = None;
            return if same.is_some_and(|was| !was.edited) { Now::Drop } else { Now::Nothing };
        }
        if same.is_some_and(|was| was.edited || was.opened != opened) {
            self.due = Some(at + REST);
        }
        if busy || self.due.is_none_or(|due| at < due) {
            return Now::Nothing;
        }
        self.due = None;
        Now::Begin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A level that was looked at, saved.
    fn hill() -> Watch {
        let mut watch = Watch::default();
        assert_eq!(watch.step(0.0, "hill.map", 1, false, false), Now::Nothing);
        watch
    }

    #[test]
    fn a_save_is_checked_once_a_moment_after() {
        let mut watch = hill();
        assert_eq!(watch.step(1.0, "hill.map", 1, true, false), Now::Drop);
        assert_eq!(watch.step(2.0, "hill.map", 1, true, false), Now::Nothing);
        assert_eq!(watch.step(3.0, "hill.map", 1, false, false), Now::Nothing);
        assert_eq!(watch.step(5.0, "hill.map", 1, false, false), Now::Begin);
        assert_eq!(watch.step(9.0, "hill.map", 1, false, false), Now::Nothing);
    }

    #[test]
    fn an_edit_right_after_a_save_waits_for_the_next_one() {
        let mut watch = hill();
        watch.step(1.0, "hill.map", 1, true, false);
        watch.step(2.0, "hill.map", 1, false, false);
        assert_eq!(watch.step(3.0, "hill.map", 1, true, false), Now::Drop);
        assert_eq!(watch.step(9.0, "hill.map", 1, true, false), Now::Nothing);
    }

    #[test]
    fn a_map_that_is_built_again_is_checked_when_it_is_open_again() {
        let mut watch = hill();
        watch.step(1.0, "hill.map", 1, true, false);
        watch.step(2.0, "hill.map", 1, false, true);
        assert_eq!(watch.step(5.0, "hill.map", 1, false, true), Now::Nothing);
        assert_eq!(watch.step(6.0, "hill.map", 2, false, false), Now::Nothing);
        assert_eq!(watch.step(8.0, "hill.map", 2, false, false), Now::Begin);
    }

    #[test]
    fn another_level_is_not_checked_until_it_is_saved() {
        let mut watch = hill();
        assert_eq!(watch.step(1.0, "lake.map", 2, false, false), Now::Drop);
        assert_eq!(watch.step(9.0, "lake.map", 2, false, false), Now::Nothing);
        watch.soon(9.0);
        assert_eq!(watch.step(9.5, "lake.map", 2, false, false), Now::Begin);
    }

    #[test]
    fn it_looks_four_times_a_second() {
        let mut watch = Watch::default();
        assert_eq!([0.0, 0.1, 0.25, 0.3].map(|at| watch.looks(at)), [true, false, true, false]);
    }
}
