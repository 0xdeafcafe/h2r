//! Compile the files carried by a vehicle GLB using the package's usual
//! sound and tag builders. The compiled vehicle names those tags.

use std::collections::BTreeMap;

use asset_compile::Refusal;
use asset_flow::{Asset, Attach, Hurt};
use content::package::{Item, Kind};
use content_kit::brought::Brought;
use structure_import::model;

use crate::build::Cx;
use crate::builders::Job;
use crate::loop_file::{LoopFile, TRACKS};

pub(crate) fn resolve(
    cx: &mut Cx<'_>,
    path: &str,
    asset: &Asset,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<Asset, Refusal> {
    if let Some(why) = asset_compile::authored_refusal(asset) {
        return Err(why);
    }
    let mut resolved = asset.clone();
    for (bindings, effects) in [(&mut resolved.effects, true), (&mut resolved.sounds, false)] {
        for (index, binding) in bindings
            .iter_mut()
            .enumerate()
            .filter(|(_, binding)| !binding.what.contains(':'))
        {
            let field = if effects { "effects" } else { "sounds" };
            let refuse = |why: String| {
                Refusal::new(
                    format!("{field}.{}", binding.when),
                    why,
                    "Check the file and event on the asset's page",
                )
            };
            let bytes = files
                .get(&binding.what)
                .ok_or_else(|| refuse(format!("the model does not carry {}", binding.what)))?;
            let slot = format!("{path}\\{field}_{index}");
            binding.what = if effects {
                tag(cx, &slot, &binding.what, bytes, files).map_err(refuse)?;
                format!("effe:{slot}")
            } else {
                sound(cx, binding, &slot, bytes, files).map_err(refuse)?
            };
        }
    }
    Ok(resolved)
}

pub(crate) fn damage(
    asset: &Asset,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<BTreeMap<Hurt, Brought>, Refusal> {
    asset
        .damage
        .shown
        .iter()
        .map(|(state, path)| {
            let refuse = |why: String| {
                Refusal::new(
                    format!("damage.shown.{state:?}"),
                    why,
                    "Choose a damage mesh using the original model's axes, origin and part names",
                )
            };
            let bytes = files
                .get(path)
                .ok_or_else(|| refuse(format!("the vehicle model does not carry {path}")))?;
            let source = model::read(bytes).map_err(|why| refuse(why.to_string()))?;
            let plan =
                model::plan(&source, &asset.name, None).map_err(|why| refuse(why.to_string()))?;
            Ok((*state, plan.model))
        })
        .collect()
}

fn sound(
    cx: &mut Cx<'_>,
    binding: &Attach,
    path: &str,
    bytes: &[u8],
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<String, String> {
    let name = path.rsplit('\\').next().unwrap_or(path);
    let clip = crate::import::read_wav(bytes)?;
    let looping = binding.when == "engine_idle";
    let class = crate::import::class_of(if looping {
        "vehicle_engine"
    } else {
        "vehicle_collision"
    })?;
    let source = if looping {
        format!("{path}_audio")
    } else {
        path.to_owned()
    };
    crate::import::install(
        cx,
        &source,
        &[crate::import::Part::of(name, clip)],
        class,
        Default::default(),
    )?;
    if !looping {
        return Ok(format!("snd!:{path}"));
    }
    let mut file = LoopFile::default();
    file.grow(TRACKS, 1);
    file.put_sound("tracks[0].sound_loop", &source);
    tag(cx, path, "loop.lsnd.yaml", file.text()?.as_bytes(), files)?;
    Ok(format!("lsnd:{path}"))
}

fn tag(
    cx: &mut Cx<'_>,
    path: &str,
    name: &str,
    bytes: &[u8],
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    if crate::tagitem::taken(bytes).is_some() {
        return Err("Choose an effect you made, or name an installed tag directly".into());
    }
    let item = Item {
        kind: Kind::Tag,
        tag: Some(path.to_owned()),
        source: Some(name.to_owned()),
        inputs: Vec::new(),
        maps: Default::default(),
        replaces: None,
        was: None,
        like: None,
        preset: None,
    };
    let job = Job {
        item: &item,
        source: bytes,
        files,
    };
    crate::tagitem::check(&job).map_err(|why| why.why)?;
    crate::tagitem::apply(cx, &job).map_err(|why| why.why)
}

#[cfg(test)]
mod tests {
    use super::*;
    use asset_flow::{Kind as AssetKind, Start, Way};
    use map::build::TagSet;
    use map::{CacheType, FourCC};
    use tag_writers::sounds::gestalt::SoundGestalt;

    #[test]
    fn a_vehicle_uses_the_package_sound_and_effect_builders() {
        let mut asset = Asset::new("lorry", AssetKind::Vehicle, Start::Scratch).unwrap();
        let attach = |when: &str, what: &str| Attach {
            when: when.into(),
            what: what.into(),
            way: Way::Import,
            at: None,
        };
        asset.sounds.push(attach("engine_idle", "engine.wav"));
        asset.effects.push(attach("creation", "start.effe.yaml"));
        let wave = sound_edit::Wave {
            channels: 1,
            rate: 22_050,
            pcm: (0..256).map(|i| (i % 16) * 64).collect(),
        };
        let files = BTreeMap::from([
            ("engine.wav".into(), wave.to_wav()),
            ("start.effe.yaml".into(), b"fields: {}\n".to_vec()),
        ]);
        let map_name = "court";
        let mut set = TagSet::new(CacheType::Multiplayer, map_name, map_name);
        let mut state = crate::build::State::default();
        let mut cx = Cx::for_preview(&mut set, &mut state, map_name, None);
        let path = asset.tag_path();
        let compiled = resolve(&mut cx, &path, &asset, &files).unwrap();
        assert_eq!(compiled.sounds[0].what, format!(r"lsnd:{path}\sounds_0"));
        assert_eq!(compiled.effects[0].what, format!(r"effe:{path}\effects_0"));
        assert!(
            set.find(FourCC(*b"snd!"), &format!(r"{path}\sounds_0_audio"))
                .is_some()
        );
        assert!(
            set.find(FourCC(*b"lsnd"), &format!(r"{path}\sounds_0"))
                .is_some()
        );
        assert!(
            set.find(FourCC(*b"effe"), &format!(r"{path}\effects_0"))
                .is_some()
        );
        assert_eq!(SoundGestalt::from_set(&set).unwrap().chunks.len(), 1);
    }
}
