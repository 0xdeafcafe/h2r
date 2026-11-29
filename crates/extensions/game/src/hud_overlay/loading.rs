//! The map-copy callback runs before the first game can publish its tag table.
//! Read the rasterizer data and level-select labels from the mounted menu map.
//! Its GPU stage, bitmap decoder and font pages are the ordinary UI overlay's.

use std::sync::Arc;

use guest_layout::memory::GuestMemory;
use map::TagId;
use render_bridge::native_hud::{loading, ui_overlay::UiText};

use super::{MenuArt, menu_text::MenuText};
use crate::native_map::NativeMap;

pub(super) struct Catalogue {
    art: loading::Bitmaps,
    // Localized labels in the language selected by the guest.
    language: usize,
    titles: Vec<(String, Vec<u16>)>,
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

impl Catalogue {
    fn read(map: &mut NativeMap, language: usize) -> Result<Self, String> {
        let id = map.globals().ok_or("mainmenu has no globals")?.id;
        let matg = map.read_tag_bytes(id).map_err(|e| e.to_string())?;
        let mut read = |addr, size| {
            let offset = map.file_offset(addr, size).ok()?;
            map.read_file_range(offset, u64::from(size)).ok()
        };
        let scenarios = crate::level_boot::campaign_levels(&matg, &mut read);
        let labels = crate::coop_live::level_names_in(&matg, &mut read, language);
        let titles = scenarios
            .into_iter()
            .map(|(campaign, map, path)| {
                let title = labels
                    .iter()
                    .find(|(c, m, _)| (*c, *m) == (campaign, map))
                    .map(|(_, _, name)| name.encode_utf16().collect())
                    .unwrap_or_default();
                (path, title)
            })
            .collect();
        let offset = crate::native_lights_glue::RASTERIZER_DATA as usize;
        let record = word(&matg, offset)
            .filter(|&count| count > 0)
            .and_then(|_| word(&matg, offset + 4))
            .and_then(|record| read(record, loading::STRIPS + 4))
            .ok_or("mainmenu globals have no rasterizer data")?;
        let mut bitmap = |offset| {
            let datum = word(&record, offset as usize).filter(|&id| id != u32::MAX)?;
            let decoded = tags::DecodedTag::read(map, TagId(datum)).ok()?;
            let tags::TagData::Bitmap(b) = decoded.data else {
                return None;
            };
            let images = b
                .images
                .iter()
                .map(|image| {
                    let [w, h, _] = image.dimensions;
                    [f32::from(w), f32::from(h)]
                })
                .collect::<Vec<_>>();
            (!images.is_empty()).then_some(loading::Art { tag: datum, images })
        };
        let art = loading::Bitmaps {
            background: bitmap(loading::BACKGROUND),
            sweep: bitmap(loading::SWEEP),
            rings: bitmap(loading::RINGS),
            logo: bitmap(loading::LOGO),
            strips: bitmap(loading::STRIPS),
        };
        Ok(Self {
            art,
            language,
            titles,
        })
    }
}

pub(crate) fn draw(
    mem: &mut dyn GuestMemory,
    path: &str,
    inputs: loading::Inputs,
    timers: &mut loading::Timers,
) -> bool {
    let Some(map) = super::named_slot("mainmenu") else {
        return false;
    };
    let language = mem
        .u32(crate::map_select::LANGUAGE)
        .ok()
        .filter(|&l| l < 9)
        .unwrap_or(0) as usize;
    let (plan, logo_tag) = {
        let mut source = map.0.lock().unwrap_or_else(|e| e.into_inner());
        let MenuArt {
            map,
            loading: catalogue,
            ..
        } = &mut *source;
        if catalogue.as_ref().is_none_or(|s| s.language != language) {
            match Catalogue::read(map, language) {
                Ok(new) => *catalogue = Some(new),
                Err(e) => {
                    render_bridge::gap::once(format_args!("loading: campaign copy art: {e}"));
                    return false;
                }
            }
        }
        let Some(catalogue) = catalogue else {
            return false;
        };
        let Some((_, title)) = catalogue
            .titles
            .iter()
            .find(|(scenario, _)| scenario.eq_ignore_ascii_case(path))
        else {
            return false;
        };
        if title.is_empty() {
            render_bridge::gap::once(format_args!(
                "loading: no level-select title for {path} in language {language}"
            ));
        }
        let Some(logo) = &catalogue.art.logo else {
            render_bridge::gap::once("loading: mainmenu rasterizer data has no wordmark bitmap");
            return false;
        };
        let fonts = super::fonts().map(MenuText);
        let tint = match loading::tint(mem) {
            Ok(rgb) => rgb,
            Err(e) => {
                render_bridge::gap::once(format_args!("loading: unreadable tint: {e:?}"));
                return false;
            }
        };
        let plan = loading::copy_plan(
            &catalogue.art,
            title,
            fonts.as_ref().map(|f| f as &dyn UiText),
            inputs,
            timers,
            tint,
        );
        (plan, logo.tag)
    };
    let part = match plan {
        Ok(part) if part.textures().any(|tex| matches!(tex, frame_scene::OverlayTexture::Bitmap { tag, .. } if tag == logo_tag)) => Arc::new(part),
        Ok(_) => return false,
        Err(e) => {
            render_bridge::gap::once(format_args!("loading: copy overlay refused: {e:?}"));
            return false;
        }
    };
    let Some(assets) = super::menu_assets(&part, Some(map)) else {
        return false;
    };
    if render_bridge::scene_step::with_overlay(|o| o.append(&part).is_ok()) != Some(true) {
        render_bridge::gap::once("loading: copy frame has no open scene overlay");
        return false;
    }
    let items = part.items.len();
    let placed = super::place_with(mem, part, assets, true);
    if placed {
        loading::note_placed(items);
    }
    placed
}
