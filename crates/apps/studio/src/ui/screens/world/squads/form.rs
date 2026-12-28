//! The Squad pane: what is picked, with what is in it
//! (docs/apps/studio/encounters.md, "The tool"). A squad has its members,
//! an area its firing points and an order its areas; the one picked in
//! there has its own rows under them.

use dear_imgui_rs::{Key, Ui};
use scenario_edit::encounters::{self as enc, AreaSet, Encounters, EncounterState, Field, Finding, Severity, Target};

use super::names::{self, Names, concerns, member_parts, severity_icon};
use super::sheet::{Sheet, Typed};
use crate::app::EncounterAction as Do;
use crate::app::encounters::{Fill, FillSource, Placing, fresh_name, removal_off};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::rename::Draft;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::layout::Area;
use crate::ui::kit::words;
use crate::ui::screens::parts::button;
use crate::ui::screens::world::parts::lines;
use crate::viewport::encounters::area_of;

/// The bands that are folded, by their id. **More** starts folded.
pub(super) struct Form {
    folded: Vec<&'static str>,
    typed: Typed,
    name_field: Option<Draft<Target>>,
    row_name: Option<Draft<Target>>,
    parent: Option<Target>,
}

impl Default for Form {
    fn default() -> Self {
        Self { folded: vec!["squad-more", "squad-match"], typed: None, name_field: None, row_name: None, parent: None }
    }
}

/// What the pane is drawn from.
pub(super) struct About<'a> {
    pub ui: &'a Ui,
    pub state: &'a EncounterState,
    pub scenario: Option<&'a scenario_edit::Scenario>,
    pub open_tag: &'a mut Option<Result<map::TagId, String>>,
    pub events: &'a crate::app::events::EventsNow,
    pub follow: &'a mut Option<(usize, usize)>,
    pub names: &'a Names,
    pub findings: &'a [Finding],
    pub placing: Option<Placing>,
    pub fill: &'a mut Fill,
    /// Why nothing can be added.
    pub full: Option<&'a str>,
    /// Said under the squad: the level is not one that brings squads out.
    pub idle: bool,
    pub focused: bool,
    pub acts: &'a mut Vec<Do>,
}

/// One row of what is in the thing picked.
struct Part {
    target: Target,
    words: String,
    note: String,
    does: &'static str,
}

impl Form {
    pub(super) fn reset_names(&mut self) {
        self.name_field = None;
        self.row_name = None;
    }

    /// Its rows. The caller has said why there are none.
    pub(super) fn show(&mut self, about: &mut About<'_>, target: Target, area: Area) {
        let ui = about.ui;
        area.scroll(ui, "##squad-form", |col| col.put(|_| {
            // What is picked in a thing keeps the thing over it.
            let (whole, part) = match target {
                Target::Start(s, _) => (Target::Squad(s), Some(target)),
                Target::Position(z, _) => match area_of(about.state, Some(target)) {
                    Some((_, a)) => (Target::Area(z, a), Some(target)),
                    None => (target, None),
                },
                _ => (target, None),
            };
            if self.parent != Some(whole) {
                self.reset_names();
                self.parent = Some(whole);
            }
            self.fields(about, whole, |f| f.name == "name");
            match whole {
                Target::Squad(s) => {
                    self.squad(about, s, part);
                    self.arrivals(about, s);
                }
                Target::Area(z, a) => self.area(about, z, a, part),
                Target::Zone(z) => self.zone(about, z),
                Target::Order(o) => self.order(about, o),
                Target::Group(g) => self.group(about, g),
                Target::Start(..) | Target::Position(..) => self.fields(about, whole, main),
            }
            if enc::fields(target).iter().any(|f| more(target, f)) && self.band(ui, "squad-more", "More", "") {
                self.fields(about, target, |f| more(target, f));
            }
            self.problems(about, target);
        }));
    }

