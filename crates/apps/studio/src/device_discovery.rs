//! What Device builds offers to pick instead of typing: the devices the
//! Mac can see and the game content it holds. A worker thread runs the
//! lookups; the window and `devices.list` read the last result.
//! See docs/apps/studio/home.md#device-builds and
//! docs/apps/studio/agent-api/agent-api-workspace.md.
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use cmd_import::Kind;
use serde_json::{Value, json};

use crate::device_build::Target;

/// How long one `xcrun` lookup may run before it is given up on.
#[cfg(target_os = "macos")]
const LOOKUP: Duration = Duration::from_secs(20);

/// One device a build can go to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// What the recipe's `device=` or `ip=` takes: a UDID, or an address.
    pub id: String,
    pub name: String,
    /// The Device builds target it fits; `None` for hardware no recipe
    /// builds for (Apple Vision).
    pub target: Option<Target>,
    /// iPhone, iPad, Apple TV, Apple Vision or Xbox.
    pub kind: String,
    pub os: String,
    /// Plain words: paired, connected, booted, configured.
    pub state: String,
    pub simulator: bool,
}

impl Device {
    pub fn json(&self) -> Value {
        json!({
            "id": self.id, "name": self.name, "target": self.target.map(Target::name),
            "kind": self.kind, "os": self.os, "state": self.state, "simulator": self.simulator,
        })
    }
}

fn apple_target(kind: &str) -> Option<Target> {
    match kind {
        "iPhone" | "iPad" | "iPod" => Some(Target::Ios),
        "Apple TV" => Some(Target::Tvos),
        _ => None,
    }
}

/// The devices of `xcrun devicectl list devices --json-output`.
pub fn parse_devicectl(text: &str) -> Result<Vec<Device>, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| format!("devicectl JSON: {e}"))?;
    let list = root
        .pointer("/result/devices")
        .and_then(Value::as_array)
        .ok_or("devicectl JSON has no result.devices")?;
    let mut out = Vec::new();
    for d in list {
        let text = |path: &str| d.pointer(path).and_then(Value::as_str).unwrap_or("").to_owned();
        let platform = text("/hardwareProperties/platform");
        let model = text("/hardwareProperties/deviceType");
        let kind = match (platform.as_str(), model.as_str()) {
            (_, "iPad") => "iPad",
            (_, "iPod") => "iPod",
            ("tvOS", _) | (_, "appleTV") => "Apple TV",
            ("xrOS" | "visionOS", _) | (_, "realityDevice") => "Apple Vision",
            ("iOS", _) | (_, "iPhone") => "iPhone",
            _ => continue,
        };
        let id = [text("/hardwareProperties/udid"), text("/identifier")]
            .into_iter()
            .find(|s| !s.is_empty());
        let Some(id) = id else { continue };
        let name = text("/deviceProperties/name");
        let tunnel = text("/connectionProperties/tunnelState");
        let pairing = text("/connectionProperties/pairingState");
        let state = if !tunnel.is_empty() && tunnel != "unavailable" {
            tunnel
        } else if !pairing.is_empty() {
            pairing
        } else {
            "listed".into()
        };
        out.push(Device {
            name: if name.is_empty() { id.clone() } else { name },
            id,
            target: apple_target(kind),
            kind: kind.into(),
            os: text("/deviceProperties/osVersionNumber"),
            state,
            simulator: false,
        });
    }
    Ok(out)
}

/// The available simulators of `xcrun simctl list devices --json`.
pub fn parse_simctl(text: &str) -> Result<Vec<Device>, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| format!("simctl JSON: {e}"))?;
    let runtimes = root
        .get("devices")
        .and_then(Value::as_object)
        .ok_or("simctl JSON has no devices")?;
    let mut out = Vec::new();
    for (runtime, list) in runtimes {
        // com.apple.CoreSimulator.SimRuntime.iOS-17-5
        let tail = runtime.rsplit('.').next().unwrap_or(runtime);
        let (family, version) = tail.split_once('-').unwrap_or((tail, ""));
        let os = version.replace('-', ".");
        let Some(list) = list.as_array() else { continue };
        for d in list {
            if d.get("isAvailable").and_then(Value::as_bool) == Some(false) {
                continue;
            }
            let name = d.get("name").and_then(Value::as_str).unwrap_or("");
            let Some(udid) = d.get("udid").and_then(Value::as_str) else { continue };
            let kind = match family {
                "iOS" if name.starts_with("iPad") => "iPad",
                "iOS" => "iPhone",
                "tvOS" => "Apple TV",
                "xrOS" | "visionOS" => "Apple Vision",
                _ => continue,
            };
            out.push(Device {
                id: udid.into(),
                name: name.into(),
                target: apple_target(kind),
                kind: kind.into(),
                os: os.clone(),
                state: d.get("state").and_then(Value::as_str).unwrap_or("").to_lowercase(),
                simulator: true,
            });
        }
    }
    out.sort_by(|a, b| (a.kind.as_str(), &a.name, &a.os).cmp(&(b.kind.as_str(), &b.name, &b.os)));
    Ok(out)
}

