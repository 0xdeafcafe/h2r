//! The person's devices as the app has them: what is known of them
//! ([`Board`]), where Play goes, and who does what is asked
//! (docs/apps/studio/design/devices.md). The page, the toolbar and the API
//! read the one and ask through [`App::ask_device`], so each can do what the
//! others can.

use std::collections::BTreeMap;
use std::time::Instant;

use content::campaign_list::LevelInfo;
use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::app::kept::Kept;
use crate::app::shell::{LinkPage, Page};
pub(crate) mod stand_in;
pub(crate) mod told;

use crate::devices::{Ask, Board, Device, Kind, Live, Play, Reach, Run, Sends, SetUp};

/// What finds the devices, sends the game and follows it. It is taken out of
/// the app while it works, so it can read and change the rest of it.
pub trait Machine {
    /// Begins what is asked, or says why it can't. It must not wait for a
    /// device: what comes of it is in a later [`Board`].
    fn ask(&mut self, app: &mut App, ask: &Ask) -> Result<(), String>;

    /// Once a frame: what is new goes in `board`.
    fn poll(&mut self, app: &mut App, board: &mut Board);
}

/// Where Play goes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Goes {
    /// The device's id; nothing for this computer.
    pub(crate) device: Option<String>,
    /// What it was called then, for as long as it is not found.
    pub(crate) name: String,
}

/// A walk that was asked for on a device: the player is put there once the
/// level runs on it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Walk {
    pub(crate) device: String,
    /// Where the camera was when it was asked for.
    pub(crate) at: [f32; 3],
    /// The level was seen on its way there.
    pub(crate) begun: bool,
    /// Since when it is waited for: the run at first, then the game.
    pub(crate) since: Instant,
}

/// Said where nothing can follow a device.
const NOBODY: &str = "ick can't reach devices here";

/// A computer and setup readings supplied by an isolated tour.
pub(crate) struct TourDevices {
    pub computer: &'static str,
    pub setup_team: Option<&'static str>,
    pub setup_log: &'static [(&'static str, &'static str)],
    pub ticked: &'static [&'static str],
}

pub struct Hub {
    pub(crate) tour: Option<TourDevices>,
    pub board: Board,
    machine: Option<Box<dyn Machine>>,
    goes: Kept<Goes>,
    /// By the kind's key.
    sends: Kept<BTreeMap<String, Sends>>,
    /// The device the page shows.
    pub(crate) picked: Option<String>,
    /// The page is asked to show what can be added.
    pub(crate) adds: bool,
    /// The device being inspected, independent of the Play destination.
    pub(crate) performance: Option<String>,
    pub(crate) inspect: Option<String>,
    /// The device whose game the page last drew a picture of, and when.
    pub(crate) looked: Option<(String, Instant)>,
    /// The device a mission was started on, and the mission. It is played
    /// again with each new start there, until its game has ended or that
    /// device was sent something else.
    pub(crate) mission: Option<(String, Box<LevelInfo>)>,
    pub(crate) walk: Option<Walk>,
    /// An Apple TV is being paired with the Devices page in front.
    pub(crate) pairs: bool,
}

impl Default for Hub {
    fn default() -> Self {
        Self { tour: None, board: Board::default(), machine: None, goes: Kept::named("play-on.json"), sends: Kept::named("device-sends.json"), picked: None, adds: false, performance: None, inspect: None, looked: None, mission: None, walk: None, pairs: false }
    }
}

impl Hub {
    pub fn set_machine(&mut self, machine: Box<dyn Machine>) {
        self.machine = Some(machine);
    }

    pub(crate) fn has_machine(&self) -> bool {
        self.machine.is_some()
    }

    /// What goes to a device of `kind`, and who signs it.
    pub fn sends(&self, kind: Kind) -> Sends {
        self.sends.now().get(kind.key()).cloned().unwrap_or_default()
    }

    pub(crate) fn set_sends(&mut self, kind: Kind, sends: Sends) -> Result<(), String> {
        let change = self.sends.change(|all| {
            all.insert(kind.key().to_owned(), sends);
        });
        change.map_err(|e| format!("It is not kept: {e}"))
    }

