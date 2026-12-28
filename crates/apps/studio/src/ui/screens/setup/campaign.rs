//! The Campaigns page: the open campaign's missions in the middle
//! ([`missions`]), and at the right its name and what the mission picked is
//! played on.

use content::campaign_list::{CampaignManifest, DIFFICULTIES, LevelInfo, MAX_LEVELS};
use content::skull_set::SkullSet;
use dear_imgui_rs::{FocusedFlags, Key, PopupQueryFlags, Ui};
use serde_json::{Value, json};

use super::missions::{self, Missions, Source};
use super::{Destination, Kept, Question, many, none_saved, packages_read, property, saved_row, saves, send};
use crate::app::game_setup::campaign::{CampaignEdit, LevelState, MISSION_SETTINGS_SENT, Pickable, mission_state};
use crate::app::game_setup::skulls::cards;
use crate::app::game_setup::{LevelsFrom, Saved, SetupAction};
use crate::app::shell::Page;
use crate::app::{App, Doc};
use crate::ui::kit::{bar, card, field, row::Row, skull_art::Art, tokens::{size, space}};
use crate::app::game_setup::skulls::Listed;
use crate::app::Action;
use scenario_edit::BlockKind;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Change, Combo, Number, TextField};
use crate::ui::kit::form::{Property, RowHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len};
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::touch::{Touch, still};
use crate::ui::screens::parts::{button, fact, opens, says};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const PICK_ONE: &str = "Pick a mission first";
/// What a setting that is not set is.
const PLAYERS: &str = "The player's choice";
const LEVELS_OWN: &str = "Level default";
/// The furthest starting location a mission can name here.
const LAST_START: u16 = 15;

fn edit(cx: &mut Cx<'_, '_>, edit: CampaignEdit) {
    send(cx, SetupAction::Campaign(edit));
}

/// Gives mission `n` a setting; `Null` takes it away.
fn set(cx: &mut Cx<'_, '_>, n: usize, field: &str, to: Value) {
    edit(cx, CampaignEdit::Set { index: n, set: json!({ field: to }) });
}

pub(in crate::ui) struct Campaigns {
    saved: Kept<Vec<(String, String, CampaignManifest)>>,
    place: Kept<Destination>,
    levels: Option<(LevelsFrom, Vec<Pickable>)>,
    missions: Missions,
    /// The list of levels to add was asked for outside the bar, and what is
    /// typed in its search.
    add: bool,
    find: String,
    saved_find: String,
    skull_find: String,
    sets: Kept<Vec<Listed>>,
    art: Art,
    /// A field is being written: one undo step until nobody is in it.
    writing: bool,
    /// The bands that are open: the campaign, the mission, its ends.
    open: [bool; 3],
}

impl Default for Campaigns {
    fn default() -> Self {
        Self {
            saved: Kept::default(),
            place: Kept::default(),
            levels: None,
            missions: Missions::default(),
            add: false,
            find: String::new(),
            saved_find: String::new(),
            skull_find: String::new(),
            sets: Kept::default(),
            art: Art::default(),
            writing: false,
            open: [true; 3],
        }
    }
}

/// A setting of a mission: its row, with the mark that says it is set and
/// puts it back to `unset`. Whether it was.
fn setting(ui: &Ui, id: &str, tip: Tip<'_>, set: bool, unset: &str, field: impl FnOnce(f32, &Touch)) -> bool {
    let change = if set { Change::Everywhere } else { Change::None };
    let hit: RowHit = Property { id, tip, change, was: unset, ..Property::default() }.show(ui, field);
    hit.reset
}

impl Campaigns {
    fn levels(&self) -> &[Pickable] {
        self.levels.as_ref().map(|(_, l)| l.as_slice()).unwrap_or_default()
    }

