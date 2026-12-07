//! "Make with code": a generator script run in a sandbox sidecar.
//!
//! A script is a Python file that answers `--describe` with its parameters
//! and, run as `script --out <dir> --params <file>`, writes `out.png` or
//! `out.wav` into the directory. The sidecar is `sandbox-exec` on macOS:
//! the script reads anything but writes only its output directory, and has
//! no network. Elsewhere there is no sandbox, so nothing runs
//! (docs/apps/studio/asset-makers.md, "The sandbox").

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

/// The environment variable that names the interpreter (default
/// `python3`).
pub const PYTHON_ENV: &str = "H2_MAKE_PYTHON";
/// How long a run may take.
pub const TIMEOUT: Duration = Duration::from_secs(60);
/// The largest output file a run may leave.
pub const MAX_OUTPUT: u64 = 64 << 20;
/// Characters of a script's output kept.
const LOG_KEEP: usize = 4000;

/// One parameter a script exposes: a slider, a switch, a choice or a colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: String,
    pub label: String,
    /// `float`, `int`, `bool`, `choice` or `color`.
    pub kind: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub default: Value,
    pub options: Vec<String>,
}

impl Param {
    pub fn json(&self) -> Value {
        json!({
            "name": self.name, "label": self.label, "type": self.kind,
            "min": self.min, "max": self.max, "default": self.default,
            "options": self.options,
        })
    }

    /// Checks `v` against the parameter; the value to give the script.
    pub fn check(&self, v: &Value) -> Result<Value, String> {
        let bad = |want: &str| format!("param {}: {want}, not {v}", self.name);
        match self.kind.as_str() {
            "float" | "int" => {
                let x = v.as_f64().ok_or_else(|| bad("a number"))?;
                if self.min.is_some_and(|m| x < m) || self.max.is_some_and(|m| x > m) {
                    return Err(format!(
                        "param {}: {x} is outside {} to {}",
                        self.name,
                        self.min.map_or("-inf".into(), |m| m.to_string()),
                        self.max.map_or("inf".into(), |m| m.to_string())
                    ));
                }
                Ok(if self.kind == "int" { json!(x.round() as i64) } else { json!(x) })
            }
            "bool" => v.as_bool().map(Value::Bool).ok_or_else(|| bad("true or false")),
            "choice" => match v.as_str() {
                Some(s) if self.options.iter().any(|o| o == s) => Ok(v.clone()),
                _ => Err(bad(&format!("one of {:?}", self.options))),
            },
            "color" => match v.as_str() {
                Some(s) if s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit()) => {
                    Ok(v.clone())
                }
                _ => Err(bad("a colour as #rrggbb")),
            },
            other => Err(format!("param {}: unknown type {other:?}", self.name)),
        }
    }
}

/// What `--describe` answered.
#[derive(Clone, Debug, PartialEq)]
pub struct Described {
    /// `png` or `wav`.
    pub output: String,
    pub params: Vec<Param>,
}

impl Described {
    /// Reads the script's `--describe` JSON:
    /// `{"output": "png", "params": [{name, type, min?, max?, default, label?, options?}]}`.
    pub fn parse(text: &str) -> Result<Described, String> {
        let v: Value = serde_json::from_str(text.trim())
            .map_err(|e| format!("--describe printed no JSON ({e}): {}", clip(text, 200)))?;
        let output = v["output"].as_str().unwrap_or("png").to_owned();
        if output != "png" && output != "wav" {
            return Err(format!("output is png or wav, not {output:?}"));
        }
        let mut params = Vec::new();
        for p in v["params"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
            let name = p["name"].as_str().filter(|n| !n.is_empty()).ok_or("a param has no name")?.to_owned();
            let param = Param {
                label: p["label"].as_str().unwrap_or(&name).to_owned(),
                kind: p["type"].as_str().unwrap_or("float").to_owned(),
                min: p["min"].as_f64(),
                max: p["max"].as_f64(),
                default: p["default"].clone(),
                options: p["options"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|o| o.as_str().map(str::to_owned)).collect())
                    .unwrap_or_default(),
                name,
            };
            param.check(&param.default).map_err(|e| format!("its default: {e}"))?;
            params.push(param);
        }
        Ok(Described { output, params })
    }

    /// The params to run with: the defaults, then `given` over them. A name
    /// the script does not expose, or a value out of range, is refused.
    pub fn resolve(&self, given: &Map<String, Value>) -> Result<Map<String, Value>, String> {
        for k in given.keys() {
            if !self.params.iter().any(|p| &p.name == k) {
                let names: Vec<_> = self.params.iter().map(|p| p.name.as_str()).collect();
                return Err(format!("the script has no param {k:?} (it has {names:?})"));
            }
        }
        let mut out = Map::new();
        for p in &self.params {
            let v = given.get(&p.name).unwrap_or(&p.default);
            out.insert(p.name.clone(), p.check(v)?);
        }
        Ok(out)
    }
}

