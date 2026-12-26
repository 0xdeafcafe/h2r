//! Guest frames for the session, endpoint and storage queue owners in
//! `sim_net`: each reads its arguments, runs the owner and writes the results,
//! leaving registers and flags as retail does.

use guest_callback::site::{
    add_flags, byte, dec, imul, inc_flags, logic_flags, pop_at, push_at, read, ret, set_byte,
    stack, sub_flags, test, write, zero,
};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_net::connection_loss::{self, LossReason, LossState};
use sim_net::endpoint_reset::{NETWORK_LINK, SIMULATION_VIEW, SIMULATION_WORLD};
use sim_net::local_user_identifier::{self, IdentifierCopy};
use sim_net::player_status_order::{self, Precedence, StatusKeys};
use sim_net::session_lookup::{
    self, ADDRESS_WORDS, NONCE_WORDS, PeerTable, SecureKeyPart, SecureKeyRecord, SessionSlots,
    SquadList,
};
use sim_net::session_parameters::{
    self, ArbitrationRound, JOIN_DATA_WORDS, RemoteJoinData, StateCompares,
};
use sim_net::storage_requests::{self, EMPTY_QUEUE, REQUESTS, RequestTable};

type Outcome = Result<TransferAbi, GuestFault>;
type Step<T = ()> = Result<T, GuestFault>;

/// The session's state word.
const STATE: u32 = 0x741c;
/// The counter a parameter change advances.
const REVISION: u32 = 0x4978;
const STORAGE_ORDER: u32 = 0x4d_8ba8;
const STORAGE_REQUESTS: u32 = 0x4d_8c28;
const STORAGE_STRIDE: u32 = 0x14;
/// The first local user's identifier.
const LOCAL_IDENTIFIERS: u32 = 0x4c_d905;
const LOCAL_USER_STRIDE: u32 = 0xd0;

struct Frame<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
}

fn low8(register: &mut u32, value: u8) {
    *register = *register & !0xff | u32::from(value);
}
/// `xor al, al`.
fn clear_al(cpu: &mut CpuAbi) {
    logic_flags(cpu, 0);
    low8(&mut cpu.eax, 0);
}

fn inc(cpu: &mut CpuAbi, value: u32) -> u32 {
    inc_flags(cpu, value);
    value.wrapping_add(1)
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

/// How far a string instruction steps.
fn stride(cpu: &CpuAbi) -> u32 {
    if cpu.eflags & 0x400 != 0 {
        4u32.wrapping_neg()
    } else {
        4
    }
}

impl Frame<'_> {
    fn get(&mut self, pc: u32, at: u32) -> Step<u32> {
        read(self.cpu, self.mem, pc, at)
    }

    fn get8(&mut self, pc: u32, at: u32) -> Step<u8> {
        byte(self.cpu, self.mem, pc, at)
    }

    fn put(&mut self, pc: u32, at: u32, value: u32) -> Step {
        write(self.cpu, self.mem, pc, at, value)
    }

    fn put8(&mut self, pc: u32, at: u32, value: u8) -> Step {
        set_byte(self.cpu, self.mem, pc, at, value)
    }

    fn arg(&mut self, pc: u32, offset: u32) -> Step<u32> {
        stack(self.cpu, self.mem, pc, offset)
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

    /// One step of `repe cmpsd`: the dwords at ESI and EDI.
    fn next_words(&mut self, pc: u32) -> Step<(u32, u32)> {
        // A fault restarting REPE CMPSD restores the flags from the
        // preceding XOR, including the undefined auxiliary carry.
        logic_flags(self.cpu, 0);
        let a = self.get(pc, self.cpu.esi)?;
        let b = self.get(pc, self.cpu.edi)?;
        sub_flags(self.cpu, a, b, 32);
        let step = stride(self.cpu);
        self.cpu.esi = self.cpu.esi.wrapping_add(step);
        self.cpu.edi = self.cpu.edi.wrapping_add(step);
        self.cpu.ecx -= 1;
        Ok((a, b))
    }
}

impl SecureKeyRecord for Frame<'_> {
    type Error = GuestFault;

    fn key_session_state(&mut self) -> Step<u32> {
        self.push(0x05_a620, self.cpu.ebp)?;
        self.cpu.ebp = self.get(0x05_a621, self.cpu.ecx.wrapping_add(STATE))?;
        clear_al(self.cpu);
        logic_flags(self.cpu, self.cpu.ebp);
        self.push(0x05_a62b, self.cpu.esi)?;
        self.cpu.esi = self.arg(0x05_a62c, 0xc)?;
        Ok(self.cpu.ebp)
    }

    fn secure_key_held(&mut self) -> Step<u8> {
        let held = self.get8(0x05_a632, self.cpu.ecx.wrapping_add(0x24))?;
        sub_flags(self.cpu, u32::from(held), 0, 8);
        Ok(held)
    }

    fn key_part_wanted(&mut self, part: SecureKeyPart) -> bool {
        let out = match part {
            SecureKeyPart::Identifier => self.cpu.esi,
            SecureKeyPart::Key => self.cpu.edx,
            SecureKeyPart::KeySlot => self.cpu.edi,
            SecureKeyPart::KeyIndex => self.cpu.ebx,
        };
        test(self.cpu, out)
    }

    fn export_key_part(&mut self, part: SecureKeyPart) -> Step {
        let session = self.cpu.ecx;
        match part {
            SecureKeyPart::Identifier => {
                self.cpu.eax = self.get(0x05_a63b, session.wrapping_add(0x1c))?;
                self.put(0x05_a63e, self.cpu.esi, self.cpu.eax)?;
                self.cpu.eax = self.get(0x05_a640, session.wrapping_add(0x20))?;
                self.put(0x05_a643, self.cpu.esi.wrapping_add(4), self.cpu.eax)?;
            }
            SecureKeyPart::Key => {
                let out = self.cpu.edx;
                self.cpu.eax = session.wrapping_add(0x25);
                for (word, from, to) in [
                    (0, 0x05_a64d, 0x05_a64f),
                    (4, 0x05_a651, 0x05_a654),
                    (8, 0x05_a657, 0x05_a65a),
                ] {
                    self.cpu.esi = self.get(from, self.cpu.eax.wrapping_add(word))?;
                    self.put(to, out.wrapping_add(word), self.cpu.esi)?;
                }
                self.cpu.eax = self.get(0x05_a65d, self.cpu.eax.wrapping_add(0xc))?;
                self.put(0x05_a660, out.wrapping_add(0xc), self.cpu.eax)?;
            }
            SecureKeyPart::KeySlot => {
                self.cpu.edx = self.get(0x05_a667, session.wrapping_add(0x38))?;
                self.put(0x05_a66a, self.cpu.edi, self.cpu.edx)?;
            }
            SecureKeyPart::KeyIndex => {
                self.cpu.eax = self.get(0x05_a670, session.wrapping_add(0x3c))?;
                self.put(0x05_a673, self.cpu.ebx, self.cpu.eax)?;
            }
        }
        Ok(())
    }
}

