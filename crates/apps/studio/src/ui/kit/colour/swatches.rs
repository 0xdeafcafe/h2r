//! Swatches: sets of colours to pick from and to drag on to any colour's
//! field, in the picker's foot.
//!
//! The kit has no files and no tags, so it is handed the sets ([`put`])
//! and hands back what a person wants done with them ([`asks`]); Studio's
//! `app::colours` does it. The sets of the game are read from the tags of
//! the player's own disc while Studio runs, and are not in it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dear_imgui_rs::{Key, Ui};

use super::value::Colour;
use crate::theme;
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tabs::switch;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, end_at, fill, line, over, scroll, text, tight, touch};

/// A swatch, the gap round it, and the height the sets have.
const CHIP: f32 = 16.0;
const GAP: f32 = 2.0;
const TALL: f32 = 116.0;

/// Where a set comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Source {
    /// The colours last picked.
    Recent,
    /// Every colour of the tag in front.
    Tag,
    /// The colours of the open level: its sky, water, fog and lights.
    Level,
    /// A person's own, saved with the package.
    Own,
    /// The game's, read from the disc.
    Game,
}

impl Source {
    pub(crate) const ALL: [Source; 5] = [Source::Recent, Source::Tag, Source::Level, Source::Own, Source::Game];

    /// Its word and what it holds.
    const fn words(self) -> (&'static str, &'static str) {
        match self {
            Source::Recent => ("Recent", "The colours picked last"),
            Source::Tag => ("Tag", "The colours of the tag in front"),
            Source::Level => ("Level", "The colours of this level: its sky, water, fog and lights"),
            Source::Own => ("Yours", "Your own sets, saved with the package"),
            Source::Game => ("Game", "Sets read from the game on your disc"),
        }
    }

    /// Why it holds nothing.
    const fn nothing(self) -> &'static str {
        match self {
            Source::Recent => "A colour you pick is kept here",
            Source::Tag => "Open a tag to have its colours here",
            Source::Level => "Open a level to have its colours here",
            Source::Own => "Make a set, or make one from a picture",
            Source::Game => "Read the sets from the disc",
        }
    }
}

/// One colour of a set.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Swatch {
    pub colour: Colour,
    /// What it is the colour of, or nothing.
    pub name: String,
}

/// Colours that belong together.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Set {
    pub key: String,
    pub name: String,
    pub source: Source,
    pub swatches: Vec<Swatch>,
}

/// What a person wants done with the sets.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ask {
    /// It was picked: it goes to the front of Recent.
    Used(Colour),
    /// A new set of one's own, with these in it.
    Make(Vec<Swatch>),
    Put { set: String, colour: Colour },
    /// Takes the `n`th out.
    Take { set: String, n: usize },
    Rename { set: String, name: String },
    Remove { set: String },
    /// A set made from a picture that is chosen.
    Picture,
    /// Read the game's sets from the disc.
    Read,
    /// Change the colours of a source together (`many`).
    Many(Source),
}