    fn arrivals(&mut self, about: &mut About<'_>, s: usize) {
        let Some(q) = about.state.now.squads.get(s) else { return };
        let calls = super::callers(about.events);
        let Some(rows) = calls.get(&q.name().to_ascii_lowercase()) else { return };
        let note = if rows.len() == 1 { String::new() } else { rows.len().to_string() };
        if !self.band(about.ui, "squad-arrivals", "When they come", &note) {
            return;
        }
        for &(i, row) in rows {
            let e = &about.events.list.events[i];
            let detail = crate::app::events::words::action(&e.actions[row]);
            if super::super::events::summary::link(about.ui, &format!("squad-event-{i}-{row}"), e, &detail, rows.len() == 1) {
                *about.follow = Some((i, row));
            }
        }
    }

    fn fields(&mut self, about: &mut About<'_>, target: Target, which: impl Fn(&Field) -> bool) {
        let mut sheet = Sheet {
            ui: about.ui,
            state: about.state,
            scenario: about.scenario,
            open_tag: about.open_tag,
            names: about.names,
            typed: &mut self.typed,
            naming: &mut self.name_field,
            acts: &mut *about.acts,
        };
        sheet.fields(target, which);
    }

    /// A band, and whether it is open.
    fn band(&mut self, ui: &Ui, id: &'static str, words: &str, note: &str) -> bool {
        self.band_with(ui, id, words, note, 0.0, || {})
    }

    fn band_with(&mut self, ui: &Ui, id: &'static str, words: &str, note: &str, tools_w: f32, tools: impl FnOnce()) -> bool {
        let folded = self.folded.contains(&id);
        let mut open = !folded;
        form::band_with(ui, id, words, note, &mut open, tools_w, tools);
        if open == folded {
            if open {
                self.folded.retain(|f| *f != id);
            } else {
                self.folded.push(id);
            }
        }
        open
    }

    fn squad(&mut self, about: &mut About<'_>, s: usize, picked: Option<Target>) {
        let ui = about.ui;
        let whole = Target::Squad(s);
        if self.band(ui, "squad-who", "Who", "") {
            self.named_fields(about, whole, WHO);
        }
        let Some(squad) = about.state.now.squads.get(s) else { return };
        let order = squad.order();
        let parts: Vec<Part> = (0..squad.starts.len())
            .map(|i| {
                let (character, weapon) = member_parts(about.state, about.names, s, i);
                Part {
                    target: Target::Start(s, i),
                    words: format!("{}  {character}", i + 1),
                    note: weapon.unwrap_or_default().to_owned(),
                    does: "Edit this member’s starting point",
                }
            })
            .collect();
        let add = ("squad-add-member", "Add a member", "Then press on the ground where it stands", Placing::Start);
        self.parts(about, "squad-members", "Starts", &parts, picked, add);
        if let Some(target @ Target::Start(_, i)) = picked
            && self.band(ui, "squad-member", &format!("Member {}", i + 1), "")
        {
            self.named_fields(about, target, MEMBER);
        }
        let assigned = usize::try_from(order).ok().filter(|&i| i < about.state.now.orders.len());
        let open = self.band_with(ui, "squad-does", "Orders", "", size::TOOL, || {
            if let Some(o) = assigned
                && Tool::new("#squad-edit-order", Icon::Open, "Edit order", "Opens the order editor with both area lists")
                    .key(Bound::Focused("Return")).show(ui)
            {
                about.acts.push(Do::Select(Some(Target::Order(o))));
            }
        });
        if open {
            self.named_fields(about, whole, ORDERS);
            self.squad_order(about, order);
        }
    }

    fn named_fields(&mut self, about: &mut About<'_>, target: Target, fields: &[&str]) {
        for &name in fields {
            self.fields(about, target, |field| field.name == name);
        }
    }

