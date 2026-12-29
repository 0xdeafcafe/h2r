//! Pairing an Apple TV that no computer paired before. It is asked to pair,
//! shows a code, and the code goes to Xcode's own tool while that waits for
//! it. The code is in nothing that is kept or said.

use std::sync::mpsc::Receiver;
use std::thread;
use std::time::{Duration, Instant};

use crate::apple::{self, Listed};
use crate::board::{Code, Kind, Met, Trouble};
use crate::setup::{With, need_trouble};
use crate::tools::{Answer, Fail, Tools};

/// The page of an Apple TV that offers it to be paired, only while it is open.
pub const PAGE: &str = "Settings > Remotes and Devices > Remote App and Devices";

/// The app of Xcode 27 and later that pairs devices, and Xcode itself.
const DEVICE_HUB: &str = "/Applications/Xcode.app/Contents/Applications/DeviceHub.app";
const XCODE: &str = "/Applications/Xcode.app";

/// Opens the app of Xcode that pairs an Apple TV, for a person who does it
/// there. An older Xcode has it in a window of its own, which is then said.
pub fn in_xcode(tools: &dyn Tools) -> Result<(), String> {
    if tools.open(DEVICE_HUB).is_ok() {
        return Ok(());
    }
    tools.open(XCODE).map_err(|_| "Xcode is not in the Applications folder. Get it from the App Store first".to_owned())?;
    Err("This Xcode has no Device Hub. Pair the Apple TV in its Window > Devices and Simulators".to_owned())
}

/// How long the code is waited for.
const LASTS: Duration = Duration::from_secs(180);

/// How often the list is asked for a device that was paired just now, and how
/// long lies between.
const LOOKS: usize = 5;
const BETWEEN: Duration = Duration::from_millis(if cfg!(test) { 5 } else { 1500 });

/// Pairs the Apple TV `with` is about with the code that comes of `codes`.
/// `tells` hears how it stands: [`Met::Asks`] once the code is on the
/// television. Answers what the tool calls the device from now on.
pub fn pair(with: &With, tv: &Listed, codes: &Receiver<Code>, tells: &dyn Fn(Met)) -> Result<String, Trouble> {
    pair_within(with, tv, codes, LASTS, tells)
}

fn pair_within(with: &With, tv: &Listed, codes: &Receiver<Code>, lasts: Duration, tells: &dyn Fn(Met)) -> Result<String, Trouble> {
    let name = tv.device.name.as_str();
    tells(Met::Doing(format!("Asking {name} for its code")));
    // The tool gives up later than this does, for when this is gone.
    let call = apple::pair(with.tools, &tv.own, lasts.as_secs() + 10);
    let call = call.map_err(|e| need_trouble("Xcode is not there to pair it", "Get Xcode first", e.said()))?;

    let began = Instant::now();
    let (mut heard, mut asked, mut waits, mut late) = (String::new(), 0, false, false);
    let mut sent: Vec<Code> = Vec::new();
    let ended = with.tools.talk(&call, with.stop, &mut |piece| {
        heard.push_str(piece);
        let asks = heard.matches(apple::CODE).count();
        if asks > asked {
            (asked, waits) = (asks, true);
            tells(Met::Asks(if sent.is_empty() {
                format!("{name} shows a code")
            } else {
                format!("That is not the code {name} shows. Type the one it shows now")
            }));
        }
        if began.elapsed() > lasts {
            late = true;
            return Answer::Ends;
        }
        if !waits {
            return Answer::Nothing;
        }
        let Ok(code) = codes.try_recv() else { return Answer::Nothing };
        waits = false;
        tells(Met::Doing(format!("Pairing with {name}")));
        let line = format!("{}\n", code.secret());
        sent.push(code);
        Answer::Says(line.into_bytes())
    });

    let stopped = || need_trouble(&format!("Pairing with {name} was stopped"), "It is not paired. Pair… asks it for a new code", String::new());
    let said = match ended {
        Err(Fail::Stopped) if late => {
            return Err(need_trouble(&format!("{name} waited too long for its code"), "It is not paired. Pair… asks it for a new code", String::new()));
        }
        Err(Fail::Stopped) => return Err(stopped()),
        Err(fail) => Some(hidden(&fail.said(), &sent)),
        Ok(()) => None,
    };

    // The tool ends well for a device it did not pair, so the list decides.
    tells(Met::Doing(format!("Checking that {name} is paired")));
    let mut here = None;
    for look in 0..LOOKS {
        if look > 0 {
            thread::sleep(BETWEEN);
        }
        match apple::list(with.tools, with.stop, &with.places.work) {
            Err(Fail::Stopped) => return Err(stopped()),
            Err(_) => {}
            Ok(all) => {
                if let Some(now) = all.iter().find(|l| l.paired && same(l, tv, with)) {
                    return Ok(now.own.clone());
                }
                here = Some(all.iter().any(|l| same(l, tv, with)));
            }
        }
        // It said itself that it did not pair: one look, for whether it is there.
        if said.is_some() && here.is_some() {
            break;
        }
    }
    let (what, todo) = if here == Some(false) {
        (
            format!("{name} can't be found any more"),
            format!("It is seen only while its page {PAGE} is open. Open that page, leave it open, and pair again"),
        )
    } else if !sent.is_empty() {
        (
            format!("{name} did not pair with that code"),
            "Pair… asks it for a new code. Type the one it shows then".to_owned(),
        )
    } else if said.is_none() {
        (
            format!("{name} is still not paired"),
            "Xcode's tool said it is done and asked for no code. Press Pair in Xcode…, then + and Pair Nearby Device… there, and type the code the Apple TV shows. ick goes on by itself then".to_owned(),
        )
    } else {
        (
            format!("{name} showed no code"),
            format!("Leave its page {PAGE} open, and pair again"),
        )
    };
    Err(need_trouble(&what, &todo, said.unwrap_or_default()))
}

