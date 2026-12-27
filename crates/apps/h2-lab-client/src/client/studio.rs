//! `h2 lab studio`: agent API lines relayed to one session on the host
//! (`h2-lab`'s host/studio.rs). They come and go on stdin and stdout, or
//! with `--connect` on a local socket Studio listens on, whose deadlines
//! its client needs. Nothing else is printed.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use agent_proto::local_socket::UnixStream;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use super::{Conn, Remote};
use crate::proto;

/// How long the asking side is quiet before a heartbeat: it keeps the
/// connection past the host's idle timeout and notices a revoked pairing.
const HEARTBEAT: Duration = Duration::from_secs(5);

/// Most bytes of one line from the host.
const RESPONSE_MAX: u64 = 128 << 20;

#[derive(Debug, Default, PartialEq)]
struct Asked {
    target: String,
    pid: Option<u32>,
    act: bool,
    connect: Option<PathBuf>,
}

fn parse(args: Vec<String>) -> Result<Asked> {
    let mut asked = Asked::default();
    let mut target = None;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--pid" => {
                asked.pid = Some(
                    it.next()
                        .context("--pid needs a process id")?
                        .parse::<u32>()
                        .context("--pid needs a process id")?,
                )
            }
            "--act" => asked.act = true,
            "--connect" => asked.connect = Some(it.next().context("--connect needs a socket path")?.into()),
            _ if target.is_none() && !a.starts_with('-') => target = Some(a),
            _ => return Err(super::HELP_STUDIO.unknown(&a)),
        }
    }
    asked.target =
        target.ok_or_else(|| super::HELP_STUDIO.error("studio needs a job id or `player`"))?;
    proto::validate(&proto::Request::Studio {
        target: asked.target.clone(),
        pid: asked.pid,
        act: asked.act,
    })?;
    Ok(asked)
}

pub(super) fn run(r: &Remote, args: Vec<String>) -> Result<()> {
    let asked = parse(args)?;
    // Studio is waiting on its socket: answer it before the host, which may
    // take a while to find.
    let ends = asked.connect.as_deref().map(connect).transpose()?;
    let mut conn = r.connect()?;
    begin(&mut conn, &asked)?;
    match ends {
        Some((requests, answers)) => relay(&mut conn, requests, answers, HEARTBEAT),
        None => relay(&mut conn, BufReader::new(io::stdin()), io::stdout(), HEARTBEAT),
    }
}

fn connect(path: &Path) -> Result<(BufReader<UnixStream>, UnixStream)> {
    let stream = UnixStream::connect(path).with_context(|| format!("connecting to {}", path.display()))?;
    // The other side reads the reason for an end from this process's stderr.
    // It must not see the end first, so this stays open until the process ends.
    std::mem::forget(stream.try_clone()?);
    Ok((BufReader::new(stream.try_clone()?), stream))
}

fn begin(conn: &mut Conn, asked: &Asked) -> Result<()> {
    let Asked { target, pid, act, .. } = asked;
    conn.call(json!({"cmd": "studio", "target": target, "pid": pid, "act": act}))
        .map_err(pairing_error)?;
    Ok(())
}

