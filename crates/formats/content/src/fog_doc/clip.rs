//! Mists copied, as text between levels and between windows.
use serde::{Deserialize, Serialize};

use super::place::Place;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    pub mists: Vec<Place>,
}

impl Clip {
    pub fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// `None` for text that is no mist, or one no level can have.
    pub fn read(text: &str) -> Option<Self> {
        let clip: Self = serde_json::from_str(text.trim()).ok()?;
        let sound = clip.mists.iter().all(|m| m.problem().is_none());
        (sound && !clip.mists.is_empty()).then_some(clip)
    }
}

#[cfg(test)]
mod tests {
    use super::super::place::Shape;
    use super::*;

    #[test]
    fn a_copied_mist_reads_again_and_other_text_does_not() {
        let shape = Shape::drawn([0.0; 2], [4.0; 2], true, false).unwrap();
        let mist = Place::new("Over the pit", shape, 0.0, 1.5).laid(|[x, _]| Some(x * 0.5));
        let clip = Clip { mists: vec![mist] };
        assert_eq!(Clip::read(&clip.text()), Some(clip.clone()));
        let mut bad = clip;
        bad.mists[0].edge = f32::INFINITY;
        for text in ["a word", "{\"mists\":[]}", &bad.text()] {
            assert_eq!(Clip::read(text), None, "{text}");
        }
    }
}
