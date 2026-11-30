//! Halo's Havok world builder `0x001c2d40`, its agent-group registrations
//! `0x001c3a40` and the world's listener builder `0x002784c0`, in Rust
//! (docs/rewrites/engine/world-teardown.md, "Physics rebuild `0x1c2690`" step 6 and
//! "The world builder"). The rebuild's step 6 makes the world, its
//! broadphase arrays, the agent table and the listeners; the constructors
//! stay guest calls ([`Callee`]) until the entity and world API lane
//! (HV11), and this frame is every word the builder itself reads and writes
//! around them.
//!
//! The builder, in retail's order (`h2 disasm 0x1c2d40 400`):
//!
//! | # | Retail | Here |
//! |---|---|---|
//! | 1 | the allocator `[0x480118]` `vt[+0x10](0x9c, 0x22)`: the agent table object; its size word, `0x2dfbf0`, five vtable words | [`Stage::Group`], [`Stage::GroupBuilt`] |
//! | 2 | `0x3111d0` over the world's config at `locals + 0x30` | [`Stage::GroupBuilt`] |
//! | 3 | the config's floats: the scene `[0x4e0348]`'s box (`+0x1ec..+0x200`) grown by the padding `[0x45dc90]`, the gravity and tolerance words, the two scaled words | [`Build::config`] |
//! | 4 | `vt[+0x10](0x260, 0x2a)`; `0x3101c0(config, 0x4f4c)`; the world `[0x51e9a4]` | [`Stage::WorldBlock`], [`Stage::WorldBuilt`] |
//! | 5 | the broadphase's four arrays (`+0x40` to 0x400 of 16 bytes, `+0x4c`, `+0x58`, `+0x64` to 0x800 of 4) grown when smaller: `0x2d9160` | [`Stage::Reserve`] |
//! | 6 | `0x30c170(world)`: its property list searched for key `0x2001`; found: `0x3123a0`; then `0x312530(0x2001, -1)` | [`Stage::Level`], [`Stage::Found`] |
//! | 7 | `vt[+0x10](0x14, 0x10)`; the listener builder `0x2784c0` (`edi` = world); `[0x51e9ac]` | [`Listener`] |
//! | 8 | `[0x47f06e]`: `0x30c1a0(record + 0x1c)`, `0x30cb70(1)`; else `0x30c500` | [`Stage::Flags`] |
//! | 9 | `0x2df950(-1, -1)`, then [`REGISTRATIONS`] through `0x2df990`, then `0x310900(table, 0)` | [`Stage::Registering`] |
//! | 10 | the table object's count `+6` down one: at zero `0x279740` decides between setting it to 1 and its `vt[0](1)` | [`Stage::Bound`] |
//! | 11 | `0x1c3a40` with `esi` = the world's `+0xc8`: the agent groups | [`Groups`] |
//! | 12 | `[0x47f06f]`: `0x2dadb0(world)`; `[0x47f07d]`: `0x3202bb(4)`, vtable `0x45a7a4` into `[0x51e9a8]`, `0x30cab0` | [`Stage::Debug`], [`Stage::Notifying`] |
//!
//! The table `0x1c3a40` registers is [`GROUP_OPS`]: the head `0x2e5e70`, 22
//! group functions of one argument and four `0x2e5a10` flag calls; every
//! one stays a guest call. The registration count is 47, which is what the
//! disassembly has (`0x2df990` is called 47 times).
//!
//! The frames are retail's own: [`frame_base`] and [`listener_base`] are
//! the locals' addresses the prologues (`and esp, -16`) give for an entry
//! `ESP`, so the pointers the builder hands the constructors (the config at
//! `locals + 0x30`, the shape info at `locals + 0x10`) equal retail's.
//!
//! `tests/sim_havok_differential.rs::havok_world_build_matches_lifted` runs
//! the lifted builder with every callee stubbed and logged beside this
//! machine.

use guest_layout::entry::GuestCall;
use guest_layout::memory::{GuestMemory, MemFault};

/// The builder's entry.
pub const ENTRY: u32 = 0x001c_2d40;
/// The agent groups' registration, `esi` = the world's `+0xc8`.
pub const GROUPS_ENTRY: u32 = 0x001c_3a40;
/// The listener builder, `edi` = the world, one stack argument (the object).
pub const LISTENER_ENTRY: u32 = 0x0027_84c0;

/// The general allocator object: `vt[+0x10](size, tag)`, `vt[+0x14](ptr, size, tag)`.
pub const ALLOCATOR: u32 = 0x0048_0118;
/// The scene record whose box (`+0x1ec..+0x200`) bounds the world.
const SCENE: u32 = 0x004e_0348;
/// The world, the listener object and the notifier objects.
pub const WORLD: u32 = 0x0051_e9a4;
pub const NOTIFIER: u32 = 0x0051_e9a8;
pub const LISTENER: u32 = 0x0051_e9ac;
/// The step record whose `+0x1c` is the world's step listener.
const RECORD: u32 = 0x0051_eca8;
/// The bytes the builder tests: the step listener, the debug hooks, the notifier.
const FLAG_STEP: u32 = 0x0047_f06e;
const FLAG_DEBUG: u32 = 0x0047_f06f;
const FLAG_NOTIFY: u32 = 0x0047_f07d;
/// The image's floats the config and the listener's boxes copy.
const PADDING: u32 = 0x0045_dc90;
const TOLERANCE: u32 = 0x0044_ae8c;
const ONE: u32 = 0x0045_dbc0;
const LIMIT: u32 = 0x0047_f05c;
const SPEED: u32 = 0x0047_f074;
const SCALE: u32 = 0x0045_e1e4;
const SPAN: u32 = 0x0045_dbe8;
/// The listener's box floats: the first is the half-extent on the axes it
/// does not stretch, the second the other box corner's.
const HALF_A: u32 = 0x0045_e12c;
const HALF_B: u32 = 0x0045_e128;

