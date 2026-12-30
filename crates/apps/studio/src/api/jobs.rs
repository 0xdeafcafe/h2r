//! Console jobs, shared with the window (docs/apps/studio/studio-console.md).

use host_shell::words;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::jobs::catalog_json;

pub struct JobApi;

impl Provider for JobApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::DEVICE_BUILD,
                "Open a target in Device builds without running it. Preview a root device recipe, start it (except setup), read status and output or cancel by id. Install builds and deploys. Run and debug use an installed app. Data stages Apple discs and maps for an external (ISO in Files, Separate ISO) build, or copies the existing standalone Quest pack. Reload sends one checkout screen YAML to Apple or Xbox. iOS includes iPad. Xbox device actions require ick's H2_XBOX.",
                r#"{"op":"open|preview|start|status|cancel","target?":"ios|tvos|quest|quest-viewer|xbox","action?":"setup|build|install|run|debug|data|reload","device?":"device name, identifier or Xbox address","iso?":"Halo 2 ISO","mappack?":"Map Pack ISO or off","halo1?":"absolute Halo 1 ISO path","halo3?":"absolute Halo 3 ISO path","team?":"Apple team ID for signed build or install","external?":"boolean for Apple build or install","screen?":"content/ui/screens/<name>.yaml for reload","carry?":"boolean: fill blank halo1/halo3 from imported levels devices.list can carry","custom?":"[string]: custom map package names devices.list found (carried_as custom); sent as custom= with this data root as customdata=","installed?":"bundled|external: how the app on the device was built, for an Apple data start when this ick did not install it (an install from here is known); data to a bundled or unknown app is REFUSED: it ignores transferred files","id?":"integer, required to cancel"}"#,
                r#"{"opened?":"target requested in the UI","command?":"string","checkout?":"path for preview","id?":"integer","state?":"idle|running|cancelling|succeeded|failed|cancelled","target?":"string|null","action?":"string|null","elapsed_s?":"number","log?":"last 200 lines","outcome?":"staged (a finished Apple data job: the files are in the app's Incoming folder, accepted only when the app next opens)"}"#,
                r#"{"op":"status"}"#,
            ),
            def(
                m::DEVICES_LIST,
                "The person's devices as the Devices page has them, and what device.build can pick from. `yours` are the devices by their own names, each with whether it is here (`reach`), what is on it (`holds`) and what it does (`state`); `runs` and `live` are by device id: a run on its way with its steps, and a game that runs with its picture, frame times and memory. The window connects by itself to a game that runs on a linked device already; `joins` says why it is not, where one may run. device.play, device.log and the others take the `id`. The rest is for device.build. Apple hardware is `xcrun devicectl list devices` (iPhone, iPad, Apple TV, Apple Vision) and simulators `xcrun simctl list devices`; Xbox is the console H2_XBOX names (the repo has no network discovery for dev kits). `id` is stable (UDID, else devicectl identifier, else address); `available` false comes with `why` (unpaired, unavailable, simulator: the recipes install on paired hardware only, or no recipe for the hardware). Content is the disc folder's sources, the Halo 1 and Halo 3 levels imported into the tag store and custom maps (`<data>/maps`) and content packages. `carried_as` is the recipe argument an item fills (iso, mappack, halo1, halo3, custom); imported levels are carried through their source disc image (`carry_iso`, device.build `carry`); a custom map goes by its package name (device.build `custom`), and `custom` lists what goes with it (its manifest, the files that names and the newest lightmap bundle of each BSP) and the bytes; a map that cannot go (stale, missing a file, no manifest) and a content package have `why`. The lookup runs on a worker: the first call, or `refresh`, starts it; `wait` holds the call up to 25 s for it",
                r#"{"refresh?":"boolean","wait?":"boolean"}"#,
                r#"{"scanning":"boolean","devices":"[{id,name,target,kind,os,state,simulator,available,why}] (target: ios|tvos|xbox|null)","content":"[{label,game,origin,path,carried_as,carry_iso,available,why,levels,custom}] (origin: disc|store|map|package; custom: {name,map,files:[{file,bytes}],lightmaps:[{file,bytes}],bytes}|null)","apple_listed":"boolean: devicectl answered","notes":"[string] lookups that failed","yours":"[{id,name,kind:iphone|ipad|apple-tv|quest|xbox,model,code,os,reach:usb|network|asleep|locked|untrusted|away,holds:{game,commit?,at?,current?}|null,never,state:idle|on-its-way|failed|running|paused,target,joins:{state:looking|away|background|refused,trouble:{what,todo,said}|null}|null}]","looks":"boolean: they are being looked for","runs":"{id:{plays,steps:[{stage:check|build|install|content|start|connect,state:waits|now|done|failed,share,seconds,last_seconds,now}],left_seconds,stopping,trouble:{what,todo,said}|null}}","live":"{id:{plays,follows:{names,now,share}|null (what is still sent while it plays, for its next start),seconds,paused,edits,picture:none|waits|stills|live,picture_off,pictures_a_second,size,frame_ms,memory_mb,memory_most_mb,steps_off,debugger_off,log:{first,count}}}","not_found":"[{kind,what,todo}] kinds that can't be looked for"}"#,
                r#"{}"#,
            ),
            def(
                m::DEVICE_SIGNING,
                "The Android debug key this Mac signs Quest APKs with, `~/.android/debug.keystore`. A headset keeps an app's data only for updates signed with the key that installed it, so a machine that updates an app another machine installed needs that machine's key first. `status` says whether the key is a usable debug key and gives the SHA-256 of its certificate, the digest `apksigner verify --print-certs` prints for an APK. `export` (copy this Mac's key to a file in a private folder) and `import` (make a keystore file this Mac's key) are checked and put to the owner as a `device_key` review item: nothing moves until the owner accepts it in History, `review.wait {id}` reads the verdict, and no key material is ever returned",
                r#"{"op":"status|export|import","path?":"for export or import: the keystore file's absolute path"}"#,
                r#"{"op":"status|export|import","path":"the keystore file's path","state?":"for status: missing|present|unusable; for export or import: pending","fingerprint":"lowercase hex SHA-256 of the certificate|null","from":"YYYY-MM-DD|null","until":"YYYY-MM-DD|null","why?":"for status: what is wrong with an unusable file|null","review?":"for export or import: the review item's id","item?":"for export or import: the review item","next?":"for export or import: what to tell the owner","done?":"true when an import finds the file is this Mac's key already"}"#,
                r#"{"op":"status"}"#,
            ),
            def(
                m::JOB_LIST,
                "The Run job forms, the jobs in this ick session (oldest first), and everything running now as the footer's activity element and the Output pane show it (docs/apps/studio/activity.md): a level opening, the disc read, the tag library build, running jobs with their bake or install progress, imports, a device build, a window capture, AI jobs",
                "{}",
                r#"{"catalog":"[{key,label,params}]","jobs":"[{id,key,label,state,started_at,log_path,last_seq,reason?}] (reason: why a failed job failed, one line)","activity":"[{key,name,step,share,done,total,text,job}] (share 0..1 or null: no fraction, an indeterminate bar; done/total for counted or stepped work; text the footer's 42% or 3 of 41 maps; job the jobs id or null)"}"#,
                "{}",
            ),
            def(
                m::JOB_START,
                "Start a catalogue job with the named fields of its form",
                r#"{"key":"string","params?":"object of form fields"}"#,
                r#"{"id":"integer"}"#,
                r#"{"key":"h2-help"}"#,
            ),
            def(
                m::JOB_STOP,
                "Request cancellation of a job by id",
                r#"{"id":"integer"}"#,
                r#"{"id":"integer"}"#,
                r#"{"id":1}"#,
            ),
            def(
                m::JOB_LOG,
                "Retained output after the supplied sequence number, oldest first",
                r#"{"id":"integer","after?":"integer"}"#,
                r#"{"first":"integer","next":"integer","lines":"[{seq,at,stream,text}]"}"#,
                r#"{"id":1,"after":0}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if !matches!(
            method,
            m::DEVICE_BUILD | m::DEVICES_LIST | m::DEVICE_SIGNING | m::JOB_LIST | m::JOB_START
                | m::JOB_STOP | m::JOB_LOG
        ) {
            return None;
        }
        Some(call(app, method, &P(params)))
    }
}