    pub(crate) fn goes(&self) -> &Goes {
        self.goes.now()
    }

    /// The device Play goes to, when it is one that is listed.
    pub(crate) fn target(&self) -> Option<&Device> {
        self.board.device(self.goes().device.as_deref()?)
    }

    /// The headset a VR test would go to: the one Play goes to or the one
    /// picked, else one that is here, else one that was.
    pub(crate) fn headset(&self) -> Option<&Device> {
        let quest = |d: &&Device| d.kind == Kind::Quest;
        let picked = self.picked.as_deref().and_then(|id| self.board.device(id));
        let all = || self.board.devices.iter().filter(quest);
        self.target().filter(quest).or(picked.filter(quest)).or_else(|| all().find(|d| d.reach.here())).or_else(|| all().next())
    }

    /// What is called where Play goes, or nothing for this computer.
    pub(crate) fn target_name(&self) -> Option<&str> {
        let goes = self.goes();
        goes.device.as_ref()?;
        Some(self.target().map_or(goes.name.as_str(), |d| d.name.as_str()))
    }

    /// The game that runs where Play goes.
    pub(crate) fn target_live(&self) -> Option<&Live> {
        self.board.live(self.goes().device.as_deref()?)
    }

    /// The game runs where Play goes, or is on its way there.
    pub(crate) fn target_busy(&self) -> bool {
        self.goes().device.as_deref().is_some_and(|id| self.under_way(id).is_some() || self.board.live(id).is_some())
    }