thread_local! {
    static SETS: RefCell<Rc<Vec<Set>>> = RefCell::new(Rc::new(Vec::new()));
    static ASKS: RefCell<Vec<Ask>> = const { RefCell::new(Vec::new()) };
    static SHOWN: Cell<Source> = const { Cell::new(Source::Recent) };
    /// The sets were on screen this frame: only then are they worth
    /// gathering.
    static WANTED: Cell<bool> = const { Cell::new(false) };
    /// The set being named, its name so far, and that the box is new.
    static NAMING: RefCell<Option<(String, String, bool)>> = const { RefCell::new(None) };
    /// Something the game's sets wait for (`Reading the disc`).
    static BUSY: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The sets there are, in the order they show.
pub(crate) fn put(sets: Rc<Vec<Set>>) {
    SETS.with(|s| *s.borrow_mut() = sets);
}

/// What the game's sets wait for, or why they cannot be read.
pub(crate) fn busy(what: Option<String>) {
    BUSY.with(|b| *b.borrow_mut() = what);
}

/// The source whose sets were on screen since the last call.
pub(crate) fn wanted() -> Option<Source> {
    WANTED.replace(false).then(|| SHOWN.get())
}

/// What was asked for since the last call.
pub(crate) fn asks() -> Vec<Ask> {
    ASKS.with(|a| std::mem::take(&mut *a.borrow_mut()))
}

pub(super) fn ask(what: Ask) {
    ASKS.with(|a| a.borrow_mut().push(what));
}

/// A colour was picked.
pub(super) fn used(c: Colour) {
    ask(Ask::Used(c));
}

/// The part just drawn is a colour: it can be dragged on to another.
pub(super) fn carry(ui: &Ui, on: &Touch, c: Colour) {
    drag::carry(ui, on, || Carried { what: Cargo::Colour(c), name: c.words(), icon: Icon::Colour, picture: None, count: 1 });
}

/// The sets of one source, `width` across. `now` is the colour in hand,
/// for a set to take. The colour that was picked.
pub(super) fn strip(ui: &Ui, width: f32, now: Colour) -> Option<Colour> {
    WANTED.set(true);
    let sets = SETS.with(|s| s.borrow().clone());
    let [x, y] = ui.cursor_screen_pos();
    let words = Source::ALL.map(Source::words);
    let on = Source::ALL.iter().position(|s| *s == SHOWN.get()).unwrap_or(0);
    if let Some(n) = switch(ui, "colour-source", &words, on) {
        SHOWN.set(Source::ALL[n]);
        NAMING.with(|n| *n.borrow_mut() = None);
    }
    let source = SHOWN.get();
    ui.set_cursor_screen_pos([x + width - size::FIELD, y + (size::TOOL - size::FIELD) * 0.5]);
    more(ui, source, &sets, now);
    end_at(ui, [x, y + size::TOOL + space::ICON]);
    let shown: Vec<&Set> = sets.iter().filter(|s| s.source == source).collect();
    let mut picked = None;
    let _apart = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([0.0; 2]));
    scroll(ui, "##colour-sets", [width, TALL], || {
        if shown.iter().all(|s| s.swatches.is_empty()) && source != Source::Own || shown.is_empty() {
            nothing(ui, source, width, now);
        }
        let named = shown.len() > 1 || matches!(source, Source::Own | Source::Game);
        for set in shown.iter().filter(|s| named || !s.swatches.is_empty()) {
            if let Some(c) = one(ui, set, named, width - space::EDGE, now) {
                picked = Some(c);
            }
        }
    });
    if let Some(c) = picked {
        used(c);
    }
    picked
}

fn nothing(ui: &Ui, source: Source, width: f32, now: Colour) {
    let busy = BUSY.with(|b| b.borrow().clone()).filter(|_| source == Source::Game);
    let [x, y] = ui.cursor_screen_pos();
    text(ui, &theme::paint(), x, y + space::ICON, size::ROW, width, t::DIM, busy.as_deref().unwrap_or(source.nothing()));
    end_at(ui, [x, y + size::ROW + 2.0 * space::ICON]);
    let does = match source {
        Source::Own => Some(("New set", "Makes a set with the colour in hand in it", Ask::Make(vec![Swatch { colour: now, name: String::new() }]))),
        Source::Game if busy.is_none() => Some(("Read the disc", "Reads the colours of the Covenant, the Forerunners, the humans and each level's sky", Ask::Read)),
        _ => None,
    };
    if let Some((words, about, what)) = does
        && Button::new("colour-sets-first", words, about).tone(Tone::Link).show(ui)
    {
        ask(what);
    }
}

