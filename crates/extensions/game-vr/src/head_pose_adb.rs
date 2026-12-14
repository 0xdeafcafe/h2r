//! The USB route to a headset (docs/extensions/game/vr-head-look.md,
//! "The headset producer"): with `adb` on the PATH and a headset
//! plugged in with USB debugging on, `adb reverse` maps the pose
//! server's port onto the headset's own loopback, so its browser opens
//! the page as `http://localhost:<port>/` (loopback is a secure
//! context there, and WebXR sessions start). `H2_HEAD_POSE_ADB=1`
//! additionally opens the page on the headset, one intent through the
//! browser app, and forwards the browser's DevTools socket (when its
//! own remote debugging toggle is on) to this machine's 9222, so
//! `chrome://inspect` watches the page live. A headset plugged in while
//! `h2 play` runs gets the same routes, on its serial, and the Quest app
//! started ([`add_routes`], [`launch_app`]; `crate::vr_headset`, "Switching
//! from `h2 play`").
//!
//! Everything here is best effort: no `adb`, no device or no
//! permission is a line in the log and nothing more, and the game runs
//! on whatever way the page was opened by hand.

#[cfg(test)]
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use timeline::host_clock::Instant;

/// `/eyes` streams being served now (see [`EyesGuard`]).
static EYES_OPEN: AtomicUsize = AtomicUsize::new(0);

/// Held by `serve_eyes` for the life of one stream: the route keeper
/// counts the streams to know when the headset has no way in.
pub struct EyesGuard;

impl Default for EyesGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl EyesGuard {
    pub fn new() -> Self {
        EYES_OPEN.fetch_add(1, Ordering::SeqCst);
        EyesGuard
    }
}

impl Drop for EyesGuard {
    fn drop(&mut self) {
        EYES_OPEN.fetch_sub(1, Ordering::SeqCst);
    }
}

/// How long the stream has had no client before the route is checked,
/// and the least time between two checks.
const ROUTE_IDLE: Duration = Duration::from_secs(2);
const ROUTE_EVERY: Duration = Duration::from_secs(2);

/// Whether the keeper should ask adb about the reverse mapping now:
/// the stream has had no client for [`ROUTE_IDLE`] (`idle_since` is
/// `None` while a client is connected) and the last check was at least
/// [`ROUTE_EVERY`] ago.
pub fn should_reassert(
    now: Instant,
    idle_since: Option<Instant>,
    last_check: Option<Instant>,
) -> bool {
    idle_since.is_some_and(|since| now.saturating_duration_since(since) >= ROUTE_IDLE)
        && last_check.is_none_or(|last| now.saturating_duration_since(last) >= ROUTE_EVERY)
}

/// The port the Quest app connects to on the headset's own loopback
/// (`H2QUEST_PORT` in ship/platform/quest/app/src/main/cpp/stream.c).
pub const APP_PORT: u16 = 8771;

/// The reverse mappings (headset port, this machine's port) the route
/// keeper holds for a pose server on `port`: the browser's own port, and
/// the Quest app's [`APP_PORT`] onto the server when the two differ.
pub fn routes(port: u16) -> Vec<(u16, u16)> {
    let mut routes = vec![(port, port)];
    if port != APP_PORT {
        routes.push((APP_PORT, port));
    }
    routes
}

/// Whether `adb reverse --list` output names the mapping from the
/// headset's `device` port to this machine's `host` port.
pub fn reverse_listed(list: &str, device: u16, host: u16) -> bool {
    let (device, host) = (format!("tcp:{device}"), format!("tcp:{host}"));
    list.lines().any(|line| {
        let mut parts = line.split_whitespace().rev();
        parts.next() == Some(host.as_str()) && parts.next() == Some(device.as_str())
    })
}

/// The route keeper's `adb` arguments for each of `port`'s [`routes`] that
/// `list` (`adb reverse --list`) no longer names, on `serial`'s headset
/// when one is known.
pub fn restore_commands(serial: Option<&str>, port: u16, list: &str) -> Vec<Vec<String>> {
    routes(port)
        .into_iter()
        .filter(|&(device, host)| !reverse_listed(list, device, host))
        .map(|(device, host)| {
            adb_args(serial, &["reverse", &format!("tcp:{device}"), &format!("tcp:{host}")])
        })
        .collect()
}