    fn squad_order(&mut self, about: &mut About<'_>, index: i16) {
        let ui = about.ui;
        let Ok(o) = usize::try_from(index) else { return };
        let Some(order) = about.state.now.orders.get(o) else { return };
        order_sharing(ui, &about.state.now, o);
        for (id, label, set) in [
            ("squad-order-primary", "Hold", AreaSet::Primary),
            ("squad-order-secondary", "Fall back to", AreaSet::Secondary),
        ] {
            let refs = order.set(set);
            if refs.len() <= 1 {
                if let Some(target) = area_link(ui, about.state, o, refs.first(), id, label) {
                    about.acts.push(Do::Select(Some(target)));
                }
                continue;
            }
            if !self.band(ui, id, label, &refs.len().to_string()) {
                continue;
            }
            for (n, r) in refs.iter().enumerate() {
                let area = names::area(about.state, r.zone, r.area);
                let label = match area.as_deref() {
                    Some("") => "Unnamed area",
                    Some(name) => name,
                    None => "Missing area",
                };
                let row_id = format!("{id}-{n}");
                let zone_name = about.names.zone(r.zone);
                let hit = Row::new(&row_id, label)
                    .list()
                    .icon(Icon::Link)
                    .note(&zone_name)
                    .does("Opens the area and its firing points")
                    .off(area.is_none().then_some("This area is missing from the level"))
                    .show(ui);
                if area.is_some()
                    && (hit.clicked || hit.opened)
                    && let (Ok(zone), Ok(area)) = (usize::try_from(r.zone), usize::try_from(r.area))
                {
                    about.acts.push(Do::Select(Some(Target::Area(zone, area))));
                }
            }
        }
    }

    fn area(&mut self, about: &mut About<'_>, z: usize, a: usize, picked: Option<Target>) {
        let ui = about.ui;
        let Some(zone) = about.state.now.zones.get(z) else { return };
        let points = zone.area_positions(a);
        let parts: Vec<Part> = points
            .iter()
            .enumerate()
            .map(|(n, p)| {
                let [x, y, z_] = enc::position_at(&zone.positions[*p]);
                Part {
                    target: Target::Position(z, *p),
                    words: format!("Point {}", n + 1),
                    note: format!("{x:.1}, {y:.1}, {z_:.1}"),
                    does: "Where someone of a squad sent here can stand to fight",
                }
            })
            .collect();
        let add = ("squad-add-point", "Add a firing point", "Then press on the ground where someone can stand", Placing::Position);
        if self.parts(about, "squad-points", "Firing points", &parts, picked, add) && parts.is_empty() {
            lines(ui, Icon::Info, t::LABEL, "Nobody can stand here yet. Press on the ground for a point, or fill the area.");
        }
        if let Some(target) = picked
            && self.band(ui, "squad-point", "Firing point", "")
        {
            self.fields(about, target, main);
        }
        if self.band(ui, "squad-fill", "Fill the area", "") {
            fill(about, z, a);
        }
    }

    fn zone(&mut self, about: &mut About<'_>, z: usize) {
        let (ui, state) = (about.ui, about.state);
        let Some(zone) = state.now.zones.get(z) else { return };
        let mut add = false;
        let full = about.full;
        let open = self.band_with(ui, "squad-areas", "Areas", &zone.areas.len().to_string(), size::TOOL + space::ICON, || {
            add = Tool::new("squad-add-area", Icon::Add, "Add an area", "Adds an area with no firing points to the zone").off(full).show(ui);
        });
        if add {
            about.acts.push(new_area(&state.now, z));
        }
        if open {
            let parts: Vec<Part> = (0..zone.areas.len())
                .map(|a| Part {
                    target: Target::Area(z, a),
                    words: zone.area_name(a).unwrap_or_default(),
                    note: names::count(zone.area_positions(a).len(), "point"),
                    does: "An area of the zone, which orders send squads to",
                })
                .collect();
            rows(about, &parts, None, &mut self.row_name);
        }
        let does = "Gives each firing point of the zone the piece of walkable ground it stands on";
        if button(ui, Button::new("squad-bind", "Bind to the walkable ground", does).icon(Icon::Link)) {
            about.acts.push(Do::Bind { zone: Some(z) });
        }
    }

    fn group(&mut self, about: &mut About<'_>, g: usize) {
        let whole = Target::Group(g);
        self.fields(about, whole, main);
        let e = &about.state.now;
        let parts: Vec<Part> = (0..e.squads.len())
            .filter(|s| usize::try_from(e.squads[*s].group()).ok() == Some(g))
            .map(|s| Part {
                target: Target::Squad(s),
                words: e.squads[s].name(),
                note: names::count(e.squads[s].starts.len(), "member"),
                does: "A squad of the group",
            })
            .collect();
        if self.band(about.ui, "squad-in-group", "Squads", &parts.len().to_string()) {
            rows(about, &parts, None, &mut self.row_name);
        }
    }

