//! The wide picture shown on the Sharing listing.

use std::path::Path;

use serde_json::Value;

use super::{PICTURE, Pictures, picture_menu};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Button;
use crate::ui::kit::card::Shot;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu;
use crate::ui::kit::popup_anchor::Rect;
use crate::ui::kit::tips::Tip;
use crate::ui::shell::Cx;

/// The visible part of a writable listing picture, in ImGui points.
pub(super) struct PictureTarget {
    pub(super) package: String,
    pub(super) rect: Rect,
}

impl PictureTarget {
    pub(super) fn at(&self, read: &Value, point: [f32; 2]) -> Option<&str> {
        (read["editable"] == true
            && read["id"] == self.package.as_str()
            && (0..2).all(|axis| self.rect.min[axis] <= point[axis] && point[axis] < self.rect.max[axis]))
            .then_some(self.package.as_str())
    }
}

pub(super) fn picture(cx: &mut Cx<'_, '_>, pictures: &mut Pictures, read: &Value) -> Option<PictureTarget> {
    let ui = cx.ui;
    let (dir, image) = (read["dir"].as_str(), read["package"]["image"].as_str());
    let picture = dir.zip(image).and_then(|(dir, image)| pictures.file(cx, dir, image));
    let off = (read["editable"] != true).then_some("It comes with the game");
    let width = ui.content_region_avail()[0].max(1.0);
    let height = (width * 0.38).min(cx.room[1] * 0.58).max(1.0);
    let tip = Tip::new("Picture", "Change it here, or drop a PNG or JPEG up to 512 KB");
    let picture = Shot { id: "package-listing-picture", tip, note: "", picture, icon: Icon::Picture, off };
    let on = picture.alone(ui, [width, height]);

    let caption = image.map_or_else(String::new, |file| {
        let bytes = dir.and_then(|folder| hostfs::metadata(Path::new(folder).join(file)).ok());
        match bytes {
            Some(info) => format!("{file}   {} KB", info.len().div_ceil(1024)),
            None => file.to_owned(),
        }
    });
    let text_w = ui.calc_text_size(&caption)[0].ceil();
    let button_w = bar::action_width(ui, "Change picture", crate::ui::kit::button::ButtonKind::Secondary)
        + crate::ui::kit::tokens::size::ICON;
    if off.is_none() && (on.clicked || on.asks_menu(ui)) {
        menu::open_at(ui, PICTURE, Some(Rect {
            min: [on.min[0], on.max[1]],
            max: [on.min[0] + button_w, on.max[1]],
        }));
    }
    let right_w = if text_w + button_w < width { text_w } else { 0.0 };
    bar::pane_tools(ui, width, right_w, |end| match end {
        End::Left => {
            if Button::new("package-listing-picture-menu", "Change picture", "Pick a file, use a view or remove the picture")
                .icon(Icon::Picture).off(off).show(ui)
            {
                menu::open_below(ui, PICTURE, false);
            }
        }
        End::Right if right_w > 0.0 => bar::said(ui, &caption),
        End::Right => {}
    });
    picture_menu(cx, read);

    let package = read["id"].as_str().filter(|id| !id.is_empty() && off.is_none())?;
    let origin = ui.window_pos();
    let room = ui.window_size();
    let rect = Rect {
        min: [0, 1].map(|axis| on.min[axis].max(origin[axis])),
        max: [0, 1].map(|axis| on.max[axis].min(origin[axis] + room[axis])),
    };
    (rect.min[0] < rect.max[0] && rect.min[1] < rect.max[1]).then(|| PictureTarget { package: package.to_owned(), rect })
}
