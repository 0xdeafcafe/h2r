//! A campaign's missions, in the order they are played: a row each, by its
//! level's picture, dragged to change the order; and the list a mission is
//! added from.

use content::campaign_list::{GAMES, LevelInfo, MAX_LEVELS};
use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};

use super::{many, send};
#[cfg(feature = "native")]
use crate::app::Action;
use crate::app::game_setup::SetupAction;
use crate::app::game_setup::campaign::{CampaignEdit, LevelState, Pickable, mission_state, mission_taken};
#[cfg(feature = "native")]
use crate::app::panel_state::Fix;
#[cfg(feature = "native")]
use crate::app::shell::LinkPage;
use crate::ui::kit::card::{CARD, Card, PICTURE_ROW};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::{end_at, mid, scroll};
use crate::ui::shell::Cx;
#[cfg(not(feature = "native"))]
use crate::web::start::Ask;

/// The list a mission is added from.
pub(super) const ADD: &str = "##campaign-add-list";
pub(super) const FULL: &str = "A campaign holds no more missions";
/// What Add a mission does. The browser has the levels of one disc.
#[cfg(feature = "native")]
pub(super) const ADDS: &str = "Adds a level of Halo 1, 2 or 3 after the last one";
#[cfg(not(feature = "native"))]
pub(super) const ADDS: &str = "Adds a level of your disc after the last one";
const LIST_W: f32 = 360.0;
/// Levels seen at once.
const LEVELS: f32 = 6.5;
const ROWS: &str = "campaign-missions";
/// From one row to the next.
const STEP: f32 = PICTURE_ROW + 2.0;

pub(super) fn game_name(game: &str) -> &'static str {
    match game {
        "halo1" => "Halo 1",
        "halo3" => "Halo 3",
        _ => "Halo 2",
    }
}

/// The game a mission is of.
pub(super) fn game_of(m: &LevelInfo) -> &str {
    m.game.as_deref().unwrap_or("halo2")
}

/// Why a mission's level does not open, in a word or two; none when it
/// does.
pub(super) fn state_word(state: &LevelState) -> Option<&'static str> {
    match state {
        LevelState::Ready => None,
        LevelState::NeedsImport => Some("Needs import"),
        LevelState::Importing => Some("Importing"),
        LevelState::Unsupported(_) => Some("Can't open"),
        LevelState::Missing => Some("Missing"),
    }
}

/// A way to get levels there are none of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Source {
    Disc,
    Folder,
    Games,
}

impl Source {
    #[cfg(feature = "native")]
    const ALL: [Source; 3] = [Source::Disc, Source::Folder, Source::Games];
    /// The browser converts no other game's levels.
    #[cfg(not(feature = "native"))]
    const ALL: [Source; 2] = [Source::Disc, Source::Folder];

    /// Its key, its words, the line under them, what a press does and its
    /// icon.
    pub(super) fn says(self) -> (&'static str, &'static str, &'static str, &'static str, Icon) {
        match self {
            Source::Disc => ("disc", "A disc or a map\u{2026}", "Halo 2's own", "Opens a file dialog for a disc image or a map", Icon::Disc),
            Source::Folder => ("folder", "A folder\u{2026}", "of maps", "Opens a file dialog for a folder of maps", Icon::FolderOpen),
            Source::Games => ("games", "Games", "Halo and Halo 3", "Opens the page that converts the levels of other games", Icon::Download),
        }
    }

    #[cfg(feature = "native")]
    pub(super) fn off(self, dialogs: bool) -> Option<&'static str> {
        (self != Source::Games && !dialogs).then_some(crate::ui::file_dialog::NO_WINDOW)
    }

    /// The page has pickers of its own.
    #[cfg(not(feature = "native"))]
    pub(super) fn off(self, _dialogs: bool) -> Option<&'static str> {
        None
    }

    #[cfg(not(feature = "native"))]
    pub(super) fn go(self, cx: &mut Cx<'_, '_>) {
        cx.app.start.ask(if self == Source::Folder { Ask::Folder } else { Ask::Disc });
    }

    #[cfg(feature = "native")]
    pub(super) fn go(self, cx: &mut Cx<'_, '_>) {
        match self {
            Source::Disc => crate::ui::states::press_fix(Fix::OpenSource),
            Source::Folder => crate::ui::states::press_fix(Fix::OpenFolder),
            Source::Games => cx.actions.push(Action::OpenPage(LinkPage::Games.key().into())),
        }
    }
}

