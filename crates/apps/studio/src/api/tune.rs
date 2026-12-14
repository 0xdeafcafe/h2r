//! `tune.plan`, `tune.apply`, `tune.keep` and `tune.drop`: typed tag edits
//! sent to the paired game in one call, with the refresh each needs and a
//! wait until the game has shown them (docs/apps/studio/agent-api/agent-api-live.md).
//!
//! The calls open a connection of their own to the paired game's agent
//! socket, as `project.play` does, and make the game's calls in order:
//! `edit.map` (the epoch every call is pinned to), `edit.get` per edit
//! (its group, name and the value it holds, the batch's `was`),
//! `edit.batch`, `world.object.respawn {definition}` for the edits read
//! when an object is made, and `render.settled` until the game has drawn
//! past the write. A refusal or a `MISMATCH` comes back as rows; nothing
//! goes past the rung `refresh` allows.
//!
//! Names: the game owns `edit.*` and `live.*` (Xbox Live), so `tune.*`.

use std::time::{Duration, Instant};

use agent_proto::hot::method as hot;
use agent_proto::{CallError, Client, Endpoint, RpcError};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;

pub(crate) mod plan;

#[cfg(all(test, unix))]
mod tests;

/// How long `tune.apply` waits for `render.settled`.
const SETTLE_WAIT: Duration = Duration::from_secs(10);
const SETTLE_POLL: Duration = Duration::from_millis(20);
/// The applies kept for `tune.drop` to respawn again.
const KEEP: usize = 32;

const METHODS: &[MethodDef] = &[
    def(
        m::TUNE_PLAN,
        "Plan typed tag edits for the paired game, writing nothing: each edit's group and the value the game holds (edit.get), when the game reads the field (its effect, from the tag definitions' applies) and the rung that shows it: 0 in place, 1 a host copy decoded again from the write, 2 a respawn of the tag's objects, 5 a map reload. Resource fields, blocks and paths the definitions lack are refused rows",
        r#"{"edits":"[{tag,group?,path,value,was?}] (tag: a datum or a name, as edit.get takes)"}"#,
        r#"{"epoch":"integer","rows":"[{tag,group,name,path,value,holds?,effect,rung,why,state:planned|refused,file_path?}]","rung":"integer|null (the highest a row needs)"}"#,
        r#"{"edits":[{"tag":"objects\\weapons\\rifle\\battle_rifle\\battle_rifle","path":"bounding_radius","value":0.3}]}"#,
    ),
    def(
        m::TUNE_APPLY,
        "Apply typed tag edits to the paired game in one call: plan them, send one edit.batch with each field's was, take the rung each needs up to `refresh` (auto: respawn the objects of a tag edited at creation; none: write only; reload: write them as lines of edit file `file` and build and load `project`), then wait until the game has drawn past the write (render.settled). A MISMATCH or a refusal comes back as rows and writes nothing of that batch; nothing goes past `refresh`",
        r#"{"edits":"[{tag,group?,path,value,was?}]","refresh?":"auto|none|reload","wait?":"boolean (default true)","label?":"string","file?":"string (refresh reload: the edit file, default tune)","project?":"string (refresh reload: the project built and loaded)"}"#,
        r#"{"id":"integer|null (the game's journal id)","epoch":"integer","rows":"[{tag,group,name,path,value,was?,holds?,effect,rung,why,state:applied|written|refused|mismatch,file_path?,respawn?}]","rung_taken":"integer|null","settled":"boolean","settled_tick":"integer|null","pending":"[string]","took_ms":"integer","refused":"integer","why?":"string","game?":"object (refresh reload: maps.load's answer)"}"#,
        r#"{"edits":[{"tag":"objects\\weapons\\rifle\\battle_rifle\\battle_rifle","path":"bounding_radius","value":0.3}],"refresh":"auto"}"#,
    ),
    def(
        m::TUNE_KEEP,
        "Keep live edits: each field of the game's journal entry `id` (or every entry, `all`) that the game still holds becomes a set line of local edit file `file` (as edits.set; `project` records the tag's hash as was). A field with no tag name, a raw path or one the game no longer holds is a row that says why",
        r#"{"id?":"integer","all?":"boolean","file":"string","project?":"string"}"#,
        r#"{"rows":"[{id,tag,group,name,path,value,file_path?,state:kept|skipped,why?,line?}]","file":"string|null (the file's path)","kept":"integer"}"#,
        r#"{"all":true,"file":"tuning"}"#,
    ),
    def(
        m::TUNE_DROP,
        "Drop live edits: the game reverts journal entry `id`, or its whole journal (edit.revert), and the objects tune.apply respawned for them are made again",
        r#"{"id?":"integer"}"#,
        r#"{"reverted":"[object] (edit.revert's)","dropped":"[object]","respawned":"[string] (definitions)"}"#,
        r#"{"id":1}"#,
    ),
];

