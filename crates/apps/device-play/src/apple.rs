//! The iPhone, the iPad and the Apple TV, through Xcode's own tools. Xcode
//! signs: no key, certificate or account is read here.

use std::collections::BTreeMap;
use std::fs;
use std::net::{IpAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};

use device_link::pairing::{Listens, Where};
use serde_json::Value;

use crate::board::{Device, Holds, Kind, Reach};
use crate::build::{
    App, Job, Part, Places, Receipt, commit, copy, file, image, key, make, pack,
    sources,
};
use crate::driver::{Awake, Driver};
use crate::kept;
use crate::made_of;
use crate::route::{By, Route};
use crate::tools::{Call, Fail, Stop, Tools};

/// Where the app keeps what a computer reaches, in its container.
const SHARED: &str = "Library/Caches/H2Link";

pub struct Apple;

/// How many seconds a device may take to answer when it is only asked how it
/// is. One that is there takes two or three.
const WAKES: u32 = 20;

/// One of the two projects.
struct Project {
    /// The folder in `ship/platform`, and `device-pack`'s name for it.
    name: &'static str,
    scheme: &'static str,
    sdk: &'static str,
    triple: &'static str,
    /// The oldest system it runs on, as Rust's and C's builds are told.
    oldest: &'static str,
}

impl Project {
    /// What Xcode builds for: the device `id`, or with none any of its kind.
    fn destination(&self, id: &str) -> String {
        match (id, self.name) {
            ("", "tvos") => "generic/platform=tvOS".to_owned(),
            ("", _) => "generic/platform=iOS".to_owned(),
            (id, _) => format!("id={id}"),
        }
    }
}

fn project(kind: Kind) -> Project {
    if kind == Kind::AppleTv {
        Project {
            name: "tvos",
            scheme: "H2TV",
            sdk: "appletvos",
            triple: "aarch64-apple-tvos",
            oldest: "TVOS_DEPLOYMENT_TARGET",
        }
    } else {
        Project {
            name: "ios",
            scheme: "H2iOS",
            sdk: "iphoneos",
            triple: "aarch64-apple-ios",
            oldest: "IPHONEOS_DEPLOYMENT_TARGET",
        }
    }
}

/// The project's folder in `ship/platform`.
pub fn folder(kind: Kind) -> &'static str {
    project(kind).name
}

/// `Xcode 27.1`, or why there is none that builds.
pub fn version(tools: &dyn Tools, stop: &Stop) -> Result<String, Fail> {
    let call = Call::new("xcodebuild")
        .arg("-version")
        .env("DEVELOPER_DIR", developer_dir(tools)?);
    let said = tools.run(&call, stop, &mut |_| {})?;
    let said = String::from_utf8_lossy(&said);
    Ok(said.lines().next().unwrap_or("Xcode").trim().to_owned())
}

/// What the device calls the app's own program.
pub fn scheme(kind: Kind) -> &'static str {
    project(kind).scheme
}

/// The two programs of the app that was built last, by their names.
pub fn binaries(places: &Places, kind: Kind) -> Vec<(&'static str, PathBuf)> {
    let project = project(kind);
    let app = Apple::app_path(places, &project);
    vec![
        (project.scheme, app.join(project.scheme)),
        ("h2game", app.join("Frameworks/h2game.framework/h2game")),
    ]
}

/// Xcode's folder of tools. The one that is selected when it is a whole
/// Xcode; the command line tools alone build for no device.
fn developer_dir(tools: &dyn Tools) -> Result<PathBuf, Fail> {
    let whole = |dir: &Path| dir.join("usr/bin/xcodebuild").is_file() || (cfg!(test) && dir == Path::new("/Xcode"));
    if let Some(dir) = std::env::var_os("DEVELOPER_DIR").map(PathBuf::from) {
        return Ok(dir);
    }
    let selected = tools
        .run(
            &Call::new("xcode-select").arg("-p"),
            &Stop::default(),
            &mut |_| {},
        )
        .map(|out| PathBuf::from(String::from_utf8_lossy(&out).trim()));
    if let Ok(dir) = selected
        && whole(&dir)
    {
        return Ok(dir);
    }
    let mut apps: Vec<PathBuf> = fs::read_dir("/Applications")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with("Xcode") && name.ends_with(".app")
        })
        .map(|p| p.join("Contents/Developer"))
        .filter(|p| whole(p))
        .collect();
    apps.sort();
    apps.into_iter()
        .next()
        .ok_or(Fail::Missing("xcodebuild".to_owned()))
}

/// A call of one of Xcode's tools.
pub fn xcrun(tools: &dyn Tools, tool: &str) -> Result<Call, Fail> {
    Ok(Call::new("xcrun")
        .arg(tool)
        .env("DEVELOPER_DIR", developer_dir(tools)?))
}

/// What `devicectl` answers as JSON. It writes it only to a file.
pub fn devicectl(
    tools: &dyn Tools,
    stop: &Stop,
    work: &Path,
    args: impl FnOnce(Call) -> Call,
) -> Result<Value, Fail> {
    devicectl_within(tools, stop, work, 60, args)
}