fn call(app: &mut App, method: &str, p: &P<'_>) -> Reply {
    if matches!(method, m::JOB_LIST | m::JOB_LOG) {
        app.poll_jobs();
    }
    match method {
        m::DEVICE_BUILD => device(app, p),
        m::DEVICES_LIST => devices(app, p),
        m::DEVICE_SIGNING => android_signing(app, p),
        m::JOB_LIST => Ok(json!({"catalog": catalog_json(), "jobs": app.jobs.list(), "activity": app.activity_json()})),
        m::JOB_START => {
            let key = p.str("key")?;
            let empty = json!({});
            let fields = p.0.get("params").unwrap_or(&empty);
            if !fields.is_object() {
                return Err(err(
                    code::INVALID_PARAMS,
                    "params must be an object of form fields",
                ));
            }
            let id = app
                .start_job(key, fields)
                .map_err(|e| err(code::REFUSED, e))?;
            Ok(json!({"id": id}))
        }
        m::JOB_STOP => {
            let id = p.u64("id")?;
            app.jobs.stop(id).map_err(|e| err(code::REFUSED, e))?;
            Ok(json!({"id": id}))
        }
        m::JOB_LOG => app
            .jobs
            .log(p.u64("id")?, p.opt_u64("after")?.unwrap_or(0))
            .map_err(|e| err(code::REFUSED, e)),
        _ => unreachable!(),
    }
}

