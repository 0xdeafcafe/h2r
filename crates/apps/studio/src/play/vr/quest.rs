//! An explicit, read-only check of the Quest on this computer's USB port.
//! It neither needs a running game nor touches the stream's reverse route.
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

// One adb shell keeps the package and file answers on the same device. The
// packer publishes the stamp last. No paths or arguments come from the API.
const QUERY: &str = r#"
case "$(getprop ro.product.model)" in
    *Quest*) ;;
    *) echo other-device; exit 0 ;;
esac
pm list packages com.h2recomp.quest || exit 1
files=/sdcard/Android/data/com.h2recomp.quest.game/files
if [ -s "$files/disc/default.xbe" ] && [ -s "$files/disc/maps/mainmenu.map" ] && [ -s "$files/libh2game.so.stamp" ]; then
    echo files=present
else
    echo files=missing
fi
if [ -f "$files/quest-launch.txt" ]; then
    echo "launch=$(head -c 48 "$files/quest-launch.txt" 2>/dev/null)"
fi
"#;

#[derive(Debug, PartialEq)]
pub(crate) struct Apps {
    pub viewer: bool,
    pub game: bool,
    pub files: bool,
    pub launch: Option<(&'static str, u64)>,
}

impl Apps {
    pub fn last_launch(&self) -> String {
        match self.launch {
            Some(("frame", ms)) => format!("First game frame in {:.2} s", ms as f64 / 1000.0),
            Some(("failed", _)) => "Game reported an error".into(),
            Some(("starting", _)) => "Started, no game frame recorded".into(),
            _ => "No report".into(),
        }
    }

    /// Offered for copying only. Studio never runs an install.
    pub fn command(&self) -> Option<&'static str> {
        if !self.game {
            Some("adb -d install -r ship/platform/quest/app/build/native/h2quest-game.apk")
        } else if !self.files {
            Some("ship/platform/quest/push-game.sh")
        } else {
            None
        }
    }

    pub fn next(&self) -> &'static str {
        if !self.game {
            "Install h2quest-game.apk from ship/platform/quest/app/build/native."
        } else if !self.files {
            "Close the game and run ship/platform/quest/push-game.sh."
        } else {
            if let Some(("failed", _)) = self.launch {
                "Open H2 Standalone and check the error card. Reinstall the matching APK and game files if they differ."
            } else {
                "Open the standalone game on Quest. Hold Menu to centre the screen."
            }
        }
    }
}

type Answer = Result<Apps, String>;

fn parse(text: &str) -> Answer {
    if text.trim() == "other-device" {
        return Err("The USB device is not a Quest. Connect the headset and check again.".into());
    }
    let has = |line: &str| text.lines().any(|s| s.trim() == line);
    let files = has("files=present");
    // A marker is optional, including on older installations. Read it
    // strictly so a corrupt marker never becomes a claim about a frame.
    let launch = text.lines().find_map(|line| {
        let (state, elapsed) = line.trim().strip_prefix("launch=")?.split_once(' ')?;
        let state = match state {
            "starting" => "starting",
            "frame" => "frame",
            "failed" => "failed",
            _ => return None,
        };
        Some((state, elapsed.parse::<u64>().ok()?))
    });
    if files == has("files=missing")
        || !text.lines().map(str::trim).all(|s| {
            s.is_empty()
                || s.starts_with("package:")
                || s.starts_with("launch=")
                || matches!(s, "files=present" | "files=missing")
        })
    {
        return Err("Could not read the Quest app list. Wake the headset and check again.".into());
    }
    Ok(Apps {
        viewer: has("package:com.h2recomp.quest"),
        game: has("package:com.h2recomp.quest.game"),
        files,
        launch,
    })
}

fn failure(stderr: &str) -> String {
    if stderr.contains("unauthorized") {
        "Allow USB debugging in the headset and check again.".into()
    } else if stderr.contains("offline") {
        "The headset is offline. Wake it and reconnect the cable.".into()
    } else if stderr.contains("more than one") {
        "Connect just one USB device and check again.".into()
    } else if stderr.contains("no device") || stderr.contains("no USB device") {
        "Connect the Quest over USB and enable USB debugging.".into()
    } else {
        format!(
            "Quest check failed. {}",
            stderr.lines().last().unwrap_or("Check the USB cable.")
        )
    }
}

/// A stalled adb server must not leave the editor or its next check waiting.
/// The child writes only the matching package names and a single file marker.
fn check() -> Answer {
    let adb =
        super::find_adb().map_err(|_| "Add Android platform-tools to PATH to check the Quest.")?;
    let mut child = Command::new(adb)
        .args(["-d", "shell", QUERY])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start adb. {e}"))?;
    let (tx, rx) = mpsc::channel();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    std::thread::spawn(move || {
        let _ = tx.send((
            std::io::read_to_string(stdout),
            std::io::read_to_string(stderr),
        ));
    });
    let Ok((out, err)) = rx.recv_timeout(Duration::from_secs(8)) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("USB check timed out. Wake the headset and reconnect the cable.".into());
    };
    let status = child
        .wait()
        .map_err(|e| format!("Could not read adb status. {e}"))?;
    if !status.success() {
        return Err(failure(&err.unwrap_or_default()));
    }
    parse(&out.map_err(|e| format!("Could not read the Quest app list. {e}"))?)
}

