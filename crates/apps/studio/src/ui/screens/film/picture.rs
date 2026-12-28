//! The pictures of a film. The stage, the picture in front, those of the
//! shots, the cards and the video are all asked for in one way: a film, a
//! time in seconds and a size in pixels (`film_desk::moment`), drawn by
//! `film_view`. One is kept until what it is of has changed.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
#[cfg(feature = "native")]
use std::sync::mpsc::{Receiver, TryRecvError};
#[cfg(feature = "native")]
use std::time::Duration;

use dear_imgui_rs::Ui;
use dear_imgui_wgpu::ExternalTextureId;
use film_stage::{Bodies, Moment};
use film_view::{FilmView, How, Quality};
use short_film::{Backdrop, Film, Place};

use crate::app::App;
use crate::ui::kit::card::Shown;
use crate::viewport::Gpu;

/// Frames a picture nobody looks at is kept for.
const KEPT: usize = 900;
/// Small pictures drawn in one frame, so a page of them does not hold it up.
const AT_ONCE: usize = 1;
/// The longest a level is waited for.
#[cfg(feature = "native")]
const READS: Duration = Duration::from_secs(120);

struct Slot {
    id: ExternalTextureId,
    size: [u32; 2],
    /// What it is of.
    of: u64,
    /// Nothing of it is still being read.
    whole: bool,
    seen: usize,
}

#[derive(Default)]
pub(super) struct Pictures {
    view: Option<FilmView>,
    source: Option<PathBuf>,
    slots: BTreeMap<String, Slot>,
    /// The bodies of the picture in front, once a small one was drawn after
    /// it.
    kept: Option<Bodies>,
    frame: usize,
    small: usize,
    /// The level that is read for where a stage stands in it.
    #[cfg(feature = "native")]
    opening: Option<(String, Receiver<Result<([f32; 3], f32), String>>)>,
    /// Why there are no pictures at all.
    pub why: Option<String>,
    /// What the picture in front waits for, and what it does not have.
    pub reading: Vec<String>,
    pub missing: Vec<String>,
}

/// One number for all that a picture is of.
pub(super) fn of(what: impl Hash) -> u64 {
    let mut hash = DefaultHasher::new();
    what.hash(&mut hash);
    hash.finish()
}

/// `film` at `at`, as every picture and the video have it.
pub(super) fn moment(film: &Film, at: f64, size: [u32; 2]) -> Moment {
    film_desk::moment::moment(film, at, size, &|_, _| None)
}

impl Pictures {
    /// Once a frame, before any part of the page draws.
    pub(super) fn begin(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>) {
        self.frame = ui.frame_count();
        self.small = 0;
        let source = app.film_source();
        if source != self.source {
            for (_, slot) in std::mem::take(&mut self.slots) {
                let _ = gpu.renderer.unregister_external_texture(slot.id);
            }
            (self.view, self.kept, self.source, self.why) = (None, None, source, None);
        }
        let now = self.frame;
        let gone: Vec<String> = self.slots.iter().filter(|(_, s)| now.saturating_sub(s.seen) > KEPT).map(|(key, _)| key.clone()).collect();
        for slot in gone.iter().filter_map(|key| self.slots.remove(key)) {
            let _ = gpu.renderer.unregister_external_texture(slot.id);
        }
        if self.view.is_none() && self.why.is_none() {
            match (gpu.ctx, app.film_discs()) {
                (Some(ctx), Ok(discs)) => self.view = Some(FilmView::new(ctx.clone(), discs)),
                (None, _) => self.why = Some("There is no graphics device to draw it with".to_owned()),
                // A page has them a few frames after its level.
                (_, Err(why)) if crate::app::art_reads::is_reading(&why) => crate::perf::keep_drawing("the game's own tables"),
                (_, Err(why)) => self.why = Some(why),
            }
        }
        #[cfg(not(feature = "native"))]
        if let (Some(view), Some((level, behind))) = (&mut self.view, &app.film.level.behind) {
            view.behind(level, behind.clone());
        }
    }

    /// What the picture in front had in it, for the mouse.
    pub(super) fn bodies(&self) -> Option<&Bodies> {
        self.kept.as_ref().or_else(|| self.view.as_ref().map(FilmView::bodies))
    }

    /// The picture `key`, drawn again when `of` has changed or something of
    /// it was still being read.
    fn draw(&mut self, gpu: &mut Gpu<'_>, key: &str, of: u64, size: [u32; 2], how: How, moment: impl FnOnce() -> Moment) -> Option<Shown> {
        let now = self.frame;
        let had = self.slots.get_mut(key).map(|slot| {
            slot.seen = now;
            (slot.of == of && slot.size == size && slot.whole, (slot.id.texture_id(), slot.size))
        });
        if let Some((true, shown)) = had {
            return Some(shown);
        }
        let was = had.map(|(_, shown)| shown);
        let view = self.view.as_mut()?;
        let picture = match view.draw(&moment(), size, &how) {
            Ok(picture) => picture,
            Err(why) => {
                self.why = Some(why);
                return was;
            }
        };
        let whole = picture.reading.is_empty();
        if !whole {
            crate::perf::keep_drawing("a film's pictures");
        }
        (self.reading, self.missing) = (picture.reading, picture.missing);
        let Ok(id) = gpu.renderer.register_external_texture(&picture.texture.create_view(&Default::default())) else { return was };
        if let Some(old) = self.slots.insert(key.to_owned(), Slot { id, size, of, whole, seen: now }) {
            let _ = gpu.renderer.unregister_external_texture(old.id);
        }
        Some((id.texture_id(), size))
    }

