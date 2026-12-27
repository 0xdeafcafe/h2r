//! The pictures of a folder: each screen as it stands when it opens, with
//! what the checks found on it. They are drawn a few a frame, those in view
//! first.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use dear_imgui_rs::{Key, MouseButton};

use super::{open, same};
use crate::app::map_pack::Picture;
use crate::app::ui_screens::gallery::{Section, Tile};
use crate::app::{Action, Pick};
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tile::Plate;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::{end_at, scroll};
use crate::ui::shell::Cx;

/// What a frame may spend drawing pictures.
const BUDGET: Duration = Duration::from_millis(12);
/// What the GPU has them as, and how many before those out of view go.
const KEY: &str = "ui-screens/";
const KEEP: usize = 256;
const GAP: f32 = space::WORD;

pub(super) const SIZES: [(&str, &str); 2] = [("Small", "Many small pictures"), ("Large", "A few large ones")];
pub(super) const ZOOMS: [f32; 2] = [0.55, 0.9];
/// The least a picture is wide at a zoom of 1.
const WIDE: f32 = 320.0;

/// Which of [`SIZES`] a zoom is.
pub(super) fn size_of(zoom: f32) -> usize {
    usize::from(zoom > (ZOOMS[0] + ZOOMS[1]) * 0.5)
}

#[derive(Default)]
pub(super) struct Grid {
    /// The pictures sent to the GPU, by the number of their drawing.
    sent: HashMap<u64, Arc<Picture>>,
    /// The folders folded away.
    shut: HashSet<String>,
}

impl Grid {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, sections: &[Section], reveal: &mut bool) {
        // Before anything of this frame is drawn with them.
        if self.sent.len() > KEEP {
            cx.studio.map_list.forget(cx.gpu, KEY);
            self.sent.clear();
        }
        let mut wanted = Vec::new();
        let room = cx.room;
        scroll(cx.ui, "##ui-screens-grid", room, || {
            for section in sections {
                self.section(cx, section, &mut wanted, reveal);
            }
        });
        if !wanted.is_empty() {
            cx.app.ui_screens.draw_thumbs(&wanted, BUDGET);
            crate::perf::keep_drawing("ui-screens");
        }
    }

    fn section(&mut self, cx: &mut Cx<'_, '_>, section: &Section, wanted: &mut Vec<Pick>, reveal: &mut bool) {
        let ui = cx.ui;
        if !section.title.is_empty() {
            let mut shown = !self.shut.contains(&section.title);
            let id = format!("ui-folder-{}", section.title);
            if form::band(ui, &id, &section.title, &section.tiles.len().to_string(), &mut shown) {
                if shown {
                    self.shut.remove(&section.title)
                } else {
                    self.shut.insert(section.title.clone())
                };
            }
            if !shown {
                return;
            }
        }
        let least = WIDE * cx.app.ui_screens.gallery.zoom;
        let [x, y] = ui.cursor_screen_pos();
        let room = ui.content_region_avail()[0] - GAP;
        let across = ((room / (least + GAP)) as usize).max(1);
        let width = (room / across as f32 - GAP).max(1.0).floor();
        let step = Plate::height(width) + GAP;
        for (n, tile) in section.tiles.iter().enumerate() {
            let cell = [(n % across) as f32, (n / across) as f32];
            ui.set_cursor_screen_pos([x + GAP + cell[0] * (width + GAP), y + GAP + cell[1] * step]);
            self.tile(cx, tile, width, wanted, reveal);
        }
        end_at(ui, [x, y + GAP + section.tiles.len().div_ceil(across) as f32 * step]);
    }

    fn tile(&mut self, cx: &mut Cx<'_, '_>, tile: &Tile, width: f32, wanted: &mut Vec<Pick>, reveal: &mut bool) {
        let ui = cx.ui;
        let states = cx.app.ui_screens.gallery.states;
        let pick = cx.app.ui_screens.pick.as_ref();
        let on = pick.is_some_and(|p| if states { *p == tile.pick } else { same(p, &tile.pick) });
        let (mut picture, mut nothing, mut mark, mut does) = (None, "", None, "Shows it at the right. A double press opens it".to_owned());
        let in_view = ui.is_rect_visible([width, Plate::height(width)]);
        match cx.app.ui_screens.gallery.thumb(&tile.pick) {
            None => {
                nothing = "Being drawn";
                if in_view {
                    wanted.push(tile.pick.clone());
                }
            }
            Some(thumb) => {
                match &thumb.canvas {
                    Some(c) if in_view => {
                        let sent = self.sent.entry(thumb.id).or_insert_with(|| Arc::new(Picture { width: c.width, height: c.height, rgba: c.rgba.clone() }));
                        picture = cx.studio.map_list.picture(cx.gpu, &format!("{KEY}{}", thumb.id), sent);
                    }
                    Some(_) => {}
                    None => nothing = "It could not be drawn",
                }
                if let Some(why) = &thumb.error {
                    does.clone_from(why);
                }
                if thumb.findings > 0 {
                    mark = Some((Icon::Warning, thumb.findings.to_string()));
                    does = thumb.found.join("\n");
                }
            }
        }
        let id = format!("ui-screen-{}", tile.name);
        let mark = mark.as_ref().map(|(icon, words)| (*icon, words.as_str()));
        let hit = Plate { id: &id, tip: Tip::new(&tile.label, &does).note(&tile.name).key(Bound::Own("Return")), picture, nothing, mark, selected: on }.show(ui, width);
        if on && std::mem::take(reveal) && !in_view {
            ui.set_scroll_here_y(0.5);
        }
        if hit.clicked && !on {
            cx.actions.push(Action::UiPick(tile.pick.clone()));
        }
        let mut go = (hit.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || hit.key(ui, Key::Enter);
        if let Some(_menu) = menu::context(ui, &id, &hit) {
            go |= MenuRow::new("ui-screen-open", "Open").icon(Icon::Open).does("Shows its pieces, to move and change them").show(ui);
            if MenuRow::new("ui-screen-copy", "Copy its name").icon(Icon::Duplicate).does("Puts it on the clipboard").show(ui) {
                crate::ui::console::copy_text(ui, &tile.name);
            }
        }
        if go {
            // The state it is shown in stays, when it is the one picked.
            let pick = cx.app.ui_screens.pick.clone().filter(|_| on).unwrap_or_else(|| tile.pick.clone());
            open(cx, &pick);
        }
    }
}
