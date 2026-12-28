//! What wears the picture as the game's own renderer draws it, with what is
//! painted on it (docs/apps/studio/design/picture.md, "Both sides"): its
//! glow, its shine and its bumps, from where the page and its cards look at
//! it.

use scenario_edit::geometry::Camera;

use super::ways::{Sight, Ways};
use super::{App, BACKGROUND, Subject, Worn};
use crate::app::in_hands::seen::Way;
use crate::app::model_view::Orbit;
use crate::app::object_picture::{Floor, Shot, Still, Stood};

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Why nothing that wears the picture in front can be drawn as in the
    /// game: only the open level's pictures are on what the game reads.
    fn bitmap_out_of_game(&self) -> Option<&'static str> {
        if self.browsing().is_some() {
            return Some("The game draws the open level alone");
        }
        match self.pixels.live {
            None if self.pixels.copy > 0 => {
                Some("A smaller copy is on it in the game once it is built")
            }
            None => Some("The open level does not have this picture yet"),
            Some(_) => None,
        }
    }

    fn game_shot(&self, camera: Camera, size: [u32; 2], seconds: Option<f64>) -> Shot {
        Shot {
            backdrop: None,
            camera,
            size,
            seconds,
            flat: !self.lit(),
            background: BACKGROUND,
            floor: Floor::None,
        }
    }

    /// What the page paints on as the game has it stand, and how it is looked
    /// at: the very place its skin is met at. Or why the game does not draw
    /// it.
    pub(crate) fn bitmap_in_game(
        &mut self,
        size: [u32; 2],
        seconds: Option<f64>,
    ) -> Result<(Vec<Stood>, Shot), String> {
        if let Some(why) = self.bitmap_out_of_game() {
            return Err(why.to_owned());
        }
        let tag = self.pixels.tag.clone().ok_or("no picture is open")?;
        let users = self.bitmap_users(&tag)?;
        let Subject::User(key) = self.bitmap_preview_subject(&users) else {
            return Err("It is on a plain shape".to_owned());
        };
        let user = users
            .iter()
            .find(|u| u.key() == key)
            .ok_or("nothing wears it")?;
        let worn = self.bitmap_worn(user)?;
        if worn.stood.is_empty() {
            return Err(if user.surface.is_some() {
                "The level's own surfaces are in the World view"
            } else {
                "The copy it has from far away"
            }
            .to_owned());
        }
        let orbit = self.bitmap_preview.orbit;
        let camera = worn
            .mesh
            .bounds()
            .map(|round| orbit.camera(round, size))
            .ok_or("Its model has no faces")?;
        Ok((worn.stood.clone(), self.game_shot(camera, size, seconds)))
    }

    /// The same of one of the ways it is seen, as its card looks at it.
    pub(crate) fn bitmap_way_in_game(
        &self,
        sight: &Sight,
        way: Way,
        size: [u32; 2],
        seconds: Option<f64>,
    ) -> Option<(Vec<Stood>, Shot)> {
        if self.bitmap_out_of_game().is_some() || sight.worn.stood.is_empty() {
            return None;
        }
        Some((
            sight.worn.stood.clone(),
            self.game_shot(sight.camera(way, size), size, seconds),
        ))
    }

    /// The same of one of all that wear the picture, small.
    pub(crate) fn bitmap_worn_in_game(
        &self,
        worn: &Worn,
        size: [u32; 2],
        seconds: Option<f64>,
    ) -> Option<(Vec<Stood>, Shot)> {
        if self.bitmap_out_of_game().is_some() || worn.stood.is_empty() {
            return None;
        }
        let camera = Orbit::default().camera(worn.mesh.bounds()?, size);
        Some((worn.stood.clone(), self.game_shot(camera, size, seconds)))
    }

    /// The picture of [`App::bitmap_in_game`] read back, `seconds` on the
    /// clock of what moves in it.
    pub(crate) fn bitmap_game_still(
        &mut self,
        size: [u32; 2],
        seconds: f64,
    ) -> Result<Still, String> {
        let (stood, shot) = self.bitmap_in_game(size, Some(seconds))?;
        self.object_still(None, &stood, &shot)
    }

    /// The cards of `ways` the game draws, read back.
    pub(crate) fn bitmap_card_stills(
        &mut self,
        ways: &Ways,
        size: [u32; 2],
        seconds: f64,
    ) -> Vec<(Way, Still)> {
        let each = ways.each.iter().filter_map(|(way, sight)| {
            Some((
                *way,
                self.bitmap_way_in_game(sight.as_ref().ok()?, *way, size, Some(seconds))?,
            ))
        });
        let shots: Vec<_> = each.collect();
        shots
            .into_iter()
            .filter_map(|(way, (stood, shot))| {
                Some((way, self.object_still(None, &stood, &shot).ok()?))
            })
            .collect()
    }
}
