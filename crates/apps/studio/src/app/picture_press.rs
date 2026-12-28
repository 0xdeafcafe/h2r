//! A stroke on one picture of a material that sinks into its bumps too
//! (docs/apps/studio/design/picture.md, "The material it is in"): what the
//! stroke covered goes on a layer of relief there, in black, and undoing the
//! stroke takes it off again.

use bitmap_edit::{LayerId, Mask, NodeId, Place};
use map::TagId;

use super::App;
use super::model_view::laid::Tile;
use super::picture_material::{Material, PaintOn};
use super::pixels::tag_text;

/// The layer of the bumps that has the strokes made elsewhere.
pub(super) const PRESSED: &str = "Pressed in";

impl Material {
    /// The bumps a stroke on the picture in front sinks into too, or why it
    /// can't. Nothing when it has none, or they are what is in front.
    pub(crate) fn presses(&self) -> Option<Result<TagId, &'static str>> {
        let on = self.on.filter(|on| *on != PaintOn::Bumps)?;
        let (from, to) = (self.picture(on)?, self.picture(PaintOn::Bumps)?);
        let tile = |t: Option<Tile>| t.unwrap_or_default();
        Some(if (from.image, to.image) != (0, 0) {
            Err("Only the first picture of a tag is painted with another")
        } else if tile(from.tile) != tile(to.tile) {
            Err("The bumps repeat another number of times over it, so a stroke would sink in somewhere else")
        } else {
            to.bitmap.ok_or("This level has no such bumps")
        })
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Whether a stroke that begins on the picture in front sinks into its
    /// bumps too: it is asked for, and it can.
    pub(super) fn picture_sinks(&mut self) -> bool {
        self.pixels.press && self.picture_can_sink().is_ok()
    }

    /// The bumps it would sink into, or why it can't.
    pub(crate) fn picture_can_sink(&mut self) -> Result<TagId, String> {
        if self.pixels.live.is_none() {
            return Err("the picture is not in the open level".to_owned());
        }
        if self.pixels.copy > 0 || self.pixels.at != LayerId::default() {
            return Err("only the first picture of a tag, at its full size, is painted with its bumps".to_owned());
        }
        let made = self.picture_material_now()?;
        made.presses().unwrap_or(Err("its material has no other picture that is its bumps")).map_err(str::to_owned)
    }

    /// Has the stroke that just ended on the picture in front, which covered
    /// `cover`, sink into its bumps: a part of that step.
    pub(super) fn picture_sink(&mut self, cover: &Mask) -> Result<(), String> {
        let to = self.picture_can_sink()?;
        let name = self.shown_tags().tag(to).map(|t| tag_text(&t.name)).ok_or("this level has no such bumps")?;
        let (tag, _, _) = self.pixels.front().ok_or("no picture is open")?;
        let (id, _) = self.pixels.live.ok_or("the picture is not in the open level")?;
        let active = self.pixels.active;
        let step = self.textures.step_serial(id);
        // The bumps are in front for as long as this takes.
        let done = self.picture_open(&name, LayerId::default(), None).and_then(|()| {
            self.picture_has_reliefs();
            let before = self.textures.step_serial(to);
            let changed = self.picture_edit(None, |d| {
                d.as_one(|d| {
                    let own = d.nodes().iter().rev().find(|n| n.name == PRESSED && n.relief && n.visible);
                    let id: NodeId = match own.map(|n| n.id) {
                        Some(id) => id,
                        None => d.add_layer(PRESSED, Place::Top)?,
                    };
                    d.put_through(id, [0, 0, 0, 255], cover)
                })
            })?;
            let after = self.textures.step_serial(to).filter(|now| changed > 0 && Some(*now) != before);
            Ok(after)
        });
        let back = self.picture_open(&tag, LayerId::default(), None);
        self.pixels.active = active;
        if let (Some(step), Some(with)) = (step, done?) {
            self.textures.goes_with(step, to, with);
        }
        back
    }
}

#[cfg(test)]
mod tests {
    use super::super::picture_material::{Since, Under};
    use super::*;

    fn made(on: Option<PaintOn>, times: f32) -> Material {
        let under = |on, n, tile| Under { words: String::new(), on: Some(on), slot: n, path: None, bitmap: Some(TagId(n as u32)), image: 0, tile };
        let bumps = Tile { times: [times; 2], from: [0.0; 2] };
        let pictures = vec![under(PaintOn::Colour, 1, None), under(PaintOn::Bumps, 2, Some(bumps))];
        Material { shader: TagId(9), path: String::new(), pictures, glow: None, on, since: Since::default() }
    }

    #[test]
    fn a_stroke_sinks_in_where_the_bumps_lie_as_the_picture_does() {
        assert_eq!(made(Some(PaintOn::Colour), 1.0).presses(), Some(Ok(TagId(2))));
        assert!(matches!(made(Some(PaintOn::Colour), 4.0).presses(), Some(Err(_))));
        assert_eq!(made(Some(PaintOn::Bumps), 1.0).presses(), None, "they are what is painted");
        assert_eq!(made(None, 1.0).presses(), None);
    }
}
