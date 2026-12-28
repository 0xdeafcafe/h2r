//! Pictures of its own for a material whose pictures others wear too: each of
//! those is added to its bitmap again as it is painted, and the material shows
//! the new one (docs/apps/studio/design/model.md, "Wrap").

use std::collections::BTreeSet;

use map::TagId;
use shader_edit::instance::{Edit, ShaderTag, Slot, SlotKind, SlotValue};

use super::laid::{Made, Sheet};
use super::wearers::{Wearers, once, wearing};
use super::wrap_edit::NO_LEVEL;
use crate::app::shader_users::Graph;
use crate::app::{App, tag_api};

/// A picture: a bitmap, and which image of it.
type Picture = (TagId, usize);

const NOBODY: &str = "No other material shows its pictures";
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

/// The slot of `shader` that shows `sheet`: by what it is for, then by the
/// picture in it.
fn slot_of(shader: &ShaderTag, sheet: &Sheet, find: impl Fn(&str) -> Option<TagId>) -> Option<usize> {
    let names = shader.names();
    let named = |slot: usize| names.of(Slot::new(SlotKind::Bitmap, slot)).is_some_and(|n| n.name == sheet.name);
    let there = slots(shader, &[(sheet.bitmap, sheet.image)].into(), find);
    there.iter().find(|(slot, _)| named(*slot)).or(there.first()).map(|(slot, _)| *slot)
}

/// Whether another of the materials `all` of a model than the one with
/// `shader` shows `picture`.
fn beside(all: &[Made], shader: &str, (bitmap, image): Picture) -> bool {
    all.iter().filter(|m| m.shader != shader).flat_map(|m| &m.sheets).any(|s| (s.bitmap, s.image) == (bitmap, image))
}

/// Why a material that `others` wear too is not given pictures of its own.
fn shared(others: &Wearers) -> Option<String> {
    others.many().map(|many| format!("Its material is on {many} too, which would show the new picture as well"))
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    fn material_of(&self, made: &Made) -> Result<TagId, String> {
        tag_api::find_tag(self.shown_tags(), &made.shader).ok_or_else(|| "Its material is not in this level".to_owned())
    }

    /// Why material `made` of render model `mode` can't be given pictures of
    /// its own, when it can't. The other model of the same weapon, `two`, can
    /// have the material as well: it shows the copies, which are alike.
    pub(crate) fn own_pictures_off(&self, graph: &Graph, mode: TagId, two: Option<TagId>, made: &Made) -> Option<String> {
        if self.browsing().is_some() || !self.session.is_open() {
            return Some(NO_LEVEL.to_owned());
        }
        let shader = match self.material_of(made) {
            Ok(shader) => shader,
            Err(why) => return Some(why),
        };
        let locked = self.shown_tags().refusal(shader).map(|why| format!("Its material can't be changed: {why}"));
        let shared = || shared(&wearing(&[shader].into(), mode, two, graph));
        locked.or_else(shared).or_else(|| self.with_others(graph, mode, made, shader).is_empty().then(|| NOBODY.to_owned()))
    }

    /// The pictures that lie once on material `made` of render model `mode`,
    /// which is `shader`, and that another material shows, there or anywhere.
    fn with_others(&self, graph: &Graph, mode: TagId, made: &Made, shader: TagId) -> BTreeSet<Picture> {
        let all = self.all_materials(mode);
        let shown = |p: &Picture| beside(&all, &made.shader, *p) || self.wearers_of(graph, mode, &[*p].into(), Some(shader)).many().is_some();
        once(made).into_iter().filter(shown).collect()
    }

    /// Has material `made` show bitmap `picture` where it shows `sheet`, as
    /// one step of Undo. All with the material show it.
    pub(crate) fn wear_picture(&mut self, made: &Made, sheet: &Sheet, picture: TagId) -> Result<(), String> {
        if self.browsing().is_some() || !self.session.is_open() {
            return Err(NO_LEVEL.to_owned());
        }
        let shader = self.material_of(made)?;
        if let Some(why) = self.shown_tags().refusal(shader) {
            return Err(format!("Its material can't be changed: {why}"));
        }
        let path = self.shown_tags().tag(picture).filter(|t| t.group.0 == *b"bitm").map(|t| t.name.clone()).ok_or("Only a picture can be worn")?;
        if picture == sheet.bitmap {
            return Err("It wears that picture already".to_owned());
        }
        let open = self.disc().read(("worn instead", u64::from(shader.0)), || self.shader_doc(shader))?;
        let slot = slot_of(&open.shader, sheet, |path| tag_api::find_tag(self.shown_tags(), &format!("bitm:{path}"))).ok_or(NO_SLOT)?;
        let images = self.image_count(&path);
        let mut edits = vec![Edit::Bitmap { slot, path: Some(path), images }];
        // The new one can have fewer images than the old.
        if sheet.image >= usize::from(images.max(1)) {
            edits.push(Edit::Image { slot, image: 0 });
        }
        self.edit_shader(shader, &edits, None)
    }

    /// Gives material `made` of render model `mode` a copy of each of its
    /// pictures that lies on it once and that other models or other materials
    /// of this one show, as one step of Undo: how many those are. `two` is
    /// as in [`Self::own_pictures_off`].
    pub(crate) fn own_pictures(&mut self, graph: &Graph, mode: TagId, two: Option<TagId>, made: &Made) -> Result<usize, String> {
        if let Some(why) = self.own_pictures_off(graph, mode, two, made) {
            return Err(why);
        }
        let shader = self.material_of(made)?;
        let worn = self.with_others(graph, mode, made, shader);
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
    fn a_picture_another_material_of_the_model_shows_is_not_its_own() {
        let sheet = |bitmap, image| Sheet { name: "Base map".to_owned(), bitmap: TagId(bitmap), image, tile: None };
        let made = |material, shader: &str, image| Made { material, shader: shader.to_owned(), sheets: vec![sheet(5, image)] };
        let all = [made(0, "grip", 0), made(1, "body", 0), made(2, "grip", 0), made(3, "ends", 1)];
        assert!(beside(&all, "grip", (TagId(5), 0)));
        assert!(!beside(&all[2..], "grip", (TagId(5), 0)), "the same material twice, and another image");
    }

    #[test]
    fn a_material_on_others_is_not_given_pictures_of_its_own() {
        assert_eq!(shared(&Wearers::default()), None);
        let one = Wearers { models: vec!["rack".to_owned()], level: false };
        assert_eq!(shared(&one).as_deref(), Some("Its material is on 1 model too, which would show the new picture as well"));
    }
}
