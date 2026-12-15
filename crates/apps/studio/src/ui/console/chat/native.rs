//! Native Rush transcript. Only a visible conversation reads Rush. The worker
//! owns a snapshot of the plan, so switching sessions discards late replies.
use super::{Harness, Plan, Runner, chat_session};
use crate::app::App;
use crate::theme::{self, icon};
use crate::ui::controls;
use dear_imgui_rs::Ui;
use serde_json::Value;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// The Agent panel's way into the command bar, longest first.
const BAR_HINTS: [&str; 3] = ["Ask the agent or run a command", "Ask the agent", "Ask"];

/// The launcher's tooltip: the bar's key and its routing.
fn bar_tip() -> String {
    let key = crate::app::shortcuts::text(crate::app::shortcuts::Command::CommandBar);
    format!("Type in the command bar ({key}): a command, page or tag runs; anything else comes here")
}

/// Why the chat cannot switch conversation now.
const BUSY: &str = "Finish the current message or request before switching";

#[derive(Default)]
pub(super) struct Conversation {
    snapshot: Snapshot,
    pending: Option<Receiver<Result<Snapshot, String>>>,
    next: Option<Instant>,
    error: Option<String>,
    follow: bool,
    pub(super) hosted: bool,
}

#[derive(Default)]
struct Snapshot {
    history: Vec<Session>,
    messages: Vec<Message>,
    read_error: Option<String>,
}

struct Session {
    id: String,
    label: String,
    waiting: bool,
    active: bool,
}

#[derive(Debug, PartialEq)]
struct Message {
    author: String,
    text: String,
    tool: bool,
    failed: bool,
}

fn sessions(data: &Value, plan: &Plan) -> Result<Vec<Session>, String> {
    let key = chat_session::binding_key(&plan.session_env);
    let mut rows = Vec::new();
    for item in data.as_array().ok_or("Expected Rush's session list")? {
        let Some(id) = item["sessionId"].as_str() else {
            continue;
        };
        if !chat_session::is_uuid(id)
            || item["id"] != chat_session::short_id(id)
            || item["meta"]["studio"] != "chat"
            || item["cwd"].as_str().map(std::path::Path::new) != Some(plan.cwd.as_path())
            || (id != plan.id && item["meta"]["studioBinding"] != key)
        {
            continue;
        }
        let kind = item["kind"].as_str().unwrap_or("Rush");
        let name = item["name"]
            .as_str()
            .filter(|s| *s != "Studio")
            .unwrap_or("");
        let state = item["state"].as_str().unwrap_or("unknown");
        let waiting = !item["needsYou"].is_null() && item["needsYou"] != false;
        let status = if waiting { "needs you" } else { state };
        let time = item["updatedAt"]
            .as_str()
            .and_then(|s| s.get(..16))
            .unwrap_or("")
            .replace('T', " ");
        let label = format!(
            "{kind} {name} · {status} · {time}  {}",
            chat_session::short_id(id)
        );
        rows.push(Session {
            id: id.to_owned(),
            label: label.replace("##", "# #"),
            waiting,
            active: !matches!(state, "idle" | "stopped" | "ended" | "done"),
        });
    }
    Ok(rows)
}

fn messages(data: &Value) -> Result<Vec<Message>, String> {
    let mut out = Vec::new();
    for entry in data["entries"]
        .as_array()
        .ok_or("Expected Rush's conversation entries")?
    {
        let Some(text) = entry["text"].as_str() else {
            continue;
        };
        let who = entry["who"].as_str().unwrap_or("");
        if text.trim().is_empty() || (who == "you" && text.starts_with("You are Studio's Chat:")) {
            continue;
        }
        let author = match who {
            "agent" => data["agent"].as_str().unwrap_or("Agent"),
            "you" => "You",
            "tool" => entry["tool"].as_str().unwrap_or("Tool"),
            _ => "Rush",
        };
        out.push(Message {
            author: author.to_owned(),
            text: text.replace('\0', r"\0"),
            tool: who == "tool",
            failed: entry["failed"] == true,
        });
    }
    Ok(out)
}

fn read(run: &Runner, plan: &Plan) -> Result<Snapshot, String> {
    let query = |args: &[&str]| -> Result<Value, String> {
        let invocation = plan.invocation(args.iter().map(|s| s.to_string()).collect());
        let (ok, reply) = run(&invocation).map_err(|e| e.to_string())?;
        if !ok {
            return Err(reply.chars().take(240).collect());
        }
        serde_json::from_str(&reply).map_err(|e| format!("Could not read Rush's response ({e})"))
    };
    let history = sessions(
        &query(&["session", "list", "--meta", chat_session::META, "--json"])?,
        plan,
    )?;
    if plan.id.is_empty() {
        return Ok(Snapshot {
            history,
            ..Default::default()
        });
    }
    let id = chat_session::short_id(&plan.id);
    let transcript =
        query(&["session", "read", &id, "--last", "80", "--json"]).and_then(|v| messages(&v));
    let mut result = Snapshot {
        history,
        ..Default::default()
    };
    match transcript {
        Ok(messages) => result.messages = messages,
        Err(e) => result.read_error = Some(e),
    }
    Ok(result)
}

