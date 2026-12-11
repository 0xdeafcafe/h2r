//! Game setup's pages and tools (docs/apps/studio/game-setup.md): the
//! Skulls and Campaigns pages of the Game setup document on the Engine
//! bench, and the Firefight and Siege tools of the Map home. Every
//! control sends an [`Action::GameSetup`]; the agent API's `skulls.*`,
//! `campaign.*`, `firefight.*` and `siege.*` make the same edits.
use dear_imgui_rs::Ui;
use variants::GameType;
use firefight::{Arrival, Drop};
use scenario_edit::{BlockKind, LabelKind};
use serde_json::json;

use crate::app::game_setup::campaign::{CampaignEdit, Pickable};
use crate::app::game_setup::firefight::{self as ff, FirefightEdit, Supply, SupplyKind};
use crate::app::game_setup::siege::{Side, SiegeEdit};
use crate::app::game_setup::skulls::{Card, Listed, SkullsEdit, cards};
use crate::app::game_setup::game_variants::{Picker, VariantsEdit, VariantsPage};
use crate::app::game_setup::{Saved, SetupAction, SetupPage};
use crate::app::{Action, App};
use crate::theme::{self, ButtonKind, ValueBar, icon};
use crate::ui::controls;
use crate::ui::states;

/// The pages' lists read from the packages, kept between frames: a read
/// walks every package that is on.
#[derive(Default)]
pub struct GameSetupUi {
    sets: Option<Vec<Listed>>,
    campaigns: Option<Vec<(String, String, content::campaign_list::CampaignManifest)>>,
    levels: Option<Vec<Pickable>>,
    /// The mission being dragged.
    drag: Option<usize>,
    /// The skull a Firefight round or set adds next.
    round_skull: usize,
    /// The Game variants page: the saved files (read again after a save)
    /// and the searches of its two pickers.
    variant_files: Option<Vec<(String, std::path::PathBuf, GameType)>>,
    variant_query: String,
    entry_query: String,
}

fn send(actions: &mut Vec<Action>, a: SetupAction) {
    actions.push(Action::GameSetup(a));
}

fn skulls(actions: &mut Vec<Action>, e: SkullsEdit) {
    send(actions, SetupAction::Skulls(e));
}

fn campaign(actions: &mut Vec<Action>, e: CampaignEdit) {
    send(actions, SetupAction::Campaign(e));
}

fn firefight(actions: &mut Vec<Action>, e: FirefightEdit) {
    send(actions, SetupAction::Firefight(e));
}

fn siege(actions: &mut Vec<Action>, e: SiegeEdit) {
    send(actions, SetupAction::Siege(e));
}

/// The Save row: the button, off with the reason when there is no edit
/// target or nothing to save, and whether the page has unsaved changes.
fn save_row(ui: &Ui, app: &App, id: &str, dirty: bool, refusal: Option<String>, what: Saved, actions: &mut Vec<Action>) -> bool {
    let why = if app.edit_target().is_none() {
        Some(crate::app::edit_target::NO_TARGET.to_owned())
    } else {
        refusal
    };
    let clicked = {
        let _off = ui.begin_disabled_with_cond(why.is_some());
        theme::button(ui, &format!("{} Save###{id}", icon::SAVE), ButtonKind::Primary)
    };
    if let Some(why) = &why {
        if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
            ui.set_item_tooltip(why);
        }
    } else {
        ui.set_item_tooltip("Save to the edit target");
    }
    if dirty {
        ui.same_line();
        controls::readout(ui, "Unsaved changes", None);
    }
    if clicked {
        send(actions, SetupAction::Save(what));
    }
    clicked
}

/// The page switch at the head of the Game setup list.
pub fn page_switch(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let labels: Vec<&str> = SetupPage::ALL.iter().map(|p| p.label()).collect();
    let on = SetupPage::ALL.iter().position(|p| *p == app.game_setup.page).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &labels, "setup-page", on) {
        send(actions, SetupAction::Page(SetupPage::ALL[i]));
    }
    ui.spacing();
}

// ---- Skulls ----

const GOLD: [f32; 4] = theme::SKULL_GOLD;
const SILVER: [f32; 4] = theme::SKULL_SILVER;

/// A skull painted at `c` (its centre) `r` across: the cranium, the eyes
/// and the teeth, in the skull's tier's colour.
fn paint_skull(dl: &theme::Paint, c: [f32; 2], r: f32, colour: [f32; 4], on: bool) {
    let ink = if on { colour } else { [colour[0], colour[1], colour[2], 0.35] };
    let hole = theme::PANEL;
    dl.add_circle([c[0], c[1] - r * 0.12], r * 0.5, ink).filled(true).build();
    dl.add_rect([c[0] - r * 0.28, c[1] + r * 0.18], [c[0] + r * 0.28, c[1] + r * 0.5], ink).rounding(r * 0.08).filled(true).build();
    for dx in [-0.2, 0.2] {
        dl.add_circle([c[0] + r * dx, c[1] - r * 0.08], r * 0.12, hole).filled(true).build();
    }
    for dx in [-0.12, 0.0, 0.12] {
        dl.add_line([c[0] + r * dx, c[1] + r * 0.3], [c[0] + r * dx, c[1] + r * 0.5], hole).thickness(1.0).build();
    }
}

/// The left of the Skulls page: the open set's name, New and Save, and
/// the sets the packages that are on hold.
pub fn skulls_list(ui: &Ui, app: &App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    let page = &app.game_setup.skulls;
    theme::section(ui, "Skull set");
    let mut name = page.set.name.clone();
    ui.set_next_item_width(ui.content_region_avail()[0]);
    if ui.input_text("##skull-set-name", &mut name).build() && name != page.set.name {
        skulls(actions, SkullsEdit::Name(name));
    }
    if theme::button(ui, &format!("{} New###skulls-new", icon::PLUS), ButtonKind::Secondary) {
        skulls(actions, SkullsEdit::New);
    }
    ui.same_line();
    if save_row(ui, app, "skulls-save", page.dirty(), page.set.validate().err().map(|e| e.0), Saved::Skulls, actions) {
        st.sets = None;
    }
    if let Some(s) = &page.source {
        controls::readout(ui, &format!("{} in {}", s.path, s.package), None);
    }
    theme::section(ui, "Saved sets");
    let sets = st.sets.get_or_insert_with(|| app.skull_sets());
    if sets.is_empty() {
        states::empty(ui, "No skull set is saved in a package that is on");
    }
    for (i, l) in sets.iter().enumerate() {
        let on = page.source.as_ref().is_some_and(|s| s.package == l.package && s.path == l.path);
        let label = format!("{}  ({} on)###skull-set-{i}", l.set.name, l.set.on.len());
        if ui.selectable_config(&label).selected(on).build() {
            send(actions, SetupAction::OpenSkulls { package: l.package.clone(), path: l.path.clone() });
        }
        ui.set_item_tooltip(format!("{} in {}", l.path, l.package));
    }
}