/// The menu of the sets.
fn more(ui: &Ui, source: Source, sets: &[Set], now: Colour) {
    const LIST: &str = "##colour-sets-more";
    if Tool::new("colour-sets-menu", Icon::Down, "Sets", "New sets, a set from a picture, and changing many colours at once").side(size::FIELD).show(ui) {
        menu::open_below(ui, LIST, true);
    }
    let Some(_list) = menu::popup(ui, LIST) else { return };
    let this = || vec![Swatch { colour: now, name: String::new() }];
    if MenuRow::new("new", "New set from this colour").icon(Icon::Add).show(ui) {
        ask(Ask::Make(this()));
        SHOWN.set(Source::Own);
    }
    let all: Vec<Swatch> = sets.iter().filter(|s| s.source == source).flat_map(|s| s.swatches.clone()).collect();
    let words = format!("New set from {}", if source == Source::Recent { "the recent ones" } else { "all of these" });
    if MenuRow::new("all", &words).off(all.is_empty().then_some("There are none")).show(ui) {
        ask(Ask::Make(all));
        SHOWN.set(Source::Own);
    }
    if MenuRow::new("picture", "New set from a picture...").icon(Icon::Picture).does("Finds the colours a picture is mostly made of").show(ui) {
        ask(Ask::Picture);
        SHOWN.set(Source::Own);
    }
    menu::rule(ui);
    let which = matches!(source, Source::Tag | Source::Level);
    let off = (!which).then_some("Show the tag's or the level's colours first");
    if MenuRow::new("many", "Change these together...").does("Shifts the hue, warmth and brightness of several at once").off(off).show(ui) {
        ask(Ask::Many(source));
    }
    if MenuRow::new("read", "Read the game's again").icon(Icon::Refresh).show(ui) {
        ask(Ask::Read);
        SHOWN.set(Source::Game);
    }
}

/// How many swatches are in a row `width` across.
fn across(width: f32) -> usize {
    (((width + GAP) / (CHIP + GAP)).floor() as usize).max(1)
}

fn one(ui: &Ui, set: &Set, named: bool, width: f32, now: Colour) -> Option<Colour> {
    let from = ui.cursor_screen_pos();
    if named {
        head(ui, set, width, now);
    }
    let [x, y] = ui.cursor_screen_pos();
    let cols = across(width);
    let mut picked = None;
    for (n, s) in set.swatches.iter().enumerate() {
        ui.set_cursor_screen_pos([x + (n % cols) as f32 * (CHIP + GAP), y + (n / cols) as f32 * (CHIP + GAP)]);
        if chip(ui, set, n, s) {
            picked = Some(s.colour);
        }
    }
    let rows = set.swatches.len().div_ceil(cols).max(usize::from(named && set.source == Source::Own));
    let foot = y + rows as f32 * (CHIP + GAP) + space::ICON;
    end_at(ui, [x, foot]);
    if set.source == Source::Own {
        let takes = |c: &Carried| matches!(c.what, Cargo::Colour(_)).then(|| Ok(format!("Put it in {}", set.name)));
        if let Some(Carried { what: Cargo::Colour(colour), .. }) = drag::land(ui, from, [x + width, foot], takes) {
            ask(Ask::Put { set: set.key.clone(), colour });
        }
    }
    picked
}

