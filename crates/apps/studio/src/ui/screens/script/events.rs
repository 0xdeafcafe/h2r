//! A script as steps: when it starts, what it waits for, what it does and
//! what it starts then (docs/apps/studio/design/scripts.md, "Events"). Each
//! step is a reading of its lines of the text, and a change here is a change
//! of that text.

use std::ops::Range;

use dear_imgui_rs::{Key, ListClipper, Ui};
use script_names::Name;
use script_steps::{Edit, New, Piece, Row as Line, Script, Slot, SlotKind, Step, Verb};

use crate::app::App;
use crate::app::rules_edit;
use crate::app::scripts::nav::{Draft, Key as DraftKey};
use crate::app::scripts::{Entry, LinkKind, Loaded};
use crate::ui::kit::button::Button;
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::{bar, feedback};
use crate::ui::kit::field::{note, search};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::popup_anchor::Rect;
use crate::ui::kit::row::Row;
use crate::ui::kit::step_card::{Part, StepCard};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words::muted;

const PICK: &str = "##script-step-pick";
const DO: &str = "##script-step-do";
const WAIT: &str = "##script-step-wait";
const PICK_ROWS: usize = 14;
const MOST: usize = 400;

/// What a thing of the Level pane is carried as.
const CARRIED: &str = "script-thing";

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

/// `name` as it is carried here from the Level pane.
pub(super) fn cargo(name: &Name) -> Cargo {
    Cargo::Entry { of: CARRIED.to_owned(), key: format!("{}:{}", name.kind, name.name) }
}

/// The thing carried, when it is one of the Level pane's: its part and its
/// name.
fn carried(c: &Carried) -> Option<(SlotKind, String)> {
    let Cargo::Entry { of, key } = &c.what else { return None };
    let (kind, name) = key.split_once(':').filter(|_| of == CARRIED)?;
    Some((slot_of(kind), name.to_owned()))
}

/// The place being picked for.
struct Pick {
    slot: Slot,
    find: String,
    at: usize,
}

#[derive(Default)]
pub(super) struct Events {
    read: Option<(DraftKey, u64, Result<Script, String>)>,
    /// The row in hand.
    at: usize,
    /// The rows of early loading that are open.
    early: bool,
    pick: Option<Pick>,
    /// Where the list of [`Self::pick`] opens, until it has.
    open: Option<Rect>,
}

/// What a press here asks of the page.
#[derive(Default)]
pub(super) struct Said {
    /// Show these bytes in the text below.
    pub show: Option<Range<usize>>,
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
            .map(|n| (n.name.clone(), super::thing::about(app, n)))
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

/// `3 Grunts, 2 Jackals` for the squads a step places.
fn placed(app: &App, step: &Step) -> String {
    if step.verb != Verb::Do {
        return String::new();
    }
    let index = app.level_name_index();
    let who: Vec<String> = step.slots().filter(|s| s.kind == SlotKind::Squad && !s.empty())
        .filter_map(|s| index.get("ai", &s.text).filter(|n| n.kind == "squad").map(|n| super::thing::about(app, n)))
        .collect();
    who.join(", ")
}

fn apply(d: &mut Draft, edit: &Edit) {
    let text = edit.apply(&d.text);
    let cursor = edit.range.start + edit.text.len();
    d.apply(rules_edit::Edit::to(text, cursor));
    // The keys go on working the steps.
    d.caret.quiet = true;
}

impl Events {
    fn read(&mut self, l: &Loaded, e: &Entry, key: &DraftKey, d: &Draft) -> &Result<Script, String> {
        if self.read.as_ref().is_none_or(|(was, revision, _)| was != key || *revision != d.revision) {
            if self.read.as_ref().is_some_and(|(was, ..)| was != key) {
                (self.at, self.early, self.pick) = (0, false, None);
            }
            self.read = Some((key.clone(), d.revision, script_steps::read(&d.text, &starters(l, e))));
        }
        &self.read.as_ref().expect("read above").2
    }

    /// `Step 8 of 10`.
    pub(super) fn status(&self) -> Option<String> {
        let (.., Ok(script)) = self.read.as_ref()? else { return None };
        Some(format!("Step {} of {}", self.at.min(script.rows.len().saturating_sub(1)) + 1, script.rows.len()))
    }

