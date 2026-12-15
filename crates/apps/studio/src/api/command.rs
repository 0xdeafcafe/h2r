//! The socket and the popup list and execute the same command ids. Resolve an
//! id again on execution so a change of map or selection cannot run a cached action.
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{Api, MethodDef, P, Reply, command_methods, err, scenario};
use crate::App;
use crate::app::commands::{self, BarEntry, BarTarget, CommandSources};

const MAX_ROWS: usize = 500;
const HISTORY: usize = 40;

#[derive(Default)]
pub(super) struct CommandBar {
    sources: Option<CommandSources>,
    recent: Vec<String>,
}

impl CommandBar {
    fn remember(&mut self, id: String) {
        self.recent.retain(|previous| previous != &id);
        self.recent.insert(0, id);
        self.recent.truncate(HISTORY);
    }
}

fn methods_as_commands(methods: &[MethodDef]) -> impl Iterator<Item = BarEntry> + '_ {
    methods
        .iter()
        .filter(|d| command_methods::is_action(d))
        .map(|d| BarEntry {
            id: format!("method:{}", d.name),
            // Raw API methods: their own, advanced section of the bar.
            kind: "method",
            label: d.name.into(),
            detail: d.summary.into(),
            shortcut: String::new(),
            target: BarTarget::Registered(d.clone()),
            field: None,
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
        let open = match p.opt_str("mode")?.unwrap_or("all") {
            "all" => false,
            "open" => true,
            _ => return Err(err(code::INVALID_PARAMS, "mode must be all or open")),
        };
        let query = p.str("query")?;
        let limit = if method == m::COMMAND_RUN {
            MAX_ROWS
        } else {
            p.opt_usize("limit")?.unwrap_or(80).min(MAX_ROWS)
        };
        app.sync_tabs();
        let extras = || {
            let mut rows = commands::menu_bar::entries(app);
            rows.extend(methods_as_commands(methods));
            rows
        };
        let mut fresh = CommandSources::default();
        let sources = self.commands.sources.as_mut().unwrap_or(&mut fresh);
        let rows = commands::command_rows(
            app,
            query,
            open,
            extras,
            &self.commands.recent,
            limit,
            sources,
        );

        if method == m::COMMAND_LIST {
            let entries: Vec<Value> = rows.into_iter().map(|row| {
                let fields = match &row.target {
                    BarTarget::Registered(def) => command_methods::fields(def),
                    _ => Vec::new(),
                };
                let mut out = json!({
                    "id": row.id, "label": row.label, "kind": row.kind, "detail": row.detail,
                    "shortcut": row.shortcut, "enabled": !matches!(row.target, BarTarget::Disabled),
                    "fields": fields,
                });
                if let Some(f) = &row.field {
                    out["field"] = json!({
                        "tag": f.tag, "crumbs": f.crumbs, "value": f.value, "type": f.type_words,
                        "path": f.path, "on": f.on, "matched": f.matched,
                    });
                }
                out
            }).collect();
            return Ok(json!({"entries": entries}));
        }

        let id = p.str("id")?;
        let row = rows.into_iter().find(|row| row.id == id).ok_or_else(|| {
            err(
                code::INVALID_PARAMS,
                format!("no command {id:?} matches this query and mode"),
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
