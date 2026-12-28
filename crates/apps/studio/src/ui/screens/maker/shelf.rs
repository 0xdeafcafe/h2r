//! The pictures already in Make's destination package.

mod pictures;

use std::sync::{Arc, Weak};

use ::workspace::GameSet;

use self::pictures::{Destination, PackagePicture};
use crate::app::{Action, App};
use crate::ui::kit::bar;
use crate::ui::kit::button::Button;
use crate::ui::kit::card::{Card, PicturedChoice};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::across;
use crate::ui::kit::words;
use crate::ui::screens::parts::leaf;
use crate::ui::shell::Cx;

const CARD_W: f32 = size::LEFT.0;
const TEXTURES: &str = "maker-shelf/";
const OPEN_PACKAGE: &str = "maker-shelf-package";

pub(super) fn package_name(app: &App) -> String {
    let package = app.staged_package();
    app.local_packages().into_iter().find(|(id, _)| *id == package)
        .map_or_else(|| crate::app::patch_store::package_label(&package).to_owned(), |(_, name)| name)
}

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
        let body = Area::here(ui, cx.room).pad(Pad::sides(space::edge(), 0.0));
        let mut layout = Dock::new(ui, body);
        let destination = self.destination.as_ref();
        let does = destination.map_or_else(|| "Shows the destination package".to_owned(), |to| {
            format!("Shows the destination package, {}", to.name)
        });
        let open = Button::new(OPEN_PACKAGE, "Open package", &does)
            .icon(Icon::Package)
            .key(Bound::Focused("Return"))
            .off(destination.is_none().then_some("Choose an existing destination package first"));
        let open_package = layout.gap(space::edge()).right(Len::Is(open.natural(ui)), |right| {
            right.stick(Stick::Centre, [right.width(), size::button()]).draw(ui, |slot| {
                open.width(slot.width()).show(ui)
            }).unwrap_or(false)
        }).unwrap_or(false);
        if open_package {
            cx.actions.push(Action::OpenAsset {
                asset: format!("package:{}", self.package),
                map: None,
            });
            return;
        }
        let Some(destination) = destination else {
            words::readout(ui, "No destination package yet", None);
            return;
        };
        let Some(pictures) = &destination.pictures else {
            words::readout(ui, "Could not read the package's pictures", None);
            return;
        };
        if pictures.is_empty() {
            words::readout(ui, "Keep a picture to see it here.", None);
            return;
        }

        let child = format!("##maker-shelf-{}", self.package);
        let mut asked = None;
        layout.fill(|area| across(ui, &child, area.size(), || {
            for (at, picture) in pictures.iter().enumerate() {
                if at > 0 {
                    bar::next(ui);
                }
                if let Some(action) = picture_card(cx, picture) {
                    asked = Some((at, action));
                }
            }
        }));
        if let Some((at, action)) = asked {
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

fn picture_card(cx: &mut Cx<'_, '_>, picture: &PackagePicture) -> Option<Ask> {
    let ui = cx.ui;
    let format = PicturedChoice::Package;
    let cell = [CARD_W, format.height()];
    let (min, max) = Area::here(ui, cell).corners();
    let id = format!("maker-shelf-picture-{}", picture.index);
    let visible = ui.is_rect_visible_ex(min, max);
    if visible {
        picture.read_preview();
    }
    let preview = picture.preview();
    let shown = preview.filter(|_| visible).and_then(|preview| {
        let thumbnail = &preview.thumbnail;
        let texture = cx.studio.map_list.picture(cx.gpu, &format!("{TEXTURES}{}", picture.index), thumbnail)?;
        Some((texture, [thumbnail.width, thumbnail.height]))
    });
    let texture = shown.map(|(texture, _)| texture);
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
    let card = Card {
        id: &id,
        tip: Tip::new(leaf(&picture.tag), "Opens the package picture. Its menu can start a blank picture")
            .note(&picture.tag)
            .picture(texture),
        note: &note,
        picture: texture,
        icon: Icon::Picture,
        selected: false,
        off,
    };
    let hit = card.pictured(ui, cell, format, shown);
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
    ((hit.clicked || hit.return_pressed(ui)) && preview.is_some()).then_some(Ask::Open)
}

#[cfg(test)]
mod tests;
