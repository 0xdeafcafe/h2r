//! The function variable clears (`natives::function_variables`) over the
//! mock host's table and bodies.
use super::{Mock, call};
use crate::natives::{HostResult, NONE, function_variables::FunctionVariableHost};

impl FunctionVariableHost for Mock {
    fn free_function_variables(&mut self, owner: u32, name: Option<u32>) -> HostResult<()> {
        for variable in self.variables.values_mut() {
            if variable.0 == owner && name.is_none_or(|name| variable.1 == name) {
                variable.0 = NONE;
            }
        }
        Ok(())
    }
}

const OBJECT: u32 = 0xe000_0003;
const OTHER: u32 = 0xe000_0004;
const CLEAR: u32 = 0x002a_1770;
const CLEAR_ALL: u32 = 0x002a_17c0;

/// Slots 0 and 5 hold `OBJECT`'s variables 7 and 9, slot 6 holds another
/// object's 7, slot 9 `OBJECT`'s 7 again and slot 31 `OBJECT`'s 0x55.
fn table() -> Mock {
    let mut m = Mock::default();
    m.variables.extend([(0, (OBJECT, 7)), (5, (OBJECT, 9)), (6, (OTHER, 7)), (9, (OBJECT, 7)), (31, (OBJECT, 0x55))]);
    m
}

fn owners(m: &Mock) -> Vec<(u32, u32)> {
    m.variables.iter().map(|(&slot, &(owner, _))| (slot, owner)).collect()
}

#[test]
fn clearing_a_variable_frees_every_slot_of_that_object_and_name() {
    let mut m = table();
    assert_eq!(call(&mut m, CLEAR, &[OBJECT, 7]), 0);
    assert_eq!(owners(&m), [(0, NONE), (5, OBJECT), (6, OTHER), (9, NONE), (31, OBJECT)]);
}

#[test]
fn clearing_a_none_object_or_a_name_of_zero_or_none_frees_nothing() {
    for (object, name) in [(NONE, 7), (OBJECT, 0), (OBJECT, NONE), (OBJECT, 8)] {
        let mut m = table();
        call(&mut m, CLEAR, &[object, name]);
        assert_eq!(owners(&m), [(0, OBJECT), (5, OBJECT), (6, OTHER), (9, OBJECT), (31, OBJECT)], "{object:#x} {name:#x}");
    }
}

#[test]
fn clearing_all_frees_the_objects_slots_and_its_flag() {
    let mut m = table();
    m.body.insert((OBJECT, 0xc0), 0xaa00_0200 | 0x55);
    assert_eq!(call(&mut m, CLEAR_ALL, &[OBJECT]), 0);
    assert_eq!(owners(&m), [(0, NONE), (5, NONE), (6, OTHER), (9, NONE), (31, NONE)]);
    assert_eq!(m.body[&(OBJECT, 0xc0)], 0xaa00_0055, "only bit 1 of the byte +0xc1 goes");
}

#[test]
fn clearing_all_leaves_an_object_that_owns_nothing_alone() {
    let mut m = table();
    m.body.insert((OBJECT, 0xc0), 0xaa00_fd55);
    call(&mut m, CLEAR_ALL, &[OBJECT]);
    assert_eq!(owners(&m), [(0, OBJECT), (5, OBJECT), (6, OTHER), (9, OBJECT), (31, OBJECT)]);
    assert_eq!(m.body[&(OBJECT, 0xc0)], 0xaa00_fd55);
    call(&mut m, CLEAR_ALL, &[NONE]);
    assert_eq!(owners(&m).len(), 5);
}
