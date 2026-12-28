//! The levels there are, with their pictures, read once a frame.

use std::path::PathBuf;
use std::sync::Arc;

use cmd_import::Game;
use level_sources::Mode;

use crate::app::App;
use crate::app::level_catalog::{Entry, OpenWith, What};
use crate::app::map_pack::Picture;
use crate::ui::kit::card::Shown;
use crate::ui::shell::Cx;

/// What there is to start with when nothing was open before: these first,
/// then any other.
const FIRST: [&str; 6] = ["beavercreek", "coagulation", "zanzibar", "ascension", "lockout", "midship"];

/// A level a source holds.
#[derive(Clone)]
pub(in crate::ui::screens) struct Level {
    pub id: String,
    pub title: String,
    pub open: OpenWith,
    mode: Mode,
    picture: Option<Arc<Picture>>,
}

impl Level {
    fn of(e: &Entry<'_>, open: &OpenWith) -> Self {
        Self { id: e.id.clone(), title: e.title.clone(), open: open.clone(), mode: e.mode, picture: e.picture.cloned() }
    }

    /// The file or folder it is read from.
    pub(in crate::ui::screens) fn file(&self, app: &App) -> Option<PathBuf> {
        match &self.open {
            OpenWith::Content { path, .. } | OpenWith::Evolved { path, .. } => Some(path.clone()),
            OpenWith::Select(_) => app.source().map(|s| s.path().to_owned()),
            OpenWith::SelectHalo1(_) => app.halo1_source().map(|s| s.path().to_owned()),
        }
    }

    /// Its picture on the disc, once that is read.
    pub(in crate::ui::screens) fn picture(&self, app: &App) -> Option<Arc<Picture>> {
        self.picture.clone().or_else(|| {
            let (game, stem) = self.open.identity();
            (game == Game::Halo2).then(|| app.test_level_picture(&stem)).flatten()
        })
    }

    pub(in crate::ui::screens) fn shown(&self, cx: &mut Cx<'_, '_>) -> Option<Shown> {
        let pic = self.picture(cx.app)?;
        let texture = cx.studio.map_list.picture(cx.gpu, &format!("home-{}", self.id), &pic)?;
        Some((texture, [pic.width, pic.height]))
    }

    /// Open it alone, with nothing it had open.
    pub(in crate::ui::screens) fn go(&self, cx: &mut Cx<'_, '_>) {
        cx.app.leave_home();
        cx.app.frame.chain.restore(None);
        cx.actions.push(self.open.clone().action());
    }
}

/// Every level that opens.
pub(in crate::ui::screens) struct Levels {
    all: Vec<Level>,
}

impl Levels {
    pub(in crate::ui::screens) fn read(app: &App) -> Self {
        let catalog = app.level_catalog("");
        let entries = catalog.tabs.iter().flat_map(|t| &t.groups).flat_map(|g| &g.entries);
        let all = entries.filter_map(|e| if let What::Open(with) = &e.what { Some(Level::of(e, with)) } else { None });
        Self { all: all.collect() }
    }

    /// How many Halo 2 levels there are to play.
    pub(in crate::ui::screens) fn halo2(&self) -> usize {
        self.all.iter().filter(|l| l.mode != Mode::Shared && l.open.identity().0 == Game::Halo2).count()
    }

    /// Every Halo 2 level there is to play, once each: the campaign in its
    /// order, then the others as the picker lists them.
    pub(in crate::ui::screens) fn halo2_in_order(&self) -> Vec<&Level> {
        let mut out: Vec<(String, &Level)> = Vec::new();
        for level in self.all.iter().filter(|l| l.mode != Mode::Shared) {
            let (game, stem) = level.open.identity();
            if game != Game::Halo2 {
                continue;
            }
            match out.iter_mut().find(|(held, _)| *held == stem) {
                Some((_, held)) if held.picture.is_none() && level.picture.is_some() => *held = level,
                Some(_) => {}
                None => out.push((stem, level)),
            }
        }
        let mut out: Vec<&Level> = out.into_iter().map(|(_, level)| level).collect();
        out.sort_by_key(|level| level.mode != Mode::Campaign);
        out
    }

    /// Those to start with, the best first.
    pub(in crate::ui::screens) fn first(&self) -> Vec<&Level> {
        let mut first: Vec<&Level> = self.all.iter().filter(|l| l.mode != Mode::Shared).collect();
        first.sort_by_key(|l| {
            let (game, stem) = l.open.identity();
            let named = FIRST.iter().position(|f| *f == stem).filter(|_| game == Game::Halo2);
            (named.unwrap_or(FIRST.len()), game != Game::Halo2, l.mode != Mode::Multiplayer, l.picture.is_none())
        });
        first
    }

    /// The level the editor calls `map`: `halo1_bloodgulch` is Halo 1's
    /// `bloodgulch`. One with a picture before one without.
    pub(in crate::ui::screens) fn named(&self, map: &str) -> Option<&Level> {
        let map = map.strip_suffix(".map").unwrap_or(map).to_ascii_lowercase();
        let (halo2, bare) = match h1_store::key::split_map_name(&map) {
            Some((_, bare)) => (false, bare.to_ascii_lowercase()),
            None => (true, map.clone()),
        };
        let is = |l: &&Level| {
            let (game, stem) = l.open.identity();
            stem == bare && (game == Game::Halo2) == halo2
        };
        self.all.iter().filter(is).min_by_key(|l| l.picture.is_none())
    }
}
