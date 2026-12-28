//! What the page's parts share: a package as the page lists it, a table that
//! keeps its head and draws the rows in sight, and what a press on a change
//! picks.

use dear_imgui_rs::{Key as K, MouseButton, Ui};

use super::command::{self, Ask};
use crate::app::App;
use crate::app::changes_rows::RowKey;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::Touch;
use crate::ui::kit::card::{self, PicturedChoice, Shot, ShotSize};
use crate::ui::kit::layout::{self, Area, Len, Pad, Stick};
use crate::ui::kit::{icon, words};
use crate::ui::kit::feedback::Level;
use crate::ui::kit::tips::{self, Tip};
use crate::ui::shell::Cx;

pub(super) use crate::ui::screens::parts::facts::{band, counted, fact};

/// A package in the list at the left.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Pack {
    pub id: String,
    pub name: String,
    /// Its changes; none for the game's own.
    pub changes: usize,
    pub on: bool,
    /// Why it is off, when it was not turned off here.
    pub why: Option<String>,
    /// The game always has it.
    pub fixed: bool,
    /// Its files are here, and not in the game.
    pub local: bool,
    /// Saves go to it.
    pub working: bool,
}

impl Pack {
    pub(super) fn unsorted(&self) -> bool {
        self.id == crate::app::patch_store::SCRATCH
    }

    /// Why nothing in it can be changed here.
    pub(super) fn why_fixed(&self) -> Option<&'static str> {
        (!self.local).then_some("It comes with the game")
    }

    /// Every package, the ones that are on in the order they load. Unsorted
    /// is one of them before anything is saved in it.
    pub(super) fn all(app: &App) -> Vec<Self> {
        let working = app.working_summary().id;
        let known = app.package_summaries();
        let mut out: Vec<Pack> = app
            .package_set()
            .listed
            .iter()
            .map(|l| {
                let of = known.iter().find(|s| s.id == l.id);
                Pack {
                    name: app.changes_name(&l.id),
                    changes: of.map_or(0, |s| s.changes),
                    on: l.on,
                    why: l.why.clone(),
                    fixed: l.always_on,
                    local: l.dir.is_some(),
                    working: l.id == working,
                    id: l.id.clone(),
                }
            })
            .collect();
        if let Some(s) = known.iter().find(|s| s.unsorted()).filter(|s| out.iter().all(|p| p.id != s.id)) {
            out.insert(0, Pack { id: s.id.clone(), name: s.name.clone(), on: true, local: true, working: s.id == working, ..Pack::default() });
        }
        out
    }
}

/// What stands where there is no value.
pub(super) const NONE: &str = "\u{2014}";

/// The part of a list that is in sight.
#[derive(Clone, Copy, Debug)]
pub(in crate::ui::screens) struct Sight([f32; 2]);

impl Sight {
    /// Of the list being drawn.
    pub(in crate::ui::screens) fn of(ui: &Ui) -> Self {
        let top = ui.window_pos()[1];
        Self([top, top + ui.window_size()[1]])
    }

    /// Whether to draw a part `high` at the cursor. One out of sight only
    /// takes its room; the next one each way is drawn, for the keyboard to
    /// go on to.
    pub(in crate::ui::screens) fn has(&self, ui: &Ui, high: f32) -> bool {
        let area = Area::here(ui, [ui.content_region_avail()[0], high]);
        let ([_, y], _) = area.corners();
        let [top, foot] = self.0;
        let near = y + 2.0 * high >= top && y - high <= foot;
        if !near {
            area.draw(ui, |_| ());
        }
        near
    }

    /// Scroll until the part `high` at the cursor is in sight.
    pub(in crate::ui::screens) fn bring(&self, ui: &Ui, high: f32) {
        let ([_, y], _) = Area::here(ui, [0.0, high]).corners();
        let [top, foot] = self.0;
        if y - size::BAND < top {
            ui.set_scroll_y((ui.scroll_y() + y - size::BAND - top).max(0.0));
        } else if y + high > foot {
            ui.set_scroll_y(ui.scroll_y() + y + high - foot);
        }
    }
}

/// The package shelf has six columns when there is room, even with a filtered
/// result. Give every row the same widths as the first.
pub(in crate::ui::screens) fn shelf(ui: &Ui, width: f32, count: usize, draw: impl FnMut(usize, Area)) -> usize {
    let gap = space::word();
    let across = layout::tile_columns(width, card::CARD[0], gap, 6);
    let wide = ((width - gap * (across - 1) as f32) / across as f32).floor();
    let tile = [wide, Shot::pick_height_as(wide, ShotSize::Shelf)];
    layout::flow(ui, width, [gap; 2], &vec![tile; count], draw);
    across
}

