//! The board in words, for the page, the toolbar and the API alike.

use std::time::SystemTime;

use host_shell::Host;
use host_shell::words::this_computer;
use serde_json::{Value, json};

use crate::devices::{Beside, Board, Crash, Device, Holds, Item, Joins, Kind, Level, Line, Live, Mend, Met, Need, Reach, Run, SetUp, Sort, Stage, Stands, Step, Store, Trouble, View};

/// This computer at the start of a line: `This Mac`.
pub fn here() -> String {
    let words = this_computer();
    let mut chars = words.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// How long ago `time` was, in a few words.
pub fn ago(time: SystemTime) -> String {
    let s = SystemTime::now().duration_since(time).unwrap_or_default().as_secs();
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86_400 => format!("{} h ago", s / 3600),
        86_400..172_800 => "1 day ago".into(),
        _ => format!("{} days ago", s / 86_400),
    }
}

/// Seconds as a clock says them.
pub fn clock(seconds: f32) -> String {
    let s = seconds.max(0.0) as u64;
    if s < 3600 { format!("{}:{:02}", s / 60, s % 60) } else { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) }
}

/// Time left, no finer than it is known: `About 2 min left`.
pub fn left(seconds: f32) -> String {
    match seconds {
        s if s < 10.0 => "A few seconds left".to_owned(),
        s if s < 55.0 => format!("About {} s left", (s / 10.0).ceil() as u32 * 10),
        s => format!("About {} min left", ((s / 60.0).round() as u32).max(1)),
    }
}

pub fn size(bytes: u64) -> String {
    const MB: f64 = 1_048_576.0;
    let tenths = |n: f64| format!("{n:.1}").trim_end_matches(".0").to_owned();
    match bytes as f64 / MB {
        mb if mb >= 1024.0 => format!("{} GB", tenths(mb / 1024.0)),
        mb if mb >= 0.1 => format!("{} MB", if mb >= 10.0 { format!("{mb:.0}") } else { tenths(mb) }),
        _ => format!("{} KB", bytes.div_ceil(1024)),
    }
}

/// Whether it is here, in a few words.
pub fn reach(of: Reach) -> String {
    match of {
        Reach::Usb => "On a cable".to_owned(),
        Reach::Network => "On the network".to_owned(),
        Reach::Asleep => "Asleep".to_owned(),
        Reach::Locked => "Locked".to_owned(),
        Reach::Untrusted => "Not set up".to_owned(),
        Reach::Away(None) => "Not here".to_owned(),
        Reach::Away(Some(at)) => format!("Not here, seen {}", ago(at)),
    }
}

/// An Apple TV that is only offering itself to be paired.
pub fn unpaired(device: &Device) -> bool {
    (device.kind, device.reach) == (Kind::AppleTv, Reach::Untrusted) && device.never.is_none()
}

/// Whether this device is here, in a few words.
pub fn here_is(device: &Device) -> String {
    if unpaired(device) { "Not paired yet".to_owned() } else { reach(device.reach) }
}

/// What that means for playing on it.
pub fn reach_does(of: Reach) -> String {
    match of {
        Reach::Usb => "A cable is the fastest way to send the game".to_owned(),
        Reach::Network => "The game goes over the network. A cable is faster".to_owned(),
        Reach::Asleep => "It is woken when you play on it. If it stays asleep, wake it by hand".to_owned(),
        Reach::Locked => "Unlock it, and the game starts".to_owned(),
        Reach::Untrusted => format!("It was found, and has not agreed to {} yet", this_computer()),
        Reach::Away(_) => "Turn it on, and connect it to this network or with a cable".to_owned(),
    }
}

/// What is on it, in a few words.
pub fn holds(of: &Holds) -> String {
    match of {
        Holds::Unknown => "Not looked at yet".to_owned(),
        Holds::Nothing => "The game is not on it yet".to_owned(),
        Holds::Game { current: true, .. } => "The game on it is current".to_owned(),
        Holds::Game { at: Some(at), .. } => format!("The game on it is older, from {}", ago(*at)),
        Holds::Game { commit: Some(commit), .. } => format!("The game on it is older, from {commit}"),
        Holds::Game { .. } => "The game on it is older".to_owned(),
    }
}

