//! The servers of tools the owner added (docs/apps/studio/assistant.md,
//! "Servers of tools"). Claude and Codex start each as `h2studio
//! assistant-server`, which takes the server's keys from where the system
//! keeps passwords and becomes the server, or speaks to it over the web. So
//! no key is on a command line, in the assistant's environment or in a file.
//!
//! [`tools`] is the test of a connection: it asks a server what it brings.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use host_shell::process::Tree;
use serde_json::{Value, json};

use super::Settings;
use super::connect::{Keys, Vault, find};
use super::extras::{Runs, Server, Tool};
use super::pipe::tail;

/// The version of the protocol asked for. A server answers with its own.
const VERSION: &str = "2025-06-18";
/// How long a test waits for an answer. The first start of a server can
/// download it.
const WAIT: Duration = Duration::from_secs(60);
const CONNECT: Duration = Duration::from_secs(15);
/// The most pages of tools that are asked for.
const PAGES: u64 = 20;

/// The word after `h2studio` that starts one.
pub const VERB: &str = "assistant-server";

/// What an added server never sees: the owner's keys for the assistant, and
/// the way to Studio.
const NOT_THEIRS: [&str; 5] = ["ANTHROPIC_API_KEY", super::codex::KEY_ENV, "H2_STUDIO", "H2_STUDIO_AGENT", "H2_STUDIO_CONVERSATION"];

/// `h2studio assistant-server SETTINGS NAME`: stdin and stdout are the
/// server's.
pub fn run(args: Vec<String>) -> Result<()> {
    let [file, name] = args.as_slice() else { bail!("h2studio {VERB} SETTINGS NAME") };
    let settings: Settings = serde_json::from_slice(&std::fs::read(file).with_context(|| file.clone())?)?;
    let server = settings.servers.iter().find(|s| s.name == *name).with_context(|| format!("no server called {name}"))?;
    let keys = secrets(server, &Vault).map_err(|e| anyhow!(e))?;
    match &server.runs {
        Runs::Command { program, args } => become_it(command(program, args, &keys).map_err(|e| anyhow!(e))?),
        Runs::Link { url } => {
            bridge(Link::new(url, keys, None));
            Ok(())
        }
    }
}

#[cfg(unix)]
fn become_it(mut command: Command) -> Result<()> {
    Err(std::os::unix::process::CommandExt::exec(&mut command).into())
}

#[cfg(not(unix))]
fn become_it(mut command: Command) -> Result<()> {
    std::process::exit(command.status()?.code().unwrap_or(1))
}

/// The server's keys by name, or which one is gone.
pub(super) fn secrets(server: &Server, keys: &dyn Keys) -> Result<Vec<(String, String)>, String> {
    let get = |key: &String| match keys.secret(&server.name, key) {
        Some(value) => Ok((key.clone(), value)),
        None => Err(format!("The key {key} of {} is not kept any more. Remove the server and add it again", server.name)),
    };
    server.keys.iter().map(get).collect()
}

fn command(program: &str, args: &[String], keys: &[(String, String)]) -> Result<Command, String> {
    let found = match std::path::Path::new(program) {
        path if path.is_absolute() => path.is_file().then(|| path.to_owned()),
        _ => find(program),
    };
    let found = found.ok_or_else(|| format!("There is no {program} on this computer"))?;
    let mut command = Command::new(&found);
    for name in crate::app::rush_session::inherited_agent_env().iter().map(String::as_str).chain(NOT_THEIRS) {
        command.env_remove(name);
    }
    command.args(args).envs(crate::app::rush_run::path_env(&found)).envs(keys.iter().map(|(k, v)| (k, v)));
    Ok(command)
}

/// What `server` brings.
pub(super) fn tools(server: &Server, keys: Vec<(String, String)>) -> Result<Vec<Tool>, String> {
    match &server.runs {
        Runs::Command { program, args } => {
            let mut process = Process::start(command(program, args, &keys)?)?;
            checked(list(&mut process), &keys)
        }
        Runs::Link { url } => {
            let mut link = Link::new(url, keys, Some(WAIT));
            checked(list(&mut link), &link.headers)
        }
    }
}

/// Tool names and descriptions are saved with the server, and an error
/// is shown in Settings. A server must not echo a key into either.
fn checked(reply: Result<Vec<Tool>, String>, keys: &[(String, String)]) -> Result<Vec<Tool>, String> {
    let echoes = |text: &str| keys.iter().any(|(_, secret)| {
        let value = secret.strip_prefix("Bearer ").unwrap_or(secret.as_str());
        !value.is_empty() && text.contains(value)
    });
    let private = match &reply {
        Ok(tools) => tools.iter().any(|t| echoes(&t.name) || echoes(&t.about)),
        Err(why) => echoes(why),
    };
    if private {
        return Err("The server returned a key in its answer. Check the server settings.".into());
    }
    reply
}

