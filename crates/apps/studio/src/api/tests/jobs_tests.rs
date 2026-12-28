use super::*;

/// The Android debug key is reported, and an export or an import names
/// one absolute file on one line.
#[test]
fn device_signing_reports_the_debug_key_and_checks_what_an_ask_names() {
    let t = Temp::new("device-signing");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    let key = call(
        &mut api,
        &mut app,
        m::DEVICE_SIGNING,
        json!({"op": "status"}),
    );
    assert_eq!(key["op"], "status");
    assert!(
        Path::new(key["path"].as_str().unwrap()).ends_with(".android/debug.keystore"),
        "{key}"
    );
    match key["state"].as_str().unwrap() {
        "missing" => assert!(key["fingerprint"].is_null()),
        "unusable" => {
            assert!(key["fingerprint"].is_null());
            assert!(!key["why"].as_str().unwrap().is_empty());
        }
        "present" => {
            let fingerprint = key["fingerprint"].as_str().unwrap();
            assert_eq!(fingerprint.len(), 64);
            assert!(
                fingerprint
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            );
            assert_eq!(key["from"].as_str().unwrap().len(), 10);
            assert_eq!(key["until"].as_str().unwrap().len(), 10);
            assert!(key["why"].is_null());
        }
        other => panic!("state {other}"),
    }
    for params in [
        json!({"op": "export"}),
        json!({"op": "import", "path": ""}),
        json!({"op": "export", "path": "relative.keystore"}),
        json!({"op": "import", "path": "a\nb"}),
        json!({"op": "copy"}),
        json!({"op": "status", "path": "x"}),
        json!({"op": "import", "path": "x", "extra": 1}),
        json!({}),
    ] {
        let code = code_of(api.call(&mut app, m::DEVICE_SIGNING, params.clone()));
        assert_eq!(code, code::INVALID_PARAMS, "{params}");
    }
    assert!(!t.path("quest-debug.keystore").exists());
}

