//! Local block-out presentation. A map load supplies a fresh set of
//! model pairs, so an enabled Dev view is applied again after a rebuild.

use std::collections::{BTreeMap, BTreeSet};

use forge::{PieceDef, TagKey};
use forge_shapes::ParsedName;
use hot_tags::index;
use serde_json::json;

// hlmt.render_model is an eight-byte tag reference. Both models are
// 'mode', so only the datum at +4 needs to change.
const RENDER_MODEL_DATUM: u32 = 4;

/// The shared dev twin of a block-out model path.
pub(crate) fn dev_model_path(path: &str) -> Option<String> {
    let name = ParsedName::parse(path.strip_prefix(r"forge\blockout\")?).ok()?;
    Some(PieceDef::dev(name.shape, name.size, name.param).tag_path())
}

struct Pair {
    path: String,
    model: u32,
    look: u32,
    dev: u32,
}

#[derive(Default)]
pub(crate) struct DevView {
    pairs: Vec<Pair>,
    current: bool,
    pub(super) respawn: BTreeSet<String>,
}

impl DevView {
    pub(crate) fn new(names: &BTreeMap<u32, TagKey>) -> Self {
        let modes: BTreeMap<_, _> = names
            .iter()
            .filter(|(_, key)| key.group == "mode")
            .map(|(&datum, key)| (key.path.as_str(), datum))
            .collect();
        let pairs = names
            .iter()
            .filter_map(|(&model, key)| {
                if key.group != "hlmt" {
                    return None;
                }
                let twin = dev_model_path(&key.path)?;
                let look = *modes.get(key.path.as_str())?;
                let dev = *modes.get(twin.as_str())?;
                (look != dev).then(|| Pair {
                    path: key.path.clone(),
                    model,
                    look,
                    dev,
                })
            })
            .collect();
        Self {
            pairs,
            ..Self::default()
        }
    }

    pub(super) fn needs_apply(&self, on: bool) -> bool {
        self.current != on || !self.respawn.is_empty()
    }

    pub(super) fn apply(
        &mut self,
        guest: &mut runtime::Guest,
        editor: &mut hot_tags::Editor,
        on: bool,
    ) -> Result<(), String> {
        if self.current == on {
            return Ok(());
        }
        if !self.pairs.is_empty() {
            let idx = index::index(guest)?;
            let mut writes = Vec::with_capacity(self.pairs.len());
            for pair in &self.pairs {
                let at = index::by_datum(guest, &idx, pair.model)?.address + RENDER_MODEL_DATUM;
                let (was, value) = if on {
                    (pair.look, pair.dev)
                } else {
                    (pair.dev, pair.look)
                };
                let hex = |datum: u32| {
                    datum
                        .to_le_bytes()
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>()
                };
                writes.push(json!({"at": at, "was": hex(was), "value": hex(value)}));
            }
            editor
                .batch(guest, &writes, Some("Forge Dev view"))
                .map_err(|error| format!("Dev view could not switch models: {error:?}"))?;
            self.respawn
                .extend(self.pairs.iter().map(|p| p.path.clone()));
        }
        self.current = on;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge::{Material, Materials, Shape};
    use runtime::guest::Permissions;

    #[test]
    fn dev_view_swaps_and_restores_only_textured_models_after_a_reload() {
        const HEADER: u32 = 0x0050_0000;
        const ENTRIES: u32 = 0x0050_1000;
        const META: u32 = 0x1000_0000;
        const SCENARIO: u32 = 0xe000_0000;
        const LOOK_MODEL: u32 = 0xe001_0001;
        const DEV_MODEL: u32 = 0xe002_0002;
        const LOOK: u32 = 0xe003_0003;
        const DEV: u32 = 0xe004_0004;

        let twin = PieceDef::dev(Shape::FloorPlate, [128, 128, 16], 0);
        let look = PieceDef {
            materials: Materials::All(Material::Map(forge_shapes::TagKey::shader("stone"))),
            ..twin.clone()
        };
        let names = [
            (LOOK_MODEL, "hlmt", look.tag_path()),
            (DEV_MODEL, "hlmt", twin.tag_path()),
            (LOOK, "mode", look.tag_path()),
            (DEV, "mode", twin.tag_path()),
        ]
        .map(|(datum, group, path)| {
            (
                datum,
                TagKey {
                    group: group.into(),
                    path,
                },
            )
        })
        .into();

        // A rebuilt map can put the metadata at different addresses.
        for meta in [META, META + 0x10000] {
            let mut guest = runtime::Guest::new();
            guest
                .map_zeroed(0x0040_0000, 0x0020_0000, Permissions::RW)
                .unwrap();
            guest.map_zeroed(meta, 0x10000, Permissions::RW).unwrap();
            guest
                .set_u32(guest_layout::points::TAG_INDEX.base, HEADER)
                .unwrap();
            guest
                .set_u32(guest_layout::points::TAG_ENTRIES.base, ENTRIES)
                .unwrap();
            guest
                .set_u32(HEADER + index::HEADER_SCENARIO, SCENARIO)
                .unwrap();
            guest.set_u32(HEADER + index::HEADER_COUNT, 5).unwrap();

            for (slot, (group, datum)) in [
                (*b"scnr", SCENARIO),
                (*b"hlmt", LOOK_MODEL),
                (*b"hlmt", DEV_MODEL),
                (*b"mode", LOOK),
                (*b"mode", DEV),
            ]
            .into_iter()
            .enumerate()
            {
                let slot = slot as u32;
                let entry = ENTRIES + slot * index::ENTRY_SIZE;
                guest.set_u32(entry, map::FourCC(group).as_u32()).unwrap();
                guest.set_u32(entry + 4, datum).unwrap();
                guest.set_u32(entry + 8, meta + slot * 0x100).unwrap();
                guest.set_u32(entry + 12, 0x100).unwrap();
            }
            let look_ref = meta + 0x100;
            let dev_ref = meta + 0x200;
            let mode = map::FourCC(*b"mode").as_u32();
            guest.set_u32(look_ref, mode).unwrap();
            guest.set_u32(dev_ref, mode).unwrap();
            guest.set_u32(look_ref + 4, LOOK).unwrap();
            guest.set_u32(dev_ref + 4, DEV).unwrap();

            let mut view = DevView::new(&names);
            let mut editor = hot_tags::Editor::new();
            let mut before = [0; 0x200];
            guest.read_bytes(look_ref, &mut before, 1).unwrap();

            view.apply(&mut guest, &mut editor, true).unwrap();
            let mut on = [0; 0x200];
            guest.read_bytes(look_ref, &mut on, 1).unwrap();
            let mut expected = before;
            expected[4..8].copy_from_slice(&DEV.to_le_bytes());
            assert_eq!(on, expected);
            assert_eq!(
                std::mem::take(&mut view.respawn),
                BTreeSet::from([look.tag_path()])
            );
            view.apply(&mut guest, &mut editor, true).unwrap();
            assert!(view.respawn.is_empty());

            view.apply(&mut guest, &mut editor, false).unwrap();
            let mut off = [0; 0x200];
            guest.read_bytes(look_ref, &mut off, 1).unwrap();
            assert_eq!(off, before);
            assert_eq!(view.respawn, BTreeSet::from([look.tag_path()]));
        }
    }
}