/// The line under its name: whether it is here, and what is on it.
pub fn line(of: &Device) -> String {
    match (&of.never, of.reach, &of.holds) {
        (Some(_), ..) => "Can't be played on from here".to_owned(),
        (_, Reach::Usb | Reach::Network, Holds::Game { current: true, .. }) => format!("{}, current", reach(of.reach)),
        (_, Reach::Usb | Reach::Network, Holds::Game { .. }) => format!("{}, older game", reach(of.reach)),
        _ => reach(of.reach),
    }
}

/// `iPhone 18 Pro, iOS 27.1`.
pub fn model(of: &Device) -> String {
    let model = if of.model.is_empty() { of.kind.words() } else { &of.model };
    if of.os.is_empty() { model.to_owned() } else { format!("{model}, {}", of.os) }
}

pub fn stage(of: Stage) -> &'static str {
    match of {
        Stage::Check => "Ready",
        Stage::Build => "Built",
        Stage::Content => "Maps",
        Stage::Install => "Installed",
        Stage::Start => "Started",
        Stage::Connect => "Connected",
    }
}

pub fn stage_does(of: Stage) -> &'static str {
    match of {
        Stage::Check => "Looks at the tools, the disc and the device",
        Stage::Build => "Builds what changed since the last time",
        Stage::Content => "Sends the maps and packages it does not have yet",
        Stage::Install => "Signs the game and puts it on the device",
        Stage::Start => "Starts it there",
        Stage::Connect => "Waits until the game answers, so its picture and log come here",
    }
}

/// A stage under way, for when the machinery says nothing itself.
fn stage_doing(of: Stage) -> &'static str {
    match of {
        Stage::Check => "Looking at what is needed",
        Stage::Build => "Building the game",
        Stage::Content => "Sending maps",
        Stage::Install => "Putting it on the device",
        Stage::Start => "Starting it",
        Stage::Connect => "Waiting for the game to answer",
    }
}

/// What a run does now.
pub fn doing(run: &Run) -> String {
    if run.stopping {
        return "Stopping".to_owned();
    }
    match run.at() {
        Some(step) if !step.now.is_empty() => step.now.clone(),
        Some(step) => stage_doing(step.stage).to_owned(),
        None => "Starting".to_owned(),
    }
}

/// How a step of a run stands, for its tooltip.
pub fn step(of: &Step) -> String {
    let last = of.last_s.map(|s| format!("{} last time", clock(s)));
    match (&of.stands, last) {
        (Stands::Waits, Some(last)) => format!("It took {last}"),
        (Stands::Waits, None) => "Not done yet".to_owned(),
        (Stands::Now { since_s, .. }, Some(last)) => format!("{} so far, {last}", clock(*since_s)),
        (Stands::Now { since_s, .. }, None) => format!("{} so far", clock(*since_s)),
        (Stands::Done(Some(s)), _) => format!("Took {}", clock(*s)),
        (Stands::Done(None), _) => "There was nothing to do".to_owned(),
        (Stands::Failed, _) => "It failed here".to_owned(),
    }
}

/// The log from this level up, as its switch says it.
pub fn level(of: Level) -> &'static str {
    match of {
        Level::Debug => "All",
        Level::Info => "Info",
        Level::Warning => "Warnings",
        Level::Error => "Errors",
    }
}

pub fn sort(of: Sort) -> &'static str {
    match of {
        Sort::Map => "Maps",
        Sort::Package => "Packages",
        Sort::Save => "Saves",
    }
}

pub fn beside(of: Beside) -> &'static str {
    match of {
        Beside::Same => "The same as here",
        Beside::Behind => "Older than here",
        Beside::Ahead => "Newer than here",
        Beside::There => "Only there",
        Beside::Here => "Not sent",
    }
}

pub fn need(of: Need, kind: Kind) -> &'static str {
    match of {
        Need::Tools if kind.apple() => "Get Xcode",
        Need::Tools => "Get the Android tools",
        Need::Connect if kind == Kind::AppleTv => "Put it on this network",
        Need::Connect => "Connect it",
        Need::PairCode => "Pair it",
        Need::Trust => "Trust this computer",
        Need::DeveloperMode => "Turn on Developer Mode",
        Need::Signing => "Pick who signs the game",
        Need::UsbDebugging => "Allow USB debugging",
        Need::Address => "Type its address",
        Need::Link => "Let this computer follow the game on it",
        Need::Disc => "Choose the Halo 2 disc",
    }
}

