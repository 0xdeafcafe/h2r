//! What a draw of objects leaves out, each with what it is of, so that a host
//! can say it in words of its own: [`LeftOut::text`] is for a log.

use std::fmt;

use super::*;
use native_render::object_program_gpu::LayerPlanRefusal;

/// What is not in the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lacks {
    /// One pass of a material, in one layer of the frame. It `moves` when a
    /// value it draws with runs by the clock or by the object.
    Layer { shader: TagId, layer: u8, pass: u8, moves: bool },
    /// All that is made of a material.
    Material { shader: TagId },
    /// The light the running game works out for an object of this material.
    Light { shader: TagId },
    /// A piece of the object.
    Piece,
    /// The pose: it stands at rest.
    Pose,
    /// The object.
    Object,
}

/// One thing a draw left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    /// It named in full, and why.
    pub text: String,
    pub what: Lacks,
}

impl LeftOut {
    pub(super) fn new(what: Lacks, text: String) -> Self {
        Self { text, what }
    }

    /// The planner's refusal `why` of `item` in `layer`.
    pub(super) fn item(layer: u8, item: &frame_scene::LayerItem, why: &LayerPlanRefusal) -> Self {
        let moves = matches!(why, LayerPlanRefusal::Animation(_));
        let what = Lacks::Layer { shader: TagId(item.key.shader), layer, pass: item.pass, moves };
        let (section, part, pass) = (item.key.section, item.key.part, item.pass);
        Self::new(what, format!("model {:#010x} section {section} part {part} pass {pass} (layer {layer}): {why:?}", item.model))
    }
}

impl fmt::Display for LeftOut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl Placed {
    /// What it left out as lines for a log, taken from it.
    pub fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.left_out).into_iter().map(|one| one.text).collect()
    }
}

#[cfg(test)]
mod tests {
    use frame_scene::{ItemKey, LayerItem, LayerOwner};

    use super::*;

    /// A refused pass says whose it is, and that it moves when a value of it
    /// is what the planner has not got.
    #[test]
    fn a_refused_pass_names_its_material_and_whether_it_moves() {
        let key = ItemKey { record: 0, shader: 0xe000_0002, section: 108, part: 2, implementation: 0 };
        let item = LayerItem {
            slot: 0, owner: LayerOwner::Object(InstanceKey(1)), key, level: 0, pass: 1, model: 0xe000_0001, rows: 0..0, lighting: None,
            flags: PartFlags::NONE, subparts: None, refusal: None, prt: None,
        };
        let what = |moves| Lacks::Layer { shader: TagId(0xe000_0002), layer: 7, pass: 1, moves };
        let moving = LeftOut::item(7, &item, &LayerPlanRefusal::Animation("no value".to_owned()));
        assert_eq!(moving.what, what(true));
        assert!(moving.to_string().starts_with("model 0xe0000001 section 108 part 2 pass 1 (layer 7)"), "{moving}");
        assert_eq!(LeftOut::item(7, &item, &LayerPlanRefusal::Program).what, what(false));
    }
}
