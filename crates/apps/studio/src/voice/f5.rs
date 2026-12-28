//! Our own voice model, `voice-f5` (crates/platform/voice-f5), run as a
//! process of its own after everything else on the machine: it is taught a
//! voice (`teach`), and says lines (`serve`, which keeps the model loaded
//! between them). It is found beside Studio. The voice it starts from is
//! fetched once. docs/apps/studio/voice-cloning.md, "The voice model".

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use host_shell::process::{Tree, idle};
use serde_json::{Value, json};
use voice_teach::{Event, event, run::ADAPTER};

use super::VoiceError;
use super::maker::StopWith;
use super::sidecar::{Progress, Sidecar, Stopper};

/// The program's name, beside Studio's own.
pub const PROGRAM: &str = "voice-f5";

/// What the voice it starts from may be used for.
pub const TERMS: &str = "CC BY-NC 4.0";

/// Where that voice is from, at one revision (voice-f5's README, "Inputs").
const FROM: &str =
    "https://huggingface.co/aufklarer/F5TTS-v1-Base-MLX-fp16/resolve/685e88161a2841a5f102a6f8094613ba7131e350";

/// A file of it.
pub struct Part {
    name: &'static str,
    bytes: u64,
    sha256: &'static str,
}

pub const PARTS: [Part; 3] = [
    Part { name: "vocab.txt", bytes: 13_800, sha256: "2a05f992e00af9b0bd3800a8d23e78d520dbd705284ed2eedb5f4bd29398fa3c" },
    Part {
        name: "vocos.safetensors",
        bytes: 27_178_204,
        sha256: "d84bd1b98cc7bec8730213f52ce732b33ee3dac97ac8900bc2ea8d42278166d5",
    },
    Part {
        name: "model.safetensors",
        bytes: 674_238_088,
        sha256: "56b9649afb6a1d7e011fb8f655157ae39fd41a95debb496668718e584401b2eb",
    },
];

/// All of it.
pub fn base_bytes() -> u64 {
    PARTS.iter().map(|p| p.bytes).sum()
}

/// Whether the voice it starts from is in `dir`, whole.
pub fn base_there(dir: &Path) -> bool {
    PARTS.iter().all(|p| fs::metadata(dir.join(p.name)).is_ok_and(|m| m.len() == p.bytes))
}

/// The program, beside Studio: beside the name it was started by, or beside
/// the file that is.
pub fn beside() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let real = fs::canonicalize(&exe).ok();
    let dirs: Vec<PathBuf> = [Some(exe), real].into_iter().flatten().filter_map(|e| Some(e.parent()?.to_owned())).collect();
    host_shell::program::find(PROGRAM, &dirs, Path::is_file)
}

/// The process that runs, which another thread can end.
#[derive(Clone, Default)]
struct Going {
    head: Arc<Mutex<Option<(Child, Tree)>>>,
    /// It was told to stop.
    stopped: Arc<AtomicBool>,
}

impl Going {
    fn head(&self) -> MutexGuard<'_, Option<(Child, Tree)>> {
        self.head.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts `command`, unless it was told to stop before. What it writes to
    /// standard error is gathered on a thread, so that it never waits for a
    /// reader.
    fn start(&self, command: &mut Command) -> Result<(Ends, JoinHandle<String>), VoiceError> {
        if self.was_stopped() {
            return Err(stopped());
        }
        let started = Tree::spawn(command.stderr(Stdio::piped()));
        let (mut child, tree) =
            started.map_err(|e| VoiceError::Setup(format!("{} did not start: {e}", command.get_program().to_string_lossy())))?;
        let ends = Ends { ask: child.stdin.take(), tells: child.stdout.take() };
        let mut errors = child.stderr.take();
        let wrote = std::thread::spawn(move || {
            let mut text = Vec::new();
            if let Some(e) = &mut errors {
                let _ = e.read_to_end(&mut text);
            }
            String::from_utf8_lossy(&text).into_owned()
        });
        *self.head() = Some((child, tree));
        // Told while it was being started, when there was nothing to end.
        if self.was_stopped() {
            self.end();
        }
        Ok((ends, wrote))
    }

    fn end(&self) {
        if let Some((child, tree)) = self.head().as_mut() {
            let _ = tree.kill(child);
        }
    }

    /// Whether it has ended by now.
    fn ended(&self) -> io::Result<Option<ExitStatus>> {
        self.head().as_mut().map_or(Ok(None), |(child, _)| child.try_wait())
    }

    fn wait(&self) -> io::Result<ExitStatus> {
        let (mut child, _tree) = self.head().take().ok_or(io::ErrorKind::NotFound)?;
        child.wait()
    }

    fn was_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    fn stopper(&self) -> Stopper {
        let going = self.clone();
        Box::new(move || {
            going.stopped.store(true, Ordering::SeqCst);
            going.end();
        })
    }
}

