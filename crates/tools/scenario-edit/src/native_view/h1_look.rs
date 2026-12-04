//! What a Halo 1 shader tag of one of the nine groups draws as, for the
//! hosts that describe it (Studio's `shader.preview`, `view.stats` and the
//! `shaders` check, docs/rewrites/native-render/h1-shaders.md, "Checks"):
//! the family's [`native_render::h1::look::H1Look`] reduced to plain words.
//! It never logs and never panics; a tag whose family is not built says so.

use map::TagId;
use native_render::h1::look::{self, Family, Origin};
use tags::material::H1Group;

/// One group's look, in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub group: &'static str,
    /// `placeholder` until the group's family slice is built.
    pub family: &'static str,
    /// Whether the look is the placeholder: the group draws, but not with
    /// its own maths.
    pub placeholder: bool,
    /// The frame slot its draws land in.
    pub slot: String,
    /// The transparent list's sort class, `None` for an opaque look.
    pub sort: Option<String>,
    /// The framebuffer blend function, `None` for an opaque look.
    pub blend: Option<String>,
    pub fade: String,
    pub depth_write: bool,
}

impl Summary {
    /// Why nothing draws with the group's own maths, when that is so.
    pub fn gap(&self) -> Option<String> {
        self.placeholder
            .then(|| format!("halo 1 {}: no native family yet; it draws as the placeholder (base map times light)", self.group))
    }
}

/// The look of a tag of `group` in the world, in words.
pub fn summary(group: H1Group, tag: TagId) -> Summary {
    // A plasma draws on objects; every other group is described in the world.
    let l = match group {
        H1Group::Spla => native_render::h1::plasma::blank_look(tag, Origin::Object, false),
        _ => look::look(group, tag, Origin::World, false),
    };
    let placeholder = matches!(l.family, Family::Placeholder);
    Summary {
        group: group.name(),
        family: match l.family {
            Family::Placeholder => "placeholder",
            Family::Plasma => "plasma",
        },
        placeholder,
        slot: format!("{:?}", l.slot),
        sort: l.sort.map(|s| format!("{s:?}")),
        blend: l.blend.map(|b| format!("{b:?}")),
        fade: format!("{:?}", l.fade),
        depth_write: l.state.depth_write,
    }
}

/// The nine groups' looks, in the page's table order.
pub fn summaries() -> Vec<Summary> {
    H1Group::ALL.iter().map(|&g| summary(g, TagId(0))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_group_has_a_summary() {
        let all = summaries();
        assert_eq!(all.len(), 9);
        let opaque: Vec<_> = all.iter().filter(|s| s.sort.is_none()).map(|s| s.group).collect();
        assert_eq!(opaque, ["senv", "soso"]);
        for s in &all {
            // Plasma is the one family built so far.
            assert_eq!(s.placeholder, s.group != "spla", "{}", s.group);
            assert_eq!(s.gap().is_some(), s.group != "spla", "{}", s.group);
            assert_eq!(s.depth_write, s.sort.is_none(), "{}", s.group);
        }
        let plasma = all.iter().find(|s| s.group == "spla").unwrap();
        assert_eq!((plasma.family, plasma.blend.as_deref()), ("plasma", Some("AlphaMultiplyAdd")));
    }
}
