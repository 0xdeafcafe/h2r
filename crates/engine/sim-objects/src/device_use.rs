//! Using a device (docs/engine/sim-objects/devices.md, "Slice 4"): the
//! round reset `1073c0`, the control's press `107840`, `11b9d0` and
//! `11ba50`, the interaction test `1516c0` with its two device tests
//! `107870` and `1078f0`, and the notify `107520`, as typed kernels over
//! [`UseHost`]. Every address is the Halo 2 Xbox XBE, read with `h2 disasm`.
//!
//! | Routine | Registers and stack in | Does |
//! |---|---|---|
//! | `1073c0` round reset | none | every group of the group array is set at once (`107430`) to its second float, and loses flag bit 1 |
//! | `107840` press | `eax` object; stack 0 popped (`ret 4`) | a control (type 8) is touched (`11b9d0`) |
//! | `11b9d0` touch | `eax` object | a control whose trigger word is 0 (touched by a player) is used (`11ba50`) |
//! | `11ba50` use | `edi` object | the control's group is set by its type; the trigger of its on, off or deny tag starts |
//! | `107870` usable | `eax` object -> `al` | the device is powered, has a position group that can still change, and does not refuse use |
//! | `1078f0` usable from here | `esi` object, `edi` the viewer's facing -> `al` | a control not marked "any side" is used from in front of its front marker only |
//! | `1516c0` interaction test | `eax` candidate; stack: player, best record (`ret 8`) | a device the player aims at, usable from where the player stands, may replace the best candidate (`151320`) |
//! | `107520` notify | stack: object (`ret 4`) | the device and its children flag a change and are marked |
//! | `1071e0` group set | stack: group, value (`ret 8`) -> `al` | the group moves to the value; each device of it triggers its tag or flags its effect, and is marked |
//!
//! The guest keeps what is not a device's: the group set at once `107430`
//! (Rust in the script leaves, a guest call here; the lifted `107370`
//! still calls it), the marks (`b7360`), the object iterator `baeb0`, the
//! effect flag `b58c0`, the trigger `107980` (Rust in
//! `sim_bridge::sim_device`), the aim and view helpers `cafc0`, `11e5e0` and
//! the candidate comparison `151320`, the marker lookup `b8d30`. Each answer
//! is the callee's `eax` where retail's caller can read it.
//!
//! Names. A device has a power group (`+130`, its value `+134`) and a
//! position group (`+13c`, its value `+140`) ([`crate::device_slots`]); a
//! control's group is its position group. The control's `ctrl` tag holds
//! its type (`+11c`: 0 toggle, 1 on, 2 off, 3 call), its trigger (`+11e`)
//! and its call value (`+120`), and the three trigger tags `on` (`+128`),
//! `off` (`+130`) and `deny` (`+138`), each a tag reference whose datum is
//! 4 bytes on.

use std::future::Future;

use sim_tags::generated::layout::Devi;

use crate::device_slots::NONE;

/// The object types a notify marks: machine, control and light fixture.
pub const DEVICES: u32 = 0x380;
/// The control's object type.
pub const CONTROL: u32 = 8;

/// `0.5` (`0x45dbbc`): the value above which a control's group counts as on.
const HALF: f32 = 0.5;

/// Offsets from the object's body.
pub mod at {
    /// The object's type byte.
    pub const KIND: u32 = 0xaa;
    /// The definition's tag datum.
    pub const DEFINITION: u32 = 0x00;
    /// The first child, and a child's next sibling.
    pub const CHILD: u32 = 0x10;
    pub const SIBLING: u32 = 0x0c;
    /// The device flag word: bit 1 refuses use, bit 2 a change to tell.
    pub const FLAGS: u32 = 0x12c;
    /// The power group datum, and the position group datum.
    pub const POWER_GROUP: u32 = 0x130;
    pub const POSITION_GROUP: u32 = 0x13c;
    /// The position value the network sets, and the word after it (cleared).
    pub const POSITION: u32 = 0x140;
    pub const POSITION_NEXT: u32 = 0x144;
    /// A control's own flag word: bit 0 usable from any side.
    pub const CONTROL_FLAGS: u32 = 0x1cc;
    /// The position the interaction test measures from, and its radius.
    pub const CENTRE: u32 = 0x30;
    pub const RADIUS: u32 = 0x3c;
    /// The viewer's facing, in the unit's body.
    pub const FACING: u32 = 0x168;
}

