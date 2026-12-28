//! Run from the checkout with the installed tag store in `H2_DATA` (or
//! the default app data folder). The store needs the Halo 2 tag export,
//! current Halo 1 and Halo 3 imports, and the Blood Gulch, Coagulation
//! and Guardian level entries. All weapon rows and their raw model and
//! bitmap data must be present.
//!
//! ```sh
//! cargo nextest run -p workspace --lib --run-ignored ignored-only -E 'test(=sandbox_picture_disc::real_store_weapon_pictures_cover_all_huds)'
//! ```
//!
//! Reads each weapon directly through the level's sandbox source, including
//! weapons outside the scenario's dependency closure. Models and decoded
//! pictures stay in memory.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ::assets::loose::image_rgba;
use map::{CacheType, FourCC};
use tags::defs::{Record, Target, Val, decode};
use tags::repo::{LooseTag, RawRes, TagKey, TagRepo, TagSource, sha256};
use vfs::level_map::Mix;

use crate::edit::def_of;
use crate::facets::subjects;
use crate::level_sandbox::{LevelRef, level_ref, sandbox_variants, target_of};
use crate::sandbox::{Resolved, Sandbox, checkout_dirs, read_dirs, resolve_in};
use crate::sandbox_source::SandboxSource;

const LEVELS: [(&str, &str); 3] = [
    ("halo1", "halo1/bloodgulch"),
    ("halo2", "coagulation"),
    ("halo3", "halo3/guardian"),
];

#[test]
#[ignore = "requires the installed Halo 1, Halo 2 and Halo 3 tag store"]
fn real_store_weapon_pictures_cover_all_huds() {
    crate::register_games();

    let store = content::store::tags_root(&content::store::default_data_root());
    let dirs = checkout_dirs(&std::env::current_dir().unwrap()).expect("a checkout");
    let recipes = read_dirs(&dirs).unwrap();
    let set = resolve_in(recipes.clone(), &store).unwrap();

    // Two distinct real models keep the control effective even when a
    // tested weapon already uses one of those models.
    let mut repo = TagRepo::open(&store).unwrap();
    let controls = [
        r"objects\weapons\rifle\sniper_rifle\sniper_rifle",
        r"objects\weapons\melee\energy_blade\energy_blade",
    ]
    .map(|path| {
        let key = TagKey::new(FourCC(*b"weap"), path);
        let mode = render_model_of(&mut repo, &key);
        tag(&mut repo, &mode)
    });
    assert_ne!(controls[0].key, controls[1].key);

    for (weapons_id, stem) in LEVELS {
        let level = level_ref(&store, stem).unwrap_or_else(|e| panic!("{stem}: {e}"));
        assert_eq!(level.cache_type, CacheType::Multiplayer, "{stem}");
        let declared = recipes.iter().find(|s| s.id == weapons_id).unwrap();
        let preset = set
            .get(weapons_id)
            .unwrap_or_else(|| panic!("{weapons_id} is unavailable in {}", store.display()));
        let weapons = weapon_keys(preset);
        assert!(!weapons.is_empty(), "{weapons_id} has no weapons");
        let missing: Vec<_> = weapon_keys(declared)
            .difference(&weapons)
            .cloned()
            .collect();
        assert!(
            missing.is_empty(),
            "{weapons_id} is missing weapon rows {missing:?}"
        );

        for (hud_id, _) in LEVELS {
            let mut mix = Mix::uniform(weapons_id);
            mix.hud = hud_id.to_owned();
            let target = target_of(&mix.id(), &level, &set).unwrap();
            if hud_id == weapons_id {
                assert_eq!(target, weapons_id, "{stem}");
            }
            let mix = Mix::parse(&target).unwrap();
            let mut resolved = set.clone();
            resolved.add_mix(&mix).unwrap();
            assert_eq!(
                weapon_keys(resolved.get(&target).unwrap()),
                weapons,
                "{target}"
            );

            let mut variants = level.variants.clone();
            for game in resolved.games_of(&mix) {
                let more = sandbox_variants(&store, game, level.game, level.cache_type, &variants)
                    .unwrap_or_else(|e| panic!("{stem} under {target}: {e}"));
                variants.extend(more);
            }
            check_pictures(
                &store, &level, &target, resolved, &variants, &weapons, &controls,
            );
        }
    }
}

fn weapon_keys(sandbox: &Sandbox) -> BTreeSet<TagKey> {
    subjects(sandbox, true)
        .into_iter()
        .filter(|s| s.kind == "weapon")
        .map(|s| s.object)
        .collect()
}

fn tag(source: &mut impl TagSource, key: &TagKey) -> LooseTag {
    source
        .read(key)
        .unwrap_or_else(|e| panic!("reading {key}: {e}"))
        .unwrap_or_else(|| panic!("missing {key}"))
}

