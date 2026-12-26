//! Each HaloScript builtin with a Rust body (`engine::hs_runtime::rust_evaluators`:
//! the `sim_script::natives` bodies over `GuestHost` and the legacy table)
//! against its lifted evaluator, on two copies of the same populated
//! world. One copy runs the evaluator the way the adapter does (the call's
//! frame laid out by `hs_guest::provision`, the answer read back by
//! `hs_guest::answer`); the other runs the Rust body over its memory. The
//! values agree at the builtin's width, and so does every byte of the world
//! the body could have changed: the object, list, list node and player
//! pools and the world region.
//!
//! ```sh
//! H2_XBE=disc/default.xbe scripts/agent-build cargo xtask test -p sim-bridge -E 'test(sim_native::hs_differential::builtins)'
//! ```
mod device_cases;
mod command_cases;
mod evaluator_cases;
mod generated_cases;
mod list_cases;
mod prediction_cases;

use super::*;
use engine::hs_guest;
use engine::hs_runtime::{Outcome, resume_rust_builtin_after_delete, run_rust_builtin, rust_evaluators};

/// The object delete the Rust copy runs for a body that asks for it.
const DELETE: u32 = 0x000b_8540;
use guest_layout::datum::DatumArray;
use hs::vm::{Answer, EngineCall, PendingCall};

/// The object array pointer, the players array pointer and the structure
/// BSP index word.
const OBJECT_ARRAY: u32 = 0x004e_0300;
const PLAYERS: u32 = 0x004e_8c24;
const BSP_INDEX: u32 = 0x0046_86c4;
/// Room in the world region: the object bodies, then the player pool.
const BODIES: u32 = WORLD + 0xc000;
const PLAYER_POOL: u32 = WORLD + 0xd000;
const PLAYER_SIZE: i32 = 0x21c;
const BODY_SIZE: u32 = 0x400;
/// The encounter table and its members.
const ENCOUNTER: u32 = WORLD + 0xe000;
/// The volume-test fixture: the trigger-volume block, the object-name
/// table, the tag-instance table, the definition and model tags and the
/// marker records.
const VOLUME_BLOCK: u32 = WORLD + 0xf000;
const NAME_TABLE: u32 = WORLD + 0xf500;
const TAG_INSTANCE: u32 = WORLD + 0xf600;
const DEFINITION: u32 = WORLD + 0xf700;
const MODEL: u32 = WORLD + 0xf800;
const MARKER_BLOCK: u32 = WORLD + 0xf900;
/// The marker ids of object 0's two nodes.
const BEEF: u32 = 0x0000_beef;
const CAFE: u32 = 0x0000_cafe;

/// Blocks the ported `sim_script::natives` bodies reach through pointer
/// globals, in the free room of the world region below the object bodies
/// (so the byte compare covers them), and the pointer global each hangs
/// from. Every block is seeded with a pattern, so a store, or a bit
/// cleared, shows.
const HUD_BLOCK: u32 = WORLD + 0xaa00;
const CINEMATIC_BLOCK: u32 = WORLD + 0xb200;
const CLOCK_BLOCK: u32 = WORLD + 0xb240;
const FLASH_BLOCK: u32 = WORLD + 0xb280;
const OBJECTIVES_BLOCK: u32 = WORLD + 0xb2a0;
/// The action block is large (its slots reach `+0x259`): in free room below
/// the name table.
const ACTION_BLOCK: u32 = WORLD + 0x9000;
/// The scene block.
const SCENE_BLOCK: u32 = WORLD + 0x9400;
const CONTROL_BLOCK: u32 = WORLD + 0xb2e0;
const SOUND_BLOCK: u32 = WORLD + 0xb300;
const SETTINGS_BLOCK: u32 = WORLD + 0xb600;
const BLOOM_BLOCK: u32 = WORLD + 0xb800;
const GROUP_POOL: u32 = WORLD + 0xb810;
const GROUP_DATA: u32 = WORLD + 0xb880;
/// The effect, rumble, physics and kill-volume blocks, the command script
/// pool and its data (room for three records of `0xd4`).
const EFFECT_BLOCK: u32 = WORLD + 0xb900;
const RUMBLE_BLOCK: u32 = WORLD + 0xba00;
const PHYSICS_BLOCK: u32 = WORLD + 0xbc40;
const KILL_SET: u32 = WORLD + 0xbc80;
const CS_POOL: u32 = WORLD + 0xbcc0;
const CS_DATA: u32 = WORLD + 0xbd40;
/// The render state record (`[0x0050934c]`), in the room before the bodies.
const RENDER_BLOCK: u32 = WORLD + 0xbfc0;
/// The object function variable table (`[0x005107f4]`): 32 slots of `0x14`
/// bytes, then the 32 handles ([`function_variables`] seeds it).
const FUNCTION_BLOCK: u32 = WORLD + 0x9600;
/// The bink movie block (`[0x004e9194]`) and the profile table the look
/// invert byte comes from.
const BINK_BLOCK: u32 = WORLD + 0x9a00;
const PROFILES: u32 = 0x0051_ea18;
/// The HUD state block (`[0x00510c4c]`, the shown byte at `+0x1d2`) and the
/// HUD flags block (`[0x00510c98]`, the help text's shown byte at `+1`), in
/// the room after the bink block.
const HUD_STATE_BLOCK: u32 = WORLD + 0x9a40;
const HUD_FLAGS_BLOCK: u32 = WORLD + 0x9c40;
/// Only the timer window of the shared HUD is seeded. The retail
/// evaluators address it at [0x5023f4] + 0x1398.
const HUD_TIMER: u32 = WORLD + 0x9c80;
const DIRECTOR_FLAG: u32 = WORLD + 0x9ca0;
const ALLEGIANCES: u32 = WORLD + 0x8400;
const RECORDINGS: u32 = WORLD + 0x8800;
const BLOCK_POINTERS: [(u32, u32); 26] = [
    (0x004e_8c34, DIRECTOR_FLAG),
    (0x004f_55ec, ALLEGIANCES),
    (0x004f_5724, RECORDINGS),
    (0x0050_23f4, HUD_TIMER - 0x1398),
    (0x0051_0c4c, HUD_STATE_BLOCK),
    (0x0051_0c98, HUD_FLAGS_BLOCK),
    (0x004e_9194, BINK_BLOCK),
    (0x0051_07f4, FUNCTION_BLOCK),
    (0x0050_934c, RENDER_BLOCK),
    (0x0051_e9c0, HUD_BLOCK),
    (0x0051_0c50, CINEMATIC_BLOCK),
    (0x0051_0c6c, CLOCK_BLOCK),
    (0x0051_07e8, FLASH_BLOCK),
    (0x0050_2248, OBJECTIVES_BLOCK),
    (0x004e_d284, ACTION_BLOCK),
    (0x004d_e2f4, SCENE_BLOCK),
    (0x004e_8c20, CONTROL_BLOCK),
    (0x004e_d288, SOUND_BLOCK),
    (0x0050_93e0, SETTINGS_BLOCK),
    (0x0050_93e4, BLOOM_BLOCK),
    (0x004e_0328, GROUP_POOL),
    (0x0051_0c5c, EFFECT_BLOCK),
    (0x0050_2120, RUMBLE_BLOCK),
    (0x0051_e9c4, PHYSICS_BLOCK),
    (0x0051_e9c8, KILL_SET),
    (0x0050_2408, CS_POOL),
];
/// The image globals the ported bodies write directly: the save request
/// words, the revert and saving bytes, the texture camera block, its
/// enable byte and the revert tick.
const IMAGE_RANGES: [(u32, u32); 14] = [
    (0x004e_8c44, 0x004e_8c44 + 4 * 0x140), // directors
    (0x0054_7f78, 0x0054_7f7a), // requested BSP
    (0x004e_8c28, 0x004e_8c34),
    (0x004b_5690, 0x004b_56a0),
    (0x0050_9415, 0x0050_9416),
    (0x004e_a936, 0x004e_a937),
    (0x0047_01ec, 0x0047_01fa),
    (0x0054_7f6f, 0x0054_7f76),
    (0x004b_9970, 0x004b_99a0),
    (0x0050_93fc, 0x0050_93fd),
    (0x004e_6090, 0x004e_6094),
    (0x004b_72b0, 0x004b_72b2), // dynamic reflection state
    (0x004e_61ba, 0x004e_61bb), // input feedback suppressed
    (0x0051_07ee, 0x0051_07ef), // ghost effects
];

/// Point each block's global at it and seed the blocks.
fn blocks(m: &mut Shim<'_>) {
    for (pointer, block) in BLOCK_POINTERS {
        m.set_u32(pointer, block).unwrap();
    }
    for (at, len) in [
        (HUD_BLOCK, 0x700u32),
        (HUD_STATE_BLOCK, 0x1e4),
        (HUD_FLAGS_BLOCK, 0x10),
        (HUD_TIMER, 0x10),
        (CINEMATIC_BLOCK, 0x40),
        (CLOCK_BLOCK, 0x40),
        (FLASH_BLOCK, 0x10),
        (OBJECTIVES_BLOCK, 0x14),
        (ACTION_BLOCK, 0x300),
        (SCENE_BLOCK, 0x100),
        (CONTROL_BLOCK, 0x10),
        (SOUND_BLOCK, 0x300),
        (SETTINGS_BLOCK, 0x200),
        (BLOOM_BLOCK, 4),
        (GROUP_DATA, 0x60),
        (EFFECT_BLOCK, 0x40),
        (RUMBLE_BLOCK, 0x240),
        (PHYSICS_BLOCK, 0x20),
        (KILL_SET, 0x20),
        (CS_DATA, 0x27c),
        (RENDER_BLOCK, 4),
    ] {
        for i in 0..len {
            m.set_u8(at + i, (i as u8).wrapping_mul(7).wrapping_add(3) & 0x7f).unwrap();
        }
    }
    // One active recording. Its bitmap, stride, high water mark and
    // salted handle are all read by the recording iterator.
    let recordings = DatumArray::at(RECORDINGS);
    recordings.initialize_contiguous(m, ARENA, 2, 0xa0, 0, 0).unwrap();
    recordings.make_valid(m).unwrap();
    let recording = new_datum(m, recordings);
    let row = recordings.element_addr(&*m, (recording & 0xffff) as i32).unwrap();
    m.set_u32(row + 4, 0xe000_0001).unwrap();
    m.set_u8(row + 0xa, 0x18).unwrap();
    // The group pool's data pointer, at `+0x44`.
    m.set_u32(GROUP_POOL + 0x44, GROUP_DATA).unwrap();
    // The command script pool's data pointer, at `+0x44`, and no script
    // current until a case names one.
    m.set_u32(CS_POOL + 0x44, CS_DATA).unwrap();
    m.set_u32(0x0050_2410, u32::MAX).unwrap();
    m.set_u32(0x0050_240c, u32::MAX).unwrap();
    // The tick rate, the tick, and the tick of the last revert.
    m.set_u16(TIME + 2, 30).unwrap();
    m.set_u32(TIME + 8, 123).unwrap();
    m.set_u32(0x004e_6090, 123).unwrap();
}

