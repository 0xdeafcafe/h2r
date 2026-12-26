//! The document's other views (docs/apps/studio/design/tags.md, "The bar"):
//! the editor of the tag's kind, a weapon's grips in a headset, the bytes
//! and what the game holds of it. Each is still an older panel's drawing,
//! in the page's document; the Form is [`super::form`].

use dear_imgui_rs::StyleVar;

use super::{View, form, front, show};
use crate::app::tag_doc::{Access, TagEntry};
use crate::fields::{self, rich::DATA_TAB};
use crate::theme;
use crate::ui::interact;
use crate::ui::shell::Cx;
use crate::ui::tags::{self, receipt};

/// `view` of the tag `t`, over the whole of the document.
pub(super) fn draw(cx: &mut Cx<'_, '_>, t: &TagEntry, view: View) {
    let ui = cx.ui;
    if let Access::None(why) = &t.access {
        return form::elsewhere(cx, t, why);
    }
    let _dense = theme::density(ui, theme::Density::Compact);
    let _round = ui.push_style_var(StyleVar::WindowRounding(theme::TOOLTIP_R));
    let (room, address) = (cx.room, front(cx.app).map(|(link, _)| link.address.clone()));
    let (app, studio, gpu, actions) = (&mut *cx.app, &mut *cx.studio, &mut *cx.gpu, &mut *cx.actions);
    // Its keys are not the form's.
    studio.tags.data_active = false;
    theme::inset_pane(ui, &format!("##tag-{}", view.id()), room, || match view {
        View::Form => {}
        View::Kind => {
            interact::panel(ui, interact::Panel::TagData);
            tags::access_band(ui, app, t);
            receipt::bands(ui, app, &mut studio.tags, t, actions);
            let st = &mut studio.tags;
            // A curve opens in its pane, and has the keys while it is.
            st.panel.curve_docked = true;
            st.panel.block_keys |= fields::curve::is_open(&st.panel);
            tags::kind_view(ui, app, st, gpu, &mut studio.map_list, actions);
            st.play_reference(app);
            // The editor asked for one of the form's fields.
            if app.tag_fields.tab == DATA_TAB {
                show(app, View::Form.id());
            }
        }
        View::Grips => studio.play.vr_lens(ui, app, gpu, &studio.fonts, &mut studio.map_list),
        View::Bytes => tags::hex(ui, app, &mut studio.tags, &studio.fonts, gpu, &mut studio.map_list, actions),
        View::Live => {
            if let Some(address) = &address {
                crate::ui::frame::live_rows(ui, app, address);
            }
        }
    });
}
