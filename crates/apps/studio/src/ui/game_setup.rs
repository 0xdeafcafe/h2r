//! Game setup's pages and tools (docs/apps/studio/game-setup.md): the
//! Skulls and Campaigns tabs on the Engine bench, each a page of its own,
//! the game type page's Map setup lens, and the Firefight and Siege
//! editors of the Map home. Game content and the Presets lens are
//! `ui::game_content` and `ui::game_presets`. Every control sends an
//! [`Action::GameSetup`]; the agent API's `skulls.*`, `campaign.*`,
//! `firefight.*` and `siege.*` make the same edits.
use dear_imgui_rs::{TableColumnFlags, TableColumnWidth, Ui};
use firefight::{Arrival, Drop};
use scenario_edit::{BlockKind, LabelKind};
use serde_json::json;

use crate::app::game_setup::campaign::{self as camp, CampaignEdit, LevelState, Pickable};
use crate::app::game_setup::firefight::{self as ff, FirefightEdit, Supply, SupplyKind};
use crate::app::game_setup::siege::{self, Side, SiegeEdit};
use crate::app::game_setup::skulls::{self as sk, Card, Listed, SkullsEdit, cards};
use crate::app::game_setup::{Check, MapMode, Resolve, SaveAs, Saved, SetupAction};
use crate::app::{Action, App};
use crate::theme::{self, ButtonKind, ValueBar, icon};
use crate::ui::controls;
use crate::ui::states;

/// The pages' lists read from the packages, kept between frames: a read
/// walks every package that is on.
/// What the campaign levels are read from: the Halo 2 and Halo 1 sources
/// opened by hand, the content scan (a new scan is a new `Found`, so its
/// address keys it) and whether an import is running.
type LevelsRead = (Option<std::path::PathBuf>, Option<std::path::PathBuf>, usize, bool);

#[derive(Default)]
pub struct GameSetupUi {
    /// The saved skull sets and campaigns, keyed on the edit target and
    /// `GameSetup::written`: read again after a write or a package change.
    sets: Option<(String, Vec<Listed>)>,
    campaigns: Option<(String, Vec<(String, String, content::campaign_list::CampaignManifest)>)>,
    /// The levels Add mission offers and the missions' states, keyed on
    /// what the level catalogue reads them from.
    levels: Option<(LevelsRead, Vec<Pickable>)>,
    /// The mission being dragged.
    drag: Option<usize>,
    /// What Add mission's picker is searching for.
    mission_query: String,
    /// The Firefight editor's page: Map, Waves or Rules.
    ff_page: usize,
    /// The game type page's Presets lens.
    pub(crate) presets: crate::ui::game_presets::PresetsUi,
    /// Where the Skulls and Campaigns pages save, by what it was read
    /// for (the target, the name or key, where it came from).
    skull_place: Option<(String, Option<sk::Destination>)>,
    campaign_place: Option<(String, Option<camp::Destination>)>,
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

/// A page's heading with its unsaved note beside it, so the Save row
/// under it holds its buttons alone and keeps one line at any width.
fn page_heading(ui: &Ui, title: &str, dirty: bool) {
    theme::section(ui, title);
    if dirty {
        ui.same_line_with_spacing(0.0, 8.0);
        controls::readout(ui, "Unsaved changes", Some(theme::WARN));
    }
}

/// A field's label over it: the field keeps its name once it is filled,
/// and a narrow pane never cuts it.
fn field_label(ui: &Ui, label: &str) {
    let _ink = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::DIM);
    ui.text_wrapped(label);
}

/// One of `labels`: a segmented control where it fits the pane, else a
/// menu of the same choices as wide as the pane. The index picked.
fn choice(ui: &Ui, labels: &[&str], id: &str, selected: usize) -> Option<usize> {
    let width = ui.content_region_avail()[0];
    let names: Vec<String> = labels.iter().map(|s| (*s).to_owned()).collect();
    if controls::segmented_width(ui, &names) <= width {
        return controls::segmented(ui, labels, id, selected);
    }
    let _combo = theme::combo(ui, &format!("##{id}"), labels.get(selected).copied().unwrap_or_default(), width)?;
    labels
        .iter()
        .enumerate()
        .find_map(|(i, label)| controls::option_row(ui, format!("{label}###{id}-{i}"), i == selected).then_some(i))
}

/// The Save row: the button, off with the reason while the page cannot
/// be saved (said under the row too: [`save_reason`]). With no edit
/// target it stays on and asks which package first. The unsaved note is
/// the heading's ([`page_heading`]).
fn save_row(row: &mut controls::ActionGroup, app: &App, id: &str, refusal: Option<String>, what: Saved, actions: &mut Vec<Action>) -> bool {
    let why = refusal;
    let tip = if app.edit_target().is_none() { "Asks which package to save in, then saves" } else { "Save to the edit target" };
    let label = format!("{} Save###{id}", icon::SAVE);
    let width = controls::action_width(row.ui(), &label, ButtonKind::Primary);
    let clicked = row.item(width, |ui| {
        let clicked = {
            let _off = theme::off(ui, why.as_deref());
            theme::button(ui, &label, ButtonKind::Primary)
        };
        if why.is_none() {
            ui.set_item_tooltip(tip);
        }
        clicked
    });
    if clicked {
        send(actions, SetupAction::Save(what));
    }
    clicked
}

/// Under the Save row: why Save is off, in words rather than only on
/// hover, and with no package to save in, the choice of one in place.
fn save_reason(ui: &Ui, app: &App, id: &str, why: Option<&str>, actions: &mut Vec<Action>) {
    if let Some(why) = why {
        let mut text = why.to_owned();
        if let Some(c) = text.get(..1).map(str::to_uppercase) {
            text.replace_range(..1, &c);
        }
        controls::note(ui, &format!("{} {text}", icon::ALERT), Some(theme::WARN));
    }
    if app.edit_target().is_none() {
        controls::note(ui, "No package to save in: Save asks which, or choose one now", None);
        if theme::button(ui, &format!("{} Choose package…###{id}-target", icon::PACKAGE), ButtonKind::Secondary) {
            actions.push(Action::PickEditTarget);
        }
    }
}

// ---- Skulls ----

const GOLD: [f32; 4] = theme::SKULL_GOLD;
const SILVER: [f32; 4] = theme::SKULL_SILVER;

/// A skull painted at `c` (its centre) `r` across: the cranium, the eyes
/// and the teeth, in the skull's tier's colour.
fn paint_skull(dl: &theme::Paint, c: [f32; 2], r: f32, colour: [f32; 4], on: bool) {
    let ink = if on { colour } else { [colour[0], colour[1], colour[2], 0.35] };
    let hole = theme::CANVAS;
    dl.add_circle([c[0], c[1] - r * 0.12], r * 0.5, ink).filled(true).build();
    dl.add_rect([c[0] - r * 0.28, c[1] + r * 0.18], [c[0] + r * 0.28, c[1] + r * 0.5], ink).rounding(r * 0.08).filled(true).build();
    for dx in [-0.2, 0.2] {
        dl.add_circle([c[0] + r * dx, c[1] - r * 0.08], r * 0.12, hole).filled(true).build();
    }
    for dx in [-0.12, 0.0, 0.12] {
        dl.add_line([c[0] + r * dx, c[1] + r * 0.3], [c[0] + r * dx, c[1] + r * 0.5], hole).thickness(1.0).build();
    }
}

/// Where Save writes in the edit target, under the Save row. When a
/// different set or campaign is saved there, Save is off and the choice
/// is here: a copy under a free name beside it, or Replace, which names
/// the one it overwrites.
fn save_place(ui: &Ui, id: &str, what: Saved, place: Option<(&str, &str, Option<&str>, Option<&str>)>, actions: &mut Vec<Action>) -> bool {
    let Some((package, path, taken, copy)) = place else { return false };
    let (Some(name), Some(copy)) = (taken, copy) else {
        controls::note(ui, &format!("Saves to {path} in {package}"), None);
        return false;
    };
    {
        let _ink = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::WARN);
        ui.text_wrapped(format!("{path} in {package} holds {name}. Save it as a copy, or replace {name}."));
    }
    let mut clicked = false;
    controls::action_group(ui, |row| {
        if row.button(&format!("Save as {copy}###{id}-copy"), ButtonKind::Primary) {
            send(actions, SetupAction::SaveAs(what, SaveAs::Copy));
            clicked = true;
        }
        if row.button(&format!("Replace {name}###{id}-replace"), ButtonKind::Danger) {
            send(actions, SetupAction::SaveAs(what, SaveAs::Replace));
            clicked = true;
        }
    });
    clicked
}

/// The question New or another saved set or campaign waits on while the
/// open one has unsaved changes: Save, Discard or Cancel. Closing it is
/// Cancel, which keeps the open one and its selection. While Save cannot
/// work (`refusal`, the page's own reason: `App::setup_save_refusal`), the
/// question says why, offers no Save, and its first choice is `fix`, which
/// goes back to the page with the draft kept. It steps aside while the package
/// picker asks where a Save goes, and comes back if that is cancelled.
fn replace_dialog(ui: &Ui, popup: &str, id: &str, name: &str, waiting: bool, refusal: Option<&str>, fix: &str) -> Option<Resolve> {
    let mut want = waiting;
    if !want && !ui.is_popup_open(popup) {
        return None;
    }
    let mut answer = None;
    controls::dialog(ui, popup, &mut want, [380.0, 140.0], [540.0, 280.0], || {
        match refusal {
            None => ui.text_wrapped(format!("{name} has unsaved changes. Save them before it is replaced?")),
            Some(why) => {
                ui.text_wrapped(format!("{name} has unsaved changes, and it cannot be saved yet:"));
                controls::note(ui, &format!("{} {why}", icon::ALERT), Some(theme::ERROR));
            }
        }
        ui.spacing();
        // The one order of every unsaved-changes prompt: Cancel, Discard,
        // then Save, which Enter runs (ringed); Escape is Cancel.
        controls::action_group(ui, |row| {
            if refusal.is_none() && row.button(&format!("Cancel###{id}-cancel"), ButtonKind::Secondary) {
                answer = Some(Resolve::Cancel);
            }
            if row.button(&format!("Discard###{id}-discard"), ButtonKind::Danger) {
                answer = Some(Resolve::Discard);
            }
            match refusal {
                None => {
                    let save = row.button(&format!("Save###{id}-save"), ButtonKind::Primary);
                    theme::enter_ring(ui);
                    if save || controls::enter_pressed(ui) {
                        answer = Some(Resolve::Save);
                    }
                }
                Some(_) => {
                    if row.button(&format!("{fix}###{id}-fix"), ButtonKind::Primary) {
                        answer = Some(Resolve::Cancel);
                    }
                }
            }
        });
        answer.is_some()
    });
    if answer.is_none() && !want && waiting {
        answer = Some(Resolve::Cancel);
    }
    answer
}

