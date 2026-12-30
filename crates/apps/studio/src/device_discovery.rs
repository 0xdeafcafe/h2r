//! What Device builds offers to pick instead of typing: the devices the
//! Mac can see and the game content it holds. A worker thread runs the
//! lookups; the window and `devices.list` read the last result.
//! See docs/apps/studio/design/devices.md and
//! docs/apps/studio/agent-api/agent-api-workspace.md.
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use cmd_import::Kind;
use host_shell::words;
use serde_json::{Value, json};

use crate::device_build::{Action, Carry, CarryGame, Target};

/// How long one `xcrun` lookup may run before it is given up on.
#[cfg(target_os = "macos")]
const LOOKUP: Duration = Duration::from_secs(20);

/// One device a build can go to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// The stable id the recipe's `device=` or `ip=` takes: the UDID, else
    /// devicectl's identifier, else the address. It survives a rename and
    /// a refresh, so a pick still names the same device.
    pub id: String,
    /// Other values the recipe matches the device by (`h2_devices` in
    /// scripts/just.sh): its name and devicectl identifier.
    pub aliases: Vec<String>,
    pub name: String,
    /// The Device builds target it fits; `None` for hardware no recipe
    /// builds for (Apple Vision).
    pub target: Option<Target>,
    /// iPhone, iPad, Apple TV, Apple Vision or Xbox.
    pub kind: String,
    pub os: String,
    /// devicectl's words: connected, paired, unpaired; a simulator's
    /// booted or shutdown; configured for the Xbox.
    pub state: String,
    pub simulator: bool,
    /// Why it cannot be a destination now; `None` when it can.
    pub unavailable: Option<String>,
}

impl Device {
    pub fn json(&self) -> Value {
        json!({
            "id": self.id, "name": self.name, "target": self.target.map(Target::name),
            "kind": self.kind, "os": self.os, "state": self.state, "simulator": self.simulator,
            "available": self.unavailable.is_none(), "why": self.unavailable,
        })
    }

    fn answers_to(&self, typed: &str) -> bool {
        self.id == typed || self.aliases.iter().any(|a| a == typed)
    }
}

fn apple_target(kind: &str) -> Option<Target> {
    match kind {
        "iPhone" | "iPad" | "iPod" => Some(Target::Ios),
        "Apple TV" => Some(Target::Tvos),
        _ => None,
    }
}

const SIMULATOR: &str =
    "Simulator: the device recipes build for iPhone and Apple TV hardware and install on paired devices only";

/// Why an Apple device cannot be a destination, by the rules `h2_devices`
/// (scripts/just.sh) applies: paired, tunnel not unavailable, real
/// hardware a recipe builds for.
fn apple_unavailable(target: Option<Target>, simulator: bool, pairing: &str, tunnel: &str) -> Option<String> {
    let Some(target) = target else {
        return Some("No device recipe builds for this hardware".into());
    };
    if simulator {
        return (!target.takes_simulator(Action::Install)).then(|| SIMULATOR.into());
    }
    if pairing != "paired" {
        return Some(words::fixed("Not paired: unlock the device, tap Trust when it asks about this Mac, then Refresh").into());
    }
    if tunnel == "unavailable" {
        return Some(words::fixed("Unavailable: unlock it or connect it to this Mac's network, then Refresh").into());
    }
    None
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
        let identifier = text("/identifier");
        let udid = text("/hardwareProperties/udid");
        let Some(id) = [udid, identifier.clone()].into_iter().find(|s| !s.is_empty()) else {
            continue;
        };
        let name = text("/deviceProperties/name");
        let tunnel = text("/connectionProperties/tunnelState");
        let pairing = text("/connectionProperties/pairingState");
        let simulator = text("/hardwareProperties/reality") == "simulated";
        let target = apple_target(kind);
        let state = if !tunnel.is_empty() {
            tunnel.clone()
        } else if !pairing.is_empty() {
            pairing.clone()
        } else {
            "listed".into()
        };
        let aliases = [name.clone(), identifier]
            .into_iter()
            .filter(|a| !a.is_empty() && *a != id)
            .collect();
        out.push(Device {
            name: if name.is_empty() { id.clone() } else { name },
            id,
            aliases,
            target,
            kind: kind.into(),
            os: text("/deviceProperties/osVersionNumber"),
            state,
            simulator,
            unavailable: apple_unavailable(target, simulator, &pairing, &tunnel),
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
            let target = apple_target(kind);
            out.push(Device {
                id: udid.into(),
                aliases: Vec::new(),
                name: name.into(),
                target,
                kind: kind.into(),
                os: os.clone(),
                state: d.get("state").and_then(Value::as_str).unwrap_or("").to_lowercase(),
                simulator: true,
                unavailable: apple_unavailable(target, true, "", ""),
            });
        }
    }
    Ok(out)
}

