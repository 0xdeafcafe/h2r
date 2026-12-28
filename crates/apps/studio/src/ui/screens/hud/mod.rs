//! What is drawn flat over the game: a HUD, one a package draws over it, a
//! menu, or a screen of ours (docs/apps/studio/design/hud-ui.md). The picture is the document
//! ([`picture`]), with its pieces at the left ([`tree`], and [`list`] for a
//! package's, which are a list that is added to), the values of the
//! one picked at the right ([`values`]) over the state it is all drawn at
//! ([`state`]), and what the checks found at the foot. Behind them stand
//! every HUD there is to look at ([`huds`]) and the rules the picture is
//! placed by ([`placement`]).
//!
//! A HUD of the open level, or of a map that is looked in, is on its tag's
//! own tab. The HUD tab of itself has a map opened for this page alone,
//! whose changes go to another map file. The browser shows the HUDs of the
//! map that is open, and has no game to compare them with.
//!
//! What is drawn, picked and changed is the app's (`app::pieces`), which
//! `hud.*` and `ui.*` work on too.

pub(in crate::ui::screens) mod huds;
mod list;
mod over;
mod package;
mod picture;
mod placement;
mod state;
mod tree;
mod typing;
mod values;

use std::rc::Rc;
use std::sync::Arc;

use dear_imgui_rs::{Key, StyleVar};
use hud_edit::{Mode, WidgetKind};

use super::parts::Run;
use super::{model, tag};
use crate::app::art_reads::{READING, is_reading};
use crate::app::package_hud::PackageHudAction;
use crate::app::menus::elsewhere::Where;
use crate::app::menus::{MenusAction, View};
use crate::app::pieces::{Check, Front, Piece, Show, Sort, key_of};
#[cfg(not(feature = "native"))]
use crate::app::shell::Dest;
use crate::app::shell::{Doc, Page};
use crate::app::ui_screens::edit::EditAction;
use crate::app::{Action, App, BlockOp, frame, tag_api};
use crate::ui::interact;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::findings::{self, Finding, FindingHit};
use crate::ui::kit::form::Settings;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::bar;
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

/// How tall the state is under the values, and the checks at the foot.
const HUD_STATE_H: f32 = size::HUD_STATE;
const MENU_STATE_H: f32 = size::MENU_STATE;
const PLACEMENT_H: f32 = size::SCREEN_STRIP[0];
const CHECKS_H: f32 = size::FORM_INLINE_MIN;
/// How wide the end of the bar with Save map as is.
const SAVE_W: f32 = bar::GAP + size::TOOL;
/// What Copy and Delete do.
const COPIES: &str = "Adds another piece like the one picked";
const DELETES: &str = "Takes the piece picked away";
/// Why a HUD of a map of the page's own has neither.
const KEEPS: &str = "Only the HUD of an open level can have pieces added or taken away";

const SHOWS: [(&str, &str); 4] = [
    ("Now", "Studio's drawing, with the edits"),
    ("Before", "The drawing without the edits. Hold B for a moment"),
    ("Game", "What the paired game shows"),
    ("Difference", "Where the drawing and the game differ"),
];

/// The ones there are here: the last two need a game that runs.
fn shows() -> &'static [(&'static str, &'static str)] {
    if cfg!(feature = "native") { &SHOWS } else { &SHOWS[..2] }
}

/// What is in front, as it is this frame.
struct Facts {
    front: Front,
    pieces: Arc<Vec<Piece>>,
    checks: Vec<Check>,
    picked: Option<usize>,
    /// Why nothing of it can be changed.
    off: Option<String>,
    /// It is of a map this page has open for itself: it has no tag to go to.
    own: bool,
    /// The selected widget is the settings dialog's optional caption.
    caption: bool,
}

impl Facts {
    fn piece(&self) -> Option<&Piece> {
        self.pieces.get(self.picked?)
    }

    fn off(&self) -> Option<&str> {
        self.off.as_deref()
    }

    /// It has a place for its pieces in each shape of the screen.
    fn shapes(&self) -> bool {
        splits(&self.front)
    }

    /// Why the piece picked can't be copied or deleted.
    fn fixed(&self, delete: bool) -> Option<&str> {
        let Some(piece) = self.piece() else { return Some("Pick a piece first") };
        match &self.front {
            _ if self.off.is_some() => self.off(),
            _ if self.own => Some(KEEPS),
            Front::Ours(_) if piece.part.is_some() => None,
            Front::Ours(_) if self.caption => (!delete).then_some("A settings dialog has room for one caption"),
            Front::Ours(_) => Some("The screen's code supplies this piece"),
            Front::Menu(_) if piece.stays.is_some() => piece.stays,
            Front::Menu(_) if piece.sort == Sort::List => Some("A menu keeps its lists"),
            _ => None,
        }
    }
}

/// `front` is drawn another way for each player of a split screen.
pub(in crate::ui::screens) fn splits(front: &Front) -> bool {
    match front {
        Front::Package(name) => *name != hud_kit::views::superbounce_all::NAME,
        front => front.is_hud(),
    }
}

