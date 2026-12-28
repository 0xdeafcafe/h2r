//! An editor-only view of a draft change. Both pictures are drawn through
//! the viewport renderer. They never enter a tool reply or a message.

use std::path::Path;

use scenario_edit::geometry::Camera;
use serde_json::{Value, json};

use super::conversation::Comparison;
use super::{App, is_uuid, new_session_id};

/// Big enough to inspect in the pane's large view.
const SIZE: [u32; 2] = [768, 496];

pub(crate) struct Before {
    camera: Camera,
    pixels: Vec<u8>,
}

impl Before {
    pub(crate) fn take(app: &mut App, id: &str, change: &Value) -> Option<Self> {
        if change["dry_run"] == true || !is_uuid(id) || !app.assistant.working(id) || app.assistant.store.is_none()
            || app.session.scenario().is_none() || app.browsing().is_some()
        {
            return None;
        }
        let visible = change["edits"].as_array()?.iter().any(|e| {
            e["id"].as_str().is_some_and(|id| !id.starts_with("string:") && !id.starts_with("note:"))
        });
        if !visible {
            return None;
        }
        let camera = *app.session.camera();
        let (_, _, pixels) = crate::api::still(app, SIZE).ok()?;
        Some(Self { camera, pixels })
    }

    pub(crate) fn after(self, app: &mut App, id: &str, step: u64) {
        // A change runs synchronously. If it moved the camera itself, the
        // pictures would no longer describe the same view.
        if self.camera != *app.session.camera() {
            return;
        }
        let Ok((w, h, pixels)) = crate::api::still(app, SIZE) else { return };
        let Some(store) = &app.assistant.store else { return };
        let Some(pair) = pair(&store.pictures(id), self.camera, [w, h], &self.pixels, &pixels) else { return };
        if let Some(talk) = app.assistant.talks.get_mut(id) {
            talk.comparison = Some((step, pair));
        }
    }
}

fn pair(folder: &Path, camera: Camera, size: [u32; 2], before: &[u8], after: &[u8]) -> Option<Comparison> {
    if before == after {
        return None;
    }
    let [w, h] = size;
    let a = bitmap_edit::encode_png(w, h, before).ok()?;
    let b = bitmap_edit::encode_png(w, h, after).ok()?;
    let name = new_session_id();
    let paths = ["before", "after"].map(|side| folder.join(format!("{name}-{side}.png")));
    std::fs::create_dir_all(folder).ok()?;
    if std::fs::write(&paths[0], a).and_then(|_| std::fs::write(&paths[1], b)).is_err() {
        for path in &paths {
            let _ = std::fs::remove_file(path);
        }
        return None;
    }
    // still() uses perspective even when the owner is measuring in ortho.
    let camera = json!({
        "eye": camera.eye(), "target": camera.target, "yaw": camera.yaw, "pitch": camera.pitch,
        "distance": camera.distance, "fov_y": camera.fov_y,
        "exact": camera.exact.map(|p| json!({"forward": p.forward, "up": p.up, "near": p.near, "far": p.far})),
    });
    Some(Comparison { paths, size, camera })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::tests::{Bench, done, init, uses};

    #[test]
    fn only_a_complete_different_pair_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let cam = Camera::default();
        let a = [10, 20, 30, 255];
        let b = [30, 20, 10, 255];
        assert!(pair(folder.path(), cam, [1, 1], &a, &a).is_none());
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
        let pair = pair(folder.path(), cam, [1, 1], &a, &b).unwrap();
        assert_eq!(pair.size, [1, 1]);
        assert_eq!(pair.camera["eye"], json!(cam.eye()));
        assert_eq!(pair.paths.map(|p| image::open(p).unwrap().to_rgba8().into_raw()), [a.to_vec(), b.to_vec()]);
    }

    #[test]
    fn upscaled_files_cannot_be_attached_even_without_an_extension() {
        let mut b = Bench::new();
        let path = b.app.data_root().join(texture_upscale::DIR).join("pack");
        b.app.assistant_attach(path);
        assert!(b.app.assistant.draft.is_empty());
    }

    #[test]
    fn changing_connections_restarts_before_the_next_message() {
        let mut b = Bench::new();
        let id = b.asks("first");
        b.says(&[init("s")]);
        b.app.assistant_settings(|s| s.models.clear());
        b.app.assistant_send(&id, crate::assistant::wire::Message::text("next")).unwrap();
        assert_eq!(b.started().len(), 1);
        b.says(&[done()]);
        assert_eq!(b.started().len(), 2);
    }

    #[test]
    fn switching_levels_blocks_the_turn_and_a_tool_cannot_switch_scope() {
        use crate::api::Api;
        use studio_proto::method as m;
        let mut b = Bench::new();
        let mut api = Api::new();
        let id = b.asks("change this");
        assert!(!b.app.assistant_draft_changed(&id));
        b.app.assistant.talks.get_mut(&id).unwrap().draft.map = Some("old".into());
        let call = json!({"name":"change", "arguments":{"edits":[{"id":"vehicles[0]", "position":[1,2,3]}]}});
        let answer = api.call_as_chat(&mut b.app, m::TOOLS_CALL, call, Some(&id)).unwrap();
        assert!(answer["refused"]["words"].as_str().unwrap().contains("different level"), "{answer}");
        assert!(api.call_as_chat(&mut b.app, m::COPY_SETTING, json!({"works_in":"copy"}), Some(&id)).is_err());
    }

    #[test]
    fn a_picture_refusal_cannot_be_turned_into_make() {
        let mut b = Bench::new();
        let id = b.asks("change this");
        let args = json!({"method":"image.edit", "params":{}});
        let reply = json!({"refused":{"words":"Press Make", "owner":args}});
        b.app.assistant_ran(&json!({"conversation":id, "name":"call", "arguments":args}), &reply);
        b.says(&[init("s"), uses("use", "mcp__studio__call", args), done()]);
        b.app.assistant_do_yours(&id, "use");
        assert!(b.app.assistant.errands.is_empty());
    }

    #[test]
    fn comparison_belongs_only_to_the_matching_step_and_stays_local() {
        let mut b = Bench::new();
        let id = b.asks("change this");
        let pair = Comparison { camera: json!({}), size: SIZE, paths: ["before.png".into(), "after.png".into()] };
        let args = json!({"label":"Move", "edits":[{"id":"vehicles[0]"}]});
        let receipt = json!({"conversation":id, "name":"change", "arguments":args});
        let answer = json!({"data":{"step": 42,"rows":[{"path":"position", "was":0, "now":1}]}});
        b.app.assistant.talks.get_mut(&id).unwrap().comparison = Some((42, pair));
        b.app.assistant_ran(&receipt, &answer);
        b.says(&[init("s"), uses("use", "mcp__studio__change", args), done()]);
        let c = b.app.assistant.get(&id).unwrap();
        assert!(serde_json::to_string(&c.entries).unwrap().contains("before.png"));
        assert!(!c.told().contains("before.png"));
        let read = crate::api::Api::new().call(&mut b.app, "assistant.read", json!({})).unwrap();
        assert!(!read.to_string().contains("before.png"));
    }
}
