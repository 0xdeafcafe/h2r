//! A building of single pieces (docs/apps/studio/building-tool.md, "From
//! single pieces"): its floors, rooms and open edges in the tree at the left,
//! its shape, the picked room and its checks at the right, and the pieces
//! that fit under the picture. What each press does is
//! `app::building::rooms`'s, the same calls the socket has as `building.*`.

use std::sync::Arc;

use building_rooms::doc::{HEIGHT, Light, MOST_FLOORS, SIDE, Sides};
use building_rooms::{State, stood::EdgeKey};
use building_kit::{Grade, Role, Style};
use dear_imgui_rs::Ui;

use super::{PANE, picture, told};
use crate::app::App;
use crate::app::building::rooms::{Change, InRooms, MORE, Picked};
use crate::app::world_tool::BuildingView;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::card::{BUILDING, Card};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{self, Change as Was, Combo, Number, TextField, Vector};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad, Stick};
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{bar, form, tabs, words};
use crate::ui::screens::world::{land, parts};
use crate::ui::shell::Cx;

const WAIT: &str = "Wait for the work that runs";

/// The drawer's kinds, after all that fits.
const KINDS: [(&str, &[Role]); 8] = [
    ("Walls", &[Role::Wall]),
    ("Doorways", &[Role::Doorway]),
    ("Floors", &[Role::Floor, Role::Bridge]),
    ("Stairs", &[Role::Stairs]),
    ("Roofs", &[Role::Roof]),
    ("Buttresses", &[Role::Buttress]),
    ("Broken", &[Role::Broken]),
    ("Trim", &[Role::Trim, Role::GroundJoin, Role::Lamp]),
];

pub(super) struct Rooms {
    root: bool,
    /// Floors that are folded, by their place.
    folded: Vec<usize>,
    outside: bool,
    edges: bool,
    light: bool,
    shape: bool,
    room: bool,
    checks: bool,
    kind: Option<usize>,
    find: String,
    /// What is typed until it is taken: a floor height, a share, a size.
    height: land::Draft<f32>,
    broken: land::Draft<f32>,
    size: land::Draft<[f32; 3]>,
    name: Option<(u32, String)>,
    seed: Option<String>,
}

impl Default for Rooms {
    fn default() -> Self {
        Self {
            root: true,
            folded: Vec::new(),
            outside: false,
            edges: true,
            light: false,
            shape: true,
            room: true,
            checks: true,
            kind: None,
            find: String::new(),
            height: Default::default(),
            broken: Default::default(),
            size: Default::default(),
            name: None,
            seed: None,
        }
    }
}

/// How well a piece fits, as its card and the picture say it.
pub(crate) fn fits(grade: Option<Grade>) -> &'static str {
    match grade {
        Some(Grade::Exact) => "Exact",
        Some(Grade::Close) => "Close",
        Some(Grade::NeedsTrim) => "Needs trim",
        None => "Begins the room",
    }
}

fn change(app: &mut App, change: Change) {
    let done = app.rooms_change(change);
    told(app, done);
}

fn branch(ui: &Ui, id: &str, name: &str, note: &str, icon: Icon, depth: usize, open: &mut bool) -> bool {
    let hit = Row::new(id, name).tree(depth, Some(*open)).icon(icon).note(note).does("Folds or opens this group").show(ui);
    if let Some(next) = hit.fold.or_else(|| hit.clicked.then_some(!*open)) {
        *open = next;
    }
    *open
}

/// The room that is picked, or that the picked edge or piece is of.
fn room_of(hand: &InRooms, picked: Option<Picked>) -> Option<u32> {
    let of = |piece| hand.building.piece(piece).ok().and_then(|p| p.room);
    match picked? {
        Picked::Room(id) => Some(id),
        Picked::Edge(EdgeKey { piece, .. }) | Picked::Piece(piece) => of(piece),
        Picked::Outside => None,
    }
}

impl Rooms {
    pub(super) fn show_edges(&mut self) {
        (self.root, self.edges) = (true, true);
    }