/// The control definition's fields.
pub mod def {
    pub const TYPE: u32 = 0x11c;
    pub const TRIGGER: u32 = 0x11e;
    pub const CALL_VALUE: u32 = 0x120;
    /// The datums of the on, off and deny tags.
    pub const ON: u32 = 0x12c;
    pub const OFF: u32 = 0x134;
    pub const DENY: u32 = 0x13c;
    /// The action string id the HUD prompt shows.
    pub const ACTION: u32 = 0x124;
}

/// The control types the definition's word names.
pub mod control {
    pub const TOGGLE: i16 = 0;
    pub const ON: i16 = 1;
    pub const OFF: i16 = 2;
    pub const CALL: i16 = 3;
}

/// The device group array's header: the element size, the high-water
/// count, the data and the bit set of the elements in use.
mod array {
    pub const ELEMENT_SIZE: u32 = 0x24;
    pub const COUNT: u32 = 0x38;
    pub const DATA: u32 = 0x44;
    pub const BITS: u32 = 0x48;
}

/// A group record: the salt (word), the flags (word), the value (`+4`) and
/// the second float (`+8`).
mod group {
    pub const FLAGS: u32 = 2;
    pub const VALUE: u32 = 4;
    pub const INITIAL: u32 = 8;
    /// Flag bit 0: can change only once; bit 1: has been set.
    pub const ONCE: u16 = 1;
    pub const SET: u16 = 2;
    pub const SIZE: u32 = 12;
}

/// The player record's size, and its unit datum.
const PLAYER_SIZE: u32 = 0x21c;
const PLAYER_UNIT: u32 = 0x2c;

/// The object iterator `1071e0` builds for `baeb0` (16 bytes): the type
/// mask, a byte and a word cleared, the handle `baeb0` writes (`+8`, none
/// to begin) and the iterator's cookie.
pub mod iterator {
    pub const MASK: u32 = 0x0;
    pub const FLAG: u32 = 0x4;
    pub const SLOT: u32 = 0x6;
    pub const HANDLE: u32 = 0x8;
    pub const COOKIE: u32 = 0xc;
    pub const COOKIE_VALUE: u32 = 0x8686_8686;
    pub const SIZE: u32 = 0x10;
}

/// Address of the trigger datum for a device power-group update.
/// Zero and unordered values select the depowered trigger.
pub fn power_trigger_field(definition: u32, value: f32) -> u32 {
    let field = if value > 0.0 { Devi::REPOWERED } else { Devi::DEPOWERED };
    field.at(definition)
}

/// The body's effect handle, and the effect flag the group set raises on
/// a device of the position group.
const EFFECT: u32 = 0xd4;
const EFFECT_FLAG: u32 = 0x800;

/// The marker `1078f0` asks `b8d30` for (a string id), and where the
/// forward vector lies in the block `b8d30` fills.
pub const FRONT_MARKER: u32 = 0x0500_008f;
pub const MARKER_FORWARD: u32 = 0x3c;

/// What `b8d30` answered: its `eax` (the low word is the count of markers
/// found) and the forward vector of the block it filled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub eax: u32,
    pub forward: [f32; 3],
}