/// How a need is met, on the device or here.
pub fn need_how(of: Need, kind: Kind) -> &'static str {
    match (of, kind) {
        (Need::Tools, k) if k.apple() => "Apple's Xcode builds and signs the game. It is free in the App Store, and large. Open it once when it is there.",
        (Need::Tools, _) => "The Android tools send the game to a headset. ick can install them; Google asks you to accept its terms.",
        (Need::Connect, Kind::AppleTv) => "Turn the Apple TV on, on the same network as this Mac. If the two were never paired, open Settings > Remotes and Devices > Remote App and Devices on it and leave that page open: until it is paired it can be seen only from there. Xcode can pair it too: press Pair in Xcode…, then + and Pair Nearby Device… there, and ick goes on by itself. If it still doesn't come up, macOS may keep ick from the network. ick can't see whether it does, so look that ick is on under Local Network.",
        (Need::Connect, Kind::Quest) => "Plug the headset into this computer with its USB cable, and put it on.",
        (Need::Connect, _) => "Plug it into this computer with a cable, and unlock it. Later it can come over the network.",
        (Need::Trust, _) => "Unlock it. A question comes up on its screen: Trust This Computer? Tap Trust and type its passcode.",
        (Need::PairCode, _) => "Leave Settings > Remotes and Devices > Remote App and Devices open on the Apple TV. It shows a six-digit code once ick asks it to pair, and the code is typed here. Or press Pair in Xcode…, then + and Pair Nearby Device… there. ick goes on by itself when it is paired.",
        (Need::DeveloperMode, Kind::Phone | Kind::Tablet) => "On the device, open Settings > Privacy & Security > Developer Mode and turn it on. It restarts.",
        (Need::DeveloperMode, Kind::AppleTv) => "On the Apple TV, open Settings > Privacy and Security > Developer Mode and turn it on. It restarts.",
        (Need::DeveloperMode, Kind::Quest) => "In the Meta Horizon app on your phone, pick the headset, then Headset settings > Developer Mode. Meta asks for a developer account, which is free.",
        (Need::DeveloperMode, Kind::Xbox) => "Install Dev Mode Activation from the store on the console, and follow it. Then turn on Device Portal in Dev Home.",
        (Need::Signing, _) => "Apple only starts apps that somebody signed. An Apple Account is enough: add it in Xcode, Settings > Accounts.",
        (Need::UsbDebugging, _) => "A question comes up in the headset: Allow USB debugging? Pick Always allow from this computer.",
        (Need::Address, _) => "Dev Home on the console shows its address on the network.",
        (Need::Link, _) => "ick sends levels there, reads its log and stops it. Only this computer can, and only games you build here.",
        (Need::Disc, _) => "The game on the device is made from your own Halo 2 disc image.",
    }
}

/// What a device that has not agreed to this computer yet waits for: what to
/// press, and where. None for one that asks nothing itself.
pub fn untrusted_how(kind: Kind) -> Option<&'static str> {
    let need = match kind {
        Kind::Phone | Kind::Tablet => Need::Trust,
        Kind::AppleTv => Need::PairCode,
        Kind::Quest => Need::UsbDebugging,
        _ => return None,
    };
    Some(need_how(need, kind))
}

/// The button that does what can be done of a need from here: its word and
/// what it does.
pub fn need_act(of: Need, kind: Kind) -> Option<(&'static str, &'static str)> {
    Some(match of {
        Need::Tools if kind.apple() => ("Open the App Store", "Shows Xcode in the App Store"),
        Need::Tools => ("Install them", "Downloads the Android tools and makes the key that signs the game"),
        Need::PairCode => ("Pair…", "Asks the Apple TV to pair. It shows a code then, which is typed here"),
        Need::Connect if kind == Kind::AppleTv => ("Local Network settings…", "Opens the page of macOS that says which apps may see what is on the network"),
        Need::Address => ("Connect", "Looks for the console at that address"),
        Need::Signing => ("Open Xcode", "Opens Xcode, where accounts are added under Settings"),
        Need::Link => ("Allow", "Makes a key that this computer alone has. Forget this device takes it back"),
        Need::Disc => ("Choose…", "Picks the disc image"),
        Need::DeveloperMode if matches!(kind, Kind::Quest | Kind::Xbox) => ("Show how…", "Opens the maker's own page about it"),
        Need::Connect | Need::Trust | Need::DeveloperMode | Need::UsbDebugging => return None,
    })
}