/// The tune provider: what each apply respawned, for `tune.drop`.
#[derive(Default)]
pub struct Tune {
    applied: Vec<Applied>,
}

struct Applied {
    id: u64,
    epoch: u64,
    respawned: Vec<String>,
}

impl Provider for Tune {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::TUNE_PLAN => plan_call(app, &p),
            m::TUNE_APPLY => self.apply(app, &p),
            m::TUNE_KEEP => keep(app, &p),
            m::TUNE_DROP => self.drop_call(app, &p),
            _ => return None,
        })
    }
}

/// One edit as asked.
#[derive(Clone, Debug)]
struct Edit {
    tag: String,
    group: Option<String>,
    path: String,
    value: Value,
    was: Option<Value>,
}

fn edits(p: &P) -> Result<Vec<Edit>, RpcError> {
    let list = p
        .get("edits")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
        .ok_or_else(|| err(code::INVALID_PARAMS, "edits: a list of {tag, path, value}"))?;
    list.iter()
        .enumerate()
        .map(|(i, e)| {
            let s = |k: &str| e.get(k).and_then(Value::as_str).map(str::to_owned);
            let need = |k: &str| s(k).ok_or_else(|| err(code::INVALID_PARAMS, format!("edits[{i}].{k} is required")));
            if !e.as_object().is_some_and(|o| o.contains_key("value")) {
                return Err(err(code::INVALID_PARAMS, format!("edits[{i}].value is required")));
            }
            Ok(Edit {
                tag: need("tag")?,
                group: s("group"),
                path: need("path")?,
                value: e["value"].clone(),
                was: e.get("was").cloned(),
            })
        })
        .collect()
}

/// A row's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Planned,
    /// At the rung it needs.
    Applied,
    /// Written, below the rung it needs (`refresh` stopped it, or nothing
    /// takes it there).
    Written,
    Refused,
    Mismatch,
}

impl State {
    fn id(self) -> &'static str {
        match self {
            State::Planned => "planned",
            State::Applied => "applied",
            State::Written => "written",
            State::Refused => "refused",
            State::Mismatch => "mismatch",
        }
    }
}

/// One edit's row.
#[derive(Clone, Debug)]
struct Row {
    edit: Edit,
    /// The tag's datum, as the game wrote it (`0x…`).
    datum: Option<String>,
    group: Option<String>,
    name: Option<String>,
    holds: Option<Value>,
    plan: Option<plan::Planned>,
    why: String,
    state: State,
    respawn: Option<Value>,
}

impl Row {
    fn refused(&mut self, why: impl Into<String>) {
        self.state = State::Refused;
        self.why = why.into();
    }

    fn rung(&self) -> Option<u8> {
        self.plan.as_ref().map(|p| p.rung)
    }

    fn json(&self) -> Value {
        let mut v = json!({
            "tag": self.datum.clone().unwrap_or_else(|| self.edit.tag.clone()),
            "group": self.group,
            "name": self.name,
            "path": self.edit.path,
            "value": self.edit.value,
            "effect": self.plan.as_ref().map(|p| p.effect.id()),
            "rung": self.rung(),
            "why": self.why,
            "state": self.state.id(),
        });
        if let Some(was) = self.was() {
            v["was"] = was.clone();
        }
        if let Some(holds) = &self.holds {
            v["holds"] = holds.clone();
        }
        if let Some(path) = self.plan.as_ref().and_then(|p| p.file_path.as_ref()) {
            v["file_path"] = json!(path);
        }
        if let Some(r) = &self.respawn {
            v["respawn"] = r.clone();
        }
        v
    }

    /// The `was` the batch sends: the agent's, else what the game held
    /// when planned.
    fn was(&self) -> Option<&Value> {
        self.edit.was.as_ref().or(self.holds.as_ref())
    }

