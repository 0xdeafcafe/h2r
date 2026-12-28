//! Swatches: sets of colours to pick from and to drag on to any colour's
//! field, and the gradients that are kept, in the picker's foot.
//!
//! The kit has no files and no tags, so it is handed the sets ([`put`])
//! and hands back what a person wants done with them ([`asks`]); Studio's
//! `app::colours` does it. The sets of the game are read from the tags of
//! the player's own disc while Studio runs, and are not in it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dear_imgui_rs::{StyleVar, Ui};

use super::gradient::{paint, squares};
use super::stops::{Along, Clip};
use super::value::Colour;
use crate::theme;
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::field::TextField;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Stick, across, column_wide, flow, solve};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::rename::{self, Draft};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, end_at, fill_value, line, mid, scroll, text, tight, touch};

/// A swatch, the gap between two, a set's row and the names before them.
const CHIP: f32 = 20.0;
const APART: f32 = 2.0;
const ROW: f32 = 24.0;
const NAME_W: f32 = 72.0;
/// A kept gradient's name before its bar, and the bar.
const BAR_NAME: f32 = 56.0;
const BAR: f32 = 14.0;
/// The keys of the sets of who made the game's things begin so.
pub(crate) const MADE: &str = "made-";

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

    /// What its colours are.
    const fn does(self) -> &'static str {
        match self {
            Source::Recent => "The colours picked last",
            Source::Tag => "The colours of the tag in front",
            Source::Level => "The colours of this level: its sky, water, fog and lights",
            Source::Own => "Your own, saved with the package",
            Source::Game => "Read from the game on your disc",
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

/// A gradient that is kept, for any other.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct KeptGradient {
    pub key: String,
    pub name: String,
    pub clip: Clip,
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
    /// It goes in the first of one's own sets, which is made if there is
    /// none.
    Keep(Colour),
    KeepGradient(Clip),
    /// A gradient made of a picture that is chosen, dark to light.
    GradientPicture,
    RenameGradient { key: String, name: String },
    DropGradient { key: String },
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
    /// Show what of a source has a colour.
    Find(Source, Colour),
}

thread_local! {
    static SETS: RefCell<Rc<Vec<Set>>> = RefCell::new(Rc::new(Vec::new()));
    static GRADIENTS: RefCell<Rc<Vec<KeptGradient>>> = RefCell::new(Rc::new(Vec::new()));
    static ASKS: RefCell<Vec<Ask>> = const { RefCell::new(Vec::new()) };
    /// The sets were on screen this frame: only then are they worth
    /// gathering.
    static WANTED: Cell<bool> = const { Cell::new(false) };
    /// What is being named, its name so far, and that the box is new.
    static NAMING: RefCell<Option<Draft<String>>> = const { RefCell::new(None) };
    /// Something the game's sets wait for (`Reading the disc`).
    static BUSY: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The sets that show every colour, by their keys.
    static OPENED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// How tall the rows were last.
    static HIGH: Cell<f32> = const { Cell::new(0.0) };
}

/// The sets there are.
pub(crate) fn put(sets: Rc<Vec<Set>>) {
    SETS.with(|s| *s.borrow_mut() = sets);
}

/// The gradients that are kept.
pub(crate) fn put_gradients(all: Rc<Vec<KeptGradient>>) {
    GRADIENTS.with(|g| *g.borrow_mut() = all);
}

/// What the game's sets wait for, or why they cannot be read.
pub(crate) fn busy(what: Option<String>) {
    BUSY.with(|b| *b.borrow_mut() = what);
}

/// Whether the sets or the gradients were on screen since the last call.
pub(crate) fn wanted() -> bool {
    WANTED.replace(false)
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

/// `body` over the rows' room: no taller than `tall`, past which it
/// scrolls, or with no end to it in a pane that scrolls itself.
fn room(ui: &Ui, id: &str, wide: f32, tall: f32, body: impl FnOnce()) {
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0; 2]));
    let body = || {
        let from = ui.cursor_screen_pos()[1];
        body();
        HIGH.set(ui.cursor_screen_pos()[1] - from);
    };
    if tall.is_finite() {
        scroll(ui, id, [wide, HIGH.get().clamp(ROW, tall)], body);
    } else {
        body();
    }
}

