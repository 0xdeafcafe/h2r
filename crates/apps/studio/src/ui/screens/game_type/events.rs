//! A handler of a game type as steps (docs/apps/studio/design/game-types.md,
//! "Events"): what starts it, what it asks and what it does. Each step is a
//! reading of its lines of the text, and a change here is a change of that
//! text. The cards are the kit's (`ui/kit/steps.rs`).

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ops::Range;

use dear_imgui_rs::Ui;
use rules_steps::{Block, Edit, NewKind, Piece, Slot, SlotKind, Step, Verb};
use script_names::Name;

use crate::app::rules_edit::{self, RulesEditor, watch};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::steps::{Adds, Asked, Card, Choice, Knows, Line, New, Part, Place, StepList, Steps, Takes};
use crate::ui::kit::tokens as t;

const SCORE: &str = "rules-add-score";
const HUD: &str = "rules-add-hud";
const CALL: &str = "rules-add-call";
const SET: &str = "rules-add-set";
const IF: &str = "rules-add-if";
const PLAYERS: &str = "rules-add-players";
const ADDS: [Adds; 2] = [
    Adds {
        id: "rules-add-do", words: "Do", does: "Adds something for the game to do by the step in hand",
        rows: &[
            New { id: SCORE, words: "Give a player points", does: "Adds to a player's score, and their team's" },
            New { id: HUD, words: "Show words on the HUD", does: "Puts words on a line of the HUD" },
            New { id: SET, words: "Set a value", does: "Changes a variable, or gives a value a name" },
            New { id: CALL, words: "Something else", does: "Lists everything a game type can do" },
        ],
    },
    Adds {
        id: "rules-add-ask", words: "Ask", does: "Adds a step that holds others by the step in hand",
        rows: &[
            New { id: IF, words: "If something is so", does: "The steps inside run only when it is" },
            New { id: PLAYERS, words: "For each player", does: "The steps inside run once for each" },
        ],
    },
];
const NO_PLACE: &str = "Drop it on a part of a step that takes it";

/// The step the button `id` adds.
fn new_of(id: &str) -> NewKind {
    match id {
        SCORE => NewKind::Score,
        HUD => NewKind::Hud,
        SET => NewKind::Set,
        IF => NewKind::If,
        PLAYERS => NewKind::Players,
        _ => NewKind::Call,
    }
}

/// A verb's colour and icon.
fn look(verb: Verb) -> ([f32; 4], Icon) {
    match verb {
        Verb::When => (t::GOLD, Icon::Event),
        Verb::If | Verb::Else => (t::wire::DIRECTION, Icon::Rules),
        Verb::Each => (t::LINK, Icon::Players),
        Verb::Set => (t::LABEL, Icon::Label),
        Verb::Do => (t::OK, Icon::Play),
    }
}

fn how_many(typed: &str) -> Result<(String, String), &'static str> {
    let n: i32 = typed.trim().parse().map_err(|_| "Type a whole number")?;
    Ok((n.to_string(), n.to_string()))
}

/// `5`, `5s`, `1.5s` and `45t`, as the language writes them.
fn how_long(typed: &str) -> Result<(String, String), &'static str> {
    const WHY: &str = "Type seconds, as 5s, or ticks, as 45t";
    let typed = typed.trim();
    let (number, ticks) = match typed.strip_suffix('t') {
        Some(n) => (n, true),
        None => (typed.strip_suffix('s').unwrap_or(typed), false),
    };
    if ticks {
        let n: u32 = number.parse().map_err(|_| WHY)?;
        return Ok((format!("{n}t"), format!("{n} ticks. 30 are a second")));
    }
    let n: f64 = number.parse().map_err(|_| WHY)?;
    let whole = (n * rules::caps::TICKS_PER_SECOND as f64).fract().abs() < 1e-6;
    if !n.is_finite() || n < 0.0 || !whole {
        return Err(if n >= 0.0 { "The game counts 30 ticks a second, and this falls between two" } else { WHY });
    }
    Ok((format!("{n}s"), format!("{n} s")))
}

fn what_words(typed: &str) -> Result<(String, String), &'static str> {
    if typed.len() > rules::ir::MAX_TEXT_BYTES {
        return Err("That is longer than a line of the game's text can be");
    }
    Ok((typed.to_owned(), "Return puts it in".to_owned()))
}