/// An export or an import of the debug key is the owner's: the call
/// checks the file and puts it to review, only the window's Accept moves
/// the key, and a file that changed since the ask is refused.
#[cfg(target_os = "macos")]
#[test]
fn device_signing_asks_the_owner_before_the_debug_key_moves() {
    use crate::app::review::State;
    use crate::device_build::android_key;
    use std::path::Path;
    let t = Temp::new("device-signing-ask");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    // This test's own key: never the user's.
    let key = t.path("home/.android/debug.keystore");
    let _own_key = android_key::use_key_for_test(key.clone());
    let (a, b, c) = (
        android_key::test_keystore(&t.0, "a", "android"),
        android_key::test_keystore(&t.0, "b", "android"),
        android_key::test_keystore(&t.0, "c", "android"),
    );
    let ask = |api: &mut Api, app: &mut App, op: &str, path: &Path| {
        call(
            api,
            app,
            m::DEVICE_SIGNING,
            json!({"op": op, "path": path.display().to_string()}),
        )
    };
    let get =
        |api: &mut Api, app: &mut App, id: u64| call(api, app, m::REVIEW_GET, json!({"id": id}));
    // No key on this Mac: an import waits for the owner and moves nothing.
    let asked = ask(&mut api, &mut app, "import", &b);
    let id = asked["review"].as_u64().unwrap();
    assert_eq!(
        (asked["op"].as_str(), asked["state"].as_str()),
        (Some("import"), Some("pending"))
    );
    assert_eq!(
        asked["fingerprint"],
        android_key::read(&b).unwrap().fingerprint
    );
    let item = &asked["item"];
    assert_eq!(
        (item["kind"].as_str(), item["target"]["device_key"].as_str()),
        (Some("device_key"), Some("import"))
    );
    assert_eq!(Path::new(item["target"]["path"].as_str().unwrap()), b);
    assert!(!key.exists());
    // No call gives it a verdict, and no review.add puts one up by hand.
    for verdict in ["accepted", "changes_asked", "discarded"] {
        let e = api
            .call(
                &mut app,
                m::REVIEW_RESOLVE,
                json!({"id": id, "verdict": verdict, "comment": "go on"}),
            )
            .unwrap_err();
        assert_eq!(e.code, code::REFUSED, "{verdict}");
        assert!(e.to_string().contains("History"), "{e}");
    }
    let by_hand = json!({
        "kind": "device_key",
        "title": "key",
        "note": "",
        "target": {"device_key": "import", "path": b.display().to_string(), "fingerprint": "0".repeat(64)},
    });
    assert_eq!(
        code_of(api.call(&mut app, m::REVIEW_ADD, by_hand)),
        code::INVALID_PARAMS
    );
    assert!(!key.exists());
    // The next session still holds the question, and the owner's Accept
    // in the window does the import.
    drop(app);
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    assert_eq!(get(&mut api, &mut app, id)["state"], "pending");
    let line = app.review_resolve(id, State::Accepted, None).unwrap();
    assert!(line.contains(&format!("is {}'s", host_shell::words::this_computer())), "{line}");
    assert_eq!(std::fs::read(&key).unwrap(), std::fs::read(&b).unwrap());
    let status = call(
        &mut api,
        &mut app,
        m::DEVICE_SIGNING,
        json!({"op": "status"}),
    );
    assert_eq!(Path::new(status["path"].as_str().unwrap()), key);
    assert_eq!(
        status["fingerprint"],
        android_key::read(&b).unwrap().fingerprint
    );
    // The file that is this Mac's key already is no question.
    assert_eq!(ask(&mut api, &mut app, "import", &b)["done"], true);
    // One that changed since its ask is refused at Accept, and the item
    // stays open.
    let asked = ask(&mut api, &mut app, "import", &a);
    let stale = asked["review"].as_u64().unwrap();
    std::fs::write(&a, std::fs::read(&c).unwrap()).unwrap();
    let refused = app
        .review_resolve(stale, State::Accepted, None)
        .unwrap_err();
    assert!(refused.contains("changed since"), "{refused}");
    assert_eq!(get(&mut api, &mut app, stale)["state"], "pending");
    assert_eq!(std::fs::read(&key).unwrap(), std::fs::read(&b).unwrap());
    // Asked again as it is now, it is accepted; the key that was there is
    // kept beside it.
    let asked = ask(&mut api, &mut app, "import", &a);
    let again = asked["review"].as_u64().unwrap();
    app.review_resolve(again, State::Accepted, None).unwrap();
    assert_eq!(get(&mut api, &mut app, again)["state"], "accepted");
    assert_eq!(std::fs::read(&key).unwrap(), std::fs::read(&c).unwrap());
    let backup = key.with_file_name("debug.keystore.backup");
    assert_eq!(std::fs::read(&backup).unwrap(), std::fs::read(&b).unwrap());
    // An export waits too. A destination inside Git is refused when asked,
    // one in a folder that is not there fails, and Discard writes nothing.
    std::fs::create_dir_all(t.path("repo/.git")).unwrap();
    let in_git = t.path("repo/quest.keystore");
    assert_eq!(
        code_of(api.call(
            &mut app,
            m::DEVICE_SIGNING,
            json!({"op": "export", "path": in_git.display().to_string()})
        )),
        code::REFUSED
    );
    let nowhere = t.path("nowhere/quest.keystore");
    assert_eq!(
        code_of(api.call(
            &mut app,
            m::DEVICE_SIGNING,
            json!({"op": "export", "path": nowhere.display().to_string()})
        )),
        code::FAILED
    );
    std::fs::create_dir_all(t.path("out")).unwrap();
    let to = t.path("out/quest-debug.keystore");
    let asked = ask(&mut api, &mut app, "export", &to);
    let export = asked["review"].as_u64().unwrap();
    assert_eq!(asked["item"]["target"]["device_key"], "export");
    assert!(!to.exists());
    app.review_resolve(export, State::Discarded, None).unwrap();
    assert!(!to.exists());
    let asked = ask(&mut api, &mut app, "export", &to);
    let export = asked["review"].as_u64().unwrap();
    app.review_resolve(export, State::Accepted, None).unwrap();
    assert_eq!(std::fs::read(&to).unwrap(), std::fs::read(&c).unwrap());
}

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

