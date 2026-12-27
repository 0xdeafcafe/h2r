//! Native Rush transcript. Only a visible conversation reads Rush. The worker
//! owns a snapshot of the plan, so switching sessions discards late replies.
use super::{Harness, Plan, Runner, chat_session};
use super::sheet;
use crate::app::App;
use crate::app::shortcuts::Command;
use crate::theme;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tone, Tool, fly_out};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, past_tab, scroll, tight};
use crate::ui::kit::words::paragraph;
use dear_imgui_rs::Ui;
use serde_json::Value;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// The Chat's way to the one place to type: a button, not a second text
/// box. It opens the command pane on this conversation, its Ask row first
/// (docs/apps/studio/studio-chat.md, "One bar").
fn ask() -> Button<'static> {
    let does = "A command, a page or a tag typed there runs. Anything else comes here";
    Button::new("agent-bar", "Ask in the command pane", does).key(Bound::Shell(Command::CommandBar))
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

impl Session {
    fn icon(&self) -> Icon {
        match (self.waiting, self.active) {
            (true, _) => Icon::Warning,
            (_, true) => Icon::Play,
            _ => Icon::Chat,
        }
    }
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

    /// The read asked for ([`Self::refresh`]) has come back.
    #[cfg(test)]
    pub(super) fn settled(&self) -> bool {
        self.pending.is_none() && self.next.is_some()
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
    pub(super) fn choose(&mut self, ui: &Ui, app: &mut App, plan: &Plan, run: &Runner, room: [f32; 2]) -> Option<Switch> {
        self.update(run, plan);
        let mut picked = None;
        sheet(ui, room, |w| {
            paragraph(ui, "Start a conversation", t::TEXT, w);
            paragraph(ui, "An agent can look at this workspace and change it. What it asks you to approve is in Review.", t::LABEL, w);
            for h in Harness::ALL {
                let words = format!("Start with {}", h.label());
                if Button::new(h.id(), &words, "Starts a conversation of its own").show(ui) {
                    picked = Some(Switch::New(h));
                }
                ui.same_line_with_spacing(0.0, space::WORD);
            }
            if ask().show(ui) {
                app.open_bar_for_agent();
            }
            if let Some(e) = &self.error {
                feedback::explain(ui, Level::Warning, e, w);
            } else if !self.snapshot.history.is_empty() {
                paragraph(ui, "Earlier conversations", t::DIM, w);
                tight(ui, || {
                    for row in &self.snapshot.history {
                        let id = format!("chat-resume-{}", row.id);
                        if Row::new(&id, &row.label).list().icon(row.icon()).does("Goes on with it").show(ui).clicked {
                            picked = Some(Switch::Resume(row.id.clone()));
                        }
                    }
                });
            }
        });
        picked
    }

    /// The conversations and what they are read through, over the pane.
    fn tools(&mut self, ui: &Ui, app: &mut App, plan: &Plan, sending: bool, w: f32) -> Option<Switch> {
        let waiting = self.waiting(plan);
        let blocked = sending || app.has_chat_messages() || app.agent_watch().is_some();
        let mut switch = None;
        let ask = ask();
        bar::pane_tools(ui, w, ask.natural(ui), |end| {
            if end == End::Right {
                if bar::centred(ui, size::BUTTON, || ask.show(ui)) {
                    app.open_bar_for_agent();
                }
                return;
            }
            let open = Tool::new("chat-history", Icon::Clock, "Conversations", "The ones of this workspace, to go on with").show(ui);
            fly_out(ui, "chat-history", open, || {
                for row in &self.snapshot.history {
                    let why = if row.id == plan.id { Some("It is the one open now") } else { blocked.then_some(BUSY) };
                    let id = format!("chat-resume-{}", row.id);
                    if MenuRow::new(&id, &row.label).does("Goes on with it").check(row.id == plan.id).off(why).show(ui) {
                        switch = Some(Switch::Resume(row.id.clone()));
                    }
                }
                if !self.snapshot.history.is_empty() {
                    menu::rule(ui);
                }
                if MenuRow::new("chat-close", "Close the Chat").does("Closes its view. The conversation goes on in Rush").icon(Icon::Close).show(ui) {
                    switch = Some(Switch::Close);
                }
            });
            bar::next(ui);
            let open = Tool::new("chat-new", Icon::New, "New conversation", "Starts another beside this one").show(ui);
            fly_out(ui, "chat-new", open, || {
                for h in Harness::ALL {
                    if MenuRow::new(h.id(), h.label()).does("Starts a conversation of its own").off(blocked.then_some(BUSY)).show(ui) {
                        switch = Some(Switch::New(h));
                    }
                }
            });
            bar::next(ui);
            let does = "Shows the conversation in Rush itself, where questions and approvals are answered";
            let mut flip = Tool::new("chat-hosted", Icon::Terminal, "Rush view", does).switch(self.hosted).show(ui);
            if waiting && !self.hosted {
                ui.same_line_with_spacing(0.0, space::WORD);
                let answer = Button::new("chat-answer", "Rush needs your answer", does).tone(Tone::Link).icon(Icon::Warning);
                flip |= bar::centred(ui, size::BUTTON, || answer.show(ui));
            }
            if flip {
                self.hosted = !self.hosted;
                self.refresh();
            }
        });
        switch
    }

    /// What was said, over `room`.
    fn transcript(&mut self, ui: &Ui, sending: bool, room: [f32; 2]) {
        scroll(ui, "##agent-messages", room, || {
            let at_end = ui.scroll_y() >= ui.scroll_max_y() - 3.0;
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
            let w = (ui.content_region_avail()[0] - space::EDGE).clamp(1.0, 2.0 * size::FORM_W);
            ui.group(|| {
                if let Some(e) = self.error.as_ref().or(self.snapshot.read_error.as_ref()) {
                    feedback::explain(ui, Level::Warning, "The conversation could not be read here. The Rush view has it", w);
                    paragraph(ui, e, t::LABEL, w);
                } else if self.snapshot.messages.is_empty() {
                    let words = if self.pending.is_some() { "Reading the conversation" } else { "Nothing is said yet. Ask in the command pane, about what is selected or for a change" };
                    paragraph(ui, words, t::DIM, w);
                }
                for (n, line) in self.snapshot.messages.iter().enumerate() {
                    if line.tool {
                        let words = format!("{}  {}", line.author, line.text.replace('\n', " "));
                        let icon = if line.failed { Icon::Error } else { Icon::Done };
                        past_tab(ui, || Row::new(&format!("chat-tool-{n}"), &words).list().icon(icon).dim(true).does(&line.text).show(ui));
                        continue;
                    }
                    {
                        let _bold = theme::push_bold(ui);
                        paragraph(ui, &line.author, if line.author == "You" { t::TEXT } else { t::LINK }, w);
                    }
                    paragraph(ui, &line.text, t::TEXT, w);
                }
                if sending {
                    paragraph(ui, "Sending", t::DIM, w);
                }
            });
            end_at(ui, [x, ui.item_rect_max()[1] + space::EDGE]);
            if (at_end || self.follow) && !self.snapshot.messages.is_empty() {
                ui.set_scroll_here_y(1.0);
                self.follow = false;
            }
        });
    }

    pub(super) fn draw(
        &mut self,
        ui: &Ui,
        app: &mut App,
        plan: &Plan,
        run: &Runner,
        sending: bool,
        [w, h]: [f32; 2],
    ) -> Option<Switch> {
        if !self.hosted {
            self.update(run, plan);
        }
        let switch = self.tools(ui, app, plan, sending, w);
        if !self.hosted && switch.is_none() {
            self.transcript(ui, sending, [w, (h - size::PANE_TOOLS).max(1.0)]);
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
