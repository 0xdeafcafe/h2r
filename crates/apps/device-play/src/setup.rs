//! What a kind of device needs before the first game: looked at, and done as
//! far as this computer can. Terms are never accepted here, and what can't
//! be seen from here is said to be unseen.

use std::fs;

use device_link::pairing;

use crate::apple::{self, Listed};
use crate::apple_pair::PAGE;
use crate::board::{Device, Kind, Met, Need, Reach, Sends, SetUp, Trouble};
use crate::build::{DISC, Places};
use crate::driver;
use crate::find::{Found, address};
use crate::kept::Memory;
use crate::quest::{self, Sdk};
use crate::terminal::show;
use crate::tools::{Call, Fail, Stop, Tools};

/// Where macOS says which apps may see what is on the network. Nothing tells an
/// app whether it may, so the page is only offered.
const LOCAL_NETWORK: &str = "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?privacy-localnetwork";

const LICENCES: &str = "The licences of Android's tools are not accepted yet";

pub struct With<'a> {
    pub tools: &'a dyn Tools,
    pub stop: &'a Stop,
    pub places: &'a Places,
    pub memory: &'a Memory,
    pub sends: &'a Sends,
    pub found: &'a Found,
    /// The device that was picked to be set up, as Apple's tool calls it.
    pub picked: Option<&'a str>,
}

/// How each need of `kind` stands. `trouble` is of the last thing done.
pub fn look(with: &With, kind: Kind, trouble: Option<Trouble>) -> SetUp {
    let id = candidate(with, kind);
    let about = id.clone().filter(|id| certain(with, kind, id));
    let mut needs: Vec<(Need, Met)> = Need::of(kind)
        .iter()
        .map(|need| (*need, met(with, kind, *need, id.as_deref())))
        .collect();
    for (need, met) in &mut needs {
        if *met == Met::Unseen && with.memory.has_said(kind, *need) {
            *met = Met::Yes("You said it is done".to_owned());
        }
    }
    let ready = needs.iter().all(|(_, met)| matches!(met, Met::Yes(_)));
    SetUp {
        kind,
        needs,
        about,
        device: id.filter(|_| ready),
        trouble,
    }
}

/// The device the set-up is about: the one that was picked, or one that is
/// not linked yet before one that is, and one that is here before one that
/// was. An Apple TV that waits to be paired comes first of all: it is seen only
/// while somebody has its page for that open.
fn candidate(with: &With, kind: Kind) -> Option<String> {
    let picked = with.picked.and_then(|own| with.found.apple.iter().find(|l| l.own == own));
    if let Some(picked) = picked.filter(|l| l.device.kind == kind) {
        return Some(picked.device.id.clone());
    }
    let mut all: Vec<_> = with
        .found
        .devices
        .iter()
        .filter(|d| d.kind == kind && !matches!(d.reach, Reach::Away(_)))
        .collect();
    all.sort_by_key(|d| {
        let offered = d.kind == Kind::AppleTv && d.reach == Reach::Untrusted;
        (!offered, with.memory.of(&d.id).pairing.is_some())
    });
    all.first().map(|d| d.id.clone())
}

/// Whether `id` is no guess between several that are here.
fn certain(with: &With, kind: Kind, id: &str) -> bool {
    let of = |l: &&Listed| l.device.id == id && Some(l.own.as_str()) == with.picked;
    let here = |d: &&Device| d.kind == kind && !matches!(d.reach, Reach::Away(_));
    with.found.apple.iter().any(|l| of(&l)) || with.found.devices.iter().filter(here).count() == 1
}

/// The Apple TV that is asked to pair when nobody said which: the only one
/// that isn't paired.
pub fn unpaired(with: &With) -> Result<Listed, Trouble> {
    let mut all = with.found.apple.iter().filter(|l| l.device.kind == Kind::AppleTv && !l.paired);
    if let Some(picked) = all.clone().find(|l| Some(l.own.as_str()) == with.picked) {
        return Ok(picked.clone());
    }
    match (all.next(), all.next()) {
        (Some(tv), None) => Ok(tv.clone()),
        (None, _) => Err(need_trouble("No Apple TV that isn't paired is found", &format!("On the Apple TV, open {PAGE}, and leave that page open"), String::new())),
        _ => Err(need_trouble("Several Apple TVs wait to be paired", "Pick which one", String::new())),
    }
}

