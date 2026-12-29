//! An effect (docs/apps/studio/design/effect.md): the picture of it
//! ([`film`]) over what plays when ([`line`]), with what is picked in the
//! pane beside ([`side`]). A particle, a decal, a flare or a light alone has
//! the same screen with one track ([`alone`]).

mod alone;
mod curve;
mod film;
mod game;
mod line;
mod lines;
pub(in crate::ui::screens) mod plain;
mod side;
mod value;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use dear_imgui_rs::MouseButton;
use effect_edit::{CurveId, CurveName, CurveView, Drive, EFFE, Edit, EffectTag, EmitterView, ItemId, Kind, List, Note, Place as When, Reference, Shape, TICK, Timeline};
use map::{FourCC, TagId};

use self::alone::{Alone, AloneSide};
use self::film::{Film, Of};
use self::line::Line;
use self::side::Side;
use super::pick::Pick;
use super::tag;
use crate::app::art_reads::MapKey;
use crate::app::effect_edit::EffectAction;
use crate::app::fx::{self, Effect};
use crate::app::shell::Page;
use crate::app::{Action, App, Doc, TagAction, frame};
use crate::ui::interact;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::drag::{self, Cargo};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad, Stick};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, feedback, menu, tabs};
use crate::ui::screens::world::{land, view};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const SPEED_W: f32 = size::VALUE_ROW_INLINE;
const FROM_W: f32 = size::FORM_INLINE_MIN;
const SHOW_W: f32 = 68.0;
/// A narrower bar drops the words and puts overflow behind the kit arrow.
const WORDS: f32 = size::DIALOG_WIDE;
const ADD: &str = "##effect-add-list";
const START: &str = "##effect-start-list";

/// What is in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Front {
    Effect(TagId),
    /// A tag an effect is made of, by itself.
    Alone(TagId),
    /// A tag this level has not got.
    Missing,
}

impl Front {
    fn tag(self) -> Option<TagId> {
        match self {
            Self::Effect(tag) | Self::Alone(tag) => Some(tag),
            Self::Missing => None,
        }
    }
}

fn front(app: &App, page: Page) -> Option<Front> {
    if matches!(page, Page::Doc(Doc::Material(_) | Doc::Sound(_) | Doc::Asset(_)) | Page::Link(_) | Page::Scripts | Page::Cinematics | Page::Sky) {
        return None;
    }
    let (link, key) = tag::front(app)?;
    let effect = key.group == EFFE;
    if !(effect || alone::opens_alone(key.group)) || frame::tab_of(&link.address, &link.lens) != "effect" {
        return None;
    }
    Some(match tag::entry(app) {
        None => Front::Missing,
        Some(t) if effect => Front::Effect(t.id),
        Some(t) => Front::Alone(t.id),
    })
}

/// One source of a system's particles, or a beam, with the game's own
/// values along each of its curves.
struct Source {
    view: EmitterView,
    lines: Vec<effect_edit::Line>,
    /// What each curve was, for those that were changed.
    was: Vec<Option<Was>>,
}

/// A curve before it was changed.
struct Was {
    bytes: Vec<u8>,
    drive: Option<Drive>,
    shape: Shape,
    line: effect_edit::Line,
}

/// The effect in front, read.
struct Open {
    tag: TagId,
    doc: EffectTag,
    /// The same in each state before this one, the last first.
    before: Vec<EffectTag>,
    needs: Vec<(String, Option<TagId>)>,
    line: Timeline,
    /// The same as the picture reads it.
    read: Effect,
    notes: Vec<Note>,
    /// The items that cannot play, and why.
    wrong: BTreeMap<ItemId, String>,
    /// Why it cannot be changed.
    off: Option<&'static str>,
    sources: RefCell<BTreeMap<(ItemId, usize), Option<Rc<Source>>>>,
}