/// What the parts of the screen have in hand together.
#[derive(Default)]
struct Desk {
    run: Run,
    /// A thin line round every piece.
    outlines: bool,
    /// B is held: it shows as it was before.
    peek: bool,
    /// The values are to go to the text of the piece.
    type_it: bool,
    /// The words of this piece are to be typed over the picture.
    type_over: Option<String>,
    /// The pieces the check under the mouse is about.
    hot: Vec<String>,
    /// The check that was last pressed on the picture.
    wrong: Option<Check>,
    /// The red mark's menu asked to reveal this row.
    reveal: Option<Check>,
}

/// Goes to the HUD of the level that is open, in place of the page's own tab.
fn to_level(cx: &mut Cx<'_, '_>) {
    #[cfg(feature = "native")]
    let go = Action::Go(crate::app::shell::Dest::Key("hud".into()));
    #[cfg(not(feature = "native"))]
    let go = Action::Go(Dest::Key("hud".into()));
    cx.actions.extend([Action::CloseDoc(Doc::Hud), go]);
}

impl Desk {
    /// The number of a step, which joins the last one or begins another.
    fn step(&mut self, joins: bool) -> Option<u64> {
        if !joins {
            self.run.dragged(true);
        }
        self.run.dragged(false)
    }

    fn pick(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, to: Option<usize>) {
        let piece = to.and_then(|n| f.pieces.get(n));
        // A part of a HUD is picked whole. The list picks one piece of it.
        if let (Front::Package(name), Some(p)) = (&f.front, piece.filter(|p| p.part.is_some())) {
            let all = f.pieces.iter().filter(|q| q.part == p.part).map(|q| q.id.clone()).collect();
            return cx.actions.push(Action::PackageHud(name.clone(), PackageHudAction::PickAll { on: p.id.clone(), all }));
        }
        cx.actions.push(App::piece_pick(&f.front, piece.map(|p| p.id.as_str())));
    }

    /// Copy the piece picked, or take it away. Of a package's, all that are
    /// picked.
    fn copy(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, delete: bool) {
        let Some(piece) = f.piece().filter(|_| f.fixed(delete).is_none()) else { return };
        if let Front::Package(name) = &f.front {
            let all = cx.app.package_huds.all();
            let act = if delete { PackageHudAction::Delete(all) } else { PackageHudAction::Duplicate(all) };
            return cx.actions.push(Action::PackageHud(name.clone(), act));
        }
        if !matches!(f.front, Front::Hud(_)) {
            let id = piece.id.clone();
            let edit = if delete { EditAction::Hide { id } } else { EditAction::Duplicate { id } };
            return cx.actions.push(Action::UiEdit(edit));
        }
        let (Some(key), Some(tag)) = (key_of(&piece.id), cx.app.hud.follows.as_ref().map(|h| h.tag)) else { return };
        let op = if delete { BlockOp::Remove(key.index as u32) } else { BlockOp::Duplicate(key.index as u32) };
        match tag_api::block(cx.app.shown_tags(), tag, block_of(key.kind), op) {
            Ok(action) => {
                cx.actions.push(Action::Tag(action));
                if delete {
                    cx.actions.push(App::piece_pick(&f.front, None));
                }
            }
            Err(why) => cx.app.error(why),
        }
    }
}

/// The list of a HUD's tag that has its pieces of this kind.
fn block_of(kind: WidgetKind) -> &'static str {
    match kind {
        WidgetKind::Bitmap => "bitmap_widgets",
        WidgetKind::Text => "text_widgets",
    }
}

type Read = Rc<Result<Facts, String>>;
/// Draws what the text picked says, among its values.
pub(in crate::ui::screens) type Said<'a> = dyn FnMut(&mut Cx<'_, '_>, &Front, &Piece) + 'a;

#[derive(Default)]
pub(in crate::ui) struct Hud {
    desk: Desk,
    canvas: picture::Canvas,
    tree: tree::Tree,
    list: list::List,
    values: values::Values,
    state: state::State,
    placement: placement::Placement,
    /// Its changes, its links and its history, as every tag has them.
    beside: tag::side::Panes,
    facts: Option<(usize, Read)>,
    /// The menu's tag as it was last read.
    menu: Option<(String, u64)>,
    /// The level the empty page last went to the HUD of.
    went: Option<String>,
}

fn front(app: &App, page: Page) -> Option<Front> {
    if matches!(page, Page::Link(_) | Page::Scripts | Page::Cinematics | Page::Sky) {
        return None;
    }
    app.flat_front()
}

/// The page itself is in front: a map of its own, or no HUD at all.
pub(in crate::ui::screens) fn alone(app: &App, page: Page) -> bool {
    page == Page::Doc(Doc::Hud) && app.hud_page()
}

/// What is in front has the panes of a HUD: which there are, and the rules
/// they are placed by.
fn of_huds(app: &App) -> bool {
    app.flat_front().is_none_or(|front| front.is_hud())
}

/// The open level has a HUD that draws something.
fn level_has(app: &App) -> bool {
    app.loaded_map().is_some() && app.browsing().is_none() && app.shown_tags().tags().iter().any(|t| &t.group.0 == b"nhdt" && app.hud_draws(&t.name))
}

