//! Local pack jobs. The window and the socket share one worker and state.
//! Closing Studio stops at an image or inference tile boundary.
use crate::App;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use texture_upscale::{Pack, Progress, Report, Selection, Settings, tag_key};

#[path = "ui/screens/library/upscale.rs"]
mod controls;
pub(crate) use controls::panel;

#[derive(Default)]
pub(crate) struct Job {
    pub phase: &'static str,
    pub busy: bool,
    pub progress: Progress,
    pub report: Option<Report>,
    pub error: Option<String>,
    disc: Option<PathBuf>,
    settings: Option<Settings>,
}

pub(crate) struct Upscale {
    root: PathBuf,
    pub settings: Settings,
    pub selection: Selection,
    state: Arc<Mutex<Job>>,
    revision: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl Drop for Upscale {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release)
    }
}

impl Upscale {
    pub fn at(root: PathBuf) -> Self {
        let mut job = Job {
            phase: "idle",
            ..Default::default()
        };
        let selection = Selection::read(&root).unwrap_or_else(|e| {
            job.error = Some(e.to_string());
            Selection::default()
        });
        Self {
            root,
            settings: Settings::default(),
            selection,
            state: Arc::new(Mutex::new(job)),
            revision: Default::default(),
            stop: Default::default(),
        }
    }
    pub fn desktop(&self) -> bool {
        true
    }
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
    pub fn job(&self) -> std::sync::MutexGuard<'_, Job> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn preview(
        &self,
        map: &str,
        tag: &str,
        image: u32,
        face: u32,
        source: &[&[u8]],
    ) -> Result<(u32, u32, Vec<u8>), String> {
        let read = || -> anyhow::Result<_> {
            let pack = Pack::preview(&self.root)?
                .ok_or_else(|| anyhow::anyhow!("Build a pack in Library > Larger pictures"))?;
            let tex = pack
                .lookup_checked(map, tag, image, &texture_upscale::pixel_hash(source))?
                .ok_or_else(|| {
                    anyhow::anyhow!("No matching frame. Check the pack for this disc")
                })?;
            Ok((tex.width, tex.height, tex.rgba(face as usize, 0)?))
        };
        read().map_err(|e| e.to_string())
    }
    pub fn excluded(&self, tag: &str) -> bool {
        self.selection.excluded.contains(&tag_key(tag))
    }
    fn save(&mut self, selection: Selection) -> Result<(), String> {
        selection.write(&self.root).map_err(|e| e.to_string())?;
        self.selection = selection;
        self.revision.fetch_add(1, Ordering::Release);
        Ok(())
    }
    pub fn enable(&mut self, enabled: bool) -> Result<(), String> {
        self.save(Selection {
            enabled,
            ..self.selection.clone()
        })
    }
    pub fn exclude(&mut self, tag: &str, exclude: bool) -> Result<(), String> {
        let tag = tag_key(tag);
        if tag.trim().is_empty() {
            return Err("Choose a picture".into());
        }
        if self.job().busy {
            return Err("Stop the job before changing the list".into());
        }
        let mut selection = self.selection.clone();
        if exclude {
            selection.excluded.insert(tag);
        } else {
            selection.excluded.remove(&tag);
        }
        self.save(selection)?;
        self.job().settings = None;
        Ok(())
    }
    pub fn cancel(&self) -> Result<(), String> {
        if !self.job().busy {
            return Err("No job is running".into());
        }
        self.stop.store(true, Ordering::Release);
        Ok(())
    }
    pub fn ready(&self) -> bool {
        let s = self.job();
        s.phase == "estimated"
            && s.settings.as_ref() == Some(&self.settings)
            && s.report.as_ref().is_some_and(|r| r.all.images > 0)
    }
    pub fn start(&mut self, disc: PathBuf, settings: Settings, build: bool) -> Result<(), String> {
        settings.validate().map_err(|e| e.to_string())?;
        if self.job().busy {
            return Err("A job is running".into());
        }
        if build
            && (!self.ready()
                || self.job().disc.as_ref() != Some(&disc)
                || settings != self.settings)
        {
            return Err("Check space and time for this disc first".into());
        }
        self.settings = settings.clone();
        let phase = if build { "building" } else { "checking" };
        {
            let mut s = self.job();
            let report = if build { s.report.take() } else { None };
            *s = Job {
                phase,
                busy: true,
                report,
                disc: Some(disc.clone()),
                settings: Some(settings.clone()),
                ..Default::default()
            };
        }
        self.stop.store(false, Ordering::Release);
        let (data, stop, state, revision) = (
            self.root.clone(),
            self.stop.clone(),
            self.state.clone(),
            self.revision.clone(),
        );
        std::thread::Builder::new()
            .name("larger-pictures".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    texture_upscale::run(
                        &disc,
                        &data,
                        &settings,
                        build,
                        || stop.load(Ordering::Acquire),
                        |progress| {
                            state.lock().unwrap_or_else(|e| e.into_inner()).progress = progress;
                        },
                    )
                }))
                .unwrap_or_else(|_| {
                    Err(anyhow::anyhow!(
                        "The job failed. Try Sharpen or check the disc."
                    ))
                });
                let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
                s.busy = false;
                match result {
                    Ok(report) => {
                        s.phase = if build { "done" } else { "estimated" };
                        s.progress.written = report.written;
                        s.progress.reused = report.reused;
                        s.progress.refused = report.refused;
                        s.report = Some(report);
                        if build {
                            revision.fetch_add(1, Ordering::Release);
                        }
                    }
                    Err(_) if stop.load(Ordering::Acquire) => {
                        s.phase = "stopped";
                    }
                    Err(e) => {
                        s.phase = "failed";
                        s.error = Some(format!("{e:#}"));
                    }
                }
            })
            .map_err(|e| {
                let mut s = self.job();
                s.busy = false;
                s.phase = "failed";
                s.error = Some(e.to_string());
                e.to_string()
            })?;
        Ok(())
    }
}

impl App {
    pub(crate) fn start_upscale(&mut self, settings: Settings, build: bool) -> Result<(), String> {
        let disc = self.play_disc().ok_or("Open your game disc first")?;
        self.upscale.start(disc, settings, build)
    }
}