fn takes(slot: &Slot) -> Takes {
    match slot.kind {
        SlotKind::Name => Takes::Names { free: true },
        SlotKind::Tag => Takes::Names { free: false },
        SlotKind::Number => Takes::Typed("How many", "A whole number", how_many),
        SlotKind::Time => Takes::Typed("How long", "Seconds, as 5s, or ticks, as 45t", how_long),
        SlotKind::Words => Takes::Typed("The words", "What the players read", what_words),
        SlotKind::Code => Takes::Text,
    }
}

fn card(step: &Step, note: String) -> Card {
    let (edge, icon) = look(step.verb);
    let parts = step.pieces.iter().map(|piece| match piece {
        Piece::Words(words) => Part::Words(words.clone()),
        Piece::Break => Part::Break,
        Piece::Slot(s) => Part::Place(Place {
            range: s.range.clone(), text: s.text.clone(), words: s.asks.map_or_else(|| s.text.clone(), str::to_owned),
            icon: None, empty: s.empty(), takes: takes(s),
        }),
    }).collect();
    Card {
        edge, icon, title: step.verb.title(), parts, note, depth: step.depth, range: Some(step.range.clone()),
        leaves: step.verb != Verb::When, holds: step.inside.is_some(),
    }
}

/// What the match did with the line a step starts on, a short while ago.
fn said(text: &str, step: &Step, lines: &[watch::Line]) -> String {
    let on = text[..step.range.start].matches('\n').count();
    let Some(line) = lines.iter().find(|l| l.line == on) else { return String::new() };
    line.did.as_ref().map_or_else(|| line.value.clone(), |d| format!("{}, {}", d.words, d.when()))
}

/// The names that go in a place, for one text and one search.
type Listed = Option<(String, Range<usize>, String, Vec<Listing>)>;

#[derive(Clone)]
struct Listing {
    choice: Choice,
    /// The thing of the level it stands for.
    of_level: Option<String>,
}

struct Here<'a> {
    text: &'a str,
    names: Option<&'a script_names::Index>,
    block: &'a Block,
    outline: &'a [rules_edit::outline::Item],
    listed: &'a RefCell<Listed>,
}

impl Here<'_> {
    fn slot(&self, range: &Range<usize>) -> Option<&Slot> {
        self.block.steps.iter().flat_map(Step::slots).find(|s| s.range == *range)
    }

    /// What the language offers where `range` stands, once `find` is typed
    /// there: the very list the text would have.
    fn offers(&self, range: &Range<usize>, find: &str) -> Vec<Listing> {
        let find = find.trim();
        if let Some((.., all)) = self.listed.borrow().as_ref().filter(|(text, at, f, _)| text == self.text && at == range && f == find) {
            return all.clone();
        }
        let typed = format!("{}{find}{}", &self.text[..range.start], &self.text[range.end..]);
        let here = range.start..range.start + find.len();
        let all: Vec<Listing> = rules_edit::code_menu(&typed, here.end, self.names, true).into_iter()
            .filter(|c| c.replacement.as_ref().is_none_or(|r| *r == here))
            .map(|c| {
                let of_level = c.map_name.as_ref().map(|n| n.name.clone());
                let c = rules_edit::code_completion(&typed, here.clone(), c);
                Listing { choice: Choice { name: c.label, about: c.detail, value: c.edit.1 }, of_level }
            })
            .collect();
        *self.listed.borrow_mut() = Some((self.text.to_owned(), range.clone(), find.to_owned(), all.clone()));
        all
    }

    /// What goes in `slot` for the level's thing `name`: the name the script
    /// has for it, or its own where the language takes that.
    fn value(&self, slot: &Slot, name: &str) -> Option<String> {
        let own = declared(self.text, self.outline, name);
        self.offers(&slot.range, "").into_iter()
            .find(|l| l.of_level.as_deref() == Some(name) || own == Some(l.choice.name.as_str()))
            .map(|l| l.choice.value)
            .or_else(|| self.offers(&slot.range, name).into_iter().find(|l| l.of_level.as_deref() == Some(name)).map(|l| l.choice.value))
    }
}

/// The name a `label` line of the script gives the level's label `name`.
fn declared<'a>(text: &str, outline: &'a [rules_edit::outline::Item], name: &str) -> Option<&'a str> {
    outline.iter().filter(|i| i.detail.starts_with("label:")).find(|i| {
        let line = text.get(i.range.0..i.range.1).unwrap_or_default();
        match line.split_once('"').and_then(|(_, rest)| rest.split_once('"')) {
            Some((said, _)) => said == name,
            None => i.name == name,
        }
    }).map(|i| i.name.as_str())
}

