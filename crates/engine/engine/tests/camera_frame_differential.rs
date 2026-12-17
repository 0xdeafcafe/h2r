//! The per-frame director and observer against the retail XBE. The frame
//! entries run all their own branches against the same camera and resource
//! service stubs. Registers and stack scratch die at their void returns.

#![cfg(feature = "differential")]

use std::sync::{Arc, Mutex};

use engine::sim_seats::camera::frame;
use guest_layout::entry::{self, Cx, EntryFuture, GuestCall, Regs, Step};
use guest_layout::memory::{FlatMemory, GuestMemory};
use guest_layout::points::{CAMERA_DIRECTOR, CAMERA_OBSERVER};
use ir::interp::{Cpu, Flow};
use lifted::Code;

const RAM: usize = 8 << 20;
const STACK: u32 = 0x7f0000;
const EXIT: u32 = 0xffff_fffc;
const GLOBALS: u32 = 0x604000;
const LOCAL_MAP: u32 = GLOBALS + 0xc;
const DIRECTOR: u32 = 0x4e8c44;
const DIRECTOR_STRIDE: u32 = 0x140;
const OBSERVER: u32 = 0x4e9bd4;
const OBSERVER_STRIDE: u32 = 0x358;
const PREDICT_CLUSTER: u32 = 0x4ea934;

#[derive(Debug, PartialEq, Eq)]
struct Call {
    target: u32,
    args: Vec<u32>,
}

#[derive(Clone, Copy, Default)]
struct Input {
    eax: u32,
    ecx: u32,
    edx: u32,
    ebx: u32,
    esi: u32,
    edi: u32,
    args: [u32; 3],
}

impl Input {
    fn original(cpu: &Cpu, m: &ir::interp::FlatMemory, target: u32) -> (Self, u32) {
        let [eax, ecx, edx, ebx, esp, _, esi, edi] = cpu.gpr;
        let count = match target {
            0x23c110 | 0x16c840 | 0x23cbb0 | 0x23d090 | 0x23de50 => 3,
            0x16f570 | 0x170fd0 => 1,
            _ => 0,
        };
        let mut args = [0; 3];
        for (i, arg) in args.iter_mut().take(count).enumerate() {
            *arg = m.read_u32(esp + 4 + 4 * i as u32).unwrap();
        }
        (
            Self {
                eax,
                ecx,
                edx,
                ebx,
                esi,
                edi,
                args,
            },
            4 * count as u32,
        )
    }

    fn native(call: &GuestCall) -> Self {
        Self {
            eax: call.eax.unwrap_or(0),
            ecx: call.ecx.unwrap_or(0),
            edx: call.edx.unwrap_or(0),
            ebx: call.ebx.unwrap_or(0),
            esi: call.esi.unwrap_or(0),
            edi: call.edi.unwrap_or(0),
            args: [0, 1, 2].map(|i| call.args.get(i).copied().unwrap_or(0)),
        }
    }
}

fn service(
    m: &mut dyn GuestMemory,
    target: u32,
    call: Input,
    case: usize,
    trace: &mut Vec<Call>,
) -> u32 {
    let args = match target {
        0x155c60 | 0x155d80 => {
            let (user, changed) = if target == 0x155c60 {
                (call.ecx, call.eax as u8)
            } else {
                (call.eax, call.ecx as u8)
            };
            // The command input already exists by the time mode setup runs.
            if case == 1 && user == 0 {
                m.set_u32(0x4e8c38, 0.5f32.to_bits()).unwrap();
            }
            vec![user, u32::from(changed)]
        }
        0x23c110 | 0x16c840 | 0x23cbb0 | 0x23d090 | 0x23de50 => {
            let [state, input, output] = call.args;
            let user = m.u32(input).unwrap();
            // Scratch addresses differ across the two frames. Compare
            // their register aliases here and the seat cursor in the trace.
            assert_eq!([call.ecx, call.eax, call.edx], call.args);
            assert_eq!(call.edi, output + 0xac);
            assert_eq!(call.esi, user);
            let dt = m.u32(input + 8).unwrap();
            let command = [0x91u32 | ((user + 1) << 16); 0x2b];
            for (i, word) in command.into_iter().enumerate() {
                m.set_u32(output + 4 * i as u32, word).unwrap();
            }
            m.set_u32(output + 0x88, [0.0f32, 0.5, 0.25, 1.0][case % 4].to_bits())
                .unwrap();
            if case == 5 && user == 0 {
                // A later user's map is consulted after this callback.
                m.set_u32(LOCAL_MAP + 12, 12).unwrap();
            }
            vec![state, user, dt, call.ebx]
        }
        0x16f570 => {
            let user = call.args[0];
            assert_eq!(m.u8(OBSERVER + user * OBSERVER_STRIDE + 0xb4).unwrap(), 1);
            if case == 7 {
                m.set_u32(0x4e9bd0, 0).unwrap();
            }
            vec![user]
        }
        0x16fe90 => vec![call.edi],
        0x170fd0 => vec![call.args[0]],
        0x16ebf0 => {
            if case == 5 && call.eax == 0 {
                m.set_u32(LOCAL_MAP + 12, 12).unwrap();
            }
            vec![call.eax]
        }
        0x3f450 | 0x3f500 => vec![call.eax],
        _ => panic!("unexpected camera call {target:#x}"),
    };
    trace.push(Call { target, args });
    0
}

