//! What is painted on the level's pictures, saved or not, on the objects of
//! a picture: colour, glow, bumps and whatever else a material samples
//! (docs/apps/studio/level-lights.md, "What is painted on them").
//!
//! ```text
//!  the painted pixels ─> as a save would store them, over the raw files
//!      (App::painted_raw_files_of) ─> decoded for each stage that samples
//!      them, as at the read ─> written over the read's own textures
//! ```
//!
//! No object is read again for it, so it shows while the brush is down. A
//! read holds what it was last given ([`Painted`]), and one whose paint was
//! taken back is given the stored pixels again, also while the object is
//! being read anew. Only an image a bitmap gains takes a new read
//! ([`super::shared::Of`]): what samples it is not known before.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use game_render::native_objects_glue::host::NativeMap;
use map::TagId;
use native_render::gpu::ImageRefusal;
use native_render::stage_images::decode_stages;
use scenario_edit::render::lock;

use super::shared::Whole;
use crate::app::App;
use crate::app::picture_lacks::{Lack, What};

/// A painted bitmap: its pixels by numbers that change with them, and how
/// many images it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Paint {
    tag: TagId,
    rev: (u64, u64),
    images: u32,
}

/// What the textures of a read hold of what is painted.
#[derive(Default)]
pub(super) struct Painted {
    holds: Vec<Paint>,
    /// How many times they were written: a picture taken before the last is
    /// not of them as they are.
    pub times: u64,
    /// What of it they could not take, by its bitmap.
    refused: BTreeMap<u32, String>,
    /// When the last write was over, and how long it took.
    last: Option<(Instant, Duration)>,
    /// The map the bitmaps are read from, once one was, by what was edited
    /// in it ([`App::edits_now`]).
    map: Option<(u64, NativeMap)>,
}

impl Painted {
    /// What a picture says it lacks of it.
    pub fn left_out(&self) -> impl Iterator<Item = Lack> + '_ {
        let of = |tag: u32| (tag != u32::MAX).then_some(TagId(tag));
        self.refused.iter().map(move |(&tag, why)| Lack::new(What::Paint(of(tag)), why.as_str()))
    }

    /// Whether as long went by since the last write as it took, so painting
    /// has half of the time at least.
    fn is_due(&self) -> bool {
        self.last.is_none_or(|(over, took)| over.elapsed() >= took)
    }
}


/// The bitmaps whose pixels are not the same in `was` and `now`, each with
/// how many images it has.
fn changed(was: &[Paint], now: &[Paint]) -> Vec<(TagId, u32)> {
    let gone = was.iter().filter(|had| !now.iter().any(|has| has.tag == had.tag));
    now.iter().filter(|has| !was.contains(has)).chain(gone).map(|paint| (paint.tag, paint.images)).collect()
}

/// Why the paint of an image does not show, in a word.
fn why(refused: ImageRefusal) -> &'static str {
    match refused {
        ImageRefusal::NotPlain => "a cube or a volume shows once it is saved",
        ImageRefusal::Size | ImageRefusal::Levels => "another size shows once it is saved",
        ImageRefusal::Format => "another format shows once it is saved",
        ImageRefusal::NotDecoded => "it did not decode",
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    fn object_paint(&mut self) -> Vec<Paint> {
        let now = self.painted_now();
        let textures = &self.textures;
        let paint = |(tag, rev)| Paint { tag, rev: (textures.generation, rev), images: textures.open.get(&tag).map_or(0, |o| o.images.len() as u32) };
        now.into_iter().map(paint).collect()
    }

    /// Lays what is painted on the shown map's pictures on the textures of
    /// `whole`, which was read from it, be it before its last edits: a read
    /// of another map is never kept. Without `at_once` only as often as it
    /// leaves time for the brush.
    pub(super) fn paint_objects(&mut self, whole: &Arc<Mutex<Whole>>, queue: &wgpu::Queue, at_once: bool) {
        let now = self.object_paint();
        let (stages, map) = {
            let mut whole = lock(whole);
            let todo = changed(&whole.painted.holds, &now);
            if todo.is_empty() {
                return;
            }
            if !at_once && !whole.painted.is_due() {
                crate::perf::keep_drawing("painting on an object");
                return;
            }
            let stages = whole.stages_of(&todo);
            todo.iter().for_each(|(tag, _)| drop(whole.painted.refused.remove(&tag.0)));
            whole.painted.holds = now;
            if stages.is_empty() {
                return;
            }
            (stages, whole.painted.map.take())
        };
        let from = Instant::now();
        let edits = self.edits_now();
        let map = map.filter(|(of, _)| *of == edits).map(|(_, map)| map);
        let read = self.painted_images(&stages, map);
        let mut whole = lock(whole);
        whole.painted.refused.remove(&u32::MAX);
        match read {
            Ok((mut map, mut files)) => {
                let palettes = whole.objects.models.palettes.clone();
                for (tag, image, at) in stages {
                    let pixels = decode_stages(&mut map, &mut files, &palettes, tag, image, &at);
                    let own_size = self.textures.reshape.contains_key(&(tag, image as usize));
                    let done = if own_size { Err(ImageRefusal::Size) } else { whole.rewrite(queue, tag, image, &pixels) };
                    if let Err(refused) = done {
                        let name = self.textures.open.get(&tag).map_or("a picture", |o| o.name.rsplit('\\').next().unwrap_or(&o.name));
                        whole.painted.refused.insert(tag.0, format!("what is painted on {name} ({})", why(refused)));
                    }
                }
                whole.painted.map = Some((edits, map));
            }
            Err(why) => drop(whole.painted.refused.insert(u32::MAX, format!("what is painted on its pictures ({why})"))),
        }
        whole.painted.times += 1;
        whole.painted.last = Some((Instant::now(), from.elapsed()));
    }

    /// The map as it is edited now, or `map` which is that, and the raw files
    /// with the paint of the bitmaps of `stages` over them.
    fn painted_images(&mut self, stages: &[Sampled], map: Option<NativeMap>) -> Result<(NativeMap, assets::ResourceFiles), String> {
        let map = match map {
            Some(map) => map,
            None => self.grown_shown_map()?.open_native()?.0,
        };
        let files = self.painted_raw_files_of(|tag| stages.iter().any(|(of, ..)| *of == tag))?;
        Ok((map, files))
    }
}

