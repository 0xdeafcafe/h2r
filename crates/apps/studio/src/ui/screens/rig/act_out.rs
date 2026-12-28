//! The way from a character to acting him out (docs/apps/studio/mocap.md).

use crate::ui::kit::bar;
use crate::ui::kit::button::Button;
use crate::ui::kit::icon::Icon;
use crate::ui::shell::Cx;

pub(super) fn button(cx: &mut Cx<'_, '_>) {
    bar::next(cx.ui);
    let does = "Do the movement in front of a camera, and he does it too. It becomes a clip of his";
    if Button::new("rig-act-out", "Act it out", does).icon(Icon::Camera).beside_field().show(cx.ui) {
        #[cfg(feature = "native")]
        cx.actions.push(crate::app::Action::NewMocap);
        #[cfg(not(feature = "native"))]
        cx.app.mocap_new();
    }
}
