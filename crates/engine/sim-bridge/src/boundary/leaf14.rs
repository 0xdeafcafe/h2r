//! Guest frames for the matchmaking attribute, transport address and online
//! error owners in `sim_net`, and the string length in `sim_core`. Each reads
//! its arguments, runs the owner and writes the results, leaving registers
//! and flags as retail does.

use crate::behavior_math::cpu::shr;
use guest_callback::site::{
    add_flags, byte, inc_flags, logic_flags, pop_at, push_at, read, ret, set_al, set_word, stack,
    sub_flags, word, write, zero,
};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_core::static_string_length;
use sim_net::matchmaking_attributes::{
    self, AttributeValue, ReportedAttributes, Restriction, SearchParameters, SessionAttributes,
    TOP_LEVEL,
};
use sim_net::online_error_conditions::{self, ErrorConditions, MAPPED_ERRORS, UNMAPPED_CONDITION};
use sim_net::socket_options;
use sim_net::time_synchronize_message;
use sim_net::transport_address::{
    self, AddressCopy, Family, SocketAddressCopy, TransportAddressCopy,
};

type Outcome = Result<TransferAbi, GuestFault>;
type Step<T = ()> = Result<T, GuestFault>;

/// Pairs of a service error and the game's condition.
const ERROR_CONDITIONS: u32 = 0x46_72e0;
/// Where each socket option's case starts.
const OPTION_CASES: u32 = 0x0b_4de8;
const STRING_CAPACITY: u32 = 0x1000;
/// An attribute: identifier, changed mark and 64-bit value.
const ATTRIBUTE: u32 = 0x10;

struct Frame<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
}

fn low16(register: &mut u32, value: u16) {
    *register = *register & !0xffff | u32::from(value);
}

/// How far a string instruction steps, as the direction flag has it.
fn string_step(cpu: &CpuAbi) -> u32 {
    if cpu.eflags & 0x400 == 0 {
        4
    } else {
        4u32.wrapping_neg()
    }
}

fn sign(value: u32) -> u32 {
    (value as i32 >> 31) as u32
}

fn compare(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

impl Frame<'_> {
    fn get(&mut self, pc: u32, at: u32) -> Step<u32> {
        read(self.cpu, self.mem, pc, at)
    }

    fn get8(&mut self, pc: u32, at: u32) -> Step<u8> {
        byte(self.cpu, self.mem, pc, at)
    }

    fn get16(&mut self, pc: u32, at: u32) -> Step<u16> {
        word(self.cpu, self.mem, pc, at)
    }

    fn put(&mut self, pc: u32, at: u32, value: u32) -> Step {
        write(self.cpu, self.mem, pc, at, value)
    }

    fn put16(&mut self, pc: u32, at: u32, value: u16) -> Step {
        set_word(self.cpu, self.mem, pc, at, value)
    }

    fn push(&mut self, pc: u32, value: u32) -> Step {
        push_at(self.cpu, self.mem, pc, value)
    }

    fn pop(&mut self, pc: u32) -> Step<u32> {
        pop_at(self.cpu, self.mem, pc)
    }

    fn ret(&mut self, pc: u32, pops: u32) -> Outcome {
        ret(self.cpu, self.mem, pc, pops)
    }

    /// A given-or-not mark, compared with zero.
    fn mark(&mut self, pc: u32, at: u32) -> Step<bool> {
        let mark = self.get8(pc, at)?;
        sub_flags(self.cpu, mark.into(), 0, 8);
        Ok(mark != 0)
    }

    /// A signed word, extended into EDX:EAX.
    fn number(&mut self, pc: u32, at: u32) -> Step<i32> {
        self.cpu.eax = self.get(pc, at)?;
        self.cpu.edx = sign(self.cpu.eax);
        Ok(self.cpu.eax as i32)
    }

    /// The registers the swap of an IPv4 address leaves behind: its halves
    /// stay in EAX and `scratch`.
    fn leave_ipv4(&mut self, scratch: fn(&mut CpuAbi) -> &mut u32, stored: u32) {
        self.cpu.eax &= 0xff00;
        *scratch(self.cpu) = stored & 0xffff_0000;
        self.cpu.edx = stored;
        logic_flags(self.cpu, stored);
    }

    fn half(&mut self, pc: u32, at: u32) -> Step<u16> {
        let value = self.get16(pc, at)?;
        low16(&mut self.cpu.eax, value);
        Ok(value)
    }
}

