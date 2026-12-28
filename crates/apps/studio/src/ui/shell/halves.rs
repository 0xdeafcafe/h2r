//! Two documents at once (docs/apps/studio/frame.md, "Two documents at
//! once"): the document cut in two, the page in front in one half as it is
//! alone, and the page that rests in the other, only seen. A press in that
//! half brings its page to the front before anything draws, so the press is
//! that page's. What the two are is `app::split`'s.

use dear_imgui_rs::{MouseButton, Ui, WindowFlags};
use std::cell::RefCell;

use super::docks::{part, popup_open};
use super::focus::{self, Part};
use super::{Cx, FLAGS, NOT_BESIDE, Shell, doc_tabs};
use crate::app::App;
use crate::app::shell::{Doc, Page};
use crate::app::split::Side;
use crate::ui::Studio;
use crate::ui::frame::{self, pinned};
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::pane::{self, PaneHit, Pin, Splitter, Title};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{bar, drag, keys, tabs};
use crate::ui::tags::Resting;

/// How long a thing is held over the half that rests before it comes to the
/// front to take it, in seconds.
const HOLD: f64 = 0.6;

#[derive(Default)]
pub(super) struct Halves {
    /// The form of the tag that rests, or what the last one left.
    form: Resting,
    /// The page in front has the windows of the half that rested first: a
    /// page keeps its windows, and so its scroll and the press on it, as it
    /// comes to the front.
    second: bool,
    /// The screen of the page that rests, while both are shown.
    rests: Option<usize>,
    /// Where its document was drawn last.
    at: Option<Area>,
    /// Since when a thing is held over it.
    held: Option<f64>,
    /// There was a split last frame.
    on: bool,
}

impl Halves {
    pub(super) fn rests(&self) -> Option<usize> {
        self.rests
    }

    /// The half is drawn again, or it is not there.
    pub(super) fn clear(&mut self) {
        self.at = None;
    }

    /// What the names of the windows of the page in front end on, or of the
    /// page that rests.
    pub(super) fn windows(&self, front: bool) -> &'static str {
        if self.second == front { "-2" } else { "" }
    }
}

/// The room, drag limits and position of the splitter along the split.
fn split_span(r: Area, side: Side, share: f32) -> (f32, [f32; 2], f32) {
    let along = usize::from(!side.upright());
    let room = (r.size()[along] - size::PANE_GAP).max(0.0);
    let least = size::LIST_SIDE_MIN.min(room * 0.5);
    let ends = [least, room - least];
    let first = (room * if side.first() { share } else { 1.0 - share }).clamp(ends[0], ends[1]);
    (room, ends, first)
}

/// Cut `r` in two: the page in front, the gap, and the one that rests at
/// `side` with `share` of the room.
fn cut(r: Area, side: Side, share: f32) -> [Area; 3] {
    let (_, _, first) = split_span(r, side, share);
    let parts = [Len::Is(first), Len::Is(size::PANE_GAP), Len::REST];
    let halves = if side.upright() {
        r.columns(&parts, 0.0)
    } else {
        r.rows(&parts, 0.0)
    };
    let [a, gap, b] = halves[..] else { unreachable!() };
    if side.first() { [b, gap, a] } else { [a, gap, b] }
}

/// The side a tab let go at `side` of the document stands at.
fn side_of(side: pane::Side) -> Option<Side> {
    Some(match side {
        pane::Side::Left => Side::Left,
        pane::Side::Right => Side::Right,
        pane::Side::Top => Side::Top,
        pane::Side::Foot => Side::Foot,
        pane::Side::Middle => return None,
    })
}

impl Shell {
    /// The screen that draws `page` beside another, `page` being the one
    /// drawn, or why none does.
    fn stands(&self, app: &App, page: Page) -> Result<usize, String> {
        let mut why = NOT_BESIDE.to_owned();
        for (n, screen) in self.screens.iter().enumerate() {
            match screen.beside(app, page) {
                Ok(()) => return Ok(n),
                Err(said) if said != NOT_BESIDE => why = said,
                Err(_) => {}
            }
        }
        Err(why)
    }

    /// Whether `page` can be put at `side`, the page in front beside it.
    pub(super) fn split_off(&self, app: &mut App, page: Page, side: Side) -> Result<(), String> {
        let (rests, _) = app.split_as(page, side)?;
        self.stands(app, app.front_page())?;
        let link = app.link_of(rests);
        app.drawing(link, |app| self.stands(app, rests)).0.map(|_| ())
    }