/// The function variable table: three easing variables on the objects (one
/// part way, one finished, one just started), one with no length, two free
/// slots and the rest held by other objects at distinct start ticks (the
/// clock reads 123).
fn function_variables(m: &mut Shim<'_>, handles: [u32; 3]) {
    for (i, (handle, name, start, target, tick, length)) in variable_slots(handles).into_iter().enumerate() {
        let at = FUNCTION_BLOCK + i as u32 * 0x14;
        for (offset, word) in [(0, name), (4, start), (8, target), (0xc, tick), (0x10, length)] {
            m.set_u32(at + offset, word).unwrap();
        }
        m.set_u32(FUNCTION_BLOCK + 0x280 + i as u32 * 4, handle).unwrap();
    }
}

/// The 32 slots [`function_variables`] seeds, as (handle, name, start,
/// target, start tick, length in ticks).
fn variable_slots(handles: [u32; 3]) -> Vec<(u32, u32, u32, u32, u32, u32)> {
    let real = |a: f32| a.to_bits();
    let mut slots = vec![
        (handles[0], 30, real(1.0), real(3.0), 100, 60),
        (handles[1], 2, real(0.0), real(2.0), 0, 10),
        (handles[2], 1, real(4.0), real(8.0), 123, 30),
        (handles[0], 2, real(5.0), real(6.0), 120, 0),
        (u32::MAX, 0x55, 0, 0, 7, 0),
        (u32::MAX, 0x56, 0, 0, 8, 0),
    ];
    for i in 6..32u32 {
        slots.push((0xdead_0000 + i, 0x99, real(i as f32), real(-1.0), 100 + (i * 7) % 90, 40));
    }
    slots
}

/// The controller and bink movie blocks: the controls block's four player
/// slots (the first free, then the three players), the profile table's look
/// invert bytes (profile 2 set, profile 0 `0x80`, 1 clear) and a bink movie
/// of 300 frames, 100 played, at 30 a second over a rate of 2.
fn controller_and_bink(m: &mut Shim<'_>, players: [u32; 3]) {
    for (i, handle) in [u32::MAX, players[0], players[1], players[2]].into_iter().enumerate() {
        m.set_u32(CONTROL_BLOCK + 0xc + i as u32 * 4, handle).unwrap();
    }
    for (profile, byte) in [(0u32, 0x80u8), (1, 0), (2, 1)] {
        m.set_u8(PROFILES + profile * 0x1c + 0x1a, byte).unwrap();
    }
    for (offset, word) in [(8, 300), (0xc, 100), (0x14, 30), (0x18, 2)] {
        m.set_u32(BINK_BLOCK + offset, word).unwrap();
    }
}

/// The handles the cases use.
struct World {
    objects: [u32; 3],
    /// An empty list and one holding the three objects.
    lists: [u32; 2],
    /// AI references: each squad, the group of both, an actor, a member and
    /// none.
    ai: [u32; 6],
    /// The three players' handles (the second has no profile).
    players: [u32; 3],
    /// The three objects' slots in the object array (the header: the flags
    /// byte `+2` and the type byte `+3`).
    slots: [u32; 3],
}

/// A datum pool's next handle.
fn new_datum(m: &mut Shim<'_>, pool: DatumArray) -> u32 {
    pool.new_datum(m).unwrap().expect("the pool has room").raw()
}

/// A list holding `objects` (each put at the head, as the engine does).
fn list(m: &mut Shim<'_>, objects: &[u32]) -> u32 {
    let lists = DatumArray::at(LISTS);
    let nodes = DatumArray::at(LIST_NODES);
    let handle = new_datum(m, lists);
    let record = lists.element_addr(&*m, (handle & 0xffff) as i32).unwrap();
    m.set_u32(record + 4, 0).unwrap();
    m.set_u16(record + 6, 0).unwrap();
    m.set_u32(record + 8, u32::MAX).unwrap();
    for &object in objects {
        let node = new_datum(m, nodes);
        let at = nodes.element_addr(&*m, (node & 0xffff) as i32).unwrap();
        let first = m.u32(record + 8).unwrap();
        m.set_u32(at + 4, object).unwrap();
        m.set_u32(at + 8, first).unwrap();
        m.set_u32(record + 8, node).unwrap();
        let count = m.u16(record + 6).unwrap();
        m.set_u16(record + 6, count + 1).unwrap();
    }
    handle
}

/// Two squads in one group (the first holds the actor), and the actor, whose
/// unit is `unit`. Returns the references an AI builtin takes.
fn populate_ai(m: &mut Shim<'_>, unit: u32) -> [u32; 6] {
    let (actors, squads, groups) =
        (DatumArray::at(WORLD + 0x1000), DatumArray::at(SQUAD_POOL), DatumArray::at(SQUAD_GROUP_POOL));
    let actor = new_datum(m, actors);
    let at = actors.element_addr(&*m, (actor & 0xffff) as i32).unwrap();
    m.set_u32(at + 0x18, unit).unwrap();
    m.set_u32(at + 0x1c, u32::MAX).unwrap();
    m.set_u32(at + 0x20, u32::MAX).unwrap();
    m.set_u32(at + 0x38, 7).unwrap();
    // A command script queue ends in NONE. Zero is the first row,
    // so an uninitialised next link would point back to itself.
    m.set_u32(at + 0x858, 0).unwrap();
    m.set_u32(at + 0x85c, u32::MAX).unwrap();
    m.set_u32(CS_DATA + 0x34, 1).unwrap();
    m.set_u32(CS_DATA + 0x3c, u32::MAX).unwrap();
    // The AI globals: enabled, the chain starts at the actor.
    m.set_u8(AI + 1, 1).unwrap();
    m.set_u32(AI + 0x14, actor).unwrap();
    let mut made = [0; 2];
    // members, living, total, strength per member, first actor, next squad
    for (i, (members, living, total, strength)) in [(3u16, 2u16, 4u16, 0x3fc0_0000u32), (2, 1, 1, 0x3f00_0000)].into_iter().enumerate() {
        made[i] = new_datum(m, squads);
        let at = squads.element_addr(&*m, (made[i] & 0xffff) as i32).unwrap();
        m.set_u16(at + 8, members).unwrap();
        m.set_u16(at + 0xa, living).unwrap();
        m.set_u16(at + 0xc, total).unwrap();
        m.set_u32(at + 0x10, strength).unwrap();
        m.set_u32(at + 0x68, if i == 0 { actor } else { u32::MAX }).unwrap();
        m.set_u32(at + 0x70, if i == 0 { unit } else { u32::MAX }).unwrap();
        m.set_u16(at + 0x74, 0xffff).unwrap();
    }
    // The first squad's next is the second, whose index the group's chain uses.
    let second = (made[1] & 0xffff) as u16;
    let first = squads.element_addr(&*m, (made[0] & 0xffff) as i32).unwrap();
    m.set_u16(first + 0x74, second).unwrap();
    let group = new_datum(m, groups);
    let at = groups.element_addr(&*m, (group & 0xffff) as i32).unwrap();
    for (field, value) in [(4, u32::MAX), (8, made[0]), (0xc, u32::MAX), (0x10, u32::MAX)] {
        m.set_u32(at + field, value).unwrap();
    }
    [
        made[0] & 0xffff,
        made[1] & 0xffff,
        (1 << 30) | (group & 0xffff),
        (2 << 30) | (actor & 0xffff),
        3 << 30,
        u32::MAX,
    ]
}

