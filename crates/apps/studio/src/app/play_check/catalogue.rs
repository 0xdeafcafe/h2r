//! Installed levels and their last recorded checks for Level checks.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use play_check::{Game, Kind, Level, LevelReport};

use super::{App, PlayCheck};

#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub level: Level,
    pub title: String,
    /// Disc and imported levels have their own artwork and provenance.
    pub source: &'static str,
    pub installed: bool,
}

#[derive(Default)]
pub(super) struct Catalogue {
    next_read: Option<Instant>,
    disc: Option<PathBuf>,
    disc_levels: Vec<Level>,
    entries: Vec<Entry>,
    saved: BTreeMap<String, Arc<LevelReport>>,
    error: Option<String>,
}

impl PlayCheck {
    pub(crate) fn entries(&self) -> &[Entry] {
        &self.catalogue.entries
    }

    pub(crate) fn catalogue_error(&self) -> Option<&str> {
        self.catalogue.error.as_deref().or(self.catalogue_read_error.as_deref())
    }

    pub(crate) fn cached_level(&self, game: Game, name: &str) -> Option<Arc<LevelReport>> {
        let key = format!("{}/{}", game.name(), name.to_ascii_lowercase());
        self.catalogue.saved.get(&key).cloned().or_else(|| {
            self.report()?.levels.iter().find(|row| row.level.game == game && row.level.name.eq_ignore_ascii_case(name))
                .map(|report| Arc::new(report.clone()))
        })
    }

    pub(crate) fn last_for(&self, entry: &Entry) -> Option<&LevelReport> {
        self.catalogue.saved.get(&entry.level.load_name).map(Arc::as_ref).or_else(|| self.report().and_then(|report| {
            report.levels.iter().find(|row| row.level.load_name == entry.level.load_name && !row.checks.is_empty())
        }))
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn poll_play_check_catalogue(&mut self) {
        self.poll_play_check_report();
        let now = Instant::now();
        if self.play_check.catalogue.next_read.is_some_and(|next| now < next) {
            return;
        }

        let disc = self.play_check.fixture.is_none().then(|| self.play_disc()).flatten();
        if self.play_check.catalogue.disc != disc {
            let cat = &mut self.play_check.catalogue;
            cat.disc_levels.clear();
            cat.error = None;
            if let Some(path) = disc.as_deref() {
                match boot::level_boot::launch_levels(path) {
                    Ok(levels) => {
                        cat.disc_levels = levels.into_iter().map(|row| {
                            let kind = match row.kind {
                                boot::level_boot::Kind::Campaign => Kind::Campaign,
                                boot::level_boot::Kind::Multiplayer => Kind::Multiplayer,
                            };
                            level(Game::Halo2, row.name, kind)
                        }).collect();
                    }
                    Err(why) => cat.error = Some(format!("Could not list the Halo 2 disc's levels. {why}")),
                }
            }
            cat.disc = disc;
        }

        let mut entries: BTreeMap<_, _> = self.play_check.catalogue.disc_levels.iter().map(|level| {
            let title = self.halo2_card(&level.name).map_or_else(|| level.name.clone(), |card| card.name.clone());
            (level.load_name.clone(), Entry { level: level.clone(), title, source: "On the Halo 2 disc", installed: true })
        }).collect();

        let root = self.tags_root();
        for (game, store) in [
            (Game::Halo1, h1_store::key::Game::Halo1),
            (Game::Halo3, h1_store::key::Game::Halo3),
        ] {
            for row in h1_store::LevelEntry::list_in(store, &root) {
                let title = self.name_in_store(store, &row.stem);
                let source = match (game, row.source.as_str()) {
                    (Game::Halo1, "disc") => "On the Halo disc",
                    (Game::Halo1, _) => "On PC and Custom Edition",
                    _ => "On the Halo 3 disc",
                };
                let kind = match row.kind {
                    h1_store::LevelKind::Campaign => Kind::Campaign,
                    h1_store::LevelKind::Multiplayer => Kind::Multiplayer,
                };
                let level = level(game, row.stem, kind);
                entries.insert(level.load_name.clone(), Entry { level, title, source, installed: true });
            }
        }

        // Retain a row with a recorded result even when its source is away.
        let mut saved = BTreeMap::new();
        let mut error = None;
        for game in Game::ALL {
            let folder = self.play_check.out.join("levels").join(game.name());
            let Ok(files) = std::fs::read_dir(folder) else { continue };
            for path in files.flatten().map(|file| file.path()).filter(|path| level_report(path)) {
                let report = match std::fs::read(&path).map_err(|why| why.to_string()).and_then(|bytes| {
                    serde_json::from_slice::<LevelReport>(&bytes).map_err(|why| why.to_string())
                }) {
                    Ok(report) => report,
                    Err(why) => {
                        error.get_or_insert_with(|| format!("Could not read {}. {why}", path.display()));
                        continue;
                    }
                };
                let level = &report.level;
                let key = level.load_name.clone();
                entries.entry(key.clone()).or_insert_with(|| Entry {
                    title: self.play_check_level_title(level),
                    level: level.clone(),
                    source: if self.play_check.fixture.is_some() { "Stand-in levels" } else { "Source unavailable" },
                    installed: self.play_check.fixture.is_some(),
                });
                saved.insert(key, Arc::new(report));
            }
        }

        // The current report may have been published before its individual
        // level file, or may be a report left by an older runner.
        if let Some(report) = self.play_check.report() {
            for row in &report.levels {
                let level = &row.level;
                entries.entry(level.load_name.clone()).or_insert_with(|| Entry {
                    title: self.play_check_level_title(level),
                    level: level.clone(),
                    source: "Source unavailable",
                    installed: false,
                });
            }
        }
        let cat = &mut self.play_check.catalogue;
        let mut entries: Vec<_> = entries.into_values().collect();
        entries.sort_by(|a, b| {
            let order = |entry: &Entry| if entry.level.kind == Some(Kind::Campaign) { 0 } else { 1 };
            a.source.cmp(b.source).then_with(|| order(a).cmp(&order(b))).then_with(|| {
                if a.level.kind == Some(Kind::Campaign) {
                    a.level.name.cmp(&b.level.name)
                } else {
                    a.title.cmp(&b.title)
                }
            })
        });
        cat.entries = entries;
        cat.saved = saved;
        self.play_check.catalogue_read_error = error;
        cat.next_read = Some(now + Duration::from_secs(2));
    }

    pub(crate) fn play_check_level_picture(&self, level: &Level) -> Option<std::sync::Arc<crate::app::map_pack::Picture>> {
        let store = h1_store::key::Game::from_dir(level.game.name())?;
        let path = h1_store::preview_path(&self.tags_root().join(store.dir()), &level.name)?;
        crate::app::map_cards::file_picture(&path)
    }

    pub(crate) fn play_check_level_title(&self, level: &Level) -> String {
        match level.game {
            Game::Halo1 => self.name_in_store(h1_store::key::Game::Halo1, &level.name),
            Game::Halo2 => self.halo2_card(&level.name).map_or_else(|| level.name.clone(), |c| c.name.clone()),
            Game::Halo3 => self.name_in_store(h1_store::key::Game::Halo3, &level.name),
        }
    }
}

fn level(game: Game, name: String, kind: Kind) -> Level {
    Level { game, load_name: format!("{}/{name}", game.name()), name, kind: Some(kind) }
}

fn level_report(path: &std::path::Path) -> bool {
    path.file_name().and_then(|name| name.to_str()).is_some_and(|name| {
        name.ends_with(".json") && !name.ends_with(".baseline.json")
    })
}