/// The bytes the builder's locals take below the entry `ESP`, and what a
/// guest call must keep clear: the builder's frame, its listener builder's
/// frame and the call's own return address.
pub const FRAME: u32 = 0x200;

/// The builder's locals, as retail's prologue lays them out for an entry
/// `ESP` (`push ebp; and esp, -16; sub esp, 0xb4; push ebx, esi, edi`).
pub fn frame_base(entry_esp: u32) -> u32 {
    (entry_esp.wrapping_sub(4) & !15).wrapping_sub(0xb4 + 12)
}

/// The listener builder's locals (`push ebp; and esp, -16; sub esp, 0x48;
/// push ebx, esi`), entered from the builder's frame `base` with one stack
/// argument.
pub fn listener_base(base: u32) -> u32 {
    (base.wrapping_sub(12) & !15).wrapping_sub(0x48 + 8)
}

/// The agent table's registrations `0x2df990(a, b)`, in retail's order.
pub const REGISTRATIONS: [(u32, u32); 47] = [
    (4, 0xf),
    (4, 9),
    (4, 0xc),
    (4, 0xd),
    (4, 0xe),
    (0xf, 0xf),
    (0xf, 9),
    (0xa, 0xa),
    (0xa, 0xb),
    (0xa, 9),
    (0xa, 0xf),
    (0xa, 0xc),
    (0xa, 0xd),
    (0xa, 4),
    (0xa, 3),
    (0xa, 0xe),
    (0xb, 0xa),
    (0xb, 0xb),
    (0xb, 9),
    (0xb, 0xf),
    (0xb, 0xc),
    (0xb, 0xd),
    (0xb, 4),
    (0xb, 3),
    (0xb, 5),
    (0xb, 0xe),
    (0xb, 8),
    (0xb, 6),
    (0xb, 7),
    (0xe, 1),
    (8, 8),
    (8, 1),
    (7, 1),
    (2, 0xb),
    (2, 0xa),
    (2, 9),
    (2, 0xc),
    (2, 0xd),
    (2, 3),
    (2, 5),
    (2, 4),
    (2, 0xf),
    (2, 8),
    (2, 6),
    (2, 7),
    (2, 0xe),
    (0xd, 9),
];

/// What one registration of `0x1c3a40` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// `0x2e5e70(0x18, 1)`, `ecx` = the table.
    Head,
    /// A group function, one stack argument (the table), `ret`.
    Agent(u32),
    /// `0x2e5a10(byte)`, `ecx` = the table.
    Flag(u8),
}

/// `0x1c3a40`'s calls in retail's order.
pub const GROUP_OPS: [Op; 27] = [
    Op::Head,
    Op::Agent(0x002e_6190),
    Op::Agent(0x002e_6cd0),
    Op::Agent(0x002e_7d10),
    Op::Agent(0x002e_9030),
    Op::Flag(0),
    Op::Agent(0x002e_b540),
    Op::Flag(1),
    Op::Agent(0x002e_bbb0),
    Op::Flag(0),
    Op::Agent(0x002e_cbf0),
    Op::Flag(1),
    Op::Agent(0x002e_d700),
    Op::Agent(0x002e_d9b0),
    Op::Agent(0x002e_e240),
    Op::Agent(0x002e_ee90),
    Op::Agent(0x002e_f900),
    Op::Agent(0x002e_fe20),
    Op::Agent(0x002f_0e00),
    Op::Agent(0x002f_1ab0),
    Op::Agent(0x002f_2800),
    Op::Agent(0x002f_42b0),
    Op::Agent(0x002f_7a70),
    Op::Agent(0x002f_8900),
    Op::Agent(0x002f_96d0),
    Op::Agent(0x002f_aac0),
    Op::Agent(0x002f_b9d0),
];

/// Every guest function the builder calls, in the order [`CALLEES`]
/// declares them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Callee {
    /// The allocator's `vt[+0x10]` (thiscall, `(size, tag)`, `ret 8`, `eax` = the block).
    Alloc,
    /// The allocator's `vt[+0x14]` (thiscall, `(ptr, size, tag)`, `ret 0xc`).
    Free,
    /// An object's virtual destructor `[[o]]` (thiscall, `(1)`, `ret 4`).
    Destroy,
    /// `0x2dfbf0`: the agent table's constructor.
    GroupCtor,
    /// `0x3111d0`: the world config's constructor (`ecx` = the config).
    ConfigCtor,
    /// `0x3101c0`: the world constructor (thiscall, `(config, 0x4f4c)`, `ret 8`, `eax` = the world).
    WorldCtor,
    /// `0x2d9160`: an array's reserve (cdecl, `(array, capacity, element)`).
    Reserve,
    /// `0x30c170`: the world's property carrier (`eax`).
    Level,
    /// `0x3123a0`: a property's removal (thiscall, `(&out, key)`, `ret 8`).
    PropFind,
    /// `0x312530`: a property's set (thiscall, `(key, value)`, `ret 8`).
    PropSet,
    /// `0x30c1a0`: the step listener's attach (thiscall world, `(listener)`, `ret 4`).
    ListenerAttach,
    /// `0x30cb70`: the stepper's start (thiscall world, `(byte)`, `ret 4`).
    Stepper,
    /// `0x30c500`: the world's plain start (thiscall world).
    Plain,
    /// `0x30cab0`: the notifier's attach (thiscall world, `(object)`, `ret 4`).
    Notify,
    /// `0x2df950`: the agent table's reset (thiscall, `(-1, -1)`, `ret 8`).
    GroupFlags,
    /// `0x2df990`: one registration (thiscall, `(a, b)`, `ret 8`).
    Register,
    /// `0x310900`: the table's bind (thiscall world, `(table, byte)`, `ret 8`).
    Bind,
    /// `0x279740`: whether an object's last reference is kept (cdecl, `(object)`, `al`).
    Unref,
    /// `0x2dadb0`: the world's debug hook (cdecl, `(world)`).
    Debug,
    /// `0x2daf00`: the groups' debug hook (cdecl, `(table)`).
    GroupDebug,
    /// `0x3202bb`: `operator new` (cdecl, `(bytes)`).
    New,
    /// `0x2e5e70`: the groups' head (thiscall table, `(0x18, 1)`, `ret 8`).
    Head,
    /// `0x2e5a10`: a group flag (thiscall table, `(byte)`, `ret 4`).
    Flag,
    /// One of [`GROUP_OPS`]' group functions (cdecl, `(table)`).
    Agent,
    /// `0x30cb30`: the listener's attach (thiscall world, `(object + 8)`, `ret 4`).
    Attach,
    /// `0x312310`: the shape info's constructor (thiscall, `ecx` = `locals + 0x10`).
    ShapeCfg,
    /// `0x30b480`: a box shape's constructor (thiscall, `(info)`, `ret 4`, `eax` = the shape).
    ShapeNew,
    /// `0x315910`: a shape's bind (thiscall shape, `(listener sub-object)`, `ret 4`).
    ShapeBind,
    /// `0x30e4b0`: a shape's add (thiscall world, `(shape)`, `ret 4`, `eax` = the reference).
    ShapeAdd,
}

