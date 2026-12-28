//! Sound and Decal: a sound with a place of its own, and a mark on a wall or
//! the ground. Each is picked from the pane at the right, the level's own
//! first and then those of the other levels on the player's disc, and goes
//! down where the picture is pressed, as Place puts any piece down. The
//! browser has the level's own: another level's comes in with a package.

#[cfg(feature = "native")]
use level_palettes::Source;
use scenario_edit::BlockKind;

use super::hand::Hand;
use super::parts;
#[cfg(feature = "native")]
use super::pieces;
use crate::app::App;
use crate::app::creatures::plain;
use crate::app::world_tool::WorldTool;
use crate::ui::kit::button::Tool;
use crate::ui::kit::card::{Card, PICTURE_ROW};
use crate::ui::kit::field;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::kit::{bar, feedback, find};
use crate::ui::shell::{Cx, Pane, Place as Side, Status};

/// What a tool puts down, and its words.
struct Is {
    tool: WorldTool,
    block: BlockKind,
    /// Before the path of each: `tag:deca:`.
    class: &'static str,
    icon: Icon,
    name: &'static str,
    does: &'static str,
    /// Its pane, and what stands there.
    pane: &'static str,
    many: &'static str,
    one: &'static str,
}

const SOUND: Is = Is {
    tool: WorldTool::Sound,
    block: BlockKind::SoundScenery,
    class: "tag:ssce:",
    icon: Icon::Sound,
    name: "Sound",
    does: "Puts a sound where you click: a stream, a fire, the wind",
    pane: "sounds",
    many: "Sounds",
    one: "a sound",
};

const DECAL: Is = Is {
    tool: WorldTool::Decal,
    block: BlockKind::Decals,
    class: "tag:deca:",
    icon: Icon::Decal,
    name: "Decal",
    does: "Puts a mark on the wall or the ground you click",
    pane: "decals",
    many: "Decals",
    one: "a decal",
};

/// One that can be picked.
#[derive(Clone, Debug, PartialEq)]
struct Offer {
    /// `tag:deca:<path>`, as `WorldState::piece` names it.
    id: String,
    name: String,
    /// The levels it is in, for one that is not in this.
    from: String,
    here: bool,
}

/// What the browser has not got of another level's.
#[cfg(not(feature = "native"))]
const NOT_HERE: &str = "Not in the browser: those of other levels, which a package brings in. h2studio puts them down";

/// What the list was made from: the open map, how many tags it has, how
/// much came into it, and how many pieces of the disc are known.
type From = (u64, [usize; 3]);

pub(super) struct Marks {
    is: &'static Is,
    find: String,
    /// The piece the picture was armed with.
    armed: Option<String>,
    offers: Option<(From, Vec<Offer>)>,
    /// Why the other levels were not read, until it is tried again.
    #[cfg(feature = "native")]
    why: Option<String>,
}

impl Marks {
    pub(super) fn sound() -> Self {
        Self::new(&SOUND)
    }

    pub(super) fn decal() -> Self {
        Self::new(&DECAL)
    }

    fn new(is: &'static Is) -> Self {
        Self {
            is,
            find: String::new(),
            armed: None,
            offers: None,
            #[cfg(feature = "native")]
            why: None,
        }
    }

