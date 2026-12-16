//! Campaign Evolved imports through the Studio agent API.

use serde_json::Value;
use studio_proto::code;

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;

pub struct EvolvedImportApi;

impl Provider for EvolvedImportApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                "campaign-evolved.content.import",
                "Import source assault rifle, magnum, shotgun, sniper, player and hands with geometry, textures, Blam graphs and compatible tuning. Runs on a worker; progress reports source keys, host routes and named gaps. Does not rebuild E10.",
                r#"{"container":"string (pakchunk0-Windows.utoc)","data?":"string","definitions?":"string"}"#,
                r#"{"id":"integer"}"#,
                r#"{"container":"/path/pakchunk0-Windows.utoc","definitions":"/path/definitions"}"#,
            ),
            def(
                "campaign-evolved.import",
                "Start importing one Campaign Evolved level on a worker; answers immediately with an id. Definitions supplied on a call are remembered for later imports. REFUSED if no definitions directory has been set or the request cannot start.",
                r#"{"container":"string","stem":"string","data?":"string","definitions?":"string"}"#,
                r#"{"id":"integer"}"#,
                r#"{"container":"/path/pakchunk510-Windows.utoc","stem":"e10","definitions":"/path/definitions"}"#,
            ),
            def(
                "campaign-evolved.import.progress",
                "Read a Campaign Evolved import's live stage, counts, losses and terminal error. REFUSED for an unknown id.",
                r#"{"id":"integer"}"#,
                r#"{"id":"integer","status":"running|done|failed","stage":"string","done":"integer","total":"integer","losses":"object","counts?":"object","error":"string|null","level":"string"}"#,
                r#"{"id":1}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            "campaign-evolved.content.import" => (|| {
                app.campaign_evolved_content_start(p.str("container")?, p.opt_str("data")?, p.opt_str("definitions")?)
                    .map_err(|e| err(code::REFUSED, e))
            })(),
            "campaign-evolved.import" => (|| {
                app.campaign_evolved_import_start(
                    p.str("container")?,
                    p.str("stem")?,
                    p.opt_str("data")?,
                    p.opt_str("definitions")?,
                )
                .map_err(|e| err(code::REFUSED, e))
            })(),
            "campaign-evolved.import.progress" => (|| {
                app.campaign_evolved_import_progress(p.u64("id")?)
                    .map_err(|e| err(code::REFUSED, e))
            })(),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn campaign_evolved_import_rejects_bad_params_and_unknown_job() {
        let mut provider = EvolvedImportApi;
        let mut app = App::new();
        let data = tempfile::tempdir().unwrap();
        app.set_data_root(data.path().to_path_buf());
        let bad = provider
            .call(&mut app, "campaign-evolved.import", &json!({"stem":"e10"}))
            .unwrap()
            .unwrap_err();
        assert_eq!(bad.code, code::INVALID_PARAMS);
        let unknown = provider
            .call(&mut app, "campaign-evolved.import.progress", &json!({"id": 999}))
            .unwrap()
            .unwrap_err();
        assert_eq!(unknown.code, code::REFUSED);
        let missing = provider
            .call(
                &mut app,
                "campaign-evolved.import",
                &json!({"container":"missing.utoc","stem":"e10","definitions":data.path().join("missing-definitions")}),
            )
            .unwrap()
            .unwrap_err();
        assert_eq!(missing.code, code::REFUSED);
        assert!(
            missing.message.to_lowercase().contains("definition"),
            "{}",
            missing.message
        );
    }

    #[test]
    fn campaign_evolved_content_import_refuses_missing_source_without_switching_data_root() {
        let mut provider = EvolvedImportApi;
        let mut app = App::new();
        let data = tempfile::tempdir().unwrap();
        let rejected_data = data.path().join("must-not-be-created");
        app.set_data_root(data.path().to_path_buf());
        let reply = provider.call(&mut app, "campaign-evolved.content.import",
            &json!({"container":data.path().join("missing.utoc"),"data":rejected_data})).unwrap().unwrap_err();
        assert_eq!(reply.code, code::REFUSED);
        assert_eq!(app.data_root(), data.path());
        assert!(!rejected_data.exists());
    }
}
