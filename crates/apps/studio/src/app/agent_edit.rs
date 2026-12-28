//! Agent requests (docs/apps/studio/assistant.md, "Agent requests"): an
//! "Ask Agent" request the owner sends to the assistant, held by Studio so its
//! edits can be reviewed, grouped and rolled back, not only described in a
//! prompt.
//!
//! - **Bound.** A request is captured with its subject (a tag, or a squad
//!   of the open scenario), map, package and scope, and the tag
//!   document's step clock when it was sent ([`Request::mark`]).
//! - **Gated.** While a request is open, each of the assistant's calls passes
//!   [`App::agent_gate`] first (`api::Api::take`): an edit, a save or a
//!   `review.add` is refused (`REFUSED`, `data.why` `agent_request`) once
//!   the owner has another map or package open (stale), when it reaches
//!   outside the subject, or when it saves (the owner's). [`App::agent_attribute`]
//!   then records the steps the call made; a call that changed another tag
//!   is undone ([`TagDoc::rollback`]) and refused.
//! - **Compared.** The tag's fields when sent ([`tag_api::read_tag`]) are
//!   compared with its fields now, field by field ([`changes`]).
//! - **Grouped.** When the assistant puts it up with `review.add`, its steps
//!   become one undo step ([`TagDoc::squash`]) if nothing of the owner's
//!   sits between them.
//! - **Rolled back.** The owner's Roll back undoes exactly the assistant's
//!   steps of the tag, refused while an edit of the owner's to the same tag
//!   is newer than them; a linked pending review is then discarded with
//!   the owner's comment. Nothing here accepts a review: Accept stays the
//!   owner's, in History.
//!
//! A squad's edits are steps of the map's own undo (`encounters.edit`):
//! they are gated and listed, but neither grouped nor rolled back here.
//! A squad is its index and name: the assistant's own rename carries the request
//! to the new name, and the assistant may not remove the squad, as the next one
//! would take its index.
//!
//! [`TagDoc::rollback`]: super::tag_doc::TagDoc::rollback
//! [`TagDoc::squash`]: super::tag_doc::TagDoc::squash

use std::cell::RefCell;
use std::sync::atomic::Ordering;

use agent_proto::{Response, RpcError};
use map::TagId;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::assistant::requests::{EditContext, squad_edit_message, tag_edit_message};
use super::review::State as Verdict;
use super::{App, tag_api};

/// Rows the comparison keeps at most.
pub const MAX_CHANGES: usize = 64;

/// What a request is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    /// A tag of the open map, `<group>:<path>`.
    Tag(String),
    /// A squad of the open scenario; `scenario` is its `<group>:<path>`.
    Squad { scenario: String, index: usize, name: String },
}

impl Subject {
    /// The same subject: a squad by its scenario and index.
    pub fn same(&self, other: &Subject) -> bool {
        match (self, other) {
            (Subject::Squad { scenario: a, index: i, .. }, Subject::Squad { scenario: b, index: j, .. }) => {
                a == b && i == j
            }
            (a, b) => a == b,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Subject::Tag(key) => key.clone(),
            Subject::Squad { name, index, .. } => format!("Squad {name} (#{index})"),
        }
    }
}

/// A subject and where it is: captured when the owner opens the box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskScope {
    pub subject: Subject,
    pub context: EditContext,
}

/// What Send gives: the scope and the owner's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub scope: AskScope,
    pub request: String,
}

/// Where a request stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Sent: the assistant stages its edits.
    Working,
    /// The assistant put it up with `review.add`.
    Proposed,
    /// The owner rolled the assistant's edits back.
    RolledBack,
    /// Ended by the owner or by a newer request: its edits stay as they are.
    Ended,
}

impl Phase {
    /// Whether the assistant's calls are still bound by it.
    pub fn open(self) -> bool {
        matches!(self, Phase::Working | Phase::Proposed)
    }

    pub fn label(self) -> &'static str {
        match self {
            Phase::Working => "Working",
            Phase::Proposed => "Proposed",
            Phase::RolledBack => "Rolled back",
            Phase::Ended => "Ended",
        }
    }
}

/// One field that differs: its path from the tag's root and both values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub original: String,
    pub proposed: String,
}

/// The tag's newest and next-redo step numbers: the comparison is cached
/// until either moves.
type Key = (Option<u64>, Option<u64>);

