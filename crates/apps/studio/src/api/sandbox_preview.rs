//! Inspect imported content through the ordinary sandbox build, without
//! changing the owner's saved game choices or enabling a package through API.

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::{App, app::Action};
use serde_json::{Value, json};
use std::path::PathBuf;
use studio_proto::code;

pub struct SandboxPreview;

impl Provider for SandboxPreview {
    fn methods(&self) -> Vec<MethodDef> {
        vec![def(
            "sandbox.preview",
            "Build a store level with an installed sandbox or mixed axes through the normal facet resolver, then open its map for model/HUD rendering and content checks. Saved game choices are unchanged. Reports homes, zoom refits and weapons whose picture could not be fitted. This map is an inspection snapshot; use the game's level-image path for runtime checks.",
            r#"{"level":"string (store level)","sandbox":"string (installed sandbox or mix id)","out?":"string (.map outside Git)","halo2?":"string (disc fallback)","open?":"boolean (default true)","discard?":"boolean"}"#,
            r#"{"path":"string","level":"string","sandbox":"string","opened":"boolean","tags":"integer","players":"integer","swapped":"integer","weapon_icons":"[object]","weapon_picture_gaps":"[{weapon,panel,why}]","zoom_huds":"[object]","homes":"object","formats":"object"}"#,
            r#"{"level":"zanzibar","sandbox":"mix:hud=halo2,weapons=campaign-evolved,vehicles=halo2,bipeds=campaign-evolved,gameplay=halo2,campaign=halo2,characters=halo2"}"#,
        )]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if method != "sandbox.preview" {
            return None;
        }
        Some(preview(app, &P(params)))
    }
}

fn preview(app: &mut App, p: &P) -> Reply {
    let level = p.str("level")?;
    let requested = p.str("sandbox")?;
    let store = app.tags_root();
    let level_ref = workspace::level_sandbox::level_ref(&store, level)
        .map_err(|why| err(code::REFUSED, why))?;
    let out = p.opt_str("out")?.map(PathBuf::from).unwrap_or_else(|| {
        studio_proto::output_dir()
            .join("sandbox")
            .join(format!("{}.map", level_ref.name))
    });
    super::docs::outside_git(&out)?;
    if out.extension().is_none_or(|ext| ext != "map") {
        return Err(err(
            code::INVALID_PARAMS,
            "out must be a .map inspection snapshot",
        ));
    }
    let set = crate::app::assets::read_set(&app.data_root()).loaded();
    let resolved =
        workspace::card::resolved_sandboxes(&store, &set).map_err(|why| err(code::REFUSED, why))?;
    let target = workspace::level_sandbox::target_of(requested, &level_ref, &resolved)
        .map_err(|why| err(code::REFUSED, why))?;
    let built = workspace::level_sandbox::build_file(&store, &resolved, &level_ref, &target)
        .map_err(|why| err(code::FAILED, why))?;
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| err(code::FAILED, e.to_string()))?;
    }
    std::fs::write(&out, &built.bytes).map_err(|e| err(code::FAILED, e.to_string()))?;
    let open = !p.has("open") || p.bool("open")?;
    if open {
        if let Some(disc) = p.opt_str("halo2")? {
            app.set_halo2_fallback(Some(PathBuf::from(disc)));
        }
        app.perform(Action::OpenSource(out.clone()), p.bool("discard")?)
            .map_err(super::scenario::refused)?;
        super::scenario::open(app)?;
        app.problems.set_weapon_picture_gaps(&built.applied.weapon_picture_gaps);
    }
    Ok(
        json!({"path":out,"level":level,"sandbox":target,"opened":open,
        "tags":built.tags,"players":built.applied.players,"swapped":built.applied.swapped,
        "weapon_icons":built.applied.weapon_icons.iter().map(|icon| json!({
            "weapon":icon.weapon.path,"hud":icon.hud.path,"source":icon.from.path,
            "bitmap":icon.bitmap.path,"size":icon.size,"drawn":icon.drawn,
        })).collect::<Vec<_>>(),
        "weapon_picture_gaps":built.applied.weapon_picture_gaps.iter().map(|gap| json!({
            "weapon":gap.weapon.path,"panel":gap.panel.as_ref().map(|panel| &panel.path),"why":gap.why,
        })).collect::<Vec<_>>(),
        "zoom_huds":built.applied.zoom_huds.iter().map(|hud| json!({
            "weapon":hud.weapon.path,"hud":hud.hud.path,"base":hud.base.path,
            "zoom_from":hud.zoom_from.as_ref().map(|key| &key.path),
            "pieces":hud.pieces,"labels":hud.labels,
        })).collect::<Vec<_>>(),"homes":built.homes,"formats":built.formats.words()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn campaign_evolved_sandbox_preview_refuses_uninstalled_content_without_changing_source() {
        let mut provider = SandboxPreview;
        let mut app = App::new();
        let data = tempfile::tempdir().unwrap();
        app.set_data_root(data.path().into());
        let answer = provider
            .call(
                &mut app,
                "sandbox.preview",
                &json!({"level":"missing","sandbox":"campaign-evolved"}),
            )
            .unwrap()
            .unwrap_err();
        assert_eq!(answer.code, code::REFUSED);
        assert!(app.source().is_none());
        assert!(!data.path().join("settings.toml").exists());
    }
}