fn relay(
    conn: &mut Conn,
    requests: impl BufRead + Send + 'static,
    mut answers: impl Write,
    heartbeat: Duration,
) -> Result<()> {
    // The requests have their own thread so a quiet side still sends heartbeats.
    let (send, lines) = mpsc::sync_channel::<io::Result<String>>(0);
    std::thread::spawn(move || {
        for line in requests.lines() {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    loop {
        let line = match lines.recv_timeout(heartbeat) {
            Ok(line) => line.context("reading a request")?,
            Err(RecvTimeoutError::Timeout) => String::new(),
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        ensure!(
            (line.len() as u64) < proto::REQUEST_MAX,
            "a request line is too large"
        );
        let w = conn.0.get_mut();
        writeln!(w, "{line}")?;
        w.flush()?;
        let mut answer = String::new();
        (&mut conn.0).take(RESPONSE_MAX).read_line(&mut answer)?;
        ensure!(answer.ends_with('\n'), "the lab host closed the connection");
        if answer.trim().is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(&answer).context("a bad line from the lab host")?;
        if let Some(why) = value["fatal"].as_str() {
            bail!("{why}");
        }
        match answers
            .write_all(answer.as_bytes())
            .and_then(|()| answers.flush())
        {
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => return Ok(()),
            written => written?,
        }
    }
}

/// Hosts without this command answer with the whole list of known
/// protocol variants. Tell Studio which binary needs the update.
fn pairing_error(error: anyhow::Error) -> anyhow::Error {
    if error.to_string().starts_with("unknown variant `studio`") {
        anyhow::anyhow!(
            "The lab host does not support Studio pairing. Update h2-lab on the host to a build with the studio command."
        )
    } else {
        error
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        // --host and --socket are read by `remote` in client.rs.
        cli_help::assert_help_documented!(crate::client::HELP_STUDIO, &["--host", "--socket"]);
    }

    use std::sync::{Arc, Mutex};
    use std::thread;

    use super::*;
    use crate::client::wire_tests::{Pipe, duplex, hear, say};

    #[test]
    fn an_unsupported_host_and_an_unavailable_game_are_distinct() {
        let message = |why: &str| super::pairing_error(anyhow::anyhow!("{why}")).to_string();
        assert!(
            message("unknown variant `studio`, expected one of `status`, `update`")
                .contains("Update h2-lab on the host")
        );
        assert_eq!(message("no game running"), "no game running");
    }

    #[test]
    fn the_socket_and_the_controls_are_asked_for_in_words() {
        let words = |s: &str| parse(s.split_whitespace().map(str::to_owned).collect());
        assert_eq!(
            words("player --pid 40 --act --connect relay.sock").unwrap(),
            Asked { target: "player".into(), pid: Some(40), act: true, connect: Some("relay.sock".into()) }
        );
        assert_eq!(words("0007").unwrap(), Asked { target: "0007".into(), ..Asked::default() });
        for bad in ["", "0007 --connect", "player --pid x", "0007 0008", "../7"] {
            assert!(words(bad).is_err(), "{bad:?}");
        }
    }

    /// What Studio reads, kept.
    #[derive(Clone, Default)]
    struct Kept(Arc<Mutex<Vec<u8>>>);

    impl Write for Kept {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Relays `requests` to a host in memory that plays `host`, and returns
    /// what came back to Studio and how it ended.
    fn session(
        requests: Pipe,
        heartbeat: Duration,
        host: impl FnOnce(&mut BufReader<Pipe>) + Send + 'static,
    ) -> (String, Result<()>) {
        let (near, far) = duplex();
        let task = thread::spawn(move || host(&mut BufReader::new(far)));
        let mut conn = Conn::new(near);
        let read = Kept::default();
        let asked = Asked { target: "0007".into(), act: true, ..Asked::default() };
        let ended = begin(&mut conn, &asked)
            .and_then(|()| relay(&mut conn, BufReader::new(requests), read.clone(), heartbeat));
        drop(conn);
        task.join().unwrap();
        let text = String::from_utf8(read.0.lock().unwrap().clone()).unwrap();
        (text, ended)
    }

    #[test]
    fn calls_and_answers_cross_in_order_and_heartbeats_stay_out_of_them() {
        /// The next request, with the heartbeats before it answered.
        fn request(host: &mut BufReader<Pipe>) -> String {
            loop {
                let line = hear(host);
                if !line.is_empty() {
                    return line;
                }
                say(host, "");
            }
        }

        let (mut studio, requests) = duplex();
        let (text, ended) = session(requests, Duration::from_millis(20), move |host| {
            let asked: Value = serde_json::from_str(&hear(host)).unwrap();
            assert_eq!(asked, json!({"cmd": "studio", "target": "0007", "pid": null, "act": true}));
            say(host, r#"{"ok":true}"#);
            // Quiet at first: an empty line each way.
            assert_eq!(hear(host), "");
            say(host, "");
            say(&mut studio, r#"{"id":1}"#);
            assert_eq!(request(host), r#"{"id":1}"#);
            say(host, r#"{"id":1,"result":{}}"#);
            say(&mut studio, r#"{"id":2}"#);
            assert_eq!(request(host), r#"{"id":2}"#);
            say(host, r#"{"id":2,"error":{}}"#);
            // Studio goes away, and the relay with it.
            drop(studio);
            let mut line = String::new();
            while host.read_line(&mut line).unwrap() != 0 {
                say(host, "");
            }
        });
        ended.unwrap();
        assert_eq!(text, "{\"id\":1,\"result\":{}}\n{\"id\":2,\"error\":{}}\n");
    }

    #[test]
    fn a_host_that_refuses_or_ends_the_session_says_why() {
        let long = Duration::from_secs(60);
        let (_studio, requests) = duplex();
        let (text, ended) = session(requests, long, |host| {
            hear(host);
            say(host, r#"{"ok":false,"error":"no game running"}"#);
        });
        assert_eq!((text.as_str(), ended.unwrap_err().to_string().as_str()), ("", "no game running"));

        for (last, why) in [(Some(r#"{"fatal":"the pairing was revoked"}"#), "revoked"), (None, "closed the connection")] {
            let (mut studio, requests) = duplex();
            say(&mut studio, "{}");
            let (text, ended) = session(requests, long, move |host| {
                hear(host);
                say(host, r#"{"ok":true}"#);
                hear(host);
                if let Some(last) = last {
                    say(host, last);
                }
            });
            assert!(ended.unwrap_err().to_string().contains(why));
            assert_eq!(text, "");
        }
    }

    #[test]
    fn studio_is_answered_on_its_own_socket() {
        let dir = std::env::temp_dir().join(live_proto::sign::random_id());
        crate::private::new_dir(&dir).unwrap();
        let path = dir.join("s");
        assert!(connect(&path).is_err());
        let listener = agent_proto::local_socket::listen(&path).unwrap();
        let studio = thread::spawn(move || {
            let mut stream = listener.incoming().next().unwrap().unwrap();
            stream.write_all(b"ask\n").unwrap();
            let mut answer = [0; 7];
            stream.read_exact(&mut answer).unwrap();
            answer
        });
        let (mut requests, mut answers) = connect(&path).unwrap();
        let mut line = String::new();
        requests.read_line(&mut line).unwrap();
        assert_eq!(line, "ask\n");
        answers.write_all(b"answer\n").unwrap();
        assert_eq!(&studio.join().unwrap(), b"answer\n");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