/// One request.
#[derive(Debug)]
pub struct Request {
    pub id: u64,
    pub scope: AskScope,
    pub request: String,
    /// The step clock when it was sent: steps numbered past it are newer.
    pub mark: u64,
    /// The subject tag (a tag subject only).
    tag: Option<TagId>,
    /// The tag's fields when it was sent (`tag.read`'s `fields`).
    original: Option<Value>,
    /// The tag document's steps the assistant made for it.
    chat_steps: Vec<u64>,
    /// The assistant's edit calls, one line each, oldest first.
    pub calls: Vec<String>,
    check: Option<String>,
    /// What Studio refused the assistant, newest last.
    pub refused: Vec<String>,
    /// The review the assistant put it up as.
    pub review: Option<u64>,
    pub phase: Phase,
    /// Its steps are one undo step.
    pub grouped: bool,
    /// The last outcome worth showing (a partial rollback, steps not grouped).
    pub note: Option<String>,
    cache: RefCell<Option<(Key, Vec<Change>, usize)>>,
}

/// Every request of this window, oldest first.
#[derive(Debug, Default)]
pub struct Requests {
    list: Vec<Request>,
    next: u64,
}

impl Requests {
    /// The request binding the assistant now: the newest open one.
    pub fn open(&self) -> Option<&Request> {
        self.list.iter().rev().find(|r| r.phase.open())
    }

    pub fn get(&self, id: u64) -> Option<&Request> {
        self.list.iter().find(|r| r.id == id)
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut Request> {
        self.list.iter_mut().find(|r| r.id == id)
    }

    /// The newest request about `subject`: a squad by its scenario and
    /// index, so a rename does not lose it.
    pub fn latest_for(&self, subject: &Subject) -> Option<&Request> {
        self.list.iter().rev().find(|r| r.scope.subject.same(subject))
    }
}

/// The window's buttons for a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentAction {
    /// Send a new request (the box's Send).
    Ask(Box<Ask>),
    /// Undo the assistant's steps of the request.
    RollBack(u64),
    /// Make the assistant's steps one undo step.
    Group(u64),
    /// Stop binding the assistant; the edits stay.
    End(u64),
}

/// What the box shows of a request.
#[derive(Clone, Debug, PartialEq)]
pub struct RequestView {
    pub id: u64,
    pub phase: Phase,
    pub request: String,
    pub review: Option<(u64, Verdict)>,
    pub changes: Vec<Change>,
    /// Changes past [`MAX_CHANGES`].
    pub more: usize,
    pub calls: usize,
    /// Warnings and outcomes, one line each.
    pub notes: Vec<String>,
    /// Why Roll back is off.
    pub roll_back: Result<(), String>,
    /// Why "One undo step" is off.
    pub group: Result<(), String>,
}

/// Why a request made for `asked` no longer fits what Studio has open.
pub fn stale_reason(asked: &EditContext, map: Option<&str>, package: Option<&str>) -> Option<String> {
    if map != Some(asked.map.as_str()) {
        return Some(format!(
            "ick has {} open now; the request is about map {}",
            map.map_or_else(|| "no map".to_owned(), |m| format!("map {m}")),
            asked.map
        ));
    }
    if package != asked.package.as_deref() {
        let name = |p: Option<&str>| p.map_or_else(|| "no package".to_owned(), |p| format!("package {p}"));
        return Some(format!(
            "ick edits {} now; the request is for {}",
            name(package),
            name(asked.package.as_deref())
        ));
    }
    None
}