/// Whether `now` is the device that was asked. Paired, it can have another id
/// than it had while it was only offered: it is then the one of its name that
/// was not paired before.
fn same(now: &Listed, tv: &Listed, with: &With) -> bool {
    let known = || with.found.apple.iter().any(|l| l.paired && l.own == now.own);
    now.own == tv.own
        || now.device.id == tv.device.id
        || (now.paired && now.device.kind == Kind::AppleTv && now.device.name == tv.device.name && !known())
}

/// A tool's words without the codes it was given.
fn hidden(said: &str, sent: &[Code]) -> String {
    sent.iter().fold(said.to_owned(), |said, code| said.replace(code.secret(), "(the code)"))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Mutex;
    use std::sync::mpsc::channel;

    use serde_json::{Value, json};

    use super::*;
    use crate::board::Sends;
    use crate::build::tests::places;
    use crate::find::Found;
    use crate::kept::Memory;
    use crate::temp::Temp;
    use crate::tools::Stop;
    use crate::tools::acted::{Acted, Turn};

    const ASKS: Turn = Turn::Says("Enter pairing PIN:");

    /// An Apple TV as the list has it: offered, or paired under a new id.
    fn tv(paired: bool) -> Value {
        let state = if paired { "paired" } else { "unpaired" };
        json!({
            "identifier": if paired { "NEW-1" } else { "OFFER-1" },
            "deviceProperties": { "name": "Loft" },
            "hardwareProperties": { "productType": "AppleTV14,1" },
            "connectionProperties": { "pairingState": state },
        })
    }

    /// Tools whose list has `after`, and that go through `turns` to pair.
    fn tools(after: Vec<Value>, turns: impl Into<Vec<Turn>>) -> Acted {
        let list = json!({ "result": { "devices": after } }).to_string();
        Acted::default()
            .says("xcode-select", "/Xcode")
            .does(move |call| {
                call.words().contains("list devices").then(|| {
                    fs::write(call.args.last().unwrap(), &list).unwrap();
                    Ok(Vec::new())
                })
            })
            .talks(turns)
    }

    struct Went {
        done: Result<String, Trouble>,
        told: Vec<Met>,
    }

    /// Pairs, with `types` typed each time the code is asked for.
    fn went(name: &str, tools: &Acted, types: &[&str], lasts: Duration) -> Went {
        let temp = Temp::new(name);
        let (places, memory) = (places(&temp), Memory::open(&temp.0));
        let (stop, sends) = (Stop::default(), Sends::default());
        let found = Found {
            apple: apple::listed(&json!({ "result": { "devices": [tv(false)] } })),
            ..Found::default()
        };
        let with = With { tools, stop: &stop, places: &places, memory: &memory, sends: &sends, found: &found, picked: None };
        let (type_it, codes) = channel();
        let (told, left) = (Mutex::new(Vec::new()), Mutex::new(types.iter()));
        let done = pair_within(&with, &found.apple[0], &codes, lasts, &|met| {
            if matches!(met, Met::Asks(_)) {
                match left.lock().unwrap().next() {
                    Some(&"stop") => stop.stop(),
                    Some(code) => type_it.send(Code::typed(code).unwrap()).unwrap(),
                    None => {}
                }
            }
            told.lock().unwrap().push(met);
        });
        Went { done, told: told.into_inner().unwrap() }
    }

    const LONG: Duration = Duration::from_secs(60);

    #[test]
    fn the_code_is_asked_for_only_once_the_television_shows_it() {
        let tools = tools(vec![tv(true)], [Turn::Says("Connecting\n"), ASKS, Turn::Hears("123456\n")]);
        let went = went("pair-well", &tools, &["123 456"], LONG);
        assert_eq!(went.done, Ok("NEW-1".to_owned()), "it is called something else now");
        assert!(matches!(&went.told[0], Met::Doing(w) if w == "Asking Loft for its code"), "{:?}", went.told);
        assert_eq!(went.told[1], Met::Asks("Loft shows a code".into()));
        assert!(matches!(&went.told[2], Met::Doing(w) if w == "Pairing with Loft"));
        assert_eq!(tools.asked("manage pair --device OFFER-1"), 1, "by the name the tool gave it");
        assert!(tools.calls.lock().unwrap().iter().all(|c| !c.contains("123456")));
    }

    #[test]
    fn a_wrong_code_can_be_typed_again_and_is_never_repeated() {
        let tools_again = tools(vec![tv(true)], [ASKS, Turn::Hears("111111\n"), ASKS, Turn::Hears("222222\n")]);
        let again = went("pair-again", &tools_again, &["111111", "222222"], LONG);
        assert!(again.done.is_ok());
        assert!(again.told.iter().any(|m| matches!(m, Met::Asks(w) if w.contains("not the code"))));

        let ends = tools(vec![tv(false)], [ASKS, Turn::Hears("111111\n"), Turn::Fails("PIN 111111 was refused")]);
        let ended = went("pair-wrong", &ends, &["111111"], LONG);
        let why = ended.done.unwrap_err();
        assert_eq!(why.what, "Loft did not pair with that code");
        assert!(why.said.contains("refused") && !format!("{why:?}").contains("111111"), "{why:?}");
    }

    #[test]
    fn a_code_nobody_types_is_not_waited_for_for_ever() {
        let tools = tools(vec![tv(false)], [ASKS, Turn::Hangs]);
        let why = went("pair-late", &tools, &[], Duration::ZERO).done.unwrap_err();
        assert!(why.what.contains("waited too long") && why.todo.contains("new code"), "{why:?}");
    }

    #[test]
    fn stopping_it_says_that_nothing_is_paired() {
        let tools = tools(vec![tv(false)], [ASKS, Turn::Hangs]);
        let why = went("pair-stop", &tools, &["stop"], LONG).done.unwrap_err();
        assert!(why.what.contains("was stopped") && why.todo.contains("not paired"), "{why:?}");
    }

    #[test]
    fn leaving_the_page_on_the_television_is_said() {
        let tools = tools(Vec::new(), [ASKS, Turn::Fails("The specified device was not found.")]);
        let why = went("pair-left", &tools, &[], LONG).done.unwrap_err();
        assert!(why.what.contains("can't be found any more") && why.todo.contains(PAGE), "{why:?}");
    }

    /// The tool of Xcode 27 ends well for a device it did not pair.
    #[test]
    fn done_is_believed_only_when_the_list_has_it_paired() {
        let tools = tools(vec![tv(false)], [Turn::Says("Paired with device: Loft\n")]);
        let why = went("pair-false", &tools, &[], LONG).done.unwrap_err();
        assert!(why.what.contains("still not paired") && why.todo.contains("Pair Nearby Device"), "{why:?}");
    }

    #[test]
    fn xcode_is_opened_where_it_pairs_devices() {
        let tools = Acted::default();
        in_xcode(&tools).unwrap();
        assert_eq!(tools.asked("DeviceHub.app"), 1);
    }

    #[test]
    fn a_code_is_read_as_it_is_shown_and_never_written_out() {
        let code = Code::typed(" 123 456 ").unwrap();
        assert_eq!(code.secret(), "123456");
        assert!(!format!("{code:?}").contains("123"));
        for no in ["", "  ", "12\u{0}34", "12;34", "12345678901234567"] {
            assert!(Code::typed(no).is_err(), "{no:?}");
        }
    }
}
