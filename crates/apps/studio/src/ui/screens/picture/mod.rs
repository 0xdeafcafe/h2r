//! A picture (docs/apps/studio/design/picture.md): painted in layers over
//! the disc's own ([`sheet`], [`layers`]), with the tool in hand
//! ([`hand`], [`tools`]).

mod bring;
mod colour;
mod frames;
mod hand;
mod inter;
mod laid;
mod layers;
mod make;
mod preview;
mod see;
mod sheet;
mod side;
mod tools;
mod wrap;

use std::path::Path;

use bitmap_edit::LayerId;
use map::{FourCC, TagId};

use self::colour::Colour;
use self::frames::Frames;
use self::hand::Hand;
use self::layers::{Layers, is_disc};
use self::make::Make;
use self::preview::Preview;
use self::see::See;
use self::sheet::{How, Sheet};
use self::tools::Said;
use self::wrap::Wrap;
use super::parts::Run;
use super::tag;
use crate::app::pixels::tag_text;
use crate::app::shell::Page;
use crate::app::{App, Doc, frame, picture_files};
use crate::ui::interact;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::scroll;
use crate::ui::kit::{bar, tabs};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const BITM: FourCC = FourCC(*b"bitm");
/// The Preview's height to start.
const PREVIEW_H: f32 = 252.0;

/// What is in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Front {
    Picture(TagId),
    /// A tag this level has not got.
    Missing,
}

impl Front {
    fn tag(self) -> Option<TagId> {
        match self {
            Self::Picture(tag) => Some(tag),
            Self::Missing => None,
        }
    }
}

fn front(app: &App, page: Page) -> Option<Front> {
    if matches!(page, Page::Doc(Doc::Material(_) | Doc::Sound(_)) | Page::Link(_) | Page::Scripts | Page::Cinematics) {
        return None;
    }
    let (link, key) = tag::front(app).filter(|_| !app.textures_in_front())?;
    let its_own = key.group == BITM && frame::tab_of(&link.address, &link.lens) == "bitmap";
    its_own.then(|| tag::entry(app).map_or(Front::Missing, |t| Front::Picture(t.id)))
}

/// Whether the keys are the page's: a picture is in front, and no list or
/// form beside it holds the focus.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    front(app, app.front_page()).is_some() && !matches!(interact::focused(), Some(interact::Panel::Outliner | interact::Panel::TagData | interact::Panel::Library))
}

/// Whether the picture can be worked on.
#[derive(Clone, Debug, Default, PartialEq)]
enum State {
    #[default]
    Loading,
    Open,
    /// It does not open, and why.
    Shut(String),
}

#[derive(Default)]
pub(in crate::ui) struct Picture {
    hand: Hand,
    sheet: Sheet,
    layers: Layers,
    colour: Colour,
    frames: Frames,
    preview: Preview,
    view: View,
    wrap: Wrap,
    make: Make,
    said: Said,
    run: Run,
    see: See,
    /// Which of its copies is shown: 0 is the picture.
    copy: u32,
    grid: bool,
    /// The tag in front, and which of its pictures.
    of: Option<(TagId, u64)>,
    at: LayerId,
    /// The picture `see` was chosen for.
    seen: Option<(TagId, LayerId)>,
    state: State,
    /// Why it cannot be painted.
    off: Option<String>,
    /// The Picture band is folded.
    folded: bool,
    /// The frame files were dropped in: the brush in the strip takes them
    /// before the page does.
    dropped: Option<usize>,
    /// Its changes, its links and its history, as every tag has them.
    beside: tag::side::Panes,
    ready: Option<(usize, Front)>,
}

/// How the picture is worked on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum View {
    #[default]
    Paint,
    Wrap,
    Make,
}

const VIEWS: [(&str, &str); 4] = [
    ("Paint", "The picture, flat"),
    ("Wrap", "What wears it beside it, to paint on both"),
    ("Make", "Has pictures made from words, or from a picture of your own"),
    ("Form", "Every field of the tag, by its name"),
];

