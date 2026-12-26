//! Which lightmap pages an edited light dirties
//! (docs/apps/studio/level-lights.md, "Partial bakes"). The pages' triangles
//! are read once for an open level's structures, on their own thread
//! ([`Surfaces`]); a light is then asked against them where it was and where
//! it is ([`LightAreas`]). An area, as `level_light::bake_dirty` calls what
//! it marks, is a lightmap page here.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc;

use cmd_live::lighting::pages::{Pages, lit_by};
use level_light::bake_dirty::Areas;
use scenario_edit::MapSource;

/// Each BSP's pages, or why they did not read.
type Read = BTreeMap<u16, Result<Pages, String>>;

/// The open level's lightmap pages.
#[derive(Default)]
pub struct Surfaces {
    /// The map and its BSPs' structure checksums they are read for.
    of: Option<(String, BTreeMap<u16, u32>)>,
    rx: Option<mpsc::Receiver<Read>>,
    /// `None` for a BSP whose did not read: a light there dirties the level.
    pub pages: BTreeMap<u16, Option<Pages>>,
    /// Why some BSP's did not read.
    pub error: Option<String>,
}

impl Surfaces {
    /// Reads `map`'s pages from `source`, unless they are read or being read.
    pub fn want(&mut self, map: &str, structures: &BTreeMap<u16, u32>, source: &MapSource) {
        if self
            .of
            .as_ref()
            .is_some_and(|(m, s)| m == map && s == structures)
        {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let (source, bsps) = (
            source.clone(),
            structures.keys().copied().collect::<Vec<u16>>(),
        );
        std::thread::spawn(move || {
            let read =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(&source, &bsps)))
                    .unwrap_or_else(|_| failed(&bsps, "the read panicked"));
            let _ = tx.send(read);
        });
        *self = Self {
            of: Some((map.to_owned(), structures.clone())),
            rx: Some(rx),
            ..Self::default()
        };
    }

    /// Takes a finished read; whether one is still in flight.
    pub fn reading(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        match rx.try_recv() {
            Ok(read) => self.take(read),
            Err(mpsc::TryRecvError::Empty) => return true,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.error = Some("the read of the level's pages stopped".into())
            }
        }
        self.rx = None;
        false
    }

    fn take(&mut self, read: Read) {
        let mut errors = Vec::new();
        for (bsp, pages) in read {
            let pages = pages
                .map_err(|why| errors.push(format!("BSP {bsp}: {why}")))
                .ok();
            self.pages.insert(bsp, pages);
        }
        self.error = (!errors.is_empty()).then(|| errors.join("; "));
    }

    /// The pages as a read of them gives, for a test.
    #[cfg(test)]
    pub fn of_test(pages: BTreeMap<u16, Pages>) -> Self {
        let mut held = Self::default();
        held.take(pages.into_iter().map(|(b, p)| (b, Ok(p))).collect());
        held
    }

    /// Whether a light's edit is told by its pages, or why it is not.
    pub fn told(&self) -> Result<(), String> {
        match &self.error {
            Some(why) => Err(why.clone()),
            None if self.rx.is_some() => Err("reading the level's pages".into()),
            None if self.pages.is_empty() => Err("the level's pages are not read".into()),
            None => Ok(()),
        }
    }
}

fn failed(bsps: &[u16], why: &str) -> Read {
    bsps.iter().map(|b| (*b, Err(why.to_owned()))).collect()
}

fn read(source: &MapSource, bsps: &[u16]) -> Read {
    let open = || -> Result<_, String> {
        let map = source.open().map_err(|e| format!("opening the map: {e}"))?;
        let mut files = ::assets::ResourceFiles::new();
        scenario_edit::scene::set_resource_files(&mut files, source)
            .map_err(|e| format!("the map's resources: {e}"))?;
        Ok((map, files))
    };
    let (mut map, mut files) = match open() {
        Ok(held) => held,
        Err(why) => return failed(bsps, &why),
    };
    bsps.iter()
        .map(|b| {
            (
                *b,
                Pages::read(&mut map, &mut files, *b).map_err(|e| format!("{e:#}")),
            )
        })
        .collect()
}

/// A level's light state: `tags::bake_lights::read`'s parts.
type Lights = [(String, Vec<u8>)];

/// The pages of the lights of a level as it was and as it is.
pub struct LightAreas<'a> {
    pub pages: &'a BTreeMap<u16, Option<Pages>>,
    pub lights: [&'a Lights; 2],
}

impl Areas for LightAreas<'_> {
    /// Every fixture of either state with this row: two `ligh` tags can have
    /// had it, or one that changed.
    fn fixture_reach(&self, row: &[u8]) -> Option<(u16, BTreeSet<u32>)> {
        let mut found: Option<(u16, BTreeSet<u32>)> = None;
        for state in self.lights {
            for (name, _) in state
                .iter()
                .filter(|(n, r)| n.starts_with("fixture[") && r == row)
            {
                let (_, ligh) = name.split_once("] ")?;
                let (_, light) = state
                    .iter()
                    .find(|(n, _)| n.strip_prefix("ligh ") == Some(ligh))?;
                let (bsp, pages) = lit_by(row, light, self.pages)?;
                match &mut found {
                    Some((held, all)) if *held == bsp || pages.is_empty() => all.extend(pages),
                    Some((_, all)) if !all.is_empty() => return None,
                    _ => found = Some((bsp, pages)),
                }
            }
        }
        found
    }

    fn pages_of(&self, _: u16, areas: &BTreeSet<u32>) -> Option<BTreeSet<u32>> {
        Some(areas.clone())
    }
}