/// The populated world: three objects (the second flagged so health and
/// shield answer zero), the lists, and three players, the middle one
/// without a unit.
fn populate(o: &mut Oracle) -> World {
    let mut m = Shim::new(&mut o.ram);
    let objects = DatumArray::at(m.u32(OBJECT_ARRAY).unwrap());
    let mut handles = [0; 3];
    let mut slots = [0; 3];
    for (i, slot) in handles.iter_mut().enumerate() {
        *slot = new_datum(&mut m, objects);
        let at = objects.element_addr(&m, (*slot & 0xffff) as i32).unwrap();
        slots[i] = at;
        let body = BODIES + i as u32 * BODY_SIZE;
        m.set_u32(at + 8, body).unwrap();
        m.set_u32(body + 0xec, 0x3f00_0000 + (i as u32) * 0x10_0000).unwrap();
        m.set_u32(body + 0xf0, 0x3e00_0000 + (i as u32) * 0x10_0000).unwrap();
        m.set_u32(body + 0x140, 0x3f80_0000 + (i as u32) * 0x20_0000).unwrap();
        m.set_u8(body + 0x10a, if i == 1 { 4 } else { 0x13 }).unwrap();
        m.set_u16(body + 0x1fc, if i == 2 { 3 } else { 0xffff }).unwrap();
        m.set_u8(body + 0xaa, if i == 2 { 1 } else { 0 }).unwrap();
        m.set_u32(body + 0x3a8, if i == 1 { 7 } else { 0 }).unwrap();
        // No first child and no next sibling (`+0x10`, `+0xc`): the device
        // notify (`0x107520`) walks them.
        m.set_u32(body + 0x10, u32::MAX).unwrap();
        m.set_u32(body + 0xc, u32::MAX).unwrap();
    }
    volumes(&mut m, handles);
    // The positions `objects_distance_to_object` reads: object 0 rides
    // object 2 at node 1 (scaled 2 at (5,5,5)), its local position
    // (1,1,1) — so at (7,7,7); objects 1 and 2 stand at (10,0,0) and the
    // origin.
    m.set_u8(BODIES + 0x18, 1).unwrap();
    put3(&mut m, BODIES + 0x64, [1.0, 1.0, 1.0]);
    put3(&mut m, BODIES + BODY_SIZE + 0x64, [10.0, 0.0, 0.0]);
    put3(&mut m, BODIES + 2 * BODY_SIZE + 0x64, [0.0, 0.0, 0.0]);
    m.set_u16(BODIES + 2 * BODY_SIZE + 0x116, 0x200).unwrap();
    node_matrix(&mut m, BODIES + 2 * BODY_SIZE + 0x200, 1.0, [0.0, 0.0, 0.0]);
    node_matrix(&mut m, BODIES + 2 * BODY_SIZE + 0x200 + 0x34, 2.0, [5.0, 5.0, 5.0]);
    // Unit 0 rides object 2 (type 1); the placed-object chain 0, 1, 2
    // carries member key 7 on object 1.
    for i in 0..3 {
        let body = BODIES + i as u32 * BODY_SIZE;
        let parent = if i == 0 { handles[2] } else { u32::MAX };
        let next = handles.get(i + 1).copied().unwrap_or(u32::MAX);
        m.set_u32(body + 0x14, parent).unwrap();
        m.set_u32(body + 0x3a4, next).unwrap();
    }
    // One encounter with one member (key 7).
    m.set_u32(SCENARIO + 0x160, 1).unwrap();
    m.set_u32(SCENARIO + 0x164, ENCOUNTER).unwrap();
    m.set_u32(ENCOUNTER + 0x48, 1).unwrap();
    m.set_u32(ENCOUNTER + 0x4c, ENCOUNTER + 0x100).unwrap();
    m.set_u32(ENCOUNTER + 0x100, 7).unwrap();
    let lists = [list(&mut m, &[]), list(&mut m, &handles)];
    let players = DatumArray::at(PLAYER_POOL);
    players.initialize_contiguous(&mut m, ARENA, 8, PLAYER_SIZE, 0, 0).unwrap();
    players.make_valid(&mut m).unwrap();
    m.set_u32(PLAYERS, PLAYER_POOL).unwrap();
    let mut player_handles = [0; 3];
    for (slot, unit) in [handles[0], u32::MAX, handles[2]].into_iter().enumerate() {
        let player = new_datum(&mut m, players);
        player_handles[slot] = player;
        let at = players.element_addr(&m, (player & 0xffff) as i32).unwrap();
        m.set_u32(at + 0x2c, unit).unwrap();
        // The profile each player plays (`+0x24`): the third, none, the first.
        m.set_u32(at + 0x24, [2, u32::MAX, 0][slot]).unwrap();
    }
    blocks(&mut m);
    function_variables(&mut m, handles);
    controller_and_bink(&mut m, player_handles);
    let ai = populate_ai(&mut m, handles[0]);
    // The actor word the unit builtins read: objects 0 and 2 name the actor,
    // object 1 none; the actor is active, its `+0xb` byte seeded.
    let actor = ai[3] & 0xffff;
    for (i, word) in [actor, u32::MAX, actor].into_iter().enumerate() {
        m.set_u32(BODIES + i as u32 * BODY_SIZE + 0x12c, word).unwrap();
    }
    let actors = DatumArray::at(WORLD + 0x1000);
    let record = actors.element_addr(&m, actor as i32).unwrap();
    m.set_u8(record + 0xa, 1).unwrap();
    m.set_u8(record + 0xb, 0x55).unwrap();
    // A projectile `cinematic_start`'s sweep deletes, beside the three
    // objects: type 5, no link, in no list.
    let projectile = new_datum(&mut m, objects);
    let at = objects.element_addr(&m, (projectile & 0xffff) as i32).unwrap();
    let body = BODIES + 3 * BODY_SIZE;
    m.set_u8(at + 3, 5).unwrap();
    m.set_u32(at + 8, body).unwrap();
    m.set_u8(body + 0xaf, 0xff).unwrap();
    World { objects: handles, lists, ai, players: player_handles, slots }
}

/// Three floats at `at`.
fn put3(m: &mut Shim<'_>, at: u32, v: [f32; 3]) {
    for (i, word) in v.map(f32::to_bits).into_iter().enumerate() {
        m.set_u32(at + i as u32 * 4, word).unwrap();
    }
}

/// A 13-word node matrix: `scale` on identity axes at `position`.
fn node_matrix(m: &mut Shim<'_>, at: u32, scale: f32, position: [f32; 3]) {
    m.set_u32(at, scale.to_bits()).unwrap();
    put3(m, at + 0x4, [1.0, 0.0, 0.0]);
    put3(m, at + 0x10, [0.0, 1.0, 0.0]);
    put3(m, at + 0x1c, [0.0, 0.0, 1.0]);
    put3(m, at + 0x28, position);
}

/// The trigger volumes and the attachment they read: object 0 stands at
/// (10,10,10) with its definition datum, its node-matrix array (node 0
/// scaled 2 at the origin, node 1 at unit scale at (5,5,5)) and its
/// model's two markers; object 1 at (100,100,100), object 2 at
/// (200,200,200). The volumes: 0 static holding object 0; 1 static
/// holding nothing; 2 attached to object 0 at `BEEF`; 3 with an unknown
/// marker; 4 whose name has no object; 5 whose name is out of range; 6
/// attached at `CAFE`; 7 with a negative name.
fn volumes(m: &mut Shim<'_>, handles: [u32; 3]) {
    let volume = |m: &mut Shim<'_>,
                  index: u32,
                  name: i16,
                  marker: u32,
                  center: [f32; 3],
                  extents: [f32; 3]| {
        let at = VOLUME_BLOCK + index * 0x44;
        m.set_u16(at + 4, name as u16).unwrap();
        m.set_u32(at + 8, marker).unwrap();
        put3(m, at + 0xc, [1.0, 0.0, 0.0]);
        put3(m, at + 0x18, [0.0, 0.0, 1.0]);
        put3(m, at + 0x24, center);
        put3(m, at + 0x30, extents);
    };
    m.set_u32(SCENARIO + 0x10c, VOLUME_BLOCK).unwrap();
    m.set_u32(0x004d_e2d0, NAME_TABLE).unwrap();
    m.set_u32(NAME_TABLE, handles[0]).unwrap();
    m.set_u32(NAME_TABLE + 4, u32::MAX).unwrap();
    m.set_u32(0x004e_3b44, TAG_INSTANCE).unwrap();
    m.set_u32(TAG_INSTANCE + 8, DEFINITION).unwrap();
    m.set_u32(TAG_INSTANCE + 0x18, MODEL).unwrap();
    m.set_u32(DEFINITION + 0x38, 0x8000_0001).unwrap();
    m.set_u32(MODEL + 0x78, 2).unwrap();
    m.set_u32(MODEL + 0x7c, MARKER_BLOCK).unwrap();
    m.set_u32(MARKER_BLOCK, BEEF).unwrap();
    m.set_u32(MARKER_BLOCK + 0x5c, CAFE).unwrap();
    // Object 0's definition datum, node matrices at body + 0x380, and the
    // positions the tests read.
    m.set_u32(BODIES, 0x8000_0000).unwrap();
    m.set_u16(BODIES + 0x116, 0x380).unwrap();
    node_matrix(m, BODIES + 0x380, 2.0, [0.0, 0.0, 0.0]);
    node_matrix(m, BODIES + 0x380 + 0x34, 1.0, [5.0, 5.0, 5.0]);
    put3(m, BODIES + 0x30, [10.0, 10.0, 10.0]);
    put3(m, BODIES + BODY_SIZE + 0x30, [100.0, 100.0, 100.0]);
    put3(m, BODIES + 2 * BODY_SIZE + 0x30, [200.0, 200.0, 200.0]);
    volume(m, 0, -1, 0, [0.0, 0.0, 0.0], [100.0, 100.0, 100.0]);
    volume(m, 1, -1, 0, [5.0, 5.0, 5.0], [3.0, 3.0, 3.0]);
    volume(m, 2, 0, BEEF, [1.0, 1.0, 1.0], [30.0, 30.0, 30.0]);
    volume(m, 3, 0, 0x1234, [1.0, 1.0, 1.0], [30.0, 30.0, 30.0]);
    volume(m, 4, 1, 0, [1.0, 1.0, 1.0], [30.0, 30.0, 30.0]);
    volume(m, 5, 0x300, 0, [1.0, 1.0, 1.0], [30.0, 30.0, 30.0]);
    volume(m, 6, 0, CAFE, [1.0, 1.0, 1.0], [8.0, 8.0, 8.0]);
    volume(m, 7, -2, 0, [1.0, 1.0, 1.0], [30.0, 30.0, 30.0]);
}

/// The world's game globals and BSP index: mode, difficulty short, co-op
/// byte.
fn set_game(o: &mut Oracle, (mode, difficulty, cooperative, bsp): (u32, u16, u8, u16)) {
    let mut m = Shim::new(&mut o.ram);
    m.set_u32(GAME + 8, mode).unwrap();
    m.set_u16(GAME + 0x132, difficulty).unwrap();
    m.set_u8(GAME + 0x134, cooperative).unwrap();
    m.set_u16(BSP_INDEX, bsp).unwrap();
}

/// The bytes both copies must keep equal.
fn world_bytes(o: &mut Oracle) -> Vec<u8> {
    let m = Shim::new(&mut o.ram);
    let mut bytes = Vec::new();
    let image = IMAGE_RANGES.into_iter().chain([(GAME, GAME + 0x1300), (AI, AI + 0x40)]);
    for (from, to) in [(LISTS, TIME), (WORLD, TABLES)].into_iter().chain(image) {
        let mut part = vec![0; (to - from) as usize];
        m.read(from, &mut part).unwrap();
        bytes.extend(part);
    }
    bytes
}

fn mask(ty: HsType) -> u32 {
    match ty.size() {
        0 => 0,
        1 => 0xff,
        2 => 0xffff,
        _ => u32::MAX,
    }
}

struct Case {
    evaluate: u32,
    arguments: Vec<u32>,
    /// Game mode, difficulty, co-op byte and BSP index to set first.
    game: (u32, u16, u8, u16),
    /// Bytes to put in both copies before the call, as `(address, bytes)`.
    pokes: Vec<(u32, Vec<u8>)>,
}