/// Keeps the reverse mapping in place for the life of the process:
/// adbd drops it when the USB link resets or the headset sleeps, and the
/// app is left with no route to the stream. It asks `serial`'s headset when
/// one is known (a switch from `h2 play`), so a second device on adb does
/// not make `adb reverse` refuse; else adb's one device. One keeper a port
/// and serial, however often the routes are added.
fn keep_route(serial: Option<&str>, port: u16) {
    static KEPT: std::sync::Mutex<Vec<(u16, Option<String>)>> = std::sync::Mutex::new(Vec::new());
    let serial = serial.map(str::to_owned);
    {
        let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        let key = (port, serial.clone());
        if kept.contains(&key) {
            return;
        }
        kept.push(key);
    }
    let spawned = std::thread::Builder::new()
        .name("head-pose-adb-route".to_owned())
        .spawn(move || {
            let mut idle_since = None;
            let mut last_check = None;
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let now = Instant::now();
                if EYES_OPEN.load(Ordering::SeqCst) > 0 {
                    idle_since = None;
                    continue;
                }
                let since = *idle_since.get_or_insert(now);
                if !should_reassert(now, Some(since), last_check) {
                    continue;
                }
                last_check = Some(now);
                let listed = game_core::vr_headset::adb_command()
                    .args(adb_args(serial.as_deref(), &["reverse", "--list"]))
                    .stderr(std::process::Stdio::null())
                    .output()
                    .ok()
                    .filter(|out| out.status.success())
                    .map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
                // No adb or no device: nothing to restore, try again later.
                let Some(list) = listed else { continue };
                for args in restore_commands(serial.as_deref(), port, &list) {
                    let restored = game_core::vr_headset::adb_command()
                        .args(&args)
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status()
                        .is_ok_and(|status| status.success());
                    if restored {
                        eprintln!("head pose: adb {} was gone; restored", args.join(" "));
                    }
                }
            }
        });
    if spawned.is_err() {
        eprintln!("head pose: no adb route thread");
    }
}

/// The port the browser's DevTools socket lands on, on this machine.
const DEVTOOLS_PORT: u16 = 9222;

/// The Quest player app's activity (ship/platform/quest: package
/// `com.h2recomp.quest`, one `NativeActivity`), as `am start -n` names it.
pub const APP_ACTIVITY: &str = "com.h2recomp.quest/android.app.NativeActivity";

/// The Quest player app's package.
const APP_PACKAGE: &str = "com.h2recomp.quest";

/// The arguments of `adb [-s serial] <args>`: the one device `serial`
/// names, or adb's one device.
pub fn adb_args(serial: Option<&str>, args: &[&str]) -> Vec<String> {
    serial
        .into_iter()
        .flat_map(|s| ["-s", s])
        .chain(args.iter().copied())
        .map(str::to_owned)
        .collect()
}

/// `adb [-s serial] <args>`, quiet: whether it ran and succeeded.
fn adb(serial: Option<&str>, args: &[&str]) -> bool {
    game_core::vr_headset::adb_command()
        .args(adb_args(serial, args))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// The reverse mappings for a pose server on `port` ([`routes`]: the
/// server's port, and the Quest app's [`APP_PORT`] onto it), on `serial`'s
/// headset or adb's one device, then kept by a background thread. False
/// when the first failed (no adb, no device, or no USB debugging).
pub fn add_routes(serial: Option<&str>, port: u16) -> bool {
    for (n, (device, host)) in routes(port).into_iter().enumerate() {
        if !adb(serial, &["reverse", &format!("tcp:{device}"), &format!("tcp:{host}")]) {
            if n == 0 {
                eprintln!("head pose: no adb route (no adb, no device, or no USB debugging)");
                return false;
            }
            eprintln!("head pose: adb reverse tcp:{device} tcp:{host} failed");
        } else {
            eprintln!("head pose: the headset's localhost:{device} is this server");
        }
    }
    keep_route(serial, port);
    true
}

/// Whether the Quest app's process runs on `serial` (`pidof` prints its
/// pid; nothing, or a failure, means it does not).
fn app_running(serial: &str) -> bool {
    game_core::vr_headset::adb_command()
        .args(["-s", serial, "shell", "pidof", APP_PACKAGE])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .is_ok_and(|out| out.status.success() && !out.stdout.iter().all(u8::is_ascii_whitespace))
}

/// Starts the Quest player app ([`APP_ACTIVITY`]) on `serial`'s headset.
/// `am start` prints its errors and may still exit 0, so its output is
/// read too.
pub fn launch_app(serial: &str) -> Result<(), String> {
    // The app is open already (it knocked): it reconnects to the service on
    // its own, and `am start` would only bring it to the front again.
    if app_running(serial) {
        return Ok(());
    }
    let out = game_core::vr_headset::adb_command()
        .args(["-s", serial, "shell", "am", "start", "-n", APP_ACTIVITY])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("running adb: {e}"))?;
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if !out.status.success() {
        return Err(format!("am start failed: {}", said.trim()));
    }
    match said.lines().find(|l| l.trim_start().starts_with("Error")) {
        Some(error) => Err(format!("am start: {} (is the Quest app installed? ship/platform/quest/build.sh)", error.trim())),
        None => Ok(()),
    }
}

/// Tries the USB route for `port` when `H2_HEAD_POSE_ADB` asks for it:
/// the reverse mapping (then kept by a background thread), the DevTools
/// forward and the browser intent, the last two at boot only.
pub fn offer(port: u16) {
    if std::env::var_os("H2_HEAD_POSE_ADB").is_none() {
        // The reverse mapping alone is worth trying: a headset plugged
        // in later in the run finds the route already in place only if
        // a device was there at boot, so keep it simple and try both
        // together.
        return;
    }
    if !add_routes(None, port) {
        return;
    }
    let quiet = |args: &[&str]| adb(None, args);
    offer_devtools(&quiet);
    if !quiet(&[
        "shell",
        "am",
        "start",
        "-a",
        "android.intent.action.VIEW",
        "-d",
        &format!("http://localhost:{port}/"),
    ]) {
        eprintln!("head pose: the headset's browser did not open");
    }
}