/// How a need stands, in a few words.
pub fn met(of: &Met) -> String {
    match of {
        Met::Looking => "Looking".to_owned(),
        Met::No => "To do".to_owned(),
        Met::Doing(words) | Met::Asks(words) | Met::Yes(words) | Met::Never(words) => words.clone(),
        Met::Unseen => "ick can't see this one. Say when it is done".to_owned(),
    }
}

/// What puts a failure right, as a button: its word and what it does.
pub fn mend(of: &Mend) -> (&'static str, &'static str) {
    match of {
        Mend::Again => ("Try again", "Does it again. What is done already is kept"),
        Mend::SetUp(kind, need) => (need_short(*need, *kind), "Goes to that step of its set-up"),
        Mend::Link => ("Link and play", "Makes a key that this computer alone has, then goes on. Forget this device takes it back"),
        Mend::ChooseDisc => ("Choose the disc…", "Picks the Halo 2 disc image, then does it again"),
        Mend::MakeRoom => ("See what is on it", "Shows what takes the room, so some of it can go"),
        Mend::Signing => ("Pick who signs it", "Opens Details at who signs the game"),
        Mend::Open => ("Open it there", "Brings the game to the device's screen as it is, and connects to it. Nothing is built or sent"),
    }
}

/// A need as a button that goes to it.
fn need_short(of: Need, kind: Kind) -> &'static str {
    match of {
        Need::Connect => "Connect it…",
        _ => need(of, kind),
    }
}

/// Why nothing for `kind` can be done on this computer, whatever is set up.
pub fn kind_off(kind: Kind, host: Host) -> Option<String> {
    if host == Host::Browser {
        return Some("A browser can't reach your devices. Install ick on a computer to play on them".to_owned());
    }
    let here = if host == Host::Windows { "Windows" } else { "Linux" };
    (kind.apple() && host != Host::Mac).then(|| format!("{} needs a Mac: Apple's tools run nowhere else. From {here}, ick plays on a Quest and an Xbox", kind.words()))
}

/// How it stands with a game that may run there already, for the device's
/// row. A device that is not here has that to say, and no more.
pub fn joins(of: &Joins, reach: Reach) -> Option<&'static str> {
    match of {
        Joins::Tries if matches!(reach, Reach::Away(_)) => Some("Looking for it…"),
        Joins::Tries => Some("Looking for its game…"),
        Joins::Away(_) if matches!(reach, Reach::Away(_)) => None,
        Joins::Away(_) => Some("Can't be reached"),
        Joins::Behind(_) => Some("Game in the background"),
        Joins::Shut(why) if why.mend == Some(Mend::Link) => Some("Not linked"),
        Joins::Shut(_) => Some("Game doesn't answer"),
    }
}

/// What keeps it from connecting and what to do, for a tooltip.
pub fn joins_help(of: &Joins) -> Option<String> {
    of.trouble().map(|t| format!("{}. {}", t.what, t.todo))
}

/// How much of a run is done, by its steps, for a bar too small to have
/// them all.
pub fn share(run: &Run) -> f32 {
    let done = run.steps.iter().map(|s| match s.stands {
        Stands::Done(_) => 1.0,
        Stands::Now { share, .. } => share.unwrap_or(0.0),
        Stands::Waits | Stands::Failed => 0.0,
    });
    done.sum::<f32>() / run.steps.len().max(1) as f32
}

