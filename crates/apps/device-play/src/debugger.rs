//! The system's own debugger on the game a device runs, in a terminal: `lldb`
//! of Xcode, or that of Android's NDK with its server in the headset.

use crate::apple;
use crate::board::{Device, Kind};
use crate::build::Places;
use crate::quest::{BUNDLE, Sdk, adb};
use crate::terminal::show;
use crate::tools::{Call, Stop, Tools};

const SERVER: &str = "/data/local/tmp/h2-lldb-server";

/// Why no debugger can be opened on a device of `kind`.
pub fn off(kind: Kind) -> Option<String> {
    match kind {
        Kind::Xbox => Some("The Xbox's debugger is Visual Studio, on Windows".to_owned()),
        Kind::Quest if Sdk::here().lldb_server().is_none() => {
            Some("The Android NDK with its debugger is not on this computer".to_owned())
        }
        Kind::Quest => None,
        _ if !cfg!(target_os = "macos") => {
            Some("Only a Mac has the debugger for Apple's devices".to_owned())
        }
        _ => None,
    }
}

/// Opens it on the game with the process `pid`.
pub fn open(tools: &dyn Tools, places: &Places, device: &Device, pid: u32) -> Result<(), String> {
    if let Some(why) = off(device.kind) {
        return Err(why);
    }
    let dir = places.work.join("debugger");
    if device.kind == Kind::Quest {
        return quest(tools, places, device, pid, &dir);
    }
    let mut call = apple::xcrun(tools, "lldb").map_err(|e| e.said())?;
    for command in apple_commands(&device.id, pid) {
        call = call.arg("-o").arg(command);
    }
    // The names are in the app this computer built.
    if let Some((_, program)) = apple::binaries(places, device.kind).into_iter().next()
        && program.is_file()
    {
        call = call.arg(program);
    }
    show(tools, &dir, "debugger", &[call])
}

fn apple_commands(id: &str, pid: u32) -> [String; 2] {
    [
        format!("device select {id}"),
        format!("device process attach --pid {pid}"),
    ]
}

fn quest(
    tools: &dyn Tools,
    places: &Places,
    device: &Device,
    pid: u32,
    dir: &std::path::Path,
) -> Result<(), String> {
    let sdk = Sdk::here();
    let server = sdk
        .lldb_server()
        .ok_or("The Android NDK has no lldb-server")?;
    let on = |args: &[&str]| adb(tools).args(["-s", &device.id]).args(args);
    let run = |call: Call| {
        tools
            .run(&call, &Stop::default(), &mut |_| {})
            .map(|_| ())
            .map_err(|e| e.said())
    };
    // A server of its own for each time, and none left from the last.
    let socket = format!("h2-lldb-{pid}");
    run(adb(tools)
        .args(["-s", &device.id, "push"])
        .arg(server)
        .arg(SERVER))?;
    run(on(&[
        "shell",
        &format!(
            "run-as {BUNDLE} sh -c 'cp {SERVER} lldb-server && chmod 700 lldb-server; pkill -f lldb-server; true'"
        ),
    ]))?;
    run(on(&[
        "shell",
        &format!(
            "run-as {BUNDLE} sh -c 'nohup ./lldb-server platform --server --listen unix-abstract:///{socket}/s.sock >/dev/null 2>&1 &'"
        ),
    ]))?;
    let mut lldb = Call::new(sdk.llvm("lldb"));
    for command in [
        "platform select remote-android".to_owned(),
        format!(
            "platform connect unix-abstract-connect://[{}]/{socket}/s.sock",
            device.id
        ),
        format!(
            "settings append target.exec-search-paths {}",
            places.work.join("quest").display()
        ),
        format!("process attach --pid {pid}"),
        // Android and the game's own memory guard use these.
        "process handle SIGSEGV SIGBUS --stop false --notify false --pass true".to_owned(),
    ] {
        lldb = lldb.arg("-o").arg(command);
    }
    show(tools, dir, "debugger", &[lldb])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_attached_to_the_game_that_runs() {
        assert_eq!(
            apple_commands("0001-AB", 42),
            ["device select 0001-AB", "device process attach --pid 42"]
        );
        assert!(off(Kind::Xbox).is_some());
    }
}
