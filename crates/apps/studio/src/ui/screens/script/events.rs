//! A script as steps: when it starts, what it waits for, what it does and
//! what it starts then (docs/apps/studio/design/scripts.md, "Events"). Each
//! step is a reading of its lines of the text, and a change here is a change
//! of that text. The cards are the kit's (`ui/kit/steps.rs`).

use dear_imgui_rs::Ui;
use script_steps::{Edit, New, Piece, Row as Line, Script, Slot, SlotKind, Step, Verb};

use crate::app::App;
use crate::app::rules_edit;
use crate::app::scripts::nav::{Draft, Key as DraftKey};
use crate::app::scripts::{Entry, LinkKind, Loaded};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::steps::{self, Adds, Asked, Card, Choice, Knows, Part, Place, StepList, Steps, Takes};
use crate::ui::kit::tokens as t;
use crate::ui::screens::parts::level_things as thing;

pub(super) use crate::ui::kit::steps::Said;

const MOST: usize = 400;
const PLACE: &str = "script-add-place";
const START: &str = "script-add-start";
const ENTER: &str = "script-add-enter";
const FEW: &str = "script-add-few";
const SLEEP: &str = "script-add-sleep";
const ADDS: [Adds; 2] = [
    Adds {
        id: "script-add-do", words: "Do", does: "Adds something for the script to do under the step in hand",
        rows: &[
            steps::New { id: PLACE, words: "Place a squad", does: "Puts the characters of a squad in the level" },
            steps::New { id: START, words: "Start another script", does: "Wakes a script that waits to be started" },
        ],
    },
    Adds {
        id: "script-add-wait", words: "Wait", does: "Adds something for the script to wait for under the step in hand",
        rows: &[
            steps::New { id: ENTER, words: "Until a player enters a volume", does: "Waits for any player" },
            steps::New { id: FEW, words: "Until few of a squad are left", does: "Waits until that many or fewer are alive" },
            steps::New { id: SLEEP, words: "For a time", does: "Waits, whatever else happens" },
        ],
    },
];

/// The part of a step a thing of the level's goes in.
pub(super) fn slot_of(kind: &str) -> SlotKind {
    match kind {
        "trigger_volume" => SlotKind::Volume,
        "squad" | "squad_start" => SlotKind::Squad,
        "script" => SlotKind::Script,
        "global" => SlotKind::Global,
        _ => SlotKind::Name,
    }
}

#[derive(Default)]
pub(super) struct Events {
    read: Option<(DraftKey, u64, Result<Script, String>)>,
    list: StepList,
}

/// The scripts that start or call `e`.
fn starters(l: &Loaded, e: &Entry) -> Vec<String> {
    l.uses(LinkKind::Script, &e.source.name).into_iter().map(|(_, name, _)| name.to_owned()).filter(|n| *n != e.source.name).collect()
}

/// A verb's colour and icon.
fn look(verb: Verb) -> ([f32; 4], Icon) {
    match verb {
        Verb::When => (t::GOLD, Icon::Event),
        Verb::Wait => (t::wire::DIRECTION, Icon::Clock),
        Verb::Do => (t::OK, Icon::Play),
        Verb::Then => (t::LINK, Icon::Forward),
    }
}

fn icon(kind: SlotKind) -> Option<Icon> {
    match kind {
        SlotKind::Squad => Some(Icon::Squad),
        SlotKind::Volume => Some(Icon::Volume),
        SlotKind::Script | SlotKind::Code => Some(Icon::Script),
        SlotKind::Global => Some(Icon::Label),
        SlotKind::Name => Some(Icon::Crate),
        SlotKind::Number | SlotKind::Ticks => None,
    }
}

/// The names that can go in a place of `kind`, with a note for each.
fn choices(app: &App, l: &Loaded, kind: SlotKind, find: &str) -> Vec<(String, String)> {
    let named = |group: &str, kinds: &[&str]| -> Vec<(String, String)> {
        app.level_name_index().search(group, find.trim(), &[], MOST).into_iter()
            .filter(|n| kinds.is_empty() || kinds.contains(&n.kind.as_str()))
            .map(|n| (n.name.clone(), thing::about(app, n)))
            .collect()
    };
    let want = find.trim().to_lowercase();
    let defined = |global: bool| -> Vec<(String, String)> {
        l.entries.iter()
            .filter(|e| matches!(e.source.item, hs::Item::Global(_)) == global && e.source.name.to_lowercase().contains(&want))
            .map(|e| (e.source.name.clone(), if global { e.type_name.clone() } else { e.kind.replace('_', " ") }))
            .take(MOST).collect()
    };
    match kind {
        SlotKind::Squad => named("ai", &["squad", "squad_start"]),
        SlotKind::Volume => named("trigger_volume", &[]),
        SlotKind::Script => defined(false),
        SlotKind::Global => defined(true),
        SlotKind::Number | SlotKind::Ticks | SlotKind::Name | SlotKind::Code => Vec::new(),
    }
}