/// The places of `sets` in the order they show: what the colour in hand is
/// near to first, then who made the game's things, one's own, and the skies.
fn order(sets: &[Set]) -> Vec<usize> {
    let rank = |s: &Set| match s.source {
        Source::Level => 0,
        Source::Tag => 1,
        Source::Recent => 2,
        Source::Game if s.key.starts_with(MADE) => 3,
        Source::Own => 4,
        Source::Game => 5,
    };
    let mut all: Vec<usize> = (0..sets.len()).filter(|n| sets[*n].source == Source::Own || !sets[*n].swatches.is_empty()).collect();
    all.sort_by_key(|n| rank(&sets[*n]));
    all
}

/// A row for each set, `wide` across. `now` is the colour in hand, for a set
/// to take. The colour that was picked.
pub(super) fn rows(ui: &Ui, wide: f32, tall: f32, now: Colour) -> Option<Colour> {
    WANTED.set(true);
    let sets = SETS.with(|s| s.borrow().clone());
    let order = order(&sets);
    let mut picked = None;
    room(ui, "##colour-sets", wide, tall, || {
        // The room the bar of a list that scrolls takes.
        let wide = if tall.is_finite() && HIGH.get() > tall { wide - space::edge() } else { wide };
        let has = |source| order.iter().any(|n| sets[*n].source == source);
        let (own, game) = (has(Source::Own), has(Source::Game));
        let mut first = true;
        column_wide(ui, wide, |body| {
            for n in &order {
                let set = &sets[*n];
                // Where one's own go, when there are none yet.
                if !own && first && set.source == Source::Game && !set.key.starts_with(MADE) {
                    body.put(|wide| yours(ui, wide, now));
                    first = false;
                }
                let adds = set.source == Source::Own && std::mem::take(&mut first);
                if let Some(c) = body.put(|wide| row(ui, set, wide, now, adds)) {
                    picked = Some(c);
                }
            }
            if !own && first {
                body.put(|wide| yours(ui, wide, now));
            }
            if !game {
                body.put(|wide| unread(ui, wide));
            }
        });
    });
    if let Some(c) = picked {
        used(c);
    }
    picked
}

/// The row of one's own, before there are any.
fn yours(ui: &Ui, wide: f32, now: Colour) {
    let area = Area::here(ui, [wide, ROW]);
    across(ui, area.size(), &[Len::Is(NAME_W), Len::REST, Len::Is(size::TOOL)], space::WORD, |n, cell| match n {
        0 => words(ui, cell, t::LABEL, "Yours"),
        1 => words(ui, cell, t::DIM, "The star keeps a colour here"),
        _ => more(ui, now),
    });
    let takes = |c: &Carried| matches!(c.what, Cargo::Colour(_)).then(|| Ok("Keep it in Yours".to_owned()));
    let (a, b) = area.corners();
    if let Some(Carried { what: Cargo::Colour(c), .. }) = drag::land(ui, a, b, takes) {
        ask(Ask::Keep(c));
    }
}

fn words(ui: &Ui, area: Area, ink: [f32; 4], words: &str) {
    let ([x, y], _) = area.corners();
    text(ui, &theme::paint(), x, y, area.height(), area.width(), ink, words);
}

/// The game's sets are not read yet.
fn unread(ui: &Ui, wide: f32) {
    across(ui, [wide, ROW], &[Len::Is(NAME_W), Len::REST], space::WORD, |n, cell| {
        if n == 0 {
            words(ui, cell, t::LABEL, "The game's");
        } else if let Some(busy) = BUSY.with(|b| b.borrow().clone()) {
            words(ui, cell, t::DIM, &busy);
        } else {
            cell.stick(Stick::Left, [cell.width(), size::button()]).draw(ui, |_| {
                let does = "Reads the colours of the Covenant, the Forerunners, the humans and each level's sky from your disc";
                if Button::new("colour-sets-read", "Read them from the disc", does).tone(Tone::Link).show(ui) {
                    ask(Ask::Read);
                }
            });
        }
    });
}

