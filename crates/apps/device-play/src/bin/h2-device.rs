//! `cargo xtask device`: a person's own devices from a terminal, by the same
//! machinery as ick's Devices page (docs/apps/device-play/device-play.md,
//! "From a terminal"). It runs wherever the project builds, with no shell.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use device_play::board::{
    Ask, Board, Code, Device, Kind, Met, Need, Play, Reach, Sends, Stage, Stands, Trouble,
};
use device_play::build::Job;
use device_play::content::Hashes;
use device_play::driver;
use device_play::machine::{Config, Machine};
use device_play::remedy;
use device_play::run::{Front, What};
use device_play::tools::Stop;

const USAGE: &str = "\
cargo xtask device <command>

  list                       the devices that are here, and those that were
  setup KIND [NEED [TYPED]]  what KIND needs before the first game; with NEED,
                             does that step
  build KIND                 builds the app, and puts it nowhere
  play DEVICE [level=NAME] [clean=1] [stay=0]
                             does what is stale of build, install and copy,
                             starts the game and shows its log until Ctrl-C,
                             which leaves the game running
  crashes DEVICE             the times the game ended by itself there

KIND is iphone, ipad, apple-tv, quest or xbox. DEVICE is a name or an id from
`list`, or a KIND when one of it is here.
Everywhere: iso= mappack= halo1= halo3= (disc images), team= (Apple), keys=
(the folder of the Xbox key).";

/// Between two looks at what is new.
const BEAT: Duration = Duration::from_millis(100);

#[derive(Debug, PartialEq, Eq)]
enum Does {
    List,
    SetUp {
        kind: Kind,
        need: Option<Need>,
        typed: String,
    },
    Build(Kind),
    Play {
        device: String,
        level: Option<String>,
        clean: bool,
        stay: bool,
    },
    Crashes(String),
}

fn kind(word: &str) -> Result<Kind, String> {
    let word = if word == "tvos" { "apple-tv" } else { word };
    Kind::of_key(word).ok_or_else(|| {
        format!("{word} is no kind of device: iphone, ipad, apple-tv, quest or xbox")
    })
}

fn yes(value: &str) -> Result<bool, String> {
    match value {
        "1" | "true" => Ok(true),
        "0" | "false" => Ok(false),
        _ => Err(format!("{value} is neither 1 nor 0")),
    }
}

fn read(args: &[String]) -> Result<(Does, Sends), String> {
    let (mut sends, mut plain) = (Sends::default(), Vec::new());
    let (mut level, mut clean, mut stay) = (None, false, true);
    for arg in args {
        let Some((key, value)) = arg.split_once('=') else {
            plain.push(arg.as_str());
            continue;
        };
        let value = value.to_owned();
        match key {
            "iso" => sends.iso = value,
            "mappack" => sends.mappack = value,
            "halo1" => sends.halo1 = value,
            "halo3" => sends.halo3 = value,
            "team" => sends.team = value,
            "keys" => sends.xbox_keys = value,
            "level" => level = Some(value),
            "clean" => clean = yes(&value)?,
            "stay" => stay = yes(&value)?,
            _ => return Err(format!("there is no {key}=")),
        }
    }
    let does = match plain.as_slice() {
        ["list"] => Does::List,
        ["setup", of] => Does::SetUp {
            kind: kind(of)?,
            need: None,
            typed: String::new(),
        },
        ["setup", of, need, typed @ ..] if typed.len() < 2 => {
            let need =
                Need::of_key(need).ok_or_else(|| format!("{need} is no step of a set-up"))?;
            Does::SetUp {
                kind: kind(of)?,
                need: Some(need),
                typed: typed.first().copied().unwrap_or_default().to_owned(),
            }
        }
        ["build", of] => Does::Build(kind(of)?),
        ["play", device] => Does::Play {
            device: (*device).to_owned(),
            level,
            clean,
            stay,
        },
        ["crashes", device] => Does::Crashes((*device).to_owned()),
        _ => return Err(USAGE.to_owned()),
    };
    Ok((does, sends))
}

