//! Multiplayer player vitality, in the first global damage-info element of
//! the biped's model. Both the loose sandbox build and the standalone Halo 1
//! converter write these same two fields (docs/games/h1/multiplayer/multiplayer-sandbox.md).

use map::build::{TagPayload, TagSet};
use map::{FourCC, TagId};
use serde::Deserialize;

use crate::{Error, Result};

/// Maximum points in the body and shield pools of a sandbox representation.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Vitality {
    pub body: u16,
    pub shield: u16,
}

impl Vitality {
    /// Write only the two maximum floats in a model damage-info element.
    pub fn write(self, damage: &mut [u8]) -> Result<()> {
        if self.body == 0 || damage.len() < 0xf8 {
            return Err(Error::Invalid(
                "player vitality needs positive body points and a complete damage record",
            ));
        }
        damage[0x28..0x2c].copy_from_slice(&f32::from(self.body).to_le_bytes());
        damage[0x8c..0x90].copy_from_slice(&f32::from(self.shield).to_le_bytes());
        Ok(())
    }
}

#[derive(Deserialize)]
struct Sandbox {
    player: Player,
}

#[derive(Deserialize)]
struct Player {
    elite: Option<Elite>,
}

#[derive(Deserialize)]
struct Elite {
    unit: Unit,
    camera: Option<crate::camera::CameraHeights>,
    vitality: Option<Vitality>,
}

#[derive(Deserialize)]
struct Unit {
    path: String,
    group: String,
}

/// The Elite a standalone converter build has in element 3: the base map's
/// own `elite_mp`. A Halo 1 map carries no campaign Elite for the sandbox's
/// unit (`halo1\characters\elite\elite`, which a store build takes from a
/// campaign import), so its eye heights and vitality are for this one.
const STANDALONE_ELITE: &str = r"objects\characters\elite\elite_mp";
/// World units, using the cyborg's eye-to-head offset for each stance.
const STANDALONE_CAMERA: &str = "{standing: 0.697611, crouching: 0.419055}";

/// The standalone converter has no sandbox registry. Read its player from
/// the shipped Halo 1 sandbox, which the store build can override at load.
pub(crate) fn apply_halo1_elite(set: &mut TagSet) -> Result<()> {
    let sandbox: Sandbox = serde_yaml_ng::from_str(include_str!(
        "../../../../content/halo1/sandboxes/halo1.sandbox.yaml"
    ))
    .map_err(|e| Error::Objects(format!("halo1.sandbox.yaml: {e}")))?;
    let camera = serde_yaml_ng::from_str(STANDALONE_CAMERA)
        .map_err(|e| Error::Objects(format!("standalone Elite camera: {e}")))?;
    let elite = sandbox.player.elite.map(|e| Elite {
        unit: Unit {
            path: STANDALONE_ELITE.into(),
            group: "bipd".into(),
        },
        camera: Some(camera),
        ..e
    });
    apply_elite(set, elite)
}