/// The menu of the sets.
fn more(ui: &Ui, now: Colour) {
    const LIST: &str = "##colour-sets-more";
    if Tool::new("colour-sets-menu", Icon::Add, "New set", "Keeps this colour in a set of its own, or makes one from a picture").show(ui) {
        menu::open_below(ui, LIST, false);
    }
    let Some(_list) = menu::popup(ui, LIST) else { return };
    if MenuRow::new("keep", "Keep this colour").icon(Icon::Star).key(Bound::Own("S")).show(ui) {
        ask(Ask::Keep(now));
    }
    if MenuRow::new("new", "New set from this colour").icon(Icon::Add).show(ui) {
        ask(Ask::Make(vec![Swatch { colour: now, name: String::new() }]));
    }
    if MenuRow::new("picture", "New set from a picture...").icon(Icon::Picture).does("Finds the colours a picture is mostly made of").show(ui) {
        ask(Ask::Picture);
    }
    menu::rule(ui);
    if MenuRow::new("read", "Read the game's again").icon(Icon::Refresh).show(ui) {
        ask(Ask::Read);
    }
}

/// How many swatches fit in `room`.
fn fit(room: f32) -> usize {
    (((room + APART) / (CHIP + APART)).floor() as usize).max(1)
}

fn row(ui: &Ui, set: &Set, wide: f32, now: Colour, adds: bool) -> Option<Colour> {
    let mut parts = vec![Len::Is(NAME_W), Len::REST];
    if adds {
        parts.push(Len::Is(size::TOOL));
    }
    let room = solve(&parts, wide, space::WORD)[1].1;
    let all = set.swatches.len();
    let too_many = all > fit(room);
    let open = too_many && OPENED.with(|o| o.borrow().contains(&set.key));
    let cols = if too_many { fit(room - CHIP - APART) } else { fit(room) };
    let rows = if open { all.div_ceil(cols) } else { 1 };
    let area = Area::here(ui, [wide, rows as f32 * ROW]);
    let mut picked = None;
    across(ui, area.size(), &parts, space::WORD, |n, column| match n {
        0 => {
            column.stick(Stick::TopLeft, [column.width(), ROW]).draw(ui, |area| head(ui, set, now, area.width()));
        }
        1 => {
            picked = chips(ui, column, set, now, cols, open, too_many);
        }
        _ => {
            column.stick(Stick::Top, [size::TOOL; 2]).draw(ui, |_| more(ui, now));
        }
    });
    if set.source == Source::Own {
        let takes = |c: &Carried| matches!(c.what, Cargo::Colour(_)).then(|| Ok(format!("Put it in {}", set.name)));
        let (a, b) = area.corners();
        if let Some(Carried { what: Cargo::Colour(colour), .. }) = drag::land(ui, a, b, takes) {
            ask(Ask::Put { set: set.key.clone(), colour });
        }
    }
    picked
}

fn chips(ui: &Ui, area: Area, set: &Set, now: Colour, cols: usize, open: bool, too_many: bool) -> Option<Colour> {
    let mut dock = Dock::new(ui, area);
    let more = too_many.then(|| dock.gap(APART).cut(Edge::Right, Len::Is(CHIP)));
    let count = set.swatches.len();
    let shown = if open { count } else { cols.min(count) };
    let mut picked = None;
    dock.rest().draw(ui, |area| {
        flow(ui, area.width(), [APART, 0.0], &vec![[CHIP, ROW]; shown], |n, cell| {
            cell.stick(Stick::Centre, [CHIP; 2]).draw(ui, |_| {
                if chip(ui, set, n, &set.swatches[n], now) {
                    picked = Some(set.swatches[n].colour);
                }
            });
        });
    });
    if let Some(more) = more {
        let (icon, name) = if open { (Icon::Remove, "Fewer") } else { (Icon::More, "All of them") };
        let does = format!("{} has {count} colours", set.name);
        more.stick(Stick::TopRight, [CHIP, ROW]).draw(ui, |cell| {
            cell.stick(Stick::Centre, [CHIP; 2]).draw(ui, |_| {
                if Tool::new(&format!("colour-set-all-{}", set.key), icon, name, &does).side(CHIP).show(ui) {
                    OPENED.with(|o| {
                        let mut o = o.borrow_mut();
                        if open { o.retain(|k| *k != set.key) } else { o.push(set.key.clone()) }
                    });
                }
            });
        });
    }
    picked
}