#[test]
fn device_build_preview_selects_only_fixed_recipes_without_launching() {
    let mut app = App::new();
    let temp = Temp::new("device-preview");
    app.device_build.program = Some(temp.path("no-program"));
    let mut api = Api::new();
    let method = m::DEVICE_BUILD;
    for target in ["ios", "tvos", "quest", "quest-viewer", "xbox"] {
        for action in ["build", "install", "run", "debug"] {
            let params = json!({"op":"preview","target":target,"action":action});
            let reply = call(&mut api, &mut app, method, params);
            let recipe = match action {
                "build" => format!("just {target}"),
                _ => format!("just {target}-{action}"),
            };
            assert_eq!(reply["command"], recipe);
            assert!(
                Path::new(reply["checkout"].as_str().unwrap())
                    .join("justfile")
                    .is_file()
            );
        }
    }
    let device = call(
        &mut api,
        &mut app,
        method,
        json!({
            "op":"preview","target":"ios","action":"install","device":"Ana's iPhone",
            "iso":"My Discs/h2.iso","mappack":"off"
        }),
    );
    assert_eq!(
        device["command"],
        r"just ios-install 'device=Ana'\''s iPhone' 'iso=My Discs/h2.iso' mappack=off"
    );
    for params in [
        json!({}),
        json!({"op":"preview","target":"ios"}),
        json!({"op":"open"}),
        json!({"op":"open","target":"ios","action":"install"}),
        json!({"op":"preview","target":"xbox","action":"setup"}),
        json!({"op":"preview","target":"quest","action":"setup","device":"usb"}),
        json!({"op":"preview","target":"ios","action":"build","team":"BAD"}),
        json!({"op":"preview","target":"ios","action":"build","team":"012345678?"}),
        json!({"op":"preview","target":"tvos","action":"run","team":"ABC1234567"}),
        json!({"op":"preview","target":"quest","action":"build","team":"ABC1234567"}),
        json!({"op":"preview","target":"xbox","action":"build","signing_dir":"/unsafe"}),
        json!({"op":"start","target":"xbox","action":"build","signing_dir":"/unsafe"}),
        json!({"op":"start","target":"xbox","action":"build","keys":"/unsafe"}),
        json!({"op":"preview","target":"ios","action":"install","external":true,"halo3":"/h3.iso"}),
        json!({"op":"preview","target":"tvos","action":"build","halo1":"relative.iso"}),
        json!({"op":"preview","target":"quest","action":"data","halo1":"/h1.iso"}),
        json!({"op":"start","target":"ios","action":"shell"}),
        json!({"op":"start","target":"other","action":"install"}),
        json!({"op":"start","target":"quest-viewer","action":"build","iso":"disc.iso"}),
        json!({"op":"preview","target":"ios","action":"run","iso":"disc.iso"}),
        json!({"op":"preview","target":"quest","action":"debug","device":"hello\nthere"}),
        json!({"op":"preview","target":"tvos","action":"install","device":"--help"}),
        json!({"op":"preview","target":"xbox","action":"build","device":"192.0.2.1"}),
        json!({"op":"preview","target":"xbox","action":"install","ip":"192.0.2.1"}),
        json!({"op":"preview","target":"xbox","action":"data"}),
        json!({"op":"preview","target":"quest-viewer","action":"data"}),
        json!({"op":"preview","target":"quest","action":"data","iso":"disc.iso"}),
        json!({"op":"preview","target":"quest","action":"data","mappack":"off"}),
        json!({"op":"preview","target":"ios","action":"data","external":true}),
        json!({"op":"preview","target":"xbox","action":"build","external":true}),
        json!({"op":"preview","target":"ios","action":"install","external":"true"}),
        json!({"op":"preview","target":"tvos","action":"build","external":true,"mappack":"off"}),
        json!({"op":"preview","target":"quest","action":"reload","screen":"kit.example.yaml"}),
        json!({"op":"preview","target":"quest-viewer","action":"reload","screen":"kit.example.yaml"}),
        json!({"op":"preview","target":"ios","action":"reload"}),
        json!({"op":"preview","target":"tvos","action":"reload","screen":"bad.yml"}),
        json!({"op":"preview","target":"tvos","action":"reload","screen":"a..b.yaml"}),
        json!({"op":"preview","target":"tvos","action":"reload","screen":"kit.example.yaml","iso":"disc.iso"}),
        json!({"op":"preview","target":"ios","action":"reload","screen":"kit.example.yaml","mappack":"off"}),
        json!({"op":"preview","target":"xbox","action":"run","screen":"kit.example.yaml"}),
        json!({"op":"status","action":"install"}),
        json!({"op":"start","command":"echo untrusted"}),
        json!({"op":"cancel"}),
    ] {
        assert_eq!(
            code_of(api.call(&mut app, method, params)),
            code::INVALID_PARAMS
        );
    }
    let status = call(&mut api, &mut app, method, json!({"op":"status"}));
    assert_eq!(status["state"], "idle");
    assert_eq!(status["id"], 0);
    assert_eq!(status["log"], json!([]));
}