    /// Both halves over `r`: page `n` in front, `m` at rest. The one that
    /// rests draws first, so what a part says of itself last is the front's.
    pub(super) fn both(&mut self, cx: &mut Cx<'_, '_>, n: usize, m: usize, r: Area) {
        let Some(split) = cx.app.split() else { return self.document(cx, Some(n), r) };
        let (page, side, share) = (split.page, split.side, split.share);
        let [front, gap, rests] = cut(r, side, share);
        // Before the whole document, which holds the keyboard: it is given
        // to this half.
        self.parts.insert(0, (Part::Document, front));

        let mut dock = Dock::new(cx.ui, rests);
        let title = dock.cut(Edge::Top, Len::Is(size::PANE_TITLE));
        let rests = dock.rest();
        self.half_title(cx, page, false, title);
        self.halves.at = Some(rests);
        self.rest(cx, m, page, rests);

        let (room, ends, was) = split_span(r, side, share);
        let mut to = was;
        let locked = cx.app.frame.panel.locked;
        part(cx, "###splitter-halves", gap, false, None, |cx| {
            if locked {
                gap.paint(t::LINE);
                return;
            }
            let splitter = Splitter {
                id: "splitter-halves",
                upright: side.upright(),
                length: gap.size()[usize::from(side.upright())],
                after: false,
                usual: &[room * 0.5],
                ends,
            };
            splitter.show(cx.ui, &mut to);
        });
        if to != was
            && let Some(split) = &mut cx.app.frame.split
        {
            let first = to / room.max(1.0);
            split.share = if side.first() { first } else { 1.0 - first };
        }

        let mut dock = Dock::new(cx.ui, front);
        let title = dock.cut(Edge::Top, Len::Is(size::PANE_TITLE));
        let front = dock.rest();
        let page = cx.page;
        self.half_title(cx, page, true, title);
        self.document(cx, Some(n), front);
    }

    /// The bar over a half: its page's name, and the cross that gives the
    /// other all the room.
    fn half_title(&mut self, cx: &mut Cx<'_, '_>, page: Page, front: bool, r: Area) {
        let id = if front { "half-front" } else { "half-rests" };
        let words = match page {
            // The level by its name, as its tab has it.
            Page::World => cx.app.doc_title(Doc::Map),
            page => cx.app.page_title(page),
        };
        let focused = front && self.has == Part::Document;
        let mut hit = None;
        part(cx, &format!("###{id}"), r, false, None, |cx| {
            let title = Title { id, words: &words, focused, pin: Pin::Half, menu: false, closes: true, moves: false, fills: false, key: Bound::None };
            hit = title.show(cx.ui, r.width());
        });
        let asked = match hit {
            Some(PaneHit::Close) if front => cx.app.split().map(|s| doc_tabs::Asked::alone(s.page)),
            Some(PaneHit::Close) => Some(doc_tabs::Asked::alone(cx.page)),
            Some(_) if !front => Some(doc_tabs::Asked::show(page)),
            _ => None,
        };
        self.tab = asked.or(self.tab.take());
    }

    /// Screen `m`'s page at rest over `r`. What it asks for goes nowhere,
    /// and the form it draws with is its own. Its bars are the front's: their
    /// room is kept, so nothing moves as it comes to the front.
    fn rest(&mut self, cx: &mut Cx<'_, '_>, m: usize, page: Page, r: Area) {
        let half = self.halves.windows(false);
        let link = cx.app.split().and_then(|s| s.link.clone());
        let (screens, form) = (&mut self.screens, &mut self.halves.form);
        let screen = screens[m].as_mut();
        let id = screen.id();
        let (ui, gpu, studio) = (cx.ui, &mut *cx.gpu, &mut *cx.studio);
        let (mut asked, mut actions) = (Vec::new(), Vec::new());
        form.trade(&mut studio.tags, cx.app);
        let ((), link) = cx.app.drawing(link, |app| {
            let bars = screen.bars(app);
            let mut cx = Cx { ui, app, gpu, actions: &mut actions, studio: &mut *studio, page, room: r.size(), focused: false, asked: &mut asked };
            keys::seen(|| {
                let mut dock = Dock::new(ui, r);
                if bars.strip {
                    let strip = dock.cut(Edge::Left, Len::Is(size::STRIP));
                    part(&mut cx, &format!("###strip-{id}{half}"), strip, false, None, |cx| bar::ground(cx.ui, cx.room[0], cx.room[1]));
                }
                if bars.tools {
                    let tools = dock.cut(Edge::Top, Len::Is(size::toolbar()));
                    part(&mut cx, &format!("###tools-{id}{half}"), tools, false, None, |cx| {
                        bar::ground(cx.ui, cx.room[0], cx.room[1]);
                        let inside = tools.pad(Pad { left: space::edge(), ..Pad::default() });
                        let words = inside.stick(Stick::Left, [inside.width(), size::TOOL]);
                        words.draw(cx.ui, |_| bar::said(cx.ui, "Press here to work in it"));
                    });
                }
                part(&mut cx, &format!("###screen-{id}{half}"), dock.rest(), false, None, |cx| {
                    pane::ground(cx.ui, cx.room, true);
                    screen.rest(cx);
                });
            });
        });
        form.trade(&mut studio.tags, cx.app);
        if let Some(split) = &mut cx.app.frame.split {
            split.link = link;
        }
    }