fn met(with: &With, kind: Kind, need: Need, id: Option<&str>) -> Met {
    let device = id.and_then(|id| with.found.devices.iter().find(|d| d.id == id));
    let listed = id.and_then(|id| with.found.apple.iter().find(|l| l.device.id == id));
    match need {
        Need::Tools if kind == Kind::Quest => android_tools(with),
        Need::Tools if !cfg!(target_os = "macos") && !cfg!(test) => {
            Met::Never("Only a Mac builds for Apple's devices".to_owned())
        }
        Need::Tools => match apple::version(with.tools, with.stop) {
            Ok(version) => Met::Yes(version),
            Err(_) => Met::No,
        },
        Need::Connect => match device {
            Some(d) if d.reach == Reach::Usb => Met::Yes(format!("{}, on a cable", d.name)),
            Some(d) if !certain(with, kind, &d.id) => Met::Yes(format!("Several of them, {} is one", d.name)),
            Some(d) => Met::Yes(format!("{}, on the network", d.name)),
            None => Met::No,
        },
        Need::PairCode | Need::Trust => match listed {
            Some(l) if l.paired => Met::Yes("It trusts this computer".to_owned()),
            _ => Met::No,
        },
        Need::DeveloperMode => match kind {
            // `adb` sees a headset only when it is on.
            Kind::Quest if device.is_some() => Met::Yes("On".to_owned()),
            Kind::Xbox if device.is_some_and(|d| d.reach.here()) => Met::Yes("On".to_owned()),
            Kind::Quest | Kind::Xbox => Met::Unseen,
            _ => match listed.map(|l| l.developer) {
                Some(Some(true)) => Met::Yes("On".to_owned()),
                Some(Some(false)) => Met::No,
                _ => Met::Unseen,
            },
        },
        Need::Signing => {
            let team = with.sends.team.trim();
            let picked = if team.is_empty() {
                apple::has_team(&with.places.root, apple::folder(kind))
            } else {
                apple::valid_team(team)
            };
            if picked {
                Met::Yes("A team is picked".to_owned())
            } else {
                Met::No
            }
        }
        Need::UsbDebugging => match device.map(|d| d.reach) {
            Some(reach) if reach.here() => Met::Yes("Allowed".to_owned()),
            _ => Met::No,
        },
        Need::Link => match id.map(|id| with.memory.of(id).pairing.is_some()) {
            Some(true) => Met::Yes("Linked".to_owned()),
            _ => Met::No,
        },
        Need::Address => match with.memory.xbox() {
            Some(address) => Met::Yes(address),
            None => Met::No,
        },
        Need::Disc => {
            let iso = with.sends.iso.trim();
            let iso = with
                .places
                .root
                .join(if iso.is_empty() { DISC } else { iso });
            match iso.file_name() {
                Some(name) if iso.is_file() => Met::Yes(name.to_string_lossy().into_owned()),
                _ => Met::No,
            }
        }
    }
}

fn android_tools(with: &With) -> Met {
    let adb = with.tools.run(
        &quest::adb(with.tools).arg("version"),
        with.stop,
        &mut |_| {},
    );
    let sdk = Sdk::here();
    if adb.is_err() || !sdk.lacks().is_empty() || !quest::keystore().is_file() {
        return Met::No;
    }
    let said = String::from_utf8_lossy(&adb.unwrap_or_default()).into_owned();
    // `Version 37.0.0-14910828`
    let version = said
        .lines()
        .find_map(|l| l.strip_prefix("Version "))
        .and_then(|v| v.split('-').next())
        .unwrap_or_default();
    Met::Yes(format!("Android tools {version}").trim_end().to_owned())
}

pub(crate) fn need_trouble(what: &str, todo: &str, said: String) -> Trouble {
    Trouble {
        what: what.to_owned(),
        todo: todo.to_owned(),
        mend: None,
        said,
    }
}