/// A word to poke.
fn word(at: u32, value: u32) -> (u32, Vec<u8>) {
    (at, value.to_le_bytes().to_vec())
}

/// The evaluators' cases are dealt to `SHARDS` tests, each with a world of
/// its own, so the comparison fits a test's time limit; every shard checks
/// that every body has a case.
const SHARDS: usize = 6;

macro_rules! shard_tests {
    ($($name:ident: $n:expr),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                the_rust_builtin_bodies_match_their_lifted_evaluators($n);
            }
        )*
    };
}
shard_tests!(
    the_rust_builtin_bodies_match_their_lifted_evaluators_0: 0,
    the_rust_builtin_bodies_match_their_lifted_evaluators_1: 1,
    the_rust_builtin_bodies_match_their_lifted_evaluators_2: 2,
    the_rust_builtin_bodies_match_their_lifted_evaluators_3: 3,
    the_rust_builtin_bodies_match_their_lifted_evaluators_4: 4,
    the_rust_builtin_bodies_match_their_lifted_evaluators_5: 5,
);

/// Also compare the countdown in a fresh world, independently of other
/// calls in the distributed sweep. The six shards still include these cases.
#[test]
fn hud_timer_matches_the_lifted_evaluators() {
    compare_evaluators(Run::HudTimer);
}

/// The interpolators and engine global writes ([`evaluator_cases`]), in a
/// world of their own and on the x87 control word the game runs on. The
/// shards leave them out, so their dealing stays what the others need.
#[test]
fn evaluator_methods_match_the_lifted_evaluators() {
    compare_evaluators(Run::EvaluatorMethods);
}

fn the_rust_builtin_bodies_match_their_lifted_evaluators(shard: usize) {
    compare_evaluators(Run::Shard(shard));
}

/// The part of the cases a test runs.
#[derive(Clone, Copy, Debug)]
enum Run {
    Shard(usize),
    HudTimer,
    EvaluatorMethods,
}

fn compare_evaluators(run: Run) {
    let Some(image) = Image::get() else { return };
    let catalog = Catalog::from_xbe(image.xbe).unwrap();
    // A static script per ported builtin, whose root is a call of it: the
    // call node the evaluator's return cast reads.
    let mut t = Tables::new();
    let mut calls = BTreeMap::new();
    for (evaluate, name) in rust_evaluators() {
        let index = catalog
            .functions()
            .iter()
            .position(|f| f.evaluate() == evaluate)
            .unwrap_or_else(|| panic!("no builtin evaluates at {evaluate:#x} ({name})")) as u16;
        let ret = catalog.functions()[usize::from(index)].return_type();
        let node = t.call(index, name, ret, &[]);
        // A script's name is a 32-byte field (31 characters and a nul), which
        // `object_set_deleted_when_deactivated` is too long for.
        t.script(&format!("builtin_{index}"), 3, ret, node);
        calls.insert(evaluate, (index, node));
    }
    let scenario = t.scenario();
    let (mut lifted, mut rust) = (Oracle::new(image, &scenario), Oracle::new(image, &scenario));
    lifted.call(CASTS_INITIALIZE);
    let (a, b) = (populate(&mut lifted), populate(&mut rust));
    assert_eq!((a.objects, a.lists, a.ai), (b.objects, b.lists, b.ai), "the same world twice");
    // The calling thread's record, on the lifted copy.
    let thread = {
        let mut m = Shim::new(&mut lifted.ram);
        new_datum(&mut m, DatumArray::at(THREADS))
    };
    let w = a;

    let game = (1, 2, 1, 7);
    let mut cases = Vec::new();
    let mut case = |evaluate, arguments: &[u32], game| {
        cases.push(Case { evaluate, arguments: arguments.to_vec(), game, pokes: Vec::new() })
    };
    for list in [w.lists[0], w.lists[1], u32::MAX] {
        for index in [0i16, 1, 2, 3, 9, -1, -30000] {
            case(0x002a_1010, &[list, index as u16 as u32], game);
        }
        case(0x002a_1060, &[list], game);
        // Null and empty lists succeed. A live unit has no animation graph.
        case(0x002a_36e0, &[list, u32::MAX, 0, 0x101], game);
    }
    case(0x002a_0d10, &[], game);
    case(0x002a_0d10, &[], game);
    for object in [w.objects[0], w.objects[1], w.objects[2], u32::MAX, w.objects[0] ^ 0x0001_0000, 0x8000_0040] {
        case(0x002a_1a20, &[object], game);
        case(0x002a_1a90, &[object], game);
    }
    for object in [w.objects[0], w.objects[1], w.objects[2], u32::MAX] {
        case(0x002a_4850, &[object], game);
        case(0x002a_3ce0, &[object], game);
    }
    for evaluate in [0x002a_4e10, 0x002a_5940, 0x002a_5a10, 0x002a_5ad0, 0x002a_5b30, 0x002a_5d70, 0x002a_5db0] {
        for ai in w.ai {
            case(evaluate, &[ai], game);
        }
    }
    for volume in [0u32, 1, 2, 3, 4, 5, 6, 7, 0xffff] {
        let objects = [w.objects[0], w.objects[1], w.objects[2], u32::MAX, w.objects[0] ^ 0x0001_0000];
        for object in objects {
            case(0x002a_0e40, &[volume, object], game);
        }
        for list in [w.lists[0], w.lists[1], u32::MAX] {
            case(0x002a_0ec0, &[volume, list], game);
            case(0x002a_0f20, &[volume, list], game);
        }
    }
    for object in [w.objects[0], w.objects[1], w.objects[2], u32::MAX, w.objects[0] ^ 0x0001_0000] {
        for list in [w.lists[0], w.lists[1], u32::MAX] {
            case(0x002a_2820, &[list, object], game);
        }
    }
    for (mode, difficulty, cooperative, bsp) in
        [(1, 0, 0, 0), (1, 1, 1, 3), (1, 2, 1, 7), (1, 3, 0, 0xffff), (2, 3, 1, 1), (0, 0, 1, 2), (1, 0xfffe, 1, 4)]
    {
        for evaluate in [0x002a_8d30, 0x002a_95c0, 0x002a_9a30] {
            case(evaluate, &[], (mode, difficulty, cooperative, bsp));
        }
    }

    ported_cases(&w, game, &mut cases);
    let generated = cases.len();
    generated_cases::cases(&w, game, &mut cases);
    for c in &mut cases[generated..] {
        match c.evaluate {
            // The model-target walk reads the first child of even a
            // failed lookup (body zero, 0xd8a1c). End that list as for
            // the real bodies, instead of following slot zero forever.
            0x002a_1ee0 if !w.objects.contains(&c.arguments[0]) => {
                c.pokes.push(word(0x10, u32::MAX));
            }
            // The first player rides object 2. Give that unit an actual
            // seat for the director's return to the gameplay camera.
            0x002a_8970 => {
                let seat = WORLD + 0xfa00;
                c.pokes.extend([
                    (BODIES + 0x1fc, 0u16.to_le_bytes().to_vec()),
                    word(DEFINITION + 0x1cc, seat),
                    word(seat, 1 << 4),
                ]);
            }
            _ => {}
        }
    }
    device_cases::cases(&w, game, &mut cases);
    let shared = cases.len();
    evaluator_cases::cases(&w, game, &mut cases);
    command_cases::cases(&w, game, &mut cases);
    list_cases::cases(&w, game, &mut cases);
    prediction_cases::cases(&w, game, &mut cases);
    cinematic_cases(game, &mut cases);
    let own: std::collections::BTreeSet<u32> = cases[shared..].iter().map(|c| c.evaluate).collect();
    if let Run::EvaluatorMethods = run {
        lifted.x87_control = evaluator_cases::X87_CONTROL;
        rust.x87_control = evaluator_cases::X87_CONTROL;
    }

    let mut ran = BTreeMap::<u32, u32>::new();
    for c in &cases {
        *ran.entry(c.evaluate).or_default() += 1;
    }
    // Each evaluator's cases go to one shard (the evaluators dealt, heaviest
    // first, to the lightest shard), so a shard lifts only the guest code
    // its own evaluators reach.
    let mine: std::collections::BTreeSet<u32> = match run {
        Run::Shard(shard) => {
            let mut by_weight: Vec<(u32, u32)> = ran
                .iter()
                .filter(|(evaluate, _)| !own.contains(evaluate))
                .map(|(&evaluate, &n)| (n, evaluate))
                .collect();
            by_weight.sort_by(|a, b| b.cmp(a));
            let mut load = [0u32; SHARDS];
            let mut dealt = std::collections::BTreeSet::new();
            for (n, evaluate) in by_weight {
                let lightest = (0..SHARDS).min_by_key(|&i| load[i]).unwrap();
                load[lightest] += n;
                if lightest == shard {
                    dealt.insert(evaluate);
                }
            }
            dealt
        }
        Run::HudTimer => sim_script::natives::hud_timer::SPECS.iter().map(|s| s.evaluate).collect(),
        Run::EvaluatorMethods => own.clone(),
    };
    for c in cases.iter().filter(|c| mine.contains(&c.evaluate)) {
        let (index, node) = calls[&c.evaluate];
        let f = &catalog.functions()[usize::from(index)];
        let ret = HsType(f.return_type());
        let arguments: Vec<Cell> = c.arguments.iter().map(|&a| Cell(a)).collect();
        let what = format!("{:#x} {:?} on {:?}", c.evaluate, c.arguments, c.game);
        set_game(&mut lifted, c.game);
        set_game(&mut rust, c.game);
        for o in [&mut lifted, &mut rust] {
            let mut m = Shim::new(&mut o.ram);
            for (at, bytes) in &c.pokes {
                m.write(*at, bytes).unwrap();
            }
        }

        let pending = PendingCall {
            index,
            evaluate: c.evaluate,
            expr: node,
            thread: (thread & 0xffff) as u16,
            salt: (thread >> 16) as u16,
            return_type: ret,
            node_type: ret,
            parameters: f.parameters().to_vec(),
            arguments: arguments.clone(),
        };
        let guest = {
            let mut m = Shim::new(&mut lifted.ram);
            hs_guest::provision(&mut m, &pending, 0, 0, &[]).unwrap()
        };
        let prediction = prediction_cases::is_prediction(c.evaluate);
        let expected_call = if prediction {
            prediction_cases::capture(&mut lifted, guest.target, &guest.args)
        } else {
            lifted.call_with(guest.target, &guest.args);
            None
        };
        let Answer::AtNodeType(want) = hs_guest::answer(&Shim::new(&mut lifted.ram), &pending).unwrap() else {
            panic!("{what}: the lifted evaluator left a frame");
        };

        let call = EngineCall {
            index,
            name: None,
            evaluate: c.evaluate,
            return_type: ret,
            parameters: f.parameters(),
            arguments: &arguments,
            thread: 0,
        };
        // A body that asks for the object delete stops; the driver
        // (`engine::hs_runtime::finish`) runs `0xb8540` and the body again.
        let mut outcome = run_rust_builtin(&mut Shim::new(&mut rust.ram), &call);
        let got = loop {
            match outcome.expect("a body") {
                // These cinematic bodies must finish in Rust even when the
                // queue is full or no screen effect is active.
                actual if matches!(c.evaluate, 0x002a_9870 | 0x002a_98c0 | 0x002a_b210 | 0x002a_b4e0) => {
                    break actual.done().unwrap_or_else(|e| panic!("{what}: {e:?}"));
                }
                actual if prediction => {
                    let request = match actual {
                        Outcome::Sound(request) => Some(request),
                        Outcome::Done(Ok(Cell::ZERO)) => None,
                        _ => panic!("{what}: unexpected prediction outcome"),
                    };
                    assert_eq!(request, expected_call, "{what}: prediction call");
                    break Cell::ZERO;
                }
                // Compare the allegiance body and its register arguments
                // by running only the requested leaf on the Rust side.
                Outcome::Sound(request) if c.evaluate == 0x002a_54f0 => {
                    assert_eq!(request.entry, 0x0027_42f0);
                    assert_eq!(request.then, sim_script::natives::sound::SoundThen::Void);
                    rust.call_with_registers(request.entry, &request.stack, request.eax, request.ecx.unwrap());
                    break Cell::ZERO;
                }
                Outcome::Delete(object) => {
                    rust.call_with(DELETE, &[object]);
                    outcome = resume_rust_builtin_after_delete(&mut Shim::new(&mut rust.ram), &call, object);
                }
                // The custom animation (`engine::hs_runtime::animation`) is an
                // async kernel over guest calls the harness cannot drive: the
                // lifted evaluator answers it on the Rust side's world, so the
                // body up to the request is what is compared; the kernel itself
                // is not run here.
                // A sound system call (`engine::hs_runtime::sound`) runs guest
                // calls too: only the cases that make none are run here (the
                // predict, the none-tag loops), the rest stay in
                // `SOUND_CALLS`, whose entries the sound tests cover.
                Outcome::Animate(_) | Outcome::Sound(_) | Outcome::Device(_) => {
                    let guest = {
                        let mut m = Shim::new(&mut rust.ram);
                        hs_guest::provision(&mut m, &pending, 0, 0, &[]).unwrap()
                    };
                    rust.call_with(guest.target, &guest.args);
                    let Answer::AtNodeType(value) = hs_guest::answer(&Shim::new(&mut rust.ram), &pending).unwrap() else {
                        panic!("{what}: the lifted evaluator left a frame");
                    };
                    break value;
                }
                done => break done.done().unwrap_or_else(|e| panic!("{what}: {e:?}")),
            }
        };

        assert_eq!(got.0 & mask(ret), want.0 & mask(ret), "{what}: the value");
        let (x, y) = (world_bytes(&mut lifted), world_bytes(&mut rust));
        if let Some(at) = x.iter().zip(&y).position(|(p, q)| p != q) {
            panic!("{what}: the world differs at byte {at:#x} ({:#04x} lifted, {:#04x} Rust)", x[at], y[at]);
        }
    }
    for (evaluate, name) in rust_evaluators() {
        println!("{name}: {} cases ({run:?}, {SHARDS} shards)", ran.get(&evaluate).copied().unwrap_or(0));
        assert!(
            ran.contains_key(&evaluate) || SOUND_CALLS.contains(&evaluate) || CAMPAIGN_UNCASED.contains(&evaluate)
                || CALL_ONLY.contains(&evaluate) || CINEMATIC_CALL_ONLY.contains(&evaluate)
                || HAND_CALL_ONLY.contains(&evaluate) || NATIVE_HAND_CALLS.contains(&evaluate)
                || STORE_UNCASED.contains(&evaluate)
                || sim_script::natives::guest_calls::SPECS.iter().any(|s| s.evaluate == evaluate)
                || sim_script::natives::cs_commands::SPECS.iter().any(|s| s.evaluate == evaluate),
            "{name} has no case"
        );
    }
}