/// The box `key` is named in, while it is: what it is called now goes to
/// `done` when that is another name.
fn naming(ui: &Ui, key: &str, width: f32, done: impl FnOnce(String)) -> bool {
    let Some(mut draft) = NAMING.with_borrow_mut(|n| n.take_if(|draft| draft.of == key)) else { return false };
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x, mid(y, ROW, size::field())]);
    let tip = Tip::new("Name", "Return keeps it. Escape puts it back");
    let id = format!("colour-name-{key}");
    let field = TextField::new(&id, tip, "Name", width);
    match draft.show(ui, field) {
        Some(Some(name)) => {
            NAMING.with_borrow_mut(|n| *n = Some(draft));
            done(name);
        }
        Some(None) => {}
        None => NAMING.with_borrow_mut(|n| *n = Some(draft)),
    }
    true
}

/// Return the app's answer to the field that sent the rename.
pub(crate) fn rename_answer(key: &str, answer: Result<(), String>) {
    NAMING.with_borrow_mut(|n| {
        if let Some(mut draft) = n.take_if(|draft| draft.of == key)
            && let Err(why) = answer
        {
            draft.refuse(why);
            *n = Some(draft);
        }
    });
}

fn rename(key: &str, name: &str) {
    NAMING.with(|n| *n.borrow_mut() = Some(Draft::new(key.to_owned(), name)));
}

/// A set's name, and what is done with all of it.
fn head(ui: &Ui, set: &Set, now: Colour, width: f32) {
    if naming(ui, &set.key, width, |name| ask(Ask::Rename { set: set.key.clone(), name })) {
        return;
    }
    let count = match set.swatches.len() {
        1 => "1 colour".to_owned(),
        n => format!("{n} colours"),
    };
    let tip = Tip::new(&set.name, set.source.does()).note(&count).beside();
    let on = tight(ui, || touch(ui, &format!("##colour-set-{}", set.key), [width, ROW], &tip));
    let [x, y] = on.min;
    text(ui, &theme::paint(), x, y, ROW, width, on.ease(t::LABEL, t::TEXT, t::TEXT), &set.name);
    on.ring(ui, &theme::paint(), false);
    if set.source == Source::Own && rename::requested(ui, &on) {
        rename(&set.key, &set.name);
    }
    let list = format!("##colour-set-list-{}", set.key);
    if on.clicked || on.asks_menu(ui) {
        menu::open_below(ui, &list, false);
    }
    let Some(_list) = menu::popup(ui, &list) else { return };
    if matches!(set.source, Source::Tag | Source::Level)
        && MenuRow::new("many", "Change these together...").does("Shifts the hue, warmth and light of several at once").show(ui)
    {
        ask(Ask::Many(set.source));
    }
    let own = set.source == Source::Own;
    if own {
        if MenuRow::new("add", "Add this colour").icon(Icon::Add).show(ui) {
            ask(Ask::Put { set: set.key.clone(), colour: now });
        }
        if MenuRow::new("rename", "Rename").does("Changes the name shown here").key(Bound::Own("F2")).show(ui) {
            rename(&set.key, &set.name);
        }
        menu::rule(ui);
        if MenuRow::new("remove", "Delete the set").danger().show(ui) {
            ask(Ask::Remove { set: set.key.clone() });
        }
    } else if MenuRow::new("copy", "Copy to a set of yours").icon(Icon::Add).show(ui) {
        ask(Ask::Make(set.swatches.clone()));
    }
}