    /// Outside, Inside or Cutaway, and which floor.
    pub(super) fn options(&mut self, cx: &mut Cx<'_, '_>, hand: &InRooms) {
        let ui = cx.ui;
        let world = &mut cx.app.world;
        world.building_floor = world.building_floor.min(hand.building.floors.len() - 1);
        let views = BuildingView::ALL;
        let choices = [
            (views[0].label(), "Shows the whole building"),
            (views[1].label(), "Shows the rooms of the chosen floor, without their roof"),
            (views[2].label(), "Shows the building up to the chosen floor, the roof cut away"),
        ];
        let on = views.iter().position(|&view| view == world.building_view).unwrap_or_default();
        if let Some(n) = bar::centred(ui, size::field(), || tabs::switch(ui, "building-view", &choices, on)) {
            world.building_view = views[n];
        }
        bar::gap(ui);
        bar::word(ui, "Floor");
        let name = &hand.building.floors[world.building_floor].name;
        let short = name.strip_suffix(" floor").unwrap_or(name);
        Combo::new("building-floor", Tip::new("Floor", "Choose the floor that Inside and Cutaway show"), short, size::COMBO_MIN).bar().list(ui, || {
            for (n, floor) in hand.building.floors.iter().enumerate() {
                let row = MenuRow::new(&format!("building-floor-{n}"), &floor.name).mark(n == world.building_floor).does("Shows this floor").show(ui);
                if row {
                    world.building_floor = n;
                }
            }
        });
        bar::gap(ui);
    }

    /// Its floors, rooms, light and open edges.
    pub(super) fn tree(&mut self, cx: &mut Cx<'_, '_>, hand: &Arc<InRooms>) {
        let ui = cx.ui;
        let picked = cx.app.building.rooms.picked();
        let (b, style) = (&hand.building, hand.pieces.library.style.name.clone());
        let mut pick = None;
        land::inspector(ui, "##building-outline", cx.room, || {
            crate::ui::screens::parts::inset(ui, Pad { top: space::GROUP, ..Pad::default() }, |_| {
                let _bold = words::push_bold(ui);
                branch(ui, "building-rooms-root", cx.app.building.name(), &style, Icon::Building, 0, &mut self.root);
            });
            if !self.root {
                return;
            }
            for (n, floor) in b.floors.iter().enumerate() {
                let rooms: Vec<_> = b.rooms.iter().filter(|r| r.floor == n).collect();
                let mut open = !self.folded.contains(&n);
                let was = open;
                branch(ui, &format!("building-rooms-floor-{n}"), &floor.name, &rooms.len().to_string(), Icon::Room, 1, &mut open);
                if open != was {
                    self.folded.retain(|f| *f != n);
                    if !open {
                        self.folded.push(n);
                    }
                }
                for room in rooms.iter().filter(|_| open) {
                    let id = format!("building-room-{}", room.id);
                    let count = b.count(Some(room.id)).to_string();
                    let row = Row::new(&id, &room.name).tree(2, None).icon(Icon::Room).note(&count)
                        .selected(picked == Some(Picked::Room(room.id)), cx.focused).does("Picks the room. Its number is how many pieces it has");
                    if row.show(ui).clicked {
                        pick = Some(Picked::Room(room.id));
                    }
                }
            }
            let outside = b.count(None).to_string();
            let row = Row::new("building-rooms-outside", "Outside").tree(1, None).icon(Icon::Building).note(&outside)
                .selected(picked == Some(Picked::Outside), cx.focused).does("Picks what stands in no room");
            if row.show(ui).clicked {
                pick = Some(Picked::Outside);
            }
            let openings = openings(hand);
            if !openings.is_empty() && branch(ui, "building-rooms-light", "Light from openings", &openings.len().to_string(), Icon::Light, 1, &mut self.light) {
                for (piece, name) in &openings {
                    let id = format!("building-opening-{piece}");
                    let row = Row::new(&id, name).tree(2, None).icon(Icon::Light)
                        .selected(picked == Some(Picked::Piece(*piece)), cx.focused).does("Picks the doorway that lets light in");
                    if row.show(ui).clicked {
                        pick = Some(Picked::Piece(*piece));
                    }
                }
            }
            if !hand.open.is_empty() && branch(ui, "building-rooms-edges", "Open edges", &hand.open.len().to_string(), Icon::Warning, 1, &mut self.edges) {
                for edge in &hand.open {
                    let id = format!("building-open-{}", edge.key);
                    let row = Row::new(&id, &edge.name).tree(2, None).icon(Icon::Edge)
                        .selected(picked == Some(Picked::Edge(edge.key)), cx.focused).does("Picks the edge and shows the pieces that fit it");
                    if row.show(ui).clicked {
                        pick = Some(Picked::Edge(edge.key));
                    }
                }
            }
        });
        if let Some(picked) = pick {
            if let Picked::Room(id) = picked
                && let Ok(room) = hand.building.room(id)
            {
                cx.app.world.building_floor = room.floor;
            }
            let done = cx.app.rooms_pick(Some(picked));
            told(cx.app, done);
        }
    }

