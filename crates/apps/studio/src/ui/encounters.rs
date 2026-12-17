//! The Encounters editor beside the level (docs/apps/studio/encounters.md):
//! the place tools, the outliner (squad groups > squads > starting
//! locations, zones > areas > firing positions, orders) with counts,
//! search and each spawn's character and weapon, and the inspector of the
//! selection with the fields that matter up front and the rest under
//! More. Edits go out as `Action::Encounter`, the commands the viewport
//! and `encounters.*` share.
use dear_imgui_rs::{MouseButton, Ui};
use scenario_edit::encounters::{self as enc, AreaSet, EncounterState, Field, Index, Target, Ty, Val, fields};

use super::controls;
use super::props::{self, Axis, Choice, Label, Mark};
use crate::app::encounters::{EncounterAction as Ea, EncountersTool, FillSource, Placing};
use crate::app::agent_edit::{RequestView, Subject};
use crate::ui::console::{AskSubject, ask_about_squad};
use crate::app::{Action, App};
use crate::theme::{self, icon};
use crate::ui::states;
use crate::viewport::encounters::{area_colour, area_of, spawn_colour, squad_of};

/// The palettes' and blocks' words, read once a frame.
struct Names {
    characters: Vec<String>,
    weapons: Vec<String>,
    groups: Vec<String>,
    zones: Vec<String>,
    orders: Vec<String>,
}

