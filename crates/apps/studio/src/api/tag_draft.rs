//! The tag draft of the Tags tool's document (the open map's or a browsed
//! map's) as API methods ([`super::Provider`], registered in
//! [`super::seams`]): the Changes account (`tag.changes`), who owns a
//! field's bytes (`tag.owners`), Save of one tag with its verified receipt
//! (`tag.save`), copying Saved changes between packages
//! (`tag.copy_changes`) and named checkpoints (`tag.checkpoint.*`). The
//! window's Changes lens, write chip and Save read the same App calls
//! (`app/edit_target.rs`, `app/tag_checkpoint.rs`; docs/apps/studio/editor-tags.md,
//! "The document").

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::tag_fields::{resolve, sync_open_tags};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::tag_api;
use crate::app::tag_changes::{Counts, Record};

/// The provider.
#[derive(Default)]
pub struct TagDraft;

const CHANGES: MethodDef = def(
    m::TAG_CHANGES,
    "The Changes account of the tags the Tags tool shows (the open map's, or a browsed map's), or of one: each change of the draft against Saved (unsaved; skipped, failed or needs_export after a Save that could not make it Saved), then each line the enabled local packages give the map (saved, off, or skipped when their build skips it). Each row has the field's path and its words, its bytes (`at`, `len`), its Disc, Saved and Draft values, the package and patch that hold it and the tags that own its bytes. `counts` has one count per state; `unsaved` is the write chip's count",
    r#"{"tag?":"string|integer","state?":"unsaved|saved|skipped|needs_export|off|failed","saved?":"boolean (default true: the packages' lines too)"}"#,
    r#"{"changes":"[{tag,path,words,at,len,disc,saved,draft,state,why,package,patch,owners:[string]}]","counts":"{unsaved,saved,skipped,needs_export,off,failed}","unsaved":"integer"}"#,
    r#"{}"#,
);

const OWNERS: MethodDef = def(
    m::TAG_OWNERS,
    "The storage owners of a field's bytes, as an edit from the tag's tab finds them: the tag, and every other tag whose own bytes hold some of them (data the map stores once for two tags). `shared` when there are several: tag.set takes `shared: \"both\"` to edit them together; `world` when they are the scenario's; `read_only` says why nothing may write them",
    r#"{"tag":"string|integer","path":"string"}"#,
    r#"{"path":"string","at":"string","len":"integer","owners":"[string]","shared":"boolean","world":"boolean","read_only":"string|null","edit_both":"boolean (the tab answered Edit both)"}"#,
    r#"{"tag":"itmc","path":"+0x8"}"#,
);

const SAVE: MethodDef = def(
    m::TAG_SAVE,
    "Save one tag's draft as patches of a package (the write target, else scratch), then read the package's build receipt back for the tag's map (the open map, or the map browsed in the Tags tool, whose edits are saved over it the same way and never into its file): `applied` lines are Saved, each `skipped` and `failed` one is named with why and stays in the draft, `needs_export` names what no patch can hold. `reach` files every value for `all` maps or, naming the map, for it alone (new patches take a list of others); without it each goes to the maps its edit was for (tag.level.reach). `clean` only when every change was applied. A line's mouth is no field of its tag: one that is changed is named in `skipped`, and doc.save with doc map keeps it. `change` names the change the Save recorded in the package's journal (change.read reads it), null when it wrote nothing",
    r#"{"tag":"string|integer","package?":"string","reach?":"\"all\"|[string]"}"#,
    r#"{"package":"string","reach":"string","applied":"integer","skipped":"[string]","needs_export":"[string]","failed":"[string]","elsewhere":"[string]","clean":"boolean","line":"string","change":"{package,id,name}|null"}"#,
    r#"{"tag":"itmc"}"#,
);

