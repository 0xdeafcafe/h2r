//! The times the game ended by itself on a device, from the reports its
//! system wrote, with the names of the functions where this computer still
//! has what the app was built to.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::apple;
use crate::board::{Crash, Device, Frame, Kind};
use crate::build::{Places, Receipt};
use crate::kept::at;
use crate::quest::{BUNDLE, Sdk, adb};
use crate::tools::{Call, Fail, Stop, Tools};

/// The newest that are read. Each is a file to copy.
const MOST: usize = 10;
/// Places of a call stack that are shown.
const FRAMES: usize = 40;

const NO_BUILD: &str = "This computer has built the game anew since, so it has no names for these";

/// Newest first.
pub fn of(
    tools: &dyn Tools,
    stop: &Stop,
    places: &Places,
    device: &Device,
) -> Result<Vec<Crash>, Fail> {
    let mut all = match device.kind {
        Kind::Quest => quest(tools, stop, places, device)?,
        Kind::Xbox => Vec::new(),
        _ => reports(tools, stop, places, device)?,
    };
    all.sort_by_key(|c| std::cmp::Reverse(c.at));
    all.truncate(MOST);
    Ok(all)
}

/// A place in a stack before it has a name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Place {
    /// The file of the app or the system it is in.
    image: String,
    /// The build of it, in lower case and without dashes.
    build: String,
    offset: u64,
    /// The name the report has itself.
    name: String,
}

fn ours(image: &str) -> bool {
    ["H2TV", "H2iOS", "h2game", "h2quest", "quest_host"]
        .iter()
        .any(|n| image.contains(n))
}

fn plain(build: &str) -> String {
    build.replace('-', "").to_lowercase()
}

/// `core::panicking::panic::h0123456789abcdef` without what the compiler put
/// on it.
fn name_of(name: &str) -> &str {
    match name.rsplit_once("::h") {
        Some((name, hash)) if hash.len() == 16 && hash.chars().all(|c| c.is_ascii_hexdigit()) => {
            name
        }
        _ => name,
    }
}

/// A path as the person's sources have it, from what a compiler wrote down.
fn place_of(place: &str) -> String {
    let place = place.trim();
    if place.starts_with("??") {
        return String::new();
    }
    let place = place
        .find("crates/")
        .map_or(place, |at| &place[at..])
        .trim_end_matches(":0");
    // `llvm-symbolizer` ends with the column.
    let parts: Vec<&str> = place.rsplitn(3, ':').collect();
    match parts.as_slice() {
        [column, line, file] if column.parse::<u32>().is_ok() && line.parse::<u32>().is_ok() => {
            format!("{file}:{line}")
        }
        _ => place.to_owned(),
    }
}

fn frames(places: &[Place], named: &BTreeMap<usize, (String, String)>) -> Vec<Frame> {
    let one = |(n, place): (usize, &Place)| {
        let ours = ours(&place.image);
        match named.get(&n) {
            Some((name, file)) => Frame {
                name: name_of(name).to_owned(),
                place: place_of(file),
                ours,
            },
            None if !place.name.is_empty() => Frame {
                name: name_of(&place.name).to_owned(),
                place: place.image.clone(),
                ours,
            },
            None => Frame {
                name: format!("0x{:x}", place.offset),
                place: place.image.clone(),
                ours,
            },
        }
    };
    places.iter().enumerate().take(FRAMES).map(one).collect()
}

// Apple's.

/// The app's bundle keeps its name in the reports' own.
fn reports(
    tools: &dyn Tools,
    stop: &Stop,
    places: &Places,
    device: &Device,
) -> Result<Vec<Crash>, Fail> {
    let scheme = apple::scheme(device.kind);
    let answer = apple::devicectl(tools, stop, &places.work, |c| {
        c.args(["device", "info", "files", "--device", &device.id])
            .args(["--domain-type", "systemCrashLogs"])
    })?;
    let mut names = listed(&answer, scheme);
    names.truncate(MOST);
    let dir = places
        .work
        .join("crashes")
        .join(crate::build::key([&*device.id]));
    fs::create_dir_all(&dir).map_err(|e| Fail::Said(format!("crash reports: {e}")))?;
    let mut out = Vec::new();
    for name in names {
        let plain = name.rsplit('/').next().unwrap_or_default();
        let path = dir.join(plain);
        // A report does not change, so it is copied once.
        if !path.is_file() {
            tools.run(
                &apple::xcrun(tools, "devicectl")?
                    .args(["device", "copy", "from", "--device", &device.id])
                    .args(["--domain-type", "systemCrashLogs"])
                    .args(["--source", &name, "--destination"])
                    .arg(&path),
                stop,
                &mut |_| {},
            )?;
        }
        let text = fs::read_to_string(&path).unwrap_or_default();
        let Some((mut crash, stack)) = report(plain, &text, scheme) else {
            continue;
        };
        let (named, why) = atos(tools, stop, places, device.kind, &stack);
        crash.frames = frames(&stack, &named);
        crash.unnamed = why;
        out.push(crash);
    }
    Ok(out)
}

