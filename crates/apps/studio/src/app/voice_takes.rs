//! The takes of a new line: how they are asked ([`How`]), what becomes of
//! the one that is kept ([`Becomes`]), and the thread they are said on. One is
//! said at a time; the window draws on while a voice speaks, and Stop ends
//! it where it is. docs/apps/studio/design/voice.md, "The takes".

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use ::sound_edit::mouth::{self, Options as MouthOptions};
use ::sound_edit::{Mouth, SoundDoc, Wave, lipsync, words};

use super::App;
use super::announcer::{Ask, SayParams};
use super::new_line::{Draft, Take, TAKES, new_tag, references};
use super::voice_batch::RowState;
use super::voice_made::{Made, Making};
use super::voices::ANNOUNCER;
use crate::voice::dataset;
use crate::voice::sidecar::Stopper;
use crate::voice::{Engine, Pcm, SPEED_RANGE, VoiceError};

/// The most takes asked for at once.
pub const MAX_TAKES: usize = 6;

/// How fast each take is said beside the speed asked for: a different pace
/// is a different take.
const PACES: [f32; TAKES] = [1.0, 0.94, 1.06];

/// The sound class a spoken line has unless another is picked.
pub const SPOKEN: &str = "mission_dialog";

/// What a stopped take says.
pub const STOPPED: &str = "stopped";

/// How a line is said.
#[derive(Clone, Debug, PartialEq)]
pub struct How {
    /// A real line of the voice whose way of saying it is copied; the voice
    /// tries several when `None`.
    pub like: Option<String>,
    pub speed: f32,
    pub takes: usize,
}

impl Default for How {
    fn default() -> Self {
        How { like: None, speed: 1.0, takes: TAKES }
    }
}

/// The lip movement a kept line gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lips {
    /// The shapes its words need, where they are said.
    #[default]
    FromWords,
    /// Heard from the take: as far open as it is loud.
    FromSound,
    /// The mouth stays shut.
    Shut,
}

impl Lips {
    pub const ALL: [Lips; 3] = [Lips::FromWords, Lips::FromSound, Lips::Shut];

    pub fn id(self) -> &'static str {
        match self {
            Lips::FromWords => "words",
            Lips::FromSound => "sound",
            Lips::Shut => "shut",
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Lips::FromWords => "From the words",
            Lips::FromSound => "From the sound",
            Lips::Shut => "Mouth stays shut",
        }
    }

    pub fn parse(s: &str) -> Option<Lips> {
        Lips::ALL.into_iter().find(|l| l.id() == s)
    }
}

/// What the take that is kept becomes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Becomes {
    /// The sound's name, or its whole tag path when it has a `\`.
    pub name: Option<String>,
    /// The game sound it is heard instead of.
    pub replaces: Option<String>,
    /// Its sound class; [`SPOKEN`] when `None`.
    pub class: Option<String>,
    /// Its words are kept as a subtitle.
    pub words: bool,
    /// The subtitle, when it is not the words said.
    pub subtitle: Option<String>,
    pub lips: Lips,
}

impl Default for Becomes {
    fn default() -> Self {
        Becomes { name: None, replaces: None, class: None, words: true, subtitle: None, lips: Lips::default() }
    }
}

