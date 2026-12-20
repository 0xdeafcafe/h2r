//! Own the Director for one round or a direct play session. The Director
//! runs in this game process (`boot::incursion_director`), over the game's
//! own agent; no editor and no lab boot.
use anyhow::{Context, Result, ensure};
use boot::incursion_director::{Launch, Shutdown};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

mod feedback;

const STOPPED: &str =
    "Incursion Director stopped. Objectives are paused. Exit and restart Incursion to play again.";

/// `h2 play --level incursion --seed N --incursion-force LIST`: test controls
/// for one direct run, handed to the Director with the menu options.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Direct {
    seed: Option<u32>,
    force: Vec<&'static str>,
}

impl Direct {
    pub(super) fn seed(&mut self, value: &str) -> Result<()> {
        ensure!(self.seed.is_none(), "Repeated --seed");
        ensure!(
            !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()),
            "--seed {value:?}: expected a decimal number from 0 to 4294967295"
        );
        self.seed = Some(value.parse().with_context(|| format!("--seed {value} does not fit in 32 bits"))?);
        Ok(())
    }

    pub(super) fn force(&mut self, list: &str) -> Result<()> {
        ensure!(self.force.is_empty(), "Repeated --incursion-force");
        for name in list.split(',') {
            let known = starter_map::INCURSION_FORCES
                .into_iter()
                .find(|f| *f == name)
                .with_context(|| {
                    format!(
                        "--incursion-force {name:?}: use a comma-separated list of {}",
                        starter_map::INCURSION_FORCES.join(", ")
                    )
                })?;
            if !self.force.contains(&known) {
                self.force.push(known);
            }
        }
        Ok(())
    }

    pub(super) fn is_set(&self) -> bool {
        self != &Self::default()
    }

    /// The Director's launch: the menu's option bits, then these controls.
    fn launch(&self, data: &Path, options: Option<u32>) -> Result<Launch> {
        Launch::new(data.to_owned(), options, self.seed, &self.force)
    }
}

pub(super) struct Director {
    stop: mpsc::Sender<Shutdown>,
    worker: Option<JoinHandle<Result<()>>>,
    votes: Arc<Mutex<Option<app::incursion_feedback::Guard>>>,
}

impl Director {
    /// Direct play: the Director waits on its own thread for this game's
    /// private Incursion host, then runs until the game returns.
    /// Delta destinations are laid on `disc`'s retail ground.
    pub fn start(data: &Path, disc: &Path, banner: app::Banner, options: Option<u32>, direct: &Direct) -> Result<Self> {
        let mut launch = direct.launch(data, options)?;
        launch.disc = Some(disc.to_owned());
        Self::monitor(data, banner, feedback::Feedback::default(), launch)
    }

    // Invoked at the first owned gameplay boundary. No RPC or join on the
    // guest thread: the Director starts on its own.
    #[cfg(unix)]
    pub(super) fn attach(data: &Path, banner: app::Banner, options: u32) -> Result<Self> {
        let launch = Direct::default().launch(data, Some(options))?;
        Self::monitor(data, banner, feedback::Feedback::default(), launch)
    }

    fn monitor(data: &Path, banner: app::Banner, feedback: feedback::Feedback, launch: Launch) -> Result<Self> {
        let sink = feedback.clone();
        Self::monitor_with(data, banner, feedback, move |rx| {
            boot::incursion_director::run(launch, rx, Arc::new(move |action| sink.action(action)))
        })
    }

