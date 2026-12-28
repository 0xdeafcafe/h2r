//! Save the Pose stage's picture from the toolbar.

use dear_imgui_rs::Ui;

use crate::ui::kit::button::{Button, ButtonKind};
use crate::ui::shell::Cx;

const LABEL: &str = "Save picture…###rig-save-picture";

fn pressed(ui: &Ui, off: Option<&str>) -> bool {
    Button::from_label(LABEL, ButtonKind::Secondary)
        .does("Save the stage as a PNG without bones, handles or labels")
        .off(off)
        .show(ui)
}

pub(super) fn button(cx: &mut Cx<'_, '_>) {
    let pose = &mut cx.studio.pose;
    let off = if cx.studio.dialogs {
        pose.can_save_picture(cx.app).err()
    } else {
        Some("File pickers open in the window only")
    };
    if pressed(cx.ui, off) {
        match pose.save_picture(cx.app, cx.gpu) {
            Ok(true) => cx.app.pose.said = Some(Ok("Picture saved".to_owned())),
            Ok(false) => {}
            Err(why) => {
                cx.app.log_only(format!("Pose picture: {why}"));
                cx.app.pose.said = Some(Err("The picture could not be saved. See the Console for details".to_owned()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dear_imgui_rs::{Condition, Context, MouseButton};

    fn frame(ctx: &mut Context, off: Option<&str>) -> (bool, [f32; 4]) {
        let ui = ctx.frame();
        crate::probe::begin();
        let clicked = ui.window("Pose export test")
            .position([0.0, 0.0], Condition::Always)
            .size([360.0, 120.0], Condition::Always)
            .build(|| pressed(ui, off))
            .unwrap_or(false);
        let rect = crate::probe::items().iter()
            .find(|item| item.label == "Save picture…###rig-save-picture")
            .expect("the toolbar keeps its save control ID")
            .rect;
        let _ = ctx.render_legacy();
        (clicked, rect)
    }

    #[test]
    fn save_picture_responds_to_a_click_only_when_available() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut ctx, _fonts) = crate::context(None);
        ctx.font_atlas().try_claim_legacy_renderer().unwrap().build();
        ctx.io_mut().set_display_size([640.0, 480.0]);
        ctx.io_mut().set_delta_time(1.0 / 60.0);
        for (off, expected) in [(None, true), (Some("Draw the pose before saving a picture"), false)] {
            let (_, [l, t, r, b]) = frame(&mut ctx, off);
            ctx.io_mut().add_mouse_pos_event([(l + r) / 2.0, (t + b) / 2.0]);
            frame(&mut ctx, off);
            ctx.io_mut().add_mouse_button_event(MouseButton::Left, true);
            let down = frame(&mut ctx, off).0;
            ctx.io_mut().add_mouse_button_event(MouseButton::Left, false);
            let up = frame(&mut ctx, off).0;
            assert_eq!(u8::from(down) + u8::from(up), u8::from(expected));
        }
    }
}
