//! Live structure switches (docs/extensions/agent/agent-api-render-checks.md,
//! "Structure toggles"): `render.toggle`'s `structure.*` names hide a whole
//! layer's structure parts, or one part of one cluster or placement in every
//! layer it draws in. Read where a stage takes its structure parts
//! (`native_world_glue`'s layer-3 selection, `native_layers_glue`'s runs);
//! objects are not touched (`pass.*` switches those). Every part draws at
//! start; nothing here is saved.
//!
//! | name                            | hides                                   |
//! |---------------------------------|-----------------------------------------|
//! | `structure.layer<N>`            | the structure parts of layer `N` (0..32) |
//! | `structure.cluster<C>.part<P>`  | part `P` of cluster `C`, in any layer    |
//! | `structure.instance<I>.part<P>` | part `P` of placement `I`, in any layer  |
//!
//! The first kind is declared up front, one toggle per layer; the others
//! exist from the first `render.toggle` that names them
//! (`hot_render::Hub::declare_toggle_family`).

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::world::Owner;

/// The prefix every structure toggle starts with.
pub const PREFIX: &str = "structure.";

/// Layers a `structure.layer<N>` toggle can name.
pub const LAYERS: u8 = 32;

/// What a `structure.*` name switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// Every structure part of the layer.
    Layer(u8),
    /// One part of one cluster or placement, in every layer.
    Part(Owner, u32),
}

impl Target {
    /// The toggle name that switches this target.
    pub fn toggle(self) -> String {
        match self {
            Target::Layer(n) => format!("structure.layer{n}"),
            Target::Part(Owner::Cluster(c), p) => format!("structure.cluster{c}.part{p}"),
            Target::Part(Owner::Instance(i), p) => format!("structure.instance{i}.part{p}"),
        }
    }

    /// The target a toggle name says, or why it says none.
    pub fn parse(name: &str) -> Result<Target, String> {
        let rest = name
            .strip_prefix(PREFIX)
            .ok_or_else(|| format!("{name:?} is not a structure toggle (structure.layer<N>, structure.cluster<C>.part<P>)"))?;
        let number = |s: &str, what: &str| -> Result<u32, String> {
            if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!("{name:?}: {what} {s:?} is not a number"));
            }
            s.parse()
                .map_err(|_| format!("{name:?}: {what} {s:?} is too large"))
        };
        if let Some(n) = rest.strip_prefix("layer") {
            let n = number(n, "layer")?;
            return u8::try_from(n)
                .ok()
                .filter(|n| *n < LAYERS)
                .map(Target::Layer)
                .ok_or_else(|| format!("{name:?}: layer {n} is not below {LAYERS}"));
        }
        let (owner, part) = rest
            .split_once(".part")
            .ok_or_else(|| format!("{name:?} is not structure.layer<N>, structure.cluster<C>.part<P> or structure.instance<I>.part<P>"))?;
        let owner = if let Some(c) = owner.strip_prefix("cluster") {
            Owner::Cluster(number(c, "cluster")?)
        } else if let Some(i) = owner.strip_prefix("instance") {
            Owner::Instance(number(i, "instance")?)
        } else {
            return Err(format!(
                "{name:?}: {owner:?} is neither clusterN nor instanceN"
            ));
        };
        let part = number(part, "part")?;
        Ok(Target::Part(owner, part))
    }
}

/// The layers hidden, a bit each.
static LAYERS_OFF: AtomicU32 = AtomicU32::new(0);
/// Whether any part is hidden: the check every frame reads first.
static ANY_PART: AtomicBool = AtomicBool::new(false);
static PARTS_OFF: Mutex<Option<HashSet<(Owner, u32)>>> = Mutex::new(None);

/// Hides (`on` false) or shows `target` from the next stage that reads it.
pub fn set_drawn(target: Target, on: bool) {
    match target {
        Target::Layer(n) => {
            let bit = 1u32 << n;
            if on {
                LAYERS_OFF.fetch_and(!bit, Ordering::Relaxed);
            } else {
                LAYERS_OFF.fetch_or(bit, Ordering::Relaxed);
            }
        }
        Target::Part(owner, part) => {
            let mut guard = PARTS_OFF.lock().unwrap_or_else(|e| e.into_inner());
            let set = guard.get_or_insert_with(HashSet::new);
            if on {
                set.remove(&(owner, part));
            } else {
                set.insert((owner, part));
            }
            ANY_PART.store(!set.is_empty(), Ordering::Release);
        }
    }
}