    fn group(&self) -> Option<map::FourCC> {
        self.group.as_deref().and_then(tags::defs::parse_fourcc)
    }
}

/// A connection to the paired game.
struct Game {
    client: Client,
    methods: Vec<String>,
    paused: bool,
}

impl Game {
    fn open(app: &App) -> Result<Game, RpcError> {
        let (endpoint, paused) = super::preview::paired(app)?;
        Self::connect(&endpoint, paused)
    }

    fn connect(endpoint: &Endpoint, paused: bool) -> Result<Game, RpcError> {
        let client = Client::connect_with_timeout(endpoint, Some(Duration::from_secs(5)))
            .map_err(|e| err(code::FAILED, format!("connecting to the paired game at {endpoint}: {e}")))?;
        client
            .set_timeout(Some(Duration::from_secs(30)))
            .map_err(|e| err(code::FAILED, format!("{endpoint}: {e}")))?;
        let mut g = Game { client, methods: Vec::new(), paused };
        let methods = g.call(agent_proto::method::METHODS, Value::Null).map_err(failed)?;
        g.methods = serde_json::from_value(methods)
            .map_err(|_| err(code::FAILED, "session.methods answered something other than a list of names"))?;
        Ok(g)
    }

    fn has(&self, method: &str) -> bool {
        self.methods.iter().any(|m| m == method)
    }