/// The sound builtins that call into the sound system, or set a class row:
/// the harness has no sound manager or class rows to answer them, so no case
/// runs them (`sim_script::natives::tests` checks each call, and
/// `tick_phases::sound_classes` the class targets against `0x221980`).
const SOUND_CALLS: [u32; 18] = [
    0x002a_9db0, 0x002a_9e00, 0x002a_9e60, 0x002a_9ed0, 0x002a_9f30, 0x002a_9f70, 0x002a_9fe0, 0x002a_a020,
    0x002a_a060, 0x002a_a0b0, 0x002a_a0f0, 0x002a_a140, 0x002a_a180, 0x002a_a3a0, 0x002a_a3f0, 0x002a_a1c0,
    0x002a_a2c0, 0x002a_a330,
];

/// The `sim_script::natives::calls` bodies: each is one guest call (object
/// creation, the cache predictions, the field of view, the emotion and the
/// scenery start), which this harness's world cannot answer;
/// `sim_script::natives::tests::calls` checks each call's registers and stack
/// against the disassembly.
const CALL_ONLY: [u32; 25] = [
    0x002a_12f0, 0x002a_26c0, 0x002a_2400, 0x002a_c4b0, 0x002a_c500, 0x002a_8c20, 0x002a_3c30, 0x002a_3070,
    0x002a_1170, 0x002a_1340, 0x002a_1390, 0x002a_13e0, 0x002a_1430, 0x002a_1480, 0x002a_14d0, 0x002a_1520,
    0x002a_1570, 0x002a_1590, 0x002a_3110,
    0x002a_23c0, 0x002a_2470, 0x002a_28c0, 0x002a_2910, 0x002a_2970, 0x002a_c550,
];

/// The `sim_script::natives::hand_calls` bodies: each branches on its cells,
/// stores in an object or the sound globals, or hands the leaf a local, and
/// then makes one guest call this harness's world cannot answer;
/// `sim_script::natives::tests::hand_calls` checks each branch and call
/// against the disassembly.
const HAND_CALL_ONLY: [u32; 27] = [
    0x002a_2530, 0x002a_3b70, 0x002a_4570, 0x002a_8e30, 0x002a_ae20,
    0x002a_1120, 0x002a_1cc0, 0x002a_1f40, 0x002a_2870, 0x002a_3320, 0x002a_3390, 0x002a_3450, 0x002a_3740,
    0x002a_3f60, 0x002a_5080, 0x002a_54a0, 0x002a_5cf0, 0x002a_5f10, 0x002a_5f60, 0x002a_63e0, 0x002a_6440,
    0x002a_64a0, 0x002a_6530, 0x002a_65a0, 0x002a_a520, 0x002a_b8c0, 0x002a_c2f0,
];

/// The rider list and cinematic shadow use typed host functions. Their
/// original-image differentials live in
/// `crates/engine/engine/src/hs_runtime/host/hand_calls/tests.rs`.
const NATIVE_HAND_CALLS: [u32; 2] = [0x002a_4230, 0x002a_2f80];

/// The stores and the one query `sim_script::natives::{camera, world}` gained
/// for the Halo 1 campaign (the near clip, the help flash, the spawn
/// suppression byte, the breakable surfaces, `game_safe_to_speak`): the
/// harness world seeds none of the fields they write (the help flash, `0x4ed280`,
/// the camera settings) or the player-control byte `game_safe_to_speak`
/// reads; `sim_script::natives::tests` checks each against the disassembly.
const STORE_UNCASED: [u32; 7] = [
    0x002a_b3b0, 0x002a_a700, 0x002a_a770, 0x002a_9910, 0x002a_2c70, 0x002a_2cb0, 0x002a_9bd0,
];

/// The remaining guest calls checked by `sim_script::natives::tests::cinematic_calls`.
const CINEMATIC_CALL_ONLY: [u32; 12] = [
    0x002a_8a00, 0x002a_8a50, 0x002a_8aa0, 0x002a_8af0, 0x002a_8b40, 0x002a_8c70, 0x002a_8cc0, 0x002a_9640,
    0x002a_9960, 0x002a_99b0, 0x002a_99d0, 0x002a_b620,
];

