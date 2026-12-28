//! Window-thread host for the disposable Rules model. The socket only sees
//! RulesView, including in --serve, where this child is never constructed.
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use serde::Deserialize;
use serde_json::{Value, json};
use winit::window::Window;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{
    NewWindowResponse, PermissionResponse, Rect, WebView, WebViewBuilder, WebViewBuilderExtDarwin,
    WebViewExtMacOS,
};

use crate::app::rules_view::{RulesView, RulesViewCommand};
use crate::rules_web_assets::{ENTRY, response};

const MAX_TEXT: usize = 256 * 1024;
const MAX_ENVELOPE: usize = 4 * 1024 * 1024;
const MAX_QUEUE: usize = 32;
const PAGE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Message {
    Boot {},
    Changed {
        epoch: u64,
        version: u64,
        text: String,
    },
    Ready {
        epoch: u64,
        generation: u64,
        width: u32,
        height: u32,
    },
    Viewport {
        epoch: u64,
        first_line: u32,
        scroll_left: f64,
        folded: bool,
        line_height: f32,
        content_left: f32,
        first_line_top: f32,
    },
    Focus {
        epoch: u64,
        focused: bool,
    },
    Composition {
        epoch: u64,
        active: bool,
    },
    Saved {
        epoch: u64,
        version: u64,
    },
    Failure {
        epoch: u64,
        reason: String,
    },
}

#[derive(Default)]
struct Inbox {
    messages: VecDeque<Message>,
    failure: Option<&'static str>,
}

impl Inbox {
    fn push(&mut self, message: Message) {
        if self.failure.is_some() {
            return;
        }
        // Both are absolute snapshots. Never coalesce across a Save,
        // composition or layout acknowledgement.
        if matches!(
            (self.messages.back(), &message),
            (Some(Message::Viewport { .. }), Message::Viewport { .. })
                | (Some(Message::Changed { .. }), Message::Changed { .. })
        ) {
            self.messages.pop_back();
        }
        if self.messages.len() == MAX_QUEUE {
            self.failure = Some("The Rules page exceeded the IPC queue limit");
        } else {
            self.messages.push_back(message);
        }
    }
}

#[derive(Default)]
pub struct Child {
    view: Option<WebView>,
    inbox: Rc<RefCell<Inbox>>,
    booted: bool,
    light: bool,
    placed: Option<[f64; 4]>,
    generation: u64,
    ready: bool,
    deadline: Option<Instant>,
    pending_saves: usize,
}

impl Child {
    fn create(&mut self, window: &Window, state: &mut RulesView, bounds: Rect) -> wry::Result<()> {
        let inbox = self.inbox.clone();
        let process_inbox = self.inbox.clone();
        let initial_navigation = Cell::new(true);
        self.view = Some(
            WebViewBuilder::new()
                .with_bounds(bounds)
                .with_visible(false)
                .with_focused(false)
                .with_background_color((52, 49, 46, 255))
                .with_incognito(true)
                .with_devtools(false)
                .with_allow_link_preview(false)
                .with_back_forward_navigation_gestures(false)
                .with_custom_protocol("h2studio".into(), |_, request| response(request))
                .with_navigation_handler(move |url| {
                    url == ENTRY && initial_navigation.replace(false)
                })
                .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
                .with_download_started_handler(|_, _| false)
                .with_permission_handler(|_| PermissionResponse::Deny)
                .with_drag_drop_handler(|_| true)
                .with_ipc_handler(move |request| {
                    if request.uri().to_string() != ENTRY || request.body().len() > MAX_ENVELOPE {
                        return;
                    }
                    let Ok(message) = serde_json::from_str::<Message>(request.body()) else {
                        return;
                    };
                    if matches!(&message, Message::Changed { text, .. } if text.len() > MAX_TEXT)
                        || matches!(&message, Message::Failure { reason, .. } if reason.len() > 512)
                    {
                        inbox.borrow_mut().failure =
                            Some("The Rules page exceeded the message size limit");
                    } else {
                        inbox.borrow_mut().push(message);
                    }
                    crate::api::server::wake();
                })
                .with_on_web_content_process_terminate_handler(move || {
                    process_inbox.borrow_mut().failure =
                        Some("The Rules WebKit process terminated");
                    crate::api::server::wake();
                })
                .with_url(ENTRY)
                .build_as_child(window)?,
        );
        state.epoch += 1;
        Ok(())
    }

    pub fn owns_focus(&self) -> bool {
        self.view
            .as_ref()
            .is_some_and(|view| view.ns_window().isKeyWindow() && Self::has_child_responder(view))
    }

    fn has_child_responder(view: &WebView) -> bool {
        let window = view.ns_window();
        let wk = view.webview();
        // SAFETY: firstResponder is nullable. Only NSView instances implement
        // isDescendantOf:, which includes the receiving view itself.
        unsafe {
            let responder: Option<Retained<AnyObject>> = msg_send![&*window, firstResponder];
            let (Some(responder), Some(class)) = (responder, AnyClass::get(c"NSView")) else {
                return false;
            };
            let is_view: Bool = msg_send![&*responder, isKindOfClass: class];
            is_view.as_bool() && {
                let in_child: Bool = msg_send![&*responder, isDescendantOf: &*wk];
                in_child.as_bool()
            }
        }
    }