    /// The Building pane: what it is, its shape, the picked room, its checks.
    pub(super) fn pane(&mut self, cx: &mut Cx<'_, '_>, hand: &Arc<InRooms>, styles: &Result<Vec<Style>, String>, name: impl FnOnce(&mut Cx<'_, '_>)) {
        let ui = cx.ui;
        land::inspector(ui, "##building-pane", cx.room, || {
            name(cx);
            self.made_of(cx, hand, styles);
            form::band(ui, "building-shape", "Shape", "", &mut self.shape);
            if self.shape {
                self.shape(cx, hand);
            }
            let picked = room_of(hand, cx.app.building.rooms.picked());
            if let Some(room) = picked.and_then(|id| hand.building.room(id).ok()) {
                form::band(ui, "building-room", &room.name, "", &mut self.room);
                if self.room {
                    self.room(cx, hand, room);
                }
            }
            if !hand.checks.is_empty() {
                form::band(ui, "building-checks", "Checks", "", &mut self.checks);
                for check in hand.checks.iter().filter(|_| self.checks) {
                    let level = match check.state {
                        State::Good => Level::Done,
                        State::Warning => Level::Warning,
                        State::Bad => Level::Error,
                    };
                    land::say(ui, level, &check.says);
                    tips::last(ui, &Tip::new("Check", &check.says));
                }
            }
            if let Some(why) = cx.app.building.rooms.problem().map(str::to_owned) {
                parts::lines(ui, Icon::Warning, t::TEXT, &why);
            }
            stand(cx);
        });
    }

    fn made_of(&mut self, cx: &mut Cx<'_, '_>, hand: &InRooms, styles: &Result<Vec<Style>, String>) {
        let ui = cx.ui;
        let library = &hand.pieces.library;
        let styles = styles.as_deref().unwrap_or_default();
        let names: Vec<&str> = styles.iter().map(|s| s.name.as_str()).collect();
        let on = styles.iter().position(|s| s.key == library.style.key).unwrap_or(0);
        let mut begun = None;
        let off = (!hand.building.pieces.is_empty()).then_some("A building is of one style: begin another to build in another");
        let tip = Tip::new("Built like", "The style whose pieces it is built from");
        land::property(ui, "building-built-like", tip, None, |w| {
            begun = Combo::new("building-built-like", tip, &library.style.name, w).off(off).choose(ui, &names, on);
        });
        if let Some(style) = begun.filter(|n| *n != on).and_then(|n| styles.get(n)) {
            let done = cx.app.rooms_begin(Some(&style.key));
            told(cx.app, done);
        }
        let [ready, all] = cx.app.building.rooms.levels();
        let pieces = words::thousands(library.modules.len());
        let from = if ready < all { format!("{pieces} pieces, {ready} of {all} levels read") } else { format!("{}, {pieces} pieces", library.style.name) };
        super::form::readout(ui, "building-taken-from", "Taken from", "The levels whose pieces are read, and how many pieces they have", &from);
    }

