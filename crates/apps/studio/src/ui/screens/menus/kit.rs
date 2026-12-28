//! What a screen is made of (docs/apps/studio/design/hud-ui.md, "Kit"): the
//! views of the kit, each with sample words and the options it has, to put
//! the screen that is open on, its parts ([`super::parts`]), and the icons of
//! the catalogue on what they will stand on, to carry onto the picture.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dear_imgui_rs::{MouseButton, StyleVar, TextureId, Ui};

use super::fits;
use super::hud_parts;
use super::parts::{PARTS, Shelf};
use crate::app::map_pack::Picture;
use crate::app::menus::MenusAction;
use crate::app::menus::kit::{Tab, in_header};
use crate::app::menus::places::name_of;
use crate::app::pieces::Front;
use crate::app::screen_kit::ui_kit::icons::{self, Art, Icon as Entry, Tint};
use crate::app::screen_kit::ui_kit::views::{self, OptionValue, Options, Values, ViewDef};
use crate::app::ui_screens::edit::EditAction;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::button::{Button, Tone, check};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, Change, Combo};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::{self as mark, Icon};
use crate::ui::kit::tile::{Plate, Small};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, fill, line, scroll, text};
use crate::ui::kit::words::Words;
use crate::ui::kit::{bar, menu, row, tabs};
use crate::ui::picture_actions;
use crate::ui::screens::glyphs::Icons;
use crate::ui::screens::model::parts::Draft;
use crate::ui::screens::parts::{button, fact, opens, words_in};
use crate::ui::shell::Cx;

const TABS: [(&str, &str); 3] = [
    ("Views", "Whole pages: a list with its description, a form, a message, a scoreboard and the others"),
    ("Parts", "A few pieces drawn together, to put on a page a view leaves room on, or on a HUD: a label and its value, a counter"),
    ("Icons", "Every picture and button a menu or a HUD can show, by name"),
];
/// What an icon is carried as.
const ICONS: &str = "kit-icons";
/// What the GPU has the pictures as.
pub(super) const KEY: &str = "kit/";
/// A view's picture is this wide at the least, and an icon's square this.
pub(super) const WIDE: f32 = 150.0;
const SIDE: f32 = 44.0;
/// The share of the pane what is picked has, and the most of it.
const FOOT: f32 = 0.52;
const FOOT_MOST: f32 = 420.0;
/// The height an icon is shown at on what it stands on.
const STAND: f32 = 72.0;

