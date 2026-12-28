//! Linux. The desktop is asked over the session's D-Bus (`dbus.rs` has the
//! messages): one connection on a thread of its own, opened by the first
//! thing that needs it. No call waits for an answer. What is asked for keeps
//! its last answer in [`State`].

use std::collections::HashMap;
use std::env;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::dbus::{self, Came, Place, Value};
use crate::look::Look;
use crate::notice::{self, Notice, Standing};
use crate::progress::Progress;

const BUS: Place = Place { to: "org.freedesktop.DBus", path: "/org/freedesktop/DBus", interface: "org.freedesktop.DBus" };
const NOTES: Place = Place { to: "org.freedesktop.Notifications", path: "/org/freedesktop/Notifications", interface: "org.freedesktop.Notifications" };
const SETTINGS: Place = Place { to: "org.freedesktop.portal.Desktop", path: "/org/freedesktop/portal/desktop", interface: "org.freedesktop.portal.Settings" };
const INHIBIT: Place = Place { interface: "org.freedesktop.portal.Inhibit", ..SETTINGS };
const REQUEST: Place = Place { interface: "org.freedesktop.portal.Request", ..SETTINGS };
const FILES: Place = Place { to: "org.freedesktop.FileManager1", path: "/org/freedesktop/FileManager1", interface: "org.freedesktop.FileManager1" };
/// The signal Ubuntu's dock, Plasma's taskbar and others read.
const LAUNCHER: Place = Place { to: "", path: "/", interface: "com.canonical.Unity.LauncherEntry" };
/// The app's desktop entry, by which a desktop knows its icon.
const ENTRY: &str = "ick";

/// What an answer is for.
enum Then {
    Nothing,
    /// The desktop's number of our notice.
    Shown(u32),
    Dark,
    Accent,
    Motion,
    /// The request that keeps the machine awake.
    Awake(u32),
    /// The folder to open when no file manager answers.
    Reveal(std::ffi::OsString),
}

struct Ask {
    place: Place,
    path: Option<String>,
    member: &'static str,
    body: Vec<Value>,
    then: Then,
}

impl Ask {
    fn new(place: Place, member: &'static str, body: Vec<Value>) -> Self {
        Self { place, path: None, member, body, then: Then::Nothing }
    }

    fn then(self, then: Then) -> Self {
        Self { then, ..self }
    }
}

#[derive(Default)]
struct State {
    /// The bus could not be reached, or went.
    gone: bool,
    look: Look,
    /// Our notice for each of the desktop's.
    notices: HashMap<u32, u32>,
    /// The request each [`Awake`] made, once it is answered, and those let
    /// go before it was.
    awake: HashMap<u32, String>,
    let_go: Vec<u32>,
    last_awake: u32,
    then: HashMap<u32, Then>,
}

fn state() -> MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Sends `ask`, opening the connection the first time.
fn send(ask: Ask) {
    static ASKS: OnceLock<Mutex<Sender<Ask>>> = OnceLock::new();
    let bus = ASKS.get_or_init(|| {
        let (tx, rx) = channel();
        let began = std::thread::Builder::new().name("host-shell-bus".into()).spawn(move || {
            let _ = talk(&rx);
            state().gone = true;
        });
        state().gone = began.is_err();
        Mutex::new(tx)
    });
    let _ = bus.lock().unwrap_or_else(|e| e.into_inner()).send(ask);
}

/// Sends what is asked for until the bus goes.
fn talk(asks: &Receiver<Ask>) -> io::Result<()> {
    let mut bus = connect()?;
    let mut serial = 0;
    let mut write = |ask: Ask| {
        serial += 1;
        if !matches!(ask.then, Then::Nothing) {
            state().then.insert(serial, ask.then);
        }
        bus.write_all(&dbus::message(serial, ask.place, ask.path.as_deref(), ask.member, &ask.body))
    };
    write(Ask::new(BUS, "Hello", Vec::new()))?;
    let rule = "type='signal',interface='org.freedesktop.Notifications'";
    write(Ask::new(BUS, "AddMatch", vec![Value::str(rule)]))?;
    let from = bus_reader()?;
    std::thread::Builder::new().name("host-shell-answers".into()).spawn(move || {
        let _ = listen(from);
        state().gone = true;
    })?;
    for ask in asks {
        write(ask)?;
    }
    Ok(())
}

/// The connection that [`connect`] made, to read from.
fn bus_reader() -> io::Result<UnixStream> {
    READER.lock().unwrap_or_else(|e| e.into_inner()).take().ok_or_else(|| io::Error::other("no connection"))
}

static READER: Mutex<Option<UnixStream>> = Mutex::new(None);

