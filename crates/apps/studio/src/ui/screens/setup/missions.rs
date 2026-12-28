//! A campaign's missions, in the order they are played: a row each, by its
//! level's picture, dragged to change the order; and the list a mission is
//! added from.

use content::campaign_list::{GAMES, LevelInfo, MAX_LEVELS};
use dear_imgui_rs::{Key, MouseButton, Ui};

use super::{many, send};
#[cfg(feature = "native")]
use crate::app::Action;
use crate::app::game_setup::SetupAction;
use crate::app::game_setup::campaign::{CampaignEdit, LevelState, Pickable, mission_state, mission_taken};
#[cfg(feature = "native")]
use crate::app::panel_state::Fix;
#[cfg(feature = "native")]
use crate::app::shell::LinkPage;
use crate::ui::kit::card::{Card, PicturedChoice, Shown};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Len, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::mission::{Mission, MissionSize};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::shell::Cx;
#[cfg(not(feature = "native"))]
use crate::web::start::Ask;

pub(super) const FULL: &str = "A campaign holds no more missions";
pub(super) const ADDS: &str = "Adds this level as the last mission";
const ROWS: &str = "campaign-missions";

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
            Source::Disc => ("disc", "Add a disc or a map…", "Halo 2 campaign levels", "Opens a file dialog for a disc image or a map", Icon::Disc),
            Source::Folder => ("folder", "Find a folder of maps…", "Campaign levels in a folder", "Opens a file dialog for a folder of maps", Icon::FolderOpen),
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
            Source::Games => cx.actions.push(Action::Go(crate::app::shell::Dest::Key(LinkPage::Games.key().into()))),
        }
    }
}

/// The page with no level to add: where levels come from, in as many rows as
/// the page's width needs.
pub(super) fn no_levels(cx: &mut Cx<'_, '_>) {
    let labels = Source::ALL.map(|from| format!("campaign-from-{}", from.says().0));
    let cards: Vec<_> = Source::ALL.into_iter().zip(&labels).map(|(from, id)| {
        let (_, words, note, does, icon) = from.says();
        Card { id, tip: Tip::new(words, does), note, picture: None, icon, selected: false, off: from.off(cx.studio.dialogs) }
    }).collect();
    let head = ("campaign-no-levels", Icon::Flag, "No campaign level is here", "Open some, then put them in the order they are played");
    let ui = cx.ui;
    if let Some(n) = super::origin_cards(ui, Area::here(ui, cx.room), head, &cards) {
        Source::ALL[n].go(cx);
    }
}

pub(super) fn picture(cx: &mut Cx<'_, '_>, game: &str, map: &str) -> Option<Shown> {
    let picture = cx.app.campaign_level_picture(game, map)?;
    let texture = cx.studio.map_list.picture(cx.gpu, &format!("mission:{game}:{map}"), &picture)?;
    Some((texture, [picture.width, picture.height]))
}

