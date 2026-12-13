//! `h2 lab studio`: agent API lines on stdin and stdout, relayed to one
//! session on the host (host/studio.rs). Nothing else is printed.

use std::io::{self, BufRead, Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use super::{Conn, Remote};
use crate::proto;

/// How long stdin is quiet before a heartbeat: it keeps the connection
/// past the host's idle timeout and notices a revoked pairing.
const HEARTBEAT: Duration = Duration::from_secs(5);

/// Most bytes of one line from the host.
const RESPONSE_MAX: u64 = 128 << 20;

pub(super) fn run(r: &Remote, args: Vec<String>) -> Result<()> {
    let (mut target, mut pid, mut act) = (None, None, false);
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--pid" => {
                pid = Some(
                    it.next()
                        .context("--pid needs a process id")?
                        .parse::<u32>()
                        .context("--pid needs a process id")?,
                )
            }
            "--act" => act = true,
            _ if target.is_none() && !a.starts_with('-') => target = Some(a),
            _ => return Err(super::HELP_STUDIO.unknown(&a)),
        }
    }
    let target =
        target.ok_or_else(|| super::HELP_STUDIO.error("studio needs a job id or `player`"))?;
    proto::validate(&proto::Request::Studio {
        target: target.clone(),
        pid,
        act,
    })?;
    let mut conn = r.connect()?;
    conn.call(json!({"cmd": "studio", "target": target, "pid": pid, "act": act}))
        .map_err(pairing_error)?;
    relay(&mut conn)
}

fn relay(conn: &mut Conn) -> Result<()> {
    // Stdin has its own thread so a quiet one still sends heartbeats.
    let (send, lines) = mpsc::sync_channel::<io::Result<String>>(0);
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    let mut stdout = io::stdout().lock();
    loop {
        let line = match lines.recv_timeout(HEARTBEAT) {
            Ok(line) => line.context("reading stdin")?,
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
        match stdout
            .write_all(answer.as_bytes())
            .and_then(|()| stdout.flush())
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
    fn an_unsupported_host_and_an_unavailable_game_are_distinct() {
        let message = |why: &str| super::pairing_error(anyhow::anyhow!("{why}")).to_string();
        assert!(
            message("unknown variant `studio`, expected one of `status`, `update`")
                .contains("Update h2-lab on the host")
        );
        assert_eq!(message("no game running"), "no game running");
    }
}
