//! The socket and the popup list and execute the same command ids. Resolve an
//! id again on execution so a change of map or selection cannot run a cached action.
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{Api, MethodDef, P, Reply, asset_compile, command_methods, err, scenario};
use crate::App;
use crate::app::commands::{self, BarEntry, BarTarget, CommandSources};
use crate::app::assets::AssetId;
use crate::app::tag_api;

const MAX_ROWS: usize = 500;
const HISTORY: usize = 40;

#[derive(Default)]
pub(super) struct CommandBar {
    sources: Option<CommandSources>,
    recent: Vec<String>,
    /// The call being answered is the assistant's (`scope::Actor::Chat`): the
    /// method a row runs passes the assistant's scope as a call of its own would.
    pub(super) chat: bool,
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
                // Raw API methods: their own, advanced section of the bar.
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

impl Api {
    /// Keep the extracted tag keys and project catalogue between keystrokes.
    pub(crate) fn begin_command_bar(&mut self) {
        self.commands.sources = Some(CommandSources::default());
    }

    pub(crate) fn end_command_bar(&mut self) {
        self.commands.sources = None;
    }

    pub(super) fn command(
        &mut self,
        app: &mut App,
        method: &str,
        p: &P,
        methods: &[MethodDef],
    ) -> Reply {
        let query = p.str("query")?;
        let within = match p.get("in") {
            None | Some(Value::Null) => None,
            Some(tag) => Some(
                tag_api::lookup(app.shown_tags(), tag)
                    .map_err(|e| err(code::INVALID_PARAMS, format!("in: {e} in the level shown")))?,
            ),
        };
        let users = match p.get("users_of") {
            None | Some(Value::Null) => None,
            Some(tag) => match AssetId::parse(&format!("tag:{}", tag.as_str().unwrap_or_default())) {
                Ok(AssetId::Tag(key)) => Some(super::nodes::index_of(app)?.users_of(&key)),
                _ => return Err(err(code::INVALID_PARAMS, format!("users_of: {tag} is not a tag (<group>:<path>)"))),
            },
        };
        let limit = if method == m::COMMAND_RUN {
            MAX_ROWS
        } else {
            p.opt_usize("limit")?.unwrap_or(80).min(MAX_ROWS)
        };
        app.sync_tabs();
        let extras = || {
            let mut rows = commands::menu_bar::entries(app);
            rows.extend(methods_as_commands(app, methods));
            rows
        };
        let mut fresh = CommandSources::default();
        let sources = self.commands.sources.as_mut().unwrap_or(&mut fresh);
        let recent = &self.commands.recent;
        let rows = match &users {
            Some(users) => commands::user_rows(app, query, users, recent, limit, sources),
            None => commands::command_rows(app, query, within, extras, recent, limit, sources),
        };

        if method == m::COMMAND_LIST {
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
            return Ok(json!({"entries": entries}));
        }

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

/// What the command pane does with its text (docs/apps/studio/assistant.md,
/// "The command pane"): run its first row, or send the text to the
/// assistant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    /// `entries[i]`, as Enter on it runs it.
    Run(usize),
    /// The assistant's.
    Ask,
}

/// The kinds the pane lists after everything else: what was open before,
/// the keys, and the API's methods.
fn last(row: &Value) -> bool {
    matches!(row["kind"].as_str(), Some("recent" | "help" | "method"))
}

/// The pane's routing of `text` over `entries` (`command.list`'s rows for
/// it, in order): the first row runs when it names the text ([`names`]) or
/// the text starts with a prefix ([`commands::prefixed`]); with no row, or
/// a first row that does not name it, the text goes to the agent.
pub(crate) fn route(text: &str, entries: &[Value]) -> Route {
    let text = text.trim();
    let first = entries.iter().position(|e| !last(e)).unwrap_or(0);
    match entries.get(first) {
        Some(_) if commands::prefixed(text) => Route::Run(first),
        Some(row) if names(row, text) => Route::Run(first),
        _ => Route::Ask,
    }
}

/// Whether `row` names `text`: each of its words, case-blind, is in the
/// row's label or shortcut, a destination's place (a tag's path, a
/// level's), or a field's crumbs and value. What a command, a setting or
/// a key says of itself is prose and never counts, so a sentence for the
/// agent does not run the command whose words happen to be in it.
pub(crate) fn names(row: &Value, text: &str) -> bool {
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_owned();
    let mut hay = vec![s(row, "label"), s(row, "shortcut")];
    if !matches!(row["kind"].as_str(), Some("command" | "setting" | "help" | "method")) {
        hay.push(s(row, "detail"));
    }
    let field = &row["field"];
    if field.is_object() {
        hay.push(s(field, "value"));
        hay.extend(field["crumbs"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned));
    }
    let hay = hay.join(" ").to_lowercase();
    let mut words = text.split_whitespace().peekable();
    words.peek().is_some() && words.all(|w| hay.contains(&w.to_lowercase()))
}

impl Api {
    /// `shell.command {text}`: the command pane's Enter on `text`
    /// ([`route`]): a row that names it runs (`command.run`), anything
    /// else goes to the assistant (`App::ask_assistant`).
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
    fn the_bar_runs_a_row_that_names_the_text_and_sends_the_rest() {
        let command = json!({"kind": "command", "label": "Command pane...", "detail": "Go to anything, run any command", "shortcut": "Cmd+K"});
        let key = json!({"kind": "help", "label": "Frame the selection", "detail": "Level", "shortcut": "F"});
        let tag = json!({"kind": "tag", "label": "battle_rifle", "detail": r"objects\weapons\rifle\battle_rifle"});
        let field = json!({"kind": "field", "label": "Rounds per second", "detail": "",
            "field": {"value": "9.5", "crumbs": ["Barrels", "0"]}});
        let method = json!({"kind": "method", "label": "shell.front", "detail": "Bring a tab forward"});
        // Every word in the label, a tag's path or a field's value and crumbs.
        assert_eq!(route("command pane", &[command.clone()]), Route::Run(0));
        assert_eq!(route("rifle weapons", &[tag.clone()]), Route::Run(0));
        assert_eq!(route("barrels 9.5", &[field.clone()]), Route::Run(0));
        // A command's description is prose: a sentence holding its words is the agent's.
        assert_eq!(route("go to anything", &[command.clone()]), Route::Ask);
        assert_eq!(route("make the grunts more aggressive", &[tag.clone()]), Route::Ask);
        assert_eq!(route("make the grunts more aggressive", &[]), Route::Ask);
        // A prefix is a search of one kind: its first row runs.
        assert_eq!(route("#brfl", &[tag.clone()]), Route::Run(0));
        assert_eq!(route("#brfl", &[]), Route::Ask);
        // The keys and the API's methods come last, so its first row is the tag.
        assert_eq!(route("battle_rifle", &[method.clone(), key.clone(), tag]), Route::Run(2));
        assert_eq!(route("shell.front", &[method]), Route::Run(0));
        assert_eq!(route("?frame", &[key]), Route::Run(0));
    }
}