/// Does what this computer can of `need`. `doing` hears how far it is.
pub fn act(
    with: &With,
    kind: Kind,
    need: Need,
    typed: &str,
    doing: &dyn Fn(&str),
) -> Result<(), Trouble> {
    let open = |what: &str| {
        with.tools
            .open(what)
            .map_err(|e| need_trouble("The page didn't open", what, e))
    };
    match need {
        Need::Tools if kind == Kind::Quest => android_install(with, doing),
        Need::Tools => match apple::version(with.tools, with.stop) {
            Err(Fail::Missing(_)) => open("https://apps.apple.com/app/xcode/id497799835"),
            // It shows its licence and installs its parts when it is opened.
            _ => open("/Applications/Xcode.app"),
        },
        // The machine does it, since it waits for the code (`apple_pair`).
        Need::PairCode => unpaired(with).map(|_| ()),
        Need::Trust => trust(with, kind, doing),
        Need::Connect if kind == Kind::AppleTv => open(LOCAL_NETWORK),
        Need::DeveloperMode if kind == Kind::Quest => open(
            "https://developers.meta.com/horizon/documentation/native/android/mobile-device-setup/",
        ),
        Need::DeveloperMode if kind == Kind::Xbox => {
            open("https://learn.microsoft.com/windows/uwp/xbox-apps/devkit-activation")
        }
        Need::Signing => open("/Applications/Xcode.app"),
        Need::Link => link(with, kind),
        Need::Address => {
            let address = address(typed)
                .map_err(|e| need_trouble("That is no address", &e, String::new()))?;
            with.memory
                .set_xbox(Some(address))
                .map_err(|e| need_trouble("It is not kept", "Try again", e.to_string()))
        }
        // Done on the device or picked on the page: it is looked at again.
        Need::Connect | Need::DeveloperMode | Need::UsbDebugging | Need::Disc => Ok(()),
    }
}

/// The person lets this computer follow the game on the device. Both keys are
/// made here. The device gets its half with the app, through its system's own
/// trusted connection, the next time something is played.
fn link(with: &With, kind: Kind) -> Result<(), Trouble> {
    let id = candidate(with, kind).ok_or_else(|| {
        need_trouble(
            "No device of this kind is here to link",
            "Connect it first",
            String::new(),
        )
    })?;
    link_to(with.memory, &id, kind).map_err(|e| need_trouble("It is not linked", "Try again", e))
}

/// Links the device `id` with this computer, because the person said so.
pub fn link_to(memory: &Memory, id: &str, kind: Kind) -> Result<(), String> {
    let driver = driver::of(kind).ok_or("There is nothing to link on this kind of device")?;
    let made = pairing::new(&computer(), driver.listens()).map_err(|e| format!("{e:#}"))?;
    memory.change(id, |of| of.pairing = Some(made)).map_err(|e| e.to_string())
}

/// This computer's name, for the device's screen.
fn computer() -> String {
    for key in ["COMPUTERNAME", "HOSTNAME", "HOST"] {
        if let Ok(name) = std::env::var(key)
            && !name.trim().is_empty()
        {
            return name.trim().trim_end_matches(".local").to_owned();
        }
    }
    "your computer".to_owned()
}

fn trust(with: &With, kind: Kind, doing: &dyn Fn(&str)) -> Result<(), Trouble> {
    let id = candidate(with, kind).ok_or_else(|| {
        need_trouble(
            "No device of this kind is here to pair",
            "Connect it with a cable and unlock it",
            String::new(),
        )
    })?;
    doing("Waiting for Trust on the device");
    let call = apple::xcrun(with.tools, "devicectl")
        .map(|c| c.args(["manage", "pair", "--device", &id]))
        .and_then(|c| with.tools.run(&c, with.stop, &mut |_| {}));
    match call {
        Ok(_) | Err(Fail::Stopped) => Ok(()),
        Err(fail) => Err(need_trouble(
            "It did not pair",
            "Unlock it, connect it with a cable, tap Trust on it, then try again",
            fail.said(),
        )),
    }
}

fn android_install(with: &With, doing: &dyn Fn(&str)) -> Result<(), Trouble> {
    let sdk = Sdk::here();
    let mut lacks = sdk.lacks();
    let adb = quest::adb(with.tools).arg("version");
    if with.tools.run(&adb, with.stop, &mut |_| {}).is_err() {
        lacks.push("platform-tools".to_owned());
    }
    if !lacks.is_empty() {
        let manager = quest::sdkmanager(with.tools, &sdk).ok_or_else(|| {
            let page = "https://developer.android.com/studio#command-line-tools-only";
            let _ = with.tools.open(page);
            need_trouble(
                "Android's own installer is not on this computer",
                "Install Android Studio, or its command line tools, from the page that opened, then try again",
                String::new(),
            )
        })?;
        let call = manager
            .arg(format!("--sdk_root={}", sdk.root.display()))
            .arg("--install")
            .args(&lacks);
        doing("Installing the Android tools");
        // It asks for its terms on a terminal, and gets no answer here.
        let done = with.tools.run(&call, with.stop, &mut |line| {
            if let Some(share) = percent(line) {
                doing(&format!("Installing the Android tools, {share}%"));
            }
        });
        match done {
            Err(Fail::Stopped) => return Ok(()),
            Err(fail) if fail.said().to_lowercase().contains("licen") => {
                return licences(with, &call, fail.said());
            }
            Err(fail) => {
                return Err(need_trouble(
                    "The Android tools were not installed",
                    "Details has the installer's own words. Try again",
                    fail.said(),
                ));
            }
            // It ends well when terms are left, and installs nothing.
            Ok(said) if !Sdk::here().lacks().is_empty() => {
                return licences(with, &call, String::from_utf8_lossy(&said).into_owned());
            }
            Ok(_) => {}
        }
    }
    if !quest::keystore().is_file() {
        doing("Making this computer's Android debug key");
        debug_key(with)?;
    }
    Ok(())
}

