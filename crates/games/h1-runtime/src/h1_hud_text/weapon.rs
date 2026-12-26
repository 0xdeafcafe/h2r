//! Source weapon states absent from the native HUD input switch. Time is
//! sampled on simulation ticks. The render fork only reads the saved ticks.
pub use game_core::weapon_origin as origin;

use guest_layout::DatumHandle;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use guest_layout::tags::GroupTag;
use guest_layout::view::{Tags, objects};
#[cfg(any(feature = "desktop-runtime", test))]
use h1_contract::hud::{RETICLE_LEFT, RETICLE_RIGHT};
use hooks::{BuildError, Builder, Flow};
#[cfg(any(feature = "desktop-runtime", test))]
use hud_kit_core::walk::Sprite;
use tags::weapon_hud as input;

use super::flash;
use crate::h1_particle_physics::fault;
use crate::touch_glue::{PC_CONE, PC_HEADER, PC_PULL, PC_STRIDE, PC_TARGET, PLAYER_CONTROL};

const USERS: u32 = 4;
const TYPES: u32 = 19;
// Each local user's two hands and vehicle have independent flash clocks.
const SLOTS: [Slot; 3] = [Slot::Right, Slot::Left, Slot::Vehicle];
const USER_BYTES: u32 = SLOTS.len() as u32 * ROW;
const ROW: u32 = 4 + TYPES * 4;
const INACTIVE: u32 = u32::MAX;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Right,
    Left,
    Vehicle,
}

impl Slot {
    fn row(self, rows: u32, user: u32) -> u32 {
        rows + user * USER_BYTES + self as u32 * ROW
    }
}

#[derive(Default)]
struct Magazine {
    reserve: i16,
    loaded: i16,
    reloading: bool,
    ready: bool,
}

impl Magazine {
    fn read(mem: &dyn GuestMemory, weapon: u32, index: u32, count: u32) -> Result<Self, MemFault> {
        if index >= count {
            return Ok(Self::default());
        }
        let at = weapon + 0x224 + index * 0x10;
        let state = mem.u16(at)?;
        Ok(Self {
            reserve: mem.u16(at + 6)? as i16,
            loaded: mem.u16(at + 8)? as i16,
            reloading: (1..=6).contains(&state),
            ready: state == 0,
        })
    }
}

#[derive(Default)]
struct Weapon {
    magazines: [Magazine; 2],
    heat: f32,
    age: f32,
    grenades: bool,
    firing: bool,
    throwing: bool,
}

impl Weapon {
    // H1's switch at 0xda70a. Type 2 branches directly to false.
    fn warning(&self, kind: u8, low: [i16; 4]) -> bool {
        let m = &self.magazines[usize::from((11..=15).contains(&kind) || kind == 17)];
        match kind {
            3 | 11 => m.reserve != 0 && m.loaded <= low[1],
            4 => self.heat * 100.0 >= f32::from(low[2]),
            5 | 12 => m.reserve <= low[0] && !m.reloading,
            6 => self.age < 1.0 && (1.0 - self.age) * 100.0 <= f32::from(low[3]),
            7 | 13 => m.reloading,
            8 | 14 => m.loaded == 0 && m.reserve == 0 && self.firing,
            9 => !self.grenades && self.throwing,
            10 | 15 => m.reserve == 0 && m.loaded != 0 && m.loaded <= low[1],
            16 | 17 => m.ready,
            18 => self.age == 1.0 && self.firing,
            _ => false,
        }
    }
}

fn control(mem: &dyn GuestMemory, user: u32) -> Result<u32, MemFault> {
    Ok(mem.u32(PLAYER_CONTROL)? + PC_HEADER + user * PC_STRIDE)
}

fn profile(mem: &dyn GuestMemory, widget: u32) -> Result<u32, MemFault> {
    let effect = mem.u32(widget + 0x5c)?;
    mem.u32(effect + 0x3c)
}

fn marked(mem: &dyn GuestMemory, widget: u32) -> Result<bool, MemFault> {
    Ok((input::SCREEN..=input::SCREEN + 2).contains(&mem.u8(widget + 0x1b)?))
}

fn clock_start(previous: u32, active: bool, keep_tail: bool, tick: u32, duration: u32) -> u32 {
    // Most types jump directly to 0xdb094 and keep their first tick as
    // long as their condition holds. Only trigger/throw types have a tail.
    if active {
        if previous == INACTIVE { tick } else { previous }
    } else if keep_tail && previous != INACTIVE && tick.wrapping_sub(previous) < duration {
        previous
    } else {
        INACTIVE
    }
}

fn held(mem: &dyn GuestMemory, owner: objects::Body, hand: Slot) -> Result<u32, MemFault> {
    let slot = mem.u8(owner.addr + if hand == Slot::Left { 0x213 } else { 0x212 })?;
    if slot < 4 {
        mem.u32(owner.addr + 0x218 + 4 * u32::from(slot))
    } else {
        Ok(INACTIVE)
    }
}

fn vehicle_weapon(mem: &dyn GuestMemory, vehicle: objects::Body) -> Result<u32, MemFault> {
    let gun = held(mem, vehicle, Slot::Vehicle)?;
    if gun != INACTIVE {
        return Ok(gun);
    }
    // 0x139be3..0x139c70 also checks the mounted turret children.
    let mut child = mem.u32(vehicle.addr + 0x10)?;
    while let Some((kind, body)) = objects::get(mem, DatumHandle(child))? {
        if matches!(kind, objects::BIPED | objects::VEHICLE)
            && mem.u32(body.addr + 4)? & (1 << 26) != 0
            && let Some(def) = Tags.entry(mem, DatumHandle(mem.u32(body.addr)?))?
            && mem.u32(def.address(mem)? + 0xbc)? & (1 << 26) != 0
        {
            let gun = held(mem, body, Slot::Vehicle)?;
            if gun != INACTIVE {
                return Ok(gun);
            }
        }
        child = mem.u32(body.addr + 0xc)?;
    }
    Ok(INACTIVE)
}

