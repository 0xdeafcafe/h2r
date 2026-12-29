//! A picture (docs/apps/studio/design/picture.md): painted in layers over
//! the disc's own ([`sheet`], [`layers`]), with the tool in hand
//! ([`hand`], [`tools`]).

mod bring;
mod chip;
mod colour;
mod frames;
mod glows;
mod hand;
pub(super) mod import;
mod inter;
mod laid;
mod layers;
#[cfg(feature = "native")]
mod make;
#[cfg(not(feature = "native"))]
#[path = "make_off.rs"]
mod make;
mod preview;
mod see;
mod seen;
mod sheet;
mod side;
mod staged;
mod start;
pub(super) use start::kind_of;
mod stripe;
mod tools;
mod upscale;
mod who;
mod worn;
mod wrap;

use std::path::Path;
use std::sync::Arc;

use bitmap_edit::LayerId;
use dear_imgui_rs::{Key, MouseButton, Ui, sys};
use map::{FourCC, TagId};

use self::bring::For;
use self::chip::Chip;
use self::colour::Colour;
use self::frames::Frames;
use self::glows::Glows;
use self::hand::{Hand, Hold};
use self::layers::{Layers, is_disc};
use self::make::Make;
use self::preview::Preview;
use self::see::{Over, See};
use self::sheet::{How, Sheet, Within};
use self::stripe::{Bands, Pointer, Way};
use self::tools::Said;
use self::wrap::{Of, Wrap};
use super::parts::Run;
use super::tag;
#[cfg(feature = "native")]
pub(super) use self::make::sign_in;
pub(in crate::ui) use self::start::NewPicture;
use crate::app::bitmap_preview::things;
use crate::ui::picture_actions;
use crate::app::picture_material::{Material, PaintOn};
use crate::app::pixels::{Sides, View, tag_text};
use crate::app::shell::Page;
use crate::app::textures::BitmapAction;
use crate::app::{App, Doc, frame, picture_files};
use crate::ui::interact;
use crate::ui::kit::button::{Tool, fly_out};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad};
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::pane::Splitter;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{label, scroll};
use crate::ui::kit::{bar, keys, tabs};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const BITM: FourCC = FourCC(*b"bitm");
/// The Preview's height to start.
const PREVIEW_H: f32 = size::DIALOG_CAP;
const GLOWS: &str = "White glows, black does not. The colour comes from How it glows.";
/// The status while a brush is in hand on bumps.
const PRESSES: &str = "White stands out, black sinks in. X swaps the two.";
/// The least either side has of the page, across.
const SIDE_W: f32 = size::LIST_SIDE_MIN;

/// What is in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Front {
    Picture(TagId),
    /// One a package adds, by its document: no level has to be open.
    Own(usize),
    /// A tag this level has not got.
    Missing,
}

impl Front {
    fn tag(self) -> Option<TagId> {
        match self {
            Self::Picture(tag) => Some(tag),
            Self::Own(_) | Self::Missing => None,
        }
    }

    /// Whether there is a picture to work on.
    fn is_there(self) -> bool {
        self != Self::Missing
    }
}

fn front(app: &App, page: Page) -> Option<Front> {
    if let Page::Doc(doc @ Doc::SourceAsset(n)) = page {
        return app.own_picture(doc).map(|_| Front::Own(n));
    }
    if matches!(page, Page::Doc(Doc::Material(_) | Doc::Sound(_) | Doc::Asset(_)) | Page::Link(_) | Page::Scripts | Page::Cinematics | Page::Sky) {
        return None;
    }
    let (link, key) = tag::front(app)?;
    let its_own = key.group == BITM && frame::tab_of(&link.address, &link.lens) == "bitmap";
    its_own.then(|| tag::entry(app).map_or(Front::Missing, |t| Front::Picture(t.id)))
}

/// Whether the keys are the page's: a picture is in front, and no list or
/// form beside it holds the focus.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    front(app, app.front_page()).is_some() && !matches!(interact::focused(), Some(interact::Panel::Outliner | interact::Panel::TagData | interact::Panel::Library))
}

/// Whether a picture is in front, and with `to_paint` one that can be painted
/// on.
pub(in crate::ui) fn is_open(app: &App, to_paint: bool) -> bool {
    let there = front(app, app.front_page()).is_some_and(Front::is_there);
    there && if to_paint { app.pixels.takes_files() } else { app.pixels.doc.is_some() }
}

/// Asks for a picture's file, and puts it on the one in front.
pub(in crate::ui) fn bring_in(app: &mut App) {
    if let Some(path) = bring::ask(app, For::Layer) {
        put_on(app, &path);
    }
}

/// The file at `path` goes on the picture in front.
fn put_on(app: &mut App, path: &Path) {
    if !app.picture_drop(path) {
        app.error(format!("{} does not go on this picture", path.display()));
    }
}

