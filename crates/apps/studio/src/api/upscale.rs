//! Local pack jobs and the current Picture comparison.
use super::{MethodDef, Provider, Reply, def, err};
use crate::App;
use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::code;
use texture_upscale::Settings;

pub(super) struct Upscale;
const STATUS: &str = r#"{"phase":"idle|checking|estimated|building|done|stopped|failed","enabled":"bool","settings":"object","excluded":"string[]","ready":"bool","progress":"object","report":"object|null","error":"string|null","queued":"bool","proposal":"object|null","active_settings":"object|null"}"#;

impl Provider for Upscale {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                "upscale.estimate",
                "Count pictures, space and time on this disc",
                r#"{"scale?":"2|4","network?":"boolean","kinds?":"[colour|cutout|normal|mask|hud|font|menu]"}"#,
                STATUS,
                r#"{"scale":2}"#,
            ),
            def(
                "upscale.start",
                "Build the last checked selection on this computer",
                "{}",
                STATUS,
                "{}",
            ),
            def(
                "upscale.status",
                "Read progress, costs by level and refusals",
                "{}",
                STATUS,
                "{}",
            ),
            def(
                "upscale.stop",
                "Stop and keep finished pictures",
                "{}",
                STATUS,
                "{}",
            ),
            def(
                "upscale.enable",
                "Use this pack on the next level load",
                r#"{"enabled":"boolean"}"#,
                STATUS,
                r#"{"enabled":true}"#,
            ),
            def(
                "upscale.exclude",
                "Leave a picture out in every level",
                r#"{"tag":"string","exclude":"boolean"}"#,
                STATUS,
                r#"{"tag":"stone","exclude":true}"#,
            ),
            def(
                "upscale.compare",
                "Compare the original and the local 2× and 4× copies",
                r#"{"view":"flat|model|off","line?":"number from 0.02 to 0.98","ready?":"boolean","zoom?":"number from 1 to 32"}"#,
                r#"{"view":"string","line":"number","sizes":"array|null"}"#,
                r#"{"view":"model","line":0.5}"#,
            ),
        ]
    }
    fn call(&mut self, app: &mut App, method: &str, p: &Value) -> Option<Reply> {
        method
            .starts_with("upscale.")
            .then(|| answer(app, method, p))
    }
}
fn bad(msg: impl ToString) -> RpcError {
    err(code::INVALID_PARAMS, msg.to_string())
}
fn refused(msg: String) -> RpcError {
    err(code::REFUSED, msg)
}
fn answer(app: &mut App, method: &str, p: &Value) -> Reply {
    let flag = |name: &str| {
        p[name]
            .as_bool()
            .ok_or_else(|| bad(format!("{name} must be true or false")))
    };
    match method {
        "upscale.estimate" => {
            let settings: Settings = serde_json::from_value(p.clone()).map_err(bad)?;
            settings.validate().map_err(bad)?;
            app.start_upscale(settings, false).map_err(refused)?;
        }
        "upscale.start" => app
            .start_upscale(app.upscale.settings.clone(), true)
            .map_err(refused)?,
        "upscale.status" => (),
        "upscale.enable" => app.upscale.enable(flag("enabled")?).map_err(refused)?,
        "upscale.stop" => app.upscale.cancel().map_err(refused)?,
        "upscale.exclude" => {
            let tag = p["tag"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| bad("Choose a picture"))?;
            app.upscale
                .exclude(tag, flag("exclude")?)
                .map_err(refused)?;
        }
        "upscale.compare" => {
            let view = p["view"]
                .as_str()
                .ok_or_else(|| bad("Choose flat, model or off"))?;
            let model = match view {
                "flat" => Some(false),
                "model" => Some(true),
                "off" => None,
                _ => return Err(bad("Choose flat, model or off")),
            };
            let line = match p.get("line") {
                Some(v) => v
                    .as_f64()
                    .filter(|n| (0.02..=0.98).contains(n))
                    .ok_or_else(|| bad("Line must be between 0.02 and 0.98"))?,
                None => 1.0 / 3.0,
            };
            let zoom = p.get("zoom").map(|v| {
                v.as_f64().filter(|n| (1.0..=32.0).contains(n))
                    .ok_or_else(|| bad("Zoom must be between 1 and 32"))
            }).transpose()?;
            if p.get("ready").is_some() && flag("ready")? {
                if model.is_none() {
                    return Err(bad("Choose flat or model to open a ready picture"));
                }
                let (name, image) = app.shown_map_name().and_then(|map| app.upscale.ready_frame(map))
                    .ok_or_else(|| refused("No picture has finished for the open level".into()))?;
                let id = app.resolve_bitmap(&name).map_err(refused)?;
                app.open_upscale_picture(id, image).map_err(refused)?;
            }
            let sizes = if let Some(model) = model {
                let pictures = app
                    .upscale_samples(model.then_some([800, 600]))
                    .map_err(refused)?;
                Some(pictures.map(|pic| pic.map(|p| [p.width, p.height])))
            } else {
                None
            };
            app.upscale_view(model, line as f32);
            if let Some(zoom) = zoom.filter(|_| model.is_some()) {
                app.upscale_zoom(Some(zoom as f32));
            }
            return Ok(json!({"view":view,"line":line,"sizes":sizes}));
        }
        _ => return Err(err(code::METHOD_NOT_FOUND, "Unknown picture method")),
    }
    let a = &app.upscale;
    let ready = a.ready();
    let job = a.job();
    let proposal = job.proposal.as_ref().map(|j| json!({
        "phase":j.phase,"settings":j.settings,"progress":j.progress,"report":j.report,"error":j.error
    }));
    Ok(
        json!({"phase":job.phase,"enabled":a.selection.enabled,"excluded":a.selection.excluded,
        "settings":a.settings,"active_settings":job.settings,"proposal":proposal,"queued":job.queued,
        "ready":ready,"progress":job.progress,"report":job.report,"error":job.error}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Api;
    #[test]
    fn settings_are_local_and_invalid_requests_never_start_work() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(dir.path().into());
        let mut api = Api::new();
        assert_eq!(
            api.methods()
                .iter()
                .filter(|d| d.name.starts_with("upscale."))
                .count(),
            7
        );
        for (name, p) in [
            ("upscale.estimate", json!({"scale":3})),
            ("upscale.estimate", json!({"kinds":["skip"]})),
            ("upscale.estimate", json!({"network":"yes"})),
            ("upscale.compare", json!({"view":"model","line":1})),
            ("upscale.compare", json!({"view":"flat","zoom":0})),
            ("upscale.compare", json!({"view":"off","ready":true})),
            ("upscale.exclude", json!({"tag":"","exclude":true})),
        ] {
            assert_eq!(
                api.call(&mut app, name, p).unwrap_err().code,
                code::INVALID_PARAMS
            );
        }
        assert_eq!(
            api.call(&mut app, "upscale.start", json!({}))
                .unwrap_err()
                .code,
            code::REFUSED
        );
        api.call(&mut app, "upscale.enable", json!({"enabled":true}))
            .unwrap();
        api.call(
            &mut app,
            "upscale.exclude",
            json!({"tag":"bitm:Stone","exclude":true}),
        )
        .unwrap();
        app.set_data_root(dir.path().into());
        let v = api.call(&mut app, "upscale.status", json!({})).unwrap();
        assert_eq!(v["enabled"], true);
        assert_eq!(v["excluded"], json!(["stone"]));
        assert_eq!(v["phase"], "idle");
        assert_eq!(v["ready"], false);
    }
}
