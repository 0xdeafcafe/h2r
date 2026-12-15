//! Game setup's pages and tools (docs/apps/studio/game-setup.md): the
//! Skulls, Campaigns and Game variants tabs on the Engine bench, each a
//! page of its own, Game content (one list of game types, scripts,
//! variants, map variants and films), the game type page's Variants and
//! Map setup lenses, and the Firefight and Siege editors of the Map home.
//! Every
//! control sends an [`Action::GameSetup`]; the agent API's `skulls.*`,
//! `campaign.*`, `firefight.*` and `siege.*` make the same edits.
use dear_imgui_rs::{TableColumnFlags, TableColumnWidth, Ui};
use variants::GameType;
use firefight::{Arrival, Drop};
use scenario_edit::{BlockKind, LabelKind};
use serde_json::json;

use crate::app::game_setup::campaign::{self as camp, CampaignEdit, Pickable};
use crate::app::game_setup::firefight::{self as ff, FirefightEdit, Supply, SupplyKind};
use crate::app::game_setup::siege::{self, Side, SiegeEdit};
use crate::app::game_setup::skulls::{self as sk, Card, Listed, SkullsEdit, cards};
use crate::app::game_setup::game_content::{Row, RowKind, SavedVariant};
use crate::app::game_setup::game_variants::{self, Picker, Resolve, SaveAs, VariantsEdit, VariantsPage};
use crate::app::game_setup::{Check, MapMode, Saved, SetupAction};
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
    /// The levels Add mission offers, and whether a source was open when
    /// they were read.
    levels: Option<(bool, Vec<Pickable>)>,
    /// The mission being dragged.
    drag: Option<usize>,
    /// The Firefight editor's page: Map, Waves or Rules.
    ff_page: usize,
    /// The Game variants page: the saved files (read again after a save)
    /// and the searches of its two pickers.
    variant_files: Option<Vec<(String, std::path::PathBuf, GameType)>>,
    variant_query: String,
    entry_query: String,
    /// The game type page's Variants lens: the saved variants of its
    /// game type, by the key they were read for.
    type_variants: Option<(Option<String>, Vec<SavedVariant>)>,
    /// Where the Skulls and Campaigns pages save, by what it was read
    /// for (the target, the name or key, where it came from).
    skull_place: Option<(String, Option<sk::Destination>)>,
    campaign_place: Option<(String, Option<camp::Destination>)>,
    /// The file **Replace** would overwrite, while its confirmation is up.
    replace_confirm: Option<std::path::PathBuf>,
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