/// The names of the level the script has, in small letters: what stands in
/// its quotes, and its own names for labels.
pub(super) fn named(text: &str) -> BTreeSet<String> {
    text.split(|c: char| c.is_whitespace() || matches!(c, '"' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ':' | '='))
        .filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// What stands for the level's thing `name` at the cursor of the text: the
/// script's own name for a label, or the level's in quotes.
pub(super) fn in_text(r: &RulesEditor, name: &Name) -> String {
    let plain = name.name.replace('\\', "/").replace('"', "\\\"");
    if rules_edit::string_start(&r.text, r.cursor).is_some() {
        return plain;
    }
    declared(&r.text, &r.analysis.outline, &name.name).map_or_else(|| format!("\"{plain}\""), str::to_owned)
}

impl Knows for Here<'_> {
    fn choices(&self, place: &Place, find: &str) -> Vec<Choice> {
        self.offers(&place.range, find).into_iter().map(|l| l.choice).collect()
    }

    fn fits(&self, place: &Place, _: &str, name: &str) -> bool {
        self.slot(&place.range).filter(|s| s.kind != SlotKind::Code).is_some_and(|s| self.value(s, name).is_some())
    }

    fn makes(&self, _: &str, _: &str) -> Result<String, String> {
        Err(NO_PLACE.to_owned())
    }
}

/// One undo step of the text, with the keyboard left where it is.
fn change(r: &mut RulesEditor, edit: &Edit) {
    let text = edit.apply(&r.text);
    r.apply_quietly(rules_edit::Edit::to(text, edit.range.start + edit.text.trim_end_matches([' ', '\n', '}']).len()));
}

#[derive(Default)]
pub(super) struct Events {
    /// The steps show over the text.
    pub(super) on: bool,
    /// The text and the cursor last read, and what they read as.
    read: Option<(String, usize, Result<Block, String>)>,
    list: StepList,
    listed: RefCell<Listed>,
}

impl Events {
    fn read(&mut self, text: &str, cursor: usize) -> &Result<Block, String> {
        if self.read.as_ref().is_none_or(|(was, at, _)| *at != cursor || was != text) {
            let now = rules_steps::read(text, cursor);
            let name = |read: &Result<Block, String>| read.as_ref().ok().map(|b| b.head.name.clone());
            if self.read.as_ref().and_then(|(.., was)| name(was)) != name(&now) {
                self.list.afresh();
            }
            self.read = Some((text.to_owned(), cursor, now));
        }
        &self.read.as_ref().expect("read above").2
    }

    /// `Step 8 of 10`, and how many places have nothing in them.
    pub(super) fn status(&self) -> Option<(String, usize)> {
        let (text, _, Ok(block)) = self.read.as_ref().filter(|_| self.on)? else { return None };
        Some((self.list.status(block.steps.len()), rules_steps::gaps(text).len()))
    }

    /// Puts a thing of the level in the step in hand.
    pub(super) fn take(&mut self, r: &mut RulesEditor, name: &Name) -> Result<(), String> {
        let (at, listed) = (self.list.at, RefCell::default());
        let block = self.read(&r.text, r.cursor).clone()?;
        let here = Here { text: &r.text, names: r.level_names.as_ref(), block: &block, outline: &r.analysis.outline, listed: &listed };
        let step = block.steps.get(at).ok_or("Pick a step first")?;
        let mut slots: Vec<&Slot> = step.slots().filter(|s| s.kind != SlotKind::Code).collect();
        // An empty place first.
        slots.sort_by_key(|s| !s.empty());
        let edit = slots.into_iter().find_map(|s| Some(Edit { range: s.range.clone(), text: here.value(s, &name.name)? }))
            .ok_or_else(|| format!("Nothing in this step takes {}", name.name))?;
        change(r, &edit);
        Ok(())
    }

