//! The chain row of the bar (docs/apps/studio/frame.md, "Chain"): the level
//! picker, then one breadcrumb per hop, with the current one underlined.
//! A click on a link restores it
//! (nothing closes); hovering a link is the peek. The row is navigation
//! only ("Controls"): no actions and no read-outs; the edit strip is the
//! Bench header's. The row only reads the chain: hops come from
//! `chain.open` and the references' own clicks.

use dear_imgui_rs::{Condition, StyleVar, Ui, WindowFlags};
use editor_core::map_groups::MapGroup;

use crate::app::App;
use crate::app::crumbs::{self, Crumb};
use crate::app::frame;
use crate::app::map_cards::MapEntry;
use super::controls;
use crate::theme;

/// Draw the row from the cursor, up to `edge` (the window's x).
pub(super) fn draw(ui: &Ui, app: &mut App, edge: f32) {
    let index = app.index().ok();
    let ix = index.as_deref();
    let here = app.loaded_map().map(str::to_owned);
    // What Space peeks is the chip the mouse is over, as this frame draws it.
    app.frame.hovered = None;

    // The one chip: the open scenario's name, or Scenarios when none is open.
    // It is the level picker (docs/apps/studio/frame.md, "Chain"); the links
    // opened after it follow.
    let label = here.clone().unwrap_or_else(|| "Scenarios".to_owned());
    // A long name is cut to the row's room (the chip shares the bar's row
    // with the session menu).
    let room = edge - ui.cursor_pos()[0] - ui.clone_style().frame_padding()[0] * 2.0 - ui.frame_height();
    let label = controls::fit_text(ui, &label, room.max(60.0));
    size_picker(ui);
    if let Some(_p) = controls::menu(ui, &label, "chain-here-menu", "Change level, or stand in Content") {
        here_menu(ui, app, here.as_deref());
    }

    let links: Vec<_> = app.frame.chain.links.clone();
    let cursor = app.frame.chain.cursor;
    let package = app.edit_target();
    let style = ui.clone_style();
    let pad = style.frame_padding()[0] * 2.0;
    let spacing = style.item_spacing()[0];
    let separator = 13.0;
    // A link that follows keeps at least a short stub of room.
    let stub = ui.calc_text_size(controls::ELLIPSIS)[0] + pad + separator;
    let crumbs = crumbs::shown(&links, cursor, here.as_deref(), 3);
    let last = crumbs.len().saturating_sub(1);
    for (n, crumb) in crumbs.iter().enumerate() {
        crate::ui::controls::crumb_separator(ui);
        match crumb {
            Crumb::Hidden(hidden) => {
                if let Some(_p) = controls::menu(ui, controls::ELLIPSIS, "chain-hidden", "Earlier links") {
                    for &i in hidden {
                        let name = crumbs::own_name(&links[i], here.as_deref())
                            .map_or_else(|| frame::display_name(&links[i].address, here.as_deref()), str::to_owned);
                        let word = crumbs::kind_word(&links[i].address);
                        if ui.selectable_config(format!("{name}  {word}###chain-hidden-{i}")).build() {
                            app.frame.chain.restore(Some(i));
                        }
                    }
                }
            }
            Crumb::Link { index: i, kind_word } => {
                let (i, link) = (*i, &links[*i]);
                let full = crumbs::own_name(link, here.as_deref())
                    .map_or_else(|| frame::display_name(&link.address, here.as_deref()), str::to_owned);
                let word = crumbs::kind_word(&link.address);
                // The glyph rides in the label; the kind word is a FAINT caption after it.
                let glyph = type_glyph(&link.address);
                let behind = (last - n) as f32;
                let room = edge - ui.cursor_pos()[0] - behind * stub - pad - ui.calc_text_size(glyph)[0] - spacing;
                let suffix = if *kind_word { format!(" {word}") } else { String::new() };
                let name = controls::fit_text(ui, &full, (room - ui.calc_text_size(&suffix)[0]).max(0.0));
                let text = format!("{glyph} {name}");
                if controls::breadcrumb(ui, &text, &format!("chain-link-{i}"), cursor == Some(i)) {
                    app.frame.chain.restore(Some(i));
                }
                if ui.is_item_hovered() {
                    app.frame.hovered = Some(link.address.clone());
                    let p = frame::peek(&link.address, ix, &link.scope, package.as_deref(), here.as_deref());
                    let peek = frame::peek_text(&p);
                    ui.set_item_tooltip(if name == full { peek } else { format!("{full} \u{b7} {peek}") });
                }
                if *kind_word {
                    ui.same_line_with_spacing(0.0, 4.0);
                    ui.align_text_to_frame_padding();
                    controls::readout(ui, word, Some(theme::FAINT));
                }
            }
        }
    }
}

/// The glyph a crumb leads with: its group's family on a tag, else its type's.
fn type_glyph(address: &crate::app::graph::Address) -> &'static str {
    use crate::app::graph::Address;
    match address {
        Address::Tag { key, .. } => theme::icon::for_group(key.group),
        Address::Map(_) => theme::icon::MAP,
        Address::Other { kind, .. } => match kind.as_str() {
            "pkg" | "patch" => theme::icon::PACKAGE,
            "cine" => theme::icon::RUN,
            "brush" | "place" => theme::icon::BOX,
            "plan" => theme::icon::MAP,
            _ => theme::icon::FILE,
        },
        Address::Raw(_) => theme::icon::FILE,
    }
}

/// The Levels picker's sections, in order: the games' campaigns in play
/// order (the stems sort that way), their multiplayer maps, then the
/// shared caches and menu maps of both.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Section {
    Halo2Campaign,
    Halo2Multiplayer,
    Halo1Campaign,
    Halo1Multiplayer,
    Shared,
}

