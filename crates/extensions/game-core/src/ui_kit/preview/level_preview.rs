//! The game's own screens about one level, with a picture, a name and a
//! description that are not on the disc yet
//! (docs/apps/studio/design/level-picture.md, "In the game"): the list the
//! level is chosen from and the lobby it is played from.
//!
//! The screens, their art, their fonts and their other words are the
//! disc's ([`Disc::render_retail`]); the level's own words and picture
//! stand where the game's code puts a level's. What the lists hold
//! beside it is the caller's: the game fills them from the maps installed.

use std::collections::BTreeMap;

use anyhow::{Context, Result};

use super::retail_sample::{Fill, ListSample, PaneSample, RetailSample, for_screen};
use super::{Canvas, Disc, Image, Retail, RetailEdits, Setting};

pub const LOBBY: &str = r"ui\screens\game_shell\pregame_lobby\pregame_lobby";
pub const SELECT_MAP: &str = r"ui\screens\game_shell\mp_map_select\mp_map_select_lobby";
pub const SELECT_LEVEL: &str = r"ui\screens\game_shell\load_level\load_level";

/// A block's `level:` that means the level being shown, not a map of the
/// disc's list.
pub(super) const OWN: &str = "<this level>";

/// The bitmap each screen has where the game's code puts a level's
/// picture.
const LOBBY_MAP: &str = r"ui\screens\game_shell\pregame_lobby\unknown_map";
const LOBBY_LEVEL: &str = r"ui\global_bitmaps\temp\map_c_the_dervish";
const SELECT_MAP_PICTURE: &str = r"ui\global_bitmaps\temp\map_mp_zanzibar";
const SELECT_LEVEL_PICTURE: &str = r"ui\screens\game_shell\load_level\load_level";

/// The substitution units a level's words are written over.
const MAP_NAME: char = '\u{e408}';
const LEVEL_NAME: char = '\u{e426}';
const LEVEL_DESCRIPTION: char = '\u{e427}';

/// How a level is played, which says where the game shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    #[default]
    Multiplayer,
    Campaign,
}

/// The screens a level's picture is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Screen {
    /// Select Map, or Select Level for a campaign level.
    Select,
    /// The lobby.
    Lobby,
}

impl Screen {
    pub const ALL: [Screen; 2] = [Screen::Select, Screen::Lobby];
}

/// The window's shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Shape {
    /// 4:3, the game's own canvas.
    #[default]
    Standard,
    /// 16:9 ([`super::wide`]).
    Wide,
}

impl Shape {
    pub const ALL: [Shape; 2] = [Shape::Standard, Shape::Wide];

    /// The canvas in UI units.
    pub fn size(self) -> [u32; 2] {
        match self {
            Shape::Standard => [640, 480],
            Shape::Wide => [854, 480],
        }
    }
}

/// A level as the screens show it.
#[derive(Clone, Default)]
pub struct Level {
    pub kind: Kind,
    pub name: String,
    pub description: String,
    /// The list's title: a map list's category. None is the screen's own.
    pub title: Option<String>,
    /// The list it is chosen from, and its own row there.
    pub rows: Vec<String>,
    pub row: usize,
    /// Its picture as the game's slot holds it, 220 by 207 with its border
    /// (`content::map_list::picture::slot`). None shows what the game
    /// shows for a level without one.
    pub picture: Option<Image>,
}

/// [`Level`] as the states of the screens it is on.
pub(super) struct Own {
    kind: Kind,
    samples: Vec<RetailSample>,
    picture: Option<Image>,
}

impl Own {
    pub(super) fn sample(&self, tag: &str) -> Option<&RetailSample> {
        self.samples.iter().find(|s| s.screen.eq_ignore_ascii_case(tag))
    }

    pub(super) fn picture(&self) -> Option<&Image> {
        self.picture.as_ref()
    }

    /// The lobby's pane for this kind of game.
    pub(super) fn lobby_pane(&self) -> usize {
        match self.kind {
            Kind::Multiplayer => 0,
            Kind::Campaign => 1,
        }
    }