pub(super) fn secure_key(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    if session_lookup::secure_key(&mut f)? {
        low8(&mut f.cpu.eax, 1);
    }
    f.cpu.esi = f.pop(0x05_a677)?;
    f.cpu.ebp = f.pop(0x05_a678)?;
    f.ret(0x05_a679, 4)
}

impl StateCompares for Frame<'_> {
    fn state_compared(&mut self, state: u32, bound: u32) {
        sub_flags(self.cpu, state, bound, 32);
    }
}

impl RemoteJoinData for Frame<'_> {
    type Error = GuestFault;

    fn join_state(&mut self) -> Step<u32> {
        self.cpu.ecx = self.get(0x05_b1a0, self.cpu.edx.wrapping_add(STATE))?;
        clear_al(self.cpu);
        Ok(self.cpu.ecx)
    }

    fn join_data_published(&mut self) -> Step<u8> {
        let published = self.get8(0x05_b1b2, self.cpu.edx.wrapping_add(0x5dd8))?;
        low8(&mut self.cpu.ecx, published);
        logic_flags(self.cpu, published as i8 as u32);
        Ok(published)
    }

    fn copy_join_data(&mut self) -> Step {
        self.push(0x05_b1bc, self.cpu.esi)?;
        self.push(0x05_b1bd, self.cpu.edi)?;
        self.cpu.edi = self.arg(0x05_b1be, 0xc)?;
        self.cpu.esi = self.cpu.edx.wrapping_add(0x5ddc);
        self.cpu.ecx = JOIN_DATA_WORDS;
        while self.cpu.ecx != 0 {
            let word = self.get(0x05_b1cd, self.cpu.esi)?;
            self.put(0x05_b1cd, self.cpu.edi, word)?;
            let step = stride(self.cpu);
            self.cpu.esi = self.cpu.esi.wrapping_add(step);
            self.cpu.edi = self.cpu.edi.wrapping_add(step);
            self.cpu.ecx -= 1;
        }
        self.cpu.edi = self.pop(0x05_b1cf)?;
        low8(&mut self.cpu.eax, 1);
        self.cpu.esi = self.pop(0x05_b1d2)?;
        Ok(())
    }
}

pub(super) fn remote_join_data(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    session_parameters::remote_join_data(&mut f)?;
    f.ret(0x05_b1d3, 4)
}

struct Round<'a> {
    f: Frame<'a>,
    /// Where this path pops and returns.
    exit: (u32, u32),
}

impl StateCompares for Round<'_> {
    fn state_compared(&mut self, state: u32, bound: u32) {
        self.f.state_compared(state, bound);
    }
}