/// The page with no level to add: where levels come from, in as many rows as
/// the page's width needs.
pub(super) fn no_levels(cx: &mut Cx<'_, '_>) {
    const GAP: f32 = space::WORD;
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    let top = (cx.room[1] * 0.35).min(200.0);
    feedback::empty(ui, "campaign-no-levels", Icon::Flag, "No campaign level is here", "Open some, then put them in the order they are played", None, [cx.room[0], top]);
    let along = (((cx.room[0] - GAP) / (CARD[0] + GAP)) as usize).clamp(1, Source::ALL.len());
    let wide = along as f32 * (CARD[0] + GAP) - GAP;
    let left = x + ((cx.room[0] - wide) * 0.5).max(GAP).floor();
    for (n, from) in Source::ALL.into_iter().enumerate() {
        let (row, column) = ((n / along) as f32, (n % along) as f32);
        let (id, words, note, does, icon) = from.says();
        ui.set_cursor_screen_pos([left + column * (CARD[0] + GAP), y + top + row * (CARD[1] + GAP)]);
        let id = format!("campaign-from-{id}");
        let card = Card { id: &id, tip: Tip::new(words, does), note, picture: None, icon, selected: false, off: from.off(cx.studio.dialogs) };
        if card.show(ui).clicked {
            from.go(cx);
        }
    }
    end_at(ui, [x, y + cx.room[1]]);
}

fn picture(cx: &mut Cx<'_, '_>, game: &str, map: &str) -> Option<TextureId> {
    let picture = cx.app.campaign_level_picture(game, map)?;
    cx.studio.map_list.picture(cx.gpu, &format!("mission:{game}:{map}"), &picture)
}

/// The line under a mission's name: its game and what it is played on.
fn plays_on(m: &LevelInfo) -> String {
    let mut parts = vec![game_name(game_of(m)).to_owned()];
    if let Some(d) = &m.difficulty {
        parts.push(super::sentence(d));
    }
    if !m.skulls.is_empty() {
        parts.push(many(m.skulls.len(), "skull"));
    }
    if let Some(n) = m.coop {
        parts.push(if n == 1 { "one player".into() } else { format!("{n} players at most") });
    }
    parts.join(", ")
}

fn edit(cx: &mut Cx<'_, '_>, edit: CampaignEdit) {
    send(cx, SetupAction::Campaign(edit));
}

/// The rows of the missions.
#[derive(Default)]
pub(super) struct Missions {
    /// The map of the one with the keyboard's ring, which is picked as it
    /// comes: a mission keeps it as it moves.
    ringed: Option<String>,
    /// Bring the one picked into view.
    reveal: bool,
}

impl Missions {
    pub(super) fn shift(&mut self, cx: &mut Cx<'_, '_>, by: isize) {
        let e = &cx.app.game_setup.campaign;
        let Some(from) = e.selected else { return };
        if let Some(to) = from.checked_add_signed(by).filter(|to| *to < e.missions.len()) {
            self.reveal = true;
            edit(cx, CampaignEdit::Move { from, to });
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, levels: &[Pickable]) {
        let ui = cx.ui;
        let missions = cx.app.game_setup.campaign.missions.clone();
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0] - 2.0 * space::EDGE;
        let (left, top) = (x + space::EDGE, y + space::EDGE);
        for (n, m) in missions.iter().enumerate() {
            ui.set_cursor_screen_pos([left, top + n as f32 * STEP]);
            self.row(cx, n, m, &mission_state(levels, m), w);
        }
        let foot = top + missions.len() as f32 * STEP;
        let dropped = drag::land_between(ui, [left, top - 1.0], [left + w, foot - 1.0], STEP, |c| match &c.what {
            Cargo::Entry { of, .. } if of == ROWS => Some(Ok("Play it here in the order".into())),
            _ => None,
        });
        if let Some((slot, Carried { what: Cargo::Entry { key, .. }, .. })) = dropped
            && let Ok(from) = key.parse::<usize>()
        {
            // The row leaves its own place first.
            let to = if slot > from { slot - 1 } else { slot };
            if to != from {
                edit(cx, CampaignEdit::Move { from, to });
            }
        }
        drag::scroll_near_edge(ui);
        end_at(ui, [x, foot + space::EDGE]);
    }

