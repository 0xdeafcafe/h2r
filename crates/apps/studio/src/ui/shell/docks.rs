//! The panes round a page's document (docs/apps/studio/frame.md,
//! "Docking"): which are where, their titles, tabs and menus, the gaps
//! that size them, what is put away at the window's edge and what slid
//! out from there, and moving the keyboard between them. Where they are
//! kept is `app::panes`.

use dear_imgui_rs::{MouseButton, PopupQueryFlags, StyleVar, Ui, WindowFlags};

use super::focus::{self, Holder, Part};
use super::places::{self, Placed};
use super::window_panes::{self, WindowPane};
use super::{Cx, FLAGS, Pane, Place, Shell, doc_tabs, empty};
use crate::app::App;
use crate::app::panes::{ASSISTANT, CHAT, LEVEL, LIBRARY, Layout, PACKAGE, PACKAGES, PAGES, Seen, WINDOW, stays};
use crate::app::shell::Page;
use crate::app::shortcuts::Command as K;
use crate::theme;
use crate::ui::frame::{self, pinned};
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::pane::{self, PaneHit, Pin, Side, Splitter, Title};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::tabs::PaneTab;
use crate::ui::kit::{bar, drag, field, keys, tabs, touch};

/// What a pane carried by its title is an entry of.
const DOCK: &str = "dock";
/// How many frames the keyboard waits for a part that is not drawn yet.
const TRIES: u8 = 3;
/// The row of the panes put away: their words over their bars.
const EDGE: f32 = size::FOOT_TAB;

/// Where a pane's menu can dock it.
const PLACES: [(Place, &str, &str); 4] = [
    (Place::Left, "Dock at the left", "Beside the document, the full height"),
    (Place::Right, "Dock at the right", "Beside the document, the full height"),
    (Place::Below, "Dock at the right, below", "Under what is at the right"),
    (Place::Foot, "Dock at the bottom", "Under the document"),
];

/// Who draws a pane.
#[derive(Clone, Copy)]
enum Kind {
    Own,
    Shared(usize),
    Window(WindowPane),
}

struct Item {
    pane: Pane,
    kind: Kind,
    /// It may be in front before another is picked.
    leads: bool,
}

impl Item {
    /// The window's own stay at the foot.
    fn fixed(&self) -> bool {
        matches!(self.kind, Kind::Window(_))
    }
}

/// The panes of one place, and the one in front.
struct Group {
    place: Place,
    here: Vec<usize>,
    on: usize,
}

impl Group {
    fn front(&self) -> usize {
        self.here[self.on]
    }
}

/// How a group stands.
#[derive(Clone, Copy)]
enum Look {
    /// Docked, the nth (from 1) the keys go to.
    Docked(u8),
    /// Alone over the page.
    Filled,
    /// Over the page's edge; just now, when `true`.
    Out { fresh: bool, grip: Grip },
}

#[derive(Clone, Copy)]
struct Grip {
    place: Place,
    ends: [f32; 2],
    usual: f32,
}

impl Grip {
    fn show(self, ui: &Ui, id: &str, rail: Area, to: &mut f32, locked: bool) -> bool {
        let upright = places::upright(self.place);
        rail.draw(ui, |rail| {
            rail.paint(t::WINDOW);
            Splitter {
                id,
                upright,
                length: rail.size()[usize::from(upright)],
                after: self.place != Place::Left,
                usual: &[self.usual.clamp(self.ends[0], self.ends[1])],
                ends: self.ends,
            }.show_with_lock(ui, to, locked)
        }).unwrap_or(false)
    }

    fn saved_size(self, to: f32) -> Option<f32> {
        (to != self.usual.clamp(self.ends[0], self.ends[1])).then_some(to)
    }
}

/// What was done to a pane, by its place in the list.
enum Ask {
    Keys(Part),
    Front(usize),
    Fill(usize),
    PutAway(Place),
    Pin(usize),
    Resize(Part),
    /// Its pin lifts it off the page.
    Float(usize),
    Move(usize, Place),
    Close(usize),
}

/// Where the keyboard is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum Go {
    Document,
    /// The nth docked place, from 1.
    Pane(u8),
    /// The next part of the page, or the one before.
    Next,
    Previous,
    /// Every pane to the window's edge, or back.
    Fold,
    /// The search of the pane at the left.
    Search,
}

impl Go {
    /// What a command of the shortcut table asks, if it moves the keyboard.
    pub(in crate::ui) fn of(command: K) -> Option<Self> {
        Some(match command {
            K::Document => Self::Document,
            K::Pane(n) => Self::Pane(n),
            K::NextPart => Self::Next,
            K::PreviousPart => Self::Previous,
            K::FoldPanes => Self::Fold,
            K::SearchLeft => Self::Search,
            _ => return None,
        })
    }
}

/// How big a place is before it is dragged: what the first pane that
/// starts there asks for.
fn usual(items: &[Item], groups: &[Group], place: Place, height: f32) -> f32 {
    let group = groups.iter().find(|g| g.place == place);
    if let Some(front) = group.map(|g| &items[g.front()]).filter(|i| i.fixed() || i.pane.use_size_when_front) {
        return front.pane.size;
    }
    if place == Place::Below
        && let Some(top) = groups.iter().find(|g| g.place == Place::Right)
            .and_then(|g| g.here.iter().find_map(|&i| items[i].pane.top_height))
    {
        return (height - size::PANE_GAP - top).max(places::PANE);
    }
    let first = group.and_then(|g| g.here.iter().map(|&i| &items[i].pane).find(|p| p.place == place));
    first.map_or_else(|| Pane::usual(place), |p| p.size)
}

/// How big it is now, and the width of the whole right column for `Right`.
fn size_owner<'a>(id: &'a str, item: &Item) -> &'a str {
    if item.fixed() { WINDOW } else { id }
}

fn usual_pane(item: &Item, place: Place) -> f32 {
    if item.pane.place == place { item.pane.size } else { Pane::usual(place) }
}

fn kept_size(app: &App, id: &str, item: &Item, place: Place) -> Option<Option<f32>> {
    app.frame.panes.pane_size(size_owner(id, item), item.pane.id, place)
}

fn place_size(app: &App, layout: &Layout, place: Place) -> Option<f32> {
    if place == Place::Foot { app.frame.widths.drawer } else { layout.sizes.get(&place).copied() }
}

fn measured_pane(app: &App, id: &str, item: &Item, place: Place, legacy: Option<f32>) -> f32 {
    kept_size(app, id, item, place).unwrap_or(legacy).unwrap_or_else(|| usual_pane(item, place))
}

fn resize(app: &mut App, id: &str, item: &Item, place: Place, to: Option<f32>) {
    app.frame.panes.size_pane(size_owner(id, item), item.pane.id, place, to);
}