    /// While a tab is carried over the document: the half it would have.
    pub(super) fn split_targets(&mut self, cx: &mut Cx<'_, '_>, r: Area) {
        if !drag::carries(tabs::TAB) {
            return;
        }
        let flags = (frame::PANE - WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS) | FLAGS | WindowFlags::NO_INPUTS | WindowFlags::NO_BACKGROUND;
        let mut asked = None;
        {
            let (ui, app) = (cx.ui, RefCell::new(&mut *cx.app));
            pinned(ui.window("###split-targets"), r, WindowFlags::empty()).flags(flags).build(|| {
                let (from, to) = r.corners();
                let landed = pane::guide(ui, from, to, tabs::TAB, |side, key| {
                    let side = side_of(side)?;
                    let mut app = app.borrow_mut();
                    let app: &mut App = &mut app;
                    let page = doc_tabs::carried(app, key)?;
                    Some(self.split_off(app, page, side).map(|()| {
                        match side {
                            Side::Left => "Show it at the left",
                            Side::Right => "Show it at the right",
                            Side::Top => "Show it at the top",
                            Side::Foot => "Show it at the bottom",
                        }
                        .to_owned()
                    }))
                });
                asked = landed.and_then(|(side, key)| Some(doc_tabs::Asked::beside(doc_tabs::carried(&app.borrow(), &key)?, side_of(side)?)));
            });
        }
        self.tab = asked.or(self.tab.take());
    }
}

impl Studio {
    /// Bring the page that rests to the front when its half is pressed, or a
    /// thing is held over it: before the page in front is asked for, so the
    /// whole frame is of the one that comes.
    pub(in crate::ui) fn turn_to_half(&mut self, ui: &Ui, app: &mut App) {
        let halves = &mut self.shell.halves;
        let Some(at) = halves.at else { return };
        #[cfg(feature = "native")]
        let playing = app.pairing.input.captured();
        #[cfg(not(feature = "native"))]
        let playing = false;
        let over = !playing && focus::inside(ui.io().mouse_pos(), at) && !popup_open(ui) && focus::pointed();
        let now = ui.time();
        // A tab held there is on its way to a side.
        let holds = over && drag::carrying() && !drag::carries(tabs::TAB);
        halves.held = holds.then(|| halves.held.unwrap_or(now));
        let waited = halves.held.is_some_and(|since| now - since >= HOLD);
        let pressed = over && !drag::carrying() && [MouseButton::Left, MouseButton::Right, MouseButton::Middle].into_iter().any(|b| ui.is_mouse_clicked(b));
        if pressed || waited {
            halves.held = None;
            app.split_turn();
        }
    }

    /// Whether two documents are shown this frame, and which screen draws the
    /// one that rests.
    pub(super) fn follow_split(&mut self, app: &mut App) {
        self.shell.halves.rests = None;
        if app.split().is_none() && !self.shell.halves.on {
            return;
        }
        let front = self.shell.stands(app, app.front_page());
        let turned = app.split_follows(front.is_ok());
        let mut form = std::mem::take(&mut self.shell.halves.form);
        let halves = &mut self.shell.halves;
        let Some((page, link)) = app.split().map(|s| (s.page, s.link.clone())) else {
            if std::mem::take(&mut halves.on) {
                halves.second = false;
                halves.at = None;
                form.park(&mut self.tags, app);
            }
            return;
        };
        let begins = !std::mem::replace(&mut halves.on, true);
        halves.second ^= turned;
        // The form of the tag that comes to the front is the window's own
        // from here. So is, as the two are first shown, that of a tag that
        // was in front last and rests under the level.
        let rested = begins && link.as_ref().is_some_and(|l| app.tag_views.live.address == l.address.to_string());
        if turned || rested {
            form.trade(&mut self.tags, app);
        }
        self.shell.halves.form = form;
        let rests = front.and_then(|_| app.drawing(link, |app| self.shell.stands(app, page)).0);
        if let Some(split) = &mut app.frame.split {
            split.why = rests.as_ref().err().cloned();
        }
        self.shell.halves.rests = rests.ok();
    }
}

#[cfg(test)]
#[path = "halves_tests.rs"]
mod tests;