/// The device a person means: by its id or name, or the only one of a kind.
fn pick<'a>(all: &'a [Device], word: &str) -> Result<&'a Device, String> {
    if let Some(device) = all
        .iter()
        .find(|d| d.id == word || d.name.eq_ignore_ascii_case(word))
    {
        return Ok(device);
    }
    let of = kind(word).map_err(|_| format!("{word} is not here. `list` has those that are"))?;
    let here: Vec<&Device> = all
        .iter()
        .filter(|d| d.kind == of && !matches!(d.reach, Reach::Away(_)))
        .collect();
    match here.as_slice() {
        [one] => Ok(one),
        [] => Err(format!(
            "No {} is here. `setup {}` says what it needs",
            of.words(),
            of.key()
        )),
        more => {
            let names: Vec<&str> = more.iter().map(|d| d.name.as_str()).collect();
            Err(format!(
                "{} are here. Say which by its name",
                names.join(", ")
            ))
        }
    }
}

fn reach(reach: Reach) -> &'static str {
    match reach {
        Reach::Usb => "on a cable",
        Reach::Network => "on the network",
        Reach::Asleep => "asleep",
        Reach::Locked => "locked",
        Reach::Untrusted => "not set up yet",
        Reach::Away(_) => "not here",
    }
}

fn told(trouble: &Trouble) -> String {
    let mut out = format!("{}. {}.", trouble.what, trouble.todo);
    if !trouble.said.trim().is_empty() {
        out.push_str("\n\n");
        out.push_str(trouble.said.trim());
    }
    out
}

struct Desk {
    machine: Machine,
    board: Board,
    sends: Sends,
}

impl Desk {
    fn ask(&mut self, ask: &Ask, what: Option<What>) -> Result<(), String> {
        let sends = self.sends.clone();
        self.machine.ask(ask, what, &|_| sends.clone())
    }

    fn poll(&mut self) {
        let sends = self.sends.clone();
        self.machine.poll(&mut self.board, &|_| sends.clone());
    }

    /// Follows the board until `is` holds of it.
    fn until(&mut self, mut is: impl FnMut(&Board) -> bool) {
        loop {
            self.poll();
            if is(&self.board) {
                return;
            }
            thread::sleep(BEAT);
        }
    }

    /// [`Self::until`] with somebody at the terminal, who types the code of
    /// an Apple TV when it asks.
    fn until_typed(&mut self, asks: &mut Option<String>, mut is: impl FnMut(&Board, &mut Option<String>) -> bool) {
        loop {
            self.poll();
            if is(&self.board, asks) {
                return;
            }
            let Some(words) = asks.take() else {
                thread::sleep(BEAT);
                continue;
            };
            println!("{words}. Type it, or nothing to stop:");
            let mut line = String::new();
            let read = std::io::stdin().read_line(&mut line);
            let ask = match Code::typed(&line) {
                _ if read.is_err() || line.trim().is_empty() => Ask::StopPair,
                Ok(code) => Ask::Code { code },
                Err(why) => {
                    println!("{why}");
                    continue;
                }
            };
            if let Err(why) = self.ask(&ask, None) {
                println!("{why}");
            }
            // It says that it asks until it has heard the answer.
            self.until(|b| b.set_up.as_ref().is_none_or(|s| !matches!(s.met(Need::PairCode), Some(Met::Asks(_)))));
        }
    }

    fn look(&mut self) -> Result<(), String> {
        self.ask(&Ask::Look, None)?;
        self.until(|b| b.looked && !b.looks);
        Ok(())
    }

    fn list(&mut self) -> Result<(), String> {
        self.look()?;
        for d in &self.board.devices {
            println!(
                "{:<24} {:<22} {:<16} {}",
                d.name,
                if d.model.is_empty() {
                    d.kind.words()
                } else {
                    &d.model
                },
                if (d.kind, d.reach) == (Kind::AppleTv, Reach::Untrusted) {
                    "not paired yet"
                } else {
                    reach(d.reach)
                },
                d.id
            );
        }
        for (kind, trouble) in &self.board.blind {
            println!("{}: {}. {}.", kind.words(), trouble.what, trouble.todo);
        }
        Ok(())
    }