/// What the use routines need of the guest: its memory, the tables they
/// index and the guest functions they call. Answered by
/// `sim_bridge::sim_device_use`.
pub trait UseHost {
    fn u8(&self, addr: u32) -> u8;
    fn u16(&self, addr: u32) -> u16;
    fn u32(&self, addr: u32) -> u32;
    fn set_u8(&mut self, addr: u32, v: u8);
    fn set_u32(&mut self, addr: u32, v: u32);
    fn set_u16(&mut self, addr: u32, v: u16) {
        self.set_u8(addr, v as u8);
        self.set_u8(addr.wrapping_add(1), (v >> 8) as u8);
    }
    /// A read retail makes without checking its address (the group a
    /// device without a power group names): the word, or 0 where nothing
    /// is mapped.
    fn peek_u32(&self, addr: u32) -> u32;
    /// The 16 bytes of guest stack the group set's object iterator lives
    /// in ([`iterator`]): retail's, the 16 bytes under the group set's
    /// return address.
    fn iterator(&self) -> u32;

    /// The object datum array (`[4e0300]`).
    fn object_array(&self) -> u32;
    /// The body of an object, its table entry's pointer, with no check.
    fn object_body(&self, object: u32) -> u32;
    /// The definition tag's data for a tag datum.
    fn definition(&self, datum: u32) -> u32;
    /// The device group datum array (`[4e0328]`).
    fn group_array(&self) -> u32;
    /// The player datum array (`[4e8c24]`).
    fn player_array(&self) -> u32;

    /// `b7360(eax: object) -> eax`: the object and its parents are marked.
    fn mark_chain(&mut self, object: u32) -> impl Future<Output = u32> + Send;
    /// `1071e0(group, value) -> al`: the group moves to the value; 1 when
    /// it did. Its `eax`: the live host runs [`group_set`].
    fn group_set(&mut self, group: u32, value: f32) -> impl Future<Output = u32> + Send;
    /// `baeb0(iterator) -> eax`; `ret 4`: the next object of the iterator's
    /// mask, its handle written at the iterator's `+8`; the body, 0 at the
    /// end.
    fn object_next(&mut self, iterator: u32) -> impl Future<Output = u32> + Send;
    /// `b58c0(effect, flags)`; `ret 8`: the effect takes the flags.
    fn attach_effect(&mut self, effect: u32, flags: u32) -> impl Future<Output = ()> + Send;
    /// `107980(eax: field, edx: object)` from the group set's walk: as
    /// [`UseHost::trigger`], its frame under the group set's (retail's
    /// `esp` at the call is `0x28` under the group set's entry).
    fn group_trigger(&mut self, object: u32, field: u32) -> impl Future<Output = u32> + Send;
    /// `107430(group; xmm0: value)`.
    fn group_set_immediate(&mut self, group: u32, value: f32) -> impl Future<Output = ()> + Send;
    /// `107980(eax: field, edx: object)`: the effect or sound the tag
    /// names starts on the device. Its `eax`.
    fn trigger(&mut self, object: u32, field: u32) -> impl Future<Output = u32> + Send;
    /// `b8d30(object, name, 1; ecx 0, ebx the block)`.
    fn marker(&mut self, object: u32) -> impl Future<Output = Marker> + Send;
    /// `cafc0(eax: a block; ecx: the unit)`: the unit's view point goes to
    /// the block, whose address answers.
    fn view(&mut self, unit: u32) -> impl Future<Output = u32> + Send;
    /// `11e5e0(eax: centre, ecx: origin, edx: direction; radius)`: whether
    /// the ray from the origin along the direction passes the sphere. Its
    /// `eax`.
    fn aim(&mut self, centre: u32, origin: u32, direction: u32, radius: u32) -> impl Future<Output = u32> + Send;
    /// `151320(ebx: a candidate record of 3 and the object, edi: the best
    /// record; player)`: the candidate replaces the best when it is
    /// nearer. Its `eax`.
    fn consider(&mut self, best: u32, candidate: u32, player: u32) -> impl Future<Output = u32> + Send;
}

/// The group array's element `datum` (its low word is the index).
fn element<H: UseHost>(h: &H, datum: u32) -> u32 {
    let data = h.u32(h.group_array() + array::DATA);
    data.wrapping_add((datum & 0xffff).wrapping_mul(group::SIZE))
}