/// Asks where the picture in front goes, and writes it there as a PNG.
pub(in crate::ui) fn write_out(app: &mut App) -> Option<BitmapAction> {
    let at = front(app, app.front_page()).filter(|f| f.is_there())?;
    bring::write_out(app, at.tag(), 0)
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
    upscale: upscale::Page,
    /// The view that is drawn, and which sides of it. The ones that are
    /// asked for are the app's.
    view: View,
    sides: Option<Sides>,
    /// How much of the page the picture has beside what wears it, when that
    /// is not half.
    share: Option<f32>,
    wrap: Wrap,
    bands: Bands,
    make: Make,
    said: Said,
    run: Run,
    see: See,
    /// What a glow is seen over, and whether `see` was turned to that.
    over: Option<Over>,
    led: bool,
    /// The material it is in, once that is read.
    made: Option<Arc<Material>>,
    /// The picture of that to have in front in its place.
    turn: Option<PaintOn>,
    glows: Glows,
    seen: seen::Cards,
    tap: Tap,
    /// Which of its copies is shown: 0 is the picture. The app has it in
    /// front, but for one that nobody paints on.
    copy: u32,
    grid: bool,
    /// What was in front, and the level it was in.
    of: Option<(Front, u64)>,
    at: LayerId,
    /// The picture `see` was chosen for, and the copy of it in front.
    led_by: Option<(Front, LayerId, u32)>,
    state: State,
    /// Why it cannot be painted.
    off: Option<String>,
    /// The Picture band is folded.
    folded: bool,
    /// Who sees it is.
    who_folded: bool,
    /// The frame files were dropped in: the brush in the strip takes them
    /// before the page does.
    dropped: Option<usize>,
    /// Its changes, its links and its history, as every tag has them.
    beside: tag::side::Panes,
    /// A name that is being typed.
    named: Option<crate::ui::kit::rename::Draft<(Doc, String)>>,
    ready: Option<(usize, Front)>,
}

/// The room the choices of a stroke want on the bar before it says "See".
const STROKE_ROOM: f32 = size::DIALOG_REPORT;
/// The views as [`View::ALL`] has them, the tag's fields and the local pack.
const VIEWS: [(&str, &str); 5] = [
    ("Paint", "The picture, to paint on"),
    ("Wrap", "How what wears it lies on it, face by face"),
    ("Make", "Has pictures made from words, or from a picture of your own"),
    ("Form", "Every field of the tag, by its name"),
    ("Upscale", "Compare the original and the larger copy"),
];

/// As [`Sides::ALL`] has them.
const SIDES: [(&str, &str); 3] = [
    ("Flat", "The picture alone. Tab goes to the next of the three"),
    ("Both", "The picture, and what wears it beside it. Paint on either"),
    ("Model", "What wears it alone"),
];

/// Whether Tab was pressed while the pointer is on part `id`, which has the
/// key for as long: elsewhere it goes to the next part of the window.
fn tabbed(ui: &Ui, id: u32) -> bool {
    let io = ui.io();
    if io.key_ctrl() || io.key_super() || io.want_text_input() {
        return false;
    }
    // Else the kit begins to steer by it and sends it again.
    keys::hold_tab();
    // SAFETY: names the key's owner on the UI thread's context.
    unsafe { sys::igSetKeyOwner(Key::Tab as sys::ImGuiKey, id, 0) };
    ui.is_key_pressed_with_repeat(Key::Tab, false)
}

/// Space pressed and let go at once, which holding it to drag is not.
#[derive(Default)]
struct Tap(Option<f64>);

impl Tap {
    /// How long it is held at most, in seconds.
    const LONG: f64 = 0.3;

    /// Whether it was in this frame.
    fn made(&mut self, ui: &Ui, free: bool) -> bool {
        let used = MouseButton::Left;
        if !free || ui.is_mouse_down(used) || ui.io().mouse_wheel() != 0.0 {
            self.0 = None;
            return false;
        }
        if ui.is_key_pressed_with_repeat(Key::Space, false) {
            self.0 = Some(ui.time());
        }
        if ui.is_key_down(Key::Space) {
            return false;
        }
        self.0.take().is_some_and(|since| ui.time() - since <= Self::LONG)
    }
}