/// The front tab for a splitter. If only the lower right pane is open, it
/// owns the width of the whole column.
fn at_front<'a>(items: &'a [Item], groups: &[Group], place: Place) -> Option<&'a Item> {
    let at = |place| groups.iter().find(|g| g.place == place).map(|g| &items[g.front()]);
    at(place).or_else(|| if place == Place::Right { at(Place::Below) } else { None })
}

fn measure(app: &App, id: &str, layout: &Layout, items: &[Item], groups: &[Group], place: Place, height: f32) -> (f32, bool) {
    let default = usual(items, groups, place, height);
    if let Some(item) = at_front(items, groups, place)
        && let Some(size) = kept_size(app, id, item, place)
    {
        return (size.unwrap_or_else(|| if place == Place::Below { default } else { usual_pane(item, place) }), size.is_some());
    }
    if let Some(item) = at_front(items, groups, place).filter(|_| place == Place::Right)
        && let Some(below) = at_front(items, groups, Place::Below).filter(|below| below.pane.id != item.pane.id)
        && let Some(size) = kept_size(app, id, below, place).flatten()
    {
        return (size, true);
    }
    (place_size(app, layout, place).unwrap_or(default), false)
}

pub(super) fn popup_open(ui: &Ui) -> bool {
    ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP)
}

/// A window of the frame over `r`, `cx` made to say its room and whether
/// the keyboard is in its part. One `over` the page lies above it, in
/// front from the frame it comes.
pub(super) fn part(cx: &mut Cx<'_, '_>, name: &str, r: Area, has: bool, over: Option<bool>, body: impl FnOnce(&mut Cx<'_, '_>)) {
    let ui = cx.ui;
    if r.is_empty() {
        return;
    }
    let flags = FLAGS | WindowFlags::NO_FOCUS_ON_APPEARING;
    let mut window = pinned(ui.window(name), r, flags);
    if let Some(fresh) = over {
        window = window.flags((frame::PANE | flags) - WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS).focused(fresh);
    }
    window.build(|| {
        // What opens from the part has its own inset.
        let _popups = crate::ui::kit::popup_anchor::padding(ui);
        cx.room = r.size();
        cx.focused = has;
        crate::ui::kit::row::tree::scope(ui, || body(cx));
        crate::ui::kit::touch::settle_cursor(ui);
    });
}

impl Shell {
    /// Every pane page `n` can have, closed ones included, in the order of
    /// their tabs.
    fn items(&self, n: Option<usize>, app: &App, page: Page, empty: bool) -> Vec<Item> {
        let beside = self.shared.iter().enumerate().filter(|(_, p)| p.beside(app, page));
        let mut items: Vec<Item> = beside.map(|(i, p)| Item { pane: p.pane(), kind: Kind::Shared(i), leads: p.leads(app, page) }).collect();
        if let Some(n) = n {
            items.extend(self.screens[n].panes(app).into_iter().map(|pane| Item { pane, kind: Kind::Own, leads: true }));
        }
        if empty {
            items.push(Item { pane: empty::PROPERTIES, kind: Kind::Own, leads: true });
        }
        // At the left what is in the document in front is the first tab:
        // the Level, or the page's own. The Library and the Package follow,
        // on a package's own page too.
        items.sort_by_key(|i: &Item| match (i.pane.place, i.pane.id, i.kind) {
            (Place::Left, PACKAGE | PACKAGES, _) => 2,
            (Place::Left, id, Kind::Shared(_)) if id != LEVEL => 1,
            _ => 0,
        });
        // Chat is the assistant's word at the foot while it is put away.
        let window = WindowPane::ALL.into_iter().map(|p| Item { pane: p.pane(), kind: Kind::Window(p), leads: true });
        items.extend(window.filter(|i| i.pane.id != CHAT || !app.frame.assistant.out));
        items
    }

    /// Which of `here`, the panes at `place`, is in front until another is
    /// picked: the one page `n` names, else the first of its own, so that
    /// the Library and the others it shares stand behind it, else the first
    /// that leads.
    fn starts(&self, n: Option<usize>, place: Place, items: &[Item], here: &[usize]) -> usize {
        let named = n.and_then(|n| self.screens[n].starts_on(place));
        let named = named.and_then(|id| here.iter().position(|&i| items[i].pane.id == id));
        let own = || here.iter().position(|&i| matches!(items[i].kind, Kind::Own));
        let leads = || here.iter().position(|&i| items[i].leads);
        named.or_else(own).or_else(leads).unwrap_or(0)
    }

    /// The open panes by their place: those docked, and those put away.
    fn groups(&self, n: Option<usize>, layout: &Layout, items: &[Item], cx: &Cx<'_, '_>) -> (Vec<Group>, Vec<Group>) {
        let window = cx.studio.window_pane(cx.app);
        let open = |item: &Item| match item.kind {
            Kind::Window(p) => window == Some(p) || !cx.app.frame.panes.window_shut(item.pane.id),
            _ => !layout.shut.contains(item.pane.id),
        };
        let (mut docked, mut away) = (Vec::new(), Vec::new());
        for place in Place::ALL {
            let mut here: Vec<usize> = (0..items.len()).filter(|&i| place_of(layout, &items[i]) == place && open(&items[i])).collect();
            // The material's Problems and the window's Problems share a tab.
            // An explicit window command takes it until the drawer is put away.
            if place == Place::Foot {
                here.retain(|&i| {
                    let item = &items[i];
                    match item.kind {
                        Kind::Window(p) => window == Some(p) || !items.iter().any(|other| {
                            !other.fixed() && other.pane.id == item.pane.id && place_of(layout, other) == place && open(other)
                        }),
                        _ => !window.is_some_and(|p| p.pane().id == item.pane.id),
                    }
                });
            }
            if here.is_empty() {
                continue;
            }
            let at = |id: &str| here.iter().position(|&i| items[i].pane.id == id);
            let window = window.filter(|_| place == Place::Foot).and_then(|p| at(p.pane().id));
            let kept = layout.front.get(&place).and_then(|id| at(id));
            let on = window.or(kept).unwrap_or_else(|| self.starts(n, place, items, &here));
            let own = here.iter().any(|&i| !items[i].fixed());
            let group = Group { place, here, on };
            if window.is_some() || (own && !layout.away.contains(&place)) {
                docked.push(group);
            } else {
                away.push(group);
            }
        }
        (docked, away)
    }