impl Open {
    fn read(app: &App, tag: TagId) -> Result<Self, String> {
        let tags = app.shown_tags();
        let doc = app.effect(tag)?;
        let line = doc.timeline(&|r| app.effect_lasts(r)).map_err(|e| e.to_string())?;
        let fx::Read::Effect(read) = fx::read(tags, tag)? else { return Err("It is not an effect".to_owned()) };
        let notes = doc.notes().map_err(|e| e.to_string())?;
        let mut wrong: BTreeMap<ItemId, String> = notes.iter().filter_map(|n| Some((n.item?, n.what.clone()))).collect();
        for item in line.items.iter().filter(|i| i.kind != Kind::Push) {
            match &item.reference {
                None => {
                    wrong.entry(item.id).or_insert_with(|| "It has no tag, so nothing plays".to_owned());
                }
                Some(of) if !has(app, of) => {
                    wrong.insert(item.id, format!("{} is not in this level", of.path));
                }
                Some(_) => {}
            }
        }
        let needs = doc.needs().map_err(|e| e.to_string())?.iter().map(|k| {
            let key = format!("{}:{}", tags::defs::fourcc_text(k.group), k.path);
            (key.clone(), crate::app::tag_api::find_tag(tags, &key))
        }).collect();
        Ok(Self { tag, off: tags.refusal(tag), before: app.effect_before(tag), needs, doc, line, read, notes, wrong, sources: RefCell::default() })
    }

    fn item(&self, id: ItemId) -> Option<&effect_edit::Item> {
        self.line.items.iter().find(|i| i.id == id)
    }

    /// How long the clock runs: all of it, or a second of nothing.
    fn length(&self) -> f32 {
        if self.line.items.is_empty() { 1.0 } else { self.line.length.max(TICK) as f32 }
    }

    /// When the event before `event` ends.
    fn ends_before(&self, event: usize) -> f64 {
        event.checked_sub(1).and_then(|n| self.line.events.get(n)).map_or(0.0, |e| e.end)
    }

    /// Source `n` of an item, worked out once.
    fn source(&self, id: ItemId, n: usize) -> Option<Rc<Source>> {
        let mut sources = self.sources.borrow_mut();
        sources.entry((id, n)).or_insert_with(|| self.work_out(id, n).map(Rc::new)).clone()
    }

    fn work_out(&self, id: ItemId, n: usize) -> Option<Source> {
        let view = match id.list {
            List::Particles => self.doc.emitter(id, n).ok()?,
            List::Beams if n == 0 => {
                let of = |curve| self.doc.curve(CurveId { item: id, emitter: None, curve }).ok();
                EmitterView { movement: None, fields: Vec::new(), curves: CurveName::BEAM.into_iter().filter_map(of).collect() }
            }
            _ => return None,
        };
        let lines = view.curves.iter().map(|c| self.doc.line(c.id, value::STEPS).ok()).collect::<Option<_>>()?;
        let was = view.curves.iter().map(|c| self.was(c)).collect();
        Some(Source { view, lines, was })
    }

    /// What a curve was in the last state that has it another way. A state
    /// with something else in the item's place says nothing of it.
    fn was(&self, now: &CurveView) -> Option<Was> {
        let bytes = self.doc.function(now.id).ok()?.to_bytes();
        let kind = self.doc.kind(now.id.item).ok()?;
        self.before.iter().filter(|doc| doc.kind(now.id.item).is_ok_and(|was| was == kind)).find_map(|doc| {
            let (old, line) = (doc.curve(now.id).ok()?, doc.line(now.id, value::STEPS).ok()?);
            let was = Was { bytes: doc.function(now.id).ok()?.to_bytes(), drive: old.drive, shape: old.shape, line };
            (was.bytes != bytes || was.drive != now.drive).then_some(was)
        })
    }
}

/// Whether the level has a tag. Its class may be the one a part is made by.
fn has(app: &App, of: &Reference) -> bool {
    let Ok(group) = <[u8; 4]>::try_from(of.group.as_bytes()) else { return false };
    app.shown_tags().tags().iter().any(|t| t.group == FourCC(group) && t.name.eq_ignore_ascii_case(&of.path))
}

