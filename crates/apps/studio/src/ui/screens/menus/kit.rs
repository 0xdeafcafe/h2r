//! What a screen is made of (docs/apps/studio/design/hud-ui.md, "Kit"): the
//! views of the kit, each with sample words and the options it has, to put
//! the screen that is open on, its parts ([`super::parts`]), and the icons of
//! the catalogue on what they will stand on, to carry onto the picture.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dear_imgui_rs::{Key, StyleVar, TextureId, Ui};

use super::fits;
use super::hud_parts;
use super::parts::{PARTS, Shelf};
use crate::app::map_pack::Picture;
use crate::app::menus::MenusAction;
use crate::app::menus::kit::{Destination, IconPreview, IconTo, Tab, in_header};
use crate::app::menus::places::name_of;
use crate::app::pieces::{Front, SIZE};
use crate::app::screen_kit::ui_kit::icons::{self, Art, Icon as Entry, Tint};
use crate::app::screen_kit::ui_kit::views::{self, OptionValue, Options, Values, ViewDef};
use crate::app::ui_screens::edit::EditAction;
use crate::app::{Action, App};
use crate::ui::kit::button::{Button, Tone, check};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, Change, Combo};
use crate::ui::kit::form::{Property, Settings};
use crate::ui::kit::icon::{self as mark, Icon};
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::tile::Plate;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{across, scroll};
use crate::ui::kit::words::{self, Words};
use crate::ui::kit::{bar, menu, row, tabs};
use crate::ui::picture_actions;
use crate::ui::screens::glyphs::Icons;
use crate::ui::screens::model::parts::Draft;
use crate::ui::screens::parts::{button, fact, inset, opens, words_in};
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
/// A part's picture is this wide at the least.
pub(super) const WIDE: f32 = size::LIST_SIDE_MIN;
/// The height an icon is shown at on what it stands on.
const STAND_W: f32 = size::MENU_ICON_TRIAL[0];
const STAND: f32 = size::MENU_ICON_TRIAL[1];
const ICONS_SHOWN: usize = 6;
const VIEW_PICTURE: f32 = size::MENU_VIEWS;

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
    try_header: bool,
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
    icons_frame: Option<usize>,
    strip_frame: Option<usize>,
    strip_pick: Option<&'static str>,
    folded: HashSet<String>,
    expanded: HashSet<String>,
    icon_list_height: Option<f32>,
    details: bool,
    shut_icon: BTreeSet<&'static str>,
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
            try_header: false,
            asked: false,
            reveal: false,
            draft: Draft::default(),
            cut: None,
            glyphs: HashMap::new(),
            fitting: None,
            more: false,
            icons_frame: None,
            strip_frame: None,
            strip_pick: None,
            folded: icons::groups().iter().skip(1).map(|g| g.name.clone()).collect(),
            expanded: HashSet::new(),
            icon_list_height: None,
            details: false,
            shut_icon: BTreeSet::new(),
        }
    }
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

/// A settings dialog can get its layout directly from the settings block.
/// Show its design in the gallery without treating it as an editable view.
fn layout_view(app: &mut App, screen: &str) -> Option<(&'static ViewDef, Options)> {
    let doc = app.ui_screens.edit.ours.doc(screen).ok()?;
    let name = doc.view.as_deref().or_else(|| doc.settings.as_ref().and(doc.layout.as_deref()))?;
    Some((views::named(name)?, doc.options.clone()))
}