/// `(entry, name, bytes the callee pops)` of [`Callee`], in its order; the
/// virtuals and the groups' functions have no fixed entry.
pub const CALLEES: [(u32, &str, u32); 29] = [
    (0, "havok_allocator_alloc", 8),
    (0, "havok_allocator_free", 0xc),
    (0, "havok_destroy", 4),
    (0x002d_fbf0, "havok_group_ctor", 0),
    (0x0031_11d0, "havok_world_config_ctor", 0),
    (0x0031_01c0, "havok_world_ctor", 8),
    (0x002d_9160, "havok_array_reserve", 0),
    (0x0030_c170, "havok_world_level", 0),
    (0x0031_23a0, "havok_property_remove", 8),
    (0x0031_2530, "havok_property_set", 8),
    (0x0030_c1a0, "havok_world_listener_attach", 4),
    (0x0030_cb70, "havok_world_stepper", 4),
    (0x0030_c500, "havok_world_start", 0),
    (0x0030_cab0, "havok_world_notify", 4),
    (0x002d_f950, "havok_group_reset", 8),
    (0x002d_f990, "havok_group_register", 8),
    (0x0031_0900, "havok_world_bind", 8),
    (0x0027_9740, "physics_unref", 0),
    (0x002d_adb0, "havok_world_debug", 0),
    (0x002d_af00, "havok_group_debug", 0),
    (0x0032_02bb, "operator_new", 0),
    (0x002e_5e70, "havok_agent_head", 8),
    (0x002e_5a10, "havok_agent_flag", 4),
    (0, "havok_agent_group", 0),
    (0x0030_cb30, "havok_world_listener_register", 4),
    (0x0031_2310, "havok_shape_info_ctor", 0),
    (0x0030_b480, "havok_box_shape_ctor", 4),
    (0x0031_5910, "havok_shape_bind", 4),
    (0x0030_e4b0, "havok_shape_add", 4),
];

/// Every fixed function the builder calls, for the lift.
pub fn guest_calls() -> Vec<u32> {
    let mut all: Vec<u32> = CALLEES.iter().map(|c| c.0).filter(|&e| e != 0).collect();
    all.extend(GROUP_OPS.iter().filter_map(|op| if let Op::Agent(t) = op { Some(*t) } else { None }));
    all
}

impl Callee {
    /// The bytes the callee pops off the stack (`ret n`).
    pub fn pop(self) -> u32 {
        CALLEES[self as usize].2
    }
}

/// One call the builder makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub callee: Callee,
    pub target: u32,
    pub ecx: Option<u32>,
    pub edi: Option<u32>,
    pub esi: Option<u32>,
    /// Stack arguments, first first.
    pub args: Vec<u32>,
}

impl Call {
    fn new(callee: Callee) -> Self {
        Call { callee, target: CALLEES[callee as usize].0, ecx: None, edi: None, esi: None, args: Vec::new() }
    }

    fn this(callee: Callee, ecx: u32, args: &[u32]) -> Self {
        let mut call = Call::new(callee);
        call.ecx = Some(ecx);
        call.args = args.to_vec();
        call
    }

    fn cdecl(callee: Callee, args: &[u32]) -> Self {
        let mut call = Call::new(callee);
        call.args = args.to_vec();
        call
    }

    /// The call with `reserve` bytes below the entry's `ESP` kept clear.
    pub fn guest_call(&self, reserve: u32) -> GuestCall {
        let mut call = GuestCall::new(self.target).reserve(reserve).args(self.args.iter().copied());
        if let Some(v) = self.ecx {
            call = call.ecx(v);
        }
        if let Some(v) = self.edi {
            call = call.edi(v);
        }
        if let Some(v) = self.esi {
            call = call.esi(v);
        }
        call
    }
}

/// What the builder does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    Call(Call),
    Done,
}