impl Hud {
    /// What is in front, read once a frame before any part draws.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) -> Option<Read> {
        let frame = cx.ui.frame_count();
        if let Some((at, facts)) = &self.facts
            && *at == frame
        {
            return Some(facts.clone());
        }
        let front = front(cx.app, cx.page)?;
        if !alone(cx.app, cx.page) {
            self.went = None;
        }
        self.desk.run.settle(cx.ui);
        if let Some(entry) = tag::entry(cx.app).cloned() {
            cx.studio.tags.begin(cx.app, &entry);
            cx.studio.tags.panel.follow_level(cx.app, entry.id);
            self.beside.sync(cx, &entry);
        } else {
            cx.studio.tags.panel.leave_level();
        }
        // The map was let go of, or another HUD was drawn for a moment.
        if let Front::Hud(name) = &front
            && cx.app.hud.own().is_none()
            && cx.app.hud.why.is_none()
            && cx.app.hud.follows.as_ref().is_none_or(|f| f.name != *name)
        {
            cx.app.hud_show_tag(name);
        }
        self.follow_menu(cx.app, &front);
        self.state.follow(cx, &front);
        let facts = Rc::new(self.read(cx.app, front));
        self.facts = Some((frame, facts.clone()));
        Some(facts)
    }

    /// A menu whose tag was changed anywhere else is drawn again.
    fn follow_menu(&mut self, app: &mut App, front: &Front) {
        let Front::Menu(tag) = front else { return };
        let rev = app.shown_tags().rev();
        if self.menu.as_ref().is_none_or(|(at, was)| at != tag || *was != rev) {
            app.ui_retail_refresh(tag);
            self.menu = Some((tag.clone(), rev));
        }
    }

    fn read(&mut self, app: &mut App, front: Front) -> Result<Facts, String> {
        let Some(pieces) = app.pieces(&front) else { return Err(unread(app, &front)) };
        let picked = app.piece_picked(&front).and_then(|id| pieces.iter().position(|p| p.id == id));
        let own = matches!(front, Front::Hud(_)) && app.hud.own().is_some();
        let caption = matches!(&front, Front::Ours(screen)
            if picked.is_some_and(|n| pieces[n].id == "caption")
                && app.ui_screens.edit.ours.kept().get(screen).is_some_and(|doc| doc.settings.is_some() && doc.widgets.contains_key("caption")));
        Ok(Facts { off: app.flat_refusal(&front), checks: app.piece_checks(&front), picked, pieces, front, own, caption })
    }

    fn last(&self) -> Option<&Facts> {
        self.facts.as_ref().and_then(|(_, f)| f.as_ref().as_ref().ok())
    }

    /// The keys of its own that the picture does not answer itself, for the
    /// pane `at`.
    fn keys(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, at: &str) {
        let ui = cx.ui;
        if !cx.focused || !model::free(ui) {
            self.desk.peek = false;
            return;
        }
        self.desk.peek = ui.is_key_down(Key::B);
        let io = ui.io();
        let list = matches!(f.front, Front::Package(_));
        if list {
            self.list.keys(cx, f, &mut self.desk, at == "pieces");
        }
        if io.key_ctrl() || io.key_super() {
            if !list && ui.is_key_pressed_with_repeat(Key::D, false) {
                self.desk.copy(cx, f, false);
            }
            return;
        }
        if io.key_alt() {
            return;
        }
        if ui.is_key_pressed_with_repeat(Key::S, false) {
            self.canvas.view.snaps ^= true;
        }
        if ui.is_key_pressed_with_repeat(Key::O, false) {
            self.desk.outlines ^= true;
        }
        if ui.is_key_pressed_with_repeat(Key::M, false) {
            cx.actions.push(Action::Menus(MenusAction::Measure(!cx.app.menus.measure)));
        }
        if ui.is_key_pressed_with_repeat(Key::L, false) {
            cx.actions.push(Action::Menus(MenusAction::Apart(!cx.app.menus.apart)));
        }
        if matches!(f.front, Front::Hud(_)) && ui.is_key_pressed_with_repeat(Key::H, false) {
            Self::flip_chequer(cx.app);
        }
        if !list && (ui.is_key_pressed_with_repeat(Key::Delete, false) || ui.is_key_pressed_with_repeat(Key::Backspace, false)) {
            self.desk.copy(cx, f, true);
        }
    }

    fn flip_chequer(app: &mut App) {
        app.hud_chequer(!app.board.chequer());
    }

    fn backdrop_tool(ui: &dear_imgui_rs::Ui, app: &mut App) {
        let on = app.board.backdrop_on();
        let tip = if on {
            "Return to the level render"
        } else {
            "Briefly hide the game's HUD to take a still for Now. The picture is cropped to fit"
        };
        let detail = app.board.backdrop_detail().map(|why| format!("{tip}\n{why}"));
        if Tool::new("hud-backdrop", Icon::Camera, "Game backdrop", detail.as_deref().unwrap_or(tip))
            .switch(on).off(app.backdrop_off()).show(ui)
        {
            if let Err(why) = app.hud_backdrop(!on) {
                app.info(why);
            }
        }
    }

    fn piece_tools(&mut self, cx: &mut Cx<'_, '_>, f: &Facts) {
        let ui = cx.ui;
        if Tool::new("hud-snap", Icon::Snap, "Snap", "A drag stops at the edges and middles of the other pieces").key(Bound::Own("S")).on(self.canvas.view.snaps).show(ui) {
            self.canvas.view.snaps ^= true;
        }
        bar::next(ui);
        if Tool::new("hud-outlines", Icon::Tiles, "Outlines", "Draws a line round every piece").key(Bound::Own("O")).on(self.desk.outlines).show(ui) {
            self.desk.outlines ^= true;
        }
        bar::next(ui);
        let measure = cx.app.menus.measure;
        let does = "Rulers, the design's lines, what the piece really draws in its box, and how far it is from the rest. A drag shows them too, and Option, which measures to the piece under the pointer";
        if Tool::new("hud-measure", Icon::Measure, "Measure", does).key(Bound::Own("M")).switch(measure).show(ui) {
            cx.actions.push(Action::Menus(MenusAction::Measure(!measure)));
        }
        bar::next(ui);
        let apart = cx.app.menus.apart;
        let does = "Draws the layers apart from each other, so what covers what is seen";
        if Tool::new("hud-apart", Icon::Layers, "Layers apart", does).key(Bound::Own("L")).switch(apart).show(ui) {
            cx.actions.push(Action::Menus(MenusAction::Apart(!apart)));
        }
        if matches!(f.front, Front::Hud(_)) {
            bar::next(ui);
            let chequer = cx.app.board.chequer();
            if Tool::new("hud-chequer", Icon::Grid, "Chequer background", "Switch between the level render and a chequer behind the HUD")
                .key(Bound::Own("H")).switch(chequer).show(ui)
            {
                Self::flip_chequer(cx.app);
            }
            bar::next(ui);
            Self::backdrop_tool(ui, cx.app);
        }
        bar::gap(ui);
        if Tool::new("hud-copy", Icon::Duplicate, "Copy", COPIES).key(Bound::Own("Cmd+D")).off(f.fixed(false)).show(ui) {
            self.desk.copy(cx, f, false);
        }
        bar::next(ui);
        if Tool::new("hud-delete", Icon::Delete, "Delete", DELETES).key(Bound::Own("Delete")).off(f.fixed(true)).show(ui) {
            self.desk.copy(cx, f, true);
        }
        if let Some(piece) = f.piece() {
            picture::maker(cx, &f.front, piece, false);
        }
        #[cfg(not(feature = "native"))]
        if matches!(f.front, Front::Package(_)) {
            bar::gap(ui);
            if Tool::new("hud-download", Icon::Save, "Download", "Downloads the file of this HUD, with your changes").show(ui) {
                cx.app.download_hud();
            }
        }
    }

    /// Writes the changes of a map of the page's own to another file.
    #[cfg(feature = "native")]
    fn save_tool(cx: &mut Cx<'_, '_>) {
        let changed = cx.app.hud.own().is_some_and(|s| !s.edited().is_empty());
        let off = (!changed).then_some("Nothing of it is changed");
        let does = "Writes the map with the changes to its HUDs to a file of your own";
        if Tool::new("hud-save-as", Icon::Save, "Save map as", does).off(off).show(cx.ui)
            && let Some(path) = crate::ui::file_dialog::hud_map(cx.app)
        {
            cx.actions.push(Action::HudSaveAs(path));
        }
        bar::gap(cx.ui);
    }

    /// Show the picture `to` in place of the one there is.
    fn show(cx: &mut Cx<'_, '_>, to: Show) {
        #[cfg(feature = "native")]
        if to.of_game() {
            if !cx.studio.play.play.is_paired() {
                return cx.app.error("No game is paired. Play the level, then ask for its picture");
            }
            // The one it was at is asked for again.
            if to == cx.app.board.show {
                cx.app.board_again();
            }
        }
        cx.app.board.show = to;
    }

    fn view_tools(&mut self, cx: &mut Cx<'_, '_>, inline: bool) {
        let ui = cx.ui;
        if inline {
            if let Some(n) = crate::ui::kit::tabs::switch(ui, "hud-show", shows(), cx.app.board.show as usize) {
                Self::show(cx, Show::ALL[n]);
            }
        } else {
            Settings::popup(ui, "hud-settings", || {
                let rows = Settings::new(ui, &["Picture"]);
                let on = cx.app.board.show as usize;
                let shown = shows().get(on).map_or("Now", |&(words, _)| words);
                let mut choice = None;
                rows.show(ui, "Picture", |width| {
                    let tip = Tip::new("Picture", "Which drawing is shown in the preview");
                    Combo::new("hud-show", tip, shown, width).list(ui, || {
                        for (n, &(name, does)) in shows().iter().enumerate() {
                            if MenuRow::new(&format!("hud-show-{n}"), name).does(does).radio(n == on).show(ui) {
                                choice = Some(Show::ALL[n]);
                            }
                        }
                    });
                });
                if let Some(choice) = choice {
                    Self::show(cx, choice);
                }
            });
        }
        bar::gap(ui);
        if Tool::new("hud-fit", Icon::Fit, "Fit", "Shows the whole picture").key(Bound::Own("F")).show(ui) {
            self.canvas.fit(cx.app);
        }
        bar::next(ui);
        if Tool::new("hud-own-size", Icon::Scale, "Its own size", "Shows a pixel of it as a point of the window").key(Bound::Own("0")).show(ui) {
            self.canvas.whole(cx.app);
        }
    }

    fn checks(&mut self, cx: &mut Cx<'_, '_>, f: &Facts) {
        let ui = cx.ui;
        self.desk.hot.clear();
        let reveal = self.desk.reveal.take();
        let others: Vec<(Where, Check)> = cx.app.menus.elsewhere.others(&f.checks).map(|(at, check)| (at, check.clone())).collect();
        if f.checks.is_empty() && others.is_empty() {
            let words = if cx.app.menus.elsewhere.done() { "Nothing was found at this state" } else { "Nothing was found here. The other sizes and languages are being looked at" };
            return super::parts::words_in(ui, words);
        }
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        let columns = findings::Layout::Menus;
        pane.top(size::BAND, |_| findings::head_for(ui, "hud-checks", None, columns));
        pane.rest().scroll(ui, "##hud-checks", |column| column.put(|_| {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            for (n, check) in f.checks.iter().enumerate() {
                let at: Vec<&Piece> = check.pieces.iter().filter_map(|id| f.pieces.iter().find(|p| p.id == *id)).collect();
                let mut place = at.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ");
                if f.front.is_menu() && at.iter().any(|p| p.text.is_some()) {
                    place.push_str(", ");
                    place.push_str(crate::app::menus::texts::say_name(cx.app.menus.said()));
                }
                let on = f.piece().is_some_and(|p| check.pieces.contains(&p.id));
                let level = match check.warning {
                    true if check.marked() => Level::Error,
                    true => Level::Warning,
                    false => Level::Info,
                };
                let id = format!("hud-check-{n}");
                let mend = over::first(f, check);
                let words = over::problem(check);
                let row = Finding::new(&id, level, &words, &place).does(&check.text).selected(on, cx.focused);
                let row = row.fix(mend.map_or("", over::label), mend.map_or("", over::does));
                let (hit, touch) = row.show_in(ui, columns);
                if reveal.as_ref().is_some_and(|wanted| wanted == check) {
                    ui.set_scroll_here_y(0.5);
                }
                if touch.hovered || touch.focused {
                    self.desk.hot.clone_from(&check.pieces);
                }
                if hit == Some(FindingHit::Fix) {
                    if let Some(to) = mend {
                        over::mend(cx, &f.front, &mut self.desk, to);
                    }
                } else if hit.is_some() && !at.is_empty() {
                    // Another press goes to the next piece it names.
                    let now = f.piece().and_then(|p| at.iter().position(|a| a.id == p.id));
                    let next = at[now.map_or(0, |i| (i + 1) % at.len())];
                    cx.actions.push(App::piece_pick(&f.front, Some(&next.id)));
                }
            }
            for (n, (there, check)) in others.iter().enumerate() {
                let id = format!("hud-check-there-{n}");
                let words = over::problem(check);
                let piece = check.pieces.first().and_then(|id| f.pieces.iter().find(|p| &p.id == id));
                let place = piece.map_or_else(|| there.words(), |p| format!("{}, {}", p.name, there.words()));
                let row = Finding::new(&id, Level::Warning, &words, &place).does(&check.text).fix("Show it there", "Goes to that size or language, with the piece picked");
                if row.show_in(ui, columns).0.is_some() {
                    cx.actions.push(Action::Menus(MenusAction::GoTo(*there)));
                    if let Some(piece) = check.pieces.first() {
                        cx.actions.push(App::piece_pick(&f.front, Some(piece)));
                    }
                }
            }
        }));
    }

    fn unread(&mut self, cx: &mut Cx<'_, '_>, why: &str) {
        let ui = cx.ui;
        let fields = Some(("Open its fields", "Shows every field of the tag by its name"));
        let Some(front) = front(cx.app, cx.page) else { return };
        if front == Front::Parts {
            let words = "It says how others are drawn, and has no picture of its own";
            if feedback::empty(ui, "hud-parts", Icon::Picture, "It has no picture of its own", words, fields, cx.room) {
                tag::show(cx.app, "data");
            }
            return;
        }
        if is_reading(why) {
            feedback::empty(ui, "hud-reading", Icon::Disc, "It is on its way", why, None, cx.room);
            return;
        }
        // A map opened for the page itself has the drawing.
        if matches!(&front, Front::Hud(_)) && cx.app.hud.own().is_some() && !alone(cx.app, cx.page) {
            let act = Some(("Show this HUD", "Draws the HUD of this tab again. Changes to the other map must be saved first"));
            if feedback::empty(ui, "hud-another", Icon::Picture, "The HUD of another map is shown", "It is on the HUD tab", act, cx.room)
                && let Front::Hud(name) = &front
            {
                cx.app.hud_show_tag(name);
                if let Some(why) = cx.app.hud.why.take() {
                    cx.app.error(why);
                }
            }
            return;
        }
        let act = fields.filter(|_| !matches!(front, Front::Ours(_) | Front::Package(_)) && !alone(cx.app, cx.page));
        if feedback::empty(ui, "hud-unread", Icon::Warning, "It could not be drawn", why, act, cx.room) {
            tag::show(cx.app, "data");
        }
    }
}