/// The reports about the app, and those about memory, newest first: their
/// names end with when they were written.
fn listed(answer: &Value, scheme: &str) -> Vec<String> {
    let files = answer
        .pointer("/result/files")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let mut names: Vec<String> = files
        .iter()
        .filter_map(|f| {
            f["relativePath"]
                .as_str()
                .or_else(|| f["name"].as_str())
                .or_else(|| f["path"].as_str())
        })
        .filter(|path| {
            let name = path.rsplit('/').next().unwrap_or_default();
            name.ends_with(".ips")
                && (name.starts_with(&format!("{scheme}-")) || name.starts_with("JetsamEvent-"))
        })
        .map(str::to_owned)
        .collect();
    names.sort_by_key(|n| std::cmp::Reverse(when_written(n)));
    names
}

/// `2026-12-27-101112` out of `H2TV-2026-12-27-101112.ips`.
fn when_written(name: &str) -> String {
    let digits: String = name.chars().filter(char::is_ascii_digit).collect();
    digits[digits.len().saturating_sub(14)..].to_owned()
}

/// A report is a line of JSON with what it is about, and the report itself.
fn report(id: &str, text: &str, scheme: &str) -> Option<(Crash, Vec<Place>)> {
    let (head, body) = text.split_once('\n')?;
    let head: Value = serde_json::from_str(head).ok()?;
    let body: Value = serde_json::from_str(body).ok()?;
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let mut crash = Crash {
        id: id.to_owned(),
        at: head["timestamp"]
            .as_str()
            .and_then(local_seconds)
            .and_then(at),
        what: String::new(),
        said: String::new(),
        commit: None,
        frames: Vec::new(),
        unnamed: None,
    };
    if id.starts_with("JetsamEvent-") {
        let mine = body["processes"]
            .as_array()?
            .iter()
            .find(|p| p["name"].as_str() == Some(scheme) && p["reason"].as_str().is_some())?;
        crash.said = format!("Jetsam, {}", text(&mine["reason"]));
        crash.what = "The game used more memory than the device gives it".to_owned();
        return Some((crash, Vec::new()));
    }
    let exception = &body["exception"];
    let signal = text(&exception["signal"]);
    let reason = body["termination"]["indicator"]
        .as_str()
        .or_else(|| body["asi"].as_object()?.values().next()?[0].as_str())
        .unwrap_or_default();
    crash.said = [text(&exception["type"]), signal.clone(), reason.to_owned()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let code = text(&body["termination"]["namespace"]);
    crash.what = what(&signal, &code).to_owned();
    let thread = body["faultingThread"].as_u64().unwrap_or(0) as usize;
    let images = body["usedImages"].as_array();
    let stack = body["threads"][thread]["frames"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| {
            let image = f["imageIndex"]
                .as_u64()
                .and_then(|i| images?.get(i as usize));
            Place {
                image: image.map(|i| text(&i["name"])).unwrap_or_default(),
                build: image
                    .map(|i| plain(i["uuid"].as_str().unwrap_or_default()))
                    .unwrap_or_default(),
                offset: f["imageOffset"].as_u64().unwrap_or(0),
                name: text(&f["symbol"]),
            }
        })
        .collect();
    Some((crash, stack))
}

fn what(signal: &str, namespace: &str) -> &'static str {
    match (signal, namespace) {
        (_, "FRONTBOARD" | "SPRINGBOARD") => {
            "The system ended the game because it did not answer in time"
        }
        (_, "JETSAM") => "The game used more memory than the device gives it",
        (_, "CODESIGNING") => "The system did not accept the app's signature",
        ("SIGABRT", _) => "The game stopped itself: something was not as it has to be",
        ("SIGSEGV" | "SIGBUS", _) => "The game read or wrote where there is no memory",
        ("SIGILL" | "SIGTRAP", _) => "The game came to a place it can't go on from",
        _ => "The game ended by itself",
    }
}

