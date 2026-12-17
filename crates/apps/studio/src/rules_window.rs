//! Coordinate WebKit with winit before ImGui and the play controls see input.
use winit::event::{ElementState, WindowEvent};
use winit::window::WindowId;

use super::Runner;
use studio::RulesChild;

#[derive(Default)]
pub(super) struct RulesWindow {
    pub(super) child: RulesChild,
    pub(super) occluded: bool,
    editor_focus: bool,
    cursor: Option<[f32; 2]>,
}

impl Runner {
    fn sync_rules_focus(&mut self, deactivated: bool) -> bool {
        let Some(win) = self.win.as_mut() else {
            return false;
        };
        let owns = win.rules.child.owns_focus();
        self.app.rules_view.focus_owner = if owns {
            "editor"
        } else if win.window.has_focus() && !deactivated {
            "native"
        } else {
            "none"
        };
        self.app.rules_view.record();
        win.studio.sync_rules_menu_focus(owns);
        if win.rules.editor_focus != owns || deactivated {
            win.rules.editor_focus = owns;
            self.keys.clear();
            self.buttons.clear();
            self.app.pairing.input.request_release();
            if let Some(ctx) = win.ctx.as_mut() {
                let io = ctx.io_mut();
                io.clear_events_queue();
                io.clear_input_keys();
                io.clear_input_mouse();
                if !owns
                    && !deactivated
                    && let Some(pos) = win.rules.cursor
                {
                    io.add_mouse_pos_event(pos);
                }
                if owns || deactivated {
                    // A newly opened native popup may already have activated its
                    // input when the child returns focus. Preserve that input.
                    // SAFETY: Studio's live context is bound on the UI thread.
                    ctx.binding()
                        .with_bound_context(|| unsafe { dear_imgui_rs::sys::igClearActiveID() });
                }
            }
        }
        owns
    }

    pub(super) fn route_rules_event(&mut self, id: WindowId, event: &WindowEvent) -> bool {
        let Some(win) = self.win.as_mut() else {
            return false;
        };
        if !self.app.rules_view.enabled || id != win.window.id() {
            return false;
        }
        let state = &mut self.app.rules_view;
        match event {
            WindowEvent::Resized(_) => win.rules.child.hide(state, "resize"),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                state.scale = *scale_factor;
                win.rules.child.hide(state, "scale change");
            }
            WindowEvent::Occluded(value) => {
                win.rules.occluded = *value;
                if *value {
                    win.rules.child.hide(state, "window occluded");
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let p = position.to_logical::<f32>(win.window.scale_factor());
                win.rules.cursor = Some([p.x, p.y]);
            }
            WindowEvent::CursorLeft { .. } => win.rules.cursor = None,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                ..
            } => {
                // AppKit hit-tested this mouse-down to winit's parent view.
                // WebKit receives mouse-downs on the child directly.
                if win.rules.child.owns_focus() {
                    win.rules.child.blur(state);
                }
            }
            WindowEvent::HoveredFile(_) => win.rules.child.hide(state, "file drop"),
            _ => {}
        }
        let owns = self.sync_rules_focus(matches!(event, WindowEvent::Focused(false)));
        owns && matches!(
            event,
            WindowEvent::KeyboardInput { .. }
                | WindowEvent::Ime(_)
                | WindowEvent::ModifiersChanged(_)
        )
    }

    pub(super) fn pump_rules_view(&mut self) {
        let Some(win) = self.win.as_mut() else { return };
        if !self.app.rules_view.enabled {
            return;
        }
        if win.rules.child.drain(&mut self.app.rules_view) {
            self.redraw.wake(std::time::Instant::now(), "rules page");
        }
        self.sync_rules_focus(false);
    }
}