/// The full settings on hover, including the skulls that did not fit.
fn plays_on(m: &LevelInfo, difficulty: &str, skulls: &[usize]) -> String {
    let mut parts = vec![game_name(game_of(m)).to_owned(), difficulty.to_owned()];
    if !m.skulls.is_empty() {
        parts.push(many(m.skulls.len(), "skull"));
        parts.extend(skulls.iter().map(|&i| content::skull_about::ABOUT[i].name.to_owned()));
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
    art: crate::ui::kit::skull_art::Art,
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

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, levels: &[Pickable], mut details: impl FnMut(&mut Cx<'_, '_>, usize, &LevelInfo)) {
        let ui = cx.ui;
        let editor = &cx.app.game_setup.campaign;
        let selected = editor.selected;
        let missions = editor.missions.clone();
        let mut spans = Vec::with_capacity(missions.len());
        layout::column(ui, |column| {
            for (n, m) in missions.iter().enumerate() {
                let format = if selected == Some(n) { MissionSize::Expanded } else { MissionSize::Pictured };
                column.band(format.height(), |cell| {
                    let (at, end) = cell.corners();
                    spans.push((at, end));
                    if selected == Some(n) && std::mem::take(&mut self.reveal) {
                        let top = ui.window_pos()[1];
                        if at[1] < top || end[1] > top + ui.window_size()[1] {
                            ui.set_scroll_from_pos_y((at[1] + end[1]) * 0.5 - top, 0.5);
                        }
                    }
                    if let Some(form) = self.row(cx, n, m, &mission_state(levels, m), cell, format) {
                        form.scroll(ui, "##mission-preview", |_| details(cx, n, m));
                    }
                });
            }
        });
        if !drag::carrying() {
            return;
        }
        // A drop after the source moves up one place as the source leaves.
        let destination = |slot: usize, from: usize| if slot > from { slot - 1 } else { slot };
        let mouse = ui.io().mouse_pos()[1];
        let Some((n, &(min, max))) = spans.iter().enumerate().find(|(_, (min, max))| min[1] <= mouse && mouse < max[1]) else { return };
        let slot = n + usize::from(mouse >= (min[1] + max[1]) * 0.5);
        let dropped = drag::land_between(ui, min, max, max[1] - min[1], |c| {
            let Cargo::Entry { of, key } = &c.what else { return None };
            let from = key.parse::<usize>().ok()?;
            if of != ROWS || from >= missions.len() {
                return None;
            }
            let to = destination(slot, from);
            Some(Ok(if from == to { "Keep in place".into() } else { format!("Move to position {}", to + 1) }))
        });
        if let Some((_, Carried { what: Cargo::Entry { key, .. }, .. })) = dropped
            && let Ok(from) = key.parse::<usize>()
        {
            let to = destination(slot, from);
            if to != from {
                edit(cx, CampaignEdit::Move { from, to });
            }
        }
    }

    fn row(&mut self, cx: &mut Cx<'_, '_>, n: usize, m: &LevelInfo, state: &LevelState, cell: Area, format: MissionSize) -> Option<Area> {
        let ui = cx.ui;
        let id = format!("mission-{}", m.map);
        let difficulty = m.difficulty.as_deref().map_or_else(|| "Player's choice".to_owned(), super::sentence);
        let bars = m.difficulty.as_deref().and_then(|d| content::campaign_list::DIFFICULTIES.iter().position(|&s| s == d)).map_or(0, |i| i + 1);
        let skulls: Vec<_> = m.skulls.iter().filter_map(|s| content::skull_set::KEYS.iter().position(|&key| key == s.as_str())).collect();
        let note = plays_on(m, &difficulty, &skulls);
        let coins: Vec<_> = skulls.iter().take(5).filter_map(|&i| self.art.get(cx, i)).collect();
        let shown = picture(cx, game_of(m), &m.map);
        let picture = shown.map(|p| p.0);
        let picked = cx.app.game_setup.campaign.selected == Some(n);
        let word = state_word(state);
        let state_w = word.map_or(0.0, |word| feedback::state_width(ui, word));
        let state_visible = word.is_some() && state_w + size::FORM_INLINE_MIN + space::WORD <= cell.width();
        let does = "Pick to change the mission, or drag to move it in the order";
        let note = if let Some(word) = word.filter(|_| !state_visible) { format!("{note} · {word}") } else { note };
        let tip = Tip::new(&m.name, does).note(&note).picture(picture);
        let card = Card { id: &id, tip, note: game_name(game_of(m)), picture, icon: Icon::Level, selected: picked, off: None };
        let row = Mission {
            card,
            number: n + 1,
            last: n + 1 == cx.app.game_setup.campaign.missions.len(),
            difficulty: &difficulty,
            bars,
            skulls: &coins,
            count: m.skulls.len(),
        };
        let (on, form) = if state_visible {
            let cells = cell.columns(&[Len::REST, Len::Is(state_w)], space::WORD);
            if picked { cell.paint(t::SELECTED_CARD); }
            let result = cells[0].draw(ui, |room| row.show_pictured(ui, room.size(), format, shown));
            if let Some(word) = word {
                cells[1].stick(Stick::Top, [state_w, MissionSize::Pictured.height()])
                    .stick(Stick::Centre, [state_w, size::field()]).draw(ui, |_| {
                        feedback::state(ui, &format!("{id}-state"), Some(Level::Warning), &Tip::new(word, &state.why().unwrap_or_default()));
                    });
            }
            result?
        } else {
            row.show_pictured(ui, cell.size(), format, shown)
        };
        let ringed = self.ringed.as_deref() == Some(m.map.as_str());
        if on.clicked || (on.focused && !ringed) {
            self.reveal |= !picked;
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
            self.menu(cx, n, m, state);
        }
        form
    }

    fn menu(&mut self, cx: &mut Cx<'_, '_>, n: usize, m: &LevelInfo, state: &LevelState) {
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
        let why = state.why();
        let off = why.as_deref().or_else(|| cx.app.campaign_mission_open(&m.map).then_some("The level is already open"));
        if MenuRow::new("mission-open", "Open level").icon(Icon::Level).does("Opens this mission's level in the editor").off(off).show(ui) {
            send(cx, SetupAction::PlayMission(n));
        }
        menu::rule(ui);
        let out = MenuRow::new("mission-out", "Take out").icon(Icon::Remove).does("Takes it out of the campaign").key(Bound::Panel("Take the mission out"));
        if out.danger().show(ui) {
            edit(cx, CampaignEdit::Remove(n));
        }
    }
}

/// Return belongs to the search only while it has the keyboard. Escape
/// clears the words through the same field used in the other docks.
fn find(ui: &Ui, typed: &mut String, width: f32, focus: bool) -> (bool, bool) {
    let tip = Tip::new("Find a level", "Searches by level, map or game. Return adds the first available match").key(Bound::Panel("Add a mission"));
    let search = field::Search { id: "campaign-find", tip, hint: "Find a level", width, count: "" };
    let (changed, _) = search.input(ui, typed, &mut false, focus, dear_imgui_rs::InputTextFlags::empty());
    (changed, field::returned(ui))
}

