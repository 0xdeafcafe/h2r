//! Halo 2 builtins unnamed in a full or partial scenario set, identified
//! by position and signature (docs/games/h1/campaign/scripts.md, "Builtins named by position").
//! The rows, with the evidence for each, are `hs::identified`'s.

use crate::scripts::translate::H2Builtin;
use std::collections::HashMap;

pub use hs::identified::{IDENTIFIED, Identified, id};

/// Identifications not used yet; a held builtin stays missing and compiles
/// as a stub. Empty: the recordings (138 to 142) were held at converter
/// version 27, when Halo 1's event streams copied as they are faulted
/// Halo 2's player (a30's intro: a call through the handler table past its
/// end, from `0x001fb61e`), and play from version 28 with the streams
/// rewritten by `h1_campaign::recordings`.
pub const HELD: &[&str] = &[];

/// Adds each identification whose Halo 2 builtin is unnamed and has the
/// signature it expects to `builtins`, except those [`HELD`].
pub fn name_unnamed(builtins: &mut HashMap<String, H2Builtin>, c: &hs::Catalog) {
    for e in IDENTIFIED.iter().chain(crate::scripts::unit_builtins::RETAIL_BUILTINS) {
        name_one(builtins, c, e);
    }
}

pub(crate) fn name_one(
    builtins: &mut HashMap<String, H2Builtin>,
    c: &hs::Catalog,
    e: &Identified,
) {
    let ty = |t: u16| c.type_name(t).ok();
    let Ok(f) = c.function(e.index) else {
        return;
    };
    if e.name == "cs_grenade" && f.evaluate() != 0x002a_7850 {
        return;
    }
    let signature = ty(f.return_type()) == Some(e.returns)
        && f.parameters().len() == e.parameters.len()
        && f.parameters().iter().zip(e.parameters).all(|(&p, want)| ty(p) == Some(*want));
    let flashlight_alias = e.index == 312
        && e.name == "units_set_desired_flashlight_state"
        && f.name().is_none_or(|name| name == "ai_braindead_by_unit");
    if (f.name().is_some() && !flashlight_alias)
        || !signature
        || builtins.contains_key(e.name)
        || (!flashlight_alias && builtins.values().any(|b| b.index == e.index))
        || HELD.contains(&e.name)
    {
        return;
    }
    builtins.insert(
        e.name.to_owned(),
        H2Builtin {
            index: e.index,
            return_type: f.return_type(),
            parameters: f.parameters().to_vec(),
            special: f.flags() & 2 != 0,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::IDENTIFIED;

    /// No two identifications share a Halo 2 index or a Halo 1 name, and
    /// they are in index order.
    #[test]
    fn identifications_do_not_collide() {
        for (i, a) in IDENTIFIED.iter().enumerate() {
            for b in &IDENTIFIED[i + 1..] {
                assert_ne!(a.index, b.index, "{} and {}", a.name, b.name);
                assert_ne!(a.name, b.name);
            }
        }
        assert!(IDENTIFIED.windows(2).all(|w| w[0].index < w[1].index));
        let mut slots = std::collections::HashSet::new();
        for e in IDENTIFIED.iter().chain(crate::scripts::unit_builtins::RETAIL_BUILTINS) {
            assert!(slots.insert(e.index), "duplicate slot {}", e.index);
        }
        for e in crate::scripts::unit_builtins::RUNTIME_SLOTS {
            assert!(slots.insert(e.index), "duplicate slot {}", e.index);
            assert_ne!(e.index, 300, "reserved by the AI-control lane");
        }
    }
}