    /// The one in hand, when what is in hand is one of these.
    fn held<'a>(&self, app: &'a App) -> Option<&'a str> {
        app.world.piece.as_deref().filter(|p| p.starts_with(self.is.class))
    }

    /// What there is to pick: the level's own first, each once.
    fn list(&mut self, app: &App) -> &[Offer] {
        #[cfg(feature = "native")]
        let others = [app.brought().count(), app.palettes.known().map_or(0, |c| c.entries.len())];
        #[cfg(not(feature = "native"))]
        let others = [0; 2];
        let from = (app.session.world_rev(), [app.tags.tags().len(), others[0], others[1]]);
        if self.offers.as_ref().is_none_or(|(of, _)| *of != from) {
            self.offers = Some((from, offers(app, self.is.class)));
        }
        self.offers.as_ref().map_or(&[], |(_, all)| all)
    }

    /// Where the other levels' would be.
    #[cfg(not(feature = "native"))]
    fn others(&mut self, cx: &mut Cx<'_, '_>, room: f32) {
        row::group(cx.ui, "From other levels");
        feedback::message(cx.ui, feedback::Level::Info, NOT_HERE, room);
    }

    /// The other levels' being read off the disc, or why they are not.
    #[cfg(feature = "native")]
    fn others(&mut self, cx: &mut Cx<'_, '_>, room: f32) {
        if cx.app.palettes.known().is_some() {
            return;
        }
        let ui = cx.ui;
        if self.why.is_none() {
            match cx.app.palettes_stand() {
                Ok((_, reading)) => {
                    let at = reading.unwrap_or_default();
                    row::group(ui, "From other levels");
                    let words = if at.of == 0 { "Reading them off the disc".to_owned() } else { format!("Reading them off the disc: {} of {} maps", at.done, at.of) };
                    feedback::message(ui, feedback::Level::Info, &words, room);
                    crate::perf::keep_drawing("palettes");
                }
                Err(why) => self.why = Some(why),
            }
        }
        if let Some(why) = &self.why {
            row::group(ui, "From other levels");
            feedback::message(ui, feedback::Level::Warning, &format!("They could not be read: {why}"), room);
        }
    }

    fn row(&self, cx: &mut Cx<'_, '_>, offer: &Offer, on: bool, off: Option<&str>) -> bool {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0];
        #[cfg(feature = "native")]
        let picture = if ui.is_rect_visible([w, PICTURE_ROW]) { pieces::picture(cx, &offer.id) } else { None };
        // It draws no picture of a piece: the row has the tool's.
        #[cfg(not(feature = "native"))]
        let picture = None;
        let does = if offer.here { "Each press in the picture puts one down" } else { "Brings it into this level. Each press in the picture puts one down" };
        let note = if offer.here { "In this level" } else { &offer.from };
        let path = offer.id.strip_prefix(self.is.class).unwrap_or(&offer.id);
        let tip = Tip::new(&offer.name, does).note(path);
        let hit = Card { id: &offer.id, tip, note, picture, icon: self.is.icon, selected: on, off }.row(ui, w);
        end_at(ui, [x, y + PICTURE_ROW]);
        hit.clicked
    }
}

/// Every one of `class` the level has.
#[cfg(not(feature = "native"))]
fn offers(app: &App, class: &str) -> Vec<Offer> {
    own(class, paths(app, class), |_| None)
}

/// The path of each tag of `class` the open map has.
fn paths<'a>(app: &'a App, class: &'a str) -> impl Iterator<Item = String> + 'a {
    let group = class.trim_start_matches("tag:").trim_end_matches(':').as_bytes();
    app.tags.tags().iter().filter(move |t| t.group.0 == *group).map(|t| t.name.clone())
}

