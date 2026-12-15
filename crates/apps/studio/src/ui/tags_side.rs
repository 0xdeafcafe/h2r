//! The Tags folder gallery (docs/apps/studio/editor-tags.md, "The side"):
//! the tags of the folder last clicked, as level-card look-alikes: bitmaps
//! and models as pictures, sounds as a waveform, the rest as their group
//! glyph. A picture is drawn on a worker thread and kept
//! (`app::tags_side::ThumbCache`); a card shows its glyph until it is
//! ready. A click selects the tag, a double-click opens it. Get Started
//! draws the recent levels (`ui/workspace/get_started.rs`).
//!
//! The cache is `app::tags_side`; this file draws the gallery.

use dear_imgui_rs::{ListClipper, MouseButton, StyleVar, Ui};

use super::chain_row::crop;
use super::library::{open_editor, open_fields};
use crate::app::graph::Address;
use crate::app::map_pack::Picture;
use crate::app::tags_side::{self, CardKind, Job, Located, Thumb, ThumbKey};
use crate::app::{Action, App};
use crate::theme;
use crate::viewport::Gpu;

/// Pictures asked for per frame (a sound's waveform is read on this thread).
const ASK_PER_FRAME: usize = 24;
/// The size a model is drawn at: the card's picture, twice over.
const MODEL_SIZE: [u32; 2] = [336, 168];

impl super::Studio {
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
                    poster: None,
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
                    super::tags::preview::offer(ui, &key, "Double-click to open · Alt-double-click for Tag data");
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