/// [`devicectl`] that gives a device this many seconds.
fn devicectl_within(
    tools: &dyn Tools,
    stop: &Stop,
    work: &Path,
    seconds: u32,
    args: impl FnOnce(Call) -> Call,
) -> Result<Value, Fail> {
    let said = |e: std::io::Error| Fail::Said(format!("devicectl's answer: {e}"));
    fs::create_dir_all(work).map_err(said)?;
    let path = work.join(format!("devicectl-{}.json", unique()));
    let call = args(xcrun(tools, "devicectl")?)
        .args(["--timeout", &seconds.to_string(), "--json-output"])
        .arg(&path);
    let ran = tools.run(&call, stop, &mut |_| {});
    let bytes = fs::read(&path);
    let _ = fs::remove_file(&path);
    ran?;
    serde_json::from_slice(&bytes.map_err(said)?)
        .map_err(|e| Fail::Said(format!("devicectl's answer: {e}")))
}

fn unique() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!(
        "{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// The ID `xcodebuild` knows the device by. The list of a device paired a
/// moment ago has only `devicectl`'s own ID, a UUID, and the build finds
/// nothing by that. Asked by itself the device says its hardware ID.
fn hardware_id(job: &Job) -> Result<String, Fail> {
    let id = &job.device.id;
    if !own_id(id) {
        return Ok(id.clone());
    }
    let answer = devicectl(job.tools, job.stop, &job.places.work, |c| {
        c.args(["device", "info", "details", "--device", id])
    })?;
    let udid = answer.pointer("/result/hardwareProperties/udid").and_then(Value::as_str);
    udid.filter(|u| !u.is_empty()).map(str::to_owned).ok_or_else(|| {
        Fail::Said(format!("{} did not say its hardware ID. Leave it on and awake, then press Play again.", job.device.name))
    })
}

/// Whether this is an ID `devicectl` made up, a UUID: 8-4-4-4-12.
fn own_id(id: &str) -> bool {
    id.split('-').map(str::len).eq([8, 4, 4, 4, 12])
}

/// A device as `devicectl list devices` has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub device: Device,
    /// What `devicectl` itself calls it. An Apple TV that isn't paired is paired
    /// by this one: with its UDID the tool says it is done and pairs nothing.
    pub own: String,
    /// The addresses it can be reached at while its tunnel is up.
    pub at: Vec<String>,
    /// Developer Mode, when it says.
    pub developer: Option<bool>,
    pub paired: bool,
}

impl Listed {
    /// The device's end of the tunnel, while it is up.
    fn tunnel(&self) -> Option<IpAddr> {
        self.at.first()?.parse().ok()
    }

    /// What is tried to reach it. The names lead into the same tunnel, and
    /// looking them up takes seconds, so they are left while its address is
    /// known.
    fn hosts(&self) -> &[String] {
        match self.tunnel() {
            Some(_) => &self.at[..1],
            None => &self.at,
        }
    }
}

/// The iPhones, iPads and Apple TVs of `devicectl list devices`.
pub fn listed(answer: &Value) -> Vec<Listed> {
    let devices = answer
        .pointer("/result/devices")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    devices.iter().filter_map(one).collect()
}

fn one(d: &Value) -> Option<Listed> {
    let text = |path: &str| {
        d.pointer(path)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    if text("/hardwareProperties/reality") == "simulated" {
        return None;
    }
    let platform = text("/hardwareProperties/platform");
    let kind = match (
        platform.as_str(),
        text("/hardwareProperties/deviceType").as_str(),
    ) {
        ("tvOS", _) | (_, "appleTV") => Kind::AppleTv,
        (_, "iPad") => Kind::Tablet,
        ("iOS", _) | (_, "iPhone" | "iPod") => Kind::Phone,
        // One that isn't paired may say no more than its model.
        ("", "") => match text("/hardwareProperties/productType").as_str() {
            code if code.starts_with("AppleTV") => Kind::AppleTv,
            code if code.starts_with("iPad") => Kind::Tablet,
            code if code.starts_with("iPhone") => Kind::Phone,
            _ => return None,
        },
        _ => return None,
    };
    let id = [text("/hardwareProperties/udid"), text("/identifier")]
        .into_iter()
        .find(|s| !s.is_empty())?;
    let paired = text("/connectionProperties/pairingState") == "paired";
    let tunnel = text("/connectionProperties/tunnelState");
    let reach = match (
        paired,
        tunnel.as_str(),
        text("/connectionProperties/transportType").as_str(),
    ) {
        (false, ..) => Reach::Untrusted,
        (_, "unavailable", _) => Reach::Away(None),
        (_, _, "wired") => Reach::Usb,
        _ => Reach::Network,
    };
    let version = text("/deviceProperties/osVersionNumber");
    let system = match kind {
        Kind::AppleTv => "tvOS",
        Kind::Tablet => "iPadOS",
        _ => "iOS",
    };
    let name = [text("/deviceProperties/name"), text("/properties/state/name")]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or_default();
    let mut at = vec![text("/connectionProperties/tunnelIPAddress")];
    for list in ["localHostnames", "potentialHostnames"] {
        let names = d.pointer(&format!("/connectionProperties/{list}"));
        at.extend(
            names
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned),
        );
    }
    at.retain(|a| !a.is_empty());
    Some(Listed {
        own: Some(text("/identifier")).filter(|s| !s.is_empty()).unwrap_or_else(|| id.clone()),
        device: Device {
            name: if name.is_empty() {
                kind.words().to_owned()
            } else {
                name
            },
            id,
            kind,
            model: text("/hardwareProperties/marketingName"),
            code: text("/hardwareProperties/productType"),
            os: if version.is_empty() {
                String::new()
            } else {
                format!("{system} {version}")
            },
            reach,
            holds: Holds::Unknown,
            never: None,
        },
        at,
        developer: match text("/deviceProperties/developerModeStatus").as_str() {
            "enabled" => Some(true),
            "disabled" => Some(false),
            _ => None,
        },
        paired,
    })
}

