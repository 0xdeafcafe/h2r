//! The active structure's pack owns its variants. A sandbox object can
//! name other exported images by the same bitmap and frame keys.
use std::collections::HashMap;
use std::fs::File;
use std::path::PathBuf;

use h3_tags::shader::{FrameInput, Halo3Shader, frame_key};
use level_packs::texture_pack::{self, Index, Pack, PackError, Texture};

pub(super) const MAX_FRAMES: u32 = 64;

struct Export {
    path: PathBuf,
    index: Option<Result<Index<File>, PackError>>,
}

impl Export {
    fn read(&mut self, key: u64) -> Option<Texture> {
        let path = &self.path;
        let index = self.index.get_or_insert_with(|| {
            File::open(path).map_err(PackError::from).and_then(Index::new).inspect_err(|e| {
                logging::warn!(target: "native_render", "{}: object texture index: {e}", path.display());
            })
        }).as_mut().ok()?;
        match index.read(key) {
            Ok(t) => t,
            Err(e) => {
                logging::warn!(target: "native_render", "{}: object texture {key:#x}: {e}", path.display());
                None
            }
        }
    }
}

/// One model loader's exported textures. The first request outside the
/// current pack indexes headers. A missing key is cached too.
#[derive(Default)]
pub(super) struct Textures {
    root: Option<PathBuf>,
    packs: Vec<Export>,
    loaded: HashMap<u64, Option<(usize, Texture)>>,
}

impl Textures {
    pub(super) fn new(root: Option<PathBuf>) -> Self {
        Self {
            root,
            ..Self::default()
        }
    }

    fn index(&mut self, root: PathBuf) {
        let dir = root.join(texture_pack::DIRECTORY);
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) => {
                logging::warn!(target: "native_render", "{}: object textures: {e}", dir.display());
                return;
            }
        };
        let mut paths = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some((stem, bsp)) = name.to_str().and_then(|s| s.rsplit_once("-bsp")) else {
                continue;
            };
            let Ok(bsp) = bsp.parse::<u16>() else {
                continue;
            };
            let path = entry.path().join(texture_pack::FILE);
            if path.is_file() {
                paths.push((stem.to_owned(), bsp, path));
            }
        }
        // The import visits multiplayer sources by stem, then BSP index.
        paths.sort();
        self.packs = paths
            .into_iter()
            .map(|(_, _, path)| Export { path, index: None })
            .collect();
    }

    fn load(&mut self, key: u64, source: Option<usize>) -> Option<usize> {
        if let Some(texture) = self.loaded.get(&key) {
            return texture.as_ref().map(|(i, _)| *i);
        }
        if let Some(root) = self.root.take() {
            self.index(root);
        }
        let texture = match source {
            Some(i) => self.packs[i].read(key).map(|t| (i, t)),
            None => self
                .packs
                .iter_mut()
                .enumerate()
                .find_map(|(i, export)| export.read(key).map(|t| (i, t))),
        };
        let found = texture.as_ref().map(|(i, _)| *i);
        self.loaded.insert(key, texture);
        found
    }

    pub(super) fn prepare(&mut self, pack: Option<&Pack>, shader: &Halo3Shader) {
        for key in shader.map_keys() {
            if !pack.is_some_and(|p| p.get(key).is_some()) && self.load(key, None).is_none() {
                logging::warn_once!(target: "native_render", "object texture {key:#x} missing from exported packs");
            }
        }
        if let Some(illum) = &shader.self_illum
            && let (Some(input), Some(base)) = (illum.frame, illum.maps[0])
            && !pack.is_some_and(|p| p.get(base).is_some())
            && let Some(source) = self.load(base, None)
        {
            let count = match input {
                FrameInput::Compass => MAX_FRAMES,
                FrameInput::AmmunitionOnes | FrameInput::AmmunitionTens => 11,
                _ => return,
            };
            for frame in 1..count {
                if self.load(frame_key(base, frame), Some(source)).is_none()
                    && input == FrameInput::Compass
                {
                    break;
                }
            }
        }
    }

    /// Each animation belongs to the pack supplying its first frame.
    /// A cached frame from another variant cannot extend its sequence.
    pub(super) fn frames<'a>(
        &'a self,
        pack: Option<&'a Pack>,
        base: u64,
    ) -> impl Fn(u64) -> bool + 'a {
        let local = pack.filter(|p| p.get(base).is_some());
        move |key| match local {
            Some(p) => p.get(key).is_some(),
            None => self.loaded.get(&key).is_some_and(Option::is_some),
        }
    }

    pub(super) fn get<'a>(&'a self, pack: Option<&'a Pack>, key: u64) -> Option<&'a Texture> {
        pack.and_then(|p| p.get(key))
            .or_else(|| self.loaded.get(&key)?.as_ref().map(|(_, t)| t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use h3_tags::shader::{SelfIllum, map_key};
    use texture_pack::{Curve, Format, path_for};

    #[test]
    fn sandbox_maps_read_exact_keys_across_packs_and_prioritize_the_current_bsp() {
        let dir = std::env::temp_dir().join(format!("h3-object-textures-{}", std::process::id()));
        let base = map_key(r"objects\fixture\base");
        let display = map_key(r"objects\fixture\display");
        let second = frame_key(display, 2);
        let texture = |key, value| Texture {
            key,
            width: 1,
            height: 1,
            format: Format::Rgba8,
            curve: Curve::Gamma2,
            levels: vec![vec![value; 4]],
        };
        let pack = |textures| Pack {
            structure_checksum: 1,
            textures,
        };
        let shader = Halo3Shader {
            blend: Some(base),
            self_illum: Some(SelfIllum {
                maps: [Some(display), None],
                frame: Some(FrameInput::AmmunitionOnes),
                ..Default::default()
            }),
            ..Default::default()
        };
        // Reverse creation order to check that the filesystem doesn't pick a variant.
        let local = pack(vec![
            texture(base, 42),
            texture(display, 8),
            texture(second, 9),
        ]);
        local.write(&path_for(&dir, "zulu", 0)).unwrap();
        pack(vec![texture(base, 17), texture(99, 1)])
            .write(&path_for(&dir, "alpha", 0))
            .unwrap();
        let mut maps = Textures::new(Some(dir.clone()));
        maps.prepare(Some(&local), &shader);
        assert!(maps.packs.is_empty(), "a complete BSP needs no extra index");
        assert_eq!(maps.load(base, None), Some(0));
        assert!(
            maps.packs[1].index.is_none(),
            "an earlier match skips the next pack"
        );
        maps.prepare(None, &shader);
        assert_eq!(maps.get(None, base), Some(&texture(base, 17)));
        assert_eq!(maps.get(None, second), Some(&texture(second, 9)));
        assert_eq!(maps.get(Some(&local), base), Some(&texture(base, 42)));
        let short = pack(vec![texture(display, 5)]);
        assert!(maps.frames(None, display)(second));
        assert!(!maps.frames(Some(&short), display)(second));
        assert!(
            !maps.loaded.contains_key(&99),
            "an unrelated texture stays on disk"
        );
        let missing = frame_key(display, 1);
        assert!(matches!(maps.loaded.get(&missing), Some(None)));
        let total = maps.loaded.len();
        maps.prepare(None, &shader);
        assert_eq!(maps.loaded.len(), total);
        drop(maps);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