fn fixtures(m: &mut dyn GuestMemory, case: usize) {
    let maps = [
        [u32::MAX; 4],
        [0, 1, u32::MAX, u32::MAX],
        [u32::MAX, 1, 2, u32::MAX],
        [0, u32::MAX, 2, 3],
        [0, 1, 2, 3],
        [0, u32::MAX, u32::MAX, u32::MAX],
        [0, 1, 2, 3],
        [0, u32::MAX, 2, u32::MAX],
    ];
    let modes = [0, 1, 2, 3, 4, 17, 0, 4];
    let dt = [0.0f32, 0.0, 0.25, -0.25, 0.125, 0.5, f32::NAN, 0.125];
    m.set_u32(STACK, EXIT).unwrap();
    m.set_u32(STACK + 4, dt[case].to_bits()).unwrap();
    m.set_u32(0x4e8c20, GLOBALS).unwrap();
    m.set_u32(0x4e8c3c, modes[case]).unwrap();
    m.set_u8(0x4e8c40, 0x80).unwrap();
    m.set_u32(0x45dc5c, 0.25f32.to_bits()).unwrap();
    m.set_u32(0x45dbc0, 1.0f32.to_bits()).unwrap();
    for (user, player) in maps[case].into_iter().enumerate() {
        let user = user as u32;
        let director = DIRECTOR + user * DIRECTOR_STRIDE;
        m.set_u32(LOCAL_MAP + user * 4, player).unwrap();
        let callbacks = if case == 3 {
            [0x16c840, 0x23cbb0, 0x16c840, 0]
        } else {
            [0x23c110, 0x23d090, 0x23cbb0, 0x23de50]
        };
        m.set_u32(director + 0xc, callbacks[user as usize]).unwrap();
        let blend = [0.125f32, 0.5, f32::NAN, -0.0][user as usize];
        m.set_u32(director + 4, blend.to_bits()).unwrap();
        m.write(director + 0x54, &[0x91; 0xec]).unwrap();
        let observer = OBSERVER + user * OBSERVER_STRIDE;
        m.set_u8(observer + 0xb5, (user % 2) as u8).unwrap();
        let x = if case == 3 { -1.0f32 } else { 2.0 };
        m.set_u32(observer + 0xb8, x.to_bits()).unwrap();
        m.set_u32(observer + 0xbc, 0).unwrap();
        m.set_u32(observer + 0xc0, 0).unwrap();
    }
    m.set_u32(0x468d28, 2.0f32.to_bits()).unwrap();
    m.set_u32(0x45dbd8, 0).unwrap();
    m.set_u16(0x4686c4, if case == 2 { u16::MAX } else { 0 })
        .unwrap();
    let bsp = GLOBALS + 0x300;
    let nodes = GLOBALS + 0x340;
    let planes = GLOBALS + 0x380;
    m.set_u32(0x4e033c, bsp).unwrap();
    m.set_u32(bsp + 4, nodes).unwrap();
    m.set_u32(bsp + 0xc, planes).unwrap();
    // Plane x=0. Behind it is solid, while the front terminates in leaf 0.
    m.write(nodes, &[0, 0, 0xff, 0xff, 0xff, 0, 0, 0x80])
        .unwrap();
    m.set_u32(planes, 1.0f32.to_bits()).unwrap();
    m.write(planes + 4, &[0; 12]).unwrap();
    m.set_u32(0x4e0348, GLOBALS + 0x400).unwrap();
    m.set_u32(GLOBALS + 0x430, GLOBALS + 0x500).unwrap();
    m.set_u16(GLOBALS + 0x500, if case == 6 { u16::MAX } else { 17 })
        .unwrap();
    m.set_u32(0x510c50, if case == 4 { GLOBALS + 0x600 } else { 0 })
        .unwrap();
    m.set_u8(GLOBALS + 0x605, 1).unwrap();
    m.set_u8(PREDICT_CLUSTER, u8::from(case % 2 == 1)).unwrap();
}

