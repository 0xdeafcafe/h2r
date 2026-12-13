//! A bounded, one-way account of the most recent standalone launch for
//! Studio's explicit USB check. No gameplay data, filenames or error text.
use std::path::Path;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::Instant;

pub struct Launch {
    began: Instant,
    tx: Option<SyncSender<(&'static str, u128)>>,
    worker: Option<JoinHandle<()>>,
}

impl Launch {
    pub fn new(root: &Path) -> Self {
        let path = root.join("quest-launch.txt");
        let (tx, rx) = sync_channel(4);
        let worker = thread::Builder::new()
            .name("quest-launch".into())
            .spawn(move || {
                let tmp = path.with_extension("pending");
                for (state, ms) in rx {
                    let result = std::fs::write(&tmp, format!("{state} {ms}\n"))
                        .and_then(|_| std::fs::rename(&tmp, &path));
                    if let Err(e) = result {
                        #[cfg(target_os = "android")]
                        crate::android::log(5, &format!("Could not record launch: {e}"));
                        #[cfg(not(target_os = "android"))]
                        eprintln!("Could not record launch: {e}");
                    }
                }
            })
            .ok();
        let report = Self {
            began: Instant::now(),
            tx: Some(tx),
            worker,
        };
        report.mark("starting");
        report
    }

    pub fn mark(&self, state: &'static str) {
        if let Some(tx) = &self.tx {
            let _ = tx.try_send((state, self.began.elapsed().as_millis()));
        }
    }
}

impl Drop for Launch {
    fn drop(&mut self) {
        // Before another attempt can overwrite the same file, drain the
        // previous attempt. No file operations on the frame path.
        drop(self.tx.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_retry_replaces_a_previous_present() {
        let dir = std::env::temp_dir().join(format!("quest-launch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("quest-launch.txt");
        for marker in ["frame", "failed"] {
            let launch = Launch::new(&dir);
            launch.mark(marker);
            drop(launch);
            let text = std::fs::read_to_string(&path).unwrap();
            let (state, elapsed) = text.trim().split_once(' ').unwrap();
            assert_eq!(state, marker);
            assert!(elapsed.parse::<u64>().is_ok());
            assert!(!path.with_extension("pending").exists());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