pub(super) struct Kit {
    tab: Tab,
    /// What is searched for in each.
    typed: [String; 3],
    parts: Shelf,
    /// The parts of a HUD, in their place while one is picked.
    hud_parts: hud_parts::Shelf,
    /// Only the icons that go on what is open.
    fits: bool,
    /// The view picked, and the options it is tried with.
    view: &'static str,
    options: Options,
    /// The screen the view was last picked for.
    of: Option<Front>,
    icon: Option<String>,
    /// It was gone to by its name, whatever the screen is on.
    asked: bool,
    /// Bring the one picked into sight.
    reveal: bool,
    draft: Draft,
    /// The characters of the game's font, cut from this sheet.
    cut: Option<Arc<Picture>>,
    glyphs: HashMap<String, Option<Arc<Picture>>>,
    /// The icons that go on a piece, by the screen, the piece, how many tags
    /// the map has and the drawing.
    fitting: Option<((Option<Front>, Option<String>, usize, Option<u64>), HashSet<&'static str>)>,
    more: bool,
}

impl Default for Kit {
    fn default() -> Self {
        Self {
            tab: Tab::Views,
            typed: Default::default(),
            parts: Shelf::default(),
            hud_parts: hud_parts::Shelf::default(),
            fits: false,
            view: views::all()[0].name,
            options: Options::new(),
            of: None,
            icon: None,
            asked: false,
            reveal: false,
            draft: Draft::default(),
            cut: None,
            glyphs: HashMap::new(),
            fitting: None,
            more: false,
        }
    }
}

/// A line of what is said of a thing: what it is, then the words.
fn told(ui: &Ui, what: &str, words: &str) {
    words_in(ui, &format!("{what} {words}"));
}

/// The options of `view` as rows, with those `set`. The one changed, and
/// what to, or none where it goes back to what the view has.
fn options(ui: &Ui, draft: &mut Draft, id: &str, view: &ViewDef, set: &Options, off: Option<&str>) -> Option<(&'static str, Option<OptionValue>)> {
    let mut to = None;
    for option in view.options {
        let id = format!("{id}-{}", option.name);
        let now = set.get(option.name);
        let value = now.map_or_else(|| option.standard.to_owned(), ToString::to_string);
        let change = if now.is_some() { Change::Everywhere } else { Change::None };
        let note = if value.is_empty() { "Worked out" } else { "" };
        let was = if option.standard.is_empty() { "Worked out" } else { option.standard };
        let tip = Tip::new(option.words, option.does).note(option.name);
        let row = Property { id: &id, tip, change, was, note, value: &value, off, ..Property::default() };
        let hit = row.show(ui, |w, _| match option.values {
            Values::Bool => {
                let mut on = value == "true";
                if check(ui, &id, &tip, &mut on, now.is_some(), off) {
                    to = Some((option.name, Some(OptionValue::Bool(on))));
                }
            }
            Values::Choice(all) => {
                let names: Vec<&str> = all.iter().map(|(_, words)| *words).collect();
                let on = all.iter().position(|(name, _)| *name == value).unwrap_or(all.len());
                let shown = names.get(on).copied().unwrap_or("Worked out");
                if let Some(n) = Combo::new(&id, tip, shown, w).change(change).off(off).choose(ui, &names, on) {
                    to = Some((option.name, Some(OptionValue::Choice(all[n].0.to_owned()))));
                }
            }
            Values::Number { least, most, step } => {
                let at = value.parse().unwrap_or(least);
                let ends = [least as f32, most as f32];
                if let Some(v) = draft.number(ui, &id, tip, at as f32, w, |field| field.step(step as f32, 0).ends(ends).change(change).off(off)) {
                    // On one of the values it takes.
                    let n = least + ((v.round() as i32 - least) as f32 / step as f32).round() as i32 * step;
                    to = Some((option.name, Some(OptionValue::Number(n.clamp(least, most)))));
                }
            }
        });
        if hit.reset && now.is_some() && off.is_none() {
            to = Some((option.name, None));
        }
    }
    to
}

/// The view the screen of ours `screen` is on, with its options.
fn on_view(app: &mut App, screen: &str) -> Option<(&'static ViewDef, Options)> {
    let doc = app.ui_screens.edit.ours.doc(screen).ok()?;
    Some((views::named(doc.view.as_deref()?)?, doc.options.clone()))
}

/// The view of the screen of ours that is open, among its values: which it
/// is and its options, each change one step of Undo. Whether it is on one.
pub(in crate::ui::screens) fn of_screen(cx: &mut Cx<'_, '_>, draft: &mut Draft, screen: &str, off: Option<&str>) -> bool {
    let Some((view, set)) = on_view(cx.app, screen) else { return false };
    let ui = cx.ui;
    row::group(ui, "View");
    let tip = Tip::new("View", "What places its pieces. Kit shows each of them").note(view.meaning);
    let names: Vec<&str> = views::all().iter().map(|v| v.words).collect();
    let at = views::all().iter().position(|v| v.name == view.name).unwrap_or(0);
    let mut picked = None;
    Property { id: "kit-view", tip, value: view.words, off, ..Property::default() }.show(ui, |w, _| {
        picked = Combo::new("kit-view", tip, view.words, w).off(off).choose(ui, &names, at);
    });
    if let Some(n) = picked.filter(|n| *n != at) {
        cx.actions.push(Action::UiEdit(EditAction::SetView { view: views::all()[n].name.to_owned(), options: Options::new() }));
    }
    if let Some((name, value)) = options(ui, draft, "kit-open", view, &set, off) {
        cx.actions.push(Action::UiEdit(EditAction::SetOption { name: name.to_owned(), value: value.map(|v| v.to_string()) }));
    }
    true
}

/// An icon or a part carried over `a`..`b` goes where it can on `front`, at
/// `at` in pixels of the picture, an icon on piece `over`: what a drop there
/// does shows, or why it does nothing.
pub(in crate::ui::screens) fn land(cx: &mut Cx<'_, '_>, front: &Front, over: Option<String>, at: [f32; 2], a: [f32; 2], b: [f32; 2]) {
    let part = drag::carries(PARTS);
    if !part && !drag::carries(ICONS) {
        return;
    }
    let ui = cx.ui;
    let dropped = drag::land(ui, a, b, |carried| {
        let Cargo::Entry { key, .. } = &carried.what else { return None };
        if part {
            return Some(cx.app.menus_part_to(Some(front), key, Some(at)).map(|to| to.does().to_owned()));
        }
        let icon = icons::named(key)?;
        Some(cx.app.menus_icon_to(Some(front), over.as_deref(), Some(at), icon).map(|to| to.does().to_owned()))
    });
    if let Some(Carried { what: Cargo::Entry { key, .. }, .. }) = dropped {
        let front = front.clone();
        cx.actions.push(Action::Menus(if part { MenusAction::UsePart { front, at: Some(at), part: key } } else { MenusAction::UseIcon { front, piece: over, at: Some(at), icon: key } }));
    }
}

impl Kit {
    /// Goes to a view, a part or an icon by its name.
    pub(super) fn go(&mut self, tab: Tab, name: Option<&str>) {
        self.tab = tab;
        let Some(name) = name else { return };
        match tab {
            Tab::Icons => self.icon = Some(name.to_owned()),
            Tab::Parts => {
                self.parts.go(name);
                self.hud_parts.go(name);
            }
            Tab::Views => {
                if let Some(view) = views::named(name) {
                    (self.view, self.options, self.asked) = (view.name, Options::new(), true);
                }
            }
        }
        self.typed[tab as usize].clear();
        self.fits = false;
        self.reveal = true;
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, glyphs: &Icons, front: Option<&Front>) {
        let (ui, room) = (cx.ui, cx.room);
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        let mut turned = None;
        bar::pane_tools(ui, room[0], 0.0, |end| {
            if end == bar::End::Left {
                turned = tabs::switch(ui, "menus-kit", &TABS, self.tab as usize);
            }
        });
        if let Some(n) = turned {
            self.tab = Tab::ALL[n];
        }
        bar::pane_tools(ui, room[0], 0.0, |end| {
            if end == bar::End::Left {
                let wide = (room[0] - 2.0 * space::ICON).max(size::SEARCH);
                bar::centred(ui, size::SEARCH, || {
                    let (id, find, does) = match self.tab {
                        Tab::Views => ("menus-kit-view", "Find a view", "By its name and what it is for"),
                        Tab::Parts => ("menus-kit-part", "Find a part", "By its name and what it is for"),
                        Tab::Icons => ("menus-kit-icon", "Find an icon", "By its name, what it shows and what it is used for"),
                    };
                    field::search(ui, id, Tip::new(find, does), find, &mut self.typed[self.tab as usize], wide);
                });
            }
        });
        let left = (room[1] - 2.0 * size::PANE_TOOLS).max(size::ROW);
        let foot = (left * FOOT).min(FOOT_MOST).floor();
        cx.room = [room[0], (left - foot).max(size::ROW)];
        match self.tab {
            Tab::Views => self.views(cx, front, foot),
            Tab::Parts => match front {
                Some(front) if front.is_hud() => self.hud_parts.draw(cx, &mut self.typed[1], front, foot),
                _ => self.parts.draw(cx, &mut self.typed[1], front, foot),
            },
            Tab::Icons => self.icons(cx, glyphs, front, foot),
        }
        cx.room = room;
    }