/// Whether level `l` has every word of `typed`.
pub(super) fn has(l: &Pickable, typed: &str) -> bool {
    let all = format!("{} {} {}", l.name, l.map, game_name(&l.game)).to_lowercase();
    typed.split_whitespace().all(|word| all.contains(&word.to_lowercase()))
}

/// The lower half of the campaigns dock. Keep the search in sight while
/// scrolling the games and the ways to open more levels.
pub(super) fn add_list(cx: &mut Cx<'_, '_>, area: Area, levels: &[Pickable], typed: &mut String, focus: bool, games: &mut [Option<bool>; GAMES.len()], already_added: &mut bool) {
    use crate::ui::kit::{form, pane, row::Row};

    let ui = cx.ui;
    let mut dock = Dock::new(ui, area);
    const SOURCE_MENU: &str = "campaign-sources";
    let has_games = Source::ALL.contains(&Source::Games);
    dock.top(size::PANE_TITLE, |head| {
        let title = pane::Title {
            id: "campaign-sources-title", words: "Add a mission", focused: false,
            pin: pane::Pin::None, menu: has_games, closes: false, moves: false,
            fills: false, key: Bound::None,
        };
        if title.show(ui, head.width()) == Some(pane::PaneHit::Menu) {
            menu::open_below(ui, SOURCE_MENU, false);
        }
        if let Some(_popup) = menu::popup(ui, SOURCE_MENU) {
            let (_, _, _, does, icon) = Source::Games.says();
            if MenuRow::from_label("Games###campaign-more-games").icon(icon).does(does).show(ui) {
                Source::Games.go(cx);
            }
        }
    });
    if cx.app.game_setup.campaign.missions.len() >= MAX_LEVELS {
        dock.fill(|room| feedback::empty(ui, "campaign-full", Icon::Flag, FULL, "", None, room.size()));
        return;
    }
    let mut picked = None;
    let (changed, mut enter) = dock.top(size::SEARCH, |bar| find(ui, typed, bar.width(), focus)).unwrap_or_default();
    dock.rest().scroll(ui, "##campaign-levels", |_| {
        if changed {
            ui.set_scroll_y(0.0);
        }
        let (taken, available): (Vec<_>, Vec<_>) = levels.iter().filter(|l| has(l, typed))
            .partition(|l| mission_taken(&cx.app.game_setup.campaign.missions, &l.map));
        let first = GAMES.into_iter().rev().find(|game| available.iter().any(|l| l.game == *game));
        let searching = !typed.trim().is_empty();
        for (game, open) in GAMES.into_iter().zip(games).rev() {
            let fits: Vec<_> = available.iter().copied().filter(|l| l.game == game).collect();
            if fits.is_empty() {
                continue;
            }
            // A search shows what it found, folded or not.
            let mut shown = searching || open.unwrap_or(first == Some(game));
            let band = format!("campaign-game-{game}");
            let name = if game == "halo1" { "Halo" } else { game_name(game) };
            if form::band(ui, &band, name, "", &mut shown) && !searching {
                *open = Some(shown);
            }
            if !shown {
                continue;
            }
            for l in fits {
                if level_card(cx, l, false) || enter {
                    picked = Some(l);
                    enter = false;
                }
            }
        }
        if taken.is_empty() && available.is_empty() {
            let words = if levels.is_empty() { "No campaign level is here" } else { "No level by that name" };
            feedback::empty(ui, "campaign-none", Icon::Search, words, "", None, [ui.content_region_avail()[0], size::row() * 3.0]);
        }
        for from in [Source::Disc, Source::Folder] {
            let (id, words, _, does, _) = from.says();
            let id = format!("campaign-more-{id}");
            if Row::new(&id, words).list().link().pitch(size::PANE_TOOLS).does(does).off(from.off(cx.studio.dialogs)).show(ui).clicked {
                from.go(cx);
            }
        }
        if !taken.is_empty() {
            let mut shown = *already_added || searching;
            if form::band(ui, "campaign-levels-taken", "Already in this campaign", &taken.len().to_string(), &mut shown) && !searching {
                *already_added = shown;
            }
            if shown {
                for l in taken {
                    level_card(cx, l, true);
                }
            }
        }
    });
    if let Some(l) = picked {
        edit(cx, CampaignEdit::Add { game: l.game.clone(), map: l.map.clone(), name: l.name.clone(), at: None });
    }
}

fn level_card(cx: &mut Cx<'_, '_>, level: &Pickable, taken: bool) -> bool {
    let id = format!("campaign-level-{}-{}", level.game, level.map);
    let shown = picture(cx, &level.game, &level.map);
    let picture = shown.map(|p| p.0);
    let why = level.state.why().unwrap_or_default();
    let card = Card {
        id: &id,
        tip: Tip::new(&level.name, ADDS).note(&why).picture(picture),
        note: state_word(&level.state).unwrap_or("Campaign"),
        picture,
        icon: Icon::Level,
        selected: false,
        off: taken.then_some("This level is already in the campaign"),
    };
    let format = PicturedChoice::CampaignSource;
    card.pictured(cx.ui, [cx.ui.content_region_avail()[0], format.height()], format, shown).clicked && !taken
}