    /// What the page keeps of the packages and the sources, read before it
    /// is drawn.
    fn turn(&mut self, cx: &mut Cx<'_, '_>) {
        if self.writing && !cx.ui.is_any_item_active() {
            self.writing = false;
            cx.app.game_setup.campaign.steps.seal();
        }
        let app = &*cx.app;
        let (target, written) = (app.patch_package(None), packages_read(app));
        self.sets.fit(format!("{target}|{written}"), || app.skull_sets());
        self.saved.fit(format!("{target}|{written}"), || app.campaigns());
        let e = &app.game_setup.campaign;
        self.place.fit(format!("{target}|{written}|{}|{:?}", e.info.key, e.source), || {
            let at = app.campaign_destination(&target);
            Destination { package: at.package, path: at.path, taken: at.taken.zip(at.copy) }
        });
        let from = cx.app.campaign_levels_from();
        if self.levels.as_ref().is_none_or(|(read, _)| *read != from) {
            self.levels = Some((from, cx.app.campaign_levels()));
        }
    }

    fn question(cx: &mut Cx<'_, '_>) {
        let e = &cx.app.game_setup.campaign;
        let refusal = cx.app.setup_save_refusal(Saved::Campaign);
        let question = Question {
            popup: "Unsaved campaign###campaign-replace",
            id: "campaign-replace",
            name: &e.info.name,
            waiting: e.pending.is_some() && cx.app.edits.picker.is_none(),
            refusal: refusal.as_deref(),
            fix: if e.missions.is_empty() { "Add a mission" } else { "Go back to it" },
        };
        if let Some(answer) = question.ask(cx.ui) {
            send(cx, SetupAction::ResolveCampaign(answer));
        }
    }