pub(super) fn compare_time_synchronize(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    let message = stack(f.cpu, f.mem, 0x0a_da90, 0xc)?;
    let result = time_synchronize_message::compare();
    let [first, second] = result.times.map(|time| (time as u32, (time >> 32) as u32));
    f.cpu.eax = message;
    f.cpu.edx = message.wrapping_add(8);
    f.cpu.ecx = first.0;
    logic_flags(f.cpu, first.0);
    f.put(0x0a_da9a, f.cpu.edx, first.0)?;
    f.put(0x0a_da9c, f.cpu.edx.wrapping_add(4), first.1)?;
    f.cpu.eax = message.wrapping_add(0x10);
    f.cpu.ecx = second.0;
    logic_flags(f.cpu, second.0);
    f.put(0x0a_daa5, f.cpu.eax, second.0)?;
    f.put(0x0a_daa7, f.cpu.eax.wrapping_add(4), second.1)?;
    set_al(f.cpu, result.same.into());
    f.ret(0x0a_daac, 0xc)
}

/// Characters retail reads between two checks of the count.
const UNROLLED: u32 = 5;

pub(super) fn static_string_length(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    let string = f.cpu.ecx;
    let longest = static_string_length::longest(STRING_CAPACITY);
    f.cpu.eax = zero(f.cpu);
    let length = static_string_length::length(STRING_CAPACITY, |index| -> Step<u8> {
        let place = index % UNROLLED;
        if place == 0 && index != 0 {
            f.cpu.eax = index;
            compare(f.cpu, index, longest);
        }
        let character = f.get8(0x0b_3cf2 + 7 * place, string.wrapping_add(index))?;
        f.cpu.ecx = string.wrapping_add(index + 1);
        f.cpu.edx = f.cpu.edx & !0xff | u32::from(character);
        logic_flags(f.cpu, character as i8 as u32);
        Ok(character)
    })?;
    let counted = f.cpu.eax;
    let back = match length - counted {
        0 => 0x0b_3d2d,
        1 => {
            inc_flags(f.cpu, counted);
            0x0b_3d21
        }
        UNROLLED => {
            compare(f.cpu, length, longest);
            0x0b_3d1f
        }
        rest => {
            add_flags(f.cpu, counted, rest);
            0x0b_3d1d + 4 * rest
        }
    };
    f.cpu.eax = length;
    f.ret(back, 0)
}

impl ErrorConditions for Frame<'_> {
    type Error = GuestFault;

    fn service_error(&mut self, pair: u32) -> Step<u32> {
        let error = self.get(0x0b_4a27, ERROR_CONDITIONS + 8 * pair)?;
        compare(self.cpu, error, self.cpu.edx);
        Ok(error)
    }

    fn condition(&mut self, pair: u32) -> Step<u32> {
        self.get(0x0b_4a37, ERROR_CONDITIONS + 8 * pair + 4)
    }

    fn next_pair(&mut self, pair: u32) {
        self.cpu.ecx = pair + 1;
        compare(self.cpu, pair + 1, MAPPED_ERRORS);
    }
}

pub(super) fn online_error_condition(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    f.cpu.eax = UNMAPPED_CONDITION;
    f.cpu.ecx = zero(f.cpu);
    let error = f.cpu.edx;
    let back = match online_error_conditions::mapped_condition(&mut f, error)? {
        Some(condition) => {
            f.cpu.eax = condition;
            0x0b_4a3e
        }
        None => 0x0b_4a36,
    };
    f.ret(back, 0)
}