    fn of(level: &Level) -> Result<Own> {
        let picture = || Fill { level: Some(OWN.to_owned()), ..Fill::default() };
        let hidden = || Fill { hide: true, ..Fill::default() };
        let says = |text: &str| Fill { text: Some(text.to_owned()), ..Fill::default() };

        let mut lobby = for_screen(LOBBY)
            .map_err(anyhow::Error::msg)?
            .context("the lobby has no sample")?
            .clone();
        for (unit, words) in [
            (MAP_NAME, &level.name),
            (LEVEL_NAME, &level.name),
            (LEVEL_DESCRIPTION, &level.description),
        ] {
            lobby.tokens.insert(unit, words.clone());
        }
        for (pane, block) in [(0, LOBBY_MAP), (1, LOBBY_LEVEL)] {
            let fill = match (&level.picture, pane) {
                (Some(_), _) => picture(),
                // The tag's own block is the game's "no picture".
                (None, 0) => Fill::default(),
                (None, _) => hidden(),
            };
            lobby.panes.entry(pane).or_default().blocks.insert(block.to_owned(), fill);
        }

        let (screen, block, over) = match level.kind {
            Kind::Multiplayer => (SELECT_MAP, SELECT_MAP_PICTURE, Some(LOBBY.to_owned())),
            Kind::Campaign => (SELECT_LEVEL, SELECT_LEVEL_PICTURE, None),
        };
        let shown = if level.picture.is_some() { picture() } else { hidden() };
        let mut blocks = BTreeMap::from([
            (block.to_owned(), shown),
            ("text.0".to_owned(), says(&level.description)),
        ]);
        if let Some(title) = &level.title {
            blocks.insert("title".to_owned(), says(title));
        }
        let rows = if level.rows.is_empty() { vec![says(&level.name)] } else { level.rows.iter().map(|r| says(r)).collect() };
        let focus = level.row.min(rows.len() - 1);
        let select = RetailSample {
            screen: screen.to_owned(),
            over,
            panes: BTreeMap::from([(
                0,
                PaneSample { blocks, lists: BTreeMap::from([(0, ListSample { rows, focus })]) },
            )]),
            ..RetailSample::default()
        };
        Ok(Own { kind: level.kind, samples: vec![lobby, select], picture: level.picture.clone() })
    }
}

impl Disc {
    /// `screen` with `level` on it, in a window of `shape`.
    pub fn render_level(&self, level: &Level, screen: Screen, shape: Shape) -> Result<Canvas> {
        let own = Own::of(level)?;
        let (tag, pane) = match (screen, level.kind) {
            (Screen::Lobby, _) => (LOBBY, own.lobby_pane()),
            (Screen::Select, Kind::Multiplayer) => (SELECT_MAP, 0),
            (Screen::Select, Kind::Campaign) => (SELECT_LEVEL, 0),
        };
        let r = Retail { tag, pane, text: &|_| None, cells: &[], footer: None, rows: None, sample: None };
        let on = Setting { level: Some(&own), width: shape.size()[0], ..Setting::default() };
        self.render_retail_on(&r, &RetailEdits::default(), true, &on)
    }

    /// The disc's levels of `kind` in the order the game lists them: each
    /// one's map file without `.map`, and its name.
    pub fn levels(&self, kind: Kind) -> Vec<(String, String)> {
        use crate::ui_kit::level_art::stem;
        let mut map = self.map.borrow_mut();
        match kind {
            Kind::Multiplayer => {
                let mut v = tags::ui_levels::read_mp(&mut *map).unwrap_or_default();
                v.sort_by_key(|l| l.sort);
                v.into_iter().map(|l| (stem(&l.path), l.name)).collect()
            }
            Kind::Campaign => tags::ui_levels::read_campaign(&mut *map)
                .unwrap_or_default()
                .into_iter()
                .map(|l| (stem(&l.path), l.name))
                .collect(),
        }
    }