#[test]
fn device_build_opens_without_running_and_keeps_setup_local() {
    let mut app = App::new();
    let temp = Temp::new("device-setup");
    app.device_build.program = Some(temp.path("no-program"));
    let mut api = Api::new();
    let method = m::DEVICE_BUILD;
    for target in ["ios", "tvos", "quest", "quest-viewer"] {
        let reply = call(
            &mut api,
            &mut app,
            method,
            json!({"op":"open","target":target}),
        );
        assert_eq!(reply["opened"], target);
        assert_eq!(app.device_build.open_target.take().unwrap().name(), target);
        let mut params = json!({"op":"preview","target":target,"action":"setup"});
        let preview = call(&mut api, &mut app, method, params.clone());
        assert_eq!(preview["command"], format!("just {target}-setup"));
        params["op"] = json!("start");
        assert_eq!(code_of(api.call(&mut app, method, params)), code::REFUSED);
    }
    let signed = call(
        &mut api,
        &mut app,
        method,
        json!({"op":"preview","target":"tvos","action":"install","team":"ABC1234567"}),
    );
    assert_eq!(signed["command"], "just tvos-install team=ABC1234567");
    #[cfg(unix)]
    for target in ["ios", "tvos", "quest", "xbox"] {
        let preview = call(
            &mut api,
            &mut app,
            method,
            json!({"op":"preview","target":target,"action":"build","mappack":"off","halo1":"/h1.iso","halo3":"/h3.iso"}),
        );
        assert_eq!(
            preview["command"],
            format!("just {target} mappack=off halo1=/h1.iso halo3=/h3.iso")
        );
    }
    assert_eq!(app.device_build.id, 0);
}