/// Forwards the browser's DevTools socket to this machine and probes
/// it once the browser has had a moment to come up: the forward stands
/// either way (the socket appears when the browser's remote debugging
/// is turned on), the probe's one line says whether it answers.
fn offer_devtools(quiet: &dyn Fn(&[&str]) -> bool) {
    if !quiet(&[
        "forward",
        &format!("tcp:{DEVTOOLS_PORT}"),
        "localabstract:com.oculus.browser_devtools_remote",
    ]) {
        return;
    }
    let probe = std::thread::Builder::new()
        .name("head-pose-devtools".to_owned())
        .spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let answered = std::net::TcpStream::connect_timeout(
                &std::net::SocketAddr::from(([127, 0, 0, 1], DEVTOOLS_PORT)),
                std::time::Duration::from_secs(1),
            )
            .and_then(|mut stream| {
                use std::io::{Read, Write};
                stream.write_all(b"GET /json/version HTTP/1.0\r\n\r\n")?;
                let mut head = [0u8; 12];
                let n = stream.read(&mut head)?;
                Ok(head[..n].starts_with(b"HTTP/1."))
            })
            .unwrap_or(false);
            if answered {
                eprintln!(
                    "head pose: devtools on http://localhost:{DEVTOOLS_PORT}/ (chrome://inspect)"
                );
            } else {
                eprintln!(
                    "head pose: devtools not answering (the browser's remote debugging is off)"
                );
            }
        });
    if probe.is_err() {
        eprintln!("head pose: no devtools probe thread");
    }
}

/// A free loopback port, for the tests' own listener.
#[cfg(test)]
pub fn test_port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without `H2_HEAD_POSE_ADB` nothing runs: no adb spawn at all
    /// (a machine with adb and a device must not see the game boot as
    /// a reason to touch either).
    #[test]
    fn the_route_is_checked_only_after_two_idle_seconds_and_two_between_checks() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        // A client is connected: never.
        assert!(!should_reassert(at(10), None, None));
        // Idle for under 2 s: not yet.
        assert!(!should_reassert(at(1), Some(t0), None));
        // Idle for 2 s, never checked: yes.
        assert!(should_reassert(at(2), Some(t0), None));
        // Checked 1 s ago: wait.
        assert!(!should_reassert(at(5), Some(t0), Some(at(4))));
        // Checked 2 s ago: yes.
        assert!(should_reassert(at(6), Some(t0), Some(at(4))));
    }

    #[test]
    fn the_listing_names_the_mapping_or_does_not() {
        assert!(reverse_listed("host-19 tcp:8771 tcp:8771\n", 8771, 8771));
        assert!(reverse_listed("UsbFfs tcp:8771 tcp:8765\n", 8771, 8765));
        assert!(!reverse_listed("UsbFfs tcp:8771 tcp:8765\n", 8771, 8771));
        assert!(!reverse_listed("", 8771, 8771));
        assert!(!reverse_listed("UsbFfs tcp:8772 tcp:8772\n", 8771, 8771));
    }

    #[test]
    fn the_app_port_is_routed_onto_the_server() {
        assert_eq!(routes(8765), vec![(8765, 8765), (8771, 8765)]);
        assert_eq!(routes(8771), vec![(8771, 8771)]);
    }

    /// The route keeper restores only the routes the listing lacks, with
    /// `-s <serial>` when the headset is known and without it otherwise.
    #[test]
    fn the_route_keeper_names_the_headset_when_it_is_known() {
        let v = |s: &[&str]| s.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert_eq!(
            restore_commands(Some("2G0YC1"), 8765, "UsbFfs tcp:8765 tcp:8765\n"),
            vec![v(&["-s", "2G0YC1", "reverse", "tcp:8771", "tcp:8765"])]
        );
        assert_eq!(
            restore_commands(None, 8771, ""),
            vec![v(&["reverse", "tcp:8771", "tcp:8771"])]
        );
        assert!(restore_commands(Some("2G0YC1"), 8771, "host-19 tcp:8771 tcp:8771\n").is_empty());
        assert_eq!(
            adb_args(Some("2G0YC1"), &["reverse", "--list"]),
            v(&["-s", "2G0YC1", "reverse", "--list"])
        );
        assert_eq!(adb_args(None, &["reverse", "--list"]), v(&["reverse", "--list"]));
    }

    #[test]
    fn without_the_switch_nothing_is_asked_of_adb() {
        // The switch is unset in tests; offer must return before any
        // Command is built. There is nothing to observe but the quick
        // return, so the test is that it does not hang or panic.
        offer(test_port());
    }
}