/// What the tag in front read as.
enum Shown {
    Effect(Box<Open>),
    Alone(Box<Alone>),
    /// It does not open, and why.
    Shut(String),
}

#[derive(Default)]
pub(in crate::ui) struct EffectScreen {
    shown: Option<Shown>,
    /// What `shown` was read from.
    of: Option<(TagId, u64, MapKey)>,
    film: Film,
    trial: game::Trial,
    line: Line,
    side: Side,
    alone: AloneSide,
    pick: Pick,
    /// Its changes, its links and its history, as every tag has them.
    beside: tag::side::Panes,
    ready: Option<(usize, Front)>,
    /// Frames until the edit under way is a step of Undo of its own.
    settles: u8,
}

/// The frames after the button or the box is let go: what it writes as it
/// goes is of the same step.
const SETTLES: u8 = 2;

impl EffectScreen {
    /// One drag, or one number typed, is one step of Undo.
    fn settle(&mut self, cx: &mut Cx<'_, '_>) {
        if cx.ui.is_any_item_active() || cx.ui.is_mouse_down(MouseButton::Left) {
            self.settles = SETTLES;
        } else if self.settles > 0 {
            self.settles -= 1;
            if self.settles == 0 && !cx.app.shown_tags().is_sealed() {
                cx.actions.push(Action::Tag(TagAction::Seal));
            }
        }
    }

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
            // The tab `tag.view` tells of follows the page.
            if let Some(tab) = frame::kind_tab(entry.group).and_then(|k| k.rich).filter(|tab| cx.app.tag_fields.tab != *tab) {
                cx.app.tag_fields.tab = tab.to_owned();
            }
            self.beside.sync(cx, &entry);
        }
        self.read(cx.app, at, tag);
        let map = cx.app.art_map();
        if let Some(crate::app::tag_view::PreviewRequest::Effect { game }) = cx.app.tag_views.take_preview(&map, tag) {
            self.trial.show(game);
        }
        if let Some((of, items)) = cx.app.effect_made.take()
            && of == tag
        {
            self.line.pick(&items);
        }
        let length = self.length();
        self.film.step(cx.ui.io().delta_time(), length);
        Some(at)
    }

    /// Reads the tag again when it, or the map it is in, is another.
    fn read(&mut self, app: &App, at: Front, tag: TagId) {
        let now = (tag, app.shown_tags().rev(), app.art_map());
        if self.of.as_ref() == Some(&now) {
            return;
        }
        let other = self.of.as_ref().is_none_or(|(was, _, map)| *was != tag || *map != now.2);
        self.of = Some(now);
        if other {
            self.trial = game::Trial::default();
            self.line.clear();
            self.alone.clear();
        }
        self.alone.follow(app);
        let shown = if matches!(at, Front::Effect(_)) {
            Open::read(app, tag).map_or_else(Shown::Shut, |open| Shown::Effect(Box::new(open)))
        } else {
            Shown::Alone(Box::new(Alone::read(app, tag)))
        };
        let effect = if let Shown::Effect(open) = &shown {
            self.line.keep(open);
            if other {
                self.line.open_first(open);
            }
            Some(open.as_ref())
        } else {
            None
        };
        self.film.follow(app, tag, effect);
        self.shown = Some(shown);
    }

    fn length(&self) -> f32 {
        match &self.shown {
            Some(Shown::Effect(open)) => open.length(),
            Some(Shown::Alone(alone)) => alone.length(&self.alone),
            _ => 1.0,
        }
    }

    /// Nothing is in it: what to do about that.
    fn empty(&mut self, cx: &mut Cx<'_, '_>, tag: TagId, off: Option<&str>) {
        let ui = cx.ui;
        let add = Button::new("effect-add-particles", "Add particles", "Puts a system of particles in it, for you to say which").icon(Icon::Add).tone(Tone::Primary).off(off);
        let from = Button::new("effect-start-from", "Start from another effect\u{2026}", "Puts all that another effect of the level has in this one").off(off);
        let block = Area::here(ui, cx.room).pad(Pad::all(space::EDGE))
            .stick(Stick::Centre, [size::EMPTY_WIDTH, size::SCREEN_THUMB[1]]);
        let mut dock = Dock::new(ui, block);
        dock.gap(space::WORD);
        let width = add.natural(ui) + from.natural(ui) + space::WORD;
        dock.bottom(size::PANE_TITLE, |foot| {
            foot.stick(Stick::Centre, [width, size::BUTTON]).draw(ui, |row| {
                let cells = [Len::Is(add.natural(ui)), Len::REST];
                layout::across(ui, row.size(), &cells, space::WORD, |n, cell| {
                    if n == 0 && add.width(cell.width()).show(ui) {
                        cx.actions.push(line::edit(tag, Edit::Add { kind: Kind::Particles, reference: None, marker: None, at: When::Time(0.0) }, None));
                        self.line.wants_tag = true;
                    }
                    if n == 1 && from.width(cell.width()).show(ui) {
                        self.pick.open(ui, START);
                    }
                });
            });
        });
        dock.fill(|area| {
            feedback::empty(ui, "effect-empty", Icon::Effect, "Nothing in this effect yet", "Drag a particle, light, sound or decal here from the Library.", None, area.size());
        });
        let doc = cx.app.shown_tags();
        if let Some(path) = self.pick.show(ui, doc, START, &[EFFE], "") {
            let from = doc.tags().iter().find(|t| t.group == EFFE && t.name == path).map(|t| t.id);
            cx.actions.extend(from.map(|from| Action::Effect(EffectAction::StartFrom { tag, from })));
        }
    }

    /// What is let go over the picture starts where the clock is.
    fn drops(&self, cx: &mut Cx<'_, '_>, area: Area, open: &Open) {
        let takes = |c: &drag::Carried| match &c.what {
            Cargo::Tag { class, .. } if open.off.is_none() => {
                Some(line::kind_of(class).map(|k| format!("Add {} at {:.2} s", k.label().to_lowercase(), self.film.time)).ok_or_else(|| "An effect has nothing like it".to_owned()))
            }
            Cargo::Tag { .. } => open.off.map(|why| Err(why.to_owned())),
            _ => None,
        };
        let (a, b) = area.corners();
        let Some(got) = drag::land(cx.ui, a, b, takes) else { return };
        if let Cargo::Tag { path, class } = got.what
            && let Some(kind) = line::kind_of(&class)
        {
            let at = When::Time(f64::from(self.film.time));
            cx.actions.push(line::edit(open.tag, Edit::Add { kind, reference: Some(Reference { group: class, path }), marker: None, at }, None));
        }
    }

    fn show_tools(&mut self, cx: &mut Cx<'_, '_>) {
        let from = self.film.from;
        self.film.shows(cx.ui, SHOW_W, || {
            if let Some(Shown::Effect(open)) = &self.shown {
                self.trial.show_menu(cx.ui, cx.app, open, from);
            }
        });
    }

    fn playback(&mut self, cx: &mut Cx<'_, '_>, tag: TagId, wide: bool) {
        let ui = cx.ui;
        let length = self.length();
        let mut nothing = None;
        if let Some(Shown::Effect(open)) = &self.shown {
            nothing = open.line.items.is_empty().then_some("There is nothing in it yet");
            if Tool::new("effect-add", Icon::Add, "Add", "Puts something in the effect where the clock is").key(Bound::None).more().off(open.off).show(ui) {
                menu::open_below(ui, ADD, false);
            }
            if let Some(_list) = menu::popup(ui, ADD) {
                line::adds(cx, open, When::Time(f64::from(self.film.time)));
            }
            bar::gap(ui);
        }
        let still = matches!(&self.shown, Some(Shown::Alone(a)) if a.kind() == Kind::Flare).then_some("A flare has no time of its own");
        if self.trial.game {
            #[cfg(feature = "native")]
            if let Some([at, forward]) = self.trial.tools(ui) {
                cx.actions.push(Action::Effect(EffectAction::Fire { tag, at, forward }));
            }
            #[cfg(not(feature = "native"))]
            let _ = self.trial.tools(ui);
        } else {
            self.film.transport(ui, "effect", length, nothing.or(still));
            bar::gap(ui);
            if wide {
                bar::word(ui, "Speed");
            }
            self.film.speeds(ui, SPEED_W);
        }
        match &self.shown {
            Some(Shown::Effect(_)) => {
                bar::gap(ui);
                if wide {
                    bar::word(ui, "Fired from");
                }
                self.film.fired_from(ui, cx.app, FROM_W);
                if !self.trial.game {
                    bar::next(ui);
                    if Tool::new("effect-again", Icon::Refresh, "Again", "Plays it once more from the start").key(Bound::None).off(nothing).show(ui) {
                        self.film.again();
                    }
                }
            }
            Some(Shown::Alone(alone)) if alone.kind() == Kind::Particles => {
                bar::gap(ui);
                if wide {
                    bar::word(ui, "Seen in");
                }
                if self.alone.played_in(cx, tag, FROM_W) {
                    self.film.go(0.0);
                    self.film.fit();
                }
            }
            _ => {}
        }
    }
}

