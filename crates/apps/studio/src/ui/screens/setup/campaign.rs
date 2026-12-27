//! The Campaigns page: the open campaign's missions in the middle
//! ([`missions`]), and at the right its name and what the mission picked is
//! played on.

use std::path::PathBuf;

use content::campaign_list::{CampaignManifest, DIFFICULTIES, LevelInfo, MAX_LEVELS};
use content::skull_set::SkullSet;
use dear_imgui_rs::{FocusedFlags, Key, PopupQueryFlags, Ui};
use serde_json::{Value, json};

use super::missions::{self, Missions, Source};
use super::{Destination, Kept, Question, many, none_saved, property, saved_row, saves, send};
use crate::app::game_setup::campaign::{CampaignEdit, LevelState, MISSION_SETTINGS_SENT, Pickable, mission_state};
use crate::app::game_setup::skulls::cards;
use crate::app::game_setup::{Saved, SetupAction};
use crate::app::shell::Page;
use crate::app::{App, Doc};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Change, Combo, Number, TextField};
use crate::ui::kit::form::{Property, RowHit};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::touch::{Touch, scroll};
use crate::ui::screens::parts::{button, fact, opens, says, words_in};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const PICK_ONE: &str = "Pick a mission first";
/// What a setting that is not set is.
const PLAYERS: &str = "The player's choice";
const LEVELS_OWN: &str = "The level's own";
/// The furthest starting location a mission can name here.
const LAST_START: f32 = 15.0;