// H1 0xda8bb checks the idle grenade action as well as the trigger.
// H2 0xe775b resolves the biped action block through a signed displacement.
fn throw_requested(mem: &dyn GuestMemory, unit: u32, flags: u32) -> Result<bool, MemFault> {
    if flags & (1 << 26) == 0 {
        return Ok(false);
    }
    let action = unit.wrapping_add_signed(i32::from(mem.u16(unit + 0x346)? as i16));
    Ok(mem.u8(action + 0x0c)? == 0)
}

fn sample_weapon(
    mem: &mut dyn GuestMemory,
    row: u32,
    slot: Slot,
    unit: objects::Body,
    id: u32,
    tick: u32,
    dt: f32,
) -> Result<(), MemFault> {
    if id != mem.u32(row)? {
        mem.fill(row + 4, ROW - 4, 0xff)?;
        mem.set_u32(row, id)?;
    }
    if id == INACTIVE {
        return Ok(());
    }
    let Some((objects::WEAPON, body)) = objects::get(mem, DatumHandle(id))? else {
        return Ok(());
    };
    let Some(def) = Tags.get(
        mem,
        DatumHandle(mem.u32(body.addr)?),
        GroupTag::from_chars(*b"weap"),
    )?
    else {
        return Ok(());
    };
    let Some(hud) = Tags.get(
        mem,
        DatumHandle(mem.u32(def + 0x2b4)?),
        GroupTag::from_chars(*b"nhdt"),
    )?
    else {
        return Ok(());
    };
    let count = mem.u32(hud + 8)?;
    let widgets = mem.u32(hud + 12)?;
    if count == 0 || !marked(mem, widgets)? {
        return Ok(());
    }
    let flags = mem.u32(unit.addr + 0x148)?;
    let n = mem.u32(def + 0x2c0)?;
    // Unit control flags: right fire (16), left fire (17, 0x1867d3).
    let trigger = if slot == Slot::Left { 17 } else { 16 };
    let state = Weapon {
        magazines: [
            Magazine::read(mem, body.addr, 0, n)?,
            Magazine::read(mem, body.addr, 1, n)?,
        ],
        heat: mem.f32(body.addr + 0x180)?,
        age: mem.f32(body.addr + 0x184)?,
        grenades: mem.u16(unit.addr + 0x23e)? != 0,
        firing: flags & (1 << trigger) != 0,
        throwing: slot != Slot::Left && throw_requested(mem, unit.addr, flags)?,
    };
    for i in 0..count {
        let widget = widgets + 0x64 * i;
        // The second layout carries the same warning profile.
        if mem.u8(widget + 4)? != input::WARNING || mem.u16(widget + 0x14)? & 1 != 0 {
            continue;
        }
        let kind = mem.u8(widget + 5)?;
        if u32::from(kind) >= TYPES {
            continue;
        }
        let p = profile(mem, widget)?;
        let mut low = [0; 4];
        for (i, value) in low.iter_mut().enumerate() {
            *value = mem.u16(p + i as u32 * 2)? as i16;
        }
        let duration = (mem.f32(p + input::FLASH as u32 + 8)? / dt).round_ties_even() as u32;
        let at = row + 4 + 4 * u32::from(kind);
        let start = clock_start(
            mem.u32(at)?,
            state.warning(kind, low),
            matches!(kind, 8 | 9 | 14 | 18),
            tick,
            duration,
        );
        mem.set_u32(at, start)?;
    }
    Ok(())
}

fn sample(mem: &mut dyn GuestMemory, rows: u32) -> Result<(), MemFault> {
    let controls = mem.u32(PLAYER_CONTROL)?;
    let time = mem.u32(points::GAME_TIME.base)?;
    if controls == 0 || time == 0 {
        return Ok(());
    }
    let tick = mem.u32(time + 8)?;
    let dt = mem.f32(time + 4)?;
    for user in 0..USERS {
        let id = mem.u32(controls + PC_HEADER + PC_STRIDE * user)?;
        let Some((objects::BIPED, unit)) = objects::get(mem, DatumHandle(id))? else {
            for slot in SLOTS {
                mem.set_u32(slot.row(rows, user), INACTIVE)?;
            }
            continue;
        };
        let vehicle = if let Some(parent) = unit.parent(mem)?
            && let Some((objects::VEHICLE, vehicle)) = objects::get(mem, parent)?
        {
            vehicle_weapon(mem, vehicle)?
        } else {
            INACTIVE
        };
        for (slot, weapon) in [
            (Slot::Right, held(mem, unit, Slot::Right)?),
            (Slot::Left, held(mem, unit, Slot::Left)?),
            (Slot::Vehicle, vehicle),
        ] {
            sample_weapon(mem, slot.row(rows, user), slot, unit, weapon, tick, dt)?;
        }
    }
    Ok(())
}

fn acquired(mem: &dyn GuestMemory, user: u32) -> Result<bool, MemFault> {
    let pc = control(mem, user)?;
    Ok(mem.u32(pc + PC_TARGET)? != INACTIVE
        && (mem.f32(pc + PC_CONE)? == 1.0 || mem.f32(pc + PC_PULL)? == 1.0))
}