/// `2026-12-27 10:11:12.00 +0100` in seconds since 1970.
fn local_seconds(text: &str) -> Option<u64> {
    let secs = apple::seconds(text.get(..19)?)?;
    let zone = text.rsplit(' ').next()?;
    let (sign, digits) = zone.split_at_checked(1)?;
    let hours: i64 = digits.get(..2)?.parse().ok()?;
    let minutes: i64 = digits.get(2..4)?.parse().ok()?;
    let ahead = (hours * 60 + minutes) * 60 * if sign == "-" { -1 } else { 1 };
    secs.checked_add_signed(-ahead)
}

type Named = (BTreeMap<usize, (String, String)>, Option<String>);

/// The names of our own places, by Apple's own tool, from the app this
/// computer built. They only fit when it is the same build.
fn atos(tools: &dyn Tools, stop: &Stop, places: &Places, kind: Kind, stack: &[Place]) -> Named {
    let mut named = BTreeMap::new();
    let mut why = None;
    for (image, path) in apple::binaries(places, kind) {
        let mine: Vec<(usize, &Place)> = stack
            .iter()
            .enumerate()
            .filter(|(_, p)| p.image == image)
            .collect();
        let Some((_, first)) = mine.first() else {
            continue;
        };
        let run = |call: Result<Call, Fail>| -> Option<String> {
            let out = tools.run(&call.ok()?, stop, &mut |_| {}).ok()?;
            Some(String::from_utf8_lossy(&out).into_owned())
        };
        let built = run(apple::xcrun(tools, "dwarfdump").map(|c| c.arg("--uuid").arg(&path)))
            .unwrap_or_default();
        if first.build.is_empty() || !plain(&built).contains(&first.build) {
            why = Some(NO_BUILD.to_owned());
            continue;
        }
        // Offsets from the start of the file: it is as if loaded at a place
        // of our choice.
        let base = 0x1_0000_0000u64;
        let call = apple::xcrun(tools, "atos").map(|c| {
            c.args(["-arch", "arm64", "-fullPath", "-l"])
                .arg(format!("0x{base:x}"))
                .arg("-o")
                .arg(&path)
                .args(mine.iter().map(|(_, p)| format!("0x{:x}", base + p.offset)))
        });
        let Some(said) = run(call) else {
            why = Some("Xcode's atos did not read the app".to_owned());
            continue;
        };
        for ((n, _), line) in mine.iter().zip(said.lines()) {
            // `name (in H2TV) (/…/file.rs:120)`; an address when it has none.
            let Some((name, rest)) = line.split_once(" (in ") else {
                continue;
            };
            let file = rest
                .rsplit_once(" (")
                .map(|(_, f)| f.trim_end_matches(')'))
                .filter(|f| f.contains(':'))
                .unwrap_or_default();
            named.insert(*n, (name.to_owned(), file.to_owned()));
        }
    }
    (named, why)
}

// The Quest's.

fn quest(
    tools: &dyn Tools,
    stop: &Stop,
    places: &Places,
    device: &Device,
) -> Result<Vec<Crash>, Fail> {
    let out = tools.run(
        &adb(tools)
            .args(["-s", &device.id, "logcat", "-b", "crash", "-d"])
            .args(["-v", "epoch"]),
        stop,
        &mut |_| {},
    )?;
    let text = String::from_utf8_lossy(&out);
    let host = places.work.join("quest/libquest_host.so");
    let mut all = Vec::new();
    for (mut crash, stack) in tombstones(&text) {
        let (named, why) = symbolizer(tools, stop, &host, &stack);
        crash.commit =
            Some(Receipt::read(places, "quest").commit).filter(|c| why.is_none() && !c.is_empty());
        crash.frames = frames(&stack, &named);
        crash.unnamed = why;
        all.push(crash);
    }
    Ok(all)
}

/// The crashes of the game in Android's own log of them.
fn tombstones(text: &str) -> Vec<(Crash, Vec<Place>)> {
    let mut out: Vec<(Crash, Vec<Place>)> = Vec::new();
    let mut mine = false;
    for line in text.lines() {
        // `     1798971072.123  4242  4250 F DEBUG   : words`
        let Some((head, words)) = line.split_once(": ") else {
            continue;
        };
        let words = words.trim();
        if words.starts_with("*** ***") {
            mine = false;
        } else if words.contains(">>> ") && words.starts_with("pid:") {
            mine = words.contains(&format!(">>> {BUNDLE} <<<"));
            if mine {
                let secs = head
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.split('.').next()?.parse().ok())
                    .unwrap_or(0);
                let crash = Crash {
                    id: format!("quest-{secs}-{}", out.len()),
                    at: at(secs),
                    what: what("", "").to_owned(),
                    said: String::new(),
                    commit: None,
                    frames: Vec::new(),
                    unnamed: None,
                };
                out.push((crash, Vec::new()));
            }
        } else if mine && let Some((crash, stack)) = out.last_mut() {
            if words.starts_with("signal ") {
                let signal = words
                    .split_once('(')
                    .and_then(|(_, s)| s.split_once(')'))
                    .map_or("", |(s, _)| s);
                what(signal, "").clone_into(&mut crash.what);
                words.clone_into(&mut crash.said);
            } else if let Some(why) = words.strip_prefix("Abort message: ") {
                crash.said = format!("{}, {}", crash.said, why.trim_matches('\''));
            } else if words.starts_with('#')
                && let Some(place) = place(words)
            {
                stack.push(place);
            }
        }
    }
    out
}

