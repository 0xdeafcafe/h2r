use callback_tests::{Fixture, compare, compare_leaf_faults};
use guest_callback::site::Site;
use runtime::{CpuAbi, runner::HARNESS_EXIT};

const KNOWLEDGE: u32 = 0x0026_3d30;
const PATHFINDING: u32 = 0x0026_bf10;

const OBJECT_TABLE: u32 = 0x004e_0300;
const ACTOR_TABLE: u32 = 0x004f_55f0;
const GAME_TIME: u32 = 0x0051_0c54;

/// One region over every global, so that a fault run can cut it short.
const BASE: u32 = 0x004e_0000;
const END: u32 = 0x0051_1000;
const REGIONS: [(u32, usize); 2] = [(BASE, (END - BASE) as usize), (0x0060_0000, 0x1000)];

const HEADER: u32 = 0x004e_1000;
const DATA: u32 = 0x004e_2000;
const SP: u32 = 0x004e_8000;
const CLOCK: u32 = 0x004e_9000;
const RECORD: u32 = 0x004e_a000;
const RIDER: u32 = 0x004e_b000;

fn site(entry: u32) -> &'static Site {
    super::super::SITES
        .iter()
        .find(|site| site.entry == entry)
        .expect("registered site")
}

fn check(entry: u32, cases: u32, world: fn(u32, u32, &mut CpuAbi, &mut dyn FnMut(u32, u32))) {
    compare(
        std::slice::from_ref(site(entry)),
        &[],
        &[],
        Fixture {
            virtuals: &[],
            regions: &REGIONS,
            sp: 0x0060_0800,
            cases,
            world,
            answer: |target, _, _| unreachable!("a leaf called {target:#x}"),
        },
    );
}

/// Runs a scene against the original where only `base..end` is mapped.
fn check_fault(entry: u32, base: u32, end: u32, cpu: CpuAbi, words: &[(u32, u32)]) {
    let mut bytes = vec![0xa5; (end - base) as usize];
    for &(at, value) in words {
        for (offset, byte) in (0..).zip(value.to_le_bytes()) {
            let at = at.wrapping_add(offset).wrapping_sub(base) as usize;
            if let Some(target) = bytes.get_mut(at) {
                *target = byte;
            }
        }
    }
    compare_leaf_faults(site(entry), base, &bytes, &[cpu]);
}

fn registers(entry: u32, esp: u32) -> CpuAbi {
    CpuAbi {
        eip: entry,
        esp,
        eax: 0x1122_3344,
        ebx: 0x2233_4455,
        ecx: 0x3344_5566,
        edx: 0x4455_6677,
        esi: 0x5566_7788,
        edi: 0x6677_8899,
        ebp: 0x7788_99aa,
        eflags: 0x8d7,
        eflags_defined: 0x8d5,
        ..CpuAbi::default()
    }
}

const ACTOR: u32 = 0x5a5a_0003;
const ACTOR_OFFSET: u32 = 3 * 0x888;

fn levels(awareness: i16, update_level: i16) -> u32 {
    u32::from(awareness as u16) << 16 | u32::from(update_level as u16)
}

#[test]
#[ignore = "requires the original default.xbe in H2_XBE"]
fn perception_knowledge_matches_the_original() {
    check(KNOWLEDGE, 11, |_, case, cpu, put| {
        let (awareness, update_level) = [
            (3, 0),
            (3, 4),
            (2, 4),
            (2, 3),
            (0, 0),
            (i16::MAX, -1),
            (i16::MIN, i16::MAX),
            (-1, i16::MIN),
            (4, 5),
            (0, 5),
            (2, -1),
        ][case as usize];
        cpu.eax = ACTOR;
        put(cpu.esp, HARNESS_EXIT);
        put(ACTOR_TABLE, HEADER);
        put(HEADER + 0x44, DATA);
        put(DATA + ACTOR_OFFSET + 0x84, levels(awareness, update_level));
    });
}