/// The allocator's `vt[+0x10]` call: `ecx` the allocator, the target read from its table.
fn alloc(m: &mut dyn GuestMemory, size: u32, tag: u32) -> Result<Call, MemFault> {
    let allocator = m.u32(ALLOCATOR)?;
    let table = m.u32(allocator)?;
    let mut call = Call::this(Callee::Alloc, allocator, &[size, tag]);
    call.target = m.u32(table.wrapping_add(0x10))?;
    Ok(call)
}

/// `dec word [o + 6]`: the count after the decrement.
fn drop_reference(m: &mut dyn GuestMemory, object: u32) -> Result<u16, MemFault> {
    let count = m.u16(object.wrapping_add(6))?.wrapping_sub(1);
    m.set_u16(object.wrapping_add(6), count)?;
    Ok(count)
}

/// `mov edx, [o]; push 1; call [edx]`.
fn destroy(m: &mut dyn GuestMemory, object: u32) -> Result<Call, MemFault> {
    let table = m.u32(object)?;
    let mut call = Call::this(Callee::Destroy, object, &[1]);
    call.target = m.u32(table)?;
    Ok(call)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Start,
    /// The agent table's block returned.
    Group,
    /// The table's constructor returned.
    GroupBuilt,
    /// The config's constructor returned.
    Config,
    /// The world's block returned.
    WorldBlock,
    /// The world constructor returned.
    WorldBuilt,
    /// The broadphase array `k` is next.
    Reserve { k: u32 },
    /// The world's carrier returned.
    Level,
    /// The property removal returned (or was skipped).
    Found,
    /// The property set returned.
    PropertySet,
    /// The listener's block returned.
    ListenerBlock,
    /// The listener builder is running.
    Listening,
    Flags,
    /// The step listener's attach returned.
    Attached,
    /// The world's start returned.
    Started,
    Registering { i: usize },
    /// The table's bind returned.
    Bound,
    /// `0x279740` returned for the table.
    Unreffed,
    Tables,
    /// The group registrations are running.
    Grouping,
    Debug,
    Notifying,
    /// `operator new` returned.
    Newed,
    Finished,
}

/// The builder as a sequence of guest calls over guest memory ([`advance`]
/// takes the `eax` of the call it last asked for, the first with 0).
///
/// [`advance`]: Build::advance
#[derive(Clone, Debug)]
pub struct Build {
    base: u32,
    stage: Stage,
    /// `esi`: the agent table object.
    group: u32,
    /// `edi` while the arrays are grown: the broadphase block.
    arrays: u32,
    /// `edi` after `0x30c170`: the carrier.
    level: u32,
    listener_object: u32,
    listener: Option<Listener>,
    groups: Option<Groups>,
}

impl Build {
    /// A builder entered with `ESP` = `entry_esp`; its locals are at [`frame_base`].
    pub fn new(entry_esp: u32) -> Self {
        Build { base: frame_base(entry_esp), stage: Stage::Start, group: 0, arrays: 0, level: 0, listener_object: 0, listener: None, groups: None }
    }