/// The Xbox consoles Studio can send to. The repo has no network discovery
/// for dev kits: `H2_XBOX` names the console `just xbox-*` and
/// `device.build` use, so that is the list. The address field stays for
/// the window's own entry.
pub fn xbox_consoles(configured: Option<&str>) -> Vec<Device> {
    configured
        .map(str::trim)
        .filter(|a| !a.is_empty() && !a.contains('@'))
        .map(|address| Device {
            id: address.into(),
            aliases: Vec::new(),
            name: format!("Xbox dev kit {address}"),
            target: Some(Target::Xbox),
            kind: "Xbox".into(),
            os: String::new(),
            state: "configured (H2_XBOX)".into(),
            simulator: false,
            unavailable: None,
        })
        .into_iter()
        .collect()
}

/// Hardware first, then by kind, name and id, so a refresh does not
/// reorder rows the owner is about to click.
fn sort_devices(devices: &mut [Device]) {
    devices.sort_by(|a, b| {
        (a.simulator, a.kind.as_str(), &a.name, &a.os, &a.id)
            .cmp(&(b.simulator, b.kind.as_str(), &b.name, &b.os, &b.id))
    });
}

/// What the destination argument becomes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    /// Leave it to the recipe (not Apple, or nothing was looked up).
    AsTyped,
    /// The one device that answers, by its stable id.
    Device(String),
}

/// Check the destination against the last lookup, the way the Apple
/// recipes will (`h2_device`): blank takes the one available device, two
/// or more need a pick, a typed value must name an available device. A
/// pick that a refresh no longer lists, or lists as unavailable, is
/// stale and refused with the reason. Without a devicectl result
/// (`apple_listed` false) the typed value goes to the recipe unchecked.
pub fn destination(found: Option<&Found>, target: Target, typed: &str) -> Result<Destination, String> {
    let Some(found) = found.filter(|f| f.apple_listed && target.apple()) else {
        return Ok(Destination::AsTyped);
    };
    let typed = typed.trim();
    let of_target: Vec<&Device> = found.devices.iter().filter(|d| d.target == Some(target)).collect();
    if !typed.is_empty() {
        let Some(device) = of_target.iter().find(|d| d.answers_to(typed)) else {
            return Err(format!(
                "{typed} is not among the devices the last lookup found. Connect it and press Refresh, or pick another."
            ));
        };
        return match &device.unavailable {
            Some(why) => Err(format!("{}: {why}.", device.name)),
            None => Ok(Destination::Device(device.id.clone())),
        };
    }
    let ready: Vec<&Device> = of_target.into_iter().filter(|d| d.unavailable.is_none()).collect();
    match ready.as_slice() {
        [one] => Ok(Destination::Device(one.id.clone())),
        [] => Err(format!(
            "No paired {} is available. Connect one and press Refresh.",
            if target == Target::Tvos { "Apple TV" } else { "iPhone or iPad" }
        )),
        many => Err(format!("{} devices are available. Pick one.", many.len())),
    }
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
    /// The recipe argument a disc image fills.
    pub slot: Option<Slot>,
    /// For imported levels: the source image the carry step names.
    pub carry: Option<Carry>,
    /// Why the recipe cannot take it; `None` when it can.
    pub unavailable: Option<String>,
    /// Imported level names of a store group.
    pub levels: Vec<String>,
    /// For a custom map: what goes to the device with it.
    pub custom: Option<CustomMap>,
}