fn devices(app: &mut App, p: &P<'_>) -> Reply {
    use std::time::Duration;
    let refresh = p.bool("refresh")?;
    let wait = p.bool("wait")?;
    let scan = &mut app.device_build.scan;
    scan.poll();
    if refresh || (scan.found.is_none() && !scan.scanning()) {
        crate::device_discovery::refresh(app);
    }
    if wait {
        app.device_build.scan.wait(Duration::from_secs(25));
    }
    let scan = &app.device_build.scan;
    let mut reply = scan
        .found
        .as_ref()
        .map_or_else(|| json!({"devices": [], "content": [], "apple_listed": false, "notes": []}), |f| f.json());
    reply["scanning"] = json!(scan.scanning());
    if let (Some(reply), Value::Object(yours)) = (reply.as_object_mut(), super::devices::board(app)) {
        reply.extend(yours);
    }
    Ok(reply)
}

/// The Android debug key on this Mac. An export or an import is checked
/// and put to the owner: only History's Accept moves the key.
fn android_signing(app: &mut App, p: &P<'_>) -> Reply {
    use crate::app::review::{Kind, Target};
    use crate::device_build::android_key::{self, Ask, KeyOp, State};
    let op = match p.str("op")? {
        "status" => None,
        "export" => Some(KeyOp::Export),
        "import" => Some(KeyOp::Import),
        _ => return Err(invalid("op must be status, export or import")),
    };
    if let Some(fields) = p.0.as_object() {
        let allowed: &[&str] = match op.is_some() {
            true => &["op", "path"],
            false => &["op"],
        };
        if let Some(field) = fields.keys().find(|k| !allowed.contains(&k.as_str())) {
            return Err(invalid(format!(
                "Signing {} does not take {field}.",
                p.str("op")?
            )));
        }
    }
    let Some(op) = op else {
        return Ok(android_key_status());
    };
    let path = p
        .opt_str("path")?
        .filter(|path| !path.trim().is_empty())
        .ok_or_else(|| {
            invalid(format!(
                "A key {} takes path: the keystore file's absolute path.",
                op.name()
            ))
        })?
        .to_owned();
    if path.chars().any(char::is_control) {
        return Err(invalid("path must fit on one line."));
    }
    if !std::path::Path::new(&path).is_absolute() {
        return Err(invalid("path must be absolute."));
    }
    let asked = android_key::ask(op, std::path::Path::new(&path)).map_err(key_refused)?;
    let certificate = match asked {
        Ask::AlreadyThere(certificate) => {
            return Ok(json!({
                "op": "import",
                "done": true,
                "path": path,
                "fingerprint": certificate.fingerprint,
                "message": words::fixed("That is already this Mac's debug key."),
            }));
        }
        Ask::Export(certificate) | Ask::Import(certificate) => certificate,
    };
    let note = match op {
        KeyOp::Export => format!(
            "Accept copies {}'s Android debug key ({}) to {}. Move that file to the other \
             machine and import it there.",
            words::this_computer(),
            certificate.groups(),
            path
        ),
        KeyOp::Import => {
            let here = match android_key::key().state {
                State::Missing => words::fixed("This Mac has no debug key yet."),
                State::Unusable(_) => "The file that is there now is kept beside it as a backup.",
                State::Present(_) => {
                    words::fixed(
                        "The key this Mac has is kept beside it as a backup; other Android debug \
                         apps it signed need installing again.",
                    )
                }
            };
            format!(
                "Accept makes the keystore at {} {}'s Android debug key ({}), so Quest \
                 APKs built here update an app it installed. {here}",
                path,
                words::this_computer(),
                certificate.groups()
            )
        }
    };
    let target = Target::DeviceKey {
        op,
        path: path.clone(),
        fingerprint: certificate.fingerprint.clone(),
    };
    let id = app
        .review_add(Kind::DeviceKey, op.title(), &note, Some(target), None)
        .map_err(super::review::refused)?;
    Ok(json!({
        "op": op.name(),
        "review": id,
        "state": "pending",
        "path": path,
        "fingerprint": certificate.fingerprint,
        "from": certificate.from,
        "until": certificate.until,
        "item": app.review_json(app.reviews.get(id).expect("just added")),
        "next": format!(
            "Nothing moves until the owner accepts review {id} in History. \
             review.wait reads the verdict, then device.signing status shows the key."
        ),
    }))
}

