//! Game setup's pages (docs/apps/studio/game-setup.md): the Skulls and
//! Campaigns tabs on the Engine bench, each a page of its own. What
//! Firefight and Siege ask of a level is `ui::screens::world::mode`, game
//! content and the Presets lens are `ui::screens::game_content` and
//! `ui::game_presets`. Every control sends an [`Action::GameSetup`]; the
//! agent API's `skulls.*` and `campaign.*` make the same edits.
use dear_imgui_rs::Ui;
use serde_json::json;

use crate::app::game_setup::campaign::{self as camp, CampaignEdit, LevelState, Pickable};
use crate::app::game_setup::skulls::{self as sk, Card, Listed, SkullsEdit, cards};
use crate::app::game_setup::{Resolve, SaveAs, Saved, SetupAction};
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
/// target it saves to Unsorted. The unsaved note is the heading's
/// ([`page_heading`]).
fn save_row(row: &mut controls::ActionGroup, app: &App, id: &str, refusal: Option<String>, what: Saved, actions: &mut Vec<Action>) -> bool {
    let why = refusal;
    let tip = if app.edit_target().is_none() { "Save to Unsorted" } else { "Save to the edit target" };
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
/// hover.
fn save_reason(ui: &Ui, why: Option<&str>) {
    if let Some(why) = why {
        let mut text = why.to_owned();
        if let Some(c) = text.get(..1).map(str::to_uppercase) {
            text.replace_range(..1, &c);
        }
        controls::note(ui, &format!("{} {text}", icon::ALERT), Some(theme::WARN));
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

/// Where Save writes (the edit target, else Unsorted), under the Save row. When a
/// different set or campaign is saved there, Save is off and the choice
/// is here: a copy under a free name beside it, or Replace, which names
/// the one it overwrites.
fn save_place(ui: &Ui, id: &str, what: Saved, place: Option<(&str, &str, Option<&str>, Option<&str>)>, actions: &mut Vec<Action>) -> bool {
    let Some((package, path, taken, copy)) = place else { return false };
    let package = crate::app::patch_store::package_label(package);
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
    let target = Some(app.patch_package(None));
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
    save_reason(ui, own.as_deref());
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
    theme::paint_card_face(&dl, [x, y], [x + size[0], y + size[1]], theme::Face::Raised, theme::Press { selected: false, hovered, held });
    if card.on {
        dl.add_rect([x, y], [x + size[0], y + size[1]], [theme::ACCENT[0], theme::ACCENT[1], theme::ACCENT[2], 0.16]).rounding(theme::CONTAINER_R).filled(true).build();
        dl.add_rect([x + 0.5, y + 0.5], [x + size[0] - 0.5, y + size[1] - 0.5], theme::ACCENT).rounding(theme::CONTAINER_R).thickness(1.0).build();
    }
    if selected {
        dl.add_rect([x + 1.0, y + 1.0], [x + size[0] - 1.0, y + size[1] - 1.0], theme::TEXT)
            .rounding(theme::CONTAINER_R)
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
    let target = Some(app.patch_package(None));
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
    save_reason(ui, own.as_deref());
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
    // The button says what it does: Open level, or Start mission, which
    // sends the settings below.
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
        let label = if open { "Start mission" } else { "Open level" };
        if row.primary_action_off(&format!("{} {label}", icon::PLAY), "mission-play", why.as_deref()) {
            send(actions, SetupAction::PlayMission(i));
        }
        let does = if open { "Start the editor's game on this mission" } else { "Open this mission's level; then this starts the editor's game on it" };
        if why.is_none() {
            row.ui().set_item_tooltip(controls::tooltip(&format!("{does}. {}", camp::MISSION_SETTINGS_SENT)));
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
