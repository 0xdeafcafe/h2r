use super::*;

#[test]
fn job_methods_expose_forms_and_validate_requests() {
    let t = Temp::new("job-methods");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    let forms = call(&mut api, &mut app, m::JOB_LIST, json!({}));
    assert!(forms["jobs"].as_array().unwrap().is_empty());
    assert!(
        forms["catalog"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["key"] == "h2-help")
    );
    for params in [
        json!({}),
        json!({"key": 2}),
        json!({"key":"h2-help","params":[]}),
    ] {
        assert_eq!(
            code_of(api.call(&mut app, m::JOB_START, params)),
            code::INVALID_PARAMS
        );
    }
    for (method, params) in [
        (m::JOB_START, json!({"key":"missing"})),
        (
            m::JOB_START,
            json!({"key":"h2-help","params":{"unknown":"field"}}),
        ),
        (m::JOB_LOG, json!({"id":999})),
        (m::JOB_STOP, json!({"id":999})),
    ] {
        assert_eq!(code_of(api.call(&mut app, method, params)), code::REFUSED);
    }
    let jobs = call(&mut api, &mut app, m::JOB_LIST, json!({}));
    assert!(jobs["jobs"].as_array().unwrap().is_empty());
}

#[cfg(unix)]
fn program(t: &Temp, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = t.path("fixture-h2");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    path
}

#[cfg(unix)]
fn wait_for(api: &mut Api, app: &mut App, id: u64, state: &str) {
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let response = call(api, app, m::JOB_LIST, json!({}));
        let job = response["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|j| j["id"] == id)
            .unwrap();
        if job["state"] == state {
            return;
        }
        assert!(Instant::now() < deadline, "wanted {state}: {job}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(unix)]
#[test]
fn child_streams_finish_before_terminal_state_and_errors_reach_problems() {
    let t = Temp::new("job-streams");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    app.jobs.set_program(program(
        &t,
        "echo 'checking'\necho 'error: invalid fixture' >&2\nexit 1",
    ));
    let mut api = Api::new();
    let started = call(&mut api, &mut app, m::JOB_START, json!({"key":"h2-help"}));
    let id = started["id"].as_u64().unwrap();
    wait_for(&mut api, &mut app, id, "failed");
    let log = call(&mut api, &mut app, m::JOB_LOG, json!({"id":id}));
    let lines = log["lines"].as_array().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l["stream"] == "stdout" && l["text"] == "checking")
    );
    let message = "error: invalid fixture";
    assert!(
        lines
            .iter()
            .any(|l| l["stream"] == "stderr" && l["text"] == message)
    );
    let cursor = lines.last().unwrap()["seq"].as_u64().unwrap();
    let tail = call(
        &mut api,
        &mut app,
        m::JOB_LOG,
        json!({"id": id,"after": cursor}),
    );
    assert!(tail["lines"].as_array().unwrap().is_empty());
    let problems = call(
        &mut api,
        &mut app,
        m::PROBLEMS_LIST,
        json!({"source":"build"}),
    );
    assert!(
        problems["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["severity"] == "error"
                && p["message"].as_str().unwrap().contains("invalid fixture"))
    );
}

#[cfg(unix)]
#[test]
fn api_stops_the_child_and_keeps_its_log() {
    let t = Temp::new("job-stop");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    app.jobs.set_program(program(&t, "exec sleep 60"));
    let mut api = Api::new();
    let started = call(&mut api, &mut app, m::JOB_START, json!({"key":"h2-help"}));
    let id = started["id"].as_u64().unwrap();
    assert_eq!(
        call(&mut api, &mut app, m::JOB_STOP, json!({"id":id})),
        started
    );
    wait_for(&mut api, &mut app, id, "stopped");
    let tail = call(&mut api, &mut app, m::JOB_LOG, json!({"id":id}));
    assert!(tail["lines"].is_array());
}

#[test]
fn a_queued_studio_job_can_be_stopped_before_its_first_tick() {
    let t = Temp::new("job-queued");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    let started = call(
        &mut api,
        &mut app,
        m::JOB_START,
        json!({"key":"check-package"}),
    );
    call(&mut api, &mut app, m::JOB_STOP, started.clone());
    let jobs = call(&mut api, &mut app, m::JOB_LIST, json!({}));
    assert_eq!(jobs["jobs"][0]["id"], started["id"]);
    assert_eq!(jobs["jobs"][0]["state"], "stopped");
    let log = call(&mut api, &mut app, m::JOB_LOG, started);
    assert!(
        !log["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["stream"] == "stdout")
    );
}