impl Hud {
    /// The bar over it, `lead` at its start.
    pub(in crate::ui::screens) fn tools_after(&mut self, cx: &mut Cx<'_, '_>, lead: impl Fn(&mut Cx<'_, '_>)) {
        let ui = cx.ui;
        let room = cx.room[0];
        let facts = self.ready(cx);
        let Some(f) = facts.as_ref().and_then(|f| f.as_ref().as_ref().ok()) else {
            lead(cx);
            crate::ui::sandbox::entry(cx);
            return;
        };
        let save = if f.own { SAVE_W } else { 0.0 };
        let choices = crate::ui::kit::tabs::switch_width(ui, shows());
        let tools = save + 2.0 * size::TOOL + bar::GAP + bar::NEXT;
        let inline = choices + tools + size::LEFT.0 <= room;
        let right = tools + if inline { choices } else { size::TOOL };
        bar::tools(ui, "hud-more", room, right, |end, _| match end {
            bar::End::Left => {
                lead(cx);
                if f.front.is_hud() { crate::ui::sandbox::entry(cx); }
                self.piece_tools(cx, f);
            }
            bar::End::Right => {
                #[cfg(feature = "native")]
                if f.own {
                    Self::save_tool(cx);
                }
                self.view_tools(cx, inline);
            }
        });
    }

