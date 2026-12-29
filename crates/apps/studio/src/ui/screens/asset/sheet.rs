//! The model sheet: the same thing from its left, front, top and back, and
//! its real size, set by dragging a line along something whose length is
//! known.

use asset_flow::doc::UNITS_PER_METRE;
use asset_flow::{Asset, Sheet, View};

use super::concept::{fitted, picture_file};
use super::{act, nothing, say};
use crate::app::asset_docs::AssetAction;
use crate::app::file_pictures::Seen;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::field::Number;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Pad};
use crate::ui::kit::marks::Over;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::screens::model::parts::property;
use crate::ui::shell::Cx;

/// How long a line may be said to be, in metres.
const METRES: [f32; 2] = [0.01, 500.0];

#[derive(Default)]
pub(super) struct SheetPage {
    /// The line dragged on the picture, in its pixels.
    line: Option<[[f32; 2]; 2]>,
    held: bool,
    metres: f32,
    /// The sheet's scale the line and its length were last taken from.
    said: f32,
}

fn view_words(view: View) -> &'static str {
    match view {
        View::Left => "Left",
        View::Front => "Front",
        View::Top => "Top",
        View::Back => "Back",
    }
}

impl SheetPage {
    /// A sheet that has its size shows it as the line along its left view,
    /// until another is dragged.
    fn known(&mut self, sheet: &Sheet) {
        if self.said == sheet.scale {
            return;
        }
        self.said = sheet.scale;
        let left = sheet.views.get(&View::Left).filter(|_| sheet.scale > 0.0);
        let Some([x, y, w, h]) = left.map(|view| view.map(|v| v as f32)) else {
            (self.line, self.metres) = (None, 0.0);
            return;
        };
        let level = y + h / 2.0;
        self.line = Some([[x, level], [x + w, level]]);
        self.metres = w * sheet.scale / UNITS_PER_METRE;
    }

    pub(super) fn document(&mut self, cx: &mut Cx<'_, '_>, id: u64, area: Area) {
        let ui = cx.ui;
        let Some(sheet) = cx.app.asset_docs.get(id).ok().and_then(|o| o.asset().concept.sheet.clone()) else { return };
        let picture = match cx.app.asset_picture_seen(id, &sheet.picture) {
            Seen::Is(picture) => picture,
            Seen::Reading => return super::reads(ui, area),
            Seen::Unreadable => {
                return nothing(ui, area, Icon::Picture, "The sheet does not read", "Make it again, or bring in another");
            }
        };
        self.known(&sheet);
        let size = [picture.width as f32, picture.height as f32];
        fitted(area, [picture.width, picture.height]).draw(ui, |area| {
            let texture = cx.studio.map_list.picture(cx.gpu, &format!("asset-{id}-sheet"), &picture);
            let tip = Tip::new("The model sheet", "Drag along something whose length you know");
            let hit = Stage { id: "asset-sheet", tip, picture: texture, icon: Icon::Picture, words: "", busy: false }.show_as(ui, area.size(), &[], None);
            let (corner, _) = area.corners();
            let mouse = ui.io().mouse_pos();
            let at = [0, 1].map(|i| ((mouse[i] - corner[i]) / area.size()[i].max(1.0)).clamp(0.0, 1.0) * size[i]);
            if hit.touch.pressed {
                (self.line, self.held) = (Some([at, at]), true);
            } else if self.held && hit.touch.held {
                if let Some(line) = &mut self.line {
                    line[1] = at;
                }
            } else {
                self.held = false;
            }
            let over = Over::new(corner, area.size());
            let uv = |p: [f32; 2]| [0, 1].map(|i| p[i] / size[i]);
            let mut names = Vec::new();
            for (view, [x, y, w, h]) in &sheet.views {
                let (a, b) = ([*x as f32, *y as f32], [(x + w) as f32, (y + h) as f32]);
                let round = [a, [b[0], a[1]], b, [a[0], b[1]], a].map(uv);
                over.dashed(&[[round[0], round[1]], [round[1], round[2]], [round[2], round[3]], [round[3], round[4]]], t::STAGE_LINK);
                names.push((view_words(*view).to_owned(), uv(a)));
            }
            over.points(ui, &names, None);
            match self.line {
                Some([a, b]) if a != b => {
                    over.lines(&[[uv(a), uv(b)]], t::STAGE_GOLD, true);
                    over.dots(&[uv(a), uv(b)], t::STAGE_GOLD);
                }
                _ => over.hint(ui, "Drag along something whose length you know, a door or the whole thing"),
            }
            if sheet.scale > 0.0 && let Some([_, _, w, _]) = sheet.views.get(&View::Left) {
                over.facts(ui, "Its real size", &format!("{:.2} m long", *w as f32 * sheet.scale / UNITS_PER_METRE));
            }
        });
    }