impl ArbitrationRound for Round<'_> {
    type Error = GuestFault;

    fn round_state(&mut self) -> Step<u32> {
        let f = &mut self.f;
        f.push(0x05_c1c0, f.cpu.ecx)?;
        f.cpu.ecx = f.get(0x05_c1c1, f.cpu.edx.wrapping_add(STATE))?;
        clear_al(f.cpu);
        Ok(f.cpu.ecx)
    }

    fn refuse_joining_member(&mut self, state: u32) -> Step {
        self.exit = (0x05_c1ea, 0x05_c1eb);
        self.f.put(0x05_c1e7, self.f.cpu.esp, state)
    }

    fn round_offered(&mut self) -> bool {
        let offered = self.f.cpu.esi != 0;
        low8(&mut self.f.cpu.eax, u8::from(offered));
        logic_flags(self.f.cpu, u32::from(offered));
        offered
    }

    fn set_round_present(&mut self, present: bool) -> Step {
        let at = self.f.cpu.edx.wrapping_add(0x49e8);
        self.f.put8(0x05_c1f3, at, u8::from(present))
    }

    fn copy_offered_first(&mut self) -> Step {
        self.exit = (0x05_c21b, 0x05_c21c);
        let f = &mut self.f;
        f.cpu.eax = f.get(0x05_c1fb, f.cpu.esi)?;
        f.put(0x05_c1fd, f.cpu.edx.wrapping_add(0x49f0), f.cpu.eax)
    }

    fn offered_revision(&mut self) -> Step<u32> {
        let f = &mut self.f;
        f.cpu.eax = f.get(0x05_c203, f.cpu.edx.wrapping_add(REVISION))?;
        Ok(f.cpu.eax)
    }

    fn load_offered_second(&mut self) -> Step {
        let f = &mut self.f;
        f.cpu.ecx = f.get(0x05_c209, f.cpu.esi.wrapping_add(4))?;
        Ok(())
    }

    fn store_offered_revision(&mut self, old: u32, new: u32) -> Step {
        let f = &mut self.f;
        inc_flags(f.cpu, old);
        f.cpu.eax = new;
        f.put(0x05_c20d, f.cpu.edx.wrapping_add(REVISION), new)
    }

    fn store_offered_second(&mut self) -> Step {
        let f = &mut self.f;
        f.put(0x05_c213, f.cpu.edx.wrapping_add(0x49f4), f.cpu.ecx)
    }

    fn clear_round(&mut self) -> Step {
        let f = &mut self.f;
        f.cpu.eax = zero(f.cpu);
        f.cpu.ecx = f.cpu.edx.wrapping_add(0x49f0);
        f.put(0x05_c225, f.cpu.ecx, f.cpu.eax)?;
        f.put(0x05_c227, f.cpu.ecx.wrapping_add(4), f.cpu.eax)
    }

    fn cleared_revision(&mut self) -> Step<u32> {
        let f = &mut self.f;
        f.get(0x05_c22a, f.cpu.edx.wrapping_add(REVISION))
    }

    fn store_cleared_revision(&mut self, old: u32, new: u32) -> Step {
        let f = &mut self.f;
        f.put(0x05_c22a, f.cpu.edx.wrapping_add(REVISION), new)?;
        inc_flags(f.cpu, old);
        Ok(())
    }
}

pub(super) fn set_round_id(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut round = Round {
        f: Frame { cpu, mem },
        exit: (0x05_c232, 0x05_c233),
    };
    if session_parameters::set_round_id(&mut round)? {
        low8(&mut round.f.cpu.eax, 1);
    }
    let (pop, back) = round.exit;
    round.f.cpu.ecx = round.f.pop(pop)?;
    round.f.ret(back, 0)
}

struct Peers<'a> {
    f: Frame<'a>,
    /// Whether EBP, and then the search registers, were saved.
    counted: bool,
    searching: bool,
}