    // Views

    fn views(&mut self, cx: &mut Cx<'_, '_>, front: Option<&Front>, foot: f32) {
        let ui = cx.ui;
        if self.of.as_ref() != front {
            self.of = front.cloned();
            // The one the screen is on is what is looked at first.
            if !std::mem::take(&mut self.asked)
                && let Some(Front::Ours(screen)) = front
                && let Some((view, set)) = on_view(cx.app, screen)
            {
                (self.view, self.options, self.reveal) = (view.name, set, true);
            }
        }
        self.asked = false;
        let on = match front {
            Some(Front::Ours(screen)) => on_view(cx.app, screen).map(|(view, _)| view.name),
            _ => None,
        };
        let shown: Vec<&ViewDef> = views::all().iter().filter(|v| fits(&format!("{} {} {}", v.name, v.words, v.meaning), &self.typed[0])).collect();
        let room = cx.room;
        let mut wanted: Option<(&str, Options)> = None;
        scroll(ui, "##menus-kit-views", room, || {
            if shown.is_empty() {
                let words = format!("Nothing matches \u{201c}{}\u{201d}", self.typed[0].trim());
                if feedback::empty(ui, "menus-kit-no-view", Icon::Search, &words, "", Some(("Clear the search", "Lists every view again")), room) {
                    self.typed[0].clear();
                }
                return;
            }
            let [x, y] = ui.cursor_screen_pos();
            let across = ((room[0] - space::WORD) / (WIDE + space::WORD)).floor().max(1.0);
            let width = ((ui.content_region_avail()[0] - space::WORD) / across - space::WORD).max(1.0).floor();
            let step = Plate::height(width) + space::WORD;
            for (n, view) in shown.iter().enumerate() {
                let cell = [n as f32 % across, (n as f32 / across).floor()];
                ui.set_cursor_screen_pos([x + space::WORD + cell[0] * (width + space::WORD), y + space::ICON + cell[1] * step]);
                let in_view = ui.is_rect_visible([width, Plate::height(width)]);
                let (mut picture, mut nothing) = (None, "");
                if in_view {
                    match self.sample(cx, view.name, &Options::new(), view.name) {
                        Some(got) => (picture, nothing) = (got.0, got.1),
                        None => {
                            nothing = "Being drawn";
                            wanted.get_or_insert((view.name, Options::new()));
                        }
                    }
                }
                let id = format!("menus-kit-view-{}", view.name);
                let mark = (on == Some(view.name)).then_some((Icon::Done, "This screen"));
                let picked = self.view == view.name;
                let hit = Plate { id: &id, tip: Tip::new(view.words, view.meaning).note(view.name), picture, nothing, mark, selected: picked }.show(ui, width);
                if hit.clicked && !picked {
                    (self.view, self.options) = (view.name, Options::new());
                }
                if picked && std::mem::take(&mut self.reveal) && !in_view {
                    ui.set_scroll_here_y(0.5);
                }
            }
            end_at(ui, [x, y + space::ICON + (shown.len() as f32 / across).ceil() * step]);
        });
        let Some(view) = views::named(self.view) else { return };
        cx.room = [room[0], foot];
        scroll(ui, "##menus-kit-one-view", cx.room, || {
            self.view(cx, view, front, on, &mut wanted);
            ui.dummy([1.0, space::WORD]);
        });
        // One a frame: each is a whole page.
        if let Some((view, options)) = wanted {
            cx.app.ui_screens.draw_sample(view, &options);
            crate::perf::keep_drawing("kit");
        }
    }