#[test]
#[ignore = "requires the original default.xbe in H2_XBE"]
fn perception_knowledge_faults_match_the_original() {
    // Region, stack, table header, actor record and its levels.
    let record = DATA + ACTOR_OFFSET;
    for (base, end, sp, header, record, levels) in [
        // The table global, the data pointer and the awareness.
        (0x004f_6000, END, 0x004f_7000, HEADER, record, 0),
        (BASE, END, SP, END - 0x44, record, 0),
        (BASE, END, SP, HEADER, END - 0x86, 0),
        // The awareness is the first mapped word, the update level is not.
        (
            0x004f_5000,
            END,
            0x004f_7000,
            0x004f_8000,
            0x004f_5000 - 0x86,
            levels(2, 0),
        ),
        // The return address behind each answer.
        (BASE, END, END, HEADER, record, levels(3, 0)),
        (BASE, END, END, HEADER, record, levels(2, 4)),
        (BASE, END, END, HEADER, record, levels(2, 3)),
    ] {
        let mut cpu = registers(KNOWLEDGE, sp);
        cpu.eax = ACTOR;
        check_fault(
            KNOWLEDGE,
            base,
            end,
            cpu,
            &[
                (ACTOR_TABLE, header),
                (header.wrapping_add(0x44), record.wrapping_sub(ACTOR_OFFSET)),
                (record + 0x84, levels),
            ],
        );
    }
}

const NONE: u32 = u32::MAX;
const OBJECT: u32 = 0x5a5a_0002;
const CARRIED: u32 = 0x4b4b_0007;
const TICK: u32 = 0x0000_1234;

#[derive(Clone, Copy)]
struct Scene {
    base: u32,
    end: u32,
    sp: u32,
    object: u32,
    header: u32,
    data: u32,
    record: u32,
    clock: u32,
    kind: u8,
    location: u32,
    stamp: u32,
    state: u8,
    flags: u8,
}

const BIPED: Scene = Scene {
    base: BASE,
    end: END,
    sp: SP,
    object: OBJECT,
    header: HEADER,
    data: DATA,
    record: RECORD,
    clock: CLOCK,
    kind: 0,
    location: NONE,
    stamp: TICK,
    state: 1,
    flags: 0x80,
};
const VEHICLE: Scene = Scene { kind: 0xc, ..BIPED };

impl Scene {
    fn slot(&self, object: u32) -> u32 {
        self.data.wrapping_add((object & 0xffff) * 12 + 8)
    }

    fn words(&self) -> [(u32, u32); 13] {
        [
            (self.sp, HARNESS_EXIT),
            (OBJECT_TABLE, self.header),
            (GAME_TIME, self.clock),
            (self.clock.wrapping_add(8), TICK),
            (self.header.wrapping_add(0x44), self.data),
            (self.slot(CARRIED), RIDER),
            (RIDER + 0x14, OBJECT),
            (self.slot(OBJECT), self.record),
            (self.record.wrapping_add(0x14), NONE),
            (
                self.record.wrapping_add(0xa8),
                u32::from(self.kind) << 16 | 0x7700_7777,
            ),
            (
                self.record.wrapping_add(0x12c),
                0x7f7f_7f00 | u32::from(self.flags),
            ),
            (
                self.record.wrapping_add(0x17c),
                0x7f7f_7f00 | u32::from(self.state),
            ),
            (self.record.wrapping_add(0x350), self.stamp),
        ]
    }

    fn check_fault(self) {
        let mut cpu = registers(PATHFINDING, self.sp);
        cpu.ecx = self.object;
        let mut words = self.words().to_vec();
        words.push((self.record.wrapping_add(0x354), self.location));
        check_fault(PATHFINDING, self.base, self.end, cpu, &words);
    }
}