/// While a request is open, grant only inspection needed by this workflow.
/// A newly registered method must not give a scoped assistant a new write path.
pub(crate) fn inspection(method: &str) -> bool {
    matches!(method,
        m::STATUS | m::METHODS | m::LOG | m::SHELL_TABS | m::SHELL_STATE | m::SHELL_FRONT
        | m::PROJECT_READ | m::PACKAGE_LIST | m::PACKAGE_READ | m::PACKAGE_DIFF | m::PACKAGE_STACK
        | m::PACKAGE_SHARE_CHECK | m::PACKAGE_SHARED
        | m::CHANGE_LIST | m::CHANGE_READ | m::CHANGE_DURING_PLAY
        | m::PATCHES_LIST | m::DOC_LIST | m::DOC_DIFF | m::TAG_READ | m::TAG_DATA
        | m::TAG_STEER_READ | m::TAG_FIND | m::TAG_LIST | m::TAG_SEARCH | m::TAG_CHOICES | m::TAG_NAMES
        | m::TAG_BYTES | m::TAG_ELEMENTS | m::TAG_TREE | m::TAG_REFS | m::TAG_KINDS | m::TAG_UNITS
        | m::TAG_USES | m::STRING_ID_LIST | m::STRING_ID_USES | m::TAG_REFERENCE | m::TAG_RESOURCES | m::TAG_COLOURS | m::TAG_TABLE
        | m::TAG_CHANGES | m::TAG_OWNERS | m::TAG_CHECKPOINT_LIST | m::TAG_LEVEL_READ | m::TAG_LEVEL_LIST | m::TAG_LEVEL_REACH | m::GLOBALS_AREAS | m::GLOBALS_READ | m::LIMITS_LIST | m::TAG_OWN_READ | m::TAG_OWN_LIST
        | m::ANIM_GRAPH | m::ANIM_GRAPH_FIND | m::ANIM_GRAPH_CLIP | m::ANIM_MOUTH_AUTO | m::RIG_READ
        | m::MODEL_ATTACHMENTS | m::MODEL_DAMAGE_READ | m::MODEL_LOOK_USERS | m::MODEL_BUMPS_READ | m::MODEL_WRAP_READ | m::MODEL_VIEW | m::MODEL_NEEDS | m::MODEL_FILE_READ | m::MODEL_BUILD_PARTS | m::FUNCTION_READ | m::FUNCTION_SAMPLE | m::FX_READ | m::SHADER_READ | m::SOUND_READ | m::MIX_READ
        | m::EFFECT_TIMELINE | m::EFFECT_ITEM | m::EFFECT_FIT | m::EFFECT_KINDS | m::EFFECT_COPY | m::SHADER_VIEW
        | m::SCENARIO_LIST | m::SCENARIO_BLOCKS | m::SCENARIO_GET | m::CHECK_RUN
        | m::SCRIPT_TEXT | m::SCRIPT_AT | m::RULES_GET | m::RULES_AT | m::RULES_STEPS
        | m::ENCOUNTERS_LIST | m::ENCOUNTERS_CHECK | m::ENCOUNTERS_SELECT
        | m::EVENTS_LIST | m::EVENTS_SELECT
        | m::CREATURE_LIST | m::CREATURE_KINDS | m::CREATURE_SELECT
        | m::REVIEW_GET | m::REVIEW_LIST | m::REVIEW_WAIT
        | m::COPY_START | m::COPY_READ | m::NOTES_READ)
}

/// The draft operations that can be attributed to a request.
fn is_edit(method: &str) -> bool {
    matches!(
        method,
        m::TAG_SET
            | m::TAG_STEER_SET
            | m::TAG_RESET
            | m::TAG_BLOCK_ADD
            | m::TAG_BLOCK_REMOVE
            | m::TAG_BLOCK_DUPLICATE
            | m::TAG_BLOCK_INSERT
            | m::TAG_BLOCK_CLEAR
            | m::TAG_BLOCK_MOVE
            | m::TAG_CHECKPOINT_ADD
            | m::TAG_CHECKPOINT_RESTORE
            | m::TAG_LEVEL_CLEAR
            | m::ENCOUNTERS_EDIT
    ) || is_document_edit(method)
}

/// The edits of a tag as a document: an animation graph's, a model's
/// bones, markers and damage, an effect's and a shader's.
fn is_document_edit(method: &str) -> bool {
    matches!(
        method,
        m::ANIM_GRAPH_EDIT | m::RIG_BONES | m::RIG_MARKERS | m::MODEL_DAMAGE_SET | m::MODEL_LOOK_OWN_HEALTH | m::MODEL_START | m::MODEL_FILE_TAKE | m::MODEL_BUILD | m::EFFECT_EDIT | m::EFFECT_PASTE | m::EFFECT_START
            | m::SHADER_EDIT
    )
}

/// The methods that write the map or package to disk: the owner's while a
/// request waits for review.
fn is_save(method: &str) -> bool {
    matches!(method, m::DOC_SAVE | m::DOC_SAVE_AS | m::TAG_SAVE | m::TAG_COPY_CHANGES | m::TAG_LEVEL_MOVE)
}

