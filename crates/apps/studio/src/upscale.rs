//! Local pack jobs. The window and the socket share one worker and state.
//! The model helper exits when Studio closes its input pipe.
use crate::App;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use texture_upscale::{Inference, ModelControl, Progress, Report, Selection, Settings, tag_key};

#[path = "ui/screens/library/upscale.rs"]
pub(crate) mod controls;
#[path = "upscale_queue.rs"]
mod queue;
#[path = "upscale_work.rs"]
mod work;
pub(crate) use queue::{Copies, Item, Summary};
pub(crate) use controls::panel;

#[derive(Default)]
pub(crate) struct Job {
    pub phase: &'static str,
    pub busy: bool,
    pub progress: Progress,
    pub report: Option<Report>,
    pub error: Option<String>,
    pub proposal: Option<Box<Job>>,
    pub queued: bool,
    began: Option<std::time::Instant>,
    work: work::Work,
    disc: Option<PathBuf>,
    pub(crate) settings: Option<Settings>,
}

impl Job {
    pub(crate) fn tour_queue(&mut self) {
        self.work.tour_rows();
    }

    fn target(&mut self, proposal: bool) -> &mut Job {
        if proposal { self.proposal.as_deref_mut().expect("checking proposal") } else { self }
    }

    fn checked(&self, settings: &Settings) -> bool {
        let picked = self.proposal.as_deref().unwrap_or(self);
        !self.queued && picked.phase == "estimated"
            && picked.settings.as_ref() == Some(settings)
            && picked.report.as_ref().is_some_and(|r| r.all.images > 0)
    }

    fn running(&self) -> bool {
        self.busy || self.proposal.as_deref().is_some_and(|p| p.busy)
    }

    fn fits(&self, root: &std::path::Path) -> bool {
        !matches!((Upscale::available(root), &self.report), (Some(free), Some(r)) if r.additional_bytes > free)
    }

    /// How long the rest takes at the pace of the pictures made so far.
    /// Pictures kept from an earlier build cost next to nothing, so they
    /// count as finished and not towards the pace.
    fn time_left(&self, finished: u64) -> Option<u64> {
        let total = self.report.as_ref()?.all.images;
        let took = self.began?.elapsed().as_secs_f64();
        let made = self.progress.written;
        if self.phase != "building" || made < 20 || took < 10.0 {
            return None;
        }
        let rest = total.saturating_sub(finished + self.progress.refused);
        Some((took / made as f64 * rest as f64).ceil() as u64)
    }

    fn begin_build(&mut self) {
        self.phase = "building";
        self.busy = true;
        self.began = Some(std::time::Instant::now());
        self.progress = Progress::default();
    }
}

const MISSING_RUNNER: &str =
    "Model needs texture-upscale-run beside Studio or h2. Run h2 update or choose Sharpen.";
const SPACE: &str = "Free more space on this computer or check a smaller pack";

pub(crate) struct Upscale {
    root: PathBuf,
    pub settings: Settings,
    pub open_settings: bool,
    pub selection: Selection,
    exclusions: Vec<(String, bool)>,
    state: Arc<Mutex<Job>>,
    revision: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    model: Arc<ModelControl>,
}