/// A tag path's last part (`objects\characters\grunt\grunt` → `grunt`).
pub fn leaf(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn names(app: &App, state: &EncounterState) -> Names {
    let tag = |r: &scenario_edit::TagRef| {
        let path = app.session.scenario().and_then(|s| s.tags.get(&r.id)).and_then(|t| t.name.clone());
        match path {
            Some(p) => leaf(&p).to_owned(),
            None if r.is_none() => "none".to_owned(),
            None => format!("{} {:#x}", r.group, r.id.0),
        }
    };
    let weapons = app
        .session
        .scenario()
        .map(|s| s.block(scenario_edit::BlockKind::Weapons).palette.iter().map(tag).collect())
        .unwrap_or_default();
    let e = &state.now;
    Names {
        characters: state.now.characters.iter().map(tag).collect(),
        weapons,
        groups: e.groups.iter().map(|g| enc::name32(g, 0)).collect(),
        zones: e.zones.iter().map(|z| z.name()).collect(),
        orders: e.orders.iter().map(|o| o.name()).collect(),
    }
}

fn named(list: &[String], i: i16) -> Option<&str> {
    usize::try_from(i).ok().and_then(|i| list.get(i)).map(String::as_str)
}

/// The character and weapon a spawn has: its own, else its squad's.
fn spawn_kit(e: &enc::Encounters, s: usize, raw: &[u8]) -> (i16, i16) {
    let squad = &e.squads[s];
    let (c, w) = (enc::start_character(raw), enc::start_weapon(raw));
    (if c >= 0 { c } else { squad.character() }, if w >= 0 { w } else { squad.weapon() })
}

/// `USERS grunt  SWORDS plasma_pistol`: a row's trailing kit.
fn kit(names: &Names, character: i16, weapon: i16) -> String {
    let c = named(&names.characters, character).unwrap_or("none");
    match named(&names.weapons, weapon) {
        Some(w) => format!("{} {c}  {} {w}", icon::USERS, icon::SWORDS),
        None => format!("{} {c}", icon::USERS),
    }
}

fn spawn_label(state: &EncounterState, raw: &[u8], i: usize) -> String {
    state.start_name(raw).map_or_else(|| format!("spawn {i}"), str::to_owned)
}

pub fn draw(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let findings = if app.session.encounters().is_some_and(|s| s.error.is_none()) {
        app.encounter_findings().to_vec()
    } else {
        Vec::new()
    };
    let live = app.encounters.live.is_shown().then(|| app.encounters.live.snapshot());
    let paired = crate::app::encounters_live::paired_endpoint(app.pairing.published.as_ref()).is_ok();
    let app_live_on = app.encounters.live.is_on();
    let squad_ask = squad_subject(app);
    let squad_view = squad_ask.as_ref().and_then(|s| app.agent_view(&s.subject));
    if app.encounters.live.is_on() {
        crate::perf::keep_drawing("live AI");
    }
    let Some(state) = app.session.encounters() else {
        states::empty(ui, "No level is open. Open a campaign level to edit its encounters");
        return;
    };
    if let Some(why) = &state.error {
        states::failed(ui, "The encounters could not be read", why);
        return;
    }
    let names = names(app, state);
    let selected = app.encounter_selected();
    let state = app.session.encounters().expect("checked above");
    let tool = &mut app.encounters;
    toolbar(ui, tool, state, selected, actions);
    ui.same_line();
    live_toggle(ui, app_live_on, paired, actions);
    if state.is_empty() {
        states::empty(ui, "This level has no encounters. Add a squad, or a zone for it to fight in");
        return;
    }
    let width = ui.content_region_avail()[0];
    theme::search(ui, "enc-search", "Search squads, characters, weapons, areas", &mut tool.search, width);
    let height = (ui.content_region_avail()[1] * 0.5).max(160.0);
    theme::fixed_pane(ui, "##enc-outliner", [width, height], || {
        problems(ui, &findings, selected, actions);
        if let Some(snap) = &live {
            live_list(ui, snap, state, actions);
        }
        outliner(ui, tool, state, &names, selected, actions);
    });
    ui.separator();
    theme::panel_body(ui, "##enc-inspector", || {
        if let Some(t) = selected {
            inspector(ui, tool, state, &names, t, &findings, (squad_ask, squad_view), actions);
        } else {
            ui.text_colored(theme::DIM, "Select a squad, spawn, area or firing position.");
        }
    });
}

/// What "Ask Agent" in the inspector is about: the selected squad, or the
/// squad of the selected spawn.
fn squad_subject(app: &mut App) -> Option<AskSubject> {
    let index = squad_of(app.encounter_selected())?;
    let context = app.edit_context(None)?;
    let tag = app.session.scenario()?.tag;
    if app.tags.tag(tag).is_none() {
        app.sync_tags();
    }
    let scenario = format!("scnr:{}", app.tags.tag(tag)?.name);
    let name = app.session.encounters()?.now.squads.get(index)?.name();
    Some(AskSubject { subject: Subject::Squad { scenario, index, name }, context })
}

fn toolbar(ui: &Ui, tool: &EncountersTool, state: &EncounterState, selected: Option<Target>, actions: &mut Vec<Action>) {
    let arm = |actions: &mut Vec<Action>, p: Placing| {
        let next = (tool.placing != Some(p)).then_some(p);
        actions.push(Action::Encounter(Ea::Arm(next)));
    };
    let can_spawn = squad_of(selected).is_some();
    let can_position = area_of(state, selected).is_some();
    {
        let why = (!can_spawn && tool.placing != Some(Placing::Start)).then_some("Select a squad first");
        let _off = theme::off(ui, why);
        if controls::tool(ui, icon::USERS, "enc-place-start", tool.placing == Some(Placing::Start), false) {
            arm(actions, Placing::Start);
        }
    }
    if can_spawn || tool.placing == Some(Placing::Start) {
        ui.set_item_tooltip("Place spawn: click the level to add a starting location to the selected squad (Esc stops)");
    }
    ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
    {
        let why = (!can_position && tool.placing != Some(Placing::Position)).then_some("Select an area first");
        let _off = theme::off(ui, why);
        if controls::tool(ui, icon::CROSSHAIR, "enc-place-position", tool.placing == Some(Placing::Position), false) {
            arm(actions, Placing::Position);
        }
    }
    if can_position || tool.placing == Some(Placing::Position) {
        ui.set_item_tooltip("Place firing position: click the level to add one to the selected area (Esc stops)");
    }
    ui.same_line();
    if controls::action(ui, &format!("{} Squad", icon::PLUS), "enc-add-squad") {
        let name = crate::app::encounters::fresh_name("squad", state.now.squads.iter().map(|s| s.name()));
        actions.push(Action::Encounter(Ea::AddSquad { name }));
    }
    ui.set_item_tooltip("Add a squad with no spawns");
    ui.same_line();
    if controls::action(ui, &format!("{} Zone", icon::PLUS), "enc-add-zone") {
        let name = crate::app::encounters::fresh_name("zone", state.now.zones.iter().map(|z| z.name()));
        actions.push(Action::Encounter(Ea::AddZone { name }));
    }
    ui.set_item_tooltip("Add a zone with one empty area");
    ui.same_line();
    let mut shown = !tool.hide;
    if theme::checkbox(ui, &format!("{} Show##enc-show", icon::EYE), &mut shown) {
        actions.push(Action::Encounter(Ea::Show(shown)));
    }
    ui.set_item_tooltip("Draw the spawns, firing positions, areas and the selected squad's order in the viewport");
}

fn live_toggle(ui: &Ui, on: bool, paired: bool, actions: &mut Vec<Action>) {
    {
        let why = (!paired && !on).then_some("Play first: it reads the paired game's actors");
        let _off = theme::off(ui, why);
        if controls::tool(ui, icon::ZAP, "enc-live", on, false) {
            actions.push(Action::Encounter(Ea::Live(!on)));
        }
    }
    if paired || on {
        ui.set_item_tooltip("Live AI: draw what each of the paired game's actors is doing, where and at what");
    }
}

fn severity_glyph(s: enc::Severity) -> (&'static str, [f32; 4]) {
    match s {
        enc::Severity::Error => (icon::ALERT_TRIANGLE, theme::ERROR),
        enc::Severity::Warning => (icon::ALERT, theme::WARN),
        enc::Severity::Info => (icon::INFO, theme::DIM),
    }
}

/// `2 errors, 1 warning`: the findings in a line.
fn summary(findings: &[enc::Finding]) -> String {
    let parts: Vec<String> = [
        (enc::Severity::Error, "error"),
        (enc::Severity::Warning, "warning"),
        (enc::Severity::Info, "note"),
    ]
    .into_iter()
    .filter_map(|(severity, word)| {
        let n = findings.iter().filter(|f| f.severity == severity).count();
        (n > 0).then(|| format!("{n} {word}{}", if n == 1 { "" } else { "s" }))
    })
    .collect();
    if parts.is_empty() { "none".to_owned() } else { parts.join(", ") }
}

/// Whether a finding about `about` belongs to the selection: the element
/// itself, a squad's spawns, a zone's areas and positions.
fn concerns(selected: Target, about: Target) -> bool {
    about == selected
        || match (selected, about) {
            (Target::Squad(s), Target::Start(x, _)) => x == s,
            (Target::Zone(z), Target::Area(x, _) | Target::Position(x, _)) => x == z,
            _ => false,
        }
}

/// A list's rows in a scroll of its own, at most this many tall, so it
/// never pushes the squads out of the outliner.
const LIST_ROWS: usize = 6;

fn short_list(ui: &Ui, id: &str, rows: usize, body: impl FnOnce()) {
    let width = ui.content_region_avail()[0];
    let row = theme::row_h() + ui.clone_style().item_spacing()[1];
    theme::bounded_list(ui, id, width, row, rows, LIST_ROWS, body);
}

/// The checks' findings ([`scenario_edit::encounters::audit`]), errors
/// first: one closed row with their counts until asked. A click on a
/// finding selects and frames what it is about.
fn problems(ui: &Ui, findings: &[enc::Finding], selected: Option<Target>, actions: &mut Vec<Action>) {
    let counts = summary(findings);
    let open = theme::fold_count(ui, "Problems##enc-check", findings.len(), false);
    ui.set_item_tooltip(format!("Encounter checks: {counts}"));
    if !open {
        return;
    }
    if findings.is_empty() {
        ui.text_colored(theme::DIM, "Nothing to fix: every squad can spawn, and every firing position is on the pathfinding.");
        return;
    }
    ui.text_colored(theme::DIM, &counts);
    if findings.iter().any(|f| f.bindable) {
        if controls::action(ui, &format!("{} Bind all to pathfinding", icon::CROSSHAIR), "enc-bind-all") {
            actions.push(Action::Encounter(Ea::Bind { zone: None }));
        }
        ui.set_item_tooltip("Give every firing position the pathfinding sector it stands on, as one undo step");
    }
    let shown = findings.len().min(300);
    short_list(ui, "##enc-check-list", shown, || {
        for (i, f) in findings.iter().enumerate().take(shown) {
            let clicked = theme::tree_row(
                ui,
                &format!("enc-check-{i}"),
                theme::TreeRow {
                    depth: 0,
                    open: None,
                    selected: f.target.is_some() && f.target == selected,
                    icon: Some(severity_glyph(f.severity)),
                    label: &f.message,
                    note: None,
                    trailing: None,
                },
            );
            ui.set_item_tooltip(format!("{} ({}): {}", f.code, f.severity.name(), f.message));
            if clicked && let Some(t) = f.target {
                actions.push(Action::Encounter(Ea::Select(Some(t))));
                actions.push(Action::Encounter(Ea::Frame(t)));
            }
        }
    });
}

/// The paired game's actors by squad: behaviour and combat status; a
/// click selects the squad.
fn live_list(ui: &Ui, snap: &crate::app::encounters_live::Snapshot, state: &EncounterState, actions: &mut Vec<Action>) {
    if !theme::fold_count(ui, "Live AI##enc-live-list", snap.actors.len(), true) {
        return;
    }
    if let Some(why) = &snap.error {
        ui.text_colored(theme::WARN, why);
    }
    if snap.globals["on"] == false {
        ui.text_colored(theme::WARN, "AI is off in the game: a script or the console set ai 0");
    }
    if snap.when.is_none() && snap.error.is_none() {
        ui.text_colored(theme::DIM, "Reading the game…");
    }
    let shown = snap.actors.len().min(256);
    if shown == 0 {
        return;
    }
    short_list(ui, "##enc-live-rows", shown, || {
        for (i, a) in snap.actors.iter().enumerate().take(shown) {
            let squad = a.squad.and_then(|s| state.now.squads.get(s)).map_or_else(|| "no squad".to_owned(), |q| q.name());
            let label = format!("{squad}  {}", a.behavior.as_deref().unwrap_or("idle"));
            let trailing = a.combat_status.map(|c| format!("combat {c}"));
            let clicked = theme::tree_row(
                ui,
                &format!("enc-live-{i}"),
                theme::TreeRow {
                    depth: 0,
                    open: None,
                    selected: false,
                    icon: Some((icon::USERS, spawn_colour())),
                    label: &label,
                    note: None,
                    trailing: trailing.as_deref(),
                },
            );
            ui.set_item_tooltip(format!(
                "actor {}  unit {}  sector {}  looking at {}",
                a.datum,
                a.unit.as_deref().unwrap_or("none"),
                a.sector.map_or("none".to_owned(), |s| s.to_string()),
                a.focus.as_deref().unwrap_or("nothing"),
            ));
            if clicked && let Some(s) = a.squad.filter(|&s| s < state.now.squads.len()) {
                actions.push(Action::Encounter(Ea::Select(Some(Target::Squad(s)))));
            }
        }
    });
}

/// One outliner row; a click selects (a folder also opens or closes),
/// a double-click frames.
#[allow(clippy::too_many_arguments)]
fn row(
    ui: &Ui,
    tool: &mut EncountersTool,
    key: Option<String>,
    target: Target,
    selected: Option<Target>,
    depth: usize,
    icon: (&str, [f32; 4]),
    label: &str,
    trailing: Option<&str>,
    actions: &mut Vec<Action>,
) -> bool {
    let open = key.as_ref().map(|k| tool.open.contains(k));
    let id = format!("enc-row-{target:?}");
    let clicked = theme::tree_row(
        ui,
        &id,
        theme::TreeRow { depth, open, selected: selected == Some(target), icon: Some(icon), label, note: None, trailing },
    );
    if clicked {
        if let Some(k) = &key
            && (selected == Some(target) || open == Some(false))
            && !tool.open.remove(k)
        {
            tool.open.insert(k.clone());
        }
        actions.push(Action::Encounter(Ea::Select(Some(target))));
    }
    if ui.is_item_hovered() && ui.is_mouse_double_clicked(MouseButton::Left) {
        actions.push(Action::Encounter(Ea::Frame(target)));
    }
    open.unwrap_or(false)
}

fn outliner(
    ui: &Ui,
    tool: &mut EncountersTool,
    state: &EncounterState,
    names: &Names,
    selected: Option<Target>,
    actions: &mut Vec<Action>,
) {
    let e = &state.now;
    let search = tool.search.clone();
    let hit = |hay: &str| crate::api::encounters::matches(&search, hay);
    let searching = !search.trim().is_empty();
    let group_glyph = (icon::USERS, theme::DIM);
    let char_glyph = (icon::USERS, spawn_colour());
    // Squads, under their groups (each group at the depth of its parents).
    let squad_hay = |s: usize| {
        let q = &e.squads[s];
        format!("{} {}", q.name(), kit(names, q.character(), q.weapon()))
    };
    let shown: Vec<usize> = (0..e.squads.len()).filter(|&s| hit(&squad_hay(s))).collect();
    if theme::fold_count(ui, "Squads", shown.len(), true) {
        let depth_of = |mut g: i16| {
            let mut d = 0usize;
            while let Some(p) = usize::try_from(g).ok().and_then(|g| e.groups.get(g)) {
                g = tags::bytes::i16_at(p, 0x20);
                d += 1;
                if d > 8 {
                    break;
                }
            }
            d.saturating_sub(1)
        };
        let mut groups: Vec<Option<usize>> = (0..e.groups.len()).map(Some).collect();
        groups.push(None);
        for g in groups {
            let members: Vec<usize> =
                shown.iter().copied().filter(|&s| usize::try_from(e.squads[s].group()).ok() == g).collect();
            let (depth, open) = match g {
                Some(g) => {
                    if searching && members.is_empty() {
                        continue;
                    }
                    let d = depth_of(g as i16);
                    let count = members.len().to_string();
                    let open = row(
                        ui, tool, Some(format!("group:{g}")), Target::Group(g), selected, d, group_glyph,
                        &names.groups[g], Some(&count), actions,
                    );
                    let holds = squad_of(selected).is_some_and(|s| members.contains(&s));
                    (d + 1, open || searching || holds)
                }
                None if members.is_empty() => continue,
                None => {
                    theme::list_caption(ui, "No group");
                    (0, true)
                }
            };
            if !open {
                continue;
            }
            for s in members {
                let q = &e.squads[s];
                let key = format!("squad:{s}");
                let trailing = format!("{}  {}", q.starts.len(), kit(names, q.character(), q.weapon()));
                let open = row(ui, tool, Some(key), Target::Squad(s), selected, depth, char_glyph, &q.name(), Some(&trailing), actions);
                if !(open || selected.is_some_and(|t| t == Target::Squad(s) || matches!(t, Target::Start(x, _) if x == s))) {
                    continue;
                }
                for (i, raw) in q.starts.iter().enumerate() {
                    let (c, w) = spawn_kit(e, s, raw);
                    let label = spawn_label(state, raw, i);
                    let kit = kit(names, c, w);
                    row(ui, tool, None, Target::Start(s, i), selected, depth + 1, char_glyph, &label, Some(&kit), actions);
                }
            }
        }
    }
    // Zones > areas > firing positions.
    let zones: Vec<usize> = (0..e.zones.len())
        .filter(|&z| {
            let zone = &e.zones[z];
            let areas = (0..zone.areas.len()).filter_map(|a| zone.area_name(a)).collect::<Vec<_>>().join(" ");
            hit(&format!("{} {areas}", zone.name()))
        })
        .collect();
    if theme::fold_count(ui, "Zones", zones.len(), true) {
        for z in zones {
            let zone = &e.zones[z];
            let count = format!("{} areas  {} positions", zone.areas.len(), zone.positions.len());
            let open = row(
                ui, tool, Some(format!("zone:{z}")), Target::Zone(z), selected, 0, (icon::MAP, theme::DIM),
                &zone.name(), Some(&count), actions,
            );
            let inside = matches!(selected, Some(Target::Area(x, _) | Target::Position(x, _)) if x == z);
            if !open && !searching && !inside {
                continue;
            }
            for a in 0..zone.areas.len() {
                let mine = zone.area_positions(a);
                let n = mine.len().to_string();
                let name = zone.area_name(a).unwrap_or_default();
                let open = row(
                    ui, tool, Some(format!("area:{z}:{a}")), Target::Area(z, a), selected, 1,
                    (icon::FOCUS, area_colour(z, a)), &name, Some(&n), actions,
                );
                let holds = matches!(selected, Some(Target::Position(x, p)) if x == z && mine.contains(&p));
                if !open && !holds {
                    continue;
                }
                for p in mine {
                    let at = enc::position_at(&zone.positions[p]);
                    let where_ = format!("{:.1} {:.1} {:.1}", at[0], at[1], at[2]);
                    row(
                        ui, tool, None, Target::Position(z, p), selected, 2, (icon::CROSSHAIR, area_colour(z, a)),
                        &format!("position {p}"), Some(&where_), actions,
                    );
                }
            }
        }
    }
    if theme::fold_count(ui, "Orders", e.orders.len(), false) {
        for (o, order) in e.orders.iter().enumerate() {
            let goes = order
                .primary
                .iter()
                .filter_map(|r| {
                    let z = e.zones.get(usize::try_from(r.zone).ok()?)?;
                    z.area_name(usize::try_from(r.area).ok()?)
                })
                .collect::<Vec<_>>()
                .join(", ");
            let trailing = if goes.is_empty() { String::new() } else { format!("to {goes}") };
            row(ui, tool, None, Target::Order(o), selected, 0, (icon::FLAG, theme::DIM), &order.name(), Some(&trailing), actions);
        }
    }
}

/// The menu's choices for an index field, with the none entry's words.
fn choices(field: &Field, target: Target, state: &EncounterState, names: &Names) -> Vec<Choice> {
    let choice = |value: i64, text: &str, mark: Mark| Choice {
        value,
        text: text.to_owned(),
        note: if value < 0 { String::new() } else { value.to_string() },
        group: String::new(),
        mark,
    };
    let own = matches!(target, Target::Start(..));
    let none = match (field.index, own) {
        (Index::Characters | Index::Weapons, true) => "The squad's",
        (Index::Weapons, false) => "The character's",
        _ => "None",
    };
    let list = |items: &[String], mark: Mark| -> Vec<Choice> {
        std::iter::once(choice(-1, none, Mark::None))
            .chain(items.iter().enumerate().map(|(i, t)| choice(i as i64, t, mark)))
            .collect()
    };
    match field.index {
        Index::Characters => list(&names.characters, Mark::Glyph(icon::USERS, spawn_colour())),
        Index::Weapons => {
            let [r, g, b] = scenario_edit::marker_view::game_markers::look::WEAPON;
            list(&names.weapons, Mark::Glyph(icon::SWORDS, [r, g, b, 1.0]))
        }
        Index::Groups => list(&names.groups, Mark::None),
        Index::Zones => list(&names.zones, Mark::None),
        Index::Orders => list(&names.orders, Mark::None),
        Index::Areas => {
            let Target::Position(z, _) = target else { return Vec::new() };
            let zone = &state.now.zones[z];
            (0..zone.areas.len())
                .map(|a| {
                    let [r, g, b, _] = area_colour(z, a);
                    choice(a as i64, &zone.area_name(a).unwrap_or_default(), Mark::Swatch([r, g, b]))
                })
                .collect()
        }
        Index::None => Vec::new(),
    }
}

fn title(state: &EncounterState, target: Target) -> (String, String) {
    let e = &state.now;
    match target {
        Target::Group(g) => (enc::name32(&e.groups[g], 0), format!("Squad group #{g}")),
        Target::Squad(s) => (e.squads[s].name(), format!("Squad #{s} · {} spawns", e.squads[s].starts.len())),
        Target::Start(s, i) => (
            spawn_label(state, &e.squads[s].starts[i], i),
            format!("Spawn {} of {} · {}", i + 1, e.squads[s].starts.len(), e.squads[s].name()),
        ),
        Target::Zone(z) => (e.zones[z].name(), format!("Zone #{z} · {} areas", e.zones[z].areas.len())),
        Target::Area(z, a) => (
            e.zones[z].area_name(a).unwrap_or_default(),
            format!("Area #{a} of {} · {} firing positions", e.zones[z].name(), e.zones[z].area_positions(a).len()),
        ),
        Target::Position(z, p) => (format!("Firing position {p}"), format!("Zone {}", e.zones[z].name())),
        Target::Order(o) => (e.orders[o].name(), format!("Order #{o}")),
    }
}

fn glyph(target: Target, state: &EncounterState) -> (&'static str, [f32; 4]) {
    match target {
        Target::Group(_) => (icon::USERS, theme::DIM),
        Target::Squad(_) | Target::Start(..) => (icon::USERS, spawn_colour()),
        Target::Zone(_) => (icon::MAP, theme::DIM),
        Target::Area(z, a) => (icon::FOCUS, area_colour(z, a)),
        Target::Position(z, _) => {
            let a = area_of(state, Some(target)).map_or(0, |(_, a)| a);
            (icon::CROSSHAIR, area_colour(z, a))
        }
        Target::Order(_) => (icon::FLAG, theme::DIM),
    }
}

/// The map's own bytes for `target`, when its place in its block is
/// stable (positions and spawns move as others come and go).
fn shipped(state: &EncounterState, target: Target) -> Option<&[u8]> {
    match target {
        Target::Start(..) | Target::Position(..) => None,
        _ => state.source.raw(target),
    }
}

fn text_of(field: &Field, v: &Val) -> String {
    match v {
        Val::Int(i) => i.to_string(),
        Val::Float(f) if field.ty == Ty::Angle => format!("{:.1}°", f.to_degrees()),
        Val::Float(f) => format!("{f:.3}"),
        Val::Vec3(v) => format!("{:.2}, {:.2}, {:.2}", v[0], v[1], v[2]),
        Val::Text(t) => t.clone(),
    }
}

#[allow(clippy::too_many_arguments)]
fn inspector(
    ui: &Ui,
    tool: &mut EncountersTool,
    state: &EncounterState,
    names: &Names,
    target: Target,
    findings: &[enc::Finding],
    squad_ask: (Option<AskSubject>, Option<RequestView>),
    actions: &mut Vec<Action>,
) {
    let Some(raw) = state.now.raw(target) else { return };
    let (head, caption) = title(state, target);
    let (shape, colour) = glyph(target, state);
    ui.text_colored(colour, shape);
    ui.same_line();
    ui.text(&head);
    theme::caption_label(ui, &caption);
    if squad_of(Some(target)).is_some() {
        let (subject, view) = squad_ask;
        ask_about_squad(ui, subject, view, actions);
    }
    let mine: Vec<&enc::Finding> =
        findings.iter().filter(|f| f.target.is_some_and(|t| concerns(target, t))).collect();
    for f in mine.iter().take(3) {
        let (shape, colour) = severity_glyph(f.severity);
        ui.text_colored(colour, shape);
        ui.same_line();
        ui.text_wrapped(&f.message);
    }
    if mine.len() > 3 {
        ui.text_colored(theme::DIM, format!("{} more in Problems", mine.len() - 3));
    }
    ui.spacing();
    let all = fields(target);
    for f in all.iter().filter(|f| !f.folded) {
        field_row(ui, tool, state, names, target, f, raw, actions);
    }
    commands(ui, tool, state, target, actions);
    if all.iter().any(|f| f.folded) && theme::fold(ui, "More", false) {
        for f in all.iter().filter(|f| f.folded) {
            field_row(ui, tool, state, names, target, f, raw, actions);
        }
    }
    if let Target::Order(o) = target {
        let e = &state.now;
        let area = |r: &enc::AreaRef| {
            let z = e.zones.get(usize::try_from(r.zone).ok()?)?;
            Some(format!("{} / {}", z.name(), z.area_name(usize::try_from(r.area).ok()?)?))
        };
        theme::section(ui, "Areas");
        for (label, set) in [("Primary", AreaSet::Primary), ("Secondary", AreaSet::Secondary)] {
            let refs = e.orders[o].set(set);
            for (i, r) in refs.iter().enumerate() {
                let kind = ["default", "search", "goal"].get(r.kind as usize).copied().unwrap_or("?");
                if controls::ghost(ui, icon::TRASH, &format!("enc-order-remove-{label}-{i}")) {
                    actions.push(Action::Encounter(Ea::RemoveOrderArea { order: o, set, index: i }));
                }
                ui.set_item_tooltip("Take this area off the order");
                ui.same_line();
                ui.text(format!("{label}: {} ({kind})", area(r).unwrap_or_else(|| "none".into())));
            }
            let popup = format!("enc-order-add-{label}");
            if controls::action(ui, &format!("{} {label} area…", icon::PLUS), &format!("enc-order-add-btn-{label}")) {
                crate::ui::controls::open_popup_below(ui, &popup);
            }
            ui.set_item_tooltip("Send the order's squads to one more area");
            if let Some(_open) = crate::ui::controls::begin_popup_below(ui, &popup) {
                for (z, zone) in e.zones.iter().enumerate() {
                    for a in 0..zone.areas.len() {
                        let named = refs.iter().any(|r| r.zone as i64 == z as i64 && r.area as i64 == a as i64);
                        let text = format!("{} / {}##enc-order-pick-{z}-{a}", zone.name(), zone.area_name(a).unwrap_or_default());
                        if ui.selectable_config(&text).disabled(named).build() {
                            actions.push(Action::Encounter(Ea::AddOrderArea { order: o, set, zone: z, area: a, kind: 0 }));
                        }
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn field_row(
    ui: &Ui,
    tool: &mut EncountersTool,
    state: &EncounterState,
    names: &Names,
    target: Target,
    f: &Field,
    raw: &[u8],
    actions: &mut Vec<Action>,
) {
    let id = format!("enc-{}-{target:?}", f.name);
    let value = f.read(raw);
    let was = shipped(state, target).map(|s| f.read(s)).filter(|s| *s != value);
    let was_text = was.as_ref().map(|v| text_of(f, v));
    let unit = match f.ty {
        Ty::Vec3 => "wu",
        Ty::Angle => "°",
        _ if f.name == "delay" => "s",
        _ => "",
    };
    let hit = props::label(
        ui,
        &id,
        &Label { text: f.label, unit, help: f.help, mixed: false, shipped: was_text.as_deref() },
    );
    let set = |actions: &mut Vec<Action>, v: Val| {
        actions.push(Action::Encounter(Ea::Set { target, fields: vec![(f.name.to_owned(), v)] }));
    };
    let drag = |actions: &mut Vec<Action>, v: Val| {
        actions.push(Action::Encounter(Ea::Gesture { target, fields: vec![(f.name.to_owned(), v)] }));
    };
    if hit.reset
        && let Some(v) = was
    {
        set(actions, v);
        return;
    }
    if f.read_only {
        let text = match (f.ty, &value) {
            (Ty::StringId, _) => state.start_name(raw).unwrap_or("none").to_owned(),
            _ => text_of(f, &value),
        };
        ui.text_colored(theme::DIM, text);
        return;
    }
    match (f.ty, &value) {
        (Ty::Vec3, Val::Vec3(v)) => {
            let axis = |k: usize, letter| Axis { id: format!("{id}-{k}"), value: v[k], mixed: false, letter, tip: "" };
            let edited = props::axes(ui, &[axis(0, "X"), axis(1, "Y"), axis(2, "Z")], 0.05, 2);
            if let Some((k, x)) = edited.changed {
                let mut next = *v;
                next[k] = x;
                drag(actions, Val::Vec3(next));
            }
            if edited.done {
                actions.push(Action::Encounter(Ea::EndGesture));
            }
        }
        (Ty::Angle, Val::Float(r)) => {
            let h = ui.frame_height();
            let (turned, done) = props::dial(ui, &format!("{id}-dial"), r.to_degrees(), 15.0, h);
            if let Some(d) = turned {
                drag(actions, Val::Float(d.to_radians()));
            }
            ui.same_line();
            let edited = props::number(ui, &format!("{id}-deg"), r.to_degrees(), false, 0.0, 0.5, 1);
            if let Some((_, d)) = edited.changed {
                drag(actions, Val::Float(d.to_radians()));
            }
            if done || edited.done {
                actions.push(Action::Encounter(Ea::EndGesture));
            }
        }
        (Ty::Name, Val::Text(t)) => {
            if tool.name_edit.as_ref().is_none_or(|(at, _)| *at != target) {
                tool.name_edit = Some((target, t.clone()));
            }
            let buf = &mut tool.name_edit.as_mut().expect("set above").1;
            ui.set_next_item_width(-1.0);
            if ui.input_text(format!("##{id}-text"), buf).enter_returns_true(true).build() && buf != t {
                set(actions, Val::Text(buf.clone()));
            }
            ui.set_item_tooltip("Enter sets it (31 characters at most)");
        }
        (_, Val::Int(v)) if f.index != Index::None => {
            let picks = choices(f, target, state, names);
            let current = picks.iter().find(|c| c.value == *v);
            let shown = current.map_or_else(|| format!("#{v}"), |c| c.text.clone());
            let mark = current.map_or(Mark::None, |c| c.mark);
            if let Some(pick) = props::menu(ui, &id, &shown, mark, f.help, Some(*v), &picks, &mut tool.menu_search, 0.0) {
                set(actions, Val::Int(pick));
            }
        }
        (Ty::I16 | Ty::U16 | Ty::U32, Val::Int(v)) => {
            let range = match f.ty {
                Ty::I16 => (-0x8000, 0x7fff),
                Ty::U16 => (0, 0xffff),
                _ => (0, 0xffff_ffff),
            };
            let (changed, edited) = props::integer(ui, &id, *v, false, 0.0, range);
            if let Some(n) = changed {
                drag(actions, Val::Int(n));
            }
            if edited.done {
                actions.push(Action::Encounter(Ea::EndGesture));
            }
        }
        (Ty::F32, Val::Float(x)) => {
            let edited = props::number(ui, &id, *x, false, 0.0, 0.05, 2);
            if let Some((_, n)) = edited.changed {
                drag(actions, Val::Float(n));
            }
            if edited.done {
                actions.push(Action::Encounter(Ea::EndGesture));
            }
        }
        _ => ui.text(text_of(f, &value)),
    }
}

fn commands(ui: &Ui, tool: &mut EncountersTool, state: &EncounterState, target: Target, actions: &mut Vec<Action>) {
    let mut push = |a: Ea| actions.push(Action::Encounter(a));
    let added_squad = |s: usize| s >= state.source.squads.len();
    ui.spacing();
    match target {
        Target::Squad(s) => {
            if controls::action(ui, &format!("{} Add spawn", icon::USERS), "enc-squad-spawn") {
                push(Ea::Select(Some(target)));
                push(Ea::Arm(Some(Placing::Start)));
            }
            ui.set_item_tooltip("Click the level to add starting locations to this squad");
            ui.same_line();
            let off = (!added_squad(s)).then_some("The map's own squads stay: scripts name them by their place");
            if controls::action_off(ui, &format!("{} Remove", icon::TRASH), "enc-squad-remove", off) {
                push(Ea::Remove(target));
            }
        }
        Target::Start(s, i) => {
            if controls::action(ui, "Snap to ground", "enc-start-ground") {
                push(Ea::Ground(target));
            }
            ui.same_line();
            let kept = state.scripted && state.source.squads.get(s).is_some_and(|q| i < q.starts.len());
            let off = kept.then_some("The map's scripts may name this squad's spawns by their place");
            if controls::action_off(ui, &format!("{} Remove", icon::TRASH), "enc-start-remove", off) {
                push(Ea::Remove(target));
            }
        }
        Target::Zone(z) => {
            if controls::action(ui, &format!("{} Add area", icon::PLUS), "enc-zone-area") {
                let zone = &state.now.zones[z];
                let name = crate::app::encounters::fresh_name("area", (0..zone.areas.len()).filter_map(|a| zone.area_name(a)));
                push(Ea::AddArea { zone: z, name });
            }
            ui.same_line();
            if controls::action(ui, &format!("{} Bind", icon::CROSSHAIR), "enc-zone-bind") {
                push(Ea::Bind { zone: Some(z) });
            }
            ui.set_item_tooltip("Give the zone's firing positions the pathfinding sectors they stand on, as one undo step");
        }
        Target::Area(z, a) => {
            if controls::action(ui, &format!("{} Add firing position", icon::CROSSHAIR), "enc-area-position") {
                push(Ea::Arm(Some(Placing::Position)));
            }
            ui.set_item_tooltip("Click the level to add firing positions to this area");
            theme::section(ui, "Fill");
            props::label(ui, "enc-fill-count", &Label { text: "Count", unit: "", help: "How many firing positions to add", mixed: false, shipped: None });
            let (n, _) = props::integer(ui, "enc-fill-count", tool.fill.count as i64, false, 0.0, (1, 200));
            if let Some(n) = n {
                tool.fill.count = n as usize;
            }
            props::label(ui, "enc-fill-spacing", &Label { text: "Spacing", unit: "wu", help: "The least distance between two firing positions", mixed: false, shipped: None });
            let edited = props::number(ui, "enc-fill-spacing", tool.fill.spacing, false, 0.0, 0.05, 2);
            if let Some((_, x)) = edited.changed {
                tool.fill.spacing = x.clamp(0.25, 20.0);
            }
            props::label(ui, "enc-fill-source", &Label { text: "On", unit: "", help: "Auto: the pathfinding's floor sectors when the level has them round the area, else the ground. Sectors: only where an actor can stand. Ground: the level's ground", mixed: false, shipped: None });
            let sources = [FillSource::Auto, FillSource::Sectors, FillSource::Ground];
            let at = sources.iter().position(|&f| f == tool.fill.source).unwrap_or(0);
            if let Some(i) = controls::segmented(ui, &["Auto", "Sectors", "Ground"], "enc-fill-source", at) {
                tool.fill.source = sources[i];
            }
            props::indent(ui);
            if controls::action(ui, "Fill area", "enc-area-fill") {
                push(Ea::Fill { zone: z, area: a });
            }
            ui.set_item_tooltip("Firing positions round the area, each on its pathfinding sector, as one undo step");
        }
        Target::Position(..) => {
            if controls::action(ui, "Snap to ground", "enc-position-ground") {
                push(Ea::Ground(target));
            }
            ui.same_line();
            if controls::action(ui, &format!("{} Remove", icon::TRASH), "enc-position-remove") {
                push(Ea::Remove(target));
            }
        }
        Target::Group(_) | Target::Order(_) => {}
    }
    if !matches!(target, Target::Group(_)) {
        if !matches!(target, Target::Area(..)) {
            ui.same_line();
        }
        if controls::ghost(ui, &format!("{} Frame", icon::FOCUS), "enc-frame") {
            push(Ea::Frame(target));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(severity: enc::Severity) -> enc::Finding {
        enc::Finding {
            code: "squad_no_order",
            severity,
            target: None,
            message: String::new(),
            at: None,
            bindable: false,
        }
    }

    #[test]
    fn findings_are_counted_in_one_line() {
        use enc::Severity::{Error, Info, Warning};
        assert_eq!(summary(&[]), "none");
        let findings = [finding(Error), finding(Warning), finding(Warning), finding(Info)];
        assert_eq!(summary(&findings), "1 error, 2 warnings, 1 note");
    }

    #[test]
    fn a_selection_takes_the_findings_inside_it() {
        assert!(concerns(Target::Squad(1), Target::Squad(1)));
        assert!(concerns(Target::Squad(1), Target::Start(1, 0)));
        assert!(!concerns(Target::Squad(1), Target::Start(2, 0)));
        assert!(!concerns(Target::Start(1, 0), Target::Squad(1)));
        assert!(concerns(Target::Zone(0), Target::Position(0, 4)));
        assert!(!concerns(Target::Zone(0), Target::Position(1, 4)));
    }

    #[test]
    fn a_tag_path_shows_its_last_part() {
        assert_eq!(super::leaf("objects\\characters\\grunt\\grunt_major"), "grunt_major");
        assert_eq!(super::leaf("plain"), "plain");
    }
}
