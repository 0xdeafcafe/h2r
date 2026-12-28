//! Where somebody is in a guided walk. A step waits until the person has
//! really done it.

use serde::Deserialize;

/// What tells that a step is done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done {
    /// The control was pressed.
    Press(String),
    /// Something was typed in the control.
    Typed(String),
    /// What is open was changed.
    Change,
    /// This page came in front.
    Page(String),
    /// This control came into sight.
    Shown(String),
}

impl Done {
    /// `press`, `typed`, `change`, `page:KEY` or `shown:ID`.
    pub fn parse(words: &str, control: &str) -> Result<Self, String> {
        Ok(match words.split_once(':').map_or((words, ""), |(a, b)| (a, b.trim())) {
            ("press", "") if !control.is_empty() => Done::Press(control.to_owned()),
            ("typed", "") if !control.is_empty() => Done::Typed(control.to_owned()),
            ("change", "") => Done::Change,
            ("page", key) if !key.is_empty() => Done::Page(key.to_owned()),
            ("shown", id) if !id.is_empty() => Done::Shown(id.to_owned()),
            _ => return Err(format!("done_when is press, typed, change, page:KEY or shown:ID, not {words:?}")),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// The page to have in front, by its key; empty is the one that is.
    pub page: String,
    pub control: String,
    pub words: String,
    pub done: Done,
    pub command: Option<String>,
}

/// What the last frame saw.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen<'a> {
    /// The control that was pressed, and the one typed in: id and name.
    pub pressed: Option<[&'a str; 2]>,
    pub typed: Option<[&'a str; 2]>,
    /// Counts up with every change to what is open.
    pub changes: u64,
    pub page: &'a str,
    /// Whether the control a [`Done::Shown`] waits for is in sight.
    pub shown: bool,
}

/// A walk under way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tour {
    pub title: String,
    steps: Vec<Step>,
    at: usize,
    /// The changes, and whether the page or the control was there, when the
    /// step began.
    from: Option<(u64, bool)>,
}

impl Tour {
    pub fn new(title: &str, steps: Vec<Step>) -> Option<Self> {
        (!steps.is_empty()).then(|| Self { title: title.to_owned(), steps, at: 0, from: None })
    }

    pub fn of(walk: &crate::lines::Walk) -> Self {
        let steps = walk.steps.iter().map(|s| Step {
            page: s.page.to_owned(),
            control: s.control.to_owned(),
            words: s.words.to_owned(),
            done: Done::parse(s.done, s.control).expect("a ready-made step says when it is done"),
            command: s.command.map(str::to_owned),
        }).collect();
        Self::new(walk.title, steps).expect("a ready-made walk has steps")
    }

    /// The step now. None is the end.
    pub fn now(&self) -> Option<&Step> {
        self.steps.get(self.at)
    }

    /// Which step it is, from 1, and of how many.
    pub fn place(&self) -> [usize; 2] {
        [(self.at + 1).min(self.steps.len()), self.steps.len()]
    }

    pub fn back(&mut self) {
        self.go(self.at.saturating_sub(1));
    }

    pub fn skip(&mut self) {
        self.go(self.at + 1);
    }

    fn go(&mut self, to: usize) {
        self.at = to.min(self.steps.len());
        self.from = None;
    }

    /// A frame went by. Whether the step was done in it.
    pub fn follow(&mut self, seen: Seen<'_>) -> bool {
        let Some(step) = self.steps.get(self.at) else { return false };
        let is = |of: Option<[&str; 2]>, id: &str| of.is_some_and(|[a, b]| a == id || b.eq_ignore_ascii_case(id));
        let there = match &step.done {
            Done::Page(key) => seen.page == key,
            Done::Shown(_) => seen.shown,
            _ => false,
        };
        let first = self.from.is_none();
        let (changes, was) = *self.from.get_or_insert((seen.changes, there));
        let done = match &step.done {
            Done::Press(id) => is(seen.pressed, id),
            Done::Typed(id) => is(seen.typed, id),
            Done::Change => seen.changes != changes,
            // The page he sends to is in front already: nothing is left to do.
            Done::Page(_) => there,
            Done::Shown(_) => there && !(first && was),
        };
        if done {
            self.skip();
        }
        done
    }
}

#[derive(Deserialize)]
struct Written {
    #[serde(default)]
    control: String,
    words: String,
    #[serde(default)]
    done_when: Option<String>,
    #[serde(default)]
    page: String,
    #[serde(default)]
    command: Option<String>,
}

/// An assistant's answer cut into its words and what is in its `steps`
/// block.
pub fn cut(answer: &str) -> (String, Option<&str>) {
    let Some((before, rest)) = answer.split_once("```steps") else { return (answer.trim().to_owned(), None) };
    let (block, after) = rest.split_once("```").unwrap_or((rest, ""));
    (format!("{}\n{}", before.trim(), after.trim()).trim().to_owned(), Some(block.trim()))
}

/// The steps an assistant wrote, `read` from its JSON list by the caller.
/// Each is checked: none is mended.
pub fn written<E: std::fmt::Display>(read: impl FnOnce() -> Result<Vec<WrittenStep>, E>) -> Result<Vec<Step>, String> {
    let all = read().map_err(|e| e.to_string())?;
    if all.is_empty() || all.len() > 8 {
        return Err(format!("{} steps: 1 to 8 are followed", all.len()));
    }
    all.into_iter().map(|WrittenStep(w)| {
        let long = crate::plain(&w.words).chars().count();
        if long == 0 || long > crate::LONGEST {
            return Err(format!("a step of {long} letters: 1 to {} fit", crate::LONGEST));
        }
        let done = Done::parse(w.done_when.as_deref().unwrap_or("press"), &w.control)?;
        Ok(Step { page: w.page, control: w.control, words: w.words, done, command: w.command })
    }).collect()
}

/// One step as an assistant writes it.
#[derive(Deserialize)]
#[serde(transparent)]
pub struct WrittenStep(Written);

#[cfg(test)]
mod tests {
    use super::*;

    fn tour(done: &[&str]) -> Tour {
        let steps = done.iter().map(|d| Step {
            page: String::new(), control: "strip/ground".into(), words: "x".into(), done: Done::parse(d, "strip/ground").unwrap(), command: None,
        }).collect();
        Tour::new("t", steps).unwrap()
    }

    #[test]
    fn a_step_waits_for_its_own_control() {
        let mut t = tour(&["press", "press"]);
        assert!(!t.follow(Seen::default()));
        assert!(!t.follow(Seen { pressed: Some(["strip/paint", "Paint"]), ..Seen::default() }));
        assert!(t.follow(Seen { pressed: Some(["strip/ground", "Ground"]), ..Seen::default() }));
        assert_eq!(t.place(), [2, 2]);
        t.back();
        assert_eq!(t.place(), [1, 2]);
        t.skip();
        t.skip();
        assert!(t.now().is_none());
        assert!(!t.follow(Seen::default()));
    }

    #[test]
    fn a_change_counts_from_when_the_step_began() {
        let mut t = tour(&["change", "change"]);
        let at = |changes| Seen { changes, ..Seen::default() };
        assert!(!t.follow(at(7)), "what was done before is not this step");
        assert!(t.follow(at(8)));
        assert!(!t.follow(at(8)), "one change did two steps");
        assert!(t.follow(at(9)));
    }

    #[test]
    fn a_page_or_a_control_that_comes() {
        let mut t = tour(&["page:devices", "shown:devices/play"]);
        assert!(!t.follow(Seen { page: "world", ..Seen::default() }));
        assert!(t.follow(Seen { page: "devices", ..Seen::default() }));
        assert!(!t.follow(Seen::default()));
        assert!(t.follow(Seen { shown: true, ..Seen::default() }));
    }

    #[test]
    fn what_is_not_a_way_to_be_done_is_refused() {
        for bad in ["", "pressed", "page:", "shown", "change:x"] {
            assert!(Done::parse(bad, "a").is_err(), "{bad}");
        }
        assert!(Done::parse("press", "").is_err(), "a press of nothing");
    }

    #[test]
    fn the_answer_is_cut_from_its_steps() {
        assert_eq!(cut("Just words."), ("Just words.".to_owned(), None));
        assert_eq!(cut("Here.\n```steps\n[1]\n```\nBye."), ("Here.\nBye.".to_owned(), Some("[1]")));
        assert_eq!(cut("```steps [1]").1, Some("[1]"));
    }

    #[test]
    fn written_steps_are_checked_and_not_mended() {
        let one = |words: &str, done: &str| WrittenStep(Written {
            control: "a/b".into(), words: words.into(), done_when: Some(done.into()), page: String::new(), command: None,
        });
        let read = |steps: Vec<WrittenStep>| written(|| Ok::<_, String>(steps));
        assert_eq!(read(vec![one("Do it.", "press")]).unwrap()[0].done, Done::Press("a/b".into()));
        assert!(read(vec![]).is_err());
        assert!(read(vec![one("Do it.", "somehow")]).is_err());
        assert!(read(vec![one(&"x".repeat(crate::LONGEST + 1), "press")]).is_err());
        assert!(written(|| Err::<Vec<_>, _>("not JSON")).is_err());
    }
}