/// Opens the session's bus and says who we are.
fn connect() -> io::Result<UnixStream> {
    let address = env::var("DBUS_SESSION_BUS_ADDRESS").ok();
    let address = address.or_else(|| Some(format!("unix:path={}/bus", env::var("XDG_RUNTIME_DIR").ok()?)));
    let address = address.ok_or_else(|| io::Error::other("no session bus"))?;
    let mut bus = address.split(';').find_map(reach).ok_or_else(|| io::Error::other("no session bus answers"))?;
    // SAFETY: answers a number and changes nothing.
    let uid = unsafe { libc::getuid() };
    let hex: String = uid.to_string().bytes().map(|b| format!("{b:02x}")).collect();
    bus.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes())?;
    let mut line = Vec::new();
    while !line.ends_with(b"\r\n") {
        let mut byte = [0];
        bus.read_exact(&mut byte)?;
        line.push(byte[0]);
        if line.len() > 512 {
            return Err(io::Error::other("the bus did not answer"));
        }
    }
    if !line.starts_with(b"OK ") {
        return Err(io::Error::other("the bus refused us"));
    }
    bus.write_all(b"BEGIN\r\n")?;
    *READER.lock().unwrap_or_else(|e| e.into_inner()) = Some(bus.try_clone()?);
    Ok(bus)
}

/// One address of the bus: `unix:path=/run/user/1000/bus,guid=…`.
fn reach(address: &str) -> Option<UnixStream> {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::SocketAddr;
    let parts = address.strip_prefix("unix:")?.split(',').filter_map(|p| p.split_once('='));
    for (key, value) in parts {
        match key {
            "path" => return UnixStream::connect(value).ok(),
            "abstract" => return UnixStream::connect_addr(&SocketAddr::from_abstract_name(value).ok()?).ok(),
            _ => {}
        }
    }
    None
}

fn listen(mut bus: UnixStream) -> io::Result<()> {
    loop {
        let mut bytes = vec![0; dbus::HEAD];
        bus.read_exact(&mut bytes)?;
        let head = bytes[..].try_into().unwrap_or([0; dbus::HEAD]);
        let rest = dbus::rest(&head).ok_or_else(|| io::Error::other("a message that does not read"))?;
        bytes.resize(dbus::HEAD + rest, 0);
        bus.read_exact(&mut bytes[dbus::HEAD..])?;
        if let Some(came) = dbus::read(&bytes) {
            hear(came);
        }
    }
}

fn hear(came: Came) {
    if came.kind == dbus::SIGNAL {
        return if came.interface == NOTES.interface {
            heard(&came.member, &came.body)
        };
    }
    let Some(then) = state().then.remove(&came.answers) else { return };
    if came.kind == dbus::ERROR {
        if let Then::Reveal(folder) = then {
            let _ = crate::files::run("xdg-open", &[folder.as_os_str()]);
        }
        return;
    }
    let Some(value) = came.body.first().map(Value::bare).filter(|_| came.kind == dbus::REPLY) else { return };
    let mut state = state();
    match (then, value) {
        (Then::Shown(ours), Value::U32(theirs)) => {
            state.notices.insert(*theirs, ours);
        }
        // 1 is dark, 2 light and 0 neither.
        (Then::Dark, Value::U32(n)) => state.look.dark = (*n != 0).then_some(*n == 1),
        (Then::Motion, Value::U32(n)) => state.look.reduced_motion = *n == 1,
        (Then::Accent, Value::Struct(rgb)) => state.look.accent = accent(rgb),
        (Then::Awake(n), Value::Path(request)) => {
            if let Some(at) = state.let_go.iter().position(|gone| *gone == n) {
                state.let_go.remove(at);
                drop(state);
                close(request.clone());
            } else {
                state.awake.insert(n, request.clone());
            }
        }
        _ => {}
    }
}

/// A signal of the notices' own.
fn heard(member: &str, body: &[Value]) {
    let Some(Value::U32(theirs)) = body.first() else { return };
    match member {
        "ActionInvoked" => {
            let ours = state().notices.get(theirs).copied();
            if let Some(ours) = ours {
                notice::was_pressed(ours);
            }
        }
        "NotificationClosed" => {
            state().notices.remove(theirs);
        }
        _ => {}
    }
}

/// Three shares of 1. One outside that is "none chosen".
fn accent(rgb: &[Value]) -> Option<[u8; 3]> {
    let [Value::F64(r), Value::F64(g), Value::F64(b)] = rgb else { return None };
    let all = [*r, *g, *b];
    all.iter().all(|c| (0.0..=1.0).contains(c)).then(|| all.map(|c| (c * 255.0).round() as u8))
}

pub(crate) fn apple_keys() -> bool {
    false
}

/// What the desktop last said. The first call asks, so the first frames see
/// nothing set.
pub(crate) fn device_picture(_: &str, _: u32) -> Option<crate::Rgba> {
    None
}