    /// The page of the HUDs with none on it goes to the open level's, once for each
    /// level. Whether it does.
    pub(in crate::ui::screens) fn follow_level(&mut self, cx: &mut Cx<'_, '_>) -> bool {
        if !alone(cx.app, cx.page) {
            self.went = None;
            return false;
        }
        let level = cx.app.loaded_map().map(str::to_owned);
        if self.went == level || !level_has(cx.app) {
            return false;
        }
        self.went = level;
        to_level(cx);
        true
    }

    /// A HUD that draws nothing has no picture to show.
    fn bare(&mut self, cx: &mut Cx<'_, '_>, f: &Facts) {
        let words = match &f.front {
            Front::Hud(name) => format!("{} has no pieces", crate::app::menus::places::name_of(&Front::Hud(name.clone()))),
            _ => "It has no pieces".to_owned(),
        };
        let act = Some(("Show the other HUDs", "Goes to the pictures of every HUD"));
        if feedback::empty(cx.ui, "hud-bare", Icon::Picture, &words, "The game draws nothing for it", act, cx.room) {
            cx.actions.push(Action::Menus(MenusAction::View(View::Screens)));
        }
    }

    /// Its pane `id`. In the values of a text `words` draws what it says.
    pub(in crate::ui::screens) fn pane_with(&mut self, id: &str, cx: &mut Cx<'_, '_>, words: &mut Said<'_>) {
        let facts = self.ready(cx);
        if id == "placement" {
            return self.placement.draw(cx, facts.as_ref().and_then(|read| read.as_ref().as_ref().ok()));
        }
        let Some(facts) = facts else { return super::parts::words_in(cx.ui, "Pick a HUD first") };
        if matches!(id, "changes" | "used-by" | "uses" | "history") {
            if let Some(t) = tag::entry(cx.app).cloned() {
                self.beside.draw(id, cx, &t);
            }
            return;
        }
        let Ok(f) = facts.as_ref() else { return };
        self.keys(cx, f, id);
        let _tight = cx.ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        match id {
            "pieces" if matches!(f.front, Front::Package(_)) => self.list.draw(cx, f),
            "pieces" => self.tree.draw(cx, f, &mut self.desk),
            "state" => self.state.draw(cx, f),
            "checks" => self.checks(cx, f),
            _ => self.values.draw(cx, f, &mut self.desk, words),
        }
    }

