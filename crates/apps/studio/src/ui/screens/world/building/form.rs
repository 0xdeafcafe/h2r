//! The building in hand, at the right: its picture, what is done with it,
//! what can be pulled, its storeys, roof, openings and stairs, what else
//! fits, what is right and wrong with it, and the buildings the map has.

use std::sync::Arc;

use building_chunks::{Kind, Pulls, Puts};
use dear_imgui_rs::Ui;

use super::{OFFER, facts, picture, run, told};
use crate::app::App;
use crate::app::world_tool::{BuildingView, WorldState};
use crate::app::building::{Ask, COUNT, InHand, Like, Move, is_name, pulled};
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::card::{Card, SMALL, SMALL_PICTURE};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Number, TextField};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::rename::{self, Draft};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::screens::world::metres::METRES;
use crate::ui::screens::world::{land, parts};
use crate::ui::shell::Cx;
use crate::viewport::building_tool::Asked;

/// A small card as wide as its picture is not pulled out of shape.
const FIT_W: f32 = SMALL_PICTURE[1] * 1.6;
const WAIT: &str = "Wait for the work that runs";
/// Ends of a storey's height nearer than this are one, in metres.
const STILL: f32 = 0.1;

pub(super) struct Form {
    /// Which parts are open: what can be pulled, the checks, how
    /// it was made, the map's, the storeys, and the openings.
    open: [bool; 6],
    /// Looking at it from higher up.
    above: bool,
    /// The heights of the storeys on their way to the building.
    heights: Vec<land::Draft<f32>>,
    find: String,
    name: Option<Draft<(u64, String)>>,
}

impl Default for Form {
    fn default() -> Self {
        Self { open: [true, false, false, true, true, true], above: false, heights: Vec::new(), find: String::new(), name: None }
    }
}