    fn set_up(&mut self, kind: Kind, need: Option<Need>, typed: String) -> Result<(), String> {
        self.look()?;
        self.ask(&Ask::SetUp { kind }, None)?;
        let ready = |b: &Board| {
            b.set_up.as_ref().is_some_and(|s| {
                !s.needs
                    .iter()
                    .any(|(_, m)| matches!(m, Met::Looking | Met::Doing(_) | Met::Asks(_)))
            })
        };
        self.until(ready);
        if let Some(need) = need {
            if !Need::of(kind).contains(&need) {
                return Err(format!("An {} has no step {}", kind.words(), need.key()));
            }
            self.board.set_up = None;
            if need == Need::PairCode && !typed.is_empty() {
                return Err("The Apple TV shows its code once it is asked to pair. Leave the code out: it is asked for here".to_owned());
            }
            self.ask(&Ask::Need { kind, need, typed }, None)?;
            let mut last = String::new();
            let mut asks = None;
            self.until_typed(&mut asks, |b, asks| {
                *asks = b.set_up.as_ref().and_then(|s| match s.met(Need::PairCode) {
                    Some(Met::Asks(words)) => Some(words.clone()),
                    _ => None,
                });
                let doing = b
                    .set_up
                    .iter()
                    .flat_map(|s| &s.needs)
                    .find_map(|(_, m)| match m {
                        Met::Doing(words) => Some(words),
                        _ => None,
                    });
                if let Some(words) = doing.filter(|w| **w != last) {
                    println!("{words}");
                    last.clone_from(words);
                }
                ready(b)
            });
        }
        let Some(now) = &self.board.set_up else {
            return Ok(());
        };
        for (need, met) in &now.needs {
            let words = match met {
                Met::Yes(words) => words.clone(),
                Met::Never(why) => format!("can't be done: {why}"),
                Met::Unseen => "can't be seen from here".to_owned(),
                Met::No | Met::Looking | Met::Doing(_) | Met::Asks(_) => format!(
                    "to do: cargo xtask device setup {} {}{}",
                    kind.key(),
                    need.key(),
                    if need.typed() { " TYPED" } else { "" }
                ),
            };
            println!("{:<16} {words}", need.key());
        }
        now.trouble.as_ref().map_or(Ok(()), |t| Err(told(t)))
    }

    fn play(
        &mut self,
        word: &str,
        level: Option<String>,
        clean: bool,
        stay: bool,
    ) -> Result<(), String> {
        self.look()?;
        let device = pick(&self.board.devices, word)?.clone();
        let id = device.id.clone();
        if clean {
            self.ask(&Ask::Clean { device: id.clone() }, None)?;
        }
        let what = match level {
            Some(level) => What::Front(Front {
                words: level.clone(),
                level,
                ..Front::default()
            }),
            None => What::Game,
        };
        self.ask(
            &Ask::Play {
                device: id.clone(),
                play: Play::Game,
            },
            Some(what),
        )?;
        let mut last = String::new();
        self.until(|b| {
            let Some(run) = b.run(&id) else { return true };
            if let Some(step) = run.at() {
                let share = match step.stands {
                    Stands::Now {
                        share: Some(share), ..
                    } => format!(" {:.0}%", share * 100.0),
                    _ => String::new(),
                };
                let line = format!("{:<8} {}{share}", step.stage.key(), step.now);
                if line != last {
                    println!("{line}");
                    last = line;
                }
            }
            run.failed()
        });
        if let Some(trouble) = self.board.run(&id).and_then(|r| r.trouble.as_ref()) {
            return Err(told(trouble));
        }
        println!("The game runs on {}", device.name);
        if let Some(socket) = self.machine.socket(&id) {
            println!("Its agent API: h2 agent --socket {}", socket.display());
        }
        let mut next = 0;
        while stay {
            self.poll();
            let Some(live) = self.board.live(&id) else {
                return self
                    .board
                    .run(&id)
                    .and_then(|r| r.trouble.as_ref())
                    .map_or(Ok(()), |t| Err(told(t)));
            };
            // The oldest lines go: what was missed is not counted.
            let from = usize::try_from(next.max(live.first) - live.first).unwrap_or(usize::MAX);
            for line in live.log.iter().skip(from) {
                println!("{:>8.1} {}: {}", line.at_s, line.from, line.words);
            }
            next = live.first + live.log.len() as u64;
            thread::sleep(BEAT);
        }
        Ok(())
    }

    fn crashes(&mut self, word: &str) -> Result<(), String> {
        self.look()?;
        let device = pick(&self.board.devices, word)?.clone();
        self.ask(
            &Ask::Read {
                device: device.id.clone(),
            },
            None,
        )?;
        self.until(|b| b.crashes.iter().any(|(id, _)| *id == device.id));
        let all = self.board.crashes(&device.id);
        if all.is_empty() {
            println!("The game did not end by itself on {}", device.name);
        }
        for crash in all {
            println!("{}\n{}", crash.what, crash.said);
            for frame in &crash.frames {
                println!("    {} {}", frame.name, frame.place);
            }
            if let Some(why) = &crash.unnamed {
                println!("    No names: {why}");
            }
        }
        Ok(())
    }
}

