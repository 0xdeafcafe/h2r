//! The Scripts tool as the agent API's `script.*` ([`super::Provider`],
//! registered in [`super::seams`]): the open map's globals and scripts,
//! a definition's source with its links, following one, who uses a name,
//! the builtins and where their names come from, and the documentation
//! listing to name builtins from; `script.external` writes the working
//! copy VS Code and Zed edit and opens it, and `script.working` reads
//! back what a save there changed (`app::external`); `script.compile`
//! compiles source into the map's script tables and `script.undo` takes
//! it back (`app::script_edit`). Selection and following go through
//! `Action::Script`, the window's path. docs/apps/studio/rich-editors.md, "Scripts";
//! docs/apps/studio/external-editors.md, "Level scripts";
//! docs/apps/studio/agent-api/agent-api.md.

use std::path::PathBuf;
use std::time::Instant;

use agent_proto::RpcError;
use agent_proto::hs::{StepHow, SwapThreads};
use hs::{Item, NameFrom, Purpose};
use script_steps::Find;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::game_script::{commands, editor_params};
use super::params::{block_name, replace_text, text_byte};
use super::scenario::refused;
use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::app::script_edit::{Refusal, Report};
use crate::app::scripts::nav::code::{Language, Problem};
use crate::app::scripts::nav::{Draft, Key as DraftKey};
use crate::app::script_swap::{Went, When};
use crate::app::scripts::names::Names;
use crate::app::scripts::{Entry, Link, LinkKind, Loaded, Target};
use crate::app::{Action, ScriptAction};

/// The Scripts tool's provider.
#[derive(Default)]
pub struct Scripts;

const fn def(
    name: &'static str,
    summary: &'static str,
    params: &'static str,
    result: &'static str,
    example: &'static str,
) -> MethodDef {
    MethodDef {
        name,
        summary,
        params,
        result,
        example,
        planned: None,
    }
}