/// One swatch. Whether it was picked.
fn chip(ui: &Ui, set: &Set, n: usize, s: &Swatch, now: Colour) -> bool {
    let name = if s.name.is_empty() { s.colour.name() } else { s.name.clone() };
    let does = format!("{}. Click uses it, a drag puts it on any colour", s.colour.words());
    let tip = Tip::new(&name, &does).beside();
    let on = tight(ui, || touch(ui, &format!("##colour-chip-{}-{n}", set.key), [CHIP; 2], &tip));
    let same = s.colour.bytes() == now.bytes() && (s.colour.strength - now.strength).abs() < 0.01;
    paint_chip(ui, &on, s.colour, same);
    carry(ui, &on, s.colour);
    let list = format!("##colour-chip-menu-{}-{n}", set.key);
    if on.asks_menu(ui) {
        menu::open_here(ui, &list);
    }
    if let Some(_list) = menu::here(ui, &list) {
        if MenuRow::new("copy", "Copy as code").icon(Icon::Copy).show(ui) {
            interact::set_system_text(ui, &s.colour.hex());
        }
        if set.source != Source::Own && MenuRow::new("keep", "Keep in Yours").icon(Icon::Star).show(ui) {
            ask(Ask::Keep(s.colour));
        }
        // What is on the page a set is not of is looked for in the level.
        let where_used = if set.source == Source::Tag { Source::Tag } else { Source::Level };
        if MenuRow::new("find", "Find where it is used").icon(Icon::Search).does("Shows everything of the level, or of the tag these are of, that has it").show(ui) {
            ask(Ask::Find(where_used, s.colour));
        }
        if matches!(set.source, Source::Tag | Source::Level) && MenuRow::new("many", "Change it everywhere...").does("Opens every colour here, to change several at once").show(ui) {
            ask(Ask::Many(set.source));
        }
        if set.source == Source::Own && MenuRow::new("take", "Take it out").danger().show(ui) {
            ask(Ask::Take { set: set.key.clone(), n });
        }
    }
    on.clicked
}

/// The gradients that are kept, `wide` across. `this` is the one in hand,
/// and `refuses` says why another cannot take its place. The one picked.
pub(super) fn gradients(ui: &Ui, wide: f32, tall: f32, this: &Clip, refuses: impl Fn(&Clip) -> Option<&'static str>) -> Option<Clip> {
    WANTED.set(true);
    let all = GRADIENTS.with(|g| g.borrow().clone());
    let keep = Button::new("colour-gradient-keep", "Keep this one", "Puts it with these, saved with the package").tone(Tone::Link);
    let w = keep.natural(ui);
    let mut picked = None;
    let list = || {
        column_wide(ui, wide, |body| {
            if all.is_empty() {
                body.band(ROW, |area| words(ui, area, t::DIM, "One you keep is here for any gradient"));
            }
            for g in all.iter() {
                if body.put(|wide| gradient(ui, g, wide, refuses(&g.clip))) {
                    picked = Some(g.clip.clone());
                }
            }
        });
    };
    column_wide(ui, wide, |body| {
        body.band(size::row(), |row| {
            across(ui, row.size(), &[Len::REST, Len::Is(w)], space::WORD, |n, cell| {
                if n == 0 {
                    words(ui, cell, t::DIM, "Gradients kept");
                } else if keep.show(ui) {
                    ask(Ask::KeepGradient(this.clone()));
                }
            });
        });
        body.put(|wide| room(ui, "##colour-gradients", wide, tall, list));
    });
    picked
}