    fn row(&mut self, cx: &mut Cx<'_, '_>, n: usize, m: &LevelInfo, state: &LevelState, w: f32) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let id = format!("mission-{}", m.map);
        let name = format!("{}  {}", n + 1, m.name);
        let note = plays_on(m);
        let picture = picture(cx, game_of(m), &m.map);
        let picked = cx.app.game_setup.campaign.selected == Some(n);
        let word = state_word(state);
        let state_w = word.map_or(0.0, |word| feedback::state_width(ui, word) + space::WORD);
        let does = "Pick it to change what it is played on, or drag it to another place in the order";
        let card = Card { id: &id, tip: Tip::new(&name, does).note(&m.map), note: &note, picture, icon: Icon::Level, selected: picked, off: None };
        let on = card.row(ui, (w - state_w).max(PICTURE_ROW));
        if picked && std::mem::take(&mut self.reveal) {
            ui.set_scroll_here_y(0.5);
        }
        let ringed = self.ringed.as_deref() == Some(m.map.as_str());
        if on.clicked || (on.focused && !ringed) {
            edit(cx, CampaignEdit::Select(Some(n)));
        }
        if on.focused {
            self.ringed = Some(m.map.clone());
            // With Option held the arrows move the mission, not the ring.
            if ui.io().key_alt() {
                on.key(ui, Key::UpArrow);
                on.key(ui, Key::DownArrow);
            }
        } else if ringed {
            self.ringed = None;
        }
        if on.hovered && ui.is_mouse_double_clicked(MouseButton::Left) && word.is_none() && !cx.app.campaign_mission_open(&m.map) {
            send(cx, SetupAction::PlayMission(n));
        }
        drag::carry(ui, &on, || Carried { what: Cargo::Entry { of: ROWS.into(), key: n.to_string() }, name: m.name.clone(), icon: Icon::Level, picture, count: 1 });
        if let Some(_menu) = menu::context(ui, &id, &on) {
            self.menu(cx, n);
        }
        if let Some(word) = word {
            ui.set_cursor_screen_pos([x + w - state_w + space::WORD, mid(y, PICTURE_ROW, size::FIELD)]);
            feedback::state(ui, &format!("{id}-state"), Some(Level::Warning), &Tip::new(word, &state.why().unwrap_or_default()));
        }
    }

    fn menu(&mut self, cx: &mut Cx<'_, '_>, n: usize) {
        let ui = cx.ui;
        let count = cx.app.game_setup.campaign.missions.len();
        let up = MenuRow::new("mission-up", "Move up").does("Plays it before the one over it").key(Bound::Panel("Move the mission up"));
        if up.off((n == 0).then_some("It is the first")).show(ui) {
            edit(cx, CampaignEdit::Move { from: n, to: n - 1 });
        }
        let down = MenuRow::new("mission-down", "Move down").does("Plays it after the one under it").key(Bound::Panel("Move the mission down"));
        if down.off((n + 1 >= count).then_some("It is the last")).show(ui) {
            edit(cx, CampaignEdit::Move { from: n, to: n + 1 });
        }
        menu::rule(ui);
        let out = MenuRow::new("mission-out", "Take out").icon(Icon::Remove).does("Takes it out of the campaign").key(Bound::Panel("Take the mission out"));
        if out.danger().show(ui) {
            edit(cx, CampaignEdit::Remove(n));
        }
    }
}