/// Two buttons side by side across the pane. `draw` has the width of one.
fn pair(ui: &Ui, draw: impl FnOnce(f32, &mut crate::ui::kit::bar::ActionGroup<'_>)) {
    let [x, y] = ui.cursor_screen_pos();
    let inset = space::icon();
    let w = ui.content_region_avail()[0] - 2.0 * space::edge();
    ui.set_cursor_screen_pos([x + space::edge(), y + inset]);
    ui.group(|| crate::ui::kit::bar::action_group_spaced(ui, space::word(), |row| draw(land::half(w), row)));
    let bottom = ui.item_rect_max()[1].max(y + inset + size::button());
    end_at(ui, [x, bottom + inset]);
}

impl Form {
    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>, files: &[String]) {
        let ui = cx.ui;
        scroll(ui, "##building-pane", cx.room, || {
            match cx.app.building.hand().cloned() {
                Some(hand) => self.hand(cx, &hand, files),
                None => {
                    self.name = None;
                    let room = [ui.content_region_avail()[0], 7.0 * size::ROW];
                    let act = Some(("Show buildings", "Brings the pane with the buildings to pick from in front"));
                    let hint = "Pick one under the picture";
                    if feedback::empty(ui, "building-none", Icon::Building, "No building is in hand", hint, act, room) {
                        cx.show_pane(OFFER);
                    }
                }
            }
            self.files(cx, files);
        });
    }

    fn hand(&mut self, cx: &mut Cx<'_, '_>, hand: &Arc<InHand>, files: &[String]) {
        let ui = cx.ui;
        self.look(cx, hand);
        let j = &hand.held.judged;
        let ways = match (j.doors, j.openings.saturating_sub(j.doors)) {
            (0, 0) => "no openings".to_owned(),
            (doors, others) => format!("{doors} ways in, {others} other openings"),
        };
        parts::lines(ui, Icon::Measure, t::TEXT, &format!("{}, {ways}", facts(j)));
        if let Some(why) = cx.app.building.problem() {
            parts::lines(ui, Icon::Warning, t::TEXT, why);
        }
        name(cx, &mut self.name, files);
        acts(cx);

        form::band(ui, "building-parts", "Ends and wings", "", &mut self.open[0]);
        if self.open[0]
            && let Some(asked) = handles(ui, hand, cx.app.building.is_busy())
        {
            run(cx.app, &asked);
        }
        let mut marked = if cx.app.world.building_view == BuildingView::Outside { None } else {
            hand.parts.iter().filter(|p| p.kind == Kind::Storey).nth(cx.app.world.building_floor).map(|p| p.id.clone())
        };
        form::band(ui, "building-storeys", "Storeys and roof", "", &mut self.open[4]);
        if self.open[4]
            && let Some(asked) = self.storeys(ui, hand, cx.app.building.is_busy(), &mut marked)
        {
            run(cx.app, &asked);
        }
        let holes = hand.parts.iter().filter(|p| matches!(p.kind, Kind::Opening | Kind::Stairs)).count();
        form::band(ui, "building-openings", "Openings and stairs", &holes.to_string(), &mut self.open[5]);
        if self.open[5] {
            add(ui, cx.app);
            if let Some(asked) = openings(ui, hand, cx.app.building.is_busy(), &mut marked) {
                run(cx.app, &asked);
            }
        }
        cx.studio.viewport.tools.building.marked = marked;
        let wrong = hand.checks.iter().filter(|c| !c.ok).count();
        let note = if wrong > 0 { format!("{wrong} wrong") } else { String::new() };
        form::band(ui, "building-checks", "Checks", &note, &mut self.open[1]);
        if self.open[1] {
            for check in &hand.checks {
                let icon = if check.ok { Level::Done } else { Level::Warning }.icon();
                parts::lines(ui, icon, t::TEXT, &format!("{}: {}", check.name, check.says));
            }
        }
        form::band(ui, "building-made", "How it was made", "", &mut self.open[2]);
        if self.open[2] {
            let base = &hand.ready.styled.sources[hand.held.base].key;
            parts::lines(ui, Icon::Building, t::TEXT, &format!("Begun as {base}, as the game has it"));
            for did in hand.says() {
                parts::lines(ui, Icon::Extrude, t::TEXT, &did);
            }
        }
    }

    pub(super) fn options(&mut self, ui: &Ui, hand: &InHand, world: &mut WorldState) {
        use crate::ui::kit::{bar, field::Combo, menu::MenuRow};
        let storeys: Vec<_> = hand.parts.iter().filter(|p| p.kind == Kind::Storey).collect();
        if storeys.is_empty() { world.building_view = BuildingView::Outside; return }
        world.building_floor = world.building_floor.min(storeys.len() - 1);
        let views = BuildingView::ALL;
        let tips = ["See the whole building", "Look down into this floor", "See this floor at an angle without its ceiling"];
        Combo::new("building-view", Tip::new("Building preview", "How the right pane shows this building"), world.building_view.label(), 92.0).bar().list(ui, || {
            for (i, view) in views.into_iter().enumerate() {
                if MenuRow::new(&format!("building-view-{i}"), view.label()).mark(world.building_view == view).does(tips[i]).show(ui) {
                    world.building_view = view;
                }
            }
        });
        if world.building_view != BuildingView::Outside && storeys.len() > 1 {
            bar::next(ui);
            let name = hand.called_part(storeys[world.building_floor]);
            Combo::new("building-floor", Tip::new("Floor", "Highlight a floor and show its measurements"), &name, 105.0).bar().list(ui, || {
                for (n, floor) in storeys.iter().enumerate() {
                    if MenuRow::new(&format!("building-floor-{n}"), &hand.called_part(floor)).mark(n == world.building_floor)
                        .does("Show this storey in the preview").show(ui) { world.building_floor = n }
                }
            });
        }
        bar::gap(ui);
    }

    /// The outside or the actual line work between two floors.
    fn look(&mut self, cx: &mut Cx<'_, '_>, hand: &InHand) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let w = (ui.content_region_avail()[0] - 2.0 * space::EDGE).max(1.0);
        let h = (w / 1.6).round();
        if cx.app.world.building_view != BuildingView::Outside && let Some(floor) = hand.parts.iter().filter(|p| p.kind == Kind::Storey).nth(cx.app.world.building_floor) {
            let (low, high) = (floor.block.low, floor.block.high);
            let heights = [hand.frame.point(low)[2], hand.frame.point(high)[2] - 0.001];
            ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
            crate::ui::kit::section_view::show(ui, "##building-section", [w, h], &hand.lines, heights, cx.app.world.building_view == BuildingView::Cutaway);
            end_at(ui, [x, y + h + 2.0 * space::ICON]);
            let size = super::size(std::array::from_fn(|i| high[i] - low[i]));
            let holes = hand.parts.iter().filter(|p| p.kind == Kind::Opening && p.block.low[2] < high[2] && p.block.high[2] > low[2]).count();
            parts::lines(ui, Icon::Building, t::TEXT, &format!("{} · {size} · {holes} openings", hand.called_part(floor)));
            return;
        }
        let shown = picture(cx, "hand", hand.pictures[usize::from(self.above)].as_ref());
        let (name, does) =
            if self.above { ("From above", "Press to see it from its front") } else { ("From its front", "Press to see it from above") };
        ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
        let card = Card { id: "building-look", tip: Tip::new(name, does), note: "", picture: shown, icon: Icon::Building, selected: false, off: None };
        if card.plain(ui, [w, h]).clicked {
            self.above = !self.above;
        }
        end_at(ui, [x, y + h + 2.0 * space::ICON]);
    }

    /// A row for each storey with its height, and one for the roof.
    fn storeys(&mut self, ui: &Ui, hand: &InHand, busy: bool, marked: &mut Option<String>) -> Option<Asked> {
        let mut asked = None;
        let storeys = || hand.parts.iter().filter(|p| p.kind == Kind::Storey);
        self.heights.resize_with(storeys().count(), land::Draft::default);
        for (part, draft) in storeys().zip(&mut self.heights) {
            let (name, id) = (hand.called_part(part), format!("building-{}", part.id));
            let ends = part.ends.map(|high| high * METRES);
            let now = (part.block.high[2] - part.block.low[2]) * METRES;
            let off = busy.then_some(WAIT).or((ends[1] - ends[0] < STILL).then_some("Nothing of it repeats on the way up"));
            let tip = Tip::new(&name, "How high it is, from its floor to the next");
            mark(ui, &part.id, marked, || {
                land::property(ui, &id, tip, None, |w| {
                    let field = format!("{id}-high");
                    let field = Number::new(&field, tip, w).step(0.05, 1).ends(ends).unit("m").off(off);
                    if let Some(high) = draft.show(ui, &now, |high| field.show(ui, high)) {
                        asked = Some(Asked::Height(part.id.clone(), high / METRES));
                    }
                });
            });
        }
        for part in hand.parts.iter().filter(|p| p.kind == Kind::Roof) {
            let tip = Tip::new("Roof", "All that is over the wall of its last storey");
            mark(ui, &part.id, marked, || {
                land::property(ui, "building-roof", tip, None, |w| {
                    if fits_button(ui, &part.id, w, busy) {
                        asked = Some(Asked::Fits(part.id.clone()));
                    }
                });
            });
        }
        asked
    }

    /// What else fits at the handle that was asked for.
    pub(super) fn fits(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let (Some(fitting), Some(hand)) = (cx.app.building.fitting(), cx.app.building.hand()) else { return };
        let handle = fitting.handle.clone();
        let at = hand.called_by(&handle);
        let tip = Tip::new("Find a piece", "Match the change, size or triangle count");
        crate::ui::kit::field::search(ui, "building-fits-find", tip, &format!("Search pieces for {at}"), &mut self.find, cx.room[0]);
        let list: Vec<_> = fitting.list.iter().enumerate().filter_map(|(n, (fit, shown))| {
            let (says, note) = (fit.step.says(), facts(&fit.held.judged));
            (self.find.trim().is_empty() || crate::ui::kit::find::fits(&format!("{says} {note}"), self.find.trim()).is_some())
                .then(|| (n, says, note, shown.clone()))
        }).collect();
        if list.is_empty() {
            let why = if fitting.list.is_empty() { "Nothing else of this style meets it all the way round there" } else { "No matching pieces" };
            land::say(ui, Level::Info, why);
            return;
        }
        let room = [cx.room[0], (cx.room[1] - size::PANE_TOOLS).max(1.0)];
        scroll(ui, "##building-fits", room, || self.cards(cx, &handle, &list));
    }

    pub(super) fn clear_find(&mut self) { self.find.clear() }

    fn cards(&mut self, cx: &mut Cx<'_, '_>, handle: &str, list: &[(usize, String, String, Option<Arc<super::Picture>>)]) {
        let ui = cx.ui;
        let gap = space::ICON;
        let across = (((ui.content_region_avail()[0] - space::EDGE) / (FIT_W + gap)).floor() as usize).max(1);
        let [x, y] = ui.cursor_screen_pos();
        let off = cx.app.building.is_busy().then_some(WAIT);
        let mut pressed = None;
        for (n, (index, says, note, shown)) in list.iter().enumerate() {
            let picture = picture(cx, &format!("fit-{index}"), shown.as_ref());
            ui.set_cursor_screen_pos([x + space::EDGE + (n % across) as f32 * (FIT_W + gap), y + gap + (n / across) as f32 * (SMALL[1] + gap)]);
            let id = format!("building-fit-{index}");
            let tip = Tip::new(says, "Takes it for what is there now").note(note);
            let card = Card { id: &id, tip, note, picture, icon: Icon::Building, selected: false, off };
            if card.small(ui, FIT_W, "").clicked {
                pressed = Some(*index);
            }
        }
        end_at(ui, [x, y + gap + list.len().div_ceil(across) as f32 * (SMALL[1] + gap)]);
        if let Some(n) = pressed.filter(|_| off.is_none()) {
            let done = cx.app.building_step(handle, Move::Swap(n));
            told(cx.app, done);
        }
    }

    /// The buildings the map has a file of.
    fn files(&mut self, cx: &mut Cx<'_, '_>, files: &[String]) {
        if files.is_empty() {
            return;
        }
        let ui = cx.ui;
        form::band(ui, "building-files", "In this map", &files.len().to_string(), &mut self.open[3]);
        if !self.open[3] {
            return;
        }
        let off = cx.app.building.is_busy().then_some(WAIT);
        let mut pressed = None;
        for name in files {
            let id = format!("building-file-{name}");
            let on = cx.app.building.hand().is_some() && cx.app.building.name() == name;
            let row = Row::new(&id, name).icon(Icon::Building).selected(on, cx.focused).does("Takes the building in hand, to change it or stand it again");
            if row.off(off).show(ui).clicked {
                pressed = Some(name);
            }
        }
        if let Some(name) = pressed.filter(|_| off.is_none()) {
            self.name = None;
            let done = cx.app.building_open_file(name);
            told(cx.app, done);
        }
    }
}