    /// Follow the keyboard to the part that has it, and send it where it
    /// was asked to go.
    fn follow(&mut self, cx: &Cx<'_, '_>, id: &'static str) {
        let popup = popup_open(cx.ui);
        match focus::holder() {
            Holder::At(window, _) if Some(window) == self.out_window => self.has = Part::Out,
            Holder::At(_, at) => {
                if let Some((part, _)) = self.parts.iter().find(|(part, area)| *part != Part::Out && focus::inside(at, *area)) {
                    self.has = *part;
                }
            }
            Holder::Nothing if !popup => self.has = Part::Document,
            // A menu, a dialog or a bar has it: the page looks as it did.
            Holder::Nothing | Holder::Other => {}
        }
        let now = (id, cx.page);
        if self.page != Some(now) {
            self.page = Some(now);
            self.filled = None;
            self.out = self.out.filter(|id| window_panes::shows_work(cx, id));
            self.resize_focus = None;
            self.parts.clear();
            if !matches!(self.has, Part::Pane(_)) && !matches!(self.want, Some((Part::Pane(_), _))) {
                self.has = Part::Document;
                self.want = Some((Part::Document, TRIES));
            }
        }
        if popup || std::mem::take(&mut self.stepped) {
            return;
        }
        if let Some((to, tries)) = self.want.filter(|(to, _)| *to != Part::Out) {
            let at = self.parts.iter().find(|(part, _)| *part == to).map(|(_, r)| *r);
            if at.is_some_and(|r| focus::take(cx.ui, r, self.out_window)) {
                self.has = to;
                self.want = None;
                // The arrows are a pane's rows' at once; in the World they
                // stay the camera's.
                if to != Part::Document {
                    keys::take();
                }
            } else {
                self.want = tries.checked_sub(1).map(|left| (to, left));
            }
        }
        // Keyboard focus can move during a press or a drag. A drawer only
        // goes away on an actual outside press or an explicit command.
        if self.out.is_some() && !popup && focus::pointed()
            && [MouseButton::Left, MouseButton::Right].into_iter().any(|button| cx.ui.is_mouse_clicked(button))
            && focus::part_at(&self.parts, cx.ui.io().mouse_pos()) == Some(Part::Document)
            && !self.out.is_some_and(|id| window_panes::shows_work(cx, id))
        {
            self.out = None;
        }
    }

    /// Follow a selection into its pane without taking the keyboard from
    /// the picture. Honour the user's dock, including a move to the foot.
    pub(in crate::ui) fn reveal(&mut self, app: &mut App, pane: &'static str) {
        if !self.under_assistant(app, pane) {
            self.bring(app, pane, false);
        }
    }

    /// Whether `pane` would cover the assistant somebody has in front.
    fn under_assistant(&self, app: &App, pane: &str) -> bool {
        let seen = &app.frame.panes.seen;
        let place = seen.iter().find(|p| p.id == ASSISTANT && p.rect.is_some()).map(|p| p.place);
        pane != ASSISTANT && place.is_some() && seen.iter().find(|p| p.id == pane).map(|p| p.place) == place
    }

    pub(in crate::ui) fn focus_pane(&mut self, app: &mut App, pane: &'static str) {
        self.bring(app, pane, true);
    }

    /// Brings the pane called `words` to the front, if the page has one.
    #[cfg(feature = "native")]
    pub(in crate::ui) fn reveal_named(&mut self, app: &mut App, words: &str) {
        let page = app.front_page();
        let items = self.items(self.screen_of(app, page), app, page, empty::shows(app, page));
        if let Some(item) = items.iter().find(|i| i.pane.words.eq_ignore_ascii_case(words)) {
            // Guilty Spark's step is about it.
            self.bring(app, item.pane.id, false);
        }
    }

    fn bring(&mut self, app: &mut App, pane: &'static str, focus: bool) {
        let page = app.front_page();
        let n = self.screen_of(app, page);
        let id = n.map_or(PAGES, |n| self.screens[n].kept_as(app));
        let Some(item) = self.items(n, app, page, empty::shows(app, page)).into_iter().find(|i| i.pane.id == pane) else { return };
        let place = place_of(&app.frame.panes.layout(id), &item);
        app.frame.panes.show(id, pane, place);
        if place == Place::Foot {
            app.frame.drawer = None;
        }
        self.folded = false;
        self.filled = None;
        self.out = None;
        if focus {
            self.want = Some((Part::Pane(place), TRIES));
        }
    }

    /// Another page came: the assistant stays in front beside it if it was
    /// in sight, so that opening a tag does not put its preview over the
    /// conversation. A page it was only carried to gets its own pane back
    /// once another was picked somewhere.
    fn carry_assistant(&mut self, app: &mut App, id: &'static str, items: &[Item]) {
        let Some(item) = items.iter().find(|i| i.pane.id == ASSISTANT) else { return };
        let panes = &mut app.frame.panes;
        let layout = panes.layout(id);
        let place = place_of(&layout, item);
        let kept = layout.front.get(&place).cloned();
        let there = kept.as_deref() == Some(ASSISTANT);
        if panes.rect(ASSISTANT).is_some() {
            if !there {
                self.covered.insert(id, kept);
            }
            panes.show(id, ASSISTANT, place);
        } else if there && let Some(own) = self.covered.remove(id) {
            let front = &mut panes.edit(id).front;
            match own {
                Some(own) => front.insert(place, own),
                None => front.remove(&place),
            };
        }
    }

    /// Dock pane `item` open, in front.
    fn show(&mut self, cx: &mut Cx<'_, '_>, id: &str, item: &Item) {
        self.folded = false;
        match item.kind {
            Kind::Window(_) if item.pane.id == CHAT => {
                cx.app.frame.panes.edit(WINDOW).shut.remove(CHAT);
                cx.app.frame.assistant.front = true;
            }
            Kind::Window(p) => {
                cx.app.frame.panes.edit(WINDOW).shut.remove(item.pane.id);
                cx.studio.show_window_pane(cx.app, Some(p));
            }
            _ => {
                let place = place_of(&cx.app.frame.panes.layout(id), item);
                cx.app.frame.panes.show(id, item.pane.id, place);
                if place == Place::Foot {
                    cx.studio.show_window_pane(cx.app, None);
                }
            }
        }
        if self.out == Some(item.pane.id) {
            self.out = None;
        }
    }

