//! `clipboard.*`, `drop.*` and `shortcut.list`: the window's copy and
//! paste, its drags and its key table (docs/apps/studio/studio-redesign.md,
//! "Interaction"). Every edit goes through `Action::Clipboard` or
//! `Action::Drop`, so an agent's paste or drop is the window's, one undo
//! step.

use std::path::PathBuf;

use agent_proto::RpcError;
use map::TagId;
use scenario_edit::BlockKind;
use scenario_edit::layers::LayerId;
use host_shell::words;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::params::vec3;
use super::tag_fields::resolve;
use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::app::interact::{ClipAction, LinkField, PasteTo, Payload, Source, Target};
use crate::app::shortcuts::{self, Context, Run};
use crate::app::{Action, Refused};

/// The interaction provider.
#[derive(Default)]
pub struct Interact;

const CLIP: &str = r#"{"kind":"placements|element|block|field|tag|text|null","summary":"string|null","text":"string|null (what the system clipboard holds)","clip":"object|null (the clip as JSON: placements carry their entries' bytes as hex)"}"#;
const DID: &str = r#"{"did":"[string] (the status lines)","index?":"integer (the first element a paste or a copy made)","renumbered?":"integer (index fields into the list that followed their elements)","unchecked?":"integer (index numbers in pasted elements left as copied: they counted another tag's or list's entries)","copied?":"{lists,elements,data}","clipboard":"the clipboard.get reply"}"#;
const SOURCE: &str = r#"{"what":"selection|placements|field|fields|element|elements|tag|text","placements?":"[{block,index}]","tag?":"string (a tag of the open map; for what=tag, tag:<group>:<path>)","path?":"string (a field's path, or an element's: parts[1]; for what=fields the element's, empty for the root; for what=elements the list's: parts)","names?":"[string] (what=fields: the field names to copy)","indices?":"[integer] (what=elements: the elements of the list, in any order)","from?":"integer (what=elements: the first of a range)","to?":"integer (what=elements: the last of the range)","text?":"string"}"#;
const DROP: &str = r#"{"payload":"{tag: \"tag:<group>:<path>\"} | {field: {tag,path}} | {files: [path]} | {element: {tag,path}} | {placements: [{block,index}]}","target":"{tag: \"tag:<group>:<path>\"} | {field: {tag,path}} | {viewport: [x,y,z]} | {surface: {origin: [x,y,z], dir: [x,y,z], narrow?: boolean}} | {list: {tag,path}} | {element: {tag,path}} | {placement: {block,index}} | {layer: id} | {window: {package?}}","discard?":"boolean (a dropped map or variant may replace unsaved edits)"}"#;