    /// The picture the disc has for the level of map file `stem`, or with
    /// none for its first multiplayer map: every slot has the same border.
    pub fn level_slot(&self, stem: Option<&str>) -> Option<Image> {
        let stem = match stem {
            Some(s) => s.to_owned(),
            None => self.levels(Kind::Multiplayer).into_iter().next()?.0,
        };
        self.art(&super::Art::Level { stem })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(kind: Kind) -> Level {
        Level {
            kind,
            name: "Glass Quarry".into(),
            description: "A pit with a bridge.".into(),
            title: Some("Custom Maps".into()),
            rows: vec!["Dune".into(), "Glass Quarry".into()],
            row: 1,
            picture: Some(Image { width: 220, height: 207, rgba: [250, 0, 250, 255].repeat(220 * 207) }),
        }
    }

    /// The level's words and picture are where the game writes a level's:
    /// the lobby's units, the list's rows and the description beside it.
    #[test]
    fn a_level_is_in_every_place_its_screens_show_one() {
        let own = Own::of(&level(Kind::Multiplayer)).unwrap();
        let lobby = own.sample(LOBBY).unwrap();
        assert_eq!(lobby.tokens[&MAP_NAME], "Glass Quarry");
        assert_eq!(lobby.tokens[&LEVEL_DESCRIPTION], "A pit with a bridge.");
        assert_eq!(lobby.panes[&0].blocks[LOBBY_MAP].level.as_deref(), Some(OWN));
        assert_eq!(lobby.panes[&1].blocks[LOBBY_LEVEL].level.as_deref(), Some(OWN));
        let select = own.sample(SELECT_MAP).unwrap();
        assert_eq!(select.over.as_deref(), Some(LOBBY));
        let pane = &select.panes[&0];
        assert_eq!(pane.blocks[SELECT_MAP_PICTURE].level.as_deref(), Some(OWN));
        assert_eq!(pane.blocks["text.0"].text.as_deref(), Some("A pit with a bridge."));
        assert_eq!(pane.blocks["title"].text.as_deref(), Some("Custom Maps"));
        assert_eq!((pane.lists[&0].rows.len(), pane.lists[&0].focus), (2, 1));
        assert!(own.sample(SELECT_LEVEL).is_none(), "a multiplayer map is not on Select Level");
        let own = Own::of(&level(Kind::Campaign)).unwrap();
        assert!(own.sample(SELECT_LEVEL).is_some_and(|s| s.over.is_none()));
        assert_eq!(own.lobby_pane(), 1);
    }

    /// With no picture the lobby keeps the game's own "no picture" and the
    /// list shows none; nothing of another level's stands in.
    #[test]
    fn a_level_without_a_picture_shows_none_of_another_s() {
        let own = Own::of(&Level { picture: None, rows: vec![], ..level(Kind::Multiplayer) }).unwrap();
        assert_eq!(own.sample(LOBBY).unwrap().panes[&0].blocks[LOBBY_MAP], Fill::default());
        let pane = &own.sample(SELECT_MAP).unwrap().panes[&0];
        assert!(pane.blocks[SELECT_MAP_PICTURE].hide);
        assert_eq!(pane.lists[&0].rows[0].text.as_deref(), Some("Glass Quarry"), "a list of itself");
    }

    /// Both screens of both kinds, 4:3 and wide, from the disc: the
    /// picture's colour is on each where the tag has the level's picture.
    /// Skipped without a disc; written to `H2_UI_PREVIEW_DIR` when set.
    #[test]
    fn the_screens_show_the_picture_at_both_shapes() {
        let iso = std::env::var_os("H2_DISC").map(std::path::PathBuf::from).unwrap_or_else(|| {
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso")
        });
        if !iso.exists() {
            eprintln!("no disc at {}; skipped", iso.display());
            return;
        }
        let d = Disc::open(&iso).unwrap();
        assert!(d.levels(Kind::Multiplayer).len() > 5 && d.levels(Kind::Campaign).len() > 5);
        let slot = d.level_slot(None).expect("the disc's first picture");
        assert_eq!((slot.width, slot.height), (220, 207));
        for kind in [Kind::Multiplayer, Kind::Campaign] {
            for screen in Screen::ALL {
                for shape in Shape::ALL {
                    let c = d.render_level(&level(kind), screen, shape).unwrap();
                    assert_eq!([c.width, c.height], shape.size());
                    // A place in the picture no text is drawn over: on the
                    // select screens its box is 39 to 259 across, in the
                    // lobby -152 to 68 with the options over its left.
                    let (x, y) = match (screen, kind) {
                        (Screen::Lobby, _) => (55, -100),
                        (Screen::Select, Kind::Multiplayer) => (139, 35),
                        (Screen::Select, Kind::Campaign) => (149, 73),
                    };
                    let at = (((240 - y) * c.width as i32 + c.width as i32 / 2 + x) * 4) as usize;
                    let p = &c.rgba[at..at + 3];
                    assert!(p[0] > 200 && p[1] < 60 && p[2] > 200, "{kind:?} {screen:?} {shape:?}: {p:?}");
                    if let Some(dir) = std::env::var_os("H2_UI_PREVIEW_DIR") {
                        let name = format!("level-{kind:?}-{screen:?}-{shape:?}.png").to_lowercase();
                        c.write_png(&std::path::Path::new(&dir).join(name)).unwrap();
                    }
                }
            }
        }
    }
}