impl Picture {
    /// What is in front, made ready once a frame before any part draws.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) -> Option<Front> {
        let frame = cx.ui.frame_count();
        if let Some(on) = self.turn.take_if(|_| self.ready.is_none_or(|(f, _)| f != frame))
            && let Err(why) = cx.app.picture_paint_on(on)
        {
            cx.app.info(why);
        }
        let at = front(cx.app, cx.page)?;
        if self.ready == Some((frame, at)) {
            return Some(at);
        }
        self.ready = Some((frame, at));
        if !at.is_there() {
            return Some(at);
        }
        if let Some(entry) = at.tag().and_then(|tag| cx.app.shown_tags().tag(tag).cloned()) {
            cx.studio.tags.begin(cx.app, &entry);
            cx.studio.tags.panel.follow_level(cx.app, entry.id);
            self.beside.sync(cx, &entry);
        }
        let of = (at, cx.app.picture_world());
        if self.of != Some(of) {
            self.of = Some(of);
            self.at = LayerId::default();
            self.frames.other(cx);
        }
        if cx.app.upscale_showing().is_some() && cx.app.front_tag_doc() == at.tag() {
            self.at = cx.app.pixels.at;
        }
        if let Some(tag) = at.tag() {
            self.at = self.frames.follow(cx.app, tag, self.at);
        }
        if cx.app.pixels.make_from.is_some() {
            cx.app.upscale_view(None, 0.5);
        }
        if let Some(make) = &cx.app.pixels.make_from {
            self.at = make.at.unwrap_or(self.at);
            cx.app.pixels.page.view = View::Make;
        }
        let page = &mut cx.app.pixels.page;
        page.draws();
        let (view, look, sides) = (page.view, page.look, page.sides());
        if (self.view, self.sides) != (view, Some(sides)) {
            self.wrap.leave(cx);
            self.bands.leave(&mut self.run);
            if sides == Sides::Model {
                self.sheet.leave(cx.app);
            }
            (self.view, self.sides) = (view, Some(sides));
        }
        self.wrap.plain = view == View::Paint;
        self.wrap.shows(look);
        self.state = self.open(cx.app, at);
        if self.state == State::Open {
            self.which_copy(cx.app, at);
        }
        let seen = (at, self.at, cx.app.pixels.copy);
        if self.state == State::Open && self.led_by != Some(seen) {
            let was = self.led_by.replace(seen);
            let other = was.is_none_or(|(a, b, _)| (a, b) != (at, self.at));
            if seen.2 > 0 || was.is_some_and(|s| s.2 > 0) {
                // A place on one copy is another place on the next.
                self.hand.from = None;
            }
            self.wrap.leave(cx);
            self.bands.leave(&mut self.run);
            self.sheet.other(cx.app);
            self.run.dragged(true);
            self.layers.other();
            self.colour = Colour::default();
            Layers::forget(cx);
            if other {
                if let Some(why) = cx.app.picture_unseen_paint() {
                    cx.app.info(why);
                }
                self.see = tools::first_see(cx.app);
                (self.over, self.led) = (None, false);
                // The ways along one thing and its parts are not another's.
                (self.hand.banding.along, self.hand.banding.skips) = (None, Vec::new());
            }
        }
        self.read_material(cx.app, at);
        self.off = self.why_not(cx.app, at);
        if cx.app.upscale_showing().is_some() {
            self.off = Some("Go to Paint to make changes".into());
        } else {
            self.upscale.leave(cx);
        }
        if self.state == State::Open && self.off.is_none() {
            cx.app.pixels.take_files();
        } else {
            cx.app.pixels.dropped.clear();
        }
        if let Some(path) = bring::came(cx.app, For::Layer) {
            put_on(cx.app, &path);
        }
        tools::take_picked(cx.app, &mut self.hand);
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

    /// Reads the material it is in, and turns a glow to what that is seen
    /// over, once: what else is chosen of it after that stays.
    fn read_material(&mut self, app: &mut App, at: Front) {
        self.made = None;
        if self.state == State::Open && at.tag().is_some() {
            match app.picture_material() {
                Some(got) => self.made = got.ok(),
                None => crate::perf::keep_drawing("picture-material"),
            }
        }
        let on = self.made.as_deref().and_then(|m| m.on);
        let bumps = app.pixels.doc.as_ref().is_some_and(|d| d.picture().has_reliefs());
        self.hand.paints_greys(bumps || on == Some(PaintOn::Glow));
        let was = self.over.take();
        if let Some(made) = self.made.as_deref().filter(|m| m.on == Some(PaintOn::Glow)) {
            self.over = Over::of(app, made, was);
        }
        let there = self.over.as_ref().is_some_and(Over::is_there);
        if there && !self.led {
            self.led = true;
            if self.see == See::Colour {
                self.see = See::Over;
            }
        } else if !there && self.see == See::Over {
            (self.see, self.led) = (See::Colour, false);
        }
    }

    fn go(&mut self, cx: &mut Cx<'_, '_>, view: View) {
        self.wrap.leave(cx);
        self.view = view;
        cx.app.pixels.page.view = view;
    }