/// What its file is called.
fn name(cx: &mut Cx<'_, '_>, draft: &mut Option<Draft<(u64, String)>>, files: &[String]) {
    let ui = cx.ui;
    let name = cx.app.building.name().to_owned();
    let id = (cx.app.session.world_rev(), name.clone());
    let existing = draft.take().filter(|draft| draft.of == id);
    let editing = existing.is_some();
    let mut pending = existing.unwrap_or_else(|| Draft::new(id, &name).unfocused());
    let tip = Tip::new("Name", "What the building's file in the map is called")
        .note("Small letters, digits and dashes").key(Bound::Own("F2"));
    land::property(ui, "building-name", tip, None, |w| {
        let field = TextField::new("building-name-field", tip, "A name", w);
        match pending.show_checked(ui, field, |name| {
            if !is_name(name) {
                return Err("Use up to 48 small letters, digits and dashes, starting with a letter or digit".into());
            }
            rename::unique(name, files.iter().map(String::as_str))
        }) {
            Some(Some(name)) => cx.app.building.rename(name),
            Some(None) => {}
            None => {
                let f2 = rename::focused(ui);
                if f2 {
                    pending.focus();
                }
                if editing || f2 || ui.is_item_active() {
                    *draft = Some(pending);
                }
            }
        }
    });
}