/// `#00 pc 000000000012ab  /data/…/libquest_host.so (name+12) (BuildId: ab12)`
fn place(words: &str) -> Option<Place> {
    let mut parts = words.split_whitespace();
    parts.next()?;
    (parts.next()? == "pc").then_some(())?;
    let offset = u64::from_str_radix(parts.next()?, 16).ok()?;
    let image = parts.next()?;
    let build = words
        .split_once("(BuildId: ")
        .and_then(|(_, b)| b.split_once(')'))
        .map_or("", |(b, _)| b);
    let name = words
        .split_once(image)
        .and_then(|(_, rest)| rest.trim().strip_prefix('('))
        .filter(|rest| !rest.starts_with("BuildId"))
        .and_then(|rest| rest.split(['+', ')']).next())
        .unwrap_or_default();
    Some(Place {
        image: image.rsplit(['/', '!']).next()?.to_owned(),
        build: build.to_owned(),
        offset,
        name: name.to_owned(),
    })
}

fn symbolizer(tools: &dyn Tools, stop: &Stop, host: &Path, stack: &[Place]) -> Named {
    let mine: Vec<(usize, &Place)> = stack
        .iter()
        .enumerate()
        .filter(|(_, p)| p.image == "libquest_host.so")
        .collect();
    let Some((_, first)) = mine.first() else {
        return (BTreeMap::new(), None);
    };
    let sdk = Sdk::here();
    let run = |call: Call| {
        let out = tools.run(&call, stop, &mut |_| {}).ok()?;
        Some(String::from_utf8_lossy(&out).into_owned())
    };
    let notes = run(Call::new(sdk.llvm("llvm-readelf")).arg("-n").arg(host)).unwrap_or_default();
    if first.build.is_empty() || !notes.contains(&first.build) {
        return (BTreeMap::new(), Some(NO_BUILD.to_owned()));
    }
    let call = Call::new(sdk.llvm("llvm-symbolizer"))
        .args(["--demangle", "--inlines=false", "--output-style=GNU"])
        .arg(format!("--obj={}", host.display()))
        .args(mine.iter().map(|(_, p)| format!("0x{:x}", p.offset)));
    let Some(said) = run(call) else {
        return (
            BTreeMap::new(),
            Some("The Android tools did not read the app".to_owned()),
        );
    };
    let lines: Vec<&str> = said.lines().filter(|l| !l.is_empty()).collect();
    let named = mine
        .iter()
        .zip(lines.chunks_exact(2))
        .filter(|(_, pair)| pair[0] != "??")
        .map(|((n, _), pair)| (*n, (pair[0].to_owned(), pair[1].to_owned())))
        .collect();
    (named, None)
}

