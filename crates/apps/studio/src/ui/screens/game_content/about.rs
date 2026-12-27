//! What the picked game type is: its words, whether it builds, its presets
//! and the playlists that play it.

use dear_imgui_rs::Ui;

use super::{act, icon, send};
use crate::app::game_setup::SetupAction;
use crate::app::game_setup::game_content::{Row as Item, RowAction};
use crate::theme;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::{self as icons, Icon};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, scroll, text};
use crate::ui::kit::words::{Words, paragraph};
use crate::ui::screens::parts::{opens, words_in};
use crate::ui::shell::Cx;

pub(super) struct About {
    facts: bool,
    presets: bool,
    playlists: bool,
}

impl Default for About {
    fn default() -> Self {
        Self { facts: true, presets: true, playlists: true }
    }
}

/// A line that says something and changes nothing.
fn fact(ui: &Ui, id: &str, name: &str, does: &str, value: &str) {
    let line = Property { id, tip: Tip::new(name, does), fixed: true, ..Property::default() };
    line.show(ui, |w, _| {
        let [x, y] = ui.cursor_screen_pos();
        text(ui, &theme::paint(), x, y, size::FIELD, w, t::TEXT, value);
        ui.dummy([w, size::FIELD]);
    });
}

/// Its name, what it is and the two things to do with it.
fn head(cx: &mut Cx<'_, '_>, row: &Item) {
    let ui = cx.ui;
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0] - 2.0 * space::EDGE;
    let mut at = y + space::EDGE;
    icons::draw(ui, icon(row), [x + space::EDGE, at]);
    ui.set_cursor_screen_pos([x + space::EDGE + size::ICON + space::ICON, at]);
    Words::Strong.show(ui, &cx.studio.fonts(), &row.title);
    at += size::ROW + space::ICON;
    ui.set_cursor_screen_pos([x + space::EDGE, at]);
    paragraph(ui, &row.about, t::LABEL, w);
    at = ui.item_rect_max()[1] + space::WORD;
    if !row.ok {
        ui.set_cursor_screen_pos([x + space::EDGE, at]);
        feedback::explain(ui, Level::Error, &format!("It does not build, {}", row.checks), w);
        at = ui.item_rect_max()[1] + space::WORD;
    }
    ui.set_cursor_screen_pos([x + space::EDGE, at]);
    let half = ((w - space::WORD) * 0.5).floor();
    if Button::new("content-about-open", "Open", "Opens its script").tone(Tone::Primary).width(half).show(ui) {
        act(cx, row, RowAction::Open);
    }
    ui.same_line_with_spacing(0.0, space::WORD);
    let off = cx.app.game_content_refusal(row, RowAction::Playtest);
    if Button::new("content-about-play", "Play", "Plays it on the open level").width(half).off(off.as_deref()).show(ui) {
        act(cx, row, RowAction::Playtest);
    }
    end_at(ui, [x, at + size::BUTTON + space::EDGE]);
}

impl About {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, row: Option<&Item>) {
        let ui = cx.ui;
        let Some(row) = row else {
            feedback::empty(ui, "content-about-none", Icon::Script, "No game type is picked", "Pick one to see what it is", None, cx.room);
            return;
        };
        scroll(ui, "##content-about", cx.room, || {
            head(cx, row);
            if opens(ui, "content-facts", "Game type", "", &mut self.facts) {
                let kind = row.kind.map_or("Not said", |k| k.row().label);
                fact(ui, "content-kind", "Based on", "The game type whose scoring and messages it starts from", kind);
                fact(ui, "content-from", "From", "Where it is kept", &row.source);
                fact(ui, "content-events", "Rules", "How many of the game's events its script answers", &row.handlers_text());
                if let Some(path) = &row.path {
                    let shown = path.file_name().unwrap_or_default().to_string_lossy();
                    fact(ui, "content-file", "File", &path.display().to_string(), &shown);
                }
            }
            if opens(ui, "content-presets", "Presets", &row.presets.len().to_string(), &mut self.presets) {
                if row.presets.is_empty() {
                    words_in(ui, "None. The lobby offers it once, as its script is.");
                }
                for (n, name) in row.presets.iter().enumerate() {
                    let line = Row::new(&format!("content-preset-{n}"), name).list().icon(Icon::Settings).does("Opens it on the game type's Presets page").show(ui);
                    if line.clicked {
                        send(cx, SetupAction::ContentPreset { id: row.id.clone(), preset: name.clone() });
                    }
                }
            }
            if opens(ui, "content-playlists", "In playlists", &row.used_by.len().to_string(), &mut self.playlists) {
                let open = cx.app.hoppers.hoppers().is_some();
                if row.used_by.is_empty() {
                    words_in(ui, if open { "None of the open playlists plays it." } else { "Open some playlists to see which of them play it." });
                }
                for at in &row.used_by {
                    words_in(ui, at);
                }
            }
        });
    }
}