    fn keys(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let io = ui.io();
        let ours = ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS);
        if !ours || io.want_text_input() || io.key_super() || io.key_ctrl() || ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP) {
            return;
        }
        let pressed = |key| ui.is_key_pressed_with_repeat(key, false);
        if io.key_alt() {
            for (key, by) in [(Key::UpArrow, -1), (Key::DownArrow, 1)] {
                if ui.is_key_pressed(key) {
                    self.missions.shift(cx, by);
                }
            }
            return;
        }
        if io.key_shift() {
            return;
        }
        if pressed(Key::Delete) || pressed(Key::Backspace) {
            if let Some(n) = cx.app.game_setup.campaign.selected {
                edit(cx, CampaignEdit::Remove(n));
            }
        } else if pressed(Key::N) {
            self.add = true;
            cx.show_pane("saved");
        }
    }

    /// The campaign's folder, and where Save writes it.
    fn campaign(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let e = &cx.app.game_setup.campaign;
        let (mut text, wrong) = (e.info.key.clone(), e.refusal());
        if !opens(ui, "campaign-about", "Campaign folder", "", &mut self.open[0]) {
            return;
        }
        let id = "campaign-key";
        let tip = Tip::new("Folder", "Its folder in the package, under campaigns");
        let mut typed = false;
        property(id, tip).show(ui, |w, _| typed = TextField::new(id, tip, "my_campaign", w).show(ui, &mut text));
        if typed {
            self.writing = true;
            edit(cx, CampaignEdit::Info(json!({ "key": text })));
        }
        saves(cx, "campaign-save", Saved::Campaign, self.place.get(), wrong.as_deref());
    }

    /// The mission picked: its level, whether it opens, and what it is
    /// played on.
    fn mission(&mut self, cx: &mut Cx<'_, '_>, n: usize, m: &LevelInfo) {
        let ui = cx.ui;
        if !opens(ui, "campaign-mission", &m.name, missions::game_name(missions::game_of(m)), &mut self.open[1]) {
            return;
        }
        let state = mission_state(self.levels(), m);
        let why = state.why();
        if let Some(why) = &why {
            says(ui, Level::Warning, &format!("{why}."));
        }
        let tip = Tip::new("Difficulty", "What it is played on, whatever the player picked");
        let options = [PLAYERS, "Easy", "Normal", "Heroic", "Legendary"];
        let on = m.difficulty.as_deref().and_then(|d| DIFFICULTIES.iter().position(|x| *x == d)).map_or(0, |n| n + 1);
        let mut to = None;
        let reset = setting(ui, "mission-difficulty", tip, on != 0, PLAYERS, |w, _| {
            to = Combo::new("mission-difficulty", tip, options[on], w).choose(ui, &options, on);
        });
        if let Some(to) = to.or(reset.then_some(0)) {
            set(cx, n, "difficulty", if to == 0 { Value::Null } else { json!(DIFFICULTIES[to - 1]) });
        }

        let tip = Tip::new("Players", "How many can play it together");
        let options = ["Any number", "1", "2 at most", "3 at most", "4 at most"];
        let on = usize::from(m.coop.unwrap_or(0)).min(options.len() - 1);
        let mut to = None;
        let reset = setting(ui, "mission-coop", tip, on != 0, options[0], |w, _| {
            to = Combo::new("mission-coop", tip, options[on], w).choose(ui, &options, on);
        });
        if let Some(to) = to.or(reset.then_some(0)) {
            set(cx, n, "coop", if to == 0 { Value::Null } else { json!(to) });
        }

        fact(ui, "mission-level", "Level", "The map the mission is played in", &m.name);
        play_button(cx, n, &m.map, why.as_deref());
        let from = match state {
            LevelState::NeedsImport => Some(Source::Games),
            LevelState::Missing => Some(Source::Disc),
            LevelState::Ready | LevelState::Importing | LevelState::Unsupported(_) => None,
        };
        if let Some(from) = from {
            let (_, words, _, does, icon) = from.says();
            if button(ui, Button::new("mission-source", words, does).icon(icon).off(from.off(cx.studio.dialogs))) {
                from.go(cx);
            }
        }

        let sets = self.sets.get().map(Vec::as_slice).unwrap_or_default();
        crate::ui::kit::row::group(ui, "Skulls");
        if let Some(skulls) = skulls(cx, &mut self.art, sets, &mut self.skull_find, &m.skulls) {
            set(cx, n, "skulls", if skulls.is_empty() { Value::Null } else { json!(skulls) });
        }
    }

    /// Where the mission starts and ends.
    fn ends(cx: &mut Cx<'_, '_>, n: usize, m: &LevelInfo, open: &mut bool, writing: &mut bool) {
        let ui = cx.ui;
        if !opens(ui, "campaign-ends", "Start and end", "", open) {
            return;
        }
        let tip = Tip::new("Start location", "The starting location the first player begins at, by its number in the level").note("0 to 15");
        let mut start = m.start.unwrap_or(0) as f32;
        let mut moved = false;
        let reset = setting(ui, "mission-start", tip, m.start.is_some(), LEVELS_OWN, |w, _| {
            moved = Number::new("mission-start", tip, w).step(1.0, 0).ends([0.0, f32::from(LAST_START)]).show(ui, &mut start);
        });
        if reset || moved {
            *writing |= moved;
            set(cx, n, "start", if reset { Value::Null } else { json!(start.round() as u32) });
        }
        let tip = Tip::new("Ends in", "The trigger volume that ends the mission when a player walks into it, by its name in the level");
        let mut end = m.end.clone().unwrap_or_default();
        let mut typed = false;
        let reset = setting(ui, "mission-end", tip, m.end.is_some(), LEVELS_OWN, |w, _| {
            typed = TextField::new("mission-end", tip, LEVELS_OWN, w).show(ui, &mut end);
        });
        if reset || typed {
            *writing |= typed;
            set(cx, n, "end", if reset || end.is_empty() { Value::Null } else { json!(end) });
        }
        if let Some(index) = m.start {
            let kind = BlockKind::StartingLocations;
            let here = missions::game_of(m) == "halo2" && cx.app.session.map_name().is_some_and(|map| map.eq_ignore_ascii_case(&m.map));
            let off = if !here { Some("Open this Halo 2 level first") }
                else if crate::app::game_setup::siege::position(&cx.app.session, kind, index).is_none() {
                    Some("The level has no location at this number")
                } else { None };
            if button(ui, Button::new("mission-locate", "Show start in level", "Selects the starting location and centres the level view on it").tone(Tone::Link).off(off)) {
                cx.actions.extend([Action::Go(crate::app::shell::Dest::Key("world".into())), Action::Select(Some((kind, index as usize))), Action::FocusSelected]);
            }
        }
    }

    fn saved_list(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut page = Dock::new(ui, Area::here(ui, cx.room));
        page.gap(space::EDGE);
        let saved = page.cut(Edge::Top, Len::Part { share: 0.45, least: 0.0, most: size::RIGHT.0 });
        let open = self.saved_entries(cx, saved);
        let Self { levels, find, add, .. } = self;
        missions::add_list(cx, page.rest(), levels.as_ref().map(|(_, l)| l.as_slice()).unwrap_or_default(), find, std::mem::take(add));
        if let Some(open) = open {
            send(cx, open);
        }
    }

    fn saved_entries(&mut self, cx: &mut Cx<'_, '_>, area: Area) -> Option<SetupAction> {
        let ui = cx.ui;
        let source = cx.app.game_setup.campaign.source.clone();
        let mut open = None;
        let mut dock = Dock::new(ui, area);
        dock.gap(space::EDGE);
        dock.top(size::SEARCH, |bar| {
            field::search(ui, "find-campaign", Tip::new("Find a campaign", "Searches saved campaign names"), "Find a campaign", &mut self.saved_find, bar.width());
        });
        let find = self.saved_find.trim().to_lowercase();
        dock.rest().scroll(ui, "##campaigns-saved", |_| {
            let list = self.saved.get().map(Vec::as_slice).unwrap_or_default();
            if list.is_empty() {
                none_saved(ui);
            }
            for (n, (package, path, m)) in list.iter().enumerate() {
                if !m.campaign.name.to_lowercase().contains(&find) {
                    continue;
                }
                let on = source.as_ref().is_some_and(|(p, r)| p == package && r == path);
                let count = many(m.levels.len(), "mission");
                let picture = m.levels.first().and_then(|mission| missions::picture(cx, missions::game_of(mission), &mission.map));
                if saved_row(cx, &format!("campaign-{n}"), &m.campaign.name, &count, (package.as_str(), path.as_str()), on, picture) {
                    open = Some(SetupAction::OpenCampaign { package: package.clone(), path: path.clone() });
                }
            }
        });
        open
    }
}

