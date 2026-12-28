//! `change.during_play`, `change.keep` and `change.put_back`: what was
//! changed while a game ran, as the Changes pane's group has it
//! (docs/apps/studio/agent-api/agent-api-workspace.md, "What was changed
//! during play").

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, RpcError, def, err};
use crate::App;

pub struct PlayChangesApi;

const LIST: &str = r#"{"changes":[{"id":"integer","name":"string","steps":["integer: the numbers of its undo steps, the newest first"],"in_game":"live|next_load|not_sent|refused, null with no game","why":"string|null: more on in_game","put_back":"boolean","off":"string|null: why it can't be put back now","again_by":"undo|redo: what brings it again once it is put back"}],"others":"boolean: the level has other unsaved edits"}"#;

impl Provider for PlayChangesApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::CHANGE_DURING_PLAY,
                "What was changed in the open level while a game ran, the newest first, and is neither kept, put back nor saved. Empty when nothing was.",
                "{}",
                LIST,
                "{}",
            ),
            def(
                m::CHANGE_KEEP,
                "Keep one of the changes made during play, or all of them: they leave the list and are unsaved edits like any other.",
                r#"{"id?":"an id of change.during_play","all?":"boolean"}"#,
                r#"{"kept":"integer","left":"integer"}"#,
                r#"{"all":true}"#,
            ),
            def(
                m::CHANGE_PUT_BACK,
                "Put one of the changes made during play back as it was before, or all of them, in the level and so in the running game. It is one step: Undo, or Redo where again_by says so, brings the change again. One that a later change is on top of is REFUSED with why.",
                r#"{"id?":"an id of change.during_play","all?":"boolean"}"#,
                r#"{"put_back":["string"],"failed":[{"name":"string","why":"string"}],"left":"integer"}"#,
                r#"{"all":true}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        matches!(method, m::CHANGE_DURING_PLAY | m::CHANGE_KEEP | m::CHANGE_PUT_BACK).then(|| call(app, method, &P(params)))
    }
}

/// The one change asked for, or `None` for all of them.
fn which(p: &P<'_>) -> Result<Option<u64>, RpcError> {
    let all = p.has("all") && p.bool("all")?;
    match (p.opt_u64("id")?, all) {
        (Some(_), true) => Err(err(code::INVALID_PARAMS, "id or all, not both")),
        (None, false) => Err(err(code::INVALID_PARAMS, "id is required, or all: true")),
        (id, _) => Ok(id),
    }
}

fn call(app: &mut App, method: &str, p: &P<'_>) -> Reply {
    super::scenario::open(app)?;
    app.sync_tags();
    app.follow_play();
    match method {
        m::CHANGE_KEEP => {
            let id = which(p)?;
            let kept = app.keep_played(id);
            if let (Some(id), 0) = (id, kept) {
                return Err(gone(id));
            }
            Ok(json!({"kept": kept, "left": app.during_play().rows.len()}))
        }
        m::CHANGE_PUT_BACK => {
            let (put_back, failed) = match which(p)? {
                Some(id) => {
                    if !app.during_play().rows.iter().any(|row| row.id == id) {
                        return Err(gone(id));
                    }
                    (vec![app.put_back_played(id).map_err(|why| err(code::REFUSED, why))?], Vec::new())
                }
                None => {
                    let before = app.during_play().rows;
                    let (_, failed) = app.put_back_all_played();
                    let stays = |name: &String| failed.iter().any(|(failed, _)| failed == name);
                    (before.iter().map(|row| row.name.clone()).filter(|name| !stays(name)).collect(), failed)
                }
            };
            let failed: Vec<Value> = failed.into_iter().map(|(name, why)| json!({"name": name, "why": why})).collect();
            Ok(json!({"put_back": put_back, "failed": failed, "left": app.during_play().rows.len()}))
        }
        _ => {
            let listed = app.during_play();
            let states = crate::ui::play_states(app, &listed);
            let changes: Vec<Value> = listed.rows.iter().zip(states).map(|(row, state)| {
                json!({
                    "id": row.id,
                    "name": row.name,
                    "steps": row.serials().collect::<Vec<_>>(),
                    "in_game": state.as_ref().map(|(word, _)| word),
                    "why": state.as_ref().map(|(_, why)| why),
                    "put_back": row.off.is_none(),
                    "off": row.off,
                    "again_by": if row.redo { "redo" } else { "undo" },
                })
            }).collect();
            Ok(json!({"changes": changes, "others": listed.others}))
        }
    }
}

fn gone(id: u64) -> RpcError {
    err(code::INVALID_PARAMS, format!("{id} is not in the list of what was changed during play any more"))
}