impl Drop for Upscale {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.model.cancel();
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
            open_settings: false,
            selection,
            exclusions: Vec::new(),
            state: Arc::new(Mutex::new(job)),
            revision: Default::default(),
            stop: Default::default(),
            model: Default::default(),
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
    pub(crate) fn free_bytes(&self) -> Option<u64> { Self::available(&self.root) }
    #[cfg(unix)]
    fn available(root: &std::path::Path) -> Option<u64> {
        use std::os::unix::ffi::OsStrExt;
        let dir = root.join(texture_upscale::DIR);
        let path = dir.ancestors().find(|p| p.is_dir())?;
        let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut st = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        // SAFETY: path is NUL-terminated and st points to writable storage.
        if unsafe { libc::statvfs(path.as_ptr(), st.as_mut_ptr()) } != 0 {
            return None;
        }
        // SAFETY: statvfs returned success.
        let st = unsafe { st.assume_init() };
        Some((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
    }
    #[cfg(windows)]
    fn available(root: &std::path::Path) -> Option<u64> {
        use std::{os::windows::ffi::OsStrExt, ptr};
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetDiskFreeSpaceExW(path: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
        }
        let dir = root.join(texture_upscale::DIR);
        let path = dir.ancestors().find(|p| p.is_dir())?;
        let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut bytes = 0;
        // SAFETY: path is terminated UTF-16. Only the first output is requested.
        let ok = unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut bytes, ptr::null_mut(), ptr::null_mut()) };
        (ok != 0).then_some(bytes)
    }
    #[cfg(not(any(unix, windows)))]
    fn available(_: &std::path::Path) -> Option<u64> {
        None
    }
    pub fn excluded(&self, tag: &str) -> bool {
        self.selection.excluded.contains(&tag_key(tag))
    }
    pub fn excluded_pictures(&self) -> impl ExactSizeIterator<Item = &str> {
        self.selection.excluded.iter().map(String::as_str)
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
        let was = self.excluded(&tag);
        if tag.trim().is_empty() { return Err("Choose a picture".into()); }
        if was == exclude { return Ok(()); }
        self.set_exclusion(&tag, exclude)?;
        self.exclusions.push((tag, was));
        Ok(())
    }
    pub fn last_exclusion(&self) -> Option<&str> {
        self.exclusions.last().map(|(tag, _)| tag.as_str())
    }
    pub fn undo_exclusion(&mut self) -> Result<(), String> {
        let (tag, old) = self.exclusions.last().cloned().ok_or("Nothing to undo")?;
        self.set_exclusion(&tag, old)?;
        self.exclusions.pop();
        Ok(())
    }
    fn set_exclusion(&mut self, tag: &str, exclude: bool) -> Result<(), String> {
        if self.job().running() {
            return Err("Stop the job before changing the list".into());
        }
        let mut selection = self.selection.clone();
        if exclude {
            selection.excluded.insert(tag.to_owned());
        } else {
            selection.excluded.remove(tag);
        }
        self.save(selection)?;
        let mut job = self.job();
        if job.phase == "estimated" {
            job.phase = "idle";
            job.report = None;
            job.settings = None;
        }
        job.proposal = None;
        Ok(())
    }
    pub fn cancel(&self) -> Result<(), String> {
        let mut s = self.job();
        if !s.running() {
            return Err("No job is running".into());
        }
        s.queued = false;
        self.stop.store(true, Ordering::Release);
        drop(s);
        self.model.cancel();
        Ok(())
    }
    pub fn running(&self) -> bool {
        self.job().running()
    }
    pub fn ready(&self) -> bool {
        self.job().checked(&self.settings)
    }
    pub fn start(&mut self, disc: PathBuf, settings: Settings, build: bool) -> Result<(), String> {
        settings.validate().map_err(|e| e.to_string())?;
        let state = self.state.clone();
        let mut active = state.lock().unwrap_or_else(|e| e.into_inner());
        if active.queued || active.proposal.as_ref().is_some_and(|p| p.busy)
            || (active.busy && (active.phase != "building" || self.stop.load(Ordering::Acquire)))
        {
            return Err("Wait for the current check or build to finish".into());
        }
        let proposal = active.busy;
        if build {
            let checked = active.proposal.as_deref().unwrap_or(&active);
            if !active.checked(&settings) || checked.disc.as_ref() != Some(&disc) || settings != self.settings {
                return Err("Check space and time for this disc first".into());
            }
            if !checked.fits(&self.root) { return Err(SPACE.into()); }
            if proposal {
                active.queued = true;
                return Ok(());
            }
            if let Some(next) = active.proposal.take() {
                *active = *next;
            }
            active.begin_build();
        } else {
            let check = Job {
                phase: "checking", busy: true,
                disc: Some(disc.clone()), settings: Some(settings.clone()), ..Default::default()
            };
            if proposal {
                if active.disc.as_ref() != Some(&disc) {
                    return Err("Finish the build for the other disc first".into());
                }
                active.proposal = Some(Box::new(check));
            } else {
                *active = check;
            }
        }
        self.settings = settings.clone();
        if !proposal {
            self.stop.store(false, Ordering::Release);
        }
        drop(active);
        let (data, stop, revision) = (self.root.clone(), self.stop.clone(), self.revision.clone());
        let model = self.model.clone();
        std::thread::Builder::new()
            .name("larger-pictures".into())
            .spawn(move || {
                let mut settings = settings;
                loop {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let inference = Inference { program: &open_model_program, control: &model };
                        texture_upscale::run_watching(
                            &disc, &data, &settings, build, &inference,
                            || stop.load(Ordering::Acquire),
                            |progress| {
                                state.lock().unwrap_or_else(|e| e.into_inner()).target(proposal).progress = progress;
                            },
                            |source, event| {
                                state.lock().unwrap_or_else(|e| e.into_inner()).target(proposal).work.observe(source, event);
                            },
                        )
                    })).unwrap_or_else(|_| Err(anyhow::anyhow!("The job failed. Try Sharpen or check the disc.")));
                    let mut active = state.lock().unwrap_or_else(|e| e.into_inner());
                    let s = active.target(proposal);
                    s.busy = false;
                    s.work.finish();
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
                        Err(_) if stop.load(Ordering::Acquire) => s.phase = "stopped",
                        Err(e) => {
                            s.phase = "failed";
                            s.error = Some(format!("{e:#}"));
                        }
                    }
                    // Only the active writer may claim the next checked
                    // build. An estimate can finish before or after it.
                    if proposal || !active.queued { break; }
                    active.queued = false;
                    if active.phase != "done" || stop.load(Ordering::Acquire) { break; }
                    let Some(next) = active.proposal.take() else { break };
                    *active = *next;
                    if !active.fits(&data) {
                        active.phase = "failed";
                        active.error = Some(SPACE.into());
                        break;
                    }
                    settings = active.settings.clone().expect("checked pack");
                    active.begin_build();
                }
            })
            .map_err(|e| {
                let mut active = self.job();
                let s = active.target(proposal);
                s.busy = false;
                s.phase = "failed";
                s.error = Some(e.to_string());
                e.to_string()
            })?;
        Ok(())
    }
}

