//! What the World's Show menu keeps drawn, remembered between runs
//! (docs/apps/studio/game-view.md, "Studio's marks over the picture"): the
//! kinds whose markers were asked for, the volumes that are shown and
//! whether the areas draw simple, in `<data>/studio/world-show.json`. The rest of the layers are the run's.
use std::fs;
use std::io;
use std::path::PathBuf;

use scenario_edit::layers::{LayerId, Layers};
use scenario_edit::marker_view::game_markers::Style;

use super::game_says::Show;

/// The names of the kinds that are on ([`LayerId::id`]), in Show's order.
type Shown = Vec<String>;

/// The name kept with them while the areas draw simple (`Layers::area_style`).
const SIMPLE_AREAS: &str = "simple_areas";

/// Kept with them too: which of the running game's lines are over the level,
/// when that is not the errors.
fn said_of(kept: &Shown) -> Show {
    Show::ALL.into_iter().find(|show| kept.iter().any(|name| name == show.id())).unwrap_or_default()
}

pub(crate) struct WorldShow {
    file: Option<PathBuf>,
    kept: Shown,
    said: Show,
}

impl Default for WorldShow {
    /// The tests share no file: each that needs one sets a data root.
    fn default() -> Self {
        if cfg!(test) { Self { file: None, kept: Shown::new(), said: Show::default() } } else { Self::at(content::store::default_data_root()) }
    }
}

impl WorldShow {
    /// The choice kept under the data folder `root`: nothing shown when
    /// there is none, or none that reads.
    pub(super) fn at(root: PathBuf) -> Self {
        let file = root.join("studio").join("world-show.json");
        let kept = fs::read(&file).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default();
        let said = said_of(&kept);
        Self { file: Some(file), kept, said }
    }

    /// The rows Show has.
    fn rows() -> impl Iterator<Item = LayerId> {
        LayerId::markers().chain(LayerId::VOLUMES)
    }

    /// Put the kept choice on `layers`. A name no row has is passed over.
    pub(super) fn apply(&self, layers: &mut Layers) {
        for id in Self::rows() {
            let on = self.kept.iter().any(|name| name == id.id());
            if on != layers.marked(id) {
                layers.set_mark(id, on);
            }
        }
        let simple = self.kept.iter().any(|name| name == SIMPLE_AREAS);
        layers.area_style = if simple { Style::Simple } else { Style::InGame };
    }

    /// Which of the running game's lines are over the level.
    pub(super) fn said(&self) -> Show {
        self.said
    }

    pub(super) fn keep_said(&mut self, said: Show, layers: &Layers) -> io::Result<()> {
        self.said = said;
        self.keep(layers)
    }

    /// Keep what `layers` shows, when it differs from what is kept. A solo
    /// is a look at one kind, not the choice.
    pub(super) fn keep(&mut self, layers: &Layers) -> io::Result<()> {
        if layers.solo().is_some() {
            return Ok(());
        }
        let mut shown: Shown = Self::rows().filter(|&id| layers.marked(id)).map(|id| id.id().to_owned()).collect();
        if layers.area_style == Style::Simple {
            shown.push(SIMPLE_AREAS.to_owned());
        }
        if self.said != Show::default() {
            shown.push(self.said.id().to_owned());
        }
        if shown == self.kept {
            return Ok(());
        }
        if let Some(file) = &self.file {
            fs::create_dir_all(file.parent().expect("a file in the data folder"))?;
            content::store::write_atomic(file, &serde_json::to_vec(&shown)?)?;
        }
        self.kept = shown;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use scenario_edit::layers::Preset;
    use scenario_edit::volumes::VolumeKind;

    use super::*;
    use crate::app::Action;
    use crate::play::testing::Temp;
    use crate::App;

    fn on(app: &App) -> Vec<&'static str> {
        WorldShow::rows().filter(|&id| app.layers.marked(id)).map(LayerId::id).collect()
    }

    /// A new data folder opens on the clean picture; what Show turns on is
    /// there again for the next Studio on that folder.
    #[test]
    fn what_show_keeps_drawn_survives_a_restart() {
        let t = Temp::new("world-show");
        let mut app = App::new();
        app.set_data_root(t.0.clone());
        assert!(on(&app).is_empty());
        let mut layers = app.layers.clone();
        layers.set_mark(LayerId::SpawnPoints, true);
        layers.set_mark(LayerId::Volume(VolumeKind::Kill), true);
        app.dispatch(Action::SetLayers(layers));

        let mut again = App::new();
        again.set_data_root(t.0.clone());
        assert_eq!(on(&again), ["spawn_points", "kill_volumes"]);
        // Turned off, it stays off.
        let mut layers = again.layers.clone();
        layers.apply(Preset::Art);
        again.dispatch(Action::SetLayers(layers));
        let mut last = App::new();
        last.set_data_root(t.0.clone());
        assert!(on(&last).is_empty());
    }

    /// The areas' simple outlines are remembered as the marks are, and so
    /// is the way back.
    #[test]
    fn how_areas_draw_survives_a_restart() {
        let t = Temp::new("world-show-areas");
        for style in [Style::Simple, Style::InGame] {
            let mut app = App::new();
            app.set_data_root(t.0.clone());
            let mut layers = app.layers.clone();
            layers.area_style = style;
            app.dispatch(Action::SetLayers(layers));
            let mut again = App::new();
            again.set_data_root(t.0.clone());
            assert_eq!(again.layers.area_style, style);
            assert!(on(&again).is_empty(), "it marks no kind");
        }
    }

    /// Which lines of the running game's are over the level is remembered,
    /// and marks nothing.
    #[test]
    fn what_the_game_may_say_survives_a_restart() {
        let t = Temp::new("world-show-said");
        for show in [Show::Off, Show::Everything, Show::Errors] {
            let mut app = App::new();
            app.set_data_root(t.0.clone());
            app.set_game_text(show);
            let mut again = App::new();
            again.set_data_root(t.0.clone());
            assert_eq!(again.game_text(), show);
            assert!(on(&again).is_empty());
        }
    }

    /// A solo is not remembered, nor is a file that does not read trusted.
    #[test]
    fn a_solo_is_not_kept_and_a_bad_file_shows_nothing() {
        let t = Temp::new("world-show-solo");
        let mut show = WorldShow::at(t.0.clone());
        let mut layers = Layers::default();
        layers.set_solo(Some(LayerId::Flags));
        show.keep(&layers).unwrap();
        assert!(!t.0.join("studio/world-show.json").exists());
        fs::create_dir_all(t.0.join("studio")).unwrap();
        fs::write(t.0.join("studio/world-show.json"), b"not json").unwrap();
        assert!(WorldShow::at(t.0.clone()).kept.is_empty());
    }
}