    /// How the picture is looked at.
    pub(in crate::ui::screens) fn view(&self) -> &crate::ui::kit::flat::View {
        &self.canvas.view
    }
}

/// Why `front` is not drawn.
fn unread(app: &App, front: &Front) -> String {
    if app.flat_reads(front) {
        return READING.to_owned();
    }
    let said = match front {
        Front::Hud(_) => app.hud.why.as_deref(),
        Front::Package(_) => app.package_why(),
        _ => app.ui_screens.disc_error().or(app.ui_screens.last.as_deref()),
    };
    match (said, front) {
        (Some(why), _) => why.to_owned(),
        (None, Front::Menu(_)) => "The game's menus are drawn from the disc. Open one first".into(),
        _ => "It has nothing to draw".into(),
    }
}

/// The part of a split screen it is drawn at: that of the first number of
/// players that has it.
fn shape(cx: &mut Cx<'_, '_>, mode: Mode) {
    if cx.app.hud.state.mode != mode {
        let players = match mode {
            Mode::Full => 1,
            Mode::Half => 2,
            Mode::Quarter => 4,
        };
        cx.actions.push(Action::Menus(MenusAction::Players(players)));
    }
}

impl Screen for Hud {
    fn id(&self) -> &'static str {
        "hud"
    }

    fn shows(&self, app: &App, page: Page) -> bool {
        front(app, page).is_some() || alone(app, page)
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let hud = of_huds(app);
        let state = if hud { HUD_STATE_H } else { MENU_STATE_H };
        let foot = if hud { PLACEMENT_H } else { CHECKS_H };
        let mut panes = vec![
            Pane::new("pieces", "Pieces", Icon::Layers, Place::Left),
            Pane::new("properties", "Properties", Icon::Settings, Place::Right),
            Pane::new("state", "State", Icon::Controller, Place::Below).size(state),
            Pane::new("checks", "Checks", Icon::Warning, Place::Foot).size(foot),
        ];
        if hud {
            panes.push(Pane::new("placement", "Placement", Icon::Measure, Place::Foot).size(foot));
        }
        if let Some((_, key)) = tag::front(app) {
            // The picture is the document: it needs no preview.
            panes.extend(tag::side::panes(key.group, false).into_iter().filter(|p| p.id != "preview"));
        }
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some("pieces"),
            Place::Right => Some("properties"),
            Place::Below => Some("state"),
            Place::Foot if self.last().is_some_and(|f| f.front.is_hud()) => Some("placement"),
            Place::Foot => Some("checks"),
        }
    }

    fn note(&self, _app: &App, id: &str) -> Option<String> {
        let n = match id {
            "checks" => self.last()?.checks.iter().filter(|c| c.warning).count(),
            "pieces" => self.last()?.pieces.len(),
            _ => return self.beside.note(id),
        };
        (n > 0).then(|| n.to_string())
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.pane_with(id, cx, &mut |_, _, _| {});
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.tools_after(cx, |_| {});
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        // The keys of a tag's form are for its own fields, not for these.
        interact::panel(cx.ui, interact::Panel::Page);
        let Some(facts) = self.ready(cx) else { return tag::missing(cx) };
        match facts.as_ref() {
            Ok(f) => {
                self.keys(cx, f, "document");
                if f.pieces.is_empty() && f.front.is_hud() && !cx.app.flat_reads(&f.front) {
                    return self.bare(cx, f);
                }
                // One other size or language a frame, while nothing is dragged.
                if !self.canvas.view.drags() && cx.app.menus_look(&f.front) {
                    crate::perf::keep_drawing("other sizes and languages");
                }
                let area = Area::here(cx.ui, cx.room);
                area.draw(cx.ui, |area| self.canvas.draw(cx, f, &mut self.desk, area));
            }
            Err(why) => self.unread(cx, why),
        }
    }

    fn status(&self, app: &App) -> Status {
        let mut cells = Vec::new();
        let tag = tag::entry(app).map(|t| t.id);
        if app.flat_front().is_none() && app.hud_page() {
            return Status { hint: "Pick a HUD in the list at the left.".into(), cells };
        }
        let Some(f) = self.last().filter(|f| app.flat_front().as_ref() == Some(&f.front)) else {
            return Status { hint: String::new(), cells: tag.map(|id| tag::cells(app, id)).unwrap_or_default() };
        };
        let zoom = format!("{:.0} %", self.canvas.view.zoom() * 100.0);
        cells.push(Cell { id: "zoom", words: zoom, does: "How large the picture is shown", acts: false });
        cells.extend(tag.map(|id| tag::cells(app, id)).unwrap_or_default());
        if let (Front::Package(_), Some(path)) = (&f.front, app.package_huds.path()) {
            let words = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            cells.push(Cell { id: "file", words, does: "The file it is in. A change is written as it is made", acts: false });
        }
        Status { hint: self.hint(app, f), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "live" => tag::show(cx.app, "live"),
            "problems" => cx.app.frame.drawer = Some(frame::Drawer::Problems),
            _ => {}
        }
    }
}

