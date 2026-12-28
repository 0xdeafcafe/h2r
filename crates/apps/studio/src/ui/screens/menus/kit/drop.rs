//! A temporary target in the document and its explanation in Properties.
//! The green box is in the same picture space as the placed widgets.

use super::*;
use crate::ui::kit::flat::View;
use crate::ui::screens::parts::facts::band;

pub(super) fn paint_trial(cx: &mut Cx<'_, '_>, view: &View, corner: [f32; 2], to: &Destination, picture: Option<TextureId>) {
    let ui = cx.ui;
    let (a, b) = view.on_screen(corner, cx.room, &to.at);
    let text = matches!(to.to, IconTo::Text(_));
    if (text || picture.is_some()) && let Some((at, under)) = &to.under
        && let Some(id) = cx.studio.map_list.picture(cx.gpu, "kit/under-icon", under)
    {
        let (left, right) = view.on_screen(corner, cx.room, at);
        let uv = |i: usize| [at[i] / SIZE[0], at[i + 1] / SIZE[1]];
        mark::part(ui, id, left, right, uv(0), uv(2));
    }
    if !text && let Some(id) = picture {
        mark::part(ui, id, a, b, [0.0; 2], [1.0; 2]);
    }
    line(&theme::paint(), a.map(|p| p - 1.0), b.map(|p| p + 1.0), t::OK);
}

fn px([w, h]: [u16; 2]) -> String {
    format!("{w} × {h} px")
}

/// The same facts are available in Kit when Design has no Properties pane.
pub(super) fn facts(ui: &Ui, icon: &Entry) {
    fact(ui, "menus-kit-icon-name", "Name", "The name of the icon", &icon.words);
    fact(ui, "menus-kit-icon-meaning", "Means", "What it represents", &icon.means);
    fact(ui, "menus-kit-icon-size", "Size", "The whole image, including clear pixels", &px(icon.size));
    fact(ui, "menus-kit-icon-ink", "Ink", "The area with visible pixels", &px(icon.ink));
    if !icon.sizes.is_empty() {
        let heights: Vec<String> = icon.sizes.iter().map(ToString::to_string).collect();
        fact(ui, "menus-kit-icon-sizes", "Sharp at", "The best heights to use", &format!("{} px high", heights.join(", ")));
    }
    let tint = match icon.tint {
        Tint::White => "Any tint",
        Tint::One => "One tint",
        Tint::Colour => "Full colour",
    };
    fact(ui, "menus-kit-icon-tint", "Colour", "How far it can be coloured", tint);
    fact(ui, "menus-kit-icon-where", "Found in", "The maps that have the picture", icon.place.words());
}

pub(super) fn source(ui: &Ui, icon: &Entry) {
    match &icon.art {
        Art::Picture { tag, image } => {
            let name = tag.rsplit(['\\', '/']).next().unwrap_or(tag);
            fact(ui, "menus-kit-icon-source", "File", tag, name);
            fact(ui, "menus-kit-icon-image", "Image", "The index of the icon in its bitmap", &image.to_string());
        }
        Art::Glyph(c) => {
            fact(ui, "menus-kit-icon-source", "Font mark", "A character drawn with the surrounding words", &format!("U+{:04X}", *c as u32));
        }
    }
}

impl Kit {
    pub(in crate::ui::screens::menus) fn properties(&mut self, cx: &mut Cx<'_, '_>, front: Option<&Front>) -> bool {
        let (ui, room) = (cx.ui, cx.room);
        let frame = ui.frame_count();
        let dragging = drag::carries(ICONS);
        if !dragging && (self.tab != Tab::Icons || self.icons_frame.is_none_or(|f| f + 1 < frame)) {
            return false;
        }
        let preview = cx.app.menus.icon_preview.as_ref().filter(|p| {
            dragging && p.frame + 1 >= frame && Some(&p.front) == front
        });
        let name = preview.map(|p| p.icon.as_str()).or(self.icon.as_deref());
        let Some(icon) = name.and_then(icons::named) else { return false };
        let (target, mut old) = if let Some(p) = preview {
            match &p.target {
                Ok(dest) => (Ok(dest.to.clone()), dest.replaces.clone()),
                Err(why) => (Err(why.clone()), None),
            }
        } else {
            let picked = front.and_then(|front| cx.app.piece_picked(front));
            (cx.app.menus_icon_to(front, picked.as_deref(), None, icon), None)
        };
        if !dragging && let Some(front) = front {
            match (&target, front) {
                (Ok(IconTo::Header), Front::Ours(screen)) => {
                    old = cx.app.ui_screens.edit.ours.doc(screen).ok()
                        .and_then(|doc| doc.settings.as_ref()?.icon.as_deref())
                        .and_then(icons::named).map(|i| i.words.clone());
                }
                (Ok(IconTo::Piece(id)), _) => {
                    old = cx.app.pieces(front).and_then(|all| all.iter().find(|p| p.id == *id).map(|p| p.name.clone()));
                }
                _ => {}
            }
        }
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        scroll(ui, "##menus-icon-properties", room, || {
            if band(ui, &mut self.shut_icon, "menus-kit-icon-facts", "Icon", "") {
                facts(ui, icon);
            }
            if band(ui, &mut self.shut_icon, "menus-kit-icon-goes", "Where it goes", "") {
                match target {
                    Ok(to) => {
                        let place = match to {
                            IconTo::Header => "Dialog header",
                            IconTo::Page(_) => "New picture",
                            IconTo::Piece(_) if dragging => "Picture under pointer",
                            IconTo::Piece(_) => "Selected picture",
                            IconTo::Text(_) => "End of the words",
                        };
                        let screen = front.map(name_of).unwrap_or_default();
                        fact(ui, "menus-kit-icon-destination", &screen, to.does(), place);
                        if let Some(name) = old {
                            fact(ui, "menus-kit-icon-outgoing", "Replaces", "The picture that will be removed", &name);
                        }
                        if dragging {
                            words_in(ui, "Escape cancels the drop.");
                        }
                    }
                    Err(why) => feedback::message(ui, Level::Warning, &why, ui.content_region_avail()[0]),
                }
            }
            if band(ui, &mut self.shut_icon, "menus-kit-details", "Use it for", "") {
                words_in(ui, &icon.use_for);
                if !icon.avoid.is_empty() {
                    feedback::message(ui, Level::Warning, &icon.avoid, ui.content_region_avail()[0]);
                }
                if icon.unsure {
                    words_in(ui, "The meaning is uncertain.");
                }
            }
            if let Some(front) = front
                && band(ui, &mut self.shut_icon, "menus-kit-icon-view", "View", "")
            {
                fact(ui, "menus-kit-icon-screen", "Screen", "The screen shown", &name_of(front));
                if let Front::Ours(name) = front
                    && let Some((view, _)) = on_view(cx.app, name)
                {
                    fact(ui, "menus-kit-icon-layout", "View", view.meaning, view.words);
                }
            }
            if band(ui, &mut self.shut_icon, "menus-kit-icon-picture", "Picture", "") {
                source(ui, icon);
            }
        });
        true
    }
}
