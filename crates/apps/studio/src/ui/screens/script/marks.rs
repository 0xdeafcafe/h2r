//! What the running game says of the lines of a script
//! (docs/apps/studio/design/scripts.md, "While the level runs"): the lines it
//! has done, the one it waits or is held on, what the calls last answered,
//! and the stops. A line the game says nothing of has no mark.

use std::collections::BTreeMap;

use super::shown;
use crate::app::App;
use crate::app::script_live::Live;
use crate::app::scripts::nav::Key as DraftKey;
use crate::ui::kit::code::{LineMark, Went};

/// The calls of the text last marked: reading them costs more than matching
/// them to answers.
#[derive(Default)]
pub(super) struct Marks {
    text: String,
    calls: Vec<script_steps::Call>,
}

fn mark(marks: &mut BTreeMap<usize, LineMark>, line: usize) -> &mut LineMark {
    marks.entry(line).or_insert_with(|| LineMark { line, ..LineMark::default() })
}

impl Marks {
    /// The marks of the script shown, in line order.
    pub(super) fn of(&mut self, app: &mut App) -> Vec<LineMark> {
        let Some((key, text, base)) = shown(app, |l, e, d| (DraftKey::of(&l.map, e), d.text.clone(), e.source.source.clone())) else {
            return Vec::new();
        };
        if key.global {
            return Vec::new();
        }
        let mut marks = BTreeMap::new();
        #[cfg(feature = "native")]
        for line in app.scripts.debug.lines(&key, &text) {
            mark(&mut marks, line).stop = true;
        }
        #[cfg(feature = "native")]
        let runs = app.scripts.swap.text_of(&key).unwrap_or(&base);
        #[cfg(not(feature = "native"))]
        let runs = base.as_str();
        if self.text != text {
            self.calls = script_steps::calls(&text);
            self.text.clone_from(&text);
        }
        if app.scripts.live.tick.is_some() && !app.scripts.live.stale {
            lines(&mut marks, &app.scripts.live, &key.name, runs, &text, &self.calls);
        }
        marks.into_values().collect()
    }
}

/// Where a thread of the running game is.
pub(super) struct Where {
    pub item: hs::Item,
    /// Its byte in the text as it is typed. None where that was typed over.
    pub byte: Option<usize>,
    /// Its line there, the first being 1.
    pub line: Option<usize>,
    /// What it waits for, when it is a wait.
    pub waits: Option<String>,
}

/// `at` in the level's texts.
pub(super) fn place(app: &App, at: &crate::app::script_live::At) -> Option<Where> {
    let l = app.scripts_loaded().ok()?;
    let item = l.find(&at.within)?;
    let e = l.entry(item)?;
    let key = DraftKey::of(&l.map, e);
    #[cfg(feature = "native")]
    let runs = app.scripts.swap.text_of(&key).unwrap_or(&e.source.source);
    #[cfg(not(feature = "native"))]
    let runs = e.source.source.as_str();
    let (range, _) = script_steps::token_place(runs, at.token)?;
    let drafts = app.scripts.drafts.borrow();
    let text = drafts.get(&key).map_or(e.source.source.as_str(), |d| d.text.as_str());
    let byte = script_steps::moved(runs, text, range.start);
    let line = byte.map(|byte| text[..byte].matches('\n').count() + 1);
    Some(Where { item, byte, line, waits: script_steps::waits_for(runs, range.start) })
}

/// Marks `text`, which the game runs as `runs`.
fn lines(marks: &mut BTreeMap<usize, LineMark>, live: &Live, name: &str, runs: &str, text: &str, calls: &[script_steps::Call]) {
    for call in calls {
        if let Some(value) = live.answer(call) {
            let mark = mark(marks, call.line);
            if mark.value.is_empty() {
                mark.value = value;
            }
        }
    }
    for t in live.in_script(name) {
        let Some(at) = t.at.as_ref().filter(|at| at.within == name) else { continue };
        let here = script_steps::token_place(runs, at.token).and_then(|(range, _)| script_steps::moved(runs, text, range.start));
        // The line it is on was typed over: the game has the old one.
        let Some(byte) = here else { continue };
        for line in script_steps::passed(text, byte) {
            let mark = mark(marks, line);
            if mark.went == Went::Quiet {
                mark.went = Went::Past;
            }
        }
        let line = mark(marks, text[..byte].matches('\n').count());
        if t.held {
            line.went = Went::Held;
            line.words = "Held here".to_owned();
        } else if line.went != Went::Held && script_steps::waits_for(text, byte).is_some() {
            line.went = Went::Waits;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::script_live::{At, Thread};

    const TEXT: &str = "(script dormant a\n  (begin\n    (ai_place reds)\n    (sleep_until\n      (<= (ai_living_count reds) 3))\n    (wake b)))";

    fn live(token: usize, held: bool) -> Live {
        let at = Some(At { token: token as u32, within: "a".into() });
        Live {
            tick: Some(9),
            threads: vec![Thread { name: "a".into(), kind: "dormant".into(), wake: 0, slot: 0, at, held }],
            answers: [(("ai_living_count".to_owned(), vec!["reds".to_owned()]), "5".to_owned())].into(),
            ..Live::default()
        }
    }

    fn marked(live: &Live, text: &str) -> Vec<LineMark> {
        let mut marks = BTreeMap::new();
        lines(&mut marks, live, "a", TEXT, text, &script_steps::calls(text));
        marks.into_values().collect()
    }

    #[test]
    fn the_lines_before_the_wait_are_done_and_the_wait_says_its_value() {
        let token = script_steps::token_at(TEXT, TEXT.find("sleep_until").unwrap()).unwrap();
        let all = marked(&live(token as usize, false), TEXT);
        let went: Vec<_> = all.iter().map(|m| (m.line, m.went, m.value.as_str())).collect();
        assert_eq!(went, [(0, Went::Past, ""), (1, Went::Past, ""), (2, Went::Past, ""), (3, Went::Waits, ""), (4, Went::Quiet, "5 alive")]);
        let held = marked(&live(token as usize, true), TEXT);
        assert_eq!((held[3].went, held[3].words.as_str()), (Went::Held, "Held here"));
    }

    #[test]
    fn a_line_typed_over_is_not_said_to_be_where_the_script_is() {
        let token = script_steps::token_at(TEXT, TEXT.find("sleep_until").unwrap()).unwrap();
        let all = marked(&live(token as usize, true), &TEXT.replace("sleep_until", "sleep"));
        assert!(all.iter().all(|m| m.went == Went::Quiet), "{all:?}");
    }
}
