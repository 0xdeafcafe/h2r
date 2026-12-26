//! Mouse look through XAPI, the way `h2 play` drives it: `sync_input` after
//! every guest slice (host rate) and `XInputGetState` once per game frame
//! (about 5 fps today). `sync_input` also refreshes each handle's last state;
//! that bookkeeping must not count as the guest reading the pad.

mod common;

use common::*;
use input::InputManager;
use input::backend::fallback::KeyboardFallback;
use input::backend::keyboard::KeyboardMouse;
use input::bindings::Bindings;
use input::host::ConvertConfig;
use xapi::{Config, ThreadState, Xapi, adapter::Function};

const OUT: u32 = 0x400;

fn thumb_r(memory: &Memory) -> (i16, i16) {
    // XINPUT_STATE: dwPacketNumber, then XINPUT_GAMEPAD with sThumbRX/RY at
    // offsets 14 and 16.
    let at = |o: u32| {
        let o = (OUT + 4 + o) as usize;
        i16::from_le_bytes([memory.bytes[o], memory.bytes[o + 1]])
    };
    (at(14), at(16))
}

#[test]
fn game_rate_reads_see_mouse_motion_from_slice_rate_syncs() {
    let keyboard = KeyboardMouse::new(Bindings::default());
    let convert = ConvertConfig::default();
    let mut input = InputManager::new(convert).unwrap();
    input.add_backend(Box::new(KeyboardFallback::new(
        keyboard.clone(),
        None,
        convert,
    )));
    let mut config = Config::for_gamepad(0x100);
    config.cache_drive.globals = test_cache_globals();
    let mut xapi = Xapi::new(config, input, Utility::default()).unwrap();
    let mut memory = Memory::new();
    let mut thread = ThreadState::default();
    xapi.init_devices(&mut memory, 0, 0).unwrap();
    let handle = call(
        &mut xapi,
        &mut memory,
        &mut thread,
        Function::XInputOpen,
        &[0x100, 0, 0, 0],
    )
    .unwrap()
    .0;
    let mut reads = Vec::new();
    // Each step is one slice: a 125 Hz mouse moving right and up, a sync
    // after every slice, and a game frame every 200 slices that never lands
    // on a mouse event.
    for slice in 1..=1003u32 {
        if slice % 8 == 0 {
            keyboard.mouse_motion(1.0, -1.0);
        }
        sync(&mut xapi, &mut memory, &mut Signals::default()).unwrap();
        if slice % 200 == 3 && slice > 200 {
            call(
                &mut xapi,
                &mut memory,
                &mut thread,
                Function::XInputGetState,
                &[handle, OUT],
            )
            .unwrap();
            reads.push(thumb_r(&memory));
        }
    }
    assert_eq!(reads.len(), 5);
    for (i, (rx, ry)) in reads.into_iter().enumerate() {
        assert!(
            rx > 0 && ry > 0,
            "game frame {i} saw right stick ({rx}, {ry})"
        );
    }
}

/// A keyboard pad on port 0 in direct mode, XAPI over it, and the handle.
fn direct_rig() -> (KeyboardMouse, Xapi<Utility>, Memory, ThreadState, u32) {
    let keyboard = KeyboardMouse::new(Bindings::default()).with_menu_flag(std::sync::Arc::new(|| false));
    keyboard.set_direct_look(Some(true));
    let convert = ConvertConfig::default();
    let mut input = InputManager::new(convert).unwrap();
    input.add_backend(Box::new(KeyboardFallback::new(keyboard.clone(), None, convert)));
    let mut config = Config::for_gamepad(0x100);
    config.cache_drive.globals = test_cache_globals();
    let mut xapi = Xapi::new(config, input, Utility::default()).unwrap();
    let mut memory = Memory::new();
    let mut thread = ThreadState::default();
    xapi.init_devices(&mut memory, 0, 0).unwrap();
    sync(&mut xapi, &mut memory, &mut Signals::default()).unwrap();
    let handle = call(&mut xapi, &mut memory, &mut thread, Function::XInputOpen, &[0x100, 0, 0, 0])
        .unwrap()
        .0;
    (keyboard, xapi, memory, thread, handle)
}

type Seen = std::sync::Arc<std::sync::Mutex<Vec<(usize, [f32; 2])>>>;

fn sink(seen: &Seen) -> xapi::LookSink {
    let seen = std::sync::Arc::clone(seen);
    Box::new(move |_m: &mut dyn xapi::GuestMemory, port: usize, turn: [f32; 2]| {
        seen.lock().unwrap().push((port, turn))
    })
}

#[test]
fn a_direct_turn_reaches_the_sink_once_with_its_read_and_replays_from_the_log() {
    let (keyboard, mut xapi, mut memory, mut thread, handle) = direct_rig();
    let seen = Seen::default();
    xapi.set_look_sink(Some(sink(&seen)));
    let (recorder, log) = xapi::tap::Recorder::new();
    xapi.set_input_tap(Some(Box::new(recorder)));
    let mut read = |xapi: &mut Xapi<Utility>, memory: &mut Memory| {
        call(xapi, memory, &mut thread, Function::XInputGetState, &[handle, OUT]).unwrap();
    };
    keyboard.mouse_motion(12.0, -3.0);
    for _ in 0..5 {
        sync(&mut xapi, &mut memory, &mut Signals::default()).unwrap();
    }
    read(&mut xapi, &mut memory);
    read(&mut xapi, &mut memory); // the same state again: no second turn
    assert_eq!(thumb_r(&memory), (0, 0), "the stick stays centred");
    sync(&mut xapi, &mut memory, &mut Signals::default()).unwrap();
    read(&mut xapi, &mut memory); // spent: nothing
    // The rig's own bindings: their sensitivity is an f32, and the turn is
    // compared to the bit.
    let sensitivity = f64::from(Bindings::default().mouse.sensitivity);
    let want = input::look::direct_turn((12.0, -3.0), sensitivity, false, input::touch_look::zoom());
    assert_eq!(*seen.lock().unwrap(), [(0, want)]);
    let log = log.lock().unwrap().clone();
    assert_eq!(log.reads.len(), 3);
    assert_eq!(log.reads[0].look, input::look::turn_bits(want));
    assert_eq!(log.reads[1].look, [0, 0]);

    // A replay of that log, with no mouse at all, gives the sink the same
    // turn on the same read.
    let (_keyboard, mut again, mut memory, mut thread, handle) = direct_rig();
    let replayed = Seen::default();
    again.set_look_sink(Some(sink(&replayed)));
    let (replayer, _) = xapi::tap::Replayer::new(log);
    again.set_input_tap(Some(Box::new(replayer)));
    for _ in 0..3 {
        call(&mut again, &mut memory, &mut thread, Function::XInputGetState, &[handle, OUT]).unwrap();
    }
    assert_eq!(*replayed.lock().unwrap(), *seen.lock().unwrap());
}