pub(crate) fn look() -> Look {
    for (key, then) in [("color-scheme", Then::Dark), ("accent-color", Then::Accent), ("reduced-motion", Then::Motion)] {
        send(Ask::new(SETTINGS, "Read", vec![Value::str("org.freedesktop.appearance"), Value::str(key)]).then(then));
    }
    state().look
}

pub(crate) fn notices() -> Standing {
    if state().gone { Standing::Lacking("The desktop's session bus does not answer, so it shows no notifications") } else { Standing::Allowed }
}

pub(crate) fn ask_notices() {}

pub(crate) fn show_notice(n: u32, notice: Notice) -> Result<(), &'static str> {
    let body = vec![
        Value::str(ENTRY),
        Value::U32(0),
        Value::str(ENTRY),
        Value::str(notice.title),
        Value::str(notice.words),
        // The action called `default` is a press on the notice itself.
        Value::Strs(vec!["default".into(), "Open".into()]),
        Value::Dict(vec![("desktop-entry", Value::str(ENTRY)), ("urgency", Value::Byte(1))]),
        Value::I32(-1),
    ];
    send(Ask::new(NOTES, "Notify", body).then(Then::Shown(n)));
    Ok(())
}

fn launcher(what: Vec<(&'static str, Value)>) {
    send(Ask::new(LAUNCHER, "Update", vec![Value::str(format!("application://{ENTRY}.desktop")), Value::Dict(what)]));
}

pub(crate) fn nudge() {
    launcher(vec![("urgent", Value::Bool(true))]);
}

pub(crate) fn progress(now: Option<Progress>) {
    let share = now.and_then(Progress::percent).map_or(0.0, |n| f64::from(n) / 100.0);
    let shown = now.is_some_and(|p| p.percent().is_some());
    launcher(vec![("progress", Value::F64(share)), ("progress-visible", Value::Bool(shown)), ("urgent", Value::Bool(false))]);
}

/// A request of the desktop portal's, closed as this is dropped.
pub(crate) struct Awake(u32);

pub(crate) fn stay_awake(why: &'static str) -> Awake {
    /// The portal's flag for "do not suspend".
    const SUSPEND: u32 = 4;
    let n = {
        let mut state = state();
        state.last_awake += 1;
        state.last_awake
    };
    let body = vec![Value::str(""), Value::U32(SUSPEND), Value::Dict(vec![("reason", Value::str(why))])];
    send(Ask::new(INHIBIT, "Inhibit", body).then(Then::Awake(n)));
    Awake(n)
}

fn close(request: String) {
    send(Ask { path: Some(request), ..Ask::new(REQUEST, "Close", Vec::new()) });
}

impl Drop for Awake {
    fn drop(&mut self) {
        let mut state = state();
        match state.awake.remove(&self.0) {
            Some(request) => {
                drop(state);
                close(request);
            }
            None => state.let_go.push(self.0),
        }
    }
}

pub(crate) fn open(target: &str) -> Result<(), String> {
    crate::files::run("xdg-open", &[target.as_ref()])
}

/// The file manager picks the file. A desktop whose file manager can't be
/// asked opens the folder.
pub(crate) fn reveal(path: &Path) -> Result<(), String> {
    use std::os::unix::ffi::OsStrExt;
    if !path.exists() {
        return Err("The file is gone".into());
    }
    let folder = path.parent().unwrap_or(path).as_os_str().to_owned();
    if state().gone {
        return crate::files::run("xdg-open", &[folder.as_os_str()]);
    }
    let mut uri = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) { uri.push(char::from(b)) } else { uri.push_str(&format!("%{b:02X}")) }
    }
    send(Ask::new(FILES, "ShowItems", vec![Value::Strs(vec![uri]), Value::str("")]).then(Then::Reveal(folder)));
    Ok(())
}

pub(crate) mod pictures {
    pub(crate) fn count() -> Option<isize> {
        None
    }

    pub(crate) fn put(_: &[u8]) -> Option<isize> {
        None
    }

    pub(crate) fn take() -> Option<Vec<u8>> {
        None
    }
}

/// Nothing is kept: [`crate::Offer::Vault`] is not offered.
pub(crate) mod vault {
    pub(crate) fn read(_: &str, _: &str) -> Option<String> {
        None
    }

    pub(crate) fn find(_: &str, _: bool) -> Result<Option<String>, String> {
        Ok(None)
    }

    pub(crate) fn keep(_: &str, _: &str, _: &str) -> Result<(), String> {
        Err("There is no place to keep a sign-in here".into())
    }

    pub(crate) fn forget(_: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_accent_outside_a_colour_is_none_chosen() {
        let of = |rgb: [f64; 3]| accent(&rgb.map(Value::F64));
        assert_eq!(of([0.0, 0.5, 1.0]), Some([0, 128, 255]));
        assert_eq!(of([-1.0, -1.0, -1.0]), None);
    }
}