/// A custom map package under `<data>/maps` and what the pack step
/// (ship/platform/pack-content.sh) carries of it: the manifest, the files
/// it names and the newest lightmap bundle of each BSP.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CustomMap {
    /// The package directory's name, the recipe's `custom=` value.
    pub name: String,
    /// The map the game loads, `[base] map`.
    pub map: String,
    /// The package's files, relative, with their sizes, manifest first.
    pub files: Vec<(String, u64)>,
    /// The baked lightmap bundles, under `<data>/lightmaps`, with sizes.
    pub lightmaps: Vec<(String, u64)>,
    /// The game mode it is a variant of its base map for (`[package] mode`,
    /// `firefight`); `None` for a map of its own. The Devices page groups by it.
    pub mode: Option<String>,
}

impl CustomMap {
    /// Everything carried, in bytes.
    pub fn bytes(&self) -> u64 {
        self.files.iter().chain(&self.lightmaps).map(|(_, b)| b).sum()
    }

    /// What goes with the map and its size, in words.
    pub fn summary(&self) -> String {
        let files: Vec<&str> = self.files.iter().map(|(f, _)| f.as_str()).collect();
        let mut text = files.join(", ");
        match self.lightmaps.len() {
            0 => text.push_str(", no baked lightmaps"),
            1 => text.push_str(", 1 lightmap bundle"),
            n => text.push_str(&format!(", {n} lightmap bundles")),
        }
        format!("{text}  ·  {}", size_words(self.bytes()))
    }

    pub fn json(&self) -> Value {
        let list = |l: &[(String, u64)]| {
            l.iter().map(|(file, bytes)| json!({"file": file, "bytes": bytes})).collect::<Vec<_>>()
        };
        json!({
            "name": self.name, "map": self.map, "files": list(self.files.as_slice()),
            "lightmaps": list(self.lightmaps.as_slice()), "bytes": self.bytes(), "mode": self.mode,
        })
    }
}

/// A size as the panel shows it: KB, MB or GB, one decimal.
pub fn size_words(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.1} MB", b / 1e6)
    } else {
        format!("{:.1} KB", b / 1e3)
    }
}

/// SHA-256 of a file, kept while its size and time are unchanged so a
/// refresh does not read every map again.
fn file_sha256(path: &Path) -> std::io::Result<content_hash::Sha256> {
    use std::collections::HashMap;
    use std::io::Read;
    use std::sync::Mutex;
    type Seen = HashMap<PathBuf, (u64, std::time::SystemTime, content_hash::Sha256)>;
    static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
    let meta = std::fs::metadata(path)?;
    let key = (meta.len(), meta.modified()?);
    if let Ok(seen) = SEEN.lock()
        && let Some((len, at, sha)) = seen.as_ref().and_then(|s| s.get(path))
        && (*len, *at) == key
    {
        return Ok(*sha);
    }
    let mut file = std::fs::File::open(path)?;
    let mut hasher = content_hash::Hasher::default();
    let mut buf = vec![0; 1 << 20];
    loop {
        match file.read(&mut buf)? {
            0 => break,
            n => hasher.update(&buf[..n]),
        }
    }
    let sha = hasher.finish();
    if let Ok(mut seen) = SEEN.lock() {
        seen.get_or_insert_default().insert(path.to_owned(), (key.0, key.1, sha));
    }
    Ok(sha)
}