#[cfg(any(feature = "desktop-runtime", test))]
fn target_value(
    mem: &dyn GuestMemory,
    user: u32,
    elevation: bool,
) -> Result<Option<f32>, MemFault> {
    let pc = control(mem, user)?;
    if !acquired(mem, user)? {
        return Ok(None);
    }
    let Some((_, target)) = objects::get(mem, DatumHandle(mem.u32(pc + PC_TARGET)?))? else {
        return Ok(None);
    };
    let Some(from) = origin::eye(mem, DatumHandle(mem.u32(pc)?))? else {
        return Ok(None);
    };
    let Some(to) = origin::position(mem, target)? else {
        return Ok(None);
    };
    let delta: [f32; 3] = std::array::from_fn(|i| to[i] - from[i]);
    // The source XBE's world-units to metres constant at 0x1f1160.
    Ok(Some(
        3.048
            * if elevation {
                delta[2]
            } else {
                delta.iter().map(|v| v * v).sum::<f32>().sqrt()
            },
    ))
}

#[cfg(any(feature = "desktop-runtime", test))]
fn split_screen(mem: &dyn GuestMemory) -> Result<bool, MemFault> {
    let globals = mem.u32(points::PLAYER_GLOBALS.base)?;
    Ok(globals != 0 && mem.u16(globals + 8)? > 1)
}

fn warning_start(
    mem: &dyn GuestMemory,
    rows: u32,
    user: u32,
    id: u32,
    kind: u8,
) -> Result<u32, MemFault> {
    if id == INACTIVE || u32::from(kind) >= TYPES {
        return Ok(INACTIVE);
    }
    for slot in SLOTS {
        let row = slot.row(rows, user);
        if mem.u32(row)? == id {
            return mem.u32(row + 4 + 4 * u32::from(kind));
        }
    }
    Ok(INACTIVE)
}

// Whether the walk's gate hides `widget` of local user `user` with weapon
// record `ws` (0 when its slot has none).
#[cfg(any(feature = "desktop-runtime", test))]
fn hidden(
    mem: &dyn GuestMemory,
    widget: u32,
    ws: u32,
    user: u32,
    rows: u32,
) -> Result<bool, MemFault> {
    let screen = mem.u8(widget + 0x1b)? - input::SCREEN;
    if screen != 0 {
        let split = split_screen(mem)?;
        if split != (screen == 2) {
            return Ok(true);
        }
    }
    if ws == 0 || user >= USERS {
        return Ok(true);
    }
    match mem.u8(widget + 4)? {
        input::WARNING => {
            Ok(warning_start(mem, rows, user, mem.u32(ws)?, mem.u8(widget + 5)?)? == INACTIVE)
        }
        input::RANGE | input::ELEVATION => Ok(target_value(mem, user, false)?.is_none()),
        input::MAGAZINES => Ok(mem.u16(ws + 0xa)? == 0),
        _ => Ok(false),
    }
}

#[cfg(any(feature = "desktop-runtime", test))]
fn magazine(mem: &dyn GuestMemory, ws: u32, index: u32) -> Result<Magazine, MemFault> {
    let Some((objects::WEAPON, body)) = objects::get(mem, DatumHandle(mem.u32(ws)?))? else {
        return Ok(Magazine::default());
    };
    let Some(def) = Tags.get(
        mem,
        DatumHandle(mem.u32(body.addr)?),
        GroupTag::from_chars(*b"weap"),
    )?
    else {
        return Ok(Magazine::default());
    };
    Magazine::read(mem, body.addr, index, mem.u32(def + 0x2c0)?)
}

#[cfg(any(feature = "desktop-runtime", test))]
fn number(
    mem: &dyn GuestMemory,
    ws: u32,
    user: u32,
    selector: u8,
    at: u32,
) -> Result<f32, MemFault> {
    Ok(match selector {
        0x33 => f32::from(magazine(mem, ws, 0)?.reserve),
        0x30 => f32::from(mem.u16(ws + 6)? as i16),
        0x32 => ((1.0 - mem.f32(ws + 0x10)?) * 100.0).trunc(),
        input::HEAT_BYTE => (mem.f32(ws + 0x14)? * 255.0).trunc(),
        input::SECOND_RESERVE => f32::from(magazine(mem, ws, 1)?.reserve),
        input::SECOND_LOADED => f32::from(magazine(mem, ws, 1)?.loaded),
        input::RANGE | input::ELEVATION => {
            target_value(mem, user, selector == input::ELEVATION)?.unwrap_or(f32::NAN)
        }
        _ => {
            return Err(MemFault {
                addr: at,
                len: 1,
                write: false,
            });
        }
    })
}

