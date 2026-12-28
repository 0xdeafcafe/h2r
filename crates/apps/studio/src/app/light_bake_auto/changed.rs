//! How many lights of an area changed since it was last baked
//! (docs/apps/studio/light-lens.md, "Bake in the background"): the level's
//! light state is kept as it was when the area's whole bake was the newest,
//! and what differs from it now is asked against the area's pages.
use std::collections::BTreeMap;

use cmd_live::lighting::pages::{Pages, lit_by};

/// A level's light state: `tags::bake_lights::read`'s parts.
type Lights = [(String, Vec<u8>)];

/// The light state each area was last baked whole with, as far as this
/// session saw it.
#[derive(Default)]
pub struct Baked(BTreeMap<u16, Vec<(String, Vec<u8>)>>);

/// A placed light: its definition's path, its row and its definition.
type Light<'a> = (&'a str, &'a [u8], &'a [u8]);

fn placed(lights: &Lights) -> Vec<Light<'_>> {
    lights
        .iter()
        .filter(|(name, _)| name.starts_with("fixture["))
        .filter_map(|(name, row)| {
            let path = name.split_once("] ")?.1;
            let (_, light) = lights.iter().find(|(n, _)| n.strip_prefix("ligh ") == Some(path))?;
            Some((path, row.as_slice(), light.as_slice()))
        })
        .collect()
}

impl Baked {
    /// `bsps` stand baked whole with `lights`.
    pub fn take(&mut self, bsps: impl Iterator<Item = u16>, lights: &Lights) {
        for bsp in bsps {
            self.0.insert(bsp, lights.to_vec());
        }
    }

    /// How many lights that fall on `bsp` were placed, moved, changed or
    /// removed since. `None` where that is not known: its bake is older than
    /// this session, or the pages are not read. A light moved is one.
    pub fn changed(&self, bsp: u16, now: &Lights, pages: &BTreeMap<u16, Option<Pages>>) -> Option<usize> {
        let (mut gone, mut came) = (placed(self.0.get(&bsp)?), placed(now));
        gone.retain(|light| match came.iter().position(|other| other == light) {
            Some(at) => {
                came.swap_remove(at);
                false
            }
            None => true,
        });
        let here = |lights: &[Light<'_>]| -> Option<usize> {
            let mut count = 0;
            for (_, row, light) in lights {
                let (at, lit) = lit_by(row, light, pages)?;
                count += usize::from(at == bsp && !lit.is_empty());
            }
            Some(count)
        };
        Some(here(&gone)?.max(here(&came)?))
    }
}