impl PeerTable for Peers<'_> {
    type Error = GuestFault;

    fn peer_session_state(&mut self) -> Step<u32> {
        let f = &mut self.f;
        f.cpu.edx = f.get(0x05_f760, f.cpu.ecx.wrapping_add(STATE))?;
        f.cpu.eax = u32::MAX;
        logic_flags(f.cpu, f.cpu.edx);
        Ok(f.cpu.edx)
    }

    fn membership_version(&mut self) -> Step<u32> {
        let f = &mut self.f;
        let version = f.get(0x05_f76d, f.cpu.ecx.wrapping_add(0x4c))?;
        sub_flags(f.cpu, version, f.cpu.eax, 32);
        Ok(version)
    }

    fn peer_count(&mut self) -> Step<i32> {
        let f = &mut self.f;
        f.push(0x05_f772, f.cpu.ebp)?;
        self.counted = true;
        f.cpu.ebp = f.get(0x05_f773, f.cpu.ecx.wrapping_add(0x54))?;
        f.cpu.edx = zero(f.cpu);
        logic_flags(f.cpu, f.cpu.ebp);
        Ok(f.cpu.ebp as i32)
    }

    fn begin_peer_search(&mut self) -> Step {
        let f = &mut self.f;
        f.push(0x05_f77c, f.cpu.ebx)?;
        f.push(0x05_f77d, f.cpu.esi)?;
        f.cpu.ebx = f.cpu.ecx.wrapping_add(0x58);
        f.push(0x05_f781, f.cpu.edi)?;
        self.searching = true;
        Ok(())
    }

    fn begin_address_compare(&mut self, _: u32) -> Step {
        let f = &mut self.f;
        f.cpu.esi = f.arg(0x05_f782, 0x14)?;
        f.cpu.ecx = ADDRESS_WORDS;
        f.cpu.edi = f.cpu.ebx;
        f.cpu.eax = zero(f.cpu);
        Ok(())
    }

    fn address_words(&mut self, _: u32) -> Step<(u32, u32)> {
        self.f.next_words(0x05_f78f)
    }

    fn next_peer(&mut self, _: u32) {
        let cpu = &mut *self.f.cpu;
        cpu.edx = inc(cpu, cpu.edx);
        cpu.ebx = add(cpu, cpu.ebx, 0x10c);
        sub_flags(cpu, cpu.edx, cpu.ebp, 32);
    }
}

pub(super) fn peer_by_address(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut peers = Peers {
        f: Frame { cpu, mem },
        counted: false,
        searching: false,
    };
    let found = session_lookup::peer_by_address(&mut peers)?;
    let Peers {
        mut f,
        counted,
        searching,
    } = peers;
    if found.is_some() {
        f.cpu.edi = f.pop(0x05_f7a8)?;
        f.cpu.esi = f.pop(0x05_f7a9)?;
        f.cpu.eax = f.cpu.edx;
        f.cpu.ebx = f.pop(0x05_f7ac)?;
        f.cpu.ebp = f.pop(0x05_f7ad)?;
        f.ret(0x05_f7ae, 4)
    } else if searching {
        f.cpu.edi = f.pop(0x05_f79e)?;
        f.cpu.esi = f.pop(0x05_f79f)?;
        f.cpu.ebx = f.pop(0x05_f7a0)?;
        logic_flags(f.cpu, u32::MAX);
        f.cpu.eax = u32::MAX;
        f.cpu.ebp = f.pop(0x05_f7a4)?;
        f.ret(0x05_f7a5, 4)
    } else {
        if counted {
            f.cpu.ebp = f.pop(0x05_f7ad)?;
        }
        f.ret(0x05_f7ae, 4)
    }
}

struct Squads<'a> {
    f: Frame<'a>,
    /// Whether the search registers were saved.
    searching: bool,
}

impl SquadList for Squads<'_> {
    type Error = GuestFault;

    fn squad_count(&mut self) -> Step<i32> {
        let f = &mut self.f;
        f.push(0x06_32e0, f.cpu.ebx)?;
        f.push(0x06_32e1, f.cpu.ebp)?;
        f.cpu.ebp = f.arg(0x06_32e2, 0xc)?;
        f.cpu.ebx = f.get(0x06_32e6, f.cpu.ebp)?;
        f.cpu.eax = u32::MAX;
        f.cpu.edx = zero(f.cpu);
        logic_flags(f.cpu, f.cpu.ebx);
        f.put(0x06_32f0, f.cpu.esp.wrapping_add(0xc), f.cpu.eax)?;
        Ok(f.cpu.ebx as i32)
    }

    fn begin_squad_search(&mut self) -> Step {
        let f = &mut self.f;
        f.push(0x06_32f6, f.cpu.esi)?;
        f.cpu.ebp = add(f.cpu, f.cpu.ebp, 4);
        f.push(0x06_32fa, f.cpu.edi)?;
        self.searching = true;
        Ok(())
    }

    fn begin_nonce_compare(&mut self, _: u32) -> Step {
        let f = &mut self.f;
        sub_flags(f.cpu, f.cpu.eax, u32::MAX, 32);
        f.cpu.edi = f.arg(0x06_3305, 0x18)?;
        f.cpu.ecx = NONCE_WORDS;
        f.cpu.esi = f.cpu.ebp;
        f.cpu.eax = zero(f.cpu);
        Ok(())
    }

    fn nonce_words(&mut self, _: u32) -> Step<(u32, u32)> {
        self.f.next_words(0x06_3312)
    }

    fn record_squad(&mut self, _: u32) -> Step {
        let f = &mut self.f;
        f.cpu.eax = f.cpu.edx;
        f.put(0x06_3318, f.cpu.esp.wrapping_add(0x14), f.cpu.eax)
    }

    fn reload_squad(&mut self) -> Step {
        let f = &mut self.f;
        f.cpu.eax = f.arg(0x06_331e, 0x14)?;
        Ok(())
    }

    fn next_squad(&mut self, _: u32) {
        let cpu = &mut *self.f.cpu;
        cpu.edx = inc(cpu, cpu.edx);
        cpu.ebp = add(cpu, cpu.ebp, 8);
        sub_flags(cpu, cpu.edx, cpu.ebx, 32);
    }

    fn squad_search_stopped(&mut self) {
        let cpu = &mut *self.f.cpu;
        sub_flags(cpu, cpu.eax, u32::MAX, 32);
    }
}

