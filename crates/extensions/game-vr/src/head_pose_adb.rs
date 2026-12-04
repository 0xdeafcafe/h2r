//! The USB route to a headset (docs/extensions/game/vr-head-look.md,
//! "The headset producer"): with `adb` on the PATH and a headset
//! plugged in with USB debugging on, `adb reverse` maps the pose
//! server's port onto the headset's own loopback, so its browser opens
//! the page as `http://localhost:<port>/` (loopback is a secure
//! context there, and WebXR sessions start). `H2_HEAD_POSE_ADB=1`
//! additionally opens the page on the headset, one intent through the
//! browser app, and forwards the browser's DevTools socket (when its
//! own remote debugging toggle is on) to this machine's 9222, so
//! `chrome://inspect` watches the page live.
//!
//! Everything here is best effort: no `adb`, no device or no
//! permission is a line in the log and nothing more, and the game runs
//! on whatever way the page was opened by hand.

use std::net::TcpListener;
use std::process::Command;

/// The port the browser's DevTools socket lands on, on this machine.
const DEVTOOLS_PORT: u16 = 9222;

/// Tries the USB route for `port`: the reverse mapping at every boot
/// that finds a device, and the browser intent when
/// `H2_HEAD_POSE_ADB` asks for it.
pub fn offer(port: u16) {
    if std::env::var_os("H2_HEAD_POSE_ADB").is_none() {
        // The reverse mapping alone is worth trying: a headset plugged
        // in later in the run finds the route already in place only if
        // a device was there at boot, so keep it simple and try both
        // together.
        return;
    }
    let quiet = |args: &[&str]| {
        Command::new("adb")
            .args(args)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    };
    if !quiet(&["reverse", &format!("tcp:{port}"), &format!("tcp:{port}")]) {
        eprintln!("head pose: no adb route (no adb, no device, or no USB debugging)");
        return;
    }
    eprintln!("head pose: the headset's localhost:{port} is this server");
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
                stream.read(&mut head)?;
                Ok(head.starts_with(b"HTTP/1."))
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
pub(crate) fn test_port() -> u16 {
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
    fn without_the_switch_nothing_is_asked_of_adb() {
        // The switch is unset in tests; offer must return before any
        // Command is built. There is nothing to observe but the quick
        // return, so the test is that it does not hang or panic.
        offer(test_port());
    }
}