    fn shape(&mut self, cx: &mut Cx<'_, '_>, hand: &InRooms) {
        let ui = cx.ui;
        let b = &hand.building;
        let off = cx.app.building.is_busy().then_some(WAIT);
        let tip = Tip::new("Floors", "How many floors it has. A new one has an empty room; one that goes takes its rooms with it");
        if let Some(count) = land::whole(ui, "building-floors", tip, b.floors.len() as u32, [1, MOST_FLOORS as u32], "") {
            change(cx.app, Change::Floors(count as usize));
        }
        let tip = Tip::new("Floor height", "From one floor to the next. The upper floors move with it");
        land::property(ui, "building-floor-height", tip, None, |w| {
            let field = Number::new("building-floor-height", tip, w).step(0.05, 1).ends(HEIGHT).unit("units").off(off);
            if let Some(high) = self.height.show(ui, &b.floor_height, |high| field.show(ui, high)) {
                change(cx.app, Change::FloorHeight(high));
            }
        });
        let tip = Tip::new("Two sides match", "Mirrored: a piece put on one side comes on the other too, across the middle of the first room");
        let words = ["As they are", "Mirrored"];
        if let Some(n) = land::choice(ui, "building-sides", tip, &words, usize::from(b.sides == Sides::Mirrored)) {
            change(cx.app, Change::Sides(if n == 1 { Sides::Mirrored } else { Sides::Apart }));
        }
        let tip = Tip::new("Broken up", "How many of the edges that Fill closes get a broken piece");
        let share = (b.broken * 100.0).round();
        land::property(ui, "building-broken", tip, None, |w| {
            let field = Number::new("building-broken", tip, w).step(1.0, 0).ends([0.0, 100.0]).unit("%").off(off);
            if let Some(share) = self.broken.show(ui, &share, |share| field.show(ui, share)) {
                change(cx.app, Change::Broken(share / 100.0));
            }
        });
        let tip = Tip::new("Seed", "What Fill open edges draws lots by. The same seed gives the same building");
        let mut text = self.seed.clone().unwrap_or_else(|| b.seed.to_string());
        land::property(ui, "building-seed", tip, None, |w| {
            if TextField::new("building-seed", tip, "A whole number", w).off(off).show(ui, &mut text) {
                self.seed = Some(text.clone());
            }
        });
        if self.seed.is_some()
            && !ui.is_any_item_active()
            && let Some(text) = self.seed.take()
        {
            match text.trim().parse() {
                Ok(seed) => change(cx.app, Change::Seed(seed)),
                Err(_) => cx.app.info("Seed: a whole number from zero upwards"),
            }
        }
        let off = cx.app.rooms_fill_off();
        let more = format!("Show {MORE} more");
        let more = Button::new("building-more", &more, "Fills the open edges again with other seeds, and shows each building. What you put stays").off(off);
        let fill = off.or(hand.open.is_empty().then_some("No edge is open"));
        let fill = Button::new("building-fill", "Fill open edges", "Closes the open edges with pieces that fit, room by room. What you put stays").tone(Tone::Primary).off(fill);
        let done = match land::closing_row(ui, &[more, fill]) {
            Some(0) => cx.app.rooms_more(),
            Some(_) => cx.app.rooms_fill(),
            None => Ok(()),
        };
        told(cx.app, done);
        if let Some(at) = cx.app.building.rooms.progress() {
            land::say(ui, Level::Info, &format!("{}, {} of {}", at.doing, at.done, at.of));
            land::progress(ui, (at.of > 0).then(|| at.done as f32 / at.of as f32));
            land::acts(ui, |_| {
                if Button::new("building-stop", "Stop", "Ends the work, and leaves the building as it is").show(ui) {
                    cx.app.rooms_stop();
                }
            });
        }
    }