const COPY: MethodDef = def(
    m::TAG_COPY_CHANGES,
    "Copy the saved changes of a tag from package `from` to package `to`, then verify them in `to`'s build receipt for the open map (applied and skipped, as tag.save answers). `from` keeps its patches",
    r#"{"tag":"string|integer","from":"string","to":"string"}"#,
    r#"{"package":"string","reach":"string","applied":"integer","skipped":"[string]","needs_export":"[string]","failed":"[string]","elsewhere":"[string]","clean":"boolean","line":"string"}"#,
    r#"{"tag":"weap","from":"first","to":"second"}"#,
);

const CHECKPOINT_ADD: MethodDef = def(
    m::TAG_CHECKPOINT_ADD,
    "Name the tag's draft as a checkpoint (a name taken already is taken again): its changed bytes and its lists' element origins. Checkpoints last while the map is open and are named in the draft's recovery file",
    r#"{"tag":"string|integer","name":"string"}"#,
    r#"{"name":"string","tag":"string","at":"integer (Unix seconds)","changed":"integer (bytes that differ from Saved)"}"#,
    r#"{"tag":"itmc","name":"before"}"#,
);

const CHECKPOINT_LIST: MethodDef = def(
    m::TAG_CHECKPOINT_LIST,
    "The open map's checkpoints, oldest first, or one tag's",
    r#"{"tag?":"string|integer"}"#,
    r#"{"checkpoints":"[{name,tag,at,changed}]"}"#,
    r#"{}"#,
);

const CHECKPOINT_RESTORE: MethodDef = def(
    m::TAG_CHECKPOINT_RESTORE,
    "Put the tag's draft back to a checkpoint: one undo step (Undo takes the draft back to before the restore). `changed` false when the draft is the checkpoint already",
    r#"{"tag":"string|integer","name":"string"}"#,
    r#"{"changed":"boolean"}"#,
    r#"{"tag":"itmc","name":"before"}"#,
);

impl Provider for TagDraft {
    fn methods(&self) -> Vec<MethodDef> {
        vec![CHANGES, OWNERS, SAVE, COPY, CHECKPOINT_ADD, CHECKPOINT_LIST, CHECKPOINT_RESTORE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::TAG_CHANGES => changes(app, &p),
            m::TAG_OWNERS => owners(app, &p),
            m::TAG_SAVE => save(app, &p),
            m::TAG_COPY_CHANGES => copy(app, &p),
            m::TAG_CHECKPOINT_ADD => checkpoint_add(app, &p),
            m::TAG_CHECKPOINT_LIST => checkpoint_list(app, &p),
            m::TAG_CHECKPOINT_RESTORE => checkpoint_restore(app, &p),
            _ => return None,
        })
    }
}

/// `<group>:<path>` of a tag, else its id.
fn tag_name(app: &App, id: map::TagId) -> String {
    crate::app::edit_lines::tag_ref(app.shown_tags(), id).unwrap_or_else(|| format!("{:#010x}", id.0))
}

fn changes(app: &mut App, p: &P) -> Reply {
    let only = if p.has("tag") {
        Some(resolve(app, p)?)
    } else {
        if app.browsing().is_none() {
            sync_open_tags(app)?;
        }
        None
    };
    let state = p.opt_str("state")?;
    const STATES: [&str; 6] = ["unsaved", "saved", "skipped", "needs_export", "off", "failed"];
    if let Some(s) = state
        && !STATES.contains(&s)
    {
        return Err(err(code::INVALID_PARAMS, format!("state: one of {}", STATES.join(", "))));
    }
    let saved = match p.get("saved") {
        None => true,
        Some(v) => v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "saved: a boolean"))?,
    };
    let records: Vec<Record> = app.tag_records(only, saved);
    let counts = Counts::of(&records);
    let name = |id: map::TagId| tag_name(app, id);
    let mut shader = app.shader_words();
    let rows: Vec<Value> = records
        .iter()
        .filter(|r| state.is_none_or(|s| r.state.word() == s))
        .map(|r| {
            let mut row = r.json(&name);
            if let Some(words) = shader(r.addr.tag, r.addr.path.as_str()) {
                row["words"] = json!(words);
            }
            row
        })
        .collect();
    Ok(json!({ "changes": rows, "counts": counts, "unsaved": counts.not_clean() }))
}