    /// The sample of a view on the graphics card, under `key`, or why there
    /// is none. Nothing while it is to be drawn.
    fn sample(&self, cx: &mut Cx<'_, '_>, view: &str, options: &Options, key: &str) -> Option<(Option<TextureId>, &'static str)> {
        let (_, drawn) = cx.app.ui_screens.sample(view, options)?;
        Some(match drawn.clone() {
            Ok(picture) => (cx.studio.map_list.picture(cx.gpu, &format!("{KEY}view-{key}"), &picture), "Nothing to see"),
            Err(_) => (None, "It could not be drawn"),
        })
    }

    /// The view picked: what it is for, itself with the options tried, and
    /// the way onto the screen that is open.
    fn view<'a>(&mut self, cx: &mut Cx<'_, '_>, view: &'a ViewDef, front: Option<&Front>, on: Option<&str>, wanted: &mut Option<(&'a str, Options)>) {
        let ui = cx.ui;
        title(cx, view.words, if on == Some(view.name) { "This screen is on it" } else { "" });
        words_in(ui, view.meaning);
        let tried = !self.options.is_empty();
        if tried {
            let set = self.options.clone();
            let got = self.sample(cx, view.name, &set, "tried");
            if got.is_none() {
                wanted.get_or_insert((view.name, set.clone()));
            }
            let (picture, nothing) = got.unwrap_or((None, "Being drawn"));
            let [x, y] = ui.cursor_screen_pos();
            let width = (ui.content_region_avail()[0] - 2.0 * space::EDGE).min(2.0 * WIDE);
            ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
            let tip = Tip::new("With these options", "The view with sample words, as it is with what is set under it");
            Plate { id: "menus-kit-tried", tip, picture, nothing, mark: None, selected: false }.show(ui, width);
            end_at(ui, [x, y + 2.0 * space::ICON + Plate::height(width)]);
            // Why these don't go together, if they don't.
            if let Some((_, Err(why))) = cx.app.ui_screens.sample(view.name, &set) {
                feedback::message(ui, Level::Warning, why, ui.content_region_avail()[0]);
            }
        }
        let screen = match front {
            Some(Front::Ours(screen)) => Some(screen.as_str()),
            _ => None,
        };
        let same = on == Some(view.name) && screen.and_then(|s| on_view(cx.app, s)).is_some_and(|(_, set)| set == self.options);
        let off = match front {
            None => Some("Pick a screen first".to_owned()),
            Some(front) if screen.is_none() => Some(format!("Only a screen of ours is on a view, which {} is not", name_of(front))),
            Some(_) if same => Some("The screen is on it, with these options".to_owned()),
            Some(front) => cx.app.flat_refusal(front),
        };
        let does = "The view places its pieces from then on. Its words and its rows stay, and Undo puts it back";
        if button(ui, Button::new("menus-kit-use-view", "Use it on this screen", does).tone(Tone::Primary).off(off.as_deref())) {
            cx.actions.push(Action::UiEdit(EditAction::SetView { view: view.name.to_owned(), options: self.options.clone() }));
        }
        if !view.options.is_empty() {
            row::group(ui, "Options to try");
            if let Some((name, value)) = options(ui, &mut self.draft, "kit-try", view, &self.options, None) {
                match value {
                    Some(value) => drop(self.options.insert(name.to_owned(), value)),
                    None => drop(self.options.shift_remove(name)),
                }
            }
        }
        if !opens(ui, "menus-kit-takes", "What it takes", "", &mut self.more) {
            return;
        }
        for slot in view.slots {
            let need = if slot.needed { "It has to be there" } else { "It can be left out" };
            fact(ui, &format!("menus-kit-slot-{}", slot.id), slot.id, need, slot.words);
        }
        words_in(ui, &format!("It is {} by {} at the least and {} by {} at the most. {}", view.least[0], view.least[1], view.most[0], view.most[1], view.grows));
    }