const SKULLS_REPLACE_POPUP: &str = "Unsaved skull set###skulls-replace";
const CAMPAIGN_REPLACE_POPUP: &str = "Unsaved campaign###campaign-replace";

/// The left of the Skulls page: the open set's name, New and Save, where
/// Save writes, and the sets the packages that are on hold.
pub fn skulls_list(ui: &Ui, app: &App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    let page = &app.game_setup.skulls;
    let refusal = app.setup_save_refusal(Saved::Skulls);
    let fix = "Keep editing";
    if let Some(answer) = replace_dialog(ui, SKULLS_REPLACE_POPUP, "skulls-replace", &page.set.name, page.pending.is_some() && app.edits.picker.is_none(), refusal.as_deref(), fix) {
        send(actions, SetupAction::ResolveSkulls(answer));
    }
    page_heading(ui, "Skull set", page.dirty());
    field_label(ui, "Name");
    let mut name = page.set.name.clone();
    let name_w = ui.content_region_avail()[0];
    ui.set_next_item_width(name_w);
    if ui.input_text("##skull-set-name", &mut name).build() && name != page.set.name {
        skulls(actions, SkullsEdit::Name(name));
    }
    // A name wider than its field is whole on hover.
    if ui.calc_text_size(&page.set.name)[0] + 16.0 > name_w && !ui.is_item_active() {
        ui.set_item_tooltip(controls::tooltip(&page.set.name));
    }
    // Where Save writes: read again when the set, its name or the target
    // changes, not every frame (it reads the package).
    let target = app.edit_target();
    let key = format!("{target:?}|{}|{}|{:?}", app.game_setup.written, page.set.name, page.source);
    if st.skull_place.as_ref().is_none_or(|(k, _)| *k != key) {
        st.skull_place = Some((key, target.as_deref().map(|t| app.skulls_destination(t))));
    }
    let dest = st.skull_place.as_ref().and_then(|(_, d)| d.clone());
    let collision = dest.as_ref().is_some_and(|d| d.taken.is_some());
    let own = page.set.validate().err().map(|e| e.0);
    let refusal = own.clone().or_else(|| collision.then(|| "A different set is saved there: choose below".to_owned()));
    controls::action_group(ui, |row| {
        if row.button(&format!("{} New###skulls-new", icon::PLUS), ButtonKind::Secondary) {
            skulls(actions, SkullsEdit::New);
        }
        save_row(row, app, "skulls-save", refusal, Saved::Skulls, actions);
    });
    save_reason(ui, app, "skulls-save", own.as_deref(), actions);
    let place = dest.as_ref().map(|d| (d.package.as_str(), d.path.as_str(), d.taken.as_deref(), d.copy.as_deref()));
    save_place(ui, "skulls-save", Saved::Skulls, place, actions);
    if let Some(s) = &page.source {
        controls::note(ui, &format!("Opened from {} in {}", s.path, s.package), None);
    }
    theme::section(ui, "Saved sets");
    let read = format!("{target:?}|{}", app.game_setup.written);
    if st.sets.as_ref().is_none_or(|(k, _)| *k != read) {
        st.sets = Some((read, app.skull_sets()));
    }
    let sets = st.sets.as_ref().map(|(_, s)| s.as_slice()).unwrap_or_default();
    // A short note under its heading: the cards beside it are the page's
    // starting point, not this list.
    if sets.is_empty() {
        controls::note(ui, "None in your packages yet", None);
    }
    for (i, l) in sets.iter().enumerate() {
        let on = page.source.as_ref().is_some_and(|s| s.package == l.package && s.path == l.path);
        let label = format!("{}  ({} on)###skull-set-{i}", l.set.name, l.set.on.len());
        // The open set is not opened over itself: its edits stay.
        if controls::option_row(ui, &label, on) && !on {
            send(actions, SetupAction::OpenSkulls { package: l.package.clone(), path: l.path.clone() });
        }
        ui.set_item_tooltip(format!("{} in {}", l.path, l.package));
    }
}

/// The centre of the Skulls page: how many are on, then a card for every
/// skull, each with its own on box.
pub fn skulls_cards(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let page = &app.game_setup.skulls;
    let all = cards(&page.set);
    let on = all.iter().filter(|c| c.on).count();
    let mut parts = vec![(if on == 0 { "None on".to_owned() } else { format!("{on} on") }, if on == 0 { theme::DIM } else { theme::TEXT })];
    parts.push((format!("{} skulls", all.len()), theme::DIM));
    controls::stat_line(ui, &parts);
    let width = ui.content_region_avail()[0];
    // As many columns as fit at the narrowest card, then the width left
    // shared between them: no strip of empty space after the last column.
    // Compact, so the custom skulls start in sight at 900 by 700.
    let (min_w, gap, card_h) = (104.0f32, 6.0f32, 80.0f32);
    let per_row = ((width + gap) / (min_w + gap)).floor().max(1.0);
    let card_w = ((width - gap * (per_row - 1.0)) / per_row).floor().max(min_w.min(width)).max(1.0);
    let per_row = per_row as usize;
    for (n, card) in all.iter().enumerate() {
        if n == content::skull_set::RETAIL {
            theme::section(ui, "Custom skulls");
        } else if n == 0 {
            theme::section(ui, "Halo 2 skulls");
        }
        let column = if n < content::skull_set::RETAIL { n } else { n - content::skull_set::RETAIL };
        if column % per_row != 0 {
            ui.same_line_with_spacing(0.0, gap);
        }
        if let Some(a) = skull_card(ui, card, page.selected == card.index, [card_w, card_h]) {
            skulls(actions, a);
        }
    }
}

/// A skull's tier as its card and inspector name it.
fn tier(card: &Card) -> &'static str {
    if card.ours {
        "Custom"
    } else if card.gold {
        "Gold"
    } else {
        "Silver"
    }
}

/// One skull's card: its on box at the top left (a click there switches
/// it, apart from selection), its tier at the top right, the skull, bright
/// while on, and its name. A click elsewhere selects it for the inspector.
/// On and inspected look nothing alike: a skull that is on is lit, its
/// card tinted in the accent with an accent edge and a tick; the one the
/// inspector shows has a plain light outline, on or off.
fn skull_card(ui: &Ui, card: &Card, selected: bool, size: [f32; 2]) -> Option<SkullsEdit> {
    let [x, y] = ui.cursor_screen_pos();
    // The box first: the item submitted first takes the pointer where the
    // two overlap.
    ui.set_cursor_screen_pos([x + 8.0, y + 8.0]);
    let (switched, box_hovered, box_held) = theme::press_box(ui, &format!("###skull-on-{}", card.key), [16.0, 16.0]);
    if box_hovered {
        ui.set_item_tooltip(if card.on { "Turn off in this set" } else { "Turn on in this set" });
    }
    ui.set_cursor_screen_pos([x, y]);
    let (clicked, hovered, held) = theme::press_box(ui, &format!("###skull-card-{}", card.key), size);
    let dl = theme::paint();
    theme::paint_face(&dl, [x, y], [x + size[0], y + size[1]], theme::Face::Raised, theme::Press { selected: false, hovered, held });
    if card.on {
        dl.add_rect([x, y], [x + size[0], y + size[1]], [theme::ACCENT[0], theme::ACCENT[1], theme::ACCENT[2], 0.16]).rounding(theme::CONTROL_R).filled(true).build();
        dl.add_rect([x + 0.5, y + 0.5], [x + size[0] - 0.5, y + size[1] - 0.5], theme::ACCENT).rounding(theme::CONTROL_R).thickness(1.0).build();
    }
    if selected {
        dl.add_rect([x + 1.0, y + 1.0], [x + size[0] - 1.0, y + size[1] - 1.0], theme::TEXT)
            .rounding(theme::CONTROL_R)
            .thickness(2.0)
            .build();
    }
    theme::paint_tick(&dl, [x + 8.0, y + 8.0], card.on, box_hovered, box_held);
    let tag = tier(card);
    let tw = theme::caption_width(ui, tag);
    theme::caption_text(ui, &dl, [x + size[0] - 8.0 - tw, y + 9.0], theme::FAINT, tag);
    let colour = if card.gold { GOLD } else { SILVER };
    paint_skull(&dl, [x + size[0] * 0.5, y + 30.0], 22.0, colour, card.on);
    let ink = if card.on || selected { theme::TEXT } else { theme::DIM };
    let lines = two_lines(ui, card.name, size[0] - 12.0);
    let cut = lines.join(" ") != card.name;
    let mut ty = y + size[1] - 6.0 - lines.len() as f32 * ui.text_line_height();
    for line in lines {
        let nw = ui.calc_text_size(&line)[0];
        dl.add_text([x + (size[0] - nw) * 0.5, ty], ink, &line);
        ty += ui.text_line_height();
    }
    theme::nav_ring(ui);
    if cut {
        controls::tooltip_data(ui, &[card.name, card.effect]);
    } else {
        ui.set_item_tooltip(card.effect);
    }
    if switched {
        return Some(SkullsEdit::Switch { index: card.index, on: !card.on });
    }
    if clicked && ui.is_mouse_double_clicked(dear_imgui_rs::MouseButton::Left) {
        return Some(SkullsEdit::Switch { index: card.index, on: !card.on });
    }
    clicked.then_some(SkullsEdit::Select(card.index))
}