#[cfg(any(feature = "desktop-runtime", test))]
fn supply(
    mem: &dyn GuestMemory,
    widget: u32,
    user: u32,
    ws: u32,
) -> Result<Option<[f32; 4]>, MemFault> {
    if !marked(mem, widget)? {
        return Ok(None);
    }
    let selectors = widget + 4;
    let mut inputs = [0u8; 4];
    mem.read(selectors, &mut inputs)?;
    let [kind, a, b, c] = inputs;
    const LAST_METER: u8 = input::METER + 5;
    let value = match kind {
        input::WARNING => 0.0,
        input::MAGAZINES => (number(mem, ws, user, a, selectors + 1)?
            / f32::from(mem.u16(ws + 0xa)? as i16))
        .trunc(),
        input::METER..=LAST_METER => {
            let source = [
                0x33,
                0x30,
                input::HEAT_BYTE,
                0x32,
                input::SECOND_RESERVE,
                input::SECOND_LOADED,
            ];
            let raw = number(
                mem,
                ws,
                user,
                source[usize::from(kind - input::METER)],
                selectors,
            )?;
            input::meter_fill(raw as i16, [a, b, c])
        }
        0x33
        | 0x32
        | input::RANGE
        | input::ELEVATION
        | input::SECOND_RESERVE
        | input::SECOND_LOADED
        | input::HEAT_BYTE => number(mem, ws, user, kind, selectors)?,
        _ => return Ok(None),
    };
    Ok(Some([value, 0.0, 0.0, 0.0]))
}


#[cfg(any(feature = "desktop-runtime", test))]
fn target_text(value: f32, digits: u8, fraction: u8, flags: u8) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let digits = usize::from(digits.min(9));
    let whole = value.abs().trunc() as u32 % 10u32.pow(digits as u32);
    let sign = if value.trunc() < 0.0 { "-" } else { "" };
    let width = if flags & 1 != 0 { digits } else { 0 };
    let mut text = format!("{sign}{whole:0width$}");
    if fraction != 0 {
        let places = usize::from(fraction.min(4));
        let sub = ((value.abs().fract() * 10000.0).round_ties_even() as u32 % 10000)
            / 10u32.pow(4 - places as u32);
        text.push_str(&format!(".{sub:0places$}"));
    }
    text
}

// The string of a range or elevation readout, as UTF-16, from the
// widget's inputs.
#[cfg(any(feature = "desktop-runtime", test))]
fn format_text(
    mem: &dyn GuestMemory,
    widget: u32,
    values: &[f32; 4],
) -> Result<Option<Vec<u16>>, MemFault> {
    if !marked(mem, widget)? {
        return Ok(None);
    }
    if !matches!(mem.u8(widget + 4)?, input::RANGE | input::ELEVATION) {
        return Ok(None);
    }
    let text = target_text(
        values[0],
        mem.u8(widget + 6)?,
        mem.u8(widget + 5)?,
        mem.u8(widget + 7)?,
    );
    Ok(Some(text.encode_utf16().collect()))
}

// The walk's user and weapon record own a widget's colour (`tint`): none
// for a user past the locals or a slot with no weapon.
pub fn owner(user: u32, weapon: Option<u32>) -> Option<(u32, u32)> {
    weapon.filter(|&ws| ws != 0 && user < USERS).map(|ws| (user, ws))
}

fn aim_profile(mem: &dyn GuestMemory, widget: u32) -> Result<Option<u32>, MemFault> {
    if mem.u32(widget + 0x58)? == 0 {
        return Ok(None);
    }
    let effect = mem.u32(widget + 0x5c)?;
    if mem.u32(effect + 0x4c)? != 26 {
        return Ok(None);
    }
    Ok(Some(mem.u32(effect + 0x50)?))
}

pub fn colour(
    mem: &dyn GuestMemory,
    widget: u32,
    rows: u32,
    owner: Option<(u32, u32)>,
) -> Result<Option<u32>, MemFault> {
    if !marked(mem, widget)? {
        return Ok(None);
    }
    let Some((user, ws)) = owner else {
        return Ok(None);
    };
    let (record_at, elapsed, aim) = if mem.u8(widget + 4)? == input::WARNING {
        let start = warning_start(mem, rows, user, mem.u32(ws)?, mem.u8(widget + 5)?)?;
        if start == INACTIVE {
            return Ok(None);
        }
        let elapsed = if mem.u8(widget + 6)? & 1 != 0 {
            Some(flash::elapsed(mem, start)?)
        } else {
            None
        };
        (profile(mem, widget)? + input::FLASH as u32, elapsed, false)
    } else if let Some(p) = aim_profile(mem, widget)? {
        let elapsed = if mem.u8(p + 1)? & 1 != 0 && acquired(mem, user)? {
            Some(flash::elapsed(mem, 0)?)
        } else {
            None
        };
        (p + 2, elapsed, true)
    } else {
        return Ok(None);
    };
    let mut record = [0; 24];
    mem.read(record_at, &mut record)?;
    let mut argb = if let (true, Some(seconds)) = (aim, elapsed) {
        let f = |at| f32::from_le_bytes(record[at..at + 4].try_into().unwrap());
        let count = i16::from_le_bytes(record[16..18].try_into().unwrap());
        let in_window = seconds % f(8) < (f(12) + f(20)) * f32::from(count);
        let at = 4 * usize::from(in_window ^ (record[18] & 1 != 0));
        u32::from_le_bytes(record[at..at + 4].try_into().unwrap())
            .to_be_bytes()
            .map(|c| f32::from(c) / 255.0)
    } else if elapsed.is_some() {
        flash::flash_colour(&record, elapsed)
    } else {
        u32::from_le_bytes(record[..4].try_into().unwrap())
            .to_be_bytes()
            .map(|c| f32::from(c) / 255.0)
    };
    // H1's additive RGB (zero source alpha) is visible. The native alpha
    // combiner needs coverage even for these warning sheets.
    if argb[0] == 0.0 && argb[1..].iter().any(|&c| c > 0.0) {
        argb[0] = 1.0;
    }
    Ok(Some(u32::from_be_bytes(
        argb.map(|c| (c * 255.0).round() as u8),
    )))
}