/// The lines of `log` that are as serious as `level` and have every word of
/// `find` in them, by their place.
pub fn found(log: &[Line], level: Level, find: &str) -> Vec<usize> {
    let find = find.to_lowercase();
    let asked: Vec<&str> = find.split_whitespace().collect();
    let has = |line: &Line| {
        if asked.is_empty() {
            return true;
        }
        let whole = format!("{} {}", line.from, line.words).to_lowercase();
        asked.iter().all(|word| whole.contains(word))
    };
    log.iter().enumerate().filter(|(_, line)| line.level >= level && has(line)).map(|(n, _)| n).collect()
}

/// A line of the log as text.
pub fn log_line(line: &Line) -> String {
    format!("{} {:7} {}: {}", clock(line.at_s), line.level.key(), line.from, line.words)
}

/// A crash as text, to paste somewhere.
pub fn crash(of: &Crash, device: &str) -> String {
    let mut out = format!("{}\n{} on {device}", of.what, of.said);
    if let Some(at) = of.at {
        out.push_str(&format!(", {}", ago(at)));
    }
    if let Some(commit) = &of.commit {
        out.push_str(&format!(", built from {commit}"));
    }
    for (n, frame) in of.frames.iter().enumerate() {
        out.push_str(&format!("\n{n:3}  {}", frame.name));
        if !frame.place.is_empty() {
            out.push_str(&format!("  {}", frame.place));
        }
    }
    out
}

fn secs(time: Option<SystemTime>) -> Value {
    time.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(Value::Null, |d| json!(d.as_secs()))
}

fn trouble(of: &Trouble) -> Value {
    json!({ "what": of.what, "todo": of.todo, "said": of.said })
}

pub fn device_json(board: &Board, of: &Device, goes: bool) -> Value {
    let holds = match &of.holds {
        Holds::Unknown => json!(null),
        Holds::Nothing => json!({ "game": false }),
        Holds::Game { commit, at, current } => json!({ "game": true, "commit": commit, "at": secs(*at), "current": current }),
    };
    let reach = match of.reach {
        Reach::Usb => "usb",
        Reach::Network => "network",
        Reach::Asleep => "asleep",
        Reach::Locked => "locked",
        Reach::Untrusted => "untrusted",
        Reach::Away(_) => "away",
    };
    let state = match (board.run(&of.id), board.live(&of.id)) {
        (Some(run), _) if run.failed() => "failed",
        (Some(_), _) => "on-its-way",
        (_, Some(live)) if live.paused => "paused",
        (_, Some(_)) => "running",
        _ => "idle",
    };
    json!({
        "id": of.id, "name": of.name, "kind": of.kind.key(), "model": of.model, "code": of.code, "os": of.os,
        "reach": reach, "holds": holds, "never": of.never, "state": state, "target": goes,
        "joins": board.joins(&of.id).map(joins_json),
    })
}

fn joins_json(of: &Joins) -> Value {
    let state = match of {
        Joins::Tries => "looking",
        Joins::Away(_) => "away",
        Joins::Behind(_) => "background",
        Joins::Shut(_) => "refused",
    };
    json!({ "state": state, "trouble": of.trouble().map(trouble) })
}

pub fn run_json(of: &Run) -> Value {
    let steps: Vec<Value> = of
        .steps
        .iter()
        .map(|s| {
            let (state, share, took) = match s.stands {
                Stands::Waits => ("waits", None, None),
                Stands::Now { since_s, share } => ("now", share, Some(since_s)),
                Stands::Done(took) => ("done", None, took),
                Stands::Failed => ("failed", None, None),
            };
            json!({ "stage": s.stage.key(), "state": state, "share": share, "seconds": took, "last_seconds": s.last_s, "now": s.now })
        })
        .collect();
    json!({
        "plays": of.plays, "steps": steps, "left_seconds": of.left_s(), "stopping": of.stopping,
        "trouble": of.trouble.as_ref().map(trouble),
    })
}

/// How the game's picture comes, for the line under it.
pub fn view(of: &View) -> String {
    match of {
        View::None(_) | View::Waits => String::new(),
        View::Stills { age_s } if *age_s < 60.0 => format!("A picture from {} s ago", age_s.round() as u32),
        View::Stills { age_s } => format!("A picture from {} min ago", (age_s / 60.0) as u32),
        View::Live { per_s, held } => {
            let n = per_s.round().max(1.0) as u32;
            let rate = format!("{n} picture{} a second", if n == 1 { "" } else { "s" });
            if *held { format!("{rate}, fewer so that the game keeps its speed") } else { rate }
        }
    }
}