/// What a finished run left.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub path: PathBuf,
    /// `png` or `wav`.
    pub kind: String,
    /// A picture's size, or a sound's frames and rate.
    pub width: u32,
    pub height: u32,
    pub frames: u64,
    pub rate: u32,
}

impl Output {
    pub fn json(&self) -> Value {
        if self.kind == "png" {
            json!({"path": self.path.display().to_string(), "kind": "png", "width": self.width, "height": self.height})
        } else {
            json!({"path": self.path.display().to_string(), "kind": "wav", "frames": self.frames, "rate": self.rate,
                   "duration_ms": self.frames * 1000 / self.rate.max(1) as u64})
        }
    }
}

/// Why a run made nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct RunError {
    /// `sandbox_unavailable`, `no_interpreter`, `failed`, `timeout`, `no_output` or `bad_output`.
    pub kind: &'static str,
    pub why: String,
    pub log: String,
}

/// The sandbox profile: everything readable, only `out` writable, no
/// network.
pub fn profile(out: &Path) -> Result<String, String> {
    let s = out.to_str().ok_or("the output directory is not UTF-8")?;
    if s.contains('"') || s.contains('\\') {
        return Err(format!("{s}: quotes and backslashes cannot go in a sandbox profile"));
    }
    Ok(format!(
        "(version 1)\n(allow default)\n(deny network*)\n(deny file-write*)\n\
         (allow file-write* (subpath \"{s}\"))\n(allow file-write* (literal \"/dev/null\"))\n"
    ))
}

fn interpreter() -> String {
    std::env::var(PYTHON_ENV).ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "python3".into())
}

/// Whether this machine has the sandbox sidecar.
pub fn sandbox_available() -> bool {
    cfg!(target_os = "macos") && Path::new("/usr/bin/sandbox-exec").is_file()
}

/// What a script printed, and whether it exited 0.
struct Ran {
    ok: bool,
    stdout: String,
    stderr: String,
}

fn run_script(script: &Path, out: &Path, args: &[String]) -> Result<Ran, RunError> {
    let fail = |kind, why: String| RunError { kind, why, log: String::new() };
    if !sandbox_available() {
        return Err(fail(
            "sandbox_unavailable",
            "a generator script runs only inside a sandbox, and this machine has none (macOS sandbox-exec)".into(),
        ));
    }
    std::fs::create_dir_all(out.join(".tmp")).map_err(|e| fail("failed", format!("{}: {e}", out.display())))?;
    let out = std::fs::canonicalize(out).map_err(|e| fail("failed", format!("{}: {e}", out.display())))?;
    let script = std::fs::canonicalize(script).map_err(|e| fail("failed", format!("{}: {e}", script.display())))?;
    let profile = profile(&out).map_err(|e| fail("failed", e))?;
    let mut cmd = Command::new("/usr/bin/sandbox-exec");
    cmd.arg("-p")
        .arg(profile)
        .arg(interpreter())
        .arg(&script)
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin")
        .env("HOME", &out)
        .env("TMPDIR", out.join(".tmp"))
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .current_dir(&out)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| {
        let kind = if e.kind() == std::io::ErrorKind::NotFound { "no_interpreter" } else { "failed" };
        fail(kind, format!("sandbox-exec: {e}"))
    })?;
    let mut stdout = child.stdout.take().expect("piped");
    let mut stderr = child.stderr.take().expect("piped");
    let a = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        s
    });
    let b = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    let deadline = Instant::now() + TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RunError {
                    kind: "timeout",
                    why: format!("the script ran longer than {} seconds", TIMEOUT.as_secs()),
                    log: String::new(),
                });
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(e) => return Err(fail("failed", e.to_string())),
        }
    };
    Ok(Ran { ok: status.success(), stdout: a.join().unwrap_or_default(), stderr: b.join().unwrap_or_default() })
}

fn clip(s: &str, n: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= n { s.to_owned() } else { format!("{}...", s.chars().take(n).collect::<String>()) }
}

/// Asks the script what it exposes.
pub fn describe(script: &Path, scratch: &Path) -> Result<Described, RunError> {
    let ran = run_script(script, scratch, &["--describe".into()])?;
    if !ran.ok {
        return Err(RunError { kind: "failed", why: "--describe exited with an error".into(), log: clip(&ran.stderr, LOG_KEEP) });
    }
    Described::parse(&ran.stdout).map_err(|why| RunError { kind: "bad_output", why, log: clip(&ran.stderr, LOG_KEEP) })
}