    /// Has the picture's document in front.
    fn open(&self, app: &mut App, at: Front) -> State {
        let tag = match at {
            Front::Picture(tag) => tag,
            Front::Own(n) => return app.own_picture_show(Doc::SourceAsset(n)).map_or_else(State::Shut, |()| State::Open),
            Front::Missing => return State::Loading,
        };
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

    /// Has the copy that was asked for in front. Another picture has the one
    /// it had, and one that somebody else chose is shown.
    fn which_copy(&mut self, app: &mut App, at: Front) {
        let now = app.pixels.copy;
        if self.led_by != Some((at, self.at, now)) {
            self.copy = now;
        } else if self.copy != now
            && app.picture_copies_stay().is_none()
            && let Err(why) = app.picture_copy_show(self.copy)
        {
            app.info(why);
            self.copy = now;
        }
    }

    /// The copy that is shown and is not in front: it is made from what is.
    fn only_seen(&self, app: &App) -> u32 {
        if app.pixels.copy == self.copy { 0 } else { self.copy }
    }

    /// What holds the tools back.
    fn why_not(&self, app: &App, at: Front) -> Option<String> {
        if self.state != State::Open {
            return Some("There is no picture to work on yet".to_owned());
        }
        if let Some(why) = at.tag().and_then(|tag| side::locked(app, tag)) {
            return Some(why);
        }
        if let Some(why) = app.picture_copy_why(app.pixels.copy) {
            return Some(why.to_owned());
        }
        (self.only_seen(app) > 0).then(|| app.picture_copies_stay().unwrap_or_else(|| "This is a smaller copy. Paint on the full size".to_owned()))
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
        let elsewhere = match self.view {
            View::Make => Some("Go back to Paint to use it"),
            View::Wrap | View::Paint => self.wrap.holds(),
        };
        self.off.as_deref().or(elsewhere)
    }

    /// The pictures that are made, over the page. The one that is chosen
    /// goes on the picture.
    fn make(&mut self, cx: &mut Cx<'_, '_>, at: Front) {
        let Some((name, clip)) = self.make.draw(cx, cx.room, (at, self.at), self.off.as_deref()) else { return };
        self.go(cx, View::Paint);
        if let Err(why) = self.sheet.lay(cx.app, &self.hand, &name, &clip, None, &mut self.run) {
            cx.app.error(why);
        }
    }

    /// The sides that are drawn. What was put on and is not down yet is on
    /// the picture, so that is in sight for as long.
    fn sides(&self, app: &App) -> Sides {
        match app.pixels.page.sides() {
            Sides::Model if self.sheet.laying() => Sides::Both,
            sides => sides,
        }
    }

    /// The picture over the page and what wears it beside it, with the tool
    /// in hand at work on them, under the row of all of them when there are
    /// many.
    fn paint(&mut self, cx: &mut Cx<'_, '_>, at: Front) {
        let ui = cx.ui;
        let tag = at.tag();
        let mut page = Dock::new(ui, Area::here(ui, cx.room));
        let many = tag.filter(|tag| cx.app.textures.open.get(tag).is_some_and(|o| frames::all(o).len() > 1));
        if let Some(tag) = many {
            page.top(frames::ROW, |bar| {
                if let Some(to) = self.frames.row(cx, tag, self.at, bar.width()) {
                    self.at = to;
                }
            });
        }
        let area = page.rest();
        if area.is_empty() { return; }
        let room = area.size();
        if let Some((model, line)) = cx.app.upscale_showing() {
            area.draw(ui, |area| self.upscale.draw(cx, area, model, line));
            return;
        }
        if self.dropped.is_some_and(|f| f < ui.frame_count()) {
            for path in std::mem::take(&mut cx.app.pixels.dropped) {
                self.bring(cx.app, &path);
            }
        }
        let sides = self.sides(cx.app);
        let stripes = self.hand.hold == Hold::Stripe;
        let held = cx.app.pixels.one_piece && self.hand.hold.strokes();
        if (stripes || held) && sides == Sides::Flat {
            self.wrap.wears(cx);
        }
        self.bands.follow(cx.app, &mut self.hand, &mut self.run, self.wrap.skin());
        let mut how = How {
            see: self.see,
            over: self.over.as_ref(),
            copy: self.only_seen(cx.app),
            around: self.hand.across.repeat,
            grid: self.grid,
            mask: self.layers.mask,
            disc: is_disc(cx.app),
            cut: tag.and_then(|tag| self.frames.cut(cx.app, tag, self.at)),
            lies: &[],
            picks: self.wrap.picks(),
            within: if held { self.wrap.within() } else { Within::Anywhere },
            off: self.off.as_deref().or(self.wrap.holds()),
        };
        if !self.sheet.busy() && !self.bands.busy() {
            let channel = self.made.as_deref().and_then(|m| tools::paint_on_key(cx, m));
            if let Some(on) = channel && self.made.as_deref().and_then(|m| m.on) != Some(on) {
                self.turn = Some(on);
            }
            // With the pointer on the thing the first numbers are the ways it
            // is seen; everywhere else they are the brush's flow.
            let on = cx.focused && self.wrap.under.is_some() && cx.app.bitmap_has_ways();
            match on.then(|| seen::key(cx)).flatten() {
                Some(way) => seen::show(cx.app, way),
                None if channel.is_some() => {}
                None => tools::keys(cx, &mut self.hand, &mut self.sheet, &mut self.bands, &how, &mut self.run),
            }
        }
        let free = cx.focused && super::model::free(ui) && !ui.is_any_item_active();
        if self.tap.made(ui, free) && self.wrap.swing().is_some() {
            let clock = &mut cx.app.object_clock;
            clock.run(!clock.runs());
        }
        let mut flat_area = area;
        if sides != Sides::Flat {
            let wide = room[0] - size::PANE_GAP;
            let half = (wide * 0.5).floor().max(1.0);
            let ends = [SIDE_W.min(half), (wide - SIDE_W).max(half)];
            let flat = if sides == Sides::Both { self.share.map_or(half, |s| (wide * s).round()).clamp(ends[0], ends[1]) } else { 0.0 };
            let mut split = Dock::new(ui, area);
            let mut divider = None;
            if sides == Sides::Both {
                flat_area = split.cut(Edge::Left, Len::Is(flat));
                divider = Some(split.cut(Edge::Left, Len::Is(size::PANE_GAP)));
            }
            split.fill(|model| self.wrap.draw(cx, model.size(), &mut self.hand, &self.sheet, &self.bands, &how));
            if let Some(divider) = divider {
                let mut to = flat;
                divider.draw(ui, |bar| {
                    let splitter = Splitter { id: "picture-sides-bar", upright: true, length: bar.height(), after: false, usual: &[half], ends };
                    if splitter.show(ui, &mut to) {
                        self.share = (to != half).then_some(to / wide.max(1.0));
                    }
                });
            }
        }
        let on_thing = self.wrap.under.filter(|_| sides != Sides::Flat);
        if sides == Sides::Model {
            if stripes {
                self.stripe(cx, None);
            }
            tools::at_pointer(ui, cx.app, &mut self.hand);
            if on_thing.is_some_and(|id| tabbed(ui, id)) {
                cx.app.pixels.page.show(sides.next());
            }
            return;
        }
        // The row over the picture: how it lies in Wrap when it is alone, and
        // what it is beside what wears it.
        let mut picture = Dock::new(ui, flat_area);
        match (self.view, sides) {
            (View::Wrap, Sides::Flat) => {
                picture.top(size::PANE_TOOLS, |bar| self.wrap.alone(cx, bar.width(), &self.sheet));
            }
            (View::Paint, Sides::Both) => {
                picture.top(size::PANE_TOOLS, |bar| head(cx, bar.width(), self.made.as_deref(), self.see));
            }
            _ => {}
        }
        if let Some(at) = self.wrap.go.take() {
            self.sheet.view.go(at);
        }
        self.wrap.other = self.seen.lit();
        let lies = self.wrap.lies(cx, &self.hand);
        let bands = self.bands.on_picture();
        let mut marks = lies.marks();
        marks.extend(bands.marks());
        how.lies = &marks;
        let surface = picture.rest();
        let Some(hit) = surface.draw(ui, |canvas| self.sheet.draw(cx, canvas.size(), &mut self.hand, &how, &mut self.run)) else { return };
        if hit.touch.asks_menu(ui) && how.off.is_none() {
            tools::ask_menu(ui);
        }
        if how.picks && hit.touch.clicked && !hit.moving && !self.sheet.laying() {
            self.wrap.pick(hit.at);
        }
        if stripes {
            let off = how.off.map(str::to_owned);
            let at = self.sheet.pointer();
            let (down, held) = (hit.touch.pressed && !hit.moving && at.is_some(), hit.touch.held && !hit.moving);
            if let (true, Some(why)) = (down, off) {
                cx.app.info(why);
            } else {
                let met = self.wrap.skin().zip(at.filter(|_| down)).and_then(|(s, at)| s.place(&s.map.hit_at(at)?));
                self.stripe(cx, Some(Pointer { at: hit.at, met, point: 1.0 / hit.lies.zoom.max(1e-3), down, held }));
            }
        }
        tools::at_pointer(ui, cx.app, &mut self.hand);
        let mut status_area = surface;
        if let Some((words, faces)) = self.bands.said() {
            let does = "Every piece of the picture that it meets. It is as wide on each as on the model. Outlines them on both sides";
            let chip = Chip { id: "picture-stripe-is", words: &words, more: "cut and turned to fit each", does };
            let on = chip.show(ui, surface);
            self.wrap.outline(Of::Stripe, on.then_some(faces));
            status_area = surface.pad(Pad { bottom: size::TOOL + space::ICON, ..Pad::default() });
        } else {
            self.wrap.outline(Of::Stripe, None);
        }
        self.sheet.glass(ui, cx.app, status_area);
        let on = on_thing.or(hit.touch.hovered.then_some(hit.touch.id));
        if on.is_some_and(|id| tabbed(ui, id)) && !self.sheet.busy() {
            cx.app.pixels.page.show(sides.next());
        }
        if let Some((tag, to)) = tag.zip(self.sheet.cut.take()) {
            cx.actions.extend(self.frames.cut_to(cx.app, tag, self.at, to));
        }
    }
}

impl Picture {
    /// The stripe tool at work with the pointer on the thing, or else as
    /// `on_picture` has it.
    fn stripe(&mut self, cx: &mut Cx<'_, '_>, on_picture: Option<Pointer>) {
        let Some(skin) = self.wrap.skin().cloned() else {
            if on_picture.is_some_and(|p| p.down) {
                cx.app.info("What wears it is still being laid out");
            }
            return self.bands.leave(&mut self.run);
        };
        let on_thing = self.wrap.band.take().filter(|(p, _)| p.down || p.held);
        let (pointer, way) = on_thing.unwrap_or((on_picture.unwrap_or_default(), Way::Picture));
        self.bands.work(cx.ui, cx.app, &mut self.hand, &mut self.run, &skin, &pointer, &way);
    }
}

/// The row over the picture beside what wears it: what it is to the material
/// it is in, when that has more to paint.
fn head(cx: &Cx<'_, '_>, width: f32, made: Option<&Material>, see: See) {
    let ui = cx.ui;
    let mut size = cx.app.pixels.canvas().map_or_else(String::new, |c| format!("{} by {}", c.width(), c.height()));
    if see == See::Over {
        size.push_str(", over the colour, dimmed");
    }
    let words = match made.filter(|m| m.paints().len() > 1).and_then(|m| m.on) {
        Some(PaintOn::Colour) => "The colour",
        Some(PaintOn::Glow) => "The glow",
        Some(PaintOn::Bumps) => "The bumps",
        None => "The picture",
    };
    bar::pane_tools(ui, width, 0.0, |end| {
        if end == bar::End::Left {
            bar::word(ui, words);
            bar::said(ui, &size);
        }
    });
}

/// How many layers of the user's each picture of `made` has, the one in
/// front first. Nothing while no other of them has any.
fn painted(app: &App, made: &Material) -> Option<String> {
    let mut each: Vec<(PaintOn, usize)> = made
        .paints()
        .into_iter()
        .filter_map(|on| {
            let sheet = made.picture(on)?;
            let path = sheet.path.as_deref()?;
            Some((on, app.picture_layers(&tag_text(path), sheet.image))).filter(|(_, n)| *n > 0)
        })
        .collect();
    each.sort_by_key(|(on, _)| made.on != Some(*on));
    if !each.iter().any(|(on, _)| made.on != Some(*on)) {
        return None;
    }
    let mut parts = each.into_iter();
    let (on, n) = parts.next()?;
    let first = format!("{} of yours on {}", frame::plural(n, "layer", "layers"), on.label());
    Some(parts.fold(first, |all, (on, n)| format!("{all}, {n} on {}", on.label())))
}

/// A tag's cells, with how much of the paint is on its way to the game in the
/// place of how the game takes edits.
fn sent_cells(app: &App, mut cells: Vec<Cell>) -> Vec<Cell> {
    if let (Some(left), Some(live)) = (app.picture_sending(), cells.iter_mut().find(|c| c.id == "live")) {
        live.words = format!("Sending {} to the game", side::bytes(left));
        live.does = "The paint goes in parts, and the game shows each as it comes. One undo still takes the whole stroke back";
    }
    cells
}

/// Where a package's own picture is kept, and when the game has it.
fn own_cells(app: &App, n: usize) -> Vec<Cell> {
    let own = app.own_picture(Doc::SourceAsset(n));
    let kept = own.map(|own| Cell { id: "kept", words: format!("In {}", own.package), does: "The package that adds it", acts: false });
    let game = Cell { id: "built", words: "In the game once it is built".to_owned(), does: "A picture a package adds is in a level that is built with the package", acts: false };
    kept.into_iter().chain([game]).collect()
}

impl Picture {
    fn upscale_tools(&mut self, cx: &mut Cx<'_, '_>, model: bool, line: f32) {
        let ui = cx.ui;
        let choices = upscale::Page::choices_width(cx, model);
        let at_right = choices > 0.0 && cx.room[0] >= size::LEFT.0 + choices + size::TOOL;
        let width = size::TOOL + if at_right { choices + bar::next_width() } else { 0.0 };
        let mut to = None;
        bar::tools(ui, "picture-more", cx.room[0], width, |end, _| match end {
            bar::End::Left => {
                self.upscale.tools(cx, model, line);
                if !at_right && choices > 0.0 {
                    bar::gap(ui);
                    self.upscale.choices(cx, model);
                }
            }
            bar::End::Right => {
                if at_right {
                    self.upscale.choices(cx, model);
                    bar::next(ui);
                }
                let id = "picture-upscale-views";
                let open = Tool::new(id, Icon::Down, "Picture view", "Show the other views of this picture").show(ui);
                fly_out(ui, id, open, || {
                    for (n, &(name, does)) in VIEWS.iter().enumerate() {
                        let item = label(name, &format!("picture-view-{n}"));
                        if MenuRow::from_label(&item).does(does).radio(n == VIEWS.len() - 1).show(ui) {
                            to = Some(n);
                        }
                    }
                });
            }
        });
        if let Some(to) = to.filter(|&n| n < VIEWS.len() - 1) {
            cx.app.upscale_view(None, 0.5);
            match View::ALL.get(to) {
                Some(&view) => self.go(cx, view),
                None => tag::show(cx.app, "data"),
            }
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
        let at = front(app, app.front_page());
        if !at.is_some_and(Front::is_there) {
            return Vec::new();
        }
        if let Some((model, _)) = app.upscale_showing() {
            if !app.upscale.desktop() { return Vec::new(); }
            let mut panes = vec![Pane::new("upscale-queue", "Queue", Icon::Picture, Place::Right).size(size::UPSCALE_PANE)];
            panes.push(Pane::new("upscale-properties", "Properties", Icon::Settings, Place::Right));
            if model {
                panes.push(Pane::new("preview", "Preview", Icon::Show, Place::Below).size(PREVIEW_H));
            }
            return panes;
        }
        if at.and_then(Front::tag).is_none() {
            return vec![
                Pane::new("preview", "Preview", Icon::Show, Place::Right),
                Pane::new("layers", "Layers", Icon::Layers, Place::Below),
                Pane::new("colour", "Colour", Icon::Colour, Place::Below),
            ];
        }
        let mut panes = vec![Pane::new("layers", "Layers", Icon::Layers, Place::Below), Pane::new("colour", "Colour", Icon::Colour, Place::Below), Pane::new("frames", "Frames", Icon::Film, Place::Below)];
        for pane in tag::side::panes(BITM, false) {
            if pane.id == "preview" {
                panes.insert(0, pane);
            } else {
                panes.push(pane);
            }
        }
        // What one surface of the level alone wears is seen where it is.
        if app.bitmap_has_ways() || app.bitmap_users_there().is_some_and(|users| things(users).len() > 1) {
            panes.push(Pane::new("seen", "Everywhere it is seen", Icon::Show, Place::Foot));
        }
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Right => Some("preview"),
            Place::Below => Some("layers"),
            Place::Foot => Some("seen"),
            _ => None,
        }
    }