/// The note beside a Save button.
fn unsaved(row: &mut controls::ActionGroup) {
    const NOTE: &str = "Unsaved changes";
    let width = row.ui().calc_text_size(NOTE)[0];
    row.item(width, |ui| controls::readout(ui, NOTE, None));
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

/// The Save row: the button, off with the reason when there is no edit
/// target or nothing to save. The unsaved note is the heading's
/// ([`page_heading`]).
fn save_row(row: &mut controls::ActionGroup, app: &App, id: &str, refusal: Option<String>, what: Saved, actions: &mut Vec<Action>) -> bool {
    let why = if app.edit_target().is_none() {
        Some(crate::app::edit_target::NO_TARGET.to_owned())
    } else {
        refusal
    };
    let label = format!("{} Save###{id}", icon::SAVE);
    let width = controls::action_width(row.ui(), &label, ButtonKind::Primary);
    let clicked = row.item(width, |ui| {
        let clicked = {
            let _off = ui.begin_disabled_with_cond(why.is_some());
            theme::button(ui, &label, ButtonKind::Primary)
        };
        if let Some(why) = &why {
            if ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
                ui.set_item_tooltip(why);
            }
        } else {
            ui.set_item_tooltip("Save to the edit target");
        }
        clicked
    });
    if clicked {
        send(actions, SetupAction::Save(what));
    }
    clicked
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
/// goes back to the page with the draft kept.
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
    if let Some(answer) = replace_dialog(ui, SKULLS_REPLACE_POPUP, "skulls-replace", &page.set.name, page.pending.is_some(), refusal.as_deref(), fix) {
        send(actions, SetupAction::ResolveSkulls(answer));
    }
    page_heading(ui, "Skull set", page.dirty());
    field_label(ui, "Name");
    let mut name = page.set.name.clone();
    ui.set_next_item_width(ui.content_region_avail()[0]);
    if ui.input_text("##skull-set-name", &mut name).build() && name != page.set.name {
        skulls(actions, SkullsEdit::Name(name));
    }
    // Where Save writes: read again when the set, its name or the target
    // changes, not every frame (it reads the package).
    let target = app.edit_target();
    let key = format!("{target:?}|{}|{:?}", page.set.name, page.source);
    if st.skull_place.as_ref().is_none_or(|(k, _)| *k != key) {
        st.skull_place = Some((key, target.as_deref().map(|t| app.skulls_destination(t))));
    }
    let dest = st.skull_place.as_ref().and_then(|(_, d)| d.clone());
    let collision = dest.as_ref().is_some_and(|d| d.taken.is_some());
    let refusal = page.set.validate().err().map(|e| e.0).or_else(|| collision.then(|| "A different set is saved there: choose below".to_owned()));
    controls::action_group(ui, |row| {
        if row.button(&format!("{} New###skulls-new", icon::PLUS), ButtonKind::Secondary) {
            skulls(actions, SkullsEdit::New);
        }
        if save_row(row, app, "skulls-save", refusal, Saved::Skulls, actions) {
            st.sets = None;
            st.skull_place = None;
        }
    });
    let place = dest.as_ref().map(|d| (d.package.as_str(), d.path.as_str(), d.taken.as_deref(), d.copy.as_deref()));
    if save_place(ui, "skulls-save", Saved::Skulls, place, actions) {
        st.sets = None;
        st.skull_place = None;
    }
    if let Some(s) = &page.source {
        controls::note(ui, &format!("Opened from {} in {}", s.path, s.package), None);
    }
    theme::section(ui, "Saved sets");
    let sets = st.sets.get_or_insert_with(|| app.skull_sets());
    // A short note under its heading: the cards beside it are the page's
    // starting point, not this list.
    if sets.is_empty() {
        controls::note(ui, "None saved in a package that is on", None);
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

/// The centre of the Skulls page: a card for every skull.
pub fn skulls_cards(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let page = &app.game_setup.skulls;
    let all = cards(&page.set);
    let width = ui.content_region_avail()[0];
    // As many columns as fit at the narrowest card, then the width left
    // shared between them: no strip of empty space after the last column.
    let (min_w, gap, card_h) = (150.0f32, 8.0f32, 118.0f32);
    let per_row = ((width + gap) / (min_w + gap)).floor().max(1.0);
    let card_w = ((width - gap * (per_row - 1.0)) / per_row).floor().max(min_w.min(width)).max(1.0);
    let per_row = per_row as usize;
    for (n, card) in all.iter().enumerate() {
        if n == content::skull_set::RETAIL {
            theme::section(ui, "Our skulls");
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

fn skull_card(ui: &Ui, card: &Card, selected: bool, size: [f32; 2]) -> Option<SkullsEdit> {
    let (clicked, hovered, held) = theme::press_box(ui, &format!("###skull-card-{}", card.key), size);
    let [x, y] = ui.item_rect_min();
    let dl = theme::paint();
    theme::paint_face(&dl, [x, y], [x + size[0], y + size[1]], theme::Face::Raised, theme::Press { selected, hovered, held });
    // The inspected card keeps an accent outline whether it is on or off:
    // it is the one the inspector changes.
    if selected {
        dl.add_rect([x + 1.0, y + 1.0], [x + size[0] - 1.0, y + size[1] - 1.0], theme::ACCENT)
            .rounding(theme::CONTROL_R)
            .thickness(2.0)
            .build();
    }
    let tier = if card.gold { GOLD } else { SILVER };
    paint_skull(&dl, [x + size[0] * 0.5, y + 34.0], 40.0, tier, card.on);
    let ink = if card.on || selected { theme::TEXT } else { theme::DIM };
    let mut ty = y + 62.0;
    for line in two_lines(ui, card.name, size[0] - 12.0) {
        let nw = ui.calc_text_size(&line)[0];
        dl.add_text([x + (size[0] - nw) * 0.5, ty], ink, &line);
        ty += ui.text_line_height();
    }
    let state = if card.on { "On" } else { "Off" };
    let tag = if card.ours { "ours" } else if card.gold { "gold" } else { "silver" };
    theme::caption_text(ui, &dl, [x + 8.0, y + size[1] - 20.0], theme::DIM, tag);
    let sw = theme::caption_width(ui, state);
    theme::caption_text(ui, &dl, [x + size[0] - 8.0 - sw, y + size[1] - 20.0], if card.on { theme::ACCENT } else { theme::DIM }, state);
    theme::nav_ring(ui);
    ui.set_item_tooltip(card.effect);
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

/// The left of the Campaigns page: the open campaign's name and key
/// (each labelled), New and Save, where Save writes, and the campaigns
/// saved in the packages that are on.
pub fn campaign_list(ui: &Ui, app: &App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    let e = &app.game_setup.campaign;
    let refusal = app.setup_save_refusal(Saved::Campaign);
    let fix = if e.missions.is_empty() { "Return to add a mission" } else { "Keep editing" };
    if let Some(answer) = replace_dialog(ui, CAMPAIGN_REPLACE_POPUP, "campaign-replace", &e.info.name, e.pending.is_some(), refusal.as_deref(), fix) {
        send(actions, SetupAction::ResolveCampaign(answer));
    }
    page_heading(ui, "Campaign", e.dirty());
    let width = ui.content_region_avail()[0];
    for (field, label, tip, now, id) in [
        ("name", "Name", "The campaign's name, as the menu shows it", e.info.name.clone(), "campaign-name"),
        ("key", "Key", "Its folder in the package: campaigns/<key>", e.info.key.clone(), "campaign-key"),
    ] {
        field_label(ui, label);
        let mut text = now.clone();
        ui.set_next_item_width(width);
        if ui.input_text(format!("##{id}"), &mut text).hint(field).build() && text != now {
            campaign(actions, CampaignEdit::Info(json!({ field: text })));
        }
        ui.set_item_tooltip(tip);
    }
    // Where Save writes: read again when the key, where it came from or
    // the target changes, not every frame (it reads the package).
    let target = app.edit_target();
    let key = format!("{target:?}|{}|{:?}", e.info.key, e.source);
    if st.campaign_place.as_ref().is_none_or(|(k, _)| *k != key) {
        st.campaign_place = Some((key, target.as_deref().map(|t| app.campaign_destination(t))));
    }
    let dest = st.campaign_place.as_ref().and_then(|(_, d)| d.clone());
    let collision = dest.as_ref().is_some_and(|d| d.taken.is_some());
    let refusal = e.refusal().or_else(|| collision.then(|| "A different campaign is saved there: choose below".to_owned()));
    controls::action_group(ui, |row| {
        if row.button(&format!("{} New###campaign-new", icon::PLUS), ButtonKind::Secondary) {
            campaign(actions, CampaignEdit::New);
        }
        if save_row(row, app, "campaign-save", refusal, Saved::Campaign, actions) {
            st.campaigns = None;
            st.campaign_place = None;
        }
    });
    let place = dest.as_ref().map(|d| (d.package.as_str(), d.path.as_str(), d.taken.as_deref(), d.copy.as_deref()));
    if save_place(ui, "campaign-save", Saved::Campaign, place, actions) {
        st.campaigns = None;
        st.campaign_place = None;
    }
    if let Some((package, path)) = &e.source {
        controls::note(ui, &format!("Opened from {path} in {package}"), None);
    }
    theme::section(ui, "Saved campaigns");
    let list = st.campaigns.get_or_insert_with(|| app.campaigns());
    // A short note under its heading: the missions beside it ask for the
    // first choice.
    if list.is_empty() {
        controls::note(ui, "None saved in a package that is on", None);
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
    // Read again once a source opens: the levels are the sources'.
    let source = app.source().is_some();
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
        // With no mission the centre asks for the first one: this pane
        // waits quietly rather than ask for a pick there is none of.
        let state = crate::app::panel_state::State::empty("Select a mission");
        states::draw(ui, &if e.missions.is_empty() { state.quiet() } else { state }, false);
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
    if let Some(n) = choice(ui, &options, "mission-difficulty", on) {
        set(actions, json!({"difficulty": if n == 0 { serde_json::Value::Null } else { json!(content::campaign_list::DIFFICULTIES[n - 1]) }}));
    }
    ui.text_colored(theme::DIM, "Co-op seats");
    let seats = ["Any", "1", "2", "3", "4"];
    let on = m.coop.map_or(0, usize::from);
    if let Some(n) = choice(ui, &seats, "mission-coop", on) {
        set(actions, json!({"coop": if n == 0 { serde_json::Value::Null } else { json!(n) }}));
    }
    theme::section(ui, "Skulls");
    controls::action_group(ui, |row| {
        for card in cards(&content::skull_set::SkullSet::new("")).iter() {
            let on = m.skulls.iter().any(|s| s == card.key);
            let glyph = Some((icon::SHIELD, if card.gold { GOLD } else { SILVER }));
            let width = controls::filter_chip_width(row.ui(), Some(icon::SHIELD), card.name);
            if row.item(width, |ui| controls::filter_chip(ui, glyph, card.name, &format!("mission-skull-{}", card.key), on)) {
                let mut next: Vec<String> = m.skulls.iter().filter(|s| *s != card.key).cloned().collect();
                if !on {
                    next.push(card.key.to_owned());
                }
                set(actions, json!({"skulls": if next.is_empty() { serde_json::Value::Null } else { json!(next) }}));
            }
        }
    });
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
    // The game's start takes none of the settings above from Studio: the
    // button says what it does, Open level or Start level with defaults.
    let open = app.campaign_mission_open(&m.map);
    controls::action_group(ui, |row| {
        let label = if open { "Start level with defaults" } else { "Open level" };
        if row.button(&format!("{} {label}###mission-play", icon::PLAY), ButtonKind::Primary) {
            send(actions, SetupAction::PlayMission(i));
        }
        let does = if open { "Start the editor's game on this level" } else { "Open this mission's level; then this starts the editor's game on it" };
        row.ui().set_item_tooltip(controls::tooltip(&format!("{does}. {}", camp::MISSION_SETTINGS_NOT_SENT)));
        if row.button(&format!("{} Remove###mission-remove", icon::TRASH), ButtonKind::Danger) {
            campaign(actions, CampaignEdit::Remove(i));
        }
    });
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
        None => "Not saved yet: Save writes the map variant to the edit target".to_owned(),
    };
    let ink = if dirty { theme::WARN } else { theme::DIM };
    let text = if dirty { format!("Unsaved changes · {place}") } else { place };
    ui.text_colored(ink, theme::fit(ui, &text, ui.content_region_avail()[0]));
    if ui.is_item_hovered() {
        ui.set_item_tooltip(controls::tooltip(&text));
    }
    flipped
}

// ---- Game content ----

/// A row's glyph.
fn row_icon(kind: RowKind) -> &'static str {
    match kind {
        RowKind::GameType => icon::SWORDS,
        RowKind::Script => icon::TERMINAL,
        RowKind::Variant => icon::LAYERS,
        RowKind::MapVariant => icon::FLAG,
        RowKind::Film => icon::PLAY,
        RowKind::Clip => icon::PLAY,
    }
}

fn kind_plural(kind: RowKind) -> &'static str {
    match kind {
        RowKind::GameType => "Game types",
        RowKind::Script => "Scripts",
        RowKind::Variant => "Game variants",
        RowKind::MapVariant => "Map variants",
        RowKind::Film => "Films",
        RowKind::Clip => "Clips",
    }
}

/// Game content's left pane: the search, what to show, and the way to
/// read it all again.
pub fn content_filters(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let width = ui.content_region_avail()[0];
    // Cmd+F: the page's search (`interact::find_target`).
    let find = super::interact::find_asked(super::interact::Panel::Page);
    theme::search_focus(ui, "##game-content-search", "Search game content", &mut app.game_setup.content_query, width, find);
    // While searching, each count is what matches of what there is
    // ("0 of 82"), so a total never reads as a result.
    let query = app.game_setup.content_query.clone();
    let searching = !query.trim().is_empty();
    let counts: Vec<(RowKind, bool)> =
        app.game_content_cached().iter().map(|r| (r.kind, !searching || r.matches(&query))).collect();
    let count = |kind: Option<RowKind>| {
        let of: Vec<bool> = counts.iter().filter(|(k, _)| kind.is_none_or(|w| *k == w)).map(|(_, m)| *m).collect();
        let hit = of.iter().filter(|m| **m).count();
        if searching { format!("{hit} of {}", of.len()) } else { of.len().to_string() }
    };
    if let Some((hit, all)) = app.game_content_matches() {
        ui.text_colored(theme::FAINT, format!("{hit} of {all} match"));
    }
    let on = app.game_setup.content_kind;
    theme::section(ui, "Show");
    if controls::option_row(ui, format!("Everything ({})##content-kind-all", count(None)), on.is_none()) {
        send(actions, SetupAction::ContentKind(None));
    }
    for kind in RowKind::ALL {
        let n = count(Some(kind));
        if controls::option_row(ui, format!("{} ({n})##content-kind-{}", kind_plural(kind), kind.word()), on == Some(kind)) {
            send(actions, SetupAction::ContentKind(Some(kind)));
        }
    }
    ui.spacing();
    if controls::ghost(ui, "Refresh", "content-refresh") {
        send(actions, SetupAction::ContentRefresh);
    }
    ui.set_item_tooltip("Read the scripts, variants, map variants and films again");
    theme::section(ui, "Elsewhere");
    if controls::ghost(ui, "Playlists", "content-playlists") {
        actions.push(Action::OpenPage("playlists".into()));
    }
    ui.set_item_tooltip("The playlist file: each entry a map and a game variant");
}

/// Game content's rows: a row each, its title and where it comes from,
/// with what it sets underneath. Selecting one shows it in the detail.
pub fn content_rows(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let query = app.game_setup.content_query.clone();
    let rows: Vec<Row> = app.game_content_shown();
    // Game variants are made on their own page, from a game type or one of
    // the disc's: the way there sits on the kind's list, empty or not.
    if app.game_setup.content_kind == Some(RowKind::Variant) {
        if controls::primary_action_off(ui, &format!("{} New game variant...", icon::PLUS), "content-new-variant", None) {
            actions.push(Action::OpenPage("game-variants".into()));
        }
        ui.set_item_tooltip("Open Game variants: start from a game type or one of the game's own variants");
    }
    if rows.is_empty() && query.trim().is_empty() {
        states::empty(ui, "Nothing of this kind yet");
        return;
    }
    // The one line for no result, with the way out beside it.
    if rows.is_empty() {
        if states::empty_action(ui, &format!("Nothing matches \u{201c}{}\u{201d}", query.trim()), "Clear search") {
            app.game_setup.content_query.clear();
        }
        return;
    }
    let pick = app.game_setup.content_pick.clone();
    let width = ui.content_region_avail()[0];
    for r in &rows {
        let note = format!("{} \u{b7} {} \u{b7} {}", r.kind.label(), r.source, r.settings);
        let item = controls::MenuItem::new((), format!("content-row-{}", r.id), row_icon(r.kind), r.title.clone(), note)
            .current(pick.as_deref() == Some(r.id.as_str()));
        if controls::rich_row(ui, &item, width) {
            send(actions, SetupAction::ContentPick(r.id.clone()));
        }
    }
}

/// Game content's detail: the selected row's source, settings, checks
/// and usage, then its actions, each off with its reason when it cannot
/// run now.
pub fn content_detail(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    // The inspector follows the rows shown: a pick the search or the kind
    // hides shows nothing, and offers no action on it.
    let Some(row) = app.game_content_selected() else {
        use crate::app::game_setup::game_content::PickHidden;
        match app.game_content_pick_hidden() {
            // No result at all: the rows' own line says so, once.
            Some(PickHidden::NoResults) => {}
            Some(PickHidden::Kind(kind)) => states::empty(
                ui,
                &format!("The selected row is one of the {}: show Everything or that kind to see it", kind_plural(kind)),
            ),
            Some(PickHidden::Search) => states::empty(ui, "The selected row does not match the search"),
            None => states::empty(ui, "Select a row to see where it comes from, what it sets and where it is used"),
        }
        return;
    };
    ui.text_colored(theme::ACCENT, row_icon(row.kind));
    ui.same_line();
    theme::group_header(ui, &row.title);
    controls::readout(ui, row.kind.label(), None);
    let field = |label: &str, text: &str, ink: [f32; 4]| {
        theme::section(ui, label);
        let _ink = ui.push_style_color(dear_imgui_rs::StyleColor::Text, ink);
        ui.text_wrapped(if text.is_empty() { "\u{2014}" } else { text });
    };
    field("Source", &row.source, theme::TEXT);
    field("Settings", &row.settings, theme::TEXT);
    field("Checks", &row.checks, if row.ok { theme::OK } else { theme::ERROR });
    field("Usage", &row.usage, theme::TEXT);
    if let Some(mode) = row.map_mode {
        theme::section(ui, "Map setup");
        ui.text_wrapped(mode.pitch());
        if let Some(why) = app.map_mode_blocker() {
            ui.text_colored(theme::WARN, theme::fit(ui, why, ui.content_region_avail()[0]));
            ui.set_item_tooltip(controls::tooltip(why));
            if app.game_setup.hub_focus == Some(mode) && controls::action(ui, "Open multiplayer map...", "content-map") {
                actions.push(Action::Row(crate::ui::content_rows::Row::Maps));
            }
        }
    }
    theme::section(ui, "Actions");
    for (i, act) in row.actions.iter().enumerate() {
        let why = app.game_content_refusal(&row, *act);
        let id = format!("content-{}", act.word());
        let clicked = if i == 0 {
            controls::primary_action_off(ui, act.label(), &id, why.as_deref())
        } else {
            controls::action_off(ui, act.label(), &id, why.as_deref())
        };
        if why.is_none()
            && let Some(what) = app.game_content_replaces(&row, *act)
        {
            ui.set_item_tooltip(format!("{what}: you will be asked to save or discard them first"));
        }
        if clicked {
            send(actions, SetupAction::ContentOpen { id: row.id.clone(), act: *act });
        }
    }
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
        states::empty(ui, &format!("Firefight: {why}"));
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
    controls::note(ui, "Whether a pod or a drop ship reaches a drop is found when the kit builds: Studio does not preview it", None);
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
        let _off = ui.begin_disabled_with_cond(pick.is_none());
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
        states::empty(ui, &format!("Siege: {why}"));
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
        let _off = ui.begin_disabled_with_cond(free.is_empty());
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

// ---- Game variants ----

fn edit_variants(actions: &mut Vec<Action>, e: VariantsEdit) {
    send(actions, SetupAction::Variants(e));
}

/// The Game variants tab's empty form: its one action, a Slayer variant
/// (the list holds the other game types).
pub const NEW_VARIANT: (&str, VariantsEdit) = ("New Slayer variant", VariantsEdit::New(GameType::Slayer));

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

/// What a game type plays like, in the few words a list row shows whole
/// beside its icon in the 220 pt list (under 28 characters).
fn type_note(ty: GameType) -> &'static str {
    match ty {
        GameType::Ctf => "Capture the enemy flag",
        GameType::Slayer => "Score by killing",
        GameType::Oddball => "Score by holding the ball",
        GameType::King => "Score by holding the hill",
        GameType::Juggernaut => "One player versus all",
        GameType::Territories => "Hold the most territories",
        GameType::Assault => "Bomb their base, or defend",
        GameType::Script => "Plays a rules script",
        GameType::Other(_) => "Another engine's game type",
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
    // How the settings were read (no disc, no XBE) bears on the built-in
    // variants: said beside them, wrapped.
    if let Some(note) = app.game_setup.variants.note {
        states::stale_line(ui, note);
    }
    if controls::picker(ui, "Start from a built-in variant", "variants-builtin") {
        edit_variants(actions, VariantsEdit::Picker(Picker::Builtin, true));
    }
    ui.set_item_tooltip("Copy one of the game's own variants, then change it");
    builtin_dialog(ui, app, st, actions);
    theme::section(ui, "Saved");
    let open = app.game_setup.variants.file.clone();
    let files = st.variant_files.get_or_insert_with(|| app.variants_files_typed());
    // A short note under its heading, not a second prompt.
    if files.is_empty() {
        controls::note(ui, "None yet: Save writes the open variant here", None);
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
/// not at hand. With no variant open the form is the page's one prompt,
/// with `new` (its label and edit) the action that starts a variant, or,
/// with none, pointing at the list's own New; the inspector beside it
/// waits quietly.
pub fn variants_form(ui: &Ui, app: &mut App, new: Option<(&str, VariantsEdit)>, actions: &mut Vec<Action>) {
    app.variants_editor();
    if app.game_setup.variants.editor().is_some_and(|e| e.current().is_none()) {
        match new {
            Some((label, edit)) => {
                if states::empty_action(ui, "No game variant is open: start one here or from the list", label) {
                    edit_variants(actions, edit);
                }
            }
            None => states::empty(ui, "No game variant is open: start one with New, or open a saved one"),
        }
        return;
    }
    let script = app.variants_script();
    let drafts = app.game_setup.variants.drafts.clone();
    let mut typed: Option<(variants::record::SettingId, String)> = None;
    let mut commit = false;
    let mut escaped = None;
    variants_fields(ui, app, script, &drafts, &mut typed, &mut commit, &mut escaped, actions);
    // A number being typed is kept as typed, one per setting
    // (`VariantsPage::drafts`), and committed on Enter, Tab or a click
    // elsewhere; Save, Launch and Give to entry commit them first. Text
    // the setting cannot take stays at its field until corrected, or
    // Escape puts back the value.
    if let Some((id, text)) = typed {
        app.game_setup.variants.drafts.insert(id, text);
    }
    if let Some(id) = escaped {
        app.game_setup.variants.drafts.remove(&id);
    }
    if commit {
        edit_variants(actions, VariantsEdit::Commit);
    }
}

#[allow(clippy::too_many_arguments)]
fn variants_fields(
    ui: &Ui,
    app: &App,
    script: Option<(String, Option<String>)>,
    drafts: &std::collections::BTreeMap<variants::record::SettingId, String>,
    typed: &mut Option<(variants::record::SettingId, String)>,
    commit: &mut bool,
    escaped: &mut Option<variants::record::SettingId>,
    actions: &mut Vec<Action>,
) {
    let Some(e) = app.game_setup.variants.editor() else { return };
    let Some(v) = e.current() else { return };
    theme::section(ui, "Name");
    let mut name = v.name();
    let what = script.as_ref().map_or_else(|| v.game_type().label(), |(what, _)| what.clone());
    controls::action_group(ui, |row| {
        let edited = row.item(280.0, |ui| {
            ui.set_next_item_width(280.0);
            ui.input_text("##variant-name", &mut name).build()
        });
        if edited && name != v.name() {
            edit_variants(actions, VariantsEdit::Name(name.clone()));
        }
        let width = row.ui().calc_text_size(&what)[0];
        row.item(width, |ui| controls::readout(ui, &what, None));
        if let Some((_, Some(starter))) = &script {
            if row.ghost("Open script", "variants-open-script") {
                send(actions, SetupAction::OpenScript(starter.clone()));
            }
            row.ui().set_item_tooltip("Show the script in the Rules editor");
        }
    });
    let label_w = 230.0;
    // Settings no source names (the built-in model's `Setting <n>`) are
    // kept apart, under Advanced, with what each one holds.
    let mut unnamed = Vec::new();
    for page in e.schema().pages_for(v.game_type()) {
        let shown: Vec<_> = page
            .settings
            .iter()
            .filter(|id| {
                let named = e.schema().settings.get(*id).is_some_and(|d| !game_variants::unidentified(**id, &d.title));
                if !named {
                    unnamed.push(**id);
                }
                named
            })
            .collect();
        if shown.is_empty() {
            continue;
        }
        theme::section(ui, &page.title);
        for id in shown {
            variant_setting(ui, e, v, *id, label_w, drafts, typed, commit, escaped, actions);
        }
    }
    unnamed.retain(|id| v.get(*id).is_some());
    if !unnamed.is_empty() {
        theme::section(ui, "Advanced");
        if theme::fold_count(ui, "Unidentified settings##variant-unnamed", unnamed.len(), false) {
            ui.text_wrapped(
                "No source names these yet: the record stores them, so they are kept as numbers. \
                 Each field says the values it holds; a name needs the disc's setting definitions.",
            );
            for id in unnamed {
                variant_setting(ui, e, v, id, label_w, drafts, typed, commit, escaped, actions);
            }
        }
    }
}

/// One setting's row of the form: its title, then a switch, a menu of the
/// values the game offers, or a number field that keeps its typed text
/// (`VariantsPage::drafts`), says the values it holds and, while the text
/// is not one of them, why, beside the field.
#[allow(clippy::too_many_arguments)]
fn variant_setting(
    ui: &Ui,
    e: &variants::VariantEditor,
    v: &variants::GameVariant,
    id: variants::record::SettingId,
    label_w: f32,
    drafts: &std::collections::BTreeMap<variants::record::SettingId, String>,
    typed: &mut Option<(variants::record::SettingId, String)>,
    commit: &mut bool,
    escaped: &mut Option<variants::record::SettingId>,
    actions: &mut Vec<Action>,
) {
    let id = &id;
    let (Some(def), Some(value)) = (e.schema().settings.get(id), v.get(*id)) else { return };
    ui.align_text_to_frame_padding();
    ui.text(&def.title);
    ui.same_line_with_pos(label_w);
    let key = format!("variant-set-{}", id.0);
    let choices: Vec<(i32, String)> = def.choices.iter().map(|c| (c.value, c.label.to_string())).collect();
    if choices.is_empty() {
        let held = drafts.get(id).map(String::as_str);
        let mut text = held.map_or_else(|| value.to_string(), str::to_owned);
        ui.set_next_item_width(120.0);
        if ui.input_text(format!("##{key}"), &mut text).build() {
            *typed = Some((*id, text.clone()));
        }
        // Escape puts back the value it was typed over, and drops
        // the held text; Enter, Tab or a click elsewhere commits.
        if ui.is_item_deactivated() && ui.is_key_pressed(dear_imgui_rs::Key::Escape) {
            *escaped = Some(*id);
        } else if ui.is_item_deactivated_after_edit() {
            *commit = true;
        }
        if !def.help.is_empty() {
            ui.set_item_tooltip(controls::tooltip(&def.help));
        }
        ui.same_line();
        match held.and_then(|t| game_variants::draft_problem(*id, t)) {
            Some(why) => ui.text_colored(theme::ERROR, format!("{why}: Save waits for a correction, Escape puts back {value}")),
            None => ui.text_disabled(game_variants::bounds_text(*id)),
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
            if controls::option_row(ui, format!("{}##{key}-{}", c.label, c.value), c.value == value) {
                edit_variants(actions, VariantsEdit::Set { id: *id, value: c.value });
            }
        }
    }
}

/// Whether a game variant is open: the inspector has something to show
/// only then, and gives its rail to the form until one is.
pub fn variant_open(app: &mut App) -> bool {
    app.variants_editor().current().is_some()
}

/// The page's dialogs (replace a changed variant, confirm overwriting
/// another variant's file, pick a playlist entry),
/// drawn by the inspector, or by the form while the inspector is away.
pub fn variants_dialogs(ui: &Ui, app: &mut App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    app.variants_editor();
    variant_replace_dialog(ui, app, actions);
    variant_overwrite_dialog(ui, st, actions);
    entry_dialog(ui, app, st, actions);
}

/// Save, the edit history, what the game would reject, and where the
/// variant is used: Launch on the open level, or a playlist entry picked
/// from the open playlist file.
pub fn variants_inspector(ui: &Ui, app: &mut App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    variants_dialogs(ui, app, st, actions);
    let entries = app.variants_entries();
    let dest = app.variants_destination();
    // The entry picked, by its key, wherever moves have put it; another
    // file open, or the entry gone, ask for a fresh pick.
    let picked = app.variants_target();
    let target_label = app.variants_target_label();
    let playlist_file = app.hoppers.path().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
    let page = &app.game_setup.variants;
    let Some(e) = page.editor().filter(|e| e.current().is_some()) else {
        // The form beside it asks for the variant.
        states::draw(ui, &crate::app::panel_state::State::empty("No game variant is open").quiet(), false);
        return;
    };
    // A number typed and not yet committed is a change too: Revert drops it.
    let changed = page.dirty();
    // A different variant under the name: Save keeps it and writes a copy,
    // and says so on the button.
    let save = dest.as_ref().map_or("Save", |d| d.save_label());
    controls::action_group(ui, |row| {
        if row.button(&format!("{} {save}###variants-save", icon::SAVE), ButtonKind::Primary) {
            send(actions, SetupAction::Save(Saved::Variants));
            st.variant_files = None;
            st.type_variants = None;
        }
        row.ui().set_item_tooltip("Write it to the game's game-variants folder: Custom Games and Launch read it there");
        if changed {
            unsaved(row);
        }
    });
    // Where Save writes, and what it keeps: a different variant saved
    // under the same file is never overwritten unless Replace is chosen.
    let file_of = |p: &std::path::Path| p.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    match &dest {
        Ok(d) => match d.copy_words() {
            Some([warning, copy, replace]) => {
                // Wrapped, each file on its own line: the warning, what
                // Save a copy writes, and what Replace would overwrite.
                controls::note(ui, &warning, Some(theme::WARN));
                controls::note(ui, &copy, None);
                if controls::action(ui, &replace, "variants-replace-file") {
                    st.replace_confirm = Some(d.named.clone());
                }
                ui.set_item_tooltip(format!("Asks first: overwrites {} with this variant", d.named.display()));
            }
            None => controls::readout(ui, &format!("Saves to {}", file_of(d.saves_to())), None),
        },
        Err(why) => ui.text_disabled(why),
    }
    controls::action_group(ui, |row| {
        if row.action_off("Undo", "variants-undo", (!e.can_undo()).then_some("Nothing to undo")) {
            edit_variants(actions, VariantsEdit::Undo);
        }
        if row.action_off("Redo", "variants-redo", (!e.can_redo()).then_some("Nothing to redo")) {
            edit_variants(actions, VariantsEdit::Redo);
        }
        if row.action_off("Revert", "variants-revert", (!changed).then_some("No changes since it was opened or saved")) {
            edit_variants(actions, VariantsEdit::Revert);
        }
        if row.ghost("Close", "variants-close") {
            edit_variants(actions, VariantsEdit::Close);
        }
    });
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
        st.type_variants = None;
    }
    match &playlist_file {
        Some(file) => ui.text_disabled(&format!("Give it to an entry of {file}")),
        None => ui.text_disabled("Give it to an entry of the open playlist file"),
    }
    let target = target_label.map(|label| match &playlist_file {
        Some(file) => format!("{label} \u{b7} {file}"),
        None => label,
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
        && let Some((p, n)) = picked
    {
        send(actions, SetupAction::UseVariant { playlist: p, entry: n });
    }
}

const VARIANT_OVERWRITE_POPUP: &str = "Replace a saved variant###variants-overwrite";

/// The confirmation **Replace <file>...** asks before it overwrites a
/// different variant's file: the exact file, and the one way to do it.
/// Closing it is Cancel.
fn variant_overwrite_dialog(ui: &Ui, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    let mut want = st.replace_confirm.is_some();
    if !want && !ui.is_popup_open(VARIANT_OVERWRITE_POPUP) {
        return;
    }
    let file = st.replace_confirm.clone().unwrap_or_default();
    let mut answer = None;
    controls::dialog(ui, VARIANT_OVERWRITE_POPUP, &mut want, [380.0, 150.0], [560.0, 280.0], || {
        ui.text_wrapped(format!("Overwrite {}?", file.display()));
        ui.text_wrapped("The variant saved there is replaced by this one; it cannot be brought back.");
        ui.spacing();
        controls::action_group(ui, |row| {
            if row.button("Replace###variants-overwrite-yes", ButtonKind::Danger) {
                answer = Some(true);
            }
            if row.button("Cancel###variants-overwrite-no", ButtonKind::Secondary) {
                answer = Some(false);
            }
        });
        answer.is_some()
    });
    if answer == Some(true) {
        send(actions, SetupAction::ReplaceVariant);
        st.variant_files = None;
        st.type_variants = None;
    }
    if answer.is_some() || !want {
        st.replace_confirm = None;
    }
}

const VARIANT_REPLACE_POPUP: &str = "Unsaved game variant###variants-replace";

/// The question an edit that would replace or close a changed variant
/// waits on (`VariantsPage::pending`): Save, Discard or Cancel. Closing
/// it is Cancel.
fn variant_replace_dialog(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let mut want = app.game_setup.variants.pending.is_some();
    if !want && !ui.is_popup_open(VARIANT_REPLACE_POPUP) {
        return;
    }
    let name = app.game_setup.variants.editor().and_then(|e| e.current()).map(|v| v.name()).unwrap_or_default();
    let mut answer = None;
    controls::dialog(ui, VARIANT_REPLACE_POPUP, &mut want, [380.0, 140.0], [540.0, 260.0], || {
        ui.text_wrapped(format!("{name} has unsaved changes. Save them before it is replaced or closed?"));
        ui.spacing();
        controls::action_group(ui, |row| {
            if row.button("Save###variants-replace-save", ButtonKind::Primary) {
                answer = Some(Resolve::Save);
            }
            if row.button("Discard###variants-replace-discard", ButtonKind::Danger) {
                answer = Some(Resolve::Discard);
            }
            if row.button("Cancel###variants-replace-cancel", ButtonKind::Secondary) {
                answer = Some(Resolve::Cancel);
            }
        });
        answer.is_some()
    });
    if answer.is_none() && !want && app.game_setup.variants.pending.is_some() {
        answer = Some(Resolve::Cancel);
    }
    if let Some(answer) = answer {
        edit_variants(actions, VariantsEdit::Resolve(answer));
    }
}

/// The game type page's Variants lens (docs/apps/studio/game-setup.md,
/// "Game type page"): the saved variants of this game type with a new
/// one of it, the open variant's form, and its Save, which writes the
/// variant alone.
pub fn variants_lens(ui: &Ui, app: &mut App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    app.variants_editor();
    let info = app.game_type_info();
    if st.type_variants.as_ref().is_none_or(|(key, _)| *key != info.key) {
        let list = app.game_type_variants();
        st.type_variants = Some((info.key.clone(), list));
    }
    let avail = ui.content_region_avail();
    let spacing = ui.clone_style().item_spacing()[0];
    let list_w = (avail[0] * 0.26).clamp(200.0, 320.0);
    let side_w = (avail[0] * 0.3).clamp(240.0, 380.0);
    let form_w = (avail[0] - list_w - side_w - 2.0 * spacing).max(160.0);
    let open = app.game_setup.variants.file.clone();
    theme::inset_pane(ui, "##type-variants-list", [list_w, 0.0], || {
        let width = ui.content_region_avail()[0];
        theme::section(ui, "New");
        let (label, edit) = match info.retail {
            Some(ty) => (format!("New {} variant", ty.label()), VariantsEdit::New(ty)),
            None => (format!("New variant of {}", info.title), VariantsEdit::FromScript),
        };
        if controls::action(ui, &label, "type-variant-new") {
            edit_variants(actions, edit);
        }
        ui.set_item_tooltip("A variant of this game type with every setting at its default");
        theme::section(ui, "Saved");
        let list = st.type_variants.as_ref().map(|(_, l)| l.as_slice()).unwrap_or_default();
        if list.is_empty() {
            states::empty(ui, "None saved for this game type yet");
        }
        for v in list {
            let file = v.path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let item = controls::MenuItem::new((), format!("type-variant-{}", v.path.display()), type_icon(v.game_type), v.name.clone(), file)
                .current(open.as_ref() == Some(&v.path));
            if controls::rich_row(ui, &item, width) {
                edit_variants(actions, VariantsEdit::File(v.path.clone()));
            }
        }
    });
    ui.same_line();
    // A variant of another game type stays open but is not this page's to
    // edit, save or use: the form says whose it is and how to get back.
    if let Some(other) = app.variants_elsewhere() {
        theme::inset_pane(ui, "##type-variants-form", [form_w, 0.0], || {
            states::empty(
                ui,
                &format!(
                    "The open game variant, {}, plays {}. Its unsaved edits stay with it. Go back to {} to edit or save it, or start a new {} variant here.",
                    other.name, other.plays, other.plays, info.title
                ),
            );
            if let Some(home) = &other.home
                && controls::action(ui, &format!("Back to {}", other.plays), "type-variants-home")
            {
                send(actions, SetupAction::OpenGameType(home.clone()));
            }
        });
        ui.same_line();
        theme::inset_pane(ui, "##type-variants-inspector", [0.0, 0.0], || {
            states::empty(ui, &format!("Save and Use it act on a {} variant here", info.title));
        });
        return;
    }
    // The list's New is the lens's one action: the form points at it.
    theme::inset_pane(ui, "##type-variants-form", [form_w, 0.0], || variants_form(ui, app, None, actions));
    ui.same_line();
    theme::inset_pane(ui, "##type-variants-inspector", [0.0, 0.0], || variants_inspector(ui, app, st, actions));
}

/// The game type page's Map setup lens: the open map's Firefight or Siege
/// editor for those two game types, with its own Save; for the others,
/// why there is none.
pub fn map_setup_lens(ui: &Ui, app: &mut App, st: &mut GameSetupUi, actions: &mut Vec<Action>) {
    let info = app.game_type_info();
    let Some(mode) = info.map_mode else {
        states::empty(
            ui,
            &format!(
                "{} has no map setup of its own: only Firefight and Siege place their marks on a map. Other game types play on the map's own spawns and objectives, which Forge edits.",
                info.title
            ),
        );
        return;
    };
    ui.text_wrapped(mode.authors());
    if controls::ghost(ui, "Show on the map", "type-map-setup-show") {
        send(actions, SetupAction::OpenMode(mode));
    }
    ui.set_item_tooltip("Open this editor in the Map home, with its overlay in the viewport");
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
