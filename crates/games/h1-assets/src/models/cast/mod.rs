//! Rebuild the installed Halo 2 character meshes at CE detail levels.
//! Each character retains its authored rig, material slots and UVs.
//! See docs/games/h1/ai/ai-conversion.md.

use super::{Converted, h1, mode};
use std::io::{Error, Result};
use tags::repo::{LooseTag, TagSource};

mod ranks;
pub mod source;
#[cfg(test)]
mod tests;

fn invalid(s: impl Into<String>) -> Error {
    Error::new(std::io::ErrorKind::InvalidData, s.into())
}

// The close head includes the fingers and teeth. Pair its helmet to avoid
// the brow showing through the crown. Use the simpler shoulder
// contours and one layer of fur cards before sacrificing that silhouette.
// The Drone's next section retains the separate wing and shell draws.
fn ceiling(role: &str, region: &str) -> Result<usize> {
    match (role, region) {
        ("brute", "head" | "helmet") => Ok(4),
        ("brute", "hair") => Ok(2),
        ("brute" | "bugger", _) => Ok(3),
        _ => Err(invalid(format!("unknown character {role}"))),
    }
}

fn adapt(role: &str, model: &mut h1::Model) -> Result<()> {
    if role == "brute" {
        ranks::apply(model)?;
    }
    // Reindex only referenced sections, once per distinct section.
    // A -1 identifies an absent piece, not a request to draw section 0.
    let mut remap = vec![None; model.geometries.len()];
    let mut next = 0i16;
    let mut has_body = false;
    for region in &mut model.regions {
        let cap = ceiling(role, &region.name)?;
        for perm in &mut region.permutations {
            // Some permutations exist only up close. Keep these rather
            // than hiding a rank attachment with no lower detail mesh.
            if perm.lods[cap] >= 0 {
                let preferred = perm.lods[cap];
                perm.lods[cap..].fill(preferred);
            }
            has_body |= region.name == "body" && perm.lods[4] >= 0;
            for index in &mut perm.lods {
                if *index == -1 {
                    continue;
                }
                let slot = remap
                    .get_mut(*index as usize)
                    .ok_or_else(|| invalid(format!("{}: invalid section {index}", region.name)))?;
                if slot.is_none() {
                    *slot = Some(next);
                    next = next
                        .checked_add(1)
                        .ok_or_else(|| invalid("too many sections"))?;
                }
                *index = slot.unwrap();
            }
        }
    }
    if !has_body {
        return Err(invalid(format!("{role} has no body surface")));
    }
    let mut sections: Vec<_> = remap
        .into_iter()
        .zip(model.geometries.drain(..))
        .filter_map(|(index, geo)| index.map(|i| (i, geo)))
        .collect();
    sections.sort_unstable_by_key(|(i, _)| *i);
    model
        .geometries
        .extend(sections.into_iter().map(|(_, geo)| geo));
    Ok(())
}

/// Keep material indices aligned with the source shader table, including
/// slots that share one shader and sections used by more than one rank.
pub fn build(
    repo: &mut dyn TagSource,
    source: &LooseTag,
    role: &str,
    name: &str,
    rig: &h1::Model,
    shaders: Vec<map::TagId>,
) -> Result<Converted> {
    let mut model = source::read(repo, source, rig)?;
    adapt(role, &mut model)?;
    if model.shaders.len() != shaders.len() {
        return Err(invalid(format!(
            "{role} shader count differs from its source"
        )));
    }
    let opts = mode::ModelOptions {
        shaders,
        strips: false,
    };
    mode::convert_model(&model, name, &opts).map_err(|e| invalid(format!("{name}: {e}")))
}