/// Has `devicectl` list the devices that wait to be paired over the network
/// too. An Apple TV that no computer paired is on no list without it. The
/// tool's help leaves it out, so one that doesn't know it is asked without.
const NEARBY: &str = "--include-wireless-pairable-devices";

pub fn list(tools: &dyn Tools, stop: &Stop, work: &Path) -> Result<Vec<Listed>, Fail> {
    let plain = |c: Call| c.args(["list", "devices"]);
    let answer = match devicectl(tools, stop, work, |c| plain(c).arg(NEARBY)) {
        Err(Fail::Said(why)) if why.contains(NEARBY) => devicectl(tools, stop, work, plain),
        answer => answer,
    };
    answer.map(|a| listed(&a))
}

/// Asks the device that `devicectl` calls `own` to be paired with this Mac. An
/// Apple TV shows a code then, and the tool asks for it on its input
/// ([`CODE`]). It gives up by itself after so many seconds.
pub fn pair(tools: &dyn Tools, own: &str, seconds: u64) -> Result<Call, Fail> {
    Ok(xcrun(tools, "devicectl")?
        .args(["manage", "pair", "--device", own, "--timeout"])
        .arg(seconds.to_string()))
}

/// What `devicectl` says when it wants the code (`Enter pairing PIN:`).
pub const CODE: &str = "pairing PIN";

/// The team the checkout's own settings name (`Local.xcconfig`).
pub(crate) fn has_team(root: &Path, name: &str) -> bool {
    let mut valid = false;
    for dir in ["apple", name] {
        let file = root.join("ship/platform").join(dir).join("Local.xcconfig");
        let Ok(text) = fs::read_to_string(file) else { continue };
        for line in text.lines() {
            if let Some((key, value)) = line.split("//").next().unwrap_or("").split_once('=')
                && key.trim() == "DEVELOPMENT_TEAM"
            {
                valid = valid_team(value.trim().trim_matches('"'));
            }
        }
    }
    valid
}

