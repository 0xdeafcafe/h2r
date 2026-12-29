//! A level converted with nothing stored, for the check of the converters
//! over every map (`tests/parts`, docs/tools/import-check/import-check.md).

use super::*;

/// The maps of the disc and the Halo PC folders, listed as an import lists
/// them.
pub struct Sources {
    disc: DiscIndex,
    halo2: DiscRef,
    /// The store whose Halo 2 the levels name; only read.
    root: PathBuf,
    ce_dirs: Vec<PathBuf>,
    donors: Arc<Vec<TextDonor>>,
    list: Vec<Source>,
}

impl Sources {
    /// Reads the disc's directory and each folder's list of maps.
    pub fn open(halo1: DiscRef, halo2: DiscRef, ce: &[PathBuf], root: PathBuf, say: &mut dyn FnMut(String)) -> Result<Self> {
        let mut iso = halo1.open()?;
        let disc = Disc::open(&mut iso).with_context(|| halo1.label())?;
        let mut disc = DiscSource { src: halo1, iso, disc };
        let ce_dirs: Vec<PathBuf> = ce.iter().map(|d| ce_dir(d)).collect();
        let mut ce_list = Vec::new();
        for dir in &ce_dirs {
            ce_list.extend(ce_sources(dir)?);
        }
        let list = plan(disc_sources(&disc.disc)?, ce_list).sources;
        let donors = text_donors(&ce_dirs, Some(&mut disc), say);
        Ok(Self { disc: DiscIndex::from(&disc), halo2, root, ce_dirs, donors, list })
    }

    /// The levels, in import order.
    pub fn stems(&self) -> impl Iterator<Item = &str> {
        self.list.iter().map(|s| s.stem.as_str())
    }

    /// The tags the import of level `stem` would put for the level itself:
    /// its structures, lightmaps and scenario, and what only it has.
    pub fn level(&self, stem: &str) -> Result<h1_convert::level::LevelTags> {
        let source = self.list.iter().find(|s| s.stem == stem).with_context(|| format!("no map {stem}"))?;
        let opened = open_source(Some(&self.disc), source, &self.ce_dirs, &self.donors)?;
        let scenario = opened.h1.scenario().name.to_ascii_lowercase();
        let mut bases = Bases { root: self.root.clone(), modes: HashMap::new() };
        let templates = bases.mode(source.level)?;
        let set = match source.level {
            LevelKind::Multiplayer => opened.multiplayer_level(&scenario, &templates.base)?,
            LevelKind::Campaign => {
                let scripting = campaign_scripting(&self.disc.src, &self.halo2, &templates.repo).context("the scripts' tables")?;
                h1_campaign::convert_set(&opened.h1, &templates.base, &mut templates.repo, &campaign_options(scripting.as_ref()))?
            }
        };
        Ok(h1_convert::level::to_loose(&set, &|k| level_made(k, false))?)
    }
}
