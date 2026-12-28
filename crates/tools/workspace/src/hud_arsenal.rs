//! Studio's weapon subjects and their thumbnails, drawn from the local tag store.

use std::collections::BTreeMap;
use std::path::Path;

use hostfs::PathExt;
use map::FourCC;
use tags::defs::{Record, Target, Val, decode};
use tags::repo::{LooseTag, TagKey, TagRepo, TagSource};
use weapon_glyph::draw::{self, Weapon};

use crate::sandbox::{Resolved, Row};
use crate::sandbox_weapon_icon;

const WEAPON: FourCC = FourCC(*b"weap");
const MODEL: FourCC = FourCC(*b"hlmt");
const RENDER_MODEL: FourCC = FourCC(*b"mode");
const WIDTH: usize = 36;
const HEIGHT: usize = 16;

/// A weapon tag available as a Studio HUD subject.
#[derive(Clone, Debug)]
pub struct Entry {
    pub label: String,
    /// Halo 1, Halo 2 and Halo 3 have indices 0, 1 and 2, respectively.
    pub game: usize,
    /// The full store path, with backslashes and no group extension.
    pub path: String,
    /// 36 × 16 straight-alpha RGBA, row-major. Entirely transparent when
    /// the store lacks drawable geometry for this weapon.
    pub icon: Vec<u8>,
}

/// List distinct weapon tags from the resolved roles, in game and label
/// order. Installed precision and alternate tag paths get their own rows.
/// Borrowed roles appear under their source game. Hold the list in Studio
/// until the store or resolved set changes.
pub fn list(store: &Path, set: &Resolved) -> Result<Vec<Entry>, String> {
    let keys = weapon_keys(set);
    if keys.is_empty() {
        return Ok(Vec::new());
    }

    let mut repo = TagRepo::open(store).map_err(|e| e.to_string())?;
    let mut pictures = BTreeMap::new();
    let mut entries = Vec::new();
    for ((game, key), alternate_only) in keys {
        // Resolution checks primary and precision tags. An `also` row can
        // refer to an optional tag even when that tag was never imported.
        if alternate_only && (!is_tag_path(&key.path) || !repo.path_of(key, None).fs_is_file()) {
            continue;
        }
        let icon = render_key(&mut repo, key)
            .ok()
            .and_then(|render| {
                pictures
                    .entry(render)
                    .or_insert_with_key(|render| {
                        read_model(&mut repo, render)
                            .and_then(|weapon| thumbnail(&weapon))
                            .ok()
                    })
                    .clone()
            })
            .unwrap_or_else(|| vec![0; WIDTH * HEIGHT * 4]);
        entries.push(Entry {
            label: label(game, &key.path),
            game,
            path: key.path.clone(),
            icon,
        });
    }
    entries.sort_by(|a, b| (a.game, &a.label, &a.path).cmp(&(b.game, &b.label, &b.path)));
    Ok(entries)
}

/// Load the geometry of the weapon named by an entry's path, for drawing
/// it at a different size or angle.
pub fn model(store: &Path, path: &str) -> Result<Weapon, String> {
    let mut repo = TagRepo::open(store).map_err(|e| e.to_string())?;
    let key = TagKey::new(WEAPON, path);
    let render = render_key(&mut repo, &key)?;
    read_model(&mut repo, &render).map_err(|e| format!("{key}: {e}"))
}