fn record(source: &mut impl TagSource, key: &TagKey) -> Record {
    decode(def_of(key.group).unwrap(), &tag(source, key))
        .unwrap_or_else(|e| panic!("decoding {key}: {e}"))
}

fn reference<'a>(record: &'a Record, field: &str) -> Option<&'a TagKey> {
    match record.at(field) {
        Some(Val::Ref {
            target: Target::Key(key),
            ..
        }) => Some(key),
        _ => None,
    }
}

fn render_model_of(source: &mut impl TagSource, weapon: &TagKey) -> TagKey {
    let weapon_record = record(source, weapon);
    let model = reference(&weapon_record, "item.obje.model")
        .unwrap_or_else(|| panic!("{weapon} has no model"));
    reference(&record(source, model), "render_model")
        .unwrap_or_else(|| panic!("{weapon}'s model {model} has no render model"))
        .clone()
}

/// Serve a real alternative mesh under the requested name. The weapon, its
/// model reference, the HUD donor, and all bitmap data keep their real inputs.
struct ModelControl<'a> {
    inner: level_store::View<'a>,
    models: &'a BTreeSet<TagKey>,
    replacement: &'a LooseTag,
}

impl TagSource for ModelControl<'_> {
    fn keys(&self) -> Vec<TagKey> {
        self.inner.keys()
    }

    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        if self.models.contains(key) {
            let mut model = self.replacement.clone();
            model.key = key.clone();
            return Ok(Some(model));
        }
        self.inner.read(key)
    }

    fn raw(&mut self, res: &RawRes) -> tags::repo::Result<Vec<u8>> {
        self.inner.raw(res)
    }

    fn groups(&self) -> Vec<map::TagGroup> {
        self.inner.groups()
    }
}

fn check_pictures(
    store: &Path,
    level: &LevelRef,
    target: &str,
    resolved: Resolved,
    variants: &BTreeMap<TagKey, String>,
    weapons: &BTreeSet<TagKey>,
    controls: &[LooseTag; 2],
) {
    let open = || {
        if level.game.is_some() {
            TagRepo::open(store)
        } else {
            TagRepo::for_map(store, &level.stem)
        }
        .unwrap()
    };
    let mut repo = open();
    let mut view = level_store::View::new(&mut repo, variants);
    let models = weapons
        .iter()
        .map(|key| render_model_of(&mut view, key))
        .collect();
    let [mut left_repo, mut right_repo] = [open(), open()];
    let control = |inner, replacement| ModelControl {
        inner,
        models: &models,
        replacement,
    };
    let left = control(
        level_store::View::new(&mut left_repo, variants),
        &controls[0],
    );
    let right = control(
        level_store::View::new(&mut right_repo, variants),
        &controls[1],
    );
    let mut actual = sandbox_source(view, &resolved, target, level);
    let mut left = sandbox_source(left, &resolved, target, level);
    let mut right = sandbox_source(right, &resolved, target, level);

    for weapon in weapons {
        let description = format!("{} under {target}, {weapon}", level.stem);
        let actual = pictures(&mut actual, weapon, &description, true);
        let left = pictures(&mut left, weapon, &description, false);
        let right = pictures(&mut right, weapon, &description, false);

        for (bitmap, sprites) in &actual {
            let left = left
                .get(bitmap)
                .unwrap_or_else(|| panic!("{description}: missing {bitmap} in the sniper control"));
            let right = right
                .get(bitmap)
                .unwrap_or_else(|| panic!("{description}: missing {bitmap} in the sword control"));
            assert!(
                pixels_differ(sprites, left) || pixels_differ(sprites, right),
                "{description}: drawn pixels of {bitmap} ignore the weapon model"
            );
        }
    }
}

fn sandbox_source<S: TagSource>(
    inner: S,
    resolved: &Resolved,
    target: &str,
    level: &LevelRef,
) -> SandboxSource<S> {
    SandboxSource::new(
        inner,
        resolved.clone(),
        target,
        level.scenario.clone(),
        level.globals.clone(),
    )
    .unwrap_or_else(|e| panic!("{} under {target}: {e}", level.stem))
}

type Pictures = BTreeMap<TagKey, Vec<Sprite>>;