/// An image of a bitmap, and the stages that sample it.
type Sampled = (TagId, u32, Vec<usize>);

impl Whole {
    /// The images of `bitmaps` the materials of the objects sample, and at
    /// which stages.
    fn stages_of(&self, bitmaps: &[(TagId, u32)]) -> Vec<Sampled> {
        let lit = lock(&self.objects.models.lit);
        let Some(lit) = lit.as_ref() else { return Vec::new() };
        let images = bitmaps.iter().flat_map(|&(tag, images)| (0..images).map(move |image| (tag, image)));
        images.map(|(tag, image)| (tag, image, lit.image_stages(tag, image))).filter(|(.., at)| !at.is_empty()).collect()
    }

    fn rewrite(
        &self,
        queue: &wgpu::Queue,
        tag: TagId,
        image: u32,
        pixels: &std::collections::HashMap<usize, native_render::gpu::Image>,
    ) -> Result<(), ImageRefusal> {
        let lit = lock(&self.objects.models.lit);
        lit.as_ref().map_or(Ok(()), |lit| lit.rewrite_image(queue, tag, image, pixels).map(drop))
    }
}

#[cfg(test)]
mod tests {
    use bitmap_edit::{BitmapOp, LayerId};
    use scenario_edit::fixture;

    use super::*;
    use crate::app::flat_picture::bitmap_picture;
    use crate::app::textures::BitmapAction;
    use crate::app::{shell_tests, tag_tests};

    fn paint(tag: u32, rev: u64) -> Paint {
        Paint { tag: TagId(tag), rev: (0, rev), images: tag }
    }

    /// One that is painted, painted on or taken back is written; one that
    /// stayed as it was is not.
    #[test]
    fn only_what_changed_is_written() {
        assert!(changed(&[], &[]).is_empty());
        assert_eq!(changed(&[], &[paint(1, 4)]), [(TagId(1), 1)]);
        assert_eq!(changed(&[paint(1, 4), paint(2, 7)], &[paint(1, 5), paint(2, 7)]), [(TagId(1), 1)]);
        assert_eq!(changed(&[paint(1, 4), paint(2, 7)], &[paint(2, 7)]), [(TagId(1), 1)], "its stored pixels come back");
        assert!(changed(&[paint(2, 7)], &[paint(2, 7)]).is_empty());
    }


    #[test]
    fn writes_leave_the_brush_half_of_the_time() {
        let mut painted = Painted::default();
        assert!(painted.is_due());
        painted.last = Some((Instant::now(), Duration::from_secs(3600)));
        assert!(!painted.is_due());
        painted.last = Some((Instant::now(), Duration::ZERO));
        assert!(painted.is_due());
    }

    /// An image that is added is in another map, which an object is read
    /// from again. Paint on it is laid on what was read, and the map holds
    /// none that is on a picture of the level.
    #[test]
    fn an_added_image_is_a_new_read_and_its_paint_is_not() {
        let dir = shell_tests::Temp::new("object-paint-added");
        let src = fixture::fixture_with_textured_bsp_last();
        let (mut app, ..) = tag_tests::app_with_registry(&dir.0, src, tags::registry::Registry::builtin());
        let floor = fixture::id(7);
        let fill = |app: &mut App, image| {
            let layer = LayerId::new(image, 0, 0);
            let op = BitmapOp::Fill { layer, at: Some([0, 0]), rect: None, color: [9, 8, 7, 255], tolerance: 1.0, channels: Default::default() };
            app.bitmap_action(BitmapAction::Apply { tag: floor, op }).unwrap();
        };
        let shows = |app: &mut App, image| {
            let (mut map, mut files) = app.grown_shown_map().unwrap().open_native().unwrap();
            bitmap_picture(&mut map, &mut files, floor, image).map(|p| p.rgba[..4] == [9, 8, 7, 255])
        };

        let disc = app.shown_objects();
        fill(&mut app, 0);
        assert!(app.shown_objects() == disc, "paint alone takes no new read");
        assert_eq!(shows(&mut app, 0), Ok(false), "it is laid over the read, to be taken off again");
        let add = BitmapAction::AddImage { tag: floor, from: None, width: Some(8), height: Some(8), format: None };
        app.bitmap_action(add).unwrap();
        let added = app.shown_objects();
        assert!(added != disc);
        assert_eq!(app.object_paint()[0].images, 2);
        fill(&mut app, 1);
        assert!(app.shown_objects() == added);
        assert_eq!(shows(&mut app, 1), Ok(true));
        assert!(app.textures_undo(true) && app.textures_undo(true));
        assert!(app.shown_objects() == disc);
        assert!(shows(&mut app, 1).is_err());
    }

    /// Nothing is painted with no level, and nothing is drawn again for it.
    #[test]
    fn a_studio_with_no_level_has_no_paint() {
        assert!(App::new().object_paint().is_empty());
    }
}
