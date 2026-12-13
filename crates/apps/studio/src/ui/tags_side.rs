//! The Tags home's side (docs/apps/studio/editor-tags.md, "The side"): what
//! fills the Bench beside the library tree when no tag is open.
//!
//! - **Continue**: the last level opened as a large picture with its name,
//!   when it was opened and **Open**, then a **Recent** row of up to five
//!   more levels as the Open level picker's cards.
//! - **Gallery**: the tags of the folder last clicked, as cards of the same
//!   look: bitmaps and models as pictures, sounds as a waveform, the rest
//!   as their group glyph. A picture is drawn on a worker thread and kept
//!   (`app::tags_side::ThumbCache`); a card shows its glyph until it is
//!   ready. A click selects the tag, a double-click opens it.
//!
//! The choice between them, the recents and the cache are
//! `app::tags_side`; this file draws them.
use std::sync::Arc;

use dear_imgui_rs::{ListClipper, MouseButton, StyleVar, Ui};

use super::chain_row::{crop, entry_glyph, open_action};
use super::library::{open_editor, open_fields};
use crate::app::graph::Address;
use crate::app::level_catalog::OpenWith;
use crate::app::map_pack::Picture;
use crate::app::tags_side::{self, CardKind, Job, Located, RECENT_SHOWN, Thumb, ThumbKey};
use crate::app::{Action, App};
use crate::theme;
use crate::viewport::Gpu;

/// Pictures asked for per frame (a sound's waveform is read on this thread).
const ASK_PER_FRAME: usize = 24;
/// The size a model is drawn at: the card's picture, twice over.
const MODEL_SIZE: [u32; 2] = [336, 168];

/// A level of Continue or Recent, as the card shows it.
struct Level {
    id: String,
    title: String,
    line: String,
    picture: Option<Arc<Picture>>,
    glyph: (&'static str, [f32; 4]),
    current: bool,
    open: OpenWith,
    at: u64,
}

impl super::Studio {
    /// Continue and Recent. Whether it drew: with no level opened before
    /// (or none still on disc) it draws nothing and the caller's empty
    /// state stands.
    pub(super) fn tags_continue(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, actions: &mut Vec<Action>) -> bool {
        let recent = app.recent_levels();
        let levels: Vec<Level> = {
            let catalog = app.level_catalog("");
            tags_side::resolve(&recent, &catalog)
                .into_iter()
                .map(|s| Level {
                    id: s.entry.id.clone(),
                    title: s.entry.title.clone(),
                    line: s.entry.line.clone(),
                    picture: s.entry.picture.cloned(),
                    glyph: entry_glyph(s.entry),
                    current: s.entry.current,
                    open: s.with,
                    at: s.recent.at,
                })
                .collect()
        };
        let Some((last, rest)) = levels.split_first() else { return false };
        let now = tags_side::now();
        let mut open = None;

        theme::section(ui, "Continue");
        let width = ui.content_region_avail()[0].min(560.0);
        let height = (width * 0.45).round();
        let [x, y] = ui.cursor_screen_pos();
        ui.dummy([width, height]);
        let (a, b) = ([x, y], [x + width, y + height]);
        let dl = ui.get_window_draw_list();
        let texture = last.picture.as_ref().and_then(|pic| {
            let texture = self.map_list.picture(gpu, "tags-continue", pic)?;
            Some((texture, crop_to(pic.width, pic.height, width / height)))
        });
        match texture {
            Some((texture, (uv0, uv1))) => {
                dl.add_image(texture, a, b, uv0, uv1, [1.0; 4]);
            }
            None => {
                dl.add_rect(a, b, theme::INPUT).rounding(theme::CONTROL_R).filled(true).build();
                let _icon = theme::icon_size(ui, 48.0);
                let size = ui.calc_text_size(last.glyph.0);
                let at = [(a[0] + (width - size[0]) * 0.5).round(), (a[1] + (height - size[1]) * 0.5).round()];
                dl.add_text(at, last.glyph.1, last.glyph.0);
            }
        }
        dl.add_rect([a[0] + 0.5, a[1] + 0.5], [b[0] - 0.5, b[1] - 0.5], theme::RULE).rounding(theme::CONTROL_R).build();
        drop(dl);

        ui.dummy([0.0, 4.0]);
        theme::title(ui, &self.fonts, &last.title);
        ui.text_disabled(format!("{} \u{b7} opened {}", last.line, tags_side::opened_ago(now, last.at)));
        if theme::button(ui, "Open##tags-continue-open", theme::ButtonKind::Primary) {
            open = Some(last.open.clone());
        }
        if last.current {
            ui.same_line();
            ui.text_disabled("Open now");
        }

        let shown: Vec<&Level> = rest.iter().take(RECENT_SHOWN).collect();
        if !shown.is_empty() {
            ui.dummy([0.0, 8.0]);
            theme::section(ui, "Recent");
            let avail = ui.content_region_avail()[0];
            let columns = (((avail + theme::MAP_CARD_GAP) / (theme::MAP_CARD_W + theme::MAP_CARD_GAP)).floor() as usize).max(1);
            let _gap = ui.push_style_var(StyleVar::ItemSpacing([theme::MAP_CARD_GAP, theme::MAP_CARD_GAP]));
            for (i, level) in shown.iter().enumerate() {
                if i % columns != 0 {
                    ui.same_line();
                }
                let picture = level.picture.as_ref().and_then(|pic| {
                    let texture = self.map_list.picture(gpu, &format!("tags-recent-{}", level.id), pic)?;
                    let (uv0, uv1) = crop(pic.width, pic.height);
                    Some((texture, uv0, uv1))
                });
                let look = theme::MapCardLook {
                    picture,
                    glyph: level.glyph,
                    title: &level.title,
                    line: &level.line,
                    current: level.current,
                };
                if theme::map_card(ui, &format!("{}###tags-recent-{}", level.title, level.id), &look) {
                    open = Some(level.open.clone());
                }
                ui.set_item_tooltip(tags_side::opened_ago(now, level.at));
            }
        }

        if let Some(with) = open {
            app.frame.chain.restore(None);
            actions.push(open_action(with));
        }
        true
    }