fn owners(app: &mut App, p: &P) -> Reply {
    let id = resolve(app, p)?;
    let path = p.str("path")?;
    let addr = tag_api::addr(app.shown_tags(), id, path).map_err(|e| err(code::INVALID_PARAMS, format!("{path}: {e}")))?;
    let o = app.shown_tags().owners(id, addr.at, addr.len);
    Ok(json!({
        "path": addr.path.as_str(),
        "at": format!("{:#x}", addr.at),
        "len": addr.len,
        "owners": o.tags.iter().map(|t| tag_name(app, *t)).collect::<Vec<_>>(),
        "shared": o.shared(),
        "world": o.world,
        "read_only": o.read_only,
        "edit_both": app.shown_tags().shares_allowed(id),
    }))
}

fn receipt_json(r: &crate::app::tag_changes::SaveReceipt) -> Value {
    let mut v = r.json();
    v["line"] = json!(r.line());
    v
}

fn save(app: &mut App, p: &P) -> Reply {
    let id = resolve(app, p)?;
    let pkg = app.patch_package(p.opt_str("package")?);
    let reach = p
        .get("reach")
        .map(|v| ::workspace::patches::maps_from_json(v).map_err(|e| err(code::INVALID_PARAMS, format!("reach: {e}"))))
        .transpose()?;
    let of = app.shown_of();
    let was = crate::app::package_journal::last_change();
    let r = app.save_tags(of, &pkg, Some(id), reach).map_err(|e| err(code::FAILED, e))?;
    let mut v = receipt_json(&r);
    // The change the Save recorded in the package's journal, if it wrote.
    let now = crate::app::package_journal::last_change();
    v["change"] = if now != was { json!(now) } else { Value::Null };
    // A line's mouth is no field of its tag, so it is still to be saved.
    if app.mouths_unsaved(Some(id)) {
        let left = "its mouth is changed and not saved: doc.save with doc map keeps it";
        v["clean"] = json!(false);
        v["line"] = json!(format!("{}; {left}", r.line()));
        if let Some(skipped) = v["skipped"].as_array_mut() {
            skipped.push(json!(left));
        }
    }
    Ok(v)
}

fn copy(app: &mut App, p: &P) -> Reply {
    let id = resolve(app, p)?;
    let tag = crate::app::edit_lines::tag_ref(&app.tags, id).ok_or_else(|| err(code::REFUSED, "the tag has no path in this map"))?;
    let (from, to) = (p.str("from")?, p.str("to")?);
    let r = app.copy_changes(&tag, from, to).map_err(|e| err(code::REFUSED, e))?;
    Ok(receipt_json(&r))
}

fn checkpoint_json(c: &crate::app::tag_checkpoint::Checkpoint) -> Value {
    json!({ "name": c.name, "tag": c.tag_ref, "at": c.at, "changed": c.changed })
}

fn checkpoint_add(app: &mut App, p: &P) -> Reply {
    let id = resolve(app, p)?;
    let c = app.checkpoint_add(id, p.str("name")?).map_err(|e| err(code::REFUSED, e))?;
    Ok(checkpoint_json(&c))
}

fn checkpoint_list(app: &mut App, p: &P) -> Reply {
    let only = if p.has("tag") {
        Some(resolve(app, p)?)
    } else {
        sync_open_tags(app)?;
        None
    };
    let list: Vec<Value> = app
        .checkpoints()
        .iter()
        .filter(|c| only.is_none_or(|t| c.tag == t))
        .map(checkpoint_json)
        .collect();
    Ok(json!({ "checkpoints": list }))
}

fn checkpoint_restore(app: &mut App, p: &P) -> Reply {
    let id = resolve(app, p)?;
    let changed = app.checkpoint_restore(id, p.str("name")?).map_err(|e| err(code::REFUSED, e))?;
    Ok(json!({ "changed": changed }))
}