#[derive(Default)]
pub(crate) struct Probe {
    pending: Option<Receiver<Answer>>,
    pub result: Option<(Instant, Answer)>,
}

impl Probe {
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn start(&mut self) {
        if self.busy() {
            return;
        }
        self.result = None;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || _ = tx.send(check()));
    }

    pub(super) fn tick(&mut self, now: Instant) {
        if let Some(rx) = &self.pending {
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err("USB check stopped. Check again.".into()),
            };
            self.result = Some((now, result));
            self.pending = None;
        }
    }

    pub(super) fn view(&self) -> Value {
        match &self.result {
            Some((at, Ok(apps))) => json!({
                "state": "checked", "age_s": at.elapsed().as_secs(),
                "last_launch": apps.launch.map(|(state, ms)| json!({"state": state, "elapsed_ms": ms})),
                "viewer": apps.viewer, "standalone": apps.game, "files": apps.files, "next": apps.next(), "command": apps.command(),
            }),
            Some((at, Err(why))) => {
                json!({"state": "failed", "age_s": at.elapsed().as_secs(), "error": why})
            }
            None if self.busy() => json!({"state": "checking"}),
            None => json!({"state": "idle"}),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_packages_and_pack_marker_choose_the_next_step() {
        let none = parse("files=missing\n").unwrap();
        assert!(!none.viewer && !none.game && !none.files);
        let only_viewer = parse("package:com.h2recomp.quest\r\npackage:com.h2recomp.quest.game.dev\r\nfiles=missing\r\n").unwrap();
        assert!(only_viewer.viewer && !only_viewer.game);
        assert!(
            only_viewer
                .command()
                .unwrap()
                .ends_with("/h2quest-game.apk")
        );

        let app = parse("package:com.h2recomp.quest.game\nfiles=missing\n").unwrap();
        assert!(!app.viewer && app.game && !app.files);
        assert_eq!(app.command(), Some("ship/platform/quest/push-game.sh"));
        let complete =
            parse("package:com.h2recomp.quest.game\npackage:com.h2recomp.quest\nfiles=present\n")
                .unwrap();
        assert!(complete.viewer && complete.game && complete.files);
        assert!(complete.command().is_none());
    }

    #[test]
    fn only_a_reported_game_frame_confirms_a_present() {
        let reply = |line| {
            parse(&format!(
                "package:com.h2recomp.quest.game\nfiles=present\nlaunch={line}\n"
            ))
            .unwrap()
        };
        assert_eq!(
            reply("frame 1210").last_launch(),
            "First game frame in 1.21 s"
        );
        assert!(reply("starting 0").last_launch().contains("no game frame"));
        assert!(reply("failed 18").next().contains("error card"));
        for bad in [
            "",
            "frame",
            "frame 1x",
            "frame -1",
            "frame 88 99",
            "unknown 0",
        ] {
            assert_eq!(reply(bad).launch, None);
        }
    }

    #[test]
    fn a_failed_probe_never_claims_an_app_is_missing() {
        for reply in [
            "other-device",
            "",
            "package:com.h2recomp.quest",
            "files=missing\nfiles=present",
            "Error: service missing\nfiles=missing",
        ] {
            assert!(parse(reply).is_err(), "{reply}");
        }
        for (stderr, cue) in [
            ("error: device unauthorized", "Allow USB"),
            ("device offline", "offline"),
            ("error: more than one device", "just one"),
            ("no devices/emulators found", "Connect"),
        ] {
            assert!(failure(stderr).contains(cue));
        }
    }

    #[test]
    fn status_only_reads_the_last_check_and_drops_it_on_a_new_connection() {
        let mut vr = super::super::State::default();
        assert_eq!(vr.view()["quest"]["state"], "idle");
        let (tx, rx) = mpsc::channel();
        vr.quest.pending = Some(rx);
        assert_eq!(vr.view()["quest"]["state"], "checking");
        assert!(!vr.busy(), "the stream stays independent of the USB probe");
        tx.send(parse("package:com.h2recomp.quest.game\nfiles=present"))
            .unwrap();
        vr.quest.tick(Instant::now());
        let answer = &vr.view()["quest"];
        assert_eq!(answer["state"], "checked");
        assert_eq!(answer["viewer"], false);
        assert_eq!(answer["standalone"], true);
        assert_eq!(answer["files"], true);
        assert!(answer["command"].is_null());
        vr.new_session();
        assert_eq!(vr.view()["quest"]["state"], "idle");
    }
}