    /// Draw the page in `all`, the room between the toolbar and the
    /// window's end: screen `n`'s, or one with no screen yet.
    pub(super) fn draw(&mut self, n: Option<usize>, all: Area, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let id = n.map_or(PAGES, |n| self.screens[n].kept_as(cx.app));
        self.now = n;
        if let (Some(cell), Some(n)) = (cx.studio.chrome.pressed.take(), n) {
            self.screens[n].pressed(cell, cx);
        }
        let comes: Vec<&str> = self.shared.iter_mut().filter(|_| n.is_some()).filter_map(|p| p.follow(ui).then(|| p.pane().id)).collect();
        // Asked for at the foot, the assistant comes to its own place: the
        // right, or where it was docked.
        cx.app.frame.assistant.front |= cx.app.frame.drawer.take_if(|d| d.id() == CHAT).is_some();
        cx.app.frame.assistant.out |= cx.app.frame.assistant.front;
        cx.app.frame.assistant.keys = false;
        let empty = empty::shows(cx.app, cx.page);
        let items = self.items(n, cx.app, cx.page, empty);
        // The page drawn last is the App's to know: a picture of the window
        // is drawn by another shell than the window's own.
        if cx.app.frame.panes.screen != id {
            self.carry_assistant(cx.app, id, &items);
        }
        if cx.app.frame.assistant.front {
            match items.iter().find(|i| i.pane.id == ASSISTANT) {
                Some(item) => {
                    // Its box takes the keyboard itself.
                    self.show(cx, id, item);
                    self.filled = self.filled.filter(|id| *id == ASSISTANT);
                    self.want = None;
                }
                // A page with no panes: it is there on the next with some.
                None => cx.app.frame.assistant.front = false,
            }
        }
        for item in items.iter().filter(|i| comes.contains(&i.pane.id)) {
            self.show(cx, id, item);
            self.filled = None;
        }
        // A pane picked in the Window menu: closed when it shows, else shown.
        if let Some(item) = self.picked.take().and_then(|id| items.iter().position(|i| i.pane.id == id)) {
            if cx.app.frame.panes.rect(items[item].pane.id).is_some() {
                self.close(cx, id, &items, item);
            } else {
                self.show(cx, id, &items[item]);
                if items[item].pane.id != CHAT {
                    self.want = Some((Part::Pane(place_of(&cx.app.frame.panes.layout(id), &items[item])), TRIES));
                }
            }
        }
        if cx.app.frame.library.focus
            && let Some(item) = items.iter().find(|i| i.pane.id == LIBRARY)
        {
            // Its search takes the keyboard itself.
            self.show(cx, id, item);
            self.filled = self.filled.filter(|id| *id == LIBRARY);
            self.want = None;
        }
        self.follow(cx, id);
        for (pane, pinned) in std::mem::take(&mut cx.app.frame.panes.pins) {
            if let Some(i) = items.iter().position(|item| item.pane.id == pane) {
                let at = place_of(&cx.app.frame.panes.layout(id), &items[i]);
                self.answer(cx, id, &items, if pinned { Ask::Pin(i) } else { Ask::PutAway(at) });
            }
        }
        let mut layout = cx.app.frame.panes.layout(id);
        if self.seek.is_some() && layout.away.remove(&Place::Left) {
            // A pane at the left that was put away comes back to be searched.
            cx.app.frame.panes.bring(id, Place::Left);
        }
        let (mut docked, mut away) = self.groups(n, &layout, &items, cx);
        self.docked = docked.iter().map(|g| g.place).collect();
        // One of the window's own opened by something else brings them back.
        let foot = cx.studio.window_pane(cx.app);
        if std::mem::replace(&mut self.foot, foot) != foot && foot.is_some() {
            self.folded = false;
        }
        // An agent folds them too, with or without a window.
        let asked = &mut cx.app.frame.panes.folded;
        if *asked != self.told {
            self.folded = *asked;
        }
        (*asked, self.told) = (self.folded, self.folded);
        if self.folded {
            away.append(&mut docked);
            away.sort_by_key(|g| Place::ALL.iter().position(|p| *p == g.place));
        }
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        let _least = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
        let mut frame = Dock::new(ui, all);
        let status = frame.cut(Edge::Bottom, Len::Is(size::STATUS));
        let filled = self.filled.and_then(|id| docked.iter().find_map(|g| Some((g, g.here.iter().position(|&i| items[i].pane.id == id)?))));
        // What is put away has its names at the edge it went to: the left's
        // down the side, the others' along the foot. A pane that fills the
        // window leaves the left's in sight too.
        let mut side: Vec<usize> = away.iter().filter(|g| g.place == Place::Left).flat_map(|g| g.here.iter().copied()).collect();
        if filled.is_some_and(|(g, _)| g.place != Place::Left) {
            side.extend(docked.iter().filter(|g| g.place == Place::Left).flat_map(|g| g.here.iter().copied()));
        }
        let edge: Vec<usize> = away.iter().filter(|g| g.place != Place::Left).flat_map(|g| g.here.iter().copied()).collect();
        let row = frame.cut(Edge::Bottom, Len::Is(if edge.is_empty() { 0. } else { EDGE }));
        let rail = frame.cut(Edge::Left, Len::Is(if side.is_empty() { 0. } else { EDGE }));
        let r = frame.rest().pad(Pad { bottom: 0., ..Pad::all(size::PANE_GAP) });
        let locked = cx.app.frame.panel.locked;
        let mut asks = Vec::new();
        self.halves.clear();
        self.parts.clear();
        self.out_window = None;
        let mut seen: Vec<(usize, Area)> = Vec::new();

        if let Some((g, on)) = filled {
            // The panes of its place keep their tabs.
            let (alone, i) = (Group { place: g.place, here: g.here.clone(), on }, g.here[on]);
            self.parts.push((Part::Pane(g.place), r));
            self.group(cx, id, &items, &alone, r, Look::Filled, &mut asks);
            seen.push((i, r));
        } else {
            self.filled = None;
            let focus = match self.resize_focus {
                Some(Part::Pane(place)) => {
                    self.resize_focus = None;
                    Some(place)
                }
                _ => None,
            };
            let placed = sized(cx, id, &items, &docked, r, locked, focus);
            for (nth, g) in (1..).zip(&docked) {
                let Some(at) = placed.at(g.place) else { continue };
                self.parts.push((Part::Pane(g.place), at));
                self.group(cx, id, &items, g, at, Look::Docked(nth), &mut asks);
                seen.push((g.front(), at));
            }
            self.parts.push((Part::Document, placed.document));
            let mut body = Dock::new(ui, placed.document);
            let strip = body.cut(Edge::Top, Len::Is(doc_tabs::HEIGHT));
            let document = body.rest();
            // Answered once the frame is drawn: a tab picked changes the page
            // the rest is drawing.
            let focused = self.has == Part::Document;
            self.tab = if empty {
                empty::tab_strip(ui, cx.app, strip, cx.actions);
                None
            } else {
                doc_tabs::draw(ui, self, cx.app, strip, focused, cx.actions)
            };
            match (n, self.halves.rests()) {
                _ if empty => part(cx, "###screen-home", document, focused, None, |cx| {
                    pane::ground(cx.ui, cx.room, true);
                    empty::draw(cx);
                }),
                (Some(n), Some(m)) => self.both(cx, n, m, document),
                _ => self.document(cx, n, document),
            }
            self.split_targets(cx, document);
            if !locked {
                targets(ui, &items, &docked, &placed, r, &mut asks);
            }
        }

        if let Some(left) = self.seek {
            self.seek = left.checked_sub(1);
            if self.seek.is_none() {
                // Nothing there is searched: its rows take the keyboard.
                self.want = Some((Part::Pane(Place::Left), TRIES));
            }
        }

        // What slid out from the edge, over all of it.
        let out = self.out.and_then(|id| away.iter().find_map(|g| Some((g.place, *g.here.iter().find(|&&i| items[i].pane.id == id)?))));
        self.out = out.map(|(_, i)| items[i].pane.id);
        if let Some((place, i)) = out {
            let column = place.drawer_size();
            let extent = places::extent(r, column);
            let ends = places::drawer_ends(extent);
            let value = measured_pane(cx.app, id, &items[i], column, place_size(cx.app, &layout, column));
            let at = places::slid_out(r, place, value.clamp(ends[0], ends[1]));
            let grip = Grip { place: column, ends, usual: usual_pane(&items[i], column) };
            let fresh = matches!(self.want, Some((Part::Out, _)));
            if fresh {
                self.want = None;
                self.has = Part::Out;
                keys::take();
            }
            self.parts.push((Part::Out, at));
            self.group(cx, id, &items, &Group { place, here: vec![i], on: 0 }, at, Look::Out { fresh, grip }, &mut asks);
            seen.push((i, at));
        }

        let mut picked = None;
        for (at, here) in [(row, &edge), (rail, &side)] {
            if here.is_empty() {
                continue;
            }
            let notes: Vec<Option<String>> = here.iter().map(|&i| self.tab_note(cx, n, &items[i])).collect();
            let all: Vec<(&str, PaneTab<'_>)> = here.iter().zip(&notes)
                .map(|(&i, note)| (items[i].pane.id, PaneTab::new(items[i].pane.words).note(note.as_deref()))).collect();
            let on = self.out.and_then(|id| here.iter().position(|&i| items[i].pane.id == id));
            let down = std::ptr::eq(here, &side);
            part(cx, if down { "##edge-side" } else { "##edge-row" }, at, false, None, |cx| {
                let area = at.paint(t::WINDOW);
                let area = if down { area.pad(Pad::sides(0., space::edge())) } else { area.pad(Pad::sides(space::edge(), 0.)) };
                let hit = area.draw(cx.ui, |area| {
                    if down { tabs::side_tabs(cx.ui, "edge", &all, on, area.size()) } else { tabs::edge_tabs(cx.ui, "edge", &all, on) }
                });
                picked = hit.flatten().map(|to| here[to]).or(picked);
            });
        }
        let mut said = if empty { Default::default() } else { n.map(|n| self.screens[n].status(cx.app)).unwrap_or_default() };
        let drawer = seen.iter().find_map(|&(i, _)| match items[i].kind {
            Kind::Window(pane) => Some(pane),
            _ => None,
        });
        let drawer_has_keys = self.has == Part::Pane(Place::Foot)
            || self.has == Part::Out && drawer.is_some_and(|p| self.out == Some(p.pane().id));
        if let Some(hint) = window_panes::status_hint(cx, drawer, drawer_has_keys) {
            said.hint = hint;
        } else if self.library_has_keys(&items, &seen) && cx.studio.library.objects_shown {
            said.hint = "Drag a weapon into the level to place it. Return opens it.".to_owned();
        }
        if let Some((hint, on)) = crate::ui::kit::colour::says(ui) {
            said.hint = hint.to_owned();
            if let Some(words) = on {
                said.cells.insert(0, super::Cell { id: "colour", words, does: "What the colour picker is open on", acts: false });
            }
        }
        cx.studio.chrome.said = said;
        cx.studio.status_row(ui, cx.app, status);
        if let Some(pick) = picked {
            let pane = items[pick].pane.id;
            if self.docked.contains(&place_of(&layout, &items[pick])) && !self.folded {
                // It is there, under the pane that fills the window.
                self.filled = None;
                self.show(cx, id, &items[pick]);
                self.want = Some((Part::Pane(place_of(&layout, &items[pick])), TRIES));
            } else if pane == CHAT {
                self.show(cx, id, &items[pick]);
            } else if self.out == Some(pane) {
                self.out = None;
                self.want = Some((Part::Document, TRIES));
            } else {
                self.out = Some(pane);
                self.want = Some((Part::Out, TRIES));
            }
        }

        let asked = std::mem::take(cx.asked);
        if !asked.is_empty() {
            // A pane can change the active tool while this frame is drawn.
            // Its requests refer to the panes of the tool now in hand.
            let current = self.items(n, cx.app, cx.page, empty);
            for pane in asked {
                if let Some(item) = current.iter().find(|i| i.pane.id == pane) {
                    self.show(cx, id, item);
                }
            }
        }
        for ask in asks {
            self.answer(cx, id, &items, ask);
        }
        self.note_seen(cx, id, &layout, &items, &docked, &seen);
    }

    /// The Library is drawn, and the keys go to it.
    fn library_has_keys(&self, items: &[Item], drawn: &[(usize, Area)]) -> bool {
        let has = self.parts.iter().find(|(part, _)| *part == self.has).map(|(_, at)| at.corners());
        has.is_some() && drawn.iter().any(|(i, at)| items[*i].pane.id == LIBRARY && Some(at.corners()) == has)
    }

    /// What `layout.get` and the captures say the page had.
    fn note_seen(&self, cx: &mut Cx<'_, '_>, id: &'static str, layout: &Layout, items: &[Item], docked: &[Group], drawn: &[(usize, Area)]) {
        let seen = items.iter().enumerate().map(|(i, item)| {
            let shut = match item.kind {
                Kind::Window(_) => cx.app.frame.panes.window_shut(item.pane.id),
                _ => layout.shut.contains(item.pane.id),
            };
            let docked = docked.iter().any(|g| g.here.contains(&i));
            let rect = drawn.iter().find(|(n, _)| *n == i).map(|(_, r)| {
                let [x, y] = r.corners().0;
                [x, y, r.width(), r.height()]
            });
            Seen {
                id: item.pane.id,
                words: item.pane.words,
                place: place_of(layout, item),
                home: (!item.fixed()).then_some(item.pane.place),
                open: !shut || docked,
                docked,
                rect,
            }
        });
        let seen: Vec<Seen> = seen.collect();
        if !seen.iter().any(|p| p.id == LIBRARY && p.rect.is_some()) {
            cx.app.frame.library.inside = false;
        }
        cx.app.frame.panes.drew(id, seen);
    }

    /// The document, with its screen's bars, or a page with no screen yet.
    pub(super) fn document(&mut self, cx: &mut Cx<'_, '_>, n: Option<usize>, r: Area) {
        let half = self.halves.windows(true);
        let has = self.has == Part::Document;
        let Some(n) = n else {
            // A restored page can be unavailable in this build.
            let _ = cx.app.open_page("home");
            return;
        };
        let screen = self.screens[n].as_mut();
        let id = screen.id();
        let mut document = Dock::new(cx.ui, r);
        let bars = screen.bars(cx.app);
        if bars.strip {
            let strip = document.cut(Edge::Left, Len::Is(size::STRIP));
            part(cx, &format!("###strip-{id}{half}"), strip, has, None, |cx| {
                bar::strip(cx.ui, cx.room[1], || screen.strip(cx));
            });
        }
        if bars.tools {
            let tools = document.cut(Edge::Top, Len::Is(size::toolbar()));
            part(cx, &format!("###tools-{id}{half}"), tools, has, None, |cx| {
                bar::ground(cx.ui, cx.room[0], cx.room[1]);
                bar::document_tools(|| screen.tools(cx));
                // A bar that ends on a gap, or has nothing in it, still ends on an item.
                touch::end_at(cx.ui, tools.corners().0);
            });
        }
        part(cx, &format!("###screen-{id}{half}"), document.rest(), has, None, |cx| {
            pane::ground(cx.ui, cx.room, true);
            screen.document(cx);
        });
    }

    /// What a pane's tab says after its name: how many wait in it, or what.
    fn tab_note(&self, cx: &mut Cx<'_, '_>, n: Option<usize>, item: &Item) -> Option<String> {
        match item.kind {
            Kind::Window(p) => cx.studio.window_pane_note(cx.app, p),
            Kind::Shared(i) => self.shared[i].note(cx.app),
            Kind::Own => n.and_then(|n| self.screens[n].note(cx.app, item.pane.id)),
        }
    }

    /// Draw group `g` over `r`: the title of the pane in front, its content
    /// and, with others there, their tabs at its foot.
    #[allow(clippy::too_many_arguments)]
    fn group(&mut self, cx: &mut Cx<'_, '_>, id: &str, items: &[Item], g: &Group, r: Area, look: Look, asks: &mut Vec<Ask>) {
        let i = g.front();
        let item = &items[i];
        let p = item.pane;
        let over = if let Look::Out { fresh, .. } = look { Some(fresh) } else { None };
        let me = if over.is_some() { Part::Out } else { Part::Pane(g.place) };
        let resize_focus = over.is_some() && self.resize_focus.take_if(|part| *part == Part::Out).is_some();
        let has = self.has == me;
        let n = self.now;
        let foot = if g.here.len() > 1 { size::FOOT_TAB } else { 0.0 };
        let notes: Vec<Option<String>> = if foot > 0.0 { g.here.iter().map(|&i| self.tab_note(cx, n, &items[i])).collect() } else { Vec::new() };
        let words: Vec<PaneTab<'_>> = g.here.iter().zip(&notes).map(|(&i, note)| PaneTab::new(items[i].pane.words).note(note.as_deref())).collect();
        let owner = if item.fixed() { WINDOW } else { id };
        let name = format!("{}###pane-{owner}-{}", p.words, p.id);
        let tabs = |ui: &Ui, w: f32, asks: &mut Vec<Ask>| {
            if let Some(to) = tabs::pane_tabs(ui, &format!("{id}-{}", g.place.id()), &words, &[], g.on, w) {
                asks.push(Ask::Front(g.here[to]));
            }
        };
        let seek = self.seek.is_some() && me == Part::Pane(Place::Left);
        let mut found = false;
        let (screens, shared, out_window) = (&mut self.screens, &mut self.shared, &mut self.out_window);
        let said = match item.kind {
            Kind::Shared(i) => shared[i].title(),
            Kind::Own => n.and_then(|n| screens[n].pane_title(cx.app, p.id)),
            Kind::Window(_) => None,
        };
        part(cx, &name, r, has, over, |cx| {
            let ui = cx.ui;
            if over.is_some() {
                *out_window = Some(focus::drawer_window(!popup_open(ui)));
            }
            let mut dock = Dock::new(ui, r);
            if let Look::Out { grip, .. } = look {
                let edge = match g.place {
                    Place::Left => Edge::Right,
                    Place::Right | Place::Below => Edge::Left,
                    Place::Foot => Edge::Top,
                };
                let rail = dock.cut(edge, Len::Is(size::PANE_GAP));
                let mut to = places::extent(r, grip.place);
                let locked = cx.app.frame.panel.locked;
                let grip_id = format!("drawer-grip-{}", p.id);
                if resize_focus && !locked {
                    crate::ui::kit::focus::next(ui);
                }
                if grip.show(ui, &grip_id, rail, &mut to, locked) {
                    resize(cx.app, id, item, grip.place, grip.saved_size(to));
                }
            }
            let r = dock.rest();
            cx.room = r.size();
            dock.top(size::PANE_TITLE, |_| title(cx, item, said.as_deref().unwrap_or(p.words), i, g.place, me, look, asks));
            let tabs_area = dock.cut(Edge::Bottom, Len::Is(foot));
            let content = dock.rest();
            cx.room = content.size();
            pane::ground(ui, cx.room, false);
            if over.is_some() {
                // It lies over the others: a line says where it ends.
                let (start, end) = r.corners();
                touch::line(&theme::paint(), start, end, t::LINE);
            }
            content.draw(ui, |area| {
                touch::scroll(ui, &format!("##pane-{}", p.id), area.size(), || {
                    let mut body = || match (item.kind, n) {
                        (Kind::Window(p), _) => window_panes::draw_window_pane(cx, p),
                        (Kind::Shared(i), _) => shared[i].draw(cx),
                        (Kind::Own, _) if p.id == empty::PROPERTIES.id => empty::properties(cx),
                        (_, Some(n)) => screens[n].pane(p.id, cx),
                        _ => {}
                    };
                    if seek {
                        found = field::seeking(body);
                    } else {
                        body();
                    }
                })
            });
            tabs_area.draw(ui, |a| tabs(ui, a.width(), asks));
        });
        if found {
            self.seek = None;
        }
    }

    fn close(&mut self, cx: &mut Cx<'_, '_>, id: &str, items: &[Item], i: usize) {
        let item = &items[i];
        let pane = item.pane.id;
        match item.kind {
            Kind::Window(p) => {
                cx.app.frame.panes.edit(WINDOW).shut.insert(pane.to_owned());
                if cx.studio.window_pane(cx.app) == Some(p) {
                    // The next of them comes in front, or the one before.
                    let at = WindowPane::ALL.iter().position(|q| *q == p).unwrap_or(0);
                    let left = WindowPane::ALL[at..].iter().chain(WindowPane::ALL[..at].iter().rev());
                    let next = left.copied().find(|q| q.pane().id != CHAT && !cx.app.frame.panes.window_shut(q.pane().id));
                    cx.studio.show_window_pane(cx.app, next);
                    self.foot = next;
                }
            }
            Kind::Shared(n) if self.shared[n].leaves(true) => {}
            // Slid out it goes back to the edge, docked its place does.
            _ if stays(pane) => {
                if self.out != Some(pane) {
                    let place = place_of(&cx.app.frame.panes.layout(id), item);
                    cx.app.frame.panes.put_away(id, place);
                }
            }
            _ if pane == ASSISTANT => cx.app.frame.assistant.out = false,
            _ => {
                cx.app.frame.panes.edit(id).shut.insert(pane.to_owned());
            }
        }
        if self.out == Some(pane) {
            self.out = None;
        }
        if self.filled == Some(pane) {
            self.filled = None;
        }
        self.want = Some((Part::Document, TRIES));
    }

    fn answer(&mut self, cx: &mut Cx<'_, '_>, id: &str, items: &[Item], ask: Ask) {
        let place = |cx: &Cx<'_, '_>, i: usize| place_of(&cx.app.frame.panes.layout(id), &items[i]);
        match ask {
            Ask::Keys(part) => self.want = (part != Part::Out).then_some((part, TRIES)),
            Ask::Resize(part) => {
                self.resize_focus = Some(part);
                keys::take();
            }
            Ask::Pin(i) => {
                let item = &items[i];
                let at = place(cx, i).drawer_size();
                if self.out == Some(item.pane.id) && kept_size(cx.app, id, item, at).is_none()
                    && let Some((_, area)) = self.parts.iter().find(|(part, _)| *part == Part::Out)
                {
                    resize(cx.app, id, item, at, Some(places::extent(*area, at)));
                }
                self.show(cx, id, item);
                cx.app.frame.panes.take_out(id, place(cx, i));
                self.filled = None;
                self.want = Some((Part::Pane(place(cx, i)), TRIES));
            }
            Ask::Front(i) => {
                self.show(cx, id, &items[i]);
                if items[i].pane.id == CHAT {
                    // Its box takes the keyboard once the pane is there.
                    self.filled = None;
                    return;
                }
                self.filled = self.filled.map(|_| items[i].pane.id);
                self.want = Some((Part::Pane(place(cx, i)), TRIES));
            }
            Ask::Float(i) => {
                if let Kind::Shared(n) = items[i].kind {
                    self.shared[n].leaves(false);
                }
                self.filled = None;
                self.want = Some((Part::Document, TRIES));
            }
            Ask::Fill(i) => {
                let pane = items[i].pane.id;
                if self.filled.take() != Some(pane) {
                    self.show(cx, id, &items[i]);
                    self.filled = Some(pane);
                }
                self.want = Some((Part::Pane(place(cx, i)), TRIES));
            }
            Ask::PutAway(at) => {
                if items.iter().enumerate().any(|(i, item)| self.out == Some(item.pane.id) && place(cx, i) == at) {
                    self.out = None;
                }
                cx.app.frame.panes.put_away(id, at);
                if at == Place::Foot {
                    cx.studio.show_window_pane(cx.app, None);
                }
                self.filled = None;
                self.want = Some((Part::Document, TRIES));
            }
            Ask::Move(i, to) => {
                let pane = items[i].pane;
                cx.app.frame.panes.edit(id).dock(pane.id, to, pane.place);
                cx.app.frame.panes.take_out(id, to);
                if to == Place::Foot {
                    cx.studio.show_window_pane(cx.app, None);
                }
                (self.filled, self.out) = (None, None);
                self.want = Some((Part::Pane(to), TRIES));
            }
            Ask::Close(i) => self.close(cx, id, items, i),
        }
    }

    /// Send the keyboard to a part of the page.
    pub(in crate::ui) fn go(&mut self, to: Go) {
        match to {
            Go::Fold => {
                self.folded = !self.folded && !self.docked.is_empty();
                (self.filled, self.out) = (None, None);
                self.want = Some((Part::Document, TRIES));
                return;
            }
            Go::Search => {
                self.folded = false;
                if self.has != Part::Pane(Place::Left) {
                    self.filled = None;
                }
                (self.out, self.want) = (None, None);
                self.seek = Some(TRIES);
                return;
            }
            _ => {}
        }
        let parts: Vec<Part> = std::iter::once(Part::Document).chain(self.docked.iter().map(|p| Part::Pane(*p))).collect();
        let at = parts.iter().position(|p| *p == self.has).unwrap_or(0);
        let to = match to {
            Go::Document => 0,
            Go::Pane(n) => usize::from(n),
            Go::Next => (at + 1) % parts.len(),
            Go::Previous => (at + parts.len() - 1) % parts.len(),
            Go::Fold | Go::Search => return,
        };
        let Some(part) = parts.get(to) else { return };
        if *part != Part::Document {
            self.folded = false;
        }
        // A pane that fills the window gives way to the part asked for.
        if self.filled.is_some() && *part != self.has {
            self.filled = None;
        }
        self.out = None;
        self.want = Some((*part, TRIES));
    }

    /// Send the keyboard to what is docked at the foot, as something else
    /// opened it.
    pub(in crate::ui) fn go_foot(&mut self) {
        (self.out, self.folded) = (None, false);
        self.want = Some((Part::Pane(Place::Foot), TRIES));
    }

    /// Escape: a pane gives the keyboard back to the document, and one
    /// that slid out goes away. Whether there was one.
    pub(in crate::ui) fn step_out(&mut self) -> bool {
        let inside = self.has != Part::Document || self.out.is_some();
        if inside {
            self.go(Go::Document);
            self.stepped = true;
        }
        inside
    }

    /// The window's own pane `id` is in view, docked or slid out.
    pub(in crate::ui) fn slid_out(&self, id: &str) -> bool {
        self.out == Some(id)
    }

    /// Pane `id` was picked in the Window menu: it closes if it shows, else
    /// it comes in front with the keyboard.
    pub(in crate::ui) fn pick(&mut self, id: &'static str) {
        self.picked = Some(id);
    }

    /// The rows of the Window menu, one a pane of the page, ticked while it
    /// shows.
    pub(in crate::ui) fn pane_rows(&mut self, ui: &Ui, app: &App) {
        for p in &app.frame.panes.seen {
            let nth = if p.rect.is_some() { self.docked.iter().position(|d| *d == p.place) } else { None };
            let key = nth.map_or(Bound::None, |n| Bound::Shell(K::Pane(n as u8 + 1)));
            let does = if p.rect.is_some() { "Closes the pane" } else { "Shows the pane, and goes to it" };
            if MenuRow::new(&format!("pane-{}", p.id), p.words).does(does).mark(p.rect.is_some()).key(key).show(ui) {
                self.pick(p.id);
            }
        }
    }
}


/// Where a pane is.
fn place_of(layout: &Layout, item: &Item) -> Place {
    if item.fixed() { item.pane.place } else { layout.moved.get(item.pane.id).copied().unwrap_or(item.pane.place) }
}

/// The page cut up, after what was dragged this frame.
fn sized(cx: &mut Cx<'_, '_>, id: &str, items: &[Item], docked: &[Group], r: Area, locked: bool, focus: Option<Place>) -> Placed {
    let has = |place| docked.iter().any(|g| g.place == place);
    let cut = |app: &App| {
        let layout = app.frame.panes.layout(id);
        places::with_sizes(r, has, |place| measure(app, id, &layout, items, docked, place, r.height()))
    };
    let placed = cut(cx.app);
    let mut dragged = false;
    for (place, gap) in &placed.gaps {
        let Some(item) = at_front(items, docked, *place) else { continue };
        let of = placed.at(*place).or_else(|| placed.at(Place::Below)).unwrap_or_default();
        let now = places::extent(of, *place);
        let grip = Grip {
            place: *place,
            ends: places::docked_ends(r, *place, has),
            usual: if *place == Place::Below { usual(items, docked, *place, r.height()) } else { usual_pane(item, *place) },
        };
        let gap_id = format!("splitter-{}", place.id());
        let window = format!("###{gap_id}");
        let mut to = now;
        let mut changed = false;
        part(cx, &window, *gap, false, None, |cx| {
            let owner = if *place == Place::Right && !has(Place::Right) { Place::Below } else { *place };
            if focus == Some(owner) && !locked {
                cx.ui.set_window_focus(Some(&window));
                crate::ui::kit::focus::next(cx.ui);
            }
            changed = grip.show(cx.ui, &gap_id, *gap, &mut to, locked);
        });
        if changed {
            resize(cx.app, id, item, *place, grip.saved_size(to));
            dragged = true;
        }
    }
    if dragged { cut(cx.app) } else { placed }
}

/// A pane's title and its menu.
#[allow(clippy::too_many_arguments)]
fn title(cx: &mut Cx<'_, '_>, item: &Item, words: &str, i: usize, place: Place, me: Part, look: Look, asks: &mut Vec<Ask>) {
    let ui = cx.ui;
    let p = &item.pane;
    let list = format!("##pane-menu-{}", p.id);
    let out = matches!(look, Look::Out { .. });
    let locked = cx.app.frame.panel.locked;
    let title = Title {
        id: p.id,
        words,
        focused: cx.focused,
        pin: match (p.floats, out) {
            (_, true) => Pin::Keep,
            (true, false) => Pin::Float,
            _ => Pin::Hide,
        },
        menu: true,
        closes: !stays(p.id),
        moves: !(item.fixed() || locked || out),
        fills: !out,
        key: if let Look::Docked(n) = look { Bound::Shell(K::Pane(n)) } else { p.key },
    };
    let pin = match (p.floats, out) {
        (_, true) => Ask::Pin(i),
        (true, false) => Ask::Float(i),
        _ => Ask::PutAway(place),
    };
    match title.show(ui, cx.room[0]) {
        Some(PaneHit::Focus) => {
            touch::acted_on("focus_pane", p.id);
            asks.push(Ask::Keys(me));
        }
        Some(PaneHit::Fill) => asks.push(Ask::Fill(i)),
        Some(PaneHit::Menu) => menu::open_below(ui, &list, false),
        Some(PaneHit::Pin) => asks.push(pin),
        Some(PaneHit::Close) => asks.push(Ask::Close(i)),
        None => {}
    }
    let Some(_menu) = menu::popup(ui, &list) else { return };
    if p.id == "forge-palette" {
        cx.studio.forge_palette.menu(ui);
        menu::rule(ui);
    }
    let fixed = match (item.fixed(), locked) {
        (true, _) => Some("It is the window's own, and stays at the bottom of every page"),
        (_, true) => Some("The layout is locked: unlock it in View, Layout first"),
        _ => None,
    };
    for (to, words, does) in PLACES {
        if MenuRow::new(&format!("dock-{}", to.id()), words).does(does).radio(to == place).off(fixed).show(ui) {
            asks.push(Ask::Move(i, to));
        }
    }
    menu::rule(ui);
    let filled = matches!(look, Look::Filled);
    let resize_off = if locked {
        Some("The layout is locked: unlock it in View, Layout first")
    } else if filled {
        Some("Return the pane to its place to resize it")
    } else {
        None
    };
    if MenuRow::new("pane-resize", "Resize pane")
        .does("Focuses the grip. Use the arrow keys to resize it or Return for its usual size")
        .off(resize_off)
        .show(ui)
    {
        asks.push(Ask::Resize(me));
    }
    let (fill, does) = if filled {
        ("Back to its place", "Shows the rest of the page again")
    } else {
        ("Fill the window", "Shows this pane alone. The title's double click does too")
    };
    if MenuRow::new("pane-fill", fill).does(does).show(ui) {
        asks.push(Ask::Fill(i));
    }
    if p.floats && !out && MenuRow::new("pane-float", "Unpin").does("Lifts it off the side, to stand beside its field").show(ui) {
        asks.push(Ask::Float(i));
    }
    if out {
        if MenuRow::new("pane-pin", "Keep it open").does("Docks the pane where it was").show(ui) {
            asks.push(Ask::Pin(i));
        }
    } else if MenuRow::new("pane-hide", "Put it away").does("Puts the panes here away to the window's edge").show(ui) {
        asks.push(Ask::PutAway(place));
    }
    if !stays(p.id) && MenuRow::new("pane-close", "Close").does("Closes the pane. The Window menu brings it back").show(ui) {
        asks.push(Ask::Close(i));
    }
}

/// Where a pane let go at a side of what is at `on` (`None` for the
/// document) docks.
fn landing(on: Option<Place>, side: Side, has: impl Fn(Place) -> bool) -> Option<Place> {
    match (on, side) {
        (None, Side::Left) => Some(Place::Left),
        (None, Side::Right) => Some(Place::Right),
        (None, Side::Foot) => Some(Place::Foot),
        (Some(place), Side::Middle) => Some(place),
        (Some(Place::Right), Side::Foot) if !has(Place::Below) => Some(Place::Below),
        (Some(Place::Below), Side::Top) if !has(Place::Right) => Some(Place::Right),
        _ => None,
    }
}

/// While a pane is carried: where it would go, drawn over the page.
fn targets(ui: &Ui, items: &[Item], docked: &[Group], placed: &Placed, r: Area, asks: &mut Vec<Ask>) {
    if !drag::carries(DOCK) {
        return;
    }
    let has = |place| docked.iter().any(|g| g.place == place);
    let on = placed.panes.iter().map(|(place, at)| (Some(*place), *at)).chain([(None, placed.document)]);
    let flags = (frame::PANE - WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS) | FLAGS | WindowFlags::NO_INPUTS | WindowFlags::NO_BACKGROUND;
    pinned(ui.window("###dock-targets"), r, WindowFlags::empty()).flags(flags).build(|| {
        for (on, at) in on {
            let (start, end) = at.corners();
            let Some((side, id)) = pane::dock_guide(ui, start, end, DOCK, |side| landing(on, side, has).is_some()) else { continue };
            if let (Some(to), Some(i)) = (landing(on, side, has), items.iter().position(|i| i.pane.id == id)) {
                asks.push(Ask::Move(i, to));
            }
        }
    });
}

#[cfg(test)]
#[path = "docks_tests.rs"]
mod tests;
