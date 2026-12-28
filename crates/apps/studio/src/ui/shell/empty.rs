//! The document area when there is nothing to edit. Home remains a page
//! reached explicitly by its shortcut, menu or the link here.

use super::{Cx, Page, Pane, Place, level_drag, row};
#[cfg(feature = "native")]
use crate::app::level_catalog::StartState;
#[cfg(feature = "native")]
use crate::app::shell::LinkPage;
#[cfg(feature = "native")]
use crate::app::shortcuts::Command;
#[cfg(feature = "native")]
use crate::ui::kit::{button::{Button, Tone}, card::Shot, start::{self, Quick}, tips::{Bound, Tip}};
#[cfg(feature = "native")]
use crate::ui::screens::home::recent_level_cards;
use crate::app::{Action, App};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
#[cfg(feature = "native")]
use crate::ui::kit::layout::{Column, Len, Pad, Stick, column_wide, tile_columns};
use crate::ui::kit::tokens::{self as t, size};
#[cfg(feature = "native")]
use crate::ui::kit::tokens::space;
use crate::ui::kit::{tabs, words};

pub(super) const PROPERTIES: Pane = Pane::new("empty-properties", "Properties", Icon::Settings, Place::Right);

#[cfg(feature = "native")]
pub(super) fn shows(app: &App, page: Page) -> bool {
    page == Page::Link(LinkPage::Home)
        && app.frame.chain.current().is_none()
        && app.front_tab_name().is_none()
        && !app.frame.home_extract
        && app.content_summary().state() == StartState::Ready
}

#[cfg(not(feature = "native"))]
pub(super) fn shows(_: &App, _: Page) -> bool {
    false
}

pub(super) fn tab_strip(ui: &dear_imgui_rs::Ui, app: &mut App, r: Area, actions: &mut Vec<Action>) {
    row(ui, "##document-tabs", r, || {
        let strip = Area::here(ui, r.size()).paint(t::WINDOW);
        Dock::new(ui, strip).bottom(size::TAB_LINE, |line| tabs::doc_line(ui, line.width(), false));
        let (start, end) = strip.corners();
        if let Some(open) = level_drag::land_tab(ui, start, end) {
            level_drag::open(app, actions, open);
        }
    });
}

#[cfg(feature = "native")]
pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    const CARDS: usize = 3;
    const MIN_CARD: f32 = 144.0;
    const BEFORE_RECENT: f32 = 24.0;
    const BEFORE_ACTIONS: f32 = 20.0;
    const HEADING: f32 = 24.0;
    const GAP: f32 = space::LEVEL_CARD_GAP;

    let ui = cx.ui;
    let recent = recent_level_cards(cx, CARDS);
    let room = Area::here(ui, cx.room).paint(t::WINDOW).pad(Pad::sides(16.0, 8.0));
    let width = room.width().min(size::EMPTY_SHORTCUTS);
    let cards_wide = |width| tile_columns(width, MIN_CARD, GAP, CARDS);
    let buttons_wide = |width| tile_columns(width, 152.0, GAP, 2);
    let card_height = |width: f32, across: usize| {
        Shot::recent_height((width - GAP * (across - 1) as f32) / across as f32)
    };
    let card_rows = recent.len().div_ceil(cards_wide(width));
    let button_rows = 2_usize.div_ceil(buttons_wide(width));
    let action_h = Quick::Action(Icon::Level).height();
    let height = Quick::Search.height() + BEFORE_RECENT + HEADING
        + card_rows as f32 * card_height(width, cards_wide(width))
        + GAP * card_rows.saturating_sub(1) as f32 + BEFORE_ACTIONS
        + button_rows as f32 * action_h + GAP * button_rows.saturating_sub(1) as f32;

    let draw = |col: &mut Column<'_>| {
        col.band(Quick::Search.height(), |field| {
            let tip = Tip::new("Find a tag, a level or a command", "Opens the command pane")
                .key(Bound::Shell(Command::CommandBar));
            if Quick::Search.show(ui, "empty-find", tip, field.width()) {
                cx.studio.palette.open();
            }
        });
        col.space(BEFORE_RECENT);
        col.band(HEADING, |heading| {
            let all = Button::new("empty-home", "Everything recent", "Opens Home's recent work").tone(Tone::Link);
            if start::quick_heading(ui, heading, if recent.is_empty() { "" } else { "Carry on" }, all) {
                cx.actions.push(Action::ShowHome);
            }
        });
        let across = cards_wide(col.width());
        let cells = vec![Len::REST; across];
        for (line, row) in recent.chunks(across).enumerate() {
            if line > 0 {
                col.space(GAP);
            }
            col.beside(&cells, GAP, |n, cell| {
                let Some(level) = row.get(n) else { return };
                let card_height = Shot::recent_height(cell.width());
                cell.band(card_height, |area| {
                    let id = format!("empty-level-{}", level.id);
                    let card = Shot {
                        id: &id, tip: Tip::new(&level.title, "Opens the level where you left it").note(&level.caption),
                        note: &level.caption, picture: level.picture, icon: Icon::Level, off: None,
                    };
                    if card.recent(ui, area.width(), line == 0 && n == 0).clicked {
                        cx.actions.push(Action::OpenWork { id: level.id.clone(), landed: false });
                    }
                });
            });
        }
        col.space(BEFORE_ACTIONS);
        let actions = [
            ("empty-open", "Open a level", "Pick a level from your games", Icon::Level, Command::OpenSource),
            ("empty-new", "New level", "Choose a starter and where to save it", Icon::New, Command::Row("new-map")),
        ];
        let across = buttons_wide(col.width());
        let cells = vec![Len::REST; across];
        for (line, row) in actions.chunks(across).enumerate() {
            if line > 0 {
                col.space(GAP);
            }
            col.beside(&cells, GAP, |n, cell| {
                let (id, title, about, icon, command) = row[n];
                cell.band(action_h, |area| {
                    let tip = Tip::new(title, about).key(Bound::Shell(command));
                    if Quick::Action(icon).show(ui, id, tip, area.width()) {
                        if id == "empty-open" {
                            cx.studio.level_picker.ask(0);
                        } else {
                            cx.app.dialogs.new_map.get_or_insert_default();
                        }
                    }
                });
            });
        }
    };
    if height <= room.height() {
        let inset = Pad { bottom: 40.0_f32.min(room.height() - height), ..Pad::default() };
        room.pad(inset).stick(Stick::Centre, [width, height]).draw(ui, |area| column_wide(ui, area.width(), draw));
    } else {
        room.stick(Stick::Top, [width, room.height()]).scroll(ui, "##empty-start", draw);
    }
}

#[cfg(not(feature = "native"))]
pub(super) fn draw(_: &mut Cx<'_, '_>) {}

pub(super) fn properties(cx: &Cx<'_, '_>) {
    super::super::kit::pane::inset(cx.ui, cx.room[0], |_| {
        words::muted(cx.ui, "Select something to see what it is.");
    });
}