#[test]
fn device_build_separates_apple_content_and_limits_xbox_deployment() {
    let mut app = App::new();
    let temp = Temp::new("device-console");
    app.device_build.program = Some(temp.path("no-program"));
    let mut api = Api::new();
    let method = m::DEVICE_BUILD;
    let quest = call(
        &mut api,
        &mut app,
        method,
        json!({
            "op":"preview", "target":"quest", "action":"data", "device":"usb"
        }),
    );
    assert_eq!(quest["command"], "just quest-data device=usb");
    for target in ["ios", "tvos"] {
        for (params, suffix) in [
            (
                json!({"op":"preview","target":target,"action":"build","iso":"disc.iso","external":true}),
                " iso=disc.iso maps=external",
            ),
            (
                json!({"op":"preview","target":target,"action":"install","device":"TV","iso":"disc.iso","external":true}),
                "-install device=TV iso=disc.iso maps=external",
            ),
            (
                json!({"op":"preview","target":target,"action":"data","device":"TV","iso":"disc.iso","mappack":"pack.iso"}),
                "-data device=TV iso=disc.iso mappack=pack.iso",
            ),
        ] {
            let result = call(&mut api, &mut app, method, params);
            assert_eq!(result["command"], format!("just {target}{suffix}"));
        }
    }
    // Exercise the real refusal path without changing process-wide variables
    // or ever addressing the developer's console.
    let configured = std::env::var("H2_XBOX").unwrap_or_default();
    let other = if configured == "192.0.2.1" {
        "192.0.2.2"
    } else {
        "192.0.2.1"
    };
    for action in ["build", "install", "run", "debug", "reload"] {
        let mut params = json!({"op":"preview","target":"xbox","action":action});
        let mut command = String::from("just xbox");
        if action != "build" {
            params["device"] = json!(other);
            command.push_str(&format!("-{action} ip={other}"));
        }
        if matches!(action, "build" | "install") {
            params["iso"] = json!("disc.iso");
            params["mappack"] = json!("off");
            command.push_str(" iso=disc.iso mappack=off");
        }
        if action == "reload" {
            params["screen"] = json!("content/ui/screens/kit.example.yaml");
            command.push_str(" screen=content/ui/screens/kit.example.yaml");
        }
        let result = call(&mut api, &mut app, method, params.clone());
        assert_eq!(result["command"], command);
        if action != "build" {
            params["op"] = json!("start");
            let error = api.call(&mut app, method, params).unwrap_err();
            assert_eq!(error.code, code::REFUSED);
            assert!(error.message.contains("H2_XBOX"));
        }
    }
    assert_eq!(app.device_build.id, 0);
}

#[test]
fn device_build_reload_accepts_one_local_screen_only_for_apple_and_xbox() {
    let mut app = App::new();
    let temp = Temp::new("device-reload");
    app.device_build.program = Some(temp.path("no-program"));
    let mut api = Api::new();
    let method = m::DEVICE_BUILD;
    for target in ["ios", "tvos"] {
        let preview = call(
            &mut api,
            &mut app,
            method,
            json!({
                "op":"preview", "target":target, "action":"reload", "device":"Living Room",
                "screen":"content/ui/screens/kit.example.yaml"
            }),
        );
        assert_eq!(
            preview["command"],
            format!(
                "just {target}-reload 'device=Living Room' screen=content/ui/screens/kit.example.yaml"
            )
        );
    }
    for screen in [
        "content/ui/design.yaml",
        "content/ui/screens/../design.yaml",
        "other.yaml",
    ] {
        let error = api
            .call(
                &mut app,
                method,
                json!({
                    "op":"start", "target":"ios", "action":"reload", "screen":screen
                }),
            )
            .unwrap_err();
        assert_eq!(error.code, code::REFUSED);
        assert!(error.message.contains("content/ui/screens"));
    }
    assert_eq!(app.device_build.id, 0);
}

