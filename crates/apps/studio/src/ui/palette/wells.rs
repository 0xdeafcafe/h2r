//! Only reserve room for a picture once it can be drawn.
use std::sync::Arc;
use dear_imgui_rs::Ui;
use serde_json::Value;
use tags::repo::TagKey;

use super::rows::{shown_tag, tag_parts, text};
use crate::app::App;
use crate::app::graph::Address;
use crate::app::map_pack::Picture;
use crate::app::object_pictures::Stands;
use crate::app::tag_api;
use crate::ui::kit::icon;
use crate::ui::map_list::MapListUi;
use crate::ui::tags::preview::{self, PeekKind, Sound, Visual};
use crate::viewport::Gpu;

#[derive(Default)]
pub(super) struct Wells {
    held: (String, f32),
    visual: Visual,
    sound: Sound,
    texture: Option<Option<TagKey>>,
    tag: Option<Option<(TagKey, map::TagId)>>,
}

/// `row`'s tag in the shown level.
pub(super) fn here(app: &App, row: &Value) -> Option<(TagKey, map::TagId)> {
    let key = shown_tag(row, app.shown_map_name())?;
    let id = tag_api::find_tag(app.shown_tags(), &::workspace::edits::key_text(&key))?;
    Some((key, id))
}

impl Wells {
    pub fn afresh(&mut self) {
        self.held = Default::default();
        self.texture = None;
        self.tag = None;
    }

    pub fn playing(app: &App) -> bool {
        Sound::playing(app)
    }

    pub fn play(&mut self, app: &mut App, row: &Value) -> Result<(), String> {
        let Some((key, id)) = here(app, row) else { return Err("Open the level to play this sound".into()) };
        let PeekKind::Sound { looping } = preview::peek_kind(key.group) else { return Err("Choose a sound".into()) };
        match self.sound.heard(app, id, looping) {
            preview::Heard::Ready { .. } => { self.sound.toggle(app); Ok(()) }
            preview::Heard::Reading => Err("The sound is still loading. Try again in a moment.".into()),
            preview::Heard::Failed(why) => Err(why),
        }
    }

    pub fn show(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, row: &Value, size: [f32; 2]) -> bool {
        let id = text(row, "id");
        if self.held.0 != id {
            self.afresh();
            self.held.0 = id.to_owned();
        }
        let picture = if let Some(stem) = id.strip_prefix("level:h2:") {
            app.halo2_card(stem).and_then(|card| card.picture.clone())
        } else if let Some((map, group, path)) = tag_parts(id) {
            if !matches!(preview::peek_kind(group), PeekKind::Picture | PeekKind::Material | PeekKind::Texture) { return false; }
            self.held.1 += ui.io().delta_time();
            if self.held.1 < 0.15 {
                crate::perf::keep_drawing("command pane settling");
                return false;
            }
            self.picture(app, gpu, pictures, row, &TagKey::new(group, path), map)
        } else { None };
        let Some(picture) = picture else { return false };
        let Some(texture) = pictures.picture(gpu, "command-pane", &picture) else { return false };
        icon::fitted(ui, texture, [picture.width as f32, picture.height as f32], size);
        true
    }

    fn picture(&mut self, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, row: &Value, key: &TagKey, map: &str) -> Option<Arc<Picture>> {
        let tag = self.tag.get_or_insert_with(|| here(app, row));
        if !tag.as_ref().is_some_and(|(_, id)| app.shown_tags().is_changed(*id)) {
            match app.tag_picture(key, true, |app| maps_with(app, key, map)) {
                Stands::Ready(picture) => return Some(picture),
                Stands::Coming(small) => {
                    crate::perf::keep_drawing("command pane picture");
                    return small;
                }
                Stands::Never => {}
            }
        }
        tag.as_ref()?;
        let bitmap = match preview::peek_kind(key.group) {
            PeekKind::Material | PeekKind::Texture => self.texture.get_or_insert_with(|| preview::texture_of(app, key)).as_ref()?,
            _ if key.group.0 == *b"bitm" => key,
            _ => {
                app.begin_object_cutouts();
                return app.object_cutout(key, |_| vec![map.to_owned()]);
            }
        };
        self.visual.hover_bitmap(app, bitmap, gpu, pictures, "command-pane")
    }
}

/// The maps the tag `key` is read from, the shown level first: those the
/// Index knows of, and the one its row names (`map`, "" for the shown one).
fn maps_with(app: &mut App, key: &TagKey, map: &str) -> Vec<String> {
    let shown = app.shown_map_name().unwrap_or_default().to_owned();
    let known = app.index().ok().and_then(|index| index.reach(&Address::tag(key))).unwrap_or_default();
    in_order(known, if map.is_empty() { &shown } else { map }, &shown)
}

fn in_order(mut maps: Vec<String>, named: &str, shown: &str) -> Vec<String> {
    if !named.is_empty() && !maps.iter().any(|m| m.eq_ignore_ascii_case(named)) {
        maps.push(named.to_owned());
    }
    maps.sort_by_key(|m| !m.eq_ignore_ascii_case(shown));
    maps
}

#[cfg(test)]
mod tests {
    use super::in_order;

    #[test]
    fn a_tag_is_read_from_the_shown_level_when_that_has_it() {
        let known = || vec!["one".to_owned(), "two".to_owned()];
        assert_eq!(in_order(known(), "Two", "two"), ["two", "one"]);
        assert_eq!(in_order(known(), "three", "four"), ["one", "two", "three"], "a row's own level is one of them");
        assert_eq!(in_order(Vec::new(), "", ""), Vec::<String>::new());
    }
}