    fn need(&self, method: &str) -> Result<(), RpcError> {
        if self.has(method) {
            Ok(())
        } else {
            Err(err(code::REFUSED, format!("the paired game does not list {method}")))
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, (String, CallError)> {
        self.client.call(method, params).map_err(|e| (method.to_owned(), e))
    }

    /// The loaded map's epoch, or why the game takes no edit now.
    fn epoch(&mut self) -> Result<(u64, Option<String>), RpcError> {
        self.need(hot::EDIT_MAP)?;
        let map = self.call(hot::EDIT_MAP, json!({})).map_err(failed)?;
        let epoch = map["epoch"]
            .as_u64()
            .ok_or_else(|| err(code::FAILED, format!("edit.map has no epoch: {map}")))?;
        let session = &map["session"];
        let refusal = (session["writes"] == false).then(|| {
            session["why"].as_str().map_or_else(|| "the game takes no edits in this session".to_owned(), str::to_owned)
        });
        Ok((epoch, refusal))
    }
}

/// A game call's failure as the API's error.
fn failed((method, e): (String, CallError)) -> RpcError {
    match e {
        CallError::Rpc(e) => err(code::FAILED, format!("{method}: {}", e.message)),
        e => err(code::FAILED, format!("{method}: {e}")),
    }
}

/// A game call's failure as a row's reason.
fn reason((method, e): &(String, CallError)) -> String {
    match e {
        CallError::Rpc(e) => format!("{method}: {}", e.message),
        e => format!("{method}: {e}"),
    }
}

/// Plans `edits` against the game: one `edit.get` each, then the
/// definitions. Writes nothing.
fn plan_rows(g: &mut Game, epoch: u64, edits: Vec<Edit>) -> Result<Vec<Row>, RpcError> {
    g.need(hot::EDIT_GET)?;
    let mut rows = Vec::new();
    for edit in edits {
        let mut row = Row {
            edit,
            datum: None,
            group: None,
            name: None,
            holds: None,
            plan: None,
            why: String::new(),
            state: State::Planned,
            respawn: None,
        };
        let mut params = json!({"tag": row.edit.tag, "path": row.edit.path, "epoch": epoch});
        if let Some(group) = &row.edit.group {
            params["group"] = json!(group);
        }
        match g.call(hot::EDIT_GET, params) {
            Err(e) => row.refused(reason(&e)),
            Ok(got) => {
                row.datum = got["tag"].as_str().map(str::to_owned);
                row.group = got["group"].as_str().map(str::to_owned);
                row.name = got["name"].as_str().map(str::to_owned);
                if got.get("fields").is_some() {
                    row.refused(format!("{} names an element: name one of its fields", row.edit.path));
                } else {
                    row.holds = got.get("value").cloned();
                    match row.group() {
                        None => row.refused(format!("edit.get gave no group for {}", row.edit.tag)),
                        Some(group) => {
                            let planned = plan::plan(group, &row.edit.path);
                            row.why = planned.why.clone();
                            if let Some(why) = &planned.refused {
                                row.state = State::Refused;
                                row.why = why.clone();
                            }
                            row.plan = Some(planned);
                        }
                    }
                }
            }
        }
        rows.push(row);
    }
    Ok(rows)
}

pub(super) fn plan_call(app: &App, p: &P) -> Reply {
    let edits = edits(p)?;
    let mut g = Game::open(app)?;
    let (epoch, _) = g.epoch()?;
    let rows = plan_rows(&mut g, epoch, edits)?;
    let rung = rows.iter().filter(|r| r.state != State::Refused).filter_map(Row::rung).max();
    Ok(json!({
        "epoch": epoch,
        "rows": rows.iter().map(Row::json).collect::<Vec<_>>(),
        "rung": rung,
    }))
}

/// How far `tune.apply` may go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refresh {
    None,
    Auto,
    Reload,
}

/// What `render.settled` said last.
struct Settled {
    settled: bool,
    tick: Option<u64>,
    pending: Vec<String>,
    why: Option<String>,
}

impl Tune {
    pub(super) fn apply(&mut self, app: &mut App, p: &P) -> Reply {
        let started = Instant::now();
        let edits = edits(p)?;
        let refresh = match p.opt_str("refresh")?.unwrap_or("auto") {
            "auto" => Refresh::Auto,
            "none" => Refresh::None,
            "reload" => Refresh::Reload,
            other => return Err(err(code::INVALID_PARAMS, format!("refresh: auto, none or reload, not {other:?}"))),
        };
        let wait = match p.get("wait") {
            None => true,
            Some(v) => v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "wait: true or false"))?,
        };
        let label = p.opt_str("label")?.unwrap_or("tune.apply").to_owned();
        if refresh == Refresh::Reload && !p.has("project") {
            return Err(err(
                code::INVALID_PARAMS,
                "refresh reload builds and loads a project: name it (project), and the edit file (file, default tune)",
            ));
        }
        let mut g = Game::open(app)?;
        let (epoch, refusal) = g.epoch()?;
        let mut rows = plan_rows(&mut g, epoch, edits)?;
        let mut out = json!({"id": null, "epoch": epoch, "rung_taken": null, "settled": false, "settled_tick": null, "pending": []});
        if refresh == Refresh::Reload {
            return reload(app, p, &mut g, rows, out, started);
        }
        if let Some(why) = refusal {
            for r in rows.iter_mut().filter(|r| r.state == State::Planned) {
                r.refused(why.clone());
            }
            return Ok(finish(out, &rows, started));
        }
        for r in rows.iter_mut().filter(|r| r.state == State::Planned) {
            if r.plan.as_ref().is_some_and(|p| p.effect == crate::play::tag_sync::Effect::Reload) {
                let why = format!(
                    "{}: applies after a map reload; refresh reload with a project writes it into the edit file and loads the build",
                    r.why
                );
                r.refused(why);
            }
        }
        let send: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].state == State::Planned).collect();
        if send.is_empty() {
            return Ok(finish(out, &rows, started));
        }
        g.need(hot::EDIT_BATCH)?;
        let writes: Vec<Value> = send
            .iter()
            .map(|&i| {
                let r = &rows[i];
                let mut w = json!({"tag": r.datum, "path": r.edit.path, "value": r.edit.value});
                if let Some(group) = &r.group {
                    w["group"] = json!(group);
                }
                if let Some(was) = r.was() {
                    w["was"] = was.clone();
                }
                w
            })
            .collect();
        let batch = match g.call(hot::EDIT_BATCH, json!({"writes": writes, "label": label, "epoch": epoch})) {
            Ok(b) => b,
            Err((method, CallError::Rpc(e))) if e.code == agent_proto::code::MISMATCH => {
                mismatched(&mut rows, &send, &e);
                out["why"] = json!(format!("{method}: {}: nothing was written", e.message));
                return Ok(finish(out, &rows, started));
            }
            Err(e) => {
                let why = format!("{}: nothing was written", reason(&e));
                for &i in &send {
                    rows[i].refused(why.clone());
                }
                out["why"] = json!(why);
                return Ok(finish(out, &rows, started));
            }
        };
        let id = batch["id"].as_u64();
        out["id"] = json!(id);
        let mut since = batch["at"]["tick"].as_u64();
        for &i in &send {
            let r = &mut rows[i];
            r.state = if r.rung().is_some_and(|n| n <= plan::REDECODE) { State::Applied } else { State::Written };
        }
        // Rung 2: the objects of each object tag edited at creation.
        let mut respawned = Vec::new();
        let spawn: Vec<usize> = send
            .iter()
            .copied()
            .filter(|&i| rows[i].rung() == Some(plan::RESPAWN))
            .collect();
        for &i in &spawn {
            let r = &mut rows[i];
            let object = r.group().is_some_and(plan::respawns);
            if refresh == Refresh::None {
                r.why = format!("{}; not respawned (refresh none): it shows on their next creation", r.why);
                continue;
            }
            if !object {
                continue;
            }
            if !g.has(agent_proto::sim::method::OBJECT_RESPAWN) {
                r.why = format!("{}; the game does not list world.object.respawn: it shows on their next creation", r.why);
                continue;
            }
            let Some(datum) = r.datum.clone() else { continue };
            let known = respawned.iter().position(|(d, _): &(String, Value)| *d == datum);
            let answer = match known {
                Some(k) => Ok(respawned[k].1.clone()),
                None => g
                    .call(agent_proto::sim::method::OBJECT_RESPAWN, json!({"definition": datum, "epoch": epoch}))
                    .inspect(|a| respawned.push((datum.clone(), a.clone()))),
            };
            let r = &mut rows[i];
            match answer {
                Ok(a) => {
                    r.state = State::Applied;
                    r.respawn = Some(json!({
                        "respawned": a["respawned"].as_array().map_or(0, Vec::len),
                        "skipped": a["skipped"].clone(),
                    }));
                    if let Some(t) = a["at"]["tick"].as_u64() {
                        since = Some(since.map_or(t, |s| s.max(t)));
                    }
                }
                Err(e) => r.why = format!("{}; respawn refused ({}): it shows on their next creation", r.why, reason(&e)),
            }
        }
        for &i in &send {
            let r = &mut rows[i];
            if r.state == State::Written && r.rung() == Some(plan::RELOAD) {
                r.why = format!("{}; written, not reloaded (refresh {})", r.why, if refresh == Refresh::None { "none" } else { "auto" });
            }
        }
        if let Some(id) = id {
            self.applied.push(Applied {
                id,
                epoch,
                respawned: respawned.into_iter().map(|(d, _)| d).collect(),
            });
            if self.applied.len() > KEEP {
                self.applied.remove(0);
            }
        }
        if wait {
            let s = settle(&mut g, since);
            out["settled"] = json!(s.settled);
            out["settled_tick"] = json!(if s.settled { s.tick } else { None });
            out["pending"] = json!(s.pending);
            if let Some(why) = s.why {
                out["why"] = json!(why);
            }
        }
        Ok(finish(out, &rows, started))
    }

    fn drop_call(&mut self, app: &App, p: &P) -> Reply {
        let id = p.opt_u64("id")?;
        let mut g = Game::open(app)?;
        let (epoch, _) = g.epoch()?;
        g.need(hot::EDIT_REVERT)?;
        let mut params = json!({"epoch": epoch});
        if let Some(id) = id {
            params["id"] = json!(id);
        }
        let reverted = g.call(hot::EDIT_REVERT, params).map_err(failed)?;
        let (gone, kept): (Vec<Applied>, Vec<Applied>) = std::mem::take(&mut self.applied)
            .into_iter()
            .partition(|a| id.is_none_or(|id| a.id == id));
        self.applied = kept;
        let mut again: Vec<String> = Vec::new();
        for a in gone.iter().filter(|a| a.epoch == epoch) {
            for d in &a.respawned {
                if !again.contains(d) {
                    again.push(d.clone());
                }
            }
        }
        let mut respawned = Vec::new();
        for d in again {
            if g.call(agent_proto::sim::method::OBJECT_RESPAWN, json!({"definition": d, "epoch": epoch})).is_ok() {
                respawned.push(d);
            }
        }
        Ok(json!({
            "reverted": reverted["reverted"],
            "dropped": reverted["dropped"],
            "respawned": respawned,
        }))
    }
}

