//! A region can exceed the game's 1 MiB request line. The lab relay keeps
//! one game connection for this link, so it also keeps the stage alive.

use agent_proto::hot::method::{EDIT_STAGE_PUT, WORLD_REGION_SET};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Serialize;
use serde_json::{Value, json};

use crate::director::{obs::GameLink, site::Instance, terrain::Patch};

/// About 683 KiB per request after base64, plus the JSON-RPC envelope.
const CHUNK: usize = 512 << 10;

#[derive(Serialize)]
struct Region<'a> {
    patches: Vec<Value>,
    instances: &'a [Instance],
    remove_patches: &'a [String],
    remove_instances: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    walk: Option<&'a Value>,
}

pub(in crate::director) fn publish(
    link: &mut dyn GameLink,
    epoch: u64,
    patches: &[Patch],
    instances: &[Instance],
    remove_patches: &[String],
    remove_instances: &[String],
) -> Result<Value, String> {
    publish_while(
        link,
        epoch,
        patches,
        instances,
        remove_patches,
        remove_instances,
        || true,
    )?
    .ok_or_else(|| "region publication cancelled".into())
}

/// Staging changes no terrain. Stop can abandon the upload until the
/// single commit that both installs the ground and removes the old gate.
pub(in crate::director) fn publish_while(
    link: &mut dyn GameLink,
    epoch: u64,
    patches: &[Patch],
    instances: &[Instance],
    remove_patches: &[String],
    remove_instances: &[String],
    active: impl Fn() -> bool,
) -> Result<Option<Value>, String> {
    if !active() {
        return Ok(None);
    }
    stage_while(
        link,
        epoch,
        Region {
            patches: patches.iter().map(Patch::wire).collect(),
            instances,
            remove_patches,
            remove_instances,
            walk: None,
        },
        active,
    )
}

/// Bind exactly the solved native strip in the same transaction as the
/// destination. The initial canyon and ordinary traversal never request it.
pub(in crate::director) fn publish_destination(
    link: &mut dyn GameLink,
    epoch: u64,
    patches: &[Patch],
    instances: &[Instance],
    gate: &[String],
    native: Option<(u32, f32, &Value)>,
    active: impl Fn() -> bool,
) -> Result<Option<Value>, String> {
    if !active() {
        return Ok(None);
    }
    let walk = if let Some((index, y, report)) = native {
        let request = &report["checks"]["native_corridor"]["walk"];
        if !(1..=4).contains(&index)
            || !pathfind::incursion::OFFSETS.iter().any(|&offset| offset as f32 == y)
            || request != &json!({"index":index, "y":y as i32})
        {
            return Err("missing or inconsistent native corridor walk request".into());
        }
        Some(request)
    } else {
        None
    };
    stage_while(
        link,
        epoch,
        Region {
            patches: patches.iter().map(Patch::wire).collect(),
            instances,
            remove_patches: &[],
            remove_instances: gate,
            walk,
        },
        active,
    )
}

/// Removal is a tick-boundary edit too. Only remove the named web, with
/// no stage, replacement geometry or new navigation binding.
pub(in crate::director) fn remove_web(
    link: &mut dyn GameLink,
    epoch: u64,
    id: &str,
) -> Result<Value, String> {
    let receipt = commit_region(
        link,
        json!({"epoch":epoch, "remove_instances":[id]}),
        || true,
    )?.ok_or("cancelled portal removal")?;
    if receipt["removed_instances"] != 1 || receipt["at"]["map_ticks"].as_u64().is_none() {
        return Err(format!("unconfirmed portal removal {id}"));
    }
    Ok(receipt)
}

fn stage_while(
    link: &mut dyn GameLink,
    epoch: u64,
    region: Region<'_>,
    active: impl Fn() -> bool,
) -> Result<Option<Value>, String> {
    for method in [WORLD_REGION_SET, EDIT_STAGE_PUT] {
        if !link.has(method) {
            return Err(format!("the paired game does not list {method}"));
        }
    }
    let bytes =
        serde_json::to_vec(&region).map_err(|e| format!("encoding the Incursion region: {e}"))?;

    let mut stage = None;
    let mut sent = 0;
    for chunk in bytes.chunks(CHUNK) {
        let mut params = json!({"bytes": STANDARD.encode(chunk)});
        if let Some(id) = stage {
            params["stage"] = json!(id);
        }
        if !active() {
            return Ok(None);
        }
        let reply = link.call(EDIT_STAGE_PUT, params)?;
        let id = reply["stage"]
            .as_u64()
            .ok_or_else(|| format!("{EDIT_STAGE_PUT} returned no stage id"))?;
        sent += chunk.len();
        if stage.is_some_and(|previous| previous != id)
            || reply["len"].as_u64() != Some(sent as u64)
        {
            return Err(format!(
                "{EDIT_STAGE_PUT} did not confirm the same stage with {sent} bytes"
            ));
        }
        stage = Some(id);
    }
    let commit = json!({"epoch":epoch, "stage":stage});
    if !active() {
        return Ok(None);
    }
    commit_region(link, commit, active)
}

