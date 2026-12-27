//! The driver against a host at the other end of a pipe in memory: what
//! each command says, what it does with the answers, and what it never
//! sends.

use std::cell::RefCell;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use super::*;

/// One end of a two-way pipe. It ends for the other when dropped.
pub(super) struct Pipe {
    out: Sender<Vec<u8>>,
    into: Receiver<Vec<u8>>,
    left: Vec<u8>,
}

pub(super) fn duplex() -> (Pipe, Pipe) {
    let ((a, from_a), (b, from_b)) = (mpsc::channel(), mpsc::channel());
    (Pipe { out: a, into: from_b, left: Vec::new() }, Pipe { out: b, into: from_a, left: Vec::new() })
}

impl Read for Pipe {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        while self.left.is_empty() {
            match self.into.recv() {
                Ok(more) => self.left = more,
                Err(_) => return Ok(0),
            }
        }
        let len = bytes.len().min(self.left.len());
        bytes[..len].copy_from_slice(&self.left[..len]);
        self.left.drain(..len);
        Ok(len)
    }
}

impl Write for Pipe {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.out.send(bytes.to_vec()).map_err(|_| io::ErrorKind::BrokenPipe)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The next line, without its end.
pub(super) fn hear(from: &mut impl BufRead) -> String {
    let mut line = String::new();
    from.read_line(&mut line).unwrap();
    line.strip_suffix('\n').expect("a whole line").to_owned()
}

pub(super) trait Says {
    fn pipe(&mut self) -> &mut Pipe;
}

impl Says for Pipe {
    fn pipe(&mut self) -> &mut Pipe {
        self
    }
}

impl Says for BufReader<Pipe> {
    fn pipe(&mut self) -> &mut Pipe {
        self.get_mut()
    }
}

pub(super) fn say(to: &mut impl Says, line: &str) {
    writeln!(to.pipe(), "{line}").unwrap();
}

/// A host that `answers` one connection after another: `count` of them.
fn host<T: Send + 'static>(
    count: usize,
    answers: impl FnOnce(Vec<BufReader<Pipe>>) -> T + Send + 'static,
) -> (Remote, thread::JoinHandle<T>) {
    let (near, far): (Vec<Pipe>, Vec<Pipe>) = (0..count).map(|_| duplex()).unzip();
    let far = far.into_iter().map(BufReader::new).collect();
    (Remote::Memory(RefCell::new(near.into())), thread::spawn(move || answers(far)))
}

fn request(from: &mut BufReader<Pipe>) -> Value {
    serde_json::from_str(&hear(from)).unwrap()
}

