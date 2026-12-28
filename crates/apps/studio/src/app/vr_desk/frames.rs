//! The eye frames as the game tells them (`vr.stream.frames`): the live ones,
//! the measurements kept, and which pictures came late and why
//! (docs/apps/studio/design/vr.md, "Speed").

use std::rc::Rc;
use std::time::{Duration, Instant};

use agent_proto_vr::{VrHop, VrJudged, VrLane, VrRecordingInfo, VrStreamFramesReply, VrStreamMeasureParams, VrStreamMeasureReply, judged};
use workspace::vr_tuning::Pacing;

pub use super::runs::{Entry, Head, Run, Runs};

/// Live frames held, the oldest go first: near a minute of a 72 Hz headset.
pub const KEPT: usize = 4096;
/// What a frame is judged by when the client does not say its refresh.
const USUAL_HZ: f32 = 72.0;
/// How long after its time a stand-in may still send its last reports.
const AFTER: Duration = Duration::from_secs(3);
/// Fewer pictures than this say nothing of how smooth it is.
const ENOUGH: usize = 20;
/// One refresh in this many may go without a new picture in what is still
/// called smooth. ick's own line: not measured on anybody, nor a maker's.
const SMOOTH: u32 = 100;
/// What the page says of that line.
pub const SMOOTH_SAYS: &str = "Smooth is 1 late refresh in 100 or fewer: ick's own line, not measured, nor a maker's";

/// Which frames are looked at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Shown {
    #[default]
    Live,
    /// A kept measurement, by its id.
    Kept(String),
}

/// What some frames come to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    pub judged: VrJudged,
    /// The refresh they are judged at, and whether the client said it.
    pub refresh_hz: f32,
    pub refresh_said: bool,
    /// Pictures a second.
    pub fps: Option<f32>,
    /// The middle time each of [`VrLane::ALL`] has a frame.
    pub lanes: [Option<f32>; 4],
    /// From the head's position to the panel: the middle, and what 95 in 100
    /// are under. Only a client that reports its panel has them.
    pub photon: Option<[f32; 2]>,
    /// The game's own stand-in took them.
    pub stand_in: bool,
}

/// Whether some frames are smooth and, if not, whose fault it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    /// `None` when there are too few pictures to say.
    pub smooth: Option<bool>,
    pub whose: Option<VrLane>,
    /// One sentence.
    pub line: String,
    /// What to change; empty when nothing is wrong.
    pub change: String,
}

fn at(sorted: &[f32], q: f32) -> Option<f32> {
    agent_proto_vr::quantile(sorted, q)
}

impl Told {
    pub fn of(run: &Run) -> Self {
        let refresh = run.head.refresh_hz.filter(|hz| hz.is_finite() && *hz > 0.0);
        let judged = judged(&run.rows, refresh.unwrap_or(USUAL_HZ));
        let sorted = |mut v: Vec<f32>| {
            v.sort_by(f32::total_cmp);
            v
        };
        let lanes = VrLane::ALL.map(|lane| at(&sorted(run.rows.iter().filter_map(|r| r.lane_ms(lane)).collect()), 0.5));
        let photon = sorted(run.rows.iter().filter_map(|r| r.pose_to_photon_ms).collect());
        let seconds = run.length_ms() / 1000.0;
        Self {
            refresh_hz: refresh.unwrap_or(USUAL_HZ),
            refresh_said: refresh.is_some(),
            fps: (seconds > 0.0 && judged.pictures > 1).then(|| ((judged.pictures - 1) as f64 / seconds) as f32),
            lanes,
            photon: at(&photon, 0.5).zip(at(&photon, 0.95)).map(|(a, b)| [a, b]),
            stand_in: run.head.stand_in,
            judged,
        }
    }