impl Picture {
    /// What is in front, made ready once a frame before any part draws.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) -> Option<Front> {
        let at = front(cx.app, cx.page)?;
        let frame = cx.ui.frame_count();
        if self.ready == Some((frame, at)) {
            return Some(at);
        }
        self.ready = Some((frame, at));
        let Some(tag) = at.tag() else { return Some(at) };
        if let Some(entry) = cx.app.shown_tags().tag(tag).cloned() {
            cx.studio.tags.begin(cx.app, &entry);
            cx.studio.tags.panel.follow_level(cx.app, tag);
            self.beside.sync(cx, &entry);
        }
        let of = (tag, cx.app.session.world_rev());
        if self.of != Some(of) {
            self.of = Some(of);
            self.at = LayerId::default();
            self.frames.other(cx);
        }
        self.at = self.frames.follow(cx.app, tag, self.at);
        self.state = self.open(cx.app, tag);
        if self.state == State::Open && self.seen != Some((tag, self.at)) {
            self.seen = Some((tag, self.at));
            self.wrap.leave(cx);
            self.sheet.other(cx.app);
            self.run.dragged(true);
            self.layers.other();
            self.colour = Colour::default();
            Layers::forget(cx);
            (self.see, self.copy) = (tools::first_see(cx.app), 0);
        }
        self.off = self.why_not(cx.app, tag);
        if self.state == State::Open && self.off.is_none() {
            cx.app.pixels.take_files();
        } else {
            cx.app.pixels.dropped.clear();
        }
        if cx.app.pixels.dropped.is_empty() {
            self.dropped = None;
        } else if self.dropped.is_none() {
            self.dropped = Some(frame);
        }
        self.run.settle(cx.ui);
        if self.state == State::Open {
            tools::follow_words(cx.app, &mut self.hand, &mut self.said, &mut self.run);
        }
        Some(at)
    }

    fn go(&mut self, cx: &mut Cx<'_, '_>, view: View) {
        self.wrap.leave(cx);
        self.view = view;
    }

    /// Has the picture's document in front.
    fn open(&self, app: &mut App, tag: TagId) -> State {
        if app.browsing().is_some() {
            return State::Shut("Open its level to work on its pictures.".to_owned());
        }
        if app.picture_waits(tag) {
            return State::Loading;
        }
        let Some(name) = app.shown_tags().tag(tag).map(|t| tag_text(&t.name)) else { return State::Loading };
        if app.picture_show(tag, &name, self.at) {
            return State::Open;
        }
        State::Shut(app.pixels.refusal(tag).unwrap_or("It did not read.").to_owned())
    }

    /// What holds the tools back.
    fn why_not(&self, app: &App, tag: TagId) -> Option<String> {
        if self.state != State::Open {
            return Some("There is no picture to work on yet".to_owned());
        }
        if let Some(why) = side::locked(app, tag) {
            return Some(why);
        }
        (self.copy > 0).then(|| "This is a smaller copy. Paint on the full size".to_owned())
    }

    /// Puts the picture at `path` on, with its corners to drag.
    fn bring(&mut self, app: &mut App, path: &Path) {
        let done = picture_files::open(path).and_then(|(name, clip)| self.sheet.lay(app, &self.hand, &name, &clip, None, &mut self.run));
        if let Err(why) = done {
            app.error(why);
        }
    }

    /// What holds a tool back in this view.
    fn holds(&self) -> Option<&str> {
        let elsewhere = (self.view == View::Make).then_some("Go back to Paint to use it");
        self.off.as_deref().or(elsewhere)
    }

    /// The pictures that are made, over the page. The one that is chosen
    /// goes on the picture.
    fn make(&mut self, cx: &mut Cx<'_, '_>, tag: TagId) {
        let Some((name, clip)) = self.make.draw(cx, cx.room, (tag, self.at), self.off.as_deref()) else { return };
        self.go(cx, View::Paint);
        if let Err(why) = self.sheet.lay(cx.app, &self.hand, &name, &clip, None, &mut self.run) {
            cx.app.error(why);
        }
    }

    /// The picture over the page, with the tool in hand at work on it, under
    /// the row of all of them when there are many.
    fn paint(&mut self, cx: &mut Cx<'_, '_>, tag: TagId) {
        let ui = cx.ui;
        let [left, y] = ui.cursor_screen_pos();
        let mut x = left;
        let mut room = cx.room;
        let many = cx.app.textures.open.get(&tag).is_some_and(|o| frames::all(o).len() > 1);
        if many && let Some(to) = self.frames.row(cx, tag, self.at, room[0]) {
            self.at = to;
        }
        let y = if many { y + frames::ROW } else { y };
        ui.set_cursor_screen_pos([x, y]);
        if many {
            room[1] = (room[1] - frames::ROW).max(1.0);
        }
        if self.dropped.is_some_and(|f| f < ui.frame_count()) {
            for path in std::mem::take(&mut cx.app.pixels.dropped) {
                self.bring(cx.app, &path);
            }
        }
        let skin = if self.view == View::Wrap { self.wrap.skin() } else { None };
        let how = How {
            see: self.see,
            copy: self.copy,
            around: self.hand.across.repeat,
            grid: self.grid,
            mask: self.layers.mask,
            disc: is_disc(cx.app),
            cut: self.frames.cut(cx.app, tag, self.at),
            skin: skin.as_ref().map_or(&[][..], |s| s.outline.as_slice()),
            off: self.off.as_deref(),
        };
        if !self.sheet.busy() {
            tools::keys(cx, &mut self.hand, &mut self.sheet, &how, &mut self.run);
        }
        if self.view == View::Wrap {
            let half = [((room[0] - size::PANE_GAP) * 0.5).floor().max(1.0), room[1]];
            self.wrap.draw(cx, half, &mut self.hand, &self.sheet, &how);
            let on = half[0] + size::PANE_GAP;
            (x, room[0]) = (x + on, (room[0] - on).max(1.0));
            ui.set_cursor_screen_pos([x, y]);
        }
        let hit = self.sheet.draw(cx, room, &mut self.hand, &how, &mut self.run);
        if hit.touch.asks_menu(ui) && how.off.is_none() {
            tools::ask_menu(ui);
        }
        tools::at_pointer(ui, cx.app, &mut self.hand);
        self.sheet.glass(ui, cx.app, [x, y + room[1]]);
        ui.set_cursor_screen_pos([left, y + room[1]]);
        if let Some(to) = self.sheet.cut.take() {
            cx.actions.extend(self.frames.cut_to(cx.app, tag, self.at, to));
        }
    }
}