/// `1073c0`: each group in use is set to its second float at once, in
/// index order, then loses flag bit 1. The datum is the group's salt and
/// index, the salt and the float read before the call. The `eax` retail
/// leaves is the index the scan ended on, the high-water count.
pub async fn round_reset<H: UseHost>(h: &mut H) -> u32 {
    let groups = h.group_array();
    let mut next = 0i32;
    loop {
        let count = h.u32(groups + array::COUNT) as i32;
        // The scan: the first index from `next` whose bit is set.
        let mut index = next;
        let found = loop {
            if index < 0 || index >= count {
                return index as u32;
            }
            let bits = h.u32(groups + array::BITS);
            let word = h.u32(bits.wrapping_add(((index >> 5) as u32).wrapping_mul(4)));
            if word & (1u32 << (index & 31)) != 0 {
                break index;
            }
            index += 1;
        };
        let data = h.u32(groups + array::DATA);
        let record = data.wrapping_add(h.u32(groups + array::ELEMENT_SIZE).wrapping_mul(found as u32));
        let salt = h.u16(record) as i16 as i32;
        let value = f32::from_bits(h.u32(record.wrapping_add(group::INITIAL)));
        let datum = ((salt << 16) as u32) | found as u32;
        h.group_set_immediate(datum, value).await;
        let flags = h.u8(record.wrapping_add(group::FLAGS));
        h.set_u8(record.wrapping_add(group::FLAGS), flags & !(group::SET as u8));
        next = found + 1;
    }
}

/// `107840 (eax: object; stack 0 popped) -> eax`; `ret 4`. A control
/// (type 8) is touched; any other object leaves its datum in `eax`.
pub async fn control_press<H: UseHost>(h: &mut H, object: u32) -> u32 {
    let body = h.object_body(object);
    if h.u8(body + at::KIND) == CONTROL as u8 { control_touch(h, object).await } else { object }
}

/// `11b9d0 (eax: object) -> eax`. A control whose trigger word is 0
/// (touched by a player; 1 is destroyed) is used; any other leaves the
/// definition's address in `eax`.
pub async fn control_touch<H: UseHost>(h: &mut H, object: u32) -> u32 {
    let body = h.object_body(object);
    let definition = h.definition(h.u32(body + at::DEFINITION));
    if h.u16(definition + def::TRIGGER) == 0 { control_use(h, object).await } else { definition }
}

/// `11ba50 (edi: object) -> eax`. The control's group is set by the
/// control's type: a toggle sends it to 0 when it is above one half and to
/// 1 otherwise, on to 1, off to 0, a call to the definition's call value.
/// Whether the group moved decides the trigger: the on tag when it did and
/// the value sent is above one half, the off tag when it did and is not
/// (NaN is not), the deny tag when it did not. A control with no group
/// does nothing and leaves its body's address in `eax`.
///
/// Retail indexes its four-entry jump table by the type word with no range
/// check; a type outside 0 to 3 is a malformed tag, and does nothing here,
/// as a control with no group does.
pub async fn control_use<H: UseHost>(h: &mut H, object: u32) -> u32 {
    let body = h.object_body(object);
    let definition = h.definition(h.u32(body + at::DEFINITION));
    let datum = h.u32(body + at::POSITION_GROUP);
    if datum == NONE {
        return body;
    }
    let value = match h.u16(definition + def::TYPE) as i16 {
        control::TOGGLE => {
            if f32::from_bits(h.u32(element(h, datum) + group::VALUE)) > HALF {
                0.0
            } else {
                1.0
            }
        }
        control::ON => 1.0,
        control::OFF => 0.0,
        control::CALL => f32::from_bits(h.u32(definition + def::CALL_VALUE)),
        _ => return body,
    };
    let moved = h.group_set(datum, value).await & 0xff != 0;
    let field = if !moved {
        h.u32(definition + def::DENY)
    } else if value > HALF {
        h.u32(definition + def::ON)
    } else {
        h.u32(definition + def::OFF)
    };
    h.trigger(object, field).await
}