fn differential(point: u32, run: fn(Cx) -> EntryFuture) {
    let Some(image) = lifted::image::Image::get() else {
        return;
    };
    let mut code = image.original();
    code.prime(point);
    for case in 0..8 {
        let mut native = FlatMemory {
            base: 0,
            bytes: image.ram.bytes[..RAM].to_vec(),
        };
        fixtures(&mut native, case);
        let mut original = image.ram.clone();
        original.bytes = native.bytes.clone();
        let mut cpu = Cpu {
            eip: point,
            eflags: 2,
            ..Default::default()
        };
        cpu.gpr[4] = STACK;
        let mut expected = Vec::new();
        for _ in 0..10000 {
            match lifted::code::step(&mut code, &mut cpu, &mut original).unwrap() {
                // The port owns these leaves too, so the original executes
                // their arithmetic and stores before returning to the frame.
                // The command validator `0x172520` is Rust too (sim_players::
                // seats::command), so its original runs with its leaves.
                Flow::Call {
                    target:
                        0x16f190 | 0x14a280 | 0x172520 | 0x1724a0 | 0xa74c0 | 0xa7570 | 0xa0190
                        | 0xa0200 | 0x172350 | 0x172420 | 0x1723e0 | 0x172460 | 0x16f460,
                    ..
                } => {}
                Flow::Call {
                    target,
                    continuation,
                } => {
                    let (input, cleanup) = Input::original(&cpu, &original, target);
                    let mut mem = FlatMemory {
                        base: 0,
                        bytes: std::mem::take(&mut original.bytes),
                    };
                    cpu.gpr[0] = service(&mut mem, target, input, case, &mut expected);
                    original.bytes = mem.bytes;
                    cpu.gpr[4] += 4 + cleanup;
                    cpu.eip = continuation;
                }
                Flow::Return { target: EXIT } => break,
                _ => {}
            }
        }
        assert_eq!(cpu.gpr[4], STACK + 8);

        let mut actual = Vec::new();
        let mem = Arc::new(Mutex::new(native));
        let cx = Cx::new(
            Arc::clone(&mem),
            Regs {
                esp: STACK,
                ..Default::default()
            },
        );
        let mut body = run(cx.clone());
        loop {
            match entry::poll(&mut body, &cx) {
                Step::Done(result) => {
                    assert_eq!(result.unwrap().pop, 4);
                    break;
                }
                Step::Call(call) => {
                    let eax = service(
                        &mut *mem.lock().unwrap(),
                        call.target,
                        Input::native(&call),
                        case,
                        &mut actual,
                    );
                    entry::resume(
                        &cx,
                        Regs {
                            eax,
                            ..Default::default()
                        },
                    );
                }
            }
        }
        assert_eq!(expected, actual, "{point:#x} case {case} call sequence");
        let native = mem.lock().unwrap();
        let end = STACK as usize - 0x200;
        let different = original.bytes[..end]
            .iter()
            .zip(&native.bytes[..end])
            .position(|(a, b)| a != b);
        assert_eq!(different, None, "{point:#x} case {case} state");
    }
}

#[test]
fn director_frame_matches_lifted() {
    differential(CAMERA_DIRECTOR.base, |cx| Box::pin(frame::director(cx)));
}

#[test]
fn observer_frame_matches_lifted() {
    differential(CAMERA_OBSERVER.base, |cx| Box::pin(frame::observer(cx)));
}