    /// The next call, or [`Next::Done`].
    pub fn advance(&mut self, m: &mut dyn GuestMemory, eax: u32) -> Result<Next, MemFault> {
        loop {
            match self.stage {
                Stage::Start => {
                    self.stage = Stage::Group;
                    return Ok(Next::Call(alloc(m, 0x9c, 0x22)?));
                }
                Stage::Group => {
                    self.group = eax;
                    m.set_u16(eax.wrapping_add(4), 0x9c)?;
                    self.stage = Stage::GroupBuilt;
                    return Ok(Next::Call(Call::this(Callee::GroupCtor, eax, &[])));
                }
                Stage::GroupBuilt => {
                    let g = self.group;
                    for (at, v) in [(0u32, 0x0045_55ecu32), (8, 0x0045_55e8), (0xc, 0x0045_55e0), (0x10, 0x0045_55d8), (0x14, 0x0045_55d4)] {
                        m.set_u32(g.wrapping_add(at), v)?;
                    }
                    self.stage = Stage::Config;
                    return Ok(Next::Call(Call::this(Callee::ConfigCtor, self.base.wrapping_add(0x30), &[])));
                }
                Stage::Config => {
                    self.config(m)?;
                    self.stage = Stage::WorldBlock;
                    return Ok(Next::Call(alloc(m, 0x260, 0x2a)?));
                }
                Stage::WorldBlock => {
                    m.set_u16(eax.wrapping_add(4), 0x260)?;
                    self.stage = Stage::WorldBuilt;
                    return Ok(Next::Call(Call::this(Callee::WorldCtor, eax, &[self.base.wrapping_add(0x30), 0x4f4c])));
                }
                Stage::WorldBuilt => {
                    self.arrays = m.u32(eax.wrapping_add(0xc4))?;
                    m.set_u32(WORLD, eax)?;
                    self.stage = Stage::Reserve { k: 0 };
                }
                Stage::Reserve { k } => {
                    // The first array holds 0x400 of 16 bytes, the next three 0x800 of 4.
                    let mut k = k;
                    let mut call = None;
                    while k < 4 {
                        let (array, floor, element) = if k == 0 {
                            (self.arrays.wrapping_add(0x40), 0x400, 0x10)
                        } else {
                            (self.arrays.wrapping_add(0x4c + 0xc * (k - 1)), 0x800, 4)
                        };
                        k += 1;
                        let have = (m.u32(array.wrapping_add(8))? & 0x7fff_ffff) as i32;
                        if have >= floor {
                            continue;
                        }
                        let doubled = have.wrapping_add(have);
                        let want = if doubled > floor { doubled } else { floor };
                        call = Some(Call::cdecl(Callee::Reserve, &[array, want as u32, element]));
                        break;
                    }
                    self.stage = if call.is_some() { Stage::Reserve { k } } else { Stage::Level };
                    if let Some(call) = call {
                        return Ok(Next::Call(call));
                    }
                    let world = m.u32(WORLD)?;
                    return Ok(Next::Call(Call::this(Callee::Level, world, &[])));
                }
                Stage::Level => {
                    self.level = eax;
                    let count = m.u32(eax.wrapping_add(0x34))? as i32;
                    let mut found = false;
                    if count > 0 {
                        let list = m.u32(eax.wrapping_add(0x30))?;
                        for i in 0..count as u32 {
                            if m.u32(list.wrapping_add(8 * i))? == 0x2001 {
                                found = true;
                                break;
                            }
                        }
                    }
                    self.stage = Stage::Found;
                    if found {
                        return Ok(Next::Call(Call::this(Callee::PropFind, eax, &[self.base.wrapping_add(0x2c), 0x2001])));
                    }
                }
                Stage::Found => {
                    self.stage = Stage::PropertySet;
                    return Ok(Next::Call(Call::this(Callee::PropSet, self.level, &[0x2001, u32::MAX])));
                }
                Stage::PropertySet => {
                    self.stage = Stage::ListenerBlock;
                    return Ok(Next::Call(alloc(m, 0x14, 0x10)?));
                }
                Stage::ListenerBlock => {
                    let world = m.u32(WORLD)?;
                    m.set_u16(eax.wrapping_add(4), 0x14)?;
                    self.listener_object = eax;
                    self.listener = Some(Listener::new(eax, world, listener_base(self.base)));
                    self.stage = Stage::Listening;
                }
                Stage::Listening => {
                    let Some(listener) = self.listener.as_mut() else { unreachable!("the listener builder is made before it runs") };
                    match listener.advance(m, eax)? {
                        Next::Call(call) => return Ok(Next::Call(call)),
                        Next::Done => {
                            self.listener = None;
                            m.set_u32(LISTENER, self.listener_object)?;
                            self.stage = Stage::Flags;
                        }
                    }
                }
                Stage::Flags => {
                    let world = m.u32(WORLD)?;
                    if m.u8(FLAG_STEP)? != 0 {
                        let record = m.u32(RECORD)?.wrapping_add(0x1c);
                        self.stage = Stage::Attached;
                        return Ok(Next::Call(Call::this(Callee::ListenerAttach, world, &[record])));
                    }
                    self.stage = Stage::Started;
                    return Ok(Next::Call(Call::this(Callee::Plain, world, &[])));
                }
                Stage::Attached => {
                    let world = m.u32(WORLD)?;
                    self.stage = Stage::Started;
                    return Ok(Next::Call(Call::this(Callee::Stepper, world, &[1])));
                }
                Stage::Started => {
                    self.stage = Stage::Registering { i: 0 };
                    return Ok(Next::Call(Call::this(Callee::GroupFlags, self.group, &[u32::MAX, u32::MAX])));
                }
                Stage::Registering { i } => {
                    if let Some(&(a, b)) = REGISTRATIONS.get(i) {
                        self.stage = Stage::Registering { i: i + 1 };
                        return Ok(Next::Call(Call::this(Callee::Register, self.group, &[a, b])));
                    }
                    let world = m.u32(WORLD)?;
                    self.stage = Stage::Bound;
                    return Ok(Next::Call(Call::this(Callee::Bind, world, &[self.group, 0])));
                }
                Stage::Bound => {
                    if drop_reference(m, self.group)? == 0 {
                        self.stage = Stage::Unreffed;
                        return Ok(Next::Call(Call::cdecl(Callee::Unref, &[self.group])));
                    }
                    self.stage = Stage::Tables;
                }
                Stage::Unreffed => {
                    self.stage = Stage::Tables;
                    if eax & 0xff != 0 {
                        m.set_u16(self.group.wrapping_add(6), 1)?;
                    } else {
                        return Ok(Next::Call(destroy(m, self.group)?));
                    }
                }
                Stage::Tables => {
                    let world = m.u32(WORLD)?;
                    let table = m.u32(world.wrapping_add(0xc8))?;
                    self.groups = Some(Groups::new(table));
                    self.stage = Stage::Grouping;
                }
                Stage::Grouping => {
                    let Some(groups) = self.groups.as_mut() else { unreachable!("the groups are made before they run") };
                    match groups.advance(m)? {
                        Next::Call(call) => return Ok(Next::Call(call)),
                        Next::Done => {
                            self.groups = None;
                            self.stage = Stage::Debug;
                        }
                    }
                }
                Stage::Debug => {
                    self.stage = Stage::Notifying;
                    if m.u8(FLAG_DEBUG)? != 0 {
                        let world = m.u32(WORLD)?;
                        return Ok(Next::Call(Call::cdecl(Callee::Debug, &[world])));
                    }
                }
                Stage::Notifying => {
                    if m.u8(FLAG_NOTIFY)? == 0 {
                        self.stage = Stage::Finished;
                        continue;
                    }
                    self.stage = Stage::Newed;
                    return Ok(Next::Call(Call::cdecl(Callee::New, &[4])));
                }
                Stage::Newed => {
                    let object = if eax != 0 {
                        m.set_u32(eax, 0x0045_a7a4)?;
                        eax
                    } else {
                        0
                    };
                    m.set_u32(NOTIFIER, object)?;
                    let world = m.u32(WORLD)?;
                    self.stage = Stage::Finished;
                    return Ok(Next::Call(Call::this(Callee::Notify, world, &[object])));
                }
                Stage::Finished => return Ok(Next::Done),
            }
        }
    }