const METHODS: &[MethodDef] = &[
    def(
        m::SCRIPT_LIST,
        "The open map's scripts and globals, decompiled with the source's default.xbe: name, kind, type and the node slots each shows; `filter` keeps those whose name or source contains it (any case)",
        r#"{"filter?":"string"}"#,
        r#"{"map":"string","executable":"string","scripts":"[{name,kind,type,nodes}]","globals":"[{name,type,nodes}]","free_nodes":"integer","node_limit":"integer"}"#,
        "null",
    ),
    def(
        m::SCRIPT_SOURCE,
        "A script's (else a global's) source, shown from now on (default: the one shown), and every link in it: its byte span, kind (script, global, object, volume, tag), name, and where it goes now, or why it goes nowhere",
        r#"{"name?":"string"}"#,
        r#"{"name":"string","item":"script|global","kind":"string","type":"string","source":"string","links":"[{span:[start,end],kind,name,target,why?}]"}"#,
        r#"{"name":"main"}"#,
    ),
    def(
        m::SCRIPT_TEXT,
        "Read the live text in the Scripts tab for a definition (default: the one shown), with its draft state and language problems",
        r#"{"name?":"string"}"#,
        r#"{"name":"string","item":"script|global","text":"string","dirty":"boolean","conflict":"boolean","problems":"[{line,col,span:[start,end],severity,message}]"}"#,
        r#"{"name":"main"}"#,
    ),
    def(
        m::SCRIPT_REPLACE,
        "Replace a range in a Scripts tab draft in one undo step. start and end are zero-based UTF-8 byte offsets, end exclusive. was, if given, must be the current text in that range. The edit stays in the draft until compiled",
        r#"{"name?":"string","start":"integer","end":"integer","source":"string","was?":"string"}"#,
        r#"{"name":"string","item":"script|global","changed":"boolean","dirty":"boolean"}"#,
        r#"{"name":"main","start":0,"end":0,"source":"; Main script\n"}"#,
    ),
    def(
        m::SCRIPT_REPLACE_ALL,
        "Replace every place `find` stands in the level's scripts, as they are being written, in one undo step over all of them (script.undo takes it back). `case` makes capitals and small letters matter, `whole` leaves out longer names that have it in them, and comments. The edits stay in the drafts until compiled",
        r#"{"find":"string","with":"string","case?":"boolean","whole?":"boolean"}"#,
        r#"{"places":"integer","scripts":"integer"}"#,
        r#"{"find":"door","with":"gate","whole":true}"#,
    ),
    def(
        m::SCRIPT_RENAME,
        "Give a script or a global of the level another name, with every script that uses it, in one undo step over the level and the drafts (F2 on its name). Without `apply` nothing changes and the answer says how many uses change. REFUSED for a name another one has, one the game's scripts can not spell, or one too long",
        r#"{"name?":"string","to":"string","apply?":"boolean"}"#,
        r#"{"name":"string","item":"script|global","applied":"boolean","uses":"integer","scripts":"integer"}"#,
        r#"{"name":"helper","to":"open_the_door"}"#,
    ),
    def(
        m::SCRIPT_AT,
        "Language information at a place in the live draft (default: the definition shown). line and UTF-16 col count from one. source can supply a draft. jump opens the level definition at that place",
        r#"{"name?":"string","source?":"string","line":"integer","col":"integer","jump?":"boolean"}"#,
        r#"{"hover":"string (markdown)|null","signature":"string|null","map_name":"object|null","completions":"[{label,detail,map_name,text,cursor}]","fixes":"[{label,text,cursor}]","problems":"[{line,col,span:[start,end],severity,message}]"}"#,
        r#"{"name":"main","line":2,"col":3}"#,
    ),
    def(
        m::SCRIPT_FOLLOW,
        "Follow link `link` (script.source's index) of a definition (default: the one shown), as a click does: a script or global shows it, an object name selects its placement in Scene, a volume selects it, a tag opens it in Tags",
        r#"{"name?":"string","link":"integer"}"#,
        r#"{"kind":"string","name":"string","target":"object","tool":"string","log":"[string]"}"#,
        r#"{"name":"helper","link":0}"#,
    ),
    def(
        m::SCRIPT_USES,
        "The definitions that name a script, global, object name, trigger volume or tag (by the name the scripts spell, or a tag's id), with how many times",
        r#"{"kind":"script|global|object|volume|tag|recording","name":"string"}"#,
        r#"{"kind":"string","name":"string","uses":"[{name,item,count}]"}"#,
        r#"{"kind":"object","name":"door"}"#,
    ),
    def(
        m::SCRIPT_BUILTINS,
        "Every builtin of the executable: its name and where it comes from (map: a call in this map's scripts; disc: one in the scripts of another map of the disc or the Map Pack, `map`; host: ick adds it; halo1: Halo 1's builtin with the same types and place; doc: the script documentation listing, by matching return and parameter types; code: the engine's function behind it, which a script may spell another way), or #builtin:<index>. `group` is what a named one is for. `reading` says how far the other maps are read, or why they were not. `filter` matches the call form; `unnamed` keeps the unnamed",
        r#"{"filter?":"string","unnamed?":"boolean"}"#,
        r#"{"builtins":"[{index,name,label,from,map,group,returns,parameters,own_arguments,call,usage}]","named_by_map":"integer","named_by_disc":"integer","named_by_host":"integer","named_by_halo1":"integer","named_by_doc":"integer","named_by_code":"integer","reading":"string|null","unnamed":"integer","doc":"object|null"}"#,
        r#"{"filter":"select"}"#,
    ),
    def(
        m::SCRIPT_DOC,
        "Name builtins from a script documentation listing (the user's own hs_doc text, read now and never stored) too, or (null) without one; what it named",
        r#"{"path":"string|null"}"#,
        r#"{"path":"string|null","doc":"object|null","log":"[string]"}"#,
        r#"{"path":null}"#,
    ),
    def(
        m::SCRIPT_EXTERNAL,
        "Write every script and global of the open map to the working copy (<data root>/scripts/<map>/<map>.hsc, with the h2hs.json context h2 hs lsp checks it against; a copy holding edits is kept) and open it in VS Code (editor code), Zed (zed) or any editor (auto, the default) at definition name (default: the one shown). launch false only answers the file and the commands that would open it. REFUSED when launching and no such editor is found",
        r#"{"name?":"string","editor?":"code|zed|auto","launch?":"boolean"}"#,
        r#"{"path":"string","context":"string","line":"integer","editor":"code|zed|auto","commands":"[{program,args,line}]","launched":"boolean","working":"object (script.working's answer)"}"#,
        r#"{"name":"main","launch":false}"#,
    ),
    def(
        m::SCRIPT_WORKING,
        "The working copy, read and checked now: its file, whether it holds edits, which definitions differ from the map's (changed, added, removed), its problems against the context, and stale when the map's scripts changed under edits. The map is not written: script.compile does that. open false when no working copy is open",
        "{}",
        r#"{"open":"boolean","map?":"string","path?":"string","edited?":"boolean","changed?":"[string]","added?":"[string]","removed?":"[string]","problems?":"[{line,col,severity,message,code}]","stale?":"boolean","summary?":"string"}"#,
        "null",
    ),
    def(
        m::SCRIPT_COMPILE,
        "Compile source into the open map's script tables with the compiler (hs::compile): a definition of a name the map has replaces it, any other is added; only those definitions' nodes change. `source` is the text; `working: true` takes the working copy's changed and added definitions instead; `name` requires the source to define it. Without `apply` nothing changes and the answer says what would. With it the tables, the Scripts tab and the unsaved count follow, as one undo step (script.undo); a table that outgrows the map's (more nodes than free slots, a new string, a new script or global) needs Edit > Allow growing full blocks. Problems come back as `errors` (ok false), not as an error; a compile past the node limit has both counts in its text. REFUSED with no executable, with growth off, or with no working copy",
        r#"{"source?":"string","working?":"boolean","name?":"string","apply?":"boolean"}"#,
        r#"{"ok":"boolean","applied":"boolean","errors?":"[{line,column,span:[start,end],code,text}]","definitions?":"[{name,item}]","nodes?":"integer","freed?":"integer","reused?":"integer","grown?":"integer","new_strings?":"integer","grows?":"boolean","free_nodes?":"integer","depth?":"{undo,redo}"}"#,
        r#"{"source":"(script static void helper\n  (invented_select door))"}"#,
    ),
    def(
        m::SCRIPT_EVAL,
        "Evaluate one HaloScript expression in the paired game (the game's hs.eval): it is compiled against the loaded map's scripts and run at a tick boundary over a snapshot of the map's scripts and global cells, so control flow, arithmetic, comparison and reads of the map's globals run, and a builtin that needs the game's objects is refused by name. `type` names the result's type where the expression's own is not fixed (a begin, an if). Problems in the text come back as `errors` (ok false) with their line and column in the expression, as does the evaluator's refusal as `error`. REFUSED without a paired, running (not paused) game that lists hs.eval",
        r#"{"expression":"string","type?":"string (a type name: real, short, boolean ...)"}"#,
        r#"{"ok":"boolean","type?":"string","value?":"any (null for void)","bits?":"integer","errors?":"[{line,column,code,text}]","error?":"string"}"#,
        r#"{"expression":"(+ 1 2)"}"#,
    ),
    def(
        m::SCRIPT_SWAP,
        "Put a script into Studio's own running level without loading it (the game's hs.swap): `source` (default: the text being edited in the Scripts tab), compiled here first with the level's names. A thread inside a changed script starts again, or with `threads` finish ends its old text first (default: script.live's). Every other script goes on, and nothing is saved. Problems come back as `errors` (ok false). Answers once queued; script.live's `went` has the game's answer. REFUSED with no running test of this level. When the game refuses (a changed global's type, a new global, no free nodes), script.compile with apply and loading the level again is the way",
        r#"{"source?":"string","threads?":"start_again|finish","run_finished?":"boolean"}"#,
        r#"{"ok":"boolean","queued":"boolean","errors?":"[{line,column,span:[start,end],code,text}]"}"#,
        r#"{"source":"(script static void helper\n  (invented_select door))"}"#,
    ),
    def(
        m::SCRIPT_LIVE,
        "When a changed level script goes into the running level by itself, and how the last one went. `when`: asked (never by itself), on_save (compiling into the level puts it in too) or as_typed (what is typed goes in after a pause, once it compiles, without a save). `threads`: what a script that is running does with its new text. With no params it only answers",
        r#"{"when?":"asked|on_save|as_typed","threads?":"start_again|finish"}"#,
        r#"{"when":"string","threads":"string","waits":"boolean (what is typed does not compile yet)","went":"{state:idle|sending|done|refused,line?,result?:hs.swap's answer,why?}"}"#,
        r#"{"when":"as_typed"}"#,
    ),
    def(
        m::SCRIPT_RUN,
        "Run this script: the one being edited, or `name` (which is then shown), starts from its top in Studio's own running level as it is typed, whether or not it has finished. Nothing is saved. Answers once queued; script.live's `went` has the game's answer. REFUSED for a global, a text that does not compile, or with no running test of this level",
        r#"{"name?":"string"}"#,
        r#"{"queued":"boolean","script":"string"}"#,
        r#"{"name":"helper"}"#,
    ),
    def(
        m::SCRIPT_STOPS,
        "The stops in the script being edited, or `name` (which is then shown). `line` (from 1, within the script's own text) sets one there, or takes the one there off. The running game holds before the call that starts on that line, and with no game running they wait for one. REFUSED on a line no call starts on and in a global",
        r#"{"name?":"string","line?":"integer"}"#,
        r#"{"script":"string","lines":"[integer]","held":"[{script,within,line?}]","refused?":"string (why the game has not taken them)"}"#,
        "null",
    ),
    def(
        m::SCRIPT_STEP,
        "Let a script a stop holds go on: `how` on (to the next stop), over (hold at the next call of this script), in (at the very next call, inside the script it calls too) or out (where this script was called). REFUSED while none is held",
        r#"{"how":"on|over|in|out"}"#,
        r#"{"queued":"boolean"}"#,
        r#"{"how":"over"}"#,
    ),
    def(
        m::SCRIPT_UNDO,
        "Undo (or, with redo, redo) the last script.compile that was applied; changed is false when there is none",
        r#"{"redo?":"boolean"}"#,
        r#"{"changed":"boolean","free_nodes":"integer","depth":"{undo,redo}"}"#,
        "null",
    ),
];