    // Icons

    /// The picture of `icon` on the graphics card, how large it is, and
    /// whether one may still come.
    fn picture(&mut self, cx: &mut Cx<'_, '_>, glyphs: &Icons, icon: &Entry) -> (Option<(TextureId, [u32; 2])>, bool) {
        let got = match &icon.art {
            Art::Glyph(c) => {
                let sheet = glyphs.sheet_picture();
                if self.cut.as_ref().map(Arc::as_ptr) != sheet.map(Arc::as_ptr) {
                    self.cut = sheet.cloned();
                    self.glyphs.clear();
                }
                let unit = u16::try_from(u32::from(*c)).ok();
                Some(self.glyphs.entry(icon.name.clone()).or_insert_with(|| unit.and_then(|unit| glyphs.one(unit)).map(Arc::new)).clone())
            }
            Art::Picture { .. } => cx.app.menus_icon(icon),
        };
        let coming = got.is_none();
        let shown = got.flatten().and_then(|picture| {
            let id = cx.studio.map_list.picture(cx.gpu, &format!("{KEY}icon-{}", icon.name), &picture)?;
            Some((id, [picture.width, picture.height]))
        });
        (shown, coming)
    }

    fn icons(&mut self, cx: &mut Cx<'_, '_>, glyphs: &Icons, front: Option<&Front>, foot: f32) {
        let (ui, room) = (cx.ui, cx.room);
        let piece = front.and_then(|front| cx.app.piece_picked(front));
        let head = cx.app.menus_settings(front);
        let mut all = icons::find(&self.typed[2]);
        if self.fits && head {
            all.retain(|icon| in_header(icon));
        } else if self.fits {
            let rev = front.and_then(|front| cx.app.flat_rev(front));
            let of = (front.cloned(), piece.clone(), cx.app.shown_tags().tags().len(), rev);
            if self.fitting.as_ref().is_none_or(|(at, _)| *at != of) {
                self.fitting = Some((of, cx.app.menus_icons_for(front, piece.as_deref())));
            }
            let fitting = self.fitting.as_ref().map(|(_, names)| names);
            all.retain(|icon| fitting.is_some_and(|names| names.contains(icon.name.as_str())));
        }
        if self.icon.as_ref().is_none_or(|on| icons::named(on).is_none()) {
            self.icon = all.first().map(|icon| icon.name.clone());
        }
        let mut wanted: Vec<&Entry> = Vec::new();
        let [_, top] = ui.cursor_screen_pos();
        let id = "menus-kit-fits";
        let (name, does) = if head { ("Fits the header", "Shows only those a dialog's header has room and a picture for") } else { ("Fits", "Shows only those that go on the screen, or on the piece that is picked") };
        Property { id, tip: Tip::new(name, does), fixed: true, ..Property::default() }.show(ui, |_, _| {
            check(ui, id, &Tip::new(name, does), &mut self.fits, false, None);
        });
        let list = [room[0], (room[1] - (ui.cursor_screen_pos()[1] - top)).max(size::ROW)];
        scroll(ui, "##menus-kit-icons", list, || {
            if all.is_empty() {
                let (words, act) = if self.typed[2].trim().is_empty() {
                    ("Nothing fits what is picked".to_owned(), ("Show every icon", "Lists those that don't fit as well"))
                } else {
                    (format!("Nothing matches \u{201c}{}\u{201d}", self.typed[2].trim()), ("Clear the search", "Lists every icon again"))
                };
                if feedback::empty(ui, "menus-kit-no-icon", Icon::Search, &words, "", Some(act), list) {
                    self.typed[2].clear();
                    self.fits = false;
                }
                return;
            }
            if !self.typed[2].trim().is_empty() {
                // The best match first, whatever it is of.
                return self.tiles(cx, glyphs, front, piece.as_deref(), &all, &mut wanted);
            }
            for group in icons::groups() {
                let of: Vec<&Entry> = all.iter().copied().filter(|icon| icon.group == group.name).collect();
                if !of.is_empty() {
                    row::group(ui, &group.words);
                    self.tiles(cx, glyphs, front, piece.as_deref(), &of, &mut wanted);
                }
            }
        });
        if let Some(icon) = self.icon.as_deref().and_then(icons::named) {
            cx.room = [room[0], foot];
            scroll(ui, "##menus-kit-one-icon", cx.room, || {
                self.one(cx, glyphs, icon, front, piece.as_deref(), &mut wanted);
                ui.dummy([1.0, space::WORD]);
            });
        }
        if !wanted.is_empty() {
            cx.app.menus_draw_icons(&wanted);
            crate::perf::keep_drawing("kit");
        }
    }