/// Keep the selected mission's picture beside its settings when they both fit.
fn mission_details(cx: &mut Cx<'_, '_>, n: usize, mission: &LevelInfo, open: &mut bool, writing: &mut bool) {
    let ui = cx.ui;
    let picture = missions::picture(cx, missions::game_of(mission), &mission.map);
    let Some((texture, pixels)) = picture else { return Campaigns::ends(cx, n, mission, open, writing) };
    let room = ui.content_region_avail()[0];
    let wide = size::RIGHT.0.min(room);
    let tall = card::Shot::height(wide);
    let preview = |room: Area| {
        still(ui, "##mission-preview", room.size(), || {
            card::picture::in_well(ui, room.height(), pixels.map(|n| n as f32), texture);
        });
    };
    if room >= wide + size::LABEL_W + size::COMBO_MIN + space::WORD {
        layout::across(ui, [room, tall], &[Len::Is(wide), Len::REST], space::WORD, |n_cell, cell| {
            if n_cell == 0 {
                preview(cell);
            } else {
                Campaigns::ends(cx, n, mission, open, writing);
            }
        });
    } else {
        layout::column(ui, |column| {
            column.band(tall, preview);
            column.put(|_| Campaigns::ends(cx, n, mission, open, writing));
        });
    }
}

/// What the button that opens a mission's level, or starts it once it is
/// open, says and does.
fn play_words(app: &App, map: &str) -> (&'static str, String) {
    if app.campaign_mission_open(map) {
        ("Start the mission", format!("Plays this mission on the chosen device. {MISSION_SETTINGS_SENT}"))
    } else if app.campaign_start_off().is_some() {
        ("Show in editor", "Opens the level it is played in".to_owned())
    } else {
        ("Show in editor", "Opens the level it is played in. Then this starts the mission".to_owned())
    }
}

