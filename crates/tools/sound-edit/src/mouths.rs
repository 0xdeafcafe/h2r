//! The mouths given to a sound that came without them, `<name>.mouth.yaml`
//! (docs/formats/tags/sound.md, "Giving a sound a mouth"). The sound's own
//! audio stays where it is: the build writes these curves beside it.

use serde::{Deserialize, Serialize};

use crate::lipsync::HZ;

/// How the file of one sound's mouths ends.
pub const EXTENSION: &str = ".mouth.yaml";

/// The most ticks in a curve: the game counts them in 16 bits.
pub const MOST_TICKS: usize = 32_768;

/// The mouth of one take: the take by its pitch range and its place there,
/// how far open the jaw is at each tick, 255 all the way, and the facial
/// sequence that is played with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakeMouth {
    #[serde(default)]
    pub range: usize,
    #[serde(default)]
    pub permutation: usize,
    pub curve: Vec<u8>,
    /// As the game has it, and left out for the one the take has.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facial: Vec<u8>,
}

/// Every mouth a sound is given.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mouths {
    /// These are all the mouths the sound has: those it came with are not
    /// read. A sound whose mouths are in a shared cache, which a build has
    /// not got, is given a mouth no other way.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole: bool,
    pub takes: Vec<TakeMouth>,
}

impl Mouths {
    pub fn from_yaml(text: &str) -> Result<Self, String> {
        let mouths: Self = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
        mouths.check()?;
        Ok(mouths)
    }

    pub fn to_yaml(&self) -> String {
        serde_yaml_ng::to_string(self).unwrap_or_default()
    }

    /// Each take is there once, with a curve the game can count.
    pub fn check(&self) -> Result<(), String> {
        if self.takes.is_empty() {
            return Err("takes: it gives no take a mouth".into());
        }
        for (i, take) in self.takes.iter().enumerate() {
            let at = (take.range, take.permutation);
            let ticks = take.curve.len();
            let alone = self.whole && !take.facial.is_empty();
            if (ticks == 0 && !alone) || ticks > MOST_TICKS {
                return Err(format!(
                    "takes[{i}]: a curve has 1 to {MOST_TICKS} ticks ({} seconds), this one has {ticks}",
                    MOST_TICKS / HZ as usize
                ));
            }
            if self.takes[..i]
                .iter()
                .any(|t| (t.range, t.permutation) == at)
            {
                return Err(format!(
                    "takes[{i}]: take {} of range {} is there twice",
                    at.1, at.0
                ));
            }
        }
        Ok(())
    }

    pub fn get(&self, range: usize, permutation: usize) -> Option<&[u8]> {
        let take = self
            .takes
            .iter()
            .find(|t| (t.range, t.permutation) == (range, permutation));
        take.map(|t| t.curve.as_slice())
    }

    /// Give a take `curve`, or take its mouth away with none. Its facial
    /// sequence stays with it.
    pub fn put(&mut self, range: usize, permutation: usize, curve: Option<&[u8]>) {
        let had = self
            .takes
            .iter_mut()
            .find(|t| (t.range, t.permutation) == (range, permutation));
        let facial = had.map(|t| std::mem::take(&mut t.facial));
        self.takes
            .retain(|t| (t.range, t.permutation) != (range, permutation));
        if let Some(curve) = curve {
            self.takes.push(TakeMouth {
                range,
                permutation,
                curve: curve.to_vec(),
                facial: facial.unwrap_or_default(),
            });
            self.takes.sort_by_key(|t| (t.range, t.permutation));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_take_is_given_one_mouth_and_the_file_reads_back() {
        let mut mouths = Mouths::default();
        mouths.put(1, 0, Some(&[9]));
        mouths.put(0, 2, Some(&[1, 2, 3]));
        mouths.put(0, 2, Some(&[4, 5]));
        assert_eq!(mouths.get(0, 2), Some(&[4, 5][..]));
        assert_eq!(mouths.takes[0].permutation, 2, "in the order of the takes");
        assert_eq!(Mouths::from_yaml(&mouths.to_yaml()), Ok(mouths.clone()));
        mouths.put(0, 2, None);
        assert_eq!((mouths.get(0, 2), mouths.takes.len()), (None, 1));
    }

    #[test]
    fn a_curve_the_game_cannot_count_is_refused() {
        let one = |curve: Vec<u8>| TakeMouth {
            range: 0,
            permutation: 0,
            curve,
            facial: Vec::new(),
        };
        let check = |takes: Vec<TakeMouth>| {
            Mouths {
                whole: false,
                takes,
            }
            .check()
        };
        assert_eq!(check(vec![one(vec![0; MOST_TICKS])]), Ok(()));
        let why = check(vec![one(vec![0; MOST_TICKS + 1])]).unwrap_err();
        assert!(why.contains("32769"), "{why}");
        assert!(check(vec![one(Vec::new())]).is_err());
        assert!(check(Vec::new()).is_err());
        let why = check(vec![one(vec![1]), one(vec![2])]).unwrap_err();
        assert!(why.contains("twice"), "{why}");
    }

    #[test]
    fn a_facial_sequence_is_kept_beside_another_curve() {
        let own = "whole: true\ntakes:\n- curve: [1, 2]\n  facial: [7]\n- permutation: 1\n  curve: []\n  facial: [8]\n";
        let mut mouths = Mouths::from_yaml(own).unwrap();
        mouths.put(0, 0, Some(&[3]));
        assert_eq!(
            (mouths.get(0, 0), &mouths.takes[0].facial),
            (Some(&[3][..]), &vec![7])
        );
        assert_eq!(Mouths::from_yaml(&mouths.to_yaml()), Ok(mouths));
        // One that is not all there is says nothing of a sequence by itself.
        assert!(Mouths::from_yaml(&own.replace("whole: true\n", "")).is_err());
    }
}