/// `text` in at most two lines of `max` points: broken at a space, the
/// second line cut with an ellipsis only when the two cannot hold it.
fn two_lines(ui: &Ui, text: &str, max: f32) -> Vec<String> {
    if ui.calc_text_size(text)[0] <= max {
        return vec![text.to_owned()];
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    // The most words the first line holds; a first word too long for a
    // line is cut on its own.
    let first = (1..words.len()).rev().find(|&n| ui.calc_text_size(&words[..n].join(" "))[0] <= max);
    let Some(n) = first else {
        return vec![theme::fit(ui, text, max)];
    };
    vec![words[..n].join(" "), theme::fit(ui, &words[n..].join(" "), max)]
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
        facts.push("Custom: its effect is ick's code, not the game's");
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

/// The left of the Campaigns page: the open campaign's name and key
/// (each labelled), New and Save, where Save writes, and the campaigns
/// saved in the packages that are on.
pub fn campaign_list(ui: &Ui, app: &App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    let e = &app.game_setup.campaign;
    let refusal = app.setup_save_refusal(Saved::Campaign);
    let fix = if e.missions.is_empty() { "Return to add a mission" } else { "Keep editing" };
    if let Some(answer) = replace_dialog(ui, CAMPAIGN_REPLACE_POPUP, "campaign-replace", &e.info.name, e.pending.is_some() && app.edits.picker.is_none(), refusal.as_deref(), fix) {
        send(actions, SetupAction::ResolveCampaign(answer));
    }
    page_heading(ui, "Campaign", e.dirty());
    let width = ui.content_region_avail()[0];
    for (field, label, tip, now, id) in [
        ("name", "Name", "The campaign's name, as the menu shows it", e.info.name.clone(), "campaign-name"),
        ("key", "Folder", "Its folder in the package: campaigns/<folder>", e.info.key.clone(), "campaign-key"),
    ] {
        field_label(ui, label);
        let mut text = now.clone();
        ui.set_next_item_width(width);
        if ui.input_text(format!("##{id}"), &mut text).hint(label).build() && text != now {
            campaign(actions, CampaignEdit::Info(json!({ field: text })));
        }
        ui.set_item_tooltip(tip);
    }
    // Where Save writes: read again when the key, where it came from or
    // the target changes, not every frame (it reads the package).
    let target = app.edit_target();
    let key = format!("{target:?}|{}|{}|{:?}", app.game_setup.written, e.info.key, e.source);
    if st.campaign_place.as_ref().is_none_or(|(k, _)| *k != key) {
        st.campaign_place = Some((key, target.as_deref().map(|t| app.campaign_destination(t))));
    }
    let dest = st.campaign_place.as_ref().and_then(|(_, d)| d.clone());
    let collision = dest.as_ref().is_some_and(|d| d.taken.is_some());
    let own = e.refusal();
    let refusal = own.clone().or_else(|| collision.then(|| "A different campaign is saved there: choose below".to_owned()));
    controls::action_group(ui, |row| {
        if row.button(&format!("{} New###campaign-new", icon::PLUS), ButtonKind::Secondary) {
            campaign(actions, CampaignEdit::New);
        }
        save_row(row, app, "campaign-save", refusal, Saved::Campaign, actions);
    });
    save_reason(ui, app, "campaign-save", own.as_deref(), actions);
    let place = dest.as_ref().map(|d| (d.package.as_str(), d.path.as_str(), d.taken.as_deref(), d.copy.as_deref()));
    save_place(ui, "campaign-save", Saved::Campaign, place, actions);
    if let Some((package, path)) = &e.source {
        controls::note(ui, &format!("Opened from {path} in {package}"), None);
    }
    theme::section(ui, "Saved campaigns");
    let read = format!("{target:?}|{}", app.game_setup.written);
    if st.campaigns.as_ref().is_none_or(|(k, _)| *k != read) {
        st.campaigns = Some((read, app.campaigns()));
    }
    let list = st.campaigns.as_ref().map(|(_, l)| l.as_slice()).unwrap_or_default();
    // A short note under its heading: the missions beside it ask for the
    // first choice.
    if list.is_empty() {
        controls::note(ui, "None in your packages yet", None);
    }
    for (i, (package, path, m)) in list.iter().enumerate() {
        let on = e.source.as_ref().is_some_and(|(p, r)| p == package && r == path);
        let label = format!("{}  ({} missions)###campaign-{i}", m.campaign.name, m.levels.len());
        // The open campaign is not opened over itself: its edits stay.
        if controls::option_row(ui, &label, on) && !on {
            send(actions, SetupAction::OpenCampaign { package: package.clone(), path: path.clone() });
        }
        ui.set_item_tooltip(format!("{path} in {package}"));
    }
}

/// The centre of the Campaigns page: the missions in play order, dragged
/// to reorder, and Add mission's level picker.
pub fn campaign_missions(ui: &Ui, app: &App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    let e = &app.game_setup.campaign;
    // Read again once a source opens or closes, the content folder is read
    // again (a disc or map added, a level imported) or an import starts or
    // ends: the levels are the catalogue's, which the play path opens from.
    let source: LevelsRead = (
        app.source().map(|s| s.path().to_path_buf()),
        app.halo1_source().map(|s| s.path().to_path_buf()),
        app.content().map_or(0, |f| std::ptr::from_ref(f) as usize),
        app.content_progress().is_some(),
    );
    if st.levels.as_ref().is_some_and(|(read, _)| *read != source) {
        st.levels = None;
    }
    let (_, levels) = st.levels.get_or_insert_with(|| (source, app.campaign_levels()));
    // With no level to add, Add mission could do nothing: the pane asks
    // for a source instead, the one action that fills it.
    if levels.is_empty() && e.missions.is_empty() && e.removed.is_empty() {
        // A disc or map, or a folder of maps: both choosers, side by side,
        // named as File > Open names them.
        let state = crate::app::panel_state::State::empty_with(
            "No campaign level is installed: open a disc, a map or a folder of maps",
            crate::app::panel_state::Fix::OpenSource,
        );
        states::draw_with_also(ui, &state, crate::app::panel_state::Fix::OpenFolder);
        return;
    }
    let width = ui.content_region_avail()[0];
    if controls::action(ui, &format!("{} Add mission\u{2026}", icon::PLUS), "campaign-add") {
        st.mission_query.clear();
        ui.open_popup(ADD_MISSION_POPUP);
    }
    ui.set_item_tooltip("Pick a level of Halo 1, 2 or 3");
    add_mission_dialog(ui, &e.missions, levels, &mut st.mission_query, actions);
    // Remove keeps the mission whole: Undo Remove (and Edit > Undo) puts
    // it back where it was, settings and all.
    if let Some(r) = e.removed.last() {
        if controls::action(ui, &format!("Undo Remove {}", r.mission.name), "campaign-undo-remove") {
            campaign(actions, CampaignEdit::UndoRemove);
        }
        ui.set_item_tooltip(format!("Put {} back as mission {}, with its settings", r.mission.name, r.at + 1));
    }
    if e.missions.is_empty() {
        states::empty(ui, "No mission yet: pick a level of Halo 1, 2 or 3 under Add mission");
        return;
    }
    let height = theme::control_h() + 6.0;
    let mut drop_at = None;
    for (i, m) in e.missions.iter().enumerate() {
        let state = camp::mission_state(levels, m);
        let (clicked, hovered, held) = theme::press_box(ui, &format!("###mission-{i}"), [width, height]);
        let [x, y] = ui.item_rect_min();
        {
            let dl = theme::paint();
            let selected = e.selected == Some(i) || st.drag == Some(i);
            theme::paint_face(&dl, [x, y], [x + width, y + height], theme::Face::Bare, theme::Press { selected, hovered, held });
            let ty = y + ((height - ui.text_line_height()) * 0.5).round();
            dl.add_text([x + 8.0, ty], theme::DIM, format!("{}", i + 1));
            // The status at the right is measured first; the name takes
            // the room left, so the two never meet.
            let mut right = game_label(m.game.as_deref().unwrap_or("halo2")).to_owned();
            if let Some(d) = &m.difficulty {
                right = format!("{d} · {right}");
            }
            if let Some(word) = mission_word(&state) {
                right = format!("{} {word} · {right}", icon::ALERT);
            }
            let rw = theme::caption_width(ui, &right);
            let room = (width - 32.0 - rw - 24.0).max(24.0);
            dl.add_text([x + 32.0, ty], theme::TEXT, theme::fit(ui, &m.name, room));
            let ink = if matches!(state, LevelState::Ready) { theme::DIM } else { theme::WARN };
            theme::caption_text(ui, &dl, [x + width - 8.0 - rw, y + ((height - theme::CAPTION_SIZE) * 0.5).round()], ink, &right);
            // Where a dragged mission would land.
            if st.drag.is_some_and(|d| d != i) && hovered {
                dl.add_rect([x, y], [x + width, y + 2.0], theme::ACCENT).filled(true).build();
            }
        }
        if let Some(why) = state.why() {
            ui.set_item_tooltip(controls::tooltip(&why));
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

const ADD_MISSION_POPUP: &str = "Add mission###campaign-add-mission";

/// A mission's state in a word, on its row and in Add mission; none when
/// it opens.
fn mission_word(state: &LevelState) -> Option<&'static str> {
    match state {
        LevelState::Ready => None,
        LevelState::NeedsImport => Some("Needs import"),
        LevelState::Importing => Some("Importing\u{2026}"),
        LevelState::Unsupported(_) => Some("Can't open"),
        LevelState::Missing => Some("Missing"),
    }
}

/// Add mission's picker: the levels Studio finds, by game, searched; then
/// the campaign's own missions, which are not offered twice. With no level
/// to add it says why and offers what fills it (a disc or map, the Imports
/// page) in place of a search that could find nothing. A pick adds it at
/// the end and closes.
fn add_mission_dialog(ui: &Ui, missions: &[content::campaign_list::LevelInfo], levels: &[Pickable], query: &mut String, actions: &mut Vec<Action>) {
    let mut open = true;
    let Some(_modal) = controls::auto_dialog(ui, ADD_MISSION_POPUP, Some(&mut open)) else { return };
    let width = controls::dialog_width(ui, 400.0);
    let taken = |l: &Pickable| crate::app::game_setup::campaign::mission_taken(missions, &l.map);
    let free: Vec<&Pickable> = levels.iter().filter(|l| !taken(l)).collect();
    let mut picked = None;
    let mut close = false;
    if free.is_empty() {
        let (title, detail) = if levels.is_empty() {
            ("No levels to add", "Studio has no campaign level of Halo 1, 2 or 3 in its game files. Open a Halo 2 disc or map, or bring in Halo 1 and Halo 3 maps on the Imports page")
        } else {
            ("No more levels to add", "Every level Studio has is in the campaign. Open more game files, or bring in Halo 1 and Halo 3 maps on the Imports page")
        };
        let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
        {
            let _bold = theme::push_bold(ui);
            ui.text(title);
        }
        ui.text_colored(theme::DIM, detail);
        drop(_wrap);
        ui.spacing();
        controls::action_group(ui, |row| {
            if row.button("Open disc or map\u{2026}###campaign-add-open", ButtonKind::Primary) {
                states::press_fix(crate::app::panel_state::Fix::OpenSource);
                close = true;
            }
            if row.button("Imports###campaign-add-imports", ButtonKind::Secondary) {
                actions.push(Action::OpenPage(crate::app::shell::LinkPage::Imports.key().into()));
                close = true;
            }
        });
        ui.spacing();
    } else {
        ui.set_next_item_width(width);
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        ui.input_text("##campaign-add-search", query).hint("Search levels").build();
    }
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let hit = |l: &Pickable| {
        let hay = format!("{} {} {}", l.name, l.map, game_label(&l.game)).to_lowercase();
        words.iter().all(|w| hay.contains(w.as_str()))
    };
    let shown: Vec<&&Pickable> = free.iter().filter(|l| hit(l)).collect();
    let sections = content::campaign_list::GAMES.iter().filter(|g| shown.iter().any(|l| l.game == **g)).count() + usize::from(!missions.is_empty());
    let rows = shown.len() + missions.len() + sections + usize::from(!free.is_empty() && shown.is_empty());
    theme::bounded_list(ui, "##campaign-add-list", width, theme::row_h(), rows, 14, || {
        if !free.is_empty() && shown.is_empty() {
            controls::readout(ui, "Nothing matches", Some(theme::FAINT));
        }
        for game in content::campaign_list::GAMES {
            let of: Vec<&&&Pickable> = shown.iter().filter(|l| l.game == game).collect();
            if of.is_empty() {
                continue;
            }
            controls::drawer::section(ui, &format!("{} to add", game_label(game)), Some(of.len()));
            for l in of {
                let id = format!("{}###add-{}-{}", l.name, l.game, l.map);
                let meta = match mission_word(&l.state) {
                    Some(word) => format!("{} \u{b7} {}", l.map, word.to_lowercase()),
                    None => l.map.clone(),
                };
                let mut row = controls::drawer::Row::new(&id, &l.name).meta(&meta, theme::FAINT);
                let why = l.state.why();
                if let Some(why) = &why {
                    row = row.tip(why);
                }
                if row.draw(ui).clicked {
                    picked = Some((**l).clone());
                }
            }
        }
        // What the campaign already plays: not offered again, and marked
        // where its level is missing or not imported yet, so a mission
        // Studio lacks never reads as a level to add.
        if !missions.is_empty() {
            controls::drawer::section(ui, "In the campaign", Some(missions.len()));
            for (i, m) in missions.iter().enumerate() {
                let game = m.game.as_deref().unwrap_or("halo2");
                let state = camp::mission_state(levels, m);
                let meta = match mission_word(&state) {
                    Some(word) => format!("{} \u{b7} {}", game_label(game), word.to_lowercase()),
                    None => game_label(game).to_owned(),
                };
                let why = state.why();
                let _off = theme::off_if(ui, true, why.as_deref().unwrap_or("Already in the campaign"));
                let id = format!("{}###add-in-{i}", m.name);
                controls::drawer::Row::new(&id, &m.name).meta(&meta, theme::FAINT).draw(ui);
            }
        }
    });
    if close || picked.is_some() || ui.is_key_pressed(dear_imgui_rs::Key::Escape) {
        ui.close_current_popup();
    }
    if let Some(l) = picked {
        campaign(actions, CampaignEdit::Add { game: l.game, map: l.map, name: l.name, at: None });
    }
}

const MISSION_SKULLS_POPUP: &str = "Skulls###mission-skulls-pick";

/// A mission's skull picker: gold, then silver, a row a skull with its
/// tick box (empty while off), its name and what it does, wrapped; a click
/// on the row turns it on or off and the dialog stays open. The skulls on
/// after a click, in the engine's order; none while unchanged.
fn mission_skulls_dialog(ui: &Ui, all: &[Card], on: &[String]) -> Option<Vec<String>> {
    let mut open = true;
    let _modal = controls::auto_dialog(ui, MISSION_SKULLS_POPUP, Some(&mut open))?;
    let width = controls::dialog_width(ui, 560.0);
    let is_on = |c: &Card| on.iter().any(|s| s == c.key);
    let line = ui.text_line_height();
    let (pad, box_w) = (6.0f32, 16.0f32);
    let text_w = width - 2.0 * pad - box_w - 10.0 - ui.clone_style().scrollbar_size();
    let measure = |s: &str| ui.calc_text_size(s)[0];
    // Each row's effect lines, so its height is known before it is drawn.
    let rows: Vec<(&Card, Vec<String>)> =
        all.iter().map(|c| (c, controls::wrap_value(c.effect, text_w, measure))).collect();
    let content_h: f32 = rows.iter().map(|(_, l)| (1 + l.len()) as f32 * line + 2.0 * pad + 2.0).sum::<f32>() + 2.0 * theme::row_h();
    let height = content_h.min(ui.main_viewport().work_size()[1] * 0.6).max(4.0 * line);
    let mut flip = None;
    theme::fixed_pane(ui, "##mission-skulls-list", [width, height], || {
        for (gold, title) in [(true, "Gold"), (false, "Silver")] {
            let of: Vec<&(&Card, Vec<String>)> = rows.iter().filter(|(c, _)| c.gold == gold).collect();
            let lit = of.iter().filter(|(c, _)| is_on(c)).count();
            // How many are on, not how many there are: a bare count read
            // as the tier's size.
            let heading = if lit == 0 { title.to_owned() } else { format!("{title} \u{b7} {lit} on") };
            controls::drawer::section(ui, &heading, None);
            for (c, lines) in of {
                let [x, y] = ui.cursor_screen_pos();
                let w = ui.content_region_avail()[0];
                let h = (1 + lines.len()) as f32 * line + 2.0 * pad;
                let (clicked, hovered, held) = theme::press_box(ui, &format!("###mission-skull-{}", c.key), [w, h]);
                let dl = theme::paint();
                if hovered {
                    dl.add_rect([x, y], [x + w, y + h], theme::HAIRLINE).rounding(theme::CONTROL_R).filled(true).build();
                }
                let lit = is_on(c);
                theme::paint_tick(&dl, [x + pad, y + pad + ((line - box_w) * 0.5).round()], lit, hovered, held);
                let tx = x + pad + box_w + 10.0;
                dl.add_text([tx, y + pad], if lit { theme::TEXT } else { theme::DIM }, c.name);
                for (n, l) in lines.iter().enumerate() {
                    dl.add_text([tx, y + pad + (n + 1) as f32 * line], theme::FAINT, l);
                }
                if clicked {
                    flip = Some(c.key);
                }
                ui.dummy([0.0, 2.0]);
            }
        }
    });
    ui.spacing();
    let done = controls::action(ui, "Done", "mission-skulls-done");
    if done || ui.is_key_pressed(dear_imgui_rs::Key::Escape) {
        ui.close_current_popup();
    }
    let key = flip?;
    Some(all.iter().filter(|c| if c.key == key { !is_on(c) } else { is_on(c) }).map(|c| c.key.to_owned()).collect())
}

/// The right of the Campaigns page: the selected mission, Play from it
/// and Remove, then its settings.
pub fn campaign_inspector(ui: &Ui, app: &App, st: &GameSetupUi, actions: &mut Vec<Action>) {
    let e = &app.game_setup.campaign;
    let Some((i, m)) = e.selected.and_then(|i| e.missions.get(i).map(|m| (i, m))) else {
        // With no mission the centre asks for the first one: this pane
        // waits quietly rather than ask for a pick there is none of.
        let state = crate::app::panel_state::State::empty("Select a mission");
        states::draw(ui, &if e.missions.is_empty() { state.quiet() } else { state }, false);
        return;
    };
    let set = |actions: &mut Vec<Action>, v: serde_json::Value| campaign(actions, CampaignEdit::Set { index: i, set: v });
    theme::section(ui, &m.name);
    controls::readout(ui, &format!("{} · {}", game_label(m.game.as_deref().unwrap_or("halo2")), m.map), None);
    // The game's start takes none of the settings below from Studio: the
    // button says what it does, Open level or Start level with defaults.
    // A mission whose level does not open (missing, or its source not
    // imported) offers no Open: one line says why, with the action that
    // fixes it. They come first, so the settings never push them out of
    // sight.
    let open = app.campaign_mission_open(&m.map);
    let state = st.levels.as_ref().map_or(LevelState::Ready, |(_, levels)| camp::mission_state(levels, m));
    let why = state.why();
    if let Some(why) = &why {
        let line = format!("{} {}", icon::ALERT, mission_word(&state).unwrap_or_default());
        ui.text_colored(theme::WARN, &line);
        ui.set_item_tooltip(controls::tooltip(why));
    }
    controls::action_group(ui, |row| {
        let label = if open { "Start level with defaults" } else { "Open level" };
        if row.primary_action_off(&format!("{} {label}", icon::PLAY), "mission-play", why.as_deref()) {
            send(actions, SetupAction::PlayMission(i));
        }
        let does = if open { "Start the editor's game on this level" } else { "Open this mission's level; then this starts the editor's game on it" };
        if why.is_none() {
            row.ui().set_item_tooltip(controls::tooltip(&format!("{does}. {}", camp::MISSION_SETTINGS_NOT_SENT)));
        }
        match &state {
            LevelState::NeedsImport => {
                if row.button("Imports###mission-imports", ButtonKind::Secondary) {
                    actions.push(Action::OpenPage(crate::app::shell::LinkPage::Imports.key().into()));
                }
            }
            LevelState::Missing => {
                if row.button("Open disc or map\u{2026}###mission-open-source", ButtonKind::Secondary) {
                    states::press_fix(crate::app::panel_state::Fix::OpenSource);
                }
            }
            // Importing ends on its own; a source Studio cannot open has
            // nothing to offer.
            LevelState::Ready | LevelState::Importing | LevelState::Unsupported(_) => {}
        }
        if row.button(&format!("{} Remove###mission-remove", icon::TRASH), ButtonKind::Danger) {
            campaign(actions, CampaignEdit::Remove(i));
        }
    });
    ui.spacing();
    ui.text_colored(theme::DIM, "Difficulty");
    let mut options = vec!["Player's"];
    options.extend(["Easy", "Normal", "Heroic", "Legendary"]);
    let on = m
        .difficulty
        .as_deref()
        .and_then(|d| content::campaign_list::DIFFICULTIES.iter().position(|x| *x == d))
        .map_or(0, |n| n + 1);
    if let Some(n) = choice(ui, &options, "mission-difficulty", on) {
        set(actions, json!({"difficulty": if n == 0 { serde_json::Value::Null } else { json!(content::campaign_list::DIFFICULTIES[n - 1]) }}));
    }
    ui.text_colored(theme::DIM, "Co-op seats");
    let seats = ["Any", "1", "2", "3", "4"];
    let on = m.coop.map_or(0, usize::from);
    if let Some(n) = choice(ui, &seats, "mission-coop", on) {
        set(actions, json!({"coop": if n == 0 { serde_json::Value::Null } else { json!(n) }}));
    }
    // The skulls in a line, how many and which, and Choose…, a picker of
    // all of them: 21 chips would push the rest of the pane away.
    theme::section(ui, "Skulls");
    let all = cards(&content::skull_set::SkullSet::new(""));
    let names: Vec<&str> = all.iter().filter(|c| m.skulls.iter().any(|s| s == c.key)).map(|c| c.name).collect();
    let line = if names.is_empty() { "None on".to_owned() } else { format!("{} on: {}", names.len(), names.join(", ")) };
    let shown = theme::fit(ui, &line, ui.content_region_avail()[0]);
    ui.text_colored(if names.is_empty() { theme::DIM } else { theme::TEXT }, &shown);
    if shown != line && ui.is_item_hovered() {
        ui.set_item_tooltip(controls::tooltip(&line));
    }
    if controls::action(ui, "Choose skulls\u{2026}", "mission-skulls") {
        ui.open_popup(MISSION_SKULLS_POPUP);
    }
    if let Some(next) = mission_skulls_dialog(ui, &all, &m.skulls) {
        set(actions, json!({"skulls": if next.is_empty() { serde_json::Value::Null } else { json!(next) }}));
    }
    theme::section(ui, "Start and end");
    let width = ui.content_region_avail()[0];
    let mut start = m.start.unwrap_or(0);
    if controls::count_bar(ui, "mission-start", "Starting location", &mut start, 0, 15, width) {
        set(actions, json!({"start": start}));
    }
    ui.set_item_tooltip("The starting location the mission begins at (0: the level's own first)");
    field_label(ui, "Ends at trigger volume");
    let mut end = m.end.clone().unwrap_or_default();
    ui.set_next_item_width(width);
    if ui.input_text("##mission-end", &mut end).hint("The level's own end").build() {
        set(actions, json!({"end": if end.is_empty() { serde_json::Value::Null } else { json!(end) }}));
    }
}

// ---- Map modes ----

/// The room between a readiness row's label and its state.
const CHECK_GUTTER: f32 = 12.0;
/// The narrowest a readiness state keeps beside its label before it goes
/// under it.
const CHECK_STATE_MIN: f32 = 140.0;

/// Where a readiness list's state column starts: after the widest label
/// (`label_w`, with its mark) and the gutter while the state keeps
/// [`CHECK_STATE_MIN`] of `room`, else `None` and each state goes on its
/// own line under its label.
fn checklist_state_x(label_w: f32, room: f32) -> Option<f32> {
    let x = (label_w + CHECK_GUTTER).ceil();
    (x + CHECK_STATE_MIN <= room).then_some(x)
}

/// A readiness list, a row a check: a mark, the label and the note. The
/// label column is as wide as the widest label; a note wraps in its
/// column, or under its label, indented past the mark, when the two do
/// not both fit. Neither is cut.
fn checklist(ui: &Ui, checks: &[Check]) {
    let gap = ui.clone_style().item_spacing()[0];
    let mark_w = [icon::CHECK_CIRCLE, icon::ALERT_TRIANGLE, icon::ALERT].iter().map(|m| ui.calc_text_size(m)[0]).fold(0.0, f32::max) + gap;
    let label_w = checks.iter().map(|c| ui.calc_text_size(c.label)[0]).fold(0.0, f32::max) + mark_w;
    let left = ui.cursor_pos()[0];
    let room = ui.content_region_avail()[0];
    let state_x = checklist_state_x(label_w, room);
    let _wrap = ui.push_text_wrap_pos(left + room);
    for c in checks {
        let (mark, ink) = match (c.done, c.blocks) {
            (true, _) => (icon::CHECK_CIRCLE, theme::OK),
            (false, true) => (icon::ALERT_TRIANGLE, theme::ERROR),
            (false, false) => (icon::ALERT, theme::WARN),
        };
        ui.text_colored(ink, mark);
        ui.same_line_with_pos(left + mark_w);
        ui.text(c.label);
        match state_x {
            Some(x) => ui.same_line_with_pos(left + x),
            None => ui.set_cursor_pos([left + mark_w, ui.cursor_pos()[1]]),
        }
        ui.text_colored(if c.done { theme::DIM } else { theme::TEXT }, &c.note);
    }
}

/// The head of a map mode's editor: Save, Playtest and the overlay, then
/// where the variant is saved.
#[allow(clippy::too_many_arguments)]
fn mode_head(ui: &Ui, app: &App, mode: MapMode, dirty: bool, refusal: Option<String>, saved: Option<&(String, String)>, overlay: bool, actions: &mut Vec<Action>) -> Option<bool> {
    let what = match mode {
        MapMode::Firefight => Saved::Firefight,
        MapMode::Siege => Saved::Siege,
    };
    let flipped = controls::action_group(ui, |row| {
        save_row(row, app, &format!("{}-save", mode.word()), refusal.clone(), what, actions);
        // The test runs what Save would write: refused for the same reason.
        let test = format!("{} {}", icon::PLAY, mode.playtest_label());
        if row.action_off(&test, &format!("{}-playtest", mode.word()), refusal.as_deref()) {
            send(actions, SetupAction::Playtest(mode));
        }
        if refusal.is_none() {
            row.ui().set_item_tooltip(controls::tooltip(mode.playtest_note()));
        }
        let mut on = overlay;
        let width = controls::switch_width(row.ui(), "Overlay");
        row.item(width, |ui| controls::toggle(ui, "Overlay", &format!("{}-overlay", mode.word()), &mut on))
            .then_some(on)
    });
    let place = match saved {
        Some((package, path)) => format!("{path} in {package}"),
        None => "Not saved yet".to_owned(),
    };
    let ink = if dirty { theme::WARN } else { theme::DIM };
    let text = if dirty { format!("Unsaved changes · {place}") } else { place };
    ui.text_colored(ink, theme::fit(ui, &text, ui.content_region_avail()[0]));
    if ui.is_item_hovered() {
        ui.set_item_tooltip(controls::tooltip(&text));
    }
    flipped
}

// ---- Firefight ----

fn arrival_index(a: Arrival) -> usize {
    a.number() as usize
}

/// The arrivals as the editor names them, in the order of
/// `Arrival::ALL` (`Arrival::number`).
const ARRIVAL_LABELS: [&str; 6] = ["Auto (by faction)", "On foot", "Faction's ship", "Drop pod", "Phantom", "Pelican"];

fn drop_label(d: &Drop) -> String {
    match d {
        Drop::Edge => "Edge".into(),
        Drop::PreferZone(z) => format!("Drop {}", z + 1),
        Drop::Role(r) => format!("{r:?}"),
    }
}

/// The Firefight editor's pages.
const FF_PAGES: [&str; 3] = ["Map", "Waves", "Rules"];

/// The Firefight editor of the Map home: Save and Playtest, the readiness
/// list and the waves' problems, then three pages: the map's marks and
/// crates, the wave table, and the set's rules.
pub fn firefight_panel(ui: &Ui, app: &mut App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    if let Some(why) = app.map_mode_blocker() {
        if states::empty_action(ui, &format!("Firefight: {why}"), "Open Scenarios\u{2026}") {
            actions.push(Action::Row(crate::ui::content_rows::Row::Maps));
        }
        return;
    }
    app.firefight_tool();
    let places = ff::places(app);
    let problems = app.firefight_problems();
    let checks = app.firefight_checklist();
    let dirty = app.firefight_dirty();
    let items = ff::item_collections(app);
    let focus = app.session.camera().target;
    let selected_flag = app.session.selected().filter(|(k, _)| *k == BlockKind::NetgameFlags).map(|(_, i)| i);
    let t = &app.game_setup.firefight;
    let has_drop = places.iter().any(|p| p.1 == LabelKind::Drop);
    let refusal = (!has_drop).then(|| "place a wave drop first: a Firefight map needs one".to_owned());
    if let Some(on) = mode_head(ui, app, MapMode::Firefight, dirty, refusal, t.source.as_ref(), t.overlay, actions) {
        firefight(actions, FirefightEdit::Overlay(on));
    }
    checklist(ui, &checks);
    if !problems.is_empty() {
        for p in &problems {
            let text = format!("{} {}", icon::ALERT_TRIANGLE, p.sentence(&t.waves));
            if ui.selectable(format!("{text}###ff-problem-{}-{}-{}", p.round, p.wave, p.squad)) {
                firefight(actions, FirefightEdit::Round(usize::from(p.round).saturating_sub(1)));
                st.ff_page = 1;
            }
            ui.set_item_tooltip("Show it in the wave table");
        }
    }
    ui.spacing();
    if let Some(n) = controls::segmented(ui, &FF_PAGES, "ff-page", st.ff_page) {
        st.ff_page = n;
    }
    match st.ff_page {
        0 => ff_map_page(ui, app, &places, &items, focus, selected_flag, actions),
        1 => wave_table(ui, &app.game_setup.firefight, &problems, places.iter().filter(|p| p.1 == LabelKind::Drop).count(), actions),
        _ => ff_rules_page(ui, &app.game_setup.firefight, actions),
    }
}

/// The map page: the wave drops (each with the arrivals its squads ask
/// for), defend points and cover, a row each that selects it, then the
/// crates.
fn ff_map_page(
    ui: &Ui,
    app: &App,
    places: &[(usize, LabelKind, [f32; 3], f32, u8)],
    items: &[String],
    focus: [f32; 3],
    selected: Option<usize>,
    actions: &mut Vec<Action>,
) {
    let t = &app.game_setup.firefight;
    theme::section(ui, "Marks");
    let place = |actions: &mut Vec<Action>, kind: LabelKind, team: u8| {
        actions.push(Action::PlaceLabelAt { kind, at: focus, facing: 0.0, team, phase: 0 });
    };
    controls::action_group(ui, |row| {
        if row.button(&format!("{} Drop###ff-place-drop", icon::PLUS), ButtonKind::Secondary) {
            place(actions, LabelKind::Drop, 0);
        }
        row.ui().set_item_tooltip("A wave drop at the camera's focus: where a wave's squads land");
        if row.button(&format!("{} Defend point###ff-place-base", icon::PLUS), ButtonKind::Secondary) {
            let team = app.session.scenario().map_or(0, |s| crate::app::ground::next_team_phase(s, LabelKind::Base).0);
            place(actions, LabelKind::Base, team);
        }
        row.ui().set_item_tooltip("A team's base at the camera's focus, for the team that has fewer");
        if row.button(&format!("{} Cover###ff-place-cover", icon::PLUS), ButtonKind::Secondary) {
            place(actions, LabelKind::Cover, 0);
        }
    });
    if places.is_empty() {
        states::empty(ui, "No drop, defend point or cover yet. Aim the camera and add one");
    } else if let Some(_t) = ui.begin_table_with_flags("##ff-marks", 3, theme::table_flags()) {
        ui.table_setup_column("Mark", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.2)));
        ui.table_setup_column("Arrives / team", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.4)));
        ui.table_setup_column("Flag", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(40.0)));
        theme::table_head(ui, &[2]);
        let mut drop = 0;
        for (flag, kind, _, _, team) in places {
            ui.table_next_row();
            ui.table_next_column();
            let (name, detail) = match kind {
                LabelKind::Drop => {
                    drop += 1;
                    let arrivals: Vec<&str> =
                        ff::arrivals_at(&t.waves, drop - 1).into_iter().map(|a| ARRIVAL_LABELS[arrival_index(a)]).collect();
                    let detail = if arrivals.is_empty() { "Edge and role squads".to_owned() } else { arrivals.join(", ") };
                    (format!("Drop {drop}"), detail)
                }
                LabelKind::Base => {
                    let home = if *team == t.home { ", home" } else { "" };
                    ("Defend point".to_owned(), format!("{}{home}", if *team == 0 { "Red" } else { "Blue" }))
                }
                _ => ("Cover".to_owned(), String::new()),
            };
            let flags = dear_imgui_rs::SelectableFlags::SPAN_ALL_COLUMNS;
            if ui.selectable_config(format!("{name}###ff-place-{flag}")).selected(selected == Some(*flag)).flags(flags).build() {
                app_select(actions, *flag);
            }
            ui.table_next_column();
            ui.text_colored(theme::DIM, theme::fit(ui, &detail, ui.content_region_avail()[0]));
            ui.table_next_column();
            theme::cell_right(ui, &flag.to_string());
        }
    }
    controls::note(ui, "Whether a pod or a drop ship reaches a drop is found when the kit builds: ick does not preview it", None);
    theme::section(ui, "Crates");
    let pick = t.item.clone().or_else(|| items.first().cloned());
    let width = ui.content_region_avail()[0];
    if let Some(_c) = theme::combo(ui, "##ff-item", pick.as_deref().unwrap_or("No item collection on this map"), width) {
        for it in items {
            if controls::option_row(ui, it, pick.as_deref() == Some(it)) {
                firefight(actions, FirefightEdit::Item(it.clone()));
            }
        }
    }
    {
        let _off = theme::off_if(ui, pick.is_none(), "This map has no item collection");
        controls::action_group(ui, |row| {
            for (kind, label) in [(SupplyKind::Weapon, "Weapon crate"), (SupplyKind::Ammo, "Ammo crate")] {
                if row.button(&format!("{} {label}###ff-crate-{}", icon::PLUS, kind.word()), ButtonKind::Secondary)
                    && let Some(item) = pick.clone()
                {
                    firefight(actions, FirefightEdit::AddSupply(Supply { kind, item, at: focus, facing: 0.0 }));
                }
            }
        });
    }
    for (i, s) in t.supplies.iter().enumerate() {
        let short = s.item.rsplit('\\').next().unwrap_or(&s.item);
        let on = t.selected == Some(i);
        if controls::option_row(ui, format!("{} · {short}###ff-crate-{i}", s.kind.word()), on) {
            firefight(actions, FirefightEdit::SelectSupply(Some(i)));
        }
        if on {
            controls::action_group(ui, |row| {
                if row.button(&format!("Move to focus###ff-crate-move-{i}"), ButtonKind::Ghost) {
                    firefight(actions, FirefightEdit::MoveSupply { index: i, at: focus, facing: None });
                }
                if row.button(&format!("{} Remove###ff-crate-rm-{i}", icon::TRASH), ButtonKind::Danger) {
                    firefight(actions, FirefightEdit::RemoveSupply(i));
                }
            });
        }
    }
}