/// What is done with the building as a whole.
fn acts(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let tool = &cx.app.building;
    let (busy, stands, as_is) = (tool.is_busy(), tool.stands().is_some(), tool.is_as_it_stands());
    let bad_name = (!is_name(tool.name())).then(|| "Give it a name of small letters, digits and dashes".to_owned());
    let place_off = if busy {
        Some(WAIT.to_owned())
    } else if as_is {
        Some("The level has it just as it is".into())
    } else {
        bad_name.clone().or_else(|| cx.app.building_place_off())
    };
    let save_off = if busy { Some(WAIT.to_owned()) } else { bad_name };
    let busy = busy.then_some(WAIT);
    pair(ui, |w, buttons| {
        let (words, does) = if stands {
            ("Update", "Builds the map again with the building as it is now")
        } else {
            ("Place", "Builds the map again with the building in it, and joins the ground to it")
        };
        if buttons.show(Button::new("building-place", words, does).tone(Tone::Primary).width(w).off(place_off.as_deref())) {
            let done = cx.app.building_stand();
            if let Some(why) = told(cx.app, done).and_then(|placed| placed.apart) {
                cx.app.info(format!("The ground does not meet the building: {why}"));
            }
        }
        let off = busy.or((!stands).then_some("It is not in the level yet"));
        if buttons.show(Button::new("building-another", "Place another", "Leaves this one where it is, and gives you one more to put down").width(w).off(off)) {
            cx.app.building.stand_another();
        }
    });
    pair(ui, |w, buttons| {
        if buttons.show(Button::new("building-like", "More like this", "Makes other buildings that go on from this one").width(w).off(busy)) {
            let seed = cx.app.building.offer().seed.wrapping_add(1);
            let ask = Ask { seed, count: COUNT, like: Some(Like::Hand), ..Ask::default() };
            let done = cx.app.building_offer(None, ask);
            if told(cx.app, done).is_some() {
                cx.show_pane(OFFER);
            }
        }
        let does = if cfg!(feature = "native") {
            "Writes the building's file into the map's package"
        } else {
            "Keeps the building's file in this browser, with the map's own"
        };
        if buttons.show(Button::new("building-save", "Save", does).width(w).off(save_off.as_deref())) {
            let done = cx.app.building_save(None, false);
            if let Some(at) = told(cx.app, done) {
                cx.app.info(format!("Saved {}", at.display()));
            }
        }
    });
    #[cfg(not(feature = "native"))]
    pair(ui, |w, buttons| {
        let does = "Gives you the building's file. h2studio lists it once it is in a map's sources folder";
        if buttons.show(Button::new("building-download", "Download", does).width(w).off(save_off.as_deref())) {
            let done = cx.app.building_download();
            told(cx.app, done);
        }
        let off = busy.or((!stands).then_some("It is not in the level yet")).or_else(|| cx.app.replace_structure_off());
        let does = "Builds the map again without the building. It stays in hand, and Undo puts it back";
        if buttons.show(Button::new("building-out", "Take it out", does).width(w).off(off)) {
            let done = cx.app.building_take_out();
            told(cx.app, done);
        }
    });
}

