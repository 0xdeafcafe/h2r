//! The icon of a tag's class: one picture for each family of classes, in
//! the tree, the form's references and the pickers.
use map::FourCC;

use crate::ui::kit::icon::Icon;

/// The icon of a tag of `group`, case-insensitively (`BIPD` and `bipd`
/// share one). A class with no picture of its own is a label.
pub(crate) fn icon(group: FourCC) -> Icon {
    match &group.0.map(|byte| byte.to_ascii_lowercase()) {
        b"effe" => Icon::Effect,
        b"prt3" => Icon::Star,
        b"cont" => Icon::Path,
        _ => crate::ui::kit::icon::tag(group),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_class_has_its_familys_icon_in_either_case() {
        assert_eq!(icon(FourCC(*b"vehi")), Icon::Vehicle);
        assert_eq!(icon(FourCC(*b"VEHI")), Icon::Vehicle);
        assert_eq!(icon(FourCC(*b"EFFE")), Icon::Effect);
        assert_eq!(icon(FourCC(*b"prt3")), Icon::Star);
        assert_eq!(icon(FourCC(*b"cont")), Icon::Path);
        assert_eq!(icon(FourCC(*b"zzzz")), Icon::Label);
    }
}