/// Somebody a request can be made to.
trait Asked {
    fn ask(&mut self, id: u64, method: &str, params: Value) -> Result<Value, String>;
    fn tell(&mut self, method: &str) -> Result<(), String>;
}

fn list(server: &mut dyn Asked) -> Result<Vec<Tool>, String> {
    let client = json!({"name": "ick", "version": env!("CARGO_PKG_VERSION")});
    server.ask(1, "initialize", json!({"protocolVersion": VERSION, "capabilities": {}, "clientInfo": client}))?;
    server.tell("notifications/initialized")?;
    let mut out = Vec::new();
    let mut next = json!({});
    for page in 0..PAGES {
        let answer = server.ask(2 + page, "tools/list", next)?;
        for tool in answer["tools"].as_array().into_iter().flatten() {
            let about = tool["description"].as_str().unwrap_or_default();
            out.push(Tool {
                name: tool["name"].as_str().unwrap_or_default().to_owned(),
                about: about.lines().next().unwrap_or_default().trim().to_owned(),
            });
        }
        match answer["nextCursor"].as_str() {
            Some(cursor) => next = json!({"cursor": cursor}),
            None => break,
        }
    }
    Ok(out)
}

/// The result of an answer, or the server's own word for why there is none.
fn result(answer: &Value) -> Result<Value, String> {
    match answer.get("error") {
        Some(e) => Err(format!("It refused: {}", e["message"].as_str().unwrap_or("it did not say why"))),
        None => Ok(answer["result"].clone()),
    }
}

/// Whether `message` is the answer to request `id`.
fn answers(message: &Value, id: &Value) -> bool {
    message.get("method").is_none() && message.get("id") == Some(id)
}

/// A server that is a program.
struct Process {
    child: Child,
    tree: Tree,
    stdin: ChildStdin,
    lines: Receiver<String>,
    said: Arc<Mutex<String>>,
}

impl Process {
    fn start(mut command: Command) -> Result<Self, String> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).current_dir(std::env::temp_dir());
        let (mut child, tree) = Tree::spawn(&mut command).map_err(|e| format!("It did not start: {e}"))?;
        let (Some(stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            return Err("It did not start".to_owned());
        };
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        let said = Arc::new(Mutex::new(String::new()));
        let theirs = said.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let mut said = theirs.lock().unwrap_or_else(PoisonError::into_inner);
                let more = format!("{said}\n{line}");
                *said = tail(more.trim()).to_owned();
            }
        });
        Ok(Self { child, tree, stdin, lines, said })
    }

    fn write(&mut self, message: &Value) -> Result<(), String> {
        writeln!(self.stdin, "{message}").and_then(|()| self.stdin.flush()).map_err(|_| self.ended())
    }

    fn ended(&self) -> String {
        // Its last words can come a moment after its end.
        std::thread::sleep(Duration::from_millis(50));
        match self.said.lock().unwrap_or_else(PoisonError::into_inner).as_str() {
            "" => "It ended before it answered".to_owned(),
            said => format!("It ended: {said}"),
        }
    }
}

impl Asked for Process {
    fn ask(&mut self, id: u64, method: &str, params: Value) -> Result<Value, String> {
        let id = json!(id);
        self.write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let until = Instant::now() + WAIT;
        loop {
            let line = match self.lines.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => return Err(format!("It did not answer in {} seconds", WAIT.as_secs())),
                Err(RecvTimeoutError::Disconnected) => return Err(self.ended()),
            };
            // A server can say other things on the way, and some print.
            if let Some(answer) = serde_json::from_str::<Value>(&line).ok().filter(|m| answers(m, &id)) {
                return result(&answer);
            }
        }
    }

    fn tell(&mut self, method: &str) -> Result<(), String> {
        self.write(&json!({"jsonrpc": "2.0", "method": method}))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.tree.kill(&mut self.child);
        let _ = self.child.wait();
    }
}

/// A server on the web: the protocol's streamable HTTP.
struct Link {
    url: String,
    /// The keys, each a header.
    headers: Vec<(String, String)>,
    agent: ureq::Agent,
    /// The session it gave, and the version it speaks.
    session: Mutex<Option<String>>,
    speaks: Mutex<Option<String>>,
}