/// The search over the levels, with the keyboard as the list opens.
/// Whether Return picks the first found. A popup leaves Escape to the field
/// that has the keyboard: here it empties the search, and with no words in
/// it closes the list.
fn find(ui: &Ui, typed: &mut String) -> bool {
    let opening = ui.is_window_appearing();
    if opening {
        typed.clear();
        ui.set_keyboard_focus_here();
    }
    let done = !opening && typed.is_empty() && ui.is_key_pressed(Key::Escape);
    let tip = Tip::new("Find a level", "Shows only the levels with these words in their name, map or game");
    search(ui, "campaign-find", tip, "Find a level", typed, LIST_W);
    if done {
        ui.close_current_popup();
    }
    let enter = ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter);
    !opening && enter && !typed.trim().is_empty()
}

/// Whether level `l` has every word of `typed`.
pub(super) fn has(l: &Pickable, typed: &str) -> bool {
    let all = format!("{} {} {}", l.name, l.map, game_name(&l.game)).to_lowercase();
    typed.split_whitespace().all(|word| all.contains(&word.to_lowercase()))
}

/// The levels to add, by game, while their list is open. A level is in a
/// campaign once: one that is there already is marked. The list stays open,
/// so that several are added one after another.
pub(super) fn add_list(cx: &mut Cx<'_, '_>, levels: &[Pickable], typed: &mut String) {
    let ui = cx.ui;
    let Some(_list) = menu::popup(ui, ADD) else { return };
    let missions = cx.app.game_setup.campaign.missions.clone();
    if missions.len() >= MAX_LEVELS {
        feedback::empty(ui, "campaign-full", Icon::Flag, FULL, "", None, [LIST_W, 80.0]);
        return;
    }
    let enter = find(ui, typed);
    let found: Vec<(&str, Vec<&Pickable>)> =
        GAMES.iter().map(|game| (*game, levels.iter().filter(|l| l.game == *game && has(l, typed)).collect::<Vec<_>>())).filter(|(_, of)| !of.is_empty()).collect();
    let count: usize = found.iter().map(|(_, of)| of.len()).sum();
    let free = |l: &Pickable| !mission_taken(&missions, &l.map);
    let first = found.iter().flat_map(|(_, of)| of).find(|l| free(l)).map(|l| (l.game.clone(), l.map.clone()));
    let mut picked = None;
    let tall = if count == 0 { 80.0 } else { (count as f32).min(LEVELS) * PICTURE_ROW + size::MENU_ROW };
    scroll(ui, "##campaign-levels", [LIST_W, tall], || {
        if count == 0 {
            let words = if levels.is_empty() { "No campaign level is here" } else { "No level by that name" };
            feedback::empty(ui, "campaign-none", Icon::Search, words, "", None, [LIST_W, 80.0]);
        }
        for (game, of) in &found {
            menu::group(ui, game_name(game));
            for l in of {
                let there = !free(l);
                let word = state_word(&l.state);
                let note = match (there, word) {
                    (true, _) => format!("{}, in the campaign", l.map),
                    (_, Some(word)) => format!("{}, {}", l.map, word.to_lowercase()),
                    _ => l.map.clone(),
                };
                let why = l.state.why().unwrap_or_else(|| "Adds it as the last mission".into());
                let does = if there { "It is a mission already" } else { why.as_str() };
                let id = format!("campaign-level-{}-{}", l.game, l.map);
                let picture = picture(cx, &l.game, &l.map);
                let card = Card { id: &id, tip: Tip::new(&l.name, does), note: &note, picture, icon: Icon::Level, selected: there, off: None };
                let hit = card.row(ui, ui.content_region_avail()[0]).clicked;
                let entered = enter && first.as_ref().is_some_and(|(game, map)| *game == l.game && *map == l.map);
                if (hit || entered) && !there {
                    picked = Some((*l).clone());
                }
            }
        }
    });
    menu::rule(ui);
    for from in Source::ALL {
        let (id, words, _, does, icon) = from.says();
        if MenuRow::new(&format!("campaign-more-{id}"), words).icon(icon).does(does).off(from.off(cx.studio.dialogs)).show(ui) {
            from.go(cx);
        }
    }
    if let Some(l) = picked {
        edit(cx, CampaignEdit::Add { game: l.game, map: l.map, name: l.name, at: None });
    }
}