fn play_button(cx: &mut Cx<'_, '_>, n: usize, map: &str, why: Option<&str>) {
    let (words, does) = play_words(cx.app, map);
    let why = why.or(if cx.app.campaign_mission_open(map) { cx.app.campaign_start_off() } else { None });
    let act = Button::new("mission-play", words, &does).off(why);
    let act = if cx.app.campaign_mission_open(map) { act.icon(Icon::Play).tone(Tone::Primary) } else { act.tone(Tone::Link) };
    if button(cx.ui, act) {
        send(cx, SetupAction::PlayMission(n));
    }
}

/// A saved set is copied by value. Future changes to the set do not
/// change the mission or its history.
fn skulls(cx: &mut Cx<'_, '_>, art: &mut Art, sets: &[Listed], find: &mut String, on: &[String]) -> Option<Vec<String>> {
    let ui = cx.ui;
    let all = cards(&SkullSet::new(""));
    let has = |key: &str| on.iter().any(|s| s == key);
    let tip = Tip::new("Skulls", "These are added to the player's own. Reset clears the mission's selection");
    let mut next = None;
    let reset = setting(ui, "mission-skulls", tip, !on.is_empty(), "None", |w, _| {
        let label = if sets.is_empty() { many(on.len(), "skull") } else { "Choose a set".into() };
        if sets.is_empty() {
            crate::ui::screens::parts::words_in(ui, &label);
        } else {
            Combo::new("mission-skulls", tip, &label, w).list(ui, || {
                for (i, entry) in sets.iter().enumerate() {
                    let does = format!("Copies the skulls from {} in {}", entry.set.name, entry.package);
                    if MenuRow::new(&format!("mission-set-{i}"), &entry.set.name).does(&does).show(ui) {
                        next = Some(entry.set.on.clone());
                    }
                }
            });
        }
    });
    let width = ui.content_region_avail()[0];
    field::search(ui, "mission-skull-find", Tip::new("Find a skull", "Searches skull names and effects"), "Find a skull", find, width);
    let query = find.trim().to_lowercase();
    for skull in &all {
        if !skull.name.to_lowercase().contains(&query) && !skull.effect.to_lowercase().contains(&query) {
            continue;
        }
        let id = format!("mission-skull-{}", skull.key);
        let hit = Row::new(&id, skull.name).list().picture(art.get(cx, skull.index)).does(skull.effect).tick(has(skull.key)).show(ui);
        if hit.clicked || hit.opened {
            next = Some(all.iter().filter(|c| has(c.key) != (c.key == skull.key)).map(|c| c.key.to_owned()).collect());
        }
    }
    if reset { Some(Vec::new()) } else { next }
}