    /// The frames in one sentence, and what to do about them.
    pub fn verdict(&self) -> Verdict {
        let (judged, missed) = (&self.judged, self.judged.missed());
        let said = |smooth, whose, line, change: &str| Verdict { smooth, whose, line, change: change.to_owned() };
        if judged.pictures < ENOUGH {
            return said(None, None, "Too few pictures to say whether it is smooth".into(), "");
        }
        let share = format!("{missed} of {} refreshes had no new picture", judged.refreshes);
        if missed == 0 {
            return said(Some(true), None, "Smooth: every refresh had a new picture".into(), "");
        }
        if missed * SMOOTH <= judged.refreshes {
            return said(Some(true), None, format!("Smooth: {share}"), "");
        }
        let worst = VrLane::ALL.into_iter().map(|lane| (judged.missed_by(lane), lane)).max_by_key(|(n, _)| *n).filter(|(n, _)| *n > 0);
        let Some((n, lane)) = worst else {
            return said(Some(false), None, format!("Not smooth: {share}, and their times do not say why"), "Keep these frames and look at a late one");
        };
        let whose = match lane {
            VrLane::Game => "the game was behind",
            VrLane::Encoder => "the encoder was behind",
            VrLane::Network => "the way to the headset was behind",
            VrLane::Headset => "the headset was behind",
        };
        let line = format!("Not smooth: {share}. For {n} of them {whose}");
        let longest = |hops: &[VrHop]| {
            let known = hops.iter().filter_map(|h| Some((judged.usual_ms(*h)?, *h)));
            known.max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, h)| h)
        };
        let change = match lane {
            VrLane::Network | VrLane::Headset if self.stand_in => "The stand-in only pretends these. Change what it pretends, or measure with a headset",
            VrLane::Game if longest(&[VrHop::Pose, VrHop::Record, VrHop::Gpu, VrHop::Readback]) == Some(VrHop::Gpu) => {
                "Lower Edge detail in Comfort to reduce GPU time. The centre stays sharp"
            }
            VrLane::Game => "The game's own work takes the longest, so fewer pixels will not help. Pick a late picture to see which part",
            VrLane::Encoder => "Lower Edge detail in Comfort to shorten encoding. The centre stays sharp",
            VrLane::Network => "Try a lower Highest rate in Comfort, or use a cable",
            VrLane::Headset => "Lower Highest rate or Edge detail in Comfort to shorten decoding",
        };
        said(Some(false), Some(lane), line, change)
    }

    pub fn refresh_ms(&self) -> f32 {
        1000.0 / self.refresh_hz
    }
}

/// A hop in two measurements: its middle time in each.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beside {
    pub hop: VrHop,
    pub ms: Option<f32>,
    pub was: Option<f32>,
}

pub fn beside(told: &Told, was: Option<&Told>) -> Vec<Beside> {
    let of = |t: &Told, hop| t.judged.usual_ms(hop);
    VrHop::ALL
        .into_iter()
        .map(|hop| Beside { hop, ms: of(told, hop), was: was.and_then(|w| of(w, hop)) })
        .filter(|b| b.ms.is_some() || b.was.is_some())
        .collect()
}

/// A stand-in that was started from here.
#[derive(Clone, Copy, Debug)]
struct Measuring {
    of: VrStreamMeasureParams,
    /// Its first row.
    from: u64,
    until: Instant,
    /// The stream was seen to run for it.
    seen: bool,
}

/// One file operation, independent of the tuning history. Only a deleted
/// measurement needs to retain its frame data.
#[derive(Debug)]
enum FileEdit {
    Kept(Entry),
    Renamed(Entry, String),
    Removed(Entry, Rc<Run>),
}

#[derive(Debug)]
struct Previous {
    edit: FileEdit,
    shown: Shown,
    against: Option<String>,
    picked: Option<u64>,
    session: Option<u64>,
    held: bool,
}

#[derive(Debug, Default)]
pub struct Frames {
    previous: Option<Previous>,
    live: Rc<Run>,
    /// The game read, by its session, and where to read on.
    session: Option<u64>,
    next: Option<u64>,
    /// A client takes the stream now.
    pub active: bool,
    held: bool,
    /// Goes up with every change to the live frames.
    revision: u64,
    pub shown: Shown,
    pub against: Option<String>,
    pub picked: Option<u64>,
    /// What the next measurement is asked to be.
    pub ask: VrStreamMeasureParams,
    /// The recorded motion that moves the stand-in; `None` for a head that
    /// turns to and fro.
    pub motion: Option<VrRecordingInfo>,
    measuring: Option<Measuring>,
    /// Why the game gives no frames, in its words.
    pub trouble: Option<String>,
    pub runs: Runs,
    told: Option<(Shown, u64, Rc<Told>)>,
    was: Option<(String, Rc<Told>)>,
}

impl Frames {
    /// The game read is `session`'s. Another one's rows begin again.
    pub fn follow(&mut self, session: Option<u64>) {
        if self.session == session {
            return;
        }
        if session.is_some() {
            self.live = Rc::default();
            self.picked = self.picked.filter(|_| self.shown != Shown::Live);
            self.revision += 1;
        }
        self.session = session;
        self.measuring = None;
        (self.next, self.active, self.trouble) = (None, false, None);
    }

    pub fn paired(&self) -> bool {
        self.session.is_some()
    }

    pub fn live(&self) -> &Run {
        &self.live
    }

    /// What to ask the game for the rows after.
    pub fn since(&self) -> Option<u64> {
        self.next
    }

    pub fn held(&self) -> bool {
        self.held
    }