/// `107870 (eax: object) -> eax`, `al` the answer. A device with a
/// position group is usable when that group is not both "change only once"
/// (flag bit 0) and already set (bit 1), the device's flag bit 1 is clear
/// and its power group's value is exactly 1.0. A device with no position
/// group is not.
///
/// The rest of `eax` is the group array's high word and the flags `lahf`
/// stores of the compare (`ah`: 0x42 equal, 0x02 above, 0x03 below, 0x47
/// unordered), which retail's callers do not read; a device with no
/// position group leaves the object's slot times 3 with its low byte
/// cleared.
pub fn device_usable<H: UseHost>(h: &H, object: u32) -> u32 {
    let body = h.object_body(object);
    let position = h.u32(body + at::POSITION_GROUP);
    if position == NONE {
        return (object & 0xffff).wrapping_mul(3) & !0xff;
    }
    let groups = h.group_array();
    let power = h.u32(body + at::POWER_GROUP);
    let flags = h.u16(element(h, position) + group::FLAGS);
    let mut usable = true;
    if flags & group::ONCE != 0 && flags & group::SET != 0 {
        usable = false;
    }
    if h.u8(body + at::FLAGS) & 2 != 0 {
        usable = false;
    }
    // A power group of -1 reads past the array (`peek`: 0 off the map).
    let value = f32::from_bits(h.peek_u32(element(h, power).wrapping_add(group::VALUE)));
    let ah: u32 = if value == 1.0 {
        0x42
    } else if value > 1.0 {
        0x02
    } else if value < 1.0 {
        0x03
    } else {
        0x47
    };
    let al = u32::from(value == 1.0 && usable);
    (groups & 0xffff_0000) | ah << 8 | al
}

/// The body of `object` when its table entry is current (the salt matches
/// the datum's high word) and its header's type is in `mask`; 0 otherwise
/// (`badc0`).
fn typed_body<H: UseHost>(h: &H, object: u32, mask: u32) -> u32 {
    if object == NONE {
        return 0;
    }
    let array = h.object_array();
    let index = object & 0xffff;
    if (index as i32) >= h.u32(array + array::COUNT) as i32 {
        return 0;
    }
    let entry = h.u32(array + array::DATA).wrapping_add(h.u32(array + array::ELEMENT_SIZE).wrapping_mul(index));
    let salt = h.u16(entry) as i16;
    if salt == 0 || i32::from(salt) != (object as i32) >> 16 {
        return 0;
    }
    if mask & (1u32 << (h.u8(entry + 3) & 31)) == 0 {
        return 0;
    }
    h.u32(entry + 8)
}

/// `1078f0 (esi: object, edi: the viewer's facing, a vector) -> eax`, `al`
/// the answer. Anything but a control is usable from anywhere, and so is a
/// control with flag bit 0 of its own word (`+1cc`); any other control is
/// not usable when its front marker (`b8d30`) is found, once, and the
/// facing's dot with the marker's forward is above zero (the viewer looks
/// the way the marker faces, so stands behind it). The sum is
/// `y*fy + z*fz`, then `x*fx`, in binary32.
///
/// The rest of `eax` is `b8d30`'s where it ran, the control's body address
/// where bit 0 is set, else 0.
pub async fn usable_from_side<H: UseHost>(h: &mut H, object: u32, facing: u32) -> u32 {
    let body = typed_body(h, object, 1 << CONTROL);
    if body == 0 {
        return 1;
    }
    if h.u8(body + at::CONTROL_FLAGS) & 1 != 0 {
        return (body & !0xff) | 1;
    }
    let marker = h.marker(object).await;
    if marker.eax as u16 == 1 {
        let [fx, fy, fz] = marker.forward;
        let axis = |i: u32| f32::from_bits(h.u32(facing + 4 * i));
        let dot = axis(1) * fy + axis(2) * fz + axis(0) * fx;
        if dot > 0.0 {
            return marker.eax & !0xff;
        }
    }
    (marker.eax & !0xff) | 1
}