fn pictures<S: TagSource>(
    source: &mut SandboxSource<S>,
    weapon: &TagKey,
    description: &str,
    check_donor: bool,
) -> Pictures {
    let built_weapon = record(source, weapon);
    let hud = reference(&built_weapon, "hud")
        .unwrap_or_else(|| panic!("{description}: weapon has no HUD"));
    let built_hud = record(source, hud);
    let entries: Vec<_> = source
        .applied()
        .weapon_icons
        .iter()
        .filter(|icon| &icon.weapon == weapon)
        .cloned()
        .collect();
    assert!(
        !entries.is_empty(),
        "{description}: no fitted weapon picture"
    );
    let widgets = block(&built_hud, "bitmap_widgets");
    let mut pictures = BTreeMap::new();

    for icon in entries {
        assert_eq!(&icon.hud, hud, "{description}");
        assert_ne!(icon.bitmap, icon.from, "{description}");
        assert!(
            icon.size.0 > 0 && icon.size.1 > 0,
            "{description}: empty picture"
        );
        assert!(
            !icon.drawn.trim().is_empty(),
            "{description}: missing drawing details"
        );

        let sequences: BTreeSet<_> = widgets
            .iter()
            .filter(|w| reference(w, "bitmap") == Some(&icon.bitmap))
            .flat_map(|w| {
                ["sequence_full", "sequence_half", "sequence_quarter"].map(|field| int(w, field))
            })
            .collect();
        assert!(
            !sequences.is_empty(),
            "{description}: no widget draws {}",
            icon.bitmap
        );
        let drawn = sprites(source, &icon.bitmap, &sequences, description);
        assert!(
            drawn.iter().any(|s| s.has_detail),
            "{description}: {} draws only blank or flat sprites",
            icon.bitmap
        );
        if check_donor {
            let donor = sprites(source.inner_mut(), &icon.from, &sequences, description);
            assert!(
                pixels_differ(&drawn, &donor),
                "{description}: {} draws the unchanged donor pixels of {}",
                icon.bitmap,
                icon.from
            );
        }
        assert!(
            pictures.insert(icon.bitmap, drawn).is_none(),
            "{description}: duplicate bitmap"
        );
    }
    pictures
}

struct Sprite {
    pixels: [u8; 32],
    has_detail: bool,
}

fn pixels_differ(a: &[Sprite], b: &[Sprite]) -> bool {
    a.iter().zip(b).any(|(a, b)| a.pixels != b.pixels)
}

fn block<'a>(record: &'a Record, name: &str) -> &'a [Record] {
    match record.get(name) {
        Some(Val::Block(rows)) => rows,
        _ => panic!("missing {name} block"),
    }
}

fn int(record: &Record, field: &str) -> i64 {
    match record.get(field) {
        Some(Val::Int(value)) => *value,
        _ => panic!("missing integer {field}"),
    }
}

/// Read the first sprite of each widget sequence, or the first whole image
/// of a sequence with no sprites. A bitmap with no matching sequence draws
/// image zero, as the HUD does.
fn sprites(
    source: &mut impl TagSource,
    key: &TagKey,
    sequences: &BTreeSet<i64>,
    description: &str,
) -> Vec<Sprite> {
    let bitmap = record(source, key);
    let rows = block(&bitmap, "sequences");
    sequences
        .iter()
        .map(|&sequence| {
            let row = usize::try_from(sequence).ok().and_then(|i| rows.get(i));
            let sprite = row.and_then(|r| block(r, "sprites").first());
            let index = if let Some(s) = sprite {
                int(s, "image_index")
            } else {
                row.map_or(0, |r| int(r, "first_image"))
            };
            let index = usize::try_from(index).unwrap_or(0);
            let (width, height, rgba) = image_rgba(&bitmap, index, &mut |r| {
                source.raw(r).map_err(|e| e.to_string())
            })
            .unwrap_or_else(|e| {
                panic!("{description}: {key} sequence {sequence}, image {index}: {e}")
            });

            let edge = |field, span| match sprite.and_then(|s| s.get(field)) {
                Some(Val::Float(value)) => (*value * span as f32).round() as usize,
                _ => panic!("{description}: {key} sequence {sequence} has no {field}"),
            };
            let [x0, x1, y0, y1] = if sprite.is_some() {
                [
                    edge("left_edge", width),
                    edge("right_edge", width).min(width),
                    edge("top_edge", height),
                    edge("bottom_edge", height).min(height),
                ]
            } else {
                [0, width, 0, height]
            };
            assert!(
                x0 < x1 && y0 < y1,
                "{description}: {key} sequence {sequence} has empty bounds"
            );
            let mut pixels = Vec::new();
            for y in y0..y1 {
                pixels.extend_from_slice(&rgba[(y * width + x0) * 4..(y * width + x1) * 4]);
            }
            let has_detail = pixels.chunks_exact(4).any(|p| p[3] != 0)
                && pixels.chunks_exact(4).any(|p| p != &pixels[..4]);
            Sprite {
                pixels: sha256(&pixels),
                has_detail,
            }
        })
        .collect()
}
