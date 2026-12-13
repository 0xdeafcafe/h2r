//! The custom animation start `0x11b520` (`custom_animation`,
//! `custom_animation_loop`) with its start `0x1101e0`, and the stop `0x11b710`
//! (`cs_stop_custom_animation`), for a script builtin (docs/formats/hs/hs_vm.md,
//! "Builtins in Rust").
//!
//! Each makes guest calls (the channel set `0x1c6470` through `0x1cb490`,
//! the graph lookup `0x1dd0b0`, the unit animation requests `0x10f430`,
//! `0x10fd40`, the node matrix `0x142a60`, the pose writers `0xb75a0`,
//! `0xb77d0`, `0xb8890`...), so it runs between segments like the object
//! delete ([`super::delete`]): the leaf records an [`Animation`] with
//! [`request`] and stops the body, [`super::builtins::run`] hands it back as
//! [`super::builtins::Outcome::Animate`], and the driver ([`super::finish`])
//! runs [`run`] and resumes the pass with its value. One port of each
//! function: the sim_anim ports keep their guest-segment form, and this
//! calls them as guest calls, as the typed unit kernels do. The callees
//! with no port yet are guest calls too.
//!
//! | Function | In | Out |
//! |---|---|---|
//! | `0x11a9a0` | `ecx` list, stack: graph, name, boolean | `al` |
//! | `0x11b520` | `eax` graph, `ecx` unit, stack: name, boolean, all, loop | `al` |
//! | `0x1101e0` | `eax` graph, stack: unit, name, loop, flag | `al` |
//! | `0x11b710` | `eax` unit, stack: name | |
use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, GuestCall, Regs};
use std::sync::Mutex;

/// A custom animation call a builtin leaf asked the driver to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Animation {
    /// `0x11b520`: start `name` of `graph` on `unit`.
    Start { graph: u32, unit: u32, name: u32, boolean: u8, all: u32, looped: u32 },
    /// `0x11a9a0`: one request for the whole chain, with no relative object.
    StartList { objects: Vec<u32>, graph: u32, name: u32, boolean: u8 },
    /// `0x11b710(unit, 0x7000101)`: stop the unit's custom animation.
    Stop { unit: u32 },
}

/// What the leaf asked for, taken by [`take`] right after the body.
static REQUEST: Mutex<Option<Animation>> = Mutex::new(None);

/// The leaf asks the driver to run `animation`; the body stops after it.
pub fn request(animation: Animation) {
    *REQUEST.lock().unwrap_or_else(|e| e.into_inner()) = Some(animation);
}

/// The animation the body just asked for.
pub fn take() -> Option<Animation> {
    REQUEST.lock().unwrap_or_else(|e| e.into_inner()).take()
}

const NONE: u32 = u32::MAX;
/// The object array pointer, its data at [`DATA`], 12 bytes a slot with the
/// body pointer at `+8`; the tag instance table (16 bytes an entry, the data
/// at `+8`); the scene block pointer.
const OBJECTS: u32 = 0x004e_0300;
const TAG_ENTRIES: u32 = 0x004e_3b44;
const SCENE: u32 = 0x004d_e2f4;
/// The reals and vectors the pose set reads: `[0x468788]`, `[0x4687a8]`,
/// `[0x4687b0]` are the arguments of `0xb75a0`, `[0x4687a4]` that of `0xb77d0`.
const POSE_A: u32 = 0x0046_8788;
const POSE_B: u32 = 0x0046_87a8;
const POSE_C: u32 = 0x0046_87b0;
const POSE_D: u32 = 0x0046_87a4;
/// The fixed animation names the stop and the start pass.
const STOP_NAME: u32 = 0x0700_0101;
const STOP_NAME_ALIAS: u32 = 0x0600_0085;
const SEAT_NAME: u32 = 0x0400_054b;
/// The aim constant `0xba350` takes (`0.2666…`).
const BA350_ARG: u32 = 0x3e88_b439;

/// Guest memory and guest calls, the calls made below the lowest stack the
/// run has handed out.
struct Run {
    cx: Cx,
    low: u32,
}

fn fault<T>(what: &str, at: u32, r: Result<T, guest_layout::memory::MemFault>) -> T {
    r.unwrap_or_else(|e| panic!("hs custom animation: {what} {at:#x}: {e:?}"))
}