impl Screen for Campaigns {
    fn id(&self) -> &'static str {
        "campaigns"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Doc(Doc::Campaigns)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        self.turn(cx);
        Self::question(cx);
        self.keys(cx);
        let e = &cx.app.game_setup.campaign;
        if e.missions.is_empty() {
            if self.levels().is_empty() {
                return missions::no_levels(cx);
            }
            let act = Some(("Add a mission", "Opens the list of levels a mission can be played in", Bound::Panel("Add a mission")));
            let hint = "A campaign plays levels of Halo 1, 2 and 3 in the order you put them";
            self.add |= feedback::empty_keyed(cx.ui, "campaign-empty", Icon::Flag, "No mission yet", hint, act, cx.room);
            if self.add { cx.show_pane("saved"); }
            return;
        }
        let Self { missions, levels, open, writing, .. } = self;
        let levels = levels.as_ref().map(|(_, l)| l.as_slice()).unwrap_or_default();
        Area::here(cx.ui, cx.room).scroll(cx.ui, "##campaign-missions", |_| {
            missions.draw(cx, levels, |cx, n, mission| {
                mission_details(cx, n, mission, &mut open[2], writing);
            });
        });
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("saved", "Campaigns", Icon::List, Place::Left), Pane::new("about", "Mission", Icon::Settings, Place::Right)]
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "saved" => self.saved_list(cx),
            "about" => Area::here(cx.ui, cx.room).scroll(cx.ui, "##campaign-properties", |_| {
                let e = &cx.app.game_setup.campaign;
                let picked = e.selected.and_then(|n| Some((n, e.missions.get(n)?.clone())));
                if let Some((n, m)) = picked {
                    self.mission(cx, n, &m);
                }
                self.campaign(cx);
            }),
            _ => {}
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if Tool::new("campaign-new", Icon::New, "New", "Starts a campaign with no mission").show(ui) {
            edit(cx, CampaignEdit::New);
        }
        bar::gap(ui);
        let e = &cx.app.game_setup.campaign;
        let (selected, count) = (e.selected.filter(|n| *n < e.missions.len()), e.missions.len());
        let removed = e.removed.last().map(|r| (r.mission.name.clone(), r.at + 1));
        let full = (count >= MAX_LEVELS).then_some(missions::FULL);
        let add = Tool::new("campaign-add", Icon::Add, "Add a mission", missions::ADDS).key(Bound::Panel("Add a mission"));
        if add.off(full).show(ui) {
            self.add = true;
            cx.show_pane("saved");
        }
        bar::next(ui);
        let none = selected.is_none().then_some(PICK_ONE);
        let out = Tool::new("mission-remove", Icon::Remove, "Take out", "Takes the mission out of the campaign").key(Bound::Panel("Take the mission out"));
        if out.off(none).show(ui)
            && let Some(n) = selected
        {
            edit(cx, CampaignEdit::Remove(n));
        }
        bar::next(ui);
        let back =
            removed.as_ref().map_or_else(|| "Puts the mission taken out last back".to_owned(), |(name, at)| format!("Puts {name} back as mission {at}, as it was"));
        let undo = Tool::new("campaign-undo-remove", Icon::Undo, "Put back", &back);
        if undo.off(removed.is_none().then_some("No mission was taken out")).show(ui) {
            edit(cx, CampaignEdit::UndoRemove);
        }
        bar::gap(ui);
        bar::word(ui, "Campaign");
        let tip = Tip::new("Campaign", "What the game's campaign list calls it");
        let mut name = cx.app.game_setup.campaign.info.name.clone();
        let width = ui.content_region_avail()[0].clamp(1.0, size::LIST_SIDE_MIN);
        if bar::centred(ui, size::field(), || TextField::new("campaign-name", tip, "My campaign", width).show(ui, &mut name)) {
            self.writing = true;
            edit(cx, CampaignEdit::Info(json!({ "name": name })));
        }
        bar::next(ui);
        bar::word(ui, &many(count, "mission"));
    }

    fn status(&self, app: &App) -> Status {
        let e = &app.game_setup.campaign;
        let hint = match (e.missions.is_empty(), e.selected) {
            (true, _) => "Add a mission, or press N",
            (_, None) => "Pick a mission to change what it is played on, or press N to add one",
            (_, Some(_)) => "Drag a mission to change its place. Option + Up or Down to move",
        };
        let mut cells = vec![Cell { id: "missions", words: many(e.missions.len(), "mission"), does: "The missions of the campaign", acts: false }];
        if let Some(n) = e.selected {
            cells.push(Cell { id: "mission", words: format!("Mission {} selected", n + 1), does: "The selected mission's position", acts: false });
        }
        if let Some(place) = self.place.get() {
            cells.push(Cell { id: "place", words: place.words(), does: "Where Save writes the campaign", acts: true });
        }
        Status { hint: hint.into(), cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == "place" {
            self.open[0] = true;
            cx.show_pane("about");
        }
    }
}