impl Becomes {
    /// The tag a line of `voice` is kept as.
    pub fn tag(&self, from: Option<&str>, voice: &str, text: &str) -> String {
        if let Some(t) = &self.replaces {
            return t.replace('/', "\\");
        }
        let own = new_tag(from, voice, text);
        match self.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            None => own,
            Some(n) if n.contains(['\\', '/']) => n.replace('/', "\\"),
            Some(n) => match own.rsplit_once('\\') {
                Some((dir, _)) => format!("{dir}\\{n}"),
                None => n.to_owned(),
            },
        }
    }

    /// The settings the kept sound gets beside its WAV, over what it has.
    /// The edits of the WAV before it are not the new one's, and neither are
    /// its words: `subtitle` is what the game shows, if anything.
    pub(super) fn settings(&self, old: &SoundDoc, replace: bool, mouth: Mouth, subtitle: Option<String>) -> SoundDoc {
        SoundDoc {
            class: (!replace).then(|| self.class.clone().unwrap_or_else(|| SPOKEN.to_owned())),
            replace,
            edits: Vec::new(),
            mouth,
            subtitle,
            ..old.clone()
        }
    }

    /// The mouth of the take in `wav`, which says `text`.
    pub(super) fn mouth(&self, wav: &[u8], text: &str) -> Result<Mouth, String> {
        let read = || {
            let wave = Wave::from_wav(wav).map_err(|e| format!("lip movement: {e}"))?;
            let ticks = lipsync::ticks(wave.frames(), wave.rate);
            Ok::<_, String>((wave, ticks))
        };
        match self.lips {
            Lips::Shut => Ok(Mouth::Keys(Default::default())),
            Lips::FromWords => {
                let (wave, ticks) = read()?;
                let keys = words::mouth(&wave, ticks, text);
                keys.map(Mouth::Keys).map_err(|e| format!("lip movement: {e}. Set Lips to From the sound to keep the line without them"))
            }
            Lips::FromSound => {
                let (wave, ticks) = read()?;
                let heard = mouth::hear(&wave, ticks, &MouthOptions::default()).map_err(|e| format!("lip movement: {e}"))?;
                Ok(Mouth::Keys(heard.keys))
            }
        }
    }
}

/// Who says `voice`'s lines: the announcer Fish Audio, everyone else this
/// Mac. Neither stands in for the other.
pub fn engine_of(voice: &str) -> Engine {
    if voice == ANNOUNCER { Engine::Fish } else { Engine::Clone }
}

/// Which take is being said.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Of {
    Take { draft: u64, n: usize },
    /// The first line of a voice that was just taught.
    First(String),
}

/// What ends the take that is being said.
#[derive(Default)]
struct Stop {
    asked: bool,
    stopper: Option<Stopper>,
}

/// A take that is being said, on its thread.
pub(super) struct Saying {
    of: Of,
    ask: Ask,
    stop: Arc<Mutex<Stop>>,
    handle: JoinHandle<Result<Pcm, VoiceError>>,
}