pub(super) enum Switch {
    New(Harness),
    Resume(String),
    Close,
}

impl Conversation {
    pub(super) fn refresh(&mut self) {
        self.next = None;
        self.follow = true;
    }

    fn current(&self, plan: &Plan) -> Option<&Session> {
        self.snapshot.history.iter().find(|s| s.id == plan.id)
    }

    /// The session waits on the owner in Rush view (a question, an approval).
    pub(super) fn waiting(&self, plan: &Plan) -> bool {
        self.current(plan).is_some_and(|s| s.waiting)
    }

    fn update(&mut self, run: &Runner, plan: &Plan) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Ok(snapshot)) => {
                    self.follow |= self.snapshot.messages.is_empty();
                    self.snapshot = snapshot;
                    self.error = None;
                }
                Ok(Err(e)) => self.error = Some(e),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.error = Some("Rush read stopped".into()),
            }
            self.pending = None;
        }
        let now = Instant::now();
        if self.next.is_some_and(|next| now < next) {
            return;
        }
        let active = self.error.is_none() && self.current(plan).is_some_and(|s| s.active);
        self.next = Some(now + Duration::from_secs(if active { 1 } else { 5 }));
        let (tx, rx) = mpsc::channel();
        let (run, plan) = (run.clone(), plan.clone());
        match std::thread::Builder::new()
            .name("studio-rush-read".into())
            .spawn(move || {
                let _ = tx.send(read(&run, &plan));
            }) {
            Ok(_) => self.pending = Some(rx),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    /// Browsing the history alone never starts a host or sends a prompt.
    pub(super) fn choose(&mut self, ui: &Ui, app: &mut App, plan: &Plan, run: &Runner) -> Option<Switch> {
        self.update(run, plan);
        let mut picked = None;
        let mut bar = false;
        theme::panel_body(ui, "##agent-welcome", || {
            ui.text_colored(theme::ACCENT, "Start a conversation");
            ui.text_wrapped(
                "Agents can inspect and edit this workspace. You approve reviews in ick.",
            );
            for h in Harness::ALL {
                if h == Harness::Codex {
                    ui.same_line();
                }
                if controls::action(ui, h.label(), h.id()) {
                    picked = Some(Switch::New(h));
                }
            }
            ui.text_disabled("Or type: a message starts one on your signed-in agent.");
            bar = theme::launcher(ui, "agent-bar", &bar_tip(), ui.content_region_avail()[0], &BAR_HINTS);
            if let Some(e) = &self.error {
                ui.text_wrapped(e);
            } else if !self.snapshot.history.is_empty() {
                ui.separator();
                ui.text_disabled("History");
                for row in &self.snapshot.history {
                    if ui.selectable(&row.label) {
                        picked = Some(Switch::Resume(row.id.clone()));
                    }
                }
            }
        });
        if bar {
            app.open_bar_for_agent();
        }
        picked
    }

    pub(super) fn draw(
        &mut self,
        ui: &Ui,
        app: &mut App,
        plan: &Plan,
        run: &Runner,
        sending: bool,
    ) -> Option<Switch> {
        if !self.hosted {
            self.update(run, plan);
        }
        let waiting = self.current(plan).is_some_and(|s| s.waiting);
        let toggle = if self.hosted {
            "Messages"
        } else if waiting {
            "Rush · needs you"
        } else {
            "Rush view"
        };
        let gap = ui.clone_style().item_spacing()[0];
        controls::same_line_with_room(
            ui,
            controls::menu_width(ui, "History")
                + controls::menu_width(ui, "New chat")
                + controls::button_width(ui, toggle)
                + 4.0 * gap,
        );
        let mut switch = None;
        let blocked = sending || app.has_chat_messages() || app.agent_watch().is_some();
        if let Some(_menu) = controls::menu(
            ui,
            "History",
            "chat-history",
            "ick conversations in this workspace",
        ) {
            if self.snapshot.history.is_empty() {
                ui.text_disabled("No saved conversations here");
            }
            if blocked {
                ui.text_disabled("Finish the current message or request before switching.");
            }
            for row in &self.snapshot.history {
                let selected = row.id == plan.id;
                let why = if selected {
                    Some("This is the conversation open now")
                } else if blocked {
                    Some(BUSY)
                } else {
                    None
                };
                if theme::menu_item(ui, &row.label, None, selected, why) {
                    switch = Some(Switch::Resume(row.id.clone()));
                }
            }
            ui.separator();
            if theme::MenuEntry::new("Close chat").icon(icon::CLOSE).show(ui) {
                switch = Some(Switch::Close);
            }
        }
        ui.same_line();
        if let Some(_menu) =
            controls::menu(ui, "New chat", "chat-new", "Start a separate conversation")
        {
            if blocked {
                ui.text_disabled("Finish the current message or request before switching.");
            }
            for h in Harness::ALL {
                if theme::menu_item(ui, h.label(), None, false, blocked.then_some(BUSY)) {
                    switch = Some(Switch::New(h));
                }
            }
        }
        controls::same_line_with_room(ui, controls::button_width(ui, toggle) + gap);
        if controls::ghost(ui, toggle, "chat-hosted") {
            self.hosted = !self.hosted;
            self.refresh();
        }
        ui.set_item_tooltip("Open Rush for approvals, questions and the full conversation");
        if self.hosted || switch.is_some() {
            return switch;
        }
        let height =
            (ui.content_region_avail()[1] - ui.frame_height() - ui.clone_style().item_spacing()[1])
                .max(1.0);
        theme::inset_pane(ui, "##agent-messages", [0.0, height], || {
            let at_end = ui.scroll_y() >= ui.scroll_max_y() - 3.0;
            if let Some(e) = self.error.as_ref().or(self.snapshot.read_error.as_ref()) {
                ui.text_colored(theme::WARN, "Open Rush view for the conversation");
                ui.text_wrapped(e);
            } else if self.snapshot.messages.is_empty() {
                ui.text_disabled(if self.pending.is_some() {
                    "Reading conversation…"
                } else {
                    "Ask about the current selection or request an edit in the command bar below."
                });
            }
            for line in &self.snapshot.messages {
                if line.tool {
                    let text = format!("{}  {}", line.author, line.text);
                    let fitted = controls::fit_text(ui, &text, ui.content_region_avail()[0]);
                    ui.text_colored(
                        if line.failed {
                            theme::ERROR
                        } else {
                            theme::DIM
                        },
                        fitted,
                    );
                    ui.set_item_tooltip(text);
                } else {
                    ui.text_colored(
                        if line.author == "You" {
                            theme::TEXT
                        } else {
                            theme::ACCENT
                        },
                        &line.author,
                    );
                    ui.text_wrapped(&line.text);
                }
            }
            if sending {
                ui.text_disabled("Sending…");
            }
            if (at_end || self.follow) && !self.snapshot.messages.is_empty() {
                ui.set_scroll_here_y(1.0);
                self.follow = false;
            }
        });
        // The one place to type is the command bar: this row opens it on
        // this conversation, its Ask row first (docs/apps/studio/studio-chat.md).
        if theme::launcher(ui, "agent-bar", &bar_tip(), ui.content_region_avail()[0], &BAR_HINTS) {
            app.open_bar_for_agent();
        }
        switch
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::plan;
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    #[test]
    fn history_only_offers_studio_sessions_bound_to_the_same_window() {
        let mut plan = plan(false, std::path::Path::new("."));
        let item = json!({"id":"0f1e2d3c","sessionId":plan.id,"meta":{"studio":"chat",
            "studioBinding": chat_session::binding_key(&plan.session_env)},
            "cwd":"/repo","kind":"codex","state":"idle","needsYou":{"kind":"approval"}});
        plan.id.clear();
        let mut others = Vec::new();
        for (field, value) in [
            ("cwd", json!("/elsewhere")),
            ("id", json!("aaaa1111")),
            ("sessionId", json!("broken")),
            ("meta", json!({"studio":"chat","studioBinding":"other"})),
            ("meta", json!({})),
        ] {
            let mut bad = item.clone();
            bad[field] = value;
            others.push(bad);
        }
        others.push(item);
        let run: Runner = Arc::new(move |inv| {
            assert_eq!(
                inv.args,
                ["session", "list", "--meta", "studio=chat", "--json"]
            );
            Ok((true, json!(others).to_string()))
        });
        let rows = read(&run, &plan).unwrap().history;
        assert_eq!(rows.len(), 1);
        assert!(rows[0].waiting && rows[0].label.contains("codex"));
    }

    #[test]
    fn native_messages_show_tool_failures_without_the_bootstrap_prompt() {
        let data = json!({"agent":"claude","entries":[
            {"who":"you","text":chat_session::start_prompt()},
            {"who":"you","text":"Check the layout"},
            {"who":"tool","tool":"studio","text":"ui.check","failed":true},
            {"who":"agent","text":"No disc loaded"}]});
        let lines = messages(&data).unwrap();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].author, "You");
        assert!(lines[1].tool && lines[1].failed);
        assert_eq!(lines[2].author, "claude");
        assert!(messages(&json!({})).is_err());
    }
}
