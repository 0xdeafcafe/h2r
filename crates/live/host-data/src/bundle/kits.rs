//! Package the desktop command's staged Firefight kits. Keep their
//! original map bytes and list the package IDs in `firefight/kits.json`.
//! The host places the leased map's kit with [`crate::install_firefight_kit`].

use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use super::{Payload, Source};
use crate::{Error, FIREFIGHT_DIR, KIT_INDEX, KitIndex};

/// The owner's tag tree and the command that turns it into per-map kits.
pub struct FirefightKits {
    /// The extracted tag tree (`--tags`).
    pub tags: PathBuf,
    /// Called once after the bundle's inputs and output have been checked.
    pub prepare: PrepareKits,
}

/// A preparation failure refuses each multiplayer map with the same reason.
pub type PrepareKits = fn(&Path) -> Result<Box<dyn KitBuilder>, String>;

/// A prepared builder, supplied by the desktop host command.
pub trait KitBuilder {
    /// The version to record in [`KitIndex`].
    fn version(&self) -> u32;

    /// Write the package under `out/<kit_dir(map)>` from the unstripped
    /// disc copy. Return its map ID or the reason this map has no kit.
    fn build(&self, map: &str, base: &[u8], out: &Path) -> Result<String, String>;
}

pub(super) struct KitMap {
    pub key: String,
    pub source: Source,
    pub size: u64,
    pub stripped: bool,
}

#[derive(Default)]
pub(super) struct KitsOut {
    pub built: usize,
    pub refused: Vec<(String, String)>,
    pub unstripped: usize,
}

pub(super) fn stage(
    maps: &[KitMap],
    kits: &FirefightKits,
    staging: &Path,
    payload: &mut Vec<Payload>,
) -> Result<KitsOut, Error> {
    let mut result = KitsOut::default();
    let builder = match (kits.prepare)(&kits.tags) {
        Ok(builder) => builder,
        Err(why) => {
            for map in maps {
                eprintln!("host-data: no Firefight kit for {}: {why}", map.key);
                result.refused.push((map.key.clone(), why.clone()));
            }
            return Ok(result);
        }
    };
    let out = staging.join(FIREFIGHT_DIR);
    crate::private_dir(&out, false)?;
    let mut index = KitIndex {
        kit: builder.version(),
        maps: BTreeMap::new(),
    };
    for map in maps {
        let mut base = Vec::new();
        map.source.open()?.read_to_end(&mut base)?;
        let dir = crate::kit_dir(&map.key);
        let id = match builder.build(&map.key, &base, &out) {
            Ok(id) => id,
            Err(why) => {
                eprintln!("host-data: no Firefight kit for {}: {why}", map.key);
                result.refused.push((map.key.clone(), why));
                continue;
            }
        };
        let mut names = Vec::new();
        for entry in fs::read_dir(out.join(&dir))? {
            names.push(entry?.file_name().into_string().map_err(|name| {
                Error::Bundle(format!("{dir} holds a non-UTF-8 file name {name:?}"))
            })?);
        }
        names.sort();
        for name in names {
            let path = out.join(&dir).join(&name);
            payload.push(Payload {
                path: format!("{FIREFIGHT_DIR}/{dir}/{name}"),
                size: fs::metadata(&path)?.len(),
                source: Source::File(path),
                sha256: String::new(),
            });
        }
        index.maps.insert(map.key.clone(), id);
        if map.stripped {
            // The patch applies only to the bytes the builder read.
            let path = format!("maps/{}.map", map.key);
            let file = payload
                .iter_mut()
                .find(|file| file.path.eq_ignore_ascii_case(&path))
                .ok_or_else(|| Error::Bundle(format!("{path} left the payload")))?;
            eprintln!(
                "host-data: {path} comes from the disc, not the stripped copy: its Firefight kit is bound to the disc map"
            );
            file.source = map.source.clone();
            file.size = map.size;
            result.unstripped += 1;
        }
    }
    if !index.maps.is_empty() {
        let json = serde_json::to_vec_pretty(&index)
            .map_err(|e| Error::Bundle(format!("writing {KIT_INDEX}: {e}")))?;
        let path = out.join(KIT_INDEX);
        let mut file = crate::new_private_file(&path)?;
        file.write_all(&json)?;
        file.sync_all()?;
        payload.push(Payload {
            path: format!("{FIREFIGHT_DIR}/{KIT_INDEX}"),
            size: json.len() as u64,
            source: Source::File(path),
            sha256: String::new(),
        });
    }
    payload.sort_by(|a, b| a.path.cmp(&b.path));
    result.built = index.maps.len();
    Ok(result)
}