impl Run {
    fn u8(&self, at: u32) -> u8 {
        fault("read", at, self.cx.read(|m| m.u8(at)))
    }
    fn u16(&self, at: u32) -> u16 {
        fault("read", at, self.cx.read(|m| m.u16(at)))
    }
    fn u32(&self, at: u32) -> u32 {
        fault("read", at, self.cx.read(|m| m.u32(at)))
    }
    /// A signed word, as the offset the retail code `movsx`es.
    fn off(&self, at: u32) -> u32 {
        self.u16(at) as i16 as i32 as u32
    }
    fn set8(&self, at: u32, v: u8) {
        fault("write", at, self.cx.write(|m| m.set_u8(at, v)));
    }
    fn set16(&self, at: u32, v: u16) {
        fault("write", at, self.cx.write(|m| m.set_u16(at, v)));
    }
    fn set32(&self, at: u32, v: u32) {
        fault("write", at, self.cx.write(|m| m.set_u32(at, v)));
    }

    /// The object's body.
    fn object(&self, handle: u32) -> u32 {
        let data = self.u32(self.u32(OBJECTS).wrapping_add(DATA));
        self.u32(data.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(8))
    }
    /// The data of tag `handle`.
    fn tag(&self, handle: u32) -> u32 {
        let entries = self.u32(TAG_ENTRIES);
        self.u32(entries.wrapping_add((handle & 0xffff) << 4).wrapping_add(8))
    }
    /// `bytes` of scratch below everything the run has handed out.
    fn scratch(&mut self, bytes: u32) -> u32 {
        self.low = self.low.wrapping_sub(bytes) & !15;
        self.low
    }
    async fn call(&mut self, what: &'static str, c: GuestCall) -> Regs {
        let reserve = self.cx.entry().esp.wrapping_sub(self.low);
        match self.cx.call_as(what, c.reserve(reserve)).await {
            Ok(r) => r,
            Err(e) => panic!("hs custom animation: {what}: the guest call failed: {e}"),
        }
    }

    /// The definition tag data of the vehicle the unit body `b` holds in the
    /// seat slot whose index byte is at `at`, none for no slot.
    fn seat_definition(&self, b: u32, at: u32) -> Option<u32> {
        let slot = self.u8(b.wrapping_add(at));
        if slot == 0xff {
            return None;
        }
        let occupant = self.u32(b.wrapping_add((slot as i8 as i32 as u32).wrapping_mul(4)).wrapping_add(0x218));
        if occupant == NONE {
            return None;
        }
        Some(self.tag(self.u32(self.object(occupant))))
    }