/// The ends of a child that are talked through.
struct Ends {
    ask: Option<ChildStdin>,
    tells: Option<ChildStdout>,
}

fn stopped() -> VoiceError {
    VoiceError::Model("it was stopped".into())
}

/// Fetches the voice the model starts from into `dir`, a file at a time, and
/// checks each. One that was stopped goes on from where it was.
pub fn fetch(dir: &Path, on: &mut dyn FnMut(&Progress), stop_with: StopWith<'_>) -> Result<(), VoiceError> {
    fetch_from(FROM, &PARTS, dir, on, stop_with)
}

fn fetch_from(from: &str, parts: &[Part], dir: &Path, on: &mut dyn FnMut(&Progress), stop_with: StopWith<'_>) -> Result<(), VoiceError> {
    let io = |p: &Path, e: io::Error| VoiceError::Io(format!("{}: {e}", p.display()));
    fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
    let going = Going::default();
    stop_with(Some(going.stopper()));
    let total = parts.iter().map(|p| p.bytes).sum();
    let mut before = 0;
    let long = |p: &Path| fs::metadata(p).map_or(0, |m| m.len());
    for part in parts {
        let whole = dir.join(part.name);
        let half = dir.join(format!("{}.part", part.name));
        if long(&whole) != part.bytes {
            if long(&half) > part.bytes {
                fs::remove_file(&half).map_err(|e| io(&half, e))?;
            }
            if long(&half) < part.bytes {
                let mut curl = Command::new("curl");
                curl.args(["--location", "--fail", "--silent", "--show-error", "--continue-at", "-", "--output"])
                    .arg(&half)
                    .arg(format!("{from}/{}", part.name))
                    .stdin(Stdio::null())
                    .stdout(Stdio::null());
                let (_, wrote) = going.start(&mut curl)?;
                let status = loop {
                    if let Some(status) = going.ended().map_err(|e| io(&half, e))? {
                        break status;
                    }
                    on(&Progress::new("fetch", before + long(&half), total));
                    std::thread::sleep(Duration::from_millis(200));
                };
                if going.was_stopped() {
                    return Err(stopped());
                }
                if !status.success() {
                    let why = wrote.join().unwrap_or_default();
                    return Err(VoiceError::Setup(format!("The voice model could not be fetched: {}", why.trim())));
                }
            }
            let mut sum = content_hash::Hasher::default();
            let mut file = fs::File::open(&half).map_err(|e| io(&half, e))?;
            let mut block = vec![0; 1 << 20];
            loop {
                match file.read(&mut block).map_err(|e| io(&half, e))? {
                    0 => break,
                    n => sum.update(&block[..n]),
                }
            }
            if sum.finish().to_string() != part.sha256 {
                fs::remove_file(&half).map_err(|e| io(&half, e))?;
                return Err(VoiceError::Setup(format!("{} is not the file it should be. Fetch it again", part.name)));
            }
            fs::rename(&half, &whole).map_err(|e| io(&whole, e))?;
        }
        before += part.bytes;
        on(&Progress::new("fetch", before, total));
    }
    Ok(())
}

/// The model loaded, waiting for lines to say.
struct Serving {
    ask: ChildStdin,
    tells: BufReader<ChildStdout>,
    wrote: JoinHandle<String>,
}

/// The answer to what was asked; `None` when there is none to come.
fn answer(tells: &mut impl BufRead, on: &mut dyn FnMut(&Progress)) -> Option<Result<Value, VoiceError>> {
    for line in tells.lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(p) = v.get("progress") {
            let count = |k: &str| p[k].as_u64().unwrap_or(0);
            let mut told = Progress::new(p["stage"].as_str().unwrap_or_default(), count("done"), count("total"));
            told.text = p["text"].as_str().map(str::to_owned);
            on(&told);
        } else if let Some(ok) = v.get("ok") {
            return Some(Ok(ok.clone()));
        } else if let Some(why) = v["error"].as_str() {
            return Some(Err(VoiceError::Model(why.to_owned())));
        }
    }
    None
}

/// The program, as what says lines and is taught voices.
pub struct F5 {
    program: PathBuf,
    base: PathBuf,
    going: Going,
    serving: Option<Serving>,
}

impl F5 {
    pub fn new(program: PathBuf, base: PathBuf) -> F5 {
        F5 { program, base, going: Going::default(), serving: None }
    }

    fn serve(&self) -> Result<Serving, VoiceError> {
        let mut command = idle(&self.program);
        command.arg("serve").arg(&self.base).stdin(Stdio::piped()).stdout(Stdio::piped());
        let (ends, wrote) = self.going.start(&mut command)?;
        let gone = || VoiceError::Model("the voice model has no way to be asked".into());
        Ok(Serving { ask: ends.ask.ok_or_else(gone)?, tells: BufReader::new(ends.tells.ok_or_else(gone)?), wrote })
    }