/// The rules page: the home team, the lives, endless play and how each set
/// grows, the set's skulls, and Holdout back.
fn ff_rules_page(ui: &Ui, t: &ff::FirefightTool, actions: &mut Vec<Action>) {
    let width = ui.content_region_avail()[0];
    theme::section(ui, "Team");
    if let Some(n) = controls::segmented(ui, &["Red home", "Blue home"], "ff-home", usize::from(t.home)) {
        firefight(actions, FirefightEdit::Home(n as u8));
    }
    theme::section(ui, "Lives");
    let mut pool = u32::from(t.waves.lives.pool_start);
    if controls::count_bar(ui, "ff-pool", "Start with", &mut pool, 0, 99, width) {
        firefight(actions, FirefightEdit::Lives { pool_start: Some(pool as u16), per_round_bonus: None });
    }
    let mut bonus = u32::from(t.waves.lives.per_round_bonus);
    if controls::count_bar(ui, "ff-bonus", "Back each round", &mut bonus, 0, 20, width) {
        firefight(actions, FirefightEdit::Lives { pool_start: None, per_round_bonus: Some(bonus as u16) });
    }
    theme::section(ui, "Sets");
    let endless = t.waves.set.endless;
    if controls::switch(ui, if endless { "Endless: sets repeat until the team is out" } else { "One set, played once" }, "ff-endless", endless) {
        firefight(actions, FirefightEdit::SetRules { endless: Some(!endless), scale: None });
    }
    ui.set_item_tooltip("Endless needs one team and three rounds; off drops the growth and the set's skulls");
    if endless {
        let mut scale = u32::from(t.waves.set.scale) / 10;
        if controls::count_bar(ui, "ff-scale", "Growth a set, %", &mut scale, 0, 50, width) {
            firefight(actions, FirefightEdit::SetRules { endless: None, scale: Some((scale * 10) as u16) });
        }
        controls::note(ui, "Skulls arriving in sets 2, 3 and 4", None);
        if let Some(next) = skull_chips(ui, "ff-set-skull", &t.waves.set.skulls) {
            firefight(actions, FirefightEdit::SetSkulls(next));
        }
    }
    ui.spacing();
    if theme::button(ui, "Back to Holdout###ff-reset", ButtonKind::Ghost) {
        firefight(actions, FirefightEdit::ResetWaves);
    }
    ui.set_item_tooltip("Replace the whole wave set with the built-in Holdout");
}