/// Where the reports that were copied here are.
pub fn dir(places: &Places) -> PathBuf {
    places.work.join("crashes")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::temp::Temp;
    use crate::tools::acted::Acted;

    const TOMBSTONE: &str = "\
     1798971072.123  4242  4250 F DEBUG   : *** *** *** *** *** *** ***
     1798971072.123  4242  4250 F DEBUG   : pid: 4200, tid: 4211, name: game  >>> com.h2recomp.quest.game <<<
     1798971072.123  4242  4250 F DEBUG   : signal 6 (SIGABRT), code -1 (SI_QUEUE), fault addr --------
     1798971072.123  4242  4250 F DEBUG   : Abort message: 'no picture'
     1798971072.123  4242  4250 F DEBUG   :       #00 pc 0000000000089abc  /apex/com.android.runtime/lib64/bionic/libc.so (abort+164) (BuildId: 11aa)
     1798971072.123  4242  4250 F DEBUG   :       #01 pc 000000000012ab  /data/app/x/lib/arm64/libquest_host.so (BuildId: ab12)
     1798971080.000  4300  4301 F DEBUG   : *** *** *** *** *** *** ***
     1798971080.000  4300  4301 F DEBUG   : pid: 9, tid: 9, name: other  >>> com.other <<<
     1798971080.000  4300  4301 F DEBUG   : signal 11 (SIGSEGV), code 1
";

    #[test]
    fn the_games_own_crash_is_read_out_of_androids_log() {
        let all = tombstones(TOMBSTONE);
        assert_eq!(all.len(), 1, "another app's is not the game's");
        let (crash, stack) = &all[0];
        assert_eq!(crash.at, at(1_798_971_072));
        assert!(crash.said.contains("SIGABRT") && crash.said.ends_with("no picture"));
        assert!(crash.what.contains("stopped itself"));
        assert_eq!(
            (stack[0].name.as_str(), stack[0].image.as_str()),
            ("abort", "libc.so")
        );
        assert_eq!((stack[1].offset, stack[1].build.as_str()), (0x12ab, "ab12"));
    }

    #[test]
    fn names_are_only_given_for_the_same_build() {
        let stack = tombstones(TOMBSTONE).remove(0).1;
        let of = |build: &'static str| {
            let tools = Acted::default().says("llvm-readelf", build).says(
                "llvm-symbolizer",
                "h2host::frame::tick::h0123456789abcdef\n/home/x/h2/crates/apps/h2host/src/frame.rs:214:9\n",
            );
            symbolizer(&tools, &Stop::default(), Path::new("host.so"), &stack)
        };
        let (named, why) = of("Build ID: ab12");
        assert_eq!(why, None);
        let frames = frames(&stack, &named);
        assert_eq!(
            frames[1],
            Frame {
                name: "h2host::frame::tick".into(),
                place: "crates/apps/h2host/src/frame.rs:214".into(),
                ours: true
            }
        );
        assert!(!frames[0].ours);
        let (named, why) = of("Build ID: ffff");
        assert!(named.is_empty() && why.is_some());
        assert_eq!(super::frames(&stack, &named)[1].name, "0x12ab");
    }

    #[test]
    fn apples_reports_are_told_apart_and_read() {
        let answer = json!({ "result": { "files": [
            { "relativePath": "H2TV-2026-12-26-090000.ips" },
            { "relativePath": "JetsamEvent-2026-12-27-100000.ips" },
            { "relativePath": "Other-2026-12-27-110000.ips" },
            { "relativePath": "H2TV-2026-12-27-101112.ips" } ] } });
        let names = listed(&answer, "H2TV");
        assert_eq!(names[0], "H2TV-2026-12-27-101112.ips");
        assert_eq!(names.len(), 3);

        let head = json!({ "timestamp": "2027-01-03 11:11:12.00 +0100" });
        let body = json!({
            "exception": { "type": "EXC_CRASH", "signal": "SIGABRT" },
            "termination": { "namespace": "SIGNAL", "indicator": "Abort trap: 6" },
            "faultingThread": 1,
            "threads": [ {}, { "frames": [ { "imageOffset": 4660, "imageIndex": 0 } ] } ],
            "usedImages": [ { "name": "H2TV", "uuid": "AB-12" } ]
        });
        let text = format!("{head}\n{body:#}");
        let (crash, stack) = report("H2TV-1.ips", &text, "H2TV").unwrap();
        assert_eq!(crash.at, at(1_798_971_072), "its time zone counts");
        assert_eq!(crash.said, "EXC_CRASH, SIGABRT, Abort trap: 6");
        assert_eq!((stack[0].offset, stack[0].build.as_str()), (4660, "ab12"));

        let body = json!({ "processes": [ { "name": "Music" },
            { "name": "H2TV", "reason": "per-process-limit" } ] });
        let text = format!("{head}\n{body}");
        let (crash, _) = report("JetsamEvent-1.ips", &text, "H2TV").unwrap();
        assert!(crash.what.contains("more memory"));
        assert!(report("JetsamEvent-1.ips", &text, "H2iOS").is_none());
        assert!(report("H2TV-1.ips", "cut", "H2TV").is_none());
    }

    #[test]
    fn a_device_with_no_crash_has_none() {
        let temp = Temp::new("crashes");
        let places = crate::build::tests::places(&temp);
        let quest = crate::build::tests::device(Kind::Quest);
        let none = of(&Acted::default(), &Stop::default(), &places, &quest);
        assert_eq!(none, Ok(Vec::new()));
        let xbox = crate::build::tests::device(Kind::Xbox);
        let none = of(&Acted::default(), &Stop::default(), &places, &xbox);
        assert_eq!(none, Ok(Vec::new()));
    }
}
