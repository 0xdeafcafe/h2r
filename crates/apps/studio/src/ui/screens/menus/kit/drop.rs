//! A temporary target in the document and its explanation in Properties.
//! The green box is in the same picture space as the placed widgets.

use super::*;
use crate::ui::kit::card::picture::frame;
use crate::ui::kit::button::Tool;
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
    // Two points thick, round the outside.
    for out in [1.0, 2.0] {
        frame(ui, [a.map(|p| p - out), b.map(|p| p + out)], crate::theme::FLAT_BUTTON, Some(t::OK));
    }
}

fn px([w, h]: [u16; 2]) -> String {
    format!("{w} × {h} px")
}

/// The same facts are available in Kit when Design has no Properties pane.
pub(super) fn facts(ui: &Ui, icon: &Entry) {
    fact(ui, "menus-kit-icon-name", "Name", "The name of the icon", &icon.words);
    fact(ui, "menus-kit-icon-meaning", "Means", "What it represents", icon.means.trim_end_matches('.'));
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
    let place = if icon.place == icons::Place::Menu { "Main menu" } else { icon.place.words() };
    fact(ui, "menus-kit-icon-where", "Found in", icon.place.words(), place);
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

/// The picture's source, with the real bitmap beside its name and image number.
fn picture_source(cx: &mut Cx<'_, '_>, icon: &Entry) {
    let ui = cx.ui;
    let Art::Picture { tag, image } = &icon.art else { return source(ui, icon) };
    let name = tag.rsplit(['\\', '/']).next().unwrap_or(tag);
    let picture = cx.studio.map_list.held(&format!("{KEY}icon-{}", icon.name))
        .map(|texture| (texture, icon.size.map(f32::from)));
    let mut open = false;
    layout::column(ui, |column| column.band(size::ART_ROW, |row| {
        let mut dock = Dock::new(ui, row);
        dock.right(Len::Is(size::TOOL + space::EDGE), |cell| {
            cell.stick(Stick::Left, [size::TOOL; 2]).draw(ui, |_| {
                open = Tool::new("menus-kit-icon-image-name", Icon::Open, "Open picture", tag).show(ui);
            });
        });
        dock.fill(|cell| {
            let hit = row::Row::new("menus-kit-icon-source-name", name).icon(Icon::Picture)
                .subtitle(&format!("Image {image}")).artwork(picture, size::ART_SOURCE)
                .does(tag).show_width(ui, cell.width());
            open |= hit.clicked || hit.opened;
        });
    }));
    if open {
        let bitmap = format!("bitm:{tag}");
        if let Some(id) = crate::app::tag_api::find_tag(cx.app.shown_tags(), &bitmap) {
            crate::ui::tags::go_to_tag(cx.app, id, cx.actions);
        } else {
            let map = (icon.place != icons::Place::Match).then(|| "mainmenu".to_owned());
            cx.actions.push(Action::OpenAsset { asset: format!("tag:{bitmap}"), map });
        }
    }
}

fn places(ui: &Ui, icon: &Entry) {
    let (page, words) = match &icon.art {
        Art::Picture { tag, .. } => {
            let available = crate::app::screen_kit::ui_kit::parts::BLOCKS.iter().any(|b| b.tag.eq_ignore_ascii_case(tag));
            (if available { "Picture" } else { "Unavailable" }, "Button glyphs only")
        }
        Art::Glyph(_) => ("Font mark", "At the end"),
    };
    fact(ui, "menus-kit-icon-page", "On a page", "How a page can draw it", page);
    fact(ui, "menus-kit-icon-words", "In words", "Only a font character can go inside text", words);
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
                        let id = "menus-kit-icon-destination";
                        let tip = Tip::new(&screen, to.does());
                        Property { id, tip, fixed: true, ..Property::default() }.show(ui, |width, _| {
                            let mut value = field::Shown::new(id, tip, place, width);
                            value.ink = t::OK;
                            value.show(ui);
                        });
                        if let Some(name) = old {
                            fact(ui, "menus-kit-icon-outgoing", "Replaces", "The picture that will be removed", &name);
                        }
                    }
                    Err(why) => feedback::message(ui, Level::Warning, &why, ui.content_region_avail()[0]),
                }
                places(ui, icon);
            }
            if band(ui, &mut self.shut_icon, "menus-kit-details", "Use it for", "") {
                inset(ui, Pad::sides(space::EDGE, 0.0), |width| {
                    if !icon.use_for.is_empty() {
                        feedback::explain(ui, Level::Done, &icon.use_for, width);
                    }
                    if !icon.avoid.is_empty() {
                        feedback::explain(ui, Level::Warning, &icon.avoid, width);
                    }
                });
                if icon.unsure {
                    words_in(ui, "The meaning is uncertain.");
                }
            }
            if let Some(front) = front
                && band(ui, &mut self.shut_icon, "menus-kit-icon-view", "View", "")
            {
                fact(ui, "menus-kit-icon-screen", "Screen", "The screen shown", &name_of(front));
                if let Front::Ours(name) = front
                    && let Some((view, _)) = layout_view(cx.app, name)
                {
                    fact(ui, "menus-kit-icon-layout", "View", view.meaning, gallery_label(view).0);
                }
            }
            if band(ui, &mut self.shut_icon, "menus-kit-icon-picture", "Picture", "") {
                picture_source(cx, icon);
            }
        });
        true
    }
}
