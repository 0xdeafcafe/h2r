//! What a person changes, in the renderer's picture before the game is up
//! (docs/apps/studio/level-view.md, "Edits").
//!
//! ```text
//!  a paint stroke, a recoloured picture ─> level.image, at once
//!  tag, geometry, bitmap ─> settled? ─> the edited copy, written on a thread
//!                                            ├─ what the level places and its map lacks
//!                                            └─> level.open {keep}
//! ```

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;
use std::time::{Duration, Instant};

use bitmap_edit::{LayerId, Recolour};
use map::TagId;
use scenario_edit::save::PreviewSnapshot;

use super::{Job, Status, Wanted};
use crate::app::App;
use crate::app::colours::pictures::stored;
use crate::app::light_bake::play_copy::{self, Light};
use crate::app::textures::OpenBitmap;

/// An edit is written once nothing changed for this long: a drag is one.
const SETTLE: Duration = Duration::from_millis(300);

/// A bitmap's pixels for `level.image`.
pub(super) struct Painting {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The edits a copy of the level holds. Two marks are equal when their
/// copies draw the same.
#[derive(Clone, Debug, Default, PartialEq)]
struct Mark {
    /// `Session::art_rev`.
    art: u64,
    /// The pieces that were cut free and where they stand: no save writes
    /// them, so the session does not count them.
    pieces: u64,
    /// The lightmaps were replaced while the same level was open.
    bake: u64,
    /// Each edited bitmap that only a copy shows whole, at its stamp.
    bitmaps: BTreeMap<u32, (u64, u64)>,
    /// Placed objects whose models the level was read without.
    objects: BTreeSet<u32>,
    /// The tags the level places that its map lacks.
    brought: BTreeSet<u32>,
    /// `TagDoc::rev`, when the document has tags of its own: no patch of the
    /// map says what is edited in one.
    own_tags: Option<u64>,
    /// The recipe of each recoloured picture that only a copy shows.
    recoloured: BTreeMap<u32, Recolour>,
    /// Bitmaps dropped with their edits so far: the picture has pixels of
    /// theirs that no document has.
    dropped: u64,
}

/// Whether the bitmap is open with edits of its own: those show, over what
/// it was recoloured to.
fn is_painted(app: &App, tag: TagId) -> bool {
    app.textures.open.get(&tag).is_some_and(|open| app.textures.edited(open))
}

/// A copy that was written.
#[derive(Debug)]
struct Written {
    light: Light,
    /// The numbers in it of the tags its map lacks, by those the level places
    /// them by.
    numbers: BTreeMap<u32, u32>,
    /// Why it has none of those.
    lacks: Option<String>,
}

/// A copy being written.
#[derive(Debug)]
struct Writing {
    mark: Mark,
    copy: Receiver<Result<Written, String>>,
    /// The open to make of it.
    job: Option<Job>,
}

#[derive(Debug, Default)]
pub(super) struct Edits {
    /// What the last copy given to the process holds, or the one that
    /// could not be written.
    sent: Mark,
    bake: u64,
    /// The edits since, and when they last changed.
    settling: Option<(Mark, Instant)>,
    writing: Option<Writing>,
    /// The Textures tool's `(generation, pixel revision)` of each bitmap
    /// last sent.
    painted: HashMap<TagId, (u64, u64)>,
    /// The number of each recoloured picture last sent.
    recoloured: HashMap<TagId, u64>,
    dropped: u64,
    /// The tags and placements [`Mark::brought`] and [`Mark::own_tags`] were
    /// read at, and those.
    brought: ((u64, u64), BTreeSet<u32>, Option<u64>),
    /// Copies begun, and the last one's file.
    copies: u64,
    file: Option<PathBuf>,
    /// Copies given to the process.
    handed: u64,
    /// Why the last copy was not written, or lacks what the map lacks.
    why: Option<String>,
}

impl Edits {
    pub(super) fn light_baked(&mut self) {
        self.bake += 1;
    }

    /// Edits are on their way to the picture.
    pub fn waiting(&self) -> bool {
        self.settling.is_some() || self.writing.is_some()
    }

    pub fn why(&self) -> Option<&str> {
        self.why.as_deref()
    }

    pub fn handed(&self) -> u64 {
        self.handed
    }