/// Marks the rows a `MISMATCH` names, by tag and path, and refuses the
/// rest of the batch: the game wrote none of it.
fn mismatched(rows: &mut [Row], send: &[usize], e: &RpcError) {
    let fields = e.data.as_ref().and_then(|d| d["fields"].as_array()).cloned().unwrap_or_default();
    for &i in send {
        let r = &mut rows[i];
        let hit = fields.iter().find(|f| {
            f["path"].as_str() == Some(r.edit.path.as_str())
                && (f["tag"].is_null() || f["tag"].as_str() == r.datum.as_deref())
        });
        match hit {
            Some(f) => {
                r.state = State::Mismatch;
                r.holds = f.get("holds").filter(|v| !v.is_null()).cloned().or_else(|| f.get("holds_bytes").cloned());
                r.why = "the game holds another value than was: nothing was written".into();
            }
            None => r.refused("another field of the batch did not match: nothing was written"),
        }
    }
}

/// Polls `render.settled` from `since` until the game has drawn past it.
fn settle(g: &mut Game, since: Option<u64>) -> Settled {
    let not = |why: &str| Settled { settled: false, tick: None, pending: Vec::new(), why: Some(why.to_owned()) };
    let method = agent_proto_render::method::RENDER_SETTLED;
    if !g.has(method) {
        return not("the paired game does not list render.settled: not waited on");
    }
    if g.paused {
        return not("the game is paused: it shows the edit when it steps");
    }
    let Some(since) = since else {
        return not("the game's answer has no tick to wait from");
    };
    let end = Instant::now() + SETTLE_WAIT;
    loop {
        match g.call(method, json!({"since_tick": since})) {
            Err(e) => return not(&reason(&e)),
            Ok(s) => {
                let pending: Vec<String> = serde_json::from_value(s["pending"].clone()).unwrap_or_default();
                if s["settled"] == true {
                    return Settled { settled: true, tick: s["tick"].as_u64(), pending, why: None };
                }
                if Instant::now() >= end {
                    return Settled {
                        settled: false,
                        tick: s["tick"].as_u64(),
                        pending,
                        why: Some(format!("not settled after {} s", SETTLE_WAIT.as_secs())),
                    };
                }
            }
        }
        std::thread::sleep(SETTLE_POLL);
    }
}

