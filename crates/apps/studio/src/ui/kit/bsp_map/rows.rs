//! A wide preview needs more room than a list row's square icon.
//! Keep the list's selection, hover colours and keyboard ring.
use super::*;
use crate::ui::kit::feedback::badge;
use crate::ui::kit::layout::Stick;
use crate::ui::kit::row::{Row, row_fill, row_lit};
use crate::ui::kit::touch::{Touch, fill, label, text, tight, touch};
use crate::ui::kit::words::fit_key;

pub(super) fn follow(ui: &Ui, following: bool, cursor: bool) -> bool {
    Row::new("menu-bsp-follow", "Follow me")
        .tick(following)
        .selected(cursor, false)
        .does("Follow the game, shot, selection or camera")
        .list()
        .pitch(t::size::MENU_ROW)
        .show(ui)
        .clicked
}

// The atlas prepares a 120 × 40 crop. Keep its aspect ratio alongside
// the same marker column as the Follow me tick.
const ART: [f32; 2] = [3.0 * t::size::FIELD, t::size::FIELD];
pub(super) const LEADING: f32 = t::size::ICON + ART[0] + 2.0 * t::space::WORD + 2.0 * t::space::ICON;

impl Region<'_> {
    pub(super) fn show(&self, ui: &Ui, current: Option<u16>, pointer: bool, choice: &mut Choice) {
        let height = t::size::MENU_ROW;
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
        let lit = row_lit(&face, here, false);
        let dl = theme::paint();
        let background = if preview && !here && !lit { t::ROW_HOVER } else { row_fill(&face, here, false) };
        fill(&dl, on.min, on.max, background);

        let row = Area::new(on.min, [on.max[0] - on.min[0], height]).pad(Pad::sides(t::space::ICON, 0.0));
        let cells = row.columns(&[Len::Is(t::size::ICON), Len::Is(ART[0]), Len::REST], t::space::WORD);
        if here {
            let (centre, _) = cells[0].stick(Stick::Centre, [0.0; 2]).corners();
            badge::dot(&dl, centre, 2.5, theme::ink(if lit { t::ON_SELECTED } else { t::LINK }), true);
        }
        let (a, b) = cells[1].stick(Stick::Centre, ART).corners();
        fill(&dl, a, b, t::WELL);
        if let Some(texture) = self.picture {
            dl.image(texture, a, b, [0.; 2], [1.; 2], theme::IMAGE);
        }
        let ([x, y], _) = cells[2].corners();
        let room = cells[2].width();
        let name = fit_key(ui, &self.name, room);
        text(ui, &dl, x, y, height, room, if lit { t::ON_SELECTED } else { t::TEXT }, &name);
        face.ring(ui, &dl, lit);
    }
}