#[cfg(unix)]
#[test]
fn device_build_streams_bounded_output_and_only_cancels_the_current_job() {
    use std::time::{Duration, Instant};
    let temp = Temp::new("device-build");
    let mut app = App::new();
    app.device_build.program = Some(program(
        &temp,
        r#"
        case "$1" in
          quest-debug) echo 'following'; exec sleep 30 ;;
          tvos-install) printf '%s\n' "$# $2" ;;
          ios-reload) printf '%s\n' "$@" ;;
          ios) i=0; while [ "$i" -lt 240 ]; do echo "line $i"; i=$((i+1)); done; exit 7 ;;
          *) exit 1 ;;
        esac
    "#,
    ));
    let mut api = Api::new();
    let method = m::DEVICE_BUILD;
    let finish = |api: &mut Api, app: &mut App| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.device_build.busy() {
            app.poll_jobs();
            assert!(Instant::now() < deadline, "job never finished");
            std::thread::yield_now();
        }
        call(api, app, method, json!({"op":"status"}))
    };
    let first = call(
        &mut api,
        &mut app,
        method,
        json!({
            "op":"start","target":"tvos","action":"install","device":"TV $(echo anything)"
        }),
    );
    assert_eq!(first["state"], "running");
    let done = finish(&mut api, &mut app);
    assert_eq!(done["state"], "succeeded");
    assert_eq!(done["log"], json!(["2 device=TV $(echo anything)"]));
    let reload = call(
        &mut api,
        &mut app,
        method,
        json!({
            "op":"start","target":"ios","action":"reload","device":"My iPad",
            "screen":"content/ui/screens/kit.example.yaml"
        }),
    );
    assert_eq!(reload["action"], "reload");
    let done = finish(&mut api, &mut app);
    assert_eq!(done["state"], "succeeded");
    assert_eq!(
        done["log"],
        json!([
            "ios-reload",
            "device=My iPad",
            "screen=content/ui/screens/kit.example.yaml"
        ])
    );
    let start = json!({"op":"start","target":"quest","action":"debug"});
    let next = call(&mut api, &mut app, method, start.clone());
    assert_ne!(next["id"], first["id"]);
    assert_eq!(code_of(api.call(&mut app, method, start)), code::REFUSED);
    let cancel = |job: &Value| json!({"op":"cancel","id":job["id"]});
    assert_eq!(
        code_of(api.call(&mut app, method, cancel(&first))),
        code::REFUSED
    );
    let stopping = call(&mut api, &mut app, method, cancel(&next));
    assert_eq!(stopping["state"], "cancelling");
    assert_eq!(finish(&mut api, &mut app)["state"], "cancelled");

    call(
        &mut api,
        &mut app,
        method,
        json!({"op":"start","target":"ios","action":"build"}),
    );
    let failed = finish(&mut api, &mut app);
    assert_eq!(failed["state"], "failed");
    let log = failed["log"].as_array().unwrap();
    assert_eq!(log.len(), 200);
    assert_eq!(log[198], "line 239");
    assert!(log[199].as_str().unwrap().contains("exited"));
}

