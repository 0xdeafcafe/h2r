//! What the command pane's side shows of the picked result: its picture,
//! or its sound, and the facts read for it. All of it is read once the
//! pick has held still, so typing and arrowing never wait on one.
//!
//! A tag's picture is made by a worker ([`App::tag_picture`]), and one that is
//! there already shows at once. Only what the worker has none of (a tag the
//! disc lacks) and a tag with changes that are not saved are read here.
use std::path::PathBuf;
use std::sync::Arc;

use dear_imgui_rs::Ui;
use serde_json::Value;
use tags::repo::TagKey;

use super::rows::{shown_tag, tag_parts, text};
use crate::app::App;
use crate::app::assets::AssetId;
use crate::app::graph::Address;
use crate::app::map_pack::Picture;
use crate::app::object_pictures::{Stands, seen_by_its_model};
use crate::app::{kinds, tag_api};
use crate::fields::fx::FxUi;
use crate::ui::kit::icon;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::words::paragraph;
use crate::ui::map_list::MapListUi;
use crate::ui::tags::preview::{self, PeekKind, Sound, Visual};
use crate::viewport::Gpu;
use crate::voice::dataset;

/// How long (s) the pick holds still before it is read.
const SETTLE: f32 = 0.15;
/// Levels a tag's line names before `and N more`.
const MAPS_SHOWN: usize = 6;
/// Dataset lines named under a voice.
const SAMPLES: usize = 4;

/// The bitmap an effect's or a shader's picture is, and what it was read
/// from: the row, the source, the level and its revision.
type Texture = ((String, Option<PathBuf>, Option<String>, u64), Option<TagKey>);

#[derive(Default)]
pub(super) struct Wells {
    /// The picked row's id, and how long (s) it has held still.
    held: (String, f32),
    /// The row whose facts were read, and whether the Index was there to
    /// read them from.
    read: (String, bool),
    /// The picked row's tag in the shown level, for the level as it was
    /// at a revision: it is looked for once, not every frame.
    tag: Option<((String, u64), Option<(TagKey, map::TagId)>)>,
    /// The row whose slow picture has had its "Loading" frame: the read
    /// follows on the next one, so the pane answers before it waits.
    loading: String,
    visual: Visual,
    stage: FxUi,
    sound: Sound,
    texture: Option<Texture>,
    item: Option<(String, Option<Arc<Picture>>)>,
}

/// `row`'s tag in the shown level.
pub(super) fn here(app: &App, row: &Value) -> Option<(TagKey, map::TagId)> {
    let key = shown_tag(row, app.shown_map_name())?;
    let id = tag_api::find_tag(app.shown_tags(), &::workspace::edits::key_text(&key))?;
    Some((key, id))
}

impl Wells {
    /// What was read for the list before this one is not this one's.
    pub fn afresh(&mut self) {
        self.held = Default::default();
        self.read = Default::default();
        self.loading.clear();
        self.tag = None;
    }

    /// The pane is on `row` this frame: its facts, the one time they are
    /// ready.
    pub fn hold(&mut self, ui: &Ui, app: &mut App, row: &Value) -> Option<Vec<String>> {
        let id = text(row, "id");
        if self.held.0 != id {
            self.held = (id.to_owned(), 0.0);
            self.loading.clear();
        } else {
            self.held.1 += ui.io().delta_time();
        }
        if !self.settled() {
            crate::perf::keep_drawing("command pane settling");
            return None;
        }
        // Who uses a tag comes from the Index, which may still be read.
        let ready = tag_parts(id).is_none() || app.index().is_ok();
        if self.read.0 == id && self.read.1 == ready {
            return None;
        }
        self.read = (id.to_owned(), ready);
        let facts = facts(app, row);
        (!facts.is_empty()).then_some(facts)
    }

    /// `row`'s tag in the shown level, as [`here`] finds it.
    fn held_tag(&mut self, app: &App, row: &Value) -> Option<(TagKey, map::TagId)> {
        let of = (text(row, "id").to_owned(), app.shown_tags().rev());
        if self.tag.as_ref().is_none_or(|(old, _)| *old != of) {
            self.tag = Some((of, here(app, row)));
        }
        self.tag.as_ref().and_then(|(_, tag)| tag.clone())
    }

    /// Whether `row`'s sound plays now.
    pub fn playing(app: &App) -> bool {
        app.audition.state().playing
    }

    fn settled(&self) -> bool {
        self.held.1 >= SETTLE
    }

