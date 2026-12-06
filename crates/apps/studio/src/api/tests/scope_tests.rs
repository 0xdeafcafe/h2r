//! The agent session's scope, the "Scoped read" slice
//! (docs/apps/studio/studio-agent.md, "Fence 3: the scope", "Slices and
//! proofs"): the agent listener binds every connection, admits only the
//! methods on `scope::ADMITTED` inside the session's project, and
//! journals each verdict; the ordinary socket is unchanged.

use std::io::{BufRead, BufReader, Write as _};
use std::sync::mpsc::Receiver;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use agent_proto::{CallError, Client, RpcError};
use studio_proto::cli::Env;

use super::*;
use crate::api::scope::{ADMITTED, Grant, Grants, Mode};

/// A window with both listeners: the ordinary socket and the agent
/// listener beside it, one queue.
struct Studio {
    app: App,
    api: Api,
    rx: Receiver<server::Incoming>,
    ordinary: PathBuf,
    agent: PathBuf,
    _listeners: (server::Listener, server::Listener),
}

impl Studio {
    fn new(t: &Temp, app: App, api: Api) -> Self {
        let ordinary = t.path("o.sock");
        let agent = t.path("a.sock");
        let (l, rx) = server::listen(&ordinary).unwrap();
        let a = l.agent(&agent, api.grants()).unwrap();
        Studio {
            app,
            api,
            rx,
            ordinary,
            agent,
            _listeners: (l, a),
        }
    }

    /// The window's loop between frames until `h` is done, then its
    /// answer.
    fn finish<T>(&mut self, h: JoinHandle<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !h.is_finished() {
            self.api.pump(&mut self.app, &self.rx);
            assert!(Instant::now() < deadline, "the call was not answered");
            std::thread::sleep(Duration::from_millis(2));
        }
        h.join().unwrap()
    }

    /// Issues a grant of `project` to `session` for ten minutes.
    fn grant(&self, session: &str, project: &[&str]) -> String {
        self.api
            .grants()
            .issue(Grant {
                session: session.into(),
                project: project.iter().map(|s| s.to_string()).collect(),
                mode: Mode::Edit,
                ttl: Duration::from_secs(600),
            })
            .unwrap()
    }

    /// A connection to the agent listener, bound with `token`.
    fn bound(&self, token: &str) -> Client {
        let mut c = connect(&self.agent);
        let answer = studio_proto::cli::bind(&mut c, token).unwrap().unwrap();
        assert_eq!(answer["mode"], "edit", "{answer}");
        c
    }

    /// `calls` on `c`, in order, answered by the window's loop.
    fn calls(&mut self, mut c: Client, calls: Vec<(&'static str, Value)>) -> Vec<Result<Value, CallError>> {
        let h = std::thread::spawn(move || {
            calls.into_iter().map(|(m, p)| c.call(m, p)).collect::<Vec<_>>()
        });
        self.finish(h)
    }
}

fn connect(sock: &Path) -> Client {
    let c = studio_proto::cli::connect(sock).unwrap();
    c.set_timeout(Some(Duration::from_secs(30))).unwrap();
    c
}

/// A second local package beside `project_tree`'s `mine`: another
/// session's project.
fn theirs(t: &Temp) {
    let package = t.path("data/packages/theirs");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(
        package.join("package.toml"),
        "[package]\nformat = 1\nid = \"theirs\"\nname = \"Theirs\"\n[[item]]\nkind = \"map\"\nsource = \"map.toml\"\nmaps = \"all\"\n",
    )
    .unwrap();
    std::fs::write(
        package.join("map.toml"),
        "name = \"theirs\"\nmode = \"onto\"\nbase = \"example\"\n",
    )
    .unwrap();
}

/// One run of the common client (`h2 studio` or `h2-editor call`) on its
/// own thread: the studio's answer and what it printed.
type Ran = Result<(Result<(), RpcError>, String), String>;

fn cli(prog: &'static str, env: Env, args: &[&str]) -> JoinHandle<Ran> {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let r = studio_proto::cli::exec(prog, args, &env, &mut out, &mut std::io::empty())
            .map_err(|e| format!("{e:#}"))?;
        Ok((r, String::from_utf8(out).unwrap()))
    })
}