fn gallery_label(view: &ViewDef) -> (&str, &str) {
    match view.name {
        "list" => ("List", "Rows and picture"),
        "detail" => ("Detail", "Facts and actions"),
        "settings" => ("Settings", "Rows and values"),
        "picker" => ("Picker", "One value"),
        "form" => ("Form", "Fields and action"),
        "scoreboard" => ("Scoreboard", "Names and scores"),
        "message" => ("Message", "Question and answers"),
        "notice" => ("Notice", "One message"),
        "progress" => ("Progress", "Time remaining"),
        "code" => ("Code entry", "One digit at a time"),
        "cards" => ("Cards", "Pictures or names"),
        "floating" => ("Floating menu", "Actions over a picture"),
        _ => (view.words, view.meaning),
    }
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

mod drop;
use drop::paint_trial;

/// An icon or part can land inside the picture, even while zoomed or panned.
/// A release resolves the piece under the pointer again before dispatch.
pub(in crate::ui::screens) fn land(cx: &mut Cx<'_, '_>, front: &Front, over: Option<String>, at: [f32; 2], corner: [f32; 2], view: &crate::ui::kit::flat::View) {
    let part = drag::carries(PARTS);
    if !part && !drag::carries(ICONS) {
        cx.app.menus.icon_preview = None;
        // A settings header has just one destination. Arrowing through
        // compatible icons can therefore show the same trial as a drag.
        if let Some((frame, screen, key)) = &cx.app.menus.header_trial
            && *frame + 1 >= cx.ui.frame_count() && screen == front
            && let Some(icon) = icons::named(key)
            && let Some(art) = cx.studio.map_list.held(&format!("{KEY}icon-{key}"))
            && let Ok(to) = cx.app.menus_icon_preview(front, None, [0.0; 2], icon)
            && to.to == IconTo::Header
        {
            paint_trial(cx, view, corner, &to, Some(art));
        }
        return;
    }
    let ui = cx.ui;
    let (a, b) = view.on_screen(corner, cx.room, &[0.0, 0.0, SIZE[0], SIZE[1]]);
    let a = [a[0].max(corner[0]), a[1].max(corner[1])];
    let b = [b[0].min(corner[0] + cx.room[0]), b[1].min(corner[1] + cx.room[1])];
    let mut trial = None;
    let dropped = drag::land(ui, a, b, |carried| {
        let Cargo::Entry { key, .. } = &carried.what else { return None };
        if part {
            return Some(cx.app.menus_part_to(Some(front), key, Some(at)).map(|to| to.does().to_owned()));
        }
        let icon = icons::named(key)?;
        let target = cx.app.menus_icon_preview(front, over.as_deref(), at, icon);
        let said = target.as_ref().map(Destination::does).map_err(|why| crate::plain::shown(why).into_owned());
        if let Ok(to) = &target {
            let art = carried.picture.or_else(|| cx.studio.map_list.held(&format!("{KEY}icon-{key}")));
            paint_trial(cx, view, corner, to, art);
        }
        let rev = cx.app.flat_rev(front);
        trial = Some(IconPreview { frame: ui.frame_count(), front: front.clone(), icon: key.clone(), rev, target });
        Some(said)
    });
    cx.app.menus.icon_preview = trial;
    if let Some(Carried { what: Cargo::Entry { key, .. }, .. }) = dropped {
        let front = front.clone();
        cx.actions.push(Action::Menus(if part { MenusAction::UsePart { front, at: Some(at), part: key } } else { MenusAction::UseIcon { front, piece: over, at: Some(at), icon: key } }));
    }
}

impl Kit {
    pub(super) fn icon_status(&self, app: &App, status: &mut super::Status) {
        let dragging = drag::carries(ICONS);
        if !dragging && (self.tab != Tab::Icons || !app.frame.panes.layout("menus-design")
            .front.get(&super::Place::Left).is_some_and(|id| id == super::KIT)) {
            return;
        }
        let trial = app.menus.icon_preview.as_ref().filter(|_| dragging);
        let Some(icon) = trial.map(|p| p.icon.as_str()).or(self.icon.as_deref()).and_then(icons::named) else { return };
        let [w, h] = icon.size;
        status.cells.splice(..0, [
            super::Cell { id: "menus-icon", words: icon.words.clone(), does: "The icon picked in Kit", acts: false },
            super::Cell { id: "menus-icon-size", words: format!("{w} × {h} px"), does: "The whole image, including clear pixels", acts: false },
        ]);
        if let Some(p) = trial {
            status.hint = match &p.target {
                Ok(to) if to.to == IconTo::Header => "Drop to replace the header picture. Escape cancels the drag.".into(),
                Ok(to) => format!("{}. Escape cancels the drag.", to.does()),
                Err(why) => why.clone(),
            };
        } else if app.menus.header_trial.is_some() && self.try_header && app.ui_screens.edit.last_error.is_none() {
            status.hint = "Use it to replace the header picture. Escape cancels the preview.".into();
        }
    }

    /// Goes to a view, a part or an icon by its name.
    pub(super) fn go(&mut self, tab: Tab, name: Option<&str>) {
        self.tab = tab;
        let Some(name) = name else { return };
        match tab {
            Tab::Icons => {
                self.icon = Some(name.to_owned());
                self.try_header = true;
                if let Some(icon) = icons::named(name) {
                    self.folded = icons::groups().iter().filter(|g| g.name != icon.group).map(|g| g.name.clone()).collect();
                    self.fits = false;
                }
            }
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
        self.reveal = true;
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, glyphs: &Icons, front: Option<&Front>) {
        let (ui, room) = (cx.ui, cx.room);
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        let mut pane = Dock::new(ui, Area::here(ui, room));
        let mut turned = None;
        let icons = self.tab == Tab::Icons;
        let head = icons && cx.app.menus_settings(front);
        if self.reveal && head && self.icon.as_deref().and_then(icons::named).is_some_and(in_header) {
            self.fits = true;
        }
        let filter = if head {
            Tip::new("Fits the header", "Shows only those a dialog's header has room and a picture for")
        } else {
            Tip::new("Fits", "Shows only those that go on the screen, or on the piece that is picked")
        };
        let narrow = room[0] <= size::LEFT.1[0];
        let settings = icons && (narrow || ui.is_mouse_hovering_rect(pane.rest().corners().0, pane.rest().corners().1)
            || ui.is_popup_open("##menus-kit-icon-settings-settings"));
        let right = if settings { size::TOOL } else { 0.0 };
        pane.top(size::PANE_TOOLS, |bar| bar::pane_tools(ui, bar.width(), right, |end| match end {
            bar::End::Left => turned = tabs::switch(ui, "menus-kit", &TABS, self.tab as usize),
            bar::End::Right if settings => {
                Settings::popup(ui, "menus-kit-icon-settings", || {
                    Property { id: "menus-kit-fits", tip: filter, fixed: true, ..Property::default() }.tick(ui, &mut self.fits);
                    if let Some(target) = self.icon.as_deref().and_then(icons::named).and_then(|icon| icon_target(cx.app, icon)) {
                        let picked = picture_actions::tool(ui, "menus-kit-icon-maker", size::TOOL, &target, cx.actions);
                        picture_actions::remember(cx.app, target, picked);
                    }
                });
            }
            _ => {}
        }));
        if let Some(n) = turned {
            self.tab = Tab::ALL[n];
        }
        pane.search(|bar| {
            let (id, find, does) = match self.tab {
                Tab::Views => ("menus-kit-view", "Find a view", "By its name and what it is for"),
                Tab::Parts => ("menus-kit-part", "Find a part", "By its name and what it is for"),
                Tab::Icons => ("menus-kit-icon", "Find an icon", "By its name, what it shows and what it is used for"),
            };
            field::search(ui, id, Tip::new(find, does), find, &mut self.typed[self.tab as usize], bar.width());
        });
        if self.tab == Tab::Icons && !narrow {
            pane.top(size::TABLE_ROW, |bar| {
                bar.pad(Pad::sides(space::EDGE, 0.0)).draw(ui, |_| {
                    bar::centred(ui, size::button(), || check(ui, "menus-kit-fits", &filter, &mut self.fits, false, None));
                });
            });
        }
        let top = pane.rest();
        let bottom = match self.tab {
            Tab::Icons => {
                // Keep the trial close to a short list and visible under a long one.
                let cap = (top.height() - size::LIST_SIDE_MIN).max(top.height() * 0.5);
                let list = self.icon_list_height.unwrap_or(cap).min(cap);
                Len::Is(top.height() - list)
            }
            _ => Len::Part { share: 0.52, least: 0.0, most: size::FORM_W },
        };
        let [list, detail] = top.rows(&[Len::REST, bottom], 0.0).try_into().expect("two kit rows");
        let foot = detail.height();
        top.draw(ui, |_| {
            cx.room = list.size();
            match self.tab {
                Tab::Views => self.views(cx, front, foot),
                Tab::Parts => match front {
                    Some(front) if front.is_hud() => self.hud_parts.draw(cx, &mut self.typed[1], front, foot),
                    _ => self.parts.draw(cx, &mut self.typed[1], front, foot),
                },
                Tab::Icons => self.icons(cx, glyphs, front, foot),
            }
        });
        cx.room = room;
    }

    // Views

    fn follow(&mut self, app: &mut App, front: Option<&Front>) -> Option<&'static str> {
        let applied = match front {
            Some(Front::Ours(screen)) => layout_view(app, screen),
            _ => None,
        };
        if self.of.as_ref() != front {
            self.of = front.cloned();
            // The one the screen is on is what is looked at first.
            if !std::mem::take(&mut self.asked)
                && let Some((view, set)) = &applied
            {
                (self.view, self.options) = (view.name, set.clone());
                self.reveal |= self.tab == Tab::Views;
            }
        }
        self.asked = false;
        applied.map(|(view, _)| view.name)
    }

    /// The strip and the options pane share one trial. A thumbnail opens
    /// that trial in Kit. Only Use it on this screen changes the document.
    pub(super) fn strip(&mut self, cx: &mut Cx<'_, '_>, front: Option<&Front>) {
        let (ui, room) = (cx.ui, cx.room);
        self.strip_frame = Some(ui.frame_count());
        let on = self.follow(cx.app, front);
        let mut wanted = None;
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        across(ui, "##menus-view-strip", room, || {
            let all = views::all();
            // The sixth card opens the rest of the views and their options.
            let common = 5;
            let short = self.tab != Tab::Views && all.len() > common + 1
                && all[..common].iter().any(|v| v.name == self.view);
            let count = if short { common + 1 } else { all.len() };
            let pad = Pad { top: space::EDGE, ..Pad::sides(space::EDGE, space::GROUP) };
            layout::column(ui, |column| column.inset(pad, |strip| {
                let labels = size::ROW + size::CAPTION_LINE;
                let width = ((room[1] - pad.top - pad.bottom - labels) / 0.75).floor().clamp(size::VALUE_ROW_INLINE, VIEW_PICTURE);
                let height = Plate::height(width) + size::CAPTION_LINE;
                let cells = vec![Len::Is(width); count];
                let gaps = count.saturating_sub(1).max(1) as f32;
                let gap = ((strip.width() - width * count as f32) / gaps).max(space::WORD);
                let total = width.mul_add(count as f32, gap * gaps);
                strip.put(|_| layout::across(ui, [total, height], &cells, gap, |i, cell| {
                    let view = &all[i];
                    let more = short && i == common;
                    let width = cell.width();
                    let picked = self.view == view.name;
                    let visible = ui.is_rect_visible(cell.size());
                    let options = if picked { self.options.clone() } else { Options::new() };
                    let key = if options.is_empty() { view.name } else { "tried" };
                    let (picture, nothing) = if visible {
                        self.sample(cx, view.name, &options, key).unwrap_or_else(|| {
                            wanted.get_or_insert((view.name, options));
                            (None, "Being drawn")
                        })
                    } else {
                        (None, "")
                    };
                    let id = format!("menus-strip-{}", view.name);
                    let (title, description) = gallery_label(view);
                    let tip = if more {
                        Tip::new("More views", "Browse the other views and try their options in Kit")
                    } else {
                        Tip::new(title, "Try this view and its options in Kit").note(view.meaning)
                    };
                    let hit = Plate { id: &id, tip, picture, nothing, mark: None, selected: picked }.show(ui, width);
                    let applied = on == Some(view.name);
                    let others;
                    let caption = if more {
                        others = format!("{} more", all.len() - common);
                        &others
                    } else if applied {
                        "On this screen"
                    } else {
                        description
                    };
                    let line = cell.stick(Stick::BottomLeft, [width, size::CAPTION_LINE]).pad(Pad::sides(space::ICON, 0.0));
                    line.draw(ui, |line| {
                        let _caption = words::push_caption(ui);
                        words::coloured(ui, if applied { t::LINK } else { t::DIM }, words::fit(ui, caption, line.width()));
                    });
                    if picked && self.strip_pick != Some(view.name) {
                        self.strip_pick = Some(view.name);
                        if !visible {
                            ui.set_scroll_here_x(0.5);
                        }
                    }
                    if hit.clicked {
                        if !picked {
                            (self.view, self.options) = (view.name, Options::new());
                        }
                        self.typed[0].clear();
                        self.tab = Tab::Views;
                        self.reveal = true;
                        cx.show_pane(super::KIT);
                    }
                }));
            }));
        });
        if let Some((name, options)) = wanted {
            cx.app.ui_screens.draw_sample(name, &options);
            crate::perf::keep_drawing("kit");
        }
    }

    fn views(&mut self, cx: &mut Cx<'_, '_>, front: Option<&Front>, foot: f32) {
        let ui = cx.ui;
        let on = self.follow(cx.app, front);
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
            for view in &shown {
                let id = format!("menus-kit-view-{}", view.name);
                let picked = self.view == view.name;
                let in_view = ui.is_rect_visible([room[0], size::ROW]);
                let note = if on == Some(view.name) { "In use" } else { "" };
                let hit = row::Row::new(&id, view.words).list().icon(Icon::Layers).note(note)
                    .selected(picked, cx.focused).does(view.meaning).show(ui);
                if (hit.clicked || hit.at.focused) && !picked {
                    (self.view, self.options) = (view.name, Options::new());
                }
                if picked && std::mem::take(&mut self.reveal) && !in_view {
                    ui.set_scroll_here_y(0.5);
                }
            }
        });
        let Some(view) = views::named(self.view) else { return };
        cx.room = [room[0], foot];
        scroll(ui, "##menus-kit-one-view", cx.room, || {
            self.view(cx, view, front, on, &mut wanted);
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
        title(cx, view.words, "");
        if self.strip_frame.is_none_or(|f| f + 1 < ui.frame_count()) {
            let set = self.options.clone();
            let got = self.sample(cx, view.name, &set, "tried");
            if got.is_none() {
                wanted.get_or_insert((view.name, set.clone()));
            }
            let (picture, nothing) = got.unwrap_or((None, "Being drawn"));
            let tip = Tip::new("With these options", "The view with sample words, as it is with what is set under it");
            layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |column| {
                column.put(|width| {
                    Plate { id: "menus-kit-tried", tip, picture, nothing, mark: None, selected: false }.show(ui, width.min(size::RIGHT.0));
                });
            }));
        }
        let invalid = cx.app.ui_screens.sample(view.name, &self.options).is_some_and(|(_, sample)| sample.is_err());
        if invalid {
            feedback::message(ui, Level::Warning, "These options cannot be drawn together. Try a different combination.", ui.content_region_avail()[0]);
        }
        let screen = match front {
            Some(Front::Ours(screen)) => Some(screen.as_str()),
            _ => None,
        };
        let same = on == Some(view.name) && screen.and_then(|s| on_view(cx.app, s)).is_some_and(|(_, set)| set == self.options);
        let off = match front {
            None => Some("Pick a screen first".to_owned()),
            Some(front) if screen.is_none() => Some(format!("Only a screen of ours is on a view, which {} is not", name_of(front))),
            Some(_) if invalid => Some("Choose options that work together".to_owned()),
            Some(_) if same => Some("The screen is on it, with these options".to_owned()),
            Some(front) => cx.app.flat_refusal(front),
        };
        let does = "Replace manual placement with this view. The words and rows stay. Undo restores the previous layout";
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
        words_in(ui, view.meaning);
        for slot in view.slots {
            let need = if slot.needed { "It has to be there" } else { "It can be left out" };
            fact(ui, &format!("menus-kit-slot-{}", slot.id), &crate::app::menus::places::plain(slot.id), need, slot.words);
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
        self.icons_frame = Some(ui.frame_count());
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
        let searching = !self.typed[2].trim().is_empty();
        if !searching && head {
            let common = ["crown", "flag", "skull", "lightning", "bomb", "banner"];
            all.sort_by_key(|icon| common.iter().position(|name| *name == icon.name).unwrap_or(common.len()));
        }
        if self.icon.as_ref().is_none_or(|on| !all.iter().any(|icon| icon.name == *on)) {
            self.icon = all.first().map(|icon| icon.name.clone());
            if let Some(icon) = all.first() {
                self.folded.remove(&icon.group);
            }
        }
        let mut wanted: Vec<&Entry> = Vec::new();
        let height = room[1] + if all.is_empty() { foot } else { 0.0 };
        let list = [room[0], height];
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
            let area = layout::measured(ui, room[0], || {
                if searching {
                    // The best match first, whatever it is of.
                    return self.tiles(cx, glyphs, front, piece.as_deref(), &all, &mut wanted);
                }
                let mut groups: Vec<_> = icons::groups().iter().collect();
                if head {
                    groups.sort_by_key(|g| match g.name.as_str() {
                        "game-types" => 0,
                        "settings" => 1,
                        _ => 2,
                    });
                }
                for group in groups {
                    let of: Vec<&Entry> = all.iter().copied().filter(|icon| icon.group == group.name).collect();
                    if of.is_empty() {
                        continue;
                    }
                    let mut open = !self.folded.contains(&group.name);
                    let id = format!("menus-icons-{}", group.name);
                    if !opens(ui, &id, &group.words, &of.len().to_string(), &mut open) {
                        self.folded.insert(group.name.clone());
                        continue;
                    }
                    self.folded.remove(&group.name);
                    if self.reveal && of.iter().skip(ICONS_SHOWN).any(|icon| self.icon.as_ref() == Some(&icon.name)) {
                        self.expanded.insert(group.name.clone());
                    }
                    let expanded = self.expanded.contains(&group.name);
                    let count = if expanded { of.len() } else { of.len().min(ICONS_SHOWN) };
                    self.tiles(cx, glyphs, front, piece.as_deref(), &of[..count], &mut wanted);
                    if of.len() > ICONS_SHOWN {
                        let label = if expanded { "Show fewer".to_owned() } else { format!("Show all {}", of.len()) };
                        let id = format!("{id}-all");
                        if button(ui, Button::new(&id, &label, "Expand or shorten this group of icons").tone(Tone::Link)) {
                            if !self.expanded.remove(&group.name) {
                                self.expanded.insert(group.name.clone());
                            }
                        }
                    }
                }
            });
            self.icon_list_height = Some(area.height());
        });
        if let Some(icon) = self.icon.as_deref().and_then(icons::named) {
            if drag::carries(ICONS) || ui.is_key_pressed(Key::Escape) || ui.is_key_pressed(Key::Enter) {
                self.try_header = false;
            }
            cx.app.menus.header_trial = front.filter(|_| self.try_header && head && in_header(icon))
                .map(|front| (ui.frame_count(), front.clone(), icon.name.clone()));
            cx.room = [room[0], foot];
            scroll(ui, "##menus-kit-one-icon", cx.room, || {
                self.one(cx, glyphs, icon, front, piece.as_deref(), &mut wanted);
            });
        }
        if !wanted.is_empty() {
            cx.app.menus_draw_icons(&wanted);
            crate::perf::keep_drawing("kit");
        }
    }

    fn tiles<'a>(&mut self, cx: &mut Cx<'_, '_>, glyphs: &Icons, front: Option<&Front>, piece: Option<&str>, all: &[&'a Entry], wanted: &mut Vec<&'a Entry>) {
        let ui = cx.ui;
        for icon in all {
            let in_view = ui.is_rect_visible([ui.content_region_avail()[0], size::ART_ROW]);
            let (shown, coming) = if in_view { self.picture(cx, glyphs, icon) } else { (None, false) };
            if coming {
                wanted.push(icon);
            }
            let picked = self.icon.as_ref() == Some(&icon.name);
            let id = format!("menus-kit-icon-{}", icon.name);
            let dimensions = format!("{} × {}", icon.size[0], icon.size[1]);
            let note = if in_header(icon) {
                format!("{dimensions} px. Select to preview in a settings header. Return applies it, Escape cancels")
            } else {
                format!("{dimensions} px. Return uses the icon")
            };
            let does = format!("{} · {note}", icon.use_for);
            let image = shown.map(|(texture, size)| (texture, size.map(|n| n as f32)));
            let row = row::Row::new(&id, &icon.words).list().icon(Icon::Picture).artwork(image, size::ART_PREVIEW)
                .selected(picked, cx.focused).note(&dimensions).does(&does).show(ui);
            let hit = row.at;
            if hit.clicked || hit.pressed || hit.focused {
                if !picked || hit.clicked {
                    self.try_header = true;
                }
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
            if hit.key(ui, Key::Enter) || row.opened {
                use_it(cx, front, piece, icon);
            }
            drag::carry_icon(ui, &hit, icon.size.map(f32::from), || Carried {
                what: Cargo::Entry { of: ICONS.to_owned(), key: icon.name.clone() },
                name: icon.words.clone(),
                icon: Icon::Picture,
                picture: shown.map(|s| s.0),
                count: 1,
            });
        }
    }

    /// The icon picked, on what it will stand on, and what is known of it.
    fn one<'a>(&mut self, cx: &mut Cx<'_, '_>, glyphs: &Icons, icon: &'a Entry, front: Option<&Front>, piece: Option<&str>, wanted: &mut Vec<&'a Entry>) {
        let ui = cx.ui;
        let (shown, coming) = self.picture(cx, glyphs, icon);
        if coming {
            wanted.push(icon);
        }
        if super::super::parts::facts::band(ui, &mut self.shut_icon, "menus-kit-icon-trial", &icon.words, "") {
            stands(cx, shown);
        }
        let off = cx.app.menus_icon_to(front, piece, None, icon);
        let does = off.as_ref().map_or("Puts it on what is picked", |to| to.does());
        let use_icon = Button::new("menus-kit-use-icon", "Use it", does).tone(Tone::Primary).off(off.as_ref().err().map(String::as_str));
        let pressed = inset(ui, Pad::sides(space::EDGE, space::GROUP), |_| {
            bar::action_group_spaced(ui, space::WORD, |row| {
                let pressed = row.show(use_icon);
                if let Ok(to) = &off {
                    let note = match to {
                        IconTo::Header => "In the header",
                        IconTo::Piece(_) => "On the picture",
                        IconTo::Text(_) => "In the words",
                        IconTo::Page(_) => "On the page",
                    };
                    row.item(ui.calc_text_size(note)[0], |ui| bar::said(ui, note));
                }
                pressed
            })
        });
        if pressed {
            self.try_header = false;
            cx.app.menus.header_trial = None;
            use_it(cx, front, piece, icon);
        }
        if shown.is_none() && !coming {
            words_in(ui, "Open a map with this picture to see its colours.");
        }
        if cx.app.menus_view() != crate::app::menus::View::Design {
            if !opens(ui, "menus-kit-details", "About this icon", "", &mut self.details) {
                return;
            }
            drop::facts(ui, icon);
            drop::source(ui, icon);
        }
        if let Some(instead) = icon.instead.as_deref().and_then(icons::named) {
            feedback::message(ui, Level::Info, &format!("It is nearly the same as {}. Take that one", instead.words), ui.content_region_avail()[0]);
            if button(ui, Button::new("menus-kit-instead", "Show that one", "Picks the icon to take in its place")) {
                self.go(Tab::Icons, Some(&instead.name));
            }
        }
    }
}

