//! What plays the rounds for real: an `h2 sim batch` child with no window,
//! at the lowest priority, in a process group of its own so that stopping it
//! stops every game it started.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use super::{Batch, Rounds};
use crate::App;

/// Everything else on the machine goes before a round.
const NICE_BIN: &str = "/usr/bin/nice";
const NICE: &str = "19";
/// What the batch prints, in the try's folder.
const LOG: &str = "rounds.log";

pub(super) struct SimRounds {
    h2: PathBuf,
    disc: PathBuf,
    data: PathBuf,
    child: Option<(Child, PathBuf)>,
}

impl SimRounds {
    pub(super) fn open(app: &App) -> Result<SimRounds, String> {
        let h2 = crate::play::launch::find_h2(None).ok_or("no h2 was found to play the rounds with")?;
        let disc = app.play_disc().ok_or("open Halo 2's disc first: the rounds are played from it")?;
        Ok(SimRounds { h2, disc, data: app.data_root(), child: None })
    }
}

impl Rounds for SimRounds {
    fn start(&mut self, dir: &Path, parallel: u32) -> Result<(), String> {
        self.stop();
        let log = dir.join(LOG);
        let out = std::fs::File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        let mut cmd = if Path::new(NICE_BIN).is_file() {
            let mut nice = Command::new(NICE_BIN);
            nice.args(["-n", NICE]).arg(&self.h2);
            nice
        } else {
            Command::new(&self.h2)
        };
        cmd.args(["sim", "batch"]).arg(dir.join("batch.json"));
        cmd.arg("--disc").arg(&self.disc).arg("--data").arg(&self.data).arg("--parallel").arg(parallel.to_string());
        cmd.stdin(Stdio::null()).stdout(out).stderr(err);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let child = cmd.spawn().map_err(|e| format!("starting {}: {e}", self.h2.display()))?;
        self.child = Some((child, log));
        Ok(())
    }

    fn poll(&mut self) -> Batch {
        let Some((child, log)) = &mut self.child else { return Batch::Ended(String::new()) };
        match child.try_wait() {
            Ok(None) => Batch::Playing,
            _ => {
                let text = std::fs::read_to_string(log).unwrap_or_default();
                let last = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or_default().trim().to_owned();
                self.child = None;
                Batch::Ended(last)
            }
        }
    }

    fn stop(&mut self) {
        let Some((mut child, _)) = self.child.take() else { return };
        #[cfg(unix)]
        {
            // SAFETY: a signal to the process group `start` made.
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGTERM);
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for SimRounds {
    fn drop(&mut self) {
        self.stop();
    }
}
