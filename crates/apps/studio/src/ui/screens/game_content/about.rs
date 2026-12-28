//! What the picked game type is: its words, whether it builds, its presets
//! and the playlists that play it.

use super::{act, icon, send};
use crate::app::game_setup::SetupAction;
use crate::app::game_setup::game_content::{Row as Item, RowAction};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::{self as icons, Icon};
use crate::ui::kit::layout::{self, Area, Column, Len, Pad, Stick};
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words::{Words, paragraph};
use crate::ui::screens::parts::{fact, opens, words_in};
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

/// Its name, what it is and the two things to do with it.
fn head(cx: &mut Cx<'_, '_>, column: &mut Column<'_>, row: &Item) {
    let ui = cx.ui;
    column.inset(Pad::all(space::EDGE), |head| {
        head.put(|width| {
            layout::across(ui, [width, size::ROW], &[Len::Is(size::ICON), Len::REST], space::ICON, |n, cell| {
                if n == 0 {
                    icons::draw(ui, icon(row), cell.stick(Stick::Centre, [size::ICON; 2]).corners().0);
                } else {
                    Words::Strong.show(ui, &cx.studio.fonts(), &crate::ui::kit::words::fit(ui, &row.title, cell.width()));
                }
            });
        });
        head.gap(space::ICON);
        head.put(|width| paragraph(ui, &row.about, t::LABEL, width));
        head.gap(space::WORD);
        if !row.ok {
            head.put(|width| feedback::explain(ui, Level::Error, &format!("It does not build, {}", row.checks), width));
        }
        let off = cx.app.game_content_refusal(row, RowAction::Playtest);
        let acts = [
            (Button::new("content-about-open", "Open", "Opens its script").tone(Tone::Primary), RowAction::Open),
            (Button::new("content-about-play", "Play", "Plays it on the open level").off(off.as_deref()), RowAction::Playtest),
        ];
        head.put(|width| layout::across(ui, [width, size::button()], &[Len::REST; 2], space::WORD, |n, cell| {
            let (button, action) = acts[n];
            if button.width(cell.width()).show(ui) {
                act(cx, row, action);
            }
        }));
    });
}

impl About {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, row: Option<&Item>) {
        let ui = cx.ui;
        let Some(row) = row else {
            feedback::empty(ui, "content-about-none", Icon::Script, "No game type is picked", "Pick one to see what it is", None, cx.room);
            return;
        };
        Area::here(ui, cx.room).scroll(ui, "##content-about", |column| {
            head(cx, column, row);
            column.put(|_| self.sections(cx, row));
        });
    }

    fn sections(&mut self, cx: &mut Cx<'_, '_>, row: &Item) {
        let ui = cx.ui;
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
    }
}
