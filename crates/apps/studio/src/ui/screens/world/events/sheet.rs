//! The rows of the event at the right: one for each value, which knows what
//! the value was when the script was saved, marks it when it is not that,
//! and puts it back.
//!
//! A row is told where its value is by one function over the whole trigger,
//! condition or action, which answers nothing for a kind without that value,
//! and then the row is not there. So a kind's rows are a list of values and
//! never a second match over the kinds.

use dear_imgui_rs::Ui;

use crate::app::events::EventsNow;
use crate::app::events::make::{Made, Take};
use crate::ui::kit::field::{Change, Combo, Number, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens as t;

/// A row's id, its name and what it is, in a sentence.
pub(super) type Says = (&'static str, &'static str, &'static str);

/// The thing a row's value is part of, as it is and as it was saved.
pub(super) type At<'a, T> = (&'a mut T, Option<&'a T>);

/// A text that is being typed: which event's row, and what is typed.
pub(super) type Typed = Option<(usize, &'static str, String)>;

pub(super) struct Sheet<'a> {
    pub ui: &'a Ui,
    pub now: &'a EventsNow,
    /// The event's place in the list.
    pub event: usize,
    pub typed: &'a mut Typed,
    /// A number moved this frame, so the edit goes on until it is let go.
    pub moved: bool,
}

/// How a number is shown and how far it goes.
#[derive(Clone, Copy)]
pub(super) struct Num {
    pub unit: &'static str,
    pub ends: [f32; 2],
    /// What a point of drag adds.
    pub step: f32,
    pub decimals: usize,
    /// The box fills as far as the number goes.
    pub fills: bool,
}

impl Num {
    pub const COUNT: Num = Num { unit: "", ends: [1.0, 16.0], step: 0.05, decimals: 0, fills: false };
    pub const PERCENT: Num = Num { unit: "%", ends: [0.0, 100.0], step: 0.5, decimals: 0, fills: true };
    pub const SECONDS: Num = Num { unit: "seconds", ends: [0.0, 3600.0], step: 0.1, decimals: 1, fills: false };

    pub const fn from(self, least: f32) -> Num {
        Num { ends: [least, self.ends[1]], ..self }
    }
}

/// A row of a value of its own, for one that is no field of the event: its
/// kind. What was picked.
pub(super) struct Kinds<'a> {
    pub says: Says,
    pub names: &'a [(&'static str, &'static str)],
    pub on: usize,
    pub was: Option<usize>,
}

impl Sheet<'_> {
    /// A row over any value. `show` writes it, `read` takes what another
    /// row's mark carries here, and `draw` draws its field.
    fn row<T: Clone, V: Clone + PartialEq>(
        &mut self,
        (at, was): At<'_, T>,
        (id, name, does): Says,
        get: impl Fn(&mut T) -> Option<&mut V>,
        show: impl Fn(&V) -> String,
        read: impl Fn(&str) -> Option<V>,
        draw: impl FnOnce(&mut Self, &mut V, f32, Change),
    ) {
        let Some(v) = get(at) else { return };
        let mut was = was.cloned();
        let was = was.as_mut().and_then(|w| get(w)).map(|w| w.clone());
        let change = if was.as_ref().is_some_and(|w| *w != *v) { Change::Everywhere } else { Change::None };
        let (value, old) = (show(v), was.as_ref().map(&show).unwrap_or_default());
        let mut next = v.clone();
        let row = Property { id, tip: Tip::new(name, does), change, was: &old, value: &value, ..Property::default() };
        let ui = self.ui;
        let hit = row.show(ui, |w, _| draw(self, &mut next, w, change));
        if hit.reset
            && let Some(was) = was
        {
            next = was;
        }
        if let Some(new) = hit.copied.and_then(|text| read(&text)) {
            next = new;
        }
        if next != *v {
            *v = next;
        }
    }

    /// One of `options`, each with its words. `say` writes a value that is
    /// not one of them, which shows in red. With no options the row is off
    /// and says why: `none`.
    pub(super) fn choice<T: Clone, V: Clone + PartialEq>(
        &mut self,
        at: At<'_, T>,
        says: Says,
        icon: Option<Icon>,
        options: &[(V, String)],
        none: &str,
        say: impl Fn(&V) -> String,
        get: impl Fn(&mut T) -> Option<&mut V>,
    ) {
        let words = |v: &V| options.iter().find(|(o, _)| o == v).map_or_else(|| say(v), |(_, words)| words.clone());
        let read = |text: &str| options.iter().find(|(_, words)| words == text).map(|(v, _)| v.clone());
        self.row(at, says, get, &words, read, |sheet, v, w, change| {
            let on = options.iter().position(|(o, _)| o == v);
            let (shown, tip) = (words(v), Tip::new(says.1, says.2));
            let mut combo = Combo::new(says.0, tip, &shown, w).change(change).off(options.is_empty().then_some(none));
            if let Some(icon) = icon {
                combo = combo.icon(icon);
            }
            if on.is_none() {
                combo = combo.ink(t::ERROR);
            }
            let list: Vec<&str> = options.iter().map(|(_, words)| words.as_str()).collect();
            if let Some(n) = combo.choose(sheet.ui, &list, on.unwrap_or(list.len())) {
                *v = options[n].0.clone();
            }
        });
    }

    /// A name of the level.
    pub(super) fn named<T: Clone>(&mut self, at: At<'_, T>, says: Says, take: Take, get: impl Fn(&mut T) -> Option<&mut String>) {
        let options: Vec<(String, String)> = self.now.names(take).into_iter().map(|n| (n.clone(), n)).collect();
        self.choice(at, says, Some(icon_of(take)), &options, take.none(), String::clone, get);
    }

    /// One of `list`, a path or a name.
    pub(super) fn listed<T: Clone>(&mut self, at: At<'_, T>, says: Says, icon: Icon, list: &[String], none: &str, get: impl Fn(&mut T) -> Option<&mut String>) {
        let options: Vec<(String, String)> = list.iter().map(|n| (n.clone(), n.clone())).collect();
        self.choice(at, says, Some(icon), &options, none, String::clone, get);
    }

    pub(super) fn number<T: Clone, V: Clone + PartialEq>(
        &mut self,
        at: At<'_, T>,
        says: Says,
        num: Num,
        to: impl Fn(&V) -> f32,
        from: impl Fn(f32) -> V,
        get: impl Fn(&mut T) -> Option<&mut V>,
    ) {
        let [least, most] = num.ends;
        let show = |v: &V| format!("{:.*} {}", num.decimals, to(v), num.unit).trim_end().to_owned();
        let read = |text: &str| text.split(' ').next()?.parse::<f32>().ok().map(|x| from(x.clamp(least, most)));
        self.row(at, says, get, show, read, |sheet, v, w, change| {
            let mut x = to(v);
            let mut field = Number::new(says.0, Tip::new(says.1, says.2), w).step(num.step, num.decimals).unit(num.unit).change(change);
            if num.fills {
                field = field.ends(num.ends);
            }
            // A two-second delay fills a tenth of the bar. Longer delays
            // remain editable up to the script’s full limit.
            let meter = if num.unit == "seconds" { Some([0.0, 20.0]) } else { num.fills.then_some(num.ends) };
            if field.show_meter(sheet.ui, &mut x, meter) {
                *v = from(x.clamp(least, most));
                sheet.moved = true;
            }
        });
    }

    /// A line of text, taken when it is left or Return is pressed.
    pub(super) fn text<T: Clone>(&mut self, at: At<'_, T>, says: Says, hint: &str, get: impl Fn(&mut T) -> Option<&mut String>) {
        self.row(at, says, get, String::clone, |text| Some(text.to_owned()), |sheet, v, w, change| {
            let typing = match &*sheet.typed {
                Some((event, id, text)) if (*event, *id) == (sheet.event, says.0) => Some(text.clone()),
                _ => None,
            };
            let mine = typing.is_some();
            let mut text = typing.unwrap_or_else(|| v.clone());
            TextField::new(says.0, Tip::new(says.1, says.2), hint, w).change(change).show(sheet.ui, &mut text);
            if sheet.ui.is_item_active() {
                *sheet.typed = Some((sheet.event, says.0, text));
                return;
            }
            if sheet.ui.is_item_deactivated_after_edit() {
                v.clone_from(&text);
            }
            if mine {
                *sheet.typed = None;
            }
        });
    }

    /// The kind of a trigger or of an action, from a menu in groups. `make`
    /// makes one of a kind, or says what the level lacks for it. The mark
    /// answers with the saved kind.
    pub(super) fn kind<K>(&mut self, kinds: &Kinds<'_>, make: impl Fn(usize) -> Made<K>) -> Option<Picked<K>> {
        let (id, name, does) = kinds.says;
        let word = |n: Option<usize>| n.and_then(|n| kinds.names.get(n)).map_or("", |(_, words)| *words);
        let change = if kinds.was.is_some_and(|w| w != kinds.on) { Change::Everywhere } else { Change::None };
        let ui = self.ui;
        let (shown, old) = (word(Some(kinds.on)), word(kinds.was));
        let row = Property { id, tip: Tip::new(name, does), change, was: old, value: shown, ..Property::default() };
        let mut picked = None;
        let hit = row.show(ui, |w, _| {
            Combo::new(id, Tip::new(name, does), shown, w).change(change).list(ui, || picked = kind_rows(ui, kinds.names, Some(kinds.on), &make));
        });
        if hit.reset { Some(Picked::Saved) } else { picked.map(Picked::New) }
    }
}

pub(super) enum Picked<K> {
    New(K),
    /// The one that was saved.
    Saved,
}

/// The rows of an open menu of kinds, in their groups. One the level has
/// nothing for says so.
pub(super) fn kind_rows<K>(ui: &Ui, names: &[(&'static str, &'static str)], on: Option<usize>, make: impl Fn(usize) -> Made<K>) -> Option<K> {
    let mut picked = None;
    let mut group = "";
    for (n, (of, words)) in names.iter().enumerate() {
        if *of != group {
            group = *of;
            menu::group(ui, group);
        }
        let made = make(n);
        let off = made.as_ref().err().map(String::as_str);
        if MenuRow::new(&format!("event-kind-{n}"), words).radio(on == Some(n)).off(off).show(ui) && on != Some(n) {
            picked = made.ok();
        }
    }
    picked
}

const fn icon_of(take: Take) -> Icon {
    match take {
        Take::Area | Take::Spot | Take::Place => Icon::Volume,
        Take::Object | Take::Movable | Take::Gone => Icon::Crate,
        Take::Machine => Icon::Door,
        Take::Squad | Take::Slot | Take::LevelSquad => Icon::Squad,
    }
}
