//! Edits that were made together and are one step of Undo
//! (docs/apps/studio/agent-api/studio-tools.md, "change"): placements and
//! tags keep their own stacks, all numbered on one counter
//! ([`super::map_undo`]), and a [`Group`] names the numbers that go in one.
//! The Edit menu shows it once, by its own name.

use super::App;

/// Steps of the map's timeline that Undo and Redo take as one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Group {
    /// The numbers of its steps, in the order they were made.
    pub(crate) steps: Vec<u64>,
    /// What the Edit menu calls it.
    pub(crate) label: String,
}

/// The groups of this map's steps, the newest last.
#[derive(Debug, Default)]
pub(crate) struct Groups(Vec<Group>);

/// How many are kept: an older one is steps of its own again.
const KEPT: usize = 200;

impl Groups {
    /// The group step `serial` is in.
    pub(crate) fn of(&self, serial: u64) -> Option<&Group> {
        self.0.iter().rev().find(|group| group.steps.contains(&serial))
    }

    /// Whether the steps `a` and `b` go together.
    pub(crate) fn join(&self, a: u64, b: u64) -> bool {
        self.of(a).is_some_and(|group| group.steps.contains(&b))
    }

    /// `steps`, each a number and a name, with those that go together as the
    /// one of them that Undo (`undo`), or Redo, takes first, by their
    /// group's name.
    pub(super) fn fold<'a>(&'a self, steps: &mut Vec<(u64, std::borrow::Cow<'a, str>)>, undo: bool) {
        for group in &self.0 {
            let here = || steps.iter().map(|(serial, _)| *serial).filter(|serial| group.steps.contains(serial));
            let Some(first) = (if undo { here().max() } else { here().min() }) else { continue };
            steps.retain(|(serial, _)| *serial == first || !group.steps.contains(serial));
            if let Some(step) = steps.iter_mut().find(|(serial, _)| *serial == first) {
                step.1 = group.label.as_str().into();
            }
        }
    }

    /// Step `serial` goes with step `first`, which may be itself.
    pub(super) fn add(&mut self, first: u64, serial: u64, label: &str) {
        match self.0.iter_mut().rev().find(|group| group.steps.contains(&first)) {
            Some(group) if group.steps.contains(&serial) => {}
            Some(group) => group.steps.push(serial),
            None => self.keep(Group { steps: vec![first], label: label.to_owned() }),
        }
    }

    pub(super) fn keep(&mut self, group: Group) {
        if self.0.len() == KEPT {
            self.0.remove(0);
        }
        self.0.push(group);
    }
}

/// Edits being tried ([`App::try_edits`]).
#[must_use = "the edits stay until App::take_back_edits"]
pub(crate) struct Trial {
    of: super::tag_run::TagsOf,
    tags: super::tag_doc::TryOut,
    placed: Option<scenario_edit::TryOut>,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Edits of tags and placements from here on may be taken back whole
    /// ([`Self::take_back_edits`]), as if none had been made: a dry run, or
    /// a change one of whose edits was refused.
    pub(crate) fn try_edits(&mut self) -> Trial {
        self.sync_tags();
        let of = self.shown_of();
        Trial { of, tags: self.tags_of_mut(of).try_out(), placed: self.session.try_out() }
    }

    /// Takes back every edit since `trial`. Undo and Redo have what they had.
    pub(crate) fn take_back_edits(&mut self, trial: Trial) -> Result<(), String> {
        self.tags_of_mut(trial.of).take_back_tried(trial.tags);
        if trial.of == super::tag_run::TagsOf::Open {
            self.push_tag_patches();
        }
        match trial.placed {
            Some(tried) => self.session.take_back(tried).map_err(|e| e.to_string()),
            None => Ok(()),
        }
    }

    /// The number the next step of the map's timeline comes after.
    pub(crate) fn step_clock_now(&self) -> u64 {
        self.tags.step_clock().load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Makes the steps numbered past `since` one, called `label`. The number
    /// of the newest of them; `None` with no step made.
    pub(crate) fn keep_together(&mut self, since: u64, label: String) -> Option<u64> {
        let tags = self.tags.undo_steps().into_iter().map(|(_, serial)| serial);
        let placed = self.session.steps(true, 0).map(|(serial, _)| serial);
        let mut steps: Vec<u64> = tags.chain(placed).filter(|serial| *serial > since).collect();
        steps.sort_unstable();
        let newest = *steps.last()?;
        self.together.keep(Group { steps, label });
        self.session.seal();
        Some(newest)
    }

    /// Whether step `serial` of the map is made and not taken back.
    #[cfg(feature = "native")]
    pub(crate) fn step_is_made(&self, serial: u64) -> bool {
        self.tags.undo_steps().iter().any(|(_, made)| *made == serial) || self.session.steps(true, 0).any(|(made, _)| made == serial)
    }

    /// How many steps of the map there are beside those that go together
    /// with one of `made`.
    pub(crate) fn steps_beside(&self, made: &[u64]) -> usize {
        let ours = |serial: &u64| made.iter().any(|step| step == serial || self.together.join(*step, *serial));
        let tags = self.tags.undo_steps().into_iter().map(|(_, serial)| serial);
        let placed = self.session.steps(true, 0).map(|(serial, _)| serial);
        tags.chain(placed).filter(|serial| !ours(serial)).count()
    }

    /// The group of the step the map's Undo (`undo`), or Redo, takes next.
    #[cfg(feature = "native")]
    pub(crate) fn next_group(&self, undo: bool) -> Option<&Group> {
        self.together.of(self.map_next_serial(undo)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(steps: &[u64], label: &str) -> Group {
        Group { steps: steps.to_vec(), label: label.into() }
    }

    #[test]
    fn steps_that_go_together_are_listed_once() {
        let groups = Groups(vec![group(&[2, 3], "warm the light"), group(&[6], "move a flag")]);
        assert!(groups.join(2, 3) && !groups.join(3, 4) && !groups.join(4, 4));
        let steps = || (1..=6).map(|n| (n, format!("step {n}").into())).collect::<Vec<_>>();
        let mut undo = steps();
        groups.fold(&mut undo, true);
        let names: Vec<(u64, String)> = undo.into_iter().map(|(n, name)| (n, name.into_owned())).collect();
        let want = [(1, "step 1"), (3, "warm the light"), (4, "step 4"), (5, "step 5"), (6, "move a flag")];
        assert_eq!(names, want.map(|(n, name)| (n, name.to_owned())));
        // Redo takes the first of them made first.
        let mut redo = steps();
        groups.fold(&mut redo, false);
        assert_eq!(redo[1].0, 2);
        assert_eq!(redo[1].1, "warm the light");
    }

    #[test]
    fn steps_made_one_after_another_join_the_first() {
        let mut groups = Groups::default();
        for step in [4, 4, 7, 9] {
            groups.add(4, step, "match the mouths");
        }
        assert_eq!(groups.0, [group(&[4, 7, 9], "match the mouths")]);
    }

    #[test]
    fn a_number_is_in_the_newest_group_that_has_it() {
        let groups = Groups(vec![group(&[2, 3], "old"), group(&[3, 4], "new")]);
        assert_eq!(groups.of(3).unwrap().label, "new");
        assert!(groups.of(9).is_none());
    }
}