/// One of them. Whether it was picked.
fn gradient(ui: &Ui, g: &KeptGradient, wide: f32, off: Option<&'static str>) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let (left, long) = (x + BAR_NAME + space::edge(), wide - BAR_NAME - space::edge());
    if naming(ui, &g.key, wide, |name| ask(Ask::RenameGradient { key: g.key.clone(), name })) {
        end_at(ui, [x, y + ROW]);
        return false;
    }
    let clicked = {
        let _off = crate::ui::kit::touch::disabled::off(ui, off);
        let tip = Tip::new(&g.name, "Click uses it here, a drag puts it on any gradient").beside();
        let on = tight(ui, || touch(ui, &format!("##colour-gradient-{}", g.key), [wide, ROW], &tip));
        let dl = theme::paint();
        text(ui, &dl, x, y, ROW, BAR_NAME, on.ease(t::LABEL, t::TEXT, t::TEXT), &g.name);
        let top = y + (ROW - BAR) * 0.5;
        let (a, b) = ([left, top], [left + long, top + BAR]);
        let stops = g.clip.stops();
        squares(&dl, a, b);
        paint(&dl, a, b, &Along::SHARE, g.clip.kept, &stops, |at| stops.at(at));
        line(&dl, a, b, on.ease(t::FIELD_LINE, t::TEXT, t::ACCENT));
        on.ring(ui, &dl, false);
        drag::carry(ui, &on, || Carried { what: Cargo::Gradient(g.clip.clone()), name: g.name.clone(), icon: Icon::Colour, picture: None, count: 1 });
        if off.is_none() && rename::requested(ui, &on) {
            rename(&g.key, &g.name);
        }
        let list = format!("##colour-gradient-menu-{}", g.key);
        if on.asks_menu(ui) {
            menu::open_here(ui, &list);
        }
        if let Some(_list) = menu::here(ui, &list) {
            if MenuRow::new("copy", "Copy the gradient").icon(Icon::Copy).show(ui) {
                super::strip::copy(g.clip.clone());
            }
            if MenuRow::new("rename", "Rename").does("Changes the name shown here").key(Bound::Own("F2")).show(ui) {
                rename(&g.key, &g.name);
            }
            menu::rule(ui);
            if MenuRow::new("drop", "Delete it").danger().show(ui) {
                ask(Ask::DropGradient { key: g.key.clone() });
            }
        }
        on.clicked && off.is_none()
    };
    end_at(ui, [x, y + ROW]);
    clicked
}

/// A colour preset in a panel. A press takes the colour as it is.
pub(crate) fn colour_chip(ui: &Ui, id: &str, colour: [f32; 3], selected: bool, words: &str) -> bool {
    let [r, g, b] = colour;
    let colour = super::Kept::Screen.read([r, g, b, 1.0]);
    let tip = Tip::new(words, "Use this colour");
    let on = touch(ui, &format!("##{id}"), [crate::ui::kit::tokens::density::control_h(); 2], &tip);
    paint_chip(ui, &on, colour, selected);
    on.clicked
}

fn paint_chip(ui: &Ui, on: &Touch, colour: Colour, selected: bool) {
    let dl = theme::paint();
    fill_value(&dl, on.min, on.max, colour.ink());
    if colour.strength > 1.0 {
        // A light over white has a white corner.
        dl.add_poly(&[[on.max[0] - 6.0, on.min[1]], [on.max[0], on.min[1]], [on.max[0], on.min[1] + 6.0]], theme::ink(t::MARK));
    }
    line(&dl, on.min, on.max, if selected || on.hovered || on.held { t::TEXT } else { t::FIELD_LINE });
    if selected {
        line(&dl, on.min.map(|v| v + 1.0), on.max.map(|v| v - 1.0), t::LINK);
    }
    on.ring(ui, &dl, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_swatches_as_fit_are_in_a_row() {
        assert_eq!((fit(20.0), fit(42.0), fit(41.0)), (1, 2, 1));
        assert_eq!(fit(0.0), 1, "there is always one, so a row ends");
        assert_eq!((fit(320.0 - NAME_W - space::edge()), fit(288.0 - NAME_W - space::edge())), (11, 9));
    }

    #[test]
    fn the_rows_go_from_what_is_near_to_the_skies() {
        let set = |key: &str, source, n: usize| Set {
            key: key.into(),
            name: key.into(),
            source,
            swatches: vec![Swatch { colour: Colour::default(), name: String::new() }; n],
        };
        let all = [
            set("recent", Source::Recent, 2),
            set("tag", Source::Tag, 0),
            set("level", Source::Level, 1),
            set("set-1", Source::Own, 0),
            set("sky-x", Source::Game, 1),
            set("made-Covenant", Source::Game, 1),
        ];
        let keys: Vec<&str> = order(&all).into_iter().map(|n| all[n].key.as_str()).collect();
        assert_eq!(keys, ["level", "recent", "made-Covenant", "set-1", "sky-x"], "an empty one is left out, but for one's own");
    }

    #[test]
    fn what_was_asked_is_handed_over_once() {
        ask(Ask::Read);
        used(Colour::default());
        assert_eq!(asks(), [Ask::Read, Ask::Used(Colour::default())]);
        assert!(asks().is_empty());
    }
}
