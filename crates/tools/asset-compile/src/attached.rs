use asset_flow::{Asset, Attach, Kind};

use crate::Refusal;

pub(super) enum Slot {
    Reference(u32),
    Attachment,
}

pub(super) fn slot(
    effect: bool,
    when: &str,
    group: [u8; 4],
    marker: &str,
) -> Result<Slot, &'static str> {
    let offset = match (effect, when, &group) {
        (true, "creation", b"effe") => 0x4c,
        (true, "dust", b"foot") => 0x294,
        (true, "plasma_vent", b"effe") => 0x2a4,
        (false, "suspension", b"snd!") => 0x284,
        (false, "hit", b"snd!") => 0x28c,
        (true, "exhaust" | "headlamps", b"effe" | b"ligh") | (false, "engine_idle", b"lsnd") => {
            return Ok(Slot::Attachment);
        }
        (_, "horn", _) => return Err("The compiler has no vehicle horn event"),
        (false, "engine_drive" | "skid" | "explode", _) => {
            return Err("The compiler cannot attach a sound at this vehicle event");
        }
        (true, "hit" | "explode", _) => {
            return Err("The compiler cannot attach an effect at this damage event");
        }
        _ => return Err("This event needs a different kind of tag"),
    };
    if marker.is_empty() {
        Ok(Slot::Reference(offset))
    } else {
        Err("This event cannot be attached to a mark")
    }
}

fn group(binding: &Attach, effect: bool) -> Result<[u8; 4], &'static str> {
    if let Some((group, _)) = binding
        .what
        .strip_prefix("tag:")
        .unwrap_or(&binding.what)
        .split_once(':')
    {
        return group
            .as_bytes()
            .try_into()
            .map_err(|_| "Use an address with a four-letter tag group");
    }
    if effect {
        if binding.what.ends_with(".effe.yaml") || binding.what.ends_with(".effe.yml") {
            return Ok(*b"effe");
        }
        return Err("Use an effect description ending in .effe.yaml");
    }
    if !binding.what.ends_with(".wav") {
        return Err("Import the sound as a WAV");
    }
    Ok(if binding.when == "engine_idle" {
        *b"lsnd"
    } else {
        *b"snd!"
    })
}

/// Why an authored attachment cannot go in a compiled vehicle. Used by the
/// page before enabling its level button and by both workspace build paths.
pub fn authored_refusal(asset: &Asset) -> Option<Refusal> {
    if asset.kind != Kind::Vehicle {
        return None;
    }
    for (name, material) in &asset.materials {
        if material.bumps.is_some() || material.shine.is_some() {
            return Some(Refusal::new(
                format!("materials.{name}"),
                "The vehicle compiler cannot make bump or shine maps from files",
                "Use an installed shader for those surfaces",
            ));
        }
    }
    for (bindings, effect) in [(&asset.effects, true), (&asset.sounds, false)] {
        for binding in bindings {
            let marker = binding.at.as_deref().unwrap_or_default();
            let result =
                group(binding, effect).and_then(|group| slot(effect, &binding.when, group, marker));
            let why = match result {
                Err(why) => why,
                Ok(_)
                    if !marker.is_empty()
                        && !asset.physics.marks.iter().any(|mark| mark.name == marker) =>
                {
                    "The attachment mark is absent"
                }
                Ok(_) => continue,
            };
            let side = if effect { "effects" } else { "sounds" };
            return Some(Refusal::new(
                format!("{side}.{}", binding.when),
                why,
                "Choose a supported event and source",
            ));
        }
    }
    None
}