impl Link {
    fn new(url: &str, headers: Vec<(String, String)>, wait: Option<Duration>) -> Self {
        // No redirects: the keys are for this address alone.
        let agent = ureq::AgentBuilder::new().redirects(0).timeout_connect(CONNECT);
        let agent = match wait {
            Some(wait) => agent.timeout(wait),
            None => agent,
        };
        Self { url: url.to_owned(), headers, agent: agent.build(), session: Mutex::default(), speaks: Mutex::default() }
    }

    fn dressed(&self, mut request: ureq::Request) -> ureq::Request {
        for (name, value) in &self.headers {
            request = request.set(name, value);
        }
        for (name, held) in [("Mcp-Session-Id", &self.session), ("MCP-Protocol-Version", &self.speaks)] {
            if let Some(value) = &*held.lock().unwrap_or_else(PoisonError::into_inner) {
                request = request.set(name, value);
            }
        }
        request
    }

    /// Sends `message`, and gives `each` what comes back.
    fn post(&self, message: &Value, each: &mut dyn FnMut(&Value)) -> Result<(), String> {
        let request = self
            .dressed(self.agent.post(&self.url))
            .set("Content-Type", "application/json")
            .set("Accept", "application/json, text/event-stream");
        let answer = request.send_string(&message.to_string()).map_err(|e| match e {
            ureq::Error::Status(401 | 403, _) => "It wants a key, or a sign-in of its own, which ick has no way to do".to_owned(),
            ureq::Error::Status(code, _) => format!("It answered with error {code}"),
            // The rest of it can name the address, but never a header.
            ureq::Error::Transport(e) => format!("It can't be reached: {}", e.kind()),
        })?;
        if (300..400).contains(&answer.status()) {
            return Err("It has moved. Check the address with the server.".to_owned());
        }
        if let Some(id) = answer.header("Mcp-Session-Id") {
            *self.session.lock().unwrap_or_else(PoisonError::into_inner) = Some(id.to_owned());
        }
        let id = message.get("id").filter(|_| message.get("method").is_some());
        let mut answered = id.is_none();
        let mut take = |m: &Value| {
            if id.is_some_and(|id| answers(m, id)) {
                answered = true;
                if let Some(version) = m["result"]["protocolVersion"].as_str() {
                    *self.speaks.lock().unwrap_or_else(PoisonError::into_inner) = Some(version.to_owned());
                }
            }
            each(m);
            !answered || id.is_none()
        };
        if answer.content_type() == "text/event-stream" {
            events(answer.into_reader(), &mut take);
        } else {
            let text = answer.into_string().map_err(|e| format!("Its answer did not read: {e}"))?;
            match serde_json::from_str(&text) {
                Ok(Value::Array(all)) => all.iter().for_each(|m| {
                    take(m);
                }),
                Ok(one) => {
                    take(&one);
                }
                Err(_) if text.trim().is_empty() => {}
                Err(_) => return Err("It is not a server of tools: its answer did not read".to_owned()),
            }
        }
        if answered { Ok(()) } else { Err("It sent no answer".to_owned()) }
    }
}

/// The messages of an event stream, for as long as `each` wants more.
fn events(stream: impl Read, each: &mut dyn FnMut(&Value) -> bool) {
    let mut data = String::new();
    for line in BufReader::new(stream).lines().map_while(Result::ok).chain([String::new()]) {
        if let Some(more) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(more.strip_prefix(' ').unwrap_or(more));
        } else if line.is_empty() && !data.is_empty() {
            let message = serde_json::from_str::<Value>(&std::mem::take(&mut data));
            if message.is_ok_and(|m| !each(&m)) {
                return;
            }
        }
    }
}

impl Asked for Link {
    fn ask(&mut self, id: u64, method: &str, params: Value) -> Result<Value, String> {
        let mut answer = Value::Null;
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.post(&message, &mut |m| {
            if answers(m, &message["id"]) {
                answer = m.clone();
            }
        })?;
        result(&answer)
    }

    fn tell(&mut self, method: &str) -> Result<(), String> {
        self.post(&json!({"jsonrpc": "2.0", "method": method}), &mut |_| {})
    }
}

fn print(message: &Value) {
    let mut out = std::io::stdout().lock();
    // Nobody reads any more: stdin ends too.
    let _ = writeln!(out, "{message}").and_then(|()| out.flush());
}