    /// The steps of the handler the cursor is in, in `area`.
    pub(super) fn draw(&mut self, ui: &Ui, r: &mut RulesEditor, focused: bool, area: Area) {
        let cursor = r.cursor;
        let block = match self.read(&r.text, cursor) {
            Ok(block) => block.clone(),
            Err(why) => {
                feedback::empty(ui, "rules-steps-none", Icon::Event, "No steps to show", why, None, area.size());
                return;
            }
        };
        // The step in hand is the one the text is being typed in.
        if r.typing {
            self.list.at = block.at(cursor);
        }
        let lines = if r.live.runs() { r.watched_lines() } else { Vec::new() };
        let cards: Vec<Line> = block.steps.iter().map(|s| Line::Card(card(s, said(&r.text, s, &lines)))).collect();
        let here = Here { text: &r.text, names: r.level_names.as_ref(), block: &block, outline: &r.analysis.outline, listed: &self.listed };
        let said = self.list.draw(ui, &Steps { id: "rules", lines: &cards, adds: &ADDS, know: &here, focused: focused && !r.typing }, &r.text, area);
        let edit = said.asked.and_then(|asked| match asked {
            Asked::Put(range, value) => here.slot(&range).map(|slot| match slot.kind {
                // What the language offers for a tag is quoted already.
                SlotKind::Tag => Edit { range, text: value },
                _ => rules_steps::put(slot, &value),
            }),
            Asked::Drop(range, _, name) => here.slot(&range).and_then(|slot| here.value(slot, &name)).map(|text| Edit { range, text }),
            Asked::Remove(n) => block.remove(&r.text, n),
            Asked::Add { new, under, inside } => {
                let edit = block.add(&r.text, under, inside, new_of(new));
                Some(edit)
            }
            Asked::Make(..) => None,
        });
        if let Some(edit) = edit {
            change(r, &edit);
            // A step that was added is the one in hand.
            if let Ok(block) = rules_steps::read(&r.text, r.cursor) {
                self.list.at = block.at(r.cursor);
            }
        } else if let Some(range) = said.show {
            r.look(range.start);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "rules \"T\" 1\ntype slayer\n\nlabel goal: zone = \"ctf_goal\"\n\non kill(victim, killer) {\n    score(killer, 1)\n    if killer != none {\n        end_round()\n    }\n}\n";

    #[test]
    fn a_time_is_typed_as_the_language_writes_it() {
        let of = |typed: &str| how_long(typed).map(|(v, _)| v);
        assert_eq!((of("5").as_deref(), of("1.5s").as_deref(), of("45t").as_deref()), (Ok("5s"), Ok("1.5s"), Ok("45t")));
        assert!(of("0.01").is_err() && of("soon").is_err() && of("-1").is_err());
    }

    #[test]
    fn a_label_of_the_level_goes_in_by_the_scripts_own_name() {
        let outline = rules_edit::outline::items(SRC);
        assert_eq!(declared(SRC, &outline, "ctf_goal"), Some("goal"));
        assert_eq!(declared(SRC, &outline, "goal"), None);
    }

    #[test]
    fn a_step_added_is_one_undo_step_and_the_one_in_hand() {
        let mut r = RulesEditor::default();
        r.set_text(SRC.to_owned());
        let at = SRC.find("score(").unwrap();
        r.look(at);
        let block = rules_steps::read(&r.text, r.cursor).unwrap();
        change(&mut r, &block.add(SRC, block.at(at), false, NewKind::Score));
        assert_eq!(rules_steps::gaps(&r.text).len(), 1);
        let now = rules_steps::read(&r.text, r.cursor).unwrap();
        assert_eq!((now.steps.len(), now.at(r.cursor)), (block.steps.len() + 1, block.at(at) + 1));
    }

    #[test]
    fn every_button_adds_a_step_of_its_own() {
        let mut all = Vec::new();
        for new in ADDS.iter().flat_map(|a| a.rows).map(|row| new_of(row.id)) {
            assert!(!all.contains(&new), "{new:?}");
            all.push(new);
        }
    }

    #[test]
    fn a_place_lists_what_the_text_would() {
        let block = rules_steps::read(SRC, SRC.find("score(").unwrap()).unwrap();
        let outline = rules_edit::outline::items(SRC);
        let listed = RefCell::default();
        let here = Here { text: SRC, names: None, block: &block, outline: &outline, listed: &listed };
        let slot = block.steps[1].slots().next().unwrap();
        assert_eq!(slot.text, "killer");
        let all = here.offers(&slot.range, "vic");
        assert!(all.iter().any(|l| l.choice.name == "victim" && l.choice.value == "victim"), "{:?}", all.iter().map(|l| &l.choice).collect::<Vec<_>>());
    }
}
