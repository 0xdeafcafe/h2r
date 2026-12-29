//! The socket and the popup list and execute the same command ids. Resolve an
//! id again on execution so a change of map or selection cannot run a cached action.
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use std::sync::{Arc, mpsc, atomic::{AtomicBool, Ordering}};
use super::{Api, RpcError, MethodDef, P, Reply, asset_compile, command_methods, err, scenario};
use crate::App;
use crate::app::Action;
use crate::app::commands::{self, BarEntry, BarTarget, CommandSources};
use crate::app::assets::AssetId;
use crate::app::being_read::BeingRead;
use crate::app::tag_api;

const MAX_ROWS: usize = 500;
const HISTORY: usize = 40;

#[derive(Default)]
pub(super) struct CommandBar {
    worker: Option<mpsc::Sender<Job>>,
    content: Option<commands::Content>,
    refresh: bool,
    /// Reuse an explicit scope until the underlying document changes.
    inside: Option<(Value, map::TagId)>,
    recent: Vec<String>,
    /// The call being answered is the assistant's (`scope::Actor::Chat`): the
    /// method a row runs passes the assistant's scope as a call of its own would.
    pub(super) chat: bool,
    /// The call came over the socket, from a program and not the window.
    pub(super) program: bool,
}

impl CommandBar {
    fn remember(&mut self, id: String) {
        self.recent.retain(|previous| previous != &id);
        self.recent.insert(0, id);
        self.recent.truncate(HISTORY);
    }
}

fn methods_as_commands<'a>(app: &'a App, methods: &'a [MethodDef]) -> impl Iterator<Item = BarEntry> + 'a {
    methods
        .iter()
        .filter(|d| command_methods::is_action(d))
        .map(move |d| {
            let refusal = if d.name == asset_compile::NAME { app.asset_compile_refusal() } else { None };
            BarEntry {
                id: format!("method:{}", d.name),
                // Available only when commands are explicitly requested.
                kind: "method",
                label: d.name.into(),
                detail: refusal.unwrap_or(d.summary).into(),
                shortcut: String::new(),
                target: if refusal.is_some() { BarTarget::Disabled } else { BarTarget::Registered(d.clone()) },
                field: None,
                on: None,
            }
        })
}

/// The worker never borrows the window. Dropping a pending request
/// supersedes its reply. A newer request still needs any preceding
/// snapshot, even one sent with an abandoned search.
struct Job {
    snapshot: Option<commands::Snapshot>,
    query: String,
    within: bool,
    users: Option<(Arc<crate::app::graph::Index>, tags::repo::TagKey)>,
    limit: usize,
    cancelled: Arc<AtomicBool>,
    answer: Answer,
}

enum Answer {
    List(mpsc::Sender<Value>),
    Run(mpsc::Sender<Vec<BarEntry>>),
}

pub(crate) struct Pending {
    result: mpsc::Receiver<Value>,
    cancelled: Arc<AtomicBool>,
    /// The rows are waited for until the pane has them.
    _being_read: BeingRead,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

fn stopped() -> RpcError {
    err(code::REFUSED, "Command search stopped. Open the command pane again.")
}

impl Pending {
    pub(crate) fn take(&self) -> Option<Reply> {
        match self.result.try_recv() {
            Ok(value) => Some(Ok(value)),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(stopped())),
        }
    }
}

fn listed(rows: Vec<BarEntry>, warning: Option<&str>) -> Value {
    let entries: Vec<Value> = rows.into_iter().map(|row| {
        let fields = match &row.target {
            BarTarget::Registered(def) => command_methods::fields(def),
            _ => Vec::new(),
        };
        let mut out = json!({
            "id": row.id, "label": row.label, "kind": row.kind, "detail": row.detail,
            "shortcut": host_shell::words::say(&row.shortcut), "enabled": !matches!(row.target, BarTarget::Disabled),
            "fields": fields,
        });
        if let Some(f) = &row.field {
            out["field"] = json!({
                "tag": f.tag, "crumbs": f.crumbs, "value": f.value, "type": f.type_words,
                "path": f.path, "on": f.on, "matched": f.matched,
            });
        }
        if let Some(on) = row.on {
            out["on"] = json!(on);
        }
        out
    }).collect();

    let mut result = json!({"entries": entries});
    if let Some(why) = warning { result["warning"] = json!(why); }
    result
}

fn serve(jobs: mpsc::Receiver<Job>) {
    let mut sources = CommandSources::default();
    for job in jobs {
        if let Some(snapshot) = job.snapshot {
            sources.update(snapshot);
        }
        if job.cancelled.load(Ordering::Acquire) { continue; }
        let users = job.users.map(|(index, key)| index.users_of(&key));
        let rows = sources.search(&job.query, job.within, users.as_ref(), job.limit);
        if job.cancelled.load(Ordering::Acquire) { continue; }
        match job.answer {
            Answer::List(reply) => { let _ = reply.send(listed(rows, sources.warning())); }
            Answer::Run(reply) => { let _ = reply.send(rows); }
        }
        super::server::wake();
    }
}