pub(super) fn squad_by_nonce(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut squads = Squads {
        f: Frame { cpu, mem },
        searching: false,
    };
    session_lookup::squad_by_nonce(&mut squads)?;
    let Squads { mut f, searching } = squads;
    if searching {
        f.cpu.edi = f.pop(0x06_332a)?;
        f.cpu.esi = f.pop(0x06_332b)?;
    }
    f.cpu.ebp = f.pop(0x06_332c)?;
    f.cpu.ebx = f.pop(0x06_332d)?;
    f.ret(0x06_332e, 8)
}

impl IdentifierCopy for Frame<'_> {
    type Error = GuestFault;

    fn copy_identifier_word(&mut self, word: u32) -> Step {
        match word {
            0 => {
                self.cpu.edx = self.get(0x06_4820, self.cpu.ecx)?;
                self.cpu.eax = imul(self.cpu, self.cpu.eax, LOCAL_USER_STRIDE);
                self.cpu.eax = add(self.cpu, self.cpu.eax, LOCAL_IDENTIFIERS);
                self.put(0x06_482d, self.cpu.eax, self.cpu.edx)
            }
            1 => {
                self.cpu.edx = self.get(0x06_482f, self.cpu.ecx.wrapping_add(4))?;
                self.put(0x06_4832, self.cpu.eax.wrapping_add(4), self.cpu.edx)
            }
            _ => {
                self.cpu.ecx = self.get(0x06_4835, self.cpu.ecx.wrapping_add(8))?;
                self.put(0x06_4838, self.cpu.eax.wrapping_add(8), self.cpu.ecx)
            }
        }
    }
}

pub(super) fn set_local_identifier(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    local_user_identifier::set_identifier(&mut f)?;
    f.ret(0x06_483b, 0)
}

impl StatusKeys for Frame<'_> {
    type Error = GuestFault;

    fn status_keys(&mut self, index: u32) -> Step<(i32, i32)> {
        match index {
            2 => {
                self.cpu.edx = self.arg(0x06_4d30, 4)?;
                self.cpu.eax = self.get(0x06_4d34, self.cpu.edx.wrapping_add(8))?;
                self.push(0x06_4d37, self.cpu.esi)?;
                self.cpu.esi = self.arg(0x06_4d38, 0xc)?;
                self.cpu.ecx = self.get(0x06_4d3c, self.cpu.esi.wrapping_add(8))?;
            }
            1 => {
                self.cpu.eax = self.get(0x06_4d51, self.cpu.edx.wrapping_add(4))?;
                self.cpu.ecx = self.get(0x06_4d54, self.cpu.esi.wrapping_add(4))?;
            }
            _ => {
                self.cpu.eax = self.get(0x06_4d5d, self.cpu.edx)?;
                self.cpu.ecx = self.get(0x06_4d5f, self.cpu.esi)?;
            }
        }
        sub_flags(self.cpu, self.cpu.eax, self.cpu.ecx, 32);
        Ok((self.cpu.eax as i32, self.cpu.ecx as i32))
    }
}

pub(super) fn status_precedes(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    let (pop, back) = match player_status_order::status_precedes(&mut f)? {
        Precedence::Before => {
            low8(&mut f.cpu.eax, 1);
            (0x06_4d45, 0x06_4d46)
        }
        Precedence::After => {
            clear_al(f.cpu);
            (0x06_4d4d, 0x06_4d4e)
        }
        Precedence::LastKey(greater) => {
            low8(&mut f.cpu.eax, u8::from(greater));
            (0x06_4d68, 0x06_4d69)
        }
    };
    f.cpu.esi = f.pop(pop)?;
    f.ret(back, 0xc)
}

