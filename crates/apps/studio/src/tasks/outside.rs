//! A player that is a program of its own: it is given the owner's words and
//! the socket of the job's Studio, and what it prints is what it says to the
//! owner. Its socket is the assistants' one, so the owner's gates hold for
//! whatever it calls there.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::Hands;
use crate::api::server;

/// Between looks at whether it has called or ended.
const PAUSE: Duration = Duration::from_millis(5);

fn failed(what: &'static str) -> impl Fn(std::io::Error) -> String {
    move |e| format!("{what}: {e}")
}

pub(super) fn play(hands: &mut Hands, dir: &Path, asks: &str, player: &[String], most: Duration) -> Result<String, String> {
    let socket = dir.join("s.sock");
    let (listener, calls) = server::listen(&socket).map_err(failed("its socket"))?;
    let theirs = server::chat_socket(&socket);
    let _door = listener.chat(&theirs).map_err(failed("its socket"))?;
    // An empty folder: nothing there is a hint, or to be mended by hand.
    let work = dir.join("work");
    std::fs::create_dir_all(&work).map_err(failed("its folder"))?;
    let said = dir.join("said.txt");
    let out = std::fs::File::create(&said).map_err(failed("its answer"))?;
    let (program, arguments) = player.split_first().ok_or("no player")?;
    let mut child = Command::new(program)
        .args(arguments)
        .current_dir(&work)
        .env(studio_proto::ENV, &theirs)
        .stdin(Stdio::piped())
        .stdout(out)
        .spawn()
        .map_err(|e| format!("{program} did not start: {e}"))?;
    if let Some(mut input) = child.stdin.take() {
        // One that reads nothing has closed its end, and is judged by what
        // it does.
        let _ = input.write_all(format!("{asks}\n").as_bytes());
    }
    let start = Instant::now();
    let ended = loop {
        hands.api.pump(&mut hands.app, &calls);
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if start.elapsed() > most => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(format!("it was not done after {} minutes", most.as_secs() / 60));
            }
            Ok(None) => std::thread::sleep(PAUSE),
            Err(e) => break Err(format!("{program}: {e}")),
        }
    }?;
    if !ended.success() {
        return Err(format!("{program} ended with {ended}"));
    }
    std::fs::read_to_string(&said).map(|said| said.trim().to_owned()).map_err(failed("its answer"))
}