/// The centre of the Skulls page: a card for every skull.
pub fn skulls_cards(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let page = &app.game_setup.skulls;
    let all = cards(&page.set);
    let width = ui.content_region_avail()[0];
    let (card_w, card_h) = (150.0f32, 118.0f32);
    let per_row = ((width + 8.0) / (card_w + 8.0)).floor().max(1.0) as usize;
    for (n, card) in all.iter().enumerate() {
        if n == content::skull_set::RETAIL {
            theme::section(ui, "Ours");
        } else if n == 0 {
            theme::section(ui, "Halo 2's");
        }
        let column = if n < content::skull_set::RETAIL { n } else { n - content::skull_set::RETAIL };
        if column % per_row != 0 {
            ui.same_line_with_spacing(0.0, 8.0);
        }
        if let Some(a) = skull_card(ui, card, page.selected == card.index, [card_w, card_h]) {
            skulls(actions, a);
        }
    }
}

fn skull_card(ui: &Ui, card: &Card, selected: bool, size: [f32; 2]) -> Option<SkullsEdit> {
    let (clicked, hovered, held) = theme::press_box(ui, &format!("###skull-card-{}", card.key), size);
    let [x, y] = ui.item_rect_min();
    let dl = theme::paint();
    theme::paint_face(&dl, [x, y], [x + size[0], y + size[1]], theme::Face::Raised, theme::Press { selected, hovered, held });
    let tier = if card.gold { GOLD } else { SILVER };
    paint_skull(&dl, [x + size[0] * 0.5, y + 34.0], 40.0, tier, card.on);
    let name = theme::fit(ui, card.name, size[0] - 12.0);
    let nw = ui.calc_text_size(&name)[0];
    dl.add_text([x + (size[0] - nw) * 0.5, y + 62.0], if card.on { theme::TEXT } else { theme::DIM }, &name);
    let state = if card.on { "On" } else { "Off" };
    let tag = if card.ours { "ours" } else if card.gold { "gold" } else { "silver" };
    theme::caption_text(ui, &dl, [x + 8.0, y + size[1] - 20.0], theme::DIM, tag);
    let sw = theme::caption_width(ui, state);
    theme::caption_text(ui, &dl, [x + size[0] - 8.0 - sw, y + size[1] - 20.0], if card.on { theme::ACCENT } else { theme::DIM }, state);
    drop(dl);
    theme::nav_ring(ui);
    ui.set_item_tooltip(card.effect);
    if clicked && ui.is_mouse_double_clicked(dear_imgui_rs::MouseButton::Left) {
        return Some(SkullsEdit::Switch { index: card.index, on: !card.on });
    }
    clicked.then_some(SkullsEdit::Select(card.index))
}

/// The right of the Skulls page: the selected skull, its switch, what it
/// does and, for ours, the dials of its effect.
pub fn skulls_inspector(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let page = &app.game_setup.skulls;
    let all = cards(&page.set);
    let Some(card) = all.get(page.selected) else {
        states::empty(ui, "Select a skull");
        return;
    };
    theme::section(ui, card.name);
    if controls::switch(ui, "On in this set", "skull-on", card.on) {
        skulls(actions, SkullsEdit::Switch { index: card.index, on: !card.on });
    }
    ui.text_wrapped(card.effect);
    ui.spacing();
    let mut facts = vec![if card.gold { "Gold: makes the game harder" } else { "Silver: for fun" }];
    if card.ours {
        facts.push("Ours: its effect is Studio's code, not the game's");
    }
    if card.multiplayer {
        facts.push("A multiplayer game may turn it on");
    }
    if card.legendary {
        facts.push("Placed on Legendary only");
    }
    for f in facts {
        controls::readout(ui, f, None);
    }
    if !card.level.is_empty() {
        controls::readout(ui, &format!("Found in {}", card.level), None);
    }
    let dials: Vec<_> = content::skull_set::dials(card.key).collect();
    if dials.is_empty() {
        return;
    }
    theme::section(ui, "Effect");
    let width = ui.content_region_avail()[0];
    for d in dials {
        let mut v = page.set.value(card.key, d.key).unwrap_or(d.default);
        let bar = ValueBar { label: d.label, lo: d.min, hi: d.max, decimals: if d.whole { 0 } else { 2 }, unit: d.unit };
        if controls::value_bar(ui, &format!("dial-{}-{}", card.key, d.key), &mut v, width, bar) {
            let v = if d.whole { v.round() } else { v };
            skulls(actions, SkullsEdit::Dial { skull: card.key.to_owned(), key: d.key.to_owned(), value: v });
        }
        ui.set_item_tooltip(d.help);
    }
    if theme::button(ui, "Defaults###skull-dials-reset", ButtonKind::Ghost) {
        for d in content::skull_set::dials(card.key) {
            skulls(actions, SkullsEdit::Dial { skull: card.key.to_owned(), key: d.key.to_owned(), value: d.default });
        }
    }
}

// ---- Campaigns ----

fn game_label(game: &str) -> &'static str {
    match game {
        "halo1" => "Halo 1",
        "halo3" => "Halo 3",
        _ => "Halo 2",
    }
}

/// The left of the Campaigns page: the open campaign's name and key, New
/// and Save, and the campaigns saved in the packages that are on.
pub fn campaign_list(ui: &Ui, app: &App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    let e = &app.game_setup.campaign;
    theme::section(ui, "Campaign");
    let width = ui.content_region_avail()[0];
    for (field, now, id) in [("name", e.info.name.clone(), "campaign-name"), ("key", e.info.key.clone(), "campaign-key")] {
        let mut text = now.clone();
        ui.set_next_item_width(width);
        if ui.input_text(format!("##{id}"), &mut text).hint(field).build() && text != now {
            campaign(actions, CampaignEdit::Info(json!({ field: text })));
        }
    }
    if theme::button(ui, &format!("{} New###campaign-new", icon::PLUS), ButtonKind::Secondary) {
        campaign(actions, CampaignEdit::New);
    }
    ui.same_line();
    if save_row(ui, app, "campaign-save", e.dirty(), e.refusal(), Saved::Campaign, actions) {
        st.campaigns = None;
    }
    theme::section(ui, "Saved campaigns");
    let list = st.campaigns.get_or_insert_with(|| app.campaigns());
    if list.is_empty() {
        states::empty(ui, "No campaign is saved in a package that is on");
    }
    for (i, (package, path, m)) in list.iter().enumerate() {
        let on = e.source.as_ref().is_some_and(|(p, r)| p == package && r == path);
        let label = format!("{}  ({} missions)###campaign-{i}", m.campaign.name, m.levels.len());
        if ui.selectable_config(&label).selected(on).build() {
            send(actions, SetupAction::OpenCampaign { package: package.clone(), path: path.clone() });
        }
        ui.set_item_tooltip(format!("{path} in {package}"));
    }
}

