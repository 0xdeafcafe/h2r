use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

use super::Options;

const LOOK_EVERY: Duration = Duration::from_millis(50);
const START_LIMIT: Duration = Duration::from_secs(60);
const CLIENT_LOOK_EVERY: Duration = Duration::from_millis(5);
const CALL_LIMIT: Duration = Duration::from_secs(120);
const STOP_LIMIT: Duration = Duration::from_secs(4);

/// Wait for a child we own and reap it. A Studio gets the open stdin pipe
/// for its lifetime, so it also shuts down if xtask is interrupted.
struct OwnedChild(Child);

impl OwnedChild {
    fn wait_for(&mut self, time: Duration, interval: Duration) -> std::io::Result<Option<ExitStatus>> {
        let start = Instant::now();
        loop {
            if let Some(status) = self.0.try_wait()? {
                return Ok(Some(status));
            }
            if start.elapsed() >= time {
                return Ok(None);
            }
            thread::sleep(interval);
        }
    }
}

impl Drop for OwnedChild {
    fn drop(&mut self) {
        let was_server = self.0.stdin.take().is_some();
        let grace = if was_server {
            STOP_LIMIT
        } else {
            Duration::ZERO
        };
        if !matches!(self.wait_for(grace, LOOK_EVERY), Ok(Some(_))) {
            // Child::kill targets this child only, even when several Studios
            // and the owner's window have the same executable name.
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub(super) struct Studio {
    // Drop the child before removing its private data and socket directory.
    child: OwnedChild,
    scratch: tempfile::TempDir,
    socket: PathBuf,
    program: PathBuf,
    disc: PathBuf,
}

pub(super) struct CallError {
    pub message: String,
    pub rpc: Option<Value>,
}

impl Studio {
    pub fn start(
        options: &Options,
        out: &Path,
        worker: usize,
        theme: &str,
        no_disc: bool,
        seed: Option<&Seed>,
        shared_cache: Option<&Path>,
    ) -> Result<Self> {
        let temp = super::outside_git(&std::env::temp_dir())?;
        let scratch = tempfile::Builder::new().prefix("st").tempdir_in(temp)?;
        let data = scratch.path().join("d");
        let private_cache = scratch.path().join("c");
        let cache = shared_cache.unwrap_or(&private_cache);
        let socket = scratch.path().join("s");
        if let Some(seed) = seed {
            clone_data(&seed.scratch.path().join("d"), &data)?;
        } else {
            fs::create_dir(&data)?;
        }
        fs::create_dir_all(cache)?;
        let log_path = out.join(format!("studio-{worker}.log"));
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)?;
        writeln!(
            log,
            "\nStarting Studio for {theme} with socket {}",
            socket.display()
        )?;
        let child = Command::new(&options.studio)
            .args([
                "--serve",
                "--isolated",
                "--with-stdin",
                "--no-disc",
                "--socket",
            ])
            .arg(&socket)
            .arg("--data")
            .arg(&data)
            .env("H2_DATA", &data)
            .env("H2_CONFIG_ROOT", &data)
            .env("H2_CACHE_ROOT", cache)
            .env("H2_CODEX", scratch.path().join("no-codex"))
            .env("TMPDIR", scratch.path())
            .env("TMP", scratch.path())
            .env("TEMP", scratch.path())
            .env_remove("H2_STUDIO_AGENT")
            .env_remove("H2_STUDIO")
            .env_remove("H2_AGENT")
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()
            .with_context(|| format!("starting {}", options.studio.display()))?;
        let mut studio = Self {
            child: OwnedChild(child),
            scratch,
            socket,
            program: options.studio.clone(),
            disc: options.disc.clone(),
        };
        studio
            .ready()
            .with_context(|| format!("Studio worker {worker} (see {})", log_path.display()))?;
        if no_disc {
            fs::create_dir_all(studio.empty_disc_dir())?;
            return Ok(studio);
        }

        let disc = options
            .disc
            .to_str()
            .context("Studio needs a UTF-8 disc path")?;
        let source = studio
            .call("source.open", json!({"path": disc}))
            .map_err(|error| anyhow::anyhow!("source.open: {}", error.message))?;
        ensure!(
            source["maps"]
                .as_array()
                .is_some_and(|maps| !maps.is_empty()),
            "no levels found on {}",
            options.disc.display()
        );
        if source["loaded"].is_string() {
            studio
                .call("shell.close", json!({"doc":"map","discard":true}))
                .map_err(|error| anyhow::anyhow!("closing the source's initial level: {}", error.message))?;
        }
        Ok(studio)
    }

    fn ready(&mut self) -> Result<()> {
        let start = Instant::now();
        while !self.socket.exists() {
            if let Some(status) = self.child.0.try_wait()? {
                bail!("Studio exited before opening its socket ({status})");
            }
            ensure!(
                start.elapsed() < START_LIMIT,
                "Studio did not open its socket in {START_LIMIT:?}"
            );
            thread::sleep(LOOK_EVERY);
        }
        let status = self
            .call("session.status", json!({}))
            .map_err(|error| anyhow::anyhow!("session.status: {}", error.message))?;
        ensure!(status["window"] == false, "Studio is not headless");
        Ok(())
    }

    pub fn call(&self, method: &str, params: Value) -> Result<Value, CallError> {
        self.run_call(method, params).unwrap_or_else(|err| {
            Err(CallError {
                message: format!("{err:#}"),
                rpc: None,
            })
        })
    }

    pub(super) fn drive_frame(&self) -> PathBuf {
        self.scratch.path().join("d").join("tour-drive-frame.png")
    }

    /// First run needs a completed scan with no games. Keep it separate
    /// from both the supplied disc and the worker's example files.
    pub(super) fn empty_disc_dir(&self) -> PathBuf {
        self.scratch.path().join("empty-discs")
    }

    pub(super) fn disc_dir(&self) -> Option<&str> {
        self.disc.parent()?.to_str()
    }

    /// Use the built binary's client so framing, socket selection and RPC
    /// decoding match Studio, including on hosts with different sockets.
    fn run_call(&self, method: &str, params: Value) -> Result<Result<Value, CallError>> {
        let mut stdout = tempfile::tempfile_in(self.scratch.path())?;
        let mut stderr = tempfile::tempfile_in(self.scratch.path())?;
        let child = Command::new(&self.program)
            .args(["call", "--socket"])
            .arg(&self.socket)
            .args(["--timeout", "110", method])
            .arg(params.to_string())
            .env_remove("H2_STUDIO_AGENT")
            .env_remove("H2_STUDIO")
            .stdin(Stdio::null())
            .stdout(stdout.try_clone()?)
            .stderr(stderr.try_clone()?)
            .spawn()
            .with_context(|| format!("starting client for {method}"))?;
        let mut client = OwnedChild(child);
        let status = client
            .wait_for(CALL_LIMIT, CLIENT_LOOK_EVERY)?
            .with_context(|| format!("{method} did not answer in {CALL_LIMIT:?}"))?;
        if status.success() {
            stdout.rewind()?;
            return Ok(Ok(
                serde_json::from_reader(stdout).with_context(|| format!("decoding {method}"))?
            ));
        }
        let detail = read_text(&mut stderr)?;
        // The client may put progress lines before the indented RPC error.
        let rpc = detail
            .match_indices('{')
            .find_map(|(at, _)| serde_json::from_str::<Value>(&detail[at..]).ok());
        let message = rpc
            .as_ref()
            .and_then(|v| v["message"].as_str())
            .unwrap_or(detail.trim());
        let message = if message.is_empty() {
            status.to_string()
        } else {
            message.to_owned()
        };
        Ok(Err(CallError { message, rpc }))
    }
}

/// The only shared writeable files are caches. Every replay gets a private
/// copy of the saved project and a new process with empty document state.
pub(super) struct Seed {
    scratch: tempfile::TempDir,
    example: Value,
}

impl Seed {
    pub(super) fn build(options: &Options, out: &Path, cache: &Path, warm_world: bool) -> Result<Self> {
        let start = Instant::now();
        let studio = Studio::start(options, out, 0, "dark", false, None, Some(cache))?;
        let call = |method, params| studio.call(method, params)
            .map_err(|error| anyhow::anyhow!("{method}: {}", error.message));
        if warm_world {
            // Read the catalogue while the example is being authored. The
            // result lives in the shared run cache and is independent of level.
            call("palettes.list", json!({"limit":1}))?;
        }
        let mut example = call("tour.example", json!({"profile":"workspace"}))?;
        println!("Seed Coagulation/workspace {} ms", start.elapsed().as_millis());
        if warm_world {
            let start = Instant::now();
            let warm = (|| -> Result<Value> {
                call("shell.open", json!({"map":"coagulation","discard":true}))?;
                call("world.tool", json!({"tool":"place"}))?;
                let png = studio.scratch.path().join("warm.png");
                call("shell.capture", json!({
                    "out":png, "size":[800,500], "scale":1, "items":false,
                    "settle_timeout_ms":super::SETTLE_TIMEOUT_MS
                }))
            })();
            let problem = match warm {
                Ok(reply) if reply["settled"] == true && reply["errors"].as_array().is_none_or(Vec::is_empty) => None,
                Ok(reply) => Some(format!("waiting for {}; errors {}", reply["pending"], reply["errors"])),
                Err(error) => Some(error.to_string()),
            };
            println!("Warm World and palettes {} ms{}",
                start.elapsed().as_millis(),
                problem.as_ref().map_or_else(String::new, |why| format!(" ({why})")));
            if let Some(message) = problem
                && let Some(issues) = example["issues"].as_array_mut()
            {
                issues.push(json!({"stage":"warm-up","method":"shell.capture","message":message}));
            }
        }
        let Studio { child, scratch, .. } = studio;
        // Flush the seed process before any worker copies its data.
        drop(child);
        Ok(Self { scratch, example })
    }

    pub(super) fn example_for(&self, studio: &Studio) -> Value {
        let mut example = self.example.clone();
        let picture = example["assets"]["picture_file"].as_str().and_then(|path| {
            Path::new(path).strip_prefix(self.scratch.path().join("d")).ok()
                .map(|relative| studio.scratch.path().join("d").join(relative))
        });
        example["assets"]["picture_file"] = json!(picture);
        example
    }
}

fn clone_data(from: &Path, to: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        if Command::new("cp").arg("-cR").arg(from).arg(to)
            .stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
        {
            return Ok(());
        }
        if to.exists() {
            fs::remove_dir_all(to)?;
        }
    }
    let mut copy = Command::new("cp");
    #[cfg(target_os = "linux")]
    copy.arg("--reflink=auto");
    let status = copy.arg("-R").arg(from).arg(to).status().context("copying the example data")?;
    ensure!(status.success(), "copying the example data: {status}");
    Ok(())
}

fn read_text(file: &mut File) -> std::io::Result<String> {
    file.rewind()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PlacementRecipe {
    name: String,
    fallback: String,
    blocks: Vec<String>,
    near: [f64; 3],
    #[serde(default)]
    focus: bool,
}

/// Resolve the drawing's placement against the open disc level. The
/// fallback still has to identify the same object kind in that level.
pub(super) fn select_placement(studio: &Studio, params: Value) -> Result<()> {
    let recipe: PlacementRecipe = serde_json::from_value(params)?;
    let call = |method, params| {
        studio
            .call(method, params)
            .map_err(|error| anyhow::anyhow!("{method}: {}", error.message))
    };
    let mut best = None;
    for block in &recipe.blocks {
        let reply = call("scenario.list", json!({"block": block}))?;
        let entries = reply
            .as_array()
            .context("scenario.list did not return placements")?;
        for entry in entries {
            let Some(index) = entry["index"].as_u64() else {
                continue;
            };
            let label = entry["label"].as_str().unwrap_or_default();
            if let Some(rank) = placement_rank(&recipe, label, &entry["position"]) {
                let score = (rank.0, rank.1);
                if best.as_ref().is_none_or(|(current, _, _)| score < *current) {
                    best = Some((score, block, index));
                }
            }
        }
        // A named placement or a verified match in the preferred block
        // is the same kind of inspector. Only use the other blocks if absent.
        if best.is_some() {
            break;
        }
    }
    let (_, block, index) = best.with_context(|| {
        format!(
            "the open level has no placement named {:?} or matching {:?}",
            recipe.name, recipe.fallback
        )
    })?;
    call(
        "scenario.select",
        json!({"block": block, "index": index, "focus": recipe.focus}),
    )?;
    Ok(())
}

fn placement_rank(recipe: &PlacementRecipe, label: &str, position: &Value) -> Option<(u8, f64)> {
    let name = label
        .split_once(": ")
        .map_or(label, |(_, name)| name)
        .trim();
    let rank = if name.eq_ignore_ascii_case(&recipe.name) {
        0
    } else {
        let fallback = recipe.fallback.to_ascii_lowercase();
        let lower = name.to_ascii_lowercase();
        if fallback.is_empty()
            || !lower
                .split(|c: char| !c.is_alphanumeric())
                .any(|part| part == fallback)
        {
            return None;
        }
        1
    };
    let distance =
        serde_json::from_value::<[f64; 3]>(position.clone()).map_or(f64::INFINITY, |p| {
            p.into_iter()
                .zip(recipe.near)
                .map(|(a, b)| (a - b).powi(2))
                .sum()
        });
    Some((rank, distance))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_match_placement_prefers_the_named_object_then_nearest_verified_kind() {
        let recipe = PlacementRecipe {
            name: "blue_base_warthog".into(),
            fallback: "warthog".into(),
            blocks: vec!["netgame_equipment".into()],
            near: [4.0, 0.0, 0.0],
            focus: true,
        };
        let rank = |name, x| placement_rank(&recipe, name, &json!([x, 0, 0]));
        assert!(rank("2: blue_base_warthog", 100) < rank("0: warthog", 4));
        assert!(rank("0: warthog", 4) < rank("1: blue_warthog", 12));
        assert!(rank("3: battle_rifle", 4).is_none());
    }
}