// A frame boundary can service the socket while a camera is being drawn.
// The host checks this before reading or consuming the staged region.
// Never repeat an ambiguous commit (timeout, disconnect or other error).
fn commit_region(
    link: &mut dyn GameLink,
    request: Value,
    active: impl Fn() -> bool,
) -> Result<Option<Value>, String> {
    const REFUSED: &str = "world.region.set: world.region.set requires a tick boundary";
    for attempt in 0..=2 {
        if !active() {
            return Ok(None);
        }
        match link.call(WORLD_REGION_SET, request.clone()) {
            Err(reason) if reason == REFUSED && attempt < 2 => {
                link.call("session.when", json!({"until":{"ticks":1},"timeout_ms":5000}))?;
            }
            other => return other.map(Some),
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_refusal_keeps_the_stage_but_a_lost_receipt_is_final() {
        #[derive(Default)]
        struct Frames(Vec<String>);
        impl GameLink for Frames {
            fn has(&self, _: &str) -> bool { true }
            fn call(&mut self, method: &str, p: Value) -> Result<Value, String> {
                self.0.push(method.into());
                if method == "session.when" {
                    assert_eq!(p["until"]["ticks"], 1);
                    return Ok(json!({}));
                }
                assert_eq!(p, json!({"epoch":3,"stage":9}));
                if self.0.len() == 1 {
                    return Err("world.region.set: world.region.set requires a tick boundary".into());
                }
                Err("lost receipt".into())
            }
        }
        let mut link = Frames::default();
        let result = commit_region(&mut link, json!({"epoch":3,"stage":9}), || true);
        assert_eq!(result.unwrap_err(), "lost receipt");
        assert_eq!(link.0, [WORLD_REGION_SET, "session.when", WORLD_REGION_SET]);
    }
    use crate::director::{
        site::{Face, Hull},
        terrain::{CELLS, SAMPLES},
    };

    #[derive(Default)]
    struct Link {
        bytes: Vec<u8>,
        commits: Vec<Value>,
        missing: Option<&'static str>,
        short: bool,
        removal: Option<Result<Value, String>>,
    }

    impl GameLink for Link {
        fn has(&self, method: &str) -> bool {
            self.missing != Some(method)
        }

        fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
            match method {
                EDIT_STAGE_PUT => {
                    assert!(serde_json::to_vec(&params).unwrap().len() + 128 < 1 << 20);
                    if self.bytes.is_empty() {
                        assert!(params.get("stage").is_none());
                    } else {
                        assert_eq!(params["stage"], 42);
                    }
                    self.bytes
                        .extend(STANDARD.decode(params["bytes"].as_str().unwrap()).unwrap());
                    let len = self.bytes.len() - usize::from(self.short);
                    Ok(json!({"stage":42, "len":len}))
                }
                WORLD_REGION_SET => {
                    let inline = params.get("stage").is_none();
                    self.commits.push(params);
                    if inline {
                        return self.removal.take().expect("unexpected inline edit");
                    }
                    Ok(json!({"patches":32,"instances":1}))
                }
                _ => panic!("unexpected game call {method}"),
            }
        }
    }

    #[test]
    fn multi_chunk_terrain_and_sites_share_one_commit_with_removals() {
        let patches: Vec<_> = (0..32)
            .map(|i| Patch {
                id: format!("cell{i}"),
                at: [i, 0],
                z0: 256,
                heights: vec![123; SAMPLES * SAMPLES],
                holes: vec![0; CELLS * CELLS / 8],
                materials: vec!["dev".into()],
                weights: vec![0; CELLS * CELLS * 4],
            })
            .collect();
        let site = Instance {
            id: "site".into(),
            hulls: vec![Hull {
                faces: vec![Face {
                    ring: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                    material: "dev".into(),
                }],
                planes: vec![[0., 0., 1., 0.]],
            }],
        };
        let mut link = Link::default();
        let reply = publish(
            &mut link,
            9,
            &patches,
            std::slice::from_ref(&site),
            &["old".into()],
            &["shed".into()],
        )
        .unwrap();
        assert_eq!(reply, json!({"patches":32,"instances":1}));
        assert!(link.bytes.len() > 1 << 20);
        assert_eq!(link.commits, [json!({"epoch":9, "stage":42})]);
        let body: Value = serde_json::from_slice(&link.bytes).unwrap();
        assert!(body.get("epoch").is_none());
        assert!(body.get("walk").is_none());
        assert_eq!(body["patches"][31], patches[31].wire());
        assert_eq!(body["instances"], json!([site]));
        assert_eq!(body["remove_patches"], json!(["old"]));
        assert_eq!(body["remove_instances"], json!(["shed"]));
    }

    #[test]
    fn only_a_matching_native_walk_is_staged_with_the_destination() {
        let walk = json!({"index":2,"y":-34});
        let report = json!({"checks":{"native_corridor":{"walk":walk}}});
        for native in [None, Some((2, -34., &report))] {
            let mut link = Link::default();
            let gate = ["live.1.door.left:0".into(), "live.1.door.right:0".into()];
            publish_destination(&mut link, 17, &[], &[], &gate, native, || true)
                .unwrap()
                .unwrap();
            let body: Value = serde_json::from_slice(&link.bytes).unwrap();
            assert_eq!(body.get("walk"), native.map(|_| &walk));
            assert_eq!(body["remove_instances"], json!(gate));
            assert_eq!(link.commits, [json!({"epoch":17,"stage":42})]);
        }
        for invalid in [
            Value::Null,
            json!({"index":3,"y":-34}),
            json!({"index":2,"y":34}),
            json!({"index":2,"y":-34.5}),
            json!({"index":2,"y":-34,"generation":1}),
        ] {
            let mut link = Link::default();
            let report = json!({"checks":{"native_corridor":{"walk":invalid}}});
            let result = publish_destination(
                &mut link,
                17,
                &[],
                &[],
                &[],
                Some((2, -34., &report)),
                || true,
            );
            assert!(result.unwrap_err().contains("walk"));
            assert!(link.bytes.is_empty() && link.commits.is_empty());
        }
    }

    #[test]
    fn cuts_are_single_inline_removals_with_distinct_receipts_and_no_replay() {
        let mut link = Link::default();
        for i in 0..3 {
            let id = format!("live.1.web.{i}:0");
            let receipt = json!({"removed_instances":1,"commit":42+i,"at":{"map_ticks":73+i}});
            link.removal = Some(Ok(receipt.clone()));
            assert_eq!(remove_web(&mut link, 17, &id).unwrap(), receipt);
            assert_eq!(link.commits[i], json!({"epoch":17,"remove_instances":[id]}));
        }
        assert!(link.bytes.is_empty());
        for reply in [
            Err("lost acknowledgement".into()),
            Ok(json!({"removed_instances":0,"at":{"map_ticks":74}})),
            Ok(json!({"removed_instances":1})),
        ] {
            let mut link = Link {
                removal: Some(reply),
                ..Default::default()
            };
            assert!(remove_web(&mut link, 17, "live.0.web.1:0").is_err());
            assert_eq!(link.commits.len(), 1);
            assert!(link.bytes.is_empty());
        }
    }

    #[test]
    fn stop_after_last_chunk_preserves_the_gate() {
        let mut link = Link::default();
        let checks = std::cell::Cell::new(0);
        let outcome = publish_while(&mut link, 9, &[], &[], &[], &["gate".into()], || {
            checks.set(checks.get() + 1);
            checks.get() <= 2
        })
        .unwrap();
        assert!(outcome.is_none());
        assert!(!link.bytes.is_empty());
        assert!(link.commits.is_empty());
    }

    #[test]
    fn missing_methods_and_short_uploads_never_commit() {
        for method in [WORLD_REGION_SET, EDIT_STAGE_PUT] {
            let mut link = Link {
                missing: Some(method),
                ..Link::default()
            };
            assert!(
                publish(&mut link, 2, &[], &[], &[], &[])
                    .unwrap_err()
                    .contains(method)
            );
            assert!(link.bytes.is_empty() && link.commits.is_empty());
        }
        let mut link = Link {
            short: true,
            ..Link::default()
        };
        assert!(publish(&mut link, 2, &[], &[], &["old".into()], &[]).is_err());
        assert!(!link.bytes.is_empty() && link.commits.is_empty());
    }
}