/// What the pack step would carry of package `name` under `data`, or why
/// it cannot: the checks ship/platform/pack-content.sh and the device's
/// import (crates/apps/h2host/src/maps/imports.rs) make. A file the
/// manifest names that is gone makes the map incomplete; one whose bytes no
/// longer match the manifest's hash makes it stale.
pub fn custom_map(data: &Path, name: &str) -> Result<CustomMap, String> {
    use content::manifest::{MANIFEST_FILE, is_map_name, relative};
    if name == content::CACHE_DIR || !is_map_name(name) {
        return Err("Not a map package name: the device takes letters, digits, _ and - only".into());
    }
    let dir = content::store::maps_dir(data).join(name);
    let manifest_path = dir.join(MANIFEST_FILE);
    let text = std::fs::read_to_string(&manifest_path)
        .map_err(|_| "No manifest.toml: not a map package. Save it as a map in ick to carry it".to_string())?;
    let manifest = content::Manifest::from_toml(&text)
        .map_err(|e| format!("Its manifest does not read ({e}), so the device would refuse it"))?;
    let size = |path: &Path| -> Option<u64> {
        std::fs::symlink_metadata(path).ok().filter(|m| m.is_file() && m.len() > 0).map(|m| m.len())
    };
    let mut files = vec![(MANIFEST_FILE.to_owned(), text.len() as u64)];
    for (file, want) in manifest.files() {
        // The pack step reads the manifest as text: plain relative names only.
        let plain = relative(file).is_ok()
            && file.bytes().all(|b| b.is_ascii_alphanumeric() || b"_./-".contains(&b))
            && !file.split('/').any(|part| part.starts_with('.'));
        if !plain {
            return Err(format!("Names {file}, which the device pack does not take"));
        }
        let path = dir.join(file);
        let bytes = size(&path)
            .ok_or_else(|| format!("Missing {file}: build or save the map again in ick"))?;
        if let Some(want) = want
            && file_sha256(&path).ok() != Some(want)
        {
            return Err(format!(
                "Stale: {file} changed since its manifest was written. Build or save the map again in ick"
            ));
        }
        files.push((file.to_owned(), bytes));
    }
    let map = content::package::level_key(&manifest.base.map);
    let mut lightmaps = Vec::new();
    for folder in names(&data.join("lightmaps"), Path::is_dir) {
        let Some(bsp) = folder.strip_prefix(&map).and_then(|f| f.strip_prefix("-bsp")) else {
            continue;
        };
        if bsp.is_empty() || !bsp.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let newest = std::fs::read_dir(data.join("lightmaps").join(&folder))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                e.file_name().to_str().and_then(|n| n.strip_suffix(".h2lm")).is_some_and(|h| {
                    h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                })
            })
            .filter_map(|e| {
                let meta = std::fs::symlink_metadata(e.path()).ok().filter(|m| m.is_file())?;
                Some((meta.modified().ok()?, e.file_name().to_string_lossy().into_owned(), meta.len()))
            })
            .max();
        if let Some((_, file, bytes)) = newest {
            lightmaps.push((format!("{folder}/{file}"), bytes));
        }
    }
    Ok(CustomMap { name: name.to_owned(), map, files, lightmaps, mode: manifest.package.mode.clone() })
}