    /// Why Play can't go to the device it goes to now, for its menu row and
    /// its tool; [`Self::play_off`] says it with the device's name.
    pub(crate) fn goes_off(&self) -> Option<&'static str> {
        let Some(device) = self.target() else { return Some("That device is not found. Pick another beside Play, or look for it on the Devices page") };
        self.play_off(device)?;
        Some(match device.reach {
            _ if device.never.is_some() => "Nothing can be played on that device from here",
            _ if self.under_way(&device.id).is_some() => "The game is on its way there",
            Reach::Untrusted => "That device is not set up yet. The Devices page goes through it",
            _ => "That device is not here. Turn it on, and connect it to this network or with a cable",
        })
    }

    /// The device the page shows: the one picked, else where Play goes, else
    /// one that does something, else the first that is here.
    pub(crate) fn shown(&self) -> Option<&Device> {
        let board = &self.board;
        let picked = self.picked.as_deref().and_then(|id| board.device(id));
        picked
            .or_else(|| self.target())
            .or_else(|| board.live.first().and_then(|l| board.device(&l.device)))
            .or_else(|| board.runs.first().and_then(|r| board.device(&r.device)))
            .or_else(|| board.devices.iter().find(|d| d.reach.here()))
            .or_else(|| board.devices.first())
    }

    /// The run of `id` that is still under way.
    pub(crate) fn under_way(&self, id: &str) -> Option<&Run> {
        self.board.run(id).filter(|r| !r.failed())
    }

    /// Why the game can't be played on `device` now; nothing when it can.
    /// One that sleeps or is locked is no refusal: the run asks for it.
    /// The person has not linked it with this computer yet.
    pub(crate) fn unlinked(&self, device: &str) -> bool {
        self.board.unlinked.iter().any(|id| id == device)
    }

    pub(crate) fn play_off(&self, device: &Device) -> Option<String> {
        if let Some(never) = &device.never {
            return Some(never.clone());
        }
        if self.under_way(&device.id).is_some() {
            return Some(format!("The game is on its way to {}", device.name));
        }
        match device.reach {
            Reach::Untrusted if told::unpaired(device) => Some(format!("{} is not paired yet. Pair it on the Devices page first", device.name)),
            Reach::Untrusted => Some(format!("{} has not agreed to {} yet. Set it up first", device.name, host_shell::words::this_computer())),
            Reach::Away(_) => Some(format!("{} is not here. Turn it on, and connect it to this network or with a cable", device.name)),
            _ => None,
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Asks for something with a device. The answer is in the board later;
    /// what can't be asked is refused now.
    pub fn ask_device(&mut self, ask: &Ask) -> Result<(), String> {
        if let Ask::Play { device, .. } = ask {
            let of = self.devices.board.device(device).ok_or("That device is not listed any more")?;
            if let Some(why) = self.devices.play_off(of) {
                return Err(why);
            }
        }
        let Some(mut machine) = self.devices.machine.take() else { return Err(NOBODY.to_owned()) };
        let done = machine.ask(self, ask);
        self.devices.machine.get_or_insert(machine);
        if let (Ok(()), Ask::Play { device, play }) = (&done, ask)
            && (*play == Play::Game || *play == Play::Front && self.mission_on(device).is_none())
        {
            self.devices.mission.take_if(|(on, _)| on == device);
        }
        done
    }

    /// The mission the open level is played as on `device`.
    pub(crate) fn mission_on(&self, device: &str) -> Option<&LevelInfo> {
        let (on, mission) = self.devices.mission.as_ref()?;
        let open = self.session.map_name()?;
        (on == device && mission.map.eq_ignore_ascii_case(open)).then_some(mission.as_ref())
    }

    /// Once a frame, with the other jobs.
    pub(crate) fn poll_devices(&mut self) {
        let Some(mut machine) = self.devices.machine.take() else { return };
        let mut board = std::mem::take(&mut self.devices.board);
        machine.poll(self, &mut board);
        // The code is typed on the Devices page. Whoever leaves that types
        // none, so the Apple TV is told; one asked for by an agent goes on.
        let pairs = board.set_up.as_ref().is_some_and(SetUp::pairs);
        let there = self.front_page() == Page::Link(LinkPage::Devices);
        if pairs && self.devices.pairs && !there {
            // It is over already when it can't be ended.
            let _ = machine.ask(self, &Ask::StopPair);
        }
        self.devices.pairs = pairs && there;
        // A run that failed may be tried again.
        self.devices.mission.take_if(|(on, _)| board.run(on).is_none() && board.live(on).is_none());
        self.devices.board = board;
        self.devices.machine.get_or_insert(machine);
    }

    /// Play goes to this device from now on, or to this computer.
    pub(crate) fn play_on(&mut self, device: Option<&str>) -> Result<(), String> {
        let goes = match device {
            None => Goes::default(),
            Some(id) => {
                let of = self.devices.board.device(id).ok_or("That device is not listed any more")?;
                if let Some(never) = &of.never {
                    return Err(never.clone());
                }
                Goes { device: Some(id.to_owned()), name: of.name.clone() }
            }
        };
        self.devices.goes.change(|now| *now = goes).map_err(|e| format!("It is not kept: {e}"))
    }

    /// What Play sends to `device`: the tag in front where the game runs
    /// there already and can show it, else the level that is open, else the
    /// game from its own start. An Xbox takes the game as a whole.
    pub(crate) fn what_plays(&self, device: &str) -> Play {
        if self.devices.board.device(device).is_some_and(|d| d.kind == Kind::Xbox) {
            return Play::Game;
        }
        match self.front_tag_doc() {
            Some(tag) if self.devices.board.live(device).is_some_and(|l| l.edits) => Play::Tag(tag.0),
            _ if self.session.map_name().is_some() => Play::Front,
            _ => Play::Game,
        }
    }

    /// Sends what is in front to where Play goes. `None` when that is this
    /// computer, which plays it itself.
    pub(crate) fn play_there(&mut self, play: Play) -> Option<Result<String, String>> {
        let goes = self.devices.goes();
        let device = goes.device.clone()?;
        let name = goes.name.clone();
        if self.devices.board.device(&device).is_none() {
            return Some(Err(format!("{name} is not found. Look for it on the Devices page, or pick another")));
        }
        Some(self.ask_device(&Ask::Play { device, play }).map(|()| name))
    }
}