    fn tiles<'a>(&mut self, cx: &mut Cx<'_, '_>, glyphs: &Icons, front: Option<&Front>, piece: Option<&str>, all: &[&'a Entry], wanted: &mut Vec<&'a Entry>) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let across = ((ui.content_region_avail()[0] - space::EDGE) / (SIDE + space::ICON)).floor().max(1.0);
        for (n, icon) in all.iter().enumerate() {
            let cell = [n as f32 % across, (n as f32 / across).floor()];
            ui.set_cursor_screen_pos([x + space::EDGE + cell[0] * (SIDE + space::ICON), y + cell[1] * (SIDE + space::ICON)]);
            let in_view = ui.is_rect_visible([SIDE; 2]);
            let (shown, coming) = if in_view { self.picture(cx, glyphs, icon) } else { (None, false) };
            if coming {
                wanted.push(icon);
            }
            let picked = self.icon.as_ref() == Some(&icon.name);
            let id = format!("menus-kit-icon-{}", icon.name);
            let tip = Tip::new(&icon.words, &icon.use_for).note(&icon.name);
            let hit = Small { id: &id, tip, picture: shown.map(|s| s.0), size: shown.map_or([1, 1], |s| s.1), on: picked }.show(ui, SIDE);
            if hit.clicked {
                self.icon = Some(icon.name.clone());
            }
            let list = menu::context(ui, &id, &hit);
            if list.is_some() || hit.clicked || hit.focused {
                let target = icon_target(cx.app, icon);
                if list.is_some() {
                    let off = target.is_none().then_some("This icon is a font character");
                    if let Some(update) = picture_actions::choices(ui, off)
                        && let Some(target) = target.clone()
                    {
                        picture_actions::start(cx.actions, target, update);
                    }
                }
                if let Some(target) = target {
                    picture_actions::remember(cx.app, target, hit.clicked || hit.focused);
                } else if hit.clicked || hit.focused {
                    #[cfg(feature = "native")]
                    cx.app.clear_picture_maker_row();
                }
            }
            drop(list);
            if picked && std::mem::take(&mut self.reveal) && !in_view {
                ui.set_scroll_here_y(0.5);
            }
            if hit.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
                use_it(cx, front, piece, icon);
            }
            drag::carry(ui, &hit, || Carried {
                what: Cargo::Entry { of: ICONS.to_owned(), key: icon.name.clone() },
                name: icon.words.clone(),
                icon: Icon::Picture,
                picture: shown.map(|s| s.0),
                count: 1,
            });
        }
        end_at(ui, [x, y + (all.len() as f32 / across).ceil() * (SIDE + space::ICON) + space::ICON]);
    }

    /// The icon picked, on what it will stand on, and what is known of it.
    fn one<'a>(&mut self, cx: &mut Cx<'_, '_>, glyphs: &Icons, icon: &'a Entry, front: Option<&Front>, piece: Option<&str>, wanted: &mut Vec<&'a Entry>) {
        let ui = cx.ui;
        title(cx, &icon.words, "");
        let (shown, coming) = self.picture(cx, glyphs, icon);
        if coming {
            wanted.push(icon);
        }
        stands(cx, shown);
        let target = icon_target(cx.app, icon);
        if let Some(target) = target {
            super::super::model::parts::tools(ui, || {
                let picked = picture_actions::tool(ui, "menus-kit-icon-maker", size::TOOL, &target, cx.actions);
                picture_actions::remember(cx.app, target, picked);
            });
        }
        if shown.is_none() && !coming {
            words_in(ui, &format!("Its picture is not in the map that is open. It is for: {}", icon.place.words().to_lowercase()));
        }
        words_in(ui, &icon.means);
        let off = cx.app.menus_icon_to(front, piece, None, icon);
        let does = off.as_ref().map_or("Puts it on what is picked", |to| to.does());
        if button(ui, Button::new("menus-kit-use-icon", "Use it", does).tone(Tone::Primary).off(off.as_ref().err().map(String::as_str))) {
            use_it(cx, front, piece, icon);
        }
        if let Some(instead) = icon.instead.as_deref().and_then(icons::named) {
            feedback::message(ui, Level::Info, &format!("It is nearly the same as {}. Take that one", instead.words), ui.content_region_avail()[0]);
            if button(ui, Button::new("menus-kit-instead", "Show that one", "Picks the icon to take in its place")) {
                self.go(Tab::Icons, Some(&instead.name));
            }
        }
        told(ui, "Use it for:", &icon.use_for);
        told(ui, "Not for:", &icon.avoid);
        if icon.unsure {
            words_in(ui, "What it shows is a guess");
        }
        let heights: Vec<String> = icon.sizes.iter().map(ToString::to_string).collect();
        fact(ui, "menus-kit-icon-name", "Name", "What a screen's file calls it", &icon.name);
        fact(ui, "menus-kit-icon-where", "Where", "The maps that have its picture", icon.place.words());
        fact(ui, "menus-kit-icon-sizes", "Sharp at", "The heights it is drawn at without going soft, the best first", &heights.join(", "));
        let ink = format!("{} by {} in {} by {}", icon.ink[0], icon.ink[1], icon.size[0], icon.size[1]);
        fact(ui, "menus-kit-icon-ink", "Size", "What is drawn in it, in the picture it is in", &ink);
        let tint = match icon.tint {
            Tint::White => "Takes any colour",
            Tint::One => "Has a pale colour of its own",
            Tint::Colour => "Has colours that mean something",
        };
        fact(ui, "menus-kit-icon-tint", "Colour", "How far it can be coloured", tint);
        if let Some(used) = &icon.used {
            told(ui, "In the game:", used);
        }
    }
}