    pub fn hold(&mut self, held: bool) {
        self.held = held;
        if !held && self.shown == Shown::Live {
            self.picked = None;
        }
    }

    /// Whether the page's own look asks for more.
    pub fn reads(&self) -> bool {
        !self.held && self.shown == Shown::Live
    }

    pub fn measuring(&self) -> bool {
        self.measuring.is_some()
    }

    /// How long the stand-in runs yet.
    pub fn left(&self, now: Instant) -> Option<Duration> {
        self.measuring.map(|m| m.until.saturating_duration_since(now))
    }

    /// The game started a stand-in, or ended it.
    pub fn measure(&mut self, said: &VrStreamMeasureReply, now: Instant) {
        self.measuring = said.of.filter(|_| said.running).map(|of| Measuring {
            of,
            from: said.from,
            until: now + Duration::from_secs_f32(of.seconds.max(0.0)),
            seen: false,
        });
        self.shown = Shown::Live;
        self.held = false;
    }

    /// One answer. The id of the measurement that ended with it, kept under
    /// `pacing`, what was in force.
    pub fn take(&mut self, said: VrStreamFramesReply, pacing: Option<Pacing>, now: Instant) -> Option<Result<String, String>> {
        self.trouble = None;
        // Another client's rows are another strip.
        if said.active && self.live.head.stand_in != said.stand_in {
            self.live = Rc::new(Run { head: Head { stand_in: said.stand_in, ..Head::default() }, rows: Vec::new() });
            self.picked = self.picked.filter(|_| self.shown != Shown::Live);
        }
        let live = Rc::make_mut(&mut self.live);
        let head = &mut live.head;
        if said.active {
            (head.refresh_hz, head.clock_rtt_ms) = (said.refresh_hz.or(head.refresh_hz), said.clock_rtt_ms.or(head.clock_rtt_ms));
        }
        head.missed += if self.next.is_some() { said.missed } else { 0 };
        self.next = Some(said.next);
        self.active = said.active;
        let last = live.rows.last().map(|r| r.n);
        live.rows.extend(said.frames.into_iter().filter(|r| last.is_none_or(|l| r.n > l)));
        if self.measuring.is_none() && live.rows.len() > KEPT {
            live.rows.drain(..live.rows.len() - KEPT);
        }
        self.revision += 1;

        let m = self.measuring.as_mut()?;
        m.seen |= said.active;
        let over = (m.seen && !said.active) || now > m.until + AFTER;
        over.then(|| self.end(pacing))
    }

    /// Keep what the stand-in gave.
    fn end(&mut self, pacing: Option<Pacing>) -> Result<String, String> {
        let m = self.measuring.take().ok_or("no measurement runs")?;
        let rows: Vec<_> = self.live.rows.iter().filter(|r| r.n >= m.from).copied().collect();
        if rows.is_empty() {
            return Err("The measurement gave no frames: the game drew none for the eyes".into());
        }
        let head = Head { stand_in: true, refresh_hz: Some(m.of.refresh_hz), of: Some(m.of), ..self.live.head.clone() };
        self.keep_run(Run { head, rows }, pacing)
    }

    /// What the frames shown say in one sentence.
    pub fn verdict(&mut self) -> Verdict {
        self.told().verdict()
    }

    fn keep_run(&mut self, mut run: Run, pacing: Option<Pacing>) -> Result<String, String> {
        let now = crate::app::profiler::now_ms();
        (run.head.ended, run.head.pacing) = (now, pacing);
        run.head.name = format!("{}, {}", if run.head.stand_in { "Stand-in" } else { "Headset" }, crate::app::films::date_line(now));
        let id = self.runs.add(run)?;
        let entry = self.runs.entry(&id).expect("just added").clone();
        self.remember(FileEdit::Kept(entry));
        self.show(Shown::Kept(id.clone()));
        Ok(id)
    }

    /// Keep the live frames as a measurement and show it. Its id.
    pub fn keep(&mut self, pacing: Option<Pacing>) -> Result<String, String> {
        if self.live.rows.is_empty() {
            return Err("there are no live frames to keep".into());
        }
        self.keep_run((*self.live).clone(), pacing)
    }

    pub fn show(&mut self, what: Shown) {
        if self.shown != what {
            (self.shown, self.picked) = (what, None);
        }
        if let (Shown::Kept(id), Some(a)) = (&self.shown, &self.against)
            && id == a
        {
            self.against = None;
        }
    }

    fn remember(&mut self, edit: FileEdit) {
        self.previous = Some(Previous {
            edit, shown: self.shown.clone(), against: self.against.clone(),
            picked: self.picked, session: self.session, held: self.held,
        });
    }