/// Whether a call stays inside `subject`; why not. A tag named by an id is
/// checked after the call, by the steps it made ([`App::agent_attribute`]).
pub fn in_scope(subject: &Subject, method: &str, params: &Value) -> Result<(), String> {
    match subject {
        Subject::Tag(key) => {
            if method == m::REVIEW_ADD {
                return match params["target"]["tag"].as_str() {
                    Some(t) if t == key => Ok(()),
                    _ => Err(format!("review.add's target is {{\"tag\":{}}} for this request", json!(key))),
                };
            }
            if !method.starts_with("tag.") && !is_document_edit(method) {
                return Err(format!("{method} is outside this request: it is about the tag {key}"));
            }
            match params["tag"].as_str() {
                Some(t) if t.contains(':') && t != key => {
                    Err(format!("{t} is outside this request: it is about {key}"))
                }
                _ => Ok(()),
            }
        }
        Subject::Squad { scenario, index, .. } => {
            let index = *index as u64;
            if method == m::REVIEW_ADD {
                return match params["target"]["tag"].as_str() {
                    Some(t) if t == scenario => Ok(()),
                    _ => Err(format!("review.add's target is {{\"tag\":{}}} for this request", json!(scenario))),
                };
            }
            let outside = || format!("{method} is outside this request: it is about squad #{index} (encounters.edit on it)");
            if method != m::ENCOUNTERS_EDIT {
                return Err(outside());
            }
            let t = &params["target"];
            if params["op"] == "remove" && t["kind"] == "squad" && t["index"].as_u64() == Some(index) {
                return Err(format!(
                    "removing squad #{index} is outside this request: another squad would take its number. The owner removes it in Encounters"
                ));
            }
            let squad = match t["kind"].as_str() {
                Some("squad") => t["index"].as_u64(),
                Some("start") => t["squad"].as_u64(),
                _ => None,
            };
            let ok = match params["op"].as_str() {
                Some("set") => squad == Some(index),
                Some("remove") => t["kind"] == "start" && squad == Some(index),
                Some("add") => params["kind"] == "start" && params["squad"].as_u64() == Some(index),
                _ => false,
            };
            if ok { Ok(()) } else { Err(outside()) }
        }
    }
}

/// How many of the assistant's steps (`ours`) a rollback of `tag` undoes, or
/// why it may not: an edit of the owner's to the tag newer than the
/// assistant's oldest. `steps` is the undo stack, oldest first.
pub fn rollback_plan(steps: &[(Option<TagId>, u64)], ours: &[u64], tag: TagId) -> Result<usize, String> {
    let live: Vec<u64> = steps.iter().map(|s| s.1).filter(|s| ours.contains(s)).collect();
    let Some(&oldest) = live.iter().min() else {
        return Err("nothing of the assistant's is left to roll back".to_owned());
    };
    if steps
        .iter()
        .any(|&(t, s)| (t == Some(tag) || t.is_none()) && s > oldest && !ours.contains(&s))
    {
        return Err("you edited this tag after the assistant did: undo your edit first, or keep both".to_owned());
    }
    Ok(live.len())
}

/// Where the assistant's steps start in the undo stack, to make them one step
/// ([`TagDoc::squash`](super::tag_doc::TagDoc::squash)); `None` when they
/// already are; why not when another step sits between them.
pub fn group_plan(steps: &[(Option<TagId>, u64)], ours: &[u64]) -> Result<Option<usize>, String> {
    let Some(first) = steps.iter().position(|s| ours.contains(&s.1)) else {
        return Err("nothing of the assistant's is left to group".to_owned());
    };
    if steps[first..].iter().any(|s| !ours.contains(&s.1)) {
        return Err("an edit of yours sits between the assistant's: they stay separate undo steps".to_owned());
    }
    Ok((steps.len() - first > 1).then_some(first))
}

/// The fields that differ between `original` and `proposed` (`tag.read`'s
/// `fields`), at most [`MAX_CHANGES`], and how many more.
pub fn changes(original: &Value, proposed: &Value) -> (Vec<Change>, usize) {
    let mut out = Vec::new();
    walk("", original, proposed, &mut out);
    let more = out.len().saturating_sub(MAX_CHANGES);
    out.truncate(MAX_CHANGES);
    (out, more)
}

fn walk(path: &str, a: &Value, b: &Value, out: &mut Vec<Change>) {
    if a == b {
        return;
    }
    let join = |k: &str| if path.is_empty() { k.to_owned() } else { format!("{path}.{k}") };
    let nested = |v: &[Value]| v.iter().any(|x| x.is_object() || x.is_array());
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for (k, va) in x {
                walk(&join(k), va, y.get(k).unwrap_or(&Value::Null), out);
            }
            for (k, vb) in y.iter().filter(|(k, _)| !x.contains_key(*k)) {
                walk(&join(k), &Value::Null, vb, out);
            }
        }
        (Value::Array(x), Value::Array(y)) if nested(x) || nested(y) => {
            if x.len() != y.len() {
                out.push(Change {
                    path: path.to_owned(),
                    original: format!("{} elements", x.len()),
                    proposed: format!("{} elements", y.len()),
                });
            }
            for (i, (va, vb)) in x.iter().zip(y).enumerate() {
                walk(&format!("{path}[{i}]"), va, vb, out);
            }
        }
        _ => out.push(Change { path: path.to_owned(), original: short(a), proposed: short(b) }),
    }
}