    /// Once a frame, with the level's first picture in hand. `reading`:
    /// the process has not finished with the last copy, and a new one
    /// would only start it again.
    pub fn step(&mut self, app: &mut App, status: &Status, reading: bool, files: &Path, now: Instant, wanted: &mut Wanted) {
        app.sync_textures();
        self.paint(app, wanted);
        if let Some((open, light)) = self.written() {
            app.light_shown(&open.params.map, light);
            wanted.open = Some((app.session.world_rev(), open));
            return;
        }
        if self.writing.is_some() {
            return;
        }
        self.see_brought(app);
        let mark = self.mark(app, status);
        if !self.settled(mark, now) || reading || app.textures.stroke.is_some() {
            return;
        }
        let Some((mark, _)) = self.settling.take() else { return };
        let recoloured = mark.recoloured.iter().map(|(tag, how)| (TagId(*tag), how.clone())).collect();
        match self.write(app, files, recoloured) {
            Ok((copy, job)) => self.writing = Some(Writing { mark, copy, job: Some(job) }),
            Err(why) => (self.sent, self.why) = (mark, Some(why)),
        }
    }

    /// Whether `mark` is an edit the process has not, unchanged for
    /// [`SETTLE`].
    fn settled(&mut self, mark: Mark, now: Instant) -> bool {
        if mark == self.sent {
            self.settling = None;
            return false;
        }
        match &self.settling {
            Some((held, since)) if *held == mark => now.saturating_duration_since(*since) >= SETTLE,
            _ => {
                self.settling = Some((mark, now));
                false
            }
        }
    }

    /// The open of the copy, once it is written. A copy that failed is not
    /// tried again until another edit.
    fn written(&mut self) -> Option<(Job, Light)> {
        let writing = self.writing.as_mut()?;
        let done = match writing.copy.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Ok(done) => done,
            Err(TryRecvError::Disconnected) => Err("its writer stopped".into()),
        };
        let Writing { mark, job, .. } = self.writing.take()?;
        self.sent = mark;
        let Written { light, numbers, lacks } = match done {
            Ok(written) => written,
            Err(why) => {
                self.why = Some(why);
                return None;
            }
        };
        self.why = lacks;
        let job = job?;
        self.handed += 1;
        Some((Job { numbers, ..job }, light))
    }

    /// What the level places that its map lacks, looked for again when a tag
    /// or a placement changed.
    fn see_brought(&mut self, app: &App) {
        let at = (app.tags.rev(), app.session.placement_rev());
        if self.brought.0 != at {
            let own = (!app.tags.copies().is_empty()).then_some(at.0);
            self.brought = (at, app.brought_placed().into_iter().map(|id| id.0).collect(), own);
        }
    }

    /// The edits as they stand. An object or a bitmap a copy was once
    /// written for stays in: the copy closed the gap the status named.
    fn mark(&self, app: &App, status: &Status) -> Mark {
        let textures = &app.textures;
        let by_image = |o: &OpenBitmap| {
            o.bitmap.layers().len() == 1
                && !o.grown()
                && !textures.reshaped(o.tag)
                && !status.undrawn.contains(&o.tag.0)
                && !self.sent.bitmaps.contains_key(&o.tag.0)
        };
        Mark {
            art: app.session.art_rev(),
            pieces: app.modeling.session.placed_stamp(),
            bake: self.bake,
            bitmaps: textures
                .open
                .values()
                .filter(|o| textures.edited(o) && !by_image(o))
                .map(|o| (o.tag.0, textures.stamp(o)))
                .collect(),
            brought: self.brought.1.clone(),
            own_tags: self.brought.2,
            objects: self.sent.objects.iter().chain(&status.unread).copied().collect(),
            recoloured: app
                .colours
                .pictures
                .worn()
                .iter()
                .filter(|(tag, _)| status.undrawn.contains(tag) || self.sent.recoloured.contains_key(tag))
                .filter(|(tag, _)| !is_painted(app, TagId(**tag)))
                .map(|(tag, how)| (*tag, how.clone()))
                .collect(),
            dropped: self.dropped,
        }
    }