#[test]
fn device_build_resolves_destinations_and_carries_imports_from_the_last_lookup() {
    use crate::device_build::{Carry, CarryGame};
    use crate::device_discovery::{Content, Found, parse_devicectl};
    let mut app = App::new();
    let temp = Temp::new("device-found");
    app.device_build.program = Some(temp.path("no-program"));
    let mut api = Api::new();
    let method = m::DEVICE_BUILD;
    let preview = |api: &mut Api, app: &mut App, extra: Value| {
        let mut params = json!({"op":"preview","target":"ios","action":"run"});
        params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        api.call(app, method, params)
    };
    // Carry needs a lookup first.
    assert_eq!(
        code_of(preview(&mut api, &mut app, json!({"action":"install","carry":true}))),
        code::REFUSED
    );
    let devices = parse_devicectl(
        r#"{"result":{"devices":[
         {"identifier":"A","deviceProperties":{"name":"Phone"},
          "hardwareProperties":{"deviceType":"iPhone","platform":"iOS","udid":"UDID-A"},
          "connectionProperties":{"pairingState":"paired","tunnelState":"connected"}},
         {"identifier":"B","deviceProperties":{"name":"Old Pad"},
          "hardwareProperties":{"deviceType":"iPad","platform":"iOS","udid":"UDID-B"},
          "connectionProperties":{"pairingState":"paired","tunnelState":"unavailable"}}]}}"#,
    )
    .unwrap();
    let halo3 = temp.path("disc images/halo3.iso");
    let carry = Carry { game: CarryGame::Halo3, iso: halo3.clone(), levels: 3 };
    app.device_build.scan.set_for_test(Found {
        devices,
        content: vec![Content {
            label: "Halo 3 levels in the tag store (3)".into(),
            game: "Halo 3".into(),
            origin: "store",
            path: "/data/tags/halo3/levels".into(),
            slot: None,
            carry: Some(carry),
            unavailable: None,
            levels: vec!["a".into(), "b".into(), "c".into()],
            custom: None,
        }],
        apple_listed: true,
        notes: Vec::new(),
        data: "/data".into(),
    });
    // Single: blank takes the one available device by UDID; a name resolves too.
    let reply = preview(&mut api, &mut app, json!({})).unwrap();
    assert_eq!(reply["command"], "just ios-run device=UDID-A");
    let reply = preview(&mut api, &mut app, json!({"device":"Phone"})).unwrap();
    assert_eq!(reply["command"], "just ios-run device=UDID-A");
    // Stale: unavailable or no longer listed.
    for device in ["Old Pad", "Gone"] {
        assert_eq!(code_of(preview(&mut api, &mut app, json!({"device":device}))), code::REFUSED);
    }
    // Build takes no destination and is not checked.
    let reply = preview(&mut api, &mut app, json!({"action":"build","carry":true})).unwrap();
    let halo3 = halo3.to_str().unwrap().replace('\'', "'\\''");
    assert_eq!(reply["command"], format!("just ios 'halo3={halo3}'"));
    // A Separate ISO build cannot carry levels.
    assert_eq!(
        code_of(preview(&mut api, &mut app, json!({"action":"build","external":true,"carry":true}))),
        code::INVALID_PARAMS
    );
}

#[test]
fn device_build_sends_custom_maps_the_last_lookup_found_and_refuses_stale_or_missing_ones() {
    use crate::device_discovery::{Found, detect_content};
    let mut app = App::new();
    let temp = Temp::new("device-custom");
    app.device_build.program = Some(temp.path("no-program"));
    let mut api = Api::new();
    let data = temp.path("custom data");
    for (name, map, recorded) in [
        ("courtyard", "a whole map", "a whole map"),
        ("stale", "edited since", "the map as saved"),
    ] {
        let dir = data.join("maps").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{name}.map")), map).unwrap();
        let sha = content_hash::Sha256::of(recorded.as_bytes());
        std::fs::write(
            dir.join("manifest.toml"),
            format!("[package]\nformat = 1\nname = \"{name}\"\ntool = \"studio\"\n\n[base]\nmap = \"{name}\"\nderived = true\n\n[[patch]]\nfile = \"{name}.map\"\nsha256 = \"{sha}\"\n"),
        )
        .unwrap();
    }
    let preview = |api: &mut Api, app: &mut App, extra: Value| {
        let mut params = json!({"op":"preview","target":"xbox","action":"build"});
        params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        api.call(app, m::DEVICE_BUILD, params)
    };
    // Custom maps need a look first.
    assert_eq!(code_of(preview(&mut api, &mut app, json!({"custom":["courtyard"]}))), code::REFUSED);
    app.device_build.scan.set_for_test(Found {
        content: detect_content(&data, &[]),
        data: data.clone(),
        ..Default::default()
    });
    let alone = preview(&mut api, &mut app, json!({"custom":["courtyard"]})).unwrap();
    let alone = alone["command"].as_str().unwrap();
    let data = data.to_str().unwrap().replace('\'', "'\\''");
    assert_eq!(alone, format!("just xbox custom=courtyard 'customdata={data}'"));
    let halo1 = temp.path("disc images/halo1.iso");
    let mixed = preview(&mut api, &mut app, json!({"custom":["courtyard"],"halo1":halo1})).unwrap();
    let halo1 = halo1.to_str().unwrap().replace('\'', "'\\''");
    assert_eq!(mixed["command"], format!("just xbox 'halo1={halo1}' custom=courtyard 'customdata={data}'"));
    // Missing from the look, or stale since its manifest: refused with why.
    for name in ["gone", "stale"] {
        assert_eq!(code_of(preview(&mut api, &mut app, json!({"custom":[name]}))), code::REFUSED, "{name}");
    }
    // Not a list, a recipe without content, a Separate ISO build.
    assert_eq!(code_of(preview(&mut api, &mut app, json!({"custom":"courtyard"}))), code::INVALID_PARAMS);
    assert_eq!(
        code_of(preview(&mut api, &mut app, json!({"action":"run","custom":["courtyard"]}))),
        code::INVALID_PARAMS
    );
    assert_eq!(
        code_of(preview(&mut api, &mut app, json!({"target":"ios","external":true,"custom":["courtyard"]}))),
        code::INVALID_PARAMS
    );
}