pub(crate) fn valid_team(value: &str) -> bool {
    value.len() == 10 && value.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// A build's own version, from what it is made of: `CFBundleVersion` takes
/// three numbers.
fn version_of(id: &str) -> String {
    let n = u32::from_str_radix(id.get(..8).unwrap_or("0"), 16).unwrap_or(0);
    format!("1.{}.{}", n >> 16, n & 0xffff)
}

/// When the profile inside `app` runs out, in seconds since 1970. It is a
/// signed file with a property list in it that is plain to read.
fn runs_out(app: &Path) -> Option<u64> {
    let bytes = fs::read(app.join("embedded.mobileprovision")).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let after = text.split_once("<key>ExpirationDate</key>")?.1;
    let date = after.split_once("<date>")?.1.split_once("</date>")?.0;
    seconds(date)
}

/// `2027-01-03T10:11:12Z` in seconds since 1970.
pub fn seconds(date: &str) -> Option<u64> {
    let mut n = date
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .map(|s| s.parse::<i64>().ok());
    let mut next = || n.next().flatten();
    let (y, m, d) = (next()?, next()?, next()?);
    let (h, min, s) = (next()?, next()?, next()?);
    // Days since 1970 of a date, counting years from March.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let of_era = y.rem_euclid(400);
    let day = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + day - 719_468;
    u64::try_from(days * 86_400 + h * 3600 + min * 60 + s).ok()
}

/// A day before it runs out, the app is signed anew.
fn fresh(app: &Path) -> bool {
    runs_out(app).is_none_or(|at| at > kept::now() + 86_400)
}

/// The project's files in `dir`. Xcode takes the folder its project is in for
/// where everything else is, so the project is copied and its sources are
/// links.
#[cfg(unix)]
fn lay_out(places: &Places, project: &Project, dir: &Path) -> Result<(), Fail> {
    let ship = places.root.join("ship/platform");
    let from = ship.join(project.name);
    let link = |from: &Path, to: &Path| {
        if fs::read_link(to).is_ok_and(|now| now == from) {
            return Ok(());
        }
        let _ = fs::remove_file(to);
        std::os::unix::fs::symlink(from, to)
    };
    let links = || -> std::io::Result<()> {
        for made in ["build/disc", "build/bootcache"] {
            fs::create_dir_all(dir.join(made))?;
        }
        link(&from.join(project.scheme), &dir.join(project.scheme))?;
        if let Some(beside) = dir.parent() {
            link(&ship.join("apple"), &beside.join("apple"))?;
        }
        Ok(())
    };
    links().map_err(|e| Fail::Said(format!("{}: {e}", dir.display())))?;
    let pbx = format!("{}.xcodeproj/project.pbxproj", project.scheme);
    let shared = format!(
        "{0}.xcodeproj/xcshareddata/xcschemes/{0}.xcscheme",
        project.scheme
    );
    for (name, must) in [
        (pbx.as_str(), true),
        (shared.as_str(), false),
        ("Config.xcconfig", true),
        ("Local.xcconfig", false),
    ] {
        let now = fs::read(from.join(name)).ok();
        // Xcode builds anew for a project that was written again.
        if (must || now.is_some()) && (now.is_none() || now != fs::read(dir.join(name)).ok()) {
            copy(&from.join(name), &dir.join(name))?;
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn lay_out(_: &Places, _: &Project, _: &Path) -> Result<(), Fail> {
    Err(Fail::Said("only a Mac builds for Apple's devices".into()))
}

/// Whether the app of `scheme` is among `devicectl device info processes`.
fn open_in(answer: &Value, scheme: &str) -> bool {
    let program = format!("/{scheme}.app/{scheme}");
    answer
        .pointer("/result/runningProcesses")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| p["executable"].as_str())
        .any(|path| path.ends_with(&program))
}

impl Apple {
    /// Where the app is built: the checkout's project beside its own `build`
    /// folder. The recipes that build for others fill the checkout's, and
    /// neither gets what the other put there.
    fn dir(places: &Places, project: &Project) -> PathBuf {
        places.work.join("apple").join(project.name)
    }

    fn app_path(places: &Places, project: &Project) -> PathBuf {
        Self::dir(places, project)
            .join("DerivedData/Build/Products")
            .join(format!("Release-{}", project.sdk))
            .join(format!("{}.app", project.scheme))
    }

    fn app(job: &Job, project: &Project, receipt: Receipt) -> Result<App, Fail> {
        let path = Self::app_path(job.places, project);
        let bundle = job.text(
            &Call::new("plutil")
                .args(["-extract", "CFBundleIdentifier", "raw", "-o", "-"])
                .arg(path.join("Info.plist")),
        )?;
        Ok(App {
            id: receipt.app,
            commit: receipt.commit,
            path,
            bundle,
            module: None,
            cache: Self::dir(job.places, project).join("build/bootcache"),
        })
    }

    /// All that an app is made of. Nothing where Git does not say.
    fn whole(job: &Job, project: &Project) -> Result<Option<String>, Fail> {
        let around = sources(job, &Self::around(project))?;
        let (Some(game), Some(around)) = (made_of::game(job, "h2host")?, around) else {
            return Ok(None);
        };
        let Ok(iso) = image(&job.iso()) else {
            return Ok(None);
        };
        Ok(Some(key([game.runtime.as_str(), &game.module, &around, &iso, job.sends.team.trim()])))
    }

    fn around(project: &Project) -> [&'static str; 2] {
        let own = if project.name == "tvos" {
            "ship/platform/tvos"
        } else {
            "ship/platform/ios"
        };
        ["ship/platform/apple", own]
    }

    fn copy_to(&self, job: &Job, bundle: &str, from: &Path, name: &str) -> Result<(), Fail> {
        job.run(
            &xcrun(job.tools, "devicectl")?
                .args(["device", "copy", "to", "--device", &job.device.id])
                .args(["--domain-type", "appDataContainer"])
                .args(["--domain-identifier", bundle])
                .arg("--source")
                .arg(from)
                .args(["--destination", &format!("{SHARED}/{name}")]),
        )
        .map(|_| ())
    }
}

impl Driver for Apple {
    fn check(&self, job: &Job) -> Result<(), Fail> {
        if !cfg!(target_os = "macos") && !cfg!(test) {
            return Err(Fail::Said("only a Mac builds for Apple's devices".into()));
        }
        let project = project(job.device.kind);
        let team = job.sends.team.trim();
        if (team.is_empty() && !has_team(&job.places.root, project.name)) || (!team.is_empty() && !valid_team(team)) {
            return Err(Fail::Said("the app requires a development team".into()));
        }
        job.run(&xcrun(job.tools, "devicectl")?.arg("--version"))?;
        Ok(())
    }

    fn build(&self, job: &Job) -> Result<App, Fail> {
        let project = project(job.device.kind);
        let root = &job.places.root;
        let dir = Self::dir(job.places, &project);
        lay_out(job.places, &project, &dir)?;
        let out = dir.join("build");
        let mut receipt = Receipt::read(job.places, project.name);
        let game = made_of::game(job, "h2host")?;
        let xcode = developer_dir(job.tools)?;

        let lib = out.join("libh2host.a");
        let linked = format!("{} link", project.triple);
        let runtime = make(
            job,
            &receipt.runtime,
            Part {
                key: game.as_ref().map(|g| key([g.runtime.as_str(), &linked])),
                leaves: &[&lib],
                make: &|| {
                    (job.told)("Building the game for the device", None);
                    let target = root.join("target").join(format!("{}-cross", project.name));
                    job.follow(
                        &job.cargo()
                            .args(["build", "--locked", "-Zbuild-std=std,panic_abort"])
                            .arg("--target-dir")
                            .arg(&target)
                            .args(["--target", project.triple, "--release"])
                            .args(["-p", "h2host", "--features", "link"])
                            .env("RUSTC_BOOTSTRAP", "1")
                            .env("DEVELOPER_DIR", &xcode)
                            .env(project.oldest, "17.0"),
                    )?;
                    let made = target.join(project.triple).join("release/libh2host.a");
                    copy(&made, &lib)
                },
            },
        )?;
        receipt.runtime = runtime;
        receipt.write(job.places, project.name)?;

        let framework = out.join("h2game.framework/h2game");
        let iso = image(&job.iso())?;
        let module = make(
            job,
            &receipt.module,
            Part {
                key: game.as_ref().map(|g| key([g.module.as_str(), &iso])),
                leaves: &[&framework],
                make: &|| {
                    pack(
                        job,
                        project.name,
                        &out,
                        &[("DEVELOPER_DIR", xcode.as_path())],
                    )
                },
            },
        )?;
        receipt.module = module;
        receipt.write(job.places, project.name)?;

        // The app is made of the bytes of both, so building one again to the
        // same bytes makes no new app.
        let around = sources(
            job,
            &[
                "ship/platform/apple",
                &format!("ship/platform/{}", project.name),
            ],
        )?;
        let team = job.sends.team.trim();
        let id = key([
            file(job, &lib)?.as_str(),
            &file(job, &framework)?,
            around.as_deref().unwrap_or_default(),
            team,
        ]);
        let app = Self::app_path(job.places, &project);
        if !fresh(&app) {
            (job.told)("Its certificate has run out: signing it again", None);
            let _ = fs::remove_dir_all(&app);
        }
        let had: &str = if around.is_some() { &receipt.app } else { "" };
        let signed = make(
            job,
            had,
            Part {
                key: Some(id.clone()),
                leaves: &[&app],
                make: &|| {
                    let on = hardware_id(job)?;
                    (job.told)("Signing the app", None);
                    // A copy of Xcode's leaves what an earlier app had.
                    let _ = fs::remove_dir_all(app.join("disc"));
                    let _ = fs::remove_dir_all(app.join("bootcache/h2data"));
                    let mut call = Call::new("xcodebuild")
                        .args(["-quiet", "-project"])
                        .arg(format!("{}.xcodeproj", project.scheme))
                        .args(["-scheme", project.scheme, "-configuration", "Release"])
                        .args(["-destination", &project.destination(&on)])
                        .args([
                            "-allowProvisioningUpdates",
                            "-derivedDataPath",
                            "DerivedData",
                        ])
                        .arg(format!("CURRENT_PROJECT_VERSION={}", version_of(&id)));
                    if !team.is_empty() {
                        call = call.arg(format!("DEVELOPMENT_TEAM={team}"));
                    }
                    job.follow(&call.arg("build").dir(&dir).env("DEVELOPER_DIR", &xcode))
                        .map(|_| ())
                },
            },
        )?;
        if signed != receipt.app || receipt.commit.is_empty() {
            receipt.commit = commit(job);
        }
        receipt.app = signed;
        receipt.whole = Self::whole(job, &project)?.unwrap_or_default();
        receipt.write(job.places, project.name)?;
        Self::app(job, &project, receipt)
    }

    fn current(&self, job: &Job) -> Result<Option<String>, Fail> {
        let project = project(job.device.kind);
        let receipt = Receipt::read(job.places, project.name);
        let whole = Self::whole(job, &project)?;
        let app = Self::app_path(job.places, &project);
        let same = whole.is_some_and(|w| w == receipt.whole) && fresh(&app);
        Ok((same && !receipt.app.is_empty()).then_some(receipt.app))
    }

    fn known(&self, job: &Job) -> Result<Option<App>, Fail> {
        let project = project(job.device.kind);
        let receipt = Receipt::read(job.places, project.name);
        if receipt.app.is_empty() || !Self::app_path(job.places, &project).is_dir() {
            return Ok(None);
        }
        Self::app(job, &project, receipt).map(Some)
    }

    fn has(&self, job: &Job, app: &App) -> Result<bool, Fail> {
        let answer = devicectl(job.tools, job.stop, &job.places.work, |c| {
            c.args(["device", "info", "apps", "--device", &job.device.id])
                .args(["--bundle-id", &app.bundle])
        })?;
        let version = version_of(&app.id);
        Ok(answer
            .pointer("/result/apps")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .any(|a| {
                a["bundleIdentifier"].as_str() == Some(&app.bundle)
                    && a["bundleVersion"].as_str() == Some(&version)
            }))
    }

    fn install(&self, job: &Job, app: &App) -> Result<(), Fail> {
        job.follow(
            &xcrun(job.tools, "devicectl")?
                .args(["device", "install", "app", "--device", &job.device.id])
                .arg(&app.path),
        )
        .map(|_| ())
    }

    fn listens(&self) -> Listens {
        Listens::Network
    }

    fn give(&self, job: &Job, app: &App, name: &str, bytes: &[u8]) -> Result<(), Fail> {
        // The tool copies files. This one is the pairing at times, so it is
        // the person's alone while it is there.
        let said = |e: std::io::Error| Fail::Said(format!("{name}: {e}"));
        let dir = job.places.work.join(format!("give-{}", unique()));
        fs::create_dir_all(&dir).map_err(said)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).map_err(said)?;
        }
        let path = dir.join(name);
        let given = fs::write(&path, bytes)
            .map_err(said)
            .and_then(|()| self.copy_to(job, &app.bundle, &path, name));
        let _ = fs::remove_dir_all(&dir);
        given
    }

    fn take(&self, job: &Job, app: &App, name: &str) -> Result<Vec<u8>, Fail> {
        let said = |e: std::io::Error| Fail::Said(format!("{name}: {e}"));
        let path = job.places.work.join(format!("take-{}", unique()));
        fs::create_dir_all(&job.places.work).map_err(said)?;
        let ran = job.run(
            &xcrun(job.tools, "devicectl")?
                .args(["device", "copy", "from", "--device", &job.device.id])
                .args(["--domain-type", "appDataContainer"])
                .args(["--domain-identifier", &app.bundle])
                .args(["--source", &format!("{SHARED}/{name}")])
                .arg("--destination")
                .arg(&path),
        );
        // Into a folder of that name, or as that file, by the tool's version.
        let bytes = fs::read(&path).or_else(|_| fs::read(path.join(name)));
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir_all(&path);
        ran?;
        bytes.map_err(said)
    }

    fn start(&self, job: &Job, app: &App) -> Result<(), Fail> {
        job.run(
            &xcrun(job.tools, "devicectl")?
                .args(["device", "process", "launch", "--terminate-existing"])
                .args(["--device", &job.device.id, &app.bundle]),
        )
        .map(|_| ())
    }

    fn wake(&self, job: &Job) -> Result<Awake, Fail> {
        let answer = devicectl_within(job.tools, job.stop, &job.places.work, WAKES, |c| {
            c.args(["device", "info", "details", "--device", &job.device.id])
        })?;
        let of = answer.get("result").and_then(one);
        Ok(Awake {
            tunnel: of.as_ref().and_then(Listed::tunnel),
            // It answered, whatever the list says.
            reach: of.map(|l| l.device.reach).filter(|r| r.here()).unwrap_or(Reach::Network),
        })
    }

    fn runs(&self, job: &Job, _: &App) -> Result<bool, Fail> {
        let answer = devicectl_within(job.tools, job.stop, &job.places.work, WAKES, |c| {
            c.args(["device", "info", "processes", "--device", &job.device.id])
        })?;
        Ok(open_in(&answer, project(job.device.kind).scheme))
    }

    fn bring(&self, job: &Job, app: &App) -> Result<(), Fail> {
        job.run(
            &xcrun(job.tools, "devicectl")?
                .args(["device", "process", "launch"])
                .args(["--device", &job.device.id, &app.bundle]),
        )
        .map(|_| ())
    }

    fn reach(&self, job: &Job, at: &Where) -> Result<Vec<Route>, Fail> {
        let answer = devicectl(job.tools, job.stop, &job.places.work, |c| {
            c.args(["list", "devices"])
        })?;
        let mut out: Vec<Route> = listed(&answer)
            .into_iter()
            .filter(|l| l.device.id == job.device.id)
            .flat_map(|l| l.hosts().to_vec())
            .flat_map(|host| {
                (host.as_str(), at.port)
                    .to_socket_addrs()
                    .into_iter()
                    .flatten()
            })
            .map(|at| Route { at, by: By::Tunnel })
            .collect();
        let own = at.addresses().into_iter();
        out.extend(own.map(|at| Route {
            at,
            by: By::Network,
        }));
        // The app lists its end of the tunnel among its own addresses.
        let mut seen = BTreeMap::new();
        out.retain(|r| seen.insert(r.at, ()).is_none());
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::build::tests::with_job;
    use crate::temp::Temp;
    use crate::tools::acted::Acted;

    fn answer() -> Value {
        json!({ "result": { "devices": [
            {
                "identifier": "ABC-1",
                "deviceProperties": { "name": "Living Room", "osVersionNumber": "27.1", "developerModeStatus": "enabled" },
                "hardwareProperties": { "platform": "tvOS", "deviceType": "appleTV", "udid": "00008110-001",
                    "marketingName": "Apple TV 4K (3rd generation)", "productType": "AppleTV14,1", "reality": "physical" },
                "connectionProperties": { "pairingState": "paired", "tunnelState": "connected",
                    "transportType": "localNetwork", "tunnelIPAddress": "::1", "potentialHostnames": ["tv.coredevice.local"] }
            },
            {
                "identifier": "ABC-2",
                "deviceProperties": { "name": "Phone", "developerModeStatus": "disabled" },
                "hardwareProperties": { "platform": "iOS", "deviceType": "iPhone", "reality": "physical" },
                "connectionProperties": { "pairingState": "unpaired" }
            },
            { "identifier": "ABC-3", "hardwareProperties": { "platform": "iOS", "deviceType": "iPhone", "reality": "simulated" } },
            { "identifier": "ABC-4", "hardwareProperties": { "platform": "watchOS", "deviceType": "appleWatch" } }
        ] } })
    }

    #[test]
    fn xcodes_list_says_the_exact_model_and_how_each_is_reached() {
        let all = listed(&answer());
        assert_eq!(all.len(), 2, "no simulator and no watch");
        let tv = &all[0].device;
        assert_eq!(
            (
                tv.id.as_str(),
                tv.model.as_str(),
                tv.code.as_str(),
                tv.os.as_str()
            ),
            (
                "00008110-001",
                "Apple TV 4K (3rd generation)",
                "AppleTV14,1",
                "tvOS 27.1"
            )
        );
        assert_eq!((tv.kind, tv.reach), (Kind::AppleTv, Reach::Network));
        assert_eq!(all[0].at, ["::1", "tv.coredevice.local"]);
        assert_eq!(all[1].device.reach, Reach::Untrusted);
        assert_eq!(all[1].developer, Some(false));
    }

    #[test]
    fn the_tunnel_is_the_way_and_the_names_are_for_when_there_is_none() {
        let mut tv = listed(&answer()).remove(0);
        assert_eq!(tv.tunnel(), Some("::1".parse().unwrap()));
        assert_eq!(tv.hosts(), ["::1"]);
        tv.at.remove(0);
        assert_eq!((tv.tunnel(), tv.hosts().len()), (None, 1));
    }

    #[test]
    fn an_app_that_is_open_is_told_from_others() {
        let with = |path: &str| json!({ "result": { "runningProcesses": [
            { "processIdentifier": 1, "executable": "file:///sbin/launchd" },
            { "processIdentifier": 4300, "executable": path } ] } });
        assert!(open_in(&with("file:///private/var/containers/Bundle/Application/AB/H2TV.app/H2TV"), "H2TV"));
        assert!(!open_in(&with("file:///Applications/NotH2TV.app/H2TV"), "H2TV"));
        assert!(!open_in(&json!({}), "H2TV"));
    }

    /// One that no computer paired says little, and is on the list only when
    /// that is asked for. A tool that knows no such list is asked for its own.
    #[test]
    fn a_television_nobody_paired_is_listed_where_the_tool_can() {
        let temp = Temp::new("apple-nearby");
        let offered = json!({ "result": { "devices": [{
            "identifier": "OFFER-1",
            "hardwareProperties": { "productType": "AppleTV14,1" },
            "properties": { "state": { "name": "Loft" } },
            "connectionProperties": { "pairingState": "unpaired" },
        }] } });
        for knows in [true, false] {
            let answer = offered.to_string();
            let tools = Acted::default().says("xcode-select", "/Xcode").does(move |call| {
                if !call.words().contains("list devices") {
                    return None;
                }
                if call.words().contains(NEARBY) && !knows {
                    return Some(Err(Fail::Said(format!("Error: Unknown option '{NEARBY}'"))));
                }
                fs::write(call.args.last().unwrap(), &answer).unwrap();
                Some(Ok(Vec::new()))
            });
            let all = list(&tools, &Stop::default(), &temp.0).unwrap();
            let tv = &all[0];
            assert_eq!((tv.device.name.as_str(), tv.device.kind, tv.device.reach), ("Loft", Kind::AppleTv, Reach::Untrusted));
            assert!(!tv.paired && tv.own == "OFFER-1");
            assert_eq!(tools.asked("list devices"), if knows { 1 } else { 2 });
        }
    }

    /// The list has it as away. Asked by itself it answers, and brings the
    /// tunnel up.
    #[test]
    fn a_device_is_woken_by_asking_it_how_it_is() {
        let temp = Temp::new("apple-wake");
        let tools = Acted::default().says("xcode-select", "/Xcode").does(move |call| {
            call.words().contains("info details").then(|| {
                let details = json!({ "result": answer()["result"]["devices"][0] });
                fs::write(call.args.last().unwrap(), details.to_string()).unwrap();
                Ok(Vec::new())
            })
        });
        with_job(&temp, &tools, Kind::AppleTv, |job| match Apple.wake(job) {
            Ok(awake) => assert_eq!((awake.reach, awake.tunnel), (Reach::Network, Some("::1".parse().unwrap()))),
            // Without Xcode on this computer there is nothing to ask.
            Err(Fail::Missing(_)) => {}
            Err(e) => panic!("{e:?}"),
        });
    }

    #[test]
    fn a_date_of_a_profile_is_read_from_the_file() {
        assert_eq!(seconds("1970-01-02T00:00:01Z"), Some(86_401));
        assert_eq!(seconds("2027-01-03T10:11:12Z"), Some(1_798_971_072));
        assert_eq!(seconds("soon"), None);
        let temp = Temp::new("apple-profile");
        let profile = temp.0.join("embedded.mobileprovision");
        assert!(fresh(&temp.0), "an app that says nothing is left alone");
        let with = |date: &str| {
            let mut bytes = vec![0x30, 0x82, 0xff];
            let text = format!("<key>ExpirationDate</key>\n\t<date>{date}</date>");
            bytes.extend(text.as_bytes());
            fs::write(&profile, bytes).unwrap();
            fresh(&temp.0)
        };
        assert!(!with("2020-01-01T00:00:00Z"));
        assert!(with("2099-01-01T00:00:00Z"));
    }

    /// The list of a television paired a moment ago has no hardware ID, and
    /// `xcodebuild` finds nothing by the other one.
    #[test]
    fn an_app_is_signed_for_the_hardware_id_of_the_device() {
        let temp = Temp::new("apple-hardware-id");
        for (udid, wanted) in [("00008110-0123456789ABCDEF", true), ("", false)] {
            let tools = Acted::default().says("xcode-select", "/Xcode").does(move |call| {
                call.words().contains("info details").then(|| {
                    let details = json!({ "result": { "hardwareProperties": { "udid": udid } } });
                    fs::write(call.args.last().unwrap(), details.to_string()).unwrap();
                    Ok(Vec::new())
                })
            });
            with_job(&temp, &tools, Kind::AppleTv, |job| {
                let mut device = job.device.clone();
                device.id = "00000000-AAAA-BBBB-CCCC-000000000001".into();
                let listed = Job { device: &device, ..*job };
                match hardware_id(&listed) {
                    Ok(id) => assert!(wanted && id == udid),
                    // Without Xcode on this computer there is nothing to ask.
                    Err(Fail::Missing(_)) => {}
                    Err(e) => assert!(!wanted && e.said().contains("hardware ID"), "{e:?}"),
                }
                device.id = "00008110-0123456789ABCDEF".into();
                assert_eq!(hardware_id(&Job { device: &device, ..*job }).unwrap(), device.id);
            });
        }
        assert!(own_id("29D61C34-46DC-4D6A-B0D3-714EC926AE7B") && !own_id("00008110-0006304002EB801E") && !own_id(""));
    }

    #[test]
    fn a_build_has_a_version_the_device_says_back() {
        assert_eq!(version_of("0001000212345678"), "1.1.2");
        assert_eq!(version_of("ffffffff00"), "1.65535.65535");
        let temp = Temp::new("apple-has");
        let app = App {
            id: "00010002".into(),
            commit: String::new(),
            path: temp.0.join("H2TV.app"),
            bundle: "red.forbes.h2recomp.tv".into(),
            module: None,
            cache: temp.0.clone(),
        };
        let says = |version: &str| {
            let answer = json!({ "result": { "apps": [
                { "bundleIdentifier": "red.forbes.h2recomp.tv", "bundleVersion": version } ] } });
            let tools = Acted::default()
                .says("xcode-select", "/Xcode")
                .does(move |call| {
                    call.words().contains("info apps").then(|| {
                        fs::write(call.args.last().unwrap(), answer.to_string()).unwrap();
                        Ok(Vec::new())
                    })
                });
            with_job(&temp, &tools, Kind::AppleTv, |job| {
                has_or_no_xcode(job, &app)
            })
        };
        // Without Xcode on this computer there is nothing to ask.
        if says("1.1.2").is_some() {
            assert_eq!(says("1.1.2"), Some(true));
            assert_eq!(says("1"), Some(false), "the recipe's own build");
        }
    }

    fn has_or_no_xcode(job: &Job, app: &App) -> Option<bool> {
        match Apple.has(job, app) {
            Ok(has) => Some(has),
            Err(Fail::Missing(_)) => None,
            Err(e) => panic!("{e:?}"),
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_project_is_laid_out_apart_from_the_recipes() {
        let temp = Temp::new("apple-layout");
        let places = crate::build::tests::places(&temp);
        let ship = places.root.join("ship/platform");
        for file in [
            "apple/h2host.h",
            "tvos/H2TV/Info.plist",
            "tvos/H2TV.xcodeproj/project.pbxproj",
            "tvos/Config.xcconfig",
            "tvos/build/disc/default.xbe",
        ] {
            fs::create_dir_all(ship.join(file).parent().unwrap()).unwrap();
            fs::write(ship.join(file), file).unwrap();
        }
        let tv = project(Kind::AppleTv);
        let dir = Apple::dir(&places, &tv);
        lay_out(&places, &tv, &dir).unwrap();
        lay_out(&places, &tv, &dir).unwrap();
        assert!(dir.join("H2TV/Info.plist").is_file());
        assert!(dir.join("../apple/h2host.h").is_file());
        assert!(dir.join("H2TV.xcodeproj/project.pbxproj").is_file());
        assert!(!dir.join("Local.xcconfig").exists());
        assert!(
            !dir.join("build/disc/default.xbe").exists(),
            "no disc in the app"
        );
    }

    #[test]
    fn an_app_nobody_signs_is_not_begun() {
        let temp = Temp::new("apple-team");
        let check = || {
            with_job(&temp, &Acted::default(), Kind::AppleTv, |job| {
                Apple.check(job).err().map(|f| f.said())
            })
        };
        assert!(check().unwrap().contains("requires a development team"));
        let dir = temp.0.join("checkout/ship/platform/apple");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("Local.xcconfig"),
            "DEVELOPMENT_TEAM = ABCDE12345\n",
        )
        .unwrap();
        assert!(check().is_none_or(|said| !said.contains("development team")));
    }
}