/// A folder of the test's own.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(live_proto::sign::random_id());
        crate::private::new_dir(&dir).unwrap();
        Self(dir)
    }

    fn repo(&self, name: &str) -> PathBuf {
        let repo = self.0.join(name);
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "work"]);
        repo
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(repo: &Path, args: &[&str]) {
    let who = ["-c", "user.name=a", "-c", "user.email=a@example.invalid", "-c", "commit.gpgsign=false"];
    let out = transfer::git(repo).args(who).args(args).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

fn commit(repo: &Path) -> String {
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-q", "--no-verify", "-m", "change"]);
    transfer::resolve_commit(repo, "HEAD").unwrap().unwrap()
}

#[test]
fn a_call_is_one_line_and_a_refusal_is_the_hosts_own_words() {
    let (remote, host) = host(3, |mut calls| {
        let status = request(&mut calls[0]);
        say(&mut calls[0], r#"{"ok":true,"host":"mac"}"#);
        request(&mut calls[1]);
        say(&mut calls[1], r#"{"ok":false,"error":"the player said no"}"#);
        request(&mut calls[2]);
        drop(calls);
        status
    });
    let call = || remote.connect().unwrap().call(json!({"cmd": "status"}));
    assert_eq!(call().unwrap()["host"], "mac");
    assert_eq!(call().unwrap_err().to_string(), "the player said no");
    assert!(call().unwrap_err().to_string().contains("closed the connection"));
    assert_eq!(host.join().unwrap(), json!({"cmd": "status"}));
}

#[test]
fn a_branch_crosses_as_a_bundle_and_a_marked_file_never_leaves() {
    let scratch = Scratch::new();
    let (here, there) = (scratch.repo("here"), scratch.repo("there"));
    std::fs::write(here.join("notes.txt"), "plain\n").unwrap();
    let plain = commit(&here);

    let (remote, host) = host(2, {
        let there = there.clone();
        let dir = scratch.0.clone();
        move |mut calls| {
            let asked = request(&mut calls[0]);
            say(&mut calls[0], r#"{"ok":true,"known":false,"bases":[]}"#);
            let sent = request(&mut calls[1]);
            say(&mut calls[1], r#"{"ok":true}"#);
            let commit = sent["commit"].as_str().unwrap().to_owned();
            let bundle = dir.join("sent.bundle");
            let mut file = std::fs::File::create(&bundle).unwrap();
            let bytes = sent["bytes"].as_u64().unwrap();
            assert_eq!(io::copy(&mut (&mut calls[1]).take(bytes), &mut file).unwrap(), bytes);
            transfer::import_bundle(&there, &bundle, "refs/heads/work", &commit).unwrap();
            say(&mut calls[1], &json!({"ok": true, "commit": commit}).to_string());
            (asked, sent["branch"].clone())
        }
    });
    let branches = ["work".to_owned()];
    assert_eq!(sync_from(&here, &remote, &branches).unwrap(), [("work".to_owned(), plain.clone())]);
    let (asked, branch) = host.join().unwrap();
    assert_eq!(asked, json!({"cmd": "sync_bases", "branch": "work", "commit": plain}));
    assert_eq!(branch, "work");
    assert_eq!(transfer::resolve_commit(&there, &plain).unwrap(), Some(plain.clone()));

    // Built from the disc: the host is asked what it has and is sent nothing.
    std::fs::write(here.join("a wall.bin"), disc_mark::seal(&[7; 5000])).unwrap();
    commit(&here);
    let (remote, host) = self::host(2, move |mut calls| {
        request(&mut calls[0]);
        say(&mut calls[0], &json!({"ok": true, "known": false, "bases": [plain]}).to_string());
        let mut rest = Vec::new();
        for call in &mut calls {
            call.read_to_end(&mut rest).unwrap();
        }
        rest
    });
    let why = sync_from(&here, &remote, &branches).unwrap_err().to_string();
    assert!(why.starts_with("a wall.bin is built from your own disc"), "{why}");
    let file = here.join("a wall.bin").display().to_string();
    assert!(put_cmd(&remote, vec![file]).is_err());
    drop(remote);
    assert_eq!(host.join().unwrap(), b"");
}

#[test]
fn a_run_comes_back_as_files_only_once_the_host_says_it_was_whole() {
    let scratch = Scratch::new();
    let run = scratch.0.join("runs/0007");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(run.join("run.log"), "lines\n").unwrap();
    let archive = scratch.0.join("run.tar");
    let packed = transfer::tar()
        .arg("-cf")
        .arg(&archive)
        .arg("-C")
        .arg(scratch.0.join("runs"))
        .arg("0007")
        .status()
        .unwrap();
    assert!(packed.success());

    let (remote, host) = host(2, move |mut calls| {
        for (call, end) in calls.iter_mut().zip([r#"{"ok":true}"#, r#"{"ok":false,"error":"tar failed"}"#]) {
            assert_eq!(request(call), json!({"cmd": "fetch", "id": "0007"}));
            say(call, r#"{"ok":true}"#);
            transfer::send_archive(std::fs::File::open(&archive).unwrap(), call.get_mut()).unwrap();
            say(call, end);
        }
    });
    let to = scratch.0.join("got");
    let dest = fetch(&remote, "0007", Some(to.clone())).unwrap();
    assert_eq!(dest, to.join("0007"));
    assert_eq!(std::fs::read_to_string(dest.join("run.log")).unwrap(), "lines\n");
    let other = scratch.0.join("not whole");
    assert_eq!(fetch(&remote, "0007", Some(other.clone())).unwrap_err().to_string(), "tar failed");
    assert!(!other.exists());
    host.join().unwrap();
}