/// A refusal's `data.why` and message.
fn why(r: &Result<Value, CallError>) -> (String, String) {
    match r {
        Err(CallError::Rpc(e)) => why_of(e),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn why_of(e: &RpcError) -> (String, String) {
    assert_eq!(e.code, code::REFUSED, "{e:?}");
    let data = e.data.as_ref().unwrap_or_else(|| panic!("{e:?}"));
    assert_eq!(data["scope"], "agent", "{e:?}");
    (data["why"].as_str().unwrap().to_owned(), e.message.clone())
}

/// The connection was closed: the next call gets no answer.
fn closed(c: &mut Client) {
    match c.call(m::METHODS, Value::Null) {
        Err(CallError::Io(_) | CallError::Protocol(_)) => {}
        other => panic!("the connection is still open: {other:?}"),
    }
}

fn read_mine() -> (&'static str, Value) {
    (m::PROJECT_READ, json!({"project": "mine"}))
}

#[test]
fn scope_both_cli_spellings_bind_on_the_agent_socket() {
    let t = Temp::new("scope-cli");
    let (app, api) = project_tree(&t);
    let mut s = Studio::new(&t, app, api);
    let token = s.grant("s1", &["mine"]);
    let env = Env {
        socket: Some(s.agent.clone()),
        grant: Some(token.clone()),
    };
    for prog in ["h2 studio", "h2-editor call"] {
        let (r, out) = s
            .finish(cli(prog, env.clone(), &[m::PROJECT_READ, r#"{"project":"mine"}"#]))
            .unwrap();
        r.unwrap_or_else(|e| panic!("{prog}: {e:?}"));
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["package"], "mine", "{prog}: {out}");
        assert!(!out.contains(&token), "{prog} printed the token");
    }
    let rows: Vec<_> = s.api.grants().journal().into_iter().filter(|r| r.method == m::SESSION_BIND).collect();
    assert_eq!(rows.len(), 2, "each invocation binds afresh");
    assert!(rows.iter().all(|r| r.admitted && r.session.as_deref() == Some("s1")));

    // The same calls with no grant in the environment are refused on the
    // agent socket, for both spellings.
    let bare = Env {
        socket: Some(s.agent.clone()),
        grant: None,
    };
    for prog in ["h2 studio", "h2-editor call"] {
        let (r, out) = s
            .finish(cli(prog, bare.clone(), &[m::PROJECT_READ, r#"{"project":"mine"}"#]))
            .unwrap();
        let e = r.unwrap_err();
        assert_eq!(why_of(&e).0, "unbound", "{prog}");
        assert!(out.is_empty());
    }
}

#[test]
fn scope_a_tokenless_client_keeps_the_ordinary_socket() {
    let t = Temp::new("scope-ordinary");
    let (app, api) = project_tree(&t);
    theirs(&t);
    let mut s = Studio::new(&t, app, api);
    let token = s.grant("s1", &["mine"]);
    let all = s.api.methods().len();
    let env = Env {
        socket: Some(s.ordinary.clone()),
        grant: None,
    };
    for prog in ["h2 studio", "h2-editor call"] {
        // Every method listed, a project no session holds read, and a
        // method off the agent's list answered.
        let (r, out) = s.finish(cli(prog, env.clone(), &[m::METHODS])).unwrap();
        r.unwrap();
        let listed: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(listed.as_array().unwrap().len(), all, "{prog}");
        let (r, out) = s
            .finish(cli(prog, env.clone(), &[m::PROJECT_READ, r#"{"project":"theirs"}"#]))
            .unwrap();
        r.unwrap();
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["package"], "theirs");
        let (r, _) = s.finish(cli(prog, env.clone(), &[m::STATUS])).unwrap();
        r.unwrap();
    }
    // The ordinary socket journals nothing.
    assert!(s.api.grants().journal().is_empty());

    // A grant sent to the ordinary socket binds nothing and its call does
    // not run with the owner's authority.
    let wrong = Env {
        socket: Some(s.ordinary.clone()),
        grant: Some(token),
    };
    let (r, out) = s
        .finish(cli("h2 studio", wrong, &[m::PROJECT_READ, r#"{"project":"theirs"}"#]))
        .unwrap();
    let e = r.unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("session.bind is for the agent socket"), "{}", e.message);
    assert!(out.is_empty());
}

#[test]
fn scope_the_agent_socket_refuses_an_unbound_connection() {
    let t = Temp::new("scope-unbound");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let s = Studio::new(&t, app, Api::new());
    let grants = s.api.grants();

    // A call before the bind, a memory read included: refused on the
    // connection's thread (nothing is queued), then closed.
    for method in [m::PROJECT_READ, agent_proto::method::HOST_MEMORY, m::STATUS] {
        let mut c = connect(&s.agent);
        let (w, text) = why(&c.call(method, json!({})));
        assert_eq!(w, "unbound", "{method}");
        assert_eq!(text, "the agent socket answers only after session.bind {token}");
        closed(&mut c);
    }
    assert!(s.rx.try_recv().is_err(), "nothing unbound reaches the queue");

    // Bad grants: none, unknown, another window's, expired, revoked.
    let other_window = Grants::new()
        .issue(Grant {
            session: "elsewhere".into(),
            project: vec!["mine".into()],
            mode: Mode::Edit,
            ttl: Duration::from_secs(600),
        })
        .unwrap();
    let expired = grants
        .issue(Grant {
            session: "old".into(),
            project: vec!["mine".into()],
            mode: Mode::Edit,
            ttl: Duration::ZERO,
        })
        .unwrap();
    let revoked = s.grant("gone", &["mine"]);
    let mut live = s.bound(&revoked);
    assert_eq!(grants.revoke("gone"), 1);
    let unknown = format!("h2sa.{}.{}", grants.window(), "00".repeat(32));
    for (params, want) in [
        (json!({}), "no_grant"),
        (json!({"token": unknown}), "unknown_grant"),
        (json!({"token": "not a token"}), "unknown_grant"),
        (json!({"token": other_window}), "wrong_window"),
        (json!({"token": expired}), "expired"),
        (json!({"token": revoked}), "revoked"),
    ] {
        let mut c = connect(&s.agent);
        let r = c.call(m::SESSION_BIND, params.clone());
        let (w, text) = why(&r);
        assert_eq!(w, want, "{params}");
        if let Some(token) = params["token"].as_str() {
            assert!(!text.contains(token), "the refusal names the token");
        }
        closed(&mut c);
    }
    // The connection bound before the revoke is refused at its next call
    // and closed.
    assert_eq!(why(&live.call(m::METHODS, Value::Null)).0, "revoked");
    closed(&mut live);

    // A second bind on a bound connection closes it.
    let token = s.grant("s1", &["mine"]);
    let mut c = s.bound(&token);
    assert_eq!(why(&c.call(m::SESSION_BIND, json!({"token": token}))).0, "rebind");
    closed(&mut c);

    // A notification, bound or not, is run nowhere: the connection closes.
    let mut raw = agent_proto::local_socket::UnixStream::connect(&s.agent).unwrap();
    raw.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    raw.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"session.methods\"}\n").unwrap();
    let mut line = String::new();
    assert_eq!(BufReader::new(raw).read_line(&mut line).unwrap(), 0, "{line}");
    assert!(s.rx.try_recv().is_err(), "nothing refused reaches the queue");
    let notified = grants.journal().into_iter().filter(|r| r.why.is_some_and(|w| w.as_str() == "notification")).count();
    assert_eq!(notified, 1);
}

#[test]
fn scope_a_method_off_the_list_is_refused_with_the_pages_text() {
    let t = Temp::new("scope-list");
    let (app, api) = project_tree(&t);
    let mut s = Studio::new(&t, app, api);
    let token = s.grant("s1", &["mine"]);
    let c = s.bound(&token);
    let r = s.calls(
        c,
        vec![
            (m::STATUS, json!({})),
            (agent_proto::method::HOST_MEMORY, json!({})),
            (m::REVIEW_WAIT, json!({"id": 1, "timeout_ms": 10})),
            (m::PROJECT_BUILD, json!({"project": "mine"})),
            read_mine(),
        ],
    );
    for (i, method) in [m::STATUS, agent_proto::method::HOST_MEMORY, m::REVIEW_WAIT, m::PROJECT_BUILD]
        .into_iter()
        .enumerate()
    {
        let (w, text) = why(&r[i]);
        assert_eq!(w, "not_admitted", "{method}");
        assert_eq!(text, format!("{method} is not open to the agent session"));
    }
    // A refusal leaves the connection open: the read after it runs.
    assert_eq!(r[4].as_ref().unwrap()["package"], "mine");
    assert_eq!(s.api.waiting(), 0, "no review.wait was parked for the agent");
}

#[test]
fn scope_a_project_read_outside_the_project_is_refused() {
    let t = Temp::new("scope-project");
    let (app, api) = project_tree(&t);
    theirs(&t);
    let mut s = Studio::new(&t, app, api);
    let one = s.grant("s1", &["mine"]);
    let two = s.grant("s2", &["theirs"]);
    let c = s.bound(&one);
    let r = s.calls(
        c,
        vec![
            (m::PROJECT_READ, json!({"project": "theirs"})),
            (m::PROJECT_READ, json!({"project": "nope"})),
            read_mine(),
        ],
    );
    let (w, text) = why(&r[0]);
    assert_eq!(w, "outside_project");
    assert_eq!(text, "project \"theirs\" is not in this session's project (mine). Ask the owner to add it");
    // A project that resolves nowhere is refused the same way: the
    // refusal says nothing of what exists outside the grant.
    let (w, text) = why(&r[1]);
    assert_eq!(w, "outside_project");
    assert_eq!(text, "project \"nope\" is not in this session's project (mine). Ask the owner to add it");
    assert_eq!(r[2].as_ref().unwrap()["package"], "mine");

    // The other session reads its own and not this one's.
    let c = s.bound(&two);
    let r = s.calls(c, vec![read_mine(), (m::PROJECT_READ, json!({"project": "theirs"}))]);
    assert_eq!(why(&r[0]).0, "outside_project");
    assert_eq!(r[1].as_ref().unwrap()["package"], "theirs");
}

#[test]
fn scope_session_methods_lists_only_admitted_methods() {
    let t = Temp::new("scope-methods");
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut s = Studio::new(&t, app, Api::new());
    let token = s.grant("s1", &["mine"]);
    let c = s.bound(&token);
    let r = s.calls(c, vec![(m::METHODS, Value::Null)]);
    let listed = r[0].as_ref().unwrap();
    let mut names: Vec<&str> = listed.as_array().unwrap().iter().map(|d| d["name"].as_str().unwrap()).collect();
    names.sort();
    let mut want = ADMITTED.to_vec();
    want.sort();
    assert_eq!(names, want);
    assert!(s.api.methods().len() > names.len());
}

#[test]
fn scope_journal_rows_record_admitted_and_refused_calls() {
    let t = Temp::new("scope-journal");
    let (app, api) = project_tree(&t);
    let mut s = Studio::new(&t, app, api);
    let dir = t.path("journal");
    s.api.grants().set_journal_dir(Some(dir.clone()));
    let token = s.grant("s1", &["mine"]);

    let mut c = connect(&s.agent);
    let _ = c.call(m::METHODS, Value::Null);
    let c = s.bound(&token);
    s.calls(
        c,
        vec![
            (m::METHODS, Value::Null),
            (m::STATUS, Value::Null),
            (m::PROJECT_READ, json!({"project": "theirs"})),
            (m::PROJECT_READ, json!({"nope": 1})),
            read_mine(),
        ],
    );
    let rows: Vec<Value> = s.api.grants().journal().iter().map(|r| r.json()).collect();
    let short: Vec<(Value, Value, Value, Value)> = rows
        .iter()
        .map(|r| (r["method"].clone(), r["verdict"].clone(), r["why"].clone(), r["target"].clone()))
        .collect();
    assert_eq!(
        short,
        vec![
            (json!(m::METHODS), json!("refused"), json!("unbound"), Value::Null),
            (json!(m::SESSION_BIND), json!("admitted"), Value::Null, Value::Null),
            (json!(m::METHODS), json!("admitted"), Value::Null, Value::Null),
            (json!(m::STATUS), json!("refused"), json!("not_admitted"), Value::Null),
            (json!(m::PROJECT_READ), json!("refused"), json!("outside_project"), Value::Null),
            (json!(m::PROJECT_READ), json!("refused"), json!("params"), Value::Null),
            (json!(m::PROJECT_READ), json!("admitted"), Value::Null, json!("mine")),
        ],
        "{rows:#?}"
    );
    assert_eq!(rows[0]["session"], Value::Null);
    assert!(rows[1..].iter().all(|r| r["session"] == "s1"));
    let i: Vec<u64> = rows.iter().map(|r| r["i"].as_u64().unwrap()).collect();
    assert!(i.windows(2).all(|w| w[1] == w[0] + 1), "{i:?}");

    // The same rows as JSON lines, by session, and never the token.
    let unbound = std::fs::read_to_string(dir.join("unbound.jsonl")).unwrap();
    let s1 = std::fs::read_to_string(dir.join("s1.jsonl")).unwrap();
    assert_eq!(unbound.lines().count(), 1);
    assert_eq!(s1.lines().count(), 6);
    let parsed: Vec<Value> = s1.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(parsed, rows[1..].to_vec());
    assert!(!unbound.contains(&token) && !s1.contains(&token));
}

#[test]
fn scope_late_queued_work_is_refused_after_revocation() {
    let t = Temp::new("scope-late");
    let (app, api) = project_tree(&t);
    let mut s = Studio::new(&t, app, api);
    let token = s.grant("s1", &["mine"]);
    let mut c = s.bound(&token);
    let h = std::thread::spawn(move || c.call(m::PROJECT_READ, json!({"project": "mine"})));
    // Queued while the grant was live; the owner revokes before the
    // window's next frame answers it.
    let inc = s.rx.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(matches!(inc.actor, server::Actor::Agent(_)));
    assert_eq!(s.api.grants().revoke("s1"), 1);
    s.api.take(&mut s.app, inc);
    let r = h.join().unwrap();
    assert_eq!(why(&r).0, "revoked");
    let last = s.api.grants().journal().pop().unwrap();
    assert_eq!((last.method.as_str(), last.admitted), (m::PROJECT_READ, false));
}
