//! The way from a character to acting him out (docs/apps/studio/mocap.md).

use crate::ui::shell::Cx;

#[cfg(feature = "native")]
pub(super) fn button(cx: &mut Cx<'_, '_>) {
    use crate::app::Action;
    use crate::ui::kit::bar;
    use crate::ui::kit::button::Button;
    use crate::ui::kit::icon::Icon;

    bar::next(cx.ui);
    let does = "Do the movement in front of a camera, and he does it too. It becomes a clip of his";
    if Button::new("rig-act-out", "Act it out", does).icon(Icon::Camera).beside_field().show(cx.ui) {
        cx.actions.push(Action::NewMocap);
    }
}

/// A page has no camera to read a body from.
#[cfg(not(feature = "native"))]
pub(super) fn button(_: &mut Cx<'_, '_>) {}