/// Asks what else fits at a handle or for a part, `w` wide.
fn fits_button(ui: &Ui, id: &str, w: f32, busy: bool) -> bool {
    let id = format!("building-{id}-fits");
    let fits = Button::new(&id, "What fits", "Shows what else of the style fits here");
    fits.width(w.max(1.0)).beside_field().off(busy.then_some(WAIT)).show(ui)
}

/// Draws the row of the part `id`, which is marked on the picture while the
/// pointer is on it.
fn mark(ui: &Ui, id: &str, marked: &mut Option<String>, draw: impl FnOnce()) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0];
    draw();
    let foot = ui.cursor_screen_pos()[1];
    if ui.is_window_hovered() && ui.is_mouse_hovering_rect([x, y], [x + w, foot]) {
        *marked = Some(id.to_owned());
    }
}

/// The two that add one: the next press on a wall of the building says where.
fn add(ui: &Ui, app: &mut App) {
    let tool = &mut app.building;
    let off = if tool.is_busy() {
        Some(WAIT)
    } else if tool.is_carried() || tool.ghost().is_none() {
        Some("Put the building down first")
    } else {
        None
    };
    pair(ui, |w, buttons| {
        for (puts, id, words, does) in [
            (Puts::Opening, "building-add-opening", "Add an opening", "Then press a wall: shows the doorways and windows that go in there"),
            (Puts::Stairs, "building-add-stairs", "Add stairs", "Then press a wall: shows the stairs and ramps that lead up there"),
        ] {
            let on = tool.adding() == Some(puts);
            let (words, tone) = if on { ("Press on a wall", Tone::Primary) } else { (words, Tone::Plain) };
            if buttons.show(Button::new(id, words, does).tone(tone).width(w).off(off)) {
                tool.add_next((!on).then_some(puts));
            }
        }
    });
}

