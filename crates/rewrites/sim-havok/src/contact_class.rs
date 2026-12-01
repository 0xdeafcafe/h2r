//! The two contact subclasses whose `vt[+0x24]` wraps the contact builder
//! with schema records the solver runs as calls (docs/rewrites/sim-havok/havok-step.md,
//! "Constraints"): the class tables `0x00414d0c` (mass-scaled contact, build
//! `0x00315740`, scratch `0x00315720`) and `0x00414ce0` (driven contact, build
//! `0x00315620`, scratch `0x003155f0`). Both are `thiscall` on the constraint
//! with the pair words and the cursor (`ret 8`).
//!
//! A call record (`0x00320290`) is `{ (8 + size) << 8 | 0x0002000e, fn }` and
//! `size` payload bytes; the solver's handler for kind `0x0e` (`0x0031e0a6`)
//! calls `fn(rows, payload)` once per iteration, in stream order, and the
//! other passes step over it by its size byte. [`crate::solver`] decodes the
//! three functions and runs them.
use crate::island_solve::{CONSTRAINT_ENTITY_A, Fallback, why};
use crate::jacobian::{ContactArgs, Cursor, Fpu, Fx, Scratch, SCHEMA_CONTACT_HEADER, contact};
use crate::mem::Journal;
use crate::solver::{finite, load};
use x87::Mode;

/// The mass-scaled contact's `vt[+0x24]`.
pub const SCALED_BUILD: u32 = 0x0031_5740;
/// The driven contact's `vt[+0x24]`.
pub const DRIVEN_BUILD: u32 = 0x0031_5620;

/// The call functions a record names: scale both bodies' inverse masses by
/// the payload's two factors, put them back from the payload's saved words,
/// and add the payload's velocity's projection onto the two friction rows'
/// right-hand sides.
pub const CALL_SCALE: u32 = 0x0031_5280;
pub const CALL_RESTORE: u32 = 0x0031_52f0;
pub const CALL_OFFSET: u32 = 0x0031_5440;
/// The record's first word for a payload of `size` bytes.
pub const fn record(size: u32) -> u32 {
    (size + 8) << 8 | 0x0002_000e
}

/// The constraint's property key the driven contact reads on entity A
/// (`0x001cf380`), and its array: entries at `+0x30`, count `+0x34`.
const PROPERTY_KEY: u32 = 0x2003;
const ENTITY_PROPERTIES: u32 = 0x30;
const ENTITY_PROPERTY_COUNT: u32 = 0x34;
/// The constraint's factors (`+0x40`, `+0x44`; the driven one reads `+0x44`).
const FACTOR_A: u32 = 0x40;
const FACTOR_B: u32 = 0x44;
/// The inverse inertia and mass of an accumulator.
const MASS: u32 = 0x30;

/// The contact builder's arguments from the constraint (`0x0031bdf0`).
pub fn contact_args(j: &Journal, c: u32, pairs: u32) -> Result<ContactArgs, Fallback> {
    let at = |off: u32| j.get(c.wrapping_add(off)).ok_or(Fallback::Memory);
    Ok(ContactArgs {
        points: at(crate::jacobian::CONTACT_POINTS)?,
        count: at(crate::jacobian::CONTACT_COUNT)?,
        properties: at(crate::jacobian::CONTACT_PROPERTIES)?,
        friction: c.wrapping_add(crate::jacobian::CONTACT_FRICTION),
        pairs,
    })
}

/// A call record's header and payload words at the schema cursor, which
/// moves past the payload (`0x00320290`). The payload's words are put one
/// by one at `(offset, word)`; the rest stay what the buffer held.
fn put_record(s: &mut Scratch, cursor: &mut Cursor, size: u32, function: u32, words: &[(u32, u32)]) -> Result<(), Fallback> {
    let at = cursor.schemas;
    s.put(at, record(size)).ok_or(Fallback::Memory)?;
    s.put(at.wrapping_add(4), function).ok_or(Fallback::Memory)?;
    for &(off, word) in words {
        s.put(at.wrapping_add(8 + off), word).ok_or(Fallback::Memory)?;
    }
    cursor.schemas = at.wrapping_add(8 + size);
    Ok(())
}