    /// `0x11b710(eax = unit; stack: name)`.
    async fn stop(&mut self, unit: u32, name: u32) {
        if unit == NONE {
            return;
        }
        let b = self.object(unit);
        let p = b.wrapping_add(self.off(b.wrapping_add(0x33e)));
        let word = self.u16(p);
        if word & 0x10 == 0 {
            return;
        }
        let saved = self.u32(p.wrapping_add(0x28));
        self.set16(p, word & 0xfeef);
        self.set32(p.wrapping_add(0x28), NONE);
        let looped = (word >> 8) & 1 != 0;
        let object = self.object(unit);
        let flags = self.u32(object.wrapping_add(4));
        if flags & 2 != 0 {
            self.set32(object.wrapping_add(4), flags & !2);
        }
        self.call("animation stop 10f1e0", GuestCall::new(0x10f1e0).ebx(unit)).await;
        let name = if name == STOP_NAME { STOP_NAME_ALIAS } else { name };
        let driven = self.call("animation stop cd660", GuestCall::new(0xcd660).eax(unit)).await.eax as u8 != 0;

        let (a, second) = match self.seat_definition(b, 0x212) {
            Some(v) => (
                if driven { SEAT_NAME } else { self.u32(v.wrapping_add(0x288)) },
                self.u32(v.wrapping_add(0x28c)),
            ),
            None => (STOP_NAME, STOP_NAME),
        };
        let s = b.wrapping_add(self.off(b.wrapping_add(0x12a)));
        let at = s.wrapping_add(0x6c);
        self.set8(at, self.u8(at) & 0xfe);
        self.call(
            "animation stop 10f430",
            GuestCall::new(0x10f430).eax(2).args([unit, name, a, second, 0x0400_000c, 0, 1]),
        )
        .await;
        if let Some(v) = self.seat_definition(b, 0x213) {
            let first = if driven { SEAT_NAME } else { self.u32(v.wrapping_add(0x288)) };
            let last = self.u32(v.wrapping_add(0x28c));
            self.call(
                "animation stop 10fd40",
                GuestCall::new(0x10fd40).eax(first).ecx(last & !0xff).args([unit, last]),
            )
            .await;
        }
        if !looped || saved == NONE {
            return;
        }
        self.call("animation stop ba3d0", GuestCall::new(0xba3d0).eax(unit)).await;
        // `0x16ddf0(definition + 0x38)`: the tag its graph handle's tag
        // points at in turn.
        let definition = self.tag(self.u32(b));
        let graph = self.tag(self.u32(definition.wrapping_add(0x38)));
        let model = self.tag(self.u32(graph.wrapping_add(4)));
        let child = self.u32(model.wrapping_add(0x4c)).wrapping_add(0x28);
        let matrix = self.scratch(64);
        let parent = self.call("animation stop b8bd0", GuestCall::new(0xb8bd0).eax(unit).args([0])).await.eax;
        self.call("animation stop 142a60", GuestCall::new(0x142a60).ecx(parent).edx(child).args([matrix])).await;
        let at = b.wrapping_add(0xc0);
        self.set8(at, self.u8(at) & 0x7f);
        if self.u32(b.wrapping_add(0x14)) == NONE {
            // The matrix words: the point at word 10, an axis at words 1 and 7.
            let c = GuestCall::new(0xb75a0)
                .eax(matrix.wrapping_add(0x28))
                .ecx(matrix.wrapping_add(4))
                .edx(matrix.wrapping_add(0x1c))
                .args([unit, 0, 0]);
            self.call("animation stop b75a0", c).await;
            let pose = self.u32(POSE_D);
            self.call("animation stop b77d0", GuestCall::new(0xb77d0).esi(unit).eax(pose).args([pose])).await;
            self.call("animation stop b8890", GuestCall::new(0xb8890).args([unit])).await;
        }
    }

    /// `0x1101e0(eax = graph; stack: unit, name, loop, flag)`.
    async fn start(&mut self, graph: u32, unit: u32, name: u32, looped: u32, flag: u32) -> u8 {
        let b = self.object(unit);
        if self.off(b.wrapping_add(0x12a)) == NONE {
            return 0;
        }
        let data = self.tag(graph);
        if data == 0 {
            return 0;
        }
        let found = self.scratch(4);
        self.call("animation start 1dd0b0", GuestCall::new(0x1dd0b0).edx(data).args([found, name])).await;
        if self.u16(found.wrapping_add(2)) == 0xffff {
            return 0;
        }
        let b = self.object(unit);
        let p = b.wrapping_add(self.off(b.wrapping_add(0x33e)));
        let s = b.wrapping_add(self.off(b.wrapping_add(0x12a)));
        let definition = self.tag(self.u32(b));
        self.stop(unit, STOP_NAME).await;
        if self.u32(s.wrapping_add(0x68)) != graph {
            let handle = self.u32(definition.wrapping_add(0x38));
            let c = GuestCall::new(0x1cb0d0).edx(handle).esi(s).edi(graph).args([1]);
            if self.call("animation start 1cb0d0", c).await.eax as u8 == 0 {
                return 0;
            }
        }
        let bound = self.tag(self.u32(s.wrapping_add(0x68)));
        let element = self.scratch(4);
        self.call("animation start 1dd0b0", GuestCall::new(0x1dd0b0).edx(bound).args([element, name])).await;
        let element = self.u32(element);
        self.call("animation start 10f260", GuestCall::new(0x10f260).args([unit])).await;
        let flags = 0x4001 + 2 * u32::from(looped as u8 != 0);
        let bound = self.tag(self.u32(s.wrapping_add(0x68)));
        let record = self.call("animation start 1daea0", GuestCall::new(0x1daea0).edx(bound).args([element])).await.eax;
        if self.u8(record.wrapping_add(0x10)) != 0 {
            let channel = p.wrapping_add(0x9c);
            self.call("animation start 1c63f0", GuestCall::new(0x1c63f0).eax(channel)).await;
            let c = GuestCall::new(0x1cb490).eax(s).ebx(flags).args([channel, element]);
            let started = self.call("animation start 1cb490", c).await.eax as u8;
            self.call("animation start 114330", GuestCall::new(0x114330).eax(unit)).await;
            return started;
        }
        let c = GuestCall::new(0x1ccae0).esi(s).args([element, flags]);
        let started = self.call("animation start 1ccae0", c).await.eax as u8;
        if started != 0 {
            let at = p.wrapping_add(1);
            let byte = self.u8(at);
            self.set8(at, if flag as u8 != 0 { byte & 0xfe } else { byte | 1 });
        }
        self.call("animation start 114330", GuestCall::new(0x114330).eax(unit)).await;
        started
    }