impl Content {
    pub fn json(&self) -> Value {
        json!({
            "label": self.label, "game": self.game, "origin": self.origin, "path": self.path,
            "carried_as": self.slot.map(Slot::name)
                .or(self.carry.as_ref().map(|c| match c.game {
                    CarryGame::Halo1 => "halo1",
                    CarryGame::Halo3 => "halo3",
                }))
                .or(self.custom.as_ref().map(|_| "custom")),
            "carry_iso": self.carry.as_ref().map(|c| c.iso.display().to_string()),
            "available": self.unavailable.is_none(), "why": self.unavailable,
            "levels": self.levels,
            "custom": self.custom.as_ref().map(CustomMap::json),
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

/// The source file names a store's `sources.txt` records: kind, SHA-256,
/// name, levels, tab separated (crates/games/h1-store/src/store.rs).
fn store_sources(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("sources.txt"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split('\t').nth(2))
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The disc images and maps the owner holds. `sources` are the disc folder's
/// scan (`content.sources`); the data root adds the levels imported into
/// the tag store (`<data>/tags/<game>/levels/*.toml`) and the custom maps
/// and packages in `<data>/maps` and `<data>/packages`.
pub fn detect_content(data: &Path, sources: &[(Kind, PathBuf)]) -> Vec<Content> {
    let mut out = Vec::new();
    for (kind, path) in sources {
        let slot = match kind {
            Kind::Halo2Xbox => Some(Slot::Halo2),
            Kind::MapPack => Some(Slot::MapPack),
            Kind::Halo1Xbox => Some(Slot::Halo1),
            Kind::Halo3Xbox => Some(Slot::Halo3),
            _ => None,
        }
        .filter(|_| path.is_file());
        out.push(Content {
            label: kind.label().into(),
            game: kind.game().label().into(),
            origin: "disc",
            path: path.display().to_string(),
            slot,
            carry: None,
            unavailable: slot
                .is_none()
                .then(|| "A folder of maps: the device recipes take Xbox disc images".into()),
            levels: Vec::new(),
            custom: None,
        });
    }
    let tags = content::store::tags_root(data);
    for (dir, game, kind, carry_game) in [
        ("halo1", "Halo 1", Kind::Halo1Xbox, CarryGame::Halo1),
        ("halo3", "Halo 3", Kind::Halo3Xbox, CarryGame::Halo3),
    ] {
        let store = tags.join(dir);
        let levels: Vec<String> = names(&store.join("levels"), |p| p.extension().is_some_and(|x| x == "toml"))
            .into_iter()
            .map(|n| n.trim_end_matches(".toml").to_owned())
            .collect();
        if levels.is_empty() {
            continue;
        }
        // The pack step imports again from the disc, so the store's own
        // source must be in the disc folder.
        let from = store_sources(&store);
        let iso = sources.iter().find(|(k, p)| {
            *k == kind
                && p.is_file()
                && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| from.iter().any(|f| f == n))
        });
        let carry = iso.map(|(_, p)| Carry { game: carry_game, iso: p.clone(), levels: levels.len() });
        let unavailable = carry.is_none().then(|| match from.as_slice() {
            [] => format!("No source recorded for these levels: import {game} from its Xbox disc"),
            list => format!(
                "Imported from {}; put that {game} Xbox disc image in the disc folder to carry them",
                list.join(", ")
            ),
        });
        out.push(Content {
            label: format!("{game} levels in the tag store ({})", levels.len()),
            game: game.into(),
            origin: "store",
            path: store.join("levels").display().to_string(),
            slot: None,
            carry,
            unavailable,
            levels,
            custom: None,
        });
    }
    // Custom maps: each package under <data>/maps goes with what the pack
    // step carries of it, or says why it cannot (`custom_map`).
    let maps = content::store::maps_dir(data);
    for name in names(&maps, |p| p.is_dir() || p.extension().is_some_and(|x| x.eq_ignore_ascii_case("map"))) {
        if name == content::CACHE_DIR {
            continue;
        }
        let path = maps.join(&name);
        let (label, custom, unavailable) = if path.is_dir() {
            match custom_map(data, &name) {
                Ok(custom) => {
                    let title = std::fs::read_to_string(path.join(content::manifest::MANIFEST_FILE))
                        .ok()
                        .and_then(|t| content::Manifest::from_toml(&t).ok())
                        .map(|m| m.display_name())
                        .filter(|t| t != &name);
                    let label = title.map_or_else(|| name.clone(), |t| format!("{t} ({name})"));
                    (label, Some(custom), None)
                }
                Err(why) => (name.clone(), None, Some(why)),
            }
        } else {
            let why = "A loose map file, not a map package: open it in ick and save it as a map to carry it";
            (name.clone(), None, Some(why.to_string()))
        };
        out.push(Content {
            label,
            game: "Custom".into(),
            origin: "map",
            path: path.display().to_string(),
            slot: None,
            carry: None,
            unavailable,
            levels: Vec::new(),
            custom,
        });
    }
    let packages = data.join("packages");
    for name in names(&packages, Path::is_dir) {
        out.push(Content {
            label: name.clone(),
            game: "Custom".into(),
            origin: "package",
            path: packages.join(&name).display().to_string(),
            slot: None,
            carry: None,
            unavailable: Some(
                words::fixed("Content packages stay on this Mac: the device takes the packages built into the game").into(),
            ),
            levels: Vec::new(),
            custom: None,
        });
    }
    out
}

/// One look: devices, content and what went wrong.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub devices: Vec<Device>,
    pub content: Vec<Content>,
    /// devicectl answered, so the device list is the recipe's list too.
    pub apple_listed: bool,
    pub notes: Vec<String>,
    /// The data root looked at: the recipe's `customdata=`.
    pub data: PathBuf,
}

impl Found {
    pub fn json(&self) -> Value {
        json!({
            "devices": self.devices.iter().map(Device::json).collect::<Vec<_>>(),
            "content": self.content.iter().map(Content::json).collect::<Vec<_>>(),
            "apple_listed": self.apple_listed,
            "notes": self.notes,
        })
    }

    /// The imported levels the carry step can take.
    pub fn carries(&self) -> Vec<Carry> {
        self.content.iter().filter_map(|c| c.carry.clone()).collect()
    }

    /// The custom maps the device can take.
    pub fn custom_maps(&self) -> impl Iterator<Item = &CustomMap> {
        self.content.iter().filter_map(|c| c.custom.as_ref())
    }
}

/// Check custom map picks against the last look, as the pack step
/// (ship/platform/pack-content.sh) will check them, and answer the data
/// root they are under. Each must be a package the look found under
/// `<data>/maps`, whole and matching its manifest: a pick the look no
/// longer lists is missing, one it lists with why (stale, incomplete) is
/// refused with that. No picks need no look.
pub fn custom_picks(found: Option<&Found>, names: &[String]) -> Result<Option<PathBuf>, String> {
    if names.is_empty() {
        return Ok(None);
    }
    let found = found.ok_or("Press Refresh to look for custom maps first.")?;
    for name in names {
        let row = found
            .content
            .iter()
            .find(|c| c.origin == "map" && Path::new(&c.path).file_name().is_some_and(|n| n == name.as_str()));
        match row {
            None => {
                return Err(format!(
                    "{name} is not among the custom maps the last look found in {}. Refresh, or pick another.",
                    content::store::maps_dir(&found.data).display()
                ));
            }
            Some(c) if c.custom.is_none() => {
                let why = c.unavailable.as_deref().unwrap_or("not a map package");
                return Err(format!("{name}: {why}."));
            }
            Some(_) => {}
        }
    }
    Ok(Some(found.data.clone()))
}

/// The custom map picks the last look does not offer as a map the device
/// can take: gone from `<data>/maps`, or listed with why (stale,
/// incomplete), which [`custom_picks`] refuses. The Devices panel lists
/// them whatever the look found, even nothing, with **Remove missing
/// map**. Before any look, none: Refresh is what is asked for then.
pub fn missing_picks(found: Option<&Found>, names: &[String]) -> Vec<String> {
    let Some(found) = found else {
        return Vec::new();
    };
    names
        .iter()
        .filter(|n| !found.custom_maps().any(|c| &c.name == *n))
        .cloned()
        .collect()
}

/// The Apple side, empty off macOS. True with it when devicectl answered.
fn apple_devices(notes: &mut Vec<String>) -> (Vec<Device>, bool) {
    #[cfg(target_os = "macos")]
    {
        let mut out = Vec::new();
        let mut listed = false;
        let dir = std::env::temp_dir();
        let stem = format!("h2-studio-devices-{}", std::process::id());
        let real = dir.join(format!("{stem}-devicectl.json"));
        let sim = dir.join(format!("{stem}-simctl.json"));
        let mut devicectl = std::process::Command::new("xcrun");
        devicectl
            .args(["devicectl", "list", "devices", "--quiet", "--json-output"])
            .arg(&real);
        match run(devicectl, None).and_then(|()| std::fs::read_to_string(&real).map_err(|e| e.to_string())) {
            Ok(text) => match parse_devicectl(&text) {
                Ok(list) => {
                    listed = true;
                    out.extend(list);
                }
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
        (out, listed)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = notes;
        (Vec::new(), false)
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
    (found.devices, found.apple_listed) = apple_devices(&mut found.notes);
    found.devices.extend(xbox_consoles(xbox));
    sort_devices(&mut found.devices);
    found.content = detect_content(data, sources);
    found.data = data.to_owned();
    found
}

/// Start a lookup from what the window holds: the data root and the disc
/// folder's sources.
pub fn refresh(app: &mut crate::App) {
    // An isolated session shows nobody's devices, by name or otherwise.
    if crate::play::pair::isolated().is_some() {
        app.device_build.scan.found.get_or_insert_with(|| Found {
            notes: vec!["An isolated ick does not look for devices".to_owned()],
            ..Found::default()
        });
        return;
    }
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

    /// Start a lookup on a worker thread; one at a time. The last result
    /// stays readable until the new one lands.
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

    /// Show `found` as the last look (tests).
    #[cfg(test)]
    pub(crate) fn set_for_test(&mut self, found: Found) {
        self.found = Some(found);
    }
}

#[cfg(test)]
#[path = "device_discovery_tests.rs"]
mod tests;