    fn order(&mut self, about: &mut About<'_>, o: usize) {
        let ui = about.ui;
        let sets = [
            ("squad-primary", "Primary areas", AreaSet::Primary, "Sends the order's squads to one more area"),
            ("squad-secondary", "Secondary areas", AreaSet::Secondary, "Adds one more area beside the primary ones"),
        ];
        let e = &about.state.now;
        let Some(order) = e.orders.get(o) else { return };
        order_sharing(ui, e, o);
        for (id, words, set, does) in sets {
            let refs = order.set(set);
            let (add, list) = (format!("{id}-add"), format!("##{id}-list"));
            let mut picked = None;
            let open = self.band_with(ui, id, words, &refs.len().to_string(), size::TOOL + space::ICON, || {
                let off = e.zones.iter().all(|z| z.areas.is_empty()).then_some("The level has no areas yet");
                if Tool::new(&add, Icon::Add, "Add an area", does).off(off).show(ui) {
                    menu::open_below(ui, &list, false);
                }
                if let Some(_list) = menu::popup(ui, &list) {
                    picked = area_rows(ui, e, refs);
                }
            });
            if let Some((zone, area)) = picked {
                about.acts.push(Do::AddOrderArea { order: o, set, zone, area, kind: 0 });
            }
            if !open {
                continue;
            }
            for (n, r) in refs.iter().enumerate() {
                let at = usize::try_from(r.zone).ok().zip(usize::try_from(r.area).ok());
                let area = names::area(about.state, r.zone, r.area).unwrap_or_else(|| "An area the level has none of".into());
                let kind = names::KINDS.get(usize::from(r.kind)).copied().unwrap_or("");
                let note = if kind.is_empty() { about.names.zone(r.zone) } else { format!("{}, {kind}", about.names.zone(r.zone)) };
                let id = format!("{id}-{n}");
                let row = Row::new(&id, &area).list().icon(Icon::Marquee).note(&note).does("Goes to the area");
                let hit = row.trail_on_hover(Icon::Close, "Remove", "The order does not send squads here any more").show(ui);
                if hit.trail || hit.at.key(ui, Key::Delete) || hit.at.key(ui, Key::Backspace) {
                    about.acts.push(Do::RemoveOrderArea { order: o, set, index: n });
                } else if let Some((zone, area)) = at.filter(|_| hit.clicked) {
                    about.acts.push(Do::Select(Some(Target::Area(zone, area))));
                }
            }
        }
    }

    /// A band of the things in the one picked, with a tool that arms what
    /// the next press on the level adds. Whether it is open.
    #[allow(clippy::too_many_arguments)]
    fn parts(
        &mut self,
        about: &mut About<'_>,
        id: &'static str,
        words: &str,
        parts: &[Part],
        picked: Option<Target>,
        (add, name, does, placing): (&str, &str, &str, Placing),
    ) -> bool {
        let (ui, full, on) = (about.ui, about.full, about.placing == Some(placing));
        let mut arm = false;
        let open = self.band_with(ui, id, words, &parts.len().to_string(), size::TOOL + space::ICON, || {
            arm = Tool::new(add, Icon::Add, name, does).on(on).off(full).show(ui);
        });
        if arm {
            about.acts.push(Do::Arm((!on).then_some(placing)));
        }
        if open {
            rows(about, parts, picked, &mut self.row_name);
        }
        open
    }

    /// What is wrong with it, and what a match makes of it.
    fn problems(&mut self, about: &mut About<'_>, target: Target) {
        let ui = about.ui;
        let mine: Vec<&Finding> = about.findings.iter().filter(|f| f.target.is_some_and(|of| concerns(about.state, target, of))).collect();
        let squad = matches!(target, Target::Squad(_) | Target::Start(..));
        if mine.is_empty() && !squad {
            return;
        }
        let note = if about.idle && squad {
            "Campaign and Firefight".into()
        } else if mine.is_empty() {
            "No problems".into()
        } else {
            names::count(mine.len(), "finding")
        };
        if !self.band(ui, "squad-match", "In a match", &note) {
            return;
        }
        for f in mine.iter().take(MOST) {
            let ink = if f.severity == Severity::Error { t::ERROR } else { t::TEXT };
            lines(ui, severity_icon(f.severity), ink, &f.message);
        }
        if mine.len() > MOST {
            lines(ui, Icon::Info, t::LABEL, &format!("{} more under Problems", mine.len() - MOST));
        }
        if about.idle && squad {
            lines(ui, Icon::Warning, t::TEXT, "Squads run in campaign and Firefight. Other game types leave them out.");
        }
    }
}