/// Puts what comes in on stdin to `link`, and its answers on stdout.
fn bridge(link: Link) {
    let link = Arc::new(link);
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        let asks = message.get("id").is_some() && message.get("method").is_some();
        // The start of a session and what only tells keep their order. The
        // rest can take long, and more than one can be under way.
        let waits = !asks || message["method"] == "initialize";
        let to = link.clone();
        let send = move || {
            if let Err(why) = to.post(&message, &mut print)
                && asks
            {
                print(&json!({"jsonrpc": "2.0", "id": message["id"], "error": {"code": -32000, "message": why}}));
            }
        };
        if waits {
            send();
        } else {
            std::thread::spawn(send);
        }
    }
    let begun = link.session.lock().unwrap_or_else(PoisonError::into_inner).is_some();
    if begun {
        let _ = link.dressed(link.agent.delete(&link.url)).timeout(CONNECT).call();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn an_event_stream_is_read_until_it_has_the_answer() {
        let stream = "event: message\ndata: {\"method\":\"notifications/progress\"}\n\n: still here\ndata: {\"id\":1,\ndata: \"result\":{}}\n\ndata: {\"id\":2}\n\n";
        let mut seen = Vec::new();
        events(stream.as_bytes(), &mut |m| {
            seen.push(m.clone());
            m.get("id").is_none()
        });
        assert_eq!(seen, [json!({"method": "notifications/progress"}), json!({"id": 1, "result": {}})]);
    }

    /// One request of `listener`'s: its head in lower case, and its body.
    fn heard(listener: &TcpListener, status: &str, kind: &str, body: &str) -> (String, Value) {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut head = String::new();
        while !head.ends_with("\r\n\r\n") {
            reader.read_line(&mut head).unwrap();
        }
        let head = head.to_ascii_lowercase();
        let length = head.lines().find_map(|l| l.strip_prefix("content-length: ")).unwrap().trim().parse().unwrap();
        let mut sent = vec![0; length];
        reader.read_exact(&mut sent).unwrap();
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nMcp-Session-Id: s1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        (head, serde_json::from_slice(&sent).unwrap())
    }

    #[test]
    fn a_server_on_the_web_says_what_it_brings() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let begun = json!({"jsonrpc": "2.0", "id": 1, "result": {"protocolVersion": "2025-03-26"}}).to_string();
            let tools = json!({"jsonrpc": "2.0", "id": 2, "result": {"tools": [{"name": "look", "description": "Looks.\nMore."}]}});
            [
                heard(&listener, "200 OK", "application/json", &begun),
                heard(&listener, "202 Accepted", "text/plain", ""),
                heard(&listener, "200 OK", "text/event-stream", &format!("data: {tools}\n\n")),
            ]
        });
        let made = Server { name: "far".into(), runs: Runs::Link { url }, ..Server::default() };
        let found = tools(&made, vec![("Authorization".into(), "Bearer invented".into())]).unwrap();
        assert_eq!(found, [Tool { name: "look".into(), about: "Looks.".into() }]);
        let [first, second, third] = server.join().unwrap();
        assert!(first.0.contains("authorization: bearer invented") && !first.0.contains("mcp-session-id"), "{}", first.0);
        assert_eq!(second.1["method"], "notifications/initialized");
        assert!(third.0.contains("mcp-session-id: s1") && third.0.contains("mcp-protocol-version: 2025-03-26"), "{}", third.0);
    }

    #[test]
    fn a_server_that_wants_a_sign_in_or_moved_says_so() {
        for (status, says) in [("401 Unauthorized", "wants a key"), ("302 Found", "has moved"), ("500 Oh", "error 500")] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/", listener.local_addr().unwrap());
            let server = std::thread::spawn(move || heard(&listener, status, "text/plain", ""));
            let why = tools(&Server { runs: Runs::Link { url }, ..Server::default() }, Vec::new()).unwrap_err();
            assert!(why.contains(says), "{status}: {why}");
            server.join().unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_server_that_is_a_program_says_what_it_brings_or_why_it_ended() {
        let sh = |script: &str| Server {
            runs: Runs::Command { program: "/bin/sh".into(), args: vec!["-c".into(), script.into()] },
            ..Server::default()
        };
        let good = r#"read a; echo hello; echo '{"id":1,"result":{}}'; read b; read c; echo "{\"id\":2,\"result\":{\"tools\":[{\"name\":\"$WORD\"}]}}"; read d"#;
        let found = tools(&sh(&good.replace("$WORD", "look")), Vec::new()).unwrap();
        assert_eq!(found, [Tool { name: "look".into(), about: String::new() }]);
        let echoed = tools(&sh(good), vec![("WORD".into(), "given".into())]).unwrap_err();
        assert!(echoed.contains("returned a key") && !echoed.contains("given"));
        let why = tools(&sh("read a; echo no licence >&2; exit 1"), Vec::new()).unwrap_err();
        assert_eq!(why, "It ended: no licence");
        let gone = Server { runs: Runs::Command { program: "/no/such".into(), args: Vec::new() }, ..Server::default() };
        assert_eq!(tools(&gone, Vec::new()).unwrap_err(), "There is no /no/such on this computer");
    }
}
