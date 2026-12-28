//! One structure of a level, and whether a place is in it.

use map::TagId;

/// One of the scenario's structure BSPs, in block order: the index is the
/// game's.
#[derive(Clone, Debug, PartialEq)]
pub struct ScenarioBsp {
    pub index: u16,
    pub tag: TagId,
    /// `bsp_02`: the tag name's last part.
    pub name: String,
    /// The extent of its collision surfaces, including instances.
    pub bounds: Option<([f32; 3], [f32; 3])>,
}

impl ScenarioBsp {
    pub fn plain(&self) -> String {
        let mut words = self.name.replace('_', " ");
        if let Some((_, suffix)) = words.rsplit_once(" bsp")
            && !suffix.trim().is_empty() && suffix.trim().bytes().all(|b| b.is_ascii_digit())
        {
            return format!("BSP {}", suffix.trim());
        }
        if let Some(number) = words.strip_prefix("bsp ") {
            return format!("BSP {number}");
        }
        if let Some(first) = words.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        words
    }
}
