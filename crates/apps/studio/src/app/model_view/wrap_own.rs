//! Pictures of its own for a material whose pictures others wear too: each of
//! those is added to its bitmap again as it is painted, and the material shows
//! the new one (docs/apps/studio/design/model.md, "Wrap").

use std::collections::BTreeSet;

use map::TagId;
use shader_edit::instance::{Edit, ShaderTag, Slot, SlotKind, SlotValue};

use super::laid::Made;
use super::wearers::{Wearers, once, wearing};
use super::wrap_edit::NO_LEVEL;
use crate::app::shader_users::Graph;
use crate::app::{App, tag_api};

/// A picture: a bitmap, and which image of it.
type Picture = (TagId, usize);

const NOBODY: &str = "Nobody else wears its pictures";
const NO_SLOT: &str = "Its material does not say which pictures it shows, so it can't be given others";

/// The slots of `shader` that show one of `of`, each with which.
fn slots(shader: &ShaderTag, of: &BTreeSet<Picture>, find: impl Fn(&str) -> Option<TagId>) -> Vec<(usize, Picture)> {
    let shows = |slot: usize| {
        let Some(SlotValue::Bitmap { path: Some(path), image, .. }) = shader.value(Slot::new(SlotKind::Bitmap, slot)) else { return None };
        let picture = (find(&path)?, usize::try_from(image).unwrap_or(0));
        of.contains(&picture).then_some((slot, picture))
    };
    (0..shader.slots(SlotKind::Bitmap)).filter_map(shows).collect()
}

/// Why a material that `others` wear too is not given pictures of its own.
fn shared(others: &Wearers) -> Option<String> {
    others.many().map(|many| format!("Its material is on {many} too, which would show the new picture as well"))
}

impl App {
    fn material_of(&self, made: &Made) -> Result<TagId, String> {
        tag_api::find_tag(self.shown_tags(), &made.shader).ok_or_else(|| "Its material is not in this level".to_owned())
    }

    /// Why material `made` of render model `mode` can't be given pictures of
    /// its own, when it can't.
    pub(crate) fn own_pictures_off(&self, graph: &Graph, mode: TagId, made: &Made) -> Option<String> {
        if self.browsing().is_some() || !self.session.is_open() {
            return Some(NO_LEVEL.to_owned());
        }
        let shader = match self.material_of(made) {
            Ok(shader) => shader,
            Err(why) => return Some(why),
        };
        let locked = self.shown_tags().refusal(shader).map(|why| format!("Its material can't be changed: {why}"));
        locked.or_else(|| shared(&wearing(&[shader].into(), mode, graph)))
    }

    /// Gives material `made` of render model `mode` a copy of each of its
    /// pictures that lies on it once and that others wear, as one step of
    /// Undo: how many those are.
    pub(crate) fn own_pictures(&mut self, graph: &Graph, mode: TagId, made: &Made) -> Result<usize, String> {
        if let Some(why) = self.own_pictures_off(graph, mode, made) {
            return Err(why);
        }
        let shader = self.material_of(made)?;
        let worn: BTreeSet<Picture> = once(made).into_iter().filter(|p| self.wearers_of(graph, mode, &[*p].into()).many().is_some()).collect();
        if worn.is_empty() {
            return Err(NOBODY.to_owned());
        }
        let open = self.disc().read(("own pictures", u64::from(shader.0)), || self.shader_doc(shader))?;
        let slots = slots(&open.shader, &worn, |path| tag_api::find_tag(self.shown_tags(), &format!("bitm:{path}")));
        let of: Vec<Picture> = worn.into_iter().filter(|p| slots.iter().any(|(_, at)| at == p)).collect();
        if of.is_empty() {
            return Err(NO_SLOT.to_owned());
        }
        let new = self.copy_images(&of)?;
        let image = |of_slot: &Picture| of.iter().zip(&new).find(|(p, _)| *p == of_slot).map(|(_, n)| *n as i32);
        let edits: Vec<Edit> = slots.iter().filter_map(|(slot, at)| Some(Edit::Image { slot: *slot, image: image(at)? })).collect();
        let before = self.tags.newest_step();
        let done = self.edit_shader(shader, &edits, None);
        let step = self.tags.newest_step().filter(|step| Some(*step) != before);
        match (done, step) {
            (Ok(()), Some(step)) => {
                self.carry_with(step, new.len());
                Ok(new.len())
            }
            (done, _) => {
                self.drop_images(new.len());
                Err(done.err().unwrap_or_else(|| NO_SLOT.to_owned()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_material_on_others_is_not_given_pictures_of_its_own() {
        assert_eq!(shared(&Wearers::default()), None);
        let one = Wearers { models: vec!["rack".to_owned()], level: false };
        assert_eq!(shared(&one).as_deref(), Some("Its material is on 1 model too, which would show the new picture as well"));
    }
}