/// The centre of the Campaigns page: the missions in play order, dragged
/// to reorder, and Add mission's level picker.
pub fn campaign_missions(ui: &Ui, app: &App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    let e = &app.game_setup.campaign;
    let levels = st.levels.get_or_insert_with(|| app.campaign_levels());
    let width = ui.content_region_avail()[0];
    if let Some(_c) = theme::combo(ui, "##campaign-add", &format!("{} Add mission...", icon::PLUS), width) {
        if levels.is_empty() {
            ui.text_colored(theme::DIM, "No campaign level is installed");
        }
        for game in content::campaign_list::GAMES {
            let of: Vec<&Pickable> = levels.iter().filter(|l| l.game == game).collect();
            if of.is_empty() {
                continue;
            }
            ui.text_colored(theme::DIM, game_label(game));
            for l in of {
                let taken = e.missions.iter().any(|m| m.map == l.map);
                let _off = ui.begin_disabled_with_cond(taken);
                if ui.selectable(format!("{}  {}###add-{}-{}", l.name, l.map, l.game, l.map)) {
                    campaign(
                        actions,
                        CampaignEdit::Add { game: l.game.clone(), map: l.map.clone(), name: l.name.clone(), at: None },
                    );
                }
            }
        }
    }
    if e.missions.is_empty() {
        states::empty(ui, "No mission yet. Add a level of Halo 1, 2 or 3");
        return;
    }
    let height = theme::control_h() + 6.0;
    let mut drop_at = None;
    for (i, m) in e.missions.iter().enumerate() {
        let (clicked, hovered, held) = theme::press_box(ui, &format!("###mission-{i}"), [width, height]);
        let [x, y] = ui.item_rect_min();
        {
            let dl = theme::paint();
            let selected = e.selected == Some(i) || st.drag == Some(i);
            theme::paint_face(&dl, [x, y], [x + width, y + height], theme::Face::Bare, theme::Press { selected, hovered, held });
            let ty = y + ((height - ui.text_line_height()) * 0.5).round();
            dl.add_text([x + 8.0, ty], theme::DIM, format!("{}", i + 1));
            dl.add_text([x + 32.0, ty], theme::TEXT, theme::fit(ui, &m.name, width * 0.5));
            let mut right = game_label(m.game.as_deref().unwrap_or("halo2")).to_owned();
            if let Some(d) = &m.difficulty {
                right = format!("{d} · {right}");
            }
            let rw = theme::caption_width(ui, &right);
            theme::caption_text(ui, &dl, [x + width - 8.0 - rw, y + ((height - theme::CAPTION_SIZE) * 0.5).round()], theme::DIM, &right);
            // Where a dragged mission would land.
            if st.drag.is_some_and(|d| d != i) && hovered {
                dl.add_rect([x, y], [x + width, y + 2.0], theme::ACCENT).filled(true).build();
            }
        }
        if clicked {
            campaign(actions, CampaignEdit::Select(Some(i)));
        }
        if ui.is_item_active() && ui.is_mouse_dragging(dear_imgui_rs::MouseButton::Left) {
            st.drag = Some(i);
        }
        if st.drag.is_some() && ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM) {
            drop_at = Some(i);
        }
    }
    if let Some(from) = st.drag {
        if !ui.is_mouse_down(dear_imgui_rs::MouseButton::Left) {
            if let Some(to) = drop_at.filter(|to| *to != from) {
                campaign(actions, CampaignEdit::Move { from, to });
            }
            st.drag = None;
        }
    }
    controls::readout(ui, "Drag a mission to change the order", None);
}

/// The right of the Campaigns page: the selected mission's settings and
/// Play from it.
pub fn campaign_inspector(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let e = &app.game_setup.campaign;
    let Some((i, m)) = e.selected.and_then(|i| e.missions.get(i).map(|m| (i, m))) else {
        states::empty(ui, "Select a mission");
        return;
    };
    let set = |actions: &mut Vec<Action>, v: serde_json::Value| campaign(actions, CampaignEdit::Set { index: i, set: v });
    theme::section(ui, &m.name);
    controls::readout(ui, &format!("{} · {}", game_label(m.game.as_deref().unwrap_or("halo2")), m.map), None);
    ui.text_colored(theme::DIM, "Difficulty");
    let mut options = vec!["Player's"];
    options.extend(["Easy", "Normal", "Heroic", "Legendary"]);
    let on = m
        .difficulty
        .as_deref()
        .and_then(|d| content::campaign_list::DIFFICULTIES.iter().position(|x| *x == d))
        .map_or(0, |n| n + 1);
    if let Some(n) = controls::segmented(ui, &options, "mission-difficulty", on) {
        set(actions, json!({"difficulty": if n == 0 { serde_json::Value::Null } else { json!(content::campaign_list::DIFFICULTIES[n - 1]) }}));
    }
    ui.text_colored(theme::DIM, "Co-op seats");
    let seats = ["Any", "1", "2", "3", "4"];
    let on = m.coop.map_or(0, usize::from);
    if let Some(n) = controls::segmented(ui, &seats, "mission-coop", on) {
        set(actions, json!({"coop": if n == 0 { serde_json::Value::Null } else { json!(n) }}));
    }
    theme::section(ui, "Skulls");
    for (k, card) in cards(&content::skull_set::SkullSet::new("")).iter().enumerate() {
        let on = m.skulls.iter().any(|s| s == card.key);
        if k % 3 != 0 {
            ui.same_line();
        }
        let glyph = Some((icon::SHIELD, if card.gold { GOLD } else { SILVER }));
        if controls::filter_chip(ui, glyph, card.name, &format!("mission-skull-{}", card.key), on) {
            let mut next: Vec<String> = m.skulls.iter().filter(|s| *s != card.key).cloned().collect();
            if !on {
                next.push(card.key.to_owned());
            }
            set(actions, json!({"skulls": if next.is_empty() { serde_json::Value::Null } else { json!(next) }}));
        }
    }
    theme::section(ui, "Start and end");
    let width = ui.content_region_avail()[0];
    let mut start = m.start.unwrap_or(0);
    if controls::count_bar(ui, "mission-start", "Start", &mut start, 0, 15, width) {
        set(actions, json!({"start": start}));
    }
    ui.set_item_tooltip("The starting location the mission begins at (0: the level's own first)");
    let mut end = m.end.clone().unwrap_or_default();
    ui.set_next_item_width(width);
    if ui.input_text("##mission-end", &mut end).hint("end trigger volume (the level's own end)").build() {
        set(actions, json!({"end": if end.is_empty() { serde_json::Value::Null } else { json!(end) }}));
    }
    ui.spacing();
    if theme::button(ui, &format!("{} Play from here###mission-play", icon::PLAY), ButtonKind::Primary) {
        send(actions, SetupAction::PlayMission(i));
    }
    ui.set_item_tooltip("Open this mission's level, then start the editor's game on it");
    if theme::button(ui, &format!("{} Remove###mission-remove", icon::TRASH), ButtonKind::Danger) {
        campaign(actions, CampaignEdit::Remove(i));
    }
}

