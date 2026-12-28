//! What the page's parts share: a film, a screenshot or a clip held for
//! the frame, the words it goes by, its picture, and the row a pane says a
//! fact on.

use std::path::Path;

use crate::app::App;
use crate::app::films::{self, ClipRow, FilmRow, Key, ShotRow};
use crate::ui::kit::card::Shown;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Pad};
use crate::ui::kit::tokens::space;
use crate::ui::shell::Cx;

pub(super) use crate::ui::screens::parts::facts::{band, counted, fact};

/// A wrapped reason kept clear of the pane's edges.
pub(super) fn explain(ui: &dear_imgui_rs::Ui, level: Level, words: &str) {
    layout::column(ui, |column| {
        column.inset(Pad::sides(space::EDGE, space::ICON), |column| {
            column.put(|width| feedback::explain(ui, level, words, width));
        });
    });
}

/// The names the page's pictures have on the GPU.
const PICTURES: &str = "captures-";
/// The whole picture of the screenshot that is open.
pub(super) const WHOLE: &str = "captures-whole-";

/// What a key stands for. The list changes while it is drawn, so this is a
/// copy.
#[derive(Clone, Debug)]
pub(super) enum Thing {
    Film(FilmRow),
    Shot(ShotRow),
    /// A clip, and its film when that is there.
    Clip(ClipRow, Option<FilmRow>),
}

impl Thing {
    pub(super) fn at(app: &App, key: &Key) -> Option<Self> {
        let films = &app.films;
        match key {
            Key::File(path) => films.film(path).cloned().map(Self::Film).or_else(|| films.shot(path).cloned().map(Self::Shot)),
            Key::Clip { .. } => {
                let clip = films.clip_at(key)?;
                let film = clip.film_path.as_deref().and_then(|p| films.film(p));
                Some(Self::Clip(clip.clone(), film.cloned()))
            }
        }
    }

    pub(super) fn icon(&self) -> Icon {
        match self {
            Self::Film(_) => Icon::Film,
            Self::Shot(_) => Icon::Picture,
            Self::Clip(..) => Icon::Clip,
        }
    }

    /// The file it is, or for a clip its film's.
    pub(super) fn path(&self) -> Option<&Path> {
        match self {
            Self::Film(f) => Some(&f.path),
            Self::Shot(s) => Some(&s.path),
            Self::Clip(c, _) => c.film_path.as_deref(),
        }
    }

    /// The level it was made on, by its map file.
    fn map(&self) -> Option<&str> {
        let map = match self {
            Self::Film(f) => &f.map,
            Self::Shot(s) => s.meta.map.as_ref()?,
            Self::Clip(c, _) => &c.map,
        };
        (!map.is_empty()).then_some(map)
    }

    pub(super) fn name(&self, app: &App) -> String {
        match self {
            Self::Film(f) => f.map_title(level_of(app, &f.map).as_deref()),
            Self::Shot(_) => self.map().map_or_else(|| "Screenshot".into(), |m| level(app, m)),
            Self::Clip(c, _) => c.title(),
        }
    }

    /// The line under its name. `day` when it stands under its day.
    pub(super) fn line(&self, app: &App, day: bool) -> String {
        let when = |ms: u64| if day { time_of_day(ms) } else { films::date_line(ms) };
        if self.wrong().is_some() {
            return "Can't be played here".into();
        }
        let mut parts: Vec<String> = Vec::new();
        match self {
            Self::Film(f) => {
                parts.extend(f.game_type.clone());
                parts.push(when(f.started_ms));
                match app.films.clips_of(f).len() {
                    0 => {}
                    n => parts.push(counted(n, "clip")),
                }
            }
            Self::Shot(s) => {
                parts.push(when(s.taken_ms));
                parts.push(films::size_line(s.bytes));
            }
            Self::Clip(c, film) => {
                parts.push(level(app, &c.map));
                parts.extend(film.as_ref().map(|f| when(f.started_ms)));
            }
        }
        parts.join(", ")
    }

    /// How long it is, or how big.
    pub(super) fn tag(&self) -> String {
        match self {
            Self::Film(f) => films::clock(f.seconds()),
            Self::Shot(s) => format!("{} \u{d7} {}", s.width, s.height),
            Self::Clip(c, _) => films::clock(c.seconds()),
        }
    }

    /// Why it can't be played.
    pub(super) fn wrong(&self) -> Option<&str> {
        match self {
            Self::Film(f) => f.retired.as_deref().or(f.problem.as_deref()),
            Self::Shot(_) => None,
            Self::Clip(c, film) => c.problem.as_deref().or_else(|| film.as_ref()?.retired.as_deref()),
        }
    }

    /// Its picture, small: a film's is a screenshot taken from it, or its
    /// level's.
    pub(super) fn picture(&self, cx: &mut Cx<'_, '_>) -> Option<Shown> {
        let shot = match self {
            Self::Shot(s) => Some(s.path.clone()),
            Self::Film(f) => from_film(cx.app, &f.path),
            Self::Clip(c, _) => c.film_path.as_deref().and_then(|p| from_film(cx.app, p)),
        };
        if let Some(path) = shot
            && let Some(Ok(picture)) = cx.app.films.pictures.get(&path, true)
        {
            let picture = picture.clone();
            let on = cx.studio.map_list.picture(cx.gpu, &format!("{PICTURES}{}", path.display()), &picture)?;
            return Some((on, [picture.width, picture.height]));
        }
        if matches!(self, Self::Shot(_)) {
            return None;
        }
        let map = self.map()?;
        let picture = cx.app.halo2_card(map)?.picture.clone()?;
        let on = cx.studio.map_list.picture(cx.gpu, &format!("{PICTURES}level:{map}"), &picture)?;
        Some((on, [picture.width, picture.height]))
    }
}

/// A screenshot that was taken from the film at `film`.
fn from_film(app: &App, film: &Path) -> Option<std::path::PathBuf> {
    let name = film.to_string_lossy();
    app.films.shots.iter().find(|s| s.meta.film.as_deref() == Some(&*name)).map(|s| s.path.clone())
}

fn level_of(app: &App, map: &str) -> Option<String> {
    let name = app.name_of_map(map);
    (name != map).then_some(name)
}

/// A level's name.
pub(super) fn level(app: &App, map: &str) -> String {
    level_of(app, map).unwrap_or_else(|| films::title_words(map))
}

/// The team by its number, and nothing in a game with none.
pub(super) fn team(team: i32) -> String {
    if team < 0 { String::new() } else { boot::theater_ui::adapter::team_name(team) }
}

fn time_of_day(ms: u64) -> String {
    if ms == 0 {
        return "Unknown date".into();
    }
    let (.., h, m) = films::local_time(ms);
    format!("{h:02}:{m:02}")
}

/// The last part of a path.
pub(super) fn leaf(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_and_a_path_read_as_words() {
        assert_eq!([0, 1, 2].map(|n| counted(n, "clip")), ["0 clips", "1 clip", "2 clips"]);
        assert_eq!(team(-1), "");
        assert_eq!(leaf(Path::new("/a/films/one.h2film")), "one.h2film");
    }
}
