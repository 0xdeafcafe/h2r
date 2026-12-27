//! The structures and buildings a shared level names, cut from the disc of
//! whoever builds it (docs/apps/studio/shared-recipes.md, "Building it").

use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use building_chunks::Form;
use building_kit::Style;
use content_hash::Sha256;
use editor_core::MapSource;
use structure_pack::placed::Building;
use structure_pack::{Cutter, Packed, Recipe};

use crate::chunks::{Ready, styles};
use crate::pack;

/// Cuts from `source`, and keeps a building style's structures in the cache
/// folder `cache`, as the Building tool does.
pub struct OffDisc {
    pub source: MapSource,
    pub cache: PathBuf,
}

/// What the geometry of a building is kept under: its name, and what its file
/// says.
pub fn building_key(name: &str, form: &Form) -> Result<String> {
    let sum = Sha256::of(form.to_yaml()?.as_bytes()).to_string();
    Ok(format!("{name}-{}", &sum[..12]))
}

impl OffDisc {
    /// The bytes of map `stem` of the disc, whole.
    pub fn map(&self, stem: &str) -> Result<Vec<u8>, String> {
        let read = || -> Result<Vec<u8>> {
            let (path, region) = self.source.location(stem)?;
            let mut file = std::fs::File::open(&path).with_context(|| path.display().to_string())?;
            let mut out = Vec::new();
            match region {
                Some((from, long)) => {
                    file.seek(SeekFrom::Start(from))?;
                    let read = file.take(long).read_to_end(&mut out)?;
                    anyhow::ensure!(read as u64 == long, "{stem} is cut short");
                }
                None => {
                    file.read_to_end(&mut out)?;
                }
            }
            Ok(out)
        };
        read().map_err(told)
    }

    fn style(&self, form: &Form) -> Result<Style> {
        let known = styles(&self.source)?.into_iter().find(|s| s.key == form.style);
        known.with_context(|| format!("this disc has no buildings of the style {}", form.style))
    }

    fn make(&self, dir: &std::path::Path, building: &Building, text: &str) -> Result<Packed> {
        let form = Form::parse(text)?;
        let key = building_key(&building.name, &form)?;
        if key != building.key {
            bail!("{} is not the building the level has: {key}, not {}", building.file, building.key);
        }
        let ready = Ready::open(&self.cache, &self.source, &self.style(&form)?, false)?;
        let held = ready.styled.hold_form(&form)?;
        let files = ready.textures(&self.source, dir, &ready.styled.materials_of(&held))?;
        Ok(ready.styled.standing(&held, &key, &building.name, &|m| files.get(&m).cloned()).packed)
    }
}

/// An error and everything it came from, on one line.
fn told(e: anyhow::Error) -> String {
    format!("{e:#}")
}

impl Cutter for OffDisc {
    fn levels(&self, form: &str) -> Result<Vec<String>, String> {
        let form = Form::parse(form).map_err(|e| e.to_string())?;
        Ok(self.style(&form).map_err(told)?.levels)
    }

    fn structures(&self, data: &std::path::Path, recipes: &[Recipe]) -> Result<(), String> {
        pack::add(&self.source, data, recipes).map(|_| ()).map_err(told)
    }

    fn building(&self, dir: &std::path::Path, building: &Building, form: &str) -> Result<Packed, String> {
        self.make(dir, building, form).map_err(|e| format!("{}: {}", building.name, told(e)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_building_is_known_by_its_name_and_its_file() {
        let form = |seed| Form {
            version: 1,
            style: "delta-stone".into(),
            seed,
            base: "hall".into(),
            steps: Vec::new(),
            sources: Vec::new(),
        };
        let key = building_key("temple", &form(1)).unwrap();
        assert!(key.starts_with("temple-") && key.len() == "temple-".len() + 12, "{key}");
        assert_eq!(key, building_key("temple", &form(1)).unwrap());
        assert_ne!(key, building_key("temple", &form(2)).unwrap());
        assert_ne!(key, building_key("gate", &form(1)).unwrap());
    }

    #[test]
    fn a_disc_without_the_style_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let off = OffDisc { source: MapSource::Folder(dir.path().to_path_buf()), cache: dir.path().join("cache") };
        assert!(off.levels("not a building").is_err());
        assert_eq!(off.structures(dir.path(), &[]), Ok(()));
        assert!(off.map("invented").unwrap_err().contains("no invented.map"));
        std::fs::write(dir.path().join("invented.map"), b"daeh").unwrap();
        assert_eq!(off.map("Invented"), Ok(b"daeh".to_vec()));
    }
}
