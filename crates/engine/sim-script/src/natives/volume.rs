//! Trigger volume tests (builtins at `0x2a0e40`..`0x2a0f20`). Each body is
//! checked against its evaluator's disassembly (`h2 disasm`).
use super::{Body, Host, HostResult, NONE, Spec, answer};
use hs::vm::Cell;

/// The scenario's trigger volumes.
pub trait VolumeHost {
    /// Whether the position of `object` (body `+0x30`, unchecked read) is
    /// inside trigger volume `volume` (`0x0011c470`): a volume whose
    /// attachment is missing, or whose scale is zero, holds nothing.
    fn volume_holds(&mut self, volume: i32, object: u32) -> HostResult<bool>;
}

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_0e40, "volume_test_object", volume_test_object as Body),
    Spec::new(0x002a_0ec0, "volume_test_objects", volume_test_objects),
    Spec::new(0x002a_0f20, "volume_test_objects_all", volume_test_objects_all),
];

/// The volume argument: a short, sign-extended.
fn volume(args: &[Cell]) -> i32 {
    i32::from(args[0].0 as u16 as i16)
}

/// `0x002a0e40` (`volume_test_object`): no object answers false.
fn volume_test_object(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let object = args[1].0;
    if object == NONE {
        return Ok(Cell(0));
    }
    Ok(answer(h.volume_holds(volume(args), object)?))
}

/// `0x0029f6c0`: the list's objects in chain order, up to its first none:
/// the first one inside (`all` clear) or every one (`all` set); an empty
/// list answers `all`.
fn walk(h: &mut dyn Host, args: &[Cell], all: bool) -> HostResult<Cell> {
    let list = args[1].0;
    let objects = if list == NONE { Vec::new() } else { h.list_objects(list)? };
    for object in objects.into_iter().take_while(|&o| o != NONE) {
        if h.volume_holds(volume(args), object)? != all {
            return Ok(answer(!all));
        }
    }
    Ok(answer(all))
}

/// `0x002a0ec0` (`volume_test_objects`).
fn volume_test_objects(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    walk(h, args, false)
}

/// `0x002a0f20` (`volume_test_objects_all`).
fn volume_test_objects_all(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    walk(h, args, true)
}