// ---- Firefight ----

fn arrival_index(a: Arrival) -> usize {
    a.number() as usize
}

const ARRIVALS: [&str; 4] = ["auto", "foot", "ship", "pod"];

fn drop_label(d: &Drop) -> String {
    match d {
        Drop::Edge => "Edge".into(),
        Drop::PreferZone(z) => format!("Drop {}", z + 1),
        Drop::Role(r) => format!("{r:?}"),
    }
}

/// The Firefight tool of the Map home: place rows, the crates, the home
/// team and lives, the wave table, and Save.
pub fn firefight_panel(ui: &Ui, app: &mut App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    if !app.session.is_open() {
        states::empty(ui, "No map is open. Open a multiplayer map to set up Firefight on it");
        return;
    }
    app.firefight_tool();
    let places = ff::places(app);
    let problems = app.firefight_problems();
    let dirty = app.firefight_dirty();
    let items = ff::item_collections(app);
    let focus = app.session.camera().target;
    let t = &app.game_setup.firefight;
    let has_drop = places.iter().any(|p| p.1 == LabelKind::Drop);
    let refusal = (!has_drop).then(|| "place a wave drop first: a Firefight map needs one".to_owned());
    save_row(ui, app, "ff-save", dirty, refusal, Saved::Firefight, actions);
    ui.same_line();
    let mut overlay = t.overlay;
    if controls::toggle(ui, "Overlay", "ff-overlay", &mut overlay) {
        firefight(actions, FirefightEdit::Overlay(overlay));
    }
    if theme::fold(ui, "Places", true) {
        let place = |actions: &mut Vec<Action>, kind: LabelKind, team: u8| {
            actions.push(Action::PlaceLabelAt { kind, at: focus, facing: 0.0, team, phase: 0 });
        };
        if theme::button(ui, &format!("{} Wave drop###ff-place-drop", icon::PLUS), ButtonKind::Secondary) {
            place(actions, LabelKind::Drop, 0);
        }
        ui.set_item_tooltip("A drop where a wave's squads arrive, at the camera's focus");
        ui.same_line();
        if theme::button(ui, &format!("{} Defend point###ff-place-base", icon::PLUS), ButtonKind::Secondary) {
            let team = app.session.scenario().map_or(0, |s| crate::app::ground::next_team_phase(s, LabelKind::Base).0);
            place(actions, LabelKind::Base, team);
        }
        ui.same_line();
        if theme::button(ui, &format!("{} Cover###ff-place-cover", icon::PLUS), ButtonKind::Secondary) {
            place(actions, LabelKind::Cover, 0);
        }
        if places.is_empty() {
            states::empty(ui, "No drop, defend point or cover yet");
        }
        let mut drop = 0;
        for (flag, kind, _, _, team) in &places {
            let text = match kind {
                LabelKind::Drop => {
                    drop += 1;
                    let arrivals: Vec<&str> =
                        ff::arrivals_at(&t.waves, drop - 1).into_iter().map(|a| ARRIVALS[arrival_index(a)]).collect();
                    if arrivals.is_empty() {
                        format!("Drop {drop}  · flag {flag}")
                    } else {
                        format!("Drop {drop}  · flag {flag} · {}", arrivals.join(", "))
                    }
                }
                LabelKind::Base => format!("Defend point · {} · flag {flag}", if *team == 0 { "red" } else { "blue" }),
                _ => format!("Cover · flag {flag}"),
            };
            if ui.selectable(format!("{text}###ff-place-{flag}")) {
                app_select(actions, *flag);
            }
        }
    }
    if theme::fold(ui, "Crates", true) {
        let pick = t.item.clone().or_else(|| items.first().cloned());
        let width = ui.content_region_avail()[0];
        if let Some(_c) = theme::combo(ui, "##ff-item", pick.as_deref().unwrap_or("No item collection"), width) {
            for it in &items {
                if ui.selectable_config(it).selected(pick.as_deref() == Some(it)).build() {
                    firefight(actions, FirefightEdit::Item(it.clone()));
                }
            }
        }
        let _off = ui.begin_disabled_with_cond(pick.is_none());
        for (kind, label) in [(SupplyKind::Weapon, "Weapon crate"), (SupplyKind::Ammo, "Ammo crate")] {
            if theme::button(ui, &format!("{} {label}###ff-crate-{}", icon::PLUS, kind.word()), ButtonKind::Secondary) {
                if let Some(item) = pick.clone() {
                    firefight(actions, FirefightEdit::AddSupply(Supply { kind, item, at: focus, facing: 0.0 }));
                }
            }
            ui.same_line();
        }
        ui.new_line();
        drop(_off);
        for (i, s) in t.supplies.iter().enumerate() {
            let short = s.item.rsplit('\\').next().unwrap_or(&s.item);
            let on = t.selected == Some(i);
            if ui.selectable_config(format!("{} · {short}###ff-crate-{i}", s.kind.word())).selected(on).build() {
                firefight(actions, FirefightEdit::SelectSupply(Some(i)));
            }
            if on {
                if theme::button(ui, &format!("Move to focus###ff-crate-move-{i}"), ButtonKind::Ghost) {
                    firefight(actions, FirefightEdit::MoveSupply { index: i, at: focus, facing: None });
                }
                ui.same_line();
                if theme::button(ui, &format!("{} Remove###ff-crate-rm-{i}", icon::TRASH), ButtonKind::Danger) {
                    firefight(actions, FirefightEdit::RemoveSupply(i));
                }
            }
        }
    }
    if theme::fold(ui, "Team and lives", false) {
        if let Some(n) = controls::segmented(ui, &["Red home", "Blue home"], "ff-home", usize::from(t.home)) {
            firefight(actions, FirefightEdit::Home(n as u8));
        }
        let width = ui.content_region_avail()[0];
        let mut pool = u32::from(t.waves.lives.pool_start);
        if controls::count_bar(ui, "ff-pool", "Lives", &mut pool, 0, 99, width) {
            firefight(actions, FirefightEdit::Lives { pool_start: Some(pool as u16), per_round_bonus: None });
        }
        let mut bonus = u32::from(t.waves.lives.per_round_bonus);
        if controls::count_bar(ui, "ff-bonus", "Per round", &mut bonus, 0, 20, width) {
            firefight(actions, FirefightEdit::Lives { pool_start: None, per_round_bonus: Some(bonus as u16) });
        }
    }
    if theme::fold(ui, "Waves", true) {
        wave_table(ui, t, st, actions);
    }
    if !problems.is_empty() {
        theme::section(ui, "Problems");
        for p in &problems {
            let what = match p.what {
                forge_doc::waves::ProblemKind::ClassNotBuilt => "its class is not one the ground builds",
                forge_doc::waves::ProblemKind::ZoneNotPlaced => "it prefers a drop that is not placed",
            };
            ui.text_colored(theme::WARN, format!("{} Round {} wave {} squad {}: {what}", icon::ALERT_TRIANGLE, p.round, p.wave, p.squad));
        }
    }
}