/// `1516c0 (eax: candidate; stack 0: the player, stack 1: the best record)
/// -> eax`; `ret 8`. From the player's unit (`+2c` of the player's
/// record): the view point (`cafc0`); the ray along the unit's facing
/// (body `+168`) past the candidate's sphere (centre `+30`, radius `+3c`)
/// (`11e5e0`); the candidate usable from the unit's side
/// ([`usable_from_side`], with the facing) and [`device_usable`]; and, when
/// all hold, offered to the best record (`151320`). Each test that fails
/// leaves its `eax`.
pub async fn interaction_test<H: UseHost>(h: &mut H, candidate: u32, player: u32, best: u32) -> u32 {
    let players = h.u32(h.player_array() + array::DATA);
    let unit = h.u32(players.wrapping_add((player & 0xffff).wrapping_mul(PLAYER_SIZE)).wrapping_add(PLAYER_UNIT));
    let unit_body = h.object_body(unit);
    let body = h.object_body(candidate);
    let origin = h.view(unit).await;
    let facing = unit_body.wrapping_add(at::FACING);
    let radius = h.u32(body + at::RADIUS);
    let eax = h.aim(body + at::CENTRE, origin, facing, radius).await;
    if eax & 0xff == 0 {
        return eax;
    }
    let eax = usable_from_side(h, candidate, facing).await;
    if eax & 0xff == 0 {
        return eax;
    }
    let eax = device_usable(h, candidate);
    if eax & 0xff == 0 {
        return eax;
    }
    h.consider(best, candidate, player).await
}

/// `107520 (stack: object) -> eax`; `ret 4`. A device (machine, control or
/// light fixture) takes flag 4 of its word (`+12c`) and is marked, then
/// each child (`+10`, by next sibling `+0c`) is told the same, depth first.
/// The `eax` is the last child's body when the object has children, else
/// the mark's for a device, else the object.
pub async fn notify<H: UseHost>(h: &mut H, object: u32) -> u32 {
    let mut eax = object;
    let mut pending = vec![(object, true)];
    while let Some((at_object, root)) = pending.pop() {
        let body = h.object_body(at_object);
        let mut node_eax = at_object;
        if (1u32 << (h.u8(body + at::KIND) & 31)) & DEVICES != 0 {
            let word = h.u32(body + at::FLAGS);
            h.set_u32(body + at::FLAGS, word | 4);
            node_eax = h.mark_chain(at_object).await;
        }
        let mut children = Vec::new();
        let mut child = h.u32(body + at::CHILD);
        while child != NONE {
            children.push(child);
            let next = h.object_body(child) + at::SIBLING;
            node_eax = h.object_body(child);
            child = h.u32(next);
        }
        if root {
            eax = node_eax;
        }
        pending.extend(children.into_iter().rev().map(|c| (c, false)));
    }
    eax
}

/// The value a group set moves to: below 0 is 0, above 1 is 1, a NaN
/// stays (`comiss` against 0, then against `[45dbc0]`, one). Retail stores
/// it over its own stack argument.
pub fn clamp_unit(value: f32) -> f32 {
    if 0.0 > value {
        0.0
    } else if value > 1.0 {
        1.0
    } else {
        value
    }
}