fn apply_elite(set: &mut TagSet, elite: Option<Elite>) -> Result<()> {
    if set.cache_type != map::CacheType::Multiplayer {
        return Ok(());
    }
    let Some(Elite {
        unit,
        vitality,
        camera,
    }) = elite
    else {
        return Ok(());
    };
    if vitality.is_none() && camera.is_none() {
        return Ok(());
    }
    let biped = set
        .find(FourCC(*b"bipd"), &unit.path)
        .filter(|_| unit.group == "bipd")
        .ok_or_else(|| Error::Objects(format!("player.elite.unit: missing biped {}", unit.path)))?;
    if let Some(vitality) = vitality {
        apply_to_biped(set, biped, vitality)?;
    }
    if let Some(camera) = camera {
        let Some(TagPayload::Pinned { bytes, .. }) = set.tag_mut(biped).map(|t| &mut t.payload)
        else {
            return Err(Error::Invalid(
                "player.elite.camera: expected a pinned biped",
            ));
        };
        camera.write(bytes)?;
    }
    crate::globals::set_player_unit(set, biped, crate::globals::Players::MultiplayerElite)?;
    Ok(())
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn apply_to_biped(set: &mut TagSet, biped: TagId, vitality: Vitality) -> Result<()> {
    let Some(TagPayload::Pinned { bytes: unit, .. }) = set.tag(biped).map(|t| &t.payload) else {
        return Err(Error::Invalid(
            "player.elite.vitality: expected a pinned biped",
        ));
    };
    let model = word(unit, 0x38)
        .filter(|_| word(unit, 0x34) == Some(FourCC(*b"hlmt").as_u32()))
        .map(TagId)
        .ok_or(Error::Invalid(
            "player.elite.vitality: the biped has no model reference",
        ))?;
    let tag = set
        .tag_mut(model)
        .filter(|t| t.group == FourCC(*b"hlmt"))
        .ok_or(Error::Invalid(
            "player.elite.vitality: the biped's model is missing",
        ))?;
    let TagPayload::Pinned { address, bytes } = &mut tag.payload else {
        return Err(Error::Invalid(
            "player.elite.vitality: expected a pinned model",
        ));
    };
    let first = word(bytes, 0x64)
        .and_then(|va| va.checked_sub(*address))
        .filter(|&offset| offset >= 0xfc && word(bytes, 0x60) == Some(1))
        .and_then(|offset| bytes.get_mut(offset as usize..))
        .ok_or(Error::Invalid(
            "player.elite.vitality: invalid model global damage info",
        ))?;
    vitality.write(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::CacheType;

    #[test]
    fn pinned_converter_applies_the_camera_only_to_a_configured_mp_elite() {
        use crate::globals::{PLAYER_REPRESENTATION, PLAYER_REPRESENTATION_SIZE};
        let row = "unit: {group: bipd, path: elite}\n";
        for (cache, configured) in [
            (CacheType::Campaign, true),
            (CacheType::Multiplayer, false),
            (CacheType::Multiplayer, true),
        ] {
            let mut set = TagSet::new(cache, "sample", "sample");
            let mut globals = vec![0; 0x284 + 4 * PLAYER_REPRESENTATION_SIZE];
            globals[PLAYER_REPRESENTATION..PLAYER_REPRESENTATION + 4]
                .copy_from_slice(&4u32.to_le_bytes());
            globals[PLAYER_REPRESENTATION + 4..PLAYER_REPRESENTATION + 8]
                .copy_from_slice(&0x8284u32.to_le_bytes());
            set.globals = set
                .add_tag(
                    FourCC(*b"matg"),
                    "globals",
                    TagPayload::Pinned {
                        address: 0x8000,
                        bytes: globals,
                    },
                )
                .unwrap();
            let original = vec![0x4a; 0x240];
            let unit = set
                .add_tag(
                    FourCC(*b"bipd"),
                    "elite",
                    TagPayload::Pinned {
                        address: 0xa000,
                        bytes: original.clone(),
                    },
                )
                .unwrap();
            let yaml = if configured {
                format!("{row}camera: {{standing: 0.86, crouching: 0.54}}")
            } else {
                row.into()
            };
            apply_elite(&mut set, Some(serde_yaml_ng::from_str(&yaml).unwrap())).unwrap();
            let mut want = original;
            if cache == CacheType::Multiplayer && configured {
                want[0x218..0x21c].copy_from_slice(&0.86f32.to_le_bytes());
                want[0x21c..0x220].copy_from_slice(&0.54f32.to_le_bytes());
            }
            assert_eq!(
                set.tag(unit).unwrap().payload,
                TagPayload::Pinned {
                    address: 0xa000,
                    bytes: want
                }
            );
        }
    }

    #[test]
    fn pinned_converter_follows_the_bipeds_model_reference() {
        let mut set = TagSet::new(CacheType::Multiplayer, "test", "test");
        let mut bytes = vec![0xab; 0x200];
        bytes[0x60..0x64].copy_from_slice(&1u32.to_le_bytes());
        bytes[0x64..0x68].copy_from_slice(&0x8100u32.to_le_bytes());
        let model = set
            .add_tag(
                FourCC(*b"hlmt"),
                "actual model",
                TagPayload::Pinned {
                    address: 0x8000,
                    bytes: bytes.clone(),
                },
            )
            .unwrap();
        let mut unit = vec![0; 0x3c];
        unit[0x34..0x38].copy_from_slice(&FourCC(*b"hlmt").as_u32().to_le_bytes());
        unit[0x38..0x3c].copy_from_slice(&model.0.to_le_bytes());
        let biped = set
            .add_tag(
                FourCC(*b"bipd"),
                "player",
                TagPayload::Pinned {
                    address: 0x9000,
                    bytes: unit,
                },
            )
            .unwrap();
        let split = Vitality {
            body: 99,
            shield: 51,
        };
        apply_to_biped(&mut set, biped, split).unwrap();
        bytes[0x128..0x12c].copy_from_slice(&99f32.to_le_bytes());
        bytes[0x18c..0x190].copy_from_slice(&51f32.to_le_bytes());
        assert_eq!(
            set.tag(model).unwrap().payload,
            TagPayload::Pinned {
                address: 0x8000,
                bytes
            }
        );
        let TagPayload::Pinned { bytes, .. } = &mut set.tag_mut(model).unwrap().payload else {
            unreachable!()
        };
        bytes[0x64..0x68].copy_from_slice(&0x7fffu32.to_le_bytes());
        assert!(apply_to_biped(&mut set, biped, split).is_err());
    }

    /// The shipped sandbox names the campaign Elite, which a Halo 1 map does
    /// not carry: the standalone build asks for the base's `elite_mp`.
    #[test]
    fn standalone_converter_takes_the_bases_elite_not_the_sandboxs() {
        let sandbox: Sandbox = serde_yaml_ng::from_str(include_str!(
            "../../../../content/halo1/sandboxes/halo1.sandbox.yaml"
        ))
        .unwrap();
        let named = sandbox.player.elite.unwrap().unit.path;
        assert_eq!(named, r"halo1\characters\elite\elite");
        let mut set = TagSet::new(CacheType::Multiplayer, "sample", "sample");
        let why = apply_halo1_elite(&mut set).unwrap_err().to_string();
        assert!(why.contains(STANDALONE_ELITE), "{why}");
        assert!(!why.contains(&named), "{why}");
    }
}
