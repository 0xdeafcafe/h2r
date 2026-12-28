//! The wide picture shown on the Sharing listing.

use std::path::Path;

use serde_json::Value;

use super::{PICTURE, Pictures, picture_menu};
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::Shot;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Pad, Stick};
use crate::ui::kit::menu;
use crate::ui::kit::popup_anchor::Rect;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{still, text};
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

pub(super) fn picture(cx: &mut Cx<'_, '_>, pictures: &mut Pictures, read: &Value, area: Area) -> Option<PictureTarget> {
    let ui = cx.ui;
    let (dir, image) = (read["dir"].as_str(), read["package"]["image"].as_str());
    let picture = dir.zip(image).and_then(|(dir, image)| pictures.file(cx, dir, image));
    let off = (read["editable"] != true).then_some("It comes with the game");
    let tip = Tip::new("Picture", "Change it here, or drop a PNG or JPEG up to 512 KB");
    let picture = Shot { id: "package-listing-picture", tip, note: "", picture, icon: Icon::Picture, off };
    let on = picture.alone(ui, area.size());

    let caption = image.map_or_else(String::new, |file| {
        let bytes = dir.and_then(|folder| hostfs::metadata(Path::new(folder).join(file)).ok());
        match bytes {
            Some(info) => format!("{file}   {} KB", info.len().div_ceil(1024)),
            None => file.to_owned(),
        }
    });
    let button = Button::new("package-listing-picture-menu", "Change picture", "Pick a file, use a view or remove the picture")
        .icon(Icon::Picture).tone(Tone::Ghost).big().off(off);
    let button_w = button.natural(ui);
    let inset = space::edge();
    let inside = area.pad(Pad::all(inset));
    let action = inside.stick(Stick::BottomLeft, [button_w, size::CHIP]);
    let change = action.draw(ui, |action| {
        let mut change = false;
        still(ui, "package-listing-picture-actions", action.size(), || {
            bar::plate(ui, action.size());
            change = button.show(ui);
        });
        change
    }).unwrap_or(false);
    let caption_w = ui.calc_text_size(&caption)[0].ceil() + 2.0 * inset;
    if !caption.is_empty() && button_w + caption_w + inset <= inside.width() {
        inside.stick(Stick::BottomRight, [caption_w, size::CHIP]).draw(ui, |tag| {
            bar::plate(ui, tag.size());
            let text_area = tag.pad(Pad::sides(inset, 0.0));
            let ([x, y], _) = text_area.corners();
            text(ui, &theme::paint(), x, y, text_area.height(), text_area.width(), t::TEXT, &caption);
        });
    }
    if off.is_none() && (change || on.clicked || on.asks_menu(ui)) {
        let (min, max) = action.corners();
        menu::open_at(ui, PICTURE, Some(Rect { min, max }));
    }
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