impl Provider for Scripts {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if !METHODS.iter().any(|d| d.name == method) {
            return None;
        }
        Some(call(app, method, &P(params)))
    }
}

fn call(app: &mut App, method: &str, p: &P) -> Reply {
    app.sync_scripts();
    if method == m::SCRIPT_DOC {
        let path = p.opt_str("path")?.map(PathBuf::from);
        let log = app
            .perform(Action::Script(ScriptAction::SetDoc(path.clone())), false)
            .map_err(refused)?;
        let doc = app.scripts_loaded().ok().and_then(doc_json);
        return Ok(json!({
            "path": path.map(|p| p.display().to_string()),
            "doc": doc,
            "log": log,
        }));
    }
    if method == m::SCRIPT_WORKING {
        app.check_working_copy(Instant::now(), true);
        return Ok(working(app));
    }
    loaded(app)?;
    match method {
        m::SCRIPT_LIST => list(app, p.opt_str("filter")?.unwrap_or("")),
        m::SCRIPT_EXTERNAL => {
            let (only, editor, launch) = editor_params(p)?;
            let name = match p.opt_str("name")? {
                Some(n) => {
                    pick(app, Some(n))?;
                    Some(n)
                }
                None => None,
            };
            let (path, line, launches) = app
                .open_scripts_in_editor(name, only, false)
                .map_err(|why| err(code::FAILED, why))?;
            let cmds = commands(&launches);
            if launch {
                if launches.is_empty() {
                    return Err(err(code::REFUSED, crate::app::rules_edit::no_editor(only)));
                }
                if let Some(w) = &mut app.scripts.external {
                    w.launched = Some(crate::app::rules_edit::launch(launches));
                }
                app.info(format!("Opening {} at line {line}", path.display()));
            }
            let context = path.with_file_name(hs::ide::CONTEXT_FILE);
            Ok(json!({
                "path": path.display().to_string(),
                "context": context.display().to_string(),
                "line": line,
                "editor": editor,
                "commands": cmds,
                "launched": launch,
                "working": working(app),
            }))
        }
        m::SCRIPT_SOURCE => {
            let item = pick(app, p.opt_str("name")?)?;
            app.perform(Action::Script(ScriptAction::Select(item)), false)
                .map_err(refused)?;
            let l = loaded(app)?;
            let e = l.entry(item).expect("picked");
            Ok(json!({
                "name": e.source.name,
                "item": item_kind(item),
                "kind": e.kind,
                "type": e.type_name,
                "source": e.source.source,
                "links": e.links.iter().map(|k| link_json(app, l, k)).collect::<Vec<_>>(),
            }))
        }
        m::SCRIPT_TEXT | m::SCRIPT_REPLACE | m::SCRIPT_AT => code_text(app, method, p),
        m::SCRIPT_REPLACE_ALL => {
            let what = p.str("find")?;
            let edits = app.scripts_edits(what, Find { case: p.bool("case")?, whole: p.bool("whole")? }, p.str("with")?);
            let reach = edits.and_then(|edits| app.scripts_replace(edits, format!("replace {what}")));
            let reach = reach.map_err(|why| err(code::REFUSED, why))?;
            Ok(json!({ "places": reach.places, "scripts": reach.scripts }))
        }
        m::SCRIPT_RENAME => {
            let item = pick(app, p.opt_str("name")?)?;
            let (to, apply) = (p.str("to")?, p.bool("apply")?);
            let reach = if apply { app.rename_definition(item, to) } else { app.preview_definition_rename(item, to) };
            let reach = reach.map_err(|why| err(code::REFUSED, why))?;
            Ok(json!({ "name": to, "item": item_kind(item), "applied": apply, "uses": reach.places, "scripts": reach.scripts,
                "level": {"squads": reach.level.squads, "orders": reach.level.orders, "triggers": reach.level.triggers} }))
        }
        m::SCRIPT_FOLLOW => {
            let item = pick(app, p.opt_str("name")?)?;
            let index = p.usize("link")?;
            let (kind, name, target) = {
                let l = loaded(app)?;
                let e = l.entry(item).expect("picked");
                let k = e.links.get(index).ok_or_else(|| {
                    err(
                        code::INVALID_PARAMS,
                        format!("link: {} has {} links", e.source.name, e.links.len()),
                    )
                })?;
                let target = l
                    .resolve(k, app.session.scenario())
                    .map(|t| target_json(l, &t))
                    .map_err(|why| {
                        err(
                            code::REFUSED,
                            format!("{} {}: {why}", k.kind.name(), k.name),
                        )
                    })?;
                (k.kind.name(), k.name.clone(), target)
            };
            let log = app
                .perform(
                    Action::Script(ScriptAction::Follow { item, link: index }),
                    false,
                )
                .map_err(refused)?;
            Ok(json!({
                "kind": kind,
                "name": name,
                "target": target,
                "tool": super::tool_name(app.tool),
                "log": log,
            }))
        }
        m::SCRIPT_USES => {
            let kind = p.str("kind")?;
            let name = p.str("name")?;
            if kind == "recording" {
                let l = loaded(app)?;
                let rows = app.recordings_loaded().map_err(|why| err(code::REFUSED, why))?;
                let index = rows
                    .iter()
                    .position(|r| r.recorded.name.eq_ignore_ascii_case(name))
                    .ok_or_else(|| {
                        err(
                            code::INVALID_PARAMS,
                            format!("name: no recording {name:?} (recording.list lists them)"),
                        )
                    })?;
                let uses: Vec<Value> = l
                    .recording_uses(rows, index)
                    .into_iter()
                    .map(|(item, user, count)| {
                        json!({"name": user, "item": item_kind(item), "count": count})
                    })
                    .collect();
                return Ok(json!({ "kind": kind, "name": name, "uses": uses }));
            }
            let k = LinkKind::parse(kind).ok_or_else(|| {
                err(
                    code::INVALID_PARAMS,
                    format!(
                        "kind: {kind:?} is none of {}",
                        LinkKind::ALL.map(LinkKind::name).join(", ")
                    ),
                )
            })?;
            let l = loaded(app)?;
            let uses: Vec<Value> = l
                .uses(k, name)
                .into_iter()
                .map(|(item, user, count)| {
                    json!({"name": user, "item": item_kind(item), "count": count})
                })
                .collect();
            Ok(json!({ "kind": kind, "name": name, "uses": uses }))
        }
        m::SCRIPT_COMPILE => compile(app, p),
        m::SCRIPT_EVAL => eval_on(app, p.str("expression")?, p.opt_str("type")?),
        m::SCRIPT_SWAP => swap(app, p),
        m::SCRIPT_LIVE => live(app, p),
        m::SCRIPT_RUN => {
            let script = show(app, p)?;
            app.script_run().map_err(refusal)?;
            Ok(json!({ "queued": true, "script": script }))
        }
        m::SCRIPT_STOPS => stops(app, p),
        m::SCRIPT_STEP => {
            let how = match p.str("how")? {
                "on" => StepHow::On,
                "over" => StepHow::Over,
                "in" => StepHow::In,
                "out" => StepHow::Out,
                other => return Err(err(code::INVALID_PARAMS, format!("how: {other:?} is none of on, over, in, out"))),
            };
            app.script_step_held(how).map_err(|why| err(code::REFUSED, why))?;
            Ok(json!({ "queued": true }))
        }
        m::SCRIPT_UNDO => {
            let redo = p.bool("redo")?;
            let changed = app.script_step(redo).map_err(refusal)?;
            Ok(json!({
                "changed": changed,
                "free_nodes": loaded(app)?.free_nodes(),
                "depth": depth(app),
            }))
        }
        m::SCRIPT_BUILTINS => builtins(
            loaded(app)?,
            &app.scripts.names,
            p.opt_str("filter")?.unwrap_or(""),
            p.bool("unnamed")?,
        ),
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

/// Reads the draft as it appears when the Scripts page next reconciles it
/// with the level. Analysis uses the page's language service and context.
fn code_text(app: &mut App, method: &str, p: &P) -> Reply {
    if method != m::SCRIPT_REPLACE {
        app.sync_tags();
    }
    let item = pick(app, p.opt_str("name")?)?;
    let l = loaded(app)?;
    let e = l.entry(item).ok_or_else(|| err(code::REFUSED, "The definition is gone"))?;
    let key = DraftKey::of(&l.map, e);
    let base = e.source.source.as_str();
    let drafts = app.scripts.drafts.borrow();
    let draft = drafts.get(&key).filter(|draft| draft.changed() && !app.script_draft_saved(draft));
    let text = draft.map_or(base, |draft| draft.text.as_str());

    if method == m::SCRIPT_REPLACE {
        let edit = replace_text(text, p, p.str("source")?)?;
        let changed = edit.is_some();
        let mut dirty = text != base;
        drop(drafts);
        if let Some(edit) = edit {
            let mut drafts = app.scripts.drafts.borrow_mut();
            let draft = drafts.entry(key).or_insert_with(|| Draft::new(base));
            let saved = app.script_draft_saved(draft);
            draft.follow(base, saved);
            draft.apply(edit);
            dirty = draft.unsaved(Some(base));
        }
        let result = json!({"name": e.source.name, "item": item_kind(item), "changed": changed, "dirty": dirty});
        if changed {
            app.scripts.selected = Some(item);
        }
        return Ok(result);
    }

    let text = if method == m::SCRIPT_AT { p.opt_str("source")?.unwrap_or(text) } else { text };
    let at = (method == m::SCRIPT_AT).then(|| text_byte(text, p)).transpose()?;
    let language = Language::new(app.script_context(l));
    let ahead = language.declarations(l, &key);
    let source = language.source(&ahead, text);
    let analysis = source.analyse();
    if let Some(at) = at {
        let rows = |choices: Vec<crate::app::scripts::nav::code::Choice>| {
            choices.into_iter().filter(|c| c.secondary.is_none()).take(50).map(|c| json!({
                "label": c.label,
                "detail": c.detail,
                "map_name": c.map_name,
                "text": c.edit.text,
                "cursor": c.edit.cursor,
            })).collect::<Vec<_>>()
        };
        let problems: Vec<Value> = analysis.problems.iter()
            .filter(|d| (d.start..=d.end).contains(&at))
            .map(problem_json)
            .collect();
        let named = source.level_name_at(at);
        let result = json!({
            "hover": source.hover(at),
            "signature": source.signature(at),
            "map_name": named,
            "completions": rows(source.completions(at)),
            "fixes": rows(source.fixes(at)),
            "problems": problems,
        });
        drop(drafts);
        if p.bool("jump")? {
            let target = named.and_then(|name| name.target)
                .ok_or_else(|| err(code::REFUSED, "No level definition at that position"))?;
            app.open_script_target(target).map_err(|why| err(code::REFUSED, why))?;
        }
        return Ok(result);
    }
    Ok(json!({
        "name": e.source.name,
        "item": item_kind(item),
        "text": text,
        "dirty": text != base,
        "conflict": draft.is_some_and(|d| text != base && d.base != base),
        "problems": analysis.problems.iter().map(problem_json).collect::<Vec<_>>(),
    }))
}

fn problem_json(p: &Problem) -> Value {
    json!({"line": p.line, "col": p.column, "span": [p.start, p.end], "severity": p.severity, "message": p.message})
}

fn errors_json(messages: &[hs::Message]) -> Value {
    messages
        .iter()
        .map(|m| json!({
            "line": m.line,
            "column": m.column,
            "span": [m.start, m.end],
            "code": m.code,
            "text": m.text,
        }))
        .collect()
}

fn threads(p: &P) -> Result<Option<SwapThreads>, RpcError> {
    match p.opt_str("threads")? {
        None => Ok(None),
        Some("start_again") => Ok(Some(SwapThreads::StartAgain)),
        Some("finish") => Ok(Some(SwapThreads::Finish)),
        Some(other) => Err(err(code::INVALID_PARAMS, format!("threads: {other:?} is neither start_again nor finish"))),
    }
}

/// `script.swap`.
fn swap(app: &mut App, p: &P) -> Reply {
    let threads = threads(p)?;
    let run_finished = p.bool("run_finished")?;
    let source = match p.opt_str("source")? {
        Some(s) => s.to_owned(),
        None => app
            .script_shown()
            .map(|(_, text)| text)
            .ok_or_else(|| err(code::INVALID_PARAMS, "source: no script is being edited, so give the text"))?,
    };
    match app.script_swap(&source) {
        Ok(()) => {
            if let Some(params) = &mut app.scripts.swap.outbox {
                params.threads = threads.unwrap_or(params.threads);
                params.run_finished = run_finished;
            }
            Ok(json!({ "ok": true, "queued": true }))
        }
        Err(Refusal::Problems(messages)) => {
            Ok(json!({ "ok": false, "queued": false, "errors": errors_json(&messages) }))
        }
        Err(e) => Err(refusal(e)),
    }
}

/// Shows the script `name` names, when it is given, with its text to work
/// on. The name of the one shown.
fn show(app: &mut App, p: &P) -> Result<String, RpcError> {
    let named = p.opt_str("name")?;
    let l = app.scripts_loaded().map_err(|why| err(code::REFUSED, why))?;
    let item = match named {
        Some(name) => l.find(name).ok_or_else(|| err(code::INVALID_PARAMS, format!("name: the level has no script {name:?}")))?,
        None => app.scripts.selected.ok_or_else(|| err(code::REFUSED, "no script is being edited: give its name"))?,
    };
    let e = l.entry(item).ok_or_else(|| err(code::REFUSED, "The definition is gone"))?;
    let (key, name) = (DraftKey::of(&l.map, e), e.source.name.clone());
    app.scripts.drafts.borrow_mut().entry(key).or_insert_with(|| Draft::new(&e.source.source));
    app.scripts.selected = Some(item);
    Ok(name)
}

/// `script.stops`.
fn stops(app: &mut App, p: &P) -> Reply {
    let line = p.opt_u64("line")?;
    let script = show(app, p)?;
    if let Some(line) = line {
        let line = usize::try_from(line).ok().and_then(|n| n.checked_sub(1));
        let line = line.ok_or_else(|| err(code::INVALID_PARAMS, "line: the first line is 1"))?;
        app.script_stop(line).map_err(|why| err(code::REFUSED, why))?;
    }
    let lines = match app.script_shown() {
        Some((key, text)) => app.scripts.debug.lines(&key, &text),
        None => Vec::new(),
    };
    let held: Vec<Value> = app.scripts.live.threads.iter().filter(|t| t.held).filter_map(|t| {
        let at = t.at.as_ref()?;
        let l = app.scripts_loaded().ok()?;
        let e = l.entry(l.find(&at.within)?)?;
        let runs = app.scripts.swap.text_of(&DraftKey::of(&l.map, e)).unwrap_or(&e.source.source);
        let line = script_steps::token_place(runs, at.token).map(|(_, line)| line + 1);
        Some(json!({ "script": t.name, "within": at.within, "line": line }))
    }).collect();
    let mut out = json!({ "script": script, "lines": lines.iter().map(|n| n + 1).collect::<Vec<_>>(), "held": held });
    if let Some(why) = app.scripts.debug.refusal(&script) {
        out["refused"] = json!(why);
    }
    Ok(out)
}

/// `script.live`.
fn live(app: &mut App, p: &P) -> Reply {
    let threads = threads(p)?;
    let when = match p.opt_str("when")? {
        None => None,
        Some(id) => Some(When::ALL.into_iter().find(|w| w.id() == id).ok_or_else(|| {
            err(code::INVALID_PARAMS, format!("when: {id:?} is none of {}", When::ALL.map(When::id).join(", ")))
        })?),
    };
    let swap = &mut app.scripts.swap;
    swap.threads = threads.unwrap_or(swap.threads);
    swap.when = when.unwrap_or(swap.when);
    let went = match &swap.went {
        Went::Idle => json!({ "state": "idle" }),
        Went::Sending => json!({ "state": "sending" }),
        Went::Done(r) => json!({ "state": "done", "line": r.line(), "result": r }),
        Went::Refused(why) => json!({ "state": "refused", "why": why }),
    };
    Ok(json!({ "when": swap.when.id(), "threads": swap.threads, "waits": swap.waits, "went": went }))
}

/// `script.compile`.
fn compile(app: &mut App, p: &P) -> Reply {
    let apply = p.bool("apply")?;
    let text = match (p.opt_str("source")?, p.bool("working")?) {
        (Some(_), true) => {
            return Err(err(
                code::INVALID_PARAMS,
                "source: give the text or working: true, not both",
            ));
        }
        (Some(s), false) => s.to_owned(),
        (None, true) => {
            app.check_working_copy(Instant::now(), true);
            app.working_edits()
                .map_err(|why| err(code::REFUSED, why))?
        }
        (None, false) => {
            return Err(err(
                code::INVALID_PARAMS,
                "source: give the text to compile, or working: true",
            ));
        }
    };
    match app.script_compile(&text, p.opt_str("name")?, apply) {
        Ok(r) => Ok(report_json(app, &r)),
        Err(Refusal::Problems(messages)) => Ok(json!({
            "ok": false,
            "applied": false,
            "errors": errors_json(&messages),
        })),
        Err(e) => Err(refusal(e)),
    }
}

/// The paired game's `hs.eval` of `expression`: what `script.eval` and the
/// tool's expression box both do. The call is made on a connection of its
/// own, as the previews' are, and answers on the game's next tick.
pub(crate) fn eval_on(app: &mut App, expression: &str, ty: Option<&str>) -> Reply {
    use agent_proto::{CallError, Client};
    use std::time::Duration;

    const GAME_METHOD: &str = "hs.eval";
    let (endpoint, paused) = super::preview::paired(app)?;
    if paused {
        return Err(err(
            code::REFUSED,
            "the game is paused: the call answers on its next tick (resume or step it)",
        ));
    }
    let refused = |why: String| err(code::REFUSED, why);
    let mut client = Client::connect_with_timeout(&endpoint, Some(Duration::from_secs(5)))
        .map_err(|e| refused(format!("connecting to the paired game at {endpoint}: {e}")))?;
    client
        .set_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| refused(format!("{endpoint}: {e}")))?;
    let methods = client
        .call(agent_proto::method::METHODS, Value::Null)
        .map_err(|e| refused(format!("session.methods: {e}")))?;
    if !methods
        .as_array()
        .is_some_and(|l| l.iter().any(|name| name == GAME_METHOD))
    {
        return Err(refused(format!(
            "the paired game does not list {GAME_METHOD} (a build before it)"
        )));
    }
    let mut params = json!({ "expression": expression });
    if let Some(ty) = ty {
        params["type"] = json!(ty);
    }
    match client.call(GAME_METHOD, params) {
        Ok(mut answer) => {
            answer["ok"] = json!(true);
            Ok(answer)
        }
        Err(CallError::Rpc(e)) if e.code == agent_proto::code::INVALID_PARAMS => {
            let problems = e.data.as_ref().and_then(|d| d.get("problems")).cloned();
            match problems {
                Some(errors) => Ok(json!({"ok": false, "errors": errors, "error": e.message})),
                None => Err(err(code::INVALID_PARAMS, format!("{GAME_METHOD}: {}", e.message))),
            }
        }
        Err(CallError::Rpc(e)) if e.code == agent_proto::code::UNAVAILABLE => {
            Ok(json!({"ok": false, "error": e.message}))
        }
        Err(CallError::Rpc(e)) => Err(refused(format!("{GAME_METHOD}: {}", e.message))),
        Err(e) => Err(refused(format!("{GAME_METHOD}: {e}"))),
    }
}

fn refusal(e: Refusal) -> RpcError {
    match &e {
        Refusal::Params(w) => err(code::INVALID_PARAMS, w.clone()),
        Refusal::Refused(w) => err(code::REFUSED, w.clone()),
        Refusal::Problems(_) => err(code::REFUSED, e.line()),
    }
}

fn depth(app: &App) -> Value {
    let (undo, redo) = app.scripts.edit.as_ref().map_or((0, 0), |d| d.depth());
    json!({"undo": undo, "redo": redo})
}

fn report_json(app: &App, r: &Report) -> Value {
    json!({
        "ok": true,
        "applied": r.applied,
        "definitions": r.definitions
            .iter()
            .map(|(name, item)| json!({"name": name, "item": item_kind(*item)}))
            .collect::<Vec<_>>(),
        "nodes": r.nodes,
        "freed": r.freed,
        "reused": r.reused,
        "grown": r.grown,
        "new_strings": r.new_strings,
        "grows": r.grows,
        "free_nodes": r.free_nodes,
        "depth": depth(app),
    })
}

/// The read tables, or the tool's refusal: no map (`NO_DOCUMENT`), else
/// why they did not read (`REFUSED`, the executable's sentence first).
fn loaded(app: &App) -> Result<&Loaded, RpcError> {
    app.scripts_loaded().map_err(|why| {
        let c = if app.session.is_open() {
            code::REFUSED
        } else {
            code::NO_DOCUMENT
        };
        err(c, why)
    })
}

fn pick(app: &App, name: Option<&str>) -> Result<Item, RpcError> {
    let l = loaded(app)?;
    match name {
        Some(n) => l.find(n).ok_or_else(|| {
            err(
                code::INVALID_PARAMS,
                format!("name: no script or global {n:?} (script.list lists them)"),
            )
        }),
        None => app
            .scripts
            .selected
            .ok_or_else(|| err(code::INVALID_PARAMS, "name: none is shown; give one")),
    }
}

/// `script.working`'s answer: the working copy as last read.
fn working(app: &App) -> Value {
    let Some(w) = &app.scripts.external else {
        return json!({ "open": false });
    };
    let problems: Vec<Value> = w
        .problems
        .iter()
        .map(|d| {
            json!({
                "line": d.range.start.line + 1,
                "col": d.range.start.character + 1,
                "severity": match d.severity {
                    hs::ide::severity::ERROR => "error",
                    hs::ide::severity::WARNING => "warning",
                    _ => "information",
                },
                "message": d.message,
                "code": d.code,
            })
        })
        .collect();
    json!({
        "open": true,
        "map": w.map,
        "path": w.path.display().to_string(),
        "edited": !w.changes.is_empty(),
        "changed": w.changes.changed,
        "added": w.changes.added,
        "removed": w.changes.removed,
        "problems": problems,
        "stale": w.stale,
        "summary": w.summary(),
    })
}

fn item_kind(item: Item) -> &'static str {
    match item {
        Item::Script(_) => "script",
        Item::Global(_) => "global",
    }
}