impl Section {
    fn of(m: &MapEntry<'_>) -> Self {
        match (m.group, m.halo1) {
            (MapGroup::SharedAndMenu, _) => Self::Shared,
            (MapGroup::Campaign, false) => Self::Halo2Campaign,
            (MapGroup::Campaign, true) => Self::Halo1Campaign,
            (_, false) => Self::Halo2Multiplayer,
            (_, true) => Self::Halo1Multiplayer,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Halo2Campaign => "Halo 2 campaign",
            Self::Halo2Multiplayer => "Halo 2 multiplayer",
            Self::Halo1Campaign => "Halo 1 campaign",
            Self::Halo1Multiplayer => "Halo 1 multiplayer",
            Self::Shared => "Shared / UI",
        }
    }
}

/// The picker's width, points.
const PICKER_WIDTH: f32 = 420.0;

/// Every level of the source under its section. Campaigns sort by stem
/// (their play order), the rest by title.
fn level_rows(app: &App) -> Vec<(Section, MapEntry<'_>)> {
    let mut rows: Vec<_> = app
        .halo2_map_entries()
        .into_iter()
        .chain(app.halo1_map_entries())
        .map(|m| (Section::of(&m), m))
        .collect();
    rows.sort_by_cached_key(|(s, m)| {
        let key = if matches!(s, Section::Halo2Campaign | Section::Halo1Campaign) {
            m.stem.to_lowercase()
        } else {
            m.label.to_lowercase()
        };
        (*s, key, m.halo1)
    });
    rows
}

/// The ID of a level's row: its game and name, as two games share some
/// names (`beavercreek`).
fn level_id(m: &MapEntry<'_>) -> String {
    format!("here-{}-{}", if m.halo1 { "h1" } else { "h2" }, m.stem)
}

/// Size the picker's popup: a fixed width, and as tall as its rows need up
/// to the window (it scrolls past that). Call just before the menu's popup.
fn size_picker(ui: &Ui) {
    let h = ui.main_viewport().work_size()[1] * 0.8;
    controls::next_popup_size([PICKER_WIDTH, 0.0], [PICKER_WIDTH, h.max(200.0)]);
}

/// The chip's menu: Content, then every level of the source under its
/// section, the title as the text and the file name dimmed.
fn here_menu(ui: &Ui, app: &mut App, here: Option<&str>) {
    if ui.menu_item_enabled_selected_no_shortcut("Content###here-repository", here.is_none(), true)
        && here.is_some()
    {
        app.dispatch(crate::app::Action::CloseDoc(crate::app::Doc::Map));
        app.frame.chain.restore(None);
    }
    let mut pick = None;
    let mut back = false;
    {
        let rows = level_rows(app);
        if rows.is_empty() {
            ui.separator();
            ui.text_disabled("Open a disc or a map to stand in a level");
        }
        let h1 = app.loaded_halo1();
        let style = ui.clone_style();
        let row_h = ui.text_line_height() + style.frame_padding()[1] * 2.0 + 4.0;
        let width = ui.content_region_avail()[0].max(PICKER_WIDTH - 2.0 * style.window_padding()[0]);
        let mut last = None;
        for (section, m) in &rows {
            if last != Some(*section) {
                last = Some(*section);
                theme::section(ui, section.label());
            }
            let on = if m.halo1 {
                h1 == Some(m.stem)
            } else {
                here.is_some_and(|h| h.eq_ignore_ascii_case(m.stem))
            };
            let clicked = {
                let _align = ui.push_style_var(StyleVar::SelectableTextAlign([0.0, 0.5]));
                ui.selectable_config(format!("{}###{}", m.label, level_id(m)))
                    .selected(on)
                    .size([width, row_h])
                    .build()
            };
            // The file name, dimmed, at the row's right edge.
            let file = format!("{}.map", m.stem);
            let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
            let w = ui.calc_text_size(&file)[0];
            let y = min[1] + (max[1] - min[1] - ui.text_line_height()) * 0.5;
            ui.get_window_draw_list().add_text([max[0] - w - style.frame_padding()[0], y], theme::DIM, &file);
            if clicked && !on {
                pick = Some((m.stem.to_owned(), m.halo1));
            } else if clicked {
                // The open level again: back to its scenario.
                back = true;
            }
        }
    }
    if back {
        let first = app.scenario_link();
        app.frame.chain.restore(first);
    }
    if let Some((stem, halo1)) = pick {
        app.frame.chain.restore(None);
        app.dispatch(if halo1 {
            crate::app::Action::SelectHalo1Map(stem)
        } else {
            crate::app::Action::SelectMap(stem)
        });
    }
}

/// The card of Space on a chip (`frame::peek_text`), under the bar. It
/// reads the node and moves nothing; Space or Esc closes it.
pub(super) fn peek_card(ui: &Ui, app: &mut App) {
    let Some(address) = app.frame.peek.clone() else {
        return;
    };
    let index = app.index().ok();
    let here = app.loaded_map().map(str::to_owned);
    let package = app.edit_target();
    let scope = frame::scope_for(&app.frame.chain, here.as_deref(), None);
    let peek = frame::peek(&address, index.as_deref(), &scope, package.as_deref(), here.as_deref());
    let pos = ui.main_viewport().work_pos();
    let flags = WindowFlags::NO_DECORATION
        | WindowFlags::ALWAYS_AUTO_RESIZE
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_FOCUS_ON_APPEARING
        | WindowFlags::NO_NAV_FOCUS;
    ui.window("##studio-peek")
        .flags(flags)
        .position([pos[0] + 10.0, pos[1] + theme::BAR + 6.0], Condition::Always)
        .build(|| {
            ui.text(frame::peek_text(&peek));
            ui.separator();
            ui.text_disabled("Space or Esc: close");
        });
}