fn app_select(actions: &mut Vec<Action>, flag: usize) {
    actions.push(Action::Select(Some((BlockKind::NetgameFlags, flag))));
}

fn skull_chips(ui: &Ui, id: &str, on: &[firefight::Skull]) -> Option<Vec<firefight::Skull>> {
    let mut out = None;
    for (k, s) in ff::SKULLS.iter().enumerate() {
        if k % 4 != 0 {
            ui.same_line();
        }
        let has = on.contains(s);
        if controls::filter_chip(ui, None, &ff::skull_word(*s), &format!("{id}-{k}"), has) {
            let mut next: Vec<_> = on.iter().copied().filter(|x| x != s).collect();
            if !has {
                next.push(*s);
            }
            out = Some(next);
        }
    }
    out
}

/// The wave table: a round's waves, each with its squads in rows, the
/// round's skulls and the set's.
fn wave_table(ui: &Ui, t: &ff::FirefightTool, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    let def = &t.waves;
    let rounds: Vec<String> = (1..=def.rounds.len()).map(|r| format!("Round {r}")).collect();
    let labels: Vec<&str> = rounds.iter().map(String::as_str).collect();
    if let Some(r) = controls::segmented(ui, &labels, "ff-round", t.round) {
        firefight(actions, FirefightEdit::Round(r));
    }
    if theme::button(ui, &format!("{} Round###ff-round-add", icon::PLUS), ButtonKind::Ghost) {
        firefight(actions, FirefightEdit::AddRound);
    }
    ui.same_line();
    if theme::button(ui, &format!("{} Round###ff-round-rm", icon::TRASH), ButtonKind::Ghost) {
        firefight(actions, FirefightEdit::RemoveRound(t.round));
    }
    ui.same_line();
    if theme::button(ui, "Holdout###ff-reset", ButtonKind::Ghost) {
        firefight(actions, FirefightEdit::ResetWaves);
    }
    ui.set_item_tooltip("Back to the built-in set, Holdout");
    let Some(round) = def.rounds.get(t.round) else { return };
    let r = t.round;
    ui.text_colored(theme::DIM, "This round's skulls");
    if let Some(next) = skull_chips(ui, "ff-round-skull", &round.skulls_on) {
        firefight(actions, FirefightEdit::RoundSkulls { round: r, skulls: next });
    }
    ui.text_colored(theme::DIM, "The set's skulls (sets 2 to 4)");
    if let Some(next) = skull_chips(ui, "ff-set-skull", &def.set.skulls) {
        firefight(actions, FirefightEdit::SetSkulls(next));
    }
    let _ = st.round_skull;
    let width = ui.content_region_avail()[0];
    for (w, wave) in round.waves.iter().enumerate() {
        theme::section(ui, if wave.boss { format!("Wave {} · boss", w + 1) } else { format!("Wave {}", w + 1) });
        for (s, squad) in wave.squads.iter().enumerate() {
            let id = format!("ff-{r}-{w}-{s}");
            let set = |actions: &mut Vec<Action>, v: serde_json::Value| {
                firefight(actions, FirefightEdit::Squad { round: r, wave: w, squad: Some(s), set: v });
            };
            if let Some(_c) = theme::combo(ui, &format!("##{id}-class"), &squad.class, 96.0) {
                for c in forge_doc::waves::CLASSES {
                    if ui.selectable_config(c).selected(squad.class == c).build() {
                        set(actions, json!({"class": c}));
                    }
                }
            }
            ui.same_line();
            if let Some(n) = controls::segmented(ui, &["Auto", "Foot", "Ship", "Pod"], &format!("{id}-arrival"), arrival_index(squad.arrival)) {
                set(actions, json!({"arrival": ARRIVALS[n]}));
            }
            ui.same_line();
            if let Some(_c) = theme::combo(ui, &format!("##{id}-drop"), &drop_label(&squad.drop), 90.0) {
                if ui.selectable("Edge") {
                    set(actions, json!({"drop": "edge"}));
                }
                for z in 0..8u8 {
                    if ui.selectable(format!("Drop {}", z + 1)) {
                        set(actions, json!({"drop": {"prefer_zone": z}}));
                    }
                }
                for role in ["line", "flank", "heavy"] {
                    if ui.selectable(role) {
                        set(actions, json!({"drop": {"role": role}}));
                    }
                }
            }
            ui.same_line();
            if controls::icon_tool(ui, &controls::ToolItem::new(controls::Mark::Font(icon::TRASH), &format!("{id}-rm"), "Remove this squad")) {
                firefight(actions, FirefightEdit::RemoveSquad { round: r, wave: w, squad: s });
            }
            let third = (width - 16.0) / 3.0;
            let mut per = u32::from(squad.count.per_player);
            if controls::count_bar(ui, &format!("{id}-per"), "Per player", &mut per, 0, 8, third) {
                set(actions, json!({"count": {"per_player": per, "min": squad.count.min, "max": squad.count.max}}));
            }
            ui.same_line();
            let mut max = u32::from(squad.count.max);
            if controls::count_bar(ui, &format!("{id}-max"), "Most", &mut max, 1, 20, third) {
                let min = squad.count.min.min(max as u16);
                set(actions, json!({"count": {"per_player": squad.count.per_player, "min": min, "max": max}}));
            }
            ui.same_line();
            let mut tier = u32::from(squad.weapon_tier);
            if controls::count_bar(ui, &format!("{id}-tier"), "Weapons", &mut tier, 0, 3, third) {
                set(actions, json!({"weapon_tier": tier}));
            }
        }
        if theme::button(ui, &format!("{} Squad###ff-{r}-{w}-add", icon::PLUS), ButtonKind::Ghost) {
            firefight(actions, FirefightEdit::Squad { round: r, wave: w, squad: None, set: json!({}) });
        }
    }
}

// ---- Siege ----