fn list(app: &App, filter: &str) -> Reply {
    let l = loaded(app)?;
    let row = |e: &Entry| match e.source.item {
        Item::Script(_) => {
            json!({"name": e.source.name, "kind": e.kind, "type": e.type_name, "nodes": e.nodes})
        }
        Item::Global(_) => json!({"name": e.source.name, "type": e.type_name, "nodes": e.nodes}),
    };
    let (globals, scripts): (Vec<&Entry>, Vec<&Entry>) = l
        .matching(filter)
        .partition(|e| matches!(e.source.item, Item::Global(_)));
    Ok(json!({
        "map": l.map,
        "executable": l.executable,
        "scripts": scripts.into_iter().map(row).collect::<Vec<_>>(),
        "globals": globals.into_iter().map(row).collect::<Vec<_>>(),
        "free_nodes": l.free_nodes(),
        "node_limit": hs::RETAIL_NODES,
    }))
}

fn target_json(l: &Loaded, t: &Target) -> Value {
    match *t {
        Target::Item(item) => {
            let name = l.entry(item).map(|e| e.source.name.clone());
            let mut v = serde_json::Map::new();
            v.insert(item_kind(item).to_owned(), json!(name));
            Value::Object(v)
        }
        Target::Placement(kind, index) => json!({"block": block_name(kind), "index": index}),
        Target::Volume(index) => json!({"volume": index}),
        Target::Tag(id) => json!({"tag": super::scenario::tag_id(id)}),
    }
}