    /// Why the process that has ended did.
    fn why(&self, wrote: JoinHandle<String>) -> VoiceError {
        self.going.end();
        let status = self.going.wait();
        if self.going.was_stopped() {
            return stopped();
        }
        VoiceError::Model(event::why(&wrote.join().unwrap_or_default()).unwrap_or_else(|| match status {
            Ok(s) => format!("the voice model ended by itself ({s})"),
            Err(e) => format!("the voice model ended by itself: {e}"),
        }))
    }

    /// Asks the process that serves. It ends by itself when nothing was asked
    /// for a while, so one that is gone is started again, once.
    fn ask(&mut self, op: &str, params: &Value, on: &mut dyn FnMut(&Progress)) -> Result<Value, VoiceError> {
        let asked = json!({"op": op, "params": params}).to_string();
        let mut again = self.serving.is_some();
        loop {
            let mut side = match self.serving.take() {
                Some(s) => s,
                None => self.serve()?,
            };
            let heard = writeln!(side.ask, "{asked}").and_then(|()| side.ask.flush()).is_ok();
            let answer = if heard { answer(&mut side.tells, on) } else { None };
            if let Some(answer) = answer {
                self.serving = Some(side);
                return answer;
            }
            let why = self.why(side.wrote);
            if self.going.was_stopped() || !std::mem::take(&mut again) {
                return Err(why);
            }
        }
    }

    /// Lets the process that serves go, with the memory it holds.
    fn rest(&mut self) {
        if self.serving.take().is_some() {
            self.going.end();
            let _ = self.going.wait();
        }
    }

    fn teach(&mut self, params: &Value, on: &mut dyn FnMut(&Progress)) -> Result<Value, VoiceError> {
        self.rest();
        let path = |k: &str| params[k].as_str().map(PathBuf::from);
        let need = |k: &str| path(k).ok_or_else(|| VoiceError::Invalid(format!("{k} is missing")));
        let out = need("out")?;
        let mut command = idle(&self.program);
        command.arg("teach").args([&self.base, &need("manifest")?, &out]).stdin(Stdio::null()).stdout(Stdio::piped());
        for k in ["steps", "every"] {
            if let Some(n) = params[k].as_u64() {
                command.args([format!("--{k}"), n.to_string()]);
            }
        }
        for k in ["say", "like"] {
            if let Some(v) = params[k].as_str() {
                command.args([format!("--{k}").as_str(), v]);
            }
        }
        let (ends, wrote) = self.going.start(&mut command)?;
        let mut left_out = Vec::new();
        let (mut steps, mut done) = (params["steps"].as_u64(), false);
        for line in ends.tells.into_iter().flat_map(|t| BufReader::new(t).lines()).map_while(Result::ok) {
            match Event::of(&line) {
                Some(Event::Loading { .. }) => on(&Progress::new("load", 0, 0)),
                Some(Event::Step { step, of, loss }) => {
                    steps = Some(of);
                    let mut p = Progress::new("train", step, of);
                    p.text = Some(format!("loss {loss:.4}"));
                    on(&p);
                }
                Some(Event::Saying { n, of, step }) => {
                    let mut p = Progress::new("hear", n as u64, of as u64);
                    p.text = Some(format!("after step {step}"));
                    on(&p);
                }
                Some(Event::LeftOut(why)) => left_out.push(why),
                Some(Event::Done { .. }) => done = true,
                Some(Event::Used { .. } | Event::GoingOn { .. } | Event::Point { .. }) | None => {}
            }
        }
        if !done || self.going.was_stopped() {
            return Err(self.why(wrote));
        }
        let _ = self.going.wait();
        Ok(json!({"checkpoint": out.join(ADAPTER).display().to_string(), "steps": steps, "left_out": left_out}))
    }
}

impl Drop for F5 {
    fn drop(&mut self) {
        self.going.end();
        let _ = self.going.wait();
    }
}

impl Sidecar for F5 {
    fn call(&mut self, op: &str, params: Value, on: &mut dyn FnMut(&Progress)) -> Result<Value, VoiceError> {
        match op {
            "train" => self.teach(&params, on),
            _ => self.ask(op, &params, on),
        }
    }

    fn stopper(&self) -> Option<Stopper> {
        Some(self.going.stopper())
    }
}