/// Run both title evaluators and the screen effects against the original
/// image. Seed the destination bytes afresh so skipped writes are visible.
fn cinematic_cases(game: (u32, u16, u8, u16), cases: &mut Vec<Case>) {
    let mut add = |evaluate, arguments: &[u32], pokes| {
        cases.push(Case { evaluate, arguments: arguments.to_vec(), game, pokes });
    };
    // Empty, two holes, only the last slot free, and full. The half-tick
    // cases round in opposite directions before negation.
    for slots in [[u16::MAX; 4], [1, 0xffff, 3, 0xffff], [1, 2, 3, 0xffff], [1, 2, 3, 4]] {
        let queue = || {
            let mut pokes = vec![
                word(0x0051_0c50, CINEMATIC_BLOCK),
                word(0x0051_0c54, TIME),
                (TIME + 2, 30i16.to_le_bytes().to_vec()),
            ];
            for (i, title) in slots.into_iter().enumerate() {
                pokes.push(word(CINEMATIC_BLOCK + 8 + 4 * i as u32, 0x1234_0000 | u32::from(title)));
            }
            pokes
        };
        add(0x002a_9870, &[0xabcd_0007], queue());
        for delay in [0.25f32, 0.75, -0.5, 4000.0, f32::NAN] {
            add(0x002a_98c0, &[0xabcd_8001, delay.to_bits()], queue());
        }
    }

    for settings in [0, SETTINGS_BLOCK] {
        let screen = || vec![word(0x0050_93e0, settings), (SETTINGS_BLOCK, vec![0x5a; 0x200])];
        for (focus, near, far) in [
            (2.0, 1.0, 3.0),
            (-2.0, -1.0, 0.0),
            (-0.0, -0.0, -1.0),
            (f32::NAN, f32::NAN, -1.0),
        ] {
            let mut pokes = screen();
            // Adding one to the unrounded clock changes the stored end.
            pokes.push((0x0048_58a0, 16_777_217.0f64.to_le_bytes().to_vec()));
            let args = [focus, 0.25, 0.75, near, 1.0, 0.5, far].map(f32::to_bits);
            add(0x002a_b210, &args, pokes);
        }
        for (bitmap, kind, count) in [
            (u32::MAX, 2u16, 1),
            (0xabcd_0003, 1, 1),
            (0xabcd_0003, 2, 0),
            (0xabcd_0003, 2, u32::MAX),
            (0xabcd_0003, 2, 1),
        ] {
            let mut pokes = screen();
            pokes.extend([
                word(0x004e_3b44, TAG_INSTANCE),
                word(TAG_INSTANCE + 0x38, DEFINITION),
                (DEFINITION, kind.to_le_bytes().to_vec()),
                word(DEFINITION + 0x44, count),
            ]);
            add(0x002a_b4e0, &[bitmap], pokes);
        }
    }
}

/// The `sim_script::natives::campaign` bodies that have no case yet: the
/// training bits, the look tests, the flocks, the relative animations and
/// the seat test read blocks this harness's world does not seed. The engine's
/// `hs_runtime::host::campaign` tests run them over guest memory against the
/// disassembly; a case here replaces that once the world seeds the blocks.
const CAMPAIGN_UNCASED: [u32; 9] = [
    0x002a_3600, 0x002a_3670, 0x002a_3db0, 0x002a_6200, 0x002a_6270, 0x002a_9400, 0x002a_9430, 0x002a_a890,
    0x002a_a8d0,
];