impl ReportedAttributes for Frame<'_> {
    type Error = GuestFault;

    fn clear(&mut self, attribute: u32) -> Step {
        const PCS: [u32; 7] = [
            0x0b_4a45, 0x0b_4a47, 0x0b_4a4a, 0x0b_4a4d, 0x0b_4a50, 0x0b_4a53, 0x0b_4a56,
        ];
        let at = self.cpu.esi.wrapping_add(4 * attribute);
        self.put(PCS[attribute as usize], at, 0)
    }

    fn reported(&mut self, attribute: u32) -> Step<u32> {
        const PCS: [u32; 7] = [
            0x0b_4a59, 0x0b_4a5d, 0x0b_4a63, 0x0b_4a69, 0x0b_4a6f, 0x0b_4a75, 0x0b_4a7b,
        ];
        let at = self.cpu.ecx.wrapping_add(8 * attribute);
        let value = self.get(PCS[attribute as usize], at)?;
        if attribute + 1 == matchmaking_attributes::REPORTED_ATTRIBUTES {
            self.cpu.ecx = value;
        } else {
            self.cpu.edx = value;
        }
        Ok(value)
    }

    fn store(&mut self, attribute: u32, value: u32) -> Step {
        const PCS: [u32; 7] = [
            0x0b_4a5b, 0x0b_4a60, 0x0b_4a66, 0x0b_4a6c, 0x0b_4a72, 0x0b_4a78, 0x0b_4a7e,
        ];
        let at = self.cpu.eax.wrapping_add(4 * attribute);
        self.put(PCS[attribute as usize], at, value)
    }
}

pub(super) fn reported_attributes(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    f.cpu.edx = zero(f.cpu);
    f.push(0x0b_4a42, f.cpu.esi)?;
    f.cpu.esi = f.cpu.eax;
    matchmaking_attributes::read_reported(&mut f)?;
    f.cpu.esi = f.pop(0x0b_4a81)?;
    f.ret(0x0b_4a82, 0)
}

struct Search<'a> {
    f: Frame<'a>,
    /// Of the parameter begun last.
    restriction: Restriction,
}

impl Search<'_> {
    /// The instruction for the last parameter's restriction.
    fn pick(&self, value: u32, any: u32) -> u32 {
        match self.restriction {
            Restriction::Value => value,
            Restriction::Any => any,
        }
    }

    fn at(&self, parameter: u32, offset: u32) -> u32 {
        self.f.cpu.ecx.wrapping_add(ATTRIBUTE * parameter + offset)
    }
}