// A crosshair's split-screen factor multiplies both native basis axes
// before the authored per-axis effect (0x22b055, 0x22b198).
#[cfg(any(feature = "desktop-runtime", test))]
fn split_basis(mem: &dyn GuestMemory, widget: u32) -> Result<Option<[f32; 2]>, MemFault> {
    if marked(mem, widget)? && mem.u8(widget + 0x33)? != 0 && split_screen(mem)? {
        return Ok(Some([0.5, 0.5]));
    }
    Ok(None)
}

// Resolve a source sprite within the converted native sequence. Direct image
// overlays and level-specific zoom copies already have exactly one image.
#[cfg(any(feature = "desktop-runtime", test))]
fn select_sprite(
    mem: &dyn GuestMemory,
    widget: u32,
    user: u32,
    ws: u32,
    rows: u32,
) -> Result<Option<Sprite>, MemFault> {
    if !marked(mem, widget)? || user >= USERS || ws == 0 {
        return Ok(None);
    }
    let special = mem.u16(widget + 0x60)?;
    let half = matches!(special, RETICLE_LEFT | RETICLE_RIGHT);
    let index = if mem.u8(widget + 4)? == input::WARNING {
        let period = mem.u16(widget + 0x62)? as i16;
        if period <= 0 {
            0
        } else {
            let start = warning_start(mem, rows, user, mem.u32(ws)?, mem.u8(widget + 5)?)?;
            (flash::elapsed(mem, start)? / f32::from(period)) as u32
        }
    } else if let Some(p) = aim_profile(mem, widget)? {
        let flags = mem.u8(p + 1)?;
        if mem.u8(p)? != 0 || (flags & 2 != 0 && !half) {
            return Ok(None);
        }
        u32::from(flags & 3 == 0 && acquired(mem, user)?)
    } else {
        return Ok(None);
    };
    let Some(bitmap) = Tags.get(
        mem,
        DatumHandle(mem.u32(widget + 0x24)?),
        GroupTag::from_chars(*b"bitm"),
    )?
    else {
        return Ok(None);
    };
    // Every mode of a converted bitmap names the source sequence.
    let seq = u32::from(mem.u8(widget + 0x30)?);
    let seq = mem.u32(bitmap + 0x40)? + 0x3c * seq;
    let count = mem.u32(seq + 0x34)?;
    let (image, mut bounds) = if count == 0 {
        // Direct overlays are converted to one-image sequences with no
        // sprites. Leave the ordinary full-image pick to the native walk.
        if !half || mem.u16(seq + 0x22)? == 0 {
            return Ok(None);
        }
        (mem.u16(seq + 0x20)?, [0.0, 1.0, 0.0, 1.0])
    } else {
        let sprite = mem.u32(seq + 0x38)? + 0x20 * (index % count);
        let mut bounds = [0f32; 4];
        for (i, b) in bounds.iter_mut().enumerate() {
            *b = mem.f32(sprite + 8 + 4 * i as u32)?;
        }
        (mem.u16(sprite)?, bounds)
    };
    if half {
        // Crop inside the selected atlas cell. Its inner edge is registered
        // at the aim point, so the two halves meet without stretching.
        let mid = (bounds[0] + bounds[1]) * 0.5;
        bounds[usize::from(special == RETICLE_LEFT)] = mid;
    }
    let data = mem.u32(bitmap + 0x48)? + 0x74 * u32::from(image);
    Ok(Some(Sprite {
        image: image as i32,
        width: i32::from(mem.u16(data + 4)?),
        height: i32::from(mem.u16(data + 6)?),
        bounds,
    }))
}

/// The converted weapon widgets' answers at the Rust walk's seam.
#[cfg(feature = "desktop-runtime")]
struct WeaponSeam {
    rows: u32,
}

#[cfg(feature = "desktop-runtime")]
impl render_bridge::native_hud::seam::Seam for WeaponSeam {
    fn gate(
        &self,
        mem: &dyn GuestMemory,
        at: &render_bridge::native_hud::seam::At,
    ) -> Result<Option<bool>, MemFault> {
        if !marked(mem, at.widget)? {
            return Ok(None);
        }
        // Screen selection and magazine lookup need the frame's players
        // and objects, just like the walk that supplies the weapon record.
        render_bridge::sim_view::with_sim_owned(mem, |mem| {
            let ws = at.weapon.unwrap_or(0);
            Ok(hidden(mem, at.widget, ws, at.player, self.rows)?.then_some(false))
        })
    }

    fn inputs(
        &self,
        mem: &dyn GuestMemory,
        at: &render_bridge::native_hud::seam::At,
    ) -> Result<Option<[f32; 4]>, MemFault> {
        let Some(ws) = at.weapon else {
            return Ok(None);
        };
        if !marked(mem, at.widget)? {
            return Ok(None);
        }
        render_bridge::sim_view::with_sim_owned(mem, |mem| supply(mem, at.widget, at.player, ws))
    }

    fn string(
        &self,
        mem: &dyn GuestMemory,
        at: &render_bridge::native_hud::seam::At,
        inputs: &[f32; 4],
    ) -> Result<Option<render_bridge::native_hud::seam::Text>, MemFault> {
        // The converted widget's font is 0 in every mode: engine font 6.
        Ok(format_text(mem, at.widget, inputs)?
            .map(|units| render_bridge::native_hud::seam::Text { units, font: 6 }))
    }