impl Api {
    pub(crate) fn begin_command_bar(&mut self) {
        self.commands.refresh = true;
    }

    pub(crate) fn command_content_changed(&self, app: &App) -> bool {
        self.commands.content.as_ref().is_some_and(|c| !c.current(app))
    }

    /// The window can draw immediately and take this exact reply later.
    pub(crate) fn list_commands(&mut self, app: &mut App, params: &Value) -> Result<Pending, RpcError> {
        let (reply, result) = mpsc::channel();
        let cancelled = self.submit(app, &P(params), None, Answer::List(reply))?;
        Ok(Pending { result, cancelled, _being_read: BeingRead::begin() })
    }

    fn submit(&mut self, app: &mut App, p: &P, methods: Option<&[MethodDef]>, answer: Answer) -> Result<Arc<AtomicBool>, RpcError> {
        let query = p.str("query")?;
        let within = match p.get("in") {
            None | Some(Value::Null) => None,
            Some(tag) => {
                if let Some((old, id)) = &self.commands.inside
                    && tag == old && methods.is_none() && !self.commands.refresh
                    && self.commands.content.as_ref().is_some_and(|c| c.current(app))
                {
                    Some(*id)
                } else {
                    Some(tag_api::lookup(app.shown_tags(), tag)
                        .map_err(|e| err(code::INVALID_PARAMS, format!("in: {e} in the level shown")))?)
                }
            }
        };
        let users = match p.get("users_of") {
            None | Some(Value::Null) => None,
            Some(tag) => match AssetId::parse(&format!("tag:{}", tag.as_str().unwrap_or_default())) {
                Ok(AssetId::Tag(key)) => Some((super::nodes::index_of(app)?, key)),
                _ => return Err(err(code::INVALID_PARAMS, format!("users_of: {tag} is not a tag (<group>:<path>)"))),
            },
        };

        let limit = if matches!(answer, Answer::Run(_)) { MAX_ROWS } else { p.opt_usize("limit")?.unwrap_or(80).min(MAX_ROWS) };
        let content = commands::Content::read(app, within);
        let fresh = methods.is_some() || self.commands.refresh || self.commands.content.as_ref() != Some(&content);
        let snapshot = if fresh {
            app.sync_tabs();
            let mut rows = commands::menu_bar::entries(app);
            match methods {
                Some(defs) => rows.extend(methods_as_commands(app, defs)),
                None => rows.extend(methods_as_commands(app, &self.method_table().ordered)),
            }
            Some(commands::Snapshot::capture(app, &content, self.commands.content.as_ref(), rows, &self.commands.recent))
        } else { None };
        let cancelled = Arc::new(AtomicBool::new(false));
        let job = Job { snapshot, query: query.to_owned(), within: within.is_some(), users, limit, cancelled: cancelled.clone(), answer };
        if self.commands.worker.is_none() {
            let (send, jobs) = mpsc::channel();
            std::thread::Builder::new().name("command-search".into()).spawn(move || serve(jobs))
                .map_err(|why| err(code::REFUSED, format!("Could not start command search: {why}")))?;
            self.commands.worker = Some(send);
        }
        if self.commands.worker.as_ref().unwrap().send(job).is_err() {
            self.commands.worker = None;
            self.commands.content = None;
            return Err(stopped());
        }
        self.commands.refresh = false;
        self.commands.inside = p.get("in").cloned().zip(within);
        self.commands.content = Some(content);
        Ok(cancelled)
    }

    /// Refuses a program's call that would turn on a safety switch which is a
    /// person's to turn on: it has no method, and running its menu row is no
    /// way round that. Turning it off is anyone's.
    pub(super) fn persons_switch(&self, action: &Action) -> Result<(), RpcError> {
        let program = self.commands.program || self.commands.chat;
        if !program || !matches!(action, Action::SetAllowUnverifiedGeometry(true)) {
            return Ok(());
        }
        Err(err(code::REFUSED, "Allow unverified geometry writes is a safety switch, and only a person can turn it on: Tools > Write rules in ick. geometry.check says which way it stands (allow_unverified)"))
    }

