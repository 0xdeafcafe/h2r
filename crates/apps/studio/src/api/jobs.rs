//! Console jobs, shared with the window (docs/apps/studio/studio-console.md).

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::jobs::catalog_json;

pub struct JobApi;

impl Provider for JobApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::JOB_LIST,
                "The Run job forms and the jobs in this Studio session, oldest first",
                "{}",
                r#"{"catalog":"[{key,label,params}]","jobs":"[{id,key,label,state,started_at,log_path,last_seq,reason?}] (reason: why a failed job failed, one line)"}"#,
                "{}",
            ),
            def(
                m::JOB_START,
                "Start a catalogue job with the named fields of its form",
                r#"{"key":"string","params?":"object of form fields"}"#,
                r#"{"id":"integer"}"#,
                r#"{"key":"h2-help"}"#,
            ),
            def(
                m::JOB_STOP,
                "Request cancellation of a job by id",
                r#"{"id":"integer"}"#,
                r#"{"id":"integer"}"#,
                r#"{"id":1}"#,
            ),
            def(
                m::JOB_LOG,
                "Retained output after the supplied sequence number, oldest first",
                r#"{"id":"integer","after?":"integer"}"#,
                r#"{"first":"integer","next":"integer","lines":"[{seq,at,stream,text}]"}"#,
                r#"{"id":1,"after":0}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if !matches!(
            method,
            m::JOB_LIST | m::JOB_START | m::JOB_STOP | m::JOB_LOG
        ) {
            return None;
        }
        Some(call(app, method, &P(params)))
    }
}

fn call(app: &mut App, method: &str, p: &P<'_>) -> Reply {
    if matches!(method, m::JOB_LIST | m::JOB_LOG) {
        app.poll_jobs();
    }
    match method {
        m::JOB_LIST => Ok(json!({"catalog": catalog_json(), "jobs": app.jobs.list()})),
        m::JOB_START => {
            let key = p.str("key")?;
            let empty = json!({});
            let fields = p.0.get("params").unwrap_or(&empty);
            if !fields.is_object() {
                return Err(err(
                    code::INVALID_PARAMS,
                    "params must be an object of form fields",
                ));
            }
            let id = app
                .start_job(key, fields)
                .map_err(|e| err(code::REFUSED, e))?;
            Ok(json!({"id": id}))
        }
        m::JOB_STOP => {
            let id = p.u64("id")?;
            app.jobs.stop(id).map_err(|e| err(code::REFUSED, e))?;
            Ok(json!({"id": id}))
        }
        m::JOB_LOG => app
            .jobs
            .log(p.u64("id")?, p.opt_u64("after")?.unwrap_or(0))
            .map_err(|e| err(code::REFUSED, e)),
        _ => unreachable!(),
    }
}
