//! A list of steps read off a text (docs/apps/studio/component-kit.md,
//! "Steps"): the cards, the places in them with the list or the field each
//! opens, the keys, what is dropped on them, and the buttons that add one.
//! The page says what the steps are and does what is asked ([`Asked`]); the
//! level's scripts and the game types both draw theirs with it.

use std::ops::Range;

use dear_imgui_rs::{Key, ListClipper, Ui};

use super::button::Button;
use super::drag::{self, Cargo, Carried};
use super::field::{note, search};
use super::icon::Icon;
use super::layout::{Area, Dock, Edge, Len, Pad};
use super::menu::{self, MenuRow};
use super::popup_anchor::Rect;
use super::row::Row;
use super::step_card::{Part as CardPart, StepCard};
use super::tips::{Bound, Tip};
use super::tokens::{size, space};
use super::words::muted;
use super::{bar, tabs};

const PICK_ROWS: usize = 14;
/// How much deeper a step stands than the one that holds it.
const INDENT: f32 = 24.0;
/// What a thing of the level is carried as, from any list of them.
const CARRIED: &str = "level-thing";
const VIEWS_DO: [&str; 2] = [
    "The script as it is written",
    "When it starts, what it waits for and what it does, to change without writing",
];
const WHERE: [&str; 2] = ["Inside", "After"];
const WHERE_DO: [&str; 2] = ["A new step goes in the step in hand, first", "A new step goes after the step in hand and all it holds"];

/// A thing of the level as it is carried.
pub(crate) fn cargo(kind: &str, name: &str) -> Cargo {
    Cargo::Entry { of: CARRIED.to_owned(), key: format!("{kind}:{name}") }
}

/// The kind and the name of the thing carried, when it is one of the level's.
pub(crate) fn carried(c: &Carried) -> Option<(&str, &str)> {
    let Cargo::Entry { of, key } = &c.what else { return None };
    key.split_once(':').filter(|_| of == CARRIED)
}

/// **Text** or **Events** at the left of the bar of a script's page: whether
/// the steps show. `off` says why it has none. The one that was pressed.
pub(crate) fn views(ui: &Ui, id: &str, steps: bool, off: Option<&str>) -> Option<bool> {
    let on = usize::from(steps && off.is_none());
    tabs::segmented_all(ui, &["Text", "Events"], &VIEWS_DO, &[None, off], id, on).map(|n| n == 1)
}

/// The steps drawn by `body` at the top of `dock`, over the text they are
/// read off, which has what is left.
pub(crate) fn over<T>(ui: &Ui, dock: &mut Dock<'_>, body: impl FnOnce(Area) -> T) -> Option<T> {
    let above = dock.cut(Edge::Top, Len::Part { share: 0.64, least: size::SCREEN_STRIP[0], most: f32::MAX });
    let said = above.draw(ui, body);
    dock.top(size::PANE_TOOLS, |area| bar::pane_header(ui, area.width(), || bar::word(ui, "The same step as text")));
    said
}

/// What a press on a place does.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Takes {
    /// A list of names. With `free` what is typed can go in as it is.
    Names { free: bool },
    /// A field: its name, its hint, and what it makes of the words typed,
    /// with a note, or why it takes them not.
    Typed(&'static str, &'static str, fn(&str) -> Result<(String, String), &'static str>),
    /// It is shown in the text, where it is changed.
    Text,
}

/// A place in a step that can be picked.
#[derive(Clone, Debug)]
pub(crate) struct Place {
    /// Its bytes in the text.
    pub range: Range<usize>,
    /// What stands there in the text, and as the card says it.
    pub text: String,
    pub words: String,
    pub icon: Option<Icon>,
    pub empty: bool,
    pub takes: Takes,
}

#[derive(Clone, Debug)]
pub(crate) enum Part {
    Words(String),
    Place(Place),
    Break,
}

#[derive(Clone, Debug)]
pub(crate) struct Card {
    pub edge: [f32; 4],
    pub icon: Icon,
    pub title: &'static str,
    pub parts: Vec<Part>,
    /// What it comes to, at the right.
    pub note: String,
    pub depth: usize,
    /// Its bytes in the text. None for what stands for no line of it.
    pub range: Option<Range<usize>>,
    /// It can be taken out.
    pub leaves: bool,
    /// Other steps stand inside it.
    pub holds: bool,
}