fn link_json(app: &App, l: &Loaded, k: &Link) -> Value {
    let mut v = json!({
        "span": [k.start, k.end],
        "kind": k.kind.name(),
        "name": k.name,
    });
    match l.resolve(k, app.session.scenario()) {
        Ok(t) => v["target"] = target_json(l, &t),
        Err(why) => {
            v["target"] = Value::Null;
            v["why"] = json!(why);
        }
    }
    v
}

fn doc_json(l: &Loaded) -> Option<Value> {
    let (path, doc) = l.doc.as_ref()?;
    Some(match doc {
        Err(e) => json!({"path": path.display().to_string(), "error": e}),
        Ok(d) => {
            let r = l.naming.report.clone().unwrap_or_default();
            json!({
                "path": path.display().to_string(),
                "functions": r.functions,
                "globals": d.globals.len(),
                "without_signature": r.without_signature,
                "agree": r.anchors,
                "disagree": r.disagree,
                "named": r.named,
                "unreadable_lines": d.unreadable,
            })
        }
    })
}

fn builtins(l: &Loaded, names: &Names, filter: &str, unnamed_only: bool) -> Reply {
    let want = filter.to_lowercase();
    let count = |id: Option<&str>| (0..l.naming.len()).filter(|&i| l.naming.from(i).map(NameFrom::id) == id).count();
    let mut rows = Vec::new();
    for i in 0..l.naming.len() {
        let from = l.naming.from(i);
        let f = l
            .catalog
            .function(i as u16)
            .map_err(|e| err(code::FAILED, e.to_string()))?;
        let call = l
            .naming
            .call_form(&l.catalog, i)
            .map_err(|e| err(code::FAILED, e.to_string()))?;
        if (unnamed_only && from.is_some())
            || !(want.is_empty() || call.to_lowercase().contains(&want))
        {
            continue;
        }
        let ty = |t: u16| l.catalog.type_name(t).unwrap_or("?").to_owned();
        rows.push(json!({
            "index": i,
            "name": l.naming.name(i),
            "label": l.naming.label(i),
            "from": from.map(NameFrom::id),
            "map": l.learnt.map(i).filter(|_| from == Some(NameFrom::Disc)),
            "group": l.naming.name(i).map(|name| Purpose::of(name).id()),
            "returns": ty(f.return_type()),
            "parameters": f.parameters().iter().map(|&p| ty(p)).collect::<Vec<_>>(),
            "own_arguments": f.flags() & 2 != 0,
            "call": call,
            "usage": f.usage(),
        }));
    }
    Ok(json!({
        "builtins": rows,
        "named_by_map": count(Some("map")),
        "named_by_disc": count(Some("disc")),
        "named_by_host": count(Some("host")),
        "named_by_halo1": count(Some("halo1")),
        "named_by_doc": count(Some("doc")),
        "named_by_code": count(Some("code")),
        "reading": names.reading().or_else(|| names.failed().map(str::to_owned)),
        "unnamed": count(None),
        "doc": doc_json(l),
    }))
}