fn order_sharing(ui: &Ui, encounters: &Encounters, order: usize) {
    let squads = encounters.squads.iter().filter(|squad| usize::try_from(squad.order()).ok() == Some(order)).count();
    if squads > 1 {
        words::note(ui, &format!("Shared by {squads} squads. Area edits affect all of them."), Some(t::WARN));
    }
}

/// The findings the pane says in full.
const MOST: usize = 4;

const WHO: &[&str] = &["character", "initial_weapon", "team", "squad_group"];
const ORDERS: &[&str] = &["initial_zone", "initial_order"];
const MEMBER: &[&str] = &["initial_weapon", "position", "facing"];

fn more(target: Target, f: &Field) -> bool {
    f.folded
        || main(f) && match target {
            Target::Squad(_) => !WHO.contains(&f.name) && !ORDERS.contains(&f.name),
            Target::Start(..) => !MEMBER.contains(&f.name),
            _ => false,
        }
}

/// The fields that matter most, but the name, which is over them all.
fn main(f: &Field) -> bool {
    !f.folded && f.name != "name"
}

/// Repeat picks bring the current BSP back to this start or point.
fn rows(about: &mut About<'_>, parts: &[Part], picked: Option<Target>, naming: &mut Option<Draft<Target>>) {
    let ui = about.ui;
    for (n, part) in parts.iter().enumerate() {
        let on = picked == Some(part.target);
        let wrong = names::wrong(about.findings).any(|f| f.target.is_some_and(|of| concerns(about.state, part.target, of)));
        let icon = if wrong { Icon::Warning } else { names::icon(part.target) };
        let id = format!("squad-{}-{n}", part.target.kind());
        if names::rename_row(ui, about.state, part.target, &id, naming, about.acts) {
            continue;
        }
        let off = removal_off(about.state, part.target);
        let mut row = Row::new(&id, &part.words).list().icon(icon).note(&part.note).does(part.does).selected(on, about.focused);
        if off.is_none() {
            row = row.trail_on_hover(Icon::Delete, "Delete", "Takes it out");
        }
        let hit = row.show(ui);
        if hit.trail || (off.is_none() && (hit.at.key(ui, Key::Delete) || hit.at.key(ui, Key::Backspace))) {
            about.acts.push(Do::Remove(part.target));
        } else if hit.opened {
            about.acts.extend([Do::Select(Some(part.target)), Do::Frame(part.target)]);
        } else if hit.clicked {
            about.acts.push(Do::Select(Some(part.target)));
        }
        let can_rename = names::can_rename(part.target);
        let mut rename = can_rename && hit.rename;
        if let Some(_menu) = menu::context(ui, &id, &hit.at) {
            if can_rename {
                rename |= names::rename_menu(ui);
            }
            thing_menu(ui, part.target, off, about.acts);
        }
        if rename {
            *naming = names::draft(about.state, part.target);
        }
    }
}

/// The menu of a thing's row, here and in the pane under the picture.
pub(super) fn thing_menu(ui: &Ui, target: Target, off: Option<&str>, acts: &mut Vec<Do>) {
    if MenuRow::new("squad-go", "Go to it").does("Brings the camera to it").icon(Icon::Fit).key(Bound::Own("F")).show(ui) {
        acts.extend([Do::Select(Some(target)), Do::Frame(target)]);
    }
    if matches!(target, Target::Start(..) | Target::Position(..))
        && MenuRow::new("squad-ground", "Drop to the ground").does("Lowers it onto the ground under it").icon(Icon::Drop).show(ui)
    {
        acts.push(Do::Ground(target));
    }
    menu::rule(ui);
    if MenuRow::new("squad-delete", "Delete").does("Takes it out").icon(Icon::Delete).key(Bound::Own("Delete")).danger().off(off).show(ui) {
        acts.push(Do::Remove(target));
    }
}