/// A set's name, and for one's own what is done with it.
fn head(ui: &Ui, set: &Set, width: f32, now: Colour) {
    let [x, y] = ui.cursor_screen_pos();
    let own = set.source == Source::Own;
    if NAMING.with(|n| n.borrow().as_ref().is_some_and(|(key, ..)| *key == set.key)) {
        let (mut words, new) = NAMING.with(|n| n.borrow().as_ref().map(|(_, w, new)| (w.clone(), *new))).unwrap_or_default();
        if new {
            ui.set_keyboard_focus_here();
        }
        let id = format!("colour-set-name-{}", set.key);
        TextField::new(&id, Tip::new("Name", "What the set is called. Return keeps it"), "Name", width - size::FIELD).show(ui, &mut words);
        let (left, escape) = (ui.is_item_deactivated(), ui.is_key_pressed(Key::Escape));
        if left {
            NAMING.with(|n| *n.borrow_mut() = None);
            let name = words.trim();
            if !escape && !name.is_empty() && name != set.name {
                ask(Ask::Rename { set: set.key.clone(), name: name.to_owned() });
            }
        } else {
            NAMING.with(|n| *n.borrow_mut() = Some((set.key.clone(), words, false)));
        }
        end_at(ui, [x, y + size::FIELD + GAP]);
        return;
    }
    let tools = if own { 2.0 * size::FIELD } else { 0.0 };
    text(ui, &theme::paint(), x, y, size::FIELD, width - tools, t::LABEL, &set.name);
    if own {
        ui.set_cursor_screen_pos([x + width - tools, y]);
        let id = format!("colour-set-add-{}", set.key);
        if Tool::new(&id, Icon::Add, "Add this colour", "Puts the colour in hand in the set").side(size::FIELD).show(ui) {
            ask(Ask::Put { set: set.key.clone(), colour: now });
        }
        ui.set_cursor_screen_pos([x + width - size::FIELD, y]);
        let (id, list) = (format!("colour-set-more-{}", set.key), format!("##colour-set-list-{}", set.key));
        if Tool::new(&id, Icon::Down, "This set", "Renames it, or takes it away").side(size::FIELD).show(ui) {
            menu::open_below(ui, &list, true);
        }
        if let Some(_list) = menu::popup(ui, &list) {
            if MenuRow::new("rename", "Rename").show(ui) {
                NAMING.with(|n| *n.borrow_mut() = Some((set.key.clone(), set.name.clone(), true)));
            }
            if MenuRow::new("remove", "Delete the set").danger().show(ui) {
                ask(Ask::Remove { set: set.key.clone() });
            }
        }
    }
    end_at(ui, [x, y + size::FIELD]);
}

/// One swatch. Whether it was picked.
fn chip(ui: &Ui, set: &Set, n: usize, s: &Swatch) -> bool {
    let words = s.colour.words();
    let name = if s.name.is_empty() { s.colour.name() } else { s.name.clone() };
    let own = set.source == Source::Own;
    let tip = Tip::new(&name, "Press it to use it, or drag it on to a colour").note(&words);
    let on = tight(ui, || touch(ui, &format!("##colour-chip-{}-{n}", set.key), [CHIP; 2], &tip));
    let dl = theme::paint();
    fill(&dl, on.min, on.max, s.colour.ink());
    if s.colour.strength > 1.0 {
        // A light over white has a white corner.
        dl.add_poly(&[[on.max[0] - 6.0, on.min[1]], [on.max[0], on.min[1]], [on.max[0], on.min[1] + 6.0]], [1.0; 4]);
    }
    line(&dl, on.min, on.max, if over(ui, on.min, on.max) { t::TEXT } else { t::FIELD_LINE });
    on.ring(ui, &dl, false);
    carry(ui, &on, s.colour);
    let list = format!("##colour-chip-menu-{}-{n}", set.key);
    if on.asks_menu(ui) {
        menu::open_here(ui, &list);
    }
    if let Some(_list) = menu::here(ui, &list) {
        if MenuRow::new("copy", "Copy as #RRGGBB").icon(Icon::Copy).show(ui) {
            interact::set_system_text(ui, &s.colour.hex());
        }
        let off = (!own).then_some("Only your own sets can be changed");
        if MenuRow::new("take", "Take it out").off(off).danger().show(ui) {
            ask(Ask::Take { set: set.key.clone(), n });
        }
    }
    on.clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_swatches_as_fit_are_in_a_row() {
        assert_eq!(across(16.0), 1);
        assert_eq!(across(34.0), 2);
        assert_eq!(across(264.0), 14);
        assert_eq!(across(0.0), 1, "there is always one, so a row ends");
    }

    #[test]
    fn what_was_asked_is_handed_over_once() {
        ask(Ask::Read);
        used(Colour::default());
        assert_eq!(asks(), [Ask::Read, Ask::Used(Colour::default())]);
        assert!(asks().is_empty());
    }
}