    /// The gallery of the tags under `folder`.
    pub(super) fn tags_gallery(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, folder: &str, actions: &mut Vec<Action>) {
        let _ = actions;
        app.frame.side.thumbs.use_default_dir();
        app.frame.side.thumbs.poll();
        // Another folder: the pictures of the last are off the GPU.
        if app.frame.side.uploaded.as_deref() != Some(folder) {
            self.map_list.forget(gpu, "tags-gallery-");
            app.frame.side.uploaded = Some(folder.to_owned());
        }
        let tags = self.library.tags_under(folder);
        let name = crate::app::tag_tree::leaf(folder);
        theme::section(ui, format!("{name}  {}", super::library::grouped(tags.len())));
        if tags.is_empty() {
            super::states::empty(ui, "No tags in this folder.");
            return;
        }
        let width = ui.content_region_avail()[0];
        let columns = (((width + theme::MAP_CARD_GAP) / (theme::MAP_CARD_W + theme::MAP_CARD_GAP)).floor() as usize).max(1);
        let rows = tags.len().div_ceil(columns);
        let selected = self.library.selected().map(str::to_owned);
        let mut picked = None;
        let mut opened = None;
        let mut asked = 0;
        let mut waiting = false;
        let _gap = ui.push_style_var(StyleVar::ItemSpacing([theme::MAP_CARD_GAP, theme::MAP_CARD_GAP]));
        let clipper = ListClipper::new(rows).items_height(theme::map_card_h(ui) + theme::MAP_CARD_GAP).begin(ui);
        for row in clipper.iter() {
            for (col, (leaf, group, address)) in tags.iter().skip(row * columns).take(columns).enumerate() {
                if col > 0 {
                    ui.same_line();
                }
                let code = super::library::group_code(group);
                if asked < ASK_PER_FRAME && matches!(app.frame.side.thumbs.get(address), Thumb::Unasked) {
                    asked += ask(app, gpu, address, code);
                }
                let (picture, drawing) = match app.frame.side.thumbs.get(address) {
                    Thumb::Ready(pic) => {
                        let slot = format!("tags-gallery-{address}");
                        let uv = crop(pic.width, pic.height);
                        (self.map_list.picture(gpu, &slot, pic).map(|t| (t, uv.0, uv.1)), false)
                    }
                    Thumb::Pending => (None, true),
                    _ => (None, false),
                };
                waiting |= drawing;
                let kind = crate::app::kinds::group_word(code).unwrap_or(group.as_str());
                let look = theme::MapCardLook {
                    picture,
                    glyph: theme::type_glyph::tag(code),
                    title: leaf,
                    line: kind,
                    current: selected.as_deref() == Some(address.as_str()),
                };
                let clicked = theme::map_card(ui, &format!("{leaf}###tags-card-{address}"), &look);
                if let Thumb::Failed(why) = app.frame.side.thumbs.get(address)
                    && !why.is_empty()
                {
                    ui.set_item_tooltip(why);
                }
                if ui.is_item_hovered()
                    && !matches!(app.frame.side.thumbs.get(address), Thumb::Failed(_))
                    && let Ok(Address::Tag { key, .. }) = Address::parse(address)
                {
                    super::tags::preview::offer(ui, &key, "Double-click to open · Alt-double-click for Fields");
                }
                super::interact::drag_source(ui, leaf, || crate::app::interact::Payload::Tag(address.clone()));
                if clicked {
                    picked = Some(address.clone());
                    if ui.is_mouse_double_clicked(MouseButton::Left) {
                        opened = Some(address.clone());
                    }
                }
            }
        }
        if waiting {
            // The worker's results are polled on the next frame.
            crate::perf::keep_drawing("tag thumbnails");
        }
        if let Some(address) = opened {
            self.library.set_selected(&address);
            app.frame.side.clear_folder();
            if ui.io().key_alt() {
                open_fields(app, &address, None);
            } else {
                open_editor(app, &address, None);
            }
        } else if let Some(address) = picked {
            self.library.set_selected(&address);
        }
    }
}

/// The UVs that crop a `w` by `h` picture to `aspect` (wide over high),
/// centred.
fn crop_to(w: u32, h: u32, aspect: f32) -> ([f32; 2], [f32; 2]) {
    let have = w.max(1) as f32 / h.max(1) as f32;
    if have > aspect {
        let keep = aspect / have;
        ([(1.0 - keep) * 0.5, 0.0], [(1.0 + keep) * 0.5, 1.0])
    } else {
        let keep = have / aspect;
        ([0.0, (1.0 - keep) * 0.5], [1.0, (1.0 + keep) * 0.5])
    }
}

/// Ask for the picture of the tag at `address` of group `group`; how many
/// were read on this thread (a sound's waveform), for the frame's budget.
fn ask(app: &mut App, gpu: &Gpu<'_>, address: &str, group: map::FourCC) -> usize {
    let kind = CardKind::of(group);
    if kind == CardKind::Glyph {
        return 0;
    }
    let Ok(Address::Tag { key, .. }) = Address::parse(address) else { return 0 };
    if kind == CardKind::Sound {
        return usize::from(sound(app, address, &key));
    }
    let locator = match app.tag_locator(&key) {
        Ok(found) => found,
        Err(why) => {
            app.frame.side.thumbs.fail(address, &why);
            return 0;
        }
    };
    let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
    let job: Job = Box::new(move || {
        let (mut map, mut files, id) = locator.open(&key)?;
        let identity = ThumbKey { checksum: map.header().checksum, tag: id.0 };
        let render: Box<dyn FnOnce() -> Result<Picture, String>> = if kind == CardKind::Bitmap {
            Box::new(move || crate::app::tag_browse::bitmap_picture(&mut map, &mut files, id, 0))
        } else {
            Box::new(move || super::tags::preview::model_thumbnail(&mut map, &mut files, key.group, id, &device, &queue, MODEL_SIZE))
        };
        Ok(Located { key: identity, render })
    });
    app.frame.side.thumbs.request(address, job);
    0
}

/// A sound's waveform, from the map the Tags tool shows (the decode needs
/// the App, so it is read here, once per card). Whether it read one.
fn sound(app: &mut App, address: &str, key: &tags::repo::TagKey) -> bool {
    let text = ::workspace::edits::key_text(key);
    let Some(id) = crate::app::tag_api::find_tag(app.shown_tags(), &text) else {
        app.frame.side.thumbs.fail(address, "A sound's waveform is read from a map that holds it: open one");
        return false;
    };
    let made = (|| {
        let info = app.sound_info(id).map_err(|e| e.to_string())?;
        let range = info.ranges.iter().position(|p| !p.is_empty()).ok_or("No sound permutations")?;
        let clip = app.sound_clip(id, range, 0).map_err(|e| e.to_string())?;
        let checksum = app.open_shown_map()?.header().checksum;
        let picture = tags_side::waveform_picture(&clip.peaks(168), 336, 168);
        Ok::<_, String>((ThumbKey { checksum, tag: id.0 }, picture))
    })();
    match made {
        Ok((key, picture)) => app.frame.side.thumbs.put(address, key, picture),
        Err(why) => app.frame.side.thumbs.fail(address, &why),
    }
    true
}
