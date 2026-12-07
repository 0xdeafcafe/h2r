//! Breadcrumbs in the global bar (docs/apps/studio/frame.md, "The chain").
//! Following a link restores its bench, and hovering it offers a peek.
//! The document strip's level menu also returns to the scenario or Content.

use dear_imgui_rs::{Condition, Ui, WindowFlags};
use editor_core::map_groups::MapGroup;

use crate::app::App;
use crate::app::crumbs::{self, Crumb};
use crate::app::frame;
use crate::app::map_cards::MapEntry;
use super::controls::{self, MenuItem, MenuRow};
use crate::theme;

/// The chain links shown beside the global controls.
pub(super) fn links(app: &App) -> Vec<Crumb> {
    crumbs::shown(&app.frame.chain.links, app.frame.chain.cursor, app.loaded_map(), 3)
}

/// Draw the links up to `edge` (the window's x).
pub(super) fn draw(ui: &Ui, app: &mut App, crumbs: &[Crumb], edge: f32) {
    app.frame.hovered = None;
    if crumbs.is_empty() {
        return;
    }
    controls::strip_rule(ui);
    let index = app.index().ok();
    let ix = index.as_deref();
    let here = app.loaded_map().map(str::to_owned);
    let links: Vec<_> = app.frame.chain.links.clone();
    let cursor = app.frame.chain.cursor;
    let package = app.edit_target();
    let style = ui.clone_style();
    let pad = style.frame_padding()[0] * 2.0;
    let spacing = style.item_spacing()[0];
    let separator = 13.0;
    // A link that follows keeps at least a short stub of room.
    let stub = ui.calc_text_size(controls::ELLIPSIS)[0] + pad + separator;
    let last = crumbs.len().saturating_sub(1);
    for (n, crumb) in crumbs.iter().enumerate() {
        if n > 0 {
            controls::crumb_separator(ui);
        }
        match crumb {
            Crumb::Hidden(hidden) => {
                let picked = controls::rich_menu(ui, controls::ELLIPSIS, "chain-hidden", "Earlier links", || {
                    hidden
                        .iter()
                        .map(|&i| {
                            let name = crumbs::own_name(&links[i], here.as_deref())
                                .map_or_else(|| frame::display_name(&links[i].address, here.as_deref()), str::to_owned);
                            let word = crumbs::kind_word(&links[i].address);
                            let (glyph, _) = theme::type_glyph::address(&links[i].address);
                            MenuItem::new(i, format!("chain-hidden-{i}"), glyph, name, format!("{word} \u{b7} earlier in the chain")).row()
                        })
                        .collect()
                });
                if let Some(i) = picked {
                    app.frame.chain.restore(Some(i));
                }
            }
            Crumb::Link { index: i, kind_word } => {
                let (i, link) = (*i, &links[*i]);
                let full = crumbs::own_name(link, here.as_deref())
                    .map_or_else(|| frame::display_name(&link.address, here.as_deref()), str::to_owned);
                let word = crumbs::kind_word(&link.address);
                // Keep the type glyph inside the same hit target as the name.
                let glyph = theme::type_glyph::address(&link.address);
                let behind = (last - n) as f32;
                let room = edge - ui.cursor_pos()[0] - behind * stub - pad - ui.calc_text_size(glyph.0)[0] - spacing;
                let suffix = if *kind_word { format!(" {word}") } else { String::new() };
                let name = controls::fit_text(ui, &full, (room - ui.calc_text_size(&suffix)[0]).max(0.0));
                if controls::type_crumb(ui, glyph, &name, &format!("chain-link-{i}"), cursor == Some(i)) {
                    app.frame.chain.restore(Some(i));
                }
                if ui.is_item_hovered() {
                    app.frame.hovered = Some(link.address.clone());
                    let p = frame::peek(&link.address, ix, &link.scope, package.as_deref(), here.as_deref());
                    let peek = frame::peek_text(&p);
                    ui.set_item_tooltip(controls::tooltip(&if name == full { peek } else { format!("{full} \u{b7} {peek}") }));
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

    /// A level's kind, on its row's second line.
    fn kind(self) -> &'static str {
        match self {
            Self::Halo2Campaign | Self::Halo1Campaign => "Campaign mission",
            Self::Halo2Multiplayer | Self::Halo1Multiplayer => "Multiplayer",
            Self::Shared => "Shared cache or menu",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Halo2Campaign | Self::Halo1Campaign => theme::icon::MAP,
            Self::Halo2Multiplayer | Self::Halo1Multiplayer => theme::icon::SWORDS,
            Self::Shared => theme::icon::LAYERS,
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

pub(super) const OPEN_LEVEL: &str = "Open level";

/// The document strip's level menu. The list grows to its rows and then scrolls.
pub(super) fn level_picker(ui: &Ui, app: &mut App) {
    let h = ui.main_viewport().work_size()[1] * 0.8;
    controls::next_popup_size([PICKER_WIDTH, 0.0], [PICKER_WIDTH, h.max(200.0)]);
    let picked = {
        let Some(_menu) = controls::menu(ui, OPEN_LEVEL, "chain-here-menu", "Change level, or stand in Content") else {
            return;
        };
        let here = app.loaded_map().map(str::to_owned);
        controls::rich_rows(ui, &here_rows(app, here.as_deref()), true)
    };
    match picked {
        Some(Pick::Content) => {
            app.dispatch(crate::app::Action::CloseDoc(crate::app::Doc::Map));
            app.frame.chain.restore(None);
        }
        // The open level again: back to its scenario.
        Some(Pick::Back) => {
            let first = app.scenario_link();
            app.frame.chain.restore(first);
        }
        Some(Pick::Level(stem, halo1)) => {
            app.frame.chain.restore(None);
            app.dispatch(if halo1 {
                crate::app::Action::SelectHalo1Map(stem)
            } else {
                crate::app::Action::SelectMap(stem)
            });
        }
        Some(Pick::Stay) | None => {}
    }
}

/// What a row of the level menu asks for.
#[derive(Clone)]
enum Pick {
    Content,
    Back,
    Level(String, bool),
    Stay,
}

/// Content, then every level of the source under its section: each with
/// its kind's icon, its title, and its kind and file name under it.
fn here_rows(app: &App, here: Option<&str>) -> Vec<MenuRow<Pick>> {
    let mut out = vec![
        MenuItem::new(
            if here.is_some() { Pick::Content } else { Pick::Stay },
            "here-repository",
            theme::icon::TREE,
            "Content",
            "Close the level and work on tags and packages",
        )
        .current(here.is_none())
        .row(),
    ];
    let rows = level_rows(app);
    if rows.is_empty() {
        out.push(MenuRow::Rule);
        out.push(
            MenuItem::new(Pick::Stay, "here-none", theme::icon::DISC, "No levels yet", "")
                .off(Some("Open a disc or a map to stand in a level"))
                .row(),
        );
    }
    let h1 = app.loaded_halo1();
    let mut last = None;
    for (section, m) in &rows {
        if last != Some(*section) {
            last = Some(*section);
            out.push(MenuRow::group(section.label()));
        }
        let on = if m.halo1 {
            h1 == Some(m.stem)
        } else {
            here.is_some_and(|h| h.eq_ignore_ascii_case(m.stem))
        };
        let key = if on { Pick::Back } else { Pick::Level(m.stem.to_owned(), m.halo1) };
        let line = format!("{} \u{b7} {}.map", section.kind(), m.stem);
        out.push(MenuItem::new(key, level_id(m), section.icon(), m.label, line).current(on).row());
    }
    out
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