impl SearchParameters for Search<'_> {
    type Error = GuestFault;

    fn required(&mut self, parameter: u32) -> Step<i32> {
        let at = self.f.cpu.esi.wrapping_add(4 * parameter);
        self.f.number(0x0b_4a98 + 0xf * parameter, at)
    }

    fn has_optional(&mut self, parameter: u32) -> Step<bool> {
        let f = &mut self.f;
        if parameter == 2 {
            let given = f.mark(0x0b_4ab1, f.cpu.esi.wrapping_add(8))?;
            f.push(0x0b_4ab4, f.cpu.edi)?;
            f.cpu.edi = Restriction::Any.data_type();
            Ok(given)
        } else {
            f.mark(0x0b_4ad7, f.cpu.esi.wrapping_add(0x10))
        }
    }

    fn optional(&mut self, parameter: u32) -> Step<i32> {
        let step = parameter - 2;
        let at = self.f.cpu.esi.wrapping_add(0xc + 8 * step);
        self.f.number(0x0b_4abf + 0x20 * step, at)
    }

    fn has_level(&mut self, candidate: i32) -> Step<bool> {
        let pc = if candidate == TOP_LEVEL {
            0x0b_4b29
        } else {
            0x0b_4b00
        };
        self.f.mark(pc, self.f.cpu.esi.wrapping_add(0x18))
    }

    fn level(&mut self, candidate: i32) -> Step<i32> {
        let pc = if candidate == TOP_LEVEL {
            0x0b_4b2e
        } else {
            0x0b_4b05
        };
        let level = self.f.get(pc, self.f.cpu.esi.wrapping_add(0x1c))?;
        compare(self.f.cpu, level, candidate as u32);
        Ok(level as i32)
    }

    fn begin(&mut self, parameter: u32, restriction: Restriction) -> Step {
        self.restriction = restriction;
        let at = self.at(parameter, 0);
        let data_type = restriction.data_type();
        match parameter {
            0 | 1 => {
                let pc = 0x0b_4a93 + 0xe * parameter;
                self.f.put(pc, at, data_type)?;
                self.f.put(pc + 2 + parameter, at.wrapping_add(4), 0)
            }
            2 | 3 => {
                let pc = self.pick(0x0b_4abc, 0x0b_4acb) + 0x20 * (parameter - 2);
                self.f.put(pc, at, data_type)
            }
            11 if restriction == Restriction::Value => {
                self.f.cpu.edi = self.f.pop(0x0b_4b34)?;
                self.f.put(0x0b_4b35, at, data_type)
            }
            11 => {
                self.f.put(0x0b_4b58, at, data_type)?;
                self.f.cpu.edi = self.f.pop(0x0b_4b5e)?;
                Ok(())
            }
            _ => {
                let pc = self.pick(0x0b_4b0a, 0x0b_4b15);
                self.f.put(pc, at, data_type)
            }
        }
    }

    fn finish(&mut self, parameter: u32, value: i64) -> Step {
        let (low, high) = (value as u32, (value >> 32) as u32);
        let [changed, low_at, high_at] = [4, 8, 0xc].map(|offset| self.at(parameter, offset));
        match parameter {
            0 | 1 => {
                let pc = 0x0b_4a9b + 0x10 * parameter;
                self.f.put(pc, low_at, low)?;
                self.f.put(pc + 3, high_at, high)
            }
            2 | 3 => {
                let step = 0x20 * (parameter - 2);
                let pc = self.pick(0x0b_4ac3, 0x0b_4ace) + step;
                self.f.put(pc, low_at, low)?;
                self.f.put(pc + 3, high_at, high)?;
                self.f.put(0x0b_4ad4 + step, changed, 0)?;
                if parameter == 3 {
                    self.f.cpu.edx = 1;
                    self.f.cpu.eax = self.at(4, 8);
                }
                Ok(())
            }
            11 => {
                let stores = match self.restriction {
                    Restriction::Value => [
                        (0x0b_4b3b, high_at, high),
                        (0x0b_4b41, changed, 0),
                        (0x0b_4b47, low_at, low),
                    ],
                    Restriction::Any => [
                        (0x0b_4b5f, low_at, low),
                        (0x0b_4b65, high_at, high),
                        (0x0b_4b6b, changed, 0),
                    ],
                };
                for (pc, at, value) in stores {
                    self.f.put(pc, at, value)?;
                }
                Ok(())
            }
            _ => {
                self.f.put(self.pick(0x0b_4b0d, 0x0b_4b18), low_at, low)?;
                self.f.put(0x0b_4b1a, high_at, high)?;
                self.f.put(0x0b_4b1d, changed, 0)?;
                self.f.cpu.eax = self.f.cpu.eax.wrapping_add(ATTRIBUTE);
                self.f.cpu.edx += 1;
                compare(self.f.cpu, self.f.cpu.edx, TOP_LEVEL as u32);
                Ok(())
            }
        }
    }
}

pub(super) fn search_parameters(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    f.push(0x0b_4a90, f.cpu.ebx)?;
    f.cpu.ebx = zero(f.cpu);
    let mut search = Search {
        f,
        restriction: Restriction::Any,
    };
    let count = matchmaking_attributes::build_search(&mut search)?;
    let end = search.pick(0x0b_4b56, 0x0b_4b76);
    let mut f = search.f;
    f.cpu.eax = count;
    f.cpu.ebx = f.pop(end)?;
    f.ret(end + 1, 0)
}

/// Where retail handles one session attribute.
struct AttributeCode {
    identifier: u32,
    changed: u32,
    source: u32,
    low: u32,
    high: u32,
}

const fn code(identifier: u32, changed: u32, source: u32, low: u32, high: u32) -> AttributeCode {
    AttributeCode {
        identifier,
        changed,
        source,
        low,
        high,
    }
}