fn start(of: Of, ask: Ask) -> Result<Saying, VoiceError> {
    let stop = Arc::new(Mutex::new(Stop::default()));
    let (maker, req, slot) = (ask.maker.clone(), ask.req.clone(), stop.clone());
    let handle = std::thread::Builder::new()
        .name("voice-take".into())
        .spawn(move || {
            maker.take(&req, &|stopper| {
                let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
                s.stopper = stopper;
                // Stop came before there was anything to stop.
                if s.asked
                    && let Some(now) = s.stopper.take()
                {
                    now();
                }
            })
        })
        .map_err(|e| VoiceError::Io(format!("a thread for the take: {e}")))?;
    Ok(Saying { of, ask, stop, handle })
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Queues `takes` takes of the draft's text ([`How::takes`] when
    /// `None`), the same words said another way each. Asked again over takes
    /// that were said, they are new ones.
    pub fn new_line_generate(&mut self, id: u64, text: Option<&str>, takes: Option<usize>) -> Result<usize, VoiceError> {
        let (voice, text, how, again) = {
            let d = self.draft_of(id)?;
            if d.busy() {
                return Err(VoiceError::Busy("its takes are being said".into()));
            }
            if let Some(t) = text {
                d.text = t.trim().to_owned();
            }
            let Some(c) = d.character.clone() else {
                return Err(VoiceError::Invalid("pick the character first".into()));
            };
            let text = d.text.trim().to_owned();
            if text.is_empty() {
                return Err(VoiceError::Invalid("text: type the line, or write it with the assistant".into()));
            }
            if text.chars().count() > super::new_line::MAX_TEXT {
                return Err(VoiceError::Invalid(format!("text: over {} characters", super::new_line::MAX_TEXT)));
            }
            if let Some(n) = takes {
                d.how.takes = n.clamp(1, MAX_TAKES);
            }
            let again = d.takes.iter().any(|t| t.state == RowState::Done && t.text == text);
            (c, text, d.how.clone(), again)
        };
        let v = self
            .voice_status(&voice)
            .ok_or_else(|| VoiceError::Invalid(format!("no voice {voice}")))?;
        if !v.built {
            return Err(VoiceError::Setup(format!(
                "{} is not set up: voice.newline.setup builds the voice from your disc first",
                v.name
            )));
        }
        let engine = engine_of(&voice);
        self.voice_maker(engine).standing(&voice).say.map_err(VoiceError::Setup)?;
        let refs = match engine {
            Engine::Fish => Vec::new(),
            Engine::Clone => {
                let lines = dataset::read_manifest(&self.voices_dir().join(&voice).join(dataset::MANIFEST)).unwrap_or_default();
                match &how.like {
                    Some(like) => vec![dataset::pick_reference(&lines, Some(like))?.id.clone()],
                    None => references(&lines),
                }
            }
        };
        let first = if again { self.next_take_seed(id, &voice, &text) } else { 0 };
        let alike = how.like.is_some() && engine == Engine::Clone;
        let d = self.draft_of(id)?;
        d.takes = (0..how.takes)
            .map(|i| Take {
                n: i + 1,
                text: text.clone(),
                state: RowState::Queued,
                said: None,
                reference: (!refs.is_empty()).then(|| refs[i % refs.len()].clone()),
                speed: if alike { how.speed } else { (how.speed * PACES[i % PACES.len()]).clamp(SPEED_RANGE.0, SPEED_RANGE.1) },
                seed: first + if alike { i } else { i / PACES.len() } as u64,
            })
            .collect();
        d.picked = None;
        Ok(how.takes)
    }

    /// Starts a line beside the game sound `tag`, in the voice that says
    /// it, and shows it on the Voice screen. One that was started before
    /// and not kept is the one that is shown.
    pub fn new_line_beside(&mut self, tag: &str) -> Result<u64, VoiceError> {
        let voice = super::links::voice_of(tag).ok_or_else(|| VoiceError::Invalid(format!("no voice here says {tag}")))?;
        let nl = &mut self.voices.new_lines;
        let before = nl.drafts.iter().find(|d| d.from_tag.as_deref() == Some(tag) && d.character.as_deref() == Some(voice) && d.kept.is_empty()).map(|d| d.id);
        let id = match before {
            Some(id) => {
                nl.open = Some(id);
                id
            }
            None => self.new_line_start(Some(tag), Some(voice), "", "")?,
        };
        self.open_voice(voice);
        self.voices.pane = super::voices::Pane::Lines;
        Ok(id)
    }

    /// Queues takes for every line of `voice` that waits to be said: each
    /// draft with words and no take. How many lines; an error when none was
    /// queued and one was refused.
    pub fn new_line_say_all(&mut self, voice: &str) -> Result<usize, VoiceError> {
        let waiting: Vec<u64> = self
            .voices
            .new_lines
            .drafts
            .iter()
            .filter(|d| d.character.as_deref() == Some(voice) && !d.text.trim().is_empty())
            .filter(|d| !d.busy() && !d.takes.iter().any(|t| t.said.is_some()))
            .map(|d| d.id)
            .collect();
        let mut queued = 0;
        for id in waiting {
            match self.new_line_generate(id, None, None) {
                Ok(_) => queued += 1,
                Err(e) if queued == 0 => return Err(e),
                Err(e) => self.error(e.readable()),
            }
        }
        Ok(queued)
    }

    /// Starts a draft for each line of the text `lines`: a line of text
    /// each, or rows of `text,tag` or `voice,text,tag`. Everything is read
    /// before a draft is made; a row that names no voice is `voice`'s.
    pub fn new_lines_from(&mut self, voice: &str, lines: &str) -> Result<Vec<u64>, VoiceError> {
        let rows = super::new_line::parse_csv(lines).map_err(VoiceError::Invalid)?;
        if rows.is_empty() {
            return Err(VoiceError::Invalid("There is no line in it".into()));
        }
        if let Some(i) = rows.iter().position(|(_, t, _)| t.chars().count() > super::new_line::MAX_TEXT) {
            return Err(VoiceError::Invalid(format!("line {}: over {} characters", i + 1, super::new_line::MAX_TEXT)));
        }
        rows.iter()
            .map(|(who, text, tag)| self.new_line_start(tag.as_deref(), Some(who.as_deref().unwrap_or(voice)), "", text))
            .collect()
    }

    fn next_take_seed(&mut self, id: u64, voice: &str, text: &str) -> u64 {
        let mine = self
            .voices
            .new_lines
            .draft(id)
            .into_iter()
            .flat_map(|d| &d.takes)
            .filter(|t| t.text == text)
            .map(|t| t.seed + 1)
            .max()
            .unwrap_or(0);
        self.next_seed(voice, text).max(mine)
    }

    /// Says take `n` again, another way.
    pub fn new_line_retake(&mut self, id: u64, n: usize) -> Result<(), VoiceError> {
        let (voice, text) = {
            let d = self.draft_of(id)?;
            let t = d.take(n).ok_or_else(|| VoiceError::Invalid(format!("take {n}: not made yet")))?;
            if matches!(t.state, RowState::Queued | RowState::Running) {
                return Err(VoiceError::Busy("it is being said".into()));
            }
            (d.character.clone().unwrap_or_default(), t.text.clone())
        };
        let seed = self.next_take_seed(id, &voice, &text);
        if let Some(t) = self.draft_of(id)?.takes.iter_mut().find(|t| t.n == n) {
            t.seed = seed;
            t.state = RowState::Queued;
            t.said = None;
        }
        Ok(())
    }

    /// The draft gets one take: a line that was made before.
    pub(super) fn new_line_take_back(&mut self, id: u64, made: &Made) -> Result<(), VoiceError> {
        let voice = self.draft_of(id)?.character.clone().unwrap_or_default();
        let said = self.said_again(engine_of(&voice), &voice, &made.text, &made.file)?;
        let d = self.draft_of(id)?;
        d.how.like = made.like.clone();
        d.takes = vec![Take {
            n: 1,
            text: made.text.clone(),
            state: RowState::Done,
            said: Some(said),
            reference: made.like.clone(),
            speed: made.speed,
            seed: made.seed,
        }];
        d.picked = Some(1);
        Ok(())
    }

    /// Stops the takes: the one that is being said, and all that wait. The
    /// takes that are done stay. With `draft`, only that one's. How many
    /// were stopped.
    pub fn new_line_stop(&mut self, draft: Option<u64>) -> usize {
        let nl = &mut self.voices.new_lines;
        let mut stopped = 0;
        for d in nl.drafts.iter_mut().filter(|d| draft.is_none_or(|id| id == d.id)) {
            for t in d.takes.iter_mut().filter(|t| matches!(t.state, RowState::Queued | RowState::Running)) {
                t.state = RowState::Failed(STOPPED.into());
                stopped += 1;
            }
        }
        if draft.is_none() {
            for t in nl.setups.iter_mut().filter_map(|s| s.sample.as_mut()) {
                if matches!(t.state, RowState::Queued | RowState::Running) {
                    t.state = RowState::Failed(STOPPED.into());
                    stopped += 1;
                }
            }
        }
        let wanted = match nl.saying.as_ref().map(|s| &s.of) {
            Some(Of::Take { draft: d, .. }) => draft.is_none_or(|id| id == *d),
            Some(Of::First(_)) => draft.is_none(),
            None => false,
        };
        if wanted {
            nl.stop_saying();
        }
        stopped
    }

    fn take_mut(&mut self, of: &Of) -> Option<&mut Take> {
        let nl = &mut self.voices.new_lines;
        match of {
            Of::Take { draft, n } => nl.draft_mut(*draft)?.takes.iter_mut().find(|t| t.n == *n),
            Of::First(c) => nl.setups.iter_mut().find(|s| s.character == *c)?.sample.as_mut(),
        }
    }

    /// The takes that wait or are said.
    pub fn takes_left(&self) -> usize {
        let nl = &self.voices.new_lines;
        nl.setups
            .iter()
            .filter_map(|s| s.sample.as_ref())
            .chain(nl.drafts.iter().flat_map(|d| &d.takes))
            .filter(|t| matches!(t.state, RowState::Queued | RowState::Running))
            .count()
    }

    fn next_queued(&self) -> Option<Of> {
        let nl = &self.voices.new_lines;
        let waits = |t: &Take| t.state == RowState::Queued;
        nl.setups
            .iter()
            .find(|s| s.sample.as_ref().is_some_and(waits))
            .map(|s| Of::First(s.character.clone()))
            .or_else(|| {
                nl.drafts
                    .iter()
                    .find_map(|d| d.takes.iter().find(|t| waits(t)).map(|t| Of::Take { draft: d.id, n: t.n }))
            })
    }

    /// Moves the takes on: takes what the voice said, and asks for the next.
    /// True while there is more to do.
    pub(super) fn poll_takes(&mut self) -> bool {
        if let Some(s) = self.voices.new_lines.saying.take() {
            if !s.handle.is_finished() {
                self.voices.new_lines.saying = Some(s);
                return true;
            }
            let said = s
                .handle
                .join()
                .unwrap_or_else(|_| Err(VoiceError::Model("the voice broke off while it was speaking".into())));
            self.take_said(&s.of, s.ask, said, false);
            return self.takes_left() > 0;
        }
        let Some(of) = self.next_queued() else {
            return false;
        };
        let voice = match &of {
            Of::First(c) => c.clone(),
            Of::Take { draft, .. } => self.voices.new_lines.draft(*draft).and_then(|d| d.character.clone()).unwrap_or_default(),
        };
        let engine = engine_of(&voice);
        let Some(t) = self.take_mut(&of) else { return false };
        t.state = RowState::Running;
        let params = SayParams {
            text: t.text.clone(),
            voice: (engine == Engine::Clone).then(|| voice.clone()),
            engine,
            play: false,
            reference: t.reference.clone(),
            speed: (t.speed != 1.0).then_some(t.speed),
            seed: t.seed,
            ..SayParams::default()
        };
        let asked = self.voice_ask(params).and_then(|mut ask| match ask.kept.take() {
            Some(pcm) => Ok(Err((ask, pcm))),
            None => start(of.clone(), ask).map(Ok),
        });
        match asked {
            Ok(Ok(saying)) => self.voices.new_lines.saying = Some(saying),
            Ok(Err((ask, pcm))) => self.take_said(&of, ask, Ok(pcm), true),
            Err(e) => self.take_failed(&of, &e),
        }
        self.takes_left() > 0
    }

    fn take_failed(&mut self, of: &Of, e: &VoiceError) {
        if let Some(t) = self.take_mut(of).filter(|t| t.state == RowState::Running) {
            t.state = RowState::Failed(e.to_string());
        }
    }

    /// What the voice said to a take. A take that was stopped or dropped
    /// meanwhile keeps the words it was stopped with; what was said is on
    /// the voice's list all the same.
    fn take_said(&mut self, of: &Of, ask: Ask, raw: Result<Pcm, VoiceError>, cached: bool) {
        let maker = ask.maker.name();
        let fish = ask.engine() == Engine::Fish;
        let req = ask.req.clone();
        let said = match raw.and_then(|pcm| self.voice_said(ask, pcm, cached)) {
            Ok(said) => said,
            Err(e) => return self.take_failed(of, &e),
        };
        if let Of::Take { draft, .. } = of {
            let d = self.voices.new_lines.draft(*draft);
            let voice = if fish { ANNOUNCER.to_owned() } else { req.voice.clone() };
            let beside = d.and_then(|d| d.from_tag.clone());
            let what = Making {
                voice: &voice,
                text: &req.text,
                speed: req.speed,
                seed: req.seed,
                like: req.reference.as_deref(),
                maker,
                beside: beside.as_deref(),
            };
            if let Err(why) = self.made_add(&what, &said) {
                self.error(format!("The take was made, but not written on the voice's list: {why}"));
            }
        }
        if let Some(t) = self.take_mut(of).filter(|t| t.state == RowState::Running) {
            t.said = Some(said);
            t.state = RowState::Done;
        }
    }
}