    /// Puts a thing of the level in the step in hand, or adds a step for it.
    pub(super) fn take(&self, d: &mut Draft, kind: SlotKind, name: &str) -> bool {
        let Some((_, revision, Ok(script))) = &self.read else { return false };
        if *revision != d.revision {
            return false;
        }
        let step = match script.rows.get(self.at) {
            Some(Line::Step(step)) => step.takes(kind),
            _ => None,
        };
        let edit = match step {
            Some(slot) => script_steps::put(slot, name),
            None => match new_step(kind, name) {
                Some(new) => script.add(Some(self.at), &new),
                None => return false,
            },
        };
        apply(d, &edit);
        true
    }

    pub(super) fn draw(&mut self, ui: &Ui, app: &App, (l, e): (&Loaded, &Entry), d: &mut Draft, focused: bool, area: Area) -> Said {
        let key = DraftKey::of(&l.map, e);
        let mut said = Said::default();
        let script = match self.read(l, e, &key, d) {
            Ok(script) => script.clone(),
            Err(why) => {
                feedback::empty(ui, "script-steps-none", Icon::Event, "It has no steps to show", why, None, area.size());
                return said;
            }
        };
        self.at = self.at.min(script.rows.len().saturating_sub(1));
        if focused && !ui.io().want_text_input() && self.pick.is_none() {
            self.keys(ui, &script, d, &mut said);
        }
        let mut edit = None;
        area.scroll(ui, "##script-steps", |col| {
            col.inset(Pad::sides(space::EDGE * 4.0, space::EDGE), |col| {
                col.gap(space::EDGE);
                for (n, line) in script.rows.iter().enumerate() {
                    match line {
                        Line::Step(step) => {
                            let id = format!("script-step-{n}");
                            col.put(|w| self.step(ui, app, (n, &id), step, w, &mut edit, &mut said));
                        }
                        Line::Early(steps) => {
                            let words = format!("{} that load things early", if steps.len() == 1 { "1 step".to_owned() } else { format!("{} steps", steps.len()) });
                            let hit = col.put(|_| Row::new("script-steps-early", &words).tree(0, Some(self.early)).dim(true)
                                .does("They read models ahead of time, so nothing stops when it is placed").show(ui));
                            if hit.clicked || hit.fold.is_some() {
                                self.early = hit.fold.unwrap_or(!self.early);
                                self.at = n;
                            }
                            let early = self.early;
                            for (m, step) in steps.iter().enumerate().filter(|_| early) {
                                let id = format!("script-step-{n}-{m}");
                                col.put(|w| self.step(ui, app, (n, &id), step, w, &mut edit, &mut said));
                            }
                        }
                    }
                }
                col.put(|w| self.adds(ui, &script, w, &mut edit));
            });
        });
        self.picking(ui, app, l, d, &mut edit);
        if let Some(edit) = edit {
            apply(d, &edit);
        }
        said
    }

