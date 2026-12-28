//! Where the pictures of a film read the disc in a browser: the open level's
//! own files, with the edits of its tags. The page has the bytes of no other
//! level, so whoever a film has from another one is looked for in this one,
//! by the same name (docs/apps/studio/short-film.md, "In the browser").
//!
//! A film that stands in the level has it as the World page does: its
//! surfaces, its objects and its air are read by the reads of that page, and
//! are the same ones on the device.

use std::path::PathBuf;
use std::sync::Arc;

use film_view::{Behind, Discs};
use level_frame::SharedScene;
use level_view::scene::{Files, Tables};
use scenario_edit::render::SharedWorlds;
use short_film::{Backdrop, Film};

use crate::app::App;
use crate::app::art_reads::{READING, is_reading};
use crate::app::campaign_levels::MatchView;
use crate::app::disc_reads::Disc;
use crate::app::tag_browse::ShownMap;

/// How large the level is drawn while more of it is read: nobody sees it.
const LEAST: [u32; 2] = [64, 36];

/// The open level.
struct Here {
    map: ShownMap,
    tables: Tables,
    disc: Disc,
}

impl Discs for Here {
    fn files(&self, _map: &str) -> Result<Files, String> {
        self.map.unpainted().open_native()
    }

    fn tables(&self) -> Result<Tables, String> {
        Ok(self.tables.clone())
    }

    fn read(&self, what: u64, job: &mut dyn FnMut() -> Result<(), String>) -> Option<Result<(), String>> {
        match self.disc.read(("a film's people", what), || job()) {
            Err(why) if is_reading(&why) => None,
            got => Some(got),
        }
    }
}

type Faces = Arc<[[[f32; 3]; 3]]>;

/// The open level as a film stands in it.
#[derive(Default)]
pub(crate) struct Level {
    /// The one a film, or a new one, is to stand in, until that is known.
    pub asked: Option<String>,
    /// How far it is read, and by which name the film calls it.
    pub behind: Option<(String, Result<Behind, String>)>,
    /// Which level it is of: its number and the count of what it opened.
    of: (u64, u64),
    faces: Option<Faces>,
}

impl App {
    /// See the native build's: another level, or its tags as they are after
    /// an edit, are read again.
    pub(crate) fn film_source(&self) -> Option<PathBuf> {
        let file = self.start.file.as_deref()?;
        self.loaded_map().map(|_| PathBuf::from(format!("{file}/{}/{}", self.level, self.shown_tags().rev())))
    }

    /// The open level. [`READING`] while the game's own tables come.
    pub(crate) fn film_discs(&self) -> Result<Arc<dyn Discs>, String> {
        if self.film_source().is_none() {
            return Err("Open a level first: who and what is in a film comes from it".to_owned());
        }
        if !self.tables_in() {
            return Err(READING.to_owned());
        }
        let tables = self.level_tables().ok_or("The game's own tables did not read, and a film is drawn with them")?;
        Ok(Arc::new(Here { map: self.shown_map()?, tables, disc: self.disc() }))
    }

    /// Why no film can stand in `level`, unless it is the open one.
    pub(crate) fn film_level_off(&self, level: &str) -> Option<String> {
        let open = self.loaded_map();
        if open.is_some_and(|map| map.eq_ignore_ascii_case(level)) {
            return None;
        }
        Some(format!("{level} is not open. The browser has one level at a time: open it, and the film stands in it"))
    }

    /// The level that is wanted now: by the film that is looked at or whose
    /// video waits, or by the one that is picked.
    fn film_level_wanted(&self) -> Option<String> {
        let stands = |film: &Film| match &film.backdrop {
            Backdrop::Level { level, .. } => Some(level.clone()),
            _ => None,
        };
        let front = self.film_in_front();
        let looked_at = || match &self.film.desk {
            Some(desk) => stands(desk.film()),
            None => match &self.film.draft.backdrop {
                Backdrop::Level { level, .. } => Some(level.clone()),
                _ => None,
            },
        };
        let waits = self.film.videos.waits_for().and_then(stands);
        waits.or_else(|| self.film.level.asked.clone().filter(|_| front)).or_else(|| looked_at().filter(|_| front))
    }

    /// Once a frame: reads more of the level a film stands in, and gives what
    /// there is of it to the pictures.
    pub(crate) fn film_reads_level(&mut self, studio: &mut crate::ui::Studio, gpu: &mut crate::viewport::Gpu<'_>) {
        let of = (self.level, self.session.world_rev());
        if self.film.level.of != of {
            self.film.level = Level { of, asked: self.film.level.asked.take(), ..Level::default() };
        }
        let Some(level) = self.film_level_wanted() else { return };
        if let Some(why) = self.film_level_off(&level) {
            self.film.level.behind = Some((level, Err(why)));
            return;
        }
        let whole = |app: &Self| app.level_art_read() && app.level_scenery_read() && app.level_objects_read() && app.session.collision().is_some();
        if !whole(self) && self.level_art_failed().is_none() {
            crate::perf::keep_drawing("a film's level");
            let camera = *self.session.camera();
            let _unseen = MatchView.draw(self, studio, gpu, camera, LEAST, None);
        }
        let read = match self.level_art_failed() {
            Some(why) => Err(format!("{level} cannot be drawn: {why}")),
            None => Ok(self.film_behind(studio.picture.worlds(), !whole(self), gpu)),
        };
        self.film.level.behind = Some((level, read));
    }

    fn film_behind(&mut self, worlds: Option<SharedWorlds>, reading: bool, gpu: &crate::viewport::Gpu<'_>) -> Behind {
        if self.film.level.faces.is_none()
            && let Some(collision) = self.session.collision()
        {
            self.film.level.faces = Some(collision.surfaces.iter().flat_map(|s| s.triangles()).collect());
        }
        let there = self.read_level_scenery(gpu.ctx);
        let mut gaps = there.missing.clone();
        gaps.push("its water is not in a film in the browser".to_owned());
        Behind {
            worlds,
            faces: self.film.level.faces.clone(),
            opening: Some(*self.session.camera()),
            fog: there.view_fog,
            sun: None,
            lit: self.read_level_objects(gpu.ctx),
            sky: there.sky,
            decals: there.decals.map(|d| d as SharedScene),
            plants: there.plants.map(|p| p as SharedScene),
            haze: there.fog.map(|f| f as SharedScene),
            reading,
            gaps,
        }
    }
}