/// The answer: the rows, the highest rung taken and the count refused.
fn finish(mut out: Value, rows: &[Row], started: Instant) -> Value {
    let taken = rows
        .iter()
        .filter_map(|r| match r.state {
            State::Applied => r.rung(),
            State::Written => r.rung().map(|n| n.min(plan::REDECODE)),
            _ => None,
        })
        .max();
    out["rung_taken"] = json!(taken);
    out["rows"] = json!(rows.iter().map(Row::json).collect::<Vec<_>>());
    out["refused"] = json!(rows.iter().filter(|r| matches!(r.state, State::Refused | State::Mismatch)).count());
    out["took_ms"] = json!(started.elapsed().as_millis() as u64);
    out
}

/// `refresh: reload`: every planned row becomes a line of the edit file,
/// then the project is built and loaded (`project.play`'s steps). The
/// game's memory takes no write: a reload would drop it.
fn reload(app: &App, p: &P, g: &mut Game, mut rows: Vec<Row>, mut out: Value, started: Instant) -> Reply {
    let roots = app.project_roots();
    let file = p.opt_str("file")?.unwrap_or("tune").to_owned();
    let project = p.str("project")?.to_owned();
    let project_file = ::workspace::project::load(&roots, &project).map_err(|e| err(code::INVALID_PARAMS, e.to_string()))?;
    for r in rows.iter_mut().filter(|r| r.state == State::Planned) {
        let line = keep_line(&roots, &file, Some(&project_file), r.group.as_deref(), r.name.as_deref(), r.plan.as_ref().and_then(|p| p.file_path.as_deref()), &r.edit.value);
        match line {
            Ok(_) => {
                r.state = State::Applied;
                r.why = format!("{}; kept in edit file {file} and loaded with the build", r.why);
                if let Some(planned) = r.plan.as_mut() {
                    planned.rung = plan::RELOAD;
                }
            }
            Err(why) => r.refused(why),
        }
    }
    if !rows.iter().any(|r| r.state == State::Applied) {
        return Ok(finish(out, &rows, started));
    }
    let made = super::projects::build_and_write(&roots, &P(&json!({"project": project})))?;
    g.need(agent_proto::method::MAPS_LOAD)?;
    let game = g
        .call(agent_proto::method::MAPS_LOAD, json!({"map_id": made.wrote.map_id}))
        .map_err(failed)?;
    out["game"] = game.clone();
    if p.get("wait").and_then(Value::as_bool) != Some(false) {
        let s = settle(g, game["at"]["tick"].as_u64());
        out["settled"] = json!(s.settled);
        out["settled_tick"] = json!(if s.settled { s.tick } else { None });
        out["pending"] = json!(s.pending);
        if let Some(why) = s.why {
            out["why"] = json!(why);
        }
    }
    Ok(finish(out, &rows, started))
}