    fn room(&mut self, cx: &mut Cx<'_, '_>, hand: &InRooms, room: &building_rooms::Room) {
        let ui = cx.ui;
        let off = cx.app.building.is_busy().then_some(WAIT);
        let tip = Tip::new("Room", "What the room is called").note("Small letters, digits and underscores");
        let mut text = self.name.as_ref().filter(|(id, _)| *id == room.id).map_or_else(|| room.name.clone(), |(_, text)| text.clone());
        land::property(ui, "building-room-name", tip, None, |w| {
            if TextField::new("building-room-name", tip, "A name", w).off(off).show(ui, &mut text) {
                self.name = Some((room.id, text.clone()));
            }
        });
        if !ui.is_any_item_active()
            && let Some((id, text)) = self.name.take()
        {
            change(cx.app, Change::RenameRoom(id, text));
        }
        let tip = Tip::new("Size", "How wide, deep and high the room may get when its edges are filled").note("In units");
        let mut size = None;
        land::property(ui, "building-room-size", tip, None, |width| {
            let field = Vector { id: "building-room-size", tip, width, speed: 0.05, decimals: 1, unit: "", steers: false, change: Was::None, off };
            size = self.size.show(ui, &room.size, |size| field.show(ui, size).changed);
        });
        if let Some(size) = size {
            change(cx.app, Change::Size(room.id, size.map(|x| x.clamp(SIDE[0], SIDE[1]))));
        }

        let floors = floor_materials(hand);
        let short = |name: &str| name.rsplit('\\').next().unwrap_or(name).to_owned();
        let names: Vec<String> = std::iter::once("As the pieces are".to_owned()).chain(floors.iter().map(|m| short(m))).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let on = room.ground.as_ref().and_then(|g| floors.iter().position(|f| f == g)).map_or(0, |n| n + 1);
        let tip = Tip::new("Floor", "What the room's floors are made of");
        if let Some(n) = land::choice(ui, "building-room-floor", tip, &names, on) {
            let ground = n.checked_sub(1).map(|n| floors[n].clone());
            change(cx.app, Change::Ground(room.id, ground));
        }
        let tip = Tip::new("Way in", "How many doorways the room gets when its edges are filled");
        if let Some(count) = land::whole(ui, "building-room-ways", tip, room.ways_in, [0, 8], "doorways") {
            change(cx.app, Change::WaysIn(room.id, count));
        }
        let lights = [(Light::Openings, "Through its openings"), (Light::RoofGap, "Gap in the roof"), (Light::Sky, "Open to the sky")];
        let on = lights.iter().position(|(l, _)| *l == room.light).unwrap_or(0);
        let tip = Tip::new("Light", "Where the room's light comes from when its edges are filled");
        if let Some(n) = land::choice(ui, "building-room-light", tip, &lights.map(|(_, words)| words), on) {
            change(cx.app, Change::Light(room.id, lights[n].0));
        }
        let remove = off.or((hand.building.rooms.len() < 2).then_some("A building has one room or more"));
        let done = land::closing_row(ui, &[
            Button::new("building-room-remove", "Remove room", "Takes the room away with its pieces, as one step of Undo").off(remove),
            Button::new("building-room-add", "Add room", "Adds an empty room beside this one, on the same floor").off(off),
        ]);
        match done {
            Some(0) => change(cx.app, Change::RemoveRoom(room.id)),
            Some(_) => change(cx.app, Change::AddRoom(room.floor)),
            None => {}
        }
    }

    /// The pieces that fit, or the buildings "Show 12 more" made.
    pub(super) fn drawer(&mut self, cx: &mut Cx<'_, '_>, hand: &Arc<InRooms>) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        let rooms = &cx.app.building.rooms;
        let (count, more) = (rooms.offers().len(), rooms.more.len());
        let all = format!("Fits here {}", words::thousands(count));
        let buildings = format!("Buildings {more}");
        let mut words: Vec<&str> = std::iter::once(all.as_str()).chain(KINDS.iter().map(|(name, _)| *name)).collect();
        if more > 0 {
            words.push(&buildings);
        }
        let current = self.kind.map_or(0, |n| n + 1).min(words.len() - 1);
        dock.top(size::PANE_TOOLS, |bar| {
            let wide = bar.columns(&[Len::REST; 2], space::WORD)[1].width().min(size::SHELF_SEARCH);
            bar::pane_bar(ui, "building-pieces-more", bar.width(), wide, |end, w| match end {
                bar::End::Left => {
                    let tips = vec!["Shows only these"; words.len()];
                    if let Some(n) = bar::centred(ui, size::field(), || tabs::choice(ui, "Pieces", &words, &tips, "building-pieces-kind", current, w)) {
                        self.kind = n.checked_sub(1);
                    }
                }
                bar::End::Right => {
                    let tip = Tip::new("Search pieces", "Match a piece's name or how it fits");
                    field::search(ui, "building-pieces-find", tip, "Search pieces", &mut self.find, wide);
                }
            });
        });
        let room = dock.rest();
        if self.kind == Some(KINDS.len()) && more > 0 {
            room.scroll(ui, "##building-more-cards", |column| column.inset(inset(), |body| body.put(|width| more_cards(cx, width, hand))));
            return;
        }
        let list = self.listed(cx.app, hand);
        if !list.is_empty() {
            room.scroll(ui, "##building-pieces", |column| column.inset(inset(), |body| body.put(|width| cards(cx, width, &list))));
            return;
        }
        let rooms = &cx.app.building.rooms;
        let (name, hint, act) = if count > 0 {
            ("No matching pieces", String::new(), Some(("Show all", "Shows all the pieces that fit here")))
        } else if let Some([tried, of]) = rooms.tried() {
            ("Looking for pieces that fit", format!("{} of {} tried", words::thousands(tried), words::thousands(of)), None)
        } else if let Some(why) = rooms.why_none() {
            ("No piece fits", why, None)
        } else {
            ("No edge is picked", "Click a gold edge in the picture, or an edge in the building outline".into(), None)
        };
        if room.draw(ui, |slot| feedback::empty(ui, "building-pieces-empty", Icon::Building, name, &hint, act, slot.size())) == Some(true) {
            self.kind = None;
            self.find.clear();
        }
    }

    /// The offers the drawer shows: their kind, name and how they fit.
    fn listed(&self, app: &App, hand: &InRooms) -> Vec<(usize, String, &'static str)> {
        let roles = self.kind.and_then(|n| KINDS.get(n)).map(|(_, roles)| *roles);
        let find = self.find.trim();
        let offers = app.building.rooms.offers().iter().filter(|o| roles.is_none_or(|r| r.contains(&o.role)));
        let named = offers.map(|o| (o.kind, hand.pieces.names.of(o.kind).to_owned(), fits(o.ways[0].grade)));
        named.filter(|(_, name, fit)| find.is_empty() || crate::ui::kit::find::fits(&format!("{name} {fit}"), find).is_some()).collect()
    }
}