pub fn live_json(of: &Live) -> Value {
    let (view, why, per_s) = match &of.view {
        View::None(why) => ("none", Some(why.clone()), None),
        View::Waits => ("waits", None, None),
        View::Stills { .. } => ("stills", None, None),
        View::Live { per_s, .. } => ("live", None, Some(*per_s)),
    };
    let follows = of.follows.as_ref().map(|f| json!({ "names": f.names, "now": f.now, "share": f.share }));
    json!({
        "follows": follows,
        "stopped": of.stopped.as_ref().map(|t| format!("{}. {}", t.what, t.todo)),
        "plays": of.plays, "seconds": of.for_s, "paused": of.paused, "edits": of.edits,
        "picture": view, "picture_off": why, "pictures_a_second": per_s, "size": of.shot.size,
        "frame_ms": of.frame_ms, "memory_mb": of.memory_mb, "memory_most_mb": of.memory_most,
        "steps_off": of.steps_off, "debugger_off": of.debugger_off,
        "log": { "first": of.first, "count": of.log.len() },
    })
}

pub fn line_json(n: u64, of: &Line) -> Value {
    json!({ "n": n, "seconds": of.at_s, "level": of.level.key(), "from": of.from, "words": of.words })
}

pub fn crash_json(of: &Crash, whole: bool) -> Value {
    let mut out = json!({ "id": of.id, "at": secs(of.at), "what": of.what, "said": of.said, "commit": of.commit, "unnamed": of.unnamed });
    if whole {
        out["frames"] = of.frames.iter().map(|f| json!({ "name": f.name, "place": f.place, "ours": f.ours })).collect();
    }
    out
}

fn item_json(of: &Item) -> Value {
    let beside = match of.beside {
        Beside::Same => "same",
        Beside::Behind => "behind",
        Beside::Ahead => "ahead",
        Beside::There => "there",
        Beside::Here => "here",
    };
    json!({
        "id": of.id, "sort": of.sort.key(), "name": of.name, "bytes": of.bytes, "at": secs(of.at),
        "beside": beside, "moves": of.moves, "off": of.off,
    })
}

pub fn store_json(of: &Store) -> Value {
    let items: Vec<Value> = of.items.iter().map(item_json).collect();
    json!({ "items": items, "free": of.free, "whole": of.whole, "reads": of.reads, "trouble": of.trouble.as_ref().map(trouble) })
}

pub fn set_up_json(of: &SetUp) -> Value {
    let needs: Vec<Value> = of
        .needs
        .iter()
        .map(|(need, state)| {
            let key = match state {
                Met::Looking => "looking",
                Met::No => "no",
                Met::Doing(_) => "doing",
                Met::Asks(_) => "asks",
                Met::Unseen => "unseen",
                Met::Yes(_) => "yes",
                Met::Never(_) => "never",
            };
            json!({ "need": need.key(), "state": key, "words": met(state), "title": self::need(*need, of.kind), "how": need_how(*need, of.kind), "typed": need.typed() || matches!(state, Met::Asks(_)) })
        })
        .collect();
    json!({ "kind": of.kind.key(), "needs": needs, "next": of.next().map(Need::key), "about": of.about, "device": of.device, "trouble": of.trouble.as_ref().map(trouble) })
}

#[cfg(test)]
mod tests {
    use super::super::stand_in;
    use super::*;

    #[test]
    fn time_left_is_what_the_last_time_took_less_what_is_done() {
        let mut run = stand_in::run("tv");
        assert!(run.at().is_some_and(|s| s.stage == Stage::Content));
        let left = run.left_s().unwrap();
        assert!(left > 0.0 && left < 200.0, "{left}");
        run.steps[5].last_s = None;
        assert_eq!(run.left_s(), None, "a step that was never timed is no guess");
        assert_eq!(super::left(4.0), "A few seconds left");
        assert_eq!(super::left(31.0), "About 40 s left");
        assert_eq!(super::left(130.0), "About 2 min left");
    }