/// Over a shell script in the program's place: the real one needs the model.
#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    struct Temp(PathBuf);
    impl Temp {
        fn new(name: &str) -> Temp {
            let dir = std::env::temp_dir().join(format!("studio-f5-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }

        fn program(&self, script: &str) -> F5 {
            let at = self.0.join(PROGRAM);
            fs::write(&at, format!("#!/bin/sh\n{script}")).unwrap();
            fs::set_permissions(&at, fs::Permissions::from_mode(0o755)).unwrap();
            F5::new(at, self.0.join("base"))
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_line_is_asked_for_and_one_that_went_to_sleep_is_started_again() {
        let t = Temp::new("serve");
        // Answers once and goes, as one that nothing was asked of does.
        let mut f = t.program(
            "echo started >> \"$0.log\"\nread line\n\
             echo '{\"progress\": {\"stage\": \"load\", \"done\": 0, \"total\": 0, \"text\": null}}'\n\
             case \"$line\" in *Boom*) echo '{\"error\": \"boom\"}';; *) echo '{\"ok\": {\"out\": \"a.wav\"}}';; esac\n",
        );
        let mut stages = Vec::new();
        for _ in 0..2 {
            let r = f.call("say", json!({"text": "Hold on."}), &mut |p| stages.push(p.stage.clone())).unwrap();
            assert_eq!(r["out"], "a.wav");
        }
        assert_eq!(stages, ["load", "load"]);
        assert_eq!(fs::read_to_string(t.0.join("voice-f5.log")).unwrap().lines().count(), 2);
        let e = f.call("say", json!({"text": "Boom"}), &mut |_| {}).unwrap_err();
        assert!(matches!(&e, VoiceError::Model(m) if m == "boom"), "{e:?}");
    }

    #[test]
    fn a_teaching_tells_its_steps_and_what_goes_wrong_is_a_sentence() {
        let t = Temp::new("teach");
        let mut f = t.program(
            "echo \"$@\" > \"$0.args\"\necho 'Loading the base on wgpu'\necho 'Left out: a.wav is silent'\n\
             echo 'step 1 of 2  loss 0.5000  1.00 s a step  1 s left'\necho 'saying 1 of 3 after step 1'\n\
             echo 'step 2 of 2  loss 0.2500  1.00 s a step  0 s left'\necho \"Done: $4\"\n",
        );
        let params = json!({"manifest": "t.jsonl", "out": "/m/run", "steps": 2, "say": "/m/say.txt", "every": 1});
        let mut told = Vec::new();
        let r = f.call("train", params.clone(), &mut |p| told.push((p.stage.clone(), p.done, p.total, p.text.clone()))).unwrap();
        assert_eq!(r, json!({"checkpoint": "/m/run/adapter.safetensors", "steps": 2, "left_out": ["a.wav is silent"]}));
        assert_eq!(told[1], ("train".into(), 1, 2, Some("loss 0.5000".into())));
        assert_eq!(told[2], ("hear".into(), 1, 3, Some("after step 1".into())));
        let args = fs::read_to_string(t.0.join("voice-f5.args")).unwrap();
        assert!(args.starts_with("teach ") && args.contains("t.jsonl /m/run --steps 2 --every 1 --say /m/say.txt"), "{args}");

        let mut f = t.program("echo 'Error: no training clips' >&2\nexit 1\n");
        let e = f.call("train", params, &mut |_| {}).unwrap_err();
        assert!(matches!(&e, VoiceError::Model(m) if m == "no training clips"), "{e:?}");
    }

    #[test]
    fn a_teaching_that_is_stopped_ends_at_once() {
        let t = Temp::new("stop");
        let mut f = t.program("echo 'step 1 of 9  loss 0.5'\nexec sleep 60\n");
        let stop = f.stopper().unwrap();
        let began = std::time::Instant::now();
        let e = f.call("train", json!({"manifest": "t", "out": "o"}), &mut |_| stop()).unwrap_err();
        assert!(matches!(&e, VoiceError::Model(m) if m.contains("stopped")), "{e:?}");
        assert!(began.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn what_is_fetched_is_checked_and_what_is_there_is_not_fetched_again() {
        let t = Temp::new("fetch");
        let from = t.0.join("from");
        let to = t.0.join("to");
        fs::create_dir_all(&from).unwrap();
        fs::write(from.join("a"), b"abc").unwrap();
        let part = |sha256| [Part { name: "a", bytes: 3, sha256 }];
        let url = format!("file://{}", from.display());
        let wrong = fetch_from(&url, &part("00"), &to, &mut |_| {}, &|_| {}).unwrap_err();
        assert!(wrong.to_string().contains("not the file it should be"), "{wrong}");
        assert!(!to.join("a").exists() && !to.join("a.part").exists());
        let right = part("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let mut last = None;
        fetch_from(&url, &right, &to, &mut |p| last = Some((p.done, p.total)), &|_| {}).unwrap();
        assert_eq!((fs::read(to.join("a")).unwrap(), last), (b"abc".to_vec(), Some((3, 3))));
        fetch_from("file:///nowhere", &right, &to, &mut |_| {}, &|_| {}).unwrap();
        assert!(!base_there(&to));
        assert_eq!(base_bytes(), 701_430_092);
    }
}