    pub fn undo_name(&self) -> Option<&'static str> {
        Some(match &self.previous.as_ref()?.edit {
            FileEdit::Kept(_) => "Undo keeping the measurement",
            FileEdit::Renamed(..) => "Undo renaming the measurement",
            FileEdit::Removed(..) => "Restore the deleted measurement",
        })
    }

    pub fn undo_measurement(&mut self) -> Result<(), String> {
        let prev = self.previous.as_ref().ok_or("No measurement edit to undo")?;
        match &prev.edit {
            FileEdit::Kept(e) if self.runs.unchanged(e) => self.runs.delete(&e.id)?,
            FileEdit::Renamed(e, name) if self.runs.unchanged(e) => self.runs.rename(&e.id, name)?,
            FileEdit::Removed(e, run) => self.runs.restore(e, run)?,
            _ => return Err("The measurement has changed on disk".into()),
        }
        self.shown = prev.shown.clone();
        self.against = prev.against.clone();
        self.picked = prev.picked.filter(|_| self.shown != Shown::Live || prev.session == self.session);
        if prev.session == self.session {
            self.held = prev.held;
        }
        self.previous = None;
        self.told = None;
        self.was = None;
        Ok(())
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), String> {
        let before = self.runs.entry(id).ok_or("Measurement not found")?.head.name.clone();
        if before == name.trim() {
            return Ok(());
        }
        self.runs.rename(id, name)?;
        let entry = self.runs.entry(id).expect("just renamed").clone();
        self.remember(FileEdit::Renamed(entry, before));
        Ok(())
    }

    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        let run = self.runs.get(id)?;
        let entry = self.runs.entry(id).ok_or("Measurement not found")?.clone();
        if !self.runs.unchanged(&entry) {
            return Err("The measurement has changed on disk".into());
        }
        self.runs.delete(id)?;
        self.remember(FileEdit::Removed(entry, run));
        self.told = None;
        self.was = None;
        if self.shown == Shown::Kept(id.to_owned()) {
            self.show(Shown::Live);
        }
        if self.against.as_deref() == Some(id) {
            self.against = None;
        }
        Ok(())
    }

    /// The frames shown.
    pub fn showing(&mut self) -> Result<Rc<Run>, String> {
        match self.shown.clone() {
            Shown::Live => Ok(Rc::clone(&self.live)),
            Shown::Kept(id) => self.runs.get(&id),
        }
    }

    /// The frames of one measurement or the live ones, and what they come to.
    pub fn told_of(&mut self, what: &Shown) -> Result<Told, String> {
        match what {
            Shown::Live => Ok(Told::of(&self.live)),
            Shown::Kept(id) => {
                let run = self.runs.get(id)?;
                Ok(Told::of(&run))
            }
        }
    }

    /// What the frames shown come to, told again only when they changed.
    pub fn told(&mut self) -> Rc<Told> {
        let revision = if self.shown == Shown::Live { self.revision } else { 0 };
        if let Some((shown, r, told)) = &self.told
            && *shown == self.shown
            && *r == revision
        {
            return Rc::clone(told);
        }
        let shown = self.shown.clone();
        let told = Rc::new(self.told_of(&shown).unwrap_or_else(|why| {
            self.trouble = Some(why);
            Told::of(&Run::default())
        }));
        self.told = Some((shown, revision, Rc::clone(&told)));
        told
    }

    /// The same of the one it is held against.
    pub fn was(&mut self) -> Option<Rc<Told>> {
        let id = self.against.clone()?;
        if let Some((was, told)) = &self.was
            && *was == id
        {
            return Some(Rc::clone(told));
        }
        match self.told_of(&Shown::Kept(id.clone())) {
            Ok(told) => {
                let told = Rc::new(told);
                self.was = Some((id, Rc::clone(&told)));
                Some(told)
            }
            Err(why) => {
                self.trouble = Some(why);
                self.against = None;
                None
            }
        }
    }

    /// Pick the next late picture, or the one before. Whether there is one.
    pub fn next_late(&mut self, back: bool) -> bool {
        let told = self.told();
        let late = &told.judged.late;
        let at = self.picked;
        let found = match (at, back) {
            (None, false) => late.first(),
            (None, true) => late.last(),
            (Some(n), false) => late.iter().find(|l| l.n > n),
            (Some(n), true) => late.iter().rev().find(|l| l.n < n),
        };
        let found = found.map(|l| l.n);
        if let Some(n) = found {
            self.pick(Some(n));
        }
        found.is_some()
    }

    /// Look at one frame. The live strip stands still for it.
    pub fn pick(&mut self, n: Option<u64>) {
        self.picked = n;
        if n.is_some() && self.shown == Shown::Live {
            self.held = true;
        }
    }
}