    /// Whether the sheet is to be shown.
    pub(super) fn side(&mut self, cx: &mut Cx<'_, '_>, id: u64, asset: &Asset) -> bool {
        let ui = cx.ui;
        let mut show = false;
        let sheet = asset.concept.sheet.as_ref();
        let none = asset.picture().is_none().then(|| "Pick a picture first".to_owned());
        let off = none.or_else(|| cx.app.asset_pictures_off());
        layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |column| {
            column.gap(space::EDGE);
            let make = Button::new("asset-make-sheet", if sheet.is_some() { "Draw them again" } else { "Draw it from each side" }, "Makes one picture of its left, front, top and back from the one you picked");
            let first = asset.picture().is_some() && sheet.is_none();
            if column.put(|w| make.tone(if first { Tone::Primary } else { Tone::Plain }).width(w).off(off.as_deref()).show(ui)) {
                act(cx, AssetAction::Sheet(id));
            }
            if column.put(|w| Button::new("asset-own-sheet", "Use mine instead", "A picture with its left and front over its top and back").width(w).show(ui))
                && let Some(path) = picture_file(cx, "Use a model sheet")
            {
                act(cx, AssetAction::OwnSheet { id, path });
            }
        }));
        let Some(sheet) = sheet else {
            say(ui, "AI builds the model from these. A model you import or build needs none.");
            return false;
        };
        self.known(sheet);
        let missing: Vec<_> = sheet.missing().into_iter().map(view_words).collect();
        if !missing.is_empty() {
            say(ui, &format!("Nothing was found where these go: {}. Draw them again.", missing.join(", ")));
        }
        let line = self.line.filter(|[a, b]| a != b);
        let tip = Tip::new("This long", "How long the line you dragged is on the real thing");
        property(ui, "asset-metres", tip, "", None, |w| {
            Number::new("asset-metres-field", tip, w).step(0.01, 2).unit("m").ends(METRES).show(ui, &mut self.metres);
        });
        let off = if line.is_none() { Some("Drag a line on the sheet first") } else if self.metres < METRES[0] { Some("Say how long the line is") } else { None };
        layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |column| {
            column.gap(space::EDGE);
            let set = Button::new("asset-set-size", "Set its real size", "Every view and the model take their size from this line");
            if column.put(|w| set.width(w).off(off).show(ui)) && let Some([from, to]) = line {
                act(cx, AssetAction::Scale { id, from, to, metres: self.metres });
            }
            if line.is_none() && column.put(|w| Button::new("asset-show-sheet", "Show the sheet", "Shows it in the middle, to drag a line on").width(w).show(ui)) {
                show = true;
            }
        }));
        if sheet.scale > 0.0 && let Some(long) = asset.concept.length {
            say(ui, &format!("It is {:.2} m long.", long / UNITS_PER_METRE));
        }
        show
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn a_sheet_with_a_size_has_it_on_the_line() {
        let mut sheet = Sheet { picture: "sheet.png".into(), views: BTreeMap::from([(View::Left, [16, 20, 115, 46])]), scale: 0.0 };
        let mut page = SheetPage::default();
        page.metres = 3.0;
        page.known(&sheet);
        assert_eq!((page.line, page.metres), (None, 3.0), "what was typed first stays");
        sheet.scale = 2.0 * UNITS_PER_METRE / 115.0;
        page.known(&sheet);
        assert_eq!(page.line, Some([[16.0, 43.0], [131.0, 43.0]]));
        assert!((page.metres - 2.0).abs() < 1e-4);
        page.metres = 5.0;
        page.known(&sheet);
        assert_eq!(page.metres, 5.0, "and so does what is typed after");
        sheet.scale = 0.0;
        page.known(&sheet);
        assert_eq!((page.line, page.metres), (None, 0.0), "Undo took its size");
    }
}