/// The weapon's *own* unfitted source, never the currently selected
/// panel's donor. The transparent import slot is not authored artwork.
pub fn authored(store: &Path, path: &str) -> Result<(usize, usize, Vec<u8>), String> {
    let mut repo = TagRepo::open(store).map_err(|why| why.to_string())?;
    let gun = read_record(&mut repo, &TagKey::new(WEAPON, path))?;
    let key =
        reference(gun.get("hud"), FourCC(*b"nhdt")).ok_or("This weapon has no original panel")?;
    let hud = read_record(&mut repo, key)?;
    let Some(Val::Block(widgets)) = hud.get("bitmap_widgets") else {
        return Err("This panel has no pictures".into());
    };
    for widget in widgets {
        let Some(Val::String(tags::defs::Str::Text(name))) = widget.get("name") else {
            continue;
        };
        let baked = name.contains("background");
        if !baked && name != "h3_weapon_picture" {
            continue;
        }
        let Some(sheet) = reference(widget.get("bitmap"), FourCC(*b"bitm")) else {
            continue;
        };
        let rec = read_record(&mut repo, sheet)?;
        let (w, h, rgba) =
            assets::loose::image_rgba(&rec, 0, &mut |r| repo.raw(r).map_err(|e| e.to_string()))?;
        if !baked {
            return Ok((w, h, rgba));
        }
        if let Some(found) = sandbox_weapon_icon::find(&rgba, w, h) {
            let rect = found.rect;
            let mut out = vec![0; 4 * rect.width() * rect.height()];
            for p in found.pixels {
                let i = ((p / w - rect.y0) * rect.width() + p % w - rect.x0) * 4;
                out[i..i + 4].copy_from_slice(&[255, 255, 255, rgba[p * 4 + 2]]);
            }
            return Ok((rect.width(), rect.height(), out));
        }
    }
    Err("This weapon has no separate original picture. Choose From its model.".into())
}

/// Keys and whether they appear only as an optional alternate.
fn weapon_keys(set: &Resolved) -> BTreeMap<(usize, &TagKey), bool> {
    let mut keys = BTreeMap::new();
    for (game, id) in ["halo1", "halo2", "halo3"].into_iter().enumerate() {
        let Some(sandbox) = set.provider(id) else {
            continue;
        };
        for (role, row) in &sandbox.roles {
            let Row::Tag(pick) = row else { continue };
            if pick.key.group != WEAPON || sandbox.weapon_sources.contains_key(role) {
                continue;
            }

            keys.insert((game, &pick.key), false);
            if let Some(key) = &pick.precision {
                keys.insert((game, key), false);
            }
            for key in &pick.also {
                keys.entry((game, key)).or_insert(true);
            }
        }
    }
    keys
}

fn label(game: usize, path: &str) -> String {
    let name = path.rsplit('\\').next().unwrap_or(path);
    let (name, multiplayer) = name
        .strip_suffix("_mp")
        .map_or((name, false), |base| (base, true));
    let name = match name {
        "smg" => "SMG",
        "energy_blade" => "Energy sword",
        "excavator" => "Mauler",
        "flak_cannon" if game == 2 => "Fuel rod cannon",
        "flak_cannon" | "fuel rod" => "Fuel rod gun",
        "sentinel_gun" | "sentinel_aggressor_beam" => "Sentinel beam",
        "spike_rifle" => "Spiker",
        "machinegun_turret" => "Machine gun turret",
        _ => name,
    };
    let words = name.replace('_', " ");
    let mut chars = words.chars();
    let suffix = if multiplayer { " (multiplayer)" } else { "" };
    chars
        .next()
        .into_iter()
        .flat_map(char::to_uppercase)
        .chain(chars)
        .chain(suffix.chars())
        .collect()
}

fn is_tag_path(path: &str) -> bool {
    !path.contains(['/', ':', '\0'])
        && path
            .split('\\')
            .all(|part| !matches!(part, "" | "." | ".."))
}

fn read_tag(repo: &mut TagRepo, key: &TagKey) -> Result<LooseTag, String> {
    if !is_tag_path(&key.path) {
        return Err(format!("{key} is not a valid tag path"));
    }
    repo.read(key)
        .map_err(|e| format!("reading {key}: {e}"))?
        .ok_or_else(|| format!("{key} is missing from the tag store"))
}

fn read_record(repo: &mut TagRepo, key: &TagKey) -> Result<Record, String> {
    let tag = read_tag(repo, key)?;
    let def = crate::edit::def_of(key.group)?;
    decode(def, &tag).map_err(|e| format!("reading {key}: {e}"))
}

fn reference(value: Option<&Val>, group: FourCC) -> Option<&TagKey> {
    match value {
        Some(Val::Ref {
            target: Target::Key(key),
            ..
        }) if key.group == group => Some(key),
        _ => None,
    }
}