impl SessionSlots for Frame<'_> {
    type Error = GuestFault;

    fn begin_session_search(&mut self) -> Step {
        sub_flags(self.cpu, self.cpu.esp, 8, 32);
        self.cpu.esp = self.cpu.esp.wrapping_sub(8);
        self.push(0x07_5803, self.cpu.ebp)?;
        self.cpu.ebp = self.arg(0x07_5804, 0x10)?;
        self.push(0x07_5808, self.cpu.esi)?;
        self.push(0x07_5809, self.cpu.edi)?;
        self.cpu.edx = zero(self.cpu);
        Ok(())
    }

    fn session_at(&mut self, _: u32) -> Step<u32> {
        let at = self.cpu.ebx.wrapping_add(self.cpu.edx.wrapping_mul(4));
        self.cpu.ecx = self.get(0x07_5810, at)?;
        logic_flags(self.cpu, self.cpu.ecx);
        Ok(self.cpu.ecx)
    }

    fn session_state(&mut self, _: u32) -> Step<u32> {
        self.cpu.eax = self.get(0x07_5817, self.cpu.ecx.wrapping_add(STATE))?;
        logic_flags(self.cpu, self.cpu.eax);
        Ok(self.cpu.eax)
    }

    fn session_key_flag(&mut self, _: u32) -> Step<u8> {
        let held = self.get8(0x07_5821, self.cpu.ecx.wrapping_add(0x24))?;
        low8(&mut self.cpu.eax, held);
        logic_flags(self.cpu, held as i8 as u32);
        Ok(held)
    }

    fn begin_identifier_compare(&mut self, _: u32) -> Step {
        self.cpu.eax = self.get(0x07_5828, self.cpu.ecx.wrapping_add(0x1c))?;
        self.cpu.ecx = self.get(0x07_582b, self.cpu.ecx.wrapping_add(0x20))?;
        self.put(0x07_582e, self.cpu.esp.wrapping_add(0xc), self.cpu.eax)?;
        self.put(0x07_5832, self.cpu.esp.wrapping_add(0x10), self.cpu.ecx)?;
        self.cpu.ecx = session_lookup::IDENTIFIER_WORDS;
        self.cpu.edi = self.cpu.ebp;
        self.cpu.esi = self.cpu.esp.wrapping_add(0xc);
        self.cpu.eax = zero(self.cpu);
        Ok(())
    }

    fn identifier_words(&mut self, _: u32) -> Step<(u32, u32)> {
        self.next_words(0x07_5843)
    }

    fn next_session(&mut self, _: u32) {
        self.cpu.edx = inc(self.cpu, self.cpu.edx);
        sub_flags(self.cpu, self.cpu.edx, session_lookup::SESSION_SLOTS, 32);
    }
}

pub(super) fn session_by_identifier(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    let back = if session_lookup::session_by_identifier(&mut f)?.is_some() {
        let at = f.cpu.ebx.wrapping_add(f.cpu.edx.wrapping_mul(4));
        f.cpu.eax = f.get(0x07_5858, at)?;
        f.cpu.edi = f.pop(0x07_585b)?;
        f.cpu.esi = f.pop(0x07_585c)?;
        f.cpu.ebp = f.pop(0x07_585d)?;
        0x07_5861
    } else {
        f.cpu.edi = f.pop(0x07_584d)?;
        f.cpu.esi = f.pop(0x07_584e)?;
        f.cpu.eax = zero(f.cpu);
        f.cpu.ebp = f.pop(0x07_5851)?;
        0x07_5855
    };
    f.cpu.esp = add(f.cpu, f.cpu.esp, 8);
    f.ret(back, 4)
}

pub(super) fn reset_network_link(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    let link = NETWORK_LINK;
    let base = f.cpu.eax;
    let at = |offset: u32| base.wrapping_add(offset);
    let [w0, w1, w2, w3] = link.windows;
    f.cpu.xmm[0] = [0; 16];
    f.put(0x08_1313, at(0x24c), w0.rate.to_bits())?;
    f.cpu.ecx = zero(f.cpu);
    for (pc, offset, value) in [
        (0x08_131d, 0x244, w0.count),
        (0x08_1323, 0x248, w0.bytes),
        (0x08_1329, 0x31c, w1.count),
        (0x08_132f, 0x320, w1.bytes),
        (0x08_1335, 0x324, w1.rate.to_bits()),
        (0x08_133d, 0x3f4, w2.count),
        (0x08_1343, 0x3f8, w2.bytes),
        (0x08_1349, 0x3fc, w2.rate.to_bits()),
        (0x08_1351, 0x4cc, w3.count),
        (0x08_1357, 0x4d0, w3.bytes),
        (0x08_135d, 0x4d4, w3.rate.to_bits()),
    ] {
        f.put(pc, at(offset), value)?;
    }
    f.push(0x08_1365, f.cpu.esi)?;
    f.put8(0x08_1366, at(0), u8::from(link.open))?;
    f.put(0x08_1368, at(4), link.socket)?;
    f.put8(0x08_136b, at(8), u8::from(link.connected))?;
    f.cpu.edx = zero(f.cpu);
    f.cpu.esi = at(0xc);
    for (pc, offset, value) in [
        (0x08_1373, 0xc, link.address[0]),
        (0x08_1375, 0x10, link.address[1]),
        (0x08_1378, 0x14, link.address[2]),
        (0x08_137b, 0x18, link.address[3]),
        (0x08_137e, 0x20, link.handles[1]),
        (0x08_1381, 0x1c, link.handles[0]),
    ] {
        f.put(pc, at(offset), value)?;
    }
    f.cpu.esi = f.pop(0x08_1384)?;
    f.ret(0x08_1385, 0)
}