/// A row for each opening and flight: take it away, and what else fits.
fn openings(ui: &Ui, hand: &InHand, busy: bool, marked: &mut Option<String>) -> Option<Asked> {
    let mut asked = None;
    for part in hand.parts.iter().filter(|p| matches!(p.kind, Kind::Opening | Kind::Stairs)) {
        let (name, id) = (hand.called_part(part), format!("building-{}", part.id));
        let size: [f32; 3] = std::array::from_fn(|k| (part.block.high[k] - part.block.low[k]) * METRES);
        let wide = part.wall.map_or(size[0].max(size[1]), |wall| size[1 - wall.axis.index()]);
        let does = format!("{wide:.1} m wide and {:.1} m high", size[2]);
        mark(ui, &part.id, marked, || {
            land::property(ui, &id, Tip::new(&name, &does), None, |w| {
                let [x, y] = ui.cursor_screen_pos();
                let close = format!("{id}-close");
                let does = "The wall beside it goes on there, as one step of Undo";
                let tool = Tool::new(&close, Icon::Remove, "Take it away", does).side(size::FIELD).off(busy.then_some(WAIT));
                if tool.show(ui) {
                    asked = Some(Asked::Close(part.id.clone()));
                }
                if part.kind == Kind::Opening {
                    let by = size::FIELD + space::ICON;
                    ui.set_cursor_screen_pos([x + by, y]);
                    if fits_button(ui, &part.id, w - by, busy) {
                        asked = Some(Asked::Fits(part.id.clone()));
                    }
                }
            });
        });
    }
    asked
}

/// A row for each handle: less, more, and what else fits.
fn handles(ui: &Ui, hand: &InHand, busy: bool) -> Option<Asked> {
    let mut asked = None;
    for handle in &hand.handles {
        let (name, id) = (hand.called(handle), format!("building-{}", handle.id));
        let does = match handle.pulls {
            Pulls::Joint => "It is open here, and another structure can close it",
            Pulls::Nothing => "Nothing repeats here, but something else may fit",
            Pulls::Bay | Pulls::Storey | Pulls::Stretch => "Drag its arrow on the picture, or press here",
        };
        land::property(ui, &id, Tip::new(&name, does), None, |w| {
            let [x, y] = ui.cursor_screen_pos();
            let mut from = x;
            if !matches!(handle.pulls, Pulls::Joint | Pulls::Nothing) {
                let wait = busy.then_some(WAIT);
                let steps = [
                    ("less", Icon::Remove, -1, handle.drops, "Nothing here can be left out"),
                    ("more", Icon::Add, 1, handle.adds, "Nothing more fits here"),
                ];
                for (way, icon, times, can, why) in steps {
                    ui.set_cursor_screen_pos([from, y]);
                    let (part, words) = (format!("{id}-{way}"), pulled(handle, times));
                    let off = wait.or((!can).then_some(why));
                    let tool = Tool::new(&part, icon, &words, "Changes the building here, as one step of Undo").side(size::FIELD).off(off);
                    if tool.show(ui) {
                        asked = Some(Asked::Pull(handle.id.clone(), times));
                    }
                    from += size::FIELD + space::ICON;
                }
            }
            ui.set_cursor_screen_pos([from, y]);
            if fits_button(ui, &handle.id, x + w - from, busy) {
                asked = Some(Asked::Fits(handle.id.clone()));
            }
        });
    }
    asked
}