    /// The config's words, after its constructor: the scene's box grown by
    /// the padding, and the world's limits.
    fn config(&self, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
        let b = self.base;
        let at = |o: u32| b.wrapping_add(o);
        // `movaps [config], 0`.
        for o in [0x30, 0x34, 0x38, 0x3c] {
            m.set_u32(at(o), 0)?;
        }
        let scene = m.u32(SCENE)?;
        let pad = m.u32(PADDING)?;
        // The padding as a vector `(pad, pad, pad, 0)`.
        for o in [0x10, 0x14, 0x18] {
            m.set_u32(at(o), pad)?;
        }
        m.set_u32(at(0x1c), 0)?;
        let pad = f32::from_bits(pad);
        // The box's low corner less the padding, its high corner plus it, lane 3 zero.
        for (lane, offset) in [0x1ecu32, 0x1f0, 0x1f4].into_iter().enumerate() {
            let low = f32::from_bits(m.u32(scene.wrapping_add(offset))?);
            m.set_f32(at(0x50 + 4 * lane as u32), low - pad)?;
            let high = f32::from_bits(m.u32(scene.wrapping_add(offset + 0xc))?);
            m.set_f32(at(0x60 + 4 * lane as u32), high + pad)?;
        }
        m.set_u32(at(0x5c), 0)?;
        m.set_u32(at(0x6c), 0)?;
        let tolerance = m.u32(TOLERANCE)?;
        m.set_u32(at(0x74), tolerance)?;
        let one = m.u32(ONE)?;
        m.set_u32(at(0x78), one)?;
        let limit = m.u32(LIMIT)?;
        m.set_u32(at(0x90), limit)?;
        let speed = m.u32(SPEED)?;
        m.set_u32(at(0x84), speed)?;
        let scale = f32::from_bits(m.u32(SCALE)?);
        // The constructor's two words, scaled in place.
        for o in [0x9c, 0x98] {
            let v = f32::from_bits(m.u32(at(o))?);
            m.set_f32(at(o), v * scale)?;
        }
        m.set_u32(at(0x7c), 8)?;
        let span = m.u32(SPAN)?;
        m.set_u32(at(0xa4), span)?;
        Ok(())
    }
}

/// `0x1c3a40`: the agent groups' registrations, `esi` the table.
#[derive(Clone, Debug)]
pub struct Groups {
    table: u32,
    next: usize,
}

impl Groups {
    pub fn new(table: u32) -> Self {
        Groups { table, next: 0 }
    }

    /// The next call, or [`Next::Done`].
    pub fn advance(&mut self, m: &mut dyn GuestMemory) -> Result<Next, MemFault> {
        let at = self.next;
        self.next += 1;
        if let Some(op) = GROUP_OPS.get(at) {
            return Ok(Next::Call(match *op {
                Op::Head => Call::this(Callee::Head, self.table, &[0x18, 1]),
                Op::Agent(target) => {
                    let mut call = Call::cdecl(Callee::Agent, &[self.table]);
                    call.target = target;
                    call
                }
                Op::Flag(byte) => Call::this(Callee::Flag, self.table, &[u32::from(byte)]),
            }));
        }
        if at == GROUP_OPS.len() && m.u8(FLAG_DEBUG)? != 0 {
            return Ok(Next::Call(Call::cdecl(Callee::GroupDebug, &[self.table])));
        }
        Ok(Next::Done)
    }
}

/// Where a listener box's float comes from.
#[derive(Clone, Copy, Debug)]
enum Src {
    /// `[0x45e12c]`.
    A,
    /// `[0x45e128]`.
    B,
    Zero,
    /// A float of the world at this offset.
    World(u32),
}

use Src::{A, B, World, Zero};