/// The Xbox consoles Studio can send to. The repo has no network discovery
/// for dev kits: `H2_XBOX` names the console `just xbox-*` and
/// `device.build` use, so that is the list.
pub fn xbox_consoles(configured: Option<&str>) -> Vec<Device> {
    configured
        .map(str::trim)
        .filter(|a| !a.is_empty() && !a.contains('@'))
        .map(|address| Device {
            id: address.into(),
            name: format!("Xbox dev kit {address}"),
            target: Some(Target::Xbox),
            kind: "Xbox".into(),
            os: String::new(),
            state: "configured (H2_XBOX)".into(),
            simulator: false,
        })
        .into_iter()
        .collect()
}

/// Where a detected item goes in the device recipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Halo2,
    MapPack,
    Halo1,
    Halo3,
}

impl Slot {
    pub fn name(self) -> &'static str {
        match self {
            Slot::Halo2 => "iso",
            Slot::MapPack => "mappack",
            Slot::Halo1 => "halo1",
            Slot::Halo3 => "halo3",
        }
    }
}

/// Game content Studio found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Content {
    pub label: String,
    /// Halo 1, Halo 2, Halo 3 or Custom.
    pub game: String,
    /// disc, store or package.
    pub origin: &'static str,
    pub path: String,
    /// The recipe argument the path fills. `None` when the recipe cannot
    /// carry it: the build packs Halo 1 and Halo 3 from their ISOs only.
    pub slot: Option<Slot>,
    /// Imported level names of a store group.
    pub levels: Vec<String>,
}

impl Content {
    pub fn json(&self) -> Value {
        json!({
            "label": self.label, "game": self.game, "origin": self.origin, "path": self.path,
            "carried_as": self.slot.map(Slot::name), "levels": self.levels,
        })
    }
}

fn names(dir: &Path, keep: impl Fn(&Path) -> bool) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| keep(&e.path()))
        .filter_map(|e| e.file_name().to_str().map(str::to_owned))
        .filter(|n| !n.starts_with('.'))
        .collect();
    out.sort();
    out
}

/// The disc images and maps the owner holds. `sources` are the disc folder's
/// scan (`content.sources`); the data root adds the levels imported into
/// the tag store (`<data>/tags/<game>/levels/*.toml`) and the custom maps
/// and packages in `<data>/maps` and `<data>/packages`.
pub fn detect_content(data: &Path, sources: &[(Kind, PathBuf)]) -> Vec<Content> {
    let mut out = Vec::new();
    for (kind, path) in sources {
        let slot = if path.is_file() {
            match kind {
                Kind::Halo2Xbox => Some(Slot::Halo2),
                Kind::MapPack => Some(Slot::MapPack),
                Kind::Halo1Xbox => Some(Slot::Halo1),
                Kind::Halo3Xbox => Some(Slot::Halo3),
                _ => None,
            }
        } else {
            None
        };
        out.push(Content {
            label: kind.label().into(),
            game: kind.game().label().into(),
            origin: "disc",
            path: path.display().to_string(),
            slot,
            levels: Vec::new(),
        });
    }
    for (dir, game) in [("halo1", "Halo 1"), ("halo3", "Halo 3")] {
        let levels_dir = content::store::tags_root(data).join(dir).join("levels");
        let levels: Vec<String> = names(&levels_dir, |p| p.extension().is_some_and(|x| x == "toml"))
            .into_iter()
            .map(|n| n.trim_end_matches(".toml").to_owned())
            .collect();
        if !levels.is_empty() {
            out.push(Content {
                label: format!("{game} levels in the tag store ({})", levels.len()),
                game: game.into(),
                origin: "store",
                path: levels_dir.display().to_string(),
                slot: None,
                levels,
            });
        }
    }
    for root in ["maps", "packages"] {
        let root = data.join(root);
        for name in names(&root, |p| {
            p.is_dir() || p.extension().is_some_and(|x| x.eq_ignore_ascii_case("map"))
        }) {
            if name == "cache" {
                continue;
            }
            out.push(Content {
                label: name.clone(),
                game: "Custom".into(),
                origin: "package",
                path: root.join(&name).display().to_string(),
                slot: None,
                levels: Vec::new(),
            });
        }
    }
    out
}