fn app_select(actions: &mut Vec<Action>, flag: usize) {
    actions.push(Action::Select(Some((BlockKind::NetgameFlags, flag))));
}

fn skull_chips(ui: &Ui, id: &str, on: &[firefight::Skull]) -> Option<Vec<firefight::Skull>> {
    let mut out = None;
    controls::action_group(ui, |row| {
        for (k, s) in ff::SKULLS.iter().enumerate() {
            let has = on.contains(s);
            let word = ff::skull_word(*s);
            let width = controls::filter_chip_width(row.ui(), None, &word);
            if row.item(width, |ui| controls::filter_chip(ui, None, &word, &format!("{id}-{k}"), has)) {
                let mut next: Vec<_> = on.iter().copied().filter(|x| x != s).collect();
                if !has {
                    next.push(*s);
                }
                out = Some(next);
            }
        }
    });
    out
}

/// The wave table: the round, its skulls and allies, then its five waves,
/// each with its gap and its squads, a squad in two rows: class, arrival
/// and drop, then the count per player, the most and the weapon tier. A
/// squad with a problem is marked.
fn wave_table(ui: &Ui, t: &ff::FirefightTool, problems: &[forge_doc::waves::Problem], drops: usize, actions: &mut Vec<Action>) {
    let def = &t.waves;
    let rounds: Vec<String> = (1..=def.rounds.len()).map(|r| format!("Round {r}")).collect();
    let labels: Vec<&str> = rounds.iter().map(String::as_str).collect();
    controls::action_group(ui, |row| {
        // One round is no choice: no tabs are drawn.
        if rounds.len() > 1 {
            let width = controls::segmented_width(row.ui(), &rounds);
            if let Some(r) = row.item(width, |ui| controls::segmented(ui, &labels, "ff-round", t.round)) {
                firefight(actions, FirefightEdit::Round(r));
            }
        }
        if row.item(theme::control_h(), |ui| {
            controls::icon_tool(ui, &controls::ToolItem::new(controls::Mark::Font(icon::PLUS), "ff-round-add", "Add a round like the last"))
        }) {
            firefight(actions, FirefightEdit::AddRound);
        }
        if row.item(theme::control_h(), |ui| {
            controls::icon_tool(ui, &controls::ToolItem::new(controls::Mark::Font(icon::TRASH), "ff-round-rm", "Remove this round"))
        }) {
            firefight(actions, FirefightEdit::RemoveRound(t.round));
        }
    });
    let Some(round) = def.rounds.get(t.round) else { return };
    let r = t.round;
    controls::note(ui, "Skulls turning on this round", None);
    if let Some(next) = skull_chips(ui, "ff-round-skull", &round.skulls_on) {
        firefight(actions, FirefightEdit::RoundSkulls { round: r, skulls: next });
    }
    if !round.allies.is_empty() {
        ui.text_colored(theme::DIM, format!("{} allied squads arrive on foot with the round (edited through firefight.waves)", round.allies.len()));
    }
    let width = ui.content_region_avail()[0];
    let third = ((width - 16.0) / 3.0).max(60.0);
    for (w, wave) in round.waves.iter().enumerate() {
        let head = if wave.boss { format!("Wave {} · boss", w + 1) } else { format!("Wave {}", w + 1) };
        theme::section(ui, head);
        let mut gap = wave.gap_ticks / 30;
        if controls::count_bar(ui, &format!("ff-{r}-{w}-gap"), "Gap before, s", &mut gap, 0, 300, width) {
            firefight(actions, FirefightEdit::WaveGap { round: r, wave: w, gap_ticks: gap * 30 });
        }
        for (s, squad) in wave.squads.iter().enumerate() {
            let id = format!("ff-{r}-{w}-{s}");
            let flagged = problems.iter().find(|p| {
                usize::from(p.round) == r + 1 && usize::from(p.wave) == w + 1 && usize::from(p.squad) == s + 1
            });
            let set = |actions: &mut Vec<Action>, v: serde_json::Value| {
                firefight(actions, FirefightEdit::Squad { round: r, wave: w, squad: Some(s), set: v });
            };
            ui.text_colored(if flagged.is_some() { theme::WARN } else { theme::DIM }, format!("{}", s + 1));
            if let Some(p) = flagged {
                ui.set_item_tooltip(controls::tooltip(&p.sentence(def)));
            }
            ui.same_line();
            if let Some(_c) = theme::combo(ui, &format!("##{id}-class"), &squad.class, third - 12.0) {
                for c in forge_doc::waves::CLASSES {
                    if controls::option_row(ui, c, squad.class == c) {
                        set(actions, json!({"class": c}));
                    }
                }
            }
            ui.same_line();
            if let Some(_c) = theme::combo(ui, &format!("##{id}-arrival"), ARRIVAL_LABELS[arrival_index(squad.arrival)], third - 12.0) {
                for (n, label) in ARRIVAL_LABELS.iter().enumerate() {
                    if controls::option_row(ui, *label, n == arrival_index(squad.arrival)) {
                        set(actions, json!({"arrival": Arrival::ALL[n].word()}));
                    }
                }
            }
            ui.same_line();
            if let Some(_c) = theme::combo(ui, &format!("##{id}-drop"), &drop_label(&squad.drop), third - 30.0) {
                if controls::option_row(ui, "Edge", squad.drop == Drop::Edge) {
                    set(actions, json!({"drop": "edge"}));
                }
                for z in 0..drops.max(1) as u8 {
                    if controls::option_row(ui, format!("Drop {}", z + 1), squad.drop == Drop::PreferZone(z)) {
                        set(actions, json!({"drop": {"prefer_zone": z}}));
                    }
                }
                for role in ["line", "flank", "heavy"] {
                    if ui.selectable(format!("Role: {role}")) {
                        set(actions, json!({"drop": {"role": role}}));
                    }
                }
            }
            ui.same_line();
            if controls::icon_tool(ui, &controls::ToolItem::new(controls::Mark::Font(icon::TRASH), format!("{id}-rm"), "Remove this squad")) {
                firefight(actions, FirefightEdit::RemoveSquad { round: r, wave: w, squad: s });
            }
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

/// A Siege entry's row on a phase: select it in the World, move it to
/// another phase, or take it out. Answers the phase picked (`Some(None)`
/// takes it out).
#[allow(clippy::too_many_arguments)]
fn siege_entry(ui: &Ui, id: &str, name: &str, selected: bool, phase: i32, phases: &[(i32, String)], select: Option<Action>, actions: &mut Vec<Action>) -> Option<Option<i32>> {
    let width = ui.content_region_avail()[0];
    let mut out = None;
    if ui.selectable_config(format!("{name}###{id}-row")).selected(selected).size([width * 0.45, 0.0]).build()
        && let Some(a) = select
    {
        actions.push(a);
    }
    ui.same_line();
    let now = phases.iter().find(|p| p.0 == phase).map_or_else(String::new, |p| p.1.clone());
    if let Some(_c) = theme::combo(ui, &format!("##{id}-phase"), &now, width * 0.4) {
        for (p, label) in phases {
            if controls::option_row(ui, label, *p == phase) {
                out = Some(Some(*p));
            }
        }
    }
    ui.same_line();
    if controls::icon_tool(ui, &controls::ToolItem::new(controls::Mark::Font(icon::CLOSE), format!("{id}-rm"), "Take it out of the layout")) {
        out = Some(None);
    }
    out
}

/// The Siege editor of the Map home: Save, Playtest and Plan from map, the
/// readiness list, the phase strip (a column a phase, click to edit it,
/// the final stand last), then the phase's sites, spawns and gates, each a
/// row that selects it and moves it to another phase.
pub fn siege_panel(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    if let Some(why) = app.map_mode_blocker() {
        if states::empty_action(ui, &format!("Siege: {why}"), "Open Scenarios\u{2026}") {
            actions.push(Action::Row(crate::ui::content_rows::Row::Maps));
        }
        return;
    }
    app.siege_tool();
    let flags = app.session.scenario().map_or(0, |s| s.block(BlockKind::NetgameFlags).len());
    let starts = app.session.scenario().map_or(0, |s| s.block(BlockKind::StartingLocations).len());
    let picked = app.session.selected();
    let t = &app.game_setup.siege;
    let l = &t.layout;
    let checks = l.checks(t.source.is_some(), t.dirty());
    if let Some(on) = mode_head(ui, app, MapMode::Siege, t.dirty(), l.refusal(), t.source.as_ref(), t.overlay, actions) {
        siege(actions, SiegeEdit::Overlay(on));
    }
    if theme::button(ui, "Plan from map###siege-plan", ButtonKind::Secondary) {
        send(actions, SetupAction::PlanSiege);
    }
    ui.set_item_tooltip("Replace the layout with one laid out between the two flag stands, as siege.layout does");
    checklist(ui, &checks);
    walk_report(ui, t.walk.as_ref(), l);
    // The strip: a column a phase, the final stand last, and a column
    // that starts a new phase while there is room.
    let last = l.phases();
    let room = last < siege::MAX_PHASES;
    let columns = last + 1 + i32::from(room);
    let width = ui.content_region_avail()[0];
    let gap = 4.0;
    let col = ((width - gap * (columns - 1) as f32) / columns as f32).max(52.0);
    let line = ui.text_line_height_with_spacing();
    let rows = 4.0 * line + 4.0;
    let phase = t.phase.clamp(0, last + i32::from(room));
    let [x0, y0] = ui.cursor_screen_pos();
    for p in 0..columns {
        let x = x0 + p as f32 * (col + gap);
        ui.set_cursor_screen_pos([x, y0]);
        if ui.invisible_button(format!("##siege-col-{p}"), [col, rows]) {
            siege(actions, SiegeEdit::Phase(p));
        }
        let hovered = ui.is_item_hovered();
        let dl = ui.get_window_draw_list();
        let fill = if p == phase { theme::SELECT } else if hovered { theme::HOVER } else { theme::INPUT };
        dl.add_rect([x, y0], [x + col, y0 + rows], fill).rounding(3.0).filled(true).build();
        let count = |list: &[(u32, i32)]| list.iter().filter(|s| s.1 == p).count();
        let lines: Vec<(String, [f32; 4])> = if p > last {
            vec![("+ Phase".into(), theme::ACCENT), ("take a site".into(), theme::DIM)]
        } else {
            let head = siege::phase_name(p, last);
            let sites = if p == last {
                (format!("goal {}", l.goal.map_or("-".into(), |g| g.to_string())), if l.goal.is_some() { theme::TEXT } else { theme::WARN })
            } else {
                let n = count(&l.sites);
                (format!("{n} sites"), if n > 0 { theme::TEXT } else { theme::WARN })
            };
            let (a, d) = (count(&l.attack), count(&l.defend));
            vec![
                (head, theme::TEXT),
                sites,
                (format!("{a} atk · {d} def"), if a > 0 && d > 0 { theme::DIM } else { theme::WARN }),
                (format!("{} gates", l.barriers.iter().filter(|b| b.phase == p).count()), theme::DIM),
            ]
        };
        for (n, (text, ink)) in lines.iter().enumerate() {
            dl.add_text([x + 5.0, y0 + 2.0 + n as f32 * line], *ink, theme::fit(ui, text, col - 8.0));
        }
    }
    ui.set_cursor_screen_pos([x0, y0 + rows + 4.0]);
    ui.dummy([width, 0.0]);
    // Where an entry may move: the site phases, and the final stand.
    let phases: Vec<(i32, String)> = (0..=last).map(|p| (p, siege::phase_name(p, last))).collect();
    let site_phases: Vec<(i32, String)> = phases.iter().filter(|p| p.0 < last).cloned().collect();
    if phase > last {
        theme::section(ui, format!("New phase {}", last + 1));
        controls::note(ui, "Take a flag as its site: the final stand moves after it", None);
        if site_chips(ui, l, flags, last, actions) {
            siege(actions, SiegeEdit::Phase(last));
        }
        return;
    }
    let final_stand = phase == last;
    theme::section(ui, if final_stand { "Final stand".to_owned() } else { siege::phase_name(phase, last) });
    let flag_select = |f: u32| Some(Action::Select(Some((BlockKind::NetgameFlags, f as usize))));
    let is_picked = |kind: BlockKind, i: u32| picked == Some((kind, i as usize));
    if final_stand {
        controls::note(ui, "Goal: the flag the final assault takes", None);
        if let Some(_c) = theme::combo(ui, "##siege-goal", &l.goal.map_or("None".into(), |g| format!("Flag {g}")), width) {
            if ui.selectable("None") {
                siege(actions, SiegeEdit::Goal(None));
            }
            for f in 0..flags as u32 {
                if controls::option_row(ui, format!("Flag {f}"), l.goal == Some(f)) {
                    siege(actions, SiegeEdit::Goal(Some(f)));
                }
            }
        }
        if let Some(g) = l.goal
            && controls::ghost(ui, "Select the goal", "siege-goal-select")
        {
            actions.push(Action::Select(Some((BlockKind::NetgameFlags, g as usize))));
        }
    } else {
        controls::note(ui, "Sites: the flags the attackers take in this phase", None);
        for &(f, p) in l.sites.iter().filter(|s| s.1 == phase) {
            if let Some(to) = siege_entry(ui, &format!("siege-site-{f}"), &format!("Flag {f}"), is_picked(BlockKind::NetgameFlags, f), p, &site_phases, flag_select(f), actions) {
                siege(actions, SiegeEdit::Site { flag: f, phase: to });
            }
        }
        site_chips(ui, l, flags, phase, actions);
    }
    for (side, list, label) in [(Side::Attack, &l.attack, "Attack spawns"), (Side::Defend, &l.defend, "Defend spawns")] {
        ui.text_colored(theme::DIM, label);
        for &(s, p) in list.iter().filter(|x| x.1 == phase) {
            let select = Some(Action::Select(Some((BlockKind::StartingLocations, s as usize))));
            let id = format!("siege-{}-{s}", side.word());
            if let Some(to) = siege_entry(ui, &id, &format!("Start {s}"), is_picked(BlockKind::StartingLocations, s), p, &phases, select, actions) {
                siege(actions, SiegeEdit::Start { start: s, side, phase: to });
            }
        }
        let free: Vec<u32> = (0..starts as u32).filter(|s| !l.attack.iter().chain(&l.defend).any(|x| x.0 == *s)).collect();
        let _off = theme::off_if(ui, free.is_empty(), "Every start is already placed");
        if let Some(_c) = theme::combo(ui, &format!("##siege-add-{}", side.word()), &format!("{} Add a start...", icon::PLUS), width * 0.6) {
            for s in &free {
                if ui.selectable(format!("Start {s}")) {
                    siege(actions, SiegeEdit::Start { start: *s, side, phase: Some(phase) });
                }
            }
        }
    }
    controls::note(ui, "Gates: solid objects that open as this phase starts", None);
    let gate_phases: Vec<(i32, String)> = phases.iter().filter(|p| p.0 > 0).cloned().collect();
    for b in l.barriers.iter().filter(|b| b.phase == phase) {
        let id = format!("siege-gate-{}-{}", b.block.name(), b.index);
        let select = Some(Action::Select(Some((b.block, b.index as usize))));
        if let Some(to) = siege_entry(ui, &id, &format!("{} {}", b.block.name(), b.index), is_picked(b.block, b.index), b.phase, &gate_phases, select, actions) {
            siege(actions, SiegeEdit::Barrier { block: b.block, index: b.index, phase: to });
        }
    }
    let solid = picked.filter(|(k, _)| forge_doc::SOLID_BLOCKS.contains(k));
    let why = if phase == 0 {
        Some("Phase 1 starts open: a gate opens in a later phase")
    } else if solid.is_none() {
        Some("Select a crate, a machine, scenery or a vehicle in the World first")
    } else {
        None
    };
    if controls::action_off(ui, &format!("{} Selection as a gate", icon::PLUS), "siege-gate-add", why)
        && let Some((block, index)) = solid
    {
        siege(actions, SiegeEdit::Barrier { block, index: index as u32, phase: Some(phase) });
    }
}

/// The last **Walk phases**: whether the attackers won, a row a phase
/// (the flag walked, each side's spawns the script opened against the
/// starts the layout gives it, the gates opened, the bots sent), and what
/// the script said. Marked out of date once the layout changes.
fn walk_report(ui: &Ui, walk: Option<&Result<siege::Walk, String>>, current: &siege::Layout) {
    let Some(walk) = walk else {
        controls::note(ui, "Not walked yet: Walk phases runs the siege script over this layout", None);
        return;
    };
    let w = match walk {
        Err(why) => {
            ui.text_colored(theme::WARN, format!("{} Walk phases: {why}", icon::ALERT_TRIANGLE));
            return;
        }
        Ok(w) => w,
    };
    let stale = w.layout != *current;
    let (mark, ink, head) = if w.won {
        (icon::CHECK_CIRCLE, theme::OK, "Walk: the attackers took every phase and the goal")
    } else {
        (icon::ALERT_TRIANGLE, theme::ERROR, "Walk: no win at the goal")
    };
    ui.text_colored(ink, format!("{mark} {head}"));
    if stale {
        ui.same_line();
        theme::badge(ui, theme::WARN, "Out of date: walk again");
    }
    if !w.won {
        ui.text_colored(theme::DIM, &w.outcome);
    }
    if !theme::fold(ui, "Walk by phase", !w.won) {
        return;
    }
    let last = w.phases.len() as i32 - 1;
    if let Some(_t) = ui.begin_table_with_flags("##siege-walk", 4, theme::table_flags()) {
        ui.table_setup_column("Phase", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
        ui.table_setup_column("Attack", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
        ui.table_setup_column("Defend", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
        ui.table_setup_column("Gates", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(44.0)));
        theme::table_head(ui, &[3]);
        let side = |opened: bool, starts: usize| match (opened, starts) {
            (true, 0) => ("opened, no start".to_owned(), theme::WARN),
            (true, n) => (format!("{n} opened"), theme::TEXT),
            (false, _) => ("not opened".to_owned(), theme::ERROR),
        };
        for p in &w.phases {
            ui.table_next_row();
            ui.table_next_column();
            ui.text(format!("{} · flag {}", siege::phase_name(p.phase, last), p.flag));
            if !p.bots_sent {
                ui.set_item_tooltip("The script did not send the attackers' bots at this flag");
            }
            for (opened, starts) in [(p.attack_opened, p.attack_starts), (p.defend_opened, p.defend_starts)] {
                ui.table_next_column();
                let (text, ink) = side(opened, starts);
                ui.text_colored(ink, text);
            }
            ui.table_next_column();
            theme::cell_right(ui, &p.gates_opened.to_string());
        }
    }
    for line in &w.lines {
        ui.text_colored(theme::DIM, format!("“{line}”"));
    }
}

/// The free flags as chips: a click makes one a site of `phase`, and
/// answers true.
fn site_chips(ui: &Ui, l: &siege::Layout, flags: usize, phase: i32, actions: &mut Vec<Action>) -> bool {
    let free: Vec<u32> = (0..flags as u32).filter(|f| !l.sites.iter().any(|s| s.0 == *f) && l.goal != Some(*f)).collect();
    if free.is_empty() {
        controls::note(ui, "Every flag is taken: add a flag on the map for another site", None);
        return false;
    }
    let mut took = false;
    controls::action_group(ui, |row| {
        for f in &free {
            let text = format!("+ Flag {f}");
            let width = controls::filter_chip_width(row.ui(), None, &text);
            if row.item(width, |ui| controls::filter_chip(ui, None, &text, &format!("siege-site-add-{f}"), false)) {
                siege(actions, SiegeEdit::Site { flag: *f, phase: Some(phase) });
                took = true;
            }
        }
    });
    took
}

// ---- Map setup ----

/// The game type page's Map setup lens: the open map's Firefight or Siege
/// editor for those two game types, with its own Save; for the others,
/// why there is none.
pub fn map_setup_lens(ui: &Ui, app: &mut App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    let info = app.game_type_info();
    let Some(mode) = info.map_mode else {
        // The way to what sets this game type's map: Forge, which works on
        // the open map; with none open, the map comes first.
        let name = app.rules.display_name();
        let what = "has no map setup of its own: only Firefight and Siege place marks on a map. Other game types use the map's own spawns, set in Forge";
        if app.session.is_open() {
            if states::empty_action(ui, &format!("{name} {what}."), "Open Forge") {
                actions.push(Action::OpenForge);
            }
        } else if states::empty_action(ui, &format!("{name} {what} on an open map."), "Open Scenarios\u{2026}") {
            actions.push(Action::Row(crate::ui::content_rows::Row::Maps));
        }
        return;
    };
    ui.text_colored(theme::DIM, mode.authors());
    // With no map that can take it, the editor below says what to open;
    // a button that could only say the same is not drawn.
    if app.map_mode_blocker().is_none() {
        if controls::ghost(ui, "Show on the map", "type-map-setup-show") {
            send(actions, SetupAction::OpenMode(mode));
        }
        ui.set_item_tooltip("Open this editor beside the World, with its marks drawn on the map");
    }
    match mode {
        MapMode::Firefight => firefight_panel(ui, app, st, actions),
        MapMode::Siege => siege_panel(ui, app, actions),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readiness_states_go_under_their_labels_before_either_is_cut() {
        // Firefight's labels with their mark beside a 300 pt panel.
        assert_eq!(checklist_state_x(130.0, 300.0), Some(142.0));
        // Too narrow for the state beside the label: under it.
        assert_eq!(checklist_state_x(130.0, 260.0), None);
        // The gutter is kept whatever the label.
        let x = checklist_state_x(97.3, 600.0).unwrap();
        assert!(x - 97.3 >= CHECK_GUTTER);
    }
}