impl Screen for EffectScreen {
    fn id(&self) -> &'static str {
        "effect"
    }

    fn shows(&self, app: &App, page: Page) -> bool {
        front(app, page).is_some()
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let Some(tag) = front(app, app.front_page()).and_then(Front::tag) else { return Vec::new() };
        let group = app.shown_tags().tag(tag).map_or(EFFE, |t| t.group);
        let mut panes = vec![Pane::new("properties", "Properties", Icon::Settings, Place::Right)];
        // A flare has no time of its own.
        if group != fx::LENS {
            let height = match &self.shown {
                Some(Shown::Effect(open)) if open.tag == tag && self.trial.game => size::EFFECT_TIMELINE_LIVE,
                Some(Shown::Effect(open)) if open.tag == tag && open.line.items.is_empty() => size::EFFECT_TIMELINE_EMPTY,
                _ => size::EFFECT_TIMELINE,
            };
            panes.push(Pane::new("timeline", "Timeline", Icon::Film, Place::Foot).size(height));
        }
        // The picture is the document's, so the pane of one is not here.
        for mut pane in tag::side::panes(group, false).into_iter().filter(|p| p.id != "preview") {
            pane.place = Place::Right;
            panes.push(pane);
        }
        panes
    }

    fn starts_on(&self, place: Place) -> Option<&'static str> {
        match place {
            Place::Left => Some("library"),
            Place::Right => Some("properties"),
            Place::Foot => Some("timeline"),
            Place::Below => None,
        }
    }

    fn note(&self, _app: &App, id: &str) -> Option<String> {
        self.beside.note(id)
    }

    fn pane_title(&self, app: &App, id: &str) -> Option<String> {
        let Some(Shown::Effect(open)) = &self.shown else { return None };
        if id != "properties" || front(app, app.front_page()).and_then(Front::tag) != Some(open.tag) {
            return None;
        }
        let items = self.line.items();
        let [item] = items.as_slice() else { return None };
        let item = open.item(*item)?;
        (item.kind == Kind::Particles).then(|| if self.trial.game { item.name.clone() } else { "Particles".to_owned() })
    }

    fn pane(&mut self, pane: &str, cx: &mut Cx<'_, '_>) {
        let Some(tag) = self.ready(cx).and_then(Front::tag) else { return };
        if pane == "properties" && matches!(self.shown, Some(Shown::Alone(_))) {
            reach(cx, tag);
        }
        match (pane, &self.shown) {
            ("properties", Some(Shown::Effect(open))) => self.side.draw(cx, open, &mut self.line, &self.film, self.trial.game, &self.beside),
            ("properties", Some(Shown::Alone(alone))) => self.alone.draw(cx, alone),
            ("timeline", Some(Shown::Effect(open))) => {
                self.line.live = self.trial.game;
                self.line.draw(cx, open, &mut self.film);
                self.line.keys(cx, open, self.film.time);
                if self.line.wants_tag {
                    cx.show_pane("properties");
                }
            }
            ("timeline", Some(Shown::Alone(alone))) => {
                let length = alone.length(&self.alone);
                self.line.alone(cx, tag, (&alone.name, alone.kind()), &alone.curves(), length, &mut self.film);
            }
            ("properties" | "timeline", _) => super::parts::words_in(cx.ui, "It does not open here"),
            _ => {
                if let Some(entry) = cx.app.shown_tags().tag(tag).cloned() {
                    self.beside.draw(pane, cx, &entry);
                }
            }
        }
    }

    fn bars(&self, app: &App) -> Bars {
        Bars { tools: front(app, app.front_page()).and_then(Front::tag).is_some(), strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        const VIEWS: [(&str, &str); 2] = [("Timeline", "What plays when, over the picture of it"), ("Form", "Every field of the tag, by its name")];
        let Some(tag) = self.ready(cx).and_then(Front::tag) else { return };
        let ui = cx.ui;
        let width = cx.room[0];
        let views = tabs::switch_width(ui, &VIEWS);
        let picture = SHOW_W + view::LIGHT_W + 2.0 * bar::gap_width();
        let beside_views = width >= views + picture + 5.0 * size::TOOL + 2.0 * space::WORD;
        let right = views + if beside_views { picture } else { 0.0 };
        bar::tools(ui, "effect-more", width, right, |end, _| match end {
            bar::End::Left => {
                self.playback(cx, tag, width >= WORDS);
                if !beside_views {
                    bar::gap(ui);
                    self.show_tools(cx);
                    bar::gap(ui);
                    view::light(cx);
                }
            }
            bar::End::Right => {
                if beside_views {
                    self.show_tools(cx);
                    bar::gap(ui);
                    view::light(cx);
                    bar::gap(ui);
                }
                if tabs::switch(ui, "effect-view", &VIEWS, 0) == Some(1) {
                    tag::show(cx.app, "data");
                }
            }
        });
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        // The keys of a tag's form are for its own fields, not for these.
        interact::panel(cx.ui, interact::Panel::Page);
        let Some(at) = self.ready(cx) else { return };
        self.settle(cx);
        if at == Front::Missing {
            return tag::missing(cx);
        }
        let area = Area::here(cx.ui, cx.room);
        let length = self.length();
        match self.shown.take() {
            Some(Shown::Effect(open)) => {
                let room = cx.room;
                if let Some(stage) = self.trial.draw(cx, area, &open, &mut self.film) {
                    stage.draw(cx.ui, |stage| {
                        cx.room = stage.size();
                        if open.line.items.is_empty() {
                            self.empty(cx, open.tag, open.off);
                        } else {
                            let picked = self.line.items();
                            self.film.draw(cx, Of::Effect { open: &open, muted: &self.line.muted, picked: &picked }, length);
                        }
                    });
                }
                cx.room = room;
                self.drops(cx, area, &open);
                self.shown = Some(Shown::Effect(open));
            }
            Some(Shown::Alone(alone)) => {
                match (alone.picture(&self.alone), &alone.read) {
                    (Some(of), _) => self.film.draw(cx, of, length),
                    (None, Err(why)) => shut(cx, why),
                    (None, _) => {}
                }
                self.shown = Some(Shown::Alone(alone));
            }
            Some(Shown::Shut(why)) => {
                shut(cx, &why);
                self.shown = Some(Shown::Shut(why));
            }
            None => {}
        }
    }

    fn status(&self, app: &App) -> Status {
        let Some(tag) = front(app, app.front_page()).and_then(Front::tag) else { return Status::default() };
        let mut cells = tag::cells(app, tag);
        let empty = matches!(&self.shown, Some(Shown::Effect(open)) if open.line.items.is_empty());
        let hint = match &self.shown {
            _ if self.trial.game => "The timeline edits the preview. The running game keeps its own clock.",
            _ if empty => "Drop a particle on the timeline to start it at that moment.",
            Some(Shown::Effect(_)) => "Space plays. Drag the end of a bar to make it last longer.",
            Some(Shown::Alone(alone)) if alone.kind() == Kind::Particles => "Space plays. Press a curve to open it.",
            _ => "Drag to turn it, wheel to go nearer.",
        };
        let clock = if empty { "Nothing to play".to_owned() } else { format!("{:.3} s", self.film.time) };
        cells.insert(0, Cell { id: "clock", words: clock, does: "Where the clock is", acts: false });
        Status { hint: hint.to_owned(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "problems" => cx.app.frame.drawer = Some(frame::Drawer::Problems),
            "live" => tag::show(cx.app, "live"),
            _ => {}
        }
    }
}

fn reach(cx: &mut Cx<'_, '_>, tag: TagId) {
    let tip = Tip::new(tag::reach::WORDS, "What an edit of it changes: one thing, all that uses it on this map, or every map");
    land::property(cx.ui, "effect-reach", tip, None, |w| tag::reach::draw(cx.ui, cx.app, &mut cx.studio.tags, tag, w, Bound::None, cx.actions));
}

/// A tag this screen cannot read, with the way to its fields.
fn shut(cx: &mut Cx<'_, '_>, why: &str) {
    let act = Some(("Open its fields", "Shows every field of the tag by its name"));
    if feedback::empty(cx.ui, "effect-shut", Icon::Warning, "This effect does not open here", why, act, cx.room) {
        tag::show(cx.app, "data");
    }
}

#[cfg(test)]
mod tests;

#[test]
fn effect_lamp_changes_the_level_light_and_keeps_the_preview_in_place() {
    use crate::api::effect::tests::burst_map;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button as Mouse, Step};

    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let (mut app, ..) = crate::app::tag_tests::app_with_registry(
        dir.path(),
        burst_map(),
        tags::registry::Registry::builtin(),
    );
    let mut actions = Vec::new();
    super::parts::open_tag(&mut app, EFFE, r"invented\burst", &mut actions);
    for action in actions {
        app.dispatch(action);
    }
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    for _ in 0..4 {
        h.frame(&mut app, 1.0 / 60.0).unwrap();
    }
    let lit = app.lit();
    let backdrop = app.model_view.backdrop;
    let stage = "screen-effect>##effect-stage";
    let before = h.scene.find(stage).unwrap().0;
    let show = "tools-effect>###effect-show";
    h.step(&mut app, &Step::Click(show.into(), Mouse::Left)).unwrap();
    h.step(&mut app, &Step::Click("###effect-backdrop".into(), Mouse::Left)).unwrap();
    // The first press beside an open list only closes it.
    h.step(&mut app, &Step::Click(show.into(), Mouse::Left)).unwrap();
    for _ in 0..3 {
        h.frame(&mut app, 1.0 / 60.0).unwrap();
    }
    h.step(&mut app, &Step::Click("tools-effect>##world-light".into(), Mouse::Left)).unwrap();
    h.frame(&mut app, 1.0 / 60.0).unwrap();
    assert_ne!(app.lit(), lit);
    assert_eq!(app.model_view.backdrop, backdrop);
    assert_eq!(h.scene.find(stage).unwrap().0, before);
    h.step(&mut app, &Step::Click(show.into(), Mouse::Left)).unwrap();
    assert!(h.scene.find("###effect-backdrop").is_ok());
    assert!(h.scene.find("tools-effect>###effect-view-1").is_ok());
}