/// What the levels are read from: the sources opened by hand, the content
/// scan (a new scan is a new `Found`, so its address keys it), and whether
/// an import is running.
type ReadFor = (Option<PathBuf>, Option<PathBuf>, usize, bool);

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
    levels: Option<(ReadFor, Vec<Pickable>)>,
    missions: Missions,
    /// The list of levels to add was asked for outside the bar, and what is
    /// typed in its search.
    add: bool,
    find: String,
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
        let (target, written) = (app.patch_package(None), app.game_setup.written);
        self.saved.fit(format!("{target}|{written}"), || app.campaigns());
        let e = &app.game_setup.campaign;
        self.place.fit(format!("{target}|{written}|{}|{:?}", e.info.key, e.source), || {
            let at = app.campaign_destination(&target);
            Destination { package: at.package, path: at.path, taken: at.taken.zip(at.copy) }
        });
        let from: ReadFor = (
            app.source().map(|s| s.path().to_path_buf()),
            app.halo1_source().map(|s| s.path().to_path_buf()),
            app.content().map_or(0, |f| std::ptr::from_ref(f) as usize),
            app.content_progress().is_some(),
        );
        if self.levels.as_ref().is_none_or(|(read, _)| *read != from) {
            self.levels = Some((from, app.campaign_levels()));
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
        }
    }

    /// The campaign: its name, its folder, and where Save writes it.
    fn campaign(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let e = &cx.app.game_setup.campaign;
        let (info, wrong, count) = (e.info.clone(), e.refusal(), e.missions.len());
        if !opens(ui, "campaign-about", "Campaign", &many(count, "mission"), &mut self.open[0]) {
            return;
        }
        let fields = [
            ("name", "campaign-name", Tip::new("Name", "What the game's campaign list calls it"), "My campaign", &info.name),
            ("key", "campaign-key", Tip::new("Folder", "Its folder in the package, under campaigns"), "my_campaign", &info.key),
        ];
        for (field, id, tip, hint, now) in fields {
            let mut text = now.clone();
            let mut typed = false;
            property(id, tip).show(ui, |w, _| typed = TextField::new(id, tip, hint, w).show(ui, &mut text));
            if typed {
                self.writing = true;
                edit(cx, CampaignEdit::Info(json!({ field: text })));
            }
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
        fact(ui, "mission-map", "Map", "The level's file, without its ending", &m.map);
        let state = mission_state(self.levels(), m);
        let why = state.why();
        if let Some(why) = &why {
            says(ui, Level::Warning, &format!("{why}."));
        }
        play_button(cx, n, &m.map, why.as_deref());
        let from = match state {
            LevelState::NeedsImport => Some(Source::Games),
            LevelState::Missing => Some(Source::Disc),
            // Importing ends on its own, and there is nothing to do for a
            // source that can't be opened.
            LevelState::Ready | LevelState::Importing | LevelState::Unsupported(_) => None,
        };
        if let Some(from) = from {
            let (_, words, _, does, icon) = from.says();
            if button(ui, Button::new("mission-source", words, does).icon(icon).off(from.off(cx.studio.dialogs))) {
                from.go(cx);
            }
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

        if let Some(skulls) = skulls(ui, &m.skulls) {
            set(cx, n, "skulls", if skulls.is_empty() { Value::Null } else { json!(skulls) });
        }
    }

    /// Where the mission starts and ends.
    fn ends(&mut self, cx: &mut Cx<'_, '_>, n: usize, m: &LevelInfo) {
        let ui = cx.ui;
        if !opens(ui, "campaign-ends", "Start and end", "", &mut self.open[2]) {
            return;
        }
        let tip = Tip::new("Starts at", "The starting location the first player begins at, by its number in the level").note("0 to 15");
        let mut start = m.start.unwrap_or(0) as f32;
        let mut moved = false;
        let reset = setting(ui, "mission-start", tip, m.start.is_some(), LEVELS_OWN, |w, _| {
            moved = Number::new("mission-start", tip, w).step(1.0, 0).ends([0.0, LAST_START]).show(ui, &mut start);
        });
        if reset || moved {
            self.writing |= moved;
            set(cx, n, "start", if reset { Value::Null } else { json!(start.round() as u32) });
        }
        let tip = Tip::new("Ends in", "The trigger volume that ends the mission when a player walks into it, by its name in the level");
        let mut end = m.end.clone().unwrap_or_default();
        let mut typed = false;
        let reset = setting(ui, "mission-end", tip, m.end.is_some(), LEVELS_OWN, |w, _| {
            typed = TextField::new("mission-end", tip, LEVELS_OWN, w).show(ui, &mut end);
        });
        if reset || typed {
            self.writing |= typed;
            set(cx, n, "end", if reset || end.is_empty() { Value::Null } else { json!(end) });
        }
    }

    fn saved_list(&self, cx: &mut Cx<'_, '_>) {
        let source = cx.app.game_setup.campaign.source.clone();
        let mut open = None;
        scroll(cx.ui, "##campaigns-saved", cx.room, || {
            let list = self.saved.get().map(Vec::as_slice).unwrap_or_default();
            if list.is_empty() {
                none_saved(cx.ui);
            }
            for (n, (package, path, m)) in list.iter().enumerate() {
                let on = source.as_ref().is_some_and(|(p, r)| p == package && r == path);
                let count = many(m.levels.len(), "mission");
                if saved_row(cx, &format!("campaign-{n}"), &m.campaign.name, &count, (package.as_str(), path.as_str()), on) {
                    open = Some(SetupAction::OpenCampaign { package: package.clone(), path: path.clone() });
                }
            }
        });
        if let Some(open) = open {
            send(cx, open);
        }
    }
}

/// What the button that opens a mission's level, or starts it once it is
/// open, says and does.
fn play_words(app: &App, map: &str) -> (&'static str, String) {
    if app.campaign_mission_open(map) {
        ("Start the mission", format!("Starts this editor's game on it. {MISSION_SETTINGS_SENT}"))
    } else {
        ("Open its level", "Opens the level it is played in. Then this starts the mission".to_owned())
    }
}

fn play_button(cx: &mut Cx<'_, '_>, n: usize, map: &str, why: Option<&str>) {
    let (words, does) = play_words(cx.app, map);
    if button(cx.ui, Button::new("mission-play", words, &does).icon(Icon::Play).tone(Tone::Primary).off(why)) {
        send(cx, SetupAction::PlayMission(n));
    }
}

/// The skulls a mission turns on: how many in the field, all of them in its
/// list, which stays open, and their names under it. The ones to turn on
/// after a press.
fn skulls(ui: &Ui, on: &[String]) -> Option<Vec<String>> {
    let all = cards(&SkullSet::new(""));
    let has = |key: &str| on.iter().any(|s| s == key);
    let tip = Tip::new("Skulls", "The skulls that are on in the mission, with the ones the player has on");
    let shown = if on.is_empty() { "None".to_owned() } else { format!("{} on", on.len()) };
    let mut flip = None;
    let reset = setting(ui, "mission-skulls", tip, !on.is_empty(), "None", |w, _| {
        Combo::new("mission-skulls", tip, &shown, w).list(ui, || {
            for (gold, words) in [(true, "Gold, harder"), (false, "Silver, for fun")] {
                menu::group(ui, words);
                for skull in all.iter().filter(|c| c.gold == gold) {
                    if MenuRow::new(&format!("mission-skull-{}", skull.key), skull.name).does(skull.effect).check(has(skull.key)).show(ui) {
                        flip = Some(skull.key);
                    }
                }
            }
        });
    });
    let names: Vec<&str> = all.iter().filter(|c| has(c.key)).map(|c| c.name).collect();
    if !names.is_empty() {
        words_in(ui, &names.join(", "));
    }
    if reset {
        return Some(Vec::new());
    }
    // In the order the game has them.
    flip.map(|key| all.iter().filter(|c| has(c.key) != (c.key == key)).map(|c| c.key.to_owned()).collect())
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
            return;
        }
        let Self { missions, levels, .. } = self;
        let levels = levels.as_ref().map(|(_, l)| l.as_slice()).unwrap_or_default();
        scroll(cx.ui, "##campaign-missions", cx.room, || missions.draw(cx, levels));
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("saved", "Campaigns", Icon::List, Place::Left), Pane::new("about", "Properties", Icon::Settings, Place::Right)]
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "saved" => self.saved_list(cx),
            "about" => scroll(cx.ui, "##campaign-properties", cx.room, || {
                self.campaign(cx);
                let e = &cx.app.game_setup.campaign;
                let picked = e.selected.and_then(|n| Some((n, e.missions.get(n)?.clone())));
                if let Some((n, m)) = picked {
                    self.mission(cx, n, &m);
                    self.ends(cx, n, &m);
                }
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
        let add = Tool::new("campaign-add", Icon::Add, "Add a mission", "Adds a level of Halo 1, 2 or 3 after the last one").key(Bound::Panel("Add a mission"));
        let clicked = add.more().off(full).show(ui);
        if clicked || (std::mem::take(&mut self.add) && full.is_none()) {
            menu::open_below(ui, missions::ADD, false);
        }
        let Self { levels, find, .. } = self;
        missions::add_list(cx, levels.as_ref().map(|(_, l)| l.as_slice()).unwrap_or_default(), find);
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
        let undo = Tool::new("campaign-undo-remove", Icon::Undo, "Put it back", &back);
        if undo.off(removed.is_none().then_some("No mission was taken out")).show(ui) {
            edit(cx, CampaignEdit::UndoRemove);
        }
    }

    fn status(&self, app: &App) -> Status {
        let e = &app.game_setup.campaign;
        let hint = match (e.missions.is_empty(), e.selected) {
            (true, _) => "Add a mission, or press N",
            (_, None) => "Pick a mission to change what it is played on, or press N to add one",
            (_, Some(_)) => "Drag a mission to another place in the order. Delete takes it out",
        };
        let mut cells = vec![Cell { id: "missions", words: many(e.missions.len(), "mission"), does: "The missions of the campaign", acts: false }];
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