/// Applies a `structure.*` toggle name: the setter the hub's family calls.
pub fn apply(name: &str, on: bool) -> Result<(), String> {
    set_drawn(Target::parse(name)?, on);
    Ok(())
}

/// Whether layer `layer`'s structure parts draw.
pub fn layer_drawn(layer: u8) -> bool {
    layer >= LAYERS || LAYERS_OFF.load(Ordering::Relaxed) & (1 << layer) == 0
}

/// Whether part `part` of `owner` draws, apart from its layer.
pub fn part_drawn(owner: Owner, part: u32) -> bool {
    if !ANY_PART.load(Ordering::Acquire) {
        return true;
    }
    !PARTS_OFF
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|s| s.contains(&(owner, part)))
}

/// Whether a structure part of layer `layer` draws: its layer and its own
/// switch both on.
pub fn drawn(layer: u8, owner: Owner, part: u32) -> bool {
    layer_drawn(layer) && part_drawn(owner, part)
}

/// Whether anything is hidden: a stage that sees `false` has nothing to
/// filter.
pub fn any_hidden() -> bool {
    LAYERS_OFF.load(Ordering::Relaxed) != 0 || ANY_PART.load(Ordering::Acquire)
}

/// `parts` without the ones hidden in `layer`, in order.
pub fn retain_drawn(layer: u8, parts: &mut Vec<(Owner, u32)>) {
    if !any_hidden() {
        return;
    }
    parts.retain(|&(owner, part)| drawn(layer, owner, part));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_parse_to_their_targets_and_back() {
        for (name, target) in [
            ("structure.layer3", Target::Layer(3)),
            ("structure.layer15", Target::Layer(15)),
            (
                "structure.cluster12.part2",
                Target::Part(Owner::Cluster(12), 2),
            ),
            (
                "structure.instance4.part0",
                Target::Part(Owner::Instance(4), 0),
            ),
            (
                "structure.cluster12.part300",
                Target::Part(Owner::Cluster(12), 300),
            ),
        ] {
            assert_eq!(Target::parse(name), Ok(target), "{name}");
            assert_eq!(target.toggle(), name);
        }
    }

    #[test]
    fn a_name_that_is_none_is_refused_with_why() {
        for (name, why) in [
            ("pass.sky", "not a structure toggle"),
            ("structure.layer", "not a number"),
            ("structure.layer32", "not below 32"),
            ("structure.layer-1", "not a number"),
            ("structure.cluster3", "is not structure.layer"),
            ("structure.cluster.part1", "not a number"),
            ("structure.cluster3.part4294967296", "too large"),
            ("structure.sky1.part0", "neither clusterN nor instanceN"),
        ] {
            let e = Target::parse(name).unwrap_err();
            assert!(e.contains(why), "{name}: {e}");
        }
    }

    #[test]
    fn a_layer_and_a_part_hide_independently_until_shown() {
        // One test owns the process-wide switches; clusters and layers here
        // are ones no other test names.
        let (a, b) = (Owner::Cluster(9001), Owner::Instance(9002));
        assert!(drawn(3, a, 1) && drawn(15, b, 0));
        let mut parts = vec![(a, 0), (a, 1), (b, 1)];
        retain_drawn(3, &mut parts);
        assert_eq!(parts.len(), 3, "nothing hidden: nothing filtered");

        apply("structure.layer15", false).unwrap();
        assert!(!layer_drawn(15) && layer_drawn(3));
        let mut parts = vec![(a, 0), (b, 1)];
        retain_drawn(15, &mut parts);
        assert!(parts.is_empty(), "every part of layer 15 is hidden");

        apply("structure.cluster9001.part1", false).unwrap();
        assert!(!part_drawn(a, 1) && part_drawn(a, 0) && part_drawn(b, 1));
        let mut parts = vec![(a, 0), (a, 1), (b, 1)];
        retain_drawn(3, &mut parts);
        assert_eq!(
            parts,
            [(a, 0), (b, 1)],
            "the one part leaves every layer it is in"
        );
        assert!(!drawn(5, a, 1));

        apply("structure.layer15", true).unwrap();
        apply("structure.cluster9001.part1", true).unwrap();
        assert!(drawn(15, a, 1) && !any_hidden());
        assert!(apply("structure.layer99", false).is_err());
    }
}
