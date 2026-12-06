//! First-person eye heights on the player biped, in world units.
//! `unit.txt` places the standing and crouched values side by side.

use serde::{Deserialize, Deserializer};

use crate::{Error, Result};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CameraHeights {
    #[serde(deserialize_with = "height")]
    standing: f32,
    #[serde(deserialize_with = "height")]
    crouching: f32,
}

// The only public constructor is deserialization, which rejects NaN.
impl Eq for CameraHeights {}

fn height<'de, D: Deserializer<'de>>(input: D) -> std::result::Result<f32, D::Error> {
    let v = f32::deserialize(input)?;
    if v.is_finite() && v > 0.0 {
        Ok(v)
    } else {
        Err(serde::de::Error::custom(
            "camera height must be positive and finite",
        ))
    }
}

impl CameraHeights {
    pub fn write(self, unit: &mut [u8]) -> Result<()> {
        let eyes = unit.get_mut(0x218..0x220).ok_or(Error::Invalid(
            "player.elite.camera: incomplete biped camera fields",
        ))?;
        eyes[..4].copy_from_slice(&self.standing.to_le_bytes());
        eyes[4..].copy_from_slice(&self.crouching.to_le_bytes());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn height_pair_is_complete_and_finite() {
        for row in [
            "{standing: .nan, crouching: 0.3}",
            "{standing: 0.75, crouching: -.inf}",
            "{standing: 0.75, crouching: 0}",
            "{standing: 0.75}",
        ] {
            assert!(
                serde_yaml_ng::from_str::<CameraHeights>(row).is_err(),
                "{row}"
            );
        }
        let camera: CameraHeights =
            serde_yaml_ng::from_str("{standing: 0.75, crouching: 0.3}").unwrap();
        let mut truncated = [0x55; 0x21f];
        assert!(camera.write(&mut truncated).is_err());
        assert_eq!(truncated, [0x55; 0x21f]);
    }
}
