//! One owned PNG into one existing material slot: `import.slot` and
//! `slot.preview` over `workspace::slot_art`
//! (docs/tools/workspace/tag-workspace.md, "Art into a material slot";
//! docs/apps/studio/agent-api/agent-api.md, "Art into a material slot").

use std::path::{Path, PathBuf};

use level_packs::texture_pack::{self, Pack};
use serde_json::{Value, json};
use studio_proto::{code, method as m};
use workspace::importer::ImportRefusal;
use workspace::slot_art::{self, SlotFacts, SlotTarget};

use super::{MethodDef, P, Provider, Reply, def, err, tag_fields};
use crate::App;
use crate::app::assets::CopyRefusal;
use crate::app::package_journal::Added;

/// The provider.
#[derive(Default)]
pub struct SlotArt;

const IMPORT: MethodDef = def(
    m::IMPORT_SLOT,
    "Put one owned PNG into one bitmap slot of a shader (`tag`, `slot` as `shader.read` lists them) as a package of two items that reuse the existing builders: a `bitmap-images` item that appends the PNG to the slot's bitmap, fitted to the image the slot draws now (its size, format and every mip) and an `edits` item that sets the slot's `image` to the new one, with `from` the image it drew. Other shaders that draw the bitmap's retail images draw them still. The slot picker refuses by name a slot the shader lacks, one that names no bitmap, an image that is not 2D, a format ick does not write, an image whose pixels are in a shared map, a bitmap with images added in ick and not saved, and a bitmap the package adds images to already. The package defaults to the edit target; `package.export` moves it, and a second install rebuilds the same bytes from it over the same retail base",
    r#"{"file?":"string (a PNG path)","donor?":"{map, bsp?, bitmap} (an installed texture pack entry, instead of file)","tag":"string|integer (the shader)","slot":"integer (a bitmap slot of the shader)","package?":"string (a local package's id)","id?":"string (the art's file stem, default the source's)","maps?":"string|[string] (scope for both items, default all)"}"#,
    r#"{"package":"string","dir":"string","art":"string","edits":"string","items":"[integer, integer]","target":"{shader, slot, bitmap, like, was, index, width, height, format, mips}"}"#,
    r#"{"file":"$OUT/floor.png","tag":"shad:levels\\test\\shaders\\floor","slot":0,"package":"mine"}"#,
);

const PREVIEW: MethodDef = def(
    m::SLOT_PREVIEW,
    "Show a PNG in a slot before and after, as the build would write it: `before` is the image the slot draws now and `after` the PNG fitted as the build fits it (the Textures tool's resample, then the format's own quantisation), both written as PNGs at one mip. For a material slot (`tag`, `slot`) `on_screen` is the width in pixels the material draws the bitmap at and picks the mip the game samples (or `mip` asks for one); for a HUD or interface bitmap (`bitmap`, `image`) the pictures are at native size, mip 0. Nothing is written to a map or a package. The slot is refused as `import.slot` refuses it",
    r#"{"file?":"string (a PNG path)","donor?":"{map, bsp?, bitmap} (an installed texture pack entry, instead of file)","tag?":"string|integer (the shader, for a material slot)","slot?":"integer","bitmap?":"string (a bitmap path, for a HUD picture)","image?":"integer (default 0)","on_screen?":"integer (pixels wide, picks the mip)","mip?":"integer","out?":"string (a directory outside Git)"}"#,
    r#"{"before":"string (a PNG)","after":"string (a PNG)","mip":"integer","width":"integer","height":"integer","mode":"material|native","target":"{shader, slot, bitmap, like, was, index, width, height, format, mips}"}"#,
    r#"{"file":"$OUT/floor.png","tag":"shad:levels\\test\\shaders\\floor","slot":0,"on_screen":64}"#,
);

impl Provider for SlotArt {
    fn methods(&self) -> Vec<MethodDef> {
        vec![IMPORT, PREVIEW]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::IMPORT_SLOT => Some(import(app, &p)),
            m::SLOT_PREVIEW => Some(preview(app, &p)),
            _ => None,
        }
    }
}