/// The name of what is picked, over what is said of it.
pub(super) fn title(cx: &Cx<'_, '_>, name: &str, note: &str) {
    let ui = cx.ui;
    layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |column| {
        column.put(|width| {
            Words::Strong.show(ui, &cx.studio.fonts(), &crate::ui::kit::words::fit(ui, name, width));
        });
    }));
    if !note.is_empty() {
        words_in(ui, note);
    }
}

/// An icon on black, on a panel and on the row that has the focus.
fn stands(cx: &mut Cx<'_, '_>, shown: Option<(TextureId, [u32; 2])>) {
    let ui = cx.ui;
    let grounds = cx.app.ui_screens.grounds();
    let mut on = |key: &str, picture: Option<&Arc<Picture>>| picture.and_then(|p| cx.studio.map_list.picture(cx.gpu, &format!("{KEY}on-{key}"), p));
    let faces = [("Dark", None), ("Panel", on("panel", grounds.as_ref().map(|g| &g.panel))), ("Picked row", on("row", grounds.as_ref().map(|g| &g.row)))];
    layout::column(ui, |column| column.inset(Pad::sides(space::EDGE, space::GROUP), |column| {
        column.band(STAND + space::GROUP + size::CAPTION_LINE, |row| {
            layout::across(ui, row.size(), &[Len::REST; 3], space::WORD, |n, cell| {
                let (words, under) = faces[n];
                let width = cell.width().min(STAND_W);
                let mut tile = Dock::new(ui, cell.stick(Stick::TopLeft, [width, cell.height()]));
                tile.gap(space::GROUP);
                let picture = tile.cut(Edge::Top, Len::Is(STAND)).paint(t::BLACK);
                let (from, to) = picture.corners();
                if let Some(under) = under {
                    mark::part(ui, under, from, to, [0.0; 2], [1.0; 2]);
                }
                if let Some((image, pixels)) = shown {
                    picture.stick(Stick::Centre, [size::ART_SOURCE; 2]).draw(ui, |inner| {
                        mark::fitted(ui, image, pixels.map(|n| n as f32), inner.size());
                    });
                }
                let label = words::fit_caption(ui, words, width);
                tile.rest().stick(Stick::Centre, [words::caption_width(ui, &label), size::CAPTION_LINE])
                    .draw(ui, |_| words::caption_label(ui, &label));
            });
        });
    }));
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

#[cfg(test)]
mod tests;
