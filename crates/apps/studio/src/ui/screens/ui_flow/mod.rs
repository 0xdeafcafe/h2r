//! The flow of the menus: which screen a press goes to.

use super::menus::pictures::Pictures;
use crate::app::pieces::Front;
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::shell::Cx;

#[derive(Default)]
pub(crate) struct FlowView;

impl FlowView {
    pub(crate) fn draw(&mut self, cx: &mut Cx<'_, '_>, _pictures: &mut Pictures) {
        feedback::empty(cx.ui, "flow-none", Icon::Layers, "The flow is not in this build", "Pick Screens or Design in the bar above", None, cx.room);
    }

    pub(crate) fn tools(&mut self, _cx: &mut Cx<'_, '_>) {}

    pub(crate) fn picked(&self) -> bool {
        false
    }

    pub(crate) fn properties(&mut self, _cx: &mut Cx<'_, '_>) {}
}

/// Where a press on `screen` goes, among its properties.
pub(in crate::ui) fn goes_to(_cx: &mut Cx<'_, '_>, _screen: &Front) {}