impl Hud {
    fn hint(&self, app: &App, f: &Facts) -> String {
        if f.front.is_menu()
            && let Some(why) = &app.ui_screens.edit.last_error
        {
            return why.clone();
        }
        let Some(p) = f.piece() else {
            return "Press a piece to pick it. Drag it to move it, or use the arrows.".into();
        };
        let place = where_is(&f.front, app, p);
        match (f.off(), p.stays) {
            (Some(why), _) | (None, Some(why)) => format!("{}: {place}. {why}", p.name),
            _ if self.canvas.view.drags() => format!("{}: {place}. Shift keeps it on one line, Command does not snap", p.name),
            _ => format!("{}: {place}", p.name),
        }
    }
}

/// Where a piece is, in words.
fn where_is(front: &Front, app: &App, p: &Piece) -> String {
    let [left, top, right, bottom] = p.at;
    if let Front::Package(name) = front {
        let e = app.package_huds.piece(name, &p.id).filter(|_| p.held.is_some());
        let at = e.and_then(|e| Some((e.at.offset(app.package_mode(name))?, values::CORNERS.get(e.at.anchor as usize)?)));
        return at.map_or_else(|| format!("{left:.0}, {top:.0}"), |((x, y), corner)| format!("{x}, {y} from the {}", corner.to_lowercase()));
    }
    if front.is_menu() {
        return format!("{left:.0}, {top:.0}, {:.0} by {:.0}", right - left, bottom - top);
    }
    let corner = key_of(&p.id).and_then(|k| Some((app.hud.offset(k)?, app.hud.session.as_ref()?.hud()?.widget(k)?.anchor())));
    corner.map_or_else(String::new, |((x, y), anchor)| match values::CORNERS.get(usize::from(anchor)) {
        Some(corner) => format!("{x}, {y} from the {}", corner.to_lowercase()),
        None => format!("{x}, {y}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chequer_is_an_explicit_hud_background_choice() {
        placement::with_panel(|h, app| {
            use crate::script::Step;
            assert!(!app.board.chequer());
            h.scene.find("##hud-chequer").unwrap();
            h.step(app, &Step::Key(Key::H, 1)).unwrap();
            assert!(app.board.chequer());
            assert!(!app.board.backdrop_on());
            h.step(app, &Step::Key(Key::H, 1)).unwrap();
            assert!(!app.board.chequer());
        });
    }

    #[test]
    fn a_level_still_shows_behind_now_before_and_every_shape() {
        use crate::app::map_pack::Picture;
        use std::sync::Arc;

        placement::with_panel(|_, app| {
            let front = app.flat_front().unwrap();
            let colour = [90, 51, 26, 255];
            let still = Arc::new(Picture { width: 1, height: 1, rgba: colour.to_vec() });
            for before in [false, true] {
                let picture = app.hud_on_still(&front, [640, 480], still.clone(), before).unwrap();
                assert_eq!(&picture.rgba[..4], &colour);
                assert!(picture.rgba.chunks_exact(4).any(|pixel| pixel != &colour));
            }
            app.shapes.on = true;
            let sheet = app.flat_shapes(&front).unwrap();
            let picture = app.hud_sheet_on_still(&sheet, still).unwrap();
            for cell in &sheet.cells {
                let [x, y, ..] = cell.whole.map(|value| value as usize);
                let start = 4 * (y * picture.width as usize + x);
                assert_eq!(&picture.rgba[start..start + 4], &colour, "{}", cell.name);
            }
        });
    }

    #[test]
    fn the_camera_switch_only_asks_for_a_picture_of_this_level() {
        use dear_imgui_rs::Condition;
        use serde_json::json;

        placement::with_panel(|h, app| {
            h.scene.find("##hud-backdrop").unwrap();
            // Draw the same tool on its own so the window cannot replace
            // our test pairing or start the job.
            let frame = |h: &mut crate::headless::Headless, app: &mut App| {
                h.draw(|ui| {
                    crate::ui::kit::begin_frame(ui);
                    ui.window("Backdrop").position([0.0, 0.0], Condition::Always)
                        .size([200.0, 100.0], Condition::Always).build(|| Hud::backdrop_tool(ui, app));
                    crate::ui::kit::end_frame(ui);
                }).unwrap();
            };
            let click = |h: &mut crate::headless::Headless, app: &mut App| {
                frame(h, app);
                let at = h.scene.find("##hud-backdrop").unwrap().1;
                for down in [false, true, false] {
                    h.mouse(at, down);
                    frame(h, app);
                }
            };
            app.pairing.published = Some(json!({"state":"connected","map":"elsewhere","session":{"instance":1}}));
            click(h, app);
            assert!(!app.board.backdrop_on());
            app.pairing.published.as_mut().unwrap()["map"] = json!("hudtest");
            click(h, app);
            assert!(app.board.backdrop_pending());
            click(h, app);
            assert!(!app.board.backdrop_on());
        });
    }

    #[test]
    fn a_step_joins_the_last_one_only_when_it_says_so() {
        let mut desk = Desk::default();
        let first = desk.step(false);
        assert_eq!(desk.step(true), first);
        assert_eq!(desk.step(true), first);
        assert_ne!(desk.step(false), first);
    }

    #[test]
    fn the_switches_have_a_word_for_each() {
        assert_eq!(Show::ALL.map(|s| s as usize), [0, 1, 2, 3]);
    }

    #[test]
    fn every_pane_has_a_place_it_starts_on() {
        let hud = Hud::default();
        let ids: Vec<_> = hud.panes(&App::new()).iter().map(|p| (p.id, p.place)).collect();
        for place in [Place::Left, Place::Right, Place::Below, Place::Foot] {
            let start = hud.starts_on(place).unwrap();
            assert!(ids.contains(&(start, place)), "{start}");
        }
        assert!(ids.iter().any(|(id, _)| *id == "placement"));
    }

    #[test]
    fn the_page_is_a_huds_with_none_on_it() {
        let mut app = App::new();
        assert!(!alone(&app, Page::Doc(Doc::Hud)), "it is not in front");
        app.open_page("hud").unwrap();
        assert!(app.flat_front().is_none());
        assert!(Hud::default().shows(&app, Page::Doc(Doc::Hud)));
        assert!(!level_has(&app));
    }
}