impl super::new_line::NewLines {
    /// Ends the take that is being said.
    fn stop_saying(&mut self) {
        if let Some(s) = &self.saying {
            let mut stop = s.stop.lock().unwrap_or_else(|e| e.into_inner());
            stop.asked = true;
            if let Some(now) = stop.stopper.take() {
                now();
            }
        }
    }
}

impl Draft {
    /// The tag its kept take gets.
    pub fn tag(&self) -> String {
        self.becomes.tag(self.from_tag.as_deref(), self.character.as_deref().unwrap_or(""), &self.text)
    }

    /// The take Space plays and Return keeps: the picked one, or the first
    /// that was said.
    pub fn front(&self) -> Option<&Take> {
        self.picked
            .and_then(|n| self.take(n))
            .or_else(|| self.takes.iter().find(|t| t.state == RowState::Done))
            .or_else(|| self.takes.first())
    }
}

/// The path of `file` inside the package folder `dir`.
pub(super) fn inside(dir: &Path, file: &Path) -> Result<String, String> {
    file.strip_prefix(dir)
        .map_err(|_| format!("{} is not in {}", file.display(), dir.display()))
        .map(hostfs::slash_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_line_goes_beside_its_sound_under_the_name_it_is_given() {
        let from = Some(r"sound\dialog\levels\lake\l_gate_005_cor");
        let mut becomes = Becomes::default();
        assert!(becomes.tag(from, "cortana", "Hold on.").starts_with(r"sound\dialog\levels\lake\cortana_new_hold_on_"));
        becomes.name = Some("l_gate_010_cor".into());
        assert_eq!(becomes.tag(from, "cortana", "Hold on."), r"sound\dialog\levels\lake\l_gate_010_cor");
        becomes.name = Some("sound/dialog/mine/a".into());
        assert_eq!(becomes.tag(from, "cortana", "Hold on."), r"sound\dialog\mine\a");
        becomes.replaces = Some(r"sound\dialog\levels\lake\l_gate_005_cor".into());
        assert_eq!(becomes.tag(None, "cortana", "Hold on."), r"sound\dialog\levels\lake\l_gate_005_cor");
    }

    #[test]
    fn a_line_in_place_of_another_keeps_that_ones_class() {
        let becomes = Becomes { class: Some("cinematic_dialog".into()), ..Becomes::default() };
        let old = SoundDoc { distance: Some([1.0, 9.0]), subtitle: Some("Wait.".into()), ..SoundDoc::default() };
        let new = becomes.settings(&old, false, Mouth::default(), Some("Hold on.".into()));
        assert_eq!(new.class.as_deref(), Some("cinematic_dialog"));
        assert_eq!(new.distance, Some([1.0, 9.0]), "what else it was set to stays");
        assert_eq!(new.subtitle.as_deref(), Some("Hold on."));
        let instead = becomes.settings(&old, true, Mouth::default(), None);
        assert!(instead.replace && instead.class.is_none());
        assert_eq!(instead.subtitle, None, "the words before were the old line's");
        assert_eq!(Becomes::default().settings(&old, false, Mouth::default(), None).class.as_deref(), Some(SPOKEN));
    }

    #[test]
    fn the_announcer_is_fish_audios_and_every_other_voice_is_this_macs() {
        assert_eq!(engine_of(ANNOUNCER), Engine::Fish);
        assert_eq!(engine_of("cortana"), Engine::Clone);
    }
}