/// The installer shows its terms in a terminal, where the person reads them.
fn licences(with: &With, call: &Call, said: String) -> Result<(), Trouble> {
    let dir = with.places.work.join("setup");
    let todo = match show(
        with.tools,
        &dir,
        "android-tools",
        std::slice::from_ref(call),
    ) {
        Ok(()) => "Read them in the terminal that opened and answer there. It goes on by itself"
            .to_owned(),
        Err(e) => e,
    };
    Err(need_trouble(LICENCES, &todo, said))
}

/// The key every Android tool signs an app with that is only for this
/// person's own devices, with the name and password they all use. The JDK's
/// own tool makes it, and only when there is none.
fn debug_key(with: &With) -> Result<(), Trouble> {
    let path = quest::keystore();
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let call = quest::keytool(with.tools)
        .args(["-genkeypair", "-noprompt", "-keystore"])
        .arg(&path)
        .args(["-storepass", "android", "-keypass", "android"])
        .args(["-alias", "androiddebugkey", "-keyalg", "RSA"])
        .args(["-keysize", "2048", "-validity", "10000"])
        .args(["-dname", "CN=Android Debug,O=Android,C=US"]);
    let made = with.tools.run(&call, with.stop, &mut |_| {});
    #[cfg(unix)]
    let _ = fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600));
    made.map(|_| ()).map_err(|fail| {
        need_trouble(
            "This computer has no key to sign the app with",
            "Install Android Studio, which has the tool that makes it, then try again",
            fail.said(),
        )
    })
}