    /// Up and Down go along the steps, Return picks its first part and
    /// Delete takes it out.
    fn keys(&mut self, ui: &Ui, script: &Script, d: &mut Draft, said: &mut Said) {
        let was = self.at;
        if ui.is_key_pressed(Key::UpArrow) {
            self.at = self.at.saturating_sub(1);
        } else if ui.is_key_pressed(Key::DownArrow) {
            self.at = (self.at + 1).min(script.rows.len().saturating_sub(1));
        }
        let Some(Line::Step(step)) = script.rows.get(self.at) else { return };
        if was != self.at && !step.statements.is_empty() {
            said.show = Some(step.range());
        }
        let delete = ui.is_key_pressed_with_repeat(Key::Delete, false) || ui.is_key_pressed_with_repeat(Key::Backspace, false);
        if delete && !step.statements.is_empty() {
            let edit = script.remove(&d.text, step);
            apply(d, &edit);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn step(&mut self, ui: &Ui, app: &App, (n, id): (usize, &str), step: &Step, width: f32, edit: &mut Option<Edit>, said: &mut Said) {
        let slots: Vec<(&Slot, String, String)> = step.slots().enumerate().map(|(m, s)| (s, format!("{id}-{m}"), words(s))).collect();
        let mut slot = slots.iter();
        let parts: Vec<Part<'_>> = step.pieces.iter().filter_map(|piece| Some(match piece {
            Piece::Words(words) => Part::Words(words),
            Piece::Break => Part::Break,
            Piece::Slot(_) => {
                let (s, id, words) = slot.next()?;
                let does = if s.kind == SlotKind::Code { "Shows it in the text, where it is changed" } else { "Picks another" };
                Part::Pick { id, icon: icon(s.kind), words, does, empty: s.empty() }
            }
        })).collect();
        let (edge, mark) = look(step.verb);
        let note = placed(app, step);
        let hit = StepCard { id, edge, icon: mark, title: step.verb.title(), parts: &parts, note: &note, selected: n == self.at }.show(ui, width);
        // The parts of the sentence, by the part that can be picked.
        let nth = |part: usize| parts[..part].iter().filter(|p| matches!(p, Part::Pick { .. })).count();
        for (part, a, b) in &hit.places {
            let (slot, ..) = &slots[nth(*part)];
            let takes = |c: &drag::Carried| {
                let (kind, name) = carried(c)?;
                (kind == slot.kind).then(|| Ok(format!("Put {name} here")))
            };
            if let Some((_, name)) = drag::land(ui, *a, *b, takes).as_ref().and_then(carried) {
                *edit = Some(script_steps::put(slot, &name));
            }
        }
        if let Some((kind, name)) = drag::land(ui, hit.card.min, hit.card.max, |c| {
            let (kind, name) = carried(c)?;
            step.takes(kind).map(|_| Ok(format!("Put {name} in this step")))
        }).as_ref().and_then(carried)
            && let Some(slot) = step.takes(kind)
        {
            *edit = Some(script_steps::put(slot, &name));
        }
        if let Some(part) = hit.part {
            let (slot, ..) = &slots[nth(part)];
            self.at = n;
            if matches!(slot.kind, SlotKind::Code | SlotKind::Name) {
                said.show = Some(slot.range.clone());
            } else {
                let find = if matches!(slot.kind, SlotKind::Number | SlotKind::Ticks) && !slot.empty() { slot.text.clone() } else { String::new() };
                self.pick = Some(Pick { slot: (*slot).clone(), find, at: 0 });
                let [min, max] = hit.places.iter().find(|(p, ..)| *p == part).map_or([hit.card.min, hit.card.max], |(_, a, b)| [*a, *b]);
                self.open = Some(Rect { min, max });
            }
        } else if hit.card.clicked {
            self.at = n;
            if !step.statements.is_empty() {
                said.show = Some(step.range());
            }
        }
    }

    /// The buttons that add a step under the one in hand, which take what is
    /// dragged in from the level too.
    fn adds(&mut self, ui: &Ui, script: &Script, width: f32, edit: &mut Option<Edit>) {
        let area = Area::here(ui, [width, size::BIG_BUTTON]);
        let mut new = None;
        area.draw(ui, |area| {
            if Button::new("script-add-do", "Do", "Adds something for the script to do under the step in hand").icon(Icon::Add).show(ui) {
                menu::open_below(ui, DO, false);
            }
            if let Some(_menu) = menu::popup(ui, DO) {
                for (id, words, does, step) in [
                    ("script-add-place", "Place a squad", "Puts the characters of a squad in the level", New::Place(None)),
                    ("script-add-start", "Start another script", "Wakes a script that waits to be started", New::Start(None)),
                ] {
                    if MenuRow::new(id, words).does(does).show(ui) {
                        new = Some(step);
                    }
                }
            }
            bar::next(ui);
            if Button::new("script-add-wait", "Wait", "Adds something for the script to wait for under the step in hand").icon(Icon::Add).show(ui) {
                menu::open_below(ui, WAIT, false);
            }
            if let Some(_menu) = menu::popup(ui, WAIT) {
                for (id, words, does, step) in [
                    ("script-add-enter", "Until a player enters a volume", "Waits for any player", New::Enter(None)),
                    ("script-add-few", "Until few of a squad are left", "Waits until that many or fewer are alive", New::Few(None)),
                    ("script-add-sleep", "For a time", "Waits, whatever else happens", New::Sleep(script_steps::TICKS)),
                ] {
                    if MenuRow::new(id, words).does(does).show(ui) {
                        new = Some(step);
                    }
                }
            }
            bar::next(ui);
            muted(ui, "or drag something in from the level");
            let (a, b) = area.corners();
            let landed = drag::land(ui, a, b, |c| {
                let (kind, name) = carried(c)?;
                Some(new_step(kind, &name).map(|_| format!("Add a step for {name}")).ok_or_else(|| "A step takes a squad, a volume or a script".to_owned()))
            });
            if let Some((kind, name)) = landed.as_ref().and_then(carried) {
                new = new_step(kind, &name);
                self.at = script.rows.len().saturating_sub(1);
            }
        });
        if let Some(new) = new {
            *edit = Some(script.add(Some(self.at), &new));
            self.at += 1;
        }
    }

