//! Object function variables: the table `object_set_function_variable`
//! (`generated`, leaf `0x0010ab80`) fills and the two builtins that empty it
//! (`0x2a1770`, `0x2a17c0`; leaves `0x0010aca0` and `0x0010ace0`). Each body
//! is checked against its leaf's disassembly (`h2 disasm`).
//!
//! The table (`[0x005107f4]`) holds slots that each name a variable and an
//! easing, and has the object that owns each in a handle array after them. A
//! slot is free when its object is none. An object that owns any slot has
//! bit 1 of the byte `+0xc1` of its body set. The host owns the table's
//! layout: the builtins ask it to free the slots of an owner.
use super::object::{Access, Width, set_bits};
use super::{Body, Host, HostResult, NONE, Spec, VOID, handle};
use hs::vm::Cell;

/// The body byte that says the object owns function variables, and the bit.
const OWNER_FLAGS: u32 = 0xc1;
const OWNS_VARIABLES: u32 = 0x02;

/// The function variable table.
pub trait FunctionVariableHost {
    /// Free every slot `owner` holds (its owner becomes none, the name
    /// stays), only those that hold the variable `name` when one is given.
    fn free_function_variables(&mut self, owner: u32, name: Option<u32>) -> HostResult<()>;
}

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_1770, "object_clear_function_variable", clear_variable as Body),
    Spec::new(0x002a_17c0, "object_clear_all_function_variables", clear_all),
];

/// `0x002a1770` (`object_clear_function_variable`, leaf `0x0010aca0`): every
/// slot of `object` that holds `name` is freed. A none object, and a name of
/// 0 or none, free nothing.
fn clear_variable(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let (object, name) = (handle(args, 0), handle(args, 1));
    if object != NONE && name != 0 && name != NONE {
        h.free_function_variables(object, Some(name))?;
    }
    Ok(VOID)
}

/// `0x002a17c0` (`object_clear_all_function_variables`, leaf `0x0010ace0`):
/// an object whose body says it owns variables (the handle's index alone
/// reaches the body) has each of its slots freed, and then the flag cleared.
fn clear_all(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let object = handle(args, 0);
    if object == NONE {
        return Ok(VOID);
    }
    let unchecked = Access::Unchecked;
    let owned = h.body_read(object, unchecked, OWNER_FLAGS, Width::Byte)?.unwrap_or(0);
    if owned & OWNS_VARIABLES == 0 {
        return Ok(VOID);
    }
    h.free_function_variables(object, None)?;
    set_bits(h, object, unchecked, OWNER_FLAGS, OWNS_VARIABLES, false, Width::Byte)?;
    Ok(VOID)
}