struct Endpoint<'a> {
    f: Frame<'a>,
    /// Both endpoints' bodies have the same layout from their entry.
    entry: u32,
}

impl LossState for Endpoint<'_> {
    type Error = GuestFault;

    fn endpoint_open(&mut self) -> Step<u8> {
        let f = &mut self.f;
        let open = f.get8(self.entry, f.cpu.ecx.wrapping_add(4))?;
        low8(&mut f.cpu.edx, open);
        clear_al(f.cpu);
        logic_flags(f.cpu, open as i8 as u32);
        Ok(open)
    }

    fn endpoint_lost(&mut self) -> Step<u8> {
        let f = &mut self.f;
        let lost = f.get8(self.entry + 9, f.cpu.ecx.wrapping_add(5))?;
        low8(&mut f.cpu.edx, lost);
        logic_flags(f.cpu, lost as i8 as u32);
        Ok(lost)
    }

    fn loss_reason_wanted(&mut self) -> Step<bool> {
        let f = &mut self.f;
        f.cpu.ecx = f.arg(self.entry + 0x10, 4)?;
        low8(&mut f.cpu.eax, 1);
        Ok(test(f.cpu, f.cpu.ecx))
    }

    fn report_loss(&mut self, reason: LossReason) -> Step {
        let f = &mut self.f;
        f.put(self.entry + 0x1a, f.cpu.ecx, reason as u32)
    }
}

fn endpoint_loss(entry: u32, cpu: &mut CpuAbi, mem: &mut Guest, reason: LossReason) -> Outcome {
    let mut endpoint = Endpoint {
        f: Frame { cpu, mem },
        entry,
    };
    connection_loss::connection_lost(&mut endpoint, reason)?;
    endpoint.f.ret(entry + 0x20, 4)
}

pub(super) fn connection_lost(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    endpoint_loss(pc, cpu, mem, LossReason::Connection)
}

pub(super) fn message_queue_lost(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    endpoint_loss(pc, cpu, mem, LossReason::MessageQueue)
}

pub(super) fn reset_simulation_world(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    let world = SIMULATION_WORLD;
    let (player, actor) = (world.player, world.actor);
    let base = f.cpu.eax;
    f.push(0x08_14f0, f.cpu.esi)?;
    f.push(0x08_14f1, f.cpu.edi)?;
    f.push(0x08_14f2, f.cpu.ebx)?;
    logic_flags(f.cpu, u32::MAX);
    f.cpu.edi = player.identifiers[0];
    f.cpu.ecx = base.wrapping_add(0x7c);
    f.cpu.esi = world.players;
    f.cpu.edx = zero(f.cpu);
    f.push(0x08_1500, f.cpu.ebp)?;
    while f.cpu.esi != 0 {
        let at = f.cpu.ecx;
        f.put(0x08_1501, at, player.identifiers[0])?;
        f.put(0x08_1503, at.wrapping_add(4), player.identifiers[1])?;
        f.put(0x08_1506, at.wrapping_add(8), player.identifiers[2])?;
        f.cpu.ebx = zero(f.cpu);
        f.cpu.ebp = at.wrapping_add(0xc);
        f.put(0x08_150e, f.cpu.ebp, player.data[0])?;
        f.put(0x08_1511, f.cpu.ebp.wrapping_add(4), player.data[1])?;
        f.put(0x08_1514, f.cpu.ebp.wrapping_add(8), player.data[2])?;
        f.put(0x08_1517, at.wrapping_add(0x20), player.update)?;
        f.put8(0x08_151a, at.wrapping_add(0x25), player.flags[1])?;
        f.put8(0x08_151d, at.wrapping_add(0x24), player.flags[0])?;
        f.cpu.ecx = add(f.cpu, at, 0x88);
        f.cpu.esi = dec(f.cpu, f.cpu.esi);
    }
    f.cpu.ebp = f.pop(0x08_1529)?;
    f.cpu.ecx = base.wrapping_add(0x8fc);
    f.cpu.esi = world.actors;
    f.cpu.ebx = f.pop(0x08_1535)?;
    while f.cpu.esi != 0 {
        let at = f.cpu.ecx;
        f.put(0x08_1536, at, actor.identifiers[0])?;
        f.put(0x08_1538, at.wrapping_add(4), actor.identifiers[1])?;
        f.put(0x08_153b, at.wrapping_add(8), actor.update)?;
        f.put8(0x08_153e, at.wrapping_add(0xc), actor.flag)?;
        f.cpu.ecx = add(f.cpu, at, 0x90);
        f.cpu.esi = dec(f.cpu, f.cpu.esi);
    }
    f.cpu.edi = f.pop(0x08_154a)?;
    f.put(0x08_154b, base.wrapping_add(8), world.mode)?;
    f.cpu.esi = f.pop(0x08_154e)?;
    f.ret(0x08_154f, 0)
}