impl Card {
    pub(crate) fn places(&self) -> impl Iterator<Item = &Place> {
        self.parts.iter().filter_map(|p| if let Part::Place(p) = p { Some(p) } else { None })
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Line {
    Card(Card),
    /// Cards folded under one line: its words and what it does.
    Fold(String, &'static str, Vec<Card>),
}

/// One of the names a place takes.
#[derive(Clone, Debug)]
pub(crate) struct Choice {
    pub name: String,
    pub about: String,
    /// What goes in the text for it.
    pub value: String,
}

/// A step that can be added.
#[derive(Clone, Copy, Debug)]
pub(crate) struct New {
    pub id: &'static str,
    pub words: &'static str,
    pub does: &'static str,
}

/// A button that adds one of `rows`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Adds {
    pub id: &'static str,
    pub words: &'static str,
    pub does: &'static str,
    pub rows: &'static [New],
}

/// What the page knows of its own steps.
pub(crate) trait Knows {
    /// The names that go in `place`, those with `find` in them.
    fn choices(&self, place: &Place, find: &str) -> Vec<Choice>;
    /// Whether the level's thing of this kind and name fits `place`.
    fn fits(&self, place: &Place, kind: &str, name: &str) -> bool;
    /// What a drop of it under the steps does, or why it can't.
    fn makes(&self, kind: &str, name: &str) -> Result<String, String>;
}

/// The list as it is drawn this frame.
pub(crate) struct Steps<'a> {
    /// What the ids of its parts start with.
    pub id: &'static str,
    pub lines: &'a [Line],
    pub adds: &'a [Adds],
    pub know: &'a dyn Knows,
    pub focused: bool,
}

/// A change asked for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Asked {
    /// The bytes of a place, and what to put there.
    Put(Range<usize>, String),
    /// A thing of the level on a place: its bytes, the kind and the name.
    Drop(Range<usize>, String, String),
    /// The id of a [`New`], under or in line `under`.
    Add { new: &'static str, under: usize, inside: bool },
    /// A step for a thing of the level, after the last.
    Make(String, String),
    /// The step of line `.0`.
    Remove(usize),
}

#[derive(Debug, Default)]
pub(crate) struct Said {
    /// Show these bytes in the text.
    pub show: Option<Range<usize>>,
    pub asked: Option<Asked>,
}

struct Pick {
    place: Place,
    find: String,
    at: usize,
}

/// What is in hand in a list of steps, from frame to frame.
#[derive(Default)]
pub(crate) struct StepList {
    /// The line in hand, and the place in it.
    pub at: usize,
    part: usize,
    /// The folded lines are open.
    open: bool,
    pick: Option<Pick>,
    /// Where the list of [`Self::pick`] opens, until it has.
    anchor: Option<Rect>,
    /// Return was pressed: the place in hand opens as it draws.
    enter: bool,
    /// A new step goes after the step in hand and not in it.
    after: bool,
}

impl StepList {
    /// Another text is shown.
    pub(crate) fn afresh(&mut self) {
        *self = Self::default();
    }

    /// `Step 8 of 10`.
    pub(crate) fn status(&self, lines: usize) -> String {
        format!("Step {} of {lines}", self.at.min(lines.saturating_sub(1)) + 1)
    }

    /// The bytes the open list is picking for have other words: it closes.
    fn moved(&self, text: &str) -> bool {
        self.pick.as_ref().is_some_and(|p| text.get(p.place.range.clone()).is_none_or(|now| now.split_whitespace().ne(p.place.text.split_whitespace())))
    }