/// Those at `paths` as the level's own, each once, by the name `named` has
/// for it or the one its path says.
fn own(class: &str, paths: impl Iterator<Item = String>, named: impl Fn(&str) -> Option<String>) -> Vec<Offer> {
    let mut out: Vec<Offer> = paths
        .map(|path| {
            let id = format!("{class}{path}");
            Offer { name: named(&id).unwrap_or_else(|| plain(&path)), from: String::new(), here: true, id }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    out.dedup_by(|a, b| a.id == b.id);
    out
}

/// Every one of `class` the level has, then those of other levels.
#[cfg(feature = "native")]
fn offers(app: &App, class: &str) -> Vec<Offer> {
    let known = app.palettes.known();
    let group = class.trim_start_matches("tag:").trim_end_matches(':');
    let named = |id: &str| known.and_then(|c| c.get(id)).map(|e| e.own_name().to_owned());
    let came = app.brought().filter(|c| c.key.group.0 == *group.as_bytes()).map(|c| c.key.path.clone());
    let mut out = own(class, paths(app, class).chain(came), named);
    let here: std::collections::BTreeSet<String> = out.iter().map(|o| o.id.clone()).collect();
    for e in known.into_iter().flat_map(|c| &c.entries) {
        let of = matches!(&e.source, Source::Tag { group: g, .. } if g == group);
        let id = e.id();
        if of && !here.contains(&id) {
            out.push(Offer { name: e.own_name().to_owned(), from: e.maps.join(", "), here: false, id });
        }
    }
    out
}

impl Hand for Marks {
    fn tool(&self) -> WorldTool {
        self.is.tool
    }

    fn icon(&self) -> Icon {
        self.is.icon
    }

    fn name(&self) -> &'static str {
        self.is.name
    }

    fn does(&self) -> &'static str {
        self.is.does
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        parts::snap(cx);
        bar::gap(ui);
        let on = cx.app.tool_options.gravity;
        let does = "Puts each new one on the ground under it, not where the pointer is";
        if Tool::new("mark-drop", Icon::Drop, "Rest on the ground", does).switch(on).show(ui) {
            cx.app.tool_options.gravity = !on;
        }
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new(self.is.pane, self.is.many, self.is.icon, Side::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let [w, h] = cx.room;
        let [x, y] = ui.cursor_screen_pos();
        let words = format!("Find {}", self.is.one);
        let by = if cfg!(feature = "native") { "By its name or the level it is in" } else { "By its name" };
        field::search(ui, "mark-find", Tip::new(&words, by), &words, &mut self.find, w);
        ui.set_cursor_screen_pos([x, y + size::SEARCH]);
        let typed = self.find.trim().to_owned();
        let fits = |o: &&Offer| typed.is_empty() || find::fits(&format!("{} {} {}", o.name, o.id, o.from), &typed).is_some();
        let found: Vec<Offer> = self.list(cx.app).iter().filter(fits).cloned().collect();
        let on = self.held(cx.app).map(str::to_owned);
        let off = cx.app.session.add_refusal(self.is.block);
        let mut picked = None;
        scroll(ui, "##mark-list", [w, (h - size::SEARCH).max(1.0)], || {
            for (title, here) in [("In this level", true), ("From other levels", false)] {
                let of: Vec<&Offer> = found.iter().filter(|o| o.here == here).collect();
                if of.is_empty() && !(here && typed.is_empty()) {
                    continue;
                }
                row::group(ui, if of.is_empty() { "This level has none of its own" } else { title });
                for offer in of {
                    if self.row(cx, offer, on.as_deref() == Some(offer.id.as_str()), off) {
                        picked = Some(offer.id.clone());
                    }
                }
            }
            if found.is_empty() && !typed.is_empty() {
                let hint = if cfg!(feature = "native") { "Try the level it is in, or its tag" } else { "Try its tag" };
                feedback::empty(ui, "mark-none", Icon::Search, "Nothing by that name", hint, None, [w, 5.0 * size::ROW]);
            }
            self.others(cx, w);
        });
        if picked.is_some() {
            cx.app.world.piece = picked;
        }
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let path = self.held(app)?.strip_prefix(self.is.class)?;
        Some((plain(path), "In hand".to_owned()))
    }

    fn status(&self, app: &App) -> Status {
        let hint = match self.held(app).and_then(|p| p.strip_prefix(self.is.class)) {
            Some(path) => format!("Click to place {}. Esc puts the tool away.", plain(path)),
            None => format!("Pick {} at the right, then click in the picture.", self.is.one),
        };
        Status { hint, cells: Vec::new() }
    }

    fn arms(&self) -> Option<&str> {
        self.armed.as_deref()
    }

    fn put_away(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.disarm();
        self.armed = None;
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        let held = self.held(cx.app).map(str::to_owned);
        let view = &mut cx.studio.viewport;
        if view.modal.is_some() || (view.placing_tag == held && self.armed == held) {
            return;
        }
        match &held {
            Some(piece) => view.arm_tag(piece.clone()),
            None => view.disarm(),
        }
        self.armed = held;
    }
}