    pub fn blur(&self, state: &mut RulesView) {
        if let Some(view) = self.view.as_ref()
            && Self::has_child_responder(view)
        {
            let _ = view.focus_parent();
        }
        self.update_focus(state);
    }

    fn update_focus(&self, state: &mut RulesView) {
        state.focus_owner = match self.view.as_ref() {
            Some(_) if self.owns_focus() => "editor",
            Some(view) if !view.ns_window().isKeyWindow() => "none",
            _ => "native",
        };
        state.record();
    }

    fn conceal(&self, state: &mut RulesView, reason: &'static str) {
        if state.visible
            && let Some(view) = self.view.as_ref()
        {
            self.blur(state);
            let _ = view.set_visible(false);
        }
        state.visible = false;
        state.reason = reason;
        state.record();
    }

    /// The window invalidated its geometry/surface between frames. Even an
    /// unchanged slot at the next scale must acknowledge a fresh layout.
    pub fn hide(&mut self, state: &mut RulesView, reason: &'static str) {
        self.conceal(state, reason);
        self.placed = None;
        self.ready = false;
        self.deadline = None;
    }

    fn retry(&mut self, state: &mut RulesView) {
        self.conceal(state, "retry");
        *self = Self::default();
        state.error = None;
        state.model_version = None;
        state.mirror_version = None;
        state.composing = false;
        state.painter_valid = false;
        state.actual_bounds = None;
        state.retry_requested = false;
        state.record();
    }

    fn fail(&mut self, state: &mut RulesView, reason: impl ToString) {
        self.conceal(state, "page-error");
        state.error = Some(reason.to_string());
        // Retiring the inbox prevents a late termination/IPC callback from
        // targeting a replacement page. Keep the last confirmed mirror.
        *self = Self::default();
        state.actual_bounds = None;
        state.composing = false;
        state.record();
    }

    fn send(&self, msg: Value) -> wry::Result<()> {
        if let Some(view) = self.view.as_ref() {
            view.evaluate_script(&format!("window.rulesSpike({msg})"))?;
        }
        Ok(())
    }

    fn layout(&self, epoch: u64) -> wry::Result<()> {
        if self.booted
            && let Some([_, _, width, height]) = self.placed
        {
            self.send(
                json!({"type":"layout","epoch":epoch,"generation":self.generation,
                             "width":width as u32,"height":height as u32}),
            )?;
        }
        Ok(())
    }

    pub fn place(
        &mut self,
        window: &Arc<Window>,
        state: &mut RulesView,
        bounds: Option<[f64; 4]>,
        obstruction: Option<&'static str>,
    ) {
        if state.retry_requested {
            self.retry(state);
        }
        state.requested_bounds = bounds;
        let scale = window.scale_factor();
        if state.scale != scale {
            self.hide(state, "scale");
            state.scale = scale;
        }
        if state.error.is_some() {
            self.conceal(state, "page-error");
            return;
        }
        let light = crate::theme::is_light();
        if self.booted && self.light != light {
            if let Err(why) = self.send(json!({"type":"theme","epoch":state.epoch,"light":light})) {
                self.fail(state, why);
                return;
            }
            self.light = light;
        }
        let rect = match (bounds, obstruction) {
            (Some(rect), None) => rect,
            (_, reason) => {
                self.deadline = None;
                self.conceal(state, reason.unwrap_or("no-slot"));
                return;
            }
        };
        let bounds = Rect {
            position: LogicalPosition::new(rect[0], rect[1]).into(),
            size: LogicalSize::new(rect[2], rect[3]).into(),
        };
        if self.placed != Some(rect) {
            self.conceal(state, "layout");
            let result = match &self.view {
                Some(view) => view.set_bounds(bounds),
                None => self.create(window, state, bounds),
            };
            if let Err(e) = result {
                self.fail(state, e);
                return;
            }
            self.placed = Some(rect);
            self.generation += 1;
            self.ready = false;
            self.deadline = None;
            if let Err(e) = self.layout(state.epoch) {
                self.fail(state, e);
                return;
            }
        }
        let view = self.view.as_ref().expect("placed Rules child");
        match view.bounds() {
            Ok(actual) => {
                let p = actual.position.to_logical::<f64>(scale);
                let s = actual.size.to_logical::<f64>(scale);
                state.actual_bounds = Some([p.x, p.y, s.width, s.height]);
            }
            Err(e) => {
                self.fail(state, e);
                return;
            }
        }
        if !self.ready {
            self.deadline
                .get_or_insert_with(|| Instant::now() + PAGE_TIMEOUT);
            self.conceal(state, "layout");
        } else if state
            .actual_bounds
            .is_some_and(|actual| actual.iter().zip(rect).any(|(a, b)| (a - b).abs() > 1.))
        {
            self.conceal(state, "bounds-mismatch");
        } else {
            if !state.visible
                && let Err(e) = view.set_visible(true)
            {
                self.fail(state, e);
                return;
            }
            state.visible = true;
            state.reason = "visible";
            self.update_focus(state);
        }
    }