/// The key as `device.signing {op: status}` answers it.
fn android_key_status() -> Value {
    use crate::device_build::android_key::{self, State};
    let key = android_key::key();
    let mut reply = json!({
        "op": "status",
        "path": key.path,
        "state": match key.state {
            State::Missing => "missing",
            State::Present(_) => "present",
            State::Unusable(_) => "unusable",
        },
    });
    match key.state {
        State::Present(certificate) => {
            reply["fingerprint"] = json!(certificate.fingerprint);
            reply["from"] = json!(certificate.from);
            reply["until"] = json!(certificate.until);
            reply["why"] = Value::Null;
        }
        State::Unusable(why) => reply["why"] = json!(why),
        State::Missing => reply["why"] = Value::Null,
    }
    reply
}

/// A call's own mistake.
fn invalid(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, why)
}

/// A key file that cannot be used: a path that is not absolute is the
/// caller's to fix, a file that will not write is a failure, the rest is
/// refused.
fn key_refused(why: crate::device_build::android_key::Refusal) -> agent_proto::RpcError {
    use crate::device_build::android_key::Refusal;
    match why {
        Refusal::Relative => err(code::INVALID_PARAMS, why.words()),
        Refusal::Io(text) => err(code::FAILED, text),
        _ => err(code::REFUSED, why.words()),
    }
}