/// `0x00315740`: a zero-output header (`0x0031f5e0`), the scale record, the
/// accumulators' inverse masses scaled by the constraint's two factors, the
/// contact builder's rows, then the masses put back and the restore record
/// holding their old words.
pub fn build_scaled(j: &mut Journal, s: &mut Scratch, fpu: Fpu, c: u32, pairs: u32, cursor: &mut Cursor) -> Result<(), Fallback> {
    if !fpu.masked() {
        return Err(Fallback::Float);
    }
    let word = |j: &Journal, at: u32| j.get(at).ok_or(Fallback::Memory);
    let acc = [word(j, pairs)?, word(j, pairs.wrapping_add(4))?];
    let factors = [word(j, c.wrapping_add(FACTOR_A))?, word(j, c.wrapping_add(FACTOR_B))?];
    if !factors.into_iter().all(finite) {
        return Err(why(Fallback::Float, "scaled contact: a non-finite mass factor"));
    }
    let mut saved = [[0u32; 4]; 2];
    for (k, a) in acc.into_iter().enumerate() {
        for (i, w) in saved[k].iter_mut().enumerate() {
            *w = s.get(a.wrapping_add(MASS + 4 * i as u32)).ok_or(Fallback::Memory)?;
        }
    }
    if !saved.iter().flatten().copied().all(finite) {
        return Err(why(Fallback::Float, "scaled contact: a non-finite inverse mass"));
    }
    // The header `0x0031f5e0`: id, the first row, no output, the two
    // accumulators, no stride.
    let at = cursor.schemas;
    for (i, v) in [SCHEMA_CONTACT_HEADER, cursor.rows, 0, acc[0], acc[1], 0].into_iter().enumerate() {
        s.put(at.wrapping_add(4 * i as u32), v).ok_or(Fallback::Memory)?;
    }
    cursor.schemas = at.wrapping_add(0x18);
    put_record(s, cursor, 0x30, CALL_SCALE, &[(0x20, factors[0]), (0x24, factors[1]), (0x28, acc[0]), (0x2c, acc[1])])?;
    // The masses the rows are built with, A then B, each word the factor
    // times the word in memory (a shared accumulator is scaled twice).
    let x = Fx { mode: Mode::from_cw(fpu.control) };
    for (k, a) in acc.into_iter().enumerate() {
        for i in 0..4 {
            let lane = a.wrapping_add(MASS + 4 * i);
            let scaled = x.st(x.mul(load(factors[k]), load(s.get(lane).ok_or(Fallback::Memory)?)));
            s.put(lane, scaled).ok_or(Fallback::Memory)?;
        }
    }
    let args = contact_args(j, c, pairs)?;
    contact(j, s, fpu, &args, cursor)?;
    put_record(
        s,
        cursor,
        0x30,
        CALL_RESTORE,
        &[
            (0x00, saved[0][0]),
            (0x04, saved[0][1]),
            (0x08, saved[0][2]),
            (0x0c, saved[0][3]),
            (0x10, saved[1][0]),
            (0x14, saved[1][1]),
            (0x18, saved[1][2]),
            (0x1c, saved[1][3]),
            (0x28, acc[0]),
            (0x2c, acc[1]),
        ],
    )?;
    for (k, a) in acc.into_iter().enumerate() {
        for i in 0..4 {
            s.put(a.wrapping_add(MASS + 4 * i), saved[k][i as usize]).ok_or(Fallback::Memory)?;
        }
    }
    Ok(())
}

/// `0x001cf380`: the value of the entity's first property keyed `0x2003`,
/// 0 when there is none.
fn property(j: &Journal, entity: u32) -> Result<u32, Fallback> {
    let count = j.get(entity.wrapping_add(ENTITY_PROPERTY_COUNT)).ok_or(Fallback::Memory)? as i32;
    let base = j.get(entity.wrapping_add(ENTITY_PROPERTIES)).ok_or(Fallback::Memory)?;
    for i in 0..count.max(0) as u32 {
        let entry = base.wrapping_add(8 * i);
        if j.get(entry).ok_or(Fallback::Memory)? == PROPERTY_KEY {
            return j.get(entry.wrapping_add(4)).ok_or(Fallback::Memory);
        }
    }
    Ok(0)
}

/// `0x00315620`: the contact builder's rows; then, when entity A has a
/// `0x2003` property and the contact added rows past its `48 n` of
/// point rows (the friction rows), a record holding the property's vector
/// times the constraint's `+0x44` and the address of the first of them.
pub fn build_driven(j: &mut Journal, s: &mut Scratch, fpu: Fpu, c: u32, pairs: u32, cursor: &mut Cursor) -> Result<(), Fallback> {
    if !fpu.masked() {
        return Err(Fallback::Float);
    }
    let start = cursor.rows;
    let args = contact_args(j, c, pairs)?;
    contact(j, s, fpu, &args, cursor)?;
    let entity = j.get(c.wrapping_add(CONSTRAINT_ENTITY_A)).ok_or(Fallback::Memory)?;
    let value = property(j, entity)?;
    if value == 0 {
        return Ok(());
    }
    // `lea ebx,[n + n * 2]; shl ebx,4`, compared with the rows added.
    let points = args.count.wrapping_mul(3).wrapping_shl(4);
    if cursor.rows.wrapping_sub(start) == points {
        return Ok(());
    }
    let factor = j.get(c.wrapping_add(FACTOR_B)).ok_or(Fallback::Memory)?;
    let mut velocity = [0u32; 4];
    for (i, w) in velocity.iter_mut().enumerate() {
        *w = j.get(value.wrapping_add(4 * i as u32)).ok_or(Fallback::Memory)?;
    }
    if !finite(factor) || !velocity.into_iter().all(finite) {
        return Err(why(Fallback::Float, "driven contact: a non-finite property vector or factor"));
    }
    let x = Fx { mode: Mode::from_cw(fpu.control) };
    let [a, b, cc, d] = velocity.map(|v| x.st(x.mul(load(factor), load(v))));
    put_record(s, cursor, 0x20, CALL_OFFSET, &[(0, a), (4, b), (8, cc), (0x0c, d), (0x10, start.wrapping_add(points))])
}