/// The six boxes' eight floats at `locals + 0x30..0x50`: the half-extents
/// of one box face each.
const BOXES: [[Src; 8]; 6] = [
    [World(0x220), A, A, Zero, B, B, B, Zero],
    [A, A, A, Zero, World(0x210), B, B, Zero],
    [A, A, A, Zero, B, World(0x214), B, Zero],
    [A, World(0x224), A, Zero, B, B, B, Zero],
    [A, A, A, Zero, B, B, World(0x218), Zero],
    [A, A, World(0x228), Zero, B, B, B, Zero],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListenerStage {
    Start,
    /// The world's listener registration returned.
    Registered,
    /// The shape info's constructor returned: box `block` is next.
    Box,
    /// The box's block returned.
    Block,
    /// The shape's constructor returned.
    Shape,
    /// The shape's bind returned.
    Bound,
    /// The shape's add returned: the reference.
    Added,
    /// `0x279740` returned for the reference.
    Unreffed,
    Tail,
    Finished,
}

/// `0x2784c0`: the world's listener object and its six boxes.
#[derive(Clone, Debug)]
pub struct Listener {
    object: u32,
    world: u32,
    /// The locals ([`listener_base`]).
    base: u32,
    stage: ListenerStage,
    block: usize,
}

impl Listener {
    /// A listener builder for `object` (the argument) over `world` (`edi`),
    /// whose locals are at `base`.
    pub fn new(object: u32, world: u32, base: u32) -> Self {
        Listener { object, world, base, stage: ListenerStage::Start, block: 0 }
    }

    /// The next call, or [`Next::Done`].
    pub fn advance(&mut self, m: &mut dyn GuestMemory, eax: u32) -> Result<Next, MemFault> {
        let (o, b) = (self.object, self.base);
        let at = |base: u32, offset: u32| base.wrapping_add(offset);
        loop {
            match self.stage {
                ListenerStage::Start => {
                    m.set_u16(at(o, 6), 1)?;
                    m.set_u32(at(o, 8), 0x0045_a77c)?;
                    m.set_u32(at(o, 0xc), 0x0045_a784)?;
                    m.set_u16(at(o, 6), 2)?;
                    m.set_u32(o, 0x0045_a778)?;
                    m.set_u32(at(o, 8), 0x0045_a770)?;
                    m.set_u32(at(o, 0xc), 0x0045_a768)?;
                    m.set_u32(at(o, 0x10), self.world)?;
                    self.stage = ListenerStage::Registered;
                    return Ok(Next::Call(Call::this(Callee::Attach, self.world, &[at(o, 8)])));
                }
                ListenerStage::Registered => {
                    self.stage = ListenerStage::Box;
                    return Ok(Next::Call(Call::this(Callee::ShapeCfg, at(b, 0x10), &[])));
                }
                ListenerStage::Box => {
                    // The first box reads the world from the object; the rest from the local copy.
                    let world = if self.block == 0 {
                        let world = m.u32(at(o, 0x10))?;
                        m.set_u32(at(b, 8), world)?;
                        world
                    } else {
                        m.u32(at(b, 8))?
                    };
                    for (k, src) in BOXES[self.block].iter().enumerate() {
                        let word = match *src {
                            A => m.u32(HALF_A)?,
                            B => m.u32(HALF_B)?,
                            Zero => 0,
                            World(offset) => m.u32(at(world, offset))?,
                        };
                        m.set_u32(at(b, 0x30 + 4 * k as u32), word)?;
                    }
                    self.stage = ListenerStage::Block;
                    return Ok(Next::Call(alloc(m, 0x90, 0x2c)?));
                }
                ListenerStage::Block => {
                    m.set_u16(at(eax, 4), 0x90)?;
                    self.stage = ListenerStage::Shape;
                    return Ok(Next::Call(Call::this(Callee::ShapeNew, eax, &[at(b, 0x10)])));
                }
                ListenerStage::Shape => {
                    m.set_u32(at(b, 0xc), eax)?;
                    self.stage = ListenerStage::Bound;
                    return Ok(Next::Call(Call::this(Callee::ShapeBind, eax, &[at(o, 0xc)])));
                }
                ListenerStage::Bound => {
                    let shape = m.u32(at(b, 0xc))?;
                    self.stage = ListenerStage::Added;
                    return Ok(Next::Call(Call::this(Callee::ShapeAdd, self.world, &[shape])));
                }
                ListenerStage::Added => {
                    let count = drop_reference(m, eax)?;
                    m.set_u32(at(b, 0xc), eax)?;
                    if count == 0 {
                        self.stage = ListenerStage::Unreffed;
                        return Ok(Next::Call(Call::cdecl(Callee::Unref, &[eax])));
                    }
                    self.next_box();
                }
                ListenerStage::Unreffed => {
                    let reference = m.u32(at(b, 0xc))?;
                    self.next_box();
                    if eax & 0xff != 0 {
                        m.set_u16(at(reference, 6), 1)?;
                    } else {
                        return Ok(Next::Call(destroy(m, reference)?));
                    }
                }
                ListenerStage::Tail => {
                    self.stage = ListenerStage::Finished;
                    // The shape info's storage, when it owns it: `vt[+0x14](data, capacity * 8, 0x12)`.
                    let capacity = m.u32(at(b, 0x24))?;
                    if capacity as i32 >= 0 {
                        let data = m.u32(at(b, 0x1c))?;
                        let allocator = m.u32(ALLOCATOR)?;
                        let table = m.u32(allocator)?;
                        let mut call = Call::this(Callee::Free, allocator, &[data, (capacity & 0x7fff_ffff) << 3, 0x12]);
                        call.target = m.u32(table.wrapping_add(0x14))?;
                        return Ok(Next::Call(call));
                    }
                }
                ListenerStage::Finished => return Ok(Next::Done),
            }
        }
    }

    fn next_box(&mut self) {
        self.block += 1;
        self.stage = if self.block < BOXES.len() { ListenerStage::Box } else { ListenerStage::Tail };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const ESP: u32 = 0x0060_0000;
    const HEAP: u32 = 0x0100_0000;
    const SCENE_BLOCK: u32 = 0x0062_0000;
    const ALLOCATOR_OBJECT: u32 = 0x0062_1000;
    const ALLOCATOR_TABLE: u32 = 0x0062_1100;
    const LEVEL: u32 = 0x0062_2000;

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        for page in [0x0045_d000, 0x0045_e000, 0x0044_a000, 0x0047_f000, 0x0048_0000, 0x004e_0000, 0x0051_e000, 0x005f_f000, 0x0060_0000, SCENE_BLOCK, ALLOCATOR_OBJECT, LEVEL] {
            g.map(page, 0x1000);
        }
        g.map(HEAP, 0x8000);
        g.put_u32(ALLOCATOR, ALLOCATOR_OBJECT).put_u32(ALLOCATOR_OBJECT, ALLOCATOR_TABLE);
        g.put_u32(ALLOCATOR_TABLE + 0x10, 0x1111_1110).put_u32(ALLOCATOR_TABLE + 0x14, 0x1111_1114);
        g.put_u32(SCENE, SCENE_BLOCK).put_u32(0x0051_eca8, 0x0051_f000 - 0x100);
        for (k, v) in [(0x1ecu32, 1.0f32), (0x1f0, 2.0), (0x1f4, 3.0), (0x1f8, 4.0), (0x1fc, 5.0), (0x200, 6.0)] {
            g.put_u32(SCENE_BLOCK + k, v.to_bits());
        }
        g.put_u32(PADDING, 0.5f32.to_bits()).put_u32(SCALE, 2.0f32.to_bits());
        g.put_u32(LEVEL + 0x34, 0);
        g
    }

    /// Run the builder, answering each call with the harness's reply.
    fn run(g: &mut FakeGuest) -> Vec<Call> {
        let mut build = Build::new(ESP);
        let (mut calls, mut eax, mut bump) = (Vec::new(), 0u32, HEAP);
        loop {
            match build.advance(g, eax).unwrap() {
                Next::Done => return calls,
                Next::Call(call) => {
                    eax = match call.callee {
                        Callee::Alloc | Callee::ShapeNew | Callee::ShapeAdd | Callee::New => {
                            let at = bump;
                            bump += 0x400;
                            at
                        }
                        Callee::WorldCtor => {
                            let world = call.ecx.unwrap();
                            g.put_u32(world + 0xc4, HEAP + 0x6000);
                            world
                        }
                        Callee::Level => LEVEL,
                        _ => 0,
                    };
                    calls.push(call);
                }
            }
        }
    }

    fn count(calls: &[Call], callee: Callee) -> usize {
        calls.iter().filter(|c| c.callee == callee).count()
    }

    #[test]
    fn locals_are_where_the_prologues_put_them() {
        let base = frame_base(ESP);
        assert_eq!(base, 0x005f_fff0 - 0xb4 - 12);
        assert_eq!(listener_base(base) % 16, 0, "`and esp, -16`, `sub 0x48`, two pushes");
        assert!(ESP - listener_base(base) < FRAME);
    }

    #[test]
    fn registrations_are_what_the_disassembly_has() {
        assert_eq!(REGISTRATIONS.len(), 47);
        assert_eq!((REGISTRATIONS[0], REGISTRATIONS[29], REGISTRATIONS[46]), ((4, 0xf), (0xe, 1), (0xd, 9)));
        assert_eq!(GROUP_OPS.iter().filter(|op| matches!(op, Op::Agent(_))).count(), 22);
    }

    #[test]
    fn every_callee_is_listed_once() {
        let mut seen = std::collections::BTreeSet::new();
        for (entry, name, _) in CALLEES {
            assert!(entry == 0 || seen.insert(entry), "{name} is listed twice");
        }
        assert!(guest_calls().len() > 40);
    }

    #[test]
    fn the_world_is_built_in_retails_order() {
        let mut g = guest();
        let calls = run(&mut g);
        let names: Vec<_> = calls.iter().take(5).map(|c| c.callee).collect();
        assert_eq!(names, [Callee::Alloc, Callee::GroupCtor, Callee::ConfigCtor, Callee::Alloc, Callee::WorldCtor]);
        assert_eq!((calls[0].target, calls[0].args.clone()), (0x1111_1110, vec![0x9c, 0x22]));
        let base = frame_base(ESP);
        assert_eq!(calls[2].ecx, Some(base + 0x30));
        assert_eq!((calls[4].args.clone(), calls[3].args.clone()), (vec![base + 0x30, 0x4f4c], vec![0x260, 0x2a]));
        // The arrays of an empty block are all grown.
        let reserves: Vec<_> = calls.iter().filter(|c| c.callee == Callee::Reserve).map(|c| c.args.clone()).collect();
        let edi = HEAP + 0x6000;
        assert_eq!(reserves, [vec![edi + 0x40, 0x400, 0x10], vec![edi + 0x4c, 0x800, 4], vec![edi + 0x58, 0x800, 4], vec![edi + 0x64, 0x800, 4]]);
        assert_eq!(count(&calls, Callee::PropFind), 0, "no property list, no removal");
        assert_eq!(count(&calls, Callee::PropSet), 1);
        assert_eq!(count(&calls, Callee::Register), 47);
        assert_eq!(count(&calls, Callee::Head) + count(&calls, Callee::Agent) + count(&calls, Callee::Flag), GROUP_OPS.len());
        assert_eq!(count(&calls, Callee::ShapeAdd), 6);
        assert_eq!(calls.last().map(|c| c.callee), Some(Callee::Agent));
    }

    #[test]
    fn the_config_is_the_scenes_box_grown_by_the_padding() {
        let mut g = guest();
        run(&mut g);
        let base = frame_base(ESP);
        let f = |o: u32| g.f32(base + o).unwrap();
        assert_eq!([f(0x50), f(0x54), f(0x58), f(0x5c)], [0.5, 1.5, 2.5, 0.0]);
        assert_eq!([f(0x60), f(0x64), f(0x68), f(0x6c)], [4.5, 5.5, 6.5, 0.0]);
        assert_eq!(g.u32(base + 0x7c).unwrap(), 8);
        assert_eq!(g.u32(WORLD).unwrap(), HEAP + 0x400);
    }

    #[test]
    fn the_boxes_take_their_extent_from_the_world() {
        let mut g = guest();
        let world = HEAP + 0x400;
        g.put_u32(HALF_A, 0.25f32.to_bits()).put_u32(HALF_B, 0.75f32.to_bits());
        let calls = run(&mut g);
        // The world is the second block; its floats are zero, so the first box's first word is 0.
        let b = listener_base(frame_base(ESP));
        // The last box's words stay in the locals: `[A, A, World(0x228), 0, B, B, B, 0]`.
        let word = |o: u32| g.f32(b + 0x30 + o).unwrap();
        assert_eq!([word(0), word(4), word(8), word(0xc)], [0.25, 0.25, 0.0, 0.0]);
        assert_eq!([word(0x10), word(0x14), word(0x18), word(0x1c)], [0.75, 0.75, 0.75, 0.0]);
        assert_eq!(g.u32(b + 8).unwrap(), world);
        // The shape info's storage is freed through the allocator's `vt[+0x14]`.
        let free = calls.iter().find(|c| c.callee == Callee::Free).unwrap();
        assert_eq!((free.target, free.args.clone()), (0x1111_1114, vec![0, 0, 0x12]));
    }
}