fn device(app: &mut App, p: &P<'_>) -> Reply {
    use crate::device_build::{Action, ContentMode, Options, State, Target, checkout, data_refusal};
    use crate::device_discovery::{Destination, custom_picks, destination};
    let invalid = |why| err(code::INVALID_PARAMS, why);
    let refused = |why| err(code::REFUSED, why);
    let job = &mut app.device_build;
    let op = p.str("op")?;
    let allowed: &[&str] = match op {
        "preview" | "start" => &[
            "op", "target", "action", "device", "iso", "mappack", "halo1", "halo3", "team",
            "external", "screen", "carry", "custom", "installed",
        ],
        "open" => &["op", "target"],
        "cancel" => &["op", "id"],
        _ => &["op"],
    };
    if let Some(fields) = p.0.as_object() {
        if let Some(field) = fields.keys().find(|k| !allowed.contains(&k.as_str())) {
            return Err(err(
                code::INVALID_PARAMS,
                format!("Device {op} does not take {field}."),
            ));
        }
    }
    job.poll();
    match op {
        "open" | "preview" | "start" => {
            let target = match p.str("target")? {
                "ios" => Target::Ios,
                "tvos" => Target::Tvos,
                "quest" => Target::Quest,
                "quest-viewer" => Target::QuestViewer,
                "xbox" => Target::Xbox,
                _ => {
                    return Err(invalid(
                        "target must be ios, tvos, quest, quest-viewer or xbox",
                    ));
                }
            };
            if op == "open" {
                job.open_target = Some(target);
                return Ok(json!({"opened":target.name()}));
            }
            let action = match p.str("action")? {
                "setup" => Action::Setup,
                "build" => Action::Build,
                "install" => Action::Install,
                "run" => Action::Run,
                "debug" => Action::Debug,
                "data" => Action::Data,
                "reload" => Action::Reload,
                _ => {
                    return Err(invalid(
                        "action must be setup, build, install, run, debug, data or reload",
                    ));
                }
            };
            if matches!(action, Action::Build | Action::Setup) && p.has("device") {
                return Err(invalid("Build and setup do not take a device."));
            }
            if action != Action::Reload && p.has("screen") {
                return Err(invalid("Only reload takes a screen."));
            }
            let extras = p.has("mappack") || p.has("halo1") || p.has("halo3");
            if !target.takes_iso(action) && (p.has("iso") || extras) {
                return Err(invalid("This recipe does not take disc image paths."));
            }
            if (p.has("external") || p.has("team"))
                && !(target.apple() && matches!(action, Action::Build | Action::Install))
            {
                return Err(invalid(
                    "Only an Apple build or install takes external or team.",
                ));
            }
            let external = p.bool("external")?;
            if extras && external {
                return Err(invalid(
                    "Use Apple data transfer for extra discs with an external build.",
                ));
            }
            let installed = match p.opt_str("installed")? {
                None => None,
                Some("bundled") => Some(ContentMode::Bundled),
                Some("external") => Some(ContentMode::External),
                Some(_) => return Err(invalid("installed must be bundled or external")),
            };
            if installed.is_some() && !(target.apple() && action == Action::Data) {
                return Err(invalid("Only Apple data takes installed."));
            }
            let custom: Vec<String> = match p.get("custom") {
                None => Vec::new(),
                Some(v) => v
                    .as_array()
                    .and_then(|a| a.iter().map(|s| s.as_str().map(str::to_owned)).collect())
                    .ok_or_else(|| invalid("custom must be a list of custom map names"))?,
            };
            if !custom.is_empty() && !target.takes_iso(action) {
                return Err(invalid("This recipe does not take custom maps."));
            }
            if !custom.is_empty() && external {
                return Err(invalid(
                    "A Separate ISO build carries no custom maps. Use Bundled, or Data after installing.",
                ));
            }
            let mut opts = Options {
                target,
                device: p.opt_str("device")?.unwrap_or_default().into(),
                iso: p.opt_str("iso")?.unwrap_or_default().into(),
                mappack: p.opt_str("mappack")?.unwrap_or_default().into(),
                halo1: p.opt_str("halo1")?.unwrap_or_default().into(),
                halo3: p.opt_str("halo3")?.unwrap_or_default().into(),
                custom: Vec::new(),
                custom_data: String::new(),
                team: p.opt_str("team")?.unwrap_or_default().into(),
                // Only a local user can choose where private keys are created.
                signing_dir: String::new(),
                external,
                screen: p.opt_str("screen")?.unwrap_or_default().into(),
            };
            // The last devices.list look: a blank Apple destination takes the one
            // available device by UDID, and a stale pick is refused with why.
            let found = job.scan.found.as_ref();
            if !matches!(action, Action::Build | Action::Setup)
                && let Destination::Device(id) =
                    destination(found, target, &opts.device).map_err(refused)?
            {
                opts.device = id;
            }
            // Custom maps go by name, each checked against the last look: one
            // it no longer lists is missing, a stale one is refused with why.
            if let Some(data) = custom_picks(found, &custom).map_err(refused)? {
                opts.custom = custom;
                opts.custom_data = data.display().to_string();
            }
            if p.bool("carry")? {
                let found = found.ok_or_else(|| {
                    err(code::REFUSED, "Call devices.list first to find imported levels.")
                })?;
                opts.carry(action, &found.carries())
                    .map_err(|e| err(code::INVALID_PARAMS, e))?;
            }
            let command = opts
                .preview(action)
                .map_err(|e| err(code::INVALID_PARAMS, e))?;
            if op == "preview" {
                return Ok(json!({"command":command, "checkout":checkout().map_err(refused)?}));
            }
            if action == Action::Setup {
                return Err(err(
                    code::REFUSED,
                    "Start setup locally from Device builds or the terminal.",
                ));
            }
            // Only the local UI may choose where to send Device Portal
            // credentials. An agent must use this Studio process's console.
            if target == Target::Xbox
                && action != Action::Build
                && !configured_console(&opts.device, std::env::var("H2_XBOX").ok().as_deref())
            {
                return Err(err(
                    code::REFUSED,
                    "Use the Xbox address configured by H2_XBOX when starting ick.",
                ));
            }
            // Data stages files only an external build reads: the mode is
            // what this Studio installed on the device, else the caller's
            // `installed`, and a Bundled or unknown app is refused.
            if target.apple() && action == Action::Data {
                let mode = job.installed_mode(target, &opts.device).or(installed);
                if let Some(why) = data_refusal(target, mode) {
                    return Err(refused(why));
                }
            }
            if action == Action::Reload {
                check_reload(&checkout().map_err(refused)?, opts.screen.trim()).map_err(refused)?;
            }
            job.start(opts, action).map_err(refused)?;
        }
        "status" => {}
        "cancel" => {
            if p.u64("id")? != job.id {
                return Err(err(code::REFUSED, "This device job is no longer current."));
            }
            job.cancel().map_err(refused)?;
        }
        _ => return Err(invalid("op must be open, preview, start, status or cancel")),
    }
    Ok(json!({
        "command": job.command, "id": job.id, "state": job.state.name(),
        "action": job.action.map(Action::name), "target": job.action.map(|_| job.target.name()),
        "elapsed_s": job.elapsed_s(), "log": job.log,
        // A finished Apple data job staged files in the app's Incoming
        // folder; the app accepts them when it next opens.
        "outcome": (job.state == State::Succeeded && job.action == Some(Action::Data) && job.target.apple())
            .then_some("staged"),
    }))
}