pub(super) fn reset_simulation_view(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    let view = SIMULATION_VIEW;
    let base = f.cpu.eax;
    let at = |offset: u32| base.wrapping_add(offset);
    f.push(0x08_1550, f.cpu.esi)?;
    f.cpu.ecx = zero(f.cpu);
    f.put8(0x08_1553, at(0x44), u8::from(view.established))?;
    f.put(0x08_1556, at(0x48), view.channel[0])?;
    f.put(0x08_1559, at(0x4c), view.channel[1])?;
    f.put(0x08_155c, at(0x50), view.channel[2])?;
    f.cpu.edx = zero(f.cpu);
    f.cpu.esi = at(0x54);
    let pcs = [
        0x08_1564, 0x08_1566, 0x08_1569, 0x08_156c, 0x08_156f, 0x08_1572, 0x08_1575, 0x08_1578,
    ];
    for (word, (pc, value)) in (0..).zip(pcs.into_iter().zip(view.statistics)) {
        f.put(pc, at(0x54 + 4 * word), value)?;
    }
    f.put8(0x08_157b, at(0x75), u8::from(view.synchronized))?;
    f.put(0x08_157e, at(0x9c), view.links[0])?;
    f.put(0x08_1584, at(0xa0), view.links[1])?;
    f.cpu.esi = f.pop(0x08_158a)?;
    f.ret(0x08_158b, 0)
}

const REQUESTS_END: u32 = STORAGE_REQUESTS + REQUESTS * STORAGE_STRIDE;

impl RequestTable for Frame<'_> {
    type Error = GuestFault;

    fn begin_requests(&mut self) {
        logic_flags(self.cpu, u32::MAX);
        self.cpu.eax = u32::MAX;
        self.cpu.edx = zero(self.cpu);
        self.cpu.ecx = STORAGE_REQUESTS;
    }

    fn request_state(&mut self, _: u32) -> Step<u32> {
        sub_flags(self.cpu, self.cpu.ecx, REQUESTS_END, 32);
        let state = self.get(0x08_e1f8, self.cpu.ecx)?;
        sub_flags(self.cpu, state, 0, 32);
        Ok(state)
    }

    fn select_request(&mut self, _: u32) {
        self.cpu.eax = self.cpu.edx;
    }

    fn next_request(&mut self, _: u32) {
        self.cpu.edx = inc(self.cpu, self.cpu.edx);
        self.cpu.ecx = add(self.cpu, self.cpu.ecx, STORAGE_STRIDE);
        sub_flags(self.cpu, self.cpu.eax, u32::MAX, 32);
    }

    fn requests_exhausted(&mut self) {
        sub_flags(self.cpu, self.cpu.ecx, REQUESTS_END, 32);
    }
}

pub(super) fn free_storage_request(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    storage_requests::free_request(&mut f)?;
    f.ret(0x08_e207, 0)
}

pub(super) fn clear_storage_queue(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut f = Frame { cpu, mem };
    let empty = EMPTY_QUEUE;
    f.push(0x08_e210, f.cpu.edi)?;
    logic_flags(f.cpu, u32::MAX);
    f.cpu.eax = empty.order;
    f.cpu.ecx = REQUESTS;
    f.cpu.edi = STORAGE_ORDER;
    while f.cpu.ecx != 0 {
        f.put(0x08_e21e, f.cpu.edi, f.cpu.eax)?;
        f.cpu.edi = f.cpu.edi.wrapping_add(stride(f.cpu));
        f.cpu.ecx -= 1;
    }
    // ECX walks each request's second word.
    f.cpu.ecx = STORAGE_REQUESTS + 8;
    f.cpu.edx = zero(f.cpu);
    f.cpu.edi = f.pop(0x08_e227)?;
    let end = STORAGE_REQUESTS + 8 + REQUESTS * STORAGE_STRIDE;
    while f.cpu.ecx < end {
        let at = f.cpu.ecx;
        f.put(0x08_e228, at.wrapping_sub(8), empty.state)?;
        f.put(0x08_e22b, at.wrapping_sub(4), empty.handle)?;
        f.put(0x08_e22e, at, empty.data[0])?;
        f.put(0x08_e230, at.wrapping_add(4), empty.data[1])?;
        f.cpu.ecx = add(f.cpu, at, STORAGE_STRIDE);
        sub_flags(f.cpu, f.cpu.ecx, end, 32);
    }
    f.ret(0x08_e23e, 0)
}

#[cfg(test)]
mod tests;