fn target_json(t: &SlotTarget) -> Value {
    json!({
        "shader": t.shader, "slot": t.slot, "bitmap": t.bitmap, "like": t.like,
        "was": t.was, "index": t.index, "width": t.width, "height": t.height,
        "format": format!("{:?}", t.format), "mips": t.mips,
    })
}

fn facts(app: &mut App, p: &P) -> Result<SlotFacts, agent_proto::RpcError> {
    let shader = tag_fields::resolve(app, p)?;
    let slot = p.usize("slot")?;
    app.slot_facts(shader, slot)
        .map_err(|e| err(code::REFUSED, e))
}

fn picked(facts: &SlotFacts) -> Result<SlotTarget, agent_proto::RpcError> {
    slot_art::pick(facts).map_err(|e| err(code::REFUSED, e.to_string()))
}

fn read_png(data: &Path, p: &P) -> Result<(String, Vec<u8>), agent_proto::RpcError> {
    let file = p.opt_str("file")?;
    let donor = match (file, p.get("donor")) {
        (Some(file), None) => {
            let path = Path::new(file);
            let bytes = std::fs::read(path)
                .map_err(|e| err(code::FAILED, format!("{}: {e}", path.display())))?;
            return Ok((
                path.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("art")
                    .into(),
                bytes,
            ));
        }
        (None, Some(donor)) => P(donor),
        _ => {
            return Err(err(
                code::INVALID_PARAMS,
                "give exactly one of file or donor",
            ));
        }
    };
    let map = donor.str("map")?;
    if !content::manifest::is_map_name(map) {
        return Err(err(code::INVALID_PARAMS, "donor.map must be a map name"));
    }
    let bsp = u16::try_from(donor.opt_usize("bsp")?.unwrap_or(0))
        .map_err(|_| err(code::INVALID_PARAMS, "donor.bsp is too large"))?;
    let bitmap = donor.str("bitmap")?.replace('/', "\\");
    let bitmap = bitmap.strip_prefix("halo3\\").unwrap_or(&bitmap);
    let path = texture_pack::path_for(data, map, bsp);
    let pack =
        Pack::read(&path).map_err(|e| err(code::FAILED, format!("{}: {e}", path.display())))?;
    let entry = pack
        .get(h3_tags::shader::map_key(bitmap))
        .or_else(|| pack.get(h3_tags::shader::map_key(&format!("halo3\\{bitmap}"))))
        .ok_or_else(|| {
            err(
                code::REFUSED,
                format!("{map} BSP {bsp} has no packed bitmap {bitmap:?}"),
            )
        })?;
    let rgba = texture_pack::decode(entry.format, entry.width, entry.height, &entry.levels[0]);
    let picture = workspace::Picture {
        width: entry.width as u16,
        height: entry.height as u16,
        rgba,
    };
    let png = slot_art::png_of(&picture).map_err(|e| err(code::FAILED, e))?;
    Ok((bitmap.rsplit('\\').next().unwrap_or("art").to_owned(), png))
}

fn import(app: &mut App, p: &P) -> Reply {
    let target = picked(&facts(app, p)?)?;
    let (stem, bytes) = read_png(&app.data_root(), p)?;
    let package = super::assets::package_or_target(app, p)?;
    let maps = super::patches::maps_param(p)?.unwrap_or_default();
    let dir = crate::app::sound_import::package_dir(&app.data_root(), &package)
        .map_err(super::import::copy_error)?;
    let id = match p.opt_str("id")? {
        Some(id) => id.to_owned(),
        None => stem,
    };
    let file = format!("{id}.png");
    let write = |_: &mut App| -> Result<slot_art::Written, CopyRefusal> {
        let added = Added::before(&dir).map_err(CopyRefusal::Failed)?;
        let w = slot_art::into_package(&dir, &package, &target, &id, &bytes, maps).map_err(|e| match e {
            ImportRefusal::Params(m) => CopyRefusal::Params(m),
            ImportRefusal::Refused(m) => CopyRefusal::Refused(m),
            ImportRefusal::Failed(m) => CopyRefusal::Failed(m),
        })?;
        added.record(&package, &dir).map_err(CopyRefusal::Failed)?;
        Ok(w)
    };
    let w = app.past_brings(std::path::Path::new(&file), write).map_err(super::import::copy_error)?;
    app.packages_changed();
    Ok(json!({
        "package": package,
        "dir": dir.display().to_string(),
        "art": w.art,
        "edits": w.edits,
        "items": w.items,
        "target": target_json(&target),
    }))
}