/// An API caller can only send checked screen documents in this checkout.
/// The window can use an explicit local file selection.
fn check_reload(root: &std::path::Path, screen: &str) -> Result<(), String> {
    use crate::app::ui_screens::edit::ours::{SCREENS_DIR, file_of};
    use boot::ui_kit::data::{self, ScreenDoc};
    use std::io::Read;
    const MAX_BYTES: usize = 1024 * 1024;
    let name = crate::device_build::screen_name(screen)?;
    let path = root.join(screen);
    if path != file_of(root, name) {
        return Err(format!("Choose a screen directly in {SCREENS_DIR}."));
    }
    let io_error = |e| format!("Reading {screen}: {e}");
    let root = root.canonicalize().map_err(io_error)?;
    if path.canonicalize().map_err(io_error)? != file_of(&root, name)
        || !path.symlink_metadata().map_err(io_error)?.is_file()
    {
        return Err(format!(
            "Use a regular file in {SCREENS_DIR} without links."
        ));
    }
    // Include the line containing the screen name in the transfer limit.
    let mut yaml = String::new();
    std::fs::File::open(path)
        .map_err(io_error)?
        .take((MAX_BYTES - name.len()) as u64)
        .read_to_string(&mut yaml)
        .map_err(io_error)?;
    if yaml.len() + name.len() + 1 > MAX_BYTES {
        return Err("The screen and its name exceed 1 MiB.".into());
    }
    // Validate against the same checkout as the recipe, even if Studio was
    // installed elsewhere or couldn't load its own UI package at launch.
    let source = std::fs::read_to_string(root.join(data::design_path()))
        .map_err(|e| format!("Reading the UI design: {e}"))?;
    let design = data::DesignDoc::parse(&source).map_err(|e| e.to_string())?;
    ScreenDoc::parse(name, &yaml, &design)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(unix)]
#[test]
fn device_build_reload_checks_content_paths_and_wire_size() {
    use std::{fs, os::unix::fs::symlink};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let relative = "content/ui/screens/kit.example.yaml";
    let screen = root.join(relative);
    fs::create_dir_all(screen.parent().unwrap()).unwrap();
    fs::write(
        root.join("content/ui/design.yaml"),
        include_str!("../../../../../content/ui/design.yaml"),
    )
    .unwrap();
    let outside = root.join("kit.example.yaml");
    let valid = include_str!("../../../../../content/ui/screens/kit.example.yaml");
    fs::write(&outside, valid).unwrap();
    symlink(&outside, &screen).unwrap();
    assert!(check_reload(root, relative).is_err());
    fs::remove_file(&screen).unwrap();
    fs::write(&screen, "screen: wrong").unwrap();
    assert!(check_reload(root, relative).is_err());
    let mut limit = String::from(valid);
    limit.push_str("\n#");
    limit.push_str(&"x".repeat(1024 * 1024 - "kit.example\n".len() - limit.len()));
    fs::write(&screen, &limit).unwrap();
    check_reload(root, relative).unwrap();
    check_reload(root, screen.to_str().unwrap()).unwrap();
    limit.push('x');
    fs::write(&screen, &limit).unwrap();
    assert!(check_reload(root, relative).unwrap_err().contains("1 MiB"));
}

fn configured_console(requested: &str, configured: Option<&str>) -> bool {
    let requested = requested.trim();
    configured.is_some_and(|address| {
        !address.trim().is_empty() && (requested.is_empty() || requested == address)
    })
}

#[test]
fn device_build_allows_only_the_locally_configured_xbox() {
    let console = Some("192.0.2.1");
    assert!(configured_console("", console));
    assert!(configured_console("192.0.2.1", console));
    assert!(!configured_console("192.0.2.10", console));
    assert!(!configured_console("", None));
    assert!(!configured_console("192.0.2.1", None));
    assert!(!configured_console("", Some(" ")));
}
