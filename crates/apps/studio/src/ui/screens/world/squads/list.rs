//! The Squads pane under the picture: every squad, area, order and group of
//! the level as a row, what is wrong with them, and who is in the running
//! game (docs/apps/studio/encounters.md, "The tool").

use dear_imgui_rs::{Key, MouseButton};
use scenario_edit::encounters::{EncounterState, Finding, Target};

use super::super::parts::SEARCH_W;
use super::form::{new_area, thing_menu};
use super::names::{self, Names, TEAMS, severity_icon};
use crate::app::encounters::{Placing, fresh_name, removal_off};
use crate::app::encounters_live::Snapshot;
#[cfg(feature = "native")]
use crate::app::encounters_live::datum_of;
use crate::app::EncounterAction as Do;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{self, TextField};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::rename::{self, Draft};
use crate::ui::kit::row::{self, Column};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::{bar, feedback, find, menu, tabs};

const VIEWS: [(&str, &str); 6] = [
    ("Squads", "Who fights in the level"),
    ("Areas by zone", "Where squads can stand"),
    ("Orders", "Which areas squads are sent to"),
    ("Groups", "Squads that scripts and orders take together"),
    ("Problems", "What is wrong with them, and with where they go"),
    ("In the game", "Who is alive in the running game, and what they do"),
];
const SQUADS: usize = 0;
const AREAS: usize = 1;
const PROBLEMS: usize = 4;
const GAME: usize = 5;


#[derive(Default)]
pub(super) struct List {
    view: usize,
    /// The column sorted by, and whether from the top down. With none the
    /// rows are in the map's order.
    sorted: Option<(usize, bool)>,
    /// What is typed in the last line.
    typed: String,
    pub(super) naming: Option<Draft<Target>>,
    /// What was picked when its row was last brought into view.
    seen: Option<(usize, Target)>,
}

/// What the pane is drawn from.
pub(super) struct Shown<'a> {
    pub app: &'a crate::app::App,
    pub ui: &'a dear_imgui_rs::Ui,
    pub state: &'a EncounterState,
    pub names: &'a Names,
    pub findings: &'a [Finding],
    pub selected: Option<Target>,
    /// The running game's, while it is read.
    pub game: Option<&'a Snapshot>,
    pub events: &'a crate::app::events::EventsNow,
    pub callers: &'a std::collections::BTreeMap<String, Vec<(usize, usize)>>,
    /// Why the running game can't be read.
    pub no_game: Option<&'a str>,
    /// Why nothing can be added.
    pub full: Option<&'a str>,
    pub search: &'a mut String,
    pub focused: bool,
    pub acts: &'a mut Vec<Do>,
    /// Why nobody can be taken over now, and the live one who was asked for.
    #[cfg(feature = "native")]
    pub take_off: Option<&'a str>,
    #[cfg(feature = "native")]
    pub take: Option<u32>,
}

struct Entry {
    /// Its place in the map's order, which its id has.
    n: usize,
    icon: Icon,
    target: Option<Target>,
    cells: Vec<String>,
}