impl Provider for Interact {
    fn methods(&self) -> Vec<MethodDef> {
        let def = |name: &'static str,
                   summary: &'static str,
                   params: &'static str,
                   result: &'static str,
                   example: &'static str| MethodDef {
            name,
            summary,
            params,
            result,
            example,
            planned: None,
        };
        vec![
            def(
                m::SHORTCUT_SHOW,
                "Open Keyboard shortcuts on a command by place and default key. Optionally show a clash. Neither binding changes.",
                r#"{"context":"string","default":"string","try?":"string (key to check)"}"#,
                r#"{"command":"string","clashes":"[string]"}"#,
                r#"{"context":"scene","default":"G","try":"F5"}"#,
            ),
            def(
                m::CLIPBOARD_GET,
                "What the clipboard holds: its kind, a one-line summary, the text the system clipboard has for it, and the clip itself",
                "{}",
                CLIP,
                "{}",
            ),
            def(
                m::CLIPBOARD_COPY,
                "Copy (Cmd+C): the selected placements or the ones named (they become the selection), a field's value (a list field: every element), several fields of one element (`what: fields`: `path` is the element, `names` the fields; each keeps its relative path, label, kind and value), one list element, a chunk of a list (`what: elements`: `path` is the list, with `indices` or the range `from` to `to`; the clip is a block of them in the list's order), a tag's path, or text. Nothing is edited",
                SOURCE,
                DID,
                r#"{"what":"placements","placements":[{"block":"starting_locations","index":0}]}"#,
            ),
            def(
                m::CLIPBOARD_CUT,
                "Cut (Cmd+X): copy, then remove the placements, the list element or the chunk of a list (`what: elements`) as one undo step. REFUSED for a field's value, a tag's path and text, and where the removal is",
                SOURCE,
                DID,
                r#"{"what":"placements","placements":[{"block":"starting_locations","index":1}]}"#,
            ),
            def(
                m::CLIPBOARD_PASTE,
                "Paste (Cmd+V), one undo step. `to: cursor` (the default) puts placements into the level with their middle at `at` (else where the cursor last met the level, else the camera's focus), their layout kept, and selects them; a tag's path places that tag. `to: field` sets the field at `path` from a value, text or a tag's path, or appends copied elements to a list field. `to: element` inserts copied elements before `path` (parts[1]; the list's count as the index is its end) and `to: after` after it; a chunk copied from one tag pastes into another tag's list of the same element. `to: over` puts copied elements over `path` and the elements after it: each takes the copied values, nested lists and data, and the outer count stays the same. `to: fields` pastes copied fields onto the element at `path` (empty for the root), matched by name and kind, else label and kind, as one undo step; `review: true` edits nothing and returns the review (`changes` old to new, `unchanged`, `skipped` with reasons). `text` is the system clipboard's text: text this clipboard did not put there becomes the clip first. REFUSED with the reason when the clip does not fit",
                r#"{"to?":"cursor|field|element|after|over|fields","at?":"[x,y,z]","tag?":"string","path?":"string","text?":"string","review?":"boolean (to=fields: return the review, edit nothing)"}"#,
                DID,
                r#"{"at":[1,2,3]}"#,
            ),
            def(
                m::CLIPBOARD_DUPLICATE,
                "Duplicate (Cmd+D) in place, one undo step: the selected or named placements (the copies become the selection), a list element (its copy follows it), or a chunk of a list (`what: elements`: the copies follow its last). A copy of an element is deep, and the fields that name an entry of the list by its number follow in the same step (`renumbered`). The clipboard is not changed",
                SOURCE,
                r#"{"did":"[string]","index?":"integer","renumbered?":"integer","copied?":"{lists,elements,data}"}"#,
                r#"{"what":"placements","placements":[{"block":"starting_locations","index":0}]}"#,
            ),
            def(m::CLIPBOARD_CLEAR, "Empty the clipboard", "{}", CLIP, "{}"),
            def(
                m::DROP_CHECK,
                "What a drag would do if let go here, or why it is refused: the window's drop highlight and its refusal line. A tag drops on a reference field (set), the viewport (placed from the level's palettes) or a list of references (added); a shader (`shad`) drops on the level's surface (`target.surface` {origin, dir, narrow?}: the pointer's ray, `narrow` for Alt) and answers \"<old> → <new>, N faces\" (the hit face's material over every cluster, \"N faces of this flat area\" when narrow, \"the N selected faces\" when the hit face is selected); files drop on the window (a .wav, .png or model .yaml is imported, a .h2variant is refused (game types are .rules scripts), a map, disc image or folder opens as the source); a list element drops on another of its list (moved there); a placement drops on a Scene row of its block (moved there) or on its own layer (shown). Nothing is edited",
                DROP,
                r#"{"ok":"boolean","does":"string|null","why":"string|null (the refusal)"}"#,
                r#"{"payload":{"tag":"tag:weap:objects\\test\\blaster"},"target":{"viewport":[1,2,3]}}"#,
            ),
            def(
                m::DROP_APPLY,
                "Let the drag go as one undo step. A field payload links the tag named by a tag address, another field, or a placement. REFUSED gives drop.check's reason. UNSAVED when a dropped map or variant would replace unsaved edits (`discard`).",
                DROP,
                r#"{"did":"[string]"}"#,
                r#"{"payload":{"placements":[{"block":"weapons","index":0}]},"target":{"layer":"weapons"}}"#,
            ),
            def(
                m::SHORTCUT_LIST,
                "The one shortcut table: every key ick answers, the context it is live in (a context's keys reach it and the contexts inside it; `over` marks a row that hides an outer one on purpose), and who runs it (`shell` from the table, `panel` for a widget's own). `clashes` is empty: a chord bound twice in a context, or hiding one silently, is a test failure. The Cmd+/ sheet is this list",
                r#"{"context?":"string (one context's rows)"}"#,
                r#"{"contexts":"[{id,title,parent}]","shortcuts":"[{keys,context,does,run:\"shell|panel\",over}]","clashes":"[string]"}"#,
                r#"{"context":"scene"}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::CLIPBOARD_GET => Ok(clipboard(app)),
            m::CLIPBOARD_COPY => source(app, &p).and_then(|s| clip(app, ClipAction::Copy(s), true)),
            m::CLIPBOARD_CUT => source(app, &p).and_then(|s| clip(app, ClipAction::Cut(s), true)),
            m::CLIPBOARD_PASTE => paste(app, &p),
            m::CLIPBOARD_DUPLICATE => source(app, &p).and_then(|s| clip(app, ClipAction::Duplicate(s), false)),
            m::CLIPBOARD_CLEAR => {
                clip(app, ClipAction::Clear, false).map(|_| clipboard(app))
            }
            m::DROP_CHECK => drop_parts(app, &p).map(|(payload, target)| {
                match app.drop_check(&payload, &target) {
                    Ok(does) => json!({"ok": true, "does": does, "why": null}),
                    Err(why) => json!({"ok": false, "does": null, "why": why}),
                }
            }),
            m::DROP_APPLY => drop_apply(app, &p),
            m::SHORTCUT_SHOW => shortcut_show(app, &p),
            m::SHORTCUT_LIST => shortcut_list(&p),
            _ => return None,
        })
    }
}