    pub(crate) fn draw(&mut self, ui: &Ui, steps: &Steps<'_>, text: &str, area: Area) -> Said {
        let mut said = Said::default();
        self.at = self.at.min(steps.lines.len().saturating_sub(1));
        if steps.focused && !ui.io().want_text_input() && self.pick.is_none() {
            self.keys(ui, steps, &mut said);
        }
        let id = steps.id;
        area.scroll(ui, &format!("##{id}-steps"), |col| {
            col.inset(Pad::sides(space::EDGE * 4.0, space::EDGE), |col| {
                col.gap(space::EDGE);
                for (n, line) in steps.lines.iter().enumerate() {
                    match line {
                        Line::Card(card) => {
                            let pad = Pad { left: INDENT * card.depth.saturating_sub(1) as f32, ..Pad::all(0.0) };
                            col.inset(pad, |col| col.put(|w| self.card(ui, steps, (n, &format!("{id}-step-{n}")), card, w, &mut said)));
                        }
                        Line::Fold(words, does, cards) => {
                            let hit = col.put(|_| Row::new(&format!("{id}-steps-early"), words).tree(0, Some(self.open)).dim(true).does(does).show(ui));
                            if hit.clicked || hit.fold.is_some() {
                                self.open = hit.fold.unwrap_or(!self.open);
                                self.at = n;
                            }
                            let open = self.open;
                            for (m, card) in cards.iter().enumerate().filter(|_| open) {
                                col.put(|w| self.card(ui, steps, (n, &format!("{id}-step-{n}-{m}")), card, w, &mut said));
                            }
                        }
                    }
                }
                col.put(|w| self.adds(ui, steps, w, &mut said));
            });
        });
        self.enter = false;
        self.picking(ui, steps, text, &mut said);
        said
    }

    /// Up and Down go along the steps and Left and Right along the places of
    /// one. Return opens the place, and Delete takes the step out.
    fn keys(&mut self, ui: &Ui, steps: &Steps<'_>, said: &mut Said) {
        let was = self.at;
        if ui.is_key_pressed(Key::UpArrow) {
            self.at = self.at.saturating_sub(1);
        } else if ui.is_key_pressed(Key::DownArrow) {
            self.at = (self.at + 1).min(steps.lines.len().saturating_sub(1));
        }
        if was != self.at {
            self.part = 0;
        }
        let card = match steps.lines.get(self.at) {
            Some(Line::Card(card)) => card,
            Some(Line::Fold(..)) => {
                if ui.is_key_pressed_with_repeat(Key::Enter, false) {
                    self.open = !self.open;
                }
                return;
            }
            None => return,
        };
        if was != self.at {
            said.show.clone_from(&card.range);
        }
        let places = card.places().count();
        if ui.is_key_pressed(Key::LeftArrow) {
            self.part = self.part.saturating_sub(1);
        } else if ui.is_key_pressed(Key::RightArrow) {
            self.part = (self.part + 1).min(places.saturating_sub(1));
        }
        self.enter = places > 0 && (ui.is_key_pressed_with_repeat(Key::Enter, false) || ui.is_key_pressed_with_repeat(Key::KeypadEnter, false));
        let delete = ui.is_key_pressed_with_repeat(Key::Delete, false) || ui.is_key_pressed_with_repeat(Key::Backspace, false);
        if delete && card.leaves {
            said.asked = Some(Asked::Remove(self.at));
        }
    }