/// A value on one short line: strings bare, the rest as JSON.
fn short(v: &Value) -> String {
    let text = match v {
        Value::Null => "none".to_owned(),
        Value::String(s) => s.clone(),
        v => v.to_string(),
    };
    if text.chars().count() > 48 {
        format!("{}…", text.chars().take(47).collect::<String>())
    } else {
        text
    }
}

/// One line for an edit call of the assistant's: its method and what it named.
fn call_line(method: &str, params: &Value) -> String {
    let path = params["path"].as_str().or(params["op"].as_str()).unwrap_or("");
    match &params["value"] {
        Value::Null => format!("{method} {path}").trim_end().to_owned(),
        v => format!("{method} {path} = {}", short(v)),
    }
}

/// The assistant's refusal for request `id`: `REFUSED`, `data: {why:
/// "agent_request", request, reason}`.
fn refusal(id: u64, reason: &str, message: String) -> RpcError {
    RpcError {
        code: code::REFUSED,
        message: format!("Agent request #{id}: {message}"),
        data: Some(json!({"why": "agent_request", "request": id, "reason": reason})),
    }
}

/// The assistant's call as it started: the request it is bound by and the step
/// clock.
#[derive(Clone, Copy, Debug)]
pub struct Watch {
    request: u64,
    clock: u64,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// A window button of a request.
    pub fn agent_action(&mut self, action: AgentAction) {
        let done = match action {
            AgentAction::Ask(ask) => self.agent_ask(*ask).map(|id| format!("Agent request #{id} is with the assistant")),
            AgentAction::RollBack(id) => self.agent_roll_back(id),
            AgentAction::Group(id) => self.agent_group(id),
            AgentAction::End(id) => self.agent_end(id),
        };
        match done {
            Ok(line) => self.info(line),
            Err(why) => self.error(why),
        }
    }

    /// Why `scope` no longer fits what is open, or its subject tag.
    fn agent_fresh(&self, scope: &AskScope, tag: Option<TagId>) -> Result<(), String> {
        if let Some(why) = stale_reason(&scope.context, self.loaded_map(), self.opened_package.as_deref()) {
            return Err(why);
        }
        if let (Subject::Tag(key), Some(id)) = (&scope.subject, tag)
            && tag_api::find_tag(&self.tags, key) != Some(id)
        {
            return Err(format!("{key} is no longer the tag the request was made on"));
        }
        if let Subject::Squad { index, name, .. } = &scope.subject
            && self.session.encounters().and_then(|s| s.now.squads.get(*index)).is_none_or(|s| s.name() != *name)
        {
            return Err(format!("Squad #{index} is no longer {name}"));
        }
        if let Some(id) = tag
            && let Some(current) = self.edit_context(self.tab_scope(super::Doc::Tag(id)))
            && current.scope != scope.context.scope
        {
            return Err("The tag's edit scope changed".into());
        }
        Ok(())
    }

    /// Sends `ask` to the assistant as a new request, ending the open one. Its id.
    pub fn agent_ask(&mut self, ask: Ask) -> Result<u64, String> {
        let request = ask.request.trim().to_owned();
        if request.is_empty() {
            return Err("describe the change first".to_owned());
        }
        if let Some(why) = stale_reason(&ask.scope.context, self.loaded_map(), self.opened_package.as_deref()) {
            return Err(format!("not sent: {why}. Open the box again on what is open"));
        }
        let (tag, original) = match &ask.scope.subject {
            Subject::Tag(key) => {
                self.sync_tags();
                let id = tag_api::find_tag(&self.tags, key)
                    .ok_or_else(|| format!("not sent: {key} is not in the open map"))?;
                if self.tags.tag(id).is_none_or(|t| t.access != super::tag_doc::Access::Edit) {
                    return Err(format!("not sent: {key} cannot be edited"));
                }
                let mut read = tag_api::read_tag(&self.tags, id)?;
                (Some(id), Some(read["fields"].take()))
            }
            Subject::Squad { .. } => (None, None),
        };
        let id = self.agent_edits.next + 1;
        let message = match &ask.scope.subject {
            Subject::Tag(key) => tag_edit_message(&ask.scope.context, key, id, &request),
            Subject::Squad { scenario, index, name } => {
                squad_edit_message(&ask.scope.context, scenario, *index, name, id, &request)
            }
        };
        self.ask_assistant(message).map_err(|why| format!("not sent: {why}"))?;
        self.agent_edits.next = id;
        if let Some(open) = self.agent_edits.list.iter_mut().rev().find(|r| r.phase.open()) {
            open.phase = Phase::Ended;
            open.note = Some(format!("ended by request #{id}; its edits stay"));
        }
        self.agent_edits.list.push(Request {
            id,
            scope: ask.scope,
            request,
            mark: self.tags.step_clock().load(Ordering::Relaxed),
            tag,
            original,
            chat_steps: Vec::new(),
            calls: Vec::new(),
            check: None,
            refused: Vec::new(),
            review: None,
            phase: Phase::Working,
            grouped: false,
            note: None,
            cache: RefCell::new(None),
        });
        Ok(id)
    }