/// Writes one set line for a tag of `group` named `name` into local edit
/// file `file`, or says why not.
fn keep_line(
    roots: &::workspace::project::Roots,
    file: &str,
    project: Option<&::workspace::project::ProjectFile>,
    group: Option<&str>,
    name: Option<&str>,
    path: Option<&str>,
    value: &Value,
) -> Result<::workspace::edits::Written, String> {
    let group = group.ok_or("the game gave no group for the tag")?;
    let name = name.ok_or("the tag has no name in the map's name table: an edit line names its tag")?;
    let path = path.ok_or("a raw path (+offset:type) has no edit line: name the field")?;
    let tag = format!("{group}:{name}");
    let was = match project {
        None => None,
        Some(f) => {
            let key = ::workspace::edits::parse_key(&tag)?;
            Some(::workspace::project::was_of(roots, f, &key).map_err(|e| e.to_string())?)
        }
    };
    ::workspace::edits::set_line(&roots.workspace(), file, &tag, path, value, was)
}

fn keep(app: &App, p: &P) -> Reply {
    let id = p.opt_u64("id")?;
    if id.is_none() && !p.bool("all")? {
        return Err(err(code::INVALID_PARAMS, "name the journal entry (id) or keep them all (all: true)"));
    }
    let file = p.str("file")?.to_owned();
    let roots = app.project_roots();
    let project = match p.opt_str("project")? {
        None => None,
        Some(which) => {
            Some(::workspace::project::load(&roots, which).map_err(|e| err(code::INVALID_PARAMS, e.to_string()))?)
        }
    };
    let mut g = Game::open(app)?;
    g.need(hot::EDIT_CHANGES)?;
    let journal = g.call(hot::EDIT_CHANGES, json!({})).map_err(failed)?;
    let mut rows = Vec::new();
    let mut path_out: Option<String> = None;
    let mut kept = 0;
    for entry in journal["changes"].as_array().into_iter().flatten() {
        // A batch is `{id, label, fields}`; a single set is a field.
        let fields: Vec<Value> = match entry["fields"].as_array() {
            Some(f) => f.clone(),
            None => vec![entry.clone()],
        };
        for f in fields {
            let fid = f["id"].as_u64().or(entry["id"].as_u64());
            if id.is_some_and(|want| fid != Some(want)) {
                continue;
            }
            let group = f["group"].as_str();
            let name = f["name"].as_str();
            let path = f["path"].as_str().unwrap_or_default();
            let value = f.get("new").cloned().unwrap_or(Value::Null);
            let file_path = group
                .and_then(tags::defs::parse_fourcc)
                .map(|g| plan::plan(g, path))
                .and_then(|p| p.file_path);
            let mut row = json!({
                "id": fid, "tag": f["tag"], "group": group, "name": name, "path": path,
                "value": value, "file_path": file_path,
            });
            let skip = if f["stale"] == true {
                Some("made on another map".to_owned())
            } else if f["live"] == false {
                Some("the game no longer holds the edit".to_owned())
            } else {
                None
            };
            let line = match skip {
                Some(why) => Err(why),
                None => keep_line(&roots, &file, project.as_ref(), group, name, file_path.as_deref(), &value),
            };
            match line {
                Ok(w) => {
                    kept += 1;
                    row["state"] = json!("kept");
                    row["line"] = json!(w.line);
                    path_out = Some(w.path);
                }
                Err(why) => {
                    row["state"] = json!("skipped");
                    row["why"] = json!(why);
                }
            }
            rows.push(row);
        }
    }
    if let Some(want) = id
        && rows.is_empty()
    {
        return Err(err(code::INVALID_PARAMS, format!("the game's journal has no entry {want}")));
    }
    Ok(json!({"rows": rows, "file": path_out, "kept": kept}))
}