/// The Siege tool of the Map home: Plan from map, the phase timeline
/// with each phase's sites, spawn areas and gates, the goal, and Save.
pub fn siege_panel(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    if !app.session.is_open() {
        states::empty(ui, "No map is open. Open a multiplayer map to lay out Siege on it");
        return;
    }
    app.siege_tool();
    let flags = app.session.scenario().map_or(0, |s| s.block(BlockKind::NetgameFlags).len());
    let starts = app.session.scenario().map_or(0, |s| s.block(BlockKind::StartingLocations).len());
    let t = &app.game_setup.siege;
    let l = &t.layout;
    save_row(ui, app, "siege-save", t.dirty(), l.refusal(), Saved::Siege, actions);
    ui.same_line();
    if theme::button(ui, "Plan from map###siege-plan", ButtonKind::Secondary) {
        send(actions, SetupAction::PlanSiege);
    }
    ui.set_item_tooltip("Lay the sites, spawns and phases out between the two flag stands, as siege.layout does");
    ui.same_line();
    let mut overlay = t.overlay;
    if controls::toggle(ui, "Overlay", "siege-overlay", &mut overlay) {
        siege(actions, SiegeEdit::Overlay(overlay));
    }
    // The timeline: a column per phase, the final assault last.
    let last = l.phases();
    let names: Vec<String> =
        (0..=last).map(|p| if p == last { "Final".to_owned() } else { format!("Phase {}", p + 1) }).collect();
    let labels: Vec<&str> = names.iter().map(String::as_str).collect();
    if let Some(p) = controls::segmented(ui, &labels, "siege-phase", t.phase.clamp(0, last) as usize) {
        siege(actions, SiegeEdit::Phase(p as i32));
    }
    let width = ui.content_region_avail()[0];
    let col = ((width - 4.0 * f32::from(last as u16)) / (last + 1) as f32).max(60.0);
    let draw_list = ui.get_window_draw_list();
    let [x0, y0] = ui.cursor_screen_pos();
    let rows = 4.0 * ui.text_line_height_with_spacing();
    for p in 0..=last {
        let x = x0 + p as f32 * (col + 4.0);
        let on = p == t.phase;
        draw_list
            .add_rect([x, y0], [x + col, y0 + rows], if on { theme::SELECT } else { theme::INPUT })
            .rounding(3.0)
            .filled(true)
            .build();
        let count = |list: &[(u32, i32)]| list.iter().filter(|s| s.1 == p).count();
        let lines = [
            if p == last { format!("Goal {}", l.goal.map_or("-".into(), |g| g.to_string())) } else { format!("{} sites", count(&l.sites)) },
            format!("{} attack", count(&l.attack)),
            format!("{} defend", count(&l.defend)),
            format!("{} gates", l.barriers.iter().filter(|b| b.phase == p).count()),
        ];
        for (n, text) in lines.iter().enumerate() {
            draw_list.add_text([x + 6.0, y0 + 2.0 + n as f32 * ui.text_line_height_with_spacing()], theme::TEXT, theme::fit(ui, text, col - 8.0));
        }
    }
    drop(draw_list);
    ui.dummy([width, rows + 4.0]);
    let phase = t.phase.clamp(0, last);
    theme::section(ui, if phase == last { "Final assault".to_owned() } else { format!("Phase {}", phase + 1) });
    if phase == last {
        ui.text_colored(theme::DIM, "The goal: the flag the final assault takes");
        if let Some(_c) = theme::combo(ui, "##siege-goal", &l.goal.map_or("None".into(), |g| format!("flag {g}")), width) {
            if ui.selectable("None") {
                siege(actions, SiegeEdit::Goal(None));
            }
            for f in 0..flags as u32 {
                if ui.selectable_config(format!("flag {f}")).selected(l.goal == Some(f)).build() {
                    siege(actions, SiegeEdit::Goal(Some(f)));
                }
            }
        }
    } else {
        ui.text_colored(theme::DIM, "Sites: the flags this phase takes");
        for f in 0..flags as u32 {
            let site = l.sites.iter().find(|s| s.0 == f).map(|s| s.1);
            if site.is_some_and(|s| s != phase) || l.goal == Some(f) {
                continue;
            }
            if controls::filter_chip(ui, None, &format!("flag {f}"), &format!("siege-site-{f}"), site == Some(phase)) {
                siege(actions, SiegeEdit::Site { flag: f, phase: if site.is_some() { None } else { Some(phase) } });
            }
            ui.same_line();
        }
        ui.new_line();
    }
    for (side, list, label) in [(Side::Attack, &l.attack, "Attack spawns"), (Side::Defend, &l.defend, "Defend spawns")] {
        ui.text_colored(theme::DIM, label);
        for s in 0..starts as u32 {
            let at = list.iter().find(|x| x.0 == s).map(|x| x.1);
            if at.is_some_and(|a| a != phase) {
                continue;
            }
            let id = format!("siege-{}-{s}", side.word());
            if controls::filter_chip(ui, None, &format!("start {s}"), &id, at == Some(phase)) {
                siege(actions, SiegeEdit::Start { start: s, side, phase: if at.is_some() { None } else { Some(phase) } });
            }
            ui.same_line();
        }
        ui.new_line();
    }
    ui.text_colored(theme::DIM, "Gates opening in this phase");
    let gates: Vec<_> = l.barriers.iter().filter(|b| b.phase == phase).collect();
    if gates.is_empty() {
        controls::readout(ui, "None. Select a crate, a machine, scenery or a vehicle and add it", None);
    }
    for b in gates {
        if ui.selectable(format!("{} {}  ({})###siege-gate-{}-{}", b.block.name(), b.index, icon::CLOSE, b.block.name(), b.index)) {
            siege(actions, SiegeEdit::Barrier { block: b.block, index: b.index, phase: None });
        }
        ui.set_item_tooltip("Click to take the gate out");
    }
    let picked = app.session.selected().filter(|(k, _)| forge_doc::SOLID_BLOCKS.contains(k));
    let _off = ui.begin_disabled_with_cond(picked.is_none() || phase == 0);
    if theme::button(ui, &format!("{} Selection as a gate###siege-gate-add", icon::PLUS), ButtonKind::Ghost) {
        if let Some((block, index)) = picked {
            siege(actions, SiegeEdit::Barrier { block, index: index as u32, phase: Some(phase) });
        }
    }
    drop(_off);
    if let Some(why) = l.refusal() {
        ui.text_colored(theme::WARN, format!("{} {why}", icon::ALERT_TRIANGLE));
    }
}

// ---- Game variants ----

fn edit_variants(actions: &mut Vec<Action>, e: VariantsEdit) {
    send(actions, SetupAction::Variants(e));
}

const BUILTIN_POPUP: &str = "Start from a built-in variant###variants-builtin-dialog";
const ENTRY_POPUP: &str = "Give it to a playlist entry###variants-entry-dialog";