    /// The assistant's call `method` before it runs: refused while an open
    /// request does not allow it (stale, outside the subject, a save, a
    /// review with nothing staged).
    pub fn agent_gate(&mut self, method: &str, params: &Value) -> Result<(), RpcError> {
        let review = method == m::REVIEW_ADD;
        if inspection(method) {
            return Ok(());
        }
        let Some(req) = self.agent_edits.open() else {
            return Ok(());
        };
        let id = req.id;
        let refused = if is_save(method) {
            Some(("save", format!("{method} is the owner's while the request waits for their review")))
        } else if req.phase == Phase::Proposed {
            Some(("scope", "This proposal is with the owner for review".to_owned()))
        } else if !is_edit(method) && !review {
            Some(("scope", format!("{method} is outside the draft request")))
        } else if let Err(why) = self.agent_fresh(&req.scope, req.tag) {
            Some(("stale", format!("{why}. Stop and tell the owner")))
        } else if let Err(why) = in_scope(&req.scope.subject, method, params) {
            Some(("scope", why))
        } else if is_edit(method) && req.tag.is_some()
            && (self.browsing().is_some() || tag_api::lookup(&self.tags, &params["tag"]).ok() != req.tag)
        {
            Some(("scope", "The selected tag is outside the request".to_owned()))
        } else if review && (req.calls.is_empty() || req.tag.is_some() &&
            !self.tags.undo_steps().iter().any(|(_, serial)| req.chat_steps.contains(serial))) {
            Some(("empty", "nothing is staged for it yet".to_owned()))
        } else {
            None
        };
        let Some((reason, message)) = refused else {
            return Ok(());
        };
        if let Some(req) = self.agent_edits.get_mut(id) {
            req.refused.push(format!("{method}: {message}"));
        }
        Err(refusal(id, reason, message))
    }

    /// Before a call of the assistant's runs (after [`Self::agent_gate`]).
    pub fn agent_watch(&self) -> Option<Watch> {
        let req = self.agent_edits.open()?;
        Some(Watch { request: req.id, clock: self.tags.step_clock().load(Ordering::Relaxed) })
    }

    /// After a call of the assistant's ran: its steps go to the request, a call that
    /// changed another tag is undone and refused, and a `review.add`
    /// links the review and groups the steps.
    pub fn agent_attribute(&mut self, w: Watch, method: &str, params: &Value, reply: &mut Option<Response>) {
        let ok = reply.as_ref().is_none_or(|r| r.error.is_none());
        let steps = self.tags.undo_steps();
        let new: Vec<(Option<TagId>, u64)> = steps.iter().copied().filter(|s| s.1 > w.clock).collect();
        let Some(req) = self.agent_edits.get(w.request) else {
            return;
        };
        let tag = req.tag;
        // A squad's edits are the map's own steps: only the gate bounds them.
        if tag.is_some() && new.iter().any(|s| s.0.is_none() || s.0 != tag) {
            // The call's steps are the newest: take exactly them back.
            self.tags.rollback(steps.len() - new.len());
            self.push_tag_patches();
            let message = format!("{method} changed a tag outside the request; ick undid it");
            if let Some(req) = self.agent_edits.get_mut(w.request) {
                req.refused.push(message.clone());
            }
            let e = refusal(w.request, "scope", message);
            *reply = reply.as_ref().map(|r| Response::err(r.id.clone(), e));
            return;
        }
        if !ok {
            return;
        }
        let renamed = self.renamed_squad(&req.scope.subject, method, params);
        let Some(req) = self.agent_edits.get_mut(w.request) else {
            return;
        };
        // The gate matched the old name just before this call, so the new
        // one is the assistant's doing; a later rename is the owner's.
        if let Some(new_name) = renamed
            && let Subject::Squad { name, .. } = &mut req.scope.subject
        {
            *name = new_name;
        }
        if matches!(method, m::CHECK_RUN | m::ENCOUNTERS_CHECK)
            && let Some(result) = reply.as_ref().and_then(|r| r.result.as_ref())
            && let Some(errors) = result["counts"]["error"].as_u64()
            && let Some(warnings) = result["counts"]["warning"].as_u64()
        {
            let skipped = result["skipped"].as_array().map_or(0, Vec::len);
            req.check = Some(format!("{method} · {errors} errors · {warnings} warnings · {skipped} skipped"));
        }
        if is_edit(method) && (tag.is_none() || !new.is_empty()) {
            req.check = None;
            req.chat_steps.extend(new.iter().map(|s| s.1));
            req.calls.push(call_line(method, params));
            req.grouped = false;
        }
        if method == m::REVIEW_ADD
            && let Some(review) = reply.as_ref().and_then(|r| r.result.as_ref()).and_then(|v| v["id"].as_u64())
        {
            req.review = Some(review);
            req.phase = Phase::Proposed;
            if req.tag.is_some() {
                let line = self.agent_group(w.request).unwrap_or_else(|why| why);
                if let Some(req) = self.agent_edits.get_mut(w.request) {
                    req.note = Some(line);
                }
            }
        }
    }