const SESSION_CODE: [AttributeCode; 15] = [
    code(0x0b_4b9b, 0x0b_4b9d, 0x0b_4ba0, 0x0b_4ba3, 0x0b_4ba6),
    code(0x0b_4ba9, 0x0b_4bb0, 0x0b_4bb3, 0x0b_4bb7, 0x0b_4bba),
    code(0x0b_4bbd, 0x0b_4bc4, 0x0b_4bc7, 0x0b_4bcb, 0x0b_4bce),
    code(0x0b_4bd1, 0x0b_4bd8, 0x0b_4bdb, 0x0b_4bdf, 0x0b_4be2),
    code(0x0b_4be5, 0x0b_4bec, 0x0b_4bef, 0x0b_4bf3, 0x0b_4bf6),
    code(0x0b_4bf9, 0x0b_4c00, 0x0b_4c03, 0x0b_4c07, 0x0b_4c0a),
    code(0x0b_4c0d, 0x0b_4c14, 0x0b_4c17, 0x0b_4c1a, 0x0b_4c1d),
    code(0x0b_4c24, 0x0b_4c2b, 0x0b_4c2e, 0x0b_4c34, 0x0b_4c37),
    code(0x0b_4c3a, 0x0b_4c44, 0x0b_4c4a, 0x0b_4c52, 0x0b_4c58),
    code(0x0b_4c5e, 0x0b_4c68, 0x0b_4c6e, 0x0b_4c77, 0x0b_4c7d),
    code(0x0b_4c83, 0x0b_4c8d, 0x0b_4c93, 0x0b_4c9c, 0x0b_4ca2),
    code(0x0b_4ca8, 0x0b_4cb2, 0x0b_4cb8, 0x0b_4cc1, 0x0b_4cc7),
    code(0x0b_4ccd, 0x0b_4cd7, 0x0b_4cdd, 0x0b_4ce6, 0x0b_4cec),
    code(0x0b_4cf2, 0x0b_4cfc, 0x0b_4d02, 0x0b_4d0b, 0x0b_4d11),
    code(0x0b_4d17, 0x0b_4d21, 0x0b_4d27, 0x0b_4d34, 0x0b_4d3a),
];

struct Session<'a>(Frame<'a>);

impl Session<'_> {
    fn at(&self, attribute: u32, offset: u32) -> u32 {
        self.0.cpu.esi.wrapping_add(ATTRIBUTE * attribute + offset)
    }
}

impl SessionAttributes for Session<'_> {
    type Error = GuestFault;

    fn begin_clear(&mut self, bytes: u32, words: u32) -> Step {
        let f = &mut self.0;
        f.cpu.eax = 0;
        f.cpu.edx = bytes;
        shr(f.cpu, bytes, 2);
        f.cpu.ecx = words;
        f.push(0x0b_4b8a, f.cpu.edi)?;
        f.cpu.edi = f.cpu.esi;
        Ok(())
    }

    fn clear_word(&mut self, left: u32) -> Step {
        let f = &mut self.0;
        f.put(0x0b_4b8d, f.cpu.edi, 0)?;
        f.cpu.edi = f.cpu.edi.wrapping_add(string_step(f.cpu));
        f.cpu.ecx = left;
        Ok(())
    }

    fn end_clear(&mut self) {
        // No odd bytes are left over.
        logic_flags(self.0.cpu, 0);
        self.0.cpu.ecx = 1;
    }

    fn begin(&mut self, attribute: u32, identifier: u32) -> Step {
        let code = &SESSION_CODE[attribute as usize];
        self.0
            .put(code.identifier, self.at(attribute, 0), identifier)?;
        self.0.put(code.changed, self.at(attribute, 4), 1)
    }

    fn advertised(&mut self, attribute: u32, word: u32) -> Step<u32> {
        let pc = SESSION_CODE[attribute as usize].source;
        self.0.get(pc, self.0.cpu.ebx.wrapping_add(4 * word))
    }

    fn finish(&mut self, attribute: u32, value: AttributeValue) -> Step {
        let integer = value.integer();
        let (low, high) = (integer as u32, (integer >> 32) as u32);
        let cpu = &mut *self.0.cpu;
        cpu.eax = low;
        match value {
            // The high word is stored as an immediate.
            AttributeValue::Flags(_) => {}
            AttributeValue::Number(_) => cpu.edx = high,
            AttributeValue::Flag(_) => {
                logic_flags(cpu, low);
                cpu.edx = high;
            }
            AttributeValue::AnyFlag(_) => {
                compare(cpu, 0, low.wrapping_neg());
                cpu.edx = high;
            }
        }
        let code = &SESSION_CODE[attribute as usize];
        self.0.put(code.low, self.at(attribute, 8), low)?;
        self.0.put(code.high, self.at(attribute, 0xc), high)
    }
}