    pub(super) fn command(&mut self, app: &mut App, method: &str, p: &P, methods: &[MethodDef]) -> Reply {
        if method == m::COMMAND_LIST {
            let (send, recv) = mpsc::channel();
            self.submit(app, p, Some(methods), Answer::List(send))?;
            return recv.recv().map_err(|_| stopped());
        }
        // Re-evaluate enabled state, selection and destinations before
        // executing. No action supplied by a caller is trusted.
        let (send, recv) = mpsc::channel();
        self.submit(app, p, Some(methods), Answer::Run(send))?;
        let rows = recv.recv().map_err(|_| stopped())?;
        let id = p.str("id")?;
        let row = rows.into_iter().find(|row| row.id == id).ok_or_else(|| {
            err(
                code::INVALID_PARAMS,
                format!("no command {id:?} matches this query"),
            )
        })?;
        let args = match p.get("params") {
            None => None,
            Some(Value::Object(o)) => Some(o),
            _ => return Err(err(code::INVALID_PARAMS, "params must be an object")),
        };
        if args.is_some_and(|o| !o.is_empty()) && !matches!(row.target, BarTarget::Registered(_)) {
            return Err(err(code::INVALID_PARAMS, "this command takes no arguments"));
        }
        // The assistant's `command.run` is no way round its scope: the method the
        // row runs is refused as the assistant's own call of it would be.
        if self.commands.chat {
            let inner = match &row.target {
                BarTarget::Registered(def) => Some((def.name, p.get("params").cloned().unwrap_or(Value::Null))),
                BarTarget::Method { name, params } => Some((*name, params.clone())),
                _ => None,
            };
            if let Some((name, params)) = inner
                && let Some(e) = super::scope::chat_call_refusal(&agent_proto::Request::new(0, name, params))
            {
                return Err(e);
            }
        }
        let result = match row.target {
            BarTarget::Registered(def) => self.call(
                app,
                def.name,
                p.get("params").cloned().unwrap_or(Value::Null),
            )?,
            BarTarget::Method { name, params } => self.call(app, name, params)?,
            BarTarget::Action(action) => {
                self.persons_switch(&action)?;
                json!({"log":app.perform(action, false).map_err(scenario::refused)?})
            }
            BarTarget::Disabled => {
                return Err(err(code::REFUSED, format!("{} is unavailable", row.label)));
            }
        };
        self.commands.remember(row.id);
        Ok(json!({"result": result}))
    }
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    Run(usize),
    Ask,
}

/// The index already removed prose and restricted advanced results.
/// Return and shell.command take the same first row, including initials.
pub(crate) fn route(text: &str, entries: &[Value]) -> Route {
    if text.trim().is_empty() || entries.is_empty() { Route::Ask } else { Route::Run(0) }
}

impl Api {
    /// `shell.command {text}`: the command pane's Enter on `text`
    /// ([`route`]): the first result runs (`command.run`). Words that match
    /// nothing are refused; with `ask` they go to the assistant
    /// (`App::ask_assistant`), which sends them off this computer.
    pub(super) fn shell_command(&mut self, app: &mut App, p: &P) -> Reply {
        let text = p.str("text")?.trim().to_owned();
        if text.is_empty() {
            return Err(err(code::INVALID_PARAMS, "text is empty: give a command, a page, a tag or a message for the agent"));
        }
        // The rows the bar lists (`ui::palette::LIMIT`), so its first row is the bar's.
        let listed = self.call(app, m::COMMAND_LIST, json!({"query": text, "limit": 200}))?;
        let entries = listed["entries"].as_array().cloned().unwrap_or_default();
        if let Route::Run(i) = route(&text, &entries) {
            let row = &entries[i];
            let result = self.call(app, m::COMMAND_RUN, json!({"id": row["id"], "query": text}))?;
            return Ok(json!({"ran": row["id"], "label": row["label"], "kind": row["kind"], "result": result["result"]}));
        }
        if !p.bool("ask")? {
            let mut e = err(code::REFUSED, format!("Nothing matches \"{text}\". To send it to the assistant, add \"ask\": true"));
            e.data = Some(json!({"why": "no_match"}));
            return Err(e);
        }
        let shown = app.assistant.shown.clone();
        if shown.as_deref().and_then(|id| app.assistant.talk(id)).is_some_and(|t| !t.asks.is_empty()) {
            let mut e = err(code::REFUSED, "The assistant waits on a question of its own: answer it in its panel first");
            e.data = Some(json!({"why": "needs_you"}));
            return Err(e);
        }
        let id = app.ask_assistant(text).map_err(|why| err(code::REFUSED, why))?;
        Ok(json!({"sent": {
            "conversation": id,
            "new": shown.as_ref() != Some(&id),
            "queued": app.assistant.talk(&id).map_or(0, |t| t.queue.len()),
            "panel": "assistant",
        }}))
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_miss_sends_the_words_to_the_assistant() {
        let tag = json!({"kind":"tag", "label":"hinge_light_long"});
        assert_eq!(route("hll", &[tag]), Route::Run(0));
        assert_eq!(route("hello", &[]), Route::Ask);
        assert_eq!(route(">shell.front", &[json!({"kind":"method"})]), Route::Run(0));
    }
}