    /// The requested squad's name after a call of the assistant's that set it.
    fn renamed_squad(&self, subject: &Subject, method: &str, params: &Value) -> Option<String> {
        let Subject::Squad { index, .. } = subject else {
            return None;
        };
        let renames = method == m::ENCOUNTERS_EDIT
            && params["op"] == "set"
            && params["target"]["kind"] == "squad"
            && !params["fields"]["name"].is_null();
        if !renames {
            return None;
        }
        Some(self.session.encounters()?.now.squads.get(*index)?.name())
    }

    /// Makes the assistant's steps of request `id` one undo step.
    pub fn agent_group(&mut self, id: u64) -> Result<String, String> {
        let req = self.agent_edits.get(id).ok_or_else(|| format!("no agent request #{id}"))?;
        if req.tag.is_none() {
            return Err("a squad's edits are steps of the map's own undo: ick does not group them".to_owned());
        }
        self.agent_fresh(&req.scope, req.tag)?;
        let label = format!("Agent #{id}: {}", short(&Value::String(req.request.clone())));
        let tag = req.tag;
        match group_plan(&self.tags.undo_steps(), &req.chat_steps)? {
            Some(first) => {
                self.tags.squash(first, label);
                let serial = tag.and_then(|t| self.tags.step_serial(t));
                let req = self.agent_edits.get_mut(id).expect("found above");
                req.chat_steps = serial.into_iter().collect();
                req.grouped = true;
                Ok(format!("Agent request #{id}'s edits are one undo step"))
            }
            None => {
                self.agent_edits.get_mut(id).expect("found above").grouped = true;
                Ok(format!("Agent request #{id}'s edit is one undo step"))
            }
        }
    }

    /// The owner's Roll back: undoes the assistant's steps of request `id`,
    /// newest first, and discards its pending review with the owner's
    /// comment. Never accepts anything.
    pub fn agent_roll_back(&mut self, id: u64) -> Result<String, String> {
        let req = self.agent_edits.get(id).ok_or_else(|| format!("no agent request #{id}"))?;
        if !req.phase.open() {
            return Err(format!("agent request #{id} is {}", req.phase.label().to_lowercase()));
        }
        let Some(tag) = req.tag else {
            return Err("a squad's edits are steps of the map's own undo: undo them in Encounters".to_owned());
        };
        self.agent_fresh(&req.scope, req.tag).map_err(|why| format!("not rolled back: {why}"))?;
        let ours = req.chat_steps.clone();
        let review = req.review;
        let want = rollback_plan(&self.tags.undo_steps(), &ours, tag)?;
        let mut undone = 0;
        let mut stopped = None;
        while self.tags.step_serial(tag).is_some_and(|s| ours.contains(&s)) {
            let serial = self.tags.step_serial(tag).unwrap_or(0);
            if let Some(why) = self.carried_refusal(serial, true) {
                stopped = Some(why);
                break;
            }
            match self.tags.undo_tag(tag) {
                Ok(Some(_)) => {
                    self.carried_follow(serial, true);
                    undone += 1;
                }
                Ok(None) => break,
                Err(why) => {
                    stopped = Some(why);
                    break;
                }
            }
        }
        self.push_tag_patches();
        let req = self.agent_edits.get_mut(id).expect("found above");
        if undone < want {
            let line = format!(
                "rolled back {undone} of {want} of the assistant's edits: {}",
                stopped.unwrap_or_else(|| "the rest are not on top".to_owned())
            );
            req.note = Some(line.clone());
            return Err(line);
        }
        req.phase = Phase::RolledBack;
        req.note = None;
        let mut line = format!("rolled back agent request #{id} ({undone} undo steps)");
        if let Some(review) = review
            && self.reviews.get(review).is_some_and(|i| i.state == Verdict::Pending)
        {
            match self.review_resolve(review, Verdict::Discarded, Some("Rolled back in the window")) {
                Ok(_) => line.push_str(&format!("; review {review} is discarded")),
                Err(why) => line.push_str(&format!("; review {review} stays pending ({why})")),
            }
        }
        Ok(line)
    }

