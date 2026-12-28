//! A wide preview needs more room than a list row's square icon.
//! Keep the list's selection, hover colours and keyboard ring.
use super::*;
use crate::ui::kit::row::{Row, row_fill, row_lit};
use crate::ui::kit::touch::{Touch, fill, label, mid, text, tight, touch};
use crate::ui::kit::words::fit_key;

pub(super) fn follow(ui: &Ui, following: bool, cursor: bool) -> bool {
    Row::new("menu-bsp-follow", "Follow me")
        .tick(following)
        .selected(cursor, false)
        .does("Follow the game, shot, selection or camera")
        .pick(ui)
        .clicked
}

impl Region<'_> {
    pub(super) fn show(&self, ui: &Ui, current: Option<u16>, pointer: bool, choice: &mut Choice) {
        let height = t::size::dialog_row();
        let tip = Tip::new(&self.name, "Go here and hold until Follow me is on again").beside();
        let id = label(&self.name, &format!("menu-bsp-pick-{}", self.index));
        let on = tight(ui, || touch(ui, &id, [ui.content_region_avail()[0].max(1.), height], &tip));
        if on.hovered && pointer {
            choice.hover = Some(self.index);
            choice.frame = Some(self.index);
        }
        if on.clicked {
            choice.pick = Some(self.index);
        }
        if !ui.is_item_visible() { return; }

        let here = Some(self.index) == current;
        let preview = Some(self.index) == choice.hover;
        let face = Touch { hovered: pointer && on.hovered, focused: !pointer && preview, ..on };
        let lit = row_lit(&face, here, true);
        let dl = theme::paint();
        let background = if preview && !lit { t::ROW_HOVER } else { row_fill(&face, here, true) };
        fill(&dl, on.min, on.max, background);

        let [x, y] = on.min;
        let h = height - 2.;
        let left = x + t::space::icon();
        let top = mid(y, height, h);
        let right = left + 3. * h;
        let (a, b) = ([left, top], [right, top + h]);
        fill(&dl, a, b, t::WELL);
        if let Some(texture) = self.picture {
            dl.image(texture, a, b, [0.; 2], [1.; 2], theme::IMAGE);
        }
        let name_x = right + t::space::word();
        let room = (on.max[0] - name_x - t::space::icon()).max(0.);
        let name = fit_key(ui, &self.name, room);
        text(ui, &dl, name_x, y, height, room, if lit { t::ON_SELECTED } else { t::TEXT }, &name);
        face.ring(ui, &dl, lit);
    }
}