pub(super) fn session_attributes(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut session = Session(Frame { cpu, mem });
    let room = session.0.cpu.ecx;
    let count = matchmaking_attributes::build_session(&mut session, room)?;
    let mut f = session.0;
    f.cpu.eax = count;
    f.cpu.edi = f.pop(0x0b_4d45)?;
    f.ret(0x0b_4d46, 0)
}

pub(super) fn platform_socket_option(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    let option = f.get16(0x0b_4da0, f.cpu.esp.wrapping_add(4))? as i16;
    let index = option as u32;
    f.cpu.eax = index;
    compare(f.cpu, index, 5);
    let back = match socket_options::platform_option(option) {
        Some(platform) => {
            // The case's address, which only chooses the code to run.
            f.get(0x0b_4daa, OPTION_CASES + 4 * index)?;
            f.cpu.eax = platform;
            0x0b_4db6 + 8 * index
        }
        None => {
            f.cpu.eax = u32::MAX;
            logic_flags(f.cpu, u32::MAX);
            0x0b_4de4
        }
    };
    f.ret(back, 4)
}

struct ToSocket<'a>(Frame<'a>);

impl AddressCopy for ToSocket<'_> {
    type Error = GuestFault;

    fn ipv4(&mut self) -> Step<u32> {
        self.0.cpu.eax = self.0.get(0x0b_551f, self.0.cpu.esi)?;
        Ok(self.0.cpu.eax)
    }

    fn store_ipv4(&mut self, address: u32) -> Step {
        self.0.leave_ipv4(|cpu| &mut cpu.ebx, address);
        let at = self.0.cpu.ecx.wrapping_add(4);
        self.0.put(0x0b_5544, at, address)
    }

    fn group(&mut self, group: u32) -> Step<u16> {
        let pc = if group == 0 {
            0x0b_5493
        } else {
            0x0b_5492 + 0xe * group
        };
        let at = self.0.cpu.esi.wrapping_add(2 * group);
        self.0.half(pc, at)
    }

    fn store_group(&mut self, group: u32, value: u16) -> Step {
        low16(&mut self.0.cpu.edx, value);
        let at = self.0.cpu.ecx.wrapping_add(8 + 2 * group);
        self.0.put16(0x0b_549c + 0xe * group, at, value)
    }

    fn port(&mut self, family: Family) -> Step<u16> {
        let pc = match family {
            Family::V4 => 0x0b_5547,
            Family::V6 => 0x0b_5502,
        };
        let at = self.0.cpu.esi.wrapping_add(0x10);
        self.0.half(pc, at)
    }

    fn store_port(&mut self, family: Family, port: u16) -> Step {
        let f = &mut self.0;
        low16(&mut f.cpu.edx, port);
        let (port_pc, length_pc) = match family {
            Family::V4 => {
                f.cpu.ebx = f.pop(0x0b_5551)?;
                (0x0b_5554, 0x0b_5558)
            }
            Family::V6 => (0x0b_550e, 0x0b_5512),
        };
        set_al(f.cpu, 1);
        f.put16(port_pc, f.cpu.ecx.wrapping_add(2), port)?;
        f.put(length_pc, f.cpu.edi, family.socket_length())
    }
}

impl SocketAddressCopy for ToSocket<'_> {
    fn clear_socket_length(&mut self) -> Step {
        self.0.put(0x0b_5470, self.0.cpu.edi, 0)
    }

    fn address_length(&mut self) -> Step<i16> {
        let f = &mut self.0;
        let length = f.get16(0x0b_5476, f.cpu.esi.wrapping_add(0x12))? as i16;
        f.cpu.edx = length as u32;
        set_al(f.cpu, 0);
        let v4 = Family::V4.address_length();
        let checked = if f.cpu.edx == u32::from(v4) {
            v4
        } else {
            Family::V6.address_length()
        };
        compare(f.cpu, f.cpu.edx, checked.into());
        Ok(length)
    }

    fn store_family(&mut self, family: Family) -> Step {
        let f = &mut self.0;
        let pc = match family {
            Family::V4 => {
                f.push(0x0b_5519, f.cpu.ebx)?;
                0x0b_551a
            }
            Family::V6 => 0x0b_548e,
        };
        f.put16(pc, f.cpu.ecx, family.platform_family())
    }
}