    /// The owner ends request `id`: the assistant is no longer bound by it and
    /// its edits stay as undo steps.
    pub fn agent_end(&mut self, id: u64) -> Result<String, String> {
        let req = self.agent_edits.get_mut(id).ok_or_else(|| format!("no agent request #{id}"))?;
        if !req.phase.open() {
            return Err(format!("agent request #{id} is {}", req.phase.label().to_lowercase()));
        }
        req.phase = Phase::Ended;
        Ok(format!("agent request #{id} ended; its edits stay"))
    }

    /// What the box shows of the newest request about `subject`.
    pub fn agent_view(&self, subject: &Subject) -> Option<RequestView> {
        let req = self.agent_edits.latest_for(subject)?;
        let mut notes = Vec::new();
        let fresh = self.agent_fresh(&req.scope, req.tag);
        if let Err(why) = &fresh
            && req.phase.open()
        {
            notes.push(format!("Stale: {why}"));
        }
        let steps = self.tags.undo_steps();
        let (changes, more) = match (req.tag, &req.original, &fresh) {
            (Some(tag), Some(original), Ok(())) => {
                let key = (self.tags.step_serial(tag), self.tags.redo_serial(tag));
                let mut cache = req.cache.borrow_mut();
                if cache.as_ref().is_none_or(|c| c.0 != key) {
                    let now = tag_api::read_tag(&self.tags, tag).map(|v| v["fields"].clone()).unwrap_or_default();
                    let (rows, more) = changes(original, &now);
                    *cache = Some((key, rows, more));
                }
                let c = cache.as_ref().expect("set above");
                (c.1.clone(), c.2)
            }
            _ => (Vec::new(), 0),
        };
        if let Some(tag) = req.tag
            && steps.iter().any(|&(t, s)| t == Some(tag) && s > req.mark && !req.chat_steps.contains(&s))
        {
            notes.push("You edited this tag since you asked: the comparison includes your edits".to_owned());
        }
        if req.tag.is_none() {
            notes.push("Squad edits are steps of the map's own undo: undo them in Encounters".to_owned());
        }
        if !req.calls.is_empty() {
            notes.push(req.check.clone().unwrap_or_else(|| "No check result since the last agent edit".into()));
        }
        if let Some(note) = &req.note {
            notes.push(note.clone());
        }
        for r in req.refused.iter().rev().take(3) {
            notes.push(format!("Refused: {r}"));
        }
        let closed = |phase: Phase| -> Result<(), String> { Err(format!("the request is {}", phase.label().to_lowercase())) };
        let (roll_back, group) = if !req.phase.open() {
            (closed(req.phase), closed(req.phase))
        } else if let Err(why) = &fresh {
            (Err(why.clone()), Err(why.clone()))
        } else if let Some(tag) = req.tag {
            let group = match group_plan(&steps, &req.chat_steps) {
                Ok(Some(_)) => Ok(()),
                Ok(None) => Err("it is one undo step".to_owned()),
                Err(why) => Err(why),
            };
            (rollback_plan(&steps, &req.chat_steps, tag).map(|_| ()), group)
        } else {
            let why = "squad edits are the map's own undo steps".to_owned();
            (Err(why.clone()), Err(why))
        };
        Some(RequestView {
            id: req.id,
            phase: req.phase,
            request: req.request.clone(),
            review: req.review.map(|r| (r, self.reviews.get(r).map_or(Verdict::Pending, |i| i.state))),
            changes,
            more,
            calls: req.calls.len(),
            notes,
            roll_back,
            group,
        })
    }
}

#[cfg(test)]
#[path = "agent_edit_tests.rs"]
mod tests;