impl Screen for Picture {
    fn id(&self) -> &'static str {
        "picture"
    }

    fn shows(&self, app: &App, page: Page) -> bool {
        front(app, page).is_some()
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        if front(app, app.front_page()).and_then(Front::tag).is_none() {
            return Vec::new();
        }
        let mut panes = vec![Pane::new("layers", "Layers", Icon::Layers, Place::Below), Pane::new("colour", "Colour", Icon::Colour, Place::Below), Pane::new("frames", "Frames", Icon::Film, Place::Below)];
        for pane in tag::side::panes(BITM, false) {
            if pane.id == "preview" {
                panes.insert(0, Pane { size: PREVIEW_H, ..pane });
            } else {
                panes.push(pane);
            }
        }
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Right => Some("preview"),
            Place::Below => Some("layers"),
            _ => None,
        }
    }

    fn note(&self, _app: &App, id: &str) -> Option<String> {
        self.beside.note(id)
    }

    fn pane(&mut self, pane: &str, cx: &mut Cx<'_, '_>) {
        let Some(tag) = self.ready(cx).and_then(Front::tag) else { return };
        match pane {
            "layers" if self.state == State::Open => {
                let off = self.off.clone();
                let (mut open, copy, mut from) = (!self.folded, self.copy, None);
                self.layers.draw(cx, &mut self.run, off.as_deref(), |cx| from = side::draw(cx, tag, copy, &mut open, off.as_deref()));
                self.folded = !open;
                if let Some(path) = from {
                    self.bring(cx.app, &path);
                }
            }
            "preview" if self.state == State::Open => self.preview.draw(cx),
            "colour" if self.state == State::Open => {
                let off = self.off.clone();
                let (ui, room, disc) = (cx.ui, cx.room, is_disc(cx.app));
                scroll(ui, "##picture-colour", room, || self.colour.draw(cx, &mut self.hand, &mut self.run, disc, off.as_deref()));
            }
            "frames" if self.state == State::Open => {
                if let Some(to) = self.frames.pane(cx, tag, self.at) {
                    self.at = to;
                }
            }
            "layers" | "colour" | "frames" => super::parts::words_in(cx.ui, "There is no picture yet"),
            _ => {
                if let Some(entry) = cx.app.shown_tags().tag(tag).cloned() {
                    self.beside.draw(pane, cx, &entry);
                }
            }
        }
    }

    fn bars(&self, app: &App) -> Bars {
        let some = front(app, app.front_page()).and_then(Front::tag).is_some();
        Bars { tools: some, strip: some }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        if self.ready(cx).and_then(Front::tag).is_none() {
            return;
        }
        let ui = cx.ui;
        let see = ui.calc_text_size("See")[0].ceil() + 2.0 * space::ICON + tools::SEE_W + bar::NEXT + size::TOOL;
        let right = see + bar::GAP + tabs::switch_width(ui, &VIEWS);
        let open = self.state == State::Open;
        bar::ends(ui, cx.room[0], right, |end| match end {
            bar::End::Left => {
                let off = self.holds().map(str::to_owned);
                tools::options(ui, cx.app, &mut self.hand, off.as_deref());
            }
            bar::End::Right => {
                if open {
                    bar::word(ui, "See");
                    tools::sees(ui, cx.app, &mut self.see, &mut self.copy);
                    bar::next(ui);
                    let grid = Tool::new("picture-grid", Icon::Grid, "Grid", "Lines every 32 pixels. From 800% on each pixel has its own").key(Bound::None);
                    if grid.switch(self.grid).show(ui) {
                        self.grid ^= true;
                    }
                    bar::gap(ui);
                }
                match tabs::switch(ui, "picture-view", &VIEWS, self.view as usize) {
                    Some(0) => self.go(cx, View::Paint),
                    Some(1) => self.go(cx, View::Wrap),
                    Some(2) => self.go(cx, View::Make),
                    Some(_) => tag::show(cx.app, "data"),
                    None => {}
                }
            }
        });
    }

    fn strip(&mut self, cx: &mut Cx<'_, '_>) {
        let some = self.ready(cx).and_then(Front::tag).is_some();
        let off = self.holds().map(str::to_owned);
        if some && tools::strip(cx.ui, cx.app, &mut self.hand, off.as_deref()) {
            cx.show_pane("colour");
        }
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        // The keys of a tag's form are for its own fields, not for these.
        interact::panel(cx.ui, interact::Panel::Page);
        let Some(at) = self.ready(cx) else { return };
        if at == Front::Missing {
            return tag::missing(cx);
        }
        match self.state.clone() {
            State::Open => {
                if let Some(tag) = at.tag() {
                    if self.view == View::Make { self.make(cx, tag) } else { self.paint(cx, tag) }
                }
            }
            State::Loading => {
                feedback::empty(cx.ui, "picture-loading", Icon::Picture, "Reading the picture", "", None, cx.room);
                crate::perf::keep_drawing("picture");
            }
            State::Shut(why) => {
                let act = Some(("Open its fields", "Shows every field of the tag by its name"));
                if feedback::empty(cx.ui, "picture-shut", Icon::Warning, "This picture does not open here", &why, act, cx.room) {
                    tag::show(cx.app, "data");
                }
            }
        }
    }

    fn status(&self, app: &App) -> Status {
        let Some(tag) = front(app, app.front_page()).and_then(Front::tag) else { return Status::default() };
        let mut cells = tag::cells(app, tag);
        if self.state != State::Open {
            return Status { hint: String::new(), cells };
        }
        if let Some(d) = &app.pixels.doc {
            let words = format!("{} \u{d7} {}", d.width(), d.height());
            if let Some(words) = frames::said(app, tag, self.at) {
                cells.insert(0, Cell { id: "frame", words, does: "Which of the tag's pictures is in front", acts: false });
            }
            cells.insert(0, Cell { id: "size", words, does: "How large the picture is, in pixels", acts: false });
        }
        let hint = match &self.off {
            Some(why) => format!("{why}."),
            None if self.sheet.laying() => "Drag its corners to bend it, with Shift to keep its shape. Return puts it down, Escape takes it off.".to_owned(),
            None if self.view == View::Wrap => wrap::HINT.to_owned(),
            None if self.view == View::Make => make::HINT.to_owned(),
            None => self.hand.hold.face().hint.to_owned(),
        };
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "problems" => cx.app.frame.drawer = Some(frame::Drawer::Problems),
            "live" => tag::show(cx.app, "live"),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