/// `1071e0 (group, value: stack) -> al`; `ret 8`. The value is clamped
/// ([`clamp_unit`]). No group, a group already at the value (`ucomiss`: a
/// NaN equals nothing) or one flagged both "change only once" and "set"
/// answers 0. Otherwise the group takes the set flag and the value, and
/// the iterator ([`iterator`], mask [`DEVICES`]) walks the devices: one
/// whose power group (`+130`) is the group triggers its definition's
/// increasing tag (`+108`) when the value is above 0, else its decreasing
/// tag (`+100`) (`107980`), and is marked (`b7360`); one whose position
/// group (`+13c`) is the group has its effect (`+d4`, when there is one)
/// flagged `0x800` (`b58c0`) and is marked. It answers 1.
///
/// The rest of `eax` is a leftover no caller reads (the entry's, the
/// record offset with the compare's flags, the flag word, or the
/// iterator's last answer).
pub async fn group_set<H: UseHost>(h: &mut H, datum: u32, value: f32) -> u8 {
    let value = clamp_unit(value);
    if datum == NONE {
        return 0;
    }
    let record = element(h, datum);
    if f32::from_bits(h.u32(record + group::VALUE)) == value {
        return 0;
    }
    let flags = h.u16(record + group::FLAGS);
    if flags & group::ONCE != 0 && flags & group::SET != 0 {
        return 0;
    }
    h.set_u16(record + group::FLAGS, flags | group::SET);
    h.set_u32(record + group::VALUE, value.to_bits());
    let it = h.iterator();
    h.set_u32(it + iterator::COOKIE, iterator::COOKIE_VALUE);
    h.set_u32(it + iterator::MASK, DEVICES);
    h.set_u8(it + iterator::FLAG, 0);
    h.set_u16(it + iterator::SLOT, 0);
    h.set_u32(it + iterator::HANDLE, NONE);
    let mut body = h.object_next(it).await;
    while body != 0 {
        let definition = h.definition(h.u32(body + at::DEFINITION));
        let object = h.u32(it + iterator::HANDLE);
        if h.u32(body + at::POWER_GROUP) == datum {
            let field = h.u32(power_trigger_field(definition, value));
            h.group_trigger(object, field).await;
            h.mark_chain(object).await;
        }
        if h.u32(body + at::POSITION_GROUP) == datum {
            let effect = h.u32(h.object_body(object) + EFFECT);
            if effect != NONE {
                h.attach_effect(effect, EFFECT_FLAG).await;
            }
            h.mark_chain(object).await;
        }
        body = h.object_next(it).await;
    }
    1
}

/// The `0x11ba10 (eax: object) -> eax` read the HUD's press-to-use prompt
/// makes: the control definition's action string id (`ctrl +0x124`).
pub fn control_prompt<H: UseHost>(h: &H, object: u32) -> u32 {
    let body = h.object_body(object);
    h.u32(h.definition(h.u32(body + at::DEFINITION)) + def::ACTION)
}

/// What a peer sent for a device: the position (the body's value) and the
/// target its group moves to, each only when its flag is set, and whether
/// the target lands at once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Network {
    pub immediate: bool,
    pub position: Option<f32>,
    pub target: Option<f32>,
}

/// A value Halo 2 accepts from the network: not below 0 and not above 1
/// (`comiss` against `0` and `[45dbc0]`, one). A NaN is below nothing and
/// above nothing, so it passes.
fn in_unit(v: f32) -> bool {
    !(v < 0.0) && !(v > 1.0)
}

/// `0xa3fd0 (eax: object; xmm0: the position; stack: immediate, has
/// position, has target, the target) ret 16`. A position in range goes to
/// the body (`+0x140`; `+0x144` is cleared), the device is notified
/// (`107520`) and the position group's value (record `+4`) takes it. A
/// target in range, for a device with a position group: with `immediate`
/// the group is set at once as `107370` does (`107430`, the device's flag
/// bit 7, the mark `b7360`), else it moves (`1071e0`).
pub async fn network_apply<H: UseHost>(h: &mut H, object: u32, net: Network) {
    let body = h.object_body(object);
    if let Some(position) = net.position.filter(|p| in_unit(*p)) {
        h.set_u32(body + at::POSITION, position.to_bits());
        h.set_u32(body + at::POSITION_NEXT, 0);
        notify(h, object).await;
        let group = h.u32(body + at::POSITION_GROUP);
        if group != NONE {
            h.set_u32(element(h, group) + group::VALUE, position.to_bits());
        }
    }
    let Some(target) = net.target.filter(|p| in_unit(*p)) else { return };
    let group = h.u32(body + at::POSITION_GROUP);
    if group == NONE {
        return;
    }
    if net.immediate {
        h.group_set_immediate(group, target).await;
        let flags = h.u32(body + at::FLAGS);
        h.set_u32(body + at::FLAGS, flags | 0x80);
        h.mark_chain(object).await;
    } else {
        h.group_set(group, target).await;
    }
}

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;