/// One look: devices, content and what went wrong.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub devices: Vec<Device>,
    pub content: Vec<Content>,
    pub notes: Vec<String>,
}

impl Found {
    pub fn json(&self) -> Value {
        json!({
            "devices": self.devices.iter().map(Device::json).collect::<Vec<_>>(),
            "content": self.content.iter().map(Content::json).collect::<Vec<_>>(),
            "notes": self.notes,
        })
    }
}

/// The Apple side, empty off macOS.
fn apple_devices(notes: &mut Vec<String>) -> Vec<Device> {
    #[cfg(target_os = "macos")]
    {
        let mut out = Vec::new();
        let dir = std::env::temp_dir();
        let stem = format!("h2-studio-devices-{}", std::process::id());
        let real = dir.join(format!("{stem}-devicectl.json"));
        let sim = dir.join(format!("{stem}-simctl.json"));
        let mut devicectl = std::process::Command::new("xcrun");
        devicectl
            .args(["devicectl", "list", "devices", "--json-output"])
            .arg(&real);
        match run(devicectl, None).and_then(|()| std::fs::read_to_string(&real).map_err(|e| e.to_string())) {
            Ok(text) => match parse_devicectl(&text) {
                Ok(list) => out.extend(list),
                Err(e) => notes.push(e),
            },
            Err(e) => notes.push(format!("xcrun devicectl: {e}")),
        }
        let mut simctl = std::process::Command::new("xcrun");
        simctl.args(["simctl", "list", "devices", "--json"]);
        match run(simctl, Some(&sim)).and_then(|()| std::fs::read_to_string(&sim).map_err(|e| e.to_string())) {
            Ok(text) => match parse_simctl(&text) {
                Ok(list) => out.extend(list),
                Err(e) => notes.push(e),
            },
            Err(e) => notes.push(format!("xcrun simctl: {e}")),
        }
        let _ = std::fs::remove_file(&real);
        let _ = std::fs::remove_file(&sim);
        out
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = notes;
        Vec::new()
    }
}

/// Run `cmd` for at most [`LOOKUP`]; its stdout goes to `stdout` when given.
#[cfg(target_os = "macos")]
fn run(mut cmd: std::process::Command, stdout: Option<&Path>) -> Result<(), String> {
    use std::process::Stdio;
    cmd.stdin(Stdio::null()).stderr(Stdio::null());
    match stdout {
        Some(path) => cmd.stdout(std::fs::File::create(path).map_err(|e| e.to_string())?),
        None => cmd.stdout(Stdio::null()),
    };
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => return Err(format!("exited with {status}")),
            None if start.elapsed() > LOOKUP => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("timed out".into());
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Everything one refresh looks at, on the calling thread.
pub fn discover(data: &Path, sources: &[(Kind, PathBuf)], xbox: Option<&str>) -> Found {
    let mut found = Found::default();
    found.devices = apple_devices(&mut found.notes);
    found.devices.extend(xbox_consoles(xbox));
    found.content = detect_content(data, sources);
    found
}

/// Start a lookup from what the window holds: the data root and the disc
/// folder's sources.
pub fn refresh(app: &mut crate::App) {
    let sources = app
        .content()
        .map(|found| found.scan.sources.iter().map(|s| (s.kind, s.path.clone())).collect())
        .unwrap_or_default();
    let data = app.data_root();
    app.device_build.scan.refresh(data, sources);
}

/// The last look and the worker making the next.
#[derive(Default)]
pub struct Scan {
    rx: Option<Receiver<Found>>,
    pub found: Option<Found>,
}

impl Scan {
    pub fn scanning(&self) -> bool {
        self.rx.is_some()
    }

    /// Start a lookup on a worker thread; one at a time.
    pub fn refresh(&mut self, data: PathBuf, sources: Vec<(Kind, PathBuf)>) {
        if self.rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let xbox = std::env::var("H2_XBOX").ok();
        self.rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(discover(&data, &sources, xbox.as_deref()));
        });
    }

    /// Take a finished lookup.
    pub fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        match rx.try_recv() {
            Ok(found) => {
                self.found = Some(found);
                self.rx = None;
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => self.rx = None,
        }
    }

    /// Hold up to `limit` for the running lookup.
    pub fn wait(&mut self, limit: Duration) {
        if let Some(rx) = &self.rx {
            match rx.recv_timeout(limit) {
                Ok(found) => {
                    self.found = Some(found);
                    self.rx = None;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => self.rx = None,
            }
        }
    }
}

#[cfg(test)]
#[path = "device_discovery_tests.rs"]
mod tests;