    /// Called between frames, also on the existing idle tick. A page that
    /// cannot even run its bootstrap under CSP reaches a visible Retry.
    pub fn drain(&mut self, state: &mut RulesView) -> bool {
        let mut inbox = std::mem::take(&mut *self.inbox.borrow_mut());
        let mut changed = !inbox.messages.is_empty();
        for message in inbox.messages.drain(..) {
            if let Err(e) = self.receive(state, message) {
                self.fail(state, e);
                return true;
            }
        }
        if let Some(error) = inbox.failure {
            self.fail(state, error);
            return true;
        }
        if self.deadline.is_some_and(|d| Instant::now() >= d) {
            self.fail(
                state,
                "The Rules page did not acknowledge its layout within ten seconds",
            );
            return true;
        }
        while let Some(action) = state.take_command() {
            self.command(state, action);
            changed = true;
        }
        if self.view.is_some() {
            let previous = state.focus_owner;
            self.update_focus(state);
            changed |= previous != state.focus_owner;
        }
        changed
    }

    fn command(&mut self, state: &mut RulesView, command: RulesViewCommand) {
        if !self.booted || !state.model_ready() {
            return;
        }
        let name = match command {
            RulesViewCommand::Undo => "undo",
            RulesViewCommand::Redo => "redo",
            RulesViewCommand::Find => "find",
            RulesViewCommand::Save => "save",
        };
        if let Err(e) = self.send(json!({"type":"command","epoch":state.epoch,"action":name})) {
            self.fail(state, e);
        } else if name == "save" {
            self.pending_saves += 1;
        }
    }

    fn receive(&mut self, state: &mut RulesView, message: Message) -> anyhow::Result<()> {
        let epoch = state.epoch;
        match message {
            Message::Boot {} if !self.booted => {
                self.booted = true;
                self.light = crate::theme::is_light();
                self.send(json!({"type":"attach","epoch":epoch,"text":state.text,"light":self.light}))?;
                self.layout(epoch)?;
            }
            Message::Changed {
                epoch: e,
                version,
                text,
            } if e == epoch && self.booted && state.model_version.is_none_or(|v| version > v) => {
                state.text = text;
                state.model_version = Some(version);
                state.mirror_version = Some(version);
            }
            Message::Ready {
                epoch: e,
                generation,
                width,
                height,
            } if e == epoch
                && state.model_version.is_some()
                && self.generation == generation
                && self
                    .placed
                    .is_some_and(|r| r[2] == f64::from(width) && r[3] == f64::from(height)) =>
            {
                self.ready = true;
                self.deadline = None;
            }
            Message::Viewport {
                epoch: e,
                first_line,
                scroll_left,
                folded,
                line_height,
                content_left,
                first_line_top,
            } if e == epoch && first_line > 0 && line_height > 0. => {
                state.first_line = first_line;
                state.scroll_left = scroll_left;
                state.line_height = line_height;
                state.content_left = content_left;
                state.first_line_top = first_line_top;
                state.painter_valid = !folded;
            }
            Message::Focus { epoch: e, focused } if e == epoch => {
                // AppKit is authoritative (the focused DOM might be in a
                // non-key window). The event wakes the menu/input update.
                let _ = focused;
                self.update_focus(state);
            }
            Message::Composition { epoch: e, active } if e == epoch => state.composing = active,
            Message::Saved { epoch: e, version }
                if e == epoch
                    && self.pending_saves > 0
                    && state.mirror_version == Some(version) =>
            {
                self.pending_saves -= 1;
                state.saved("rules-spike", version);
            }
            Message::Failure { epoch: e, reason } if e == epoch || (!self.booted && e == 0) => {
                anyhow::bail!("Rules page: {reason}");
            }
            _ => {}
        }
        state.record();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_current_model_and_measured_layout_can_reveal() {
        let mut child = Child {
            booted: true,
            placed: Some([10., 20., 400., 300.]),
            generation: 3,
            ..Default::default()
        };
        let mut state = RulesView::default();
        state.epoch = 2;
        state.model_version = Some(1);

        for (epoch, generation, width) in [(1, 3, 400), (2, 2, 400), (2, 3, 399)] {
            child
                .receive(
                    &mut state,
                    Message::Ready {
                        epoch,
                        generation,
                        width,
                        height: 300,
                    },
                )
                .unwrap();
            assert!(!child.ready);
        }
        let message = serde_json::from_str(
            r#"{"type":"ready","epoch":2,"generation":3,"width":400,"height":300}"#,
        )
        .unwrap();
        child.receive(&mut state, message).unwrap();
        assert!(child.ready);
        assert!(serde_json::from_str::<Message>(r#"{"type":"boot","path":"outside"}"#).is_err());
    }
}
