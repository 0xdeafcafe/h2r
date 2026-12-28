//! The document area when there is nothing to edit. Home remains a page
//! reached explicitly by its shortcut, menu or the link here.

use super::{Cx, Page, Pane, Place, Rect, level_drag, row};
#[cfg(feature = "native")]
use crate::app::level_catalog::StartState;
#[cfg(feature = "native")]
use crate::app::shell::LinkPage;
#[cfg(feature = "native")]
use crate::app::shortcuts::Command;
#[cfg(feature = "native")]
use crate::ui::kit::{feedback::badge, row::Row, tips::Bound};
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::{self as t, size};
#[cfg(feature = "native")]
use crate::ui::kit::tokens::space;
use crate::ui::kit::{tabs, touch, words};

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

pub(super) fn tab_strip(ui: &dear_imgui_rs::Ui, app: &mut App, r: Rect, actions: &mut Vec<Action>) {
    row(ui, "##document-tabs", r, || {
        let ([x, y], [w, h]) = (r.pos, r.size);
        touch::fill(&theme::paint(), r.pos, [x + w, y + h], t::WINDOW);
        ui.set_cursor_screen_pos([x, y + size::TAB]);
        tabs::doc_line(ui, w, false);
        if let Some(open) = level_drag::land(ui, r.pos, [x + w, y + h]) {
            level_drag::open(app, actions, open);
        }
    });
}

#[cfg(feature = "native")]
pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    const WIDTH: f32 = 280.0;
    const GAP: f32 = 12.0;
    let rows = [
        ("empty-find", "Find anything", "Find a tag, a level or a command", Bound::Shell(Command::CommandBar)),
        ("empty-open", "Open a level", "Pick a level from your games", Bound::Shell(Command::OpenSource)),
        ("empty-new", "New level", "Choose a starter and where to save it", Bound::Shell(Command::Row("new-map"))),
        ("empty-home", "Start page", "Open Home", Bound::Shell(Command::Home)),
    ];
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    let [w, h] = cx.room;
    let width = w.min(WIDTH);
    let height = size::row();
    let total = (rows.len() + 1) as f32 * height + rows.len() as f32 * GAP;
    let left = touch::mid(x, w, width);
    let top = touch::mid(y, h, total).max(y);
    for (n, (id, label, tip, key)) in rows.iter().copied().enumerate() {
        let at = top + n as f32 * (height + GAP);
        ui.set_cursor_screen_pos([left, at]);
        let hit = Row::new(id, label).dim(true).does(tip).show_width(ui, width);
        key_cap(ui, left + width, at, height, &key.chord());
        if hit.clicked || hit.opened {
            match key {
                Bound::Shell(Command::CommandBar) => cx.studio.palette.open(),
                Bound::Shell(Command::OpenSource) => cx.studio.level_picker.ask(0),
                Bound::Shell(Command::Row("new-map")) => { cx.app.dialogs.new_map.get_or_insert_default(); }
                Bound::Shell(Command::Home) => cx.actions.push(Action::ShowHome),
                _ => {}
            }
        }
    }
    let at = top + rows.len() as f32 * (height + GAP);
    ui.set_cursor_screen_pos([left + space::edge(), at]);
    words::muted(ui, "Every shortcut, while held");
    let option = host_shell::words::keys("Alt+");
    key_cap(ui, left + width, at, height, option.trim_end_matches('+'));
}

#[cfg(not(feature = "native"))]
pub(super) fn draw(_: &mut Cx<'_, '_>) {}

#[cfg(feature = "native")]
fn key_cap(ui: &dear_imgui_rs::Ui, right: f32, top: f32, height: f32, chord: &str) {
    if !chord.is_empty() {
        let width = badge::width(ui, chord);
        let top = touch::mid(top, height, size::BADGE);
        badge::at(ui, [right - width, top], t::LABEL, chord);
    }
}

pub(super) fn properties(cx: &Cx<'_, '_>) {
    super::super::kit::pane::inset(cx.ui, cx.room[0], |_| {
        words::muted(cx.ui, "Select something to see what it is.");
    });
}