/// `[=====      ] 41% Downloading…`
fn percent(line: &str) -> Option<u32> {
    let before = &line[..line.find('%')?];
    let digits = before
        .rfind(|c: char| !c.is_ascii_digit())
        .map_or(0, |i| i + 1);
    before.get(digits..)?.parse().ok().filter(|n| *n <= 100)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::tests::{device, places};
    use crate::temp::Temp;
    use crate::tools::acted::Acted;

    fn tv(paired: bool, developer: Option<bool>) -> Found {
        let device = Device {
            reach: if paired {
                Reach::Network
            } else {
                Reach::Untrusted
            },
            ..device(Kind::AppleTv)
        };
        Found {
            devices: vec![device.clone()],
            apple: vec![Listed {
                own: device.id.clone(),
                device,
                at: Vec::new(),
                developer,
                paired,
            }],
            blind: Vec::new(),
        }
    }

    fn at<'a>(up: &'a SetUp, need: Need) -> &'a Met {
        &up.needs.iter().find(|(n, _)| *n == need).unwrap().1
    }

    #[test]
    fn nothing_is_ticked_that_was_not_seen() {
        let temp = Temp::new("setup-seen");
        let (places, memory) = (places(&temp), Memory::open(&temp.0));
        let (tools, stop, sends) = (Acted::default(), Stop::default(), Sends::default());
        let look = |found: &Found, kind| {
            let with = With {
                tools: &tools,
                stop: &stop,
                places: &places,
                memory: &memory,
                sends: &sends,
                found,
                picked: None,
            };
            super::look(&with, kind, None)
        };
        let up = look(&tv(true, None), Kind::AppleTv);
        assert_eq!(*at(&up, Need::DeveloperMode), Met::Unseen);
        assert_eq!(*at(&up, Need::Link), Met::No);
        assert_eq!(*at(&up, Need::Disc), Met::No);
        assert!(matches!(at(&up, Need::PairCode), Met::Yes(_)));
        assert_eq!(up.device, None);
        memory.say(Kind::AppleTv, Need::DeveloperMode).unwrap();
        let up = look(&tv(true, None), Kind::AppleTv);
        assert!(matches!(at(&up, Need::DeveloperMode), Met::Yes(_)));
        let up = look(&tv(false, Some(false)), Kind::AppleTv);
        assert_eq!(*at(&up, Need::DeveloperMode), Met::No, "it says it is off");
        let none = look(&Found::default(), Kind::Quest);
        assert_eq!(*at(&none, Need::Connect), Met::No);
    }

    #[test]
    fn a_television_is_picked_by_the_person_when_there_are_several() {
        let temp = Temp::new("setup-several");
        let (places, memory) = (places(&temp), Memory::open(&temp.0));
        // Xcode is there, whatever computer this runs on.
        let (tools, stop, sends) = (Acted::default().says("xcode-select", "/Xcode"), Stop::default(), Sends::default());
        let mut found = tv(false, None);
        let ask = |found: &Found, picked: Option<&str>| {
            let with = With {
                tools: &tools,
                stop: &stop,
                places: &places,
                memory: &memory,
                sends: &sends,
                found,
                picked,
            };
            (super::look(&with, Kind::AppleTv, None), unpaired(&with))
        };
        let (up, one) = ask(&found, None);
        assert_eq!((up.next(), up.about.as_deref()), (Some(Need::PairCode), Some("00008110-001")));
        assert_eq!(one.unwrap().device.name, "Living Room");

        let mut other = found.apple[0].clone();
        (other.own, other.device.id, other.device.name) = ("two".into(), "two".into(), "Loft".into());
        found.devices.push(other.device.clone());
        found.apple.push(other);
        let (up, which) = ask(&found, None);
        assert!(up.about.is_none() && which.unwrap_err().what.contains("Several"));
        let (up, which) = ask(&found, Some("two"));
        assert_eq!((up.about.as_deref(), which.unwrap().device.name.as_str()), (Some("two"), "Loft"));

        let (up, none) = ask(&Found::default(), None);
        assert_eq!(up.next(), Some(Need::Connect));
        assert!(none.unwrap_err().todo.contains("Remote App and Devices"));
    }

    #[test]
    fn a_television_that_is_not_seen_may_be_kept_from_view_by_the_mac() {
        let temp = Temp::new("setup-network");
        let (places, memory) = (places(&temp), Memory::open(&temp.0));
        let (tools, stop, sends) = (Acted::default(), Stop::default(), Sends::default());
        let with = With {
            tools: &tools,
            stop: &stop,
            places: &places,
            memory: &memory,
            sends: &sends,
            found: &Found::default(),
            picked: None,
        };
        act(&with, Kind::AppleTv, Need::Connect, "", &|_| {}).unwrap();
        assert_eq!(tools.asked("privacy-localnetwork"), 1);
    }

    #[test]
    fn a_link_is_the_persons_and_reaches_only_as_far_as_it_has_to() {
        let temp = Temp::new("setup-link");
        let (places, memory) = (places(&temp), Memory::open(&temp.0));
        let (tools, stop, sends) = (Acted::default(), Stop::default(), Sends::default());
        let found = Found {
            devices: vec![device(Kind::Quest)],
            ..Found::default()
        };
        let with = With {
            tools: &tools,
            stop: &stop,
            places: &places,
            memory: &memory,
            sends: &sends,
            found: &found,
            picked: None,
        };
        assert!(memory.of("00008110-001").pairing.is_none());
        act(&with, Kind::Quest, Need::Link, "", &|_| {}).unwrap();
        let made = memory.of("00008110-001").pairing.unwrap();
        assert_eq!(made.pair.listens, pairing::Listens::Inside);
        assert!(act(&with, Kind::AppleTv, Need::Link, "", &|_| {}).is_err());
        assert_eq!(tools.asked(""), 0, "no device is touched for it");
    }

    #[test]
    fn a_wrong_address_is_not_kept() {
        let temp = Temp::new("setup-address");
        let (places, memory) = (places(&temp), Memory::open(&temp.0));
        let (tools, stop, sends) = (Acted::default(), Stop::default(), Sends::default());
        let with = With {
            tools: &tools,
            stop: &stop,
            places: &places,
            memory: &memory,
            sends: &sends,
            found: &Found::default(),
            picked: None,
        };
        assert!(act(&with, Kind::Xbox, Need::Address, "me@x", &|_| {}).is_err());
        assert_eq!(memory.xbox(), None);
        act(&with, Kind::Xbox, Need::Address, "192.0.2.4", &|_| {}).unwrap();
        assert_eq!(memory.xbox().as_deref(), Some("192.0.2.4"));
    }

    #[test]
    fn how_far_the_installer_is_is_read_from_its_line() {
        assert_eq!(percent("[====    ] 41% Unzipping"), Some(41));
        assert_eq!(percent("done"), None);
        assert_eq!(percent("%"), None);
    }
}
