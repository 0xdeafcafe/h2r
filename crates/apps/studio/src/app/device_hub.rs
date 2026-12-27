//! The person's devices as the app has them: what is known of them
//! ([`Board`]), where Play goes, and who does what is asked
//! (docs/apps/studio/design/devices.md). The page, the toolbar and the API
//! read the one and ask through [`App::ask_device`], so each can do what the
//! others can.

use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::app::kept::Kept;
use crate::devices::{Ask, Board, Device, Play, Run};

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

/// Said where nothing can follow a device.
const NOBODY: &str = "ick can't reach devices here";

pub struct Hub {
    pub board: Board,
    machine: Option<Box<dyn Machine>>,
    goes: Kept<Goes>,
    /// The device the page shows.
    pub(crate) picked: Option<String>,
}

impl Default for Hub {
    fn default() -> Self {
        Self { board: Board::default(), machine: None, goes: Kept::named("play-on.json"), picked: None }
    }
}

impl Hub {
    pub fn set_machine(&mut self, machine: Box<dyn Machine>) {
        self.machine = Some(machine);
    }

    pub(crate) fn has_machine(&self) -> bool {
        self.machine.is_some()
    }

    pub(crate) fn goes(&self) -> &Goes {
        self.goes.now()
    }

    /// The device Play goes to, when it is one that is listed.
    pub(crate) fn target(&self) -> Option<&Device> {
        self.board.device(self.goes().device.as_deref()?)
    }

    /// What is called where Play goes, or nothing for this computer.
    pub(crate) fn target_name(&self) -> Option<&str> {
        let goes = self.goes();
        goes.device.as_ref()?;
        Some(self.target().map_or(goes.name.as_str(), |d| d.name.as_str()))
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
    pub(crate) fn play_off(&self, device: &Device) -> Option<String> {
        if let Some(never) = &device.never {
            return Some(never.clone());
        }
        if self.under_way(&device.id).is_some() {
            return Some(format!("The game is on its way to {}", device.name));
        }
        match device.reach {
            crate::devices::Reach::Untrusted => Some(format!("{} has not agreed to this computer yet. Set it up first", device.name)),
            crate::devices::Reach::Away(_) => Some(format!("{} is not here. Turn it on, and connect it to this network or with a cable", device.name)),
            _ => None,
        }
    }
}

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
        done
    }

    /// Once a frame, with the other jobs.
    pub(crate) fn poll_devices(&mut self) {
        let Some(mut machine) = self.devices.machine.take() else { return };
        let mut board = std::mem::take(&mut self.devices.board);
        machine.poll(self, &mut board);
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