/// One level's thumbnail, name and coverage in a package inspector.
pub(in crate::ui::screens) fn level(
    cx: &mut Cx<'_, '_>, width: f32, atlas_key: &str, map: &str,
    status: &str, detail: &str, mark: Option<Level>,
) {
    let ui = cx.ui;
    let art = cx.app.campaign_level_picture("halo2", map);
    let picture = art.as_ref().and_then(|art| {
        cx.studio.map_list.picture(cx.gpu, atlas_key, art)
            .map(|texture| (texture, [art.width, art.height]))
    });
    let name = cx.app.name_of_map(map);
    let tip = Tip::new(&name, status).note(detail).picture(picture.map(|(texture, _)| texture));
    let [picture_w, picture_h] = size::RECENT_PICTURE;
    let columns = [Len::Is(picture_w), Len::REST, Len::Is(size::ICON)];
    Area::here(ui, [width, PicturedChoice::Recent.height()]).draw(ui, |row| {
        let cells = row.pad(Pad::sides(space::edge(), 0.0)).columns(&columns, space::edge());
        let [shot, words_here, badge] = cells.as_slice() else { return };
        shot.stick(Stick::Centre, [shot.width(), picture_h]).draw(ui, |photo| {
            let (a, b) = photo.corners();
            let dl = crate::theme::paint();
            card::picture::preview(ui, &dl, a, b, picture, icon::Icon::Level);
            crate::ui::kit::touch::line(&dl, a, b, crate::ui::kit::tokens::LINE);
        });
        let [title, caption] = words_here.two_lines();
        title.draw(ui, |line| {
            words::body(ui, words::fit(ui, &name, line.width()));
            tips::last(ui, &tip);
        });
        caption.draw(ui, |line| {
            let _font = words::push_caption(ui);
            words::readout(ui, &words::fit(ui, status, line.width()), None);
            tips::last(ui, &tip);
        });
        if let Some(mark) = mark {
            let (at, _) = badge.stick(Stick::Centre, [size::ICON; 2]).corners();
            icon::draw(ui, mark.icon(), at);
        }
        let ([x, _], [_, bottom]) = row.corners();
        crate::ui::kit::bar::bottom_border([x, bottom], row.width());
    });
}

/// The one `by` places from `from` in `all`, the ends kept; the first when
/// `from` is not there.
pub(in crate::ui::screens) fn beside<'a, T: PartialEq>(all: &'a [T], from: Option<&T>, by: isize) -> Option<&'a T> {
    let Some(at) = from.and_then(|f| all.iter().position(|a| a == f)) else { return all.first() };
    all.get(at.saturating_add_signed(by).min(all.len() - 1))
}

/// The row that has the keyboard's ring.
#[derive(Default)]
pub(in crate::ui::screens) struct Ring(Option<String>);

impl Ring {
    /// Whether `on`, row `id`, is what the person now points at: pressed, or
    /// reached with the keyboard.
    pub(in crate::ui::screens) fn came(&mut self, on: &Touch, id: &str) -> bool {
        let came = on.focused && self.0.as_deref() != Some(id);
        if on.focused {
            self.0 = Some(id.to_owned());
        }
        came || on.clicked
    }
}

/// What a press, a menu or a key on row `id`, which is `key`, asks. `all`
/// are the ones listed, in their order.
pub(super) fn act(cx: &mut Cx<'_, '_>, on: &Touch, id: &str, key: &RowKey, all: &[RowKey], ring: &mut Ring) -> Option<Ask> {
    let ui = cx.ui;
    let io = ui.io();
    let page = &mut cx.app.changes_page;
    if ring.came(on, id) {
        if io.key_shift() {
            page.pick_to(key.clone(), all);
        } else if on.clicked && (io.key_super() || io.key_ctrl()) {
            page.pick_also(key.clone());
        } else {
            page.pick(Some(key.clone()));
        }
    }
    if on.asks_menu(ui) && !page.is_picked(key) {
        page.pick(Some(key.clone()));
    }
    let mut ask = None;
    if let Some(_menu) = crate::ui::kit::menu::context(ui, id, on) {
        ask = command::menu(cx);
    }
    let twice = on.hovered && ui.is_mouse_double_clicked(MouseButton::Left);
    if twice || on.key(ui, K::Enter) {
        ask = Some(Ask::Open(key.clone()));
    }
    if on.key(ui, K::Delete) {
        ask = Some(Ask::TakeOut(command::Picked::of(cx).keys));
    }
    ask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyboard_stops_at_the_ends() {
        let all = [1, 2, 3];
        assert_eq!(beside(&all, None, 1), Some(&1));
        assert_eq!(beside(&all, Some(&1), 1), Some(&2));
        assert_eq!(beside(&all, Some(&3), 1), Some(&3));
        assert_eq!(beside(&all, Some(&1), -1), Some(&1));
        assert_eq!(beside(&all, Some(&9), -1), Some(&1), "one that is gone starts again");
        assert_eq!(beside::<i32>(&[], None, 1), None);
    }
}