fn inset() -> Pad {
    Pad { bottom: space::GROUP, ..Pad::all(space::EDGE) }
}

/// The doorways light comes in by: their piece, and the room and which.
fn openings(hand: &InRooms) -> Vec<(u32, String)> {
    let library = &hand.pieces.library;
    let own = hand.stood.stands.iter().filter(|s| library.modules[s.module].door.is_some());
    own.map(|s| (s.id, format!("{}, {}", hand.building.called(s.room), hand.pieces.names.of(library.modules[s.module].kind).to_lowercase()))).collect()
}

/// What the style's floors are made of, the most used first.
fn floor_materials(hand: &InRooms) -> Vec<String> {
    const MOST: usize = 24;
    let library = &hand.pieces.library;
    let floors: std::collections::BTreeSet<&str> =
        library.modules.iter().filter(|m| m.role == Role::Floor).map(|m| m.materials[0].name.as_str()).collect();
    let used = library.materials.iter().map(|(m, _)| m.name.as_str()).filter(|name| floors.contains(name));
    used.take(MOST).map(str::to_owned).collect()
}

fn cards(cx: &mut Cx<'_, '_>, width: f32, list: &[(usize, String, &'static str)]) {
    let ui = cx.ui;
    let on = cx.app.building.rooms.piece().map(|p| p.kind);
    let (mut pressed, mut kept) = (None, false);
    layout::flow(ui, width, [space::WORD; 2], &vec![BUILDING; list.len()], |n, slot| {
        let (kind, name, note) = &list[n];
        // A card out of sight is not drawn until it is scrolled to.
        let shown = ui.is_rect_visible(slot.size()).then(|| cx.app.rooms_card(*kind)).flatten();
        let id = format!("building-piece-{kind}");
        let tip = Tip::new(name, "Shows it where it would go. Press it again, or Return, to keep it").note(note);
        let picture = picture(cx, &format!("piece-{kind}"), shown.as_ref());
        let card = Card { id: &id, tip, note, picture, icon: Icon::Building, selected: on == Some(*kind), off: None };
        if card.building(ui, slot.width()).clicked {
            kept = on == Some(*kind);
            pressed = Some(*kind);
        }
    });
    if kept {
        let done = cx.app.rooms_keep();
        told(cx.app, done);
    } else if let Some(kind) = pressed {
        let done = cx.app.rooms_choose(kind, 0);
        told(cx.app, done);
    }
}

fn more_cards(cx: &mut Cx<'_, '_>, width: f32, hand: &Arc<InRooms>) {
    let ui = cx.ui;
    let off = cx.app.building.is_busy().then_some(WAIT);
    let list: Vec<_> = cx.app.building.rooms.more.iter().map(|m| {
        let (b, open) = (&m.hand.building, m.hand.open.len());
        (b.seed, format!("{} pieces, {open} open edges", b.pieces.len()), m.picture.clone(), Arc::ptr_eq(&m.hand, hand))
    }).collect();
    let mut pressed = None;
    layout::flow(ui, width, [space::WORD; 2], &vec![BUILDING; list.len()], |n, slot| {
        let (seed, note, shown, selected) = &list[n];
        let (id, name) = (format!("building-more-{n}"), format!("Seed {seed}"));
        let picture = picture(cx, &format!("more-{n}"), shown.as_ref());
        let tip = Tip::new(&name, "Takes this building in hand, as one step of Undo").note(note);
        let card = Card { id: &id, tip, note, picture, icon: Icon::Building, selected: *selected, off };
        if card.building(ui, slot.width()).clicked {
            pressed = Some(n);
        }
    });
    if let Some(n) = pressed.filter(|_| off.is_none()) {
        let done = cx.app.rooms_open_more(n);
        told(cx.app, done);
    }
}

/// Save, and stand it in the level.
fn stand(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let tool = &cx.app.building;
    let busy = tool.is_busy().then_some(WAIT);
    let place_off = if tool.is_as_it_stands() { Some("The level has it just as it is".to_owned()) } else { cx.app.building_place_off() };
    let place_off = busy.map(str::to_owned).or(place_off);
    let (words, does) = if tool.stands().is_some() {
        ("Update", "Builds the level again with the building as it is now")
    } else {
        ("Place", "Builds the level again with the building in it, and joins the ground to it")
    };
    let hit = land::closing_row(ui, &[
        Button::new("building-save", "Save", "Writes the building's file into the level's package").off(busy),
        Button::new("building-place", words, does).tone(Tone::Primary).off(place_off.as_deref()),
    ]);
    match hit {
        Some(0) => {
            let done = cx.app.building_save(None, false);
            if let Some(at) = told(cx.app, done) {
                cx.app.info(format!("Saved {}", at.display()));
            }
        }
        Some(_) => {
            let done = cx.app.building_stand();
            if let Some(why) = told(cx.app, done).and_then(|placed| placed.apart) {
                cx.app.info(format!("The ground does not meet the building: {why}"));
            }
        }
        None => {}
    }
}

/// The button that begins one, for the pane while none is in hand.
pub(super) fn begin(cx: &mut Cx<'_, '_>, style: Option<&str>) {
    let ui = cx.ui;
    let rooms = &cx.app.building.rooms;
    let [ready, all] = rooms.levels();
    let waits = rooms.is_reading() && rooms.pieces().is_none();
    let off = cx.app.rooms_off().or(cx.app.building.is_busy().then_some(WAIT)).or(waits.then_some("The style's first level is being read"));
    let does = "Begins a building with one empty room, to put together from single pieces of this style";
    let mut pressed = false;
    land::acts(ui, |_| pressed = Button::new("building-begin", "Build from pieces", does).off(off).show(ui));
    if waits {
        land::say(ui, Level::Info, &format!("Reading the pieces, {ready} of {all} levels"));
        land::progress(ui, None);
    }
    if pressed {
        let done = cx.app.rooms_begin(style);
        if told(cx.app, done).is_some() {
            cx.show_pane(PANE);
        }
    }
}

/// Tab, Return and Delete while the picture or the drawer has them.
pub(super) fn keys(cx: &mut Cx<'_, '_>) {
    use dear_imgui_rs::Key;
    let ui = cx.ui;
    if ui.io().want_text_input() || ui.is_any_item_active() || cx.app.building.rooms().is_none() {
        return;
    }
    let is_down = |key| ui.is_key_pressed_with_repeat(key, false);
    if is_down(Key::Tab) {
        cx.app.rooms_next(if ui.io().key_shift() { -1 } else { 1 });
    }
    if (is_down(Key::Enter) || is_down(Key::KeypadEnter)) && cx.app.rooms_keep_off().is_none() {
        let done = cx.app.rooms_keep();
        told(cx.app, done);
    }
    if is_down(Key::Delete)
        && let Some(Picked::Piece(id)) = cx.app.building.rooms.picked()
    {
        let done = cx.app.rooms_take_away(id);
        told(cx.app, done);
    }
}