/// Builds with no device: the app is the same for each of a kind.
fn build(config: &Config, kind: Kind, sends: &Sends) -> Result<(), String> {
    let driver = driver::of(kind).ok_or("The Xbox's app is built by `just xbox`")?;
    let device = Device {
        id: String::new(),
        name: kind.words().to_owned(),
        kind,
        model: String::new(),
        code: String::new(),
        os: String::new(),
        reach: Reach::Away(None),
        holds: Default::default(),
        never: None,
    };
    let (stop, hashes) = (Stop::default(), Hashes::open(&config.places.work));
    let job = Job {
        tools: &*config.tools,
        stop: &stop,
        places: &config.places,
        hashes: &hashes,
        device: &device,
        sends,
        clean: false,
        told: &|line, _| println!("{line}"),
        log: &|_| {},
    };
    let said = |fail| told(&remedy::trouble(kind, &device.name, Stage::Build, &fail));
    let app = driver.build(&job).map_err(said)?;
    println!("{}", app.path.display());
    Ok(())
}

fn go(args: &[String]) -> Result<(), String> {
    let (does, sends) = read(args)?;
    let root = std::env::current_dir().map_err(|e| e.to_string())?;
    let root = root
        .ancestors()
        .find(|dir| dir.join("crates/apps/device-play").is_dir())
        .map(PathBuf::from);
    let root = root.ok_or("Run it in the project's folder")?;
    let data = content::store::default_data_root();
    let config = Config::here(root, data, Arc::new(|| {}));
    if let Does::Build(kind) = does {
        return build(&config, kind, &sends);
    }
    let mut desk = Desk {
        machine: Machine::new(config),
        board: Board::default(),
        sends,
    };
    match does {
        Does::List => desk.list(),
        Does::SetUp { kind, need, typed } => desk.set_up(kind, need, typed),
        Does::Play {
            device,
            level,
            clean,
            stay,
        } => desk.play(&device, level, clean, stay),
        Does::Crashes(device) => desk.crashes(&device),
        Does::Build(_) => unreachable!("done above"),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match go(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(line: &str) -> Result<(Does, Sends), String> {
        read(
            &line
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn a_line_says_what_is_done_and_with_what() {
        let (does, sends) = said("play quest level=lockout iso=/d/h2.iso clean=1").unwrap();
        let play = Does::Play {
            device: "quest".into(),
            level: Some("lockout".into()),
            clean: true,
            stay: true,
        };
        assert_eq!((does, sends.iso.as_str()), (play, "/d/h2.iso"));
        let (does, _) = said("setup xbox address 192.0.2.4").unwrap();
        assert_eq!(
            does,
            Does::SetUp {
                kind: Kind::Xbox,
                need: Some(Need::Address),
                typed: "192.0.2.4".into()
            }
        );
        assert_eq!(said("build tvos").unwrap().0, Does::Build(Kind::AppleTv));
        assert!(said("play quest lvl=lockout").unwrap_err().contains("lvl="));
        assert!(said("play quest clean=maybe").is_err());
        assert_eq!(said("").unwrap_err(), USAGE);
    }

    #[test]
    fn a_kind_is_enough_when_one_of_it_is_here() {
        let device = |id: &str, name: &str, reach| Device {
            id: id.into(),
            name: name.into(),
            kind: Kind::Quest,
            model: String::new(),
            code: String::new(),
            os: String::new(),
            reach,
            holds: Default::default(),
            never: None,
        };
        let mut all = vec![
            device("1", "Loft", Reach::Usb),
            device("2", "Den", Reach::Away(None)),
        ];
        assert_eq!(pick(&all, "quest").unwrap().id, "1");
        assert_eq!(pick(&all, "den").unwrap().id, "2");
        assert!(pick(&all, "xbox").unwrap_err().contains("setup xbox"));
        assert!(pick(&all, "kitchen").unwrap_err().contains("not here"));
        all[1].reach = Reach::Network;
        assert!(pick(&all, "quest").unwrap_err().contains("Loft, Den"));
    }
}
