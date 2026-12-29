//! A tag open as a document (docs/apps/studio/design/tags.md): its bar
//! ([`bar`], [`path`]), its form ([`form`]) and what its search found
//! ([`find`]), with its preview, its changes, its links and its history in
//! the panes beside it ([`side`]). The switch in the bar goes to its bytes
//! ([`bytes`]) and to the tag's other views ([`views`]), and back.

pub(in crate::ui::screens) mod bar;
#[cfg(not(feature = "native"))]
mod browser;
#[cfg(not(feature = "native"))]
mod page_trial;
mod bytes;
pub(in crate::ui) mod changes;
mod copy_to;
pub(in crate::ui) mod find;
mod form;
mod history;
pub(in crate::ui) mod jump;
mod levels;
mod links;
pub(in crate::ui) mod path;
mod preview;
pub(in crate::ui) mod reach;
mod shape;
pub(in crate::ui) mod side;
mod ground;
pub(in crate::ui) mod steer;
mod trial_tools;
/// The browser build shows the globals as their fields.
#[cfg(feature = "native")]
mod values;
#[cfg(feature = "native")]
pub(super) mod try_it;
#[cfg(feature = "native")]
mod views;

#[cfg(not(feature = "native"))]
pub(super) use browser::try_it;
pub(super) use form::missing;

use map::TagId;
use tags::repo::TagKey;

use crate::app::App;
use crate::app::frame::{self, Link};
use crate::app::graph::Address;
#[cfg(feature = "native")]
use crate::app::live::Target;
use crate::app::shell::Page;
use crate::app::tag_doc::TagEntry;
use crate::app::{Doc, tag_api};
use crate::fields::{self, rich};
#[cfg(feature = "native")]
use crate::play::issues::Kind;
use crate::ui::shell::{Bars, Cell, Cx, NOT_BESIDE, Pane, Place, Screen, Status};

/// What the document shows of the tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Form,
    /// The globals by what each value does.
    #[cfg(feature = "native")]
    Values,
    /// The editor of the tag's kind, for a kind with no screen of its own.
    Kind,
    /// How a weapon is held in a headset.
    Grips,
    Bytes,
    /// What the running game holds of the tag.
    Live,
}

impl View {
    /// Its name, which is the lens of the tag's link that shows it, but for
    /// [`View::Kind`]'s ([`KindTab::lens`]).
    fn id(self) -> &'static str {
        match self {
            View::Form => "data",
            #[cfg(feature = "native")]
            View::Values => "primary",
            View::Kind => "kind",
            View::Grips => "vr",
            View::Bytes => "bytes",
            View::Live => "live",
        }
    }
}

#[derive(Default)]
pub(in crate::ui) struct Tag {
    /// What the row the keys are on is, and how it is typed.
    help: String,
    panes: side::Panes,
    bytes: bytes::Bytes,
    /// A curve is open beside the form, and its pane was brought in front.
    curve: bool,
    curve_shown: bool,
    /// The frame and the tag last made ready.
    ready: Option<(usize, TagId)>,
    /// The view the frame began on. The bar over the page is drawn first, and
    /// a press there shows another from the next frame on, which may be another
    /// screen's.
    began: Option<View>,
    #[cfg(feature = "native")]
    values: values::Values,
    #[cfg(feature = "native")]
    areas: values::tree::Tree,
    /// The globals are in front: their areas stand at the left.
    globals: bool,
}

impl Tag {
    /// The tag in front, its own view back in place (its search, its open
    /// lists, its scroll) before any part of the screen draws.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) -> Option<TagEntry> {
        let t = entry(cx.app)?.clone();
        let frame = cx.ui.frame_count();
        if self.ready == Some((frame, t.id)) {
            return Some(t);
        }
        let st = &mut cx.studio.tags;
        self.ready = Some((frame, t.id));
        self.globals = by_value(cx.app);
        st.begin(cx.app, &t);
        // The editor of the kind follows the page.
        let kind = frame::kind_tab(t.group).filter(|_| view_of(cx.app) == Some(View::Kind));
        let tab = kind.and_then(|k| k.rich).unwrap_or(rich::DATA_TAB);
        if cx.app.tag_fields.tab != tab {
            cx.app.tag_fields.tab = tab.to_owned();
        }
        self.panes.sync(cx, &t);
        // **Show in Bytes**, on a row of the form.
        if view_of(cx.app) == Some(View::Form) && cx.studio.tags.panel.open_bytes.get() {
            show(cx.app, View::Bytes.id());
        }
        if view_of(cx.app) == Some(View::Bytes) {
            if let Some(at) = cx.studio.tags.navigated(cx.app, t.id) {
                self.bytes.go(cx.app.shown_tags(), t.id, at);
            }
            self.bytes.sync(cx.app.shown_tags(), t.id, &mut cx.studio.tags.panel);
        }
        self.began = view_of(cx.app);
        Some(t)
    }
}