fn bad(msg: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, msg.into())
}

fn clipboard(app: &App) -> Value {
    match app.clip() {
        Some(c) => json!({
            "kind": c.kind(),
            "summary": c.summary(),
            "text": c.to_text(),
            "clip": c.to_json(),
        }),
        None => json!({"kind": null, "summary": null, "text": null, "clip": null}),
    }
}

/// Run an edit as the window does; a refusal is `REFUSED` with its reason.
fn perform(app: &mut App, action: Action, discard: bool) -> Result<Vec<String>, RpcError> {
    app.perform(action, discard).map_err(|r| match r {
        Refused::Unsaved(_) => err(code::UNSAVED, r.to_string()),
        Refused::Failed(e) if e.starts_with("no map") || e.starts_with("no scenario") => err(code::NO_DOCUMENT, e),
        Refused::Failed(e) => err(code::REFUSED, e),
    })
}

fn clip(app: &mut App, action: ClipAction, with_clipboard: bool) -> Reply {
    let did = perform(app, Action::Clipboard(action), false)?;
    let done = app.interact.take_done();
    // The API has no window to put the text on the system clipboard:
    // `clipboard.get` hands it over.
    app.take_clipboard_text();
    let mut reply = json!({"did": did});
    if let Some(done) = &done {
        if done.index.is_some() {
            reply["index"] = json!(done.index);
        }
        reply = super::tag_fields::with_outcome(reply, done);
    }
    if with_clipboard {
        reply["clipboard"] = clipboard(app);
    }
    Ok(reply)
}

/// `[{block, index}]` as placements.
fn placements(v: &Value) -> Result<Vec<(BlockKind, usize)>, RpcError> {
    let list = v
        .as_array()
        .ok_or_else(|| bad("placements: expected [{block, index}]"))?;
    list.iter()
        .map(|e| {
            let e = P(e);
            Ok((e.block()?, e.usize("index")?))
        })
        .collect()
}

/// `{tag, path}` as a tag of the open map and a path in it.
fn tag_path(app: &mut App, v: &Value, what: &str) -> Result<(TagId, String), RpcError> {
    if !v.is_object() {
        return Err(bad(format!("{what}: expected {{tag, path}}")));
    }
    let p = P(v);
    let path = p.str("path")?.to_owned();
    Ok((resolve(app, &p)?, path))
}