#[cfg(unix)]
#[test]
fn device_build_apple_data_needs_an_external_app_and_reports_staged_files() {
    use std::time::{Duration, Instant};
    let temp = Temp::new("device-data");
    let mut app = App::new();
    app.device_build.program = Some(program(
        &temp,
        r#"
        case "$1" in
          ios-install|ios-data) exit 0 ;;
          *) exit 1 ;;
        esac
    "#,
    ));
    let mut api = Api::new();
    let method = m::DEVICE_BUILD;
    let finish = |api: &mut Api, app: &mut App| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.device_build.busy() {
            app.poll_jobs();
            assert!(Instant::now() < deadline, "job never finished");
            std::thread::yield_now();
        }
        call(api, app, method, json!({"op":"status"}))
    };
    let data = json!({"op":"start","target":"ios","action":"data","device":"Pad","iso":"disc.iso"});
    let with = |mode: &str| {
        let mut p = data.clone();
        p["installed"] = json!(mode);
        p
    };
    // Studio did not install the app: the caller says how it was built.
    let why = api.call(&mut app, method, data.clone()).unwrap_err();
    assert_eq!(why.code, code::REFUSED);
    assert!(why.message.contains("ISO in Files"), "{}", why.message);
    // A Bundled app ignores transferred files: refused, not a success.
    let why = api.call(&mut app, method, with("bundled")).unwrap_err();
    assert_eq!(why.code, code::REFUSED);
    assert!(why.message.contains("ignores transferred files"), "{}", why.message);
    for bad in [
        with("maybe"),
        json!({"op":"preview","target":"ios","action":"install","installed":"external"}),
        json!({"op":"preview","target":"quest","action":"data","installed":"external"}),
    ] {
        assert_eq!(code_of(api.call(&mut app, method, bad)), code::INVALID_PARAMS);
    }
    // An external app: the job stages the files, which is not acceptance.
    assert_eq!(call(&mut api, &mut app, method, with("external"))["state"], "running");
    let done = finish(&mut api, &mut app);
    assert_eq!(done["state"], "succeeded");
    assert_eq!(done["outcome"], "staged");
    // A Bundled install from this Studio answers for the device, over the caller.
    let install = json!({"op":"start","target":"ios","action":"install","device":"Pad"});
    call(&mut api, &mut app, method, install.clone());
    assert_eq!(finish(&mut api, &mut app)["outcome"], Value::Null);
    assert_eq!(code_of(api.call(&mut app, method, with("external"))), code::REFUSED);
    // An external install from here: data needs no word from the caller.
    let mut external = install;
    external["external"] = json!(true);
    call(&mut api, &mut app, method, external);
    finish(&mut api, &mut app);
    call(&mut api, &mut app, method, data);
    assert_eq!(finish(&mut api, &mut app)["outcome"], "staged");
}