    fn note(&self, _app: &App, id: &str) -> Option<String> {
        self.beside.note(id)
    }

    fn pane(&mut self, pane: &str, cx: &mut Cx<'_, '_>) {
        let Some(at) = self.ready(cx).filter(|at| at.is_there()) else { return };
        match pane {
            "upscale-queue" => self.upscale.queue(cx),
            "upscale-properties" if self.state == State::Open => {
                let off = self.off.clone();
                let (mut open, copy) = (!self.folded, self.only_seen(cx.app));
                let from = side::draw(cx, at, copy, &mut open, &mut self.named, off.as_deref());
                self.folded = !open;
                if let Some(path) = from {
                    self.bring(cx.app, &path);
                }
            }
            "layers" if self.state == State::Open => {
                let off = self.off.clone();
                let (mut open, copy, mut from) = (!self.folded, self.only_seen(cx.app), None);
                let mut who = !self.who_folded;
                let made = self.made.clone();
                self.layers.draw(cx, &mut self.run, off.as_deref(), |cx, run| {
                    from = side::draw(cx, at, copy, &mut open, &mut self.named, off.as_deref());
                    self.bands.fields(cx.ui, cx.app, run, off.as_deref());
                    if let Some(made) = &made {
                        self.turn = self.glows.draw(cx, run, made).or(self.turn);
                    }
                    who::draw(cx.ui, cx.app, &mut who);
                });
                (self.folded, self.who_folded) = (!open, !who);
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
                if let Some(to) = at.tag().and_then(|tag| self.frames.pane(cx, tag, self.at)) {
                    self.at = to;
                }
            }
            "seen" if self.state == State::Open => {
                let made = self.made.clone().filter(|m| m.on == Some(PaintOn::Glow));
                self.seen.draw(cx, made.as_deref().and_then(|m| m.glow.as_ref()));
            }
            "layers" | "colour" | "frames" | "seen" | "upscale-properties" => super::parts::words_in(cx.ui, "There is no picture yet"),
            _ => {
                if let Some(entry) = at.tag().and_then(|tag| cx.app.shown_tags().tag(tag).cloned()) {
                    self.beside.draw(pane, cx, &entry);
                }
            }
        }
    }