/// What a run answers.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub output: Output,
    pub log: String,
}

/// Runs the script with `params` into `out` (cleared of an old `out.*`).
pub fn run(script: &Path, out: &Path, params: &Map<String, Value>, kind: &str) -> Result<Made, RunError> {
    let fail = |kind, why: String| RunError { kind, why, log: String::new() };
    std::fs::create_dir_all(out).map_err(|e| fail("failed", format!("{}: {e}", out.display())))?;
    for ext in ["png", "wav"] {
        let _ = std::fs::remove_file(out.join(format!("out.{ext}")));
    }
    let file = out.join("params.json");
    std::fs::write(&file, serde_json::to_vec_pretty(params).expect("plain data"))
        .map_err(|e| fail("failed", format!("{}: {e}", file.display())))?;
    // A relative `--out` would be read from the sandbox's cwd: say it whole.
    let abs = std::fs::canonicalize(out).map_err(|e| fail("failed", e.to_string()))?;
    let args = vec!["--out".into(), abs.display().to_string(), "--params".into(), abs.join("params.json").display().to_string()];
    let ran = run_script(script, out, &args)?;
    let log = clip(&format!("{}{}", ran.stdout, ran.stderr), LOG_KEEP);
    if !ran.ok {
        return Err(RunError { kind: "failed", why: "the script exited with an error".into(), log });
    }
    let path = out.join(format!("out.{kind}"));
    let meta = std::fs::metadata(&path).map_err(|_| RunError {
        kind: "no_output",
        why: format!("the script left no out.{kind} in its output directory"),
        log: log.clone(),
    })?;
    if meta.len() > MAX_OUTPUT {
        return Err(RunError { kind: "bad_output", why: format!("out.{kind} is {} bytes, over the {MAX_OUTPUT} cap", meta.len()), log });
    }
    let bytes = std::fs::read(&path).map_err(|e| fail("failed", e.to_string()))?;
    let output = read_output(&path, kind, &bytes).map_err(|why| RunError { kind: "bad_output", why, log: log.clone() })?;
    Ok(Made { output, log })
}

fn read_output(path: &Path, kind: &str, bytes: &[u8]) -> Result<Output, String> {
    if kind == "png" {
        let (w, h, _) = bitmap_edit::decode_png(bytes).map_err(|e| format!("out.png is not a PNG Studio reads: {e}"))?;
        return Ok(Output { path: path.to_owned(), kind: "png".into(), width: w, height: h, frames: 0, rate: 0 });
    }
    let (rate, frames) = wav_info(bytes)?;
    Ok(Output { path: path.to_owned(), kind: "wav".into(), width: 0, height: 0, frames, rate })
}

