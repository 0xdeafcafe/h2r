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
use crate::ui::kit::{keys::cap, row::Row, tips::Bound};
use crate::app::{Action, App};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
#[cfg(feature = "native")]
use crate::ui::kit::layout::{Pad, Stick, column_wide};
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
        if let Some(open) = level_drag::land(ui, start, end) {
            level_drag::open(app, actions, open);
        }
    });
}

#[cfg(feature = "native")]
pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    let rows = [
        ("empty-find", "Find anything", "Find a tag, a level or a command", Bound::Shell(Command::CommandBar)),
        ("empty-open", "Open a level", "Pick a level from your games", Bound::Shell(Command::OpenSource)),
        ("empty-new", "New level", "Choose a starter and where to save it", Bound::Shell(Command::Row("new-map"))),
        ("empty-home", "Start page", "Open Home", Bound::Shell(Command::Home)),
    ];
    let ui = cx.ui;
    let height = cap::HEIGHT;
    let gap = space::LEVEL_CARD_GAP;
    let total = (rows.len() + 1) as f32 * height + rows.len() as f32 * gap;
    let shortcuts = Area::here(ui, cx.room).stick(Stick::Centre, [size::EMPTY_SHORTCUTS, total]);
    shortcuts.draw(ui, |area| column_wide(ui, area.width(), |column| {
        column.gap(gap);
        for (id, label, tip, key) in rows {
            column.band(height, |row| {
                let hit = Row::new(id, label).list().pitch(height).dim(true).does(tip).show_width(ui, row.width());
                key_cap(ui, row, &key.chord());
                if hit.clicked || hit.opened {
                    match key {
                        Bound::Shell(Command::CommandBar) => cx.studio.palette.open(),
                        Bound::Shell(Command::OpenSource) => cx.studio.level_picker.ask(0),
                        Bound::Shell(Command::Row("new-map")) => { cx.app.dialogs.new_map.get_or_insert_default(); }
                        Bound::Shell(Command::Home) => cx.actions.push(Action::ShowHome),
                        _ => {}
                    }
                }
            });
        }
        column.band(height, |row| {
            row.pad(Pad::sides(space::edge(), 0.0)).draw(ui, |_| words::muted(ui, "Every shortcut, while held"));
            let option = host_shell::words::keys("Alt+");
            key_cap(ui, row, option.trim_end_matches('+'));
        });
    }));
}

#[cfg(not(feature = "native"))]
pub(super) fn draw(_: &mut Cx<'_, '_>) {}

#[cfg(feature = "native")]
fn key_cap(ui: &dear_imgui_rs::Ui, row: Area, chord: &str) {
    if !chord.is_empty() {
        let (a, b) = row.stick(Stick::Right, [cap::width(ui, chord), cap::HEIGHT]).corners();
        cap::draw(ui, &crate::theme::paint(), [a, b], chord);
    }
}

pub(super) fn properties(cx: &Cx<'_, '_>) {
    super::super::kit::pane::inset(cx.ui, cx.room[0], |_| {
        words::muted(cx.ui, "Select something to see what it is.");
    });
}