/// The cases of the `sim_script::natives` bodies: each evaluator over the
/// argument values that reach each branch, in the order the stateful ones
/// (the save level, the flashlight byte, the action block) need to be run.
fn ported_cases(w: &World, game: (u32, u16, u8, u16), cases: &mut Vec<Case>) {
    let objects = [w.objects[0], w.objects[1], w.objects[2], u32::MAX, w.objects[0] ^ 0x0001_0000];
    let mut add = |evaluate: u32, arguments: &[u32], pokes: Vec<(u32, Vec<u8>)>, game| {
        cases.push(Case { evaluate, arguments: arguments.to_vec(), game, pokes })
    };
    let none = || Vec::new();

    // Game state.
    for (mode, difficulty, cooperative, bsp) in [(1, 0, 0, 0), (1, 3, 1, 3), (2, 3, 1, 1), (1, 0xfffe, 1, 4), (0, 1, 0, 2)] {
        for evaluate in [0x002a_8d70, 0x002a_8d30] {
            add(evaluate, &[], none(), (mode, difficulty, cooperative, bsp));
        }
    }
    for playtest in [0u8, 1, 7] {
        add(0x002a_9a70, &[], vec![(GAME + 0x130, vec![playtest])], game);
    }
    add(0x002a_9a10, &[], none(), game);
    // The flashlight byte, against the gate byte set and clear.
    for (gate, argument) in [(1u8, 1u32), (1, 1), (1, 0), (1, 0), (0, 1), (0, 0x102), (0, 2)] {
        add(0x002a_9aa0, &[argument], vec![(GAME + 0x1120, vec![gate])], game);
    }
    // The save levels in an order that takes and refuses each.
    for evaluate in [
        0x002a_9c30, 0x002a_9d10, 0x002a_9c30, 0x002a_9c90, 0x002a_9c30, 0x002a_9cd0, 0x002a_9c90, 0x002a_c3a0,
        0x002a_9d10, 0x002a_9c70, 0x002a_9d10, 0x002a_9c90, 0x002a_9cd0, 0x002a_c3a0, 0x002a_9c70,
    ] {
        add(evaluate, &[], none(), game);
    }
    for saving in [0u8, 2] {
        add(0x002a_9d10, &[], vec![(0x0054_7f70, vec![saving])], game);
    }
    for reverted in [123u32, 122] {
        add(0x002a_9d40, &[], vec![word(0x004e_6090, reverted)], game);
    }
    add(0x002a_b810, &[0], none(), game);
    for n in [1i32, -1, 5, 4, 2, i32::MIN, 100] {
        add(0x002a_b810, &[n as u32], none(), game);
    }
    add(0x002a_b7a0, &[], none(), game);

    // BSP switch requests outside a campaign skip the player notice.
    // Exercise out-of-range, no-op, cancellation and new target paths.
    for (target, pending) in [(0xffff, 0), (5, 0), (1, 0), (1, 1), (2, 0)] {
        add(0x002a_9580, &[target], vec![word(SCENARIO + 0x210, 3), (0x0054_7f73, vec![pending])], (2, 2, 0, 1));
    }
    for teams in [[u32::MAX, 2], [0, 0xffff], [0, 2], [2, 0]] {
        add(0x002a_54f0, &teams, none(), game);
    }
    for unit in [u32::MAX, 0xe001_0001, 0xe000_0001] {
        add(0x002a_2e00, &[unit], none(), game);
    }
    for list in [w.lists[0], w.lists[1], u32::MAX] {
        add(0x002a_20c0, &[list], none(), game);
        add(0x002a_2100, &[list], vec![(BODIES + 0x10a, vec![0xff])], game);
    }
    for object in [w.objects[0], w.objects[2], u32::MAX] {
        for on in [1, 0x101, 0x100, 0] {
            add(0x002a_1610, &[object, on], none(), game);
        }
    }

    // Objects and devices.
    for object in objects {
        add(0x002a_1bd0, &[object], none(), game);
        add(0x002a_2660, &[object], none(), game);
        add(0x002a_1e20, &[object], none(), game);
        for on in [0u32, 1, 0x100, 0x101] {
            add(0x002a_1850, &[object, on], none(), game);
            add(0x002a_1f90, &[object, on], none(), game);
        }
        for fraction in [0.5f32, 0.0, 1.0, -2.0, 7.5, f32::NAN, f32::INFINITY, -0.0] {
            add(0x002a_2580, &[object, fraction.to_bits()], none(), game);
        }
    }
    for group in [0u32, 1, 2, 0x1234_0001, u32::MAX] {
        add(0x002a_4910, &[group], none(), game);
    }
    // Flag setters (object, unit, checked unit, checked device), the unit
    // reads and the shield stun.
    let flag_setters = [
        0x002a_2140, 0x002a_21e0, 0x002a_2230, 0x002a_1920, 0x002a_19a0, 0x002a_1b50, 0x002a_3890, 0x002a_3970,
        0x002a_39c0, 0x002a_3a80, 0x002a_3e10, 0x002a_46b0, 0x002a_4a20,
    ];
    for object in objects {
        for on in [1u32, 0, 0x100, 0x101] {
            for evaluate in flag_setters {
                add(evaluate, &[object, on], none(), game);
            }
        }
        for evaluate in [0x002a_3910, 0x002a_4270, 0x002a_42c0, 0x002a_4780, 0x002a_5cb0] {
            add(evaluate, &[object], none(), game);
        }
        for seconds in [0.5f32, 0.0, -1.0, 2.0, 1.0e9, f32::NAN, 0.05, 0.049, 2000.0] {
            add(0x002a_2610, &[object, seconds.to_bits()], none(), game);
        }
        for definition in [0x8000_0000u32, 0x8000_0001, 0x8000_0002, u32::MAX, 0x8000_0007] {
            add(0x002a_4380, &[object, definition], none(), game);
            add(0x002a_43e0, &[object, definition], none(), game);
        }
    }

    // Players: the control bytes, the action block and the HUD flags.
    for on in [0u32, 1, 0x100, 0xff] {
        for evaluate in [0x002a_8ee0, 0x002a_8f30, 0x002a_8fc0, 0x002a_a7a0, 0x002a_a840] {
            add(evaluate, &[on], none(), game);
        }
    }
    let held = [
        0u32, u32::MAX, 1 << 4, 1 << 5, 1 << 6, 1 << 2, 1 << 3, 1 << 0x14, 1 << 0x17, 1 << 0x18, 0x0100_0000, 1 << 0,
        1 << 1, 1 << 7, 1 << 8, 1 << 9, 1 << 10, 1 << 11, 1 << 12, 1 << 13, 1 << 0x12, 1 << 0x13,
    ];
    for held in held {
        for evaluate in [
            0x002a_9070, 0x002a_90a0, 0x002a_90d0, 0x002a_9190, 0x002a_9200, 0x002a_9240, 0x002a_9470, 0x002a_94b0,
            0x002a_94f0, 0x002a_9520, 0x002a_9550, 0x002a_9020, 0x002a_9040, 0x002a_9100, 0x002a_9130, 0x002a_9160,
            0x002a_9280, 0x002a_92b0, 0x002a_92e0, 0x002a_9310, 0x002a_93a0, 0x002a_93d0, 0x002a_91c0, 0x002a_8e90,
        ] {
            add(evaluate, &[], vec![word(ACTION_BLOCK + 4, held), word(ACTION_BLOCK + 0xc, held >> 3)], game);
        }
    }
    // 0x11b930 checks the channel before accepting the custom state ID.
    add(0x002a_37a0, &[u32::MAX], vec![], game);
    let channel = BODIES + 0x300;
    for (graph, slot, animation, state) in [
        (1, 2u16, 3, 0x0e00_00c2),
        (1, 2, 3, 0),
        (u32::MAX, 2, 3, 0x0e00_00c2),
        (1, u16::MAX, 3, 0x0e00_00c2),
        (1, 2, u32::MAX, 0x0e00_00c2),
    ] {
        let patch = vec![
            (BODIES + 0x12a, 0x300u16.to_le_bytes().to_vec()),
            word(channel, graph),
            (channel + 6, slot.to_le_bytes().to_vec()),
            word(channel + 0x68, animation),
            word(channel + 0x7c, state),
        ];
        add(0x002a_37a0, &[w.objects[0]], patch, game);
    }
    for seat in [0u16, 2, 0xffff] {
        for unit in [w.objects[0], w.objects[1], u32::MAX] {
            add(0x002a_3ce0, &[unit], vec![(BODIES + 0x1fc, seat.to_le_bytes().to_vec())], game);
        }
    }
    // unit_set_seat: the mode word goes at `+0x2c` past the signed offset the
    // body's `+0x33e` short holds, for a live, a stale and a none handle.
    for offset in [0x100u16, 0, 0xfff0] {
        for unit in [w.objects[0], w.objects[0] ^ 0x0001_0000, u32::MAX] {
            add(0x002a_41a0, &[unit, 0x1234_5678], vec![(BODIES + 0x33e, offset.to_le_bytes().to_vec())], game);
        }
    }

    // Players whose unit holds 1.0 in either float; the scene, flashlight and
    // event bytes.
    for (a, b) in [(0.5f32, 0.5f32), (1.0, 0.5), (0.5, 1.0), (f32::NAN, 1.0)] {
        for evaluate in [0x002a_8f80, 0x002a_8fa0] {
            let pokes = vec![
                word(BODIES + 0x264, a.to_bits()),
                word(BODIES + 0x2b0, b.to_bits()),
                word(BODIES + 2 * BODY_SIZE + 0x264, b.to_bits()),
                word(BODIES + 2 * BODY_SIZE + 0x2b0, a.to_bits()),
            ];
            add(evaluate, &[], pokes, game);
        }
    }
    for evaluate in [0x002a_2060, 0x002a_2080] {
        add(evaluate, &[], none(), game);
    }
    for on in [0u32, 1, 0x100, 0x101, 0xff] {
        for evaluate in [0x002a_37f0, 0x002a_3840, 0x002a_4660, 0x002a_2ea0] {
            add(evaluate, &[on], none(), game);
        }
    }

    // The camera, the cinematic block, sound and AI.
    for unit in [u32::MAX, w.objects[0], 0] {
        add(0x002a_8b80, &[unit], vec![(CLOCK_BLOCK, vec![0x55; 0x40])], game);
    }
    for seconds in [0.0f32, 0.5, 2.0] {
        add(0x002a_a590, &[0.25f32.to_bits(), seconds.to_bits()],
            vec![word(HUD_STATE_BLOCK + 0x1d8, 1.0f32.to_bits())], game);
    }
    for (clock, seconds) in [(45i32, 1.0f32 / 30.0), (1, 0.25), (3, 0.25), (70_000, 0.25), (-5, 0.25), (0, 0.0), (1, 1e10)] {
        add(0x002a_8bd0, &[], vec![word(CLOCK_BLOCK + 0x14, clock as u32), word(TIME + 4, seconds.to_bits())], game);
    }
    for object in objects {
        add(0x002a_8dc0, &[object], none(), game);
    }
    for evaluate in [0x002a_8e70, 0x002a_2f50, 0x002a_9780, 0x002a_97a0, 0x002a_c3e0, 0x002a_c9f0] {
        add(evaluate, &[], vec![(0x004b_9970, vec![0x55; 0x30]), (0x0050_93fc, vec![1])], game);
    }
    // The sound builtins that call nothing: the predict, the none-tag loops.
    add(0x002a_9d70, &[7], none(), game);
    add(0x002a_a1c0, &[u32::MAX, 1.0f32.to_bits()], none(), game);
    add(0x002a_a240, &[u32::MAX, 1], none(), game);
    for settings in [SETTINGS_BLOCK, 0] {
        for distance in [1.5f32, 0.0, -3.0] {
            add(0x002a_b400, &[distance.to_bits()], vec![word(0x0050_93e0, settings)], game);
        }
    }
    for on in [0u32, 1, 0x100] {
        for evaluate in [0x002a_c620, 0x002a_9810, 0x002a_4dc0] {
            add(evaluate, &[on], none(), game);
        }
    }

    // The shield effect (`0x10ad90`): the amount and seconds over both zero
    // branches, the cap, a negative and an out-of-range tick count, NaNs,
    // and a stored start the step is measured from. The flags byte `+0x10b`
    // starts clear, or with every other bit set so only the active bit shows.
    let nan = f32::NAN;
    let effect_pairs = [
        (0.0f32, 0.0f32),
        (-0.0, 0.0),
        (0.0, -0.0),
        (0.5, 2.0),
        (0.5, 10.0),
        (1.0, 0.0),
        (0.0, 1.0),
        (3.0, -1.0),
        (nan, 0.0),
        (0.5, nan),
        (0.7, 1e10),
        (0.7, 127.0 / 30.0),
        (0.7, 4.3),
    ];
    for object in [w.objects[0], w.objects[1], u32::MAX, w.objects[0] ^ 0x0001_0000] {
        for (amount, seconds) in effect_pairs {
            for (start, flags) in [(0.0f32, 0u8), (0.25, 0xf7)] {
                let pokes = vec![word(BODIES + 0xf4, start.to_bits()), (BODIES + 0x10b, vec![flags])];
                add(0x002a_1b00, &[object, amount.to_bits(), seconds.to_bits()], pokes, game);
            }
        }
    }
    // Eye tracking: both bones present, either or both `0xff`, the flags
    // word otherwise clear or full. The evaluator has no none test.
    for unit in [w.objects[0], w.objects[0] ^ 0x0001_0000, w.objects[2]] {
        let base = if unit & 0xffff == w.objects[2] & 0xffff { 2 * BODY_SIZE } else { 0 };
        for bones in [[0u8, 0], [0xff, 0], [0, 0xff], [0xff, 0xff], [3, 4]] {
            for flags in [0u32, 0xffff_ffff] {
                for on in [0u32, 1, 0x100, 0x1ff] {
                    let pokes = vec![
                        (BODIES + base + 0x1f6, bones.to_vec()),
                        word(BODIES + base + 0x134, flags),
                    ];
                    add(0x002a_3ca0, &[unit, on], pokes, game);
                }
            }
        }
    }
    // The biped kill count of a vehicle: a seeded count, the default and none.
    for object in [w.objects[0], w.objects[1], w.objects[2], u32::MAX, w.objects[0] ^ 0x0001_0000] {
        let pokes = vec![
            word(BODIES + 0x3ac, 9),
            word(BODIES + 2 * BODY_SIZE + 0x3ac, 0xffff_fff0),
        ];
        add(0x002a_a4c0, &[object], pokes, game);
    }
    // `ai_scripting_is_attacking` answers false for any reference.
    for ai in w.ai {
        add(0x002a_58a0, &[ai], none(), game);
    }

    // The function variable clears (`0x0010aca0`, `0x0010ace0`) over the
    // populated table: the lifted original frees the slots in the guest, the
    // typed side through the host's table, and the table bytes are
    // compared after. Every case puts the whole table back first (the
    // handles and names a clear leaves alone), so one clear does not change
    // the next. The clear of a variable has a second slot of the first
    // object's name 30 (slot 5, free in the seed), so freeing every match
    // shows, and tries the foreign owner of slot 6, names that match nowhere,
    // zero and none. The clear of all goes over bodies that own variables
    // (bit 1 of `+0xc1`, with the other bits set or clear) and bodies that
    // do not.
    let table = |second: bool| {
        let mut pokes = Vec::new();
        for (i, slot) in variable_slots(w.objects).into_iter().enumerate() {
            pokes.push(word(FUNCTION_BLOCK + i as u32 * 0x14, slot.1));
            pokes.push(word(FUNCTION_BLOCK + 0x280 + i as u32 * 4, slot.0));
        }
        if second {
            pokes.extend([word(FUNCTION_BLOCK + 5 * 0x14, 30), word(FUNCTION_BLOCK + 0x280 + 5 * 4, w.objects[0])]);
        }
        pokes
    };
    let owners = [w.objects[0], w.objects[1], w.objects[2], u32::MAX, w.objects[0] ^ 0x0001_0000, 0xdead_0006];
    for object in owners {
        for name in [30u32, 2, 1, 0x99, 0x55, 0x56, 0, u32::MAX, 7] {
            add(0x002a_1770, &[object, name], table(true), game);
        }
    }
    add(0x002a_1770, &[u32::MAX, 0], table(false), game);
    for object in [w.objects[0], w.objects[1], w.objects[2], u32::MAX, w.objects[0] ^ 0x0001_0000] {
        for flags in [0x02u8, 0x00, 0xfd, 0xff] {
            let mut pokes = table(false);
            if object != u32::MAX {
                pokes.push((BODIES + (object & 0xffff) * BODY_SIZE + 0xc1, vec![flags]));
            }
            add(0x002a_17c0, &[object], pokes, game);
        }
    }
    add(0x002a_17c0, &[u32::MAX], table(false), game);

    // The model targets (`0x000d88f0`), with the model given three targets
    // (markers 0x1234, 0x1234, 0x77) and no render model, so each target a
    // name picks is gone. The root always counts; its first child counts
    // only with bit 26 of its flags, which the linked cases set. The child
    // link is put back by the last case, whose pokes the world keeps.
    let targets = WORLD + 0xfa40;
    let model = [
        word(MODEL + 0x4, u32::MAX),
        word(MODEL + 0x68, 3),
        word(MODEL + 0x6c, targets),
        word(targets, 0x1234),
        word(targets + 0x1c, 0x1234),
        word(targets + 0x38, 0x77),
    ];
    for linked in [true, false] {
        let (child, flags) = if linked { (w.objects[1], 1 << 26) } else { (u32::MAX, 0) };
        for evaluate in [0x002a_1ee0, 0x002a_1e80] {
            for name in [0x1234u32, 0x77, 0x99, 0, u32::MAX] {
                for object in [w.objects[0], w.objects[1], u32::MAX, w.objects[0] ^ 0x0001_0000] {
                    let mut pokes = model.to_vec();
                    pokes.extend([word(BODIES + 0x10, child), word(BODIES + BODY_SIZE + 4, flags)]);
                    // A failed lookup still reads the first child of body zero.
                    if !w.objects.contains(&object) {
                        pokes.push(word(0x10, u32::MAX));
                    }
                    add(evaluate, &[object, name], pokes, game);
                }
            }
        }
    }

    // The cinematic entry and exit: the projectile sweep skipped (state 4)
    // and run over a world with no projectile, the camera settings present
    // and absent.
    for state in [4u8, 0] {
        add(0x002a_9740, &[], vec![(GAME + 0xc, vec![state])], game);
    }
    for settings in [SETTINGS_BLOCK, 0] {
        add(0x002a_9760, &[], vec![word(0x0050_93e0, settings)], game);
    }

    // The command script flags, with a script current and none.
    for current in [1u32, u32::MAX] {
        let pokes = || vec![word(0x0050_2410, current), word(0x0050_240c, current)];
        for on in [0u32, 1, 0x100] {
            for evaluate in [
                0x002a_7e80, 0x002a_83b0, 0x002a_84c0, 0x002a_8520, 0x002a_8580, 0x002a_86b0, 0x002a_8710, 0x002a_8770,
                0x002a_87d0, 0x002a_8910, 0x002a_8640,
            ] {
                add(evaluate, &[on], pokes(), game);
            }
            for sharpness in [1.5f32, 0.0] {
                add(0x002a_8410, &[on, sharpness.to_bits()], pokes(), game);
            }
        }
        for status in [0u32, 2, 4, 5, 0xffff, 0x8000] {
            add(0x002a_88a0, &[status], pokes(), game);
            add(0x002a_85e0, &[status], pokes(), game);
        }
        add(0x002a_7240, &[], pokes(), game);
        // cs_crouch2 and cs_set_style store fields of the current record;
        // cs_go_by2 stores its atom (the park is the VM's, as for cs_die).
        for on in [0u32, 1, 0x100] {
            for seconds in [2.0f32, 0.0, -1.0, 1.0e-4, 1.0e-3, f32::NAN, 0.5, f32::INFINITY] {
                add(0x002a_7ee0, &[on, seconds.to_bits()], pokes(), game);
            }
        }
        for style in [0x1234_5678u32, u32::MAX, 0] {
            add(0x002a_8830, &[style], pokes(), game);
        }
        for real in [0.0f32, 2.5, f32::NAN] {
            add(0x002a_7040, &[0x0007_0003, 0x0008_0004, real.to_bits()], pokes(), game);
        }
        // cs_die writes its kind and short in the current command record.
        // The VM's separate thread park is checked in tests::cs_commands.
        for variant in [0xbeef_ffff, 2] {
            add(0x002a_7d70, &[variant], pokes(), game);
        }
        // Other commands that only store fields (`natives::cs_commands`): the
        // look flag and target, the shoot byte, the vehicle speed. The ones
        // that park their thread or call the AI entries are checked against
        // their disassembly in `sim_script::natives::tests::cs_commands`.
        for on in [0u32, 1, 0x100] {
            add(0x002a_72a0, &[on, 0x0007_0003], pokes(), game);
            add(0x002a_7350, &[on, 0xe000_0001], pokes(), game);
            add(0x002a_76f0, &[on], pokes(), game);
        }
        for speed in [2.0f32, 0.0, -1.0, f32::NAN, 1e-30] {
            add(0x002a_77d0, &[speed.to_bits()], pokes(), game);
        }
    }

    // The effects, the fade, the physics and render globals.
    for shown in [0u32, 1, 0x101] {
        add(0x002a_97c0, &[shown], none(), game);
    }
    for count in [60u32, 0, 0xffff, 1, 7] {
        add(0x002a_9690, &[1, 2, 3, count], none(), game);
    }
    add(0x002a_a7f0, &[0x1234], none(), game);
    for shown in [0u32, 1, 0x100, 0x101, 0xff] {
        add(0x002a_a5e0, &[shown], none(), game);
        add(0x002a_a640, &[shown], none(), game);
    }
    // HUD countdown. Seed each case separately since the evaluators
    // are dealt to different shards. The fixture's current tick is 123.
    for (minutes, seconds) in [(6, 0), (0xffff, 61), (0x1234, 0x5678)] {
        add(0x002a_aee0, &[minutes, seconds], none(), game);
        add(0x002a_af30, &[minutes, seconds], none(), game);
    }
    for corner in [0xffff, 3, 5] {
        add(0x002a_af90, &[0xfff8, 5, corner], none(), game);
    }
    for shown in [0, 1, 0x100, 0xff] {
        add(0x002a_b010, &[shown], none(), game);
    }
    for (duration, paused, shown) in [(900u16, 0, 1), (900, 1, 1), (60, 0, 0), (22, 0, 1), (0xffff, 1, 1)] {
        let clock = vec![
            word(HUD_TIMER, 100),
            (HUD_TIMER + 4, duration.to_le_bytes().to_vec()),
            (HUD_TIMER + 14, vec![paused, shown]),
            word(TIME + 4, (1.0f32 / 60.0).to_bits()),
        ];
        add(0x002a_b060, &[0], clock.clone(), game);
        add(0x002a_b060, &[1], clock.clone(), game);
        add(0x002a_b0a0, &[], clock, game);
    }
    for x in [0.25f32, 0.0, -3.0, f32::NAN] {
        add(0x002a_ac10, &[x.to_bits(), 1.0f32.to_bits(), (-x).to_bits()], none(), game);
    }
    for degrees in [90.0f32, 0.0, -2.5, f32::NAN] {
        add(0x002a_ac70, &[degrees.to_bits(), 1.0f32.to_bits(), degrees.to_bits()], none(), game);
    }
    add(0x002a_ace0, &[0x1111, 0x2222], none(), game);
    for seconds in [0.5f32, 0.0, -1.0, 1e10, f32::NAN, 0.049, 7.5 / 30.0] {
        add(0x002a_ad30, &[0x42, seconds.to_bits()], none(), game);
        add(0x002a_adb0, &[seconds.to_bits()], none(), game);
    }
    for on in [0u32, 1, 0x100] {
        for evaluate in [0x002a_c400, 0x002a_c700, 0x002a_c750] {
            add(evaluate, &[on], none(), game);
        }
    }
    for evaluate in [0x002a_ca10, 0x002a_ca30, 0x002a_c9d0] {
        add(evaluate, &[], none(), game);
    }
    for (mode, index) in [(1u32, 0u32), (1, 3), (1, 14), (1, 15), (1, u32::MAX), (1, 100), (2, 3)] {
        add(0x002a_c270, &[index], none(), (mode, 3, 0, 0));
    }
    for gravity in [1.0f32, 0.0, -2.0, f32::NAN, 1e30] {
        add(0x002a_2b30, &[gravity.to_bits()], none(), game);
    }
    add(0x002a_2b80, &[1.0f32.to_bits(), 2.0f32.to_bits(), 3.0f32.to_bits()], none(), game);
    for seconds in [0.0f32, 2.5, 5.0, 5.5, -1.0, f32::NAN, -0.0, 1e30] {
        add(0x002a_2be0, &[seconds.to_bits()], none(), game);
    }
    add(0x002a_2320, &[1.0f32.to_bits(), 2.0f32.to_bits(), 3.0f32.to_bits()], none(), game);
    // The kill-volume bits: none, a volume with no kill index, a bit in the
    // first and second word, and a negative index.
    add(0x002a_0d70, &[0xffff], none(), game);
    for (volume, kill) in [(0u32, 0xffffu16), (1, 5), (2, 40), (3, 0xfff9)] {
        add(0x002a_0d70, &[volume], vec![(VOLUME_BLOCK + volume * 0x44 + 0x40, kill.to_le_bytes().to_vec())], game);
    }
    // The cinematic screen effect: cleared, kept and reset, then stopped (which
    // clears the block `0x3fc` bytes on, over the blocks after it).
    for (reset, set) in [(1u32, 0u8), (0, 0), (0, 1), (1, 1)] {
        add(0x002a_b1a0, &[reset], vec![(SETTINGS_BLOCK + 0xad, vec![set])], game);
    }
    // The crossfade: the block's `+0x170`..`+0x17c` over several lengths, and
    // none.
    for seconds in [0.0f32, 1.5, -2.0, 1e10, f32::NAN, 0.1, f32::INFINITY] {
        add(0x002a_b270, &[seconds.to_bits()], none(), game);
    }
    add(0x002a_b270, &[1.0f32.to_bits()], vec![word(0x0050_93e0, 0)], game);
    for (flag, done) in [(0u32, 0u8), (1, 0), (1, 1)] {
        add(0x002a_b370, &[], vec![word(0x004b_5690, flag), (0x004b_569d, vec![done])], game);
    }
    // The look invert of the first controller slot in use: the first player
    // (profile 2), then each slot freed in turn, then none.
    let slot = |i: u32, handle: u32| word(CONTROL_BLOCK + 0xc + i * 4, handle);
    add(0x002a_b740, &[], none(), game);
    add(0x002a_b740, &[], vec![slot(1, u32::MAX)], game);
    add(0x002a_b740, &[], vec![slot(2, u32::MAX)], game);
    add(0x002a_b740, &[], vec![slot(0, w.players[0]), slot(3, u32::MAX)], game);
    add(0x002a_b740, &[], vec![slot(0, u32::MAX), slot(1, u32::MAX), slot(2, u32::MAX), slot(3, u32::MAX)], game);
    add(0x002a_b740, &[], vec![slot(3, w.players[2]), slot(0, w.players[2])], game);
    // The bink time: the seeded movie, other frame counts and rates, a
    // played count past the frames, and no movie.
    let bink = |offset: u32, value: u32| word(BINK_BLOCK + offset, value);
    add(0x002a_b910, &[], none(), game);
    for (frames, played) in [(1, 0), (0, 5), (7, 100), (300, 400), (0xffff_ffff, 3), (300, 100)] {
        add(0x002a_b910, &[], vec![bink(8, frames), bink(0xc, played)], game);
    }
    for (rate, seconds) in [(0, 30), (0xffff, 1), (1, 7), (2, 0xffff_ffff), (2, 30)] {
        add(0x002a_b910, &[], vec![bink(0x18, rate), bink(0x14, seconds)], game);
    }
    add(0x002a_b910, &[], vec![word(0x004e_9194, 0)], game);
    add(0x002a_b910, &[], vec![word(0x004e_9194, BINK_BLOCK)], game);
}