fn render_key(repo: &mut TagRepo, key: &TagKey) -> Result<TagKey, String> {
    let weapon = read_record(repo, key)?;
    let model = reference(weapon.at("item.obje.model"), MODEL)
        .ok_or_else(|| format!("{key} names no model"))?;
    let record = read_record(repo, model)?;
    reference(record.get("render_model"), RENDER_MODEL)
        .cloned()
        .ok_or_else(|| format!("{key}: {model} names no render model"))
}

fn read_model(repo: &mut TagRepo, key: &TagKey) -> Result<Weapon, String> {
    let tag = read_tag(repo, key)?;
    let model = tags::model_loose::read(&tag, &mut |raw| repo.raw(raw).map_err(|e| e.to_string()))?;
    if model.tris.is_empty() {
        return Err(format!("{key} has no drawable triangles"));
    }
    Ok(sandbox_weapon_icon::weapon_of(&key.path, &model))
}

fn thumbnail(weapon: &Weapon) -> Result<Vec<u8>, String> {
    let (icon, _) = draw::icon(weapon, WIDTH - 2, HEIGHT - 2).map_err(|e| e.to_string())?;
    let mut rgba = vec![0; WIDTH * HEIGHT * 4];
    let x = (WIDTH - icon.width) / 2;
    let y = (HEIGHT - icon.height) / 2;
    for (i, (&cover, &cut)) in icon.cover.iter().zip(&icon.cut).enumerate() {
        let alpha = (255.0 * cover * (1.0 - 0.5 * cut)).round() as u8;
        if alpha > 0 {
            let at = ((y + i / icon.width) * WIDTH + x + i % icon.width) * 4;
            rgba[at..at + 4].copy_from_slice(&[255, 255, 255, alpha]);
        }
    }
    Ok(rgba)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use tags::defs::{default_record, encode};
    use tags::model_loose::{LooseModel, LooseTri};
    use tags::repo::Region;

    use super::*;
    use crate::edit::def_of;
    use crate::sandbox::{Sandbox, resolve};

    struct Store(PathBuf);

    impl Store {
        fn new(name: &str) -> (Self, TagRepo) {
            let path = std::env::temp_dir()
                .join(format!("workspace-hud-arsenal-{name}-{}", hostfs::tmp_id()));
            let store = Self(path);
            let repo = TagRepo::create(&store.0).unwrap();
            (store, repo)
        }
    }

    impl Drop for Store {
        fn drop(&mut self) {
            let _ = hostfs::remove_dir_all(&self.0);
        }
    }

    fn sandbox(id: &str, prefix: &str, rows: &str) -> Sandbox {
        let yaml = format!(
            "sandbox: {id}\nname: {id}\nprefix: '{prefix}'\nhealth: halo2\nhud: halo2\nplayer:\n  \
             multiplayer: {{ group: bipd, path: '{prefix}mp' }}\n  campaign: {{ group: bipd, path: '{prefix}sp' }}\n\
             roles:\n{rows}"
        );
        Sandbox::parse(&format!("{id}.sandbox.yaml"), &yaml).unwrap()
    }

    fn put(repo: &mut TagRepo, key: &TagKey, link: Option<(&str, &TagKey)>) {
        let def = def_of(key.group).unwrap();
        let mut record = default_record(def);
        if let Some((field, target)) = link {
            let value = Val::Ref {
                group: target.group.as_u32(),
                target: Target::Key(target.clone()),
            };
            record.set(field, value).unwrap();
        }
        let tag = encode(def, key.clone(), &record, Region::Metadata).unwrap();
        repo.put(&tag).unwrap();
    }

    #[test]
    fn lists_installed_weapons_by_source_including_precision_and_alternates() {
        let (store, mut repo) = Store::new("subjects");
        let h1 = sandbox(
            "halo1",
            r"halo1\",
            r"  weapon.rifle: { group: weap, path: 'halo1\assault rifle', also: ['halo1\assault rifle_mp', 'halo1\missing'] }
  weapon.copy: { group: weap, path: 'halo1\assault rifle' }
  equipment.pack: { group: eqip, path: 'halo1\pack' }
aliases:
  weapon.hammer: weapon.rifle
weapon_ports:
  weapon.hammer: { from: halo3 }",
        );
        let h2 = sandbox(
            "halo2",
            "",
            r"  weapon.rifle: { group: weap, path: 'smg', precision: 'battle_rifle' }
  weapon.missing: { group: weap, path: 'missing' }",
        );
        let h3 = sandbox(
            "halo3",
            r"halo3\",
            r"  weapon.hammer: { group: weap, path: 'halo3\gravity_hammer' }",
        );
        let sandboxes = vec![h3, h2, h1];
        let held: BTreeSet<_> = sandboxes
            .iter()
            .flat_map(Sandbox::named)
            .map(|(_, key)| key)
            .filter(|key| key.path != "missing" && key.path != r"halo3\mp")
            .collect();
        // `also` tags are not part of Sandbox::named or checked by resolve.
        put(
            &mut repo,
            &TagKey::new(WEAPON, r"halo1\assault rifle_mp"),
            None,
        );
        let set = resolve(sandboxes, &held).unwrap();
        assert!(set.get("halo3").is_none());
        let entries = list(&store.0, &set).unwrap();
        let subjects: Vec<_> = entries
            .iter()
            .map(|e| (e.game, e.path.as_str(), e.label.as_str()))
            .collect();
        assert_eq!(
            subjects,
            [
                (0, r"halo1\assault rifle", "Assault rifle"),
                (0, r"halo1\assault rifle_mp", "Assault rifle (multiplayer)"),
                (1, "battle_rifle", "Battle rifle"),
                (1, "smg", "SMG"),
                (2, r"halo3\gravity_hammer", "Gravity hammer"),
            ],
        );
        assert!(
            entries
                .iter()
                .all(|e| e.icon.len() == WIDTH * HEIGHT * 4 && e.icon.iter().all(|&b| b == 0))
        );
    }

    #[test]
    fn model_follows_the_weapons_own_model_chain_and_reports_missing_geometry() {
        let (store, mut repo) = Store::new("model");
        let weapon = TagKey::new(WEAPON, r"things\rifle");
        let object_model = TagKey::new(MODEL, r"things\body");
        let render = TagKey::new(RENDER_MODEL, r"things\mesh");
        put(&mut repo, &weapon, Some(("item.obje.model", &object_model)));
        put(&mut repo, &object_model, Some(("render_model", &render)));
        assert_eq!(render_key(&mut repo, &weapon).unwrap(), render);
        let error = model(&store.0, &weapon.path).err().unwrap();
        assert!(
            error.contains(&render.to_string()) && error.contains("missing"),
            "{error}"
        );

        put(&mut repo, &render, None);
        let error = model(&store.0, &weapon.path).err().unwrap();
        assert!(
            error.contains(&render.to_string()) && error.contains("no drawable triangles"),
            "{error}"
        );
    }

    #[test]
    fn a_models_silhouette_is_centred_on_a_transparent_rgba_tile() {
        let loose = LooseModel {
            tris: vec![LooseTri {
                p: [[0.0, 0.0, 0.0], [3.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
                n: [[0.0, 1.0, 0.0]; 3],
                part: 0,
            }],
            markers: Vec::new(),
        };
        let rgba = thumbnail(&sandbox_weapon_icon::weapon_of("fixture", &loose)).unwrap();
        assert_eq!(rgba.len(), 36 * 16 * 4);
        let alpha = |x, y| rgba[(y * WIDTH + x) * 4 + 3];
        assert!((0..WIDTH).all(|x| alpha(x, 0) == 0 && alpha(x, HEIGHT - 1) == 0));
        assert!((0..HEIGHT).all(|y| alpha(0, y) == 0 && alpha(WIDTH - 1, y) == 0));
        assert!(rgba.chunks_exact(4).any(|p| p == [255, 255, 255, 255]));
        assert!(rgba.chunks_exact(4).any(|p| (1..255).contains(&p[3])));
    }
}