    fn sprite(
        &self,
        mem: &dyn GuestMemory,
        at: &render_bridge::native_hud::seam::At,
    ) -> Result<Option<Sprite>, MemFault> {
        let Some(ws) = at.weapon else {
            return Ok(None);
        };
        select_sprite(mem, at.widget, at.player, ws, self.rows)
    }

    fn scale(
        &self,
        mem: &dyn GuestMemory,
        at: &render_bridge::native_hud::seam::At,
    ) -> Result<Option<[f32; 2]>, MemFault> {
        split_basis(mem, at.widget)
    }
}

pub fn register(b: &mut Builder) -> Result<u32, BuildError> {
    let rows = b.guest_alloc(USERS * USER_BYTES, runtime::guest::Permissions::RW)?;
    b.raw()
        .before(
            &points::GAME_ACTIVATE,
            "clear weapon warning clocks",
            move |c| {
                GuestMemory::fill(&mut *c.ctx.memory(), rows, USERS * USER_BYTES, 0xff)
                    .map_err(fault)?;
                Ok(Flow::Continue)
            },
        )
        .context_only()
        // The match-start befores (variant options, aim assist, precision
        // items, the HUD swap) run first; clearing these clocks reads none
        // of what they write.
        .after_feature(crate::variant_ext::FEATURE)
        .after_feature(crate::aim_assist::FEATURE)
        .after_feature(crate::precision::FEATURE)
        .after_feature(crate::hud_swap::FEATURE);
    // Cheats, our skulls and the touch glue sit inside this hook at the
    // tick's end (they name this feature), so the sample sees the tick's
    // final ammo, heat and charge, a bottomless-clip refill included.
    b.tick().after("sample weapon warning conditions",
        move |c| sample(&mut *c.ctx.memory(), rows).map_err(fault),
    );
    // A marked widget's gate, inputs, string, scale and sprite are answered
    // at the Rust walk's seam (docs/engine/native-render/ui/native-hud-overlay.md, "The
    // override seam").
    #[cfg(feature = "desktop-runtime")]
    render_bridge::native_hud::seam::register(
        0,
        "h1-weapon",
        std::sync::Arc::new(WeaponSeam { rows }),
    );
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;
    use guest_layout::tags::{TAG_ENTRIES_GLOBAL, TAG_INDEX_GLOBAL, index_layout};

    fn fixture(tags: &[([u8; 4], u32)]) -> FlatMemory {
        // The tag index pointer is the highest global the weapon HUD reads.
        let mut mem = FlatMemory::new(0, TAG_INDEX_GLOBAL as usize + 4);
        let (index, groups, entries) = (0x100, 0x200, 0x300);
        mem.set_u32(TAG_INDEX_GLOBAL, index).unwrap();
        mem.set_u32(TAG_ENTRIES_GLOBAL, entries).unwrap();
        mem.set_u32(index, groups).unwrap();
        mem.set_u32(index + index_layout::GROUP_COUNT, tags.len() as u32)
            .unwrap();
        mem.set_u32(index + index_layout::TAG_COUNT, tags.len() as u32)
            .unwrap();
        for (i, &(group, addr)) in tags.iter().enumerate() {
            let i = i as u32;
            let tag = entries + i * 0x10;
            mem.set_u32(groups + i * 12, u32::from_be_bytes(group))
                .unwrap();
            mem.set_u32(tag, u32::from_be_bytes(group)).unwrap();
            mem.set_u32(tag + 4, 0xe000_0000 + i).unwrap();
            mem.set_u32(tag + 8, addr).unwrap();
        }
        mem
    }

    #[test]
    fn dual_hands_use_their_own_magazines_heat_battery_and_trigger_clocks() {
        // Both hands use the same definition and HUD, but distinct objects
        // held in nonconsecutive inventory slots by local user 1.
        let (hud, def, widget, effect, profile) = (0x1000, 0x1100, 0x1500, 0x1600, 0x1700);
        let mut mem = fixture(&[(*b"nhdt", hud), (*b"weap", def)]);
        let (controls, time, array, headers, rows) = (0x2000, 0x2300, 0x2400, 0x2500, 0x2600);
        let (unit, right, left) = (0x3000, 0x3400, 0x3800);
        let (r, l) = (0x4088, 0x40c0);
        let (rid, lid) = (0xe001_0001, 0xe001_0002);
        for (at, value) in [
            (PLAYER_CONTROL, controls),
            (controls + PC_HEADER + PC_STRIDE, 0xe001_0000),
            (points::GAME_TIME.base, time),
            (time + 8, 42),
            (points::OBJECTS.base, array),
            (array + 0x24, 12),
            (array + 0x38, 3),
            (array + 0x44, headers),
            (unit + 0x14, INACTIVE),
            (unit + 0x218, lid),
            (unit + 0x224, rid),
            (right, 0xe000_0001),
            (left, 0xe000_0001),
            (def + 0x2b4, 0xe000_0000),
            (def + 0x2c0, 1),
            (hud + 8, 1),
            (hud + 12, widget),
            (widget + 0x5c, effect),
            (effect + 0x3c, profile),
            (unit + 0x148, 1 << 17),
            (r, rid),
            (l, lid),
        ] {
            mem.set_u32(at, value).unwrap();
        }
        for (i, body) in [unit, right, left].into_iter().enumerate() {
            let header = headers + i as u32 * 12;
            mem.set_u16(header, 0xe001).unwrap();
            mem.set_u8(
                header + 3,
                if i == 0 {
                    objects::BIPED
                } else {
                    objects::WEAPON
                },
            )
            .unwrap();
            mem.set_u32(header + 8, body).unwrap();
        }
        mem.write(unit + 0x212, &[3, 0]).unwrap();
        mem.set_f32(time + 4, 1.0 / 30.0).unwrap();
        mem.set_f32(profile + input::FLASH as u32 + 8, 1.0).unwrap();
        mem.set_u8(widget + 0x1b, input::SCREEN).unwrap();
        mem.write(widget + 4, &[input::WARNING, 8, 0, 0]).unwrap();
        sample(&mut mem, rows).unwrap();
        assert!(hidden(&mem, widget, r, 1, rows).unwrap());
        assert!(!hidden(&mem, widget, l, 1, rows).unwrap());
        assert_eq!(warning_start(&mem, rows, 0, lid, 8).unwrap(), INACTIVE);
        mem.set_u32(unit + 0x148, 1 << 16).unwrap();
        mem.set_u32(time + 8, 43).unwrap();
        sample(&mut mem, rows).unwrap();
        assert_eq!(warning_start(&mem, rows, 1, rid, 8).unwrap(), 43);
        assert_eq!(warning_start(&mem, rows, 1, lid, 8).unwrap(), 42);
        mem.set_u8(unit + 0x213, 0xff).unwrap();
        sample(&mut mem, rows).unwrap();
        assert_eq!(warning_start(&mem, rows, 1, lid, 8).unwrap(), INACTIVE);
        assert_eq!(warning_start(&mem, rows, 1, rid, 8).unwrap(), 43);

        mem.set_u16(right + 0x22a, 123).unwrap();
        mem.set_u16(left + 0x22a, 45).unwrap();
        mem.set_u16(r + 6, 9).unwrap();
        mem.set_u16(l + 6, 3).unwrap();
        mem.set_f32(r + 0x10, 0.25).unwrap();
        mem.set_f32(l + 0x10, 0.75).unwrap();
        mem.set_f32(l + 0x14, 0.5).unwrap();
        for (inputs, expected) in [
            ([0x33, 0, 0, 0], [123.0, 45.0]),
            ([0x32, 0, 0, 0], [75.0, 25.0]),
            ([input::METER + 1, 0, 1, 0], [9.0 / 255.0, 3.0 / 255.0]),
            ([input::METER + 2, 0, 1, 0], [0.0, 127.0 / 255.0]),
        ] {
            mem.write(widget + 4, &inputs).unwrap();
            let values = [r, l].map(|ws| supply(&mem, widget, 1, ws).unwrap().unwrap()[0]);
            assert_eq!(values, expected);
        }
    }

    #[test]
    fn reticle_halves_crop_the_selected_sprite_or_direct_image() {
        let (bitmap, seq, sprites, image) = (0x1000, 0x1100, 0x1200, 0x1300);
        let (widget, effect, profile, controls) = (0x1400, 0x1500, 0x1600, 0x1700);
        let mut mem = fixture(&[(*b"bitm", bitmap)]);
        for (at, value) in [
            (widget + 0x24, 0xe000_0000),
            (widget + 0x58, 1),
            (widget + 0x5c, effect),
            (effect + 0x4c, 26),
            (effect + 0x50, profile),
            (bitmap + 0x40, seq),
            (bitmap + 0x48, image),
            (seq + 0x34, 2),
            (seq + 0x38, sprites),
            (PLAYER_CONTROL, controls),
            (controls + PC_HEADER + PC_TARGET, 23),
        ] {
            mem.set_u32(at, value).unwrap();
        }
        mem.set_f32(controls + PC_HEADER + PC_CONE, 1.0).unwrap();
        mem.set_u8(widget + 0x1b, input::SCREEN).unwrap();
        mem.set_u16(image + 4, 128).unwrap();
        mem.set_u16(image + 6, 64).unwrap();
        for (i, b) in [0.25, 0.75, 0.5, 1.0].into_iter().enumerate() {
            mem.set_f32(sprites + 0x20 + 8 + 4 * i as u32, b).unwrap();
        }
        let pick = |mem: &mut FlatMemory, special| {
            mem.set_u16(widget + 0x60, special).unwrap();
            select_sprite(mem, widget, 0, 0x1800, 0)
                .unwrap()
                .unwrap()
                .bounds
        };
        assert_eq!(pick(&mut mem, 0), [0.25, 0.75, 0.5, 1.0]);
        assert_eq!(pick(&mut mem, RETICLE_LEFT), [0.25, 0.5, 0.5, 1.0]);
        assert_eq!(pick(&mut mem, RETICLE_RIGHT), [0.5, 0.75, 0.5, 1.0]);
        mem.set_u8(profile + 1, 2).unwrap();
        mem.set_u32(seq + 0x34, 0).unwrap();
        mem.set_u16(seq + 0x22, 1).unwrap();
        assert_eq!(pick(&mut mem, RETICLE_LEFT), [0.0, 0.5, 0.0, 1.0]);
        assert_eq!(pick(&mut mem, RETICLE_RIGHT), [0.5, 1.0, 0.0, 1.0]);
    }

    #[test]
    fn warning_conditions_use_the_owning_weapon_and_local_inputs() {
        let mut w = Weapon::default();
        let low = [30, 10, 75, 25];
        w.magazines[0].reserve = 90;
        w.magazines[0].loaded = 10;
        assert!(w.warning(3, low));
        assert!(!w.warning(10, low));
        w.magazines[0].reserve = 0;
        assert!(w.warning(10, low));
        assert!(!w.warning(3, low));
        w.magazines[1].reloading = true;
        assert!(w.warning(13, low));
        assert!(!w.warning(7, low));
        w.magazines[0].loaded = 0;
        assert!(!w.warning(8, low));
        w.firing = true;
        assert!(w.warning(8, low));
        w.age = 0.75;
        assert!(w.warning(6, low));
        w.age = 1.0;
        assert!(!w.warning(6, low));
        assert!(w.warning(18, low));
        w.throwing = true;
        assert!(w.warning(9, low));
        w.grenades = true;
        assert!(!w.warning(9, low));
    }

    #[test]
    fn pressed_throw_requires_the_bipeds_idle_grenade_action() {
        let mut mem = FlatMemory::new(0x1000, 0x900);
        let unit = 0x1400;
        for offset in [-0x40_i16, 0x380] {
            mem.set_u16(unit + 0x346, offset as u16).unwrap();
            let state = unit.wrapping_add_signed(i32::from(offset)) + 0xc;
            for action in 0..=3 {
                mem.set_u8(state, action).unwrap();
                assert_eq!(throw_requested(&mem, unit, 1 << 26).unwrap(), action == 0);
                assert!(!throw_requested(&mem, unit, 0).unwrap());
            }
        }
    }

    #[test]
    fn warning_clock_keeps_the_first_active_tick_and_finishes_the_trigger_flash() {
        assert_eq!(clock_start(INACTIVE, true, false, 9, 30), 9);
        assert_eq!(clock_start(9, true, false, 69, 30), 9);
        assert_eq!(clock_start(9, false, false, 10, 30), INACTIVE);
        assert_eq!(clock_start(9, false, true, 38, 30), 9);
        assert_eq!(clock_start(9, false, true, 39, 30), INACTIVE);
    }

    #[test]
    fn inputs_use_the_source_ramp_and_whole_magazines() {
        let mut mem = FlatMemory::new(0x1000, 0x2000);
        let (widget, ws) = (0x1200, 0x1300);
        mem.set_u8(widget + 0x1b, input::SCREEN + 2).unwrap();
        mem.write(widget + 4, &[input::METER + 1, 0, 60, 1])
            .unwrap();
        mem.set_u16(ws + 6, 4).unwrap();
        assert_eq!(
            supply(&mem, widget, 0, ws).unwrap(),
            Some([241.0 / 255.0, 0.0, 0.0, 0.0])
        );
        mem.write(widget + 4, &[input::MAGAZINES, 0x30, 2, 1])
            .unwrap();
        mem.set_u16(ws + 6, 29).unwrap();
        mem.set_u16(ws + 0xa, 10).unwrap();
        assert_eq!(
            supply(&mem, widget, 0, ws).unwrap(),
            Some([2.0, 0.0, 0.0, 0.0])
        );
        mem.set_u8(widget + 0x1b, 0).unwrap();
        assert_eq!(supply(&mem, widget, 0, ws).unwrap(), None);
    }

    #[test]
    fn split_size_scales_both_native_axes() {
        let mut mem = FlatMemory::new(0, (points::PLAYER_GLOBALS.base + 4) as usize);
        let widget = 0x400;
        mem.set_u32(points::PLAYER_GLOBALS.base, 0x100).unwrap();
        mem.set_u16(0x108, 2).unwrap();
        mem.set_u8(widget + 0x1b, input::SCREEN).unwrap();
        mem.set_u8(widget + 0x33, 1).unwrap();
        assert_eq!(split_basis(&mem, widget).unwrap(), Some([0.5, 0.5]));
        mem.set_u8(widget + 0x33, 0).unwrap();
        assert_eq!(split_basis(&mem, widget).unwrap(), None);
    }

    #[test]
    fn range_text_comes_from_the_widgets_inputs() {
        let mut mem = FlatMemory::new(0x1000, 0x200);
        let widget = 0x1100;
        mem.set_u8(widget + 0x1b, input::SCREEN).unwrap();
        mem.write(widget + 4, &[input::RANGE, 3, 4, 3]).unwrap();
        let units = format_text(&mem, widget, &[-12.875, 0.0, 0.0, 0.0])
            .unwrap()
            .unwrap();
        assert_eq!(String::from_utf16(&units).unwrap(), "-0012.875");
        mem.set_u8(widget + 0x1b, 0).unwrap();
        assert_eq!(format_text(&mem, widget, &[1.0; 4]).unwrap(), None);
    }

    #[test]
    fn bitmap_draw_resolves_the_vehicle_snapshot_for_its_actual_user() {
        let mut mem = FlatMemory::new(0x1000, 0x2000);
        let (ws, rows) = (0x1600, 0x1800);
        mem.set_u32(ws, 0xe001_0002).unwrap();
        let (user, actual) = owner(2, Some(ws)).unwrap();
        assert_eq!((user, actual), (2, ws));
        let row = Slot::Vehicle.row(rows, user);
        mem.set_u32(row, 0xe001_0002).unwrap();
        mem.set_u32(row + 4 + 7 * 4, 123).unwrap();
        assert_eq!(
            warning_start(&mem, rows, user, mem.u32(actual).unwrap(), 7).unwrap(),
            123
        );
        assert_eq!(owner(2, None), None);
        assert_eq!(owner(4, Some(ws)), None);
    }

    #[test]
    fn sniper_readouts_keep_the_sign_and_authored_precision() {
        assert_eq!(target_text(-12.875, 4, 3, 3), "-0012.875");
        assert_eq!(target_text(3.75, 4, 3, 3), "0003.750");
        assert!(target_text(f32::NAN, 4, 3, 3).is_empty());
    }
}
