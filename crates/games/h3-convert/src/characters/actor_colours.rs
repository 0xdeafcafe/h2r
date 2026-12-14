//! Actor colour permutations are keyed by the source model's variant name.
//! Preserve channel and choice order, including empty channels and unkeyed
//! choices that share a block with rank colours.

use crate::structure::{block, floats, int};
use crate::{Result, invalid};
use h3_map::tag::Struct;
use map::FourCC;
use tags::defs::{self, Defs, Record, Val};

/// The default model variant and the matching, ordered colour choices.
#[derive(Debug, Clone, PartialEq)]
pub struct ActorColours {
    pub(super) default_variant: String,
    pub(super) channels: Vec<Record>,
}

pub(crate) fn read(
    root: &Struct,
    name: impl Fn(u32) -> Option<String>,
) -> Result<Option<ActorColours>> {
    let channels = block(root, "change_colors")?;
    let channel_def = Defs::builtin()
        .group(FourCC(*b"bipd"))
        .and_then(|d| d.child("unit.obje.change_colors"))
        .expect("Halo 2 biped colour channels");
    let choice_def = channel_def
        .child("initial_permutations")
        .expect("colour permutations");
    let mut out = Vec::with_capacity(channels.len());
    let mut named = false;
    for channel in channels {
        if !block(channel, "functions")?.is_empty() {
            return Err(invalid("unsupported actor colour functions"));
        }
        let mut choices = Vec::new();
        // The Halo 2 chooser builds a 32-bit mask of eligible rows.
        let permutations = block(channel, "initial_permutations")?;
        if permutations.len() > 32 {
            return Err(invalid("more than 32 actor colour choices in one channel"));
        }
        for row in permutations {
            let mut choice = defs::default_record(choice_def);
            let weight = row
                .float("weight")
                .filter(|v| v.is_finite() && *v >= 0.0)
                .ok_or_else(|| invalid("invalid actor colour weight"))?;
            set(&mut choice, "weight", Val::Float(weight))?;
            for field in ["color_lower_bound", "color_upper_bound"] {
                let rgb = floats::<3>(row, field)?;
                if !rgb.iter().all(|v| v.is_finite()) {
                    return Err(invalid(format!("invalid actor {field}")));
                }
                set(&mut choice, field, Val::floats(&rgb))?;
            }
            let id = int(row, "variant_name")? as u32;
            if id != 0 {
                let variant = name(id)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| invalid(format!("invalid actor colour variant {id:#x}")))?;
                set(&mut choice, "variant_name", Val::text(&variant))?;
                named = true;
            }
            choices.push(choice);
        }
        let mut dest = defs::default_record(channel_def);
        set(&mut dest, "initial_permutations", Val::Block(choices))?;
        out.push(dest);
    }
    if !named {
        return Ok(None);
    }
    let id = int(root, "default_model_variant")? as u32;
    let default_variant = if id == 0 {
        String::new()
    } else {
        name(id)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| invalid(format!("invalid default actor variant {id:#x}")))?
    };
    Ok(Some(ActorColours { default_variant, channels: out }))
}

fn set(record: &mut Record, field: &str, value: Val) -> Result<()> {
    record
        .set(field, value)
        .map_err(|e| invalid(format!("actor colour {field}: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters_tests::{Mem, block, float, read as tag, word};

    fn fixture() -> Mem {
        let mut b = vec![0; 0x580];
        block(&mut b, 0xd4, 3, 0x4e0);
        // The middle channel is empty. The final one shares two colour
        // choices with the first, in a different order from the model.
        for at in [0x4e0, 0x510] {
            block(&mut b, at, 2, 0x530);
        }
        for (offset, id) in [(0x530, 2), (0x550, 1)] {
            for (i, value) in [0.25, 0.5, 0.75, 0.0, 0.125, 1.0, 0.375]
                .into_iter()
                .enumerate()
            {
                float(&mut b, offset + 4 * i, value);
            }
            word(&mut b, offset + 0x1c, id);
        }
        Mem(b)
    }

    #[test]
    fn rank_names_ranges_and_empty_channel_survive_halo2_encoding() {
        let source = tag(&mut fixture(), "bipd");
        let colours = read(&source.root, |id| {
            ["", "minor", "captain_major"]
                .get(id as usize)
                .map(|s| s.to_string())
        })
        .unwrap()
        .unwrap();
        let d = Defs::builtin().group(FourCC(*b"bipd")).unwrap();
        let mut root = defs::default_record(d);
        root.set("unit.obje.change_colors", Val::Block(colours.channels))
            .unwrap();
        let built =
            defs::to_built_as(d, &root, tags::repo::TagFormat::Halo3, &mut |_| None).unwrap();
        let body = defs::from_built(d, &built).unwrap();
        let Some(Val::Block(channels)) = body.at("unit.obje.change_colors") else {
            panic!()
        };
        assert_eq!(channels.len(), 3);
        assert_eq!(channels[0], channels[2]);
        assert_eq!(
            channels[1].get("initial_permutations"),
            Some(&Val::Block(vec![]))
        );
        let Some(Val::Block(choices)) = channels[0].get("initial_permutations") else {
            panic!()
        };
        assert_eq!(
            choices[0].get("variant_name"),
            Some(&Val::text("captain_major"))
        );
        assert_eq!(choices[1].get("variant_name"), Some(&Val::text("minor")));
        assert_eq!(choices[0].get("weight"), Some(&Val::Float(0.25)));
        assert_eq!(
            choices[0].get("color_lower_bound"),
            Some(&Val::floats(&[0.5, 0.75, 0.0]))
        );
        assert_eq!(
            choices[0].get("color_upper_bound"),
            Some(&Val::floats(&[0.125, 1.0, 0.375]))
        );
    }

    #[test]
    fn invalid_names_cannot_become_unkeyed_colours() {
        let mut mem = fixture();
        assert!(read(&tag(&mut mem, "bipd").root, |_| None).is_err());
        for offset in [0x530, 0x550] {
            word(&mut mem.0, offset + 0x1c, 0);
        }
        assert!(
            read(&tag(&mut mem, "bipd").root, |_| None)
                .unwrap()
                .is_none()
        );
    }
}
