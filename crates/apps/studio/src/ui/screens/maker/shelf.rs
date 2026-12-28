//! The pictures already in Make's destination package.

mod pictures;

use std::sync::{Arc, Weak};

use ::workspace::GameSet;

use self::pictures::{Destination, PackagePicture};
use crate::app::Action;
use crate::ui::kit::{bar, focus, touch, words};
use crate::ui::kit::button::Button;
use crate::ui::kit::card::picture::preview as draw_preview;
use crate::ui::kit::layout::{Area, Dock, Len, Pad, Stick};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::screens::parts::leaf;
use crate::ui::shell::Cx;

/// Pictures and the package action share a single strip.
pub(super) const HEIGHT: f32 = size::FORM_INLINE_MIN;
const TEXTURES: &str = "maker-shelf/";
const OPEN_PACKAGE: &str = "maker-shelf-package";

#[derive(Default)]
pub(super) struct Shelf {
    package: String,
    read: Weak<GameSet>,
    destination: Option<Destination>,
}

impl Shelf {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let package = cx.app.staged_package();
        let set = cx.app.package_set();
        let read = Arc::downgrade(&set);
        if self.package != package || !self.read.ptr_eq(&read) {
            self.destination = Destination::read(&set, &package);
            self.package = package;
            self.read = read;
            cx.studio.map_list.forget(cx.gpu, TEXTURES);
        }

        let ui = cx.ui;
        let destination = self.destination.as_ref();
        let does = destination.map_or_else(|| "Shows the destination package".to_owned(), |to| {
            format!("Shows the destination package, {}", to.name)
        });
        let open = Button::new(OPEN_PACKAGE, "Open package", &does)
            .icon(Icon::Package)
            .key(Bound::Focused("Return"))
            .off(destination.is_none().then_some("Choose an existing destination package first"));
        let mut dock = Dock::new(ui, Area::here(ui, cx.room).pad(Pad::all(space::EDGE)));
        let mut open_package = false;
        dock.gap(space::EDGE).right(Len::Is(open.natural(ui)), |right| {
            right.stick(Stick::Centre, [right.width(), size::button()]).draw(ui, |slot| {
                open_package = open.width(slot.width()).show(ui);
            });
        });
        if open_package {
            cx.actions.push(Action::OpenAsset {
                asset: format!("package:{}", self.package),
                map: None,
            });
            return;
        }
        let mut asked = None;
        dock.fill(|strip| {
            let Some(destination) = destination else {
                return words::readout(ui, "No destination package yet", None);
            };
            let Some(pictures) = &destination.pictures else {
                return words::readout(ui, "Could not read the package's pictures", None);
            };
            if pictures.is_empty() {
                return words::readout(ui, "Keep a picture to see it here.", None);
            }
            let child = format!("##maker-shelf-{}", self.package);
            touch::across(ui, &child, strip.size(), || {
                let height = size::VALUE_ROW_NUMBER.min(ui.content_region_avail()[1]).max(1.0);
                for (at, picture) in pictures.iter().enumerate() {
                    if at > 0 {
                        bar::next(ui);
                    }
                    let card = Area::here(ui, [size::LEFT.0, height]);
                    if let Some(action) = picture_card(cx, picture, card) {
                        asked = Some((at, action));
                    }
                }
            });
        });
        if let Some((at, action)) = asked
            && let Some(destination) = destination
            && let Some(pictures) = &destination.pictures
        {
            let picture = &pictures[at];
            let (done, why) = match action {
                Ask::Open => (
                    picture.open(cx.app, &self.package, &destination.dir),
                    "Could not open the package picture",
                ),
                Ask::Blank => (
                    picture.blank(cx.app, &self.package, &destination.dir),
                    "Could not make a blank picture",
                ),
            };
            if let Err(detail) = done {
                cx.app.log_only(detail);
                cx.app.error(why);
            }
        }
    }
}

enum Ask {
    Open,
    Blank,
}

fn picture_card(cx: &mut Cx<'_, '_>, picture: &PackagePicture, card: Area) -> Option<Ask> {
    let ui = cx.ui;
    let id = format!("maker-shelf-picture-{}", picture.index);
    let visible = ui.is_rect_visible(card.size());
    if visible {
        picture.read_preview();
    }
    let preview = picture.preview();
    let texture = preview.filter(|_| visible).and_then(|preview| {
        cx.studio.map_list.picture(cx.gpu, &format!("{TEXTURES}{}", picture.index), &preview.thumbnail)
    });
    let note = preview.map_or_else(|| "Picture unavailable".to_owned(), |preview| {
        let [w, h] = preview.size;
        format!(
            "{} · {} by {}",
            picture.kind().label,
            words::thousands(w as usize),
            words::thousands(h as usize),
        )
    });
    let off = picture.preview_failed().then_some("The package's picture file could not be read");
    let tip = Tip::new(leaf(&picture.tag), "Opens the package picture. Its menu can start a blank picture")
        .note(&picture.tag)
        .picture(texture)
        .key(Bound::Focused("Return"));
    let disabled = touch::disabled::off(ui, off);
    let hit = touch::touch(ui, &touch::label(tip.name, &id), card.size(), &tip);
    focus::row(ui);
    if visible {
        let dl = crate::theme::paint();
        card.paint(hit.ease(t::PANE, t::FIELD_HOVER, t::BUTTON_PRESS));
        let parts = card.columns(&[Len::Is(card.height()), Len::REST], space::WORD);
        let (a, b) = parts[0].corners();
        draw_preview(ui, &dl, a, b, texture.map(|id| (id, [1, 1])), Icon::Picture);
        let caption = parts[1].stick(Stick::Left, [parts[1].width(), 2.0 * size::ROW]);
        let lines = caption.rows(&[Len::REST; 2], 0.0);
        for (line, (words, ink)) in lines.iter().zip([(tip.name, t::TEXT), (note.as_str(), t::DIM)]) {
            let ([x, y], _) = line.corners();
            touch::text(ui, &dl, x, y, line.height(), line.width(), ink, words);
        }
        hit.ring(ui, &dl, false);
    }
    drop(disabled);
    if let Some(_menu) = menu::context(ui, &id, &hit) {
        if MenuRow::new("maker-shelf-open", "Open")
            .icon(Icon::Open)
            .does("Opens the picture from this package")
            .off(off)
            .show(ui)
        {
            return Some(Ask::Open);
        }
        let too_large = preview.is_some_and(|p| bitmap_edit::check_size(p.size[0], p.size[1]).is_err());
        let off = off.or(too_large.then_some("This picture is too large for a blank canvas"));
        if MenuRow::new("maker-shelf-blank", "Use its size and type")
            .icon(Icon::Paint)
            .does("Creates and opens a blank picture in this package")
            .off(off)
            .show(ui)
        {
            return Some(Ask::Blank);
        }
    }
    (hit.clicked && preview.is_some()).then_some(Ask::Open)
}

#[cfg(test)]
mod tests;