    fn card(&mut self, ui: &Ui, steps: &Steps<'_>, (n, id): (usize, &str), card: &Card, width: f32, said: &mut Said) {
        let places: Vec<(&Place, String)> = card.places().enumerate().map(|(m, p)| (p, format!("{id}-{m}"))).collect();
        let mut place = places.iter();
        let parts: Vec<CardPart<'_>> = card.parts.iter().filter_map(|part| Some(match part {
            Part::Words(words) => CardPart::Words(words),
            Part::Break => CardPart::Break,
            Part::Place(_) => {
                let (p, id) = place.next()?;
                let does = match p.takes {
                    Takes::Names { .. } => "Picks another",
                    Takes::Typed(..) => "Types another",
                    Takes::Text => "Shows it in the text, where it is changed",
                };
                CardPart::Pick { id, icon: p.icon, words: &p.words, does, empty: p.empty }
            }
        })).collect();
        let mine = n == self.at;
        let held = (mine && steps.focused && !places.is_empty()).then_some(self.part.min(places.len().saturating_sub(1)));
        // The places of the sentence, by the part that can be picked.
        let nth = |part: usize| parts[..part].iter().filter(|p| matches!(p, CardPart::Pick { .. })).count();
        let held_part = held.and_then(|h| (0..parts.len()).filter(|p| matches!(parts[*p], CardPart::Pick { .. })).nth(h));
        let hit = StepCard { id, edge: card.edge, icon: card.icon, title: card.title, parts: &parts, note: &card.note, selected: mine, held: held_part }.show(ui, width);
        for (part, a, b) in &hit.places {
            let (place, _) = places[nth(*part)];
            let fits = |c: &Carried| {
                let (kind, name) = carried(c)?;
                steps.know.fits(place, kind, name).then(|| Ok(format!("Put {name} here")))
            };
            if let Some((kind, name)) = drag::land(ui, *a, *b, fits).as_ref().and_then(carried) {
                said.asked = Some(Asked::Drop(place.range.clone(), kind.to_owned(), name.to_owned()));
            }
        }
        // On the card: its first empty place that takes it, else its first.
        let first = |c: &Carried| {
            let (kind, name) = carried(c)?;
            let fit = || places.iter().map(|(p, _)| *p).filter(|p| steps.know.fits(p, kind, name));
            fit().find(|p| p.empty).or_else(|| fit().next())
        };
        if said.asked.is_none()
            && let Some(c) = drag::land(ui, hit.card.min, hit.card.max, |c| first(c).map(|_| Ok(format!("Put {} in this step", c.name))))
            && let (Some(place), Some((kind, name))) = (first(&c), carried(&c))
        {
            said.asked = Some(Asked::Drop(place.range.clone(), kind.to_owned(), name.to_owned()));
        }
        let entered = held_part.filter(|_| self.enter);
        if let Some(part) = hit.part.or(entered) {
            let (place, _) = places[nth(part)];
            (self.at, self.part) = (n, nth(part));
            if matches!(place.takes, Takes::Text) {
                said.show = Some(place.range.clone());
            } else {
                let typed = matches!(place.takes, Takes::Typed(..)) && !place.empty;
                self.pick = Some(Pick { place: place.clone(), find: if typed { place.text.clone() } else { String::new() }, at: 0 });
                let [min, max] = hit.places.iter().find(|(p, ..)| *p == part).map_or([hit.card.min, hit.card.max], |(_, a, b)| [*a, *b]);
                self.anchor = Some(Rect { min, max });
            }
        } else if hit.card.clicked {
            (self.at, self.part) = (n, 0);
            if card.range.is_some() {
                said.show.clone_from(&card.range);
            }
        }
    }

    /// The buttons that add a step by the one in hand, which take what is
    /// dragged in from the level too.
    fn adds(&mut self, ui: &Ui, steps: &Steps<'_>, width: f32, said: &mut Said) {
        let area = Area::here(ui, [width, size::BIG_BUTTON]);
        let mut new = None;
        let holds = matches!(steps.lines.get(self.at), Some(Line::Card(card)) if card.holds && card.leaves);
        area.draw(ui, |area| {
            for add in steps.adds {
                let list = format!("##{}-list", add.id);
                if Button::new(add.id, add.words, add.does).icon(Icon::Add).show(ui) {
                    menu::open_below(ui, &list, false);
                }
                if let Some(_menu) = menu::popup(ui, &list) {
                    for row in add.rows {
                        if MenuRow::new(row.id, row.words).does(row.does).show(ui) {
                            new = Some(row.id);
                        }
                    }
                }
                bar::next(ui);
            }
            if holds {
                if let Some(n) = tabs::segmented_tips(ui, &WHERE, &WHERE_DO, &format!("{}-add-where", steps.id), usize::from(self.after)) {
                    self.after = n == 1;
                }
                bar::next(ui);
            }
            muted(ui, "or drag something in from the level");
            let (a, b) = area.corners();
            let landed = drag::land(ui, a, b, |c| carried(c).map(|(kind, name)| steps.know.makes(kind, name)));
            if let Some((kind, name)) = landed.as_ref().and_then(carried) {
                said.asked = Some(Asked::Make(kind.to_owned(), name.to_owned()));
            }
        });
        if let Some(new) = new {
            said.asked = Some(Asked::Add { new, under: self.at, inside: !(holds && self.after) });
        }
    }

    /// The list of what can go in a place, or the field for what is typed.
    fn picking(&mut self, ui: &Ui, steps: &Steps<'_>, text: &str, said: &mut Said) {
        let moved = self.moved(text);
        let Some(pick) = &mut self.pick else { return };
        let id = steps.id;
        let list = format!("##{id}-step-pick");
        if let Some(rect) = self.anchor.take() {
            menu::open_at(ui, &list, Some(rect));
        }
        let Some(_list) = menu::popup(ui, &list) else {
            if !ui.is_popup_open(&list) {
                self.pick = None;
            }
            return;
        };
        if moved {
            ui.close_current_popup();
            return;
        }
        let opening = ui.is_window_appearing();
        if opening {
            ui.set_keyboard_focus_here();
        }
        let (name, hint) = match pick.place.takes {
            Takes::Typed(name, hint, _) => (name, hint),
            _ => ("Find by name", "Find by name"),
        };
        let tip = Tip::new(name, hint).key(Bound::Own("Up, Down, Return"));
        if search(ui, &format!("{id}-step-find"), tip, hint, &mut pick.find, size::FORM_W) {
            pick.at = 0;
        }
        let enter = !opening && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter));
        let mut take = None;
        if let Takes::Typed(_, _, read) = pick.place.takes {
            match read(&pick.find) {
                Ok((value, words)) => {
                    note(ui, &words);
                    take = enter.then_some(value);
                }
                Err(why) => note(ui, why),
            }
        } else {
            let all = steps.know.choices(&pick.place, &pick.find);
            let free = matches!(pick.place.takes, Takes::Names { free: true }) && !pick.find.trim().is_empty();
            for (key, to) in [(Key::DownArrow, pick.at + 1), (Key::UpArrow, pick.at.saturating_sub(1))] {
                if ui.is_key_pressed(key) {
                    pick.at = to.min(all.len().saturating_sub(1));
                }
            }
            let mut chosen = enter.then_some(pick.at);
            let rows = all.len().clamp(1, PICK_ROWS) as f32;
            Area::here(ui, [size::FORM_W, rows * size::ROW]).scroll(ui, &format!("##{id}-step-rows"), |col| col.put(|_| {
                if all.is_empty() {
                    note(ui, if free { "Return puts in what you typed" } else { "Nothing has that in its name" });
                }
                for n in ListClipper::new(all.len()).items_height(size::ROW).begin(ui).iter() {
                    let Some(choice) = all.get(n) else { continue };
                    let hit = Row::new(&format!("{id}-step-pick-{n}"), &choice.name).list().note(&choice.about).selected(n == pick.at, true).show(ui);
                    if hit.clicked || hit.opened {
                        chosen = Some(n);
                    }
                }
            }));
            take = chosen.and_then(|n| all.get(n)).map(|c| c.value.clone()).or_else(|| (enter && free).then(|| pick.find.trim().to_owned()));
        }
        if let Some(value) = take {
            said.asked = Some(Asked::Put(pick.place.range.clone(), value));
            ui.close_current_popup();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thing_of_the_level_is_carried_by_its_kind_and_name() {
        let of = |what: Cargo| Carried { what, name: String::new(), icon: Icon::Crate, picture: None, count: 1 };
        assert_eq!(carried(&of(cargo("squad", "e1"))), Some(("squad", "e1")));
        assert_eq!(carried(&of(Cargo::Entry { of: "tabs".into(), key: "squad:e1".into() })), None);
    }

    #[test]
    fn the_step_in_hand_is_counted_from_one() {
        let mut list = StepList::default();
        assert_eq!(list.status(10), "Step 1 of 10");
        list.at = 40;
        assert_eq!(list.status(10), "Step 10 of 10");
    }

    #[test]
    fn a_list_closes_when_the_text_under_it_moved() {
        let place = Place { range: 2..5, text: "abc".into(), words: "abc".into(), icon: None, empty: false, takes: Takes::Names { free: false } };
        let list = StepList { pick: Some(Pick { place, find: String::new(), at: 0 }), ..Default::default() };
        assert!(!list.moved("(-abc"));
        assert!(list.moved("abc") && list.moved("(-abd"));
    }
}