fn source(app: &mut App, p: &P) -> Result<Source, RpcError> {
    Ok(match p.str("what")? {
        "selection" => Source::Selection,
        "placements" => Source::Placements(placements(
            p.get("placements").ok_or_else(|| bad("placements is required"))?,
        )?),
        "field" => {
            let (tag, path) = tag_path(app, p.0, "field")?;
            Source::Field { tag, path }
        }
        "element" => {
            let (tag, path) = tag_path(app, p.0, "element")?;
            Source::Element { tag, path }
        }
        "elements" => {
            let (tag, path) = tag_path(app, p.0, "elements")?;
            Source::Elements { tag, path, indices: indices(p)? }
        }
        "fields" => {
            let (tag, element) = tag_path(app, p.0, "fields")?;
            let names = p
                .get("names")
                .and_then(Value::as_array)
                .and_then(|a| a.iter().map(|n| n.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>())
                .ok_or_else(|| bad("names: expected [field name]"))?;
            Source::Fields { tag, element, names }
        }
        "tag" => {
            let tag = p.str("tag")?;
            Source::Tag(if tag.starts_with("tag:") {
                tag.to_owned()
            } else {
                format!("tag:{tag}")
            })
        }
        "text" => Source::Text(p.str("text")?.to_owned()),
        other => {
            return Err(bad(format!(
                "what: no {other:?} (selection, placements, field, fields, element, elements, tag, text)"
            )));
        }
    })
}

/// The elements a call names: `indices`, or the range `from` to `to`.
pub(super) fn indices(p: &P) -> Result<Vec<u32>, RpcError> {
    if let Some(list) = p.get("indices") {
        return list
            .as_array()
            .and_then(|a| a.iter().map(|i| i.as_u64().and_then(|i| u32::try_from(i).ok())).collect::<Option<Vec<u32>>>())
            .ok_or_else(|| bad("indices: expected [integer]"));
    }
    let (from, to) = (p.usize("from")? as u32, p.usize("to")? as u32);
    if from > to {
        return Err(bad("from: the range's first element is not after its last"));
    }
    Ok((from..=to).collect())
}

fn paste(app: &mut App, p: &P) -> Reply {
    let to = match p.opt_str("to")?.unwrap_or("cursor") {
        "cursor" => PasteTo::Cursor(p.opt_vec3("at")?),
        "field" => {
            let (tag, path) = tag_path(app, p.0, "field")?;
            PasteTo::Field { tag, path }
        }
        "element" => {
            let (tag, path) = tag_path(app, p.0, "element")?;
            PasteTo::Element { tag, path }
        }
        "after" => {
            let (tag, path) = tag_path(app, p.0, "element")?;
            let (list, index) = crate::app::interact::split_element(&path).map_err(bad)?;
            PasteTo::Element { tag, path: format!("{list}[{}]", index + 1) }
        }
        "over" => {
            let (tag, path) = tag_path(app, p.0, "element")?;
            PasteTo::Over { tag, path }
        }
        "fields" => {
            let (tag, element) = tag_path(app, p.0, "fields")?;
            let system = p.opt_str("text")?.map(str::to_owned);
            if p.get("review").and_then(Value::as_bool).unwrap_or(false) {
                let plan = app
                    .fields_review(tag, &element, system.as_deref())
                    .map_err(|why| err(code::REFUSED, why))?;
                return Ok(json!({"review": plan.to_json(), "clipboard": clipboard(app)}));
            }
            PasteTo::Fields { tag, element }
        }
        other => return Err(bad(format!("to: no {other:?} (cursor, field, element, after, over, fields)"))),
    };
    let system = p.opt_str("text")?.map(str::to_owned);
    clip(app, ClipAction::Paste { to, system }, true)
}

/// One key of an object that must have exactly one.
fn one_key<'a>(v: &'a Value, what: &str, keys: &str) -> Result<(&'a str, &'a Value), RpcError> {
    let wrong = || bad(format!("{what}: expected one of {keys}"));
    let o = v.as_object().ok_or_else(wrong)?;
    let mut it = o.iter();
    match (it.next(), it.next()) {
        (Some((k, v)), None) => Ok((k.as_str(), v)),
        _ => Err(wrong()),
    }
}

fn drop_parts(app: &mut App, p: &P) -> Result<(Payload, Target), RpcError> {
    const PAYLOADS: &str = "{tag}, {field}, {files}, {element}, {placements}";
    const TARGETS: &str = "{tag}, {field}, {viewport}, {surface}, {list}, {element}, {placement}, {layer}, {window}";
    // The tag document is the open map's before anything is looked up.
    app.sync_tags();
    let payload = p.get("payload").ok_or_else(|| bad("payload is required"))?;
    let payload = match one_key(payload, "payload", PAYLOADS)? {
        ("tag", v) => {
            let tag = v.as_str().ok_or_else(|| bad("payload.tag: expected a string"))?;
            Payload::Tag(if tag.starts_with("tag:") {
                tag.to_owned()
            } else {
                format!("tag:{tag}")
            })
        }
        ("field", v) => {
            let (tag, path) = tag_path(app, v, "payload.field")?;
            let from = LinkField::new(app.shown_tags(), app.link_map(), tag, &path)
                .ok_or_else(|| bad("The field's tag is not open"))?;
            Payload::Link(from)
        }
        ("files", v) => {
            let files: Option<Vec<PathBuf>> = v
                .as_array()
                .map(|a| a.iter().map(|f| f.as_str().map(PathBuf::from)).collect())
                .unwrap_or(None);
            Payload::Files(files.ok_or_else(|| bad("payload.files: expected [path]"))?)
        }
        ("element", v) => {
            let (tag, path) = tag_path(app, v, "payload.element")?;
            Payload::Element { tag, path }
        }
        ("placements", v) => Payload::Placements(placements(v)?),
        _ => return Err(bad(format!("payload: expected one of {PAYLOADS}"))),
    };
    let target = p.get("target").ok_or_else(|| bad("target is required"))?;
    let target = match one_key(target, "target", TARGETS)? {
        ("tag", v) => Target::Tag(v.as_str().ok_or_else(|| bad("target.tag: expected a tag address"))?.to_owned()),
        ("field", v) => {
            let (tag, path) = tag_path(app, v, "target.field")?;
            Target::Field { tag, path }
        }
        ("viewport", v) => Target::Viewport { at: vec3("target.viewport", v)? },
        ("surface", v) => {
            let o = P(v);
            let dir = o.vec3("dir")?;
            if dir == [0.0; 3] {
                return Err(bad("target.surface.dir: give a direction, not zero"));
            }
            Target::Surface { origin: o.vec3("origin")?, dir, narrow: o.bool("narrow")? }
        }
        ("list", v) => {
            let (tag, path) = tag_path(app, v, "target.list")?;
            Target::List { tag, path }
        }
        ("element", v) => {
            let (tag, path) = tag_path(app, v, "target.element")?;
            Target::Element { tag, path }
        }
        ("placement", v) => {
            let e = P(v);
            Target::Placement(e.block()?, e.usize("index")?)
        }
        ("layer", v) => {
            let id = v.as_str().ok_or_else(|| bad("target.layer: expected a layer's id"))?;
            Target::Layer(
                LayerId::all()
                    .find(|l| l.id() == id)
                    .ok_or_else(|| bad(format!("no layer {id:?}")))?,
            )
        }
        ("window", v) => Target::Window {
            package: v.get("package").and_then(Value::as_str).map(str::to_owned),
        },
        _ => return Err(bad(format!("target: expected one of {TARGETS}"))),
    };
    Ok((payload, target))
}

