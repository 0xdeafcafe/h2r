//! The devices that are here.

use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::apple::{self, Listed};
use crate::board::{Device, Holds, Kind, Mend, Need, Reach, Trouble};
use crate::build::{Job, Places};
use crate::content::Hashes;
use crate::driver;
use crate::kept::Memory;
use crate::quest;
use crate::tools::{Fail, Stop, Tools};

/// What a look found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub devices: Vec<Device>,
    pub apple: Vec<Listed>,
    /// What could not be looked for.
    pub blind: Vec<(Kind, Trouble)>,
}

/// Where an Xbox in Developer Mode answers.
const PORTAL: u16 = 11443;

pub fn look(
    tools: &dyn Tools,
    stop: &Stop,
    places: &Places,
    hashes: &Hashes,
    memory: &Memory,
    sends: &dyn Fn(Kind) -> crate::board::Sends,
) -> Found {
    let mut found = Found::default();
    if cfg!(target_os = "macos") || cfg!(test) {
        match apple::list(tools, stop, &places.work) {
            Ok(all) => {
                found.devices.extend(all.iter().map(|l| l.device.clone()));
                found.apple = all;
            }
            Err(Fail::Stopped) => return found,
            Err(fail) => found.blind.push((Kind::Phone, blind(Kind::Phone, &fail))),
        }
    }
    match quest::list(tools, stop) {
        Ok(all) => found.devices.extend(all),
        Err(Fail::Stopped) => return found,
        Err(fail) => found.blind.push((Kind::Quest, blind(Kind::Quest, &fail))),
    }
    if let Some(address) = memory.xbox() {
        found.devices.push(xbox(&address, answers(&address)));
    }
    let mut all = memory.with_away(found.devices);
    for device in &mut all {
        let job = Job {
            tools,
            stop,
            places,
            hashes,
            device,
            sends: &sends(device.kind),
            clean: false,
            told: &|_, _| {},
            log: &|_| {},
        };
        let current = driver::of(device.kind).and_then(|d| d.current(&job).ok().flatten());
        let holds = memory.of(&device.id).holds(current.as_deref());
        device.holds = holds;
    }
    found.devices = all;
    found
}

fn xbox(address: &str, here: bool) -> Device {
    Device {
        id: address.to_owned(),
        name: "Xbox".to_owned(),
        kind: Kind::Xbox,
        model: String::new(),
        // Its portal says its type only to who signs in to it.
        code: String::new(),
        os: String::new(),
        reach: if here {
            Reach::Network
        } else {
            Reach::Away(None)
        },
        holds: Holds::Unknown,
        never: (!cfg!(target_os = "macos")).then(|| {
            "The game is built for the Xbox on a Mac, with the tools the project has for it"
                .to_owned()
        }),
    }
}

/// `192.0.2.4`, `den-xbox:11443`: a host and a port, and nothing else.
pub fn address(typed: &str) -> Result<String, String> {
    let typed = typed.trim().trim_end_matches('/');
    let typed = typed.strip_prefix("https://").unwrap_or(typed);
    let (host, port) = typed.split_once(':').unwrap_or((typed, "11443"));
    let fits = !host.is_empty()
        && host.starts_with(|c: char| c.is_ascii_alphanumeric())
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    if !fits || port.parse::<u16>().is_ok_and(|p| p == 0) || port.parse::<u16>().is_err() {
        return Err(
            "Type the address the console shows in Developer Home, like 192.168.1.20".to_owned(),
        );
    }
    Ok(if port == "11443" {
        host.to_owned()
    } else {
        format!("{host}:{port}")
    })
}

fn answers(address: &str) -> bool {
    let (host, port) = address
        .split_once(':')
        .map_or((address, PORTAL), |(h, p)| (h, p.parse().unwrap_or(PORTAL)));
    let all: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map(Iterator::collect)
        .unwrap_or_default();
    all.iter()
        .any(|a| TcpStream::connect_timeout(a, Duration::from_secs(1)).is_ok())
}

fn blind(kind: Kind, fail: &Fail) -> Trouble {
    let (what, todo) = match (kind, fail) {
        (Kind::Quest, Fail::Missing(_)) => (
            "Android's tools are not on this computer, so no Quest is found",
            "Install them in a Quest's set-up",
        ),
        (Kind::Quest, _) => (
            "Android's tools did not say which Quests are here",
            "Look again. Details has their own words",
        ),
        (_, Fail::Missing(_)) => (
            "Xcode is not on this Mac, so no iPhone, iPad or Apple TV is found",
            "Install it from the App Store and open it once",
        ),
        _ => (
            "Xcode did not say which devices are here",
            "Open Xcode once, then look again. Details has its own words",
        ),
    };
    Trouble {
        what: what.to_owned(),
        todo: todo.to_owned(),
        mend: Some(Mend::SetUp(kind, Need::Tools)),
        said: fail.said(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temp::Temp;
    use crate::tools::acted::Acted;

    #[test]
    fn a_computer_without_the_tools_says_what_it_can_not_see() {
        let temp = Temp::new("find");
        let places = crate::build::tests::places(&temp);
        let memory = Memory::open(&temp.0);
        let hashes = Hashes::open(&places.work);
        let tools = Acted::default()
            .does(|call| {
                call.words()
                    .contains("devices -l")
                    .then(|| Err(Fail::Missing("adb".into())))
            })
            .fails("devicectl", "no");
        let found = look(&tools, &Stop::default(), &places, &hashes, &memory, &|_| {
            Default::default()
        });
        assert!(found.devices.is_empty());
        let quest = found.blind.iter().find(|(k, _)| *k == Kind::Quest).unwrap();
        assert!(quest.1.what.contains("no Quest is found"));
        assert_eq!(quest.1.mend, Some(Mend::SetUp(Kind::Quest, Need::Tools)));
    }

    #[test]
    fn an_address_is_a_host_and_a_port() {
        assert_eq!(address(" 192.0.2.4 "), Ok("192.0.2.4".into()));
        assert_eq!(address("https://den-xbox:11443/"), Ok("den-xbox".into()));
        assert_eq!(address("den-xbox:8080"), Ok("den-xbox:8080".into()));
        for no in ["", "me@host", "host/path", "host:0", "host:x", "-host"] {
            assert!(address(no).is_err(), "{no}");
        }
    }
}