const fn col(title: &'static str, width: f32) -> Column<'static> {
    Column { title, width, right: false }
}

fn columns(view: usize) -> &'static [Column<'static>] {
    const SQUAD: [Column<'static>; 7] = [
        col("Squad", 0.0),
        col("Members", size::VALUE_ROW_NUMBER),
        col("Team", size::FACT_LABEL[0]),
        col("Character", size::FACT_LABEL[0]),
        col("Weapon", 0.0),
        col("Order", 0.0),
        col("Called by", 0.0),
    ];
    const AREA: [Column<'static>; 3] = [col("Name", 0.0), col("Zone", 0.0), col("Firing points", size::LABEL_W)];
    const ORDER: [Column<'static>; 4] = [col("Name", 0.0), col("Primary areas", 0.0), col("Secondary areas", 0.0), col("Squads", size::VALUE_ROW_NUMBER)];
    const GROUP: [Column<'static>; 4] = [col("Name", 0.0), col("In", 0.0), col("Order", 0.0), col("Squads", size::VALUE_ROW_NUMBER)];
    const WRONG: [Column<'static>; 2] = [col("What is wrong", 0.0), col("Of", size::FACT_LABEL[1] + size::TOOL)];
    const LIVE: [Column<'static>; 4] = [col("Squad", 0.0), col("Does", 0.0), col("Combat", size::FACT_LABEL[0]), col("Looks at", size::FACT_LABEL[1])];
    match view {
        SQUADS => &SQUAD,
        AREAS => &AREA,
        2 => &ORDER,
        3 => &GROUP,
        PROBLEMS => &WRONG,
        _ => &LIVE,
    }
}

impl List {
    pub(super) fn problems(&mut self) {
        self.turn(PROBLEMS);
    }

    fn turn(&mut self, view: usize) {
        if self.view != view {
            (self.view, self.sorted) = (view, None);
            self.naming = None;
        }
    }

    pub(super) fn show(&mut self, s: &mut Shown<'_>, room: [f32; 2]) {
        let mut pane = Dock::new(s.ui, Area::here(s.ui, room));
        pane.top(size::PANE_TOOLS, |area| self.tools(s, area.width()));
        pane.fill(|body| self.body(s, body));
    }

    fn body(&mut self, s: &mut Shown<'_>, body: Area) {
        let mut all = entries(self.view, s);
        if matches!(self.view, SQUADS | AREAS | GAME) {
            all.retain(|entry| entry.target.is_none_or(|t| super::visible(s.app, t)));
            if self.view == SQUADS {
                for entry in &mut all {
                    entry.cells.push(entry.target.and_then(|t| super::structure(s.app, t)).unwrap_or_default());
                }
            }
        }
        let searched = !s.search.trim().is_empty();
        if searched {
            let typed = s.search.trim();
            all.retain(|e| find::fits(&e.cells.join(" "), typed).is_some());
        }
        self.naming.take_if(|draft| !all.iter().any(|entry| entry.target == Some(draft.of)));
        if all.is_empty() && self.empty(s, searched, body.size()) {
            return;
        }
        self.rows(s, all, body);
    }

    fn tools(&mut self, s: &mut Shown<'_>, w: f32) {
        let ui = s.ui;
        bar::pane_bar(ui, "squads-tools", w, SEARCH_W, |end, room| match end {
            bar::End::Left => {
                // The room of the most tools a list has is kept in all of
                // them, so the lists fold into one field in all or in none.
                let tools = bar::gap_width() + 5.0 * size::TOOL + 4.0 * bar::next_width();
                let [names, does] = [VIEWS.map(|v| v.0), VIEWS.map(|v| v.1)];
                if let Some(view) = tabs::choice(ui, "List", &names, &does, "squads-view", self.view, (room - tools).max(size::COMBO_MIN)) {
                    self.turn(view);
                    // Reading the game starts with the first look at it.
                    if view == GAME && s.game.is_none() && s.no_game.is_none() {
                        s.acts.push(Do::Live(true));
                    }
                }
                bar::gap(ui);
                let e = &s.state.now;
                if self.view == AREAS {
                    if Tool::new("squads-add-zone", Icon::Layers, "Add a zone", "Adds a zone with one area, for firing points").off(s.full).show(ui) {
                        let name = fresh_name("zone", e.zones.iter().map(|z| z.name()));
                        let made = Target::Area(e.zones.len(), 0);
                        s.acts.extend([Do::AddZone { name }, Do::Select(Some(made)), Do::Arm(Some(Placing::Position))]);
                    }
                } else {
                    let does = "Adds a squad with nobody in it. Then press on the ground where each one stands";
                    if Tool::new("squads-add", Icon::Add, "Add a squad", does).off(s.full).show(ui) {
                        self.turn(SQUADS);
                        s.acts.extend(new_squad(e, "squad"));
                    }
                }
                bar::next(ui);
                let picked = s.selected;
                let none = picked.is_none().then_some("Pick something first");
                let off = none.or_else(|| picked.and_then(|t| removal_off(s.state, t)));
                let delete = Tool::new("squads-delete", Icon::Delete, "Delete", "Takes what is picked out").key(Bound::Own("Delete")).off(off);
                if delete.show(ui) && let Some(target) = picked {
                    s.acts.push(Do::Remove(target));
                }
                bar::next(ui);
                let go = Tool::new("squads-go", Icon::Target, "Go to it", "Brings the camera to what is picked").key(Bound::Own("F")).off(none);
                if go.show(ui) && let Some(target) = picked {
                    s.acts.push(Do::Frame(target));
                }
                // What one list alone has comes after what they all have.
                if self.view == AREAS || self.view == PROBLEMS {
                    bar::next(ui);
                    let off = (!s.findings.iter().any(|f| f.bindable)).then_some("Every firing point has the ground it stands on");
                    let does = "Gives every firing point of the level the piece of walkable ground it stands on";
                    if Tool::new("squads-bind", Icon::Link, "Bind to the walkable ground", does).off(off).show(ui) {
                        s.acts.push(Do::Bind { zone: None });
                    }
                }
                if self.view == AREAS {
                    bar::next(ui);
                    let zone = match s.selected {
                        Some(Target::Zone(z) | Target::Area(z, _) | Target::Position(z, _)) => Some(z),
                        _ => None,
                    };
                    let off = s.full.or(zone.is_none().then_some("Pick a zone or one of its areas first"));
                    let add = Tool::new("squads-add-area", Icon::Add, "Add an area", "Adds an area to the picked zone").off(off);
                    if add.show(ui) && let Some(z) = zone {
                        s.acts.push(new_area(e, z));
                    }
                }
                if self.view == GAME {
                    bar::next(ui);
                    let live = s.app.encounters.live.is_on();
                    let off = s.no_game.filter(|_| !live);
                    let does = "Shows who is alive in the running game, where they are and what they do";
                    if Tool::new("squad-live", Icon::Show, "In the game", does).switch(live).off(off).show(ui) {
                        s.acts.push(Do::Live(!live));
                    }
                }
            }
            bar::End::Right => {
                let words = match self.view {
                    SQUADS => "Search squads",
                    AREAS => "Search areas",
                    2 => "Search orders",
                    3 => "Search groups",
                    PROBLEMS => "Search problems",
                    _ => "Search live squads",
                };
                let tip = Tip::new(words, "Finds a row by any word in it");
                field::search(ui, "squads-find", tip, words, s.search, SEARCH_W);
            }
        });
    }

    /// What stands where the rows would. False when the rows are drawn all
    /// the same, for the line that adds one.
    fn empty(&self, s: &mut Shown<'_>, searched: bool, room: [f32; 2]) -> bool {
        let ui = s.ui;
        if searched {
            if feedback::empty(ui, "squads-no-match", Icon::Search, "Nothing matches", "Try a name or a weapon", Some(("Show all", "Empties the search")), room) {
                s.search.clear();
            }
            return true;
        }
        let read = s.game.and_then(|g| g.error.as_deref());
        let off = s.game.is_some_and(|g| g.globals["on"] == false);
        let (icon, words, hint, act) = match self.view {
            SQUADS => return false,
            AREAS => {
                let act = s.full.is_none().then_some(("Add a zone", "Adds one with an area, for you to put firing points in"));
                (Icon::Layers, "No areas yet", "A squad stands and fights at an area's firing points", act)
            }
            2 => (Icon::List, "The level has no orders", "Squads stay in the zone they start in", None),
            3 => (Icon::Group, "The level has no squad groups", "Each squad is on its own", None),
            PROBLEMS => (Icon::Done, "Nothing is wrong", "Every squad comes out, and every firing point is on walkable ground", None),
            _ => match (s.no_game, s.game) {
                (Some(why), None) => (Icon::Play, "No game is running", why, None),
                (None, None) => (Icon::Play, "The game is not being read", "Shows who is alive in it", Some(("Read the game", "Reads who is in the running game twice a second"))),
                (_, Some(_)) if read.is_some() => (Icon::Warning, "The game could not be read", read.unwrap_or_default(), None),
                (_, Some(g)) if g.when.is_none() => (Icon::Play, "Reading the game", "", None),
                _ if off => (Icon::Warning, "Nobody thinks in the game", "A script or the console turned the AI off", None),
                _ => (Icon::Squad, "Nobody is alive in the game", "They show here as they come out", None),
            },
        };
        if feedback::empty(ui, "squads-none", icon, words, hint, act, room) {
            if self.view == AREAS {
                let name = fresh_name("zone", std::iter::empty());
                s.acts.extend([Do::AddZone { name }, Do::Select(Some(Target::Area(0, 0))), Do::Arm(Some(Placing::Position))]);
            } else {
                s.acts.push(Do::Live(true));
            }
        }
        true
    }

    fn rows(&mut self, s: &mut Shown<'_>, mut all: Vec<Entry>, body: Area) {
        let ui = s.ui;
        let mut table = Dock::new(ui, body);
        let mut columns = columns(self.view).to_vec();
        if self.view == SQUADS && s.app.areas.rendered.cached().is_some_and(|l| l.len() > 1) {
            columns.push(col("BSP", size::LABEL_W));
        }
        let columns = columns.as_slice();
        self.sorted = self.sorted.filter(|(by, _)| *by < columns.len());
        if let Some(by) = table.top(size::BAND, |_| row::table_head(ui, "squads-by", columns, self.sorted)).flatten() {
            // A third press gives the map's order back.
            self.sorted = match self.sorted {
                Some((was, true)) if was == by => Some((by, false)),
                Some((was, false)) if was == by => None,
                _ => Some((by, true)),
            };
        }
        if let Some((by, down)) = self.sorted {
            sort(&mut all, by, down);
        }
        // What was picked elsewhere is brought into view once.
        let here = picked_in(self.view, s.state, s.selected);
        let now = here.map(|t| (self.view, t));
        let bring = now != self.seen;
        self.seen = now;
        let view = if self.view == AREAS { "areas".to_owned() } else { VIEWS[self.view].0.to_lowercase().replace(' ', "-") };
        table.rest().scroll(ui, "##squad-rows", |col| col.put(|w| {
            for entry in &all {
                let id = format!("{view}-{}", entry.n);
                if let Some(target) = entry.target
                    && names::rename_row(ui, s.state, target, &id, &mut self.naming, s.acts)
                {
                    continue;
                }
                let cells: Vec<&str> = entry.cells.iter().map(String::as_str).collect();
                let picked = entry.target.is_some() && entry.target == here;
                let on = row::TableRow::Dense.show_with(ui, &id, Some(entry.icon), columns, &cells, picked, s.focused, None);
                if picked && bring && !ui.is_item_visible() {
                    ui.set_scroll_here_y(0.5);
                }
                let Some(target) = entry.target else {
                    #[cfg(feature = "native")]
                    if self.view == GAME
                        && let Some(_menu) = menu::context(ui, &id, &on)
                    {
                        take_row(s, GAME, entry.n);
                    }
                    continue;
                };
                if on.hovered && self.view == SQUADS
                    && let Some(index) = s.app.encounter_bsp(target)
                {
                    crate::ui::areas::bsp_tip(s.app, &on, index, cells.first().copied().unwrap_or(""));
                }
                let twice = on.hovered && ui.is_mouse_double_clicked(MouseButton::Left);
                if on.clicked || twice {
                    s.acts.push(Do::Select(Some(target)));
                }
                let placed = self.view == PROBLEMS && s.findings.get(entry.n).is_some_and(|f| f.at.is_some());
                if twice || (on.clicked && placed) {
                    s.acts.push(Do::Frame(target));
                }
                let off = removal_off(s.state, target);
                if off.is_none() && self.view != GAME && (on.key(ui, Key::Delete) || on.key(ui, Key::Backspace)) {
                    s.acts.push(Do::Remove(target));
                }
                let can_rename = self.view < PROBLEMS && names::can_rename(target);
                let mut naming = can_rename && rename::requested(ui, &on);
                if let Some(_menu) = menu::context(ui, &id, &on) {
                    if can_rename {
                        naming |= names::rename_menu(ui);
                    }
                    #[cfg(feature = "native")]
                    if matches!(self.view, SQUADS | GAME) {
                        take_row(s, self.view, entry.n);
                    }
                    thing_menu(ui, target, off, s.acts);
                }
                if naming {
                    self.naming = names::draft(s.state, target);
                }
            }
            if self.view != SQUADS || s.full.is_some() {
                return;
            }
            let tip = Tip::new("New squad", "Type its name and press Return");
            TextField::new("squad-new", tip, "Type here to add a squad", w).show(ui, &mut self.typed);
            if ui.is_item_deactivated_after_edit() {
                let name = std::mem::take(&mut self.typed);
                if !name.trim().is_empty() {
                    s.acts.extend(named_squad(&s.state.now, name.trim()));
                }
            }
        }));
    }
}

/// The live character of row `n` of `view`: themselves, or the first alive
/// of the squad.
#[cfg(feature = "native")]
fn alive(game: &Snapshot, view: usize, n: usize) -> Option<u32> {
    let one = if view == GAME { game.actors.get(n) } else { game.actors.iter().find(|a| a.squad == Some(n) && a.unit.is_some()) };
    u32::from_str_radix(&datum_of(one?.unit.as_deref()?)?, 16).ok()
}

/// **Take over** in the menu of one who is alive, or of their squad.
#[cfg(feature = "native")]
fn take_row(s: &mut Shown<'_>, view: usize, n: usize) {
    let unit = s.game.and_then(|game| alive(game, view, n));
    let off = s.take_off.or(match (s.game, unit) {
        (None, _) => Some("Press In the game first, which reads who is alive"),
        (_, None) => Some("Nobody of it is alive in the level now"),
        _ => None,
    });
    let does = if view == GAME { "You are them in the running level, until you press Escape" } else { "You are the first of it who is alive, until you press Escape" };
    if menu::MenuRow::new("squad-take-over", "Take over").does(does).icon(Icon::Players).off(off).show(s.ui) {
        s.take = unit;
    }
}

/// The row of `view` that stands for what is picked: a member's is its
/// squad, a firing point's its area.
fn picked_in(view: usize, state: &EncounterState, selected: Option<Target>) -> Option<Target> {
    match selected {
        Some(Target::Start(s, _)) if view != PROBLEMS => Some(Target::Squad(s)),
        Some(Target::Position(z, _)) if view == AREAS => {
            Some(crate::viewport::encounters::area_of(state, selected).map_or(Target::Zone(z), |(z, a)| Target::Area(z, a)))
        }
        other => other,
    }
}

fn new_squad(e: &scenario_edit::encounters::Encounters, prefix: &str) -> [Do; 2] {
    [Do::AddSquad { name: fresh_name(prefix, e.ai_names()) }, Do::Arm(Some(Placing::Start))]
}

/// One called `name`, or `name_0` when there is one of that name.
fn named_squad(e: &scenario_edit::encounters::Encounters, name: &str) -> [Do; 2] {
    if e.ai_names().any(|n| n.eq_ignore_ascii_case(name)) {
        return new_squad(e, name);
    }
    [Do::AddSquad { name: name.to_owned() }, Do::Arm(Some(Placing::Start))]
}

/// By a column's words, or by its numbers when it has only those.
fn sort(all: &mut [Entry], by: usize, down: bool) {
    let number = |e: &Entry| e.cells[by].parse::<f32>().ok();
    if all.iter().all(|e| number(e).is_some()) {
        all.sort_by(|a, b| number(a).unwrap_or(0.0).total_cmp(&number(b).unwrap_or(0.0)));
    } else {
        all.sort_by_key(|e| e.cells[by].to_lowercase());
    }
    if !down {
        all.reverse();
    }
}

fn entries(view: usize, s: &Shown<'_>) -> Vec<Entry> {
    let (state, names) = (s.state, s.names);
    let e = &state.now;
    let wrong = |target| names::wrong(s.findings).any(|f| f.target.is_some_and(|of| names::concerns(state, target, of)));
    let entry = |n: usize, target: Target, cells: Vec<String>| {
        let icon = if wrong(target) { Icon::Warning } else { names::icon(target) };
        Entry { n, icon, target: Some(target), cells }
    };
    match view {
        SQUADS => (0..e.squads.len())
            .map(|i| {
                let q = &e.squads[i];
                let team = team(&q.raw);
                let cells = vec![
                    q.name(),
                    q.starts.len().to_string(),
                    team,
                    names.character(q.character()),
                    names.weapon(q.weapon()),
                    names.order(q.order()),
                    s.callers.get(&q.name().to_ascii_lowercase()).map_or_else(|| {
                        use crate::app::events::Reading;
                        match &s.events.reading {
                            Reading::Unread => "Script unread".into(),
                            Reading::NoScript => "No script open".into(),
                            Reading::BuiltIn(_) => "Built-in game".into(),
                            Reading::Ready => "No event".into(),
                        }
                    }, |uses| {
                        uses.iter().map(|(i, _)| s.events.list.events[*i].name.as_str()).collect::<Vec<_>>().join(", ")
                    }),
                ];
                entry(i, Target::Squad(i), cells)
            })
            .collect(),
        AREAS => {
            let mut all = Vec::new();
            for (z, zone) in e.zones.iter().enumerate() {
                let cells = vec![zone.name(), names::count(zone.areas.len(), "area"), zone.positions.len().to_string()];
                all.push(entry(all.len(), Target::Zone(z), cells));
                for a in 0..zone.areas.len() {
                    let points = zone.area_positions(a).len().to_string();
                    let cells = vec![zone.area_name(a).unwrap_or_default(), zone.name(), points];
                    all.push(entry(all.len(), Target::Area(z, a), cells));
                }
            }
            all
        }
        2 => (0..e.orders.len())
            .map(|i| {
                let o = &e.orders[i];
                let goes = |refs: &[scenario_edit::encounters::AreaRef]| {
                    let all: Vec<String> = refs.iter().filter_map(|r| names::area(state, r.zone, r.area)).collect();
                    if all.is_empty() { "\u{2014}".to_owned() } else { all.join(", ") }
                };
                let squads = e.squads.iter().filter(|q| usize::try_from(q.order()).ok() == Some(i)).count();
                entry(i, Target::Order(i), vec![o.name(), goes(&o.primary), goes(&o.secondary), squads.to_string()])
            })
            .collect(),
        3 => (0..e.groups.len())
            .map(|i| {
                let whole = Target::Group(i);
                let index = |field| match e.get(whole, field) {
                    Ok(scenario_edit::encounters::Val::Int(v)) => v as i16,
                    _ => -1,
                };
                let squads = e.squads.iter().filter(|q| usize::try_from(q.group()).ok() == Some(i)).count();
                let cells = vec![names.group(i as i16), names.group(index("parent")), names.order(index("initial_orders")), squads.to_string()];
                entry(i, whole, cells)
            })
            .collect(),
        PROBLEMS => s
            .findings
            .iter()
            .enumerate()
            .map(|(n, f)| {
                let of = f.target.map_or_else(|| "The level".to_owned(), |t| names::title(state, names, t).0);
                Entry { n, icon: severity_icon(f.severity), target: f.target, cells: vec![f.message.clone(), of] }
            })
            .collect(),
        _ => s.game.map(|g| live(g, state)).unwrap_or_default(),
    }
}

fn team(raw: &[u8]) -> String {
    let team = scenario_edit::encounters::fields(Target::Squad(0)).iter().find(|f| f.name == "team").map(|f| f.read(raw));
    match team {
        Some(scenario_edit::encounters::Val::Int(v)) => {
            usize::try_from(v).ok().and_then(|n| TEAMS.get(n)).map_or_else(|| v.to_string(), |words| (*words).to_owned())
        }
        _ => String::new(),
    }
}

/// Who is alive in the running game. A row picks their squad.
fn live(game: &Snapshot, state: &EncounterState) -> Vec<Entry> {
    let squads = &state.now.squads;
    game.actors
        .iter()
        .enumerate()
        .map(|(n, a)| {
            let squad = a.squad.filter(|s| *s < squads.len());
            let cells = vec![
                squad.map_or_else(|| "No squad".to_owned(), |s| squads[s].name()),
                a.behavior.clone().unwrap_or_else(|| "idle".to_owned()),
                a.combat_status.map(|c| c.to_string()).unwrap_or_default(),
                a.focus.clone().unwrap_or_else(|| "\u{2014}".to_owned()),
            ];
            Entry { n, icon: Icon::Encounter, target: squad.map(Target::Squad), cells }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(n: usize, words: &str, number: &str) -> Entry {
        Entry { n, icon: Icon::Squad, target: None, cells: vec![words.into(), number.into()] }
    }

    #[test]
    fn a_column_of_numbers_sorts_by_them_and_one_of_words_by_the_letters() {
        let mut all = [entry(0, "b", "10"), entry(1, "C", "9"), entry(2, "a", "2")];
        let order = |all: &[Entry]| all.iter().map(|e| e.n).collect::<Vec<_>>();
        sort(&mut all, 1, true);
        assert_eq!(order(&all), [2, 1, 0]);
        sort(&mut all, 0, true);
        assert_eq!(order(&all), [2, 0, 1]);
        sort(&mut all, 0, false);
        assert_eq!(order(&all), [1, 0, 2]);
    }

    #[test]
    fn a_squad_is_taken_over_by_the_first_of_it_alive() {
        use crate::app::encounters_live::LiveActor;
        let one = |squad, unit: Option<&str>| LiveActor { squad, unit: unit.map(str::to_owned), ..LiveActor::default() };
        let actors = vec![one(Some(2), None), one(None, Some("actor.e1230042")), one(Some(2), Some("actor.e1230044"))];
        let game = Snapshot { actors, ..Snapshot::default() };
        assert_eq!(alive(&game, SQUADS, 2), Some(0xe123_0044));
        assert_eq!((alive(&game, SQUADS, 1), alive(&game, GAME, 0)), (None, None));
        assert_eq!(alive(&game, GAME, 1), Some(0xe123_0042));
    }

    #[test]
    fn every_view_has_its_columns_and_a_member_shows_as_its_squad() {
        for view in 0..VIEWS.len() {
            assert!(columns(view).len() > 1, "{}", VIEWS[view].0);
        }
        let state = EncounterState::default();
        assert_eq!(picked_in(SQUADS, &state, Some(Target::Start(3, 1))), Some(Target::Squad(3)));
        assert_eq!(picked_in(AREAS, &state, Some(Target::Position(2, 1))), Some(Target::Zone(2)), "a point in no area");
    }
}