    fn monitor_with(
        data: &Path,
        banner: app::Banner,
        feedback: feedback::Feedback,
        run: impl FnOnce(Receiver<Shutdown>) -> Result<()> + Send + 'static,
    ) -> Result<Self> {
        let root = data.join("director").join("incursion");
        let votes = app::incursion_feedback::install(move |like| feedback.vote(&root, like));
        let votes = Arc::new(Mutex::new(Some(votes)));
        let active = votes.clone();
        if banner
            .visible()
            .is_some_and(|notice| notice.text == STOPPED)
        {
            banner.set(None);
        }
        let (stop, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("incursion-director".into())
            .spawn(move || {
                let result = run(rx);
                let playing = active
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take()
                    .is_some();
                if let Err(e) = &result {
                    eprintln!("play: Incursion Director failed: {e:#}");
                    if playing {
                        banner.set(Some(app::Notice {
                            kind: app::NoticeKind::Error,
                            text: STOPPED.into(),
                        }));
                    }
                }
                result
            })?;
        Ok(Self {
            stop,
            worker: Some(worker),
            votes,
        })
    }

    // The guest can return before the window closes (including the F5
    // screen). Only a successful guest return accounts for a lost socket.
    pub fn on_game_return(&self) -> impl FnOnce(&str) + use<> {
        let stop = self.stop.clone();
        move |outcome| {
            // Boot also returns a report for a deadlock or guest fault.
            if matches!(outcome, "HostStop" | "SliceLimit") || outcome.starts_with("Complete {") {
                let _ = stop.send(Shutdown::GameReturned);
            }
        }
    }

    pub fn finish(mut self) -> Result<()> {
        self.shutdown()
    }

    #[cfg(unix)]
    pub(super) fn stop_round(&self) {
        // Release input before the Director drains, even when it is still
        // waiting for an RPC.
        self.votes.lock().unwrap_or_else(|e| e.into_inner()).take();
        let _ = self.stop.send(Shutdown::ParentGone);
    }

    #[cfg(unix)]
    pub(super) fn finished(&self) -> bool {
        self.worker.as_ref().is_none_or(JoinHandle::is_finished)
    }

    fn shutdown(&mut self) -> Result<()> {
        let Some(worker) = self.worker.take() else {
            return Ok(());
        };
        let _ = self.stop.send(Shutdown::ParentGone);
        worker
            .join()
            .map_err(|_| anyhow::anyhow!("Incursion Director monitor failed"))?
    }
}

impl Drop for Director {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_seed_and_forces_reach_the_director_as_one_checked_list() {
        let mut direct = Direct::default();
        assert!(!direct.is_set());
        assert_eq!(direct.launch(Path::new("d"), None).unwrap(), Launch { data: "d".into(), ..Launch::default() });
        direct.seed("42").unwrap();
        assert!(direct.seed("43").is_err());
        direct.force("warthog,island,warthog").unwrap();
        assert!(direct.force("carrier").is_err());
        let launch = direct.launch(Path::new("d"), Some(5)).unwrap();
        assert_eq!(launch.seed, Some(42));
        assert!(launch.force.warthog && launch.force.island && !launch.force.carrier);
        assert_ne!(launch.menu, Default::default());
        for bad in ["", "-1", "+1", "0x10", "4294967296", "1.5"] {
            assert!(Direct::default().seed(bad).is_err(), "{bad}");
        }
        Direct::default().seed("4294967295").unwrap();
        for bad in ["", "boat", "pelican,", "Pelican"] {
            assert!(Direct::default().force(bad).is_err(), "{bad}");
        }
        let mut all = Direct::default();
        all.force(&starter_map::INCURSION_FORCES.join(",")).unwrap();
        assert!(all.launch(Path::new("d"), None).unwrap().force.delta);
    }

    #[test]
    fn only_a_normal_guest_return_confirms_socket_teardown() {
        let (stop, rx) = mpsc::channel();
        let director = Director {
            stop,
            worker: None,
            votes: Arc::default(),
        };
        for outcome in ["Deadlock { threads: [2] }", "Stopped { thread: 1 }"] {
            director.on_game_return()(outcome);
            assert!(rx.try_recv().is_err());
        }
        for outcome in ["HostStop", "SliceLimit", "Complete { exits: {} }"] {
            director.on_game_return()(outcome);
            assert!(matches!(rx.try_recv(), Ok(Shutdown::GameReturned)));
        }
    }

    #[cfg(unix)]
    #[test]
    fn leaving_the_round_releases_votes_before_the_director_ends() {
        let (ready, waiting) = mpsc::channel();
        let (release, drain) = mpsc::channel();
        let director = Director::monitor_with(
            Path::new("."),
            app::Banner::new(),
            feedback::Feedback::default(),
            move |stop| {
                assert!(matches!(stop.recv(), Ok(Shutdown::ParentGone)));
                ready.send(()).unwrap();
                drain.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
                Ok(())
            },
        )
        .unwrap();
        assert!(director.votes.lock().unwrap().is_some());
        director.stop_round();
        waiting.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
        assert!(director.votes.lock().unwrap().is_none());
        assert!(!director.finished());
        release.send(()).unwrap();
        director.finish().unwrap();
    }
}