    /// The list of what can go in a place, or the number typed for it.
    fn picking(&mut self, ui: &Ui, app: &App, l: &Loaded, d: &Draft, edit: &mut Option<Edit>) {
        let Some(pick) = &mut self.pick else { return };
        if let Some(rect) = self.open.take() {
            menu::open_at(ui, PICK, Some(rect));
        }
        let Some(_list) = menu::popup(ui, PICK) else {
            if !ui.is_popup_open(PICK) {
                self.pick = None;
            }
            return;
        };
        // The text moved under it.
        if d.text.get(pick.slot.range.clone()).is_none_or(|now| now != pick.slot.text) {
            ui.close_current_popup();
            return;
        }
        let opening = ui.is_window_appearing();
        if opening {
            ui.set_keyboard_focus_here();
        }
        let number = matches!(pick.slot.kind, SlotKind::Number | SlotKind::Ticks);
        let (name, hint) = match pick.slot.kind {
            SlotKind::Ticks => ("How long", "Script ticks: 30 are a second"),
            SlotKind::Number => ("How many", "A whole number"),
            _ => ("Find by name", "Find by name"),
        };
        let tip = Tip::new(name, hint).key(Bound::Own("Up, Down, Return"));
        if search(ui, "script-step-find", tip, hint, &mut pick.find, size::FORM_W) {
            pick.at = 0;
        }
        let enter = !opening && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter));
        let mut take = None;
        if number {
            match pick.find.trim().parse::<u32>() {
                Ok(n) => {
                    let words = if pick.slot.kind == SlotKind::Ticks { script_steps::seconds(n) } else { n.to_string() };
                    note(ui, &words);
                    take = enter.then(|| n.to_string());
                }
                Err(_) => note(ui, "Type a whole number"),
            }
        } else {
            let all = choices(app, l, pick.slot.kind, &pick.find);
            for (key, to) in [(Key::DownArrow, pick.at + 1), (Key::UpArrow, pick.at.saturating_sub(1))] {
                if ui.is_key_pressed(key) {
                    pick.at = to.min(all.len().saturating_sub(1));
                }
            }
            let mut chosen = enter.then_some(pick.at);
            let rows = all.len().clamp(1, PICK_ROWS) as f32;
            Area::here(ui, [size::FORM_W, rows * size::ROW]).scroll(ui, "##script-step-rows", |col| col.put(|_| {
                if all.is_empty() {
                    note(ui, "Nothing has that in its name");
                }
                for n in ListClipper::new(all.len()).items_height(size::ROW).begin(ui).iter() {
                    let Some((name, about)) = all.get(n) else { continue };
                    let hit = Row::new(&format!("script-step-pick-{n}"), name).list().note(about).selected(n == pick.at, true).show(ui);
                    if hit.clicked || hit.opened {
                        chosen = Some(n);
                    }
                }
            }));
            take = chosen.and_then(|n| all.get(n)).map(|(name, _)| name.clone());
        }
        if let Some(value) = take {
            *edit = Some(script_steps::put(&pick.slot, &value));
            ui.close_current_popup();
        }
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
    fn a_thing_carried_goes_in_the_part_of_its_kind() {
        let what = |of: &str, key: &str| Carried {
            what: Cargo::Entry { of: of.into(), key: key.into() },
            name: String::new(),
            icon: Icon::Crate,
            picture: None,
            count: 1,
        };
        assert_eq!(carried(&what(CARRIED, "squad:e1")), Some((SlotKind::Squad, "e1".to_owned())));
        assert_eq!(carried(&what(CARRIED, "trigger_volume:tv")), Some((SlotKind::Volume, "tv".to_owned())));
        assert_eq!(carried(&what("tabs", "squad:e1")), None);
    }
}