/// The sample rate and frame count of a 16-bit PCM WAV.
pub fn wav_info(b: &[u8]) -> Result<(u32, u64), String> {
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err("out.wav is not a RIFF WAVE file".into());
    }
    let (mut rate, mut channels, mut bits, mut data) = (0u32, 0u16, 0u16, None);
    let mut at = 12;
    while at + 8 <= b.len() {
        let id = &b[at..at + 4];
        let len = u32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &b[at + 8..(at + 8 + len).min(b.len())];
        if id == b"fmt " && body.len() >= 16 {
            channels = u16::from_le_bytes([body[2], body[3]]);
            rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            bits = u16::from_le_bytes([body[14], body[15]]);
        } else if id == b"data" {
            data = Some(len.min(b.len() - at - 8));
        }
        at += 8 + len + (len & 1);
    }
    match data {
        Some(d) if rate > 0 && channels > 0 && bits == 16 => Ok((rate, d as u64 / (2 * channels as u64))),
        _ => Err("out.wav is not a 16-bit PCM WAV with a fmt and a data chunk".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESCRIBE: &str = r##"{"output":"png","params":[
        {"name":"size","type":"int","min":4,"max":32,"default":8},
        {"name":"fill","type":"color","default":"#c81818"},
        {"name":"round","type":"bool","default":false},
        {"name":"mode","type":"choice","options":["bar","dot"],"default":"bar"}]}"##;

    #[test]
    fn describe_gives_sliders_and_resolve_checks_them() {
        let d = Described::parse(DESCRIBE).unwrap();
        assert_eq!(d.params.len(), 4);
        assert_eq!(d.params[0].label, "size");
        let mut given = Map::new();
        given.insert("size".into(), json!(16.4));
        let r = d.resolve(&given).unwrap();
        assert_eq!(r["size"], json!(16));
        assert_eq!(r["fill"], json!("#c81818"));
        given.insert("size".into(), json!(99));
        assert!(d.resolve(&given).unwrap_err().contains("outside 4 to 32"));
        let mut other = Map::new();
        other.insert("nope".into(), json!(1));
        assert!(d.resolve(&other).unwrap_err().contains("no param"));
        let mut mode = Map::new();
        mode.insert("mode".into(), json!("ring"));
        assert!(d.resolve(&mode).is_err());
    }

    #[test]
    fn a_default_out_of_range_or_a_bad_output_is_refused() {
        assert!(Described::parse(r#"{"params":[{"name":"a","type":"int","min":1,"max":2,"default":5}]}"#).is_err());
        assert!(Described::parse(r#"{"output":"gif","params":[]}"#).is_err());
        assert!(Described::parse("not json").is_err());
    }

    #[test]
    fn the_profile_lets_only_the_output_directory_be_written() {
        let p = profile(Path::new("/tmp/make/out")).unwrap();
        assert!(p.contains("(deny network*)"));
        assert!(p.contains("(deny file-write*)"));
        assert!(p.contains("(allow file-write* (subpath \"/tmp/make/out\"))"));
        assert!(p.find("(deny file-write*)").unwrap() < p.find("(allow file-write* (subpath").unwrap());
        assert!(profile(Path::new("/tmp/a\"b")).is_err());
    }

    #[test]
    fn wav_info_reads_rate_and_frames() {
        let mut w = Vec::new();
        w.extend(b"RIFF");
        w.extend(&(36u32 + 8).to_le_bytes());
        w.extend(b"WAVEfmt ");
        w.extend(&16u32.to_le_bytes());
        w.extend(&1u16.to_le_bytes());
        w.extend(&1u16.to_le_bytes());
        w.extend(&22050u32.to_le_bytes());
        w.extend(&44100u32.to_le_bytes());
        w.extend(&2u16.to_le_bytes());
        w.extend(&16u16.to_le_bytes());
        w.extend(b"data");
        w.extend(&8u32.to_le_bytes());
        w.extend([0u8; 8]);
        assert_eq!(wav_info(&w).unwrap(), (22050, 4));
        assert!(wav_info(b"nope").is_err());
    }

    /// A fake generator: one PNG whose size is a parameter, and a try to
    /// write outside the output directory that the sandbox must refuse.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_script_runs_in_the_sandbox_and_can_write_only_its_output() {
        let dir = std::env::temp_dir().join(format!("h2-make-code-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("gen.py");
        let outside = dir.join("outside.txt");
        std::fs::write(
            &script,
            format!(
                r#"import json, struct, sys, zlib
if '--describe' in sys.argv:
    print(json.dumps({{"output": "png", "params": [{{"name": "size", "type": "int", "min": 2, "max": 16, "default": 4}}]}}))
    sys.exit(0)
out = sys.argv[sys.argv.index('--out') + 1]
n = json.load(open(sys.argv[sys.argv.index('--params') + 1]))['size']
try:
    open({outside:?}, 'w').write('x')
    print('ESCAPED')
except OSError:
    print('contained')
raw = b''.join(b'\x00' + b'\xc8\x18\x18\xff' * n for _ in range(n))
def chunk(t, d):
    c = struct.pack('>I', len(d)) + t + d
    return c + struct.pack('>I', zlib.crc32(t + d))
png = b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', n, n, 8, 6, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(raw)) + chunk(b'IEND', b'')
open(out + '/out.png', 'wb').write(png)
"#,
                outside = outside.display().to_string()
            ),
        )
        .unwrap();
        let d = describe(&script, &dir.join("scratch")).unwrap();
        assert_eq!(d.params[0].name, "size");
        let mut given = Map::new();
        given.insert("size".into(), json!(6));
        let params = d.resolve(&given).unwrap();
        let ok = run(&script, &dir.join("run"), &params, "png").unwrap();
        assert_eq!((ok.output.width, ok.output.height), (6, 6));
        assert!(ok.log.contains("contained"), "{}", ok.log);
        assert!(!outside.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_script_that_leaves_nothing_or_fails_says_so() {
        let dir = std::env::temp_dir().join(format!("h2-make-code-fail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let silent = dir.join("silent.py");
        std::fs::write(&silent, "print('nothing')\n").unwrap();
        let e = run(&silent, &dir.join("a"), &Map::new(), "png").unwrap_err();
        assert_eq!(e.kind, "no_output");
        let broken = dir.join("broken.py");
        std::fs::write(&broken, "raise SystemExit('boom')\n").unwrap();
        let e = run(&broken, &dir.join("b"), &Map::new(), "png").unwrap_err();
        assert_eq!(e.kind, "failed");
        assert!(e.log.contains("boom"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