    fn bars(&self, app: &App) -> Bars {
        let some = front(app, app.front_page()).is_some_and(Front::is_there);
        Bars { tools: some, strip: some && app.upscale_showing().is_none() }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(at) = self.ready(cx).filter(|at| at.is_there()) else { return };
        // Only a level's tag has fields to show.
        let views = &VIEWS[..if at.tag().is_some() { VIEWS.len() } else { View::ALL.len() }];
        let target = match at {
            Front::Picture(id) => cx.app.shown_tags().tag(id).map(|t| picture_actions::bitmap(&t.name, self.at.image as usize, None)),
            Front::Own(n) => cx.app.own_picture(Doc::SourceAsset(n)).map(|own| {
                picture_actions::bitmap(own.tag.trim_start_matches("bitm:"), 0, Some(&own.package))
            }),
            Front::Missing => None,
        };
        let ui = cx.ui;
        let see_word = ui.calc_text_size("See")[0].ceil() + 2.0 * space::ICON;
        let see = tools::SEE_W + bar::next_width() + size::TOOL;
        let open = self.state == State::Open;
        if let Some((model, line)) = cx.app.upscale_showing().filter(|_| open && at.tag().is_some()) {
            self.upscale_tools(cx, model, line);
            return;
        }
        let two = open && self.view != View::Make;
        let sides = if two { tabs::switch_width(ui, &SIDES) + bar::gap_width() } else { 0.0 };
        let right = tabs::switch_width(ui, views) + see + bar::gap_width() + sides;
        // The brush's own choices come before a word its field's tooltip says too.
        let worded = open && cx.room[0] - right - see_word > STROKE_ROOM;
        let right = right + if worded { see_word } else { 0.0 };
        bar::tools(ui, "picture-more", cx.room[0], right, |end, room| match end {
            bar::End::Left => {
                let mut used = 0.0;
                if two && let Some(made) = &self.made {
                    let (to, width) = tools::paint_on(ui, made);
                    self.turn = to.or(self.turn);
                    used = width;
                }
                let off = self.holds().map(str::to_owned);
                let press = self.made.as_deref().and_then(Material::presses).map(Result::err);
                let press = press.filter(|_| cx.app.pixels.copy == 0);
                let room = room - used;
                let glow = self.made.as_deref().is_some_and(|m| m.on == Some(PaintOn::Glow));
                tools::options(ui, cx.app, &mut self.hand, press, glow, off.as_deref(), room);
                if let Some(target) = &target {
                    bar::gap(ui);
                    picture_actions::tool(ui, "picture-maker", size::TOOL, target, cx.actions);
                }
            }
            bar::End::Right => {
                if open {
                    if worded {
                        bar::word(ui, "See");
                    }
                    let over = self.over.as_ref().is_some_and(Over::is_there);
                    tools::sees(ui, cx.app, &mut self.see, over, &mut self.copy);
                    bar::next(ui);
                    let grid = Tool::new("picture-grid", Icon::Grid, "Grid", "Lines every 32 pixels. From 800% on each pixel has its own").key(Bound::None);
                    if grid.switch(self.grid).show(ui) {
                        self.grid ^= true;
                    }
                    bar::gap(ui);
                }
                if two {
                    if let Some(to) = tabs::switch(ui, "picture-sides", &SIDES, self.sides(cx.app) as usize) {
                        cx.app.pixels.page.show(Sides::ALL[to]);
                    }
                    bar::gap(ui);
                }
                if let Some(to) = tabs::switch(ui, "picture-view", views, self.view as usize) {
                    if to == VIEWS.len() - 1 {
                        self.wrap.leave(cx);
                        self.sheet.leave(cx.app);
                        self.bands.leave(&mut self.run);
                        cx.app.upscale_view(Some(false), 1.0 / 3.0);
                    } else {
                        cx.app.upscale_view(None, 0.5);
                        match View::ALL.get(to) {
                            Some(&view) => self.go(cx, view),
                            None => tag::show(cx.app, "data"),
                        }
                    }
                }
            }
        });
    }