    /// Every open bitmap whose pixels changed, as the viewport follows them
    /// (`viewport::paint`). One dropped with its edits leaves pixels no
    /// document has in the picture: the level is read again.
    fn paint(&mut self, app: &App, wanted: &mut Wanted) {
        let textures = &app.textures;
        let dropped: Vec<TagId> = self.painted.keys().filter(|t| !textures.open.contains_key(t)).copied().collect();
        for tag in dropped {
            self.painted.remove(&tag);
            self.dropped += 1;
            wanted.images.insert(tag.0, None);
        }
        for (&tag, open) in &textures.open {
            let stamp = (textures.generation, open.bitmap.rev());
            let seen = self.painted.get(&tag);
            if seen == Some(&stamp) || (seen.is_none() && !open.bitmap.is_edited()) {
                continue;
            }
            let Some(layer) = open.bitmap.layer(LayerId::new(0, 0, 0)) else { continue };
            let (width, height) = (layer.canvas.width(), layer.canvas.height());
            wanted.images.insert(tag.0, Some(Painting { width, height, rgba: layer.canvas.to_rgba() }));
            self.painted.insert(tag, stamp);
        }
        self.recolour(app, wanted);
    }

    /// Every picture recoloured since. One painted by hand shows as it is
    /// painted.
    fn recolour(&mut self, app: &App, wanted: &mut Wanted) {
        for (tag, made) in app.colours.pictures.painted() {
            if is_painted(app, tag) {
                self.recoloured.remove(&tag);
                continue;
            }
            if self.recoloured.get(&tag) == Some(&made.serial) {
                continue;
            }
            let (width, height, rgba) = (made.picture.width, made.picture.height, made.picture.rgba.clone());
            wanted.images.insert(tag.0, Some(Painting { width, height, rgba }));
            self.recoloured.insert(tag, made.serial);
        }
    }

    /// Starts the edited copy and gives the open to make of it. The bitmaps
    /// are encoded here, as a save encodes them; the file is written on a
    /// thread.
    fn write(&mut self, app: &mut App, files: &Path, recoloured: Vec<(TagId, Recolour)>) -> Result<(Receiver<Result<Written, String>>, Job), String> {
        app.sync_modeling();
        app.sync_play_tags();
        let Job { mut params, .. } = Job::of(app).ok_or("no level is open")?;
        let source = app.session.source().ok_or("no level is open")?.clone();
        let scenario = app.session.scenario().ok_or("the level has no scenario")?;
        let snapshot = PreviewSnapshot::showing(scenario, &app.geometry_seen(), &app.bitmap_changes());
        // What cannot be put in is said with the picture of the rest.
        let brought = app.brought_to_draw();
        self.copies += 1;
        let map = files.join(format!("edit-{}.map", self.copies));
        let last = self.file.replace(map.clone());
        params.shared = Some(super::shared_of(&source));
        (params.map, params.region, params.store, params.keep) = (map.clone(), None, None, true);
        let level = app.light_level(&app.data_root());
        let (done, copy) = channel();
        thread::Builder::new()
            .name("h2studio-level-copy".into())
            .spawn(move || {
                let written = stored::changes(&source, &recoloured).and_then(|pictures| {
                    let snapshot = snapshot.with_pictures(pictures);
                    snapshot.write_like(&source, &map, last.as_deref()).map_err(|e| e.to_string())
                });
                let written = written.map(|_| {
                    let laid = brought.and_then(|brought| brought.map_or_else(|| Ok(BTreeMap::new()), |brought| brought.into_copy(&map)));
                    let (numbers, lacks) = laid.map_or_else(|why| (BTreeMap::new(), Some(why)), |numbers| (numbers, None));
                    // The level is drawn all the same with no baked light.
                    let light = level.map_or(Ok(Light::None), |level| play_copy::stage(&level, &map));
                    let light = light.unwrap_or_else(|why| {
                        eprintln!("studio: the level view's copy has no baked light: {why}");
                        Light::None
                    });
                    Written { light, numbers, lacks }
                });
                // The process has read the copy before this one.
                if let Some(last) = last {
                    let _ = std::fs::remove_file(last);
                }
                let _ = done.send(written);
            })
            .map_err(|e| format!("starting the copy: {e}"))?;
        Ok((copy, Job { params, bytes: None, numbers: BTreeMap::new() }))
    }
}

#[cfg(test)]
#[path = "edits_tests.rs"]
mod tests;