/// A game type's glyph, for its rows.
fn type_icon(ty: GameType) -> &'static str {
    match ty {
        GameType::Ctf => icon::FLAG,
        GameType::Slayer => icon::SWORDS,
        GameType::Oddball => icon::BOX,
        GameType::King => icon::MOUNTAIN,
        GameType::Juggernaut => icon::SHIELD,
        GameType::Territories => icon::MAP,
        GameType::Assault => icon::ZAP,
        GameType::Script => icon::SCROLL,
        GameType::Other(_) => icon::COG,
    }
}

/// What a game type plays like, one line.
fn type_note(ty: GameType) -> &'static str {
    match ty {
        GameType::Ctf => "Take the other team's flag to your base",
        GameType::Slayer => "Score by killing",
        GameType::Oddball => "Score by holding the ball",
        GameType::King => "Score by holding the hill",
        GameType::Juggernaut => "One strong player, hunted by the rest",
        GameType::Territories => "Hold more territories than the other team",
        GameType::Assault => "Plant the bomb in their base, or defend",
        GameType::Script => "Plays a rules script",
        GameType::Other(_) => "A game type of another engine",
    }
}

/// The two values of a setting that is an on and an off, as (off, on): the
/// choices are Off and On, No and Yes, or Disabled and Enabled.
fn switch_values(choices: &[(i32, String)]) -> Option<(i32, i32)> {
    let [a, b] = choices else { return None };
    let (la, lb) = (a.1.trim().to_lowercase(), b.1.trim().to_lowercase());
    [("off", "on"), ("no", "yes"), ("disabled", "enabled")].into_iter().find_map(|(off, on)| {
        if la == off && lb == on {
            Some((a.0, b.0))
        } else if la == on && lb == off {
            Some((b.0, a.0))
        } else {
            None
        }
    })
}

/// The Game variants list, in three groups: a new variant of each game
/// type, a copy of one of the disc's built-in variants (a searchable
/// picker), and the files saved in the game's `game-variants` folder.
pub fn variants_list(ui: &Ui, app: &mut App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    app.variants_editor();
    let width = ui.content_region_avail()[0];
    theme::section(ui, "New");
    for (key, ty) in VariantsPage::types() {
        let item = controls::MenuItem::new((), format!("variant-new-{key}"), type_icon(ty), ty.label(), type_note(ty));
        if controls::rich_row(ui, &item, width) {
            edit_variants(actions, VariantsEdit::New(ty));
        }
    }
    theme::section(ui, "Built-in");
    if controls::picker(ui, "Start from a built-in variant", "variants-builtin") {
        edit_variants(actions, VariantsEdit::Picker(Picker::Builtin, true));
    }
    ui.set_item_tooltip("Copy one of the game's own variants, then change it");
    builtin_dialog(ui, app, st, actions);
    theme::section(ui, "Saved");
    let open = app.game_setup.variants.file.clone();
    let files = st.variant_files.get_or_insert_with(|| app.variants_files_typed());
    if files.is_empty() {
        states::empty(ui, "None saved yet");
    }
    for (name, path, ty) in files.iter() {
        let file = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let item = controls::MenuItem::new((), format!("variant-file-{}", path.display()), type_icon(*ty), name.clone(), file)
            .current(open.as_ref() == Some(path));
        if controls::rich_row(ui, &item, width) {
            edit_variants(actions, VariantsEdit::File(path.clone()));
        }
    }
}

/// The built-in variants of the disc, filtered by what is typed, a row each
/// with its game type's glyph. Up while the page's `builtin_picker` is.
fn builtin_dialog(ui: &Ui, app: &mut App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    let mut want = app.game_setup.variants.builtin_picker;
    if want && !ui.is_popup_open(BUILTIN_POPUP) {
        st.variant_query.clear();
    }
    controls::dialog(ui, BUILTIN_POPUP, &mut want, [420.0, 300.0], [560.0, 640.0], || {
        let width = ui.content_region_avail()[0];
        theme::section(ui, "Built-in variants");
        theme::search(ui, "variants-builtin-search", "Search built-in variants", &mut st.variant_query, width);
        let words: Vec<String> = st.variant_query.split_whitespace().map(str::to_lowercase).collect();
        let mut rows: Vec<(usize, String, GameType)> = Vec::new();
        if let Some(e) = app.game_setup.variants.editor() {
            for (i, b) in e.builtins().iter().enumerate() {
                let name = variants::panel::strip_icon(&b.name());
                let hay = format!("{name} {}", b.game_type().label()).to_lowercase();
                if words.iter().all(|w| hay.contains(w.as_str())) {
                    rows.push((i, name, b.game_type()));
                }
            }
        }
        if rows.is_empty() {
            states::empty(ui, "No built-in variant matches");
        }
        let mut picked = None;
        theme::bounded_list(ui, "##variants-builtin-list", width, 36.0, rows.len(), 10, || {
            let inner = ui.content_region_avail()[0];
            for (i, name, ty) in &rows {
                let item = controls::MenuItem::new((), format!("variant-builtin-{i}"), type_icon(*ty), name.clone(), ty.label());
                if controls::rich_row(ui, &item, inner) {
                    picked = Some(*i);
                }
            }
        });
        let mut close = false;
        if let Some(i) = picked {
            edit_variants(actions, VariantsEdit::Builtin(i));
            close = true;
        }
        close | controls::ghost(ui, "Close", "variants-builtin-close")
    });
    app.game_setup.variants.builtin_picker = want;
}

/// The entries of the open playlist file, a caption a playlist and a row an
/// entry: the one to give the open variant to. Up while the page's
/// `entry_picker` is.
fn entry_dialog(ui: &Ui, app: &mut App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    let mut want = app.game_setup.variants.entry_picker;
    if want && !ui.is_popup_open(ENTRY_POPUP) {
        st.entry_query.clear();
    }
    controls::dialog(ui, ENTRY_POPUP, &mut want, [420.0, 300.0], [560.0, 640.0], || {
        let width = ui.content_region_avail()[0];
        theme::section(ui, "Playlist entries");
        theme::search(ui, "variants-entry-search", "Search playlists", &mut st.entry_query, width);
        let words: Vec<String> = st.entry_query.split_whitespace().map(str::to_lowercase).collect();
        let groups: Vec<_> = app
            .variants_entries()
            .into_iter()
            .filter(|(_, title, _)| words.iter().all(|w| title.to_lowercase().contains(w.as_str())))
            .collect();
        if groups.is_empty() {
            states::empty(ui, "No playlist matches");
        }
        let count: usize = groups.iter().map(|(_, _, entries)| entries.len() + 1).sum();
        let mut picked = None;
        theme::bounded_list(ui, "##variants-entry-list", width, 36.0, count, 10, || {
            let inner = ui.content_region_avail()[0];
            for (p, title, entries) in &groups {
                theme::list_caption(ui, title);
                for (n, label, what) in entries {
                    let item = controls::MenuItem::new((), format!("variant-entry-{p}-{n}"), icon::LAYERS, label.clone(), what.clone());
                    if controls::rich_row(ui, &item, inner) {
                        picked = Some((*p, *n));
                    }
                }
            }
        });
        let mut close = false;
        if let Some(at) = picked {
            edit_variants(actions, VariantsEdit::Target(Some(at)));
            close = true;
        }
        close | controls::ghost(ui, "Close", "variants-entry-close")
    });
    app.game_setup.variants.entry_picker = want;
}