fn preview(app: &mut App, p: &P) -> Reply {
    let (facts, mode) = match p.opt_str("bitmap")? {
        Some(bitmap) => {
            let image = p.opt_usize("image")?.unwrap_or(0);
            let f = app
                .slot_bitmap_facts(bitmap, image)
                .map_err(|e| err(code::REFUSED, e))?;
            (f, "native")
        }
        None => (facts(app, p)?, "material"),
    };
    let target = picked(&facts)?;
    let (_, bytes) = read_png(&app.data_root(), p)?;
    let mip = match (p.opt_u64("mip")?, p.opt_u64("on_screen")?) {
        _ if mode == "native" => 0,
        (Some(m), _) => {
            u32::try_from(m).map_err(|_| err(code::INVALID_PARAMS, "mip: too large"))?
        }
        (None, Some(px)) => slot_art::mip_for(&target, u32::try_from(px).unwrap_or(u32::MAX)),
        (None, None) => 0,
    };
    let out = match p.opt_str("out")? {
        Some(o) => PathBuf::from(o),
        None => studio_proto::output_dir().join("slot"),
    };
    super::docs::outside_git(&out.join("x.png"))?;
    std::fs::create_dir_all(&out)
        .map_err(|e| err(code::FAILED, format!("{}: {e}", out.display())))?;
    let scratch = out.join("current.png");
    let current = app
        .slot_picture(&target.bitmap, target.like as usize, &scratch)
        .map_err(|e| err(code::FAILED, e));
    let _ = std::fs::remove_file(&scratch);
    let shown =
        slot_art::preview(&target, &current?, &bytes, mip).map_err(|e| err(code::REFUSED, e))?;
    let write = |name: &str, pic: &workspace::Picture| -> Result<String, agent_proto::RpcError> {
        let path = out.join(name);
        let png = slot_art::png_of(pic).map_err(|e| err(code::FAILED, e))?;
        std::fs::write(&path, png)
            .map_err(|e| err(code::FAILED, format!("{}: {e}", path.display())))?;
        Ok(path.display().to_string())
    };
    Ok(json!({
        "before": write("before.png", &shown.before)?,
        "after": write("after.png", &shown.after)?,
        "mip": shown.mip,
        "width": shown.after.width,
        "height": shown.after.height,
        "mode": mode,
        "target": target_json(&target),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_texture_pack_donor_keeps_its_channels() {
        let data = tempfile::tempdir().unwrap();
        let bitmap = "levels\\test\\metal";
        let expected = vec![6, 70, 120, 232];
        let pack = Pack {
            structure_checksum: 4,
            textures: vec![texture_pack::Texture {
                key: h3_tags::shader::map_key(bitmap),
                width: 1,
                height: 1,
                format: texture_pack::Format::Rgba8,
                curve: texture_pack::Curve::Linear,
                levels: vec![expected.clone()],
            }],
        };
        let path = texture_pack::path_for(data.path(), "sample", 0);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        pack.write(&path).unwrap();
        let params = json!({"donor": {"map": "sample", "bitmap": bitmap}});
        let (stem, png) = read_png(data.path(), &P(&params)).unwrap();
        assert_eq!(stem, "metal");
        assert_eq!(workspace::decode_png(&png).unwrap().rgba, expected);
    }
}