fn drop_apply(app: &mut App, p: &P) -> Reply {
    let (payload, target) = drop_parts(app, p)?;
    if let Err(why) = app.drop_check(&payload, &target) {
        return Err(err(code::REFUSED, why));
    }
    if matches!(target, Target::Field { .. } | Target::List { .. } | Target::Element { .. }) {
    }
    let did = perform(app, Action::Drop { payload, target }, p.bool("discard")?)?;
    Ok(json!({"did": did}))
}

fn shortcut_list(p: &P) -> Reply {
    let only = match p.opt_str("context")? {
        Some(id) => Some(
            Context::ALL
                .into_iter()
                .find(|c| c.id() == id)
                .ok_or_else(|| {
                    let ids: Vec<&str> = Context::ALL.iter().map(|c| c.id()).collect();
                    bad(format!("no context {id:?} (contexts: {})", ids.join(", ")))
                })?,
        ),
        None => None,
    };
    let rows = shortcuts::all();
    let list: Vec<Value> = rows
        .iter()
        .filter(|r| only.is_none_or(|c| r.context == c))
        .map(|r| {
            json!({
                "keys": words::say(&r.chord.label()),
                "context": r.context.id(),
                "does": words::say(&r.label),
                "run": match r.run { Run::Shell(_) => "shell", Run::Panel => "panel" },
                "over": r.over,
            })
        })
        .collect();
    let contexts: Vec<Value> = Context::ALL
        .into_iter()
        .map(|c| json!({"id": c.id(), "title": c.title(), "parent": c.parent().map(Context::id)}))
        .collect();
    Ok(json!({
        "contexts": contexts,
        "shortcuts": list,
        "clashes": shortcuts::clashes(&rows).iter().map(|c| words::say(c)).collect::<Vec<_>>(),
    }))
}

fn shortcut_show(app: &mut App, p: &P) -> Reply {
    use shortcuts::bindings;
    let place = p.str("context")?;
    let original = p.str("default")?;
    let (n, row) = shortcuts::TABLE.iter().enumerate()
        .find(|(_, r)| r.context.id() == place && r.chord.label() == original)
        .ok_or_else(|| bad("No command has that default key in this place"))?;
    let candidate = p.opt_str("try")?.map(|key| {
        if !bindings::editable(n) { return Err(bad("This control reads its own keys")) }
        bindings::parse(key).filter(|k| !matches!(k.key, "Escape" | "Tab"))
            .ok_or_else(|| bad("Choose a key that can be assigned"))
    }).transpose()?;
    let mut clashes = Vec::new();
    if let Some(chord) = candidate {
        let rows = shortcuts::defaults();
        for other in bindings::conflicts(&bindings::current(), n, chord) {
            clashes.push(words::say(&rows[other].label).into_owned());
        }
    }
    app.open_tool_page(crate::app::shell::LinkPage::Shortcuts);
    app.interact.show_shortcut = Some((n, candidate.filter(|_| !clashes.is_empty())));
    Ok(json!({"command": words::say(row.label), "clashes": clashes}))
}