/// The open variant's name and what it is, then its settings by page, each
/// a control of its own kind: a switch for an on and an off, a menu of the
/// values the game offers, or the number when the disc's definitions are
/// not at hand.
pub fn variants_form(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    app.variants_editor();
    let script = app.variants_script();
    let Some(e) = app.game_setup.variants.editor() else { return };
    let Some(v) = e.current() else {
        states::empty(ui, "Pick a game type or a saved variant to start");
        return;
    };
    theme::section(ui, "Name");
    let mut name = v.name();
    ui.set_next_item_width(280.0);
    if ui.input_text("##variant-name", &mut name).build() && name != v.name() {
        edit_variants(actions, VariantsEdit::Name(name));
    }
    ui.same_line();
    let what = script.as_ref().map_or_else(|| v.game_type().label(), |(what, _)| what.clone());
    controls::readout(ui, &what, None);
    if let Some((_, Some(starter))) = &script {
        ui.same_line();
        if controls::ghost(ui, "Open script", "variants-open-script") {
            send(actions, SetupAction::OpenScript(starter.clone()));
        }
        ui.set_item_tooltip("Show the script in the Game types editor");
    }
    let label_w = 230.0;
    for page in e.schema().pages_for(v.game_type()) {
        theme::section(ui, &page.title);
        for id in &page.settings {
            let (Some(def), Some(value)) = (e.schema().settings.get(id), v.get(*id)) else { continue };
            ui.align_text_to_frame_padding();
            ui.text(&def.title);
            ui.same_line_with_pos(label_w);
            let key = format!("variant-set-{}", id.0);
            let choices: Vec<(i32, String)> = def.choices.iter().map(|c| (c.value, c.label.to_string())).collect();
            if choices.is_empty() {
                let mut text = value.to_string();
                ui.set_next_item_width(120.0);
                if ui.input_text(format!("##{key}"), &mut text).enter_returns_true(true).build()
                    && let Ok(n) = text.trim().parse::<i32>()
                {
                    edit_variants(actions, VariantsEdit::Set { id: *id, value: n });
                }
            } else if let Some((off, on)) = switch_values(&choices) {
                let now = value == on;
                if controls::switch(ui, if now { "On" } else { "Off" }, &key, now) {
                    edit_variants(actions, VariantsEdit::Set { id: *id, value: if now { off } else { on } });
                }
                if !def.help.is_empty() {
                    ui.set_item_tooltip(controls::tooltip(&def.help));
                }
            } else if let Some(_list) = controls::field_menu(ui, &e.value_text(*id, value), &key, &def.help) {
                for c in &def.choices {
                    if ui.selectable_config(format!("{}##{key}-{}", c.label, c.value)).selected(c.value == value).build() {
                        edit_variants(actions, VariantsEdit::Set { id: *id, value: c.value });
                    }
                }
            }
        }
    }
}

/// Save, the edit history, what the game would reject, and where the
/// variant is used: Launch on the open level, or a playlist entry picked
/// from the open playlist file.
pub fn variants_inspector(ui: &Ui, app: &mut App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    app.variants_editor();
    entry_dialog(ui, app, st, actions);
    let entries = app.variants_entries();
    let page = &app.game_setup.variants;
    if let Some(note) = page.note {
        ui.text_colored(theme::WARN, note);
    }
    let Some(e) = page.editor().filter(|e| e.current().is_some()) else {
        states::empty(ui, "No game variant is open");
        return;
    };
    if theme::button(ui, &format!("{} Save###variants-save", icon::SAVE), ButtonKind::Primary) {
        send(actions, SetupAction::Save(Saved::Variants));
        st.variant_files = None;
    }
    ui.set_item_tooltip("Write it to the game's game-variants folder: Custom Games and Launch read it there");
    let changed = e.has_changes();
    if changed {
        ui.same_line();
        controls::readout(ui, "Unsaved changes", None);
    }
    if controls::action_off(ui, "Undo", "variants-undo", (!e.can_undo()).then_some("Nothing to undo")) {
        edit_variants(actions, VariantsEdit::Undo);
    }
    ui.same_line();
    if controls::action_off(ui, "Redo", "variants-redo", (!e.can_redo()).then_some("Nothing to redo")) {
        edit_variants(actions, VariantsEdit::Redo);
    }
    ui.same_line();
    if controls::action_off(ui, "Revert", "variants-revert", (!changed).then_some("No changes since it was opened or saved")) {
        edit_variants(actions, VariantsEdit::Revert);
    }
    ui.same_line();
    if controls::ghost(ui, "Close", "variants-close") {
        edit_variants(actions, VariantsEdit::Close);
    }
    if let Some(file) = &page.file {
        controls::readout(ui, &file.display().to_string(), None);
    }
    for issue in e.issues() {
        ui.text_wrapped(issue.to_string());
    }
    theme::section(ui, "Use it");
    let no_level = (!app.session.is_open()).then_some("Open a level first: the game plays it there");
    if controls::action_off(ui, "Save and launch in the open level", "variants-launch", no_level) {
        send(actions, SetupAction::LaunchVariant);
        st.variant_files = None;
    }
    ui.text_disabled("Give it to an entry of the open playlist file");
    let target = page.target.and_then(|(p, n)| {
        let (_, title, list) = entries.iter().find(|(hp, _, _)| *hp == p)?;
        let (_, label, _) = list.iter().find(|(en, _, _)| *en == n)?;
        Some(format!("{title}, {label}"))
    });
    let none_open = entries.is_empty();
    let clicked = {
        let _off = ui.begin_disabled_with_cond(none_open);
        controls::picker(ui, target.as_deref().unwrap_or("Pick an entry"), "variants-entry")
    };
    if none_open {
        ui.text_disabled("Open a playlist file first (Content > Playlists)");
    } else if clicked {
        edit_variants(actions, VariantsEdit::Picker(Picker::Entry, true));
    }
    let why = if none_open {
        Some("Open a playlist file first (Content > Playlists)")
    } else if target.is_none() {
        Some("Pick an entry first")
    } else {
        None
    };
    if controls::action_off(ui, "Give to entry", "variants-use", why)
        && let Some((p, n)) = page.target
    {
        send(actions, SetupAction::UseVariant { playlist: p, entry: n });
    }
}
