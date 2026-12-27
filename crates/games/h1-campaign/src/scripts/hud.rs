//! The legacy HUD builtins retained in the retail Halo 2 executable.
//! Evaluators and signatures are verified in docs/games/h1/campaign/text.md.

use std::collections::HashMap;

use crate::scripts::translate::H2Builtin;

/// Name, slot, retail evaluator address, return type and parameter types.
pub use hs::identified::HUD_BUILTINS as BUILTINS;

/// The slots `boot` installs, kept in `h1-contract`.
pub use h1_contract::hud_builtins::{
    CONTROL_BUILTINS, DISCARDED_EVALUATOR, SCENARIO_HELP_BUILTIN,
};

const BOOL_PARAM: &[&str] = &["boolean"];

pub(crate) fn identify(builtins: &mut HashMap<String, H2Builtin>, catalog: &hs::Catalog) {
    let native = BUILTINS.iter().copied();
    let controls = CONTROL_BUILTINS
        .iter()
        .map(|&(name, index, _, _)| (name, index, DISCARDED_EVALUATOR, "void", BOOL_PARAM));
    for (name, index, evaluate, returns, parameters) in
        native.chain(controls).chain([SCENARIO_HELP_BUILTIN])
    {
        let Ok(builtin) = catalog.function(index) else {
            continue;
        };
        if builtin.evaluate() == evaluate
            && builtin.name().is_none_or(|existing| existing == name)
            && builtin.flags() & 2 == 0
            && catalog.type_name(builtin.return_type()).ok() == Some(returns)
            && builtin.parameters().len() == parameters.len()
            && builtin
                .parameters()
                .iter()
                .zip(parameters)
                .all(|(&ty, want)| catalog.type_name(ty).ok() == Some(*want))
        {
            builtins.insert(
                name.into(),
                H2Builtin {
                    index,
                    return_type: builtin.return_type(),
                    parameters: builtin.parameters().to_vec(),
                    special: false,
                },
            );
        }
    }
}

/// The shared Halo 1 and Halo 2 HUD anchor enumeration.
pub fn corner(token: &str) -> Option<u32> {
    let corners = [
        "top_right",
        "top_left",
        "bottom_left",
        "bottom_right",
        "center",
    ];
    corners
        .iter()
        .position(|name| name.eq_ignore_ascii_case(token))
        .map(|i| i as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hud_builtin_slots_are_distinct() {
        let mut slots = std::collections::BTreeSet::new();
        for slot in BUILTINS
            .iter()
            .map(|entry| entry.1)
            .chain(CONTROL_BUILTINS.iter().map(|entry| entry.1))
            .chain([SCENARIO_HELP_BUILTIN.1])
        {
            assert!(slots.insert(slot));
        }
        assert!(!slots.contains(&300));
        assert_eq!(corner("Bottom_Right"), Some(3));
        assert_eq!(corner("outside"), None);
    }
}
