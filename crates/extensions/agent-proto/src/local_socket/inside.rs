//! A game's agent reached only by the app it runs in. The Apple TV and iPhone
//! apps hold the game and the link to a person's computer in one process, and
//! tvOS refuses a socket at a path ("Operation not permitted"). Here the two
//! ends are a pair of connected sockets, which has no file and asks the
//! system for nothing.

use std::io;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// What the address of such an agent begins with (`H2_AGENT=inside:game`).
pub const SCHEME: &str = "inside:";

type Doors = Vec<(PathBuf, Sender<UnixStream>)>;

static DOORS: Mutex<Doors> = Mutex::new(Vec::new());

fn doors() -> MutexGuard<'static, Doors> {
    DOORS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether `path` is such an address and no file.
pub fn is(path: &Path) -> bool {
    path.to_str().is_some_and(|p| p.starts_with(SCHEME))
}

/// Whether a game listens at `path`.
pub fn is_open(path: &Path) -> bool {
    doors().iter().any(|(at, _)| at == path)
}

/// Listens at `path`, in place of a game that did before.
pub fn listen(path: &Path) -> Receiver<UnixStream> {
    let (knocks, answers) = channel();
    let mut doors = doors();
    doors.retain(|(at, _)| at != path);
    doors.push((path.to_owned(), knocks));
    answers
}

/// Connects to the game that listens at `path`.
pub fn connect(path: &Path) -> io::Result<UnixStream> {
    let (ours, theirs) = UnixStream::pair()?;
    let mut doors = doors();
    let Some(door) = doors.iter().position(|(at, _)| at == path) else {
        return Err(io::ErrorKind::ConnectionRefused.into());
    };
    if doors[door].1.send(theirs).is_err() {
        doors.remove(door);
        return Err(io::ErrorKind::ConnectionRefused.into());
    }
    Ok(ours)
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;

    #[test]
    fn a_connection_inside_the_app_goes_both_ways_with_no_file() {
        let at = Path::new("inside:both-ways");
        assert!(is(at) && !is(Path::new("/tmp/h2.sock")));
        assert!(!is_open(at) && connect(at).is_err());
        let knocks = listen(at);
        let mut ours = connect(at).unwrap();
        let mut theirs = knocks.recv().unwrap();
        ours.write_all(b"ask").unwrap();
        theirs.write_all(b"yes").unwrap();
        let (mut asked, mut said) = ([0; 3], [0; 3]);
        theirs.read_exact(&mut asked).unwrap();
        ours.read_exact(&mut said).unwrap();
        assert_eq!((&asked, &said), (b"ask", b"yes"));
        assert!(is_open(at) && !at.exists());
    }

    #[test]
    fn a_game_that_ended_refuses_and_the_next_one_answers() {
        let at = Path::new("inside:again");
        drop(listen(at));
        assert_eq!(
            connect(at).unwrap_err().kind(),
            io::ErrorKind::ConnectionRefused
        );
        assert!(!is_open(at));
        let old = listen(at);
        let new = listen(at);
        connect(at).unwrap();
        assert!(old.recv().is_err() && new.recv().is_ok());
    }
}