/// The link of the page being drawn, when a tag's: the one in front, or the
/// one that rests beside it (`app::split`).
pub(super) fn front(app: &App) -> Option<(&Link, &TagKey)> {
    let link = app.drawn_link()?;
    match &link.address {
        Address::Tag { key, .. } => Some((link, key)),
        _ => None,
    }
}

/// The view this screen draws of the link in front, if it does: not the
/// editor of a kind that is a page of its own (a sound, a picture, a level).
#[cfg(feature = "native")]
fn view_of(app: &App) -> Option<View> {
    let (link, key) = front(app)?;
    let kind = frame::kind_tab(key.group);
    match link.lens.as_str() {
        "bytes" => Some(View::Bytes),
        "live" => Some(View::Live),
        // Its Changes pane, beside the form.
        "changes" => Some(View::Form),
        "vr" => Some(View::Grips),
        lens if frame::tab_of(&link.address, lens) == "data" => Some(View::Form),
        // The level's own page shows it, but in the Library.
        "primary" if key.group.0 == *b"matg" => Some(View::Values),
        "primary" if key.group.0 == *b"scnr" => app.on_repository().then_some(View::Form),
        lens if kind.is_some_and(|k| k.rich.is_some() && k.lens == lens) => Some(View::Kind),
        "primary" => None,
        // A lens nothing draws yet.
        _ => Some(View::Form),
    }
}

/// The browser draws a tag as its fields or its bytes, and a sound as its
/// wave, but on the page of its kind where that is here.
#[cfg(not(feature = "native"))]
fn view_of(app: &App) -> Option<View> {
    let (link, key) = front(app)?;
    if crate::app::shell::kind_here(key.group) && frame::kind_tab(key.group).is_some_and(|k| k.lens == link.lens) {
        return None;
    }
    Some(if link.lens == "bytes" { View::Bytes } else { View::Form })
}

/// Whether the page is the globals by what each value does.
fn by_value(app: &App) -> bool {
    #[cfg(feature = "native")]
    return view_of(app) == Some(View::Values);
    #[cfg(not(feature = "native"))]
    {
        let _ = app;
        false
    }
}

/// The tag in front, where it is in the document shown: the one selected
/// there when two have its name.
pub(super) fn entry(app: &App) -> Option<&TagEntry> {
    let (_, key) = front(app)?;
    let doc = app.shown_tags();
    let is = |t: &&TagEntry| t.group == key.group && t.name.eq_ignore_ascii_case(&key.path);
    let picked = doc.selected.and_then(|id| doc.tag(id)).filter(is);
    picked.or_else(|| tag_api::find_key(doc, key).and_then(|id| doc.tag(id)))
}

/// Show the tag in front through `lens`.
pub(in crate::ui) fn show(app: &mut App, lens: &str) {
    if let Some(link) = app.drawn_link_mut() {
        link.lens = lens.to_owned();
    }
}

/// How the game takes the tag's edits, in the status bar: its words, what
/// they mean.
#[cfg(feature = "native")]
fn game(target: Target, issue: Option<Kind>) -> (&'static str, &'static str) {
    let words = match (target, issue) {
        (_, Some(Kind::Mismatch | Kind::Refused)) => "The game refused an edit",
        (_, Some(Kind::Reload)) => "Shown once the level loads again",
        (Target::Off, _) => "Not in a game",
        (Target::Attached { edit: false }, _) => "Not sent to the game",
        (_, Some(Kind::Waiting)) => "Waiting for the game",
        _ => "Shown in the game as you type",
    };
    (words, crate::ui::frame::delivery(target, issue).1)
}