pub(super) fn new_area(e: &Encounters, zone: usize) -> Do {
    let taken = e.zones.get(zone).into_iter().flat_map(|z| (0..z.areas.len()).filter_map(move |a| z.area_name(a)));
    Do::AddArea { zone, name: fresh_name("area", taken) }
}

/// Every area of the level by its zone, but those of `had`.
fn area_rows(ui: &Ui, e: &Encounters, had: &[enc::AreaRef]) -> Option<(usize, usize)> {
    let mut picked = None;
    for (z, zone) in e.zones.iter().enumerate().filter(|(_, zone)| !zone.areas.is_empty()) {
        menu::group(ui, &zone.name());
        for a in 0..zone.areas.len() {
            let has = had.iter().any(|r| (i64::from(r.zone), i64::from(r.area)) == (z as i64, a as i64));
            let (id, name) = (format!("squad-area-{z}-{a}"), zone.area_name(a).unwrap_or_default());
            if MenuRow::new(&id, &name).icon(Icon::Marquee).off(has.then_some("The order has it already")).show(ui) {
                picked = Some((z, a));
            }
        }
    }
    picked
}

const SOURCES: [(FillSource, &str); 3] =
    [(FillSource::Auto, "Walkable ground, or any"), (FillSource::Sectors, "Walkable ground"), (FillSource::Ground, "Any ground")];

/// Many firing points at once, and how.
fn fill(about: &mut About<'_>, zone: usize, area: usize) {
    let ui = about.ui;
    let set = &mut *about.fill;
    let tip = Tip::new("Points", "How many firing points to add");
    Property { id: "squad-fill-count", tip, ..Property::default() }.show(ui, |w, _| {
        let mut count = set.count as f32;
        if Number::new("squad-fill-count", tip, w).step(0.1, 0).ends([1.0, 200.0]).show(ui, &mut count) {
            set.count = count.round().clamp(1.0, 200.0) as usize;
        }
    });
    let tip = Tip::new("Apart", "The least room between two points");
    Property { id: "squad-fill-apart", tip, ..Property::default() }.show(ui, |w, _| {
        if Number::new("squad-fill-apart", tip, w).step(0.05, 2).unit("units").show(ui, &mut set.spacing) {
            set.spacing = set.spacing.clamp(0.25, 20.0);
        }
    });
    let tip = Tip::new("On", "What the points stand on");
    Property { id: "squad-fill-on", tip, ..Property::default() }.show(ui, |w, _| {
        let on = SOURCES.iter().position(|(s, _)| *s == set.source).unwrap_or(0);
        if let Some(n) = Combo::new("squad-fill-on", tip, SOURCES[on].1, w).choose(ui, &SOURCES.map(|(_, words)| words), on) {
            set.source = SOURCES[n].0;
        }
    });
    let does = "Adds the points round the area, as one step to undo";
    if button(ui, Button::new("squad-fill-go", "Fill", does).icon(Icon::Target).off(about.full)) {
        about.acts.push(Do::Fill { zone, area });
    }
}

/// One linked area fits in a property. A longer set keeps its fold and rows.
fn area_link(ui: &Ui, state: &EncounterState, order: usize, first: Option<&enc::AreaRef>, id: &str, label: &str) -> Option<Target> {
    let area = first.and_then(|r| names::area(state, r.zone, r.area));
    let text = match area.as_deref() {
        Some("") => "Unnamed area",
        Some(name) => name,
        None if first.is_some() => "Missing area",
        None => "No areas assigned",
    };
    let mut picked = None;
    let tip = Tip::new(label, "Open the area or edit the order's areas");
    Property { id, tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
        Combo::new(id, tip, text, w).icon(Icon::Marquee).list(ui, || {
            if let Some(r) = first {
                let row_id = format!("{id}-0");
                let row = MenuRow::new(&row_id, text)
                    .does("Opens the area and its firing points")
                    .off(area.is_none().then_some("This area is missing from the level"));
                if row.show(ui)
                    && let (Ok(zone), Ok(area)) = (usize::try_from(r.zone), usize::try_from(r.area))
                {
                    picked = Some(Target::Area(zone, area));
                }
            }
            if MenuRow::new("order-edit-areas", "Edit order").does("Opens the order editor with both area lists").show(ui) {
                picked = Some(Target::Order(order));
            }
        });
    });
    picked
}