    /// `0x11b520(eax = graph, ecx = unit; stack: name, boolean, all, loop)`
    /// after its no unit or graph answer.
    async fn custom(&mut self, graph: u32, unit: u32, name: u32, boolean: u8, all: u32, looped: u32) -> u8 {
        let b = self.object(unit);
        let flag = u32::from(self.u8(self.u32(SCENE).wrapping_add(0x80)));
        if self.start(graph, unit, name, looped, flag).await == 0 {
            return 0;
        }
        let object = self.object(unit);
        let p = b.wrapping_add(self.off(b.wrapping_add(0x33e)));
        let flags = self.u32(object.wrapping_add(4));
        if flags & 2 == 0 {
            self.set32(object.wrapping_add(4), flags | 2);
            self.call("custom animation b7360", GuestCall::new(0xb7360).eax(unit)).await;
            self.call("custom animation b7290", GuestCall::new(0xb7290).edi(unit)).await;
        }
        if boolean != 0 {
            self.call("custom animation ba350", GuestCall::new(0xba350).esi(unit).args([BA350_ARG])).await;
        } else {
            self.call("custom animation ba3d0", GuestCall::new(0xba3d0).eax(unit)).await;
        }
        self.set8(p, self.u8(p) | 0x11);
        self.set32(p.wrapping_add(0x28), all);
        if all != NONE {
            self.call("custom animation b9a50", GuestCall::new(0xb9a50).eax(unit)).await;
            if (self.u8(b.wrapping_add(0xc0)) >> 6) & 1 != 0 {
                self.call("custom animation b8840", GuestCall::new(0xb8840).eax(unit)).await;
            }
            let c = GuestCall::new(0xb75a0)
                .eax(self.u32(POSE_A))
                .ecx(self.u32(POSE_B))
                .edx(self.u32(POSE_C))
                .args([unit, 0, 0]);
            self.call("custom animation b75a0", c).await;
            let pose = self.u32(POSE_D);
            self.call("custom animation b77d0", GuestCall::new(0xb77d0).esi(unit).eax(pose).args([pose])).await;
            self.call("custom animation b7360", GuestCall::new(0xb7360).eax(unit)).await;
            let object = self.object(unit);
            let flags = self.u32(object.wrapping_add(4)) & !0x80;
            self.set32(object.wrapping_add(4), flags);
            if (flags >> 8) & 1 == 0 {
                let scene = self.u32(SCENE);
                if scene != 0 && self.u8(scene) != 0 {
                    self.call("custom animation b8600", GuestCall::new(0xb8600).args([unit, 0])).await;
                }
            }
            self.call("custom animation b7290", GuestCall::new(0xb7290).edi(unit)).await;
        }
        self.call("custom animation b9b90", GuestCall::new(0xb9b90).edx(1).args([unit])).await;
        self.call("custom animation bd020", GuestCall::new(0xbd020).args([unit])).await;
        1
    }
}

/// Run `animation` with `reserve` bytes of the driver's own stack kept below
/// the entry; the builtin's value (the start's boolean, 0 for the stop).
pub async fn run(cx: &Cx, reserve: u32, animation: Animation) -> u32 {
    let entry = cx.entry().esp.wrapping_sub(reserve);
    let mut run = Run { cx: cx.clone(), low: entry };
    match animation {
        Animation::Start { graph, unit, name, boolean, all, looped } => {
            u32::from(run.custom(graph, unit, name, boolean, all, looped).await)
        }
        Animation::StartList { objects, graph, name, boolean } => {
            for unit in objects {
                // An earlier start can change object state. Check the salt and type at use.
                if fault("unit list", unit, cx.read(|m| super::host::typed_body(m, unit, 3))) == 0 {
                    continue;
                }
                if graph == NONE || run.custom(graph, unit, name, boolean, NONE, 0).await == 0 {
                    return 0;
                }
            }
            1
        }
        Animation::Stop { unit } => {
            run.stop(unit, STOP_NAME).await;
            0
        }
    }
}
