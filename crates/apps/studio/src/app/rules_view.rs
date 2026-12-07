//! Window observations for the disposable Rules editor. No project document or WebKit
//! object is reachable through this state, including in a headless Studio.
use std::collections::VecDeque;

use serde_json::{Value, json};

const HISTORY: usize = 64;
const COMMANDS: usize = 32;

/// Only the native menu and toolbar can send these to the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulesViewCommand {
    Undo,
    Redo,
    Find,
    Save,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Save {
    count: u64,
    target: &'static str,
    version: u64,
    epoch: u64,
}

/// Cheap to compare after placement. Geometry is in top-left logical window points.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewStatus {
    pub enabled: bool,
    pub visible: bool,
    pub reason: &'static str,
    pub requested_bounds: Option<[f64; 4]>,
    pub actual_bounds: Option<[f64; 4]>,
    pub scale: f64,
    pub focus_owner: &'static str,
    pub composing: bool,
    pub epoch: u64,
    pub model_version: Option<u64>,
    pub mirror_version: Option<u64>,
    pub error: Option<String>,
    last_save: Option<Save>,
}

impl ViewStatus {
    fn json(&self) -> Value {
        json!({
            "enabled": self.enabled,
            "visible": self.visible,
            "reason": self.reason,
            "requested_bounds": self.requested_bounds,
            "actual_bounds": self.actual_bounds,
            "scale": self.scale,
            "focus_owner": self.focus_owner,
            "composing": self.composing,
            "epoch": self.epoch,
            "model_version": self.model_version,
            "mirror_version": self.mirror_version,
            "error": self.error,
            "last_save": self.last_save.map(|s| json!({
                "target": s.target, "version": s.version, "epoch": s.epoch, "count": s.count
            })),
        })
    }
}

/// The painter mirror and bounded evidence live independently of the child. Only the
/// small public status is retained in history; a hundred resizes never copy the text.
pub struct RulesView {
    status: ViewStatus,
    history: VecDeque<(u64, ViewStatus)>,
    commands: VecDeque<RulesViewCommand>,
    pub retry_requested: bool,
    pub text: String,
    pub painter_valid: bool,
    pub first_line: u32,
    pub first_line_top: f32,
    pub line_height: f32,
    pub content_left: f32,
    pub scroll_left: f64,
}

impl std::ops::Deref for RulesView {
    type Target = ViewStatus;
    fn deref(&self) -> &ViewStatus {
        &self.status
    }
}

impl std::ops::DerefMut for RulesView {
    fn deref_mut(&mut self) -> &mut ViewStatus {
        &mut self.status
    }
}

impl Default for RulesView {
    fn default() -> Self {
        Self {
            status: ViewStatus {
                enabled: false,
                visible: false,
                reason: "no_window",
                requested_bounds: None,
                actual_bounds: None,
                scale: 1.0,
                focus_owner: "none",
                composing: false,
                epoch: 0,
                model_version: None,
                mirror_version: None,
                error: None,
                last_save: None,
            },
            history: VecDeque::new(),
            commands: VecDeque::new(),
            retry_requested: false,
            text: String::new(),
            painter_valid: false,
            first_line: 1,
            first_line_top: 0.0,
            line_height: 0.0,
            content_left: 0.0,
            scroll_left: 0.0,
        }
    }
}

impl RulesView {
    pub fn model_ready(&self) -> bool {
        self.model_version.is_some() && self.error.is_none()
    }

    /// Called after the host observes an event or finishes placing the child.
    pub fn record(&mut self) {
        let seq = match self.history.back() {
            Some((_, last)) if last == &self.status => return,
            Some((seq, _)) => seq + 1,
            None => 1,
        };
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back((seq, self.status.clone()));
    }

    /// The page confirmed the model version for this Save. It has no file target.
    pub fn saved(&mut self, target: &'static str, version: u64) {
        self.status.last_save = Some(Save {
            target,
            version,
            epoch: self.epoch,
            count: self.status.last_save.map_or(1, |s| s.count + 1),
        });
        self.record();
    }

    pub fn request(&mut self, command: RulesViewCommand) -> bool {
        if !self.enabled || self.commands.len() == COMMANDS {
            return false;
        }
        self.commands.push_back(command);
        true
    }

    pub fn take_command(&mut self) -> Option<RulesViewCommand> {
        self.commands.pop_front()
    }

    /// Reading observations neither opens a page nor sends it a command.
    pub(crate) fn report(&self, window: bool) -> Value {
        let mut out = self.status.json();
        if !self.enabled {
            out["reason"] = json!(if window { "disabled" } else { "no_window" });
            out["scale"] = Value::Null;
        }
        out["lsp"] = json!("off");
        out["transitions"] = Value::Array(
            self.history
                .iter()
                .map(|(seq, state)| {
                    let mut item = state.json();
                    item["seq"] = json!(seq);
                    item
                })
                .collect(),
        );
        out
    }
}