pub(super) fn socket_address(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut copy = ToSocket(Frame { cpu, mem });
    let back = match transport_address::to_socket_address(&mut copy)? {
        Some(Family::V6) => 0x0b_5518,
        Some(Family::V4) | None => 0x0b_555e,
    };
    copy.0.ret(back, 0)
}

struct ToTransport<'a>(Frame<'a>);

impl AddressCopy for ToTransport<'_> {
    type Error = GuestFault;

    fn ipv4(&mut self) -> Step<u32> {
        let f = &mut self.0;
        f.cpu.eax = f.get(0x0b_5607, f.cpu.esi.wrapping_add(4))?;
        f.push(0x0b_560a, f.cpu.edi)?;
        Ok(f.cpu.eax)
    }

    fn store_ipv4(&mut self, address: u32) -> Step {
        self.0.leave_ipv4(|cpu| &mut cpu.edi, address);
        self.0.put(0x0b_562e, self.0.cpu.ecx, address)
    }

    fn group(&mut self, group: u32) -> Step<u16> {
        let pc = if group == 0 {
            0x0b_5581
        } else {
            0x0b_5580 + 0xe * group
        };
        let at = self.0.cpu.esi.wrapping_add(8 + 2 * group);
        self.0.half(pc, at)
    }

    fn store_group(&mut self, group: u32, value: u16) -> Step {
        low16(&mut self.0.cpu.edx, value);
        let pc = if group == 0 {
            0x0b_558b
        } else {
            0x0b_558a + 0xe * group
        };
        let at = self.0.cpu.ecx.wrapping_add(2 * group);
        self.0.put16(pc, at, value)
    }

    fn port(&mut self, family: Family) -> Step<u16> {
        let pc = match family {
            Family::V4 => 0x0b_5630,
            Family::V6 => 0x0b_55f0,
        };
        let at = self.0.cpu.esi.wrapping_add(2);
        self.0.half(pc, at)
    }

    fn store_port(&mut self, family: Family, port: u16) -> Step {
        let f = &mut self.0;
        low16(&mut f.cpu.edx, port);
        let length_at = f.cpu.ecx.wrapping_add(0x12);
        let port_at = f.cpu.ecx.wrapping_add(0x10);
        let port_pc = match family {
            Family::V4 => {
                f.put16(0x0b_563a, length_at, family.address_length())?;
                f.cpu.edi = f.pop(0x0b_5640)?;
                0x0b_5643
            }
            Family::V6 => {
                f.put16(0x0b_55fa, length_at, family.address_length())?;
                0x0b_5602
            }
        };
        set_al(f.cpu, 1);
        f.put16(port_pc, port_at, port)
    }
}

impl TransportAddressCopy for ToTransport<'_> {
    fn clear_word(&mut self, word: u32) -> Step {
        const PCS: [u32; 5] = [0x0b_5572, 0x0b_5574, 0x0b_5577, 0x0b_557a, 0x0b_557d];
        let f = &mut self.0;
        f.cpu.edx = zero(f.cpu);
        f.put(PCS[word as usize], f.cpu.ecx.wrapping_add(4 * word), 0)
    }
}

pub(super) fn transport_address(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut copy = ToTransport(Frame { cpu, mem });
    let cpu = &mut *copy.0.cpu;
    let length = cpu.edx;
    set_al(cpu, 0);
    let v4 = Family::V4.socket_length();
    let checked = if length == v4 {
        v4
    } else {
        Family::V6.socket_length()
    };
    compare(cpu, length, checked);
    let back = match transport_address::to_transport_address(&mut copy, length)? {
        Some(Family::V4) => 0x0b_5647,
        Some(Family::V6) => 0x0b_5606,
        None => 0x0b_5580,
    };
    copy.0.ret(back, 0)
}

#[cfg(test)]
mod tests;