/// A slot as its field says it.
fn words(slot: &Slot) -> String {
    match slot.kind {
        _ if slot.empty() => slot.kind.asks().to_owned(),
        SlotKind::Ticks => slot.text.parse().map_or_else(|_| slot.text.clone(), script_steps::seconds),
        _ => slot.text.clone(),
    }
}

fn whole(typed: &str) -> Result<u32, &'static str> {
    typed.trim().parse().map_err(|_| "Type a whole number")
}

fn takes(kind: SlotKind) -> Takes {
    match kind {
        SlotKind::Ticks => Takes::Typed("How long", "Script ticks: 30 are a second", |typed| whole(typed).map(|n| (n.to_string(), script_steps::seconds(n)))),
        SlotKind::Number => Takes::Typed("How many", "A whole number", |typed| whole(typed).map(|n| (n.to_string(), n.to_string()))),
        SlotKind::Name | SlotKind::Code => Takes::Text,
        SlotKind::Squad | SlotKind::Volume | SlotKind::Script | SlotKind::Global => Takes::Names { free: false },
    }
}

/// `3 Grunts, 2 Jackals` for the squads a step places.
fn placed(app: &App, step: &Step) -> String {
    if step.verb != Verb::Do {
        return String::new();
    }
    let index = app.level_name_index();
    let who: Vec<String> = step.slots().filter(|s| s.kind == SlotKind::Squad && !s.empty())
        .filter_map(|s| index.get("ai", &s.text).filter(|n| n.kind == "squad").map(|n| thing::about(app, n)))
        .collect();
    who.join(", ")
}

fn card(app: &App, step: &Step) -> Card {
    let (edge, icon_of) = look(step.verb);
    let parts = step.pieces.iter().map(|piece| match piece {
        Piece::Words(words) => Part::Words(words.clone()),
        Piece::Break => Part::Break,
        Piece::Slot(s) => Part::Place(Place {
            range: s.range.clone(), text: s.text.clone(), words: words(s), icon: icon(s.kind), empty: s.empty(), takes: takes(s.kind),
        }),
    }).collect();
    let stands = !step.statements.is_empty();
    Card {
        edge, icon: icon_of, title: step.verb.title(), parts, note: placed(app, step),
        depth: 0, range: stands.then(|| step.range()), leaves: stands, holds: false,
    }
}

fn line(app: &App, line: &Line) -> steps::Line {
    match line {
        Line::Step(step) => steps::Line::Card(card(app, step)),
        Line::Early(all) => {
            let words = format!("{} that load things early", if all.len() == 1 { "1 step".to_owned() } else { format!("{} steps", all.len()) });
            steps::Line::Fold(words, "They read models ahead of time, so nothing stops when it is placed", all.iter().map(|s| card(app, s)).collect())
        }
    }
}

struct Level<'a> {
    app: &'a App,
    l: &'a Loaded,
    script: &'a Script,
}

impl Level<'_> {
    fn slot(&self, range: &std::ops::Range<usize>) -> Option<&Slot> {
        self.script.steps().flat_map(Step::slots).find(|s| s.range == *range)
    }
}

impl Knows for Level<'_> {
    fn choices(&self, place: &Place, find: &str) -> Vec<Choice> {
        let Some(slot) = self.slot(&place.range) else { return Vec::new() };
        choices(self.app, self.l, slot.kind, find).into_iter().map(|(name, about)| Choice { value: name.clone(), name, about }).collect()
    }

    fn fits(&self, place: &Place, kind: &str, _: &str) -> bool {
        self.slot(&place.range).is_some_and(|s| s.kind == slot_of(kind))
    }

    fn makes(&self, kind: &str, name: &str) -> Result<String, String> {
        new_step(slot_of(kind), name).map(|_| format!("Add a step for {name}")).ok_or_else(|| "A step takes a squad, a volume or a script".to_owned())
    }
}

fn apply(d: &mut Draft, edit: &Edit) {
    let text = edit.apply(&d.text);
    let cursor = edit.range.start + edit.text.len();
    d.apply(rules_edit::Edit::to(text, cursor));
    // The keys go on working the steps.
    d.caret.quiet = true;
}