/// The cells of the status bar for tag `id`: the page runs no game.
#[cfg(not(feature = "native"))]
pub(in crate::ui) fn cells(_app: &App, _id: TagId) -> Vec<Cell> {
    vec![Cell { id: "live", words: "Not in a game".to_owned(), does: "The page runs no game beside the tags. Save the map to play it with your edits", acts: false }]
}

/// The cells of the status bar for tag `id`.
#[cfg(feature = "native")]
pub(in crate::ui) fn cells(app: &App, id: TagId) -> Vec<Cell> {
    let mut cells = Vec::new();
    let problems = app.doc_problem_count(Doc::Tag(id));
    if problems > 0 {
        cells.push(Cell { id: "problems", words: frame::plural(problems, "problem", "problems"), does: "Shows what is wrong with the tag", acts: true });
    }
    let (words, does) = game(app.live.target(), crate::ui::frame::issue_of(app, id));
    cells.push(Cell { id: "live", words: words.to_owned(), does, acts: true });
    cells
}

impl Screen for Tag {
    fn id(&self) -> &'static str {
        "tag"
    }

    /// The globals keep a layout of their own: their areas at the left.
    fn kept_as(&self, app: &App) -> &'static str {
        if by_value(app) { "globals" } else { self.id() }
    }

    fn shows(&self, app: &App, page: Page) -> bool {
        view_of(app).is_some() && !matches!(page, Page::Link(_) | Page::Scripts | Page::Cinematics | Page::Sky)
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        match entry(app) {
            _ if app.frame.aside_folded => Vec::new(),
            Some(_) if view_of(app) == Some(View::Bytes) => side::beside_bytes(self.curve),
            #[cfg(feature = "native")]
            Some(_) if by_value(app) => side::beside_values(values::comes_to::has(app)),
            Some(t) => {
                let mut panes = side::panes(t.group, self.curve);
                if self.panes.preview.expanded(t.id) && view_of(app) == Some(View::Form) {
                    if let Some(pane) = panes.iter_mut().find(|p| p.id == "preview") {
                        pane.words = "Properties";
                    }
                }
                panes
            },
            None => Vec::new(),
        }
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        (place == Place::Left).then_some(if self.globals { "globals" } else { "library" })
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match self.ready(cx) {
            #[cfg(feature = "native")]
            Some(_) if id == "globals" => self.areas.draw(cx),
            #[cfg(feature = "native")]
            Some(_) if id == "comes-to" => values::comes_to::draw(cx),
            Some(t) if id == "bytes" => bytes::meaning::draw(cx, &mut self.bytes, &t),
            Some(t) if id == "preview" && self.panes.enlarged => form::draw(cx, &t),
            Some(t) => self.panes.draw(id, cx, &t),
            None => {}
        }
    }

    fn note(&self, _app: &App, id: &str) -> Option<String> {
        self.panes.note(id)
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let id = self.ready(cx).map(|t| t.id);
        // Structure shares the tag bar, but has no form to search.
        let view = view_of(cx.app).unwrap_or_else(|| {
            if front(cx.app).is_some_and(|(_, key)| key.group.0 == *b"sbsp") { View::Kind } else { View::Form }
        });
        if let Some(link) = front(cx.app).map(|(link, _)| link.clone()) {
            bar::draw(cx, &link, id, view, &mut self.bytes);
        }
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        self.help.clear();
        let Some(t) = self.ready(cx) else { return form::missing(cx) };
        if matches!(&t.group.0, b"sky " | b"clds")
            && front(cx.app).is_some_and(|(link, _)| link.lens == "primary")
        {
            // Going back from the sky opens the tag's fields, with the
            // same address. A tag from another map stays at that address.
            show(cx.app, View::Form.id());
            if cx.app.browsing().is_none() {
                let opened = match &t.group.0 {
                    b"sky " if crate::ui::sky::sky_tags(cx.app.shown_tags()).first() == Some(&t.id) => {
                        Some(cx.app.open_skybox(None))
                    }
                    b"clds" if crate::app::clouds::find(cx.app).ok().and_then(|clouds| clouds.tag()) == Some(t.id) => {
                        Some(crate::app::clouds::open_editor(cx.app))
                    }
                    _ => None,
                };
                match opened {
                    Some(Ok(())) => return,
                    Some(Err(why)) => cx.app.info(why),
                    None => {}
                }
            }
        }
        if front(cx.app).is_some_and(|(link, _)| link.lens == "changes") {
            show(cx.app, View::Form.id());
            cx.app.frame.aside_folded = false;
            cx.show_pane("changes");
        }
        let view = view_of(cx.app).filter(|v| *v != View::Kind || self.began == Some(View::Kind)).or(self.began);
        match view.unwrap_or(View::Form) {
            View::Form if self.panes.enlarged => preview::draw(cx, &mut self.panes.preview, &t),
            View::Form => {
                form::draw(cx, &t);
                // While the keys walk what the search found, that is the hint.
                let st = &cx.studio.tags;
                self.help.push_str(st.found.said.as_deref().unwrap_or(&st.panel.help_line));
            }
            #[cfg(feature = "native")]
            View::Values => {
                cx.studio.tags.data_active = false;
                self.values.draw(cx);
                self.help.push_str(self.values.hint());
            }
            View::Bytes => {
                // Its keys are not the form's.
                cx.studio.tags.data_active = false;
                self.bytes.draw(cx, &t);
                self.help = self.bytes.hint();
            }
            #[cfg(feature = "native")]
            view => views::draw(cx, &t, view),
            #[cfg(not(feature = "native"))]
            View::Kind | View::Grips | View::Live => {}
        }
        let curve = fields::curve::is_open(&cx.studio.tags.panel);
        // Its pane is there from the frame after it opens.
        if curve && self.curve && !self.curve_shown {
            cx.app.frame.aside_folded = false;
            cx.show_pane("curve");
        }
        self.curve_shown = curve && self.curve;
        self.curve = curve;
    }

    fn beside(&self, app: &App, page: Page) -> Result<(), String> {
        match page {
            Page::Doc(Doc::Tag(_)) if view_of(app) == Some(View::Form) => Ok(()),
            Page::Doc(Doc::Tag(_)) if by_value(app) => Err("Only the globals' fields can stand beside another page yet: pick All fields over them first".to_owned()),
            Page::Doc(Doc::Tag(_)) => Err("Only a tag shown as its fields can stand beside another page yet: pick Form over it first".to_owned()),
            _ => Err(NOT_BESIDE.to_owned()),
        }
    }

    /// The form alone: the panes, the bar and what the search of the bytes
    /// follow the tag in front.
    fn rest(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(t) = entry(cx.app).cloned() else { return form::missing(cx) };
        cx.studio.tags.begin(cx.app, &t);
        form::draw(cx, &t);
    }

    fn status(&self, app: &App) -> Status {
        let mut cells = entry(app).map(|t| cells(app, t.id)).unwrap_or_default();
        if (view_of(app) == Some(View::Form) || by_value(app)) && entry(app).is_some_and(|t| !app.doc_dirty(Doc::Tag(t.id))) {
            cells.push(Cell { id: "tag-clean", words: "No changes".to_owned(), does: "This tag has no unsaved changes", acts: false });
        }
        cells.extend(crate::ui::tags::receipt::foot(app));
        if view_of(app) == Some(View::Bytes) {
            cells.extend(self.bytes.cells());
        }
        let hint = self.panes.preview.hint().filter(|_| !app.frame.aside_folded).map_or_else(|| self.help.clone(), str::to_owned);
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "live" => show(cx.app, "live"),
            "bytes-changes" | "tag-save-outcome" => {
                cx.app.frame.aside_folded = false;
                cx.show_pane("changes");
            }
            "problems" => cx.app.frame.drawer = Some(frame::Drawer::Problems),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_bar_says_what_the_game_does_with_an_edit() {
        assert_eq!(game(Target::Own, None).0, "Shown in the game as you type");
        assert_eq!(game(Target::Off, None).0, "Not in a game");
        assert_eq!(game(Target::Attached { edit: false }, None).0, "Not sent to the game");
        // What went wrong comes before how the game is linked.
        assert_eq!(game(Target::Off, Some(Kind::Refused)).0, "The game refused an edit");
        assert_eq!(game(Target::Own, Some(Kind::Reload)).0, "Shown once the level loads again");
    }

    #[test]
    fn a_view_is_the_lens_of_its_tab() {
        let a = Address::tag(&TagKey::new(map::FourCC(*b"weap"), r"test\a"));
        for (view, tab) in [(View::Form, "data"), (View::Grips, "weapon"), (View::Bytes, "bytes"), (View::Live, "live")] {
            assert_eq!(frame::tab_of(&a, view.id()), tab);
        }
    }
}