/// The name of what is picked, over what is said of it.
pub(super) fn title(cx: &Cx<'_, '_>, name: &str, note: &str) {
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    fill(&theme::paint(), [x, y], [x + ui.content_region_avail()[0], y + 1.0], t::LINE);
    ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
    Words::Strong.show(ui, &cx.studio.fonts(), name);
    end_at(ui, [x, y + space::ICON + size::ROW]);
    if !note.is_empty() {
        words_in(ui, note);
    }
}

/// An icon on black, on a panel and on the row that has the focus.
fn stands(cx: &mut Cx<'_, '_>, shown: Option<(TextureId, [u32; 2])>) {
    let ui = cx.ui;
    let grounds = cx.app.ui_screens.grounds();
    let mut on = |key: &str, picture: Option<&Arc<Picture>>| picture.and_then(|p| cx.studio.map_list.picture(cx.gpu, &format!("{KEY}on-{key}"), p));
    let faces = [("Dark", None), ("Panel", on("panel", grounds.as_ref().map(|g| &g.panel))), ("Focused row", on("row", grounds.as_ref().map(|g| &g.row)))];
    let [x, y] = ui.cursor_screen_pos();
    let wide = ((ui.content_region_avail()[0] - 2.0 * space::EDGE - 2.0 * space::ICON) / 3.0).max(1.0).floor();
    for (n, (words, under)) in faces.into_iter().enumerate() {
        let at = [x + space::EDGE + n as f32 * (wide + space::ICON), y + space::ICON];
        let end = [at[0] + wide, at[1] + STAND];
        fill(&theme::paint(), at, end, t::BLACK);
        if let Some(under) = under {
            mark::part(ui, under, at, end, [0.0; 2], [1.0; 2]);
        }
        if let Some((picture, [w, h])) = shown {
            ui.set_cursor_screen_pos([at[0] + space::ICON, at[1] + space::ICON]);
            mark::fitted(ui, picture, [w as f32, h as f32], [wide - 2.0 * space::ICON, STAND - 2.0 * space::ICON]);
        }
        line(&theme::paint(), at, end, t::FIELD_LINE);
        ui.set_cursor_screen_pos([at[0], end[1]]);
        text(ui, &theme::paint(), at[0], end[1], size::ROW, wide, t::DIM, words);
    }
    end_at(ui, [x, y + space::ICON + STAND + size::ROW + space::ICON]);
}

fn icon_target(app: &App, icon: &Entry) -> Option<picture_actions::Target> {
    let Art::Picture { tag, image } = &icon.art else { return None };
    Some(picture_actions::bitmap_for(app, tag, usize::try_from(*image).ok()?))
}

fn use_it(cx: &mut Cx<'_, '_>, front: Option<&Front>, piece: Option<&str>, icon: &Entry) {
    match (cx.app.menus_icon_to(front, piece, None, icon), front) {
        (Ok(_), Some(front)) => {
            let (piece, icon) = (piece.map(str::to_owned), icon.name.clone());
            cx.actions.push(Action::Menus(MenusAction::UseIcon { front: front.clone(), piece, at: None, icon }));
        }
        (Err(why), _) => cx.app.error(why),
        _ => {}
    }
}
