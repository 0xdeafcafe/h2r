//! What plays the rounds for real: an `h2 sim batch` child with no window,
//! at the lowest priority, at the head of a tree of its own so that stopping
//! it stops every game it started.

use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};

use host_shell::process::{self, Tree};

use super::{Batch, Rounds};
use crate::App;

/// What the batch prints, in the try's folder.
pub(super) const LOG: &str = "rounds.log";

pub(super) struct SimRounds {
    h2: PathBuf,
    disc: PathBuf,
    data: PathBuf,
    child: Option<(Child, Tree, PathBuf)>,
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
        // Everything else on the machine goes before a round, and a rebuild
        // may replace the game meanwhile.
        let h2 = crate::play::running_copy::of(&self.h2).map_err(|e| e.to_string())?;
        let mut cmd = process::idle(&h2);
        cmd.args(["sim", "batch"]).arg(dir.join("batch.json"));
        cmd.arg("--disc").arg(&self.disc).arg("--data").arg(&self.data).arg("--parallel").arg(parallel.to_string());
        cmd.stdin(Stdio::null()).stdout(out).stderr(err);
        let (child, tree) = Tree::spawn(&mut cmd).map_err(|e| format!("starting {}: {e}", self.h2.display()))?;
        self.child = Some((child, tree, log));
        Ok(())
    }

    fn poll(&mut self) -> Batch {
        let Some((child, _, log)) = &mut self.child else { return Batch::Ended(String::new()) };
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
        let Some((mut child, tree, _)) = self.child.take() else { return };
        tree.stop(&mut child);
        let _ = child.wait();
    }
}

impl Drop for SimRounds {
    fn drop(&mut self) {
        self.stop();
    }
}
