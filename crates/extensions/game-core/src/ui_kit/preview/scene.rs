//! The 3D pictures a retail screen's picture is drawn with
//! (docs/apps/studio/main-menu.md, "The 3D scene"). [`Disc`] draws a
//! screen's bitmaps and texts on the CPU and has no renderer. A host that
//! has one (Studio) hands over the scene behind the shell and the model
//! scenes as finished pictures, and they are laid where the game's
//! widget order puts them.

use anyhow::Result;

use super::{Canvas, Disc, Image, Retail, RetailEdits, Setting};

/// One model scene of the pane drawn, as a picture of its viewport.
pub struct ModelPicture {
    /// The viewport's left and top in UI units.
    pub at: [i16; 2],
    /// The scene's render depth bias: it is drawn after the pane's
    /// bitmaps of its own bias or less, before those of more (the
    /// overlay's sort `0x002356d8`, docs/formats/tags/ui.md).
    pub bias: i16,
    /// The viewport's pixels, clear where the scene draws nothing.
    pub image: Image,
}

/// The pictures of a screen's 3D parts.
#[derive(Default)]
pub struct ScenePictures {
    /// The scene behind the shell, 640 by 480; none: black.
    pub ground: Option<Image>,
    pub models: Vec<ModelPicture>,
}

impl ScenePictures {
    /// Draws the models that come before a bitmap of `bias` (all that are
    /// left with `None`) and drops them from `left`, which is sorted by
    /// bias.
    pub(super) fn draw_before(c: &mut Canvas, left: &mut Vec<&ModelPicture>, bias: Option<i16>) {
        let n = bias.map_or(left.len(), |b| left.iter().take_while(|m| m.bias < b).count());
        for m in left.drain(..n) {
            c.image(&m.image, i32::from(m.at[0]), i32::from(m.at[1]), 255);
        }
    }
}

impl Disc {
    /// [`Disc::render_retail_edited`] with the screen's 3D parts from
    /// `scene`. A dialog is drawn over its opener on the same ground; the
    /// opener's own model scenes are not drawn.
    pub fn render_retail_scene(&self, r: &Retail<'_>, edits: &RetailEdits, scene: &ScenePictures) -> Result<Canvas> {
        let on = Setting { ground: scene.ground.as_ref(), models: &scene.models, ..Setting::default() };
        self.render_retail_on(r, edits, true, &on)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(bias: i16, at: [i16; 2], v: u8) -> ModelPicture {
        ModelPicture { at, bias, image: Image { width: 1, height: 1, rgba: vec![v, v, v, 255] } }
    }

    /// A model goes down after the bitmaps of its bias and before the
    /// next bias's, in bias order, and once.
    #[test]
    fn models_are_drawn_between_the_bitmaps_their_bias_puts_them_between() {
        let mut c = Canvas::new(640, 480, [0, 0, 0, 255]);
        let at = |c: &Canvas, x: usize| c.rgba[(240 * 640 + 320 + x) * 4];
        let models = [model(0, [0, 0], 10), model(1, [1, 0], 20), model(3, [2, 0], 30)];
        let mut left: Vec<&ModelPicture> = models.iter().collect();
        ScenePictures::draw_before(&mut c, &mut left, Some(1));
        assert_eq!((at(&c, 0), at(&c, 1), at(&c, 2)), (10, 0, 0), "only the one before bias 1");
        ScenePictures::draw_before(&mut c, &mut left, Some(1));
        assert_eq!(left.len(), 2, "a bitmap of the same bias comes before the model");
        ScenePictures::draw_before(&mut c, &mut left, None);
        assert_eq!((at(&c, 1), at(&c, 2)), (20, 30));
        assert!(left.is_empty());
    }
}