    /// Play `row`'s sound, or stop it. Why not, when it cannot be yet.
    pub fn play(&mut self, app: &mut App, row: &Value) -> Result<(), &'static str> {
        match self.held_tag(app, row) {
            Some((_, id)) if !self.sound.is_cold(app, id) => {
                self.sound.toggle(app);
                Ok(())
            }
            _ => Err("The sound is not read yet"),
        }
    }

    /// How the worker's picture of `row`'s tag stands: asked for once the
    /// pick holds still.
    fn drawn(&mut self, app: &mut App, row: &Value) -> Stands {
        let id = text(row, "id");
        let Some((map, group, path)) = tag_parts(id) else { return Stands::Never };
        let still = self.settled() && self.held.0 == id;
        if still && self.held_tag(app, row).is_some_and(|(_, tag)| app.shown_tags().is_changed(tag)) {
            return Stands::Never;
        }
        let key = TagKey::new(group, path);
        app.tag_picture(&key, still, |app| maps_with(app, &key, map))
    }

    /// `row`'s picture in `size` at the cursor. Whether it had one.
    pub fn show(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, row: &Value, [w, h]: [f32; 2]) -> bool {
        let id = text(row, "id");
        let mut put = |gpu: &mut Gpu<'_>, picture: &Arc<Picture>| {
            let Some(texture) = pictures.picture(gpu, "command-pane", picture) else { return false };
            icon::fitted(ui, texture, [picture.width as f32, picture.height as f32], [w, h]);
            true
        };
        match self.drawn(app, row) {
            Stands::Ready(picture) => return put(gpu, &picture),
            Stands::Coming(small) => {
                crate::perf::keep_drawing("command pane picture");
                return small.is_some_and(|small| put(gpu, &small));
            }
            Stands::Never => {}
        }
        if !self.settled() || self.held.0 != id {
            return false;
        }
        if let Some((key, tag)) = self.held_tag(app, row) {
            return self.tag(ui, app, gpu, pictures, id, (&key, tag), [w, h]);
        }
        let picture = if text(row, "kind") == "item" {
            if self.item.as_ref().is_none_or(|(of, _)| of != id) {
                let thumb = AssetId::parse(id).ok().and_then(|id| app.thumb_picture(&id).ok()).map(Arc::new);
                self.item = Some((id.to_owned(), thumb));
            }
            self.item.as_ref().and_then(|(_, picture)| picture.clone())
        } else {
            id.strip_prefix("level:h2:").and_then(|stem| app.halo2_card(stem)).and_then(|card| card.picture.clone())
        };
        picture.is_some_and(|picture| put(gpu, &picture))
    }

    #[allow(clippy::too_many_arguments)]
    fn tag(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, id: &str, (key, tag): (&TagKey, map::TagId), [w, h]: [f32; 2]) -> bool {
        // One frame says it is loading before the read holds the window.
        let cold = |loading: &mut String| {
            let first = loading != id;
            if first {
                *loading = id.to_owned();
                crate::perf::keep_drawing("command pane loading");
            }
            first
        };
        let picture = match preview::peek_kind(key.group) {
            PeekKind::Picture => Some(key.clone()),
            PeekKind::Texture => {
                let of = (id.to_owned(), app.source().map(|s| s.path().to_path_buf()), app.shown_map_name().map(str::to_owned), app.shown_tags().rev());
                if self.texture.as_ref().is_none_or(|(old, _)| *old != of) {
                    self.texture = Some((of, preview::texture_of(app, key)));
                }
                self.texture.as_ref().and_then(|(_, bitmap)| bitmap.clone())
            }
            PeekKind::Stage => {
                self.stage.hover(ui, app, tag, gpu, pictures, w);
                return true;
            }
            PeekKind::Sound { looping } => {
                use crate::ui::kit::layout::{Pad, column_wide};
                column_wide(ui, w, |column| {
                    column.inset(Pad::all(space::EDGE), |preview| {
                        preview.put(|w| {
                            if self.sound.is_cold(app, tag) && cold(&mut self.loading) {
                                paragraph(ui, "Reading the sound", t::DIM, w);
                            } else {
                                ui.group(|| self.sound.draw(ui, app, tag, looping));
                            }
                        });
                    });
                });
                return true;
            }
            _ => None,
        };
        let Some(picture) = picture else { return false };
        if self.visual.is_cold(app, &picture) && cold(&mut self.loading) {
            crate::ui::kit::card::picture::loading(ui, h);
        } else {
            self.visual.draw_in_well(ui, app, &picture, gpu, pictures, "command-pane", h, true);
        }
        true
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

/// What there is to say of `row` beyond its name and its place: read from
/// the level and the Index.
fn facts(app: &mut App, row: &Value) -> Vec<String> {
    let id = text(row, "id");
    if tag_parts(id).is_some() {
        return tag_facts(app, row);
    }
    if text(row, "kind") == "voice" {
        return voice_facts(app, id);
    }
    let Some(stem) = id.strip_prefix("level:h2:") else { return Vec::new() };
    let mut out = Vec::new();
    if app.loaded_map() == Some(stem) {
        out.push("Open now".to_owned());
    }
    out.extend(app.halo2_card(stem).map(|card| card.description.clone()).filter(|words| !words.is_empty()));
    out
}

fn tag_facts(app: &mut App, row: &Value) -> Vec<String> {
    let Some((map, group, path)) = tag_parts(text(row, "id")) else { return Vec::new() };
    let key = TagKey::new(group, path);
    let mut kind = format!("{} \u{b7} {}", kinds::group_label(group), kinds::group_id(group));
    let shown = here(app, row);
    if let Some(size) = shown.as_ref().and_then(|(_, id)| app.shown_tags().tag(*id)).map(|tag| tag.size).filter(|size| *size > 0) {
        kind = format!("{kind} \u{b7} {}", crate::app::map_tags::size_text(size));
    }
    let mut out = vec![kind];
    if shown.is_none() && !map.is_empty() {
        out.push(format!("Open {map} to change it"));
    }
    if preview::peek_kind(group) == PeekKind::Texture {
        out.push("The picture is a texture it uses, not how it looks in the game".to_owned());
    } else if seen_by_its_model(group) {
        out.push("The picture is the model of the same name".to_owned());
    }
    if let Ok(index) = app.index() {
        let maps = index.reach(&Address::tag(&key)).unwrap_or_default();
        out.extend(levels(&maps));
        out.extend(match index.users(&key) {
            0 => None,
            1 => Some("Used by 1 tag".to_owned()),
            n => Some(format!("Used by {} tags", crate::ui::kit::words::thousands(n))),
        });
    }
    out
}

/// The levels a tag is in, a few by name.
fn levels(maps: &[String]) -> Option<String> {
    let named = maps.iter().take(MAPS_SHOWN).cloned().collect::<Vec<_>>().join(", ");
    match maps.len().saturating_sub(MAPS_SHOWN) {
        _ if maps.is_empty() => None,
        0 => Some(format!("In {named}")),
        more => Some(format!("In {named} and {more} more")),
    }
}

/// A voice's state and the lines of its dataset.
fn voice_facts(app: &App, row_id: &str) -> Vec<String> {
    let Some((id, status)) = row_id.strip_prefix("voice:").and_then(|id| Some((id, app.voice_status(id)?))) else {
        return Vec::new();
    };
    let mut out = vec![format!("Voice: {}", status.state()), status.label()];
    if status.needs_setup() {
        out.push("Open it to set it up".to_owned());
    }
    let Ok(lines) = dataset::read_manifest(&app.voices_dir().join(id).join(dataset::MANIFEST)) else {
        return out;
    };
    let usable = lines.iter().filter(|l| l.usable()).count();
    out.push(format!("{} clips, {usable} usable, {:.1} minutes of speech", lines.len(), status.minutes));
    let said = lines.iter().filter(|l| l.usable()).filter_map(|l| Some((l.text.clone().filter(|t| !t.trim().is_empty())?, l.duration_ms as f64 / 1000.0)));
    out.extend(said.take(SAMPLES).map(|(words, seconds)| format!("\u{201c}{words}\u{201d}  {seconds:.1} s")));
    out
}

#[cfg(test)]
mod tests {
    use super::{in_order, levels};

    #[test]
    fn a_tag_is_read_from_the_shown_level_when_that_has_it() {
        let known = || vec!["one".to_owned(), "two".to_owned()];
        assert_eq!(in_order(known(), "Two", "two"), ["two", "one"]);
        assert_eq!(in_order(known(), "three", "four"), ["one", "two", "three"], "a row's own level is one of them");
        assert_eq!(in_order(Vec::new(), "", ""), Vec::<String>::new());
    }

    #[test]
    fn a_tag_names_a_few_of_its_levels() {
        let maps = |n: usize| (0..n).map(|i| format!("m{i}")).collect::<Vec<_>>();
        assert_eq!(levels(&[]), None);
        assert_eq!(levels(&maps(2)).as_deref(), Some("In m0, m1"));
        assert_eq!(levels(&maps(8)).as_deref(), Some("In m0, m1, m2, m3, m4, m5 and 2 more"));
    }
}
