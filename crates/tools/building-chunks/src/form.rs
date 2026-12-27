//! A building's own file: which structure it began as, and what was done to
//! it. It holds names and numbers only; the geometry is read from the
//! player's disc each time.

use serde::{Deserialize, Serialize};
use structure_pack::Recipe;

use crate::mass::Mass;
use crate::source::Source;
use crate::step::{Seam, Step, apply};
use crate::{Error, Result};

const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Form {
    pub version: u32,
    /// A `building_kit::Style::key`.
    pub style: String,
    pub seed: u64,
    /// The key of the structure it began as.
    pub base: String,
    pub steps: Vec<Step>,
    /// Every structure it takes from, so that finding them another way later
    /// does not change it.
    pub sources: Vec<Recipe>,
}

impl Form {
    pub fn new(style: &str, seed: u64, base: usize, steps: &[Step], sources: &[Source]) -> Form {
        let base = &sources[base].key;
        let uses = |s: &&Source| {
            let joined = |step: &Step| match step {
                Step::Join { with, .. } | Step::Attach { with, .. } => *with == s.key,
                Step::Swap { with, .. } => with.as_ref() == Some(&s.key),
                _ => false,
            };
            s.key == *base || steps.iter().any(joined)
        };
        Form {
            version: VERSION,
            style: style.into(),
            seed,
            base: base.clone(),
            steps: steps.to_vec(),
            sources: sources
                .iter()
                .filter(uses)
                .map(|s| s.recipe.clone())
                .collect(),
        }
    }

    pub fn parse(yaml: &str) -> Result<Form> {
        let form: Form = serde_yaml_ng::from_str(yaml).map_err(|e| Error::Unread(e.to_string()))?;
        if form.version == VERSION {
            Ok(form)
        } else {
            let says = format!("version {}, and this reads {VERSION}", form.version);
            Err(Error::Unread(says))
        }
    }

    pub fn to_yaml(&self) -> Result<String> {
        serde_yaml_ng::to_string(self).map_err(|e| Error::Unread(e.to_string()))
    }

    /// The building, from its structures read off the disc.
    pub fn build(&self, sources: &[Source]) -> Result<(Mass, Vec<Seam>)> {
        let base = sources
            .iter()
            .find(|s| s.key == self.base)
            .ok_or_else(|| Error::Missing(self.base.clone()))?;
        let (mut mass, mut seams) = (base.mass.clone(), Vec::new());
        for step in &self.steps {
            let (next, made) = apply(&mass, step, sources)?;
            mass = next;
            seams.extend(made);
        }
        Ok((mass, seams))
    }
}