    /// A large picture: it is drawn as soon as it is asked for.
    pub(super) fn large(&mut self, gpu: &mut Gpu<'_>, key: &str, of: u64, size: [u32; 2], how: How, moment: impl FnOnce() -> Moment) -> Option<Shown> {
        let mut drawn = false;
        let shown = self.draw(gpu, key, of, size, how, || {
            drawn = true;
            moment()
        });
        if drawn {
            self.kept = None;
        }
        shown
    }

    /// A small picture of `film` at `at`: when it is its turn, and until then
    /// as it was.
    pub(super) fn small(&mut self, gpu: &mut Gpu<'_>, key: &str, of: u64, film: &Film, at: f64, size: [u32; 2]) -> Option<Shown> {
        let slot = self.slots.get_mut(key);
        let was = slot.map(|slot| {
            slot.seen = self.frame;
            (slot.of == of && slot.whole && slot.size == size, (slot.id.texture_id(), slot.size))
        });
        match was {
            Some((true, shown)) => return Some(shown),
            _ if self.small >= AT_ONCE => {
                crate::perf::keep_drawing("a film's pictures");
                return was.map(|(_, shown)| shown);
            }
            _ => self.small += 1,
        }
        if self.kept.is_none() {
            self.kept = self.view.as_ref().map(|v| v.bodies().clone());
        }
        let (reading, missing) = (std::mem::take(&mut self.reading), std::mem::take(&mut self.missing));
        let how = How { quality: Quality::Quick, ..How::default() };
        let shown = self.draw(gpu, key, of, size, how, || moment(film, at, size));
        // What the page says is about the picture in front.
        (self.reading, self.missing) = (reading, missing);
        shown
    }

    /// Where a stage stands in `level`, or why it cannot. None while the
    /// level is read, on a thread of its own: the picture in front may be of
    /// another one.
    #[cfg(feature = "native")]
    pub(super) fn opening(&mut self, gpu: &Gpu<'_>, app: &mut App, level: &str) -> Option<Result<Backdrop, String>> {
        if self.opening.as_ref().is_none_or(|(of, _)| of != level) {
            let (Some(ctx), discs) = (gpu.ctx.cloned(), app.film_discs()) else { return Some(Err("There is no graphics device to draw it with".to_owned())) };
            let discs = match discs {
                Ok(discs) => discs,
                Err(why) => return Some(Err(why)),
            };
            let (send, got) = std::sync::mpsc::channel();
            let name = level.to_owned();
            let started = std::thread::Builder::new().name("film-level".into()).spawn(move || {
                let _gone = send.send(FilmView::new(ctx, discs).opening_place(&name, READS));
            });
            if let Err(why) = started {
                return Some(Err(format!("{level} could not be read: {why}")));
            }
            self.opening = Some((level.to_owned(), got));
        }
        let (_, got) = self.opening.as_ref()?;
        let found = match got.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(format!("{level} stopped being read")),
            Ok(found) => found,
        };
        self.opening = None;
        Some(found.map(|found| stands(level, found)))
    }

    /// The same in a page, whose level is the open one: it stands where the
    /// World page looks.
    #[cfg(not(feature = "native"))]
    pub(super) fn opening(&mut self, _gpu: &Gpu<'_>, app: &mut App, level: &str) -> Option<Result<Backdrop, String>> {
        if let Some(why) = app.film_level_off(level).or_else(|| self.why.clone()) {
            app.film.level.asked = None;
            return Some(Err(why));
        }
        app.film.level.asked = Some(level.to_owned());
        let (of, _) = app.film.level.behind.as_ref()?;
        if of != level {
            return None;
        }
        let found = self.view.as_mut()?.opening(level)?;
        app.film.level.asked = None;
        Some(found.map(|found| stands(level, found)))
    }
}

/// A film in `level`, at a floor of it and turned so many degrees.
fn stands(level: &str, (at, facing): ([f32; 3], f32)) -> Backdrop {
    let place = Place { position: at.map(f64::from), facing: f64::from(facing).to_radians() };
    Backdrop::Level { level: level.to_owned(), place }
}

/// The disc's own small picture of a person in the look he has, or a thing.
#[cfg(feature = "native")]
pub(super) fn thumb(cx: &mut crate::ui::shell::Cx<'_, '_>, body: &crate::app::film::found::Body) -> Option<Shown> {
    let crate::app::tags_side::Thumb::Ready(picture) = cx.app.pose_thumb_in(&body.map, body.object, body.variant.as_deref()) else { return None };
    let picture = picture.clone();
    let id = cx.studio.map_list.picture(cx.gpu, &format!("film/{}/{}", body.map, body.key()), &picture)?;
    Some((id, [picture.width, picture.height]))
}

/// A page has room for no model of everybody there is: the icon stands for
/// each until it is in the film.
#[cfg(not(feature = "native"))]
pub(super) fn thumb(_cx: &mut crate::ui::shell::Cx<'_, '_>, _body: &crate::app::film::found::Body) -> Option<Shown> {
    None
}