impl Events {
    fn read(&mut self, l: &Loaded, e: &Entry, d: &Draft) -> &Result<Script, String> {
        let key = DraftKey::of(&l.map, e);
        if self.read.as_ref().is_none_or(|(was, revision, _)| *was != key || *revision != d.revision) {
            if self.read.as_ref().is_some_and(|(was, ..)| *was != key) {
                self.list.afresh();
            }
            self.read = Some((key, d.revision, script_steps::read(&d.text, &starters(l, e))));
        }
        &self.read.as_ref().expect("read above").2
    }

    /// `Step 8 of 10`.
    pub(super) fn status(&self) -> Option<String> {
        let (.., Ok(script)) = self.read.as_ref()? else { return None };
        Some(self.list.status(script.rows.len()))
    }

    /// Puts a thing of the level in the step in hand, or adds a step for it.
    pub(super) fn take(&self, d: &mut Draft, kind: SlotKind, name: &str) -> bool {
        let Some((_, revision, Ok(script))) = &self.read else { return false };
        if *revision != d.revision {
            return false;
        }
        let step = match script.rows.get(self.list.at) {
            Some(Line::Step(step)) => step.takes(kind),
            _ => None,
        };
        let edit = match step {
            Some(slot) => script_steps::put(slot, name),
            None => match new_step(kind, name) {
                Some(new) => script.add(Some(self.list.at), &new),
                None => return false,
            },
        };
        apply(d, &edit);
        true
    }

    pub(super) fn draw(&mut self, ui: &Ui, app: &App, (l, e): (&Loaded, &Entry), d: &mut Draft, focused: bool, area: Area) -> Said {
        let script = match self.read(l, e, d) {
            Ok(script) => script.clone(),
            Err(why) => {
                feedback::empty(ui, "script-steps-none", Icon::Event, "It has no steps to show", why, None, area.size());
                return Said::default();
            }
        };
        let lines: Vec<steps::Line> = script.rows.iter().map(|row| line(app, row)).collect();
        let level = Level { app, l, script: &script };
        let mut said = self.list.draw(ui, &Steps { id: "script", lines: &lines, adds: &ADDS, know: &level, focused }, &d.text, area);
        let edit = match said.asked.take() {
            Some(Asked::Put(range, value)) => level.slot(&range).map(|slot| script_steps::put(slot, &value)),
            Some(Asked::Drop(range, _, name)) => level.slot(&range).map(|slot| script_steps::put(slot, &name)),
            Some(Asked::Remove(n)) => match script.rows.get(n) {
                Some(Line::Step(step)) => Some(script.remove(&d.text, step)),
                _ => None,
            },
            Some(Asked::Add { new, under, .. }) => {
                self.list.at = under + 1;
                Some(script.add(Some(under), &new_of(new)))
            }
            Some(Asked::Make(kind, name)) => new_step(slot_of(&kind), &name).map(|new| {
                self.list.at = script.rows.len();
                script.add(script.rows.len().checked_sub(1), &new)
            }),
            None => None,
        };
        if let Some(edit) = edit {
            apply(d, &edit);
        }
        said
    }
}

/// The step the button `id` adds.
fn new_of(id: &str) -> New {
    match id {
        START => New::Start(None),
        ENTER => New::Enter(None),
        FEW => New::Few(None),
        SLEEP => New::Sleep(script_steps::TICKS),
        _ => New::Place(None),
    }
}

/// The step a thing dropped among the steps makes.
fn new_step(kind: SlotKind, name: &str) -> Option<New> {
    let name = Some(name.to_owned());
    match kind {
        SlotKind::Squad => Some(New::Place(name)),
        SlotKind::Volume => Some(New::Enter(name)),
        SlotKind::Script => Some(New::Start(name)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thing_of_the_level_goes_in_the_part_of_its_kind() {
        assert_eq!((slot_of("squad"), slot_of("trigger_volume"), slot_of("weapon")), (SlotKind::Squad, SlotKind::Volume, SlotKind::Name));
        assert!(new_step(SlotKind::Name, "a").is_none());
    }

    #[test]
    fn every_button_adds_a_step_of_its_own() {
        let mut all: Vec<New> = Vec::new();
        for new in ADDS.iter().flat_map(|a| a.rows).map(|row| new_of(row.id)) {
            assert!(!all.contains(&new), "{new:?}");
            all.push(new);
        }
    }
}