#[test]
#[ignore = "requires the original default.xbe in H2_XBE"]
fn immediate_pathfinding_matches_the_original() {
    check(PATHFINDING, 15, |_, case, cpu, put| {
        let mut scene = [
            BIPED,
            Scene {
                stamp: TICK - 1,
                ..BIPED
            },
            Scene {
                stamp: TICK + 1,
                ..BIPED
            },
            Scene {
                location: 0,
                stamp: 0,
                ..BIPED
            },
            Scene {
                object: CARRIED,
                location: 0x8000_0000,
                ..BIPED
            },
            VEHICLE,
            Scene {
                flags: 0x7f,
                ..VEHICLE
            },
            Scene {
                state: 0,
                ..VEHICLE
            },
            Scene {
                state: 0x81,
                ..VEHICLE
            },
            Scene {
                object: CARRIED,
                ..VEHICLE
            },
            Scene { kind: 1, ..BIPED },
            Scene { kind: 0xb, ..BIPED },
            Scene { kind: 0xd, ..BIPED },
            Scene {
                kind: 0x80,
                ..BIPED
            },
            Scene {
                object: CARRIED,
                kind: 6,
                ..BIPED
            },
        ][case as usize];
        scene.sp = cpu.esp;
        cpu.ecx = scene.object;
        for (at, value) in scene.words() {
            put(at, value);
        }
        put(scene.record + 0x354, scene.location);
    });
}

/// A none object is looked up as slot `0xffff`, past the walk.
#[test]
#[ignore = "requires the original default.xbe in H2_XBE"]
fn immediate_pathfinding_of_no_object_matches_the_original() {
    check(PATHFINDING, 3, |_, case, cpu, put| {
        // The last slot of the table lands on the mapped data.
        let scene = Scene {
            object: NONE,
            data: (DATA + 0x100).wrapping_sub(0xffff * 12 + 8),
            kind: [0, 0xc, 6][case as usize],
            ..BIPED
        };
        cpu.ecx = NONE;
        put(cpu.esp, HARNESS_EXIT);
        put(OBJECT_TABLE, scene.header);
        put(GAME_TIME, scene.clock);
        put(scene.clock + 8, TICK);
        put(scene.header + 0x44, scene.data);
        put(scene.slot(NONE), scene.record);
        put(scene.record + 0xa8, u32::from(scene.kind) << 16);
        put(scene.record + 0x12c, scene.flags.into());
        put(scene.record + 0x17c, scene.state.into());
        put(scene.record + 0x350, scene.stamp);
        put(scene.record + 0x354, scene.location);
    });
}

#[test]
#[ignore = "requires the original default.xbe in H2_XBE"]
fn immediate_pathfinding_faults_match_the_original() {
    for scene in [
        // Each register save.
        Scene { sp: BASE, ..BIPED },
        Scene {
            sp: BASE + 4,
            ..BIPED
        },
        // The table global, then the data pointer with and without a walk.
        Scene {
            base: 0x004f_0000,
            sp: 0x004f_8000,
            ..BIPED
        },
        Scene {
            header: END - 0x44,
            ..BIPED
        },
        Scene {
            header: END - 0x44,
            object: NONE,
            ..BIPED
        },
        // The first record pointer and its carrier.
        Scene {
            data: END - (2 * 12 + 8),
            ..BIPED
        },
        Scene {
            record: END - 0x14,
            ..BIPED
        },
        // The same two behind a carrier.
        Scene {
            object: CARRIED,
            data: BASE - 0x40,
            ..BIPED
        },
        Scene {
            object: CARRIED,
            record: END - 0x14,
            ..BIPED
        },
        // The record pointer of no object.
        Scene {
            object: NONE,
            ..BIPED
        },
        // The kind.
        Scene {
            record: END - 0xaa,
            ..BIPED
        },
        // The vehicle state, and the biped's location.
        Scene {
            record: END - 0x17c,
            ..VEHICLE
        },
        Scene {
            record: END - 0x354,
            ..BIPED
        },
        // The clock global and the tick.
        Scene {
            end: 0x0051_0000,
            ..BIPED
        },
        Scene {
            clock: END - 8,
            ..BIPED
        },
        // The return address behind each answer.
        Scene { sp: END, ..BIPED },
        Scene {
            sp: END,
            stamp: 0,
            ..BIPED
        },
        Scene {
            sp: END,
            location: 0,
            ..BIPED
        },
        Scene { sp: END, ..VEHICLE },
        Scene {
            sp: END,
            flags: 0,
            ..VEHICLE
        },
        Scene {
            sp: END,
            state: 0,
            ..VEHICLE
        },
        Scene {
            sp: END,
            kind: 6,
            ..BIPED
        },
    ] {
        scene.check_fault();
    }
}