fn model_program() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let h2 = crate::play::launch::find_h2_from(None, exe.as_deref());
    crate::play::level_view::find_program_beside(texture_upscale::RUNNER_BIN, exe.as_deref(), h2.as_deref())
}

fn open_model_program() -> anyhow::Result<PathBuf> {
    use anyhow::Context;
    let program = model_program().context(MISSING_RUNNER)?;
    Ok(crate::play::running_copy::of(&program)?)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn recheck_upscale(&mut self) -> Result<(), String> {
        let settings = self.upscale.job().settings.clone().unwrap_or_else(|| self.upscale.settings.clone());
        self.start_upscale(settings, false)
    }

    pub(crate) fn start_upscale(&mut self, settings: Settings, build: bool) -> Result<(), String> {
        let disc = self.play_disc().ok_or("Open your game disc first")?;
        self.upscale.start(disc, settings, build)
    }

    pub(crate) fn open_upscale_picture(&mut self, id: map::TagId, frame: u32) -> Result<(), String> {
        use crate::app::{Action, Doc, pixels::tag_text};
        let tag = self.shown_tags().tag(id)
            .filter(|t| t.group.0 == *b"bitm").map(|t| tag_text(&t.name))
            .ok_or("Open the picture's level first")?;
        self.picture_open(&tag, bitmap_edit::LayerId::new(frame, 0, 0), None)
            .map_err(|_| "Finish the current edit or choose another picture")?;
        self.dispatch(Action::OpenDoc(Doc::Tag(id)));
        self.show_tag_tab(id, "bitmap", None)?;
        self.upscale_view(Some(false), 1.0 / 3.0);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use texture_upscale::{Frame, Kind, Source};

    #[test]
    fn one_checked_pack_can_follow_a_build_and_stop_cancels_both() {
        let dir = tempfile::tempdir().unwrap();
        let disc = dir.path().to_owned();
        let mut a = Upscale::at(disc.clone());
        let next = Settings::default();
        let mut report = Report::default();
        report.all.images = 1;
        *a.job() = Job {
            busy: true,
            phase: "building",
            settings: Some(Settings { scale: 4, ..Default::default() }),
            disc: Some(disc.clone()),
            proposal: Some(Box::new(Job {
                phase: "estimated",
                disc: Some(disc.clone()),
                settings: Some(next.clone()),
                report: Some(report),
                ..Default::default()
            })),
            ..Default::default()
        };
        assert!(a.ready());
        a.settings.network = true;
        assert!(!a.ready());
        assert!(a.start(disc.clone(), next.clone(), true).is_err());
        a.settings = next.clone();
        assert!(a.start(disc.join("other"), next.clone(), true).is_err());
        a.start(disc.clone(), next.clone(), true).unwrap();
        assert!(!a.ready());
        assert_eq!(a.summary("").scale, 4);
        assert_eq!(a.summary("").next, Some(2));
        assert!(a.start(disc, next, true).is_err());
        a.cancel().unwrap();
        assert_eq!(a.summary("").next, None);
        assert!(a.stop.load(Ordering::Acquire));
    }

    #[test]
    fn the_queue_tracks_individual_frames_and_keeps_finished_pictures_on_stop() {
        let dir = tempfile::tempdir().unwrap();
        let a = Upscale::at(dir.path().into());
        let mut picture = Source {
            map: "bay.map".into(), tag: "stone".into(), image: 0,
            width: 1, height: 1, kind: Kind::Colour, normal: Default::default(),
            wrap: false, sprites: Vec::new(), cube: false,
        };
        let mut job = a.job();
        for n in 0..2 {
            picture.image = n;
            job.work.observe(&picture, Frame::Waiting { hash: "same", rgba: &[1, 2, 3, 4] });
        }
        picture.image = 0;
        job.work.observe(&picture, Frame::Making);
        job.work.observe(&picture, Frame::Ready { hash: "same", blob: "local", bytes: 40 });
        picture.image = 1;
        job.work.observe(&picture, Frame::Making);
        drop(job);
        assert_eq!(a.summary("STONE").active, Some(1));
        assert_eq!(a.item(0).unwrap().picture.unwrap().rgba[..4], [1, 2, 3, 255]);
        assert_eq!(a.ready_frame("bay"), Some(("stone".to_owned(), 0)));
        assert_eq!(a.summary("sand").count, 0);
        a.job().work.finish();
        assert_eq!(a.summary("").complete, 1);
        assert_eq!(a.item(0).unwrap().status, "Ready");
        assert_eq!(a.item(1).unwrap().status, "Stopped");
        assert!(a.completed("bay", "bitm:stone", 0));
        assert!(!a.completed("bay", "bitm:stone", 1));
    }
}