    #[test]
    fn a_device_not_trusted_yet_says_what_to_press_on_it() {
        for kind in [Kind::Phone, Kind::Tablet] {
            let how = untrusted_how(kind).unwrap();
            assert!(how.contains("Trust This Computer") && how.contains("Tap Trust"), "{how}");
        }
        assert!(untrusted_how(Kind::Quest).unwrap().contains("Allow USB debugging"));
        assert!(untrusted_how(Kind::AppleTv).unwrap().contains("six-digit code"));
    }

    #[test]
    fn a_row_says_why_it_is_not_connected_and_an_absent_device_only_that_it_is_absent() {
        let behind = stand_in::behind("Living Room");
        assert_eq!(super::joins(&behind, Reach::Network), Some("Game in the background"));
        assert!(joins_help(&behind).unwrap().contains("Open it on the device"));
        assert_eq!(mend(&behind.trouble().unwrap().mend.clone().unwrap()).0, "Open it there");
        let away = Joins::Away(behind.trouble().unwrap().clone());
        assert_eq!(super::joins(&away, Reach::Away(None)), None);
        assert_eq!(super::joins(&away, Reach::Network), Some("Can't be reached"));
        assert_eq!(joins_help(&Joins::Tries), None);
    }

    #[test]
    fn a_television_nobody_paired_says_so_and_where_it_can_be_seen() {
        let mut tv = stand_in::board().devices.into_iter().find(|d| d.kind == Kind::AppleTv).unwrap();
        tv.reach = Reach::Untrusted;
        assert_eq!(here_is(&tv), "Not paired yet");
        tv.kind = Kind::Phone;
        assert_eq!(here_is(&tv), "Not set up");
        let how = need_how(Need::Connect, Kind::AppleTv);
        assert!(how.contains("Remote App and Devices") && how.contains("leave that page open") && how.contains("Local Network"));
        assert!(!Need::PairCode.typed(), "the television is asked first");
    }

    #[test]
    fn every_need_of_a_kind_says_how_it_is_done() {
        for kind in Kind::ALL {
            assert_eq!(Kind::of_key(kind.key()), Some(kind));
            for need in Need::of(kind) {
                assert!(!super::need(*need, kind).is_empty() && need_how(*need, kind).ends_with('.'), "{kind:?} {need:?}");
                assert!(!need.typed() || need_act(*need, kind).is_some(), "{need:?}: what is typed is sent");
                assert_eq!(Need::of_key(need.key()), Some(*need));
            }
            assert_eq!(Need::of(kind).last(), Some(&Need::Disc));
        }
    }

    #[test]
    fn the_log_is_searched_by_words_and_by_how_serious_a_line_is() {
        let live = stand_in::live("tv", stand_in::LIVE);
        assert_eq!(found(&live.log, Level::Debug, "").len(), live.log.len());
        let bad = found(&live.log, Level::Warning, "");
        assert!(!bad.is_empty() && bad.iter().all(|n| live.log[*n].level >= Level::Warning));
        let render = found(&live.log, Level::Debug, "RENDER draws");
        assert!(!render.is_empty() && render.iter().all(|n| live.log[*n].from == "render"), "any case, every word, and the part it is from");
        assert!(found(&live.log, Level::Debug, "no such words").is_empty());
    }

    #[test]
    fn a_picture_says_how_often_it_comes_or_how_old_it_is() {
        assert_eq!(view(&stand_in::LIVE), "15 pictures a second");
        assert_eq!(view(&View::Live { per_s: 0.9, held: false }), "1 picture a second");
        assert_eq!(view(&View::Live { per_s: 4.2, held: true }), "4 pictures a second, fewer so that the game keeps its speed");
        assert_eq!(view(&View::Stills { age_s: 4.2 }), "A picture from 4 s ago");
        assert_eq!(view(&View::Stills { age_s: 130.0 }), "A picture from 2 min ago");
        assert_eq!(view(&View::Waits), "");
    }

    #[test]
    fn sizes_and_clocks_are_short() {
        assert_eq!((size(900).as_str(), size(5_400_000).as_str(), size(7_516_192_768).as_str()), ("1 KB", "5.1 MB", "7 GB"));
        assert_eq!((clock(65.4).as_str(), clock(3725.0).as_str()), ("1:05", "1:02:05"));
    }
}