    fn strip(&mut self, cx: &mut Cx<'_, '_>) {
        let some = self.ready(cx).is_some_and(Front::is_there);
        let off = self.holds().map(str::to_owned);
        if some && tools::strip(cx.ui, cx.app, &mut self.hand, self.made.as_deref(), off.as_deref()) {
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
            State::Open if self.view == View::Make && cx.app.upscale_showing().is_none() => self.make(cx, at),
            State::Open => self.paint(cx, at),
            State::Loading => {
                feedback::empty(cx.ui, "picture-loading", Icon::Picture, "Reading the picture", "", None, cx.room);
                crate::perf::keep_drawing("picture");
            }
            State::Shut(why) if at.tag().is_none() => {
                feedback::empty(cx.ui, "picture-shut", Icon::Warning, "This picture does not open", &why, None, cx.room);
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
        let mut cells = match front(app, app.front_page()) {
            Some(Front::Picture(tag)) => sent_cells(app, tag::cells(app, tag)),
            Some(Front::Own(n)) => own_cells(app, n),
            _ => return Status::default(),
        };
        if self.state != State::Open {
            return Status { hint: String::new(), cells };
        }
        if let Some((model, _)) = app.upscale_showing() {
            let hint = if model { "Choose and turn the model in Preview. Tab to a divider and use the arrow keys." }
                else { "Drag either line to compare sizes. Move the pointer to inspect the same detail in all three." };
            return Status { hint: hint.into(), cells };
        }
        if let Some(d) = &app.pixels.doc {
            // The size it is written in, which may not be the one it is painted at.
            let [w, h] = app.picture_saved_size().unwrap_or([d.width(), d.height()]);
            let words = format!("{w} \u{d7} {h}");
            let tag = front(app, app.front_page()).and_then(Front::tag);
            if let Some(words) = tag.and_then(|tag| frames::said(app, tag, self.at)) {
                cells.insert(0, Cell { id: "frame", words, does: "Which of the tag's pictures is in front", acts: false });
            }
            cells.insert(0, Cell { id: "size", words, does: "How large the picture is in the game, in pixels", acts: false });
            if self.copy > 0 {
                let words = format!("Copy {} of {}", self.copy + 1, app.picture_copies());
                cells.insert(0, Cell { id: "copy", words, does: "Which of its smaller copies is in front. The game draws them from farther away", acts: false });
            }
        }
        let made = self.made.as_deref();
        if let Some(words) = made.and_then(|m| painted(app, m)).or_else(|| {
            let count = app.pixels.doc.as_ref()?.layers().len().saturating_sub(1);
            (count > 0).then(|| format!("{} of yours", frame::plural(count, "layer", "layers")))
        }) {
            cells.insert(0, Cell { id: "painted", words, does: "How much of yours is on each picture of the material it is in", acts: false });
        }
        let glows = made.is_some_and(|m| m.on == Some(PaintOn::Glow)) && self.hand.hold.strokes();
        let bumps = app.pixels.doc.as_ref().is_some_and(|d| d.picture().has_reliefs());
        let presses = bumps && self.hand.hold.strokes() && !self.hand.hold.copies();
        let hint = match &self.off {
            Some(why) => format!("{why}."),
            None if self.sheet.laying() => "Drag its corners to bend it, with Shift to keep its shape. Return puts it down, Escape takes it off.".to_owned(),
            None if self.view == View::Wrap => self.wrap.hint().to_owned(),
            None if self.view == View::Make => make::HINT.to_owned(),
            None if glows => GLOWS.to_owned(),
            None if presses => PRESSES.to_owned(),
            None if self.sides(app) == Sides::Model => self.wrap.hint().to_owned(),
            None if self.sides(app) == Sides::Both && self.hand.hold == Hold::Stripe =>
                "Drag a band along the model, or its edge to make it wider. Both sides show it as you go.".to_owned(),
            None if self.sides(app) == Sides::Both && self.hand.hold == Hold::Brush =>
                "Paint on the picture or on the model. Both show it.".to_owned(),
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
