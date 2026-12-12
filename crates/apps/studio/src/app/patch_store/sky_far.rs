//! A 3D sky preset's far items as Studio meets them
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "Far models and
//! geometry"): the far item's tags must be in the map that runs, so Studio
//! finds each source in the user's installed maps, refuses a preset it
//! cannot satisfy with the reason, and brings the item's object tag into
//! the open map with its dependency closure (its model, shaders, bitmaps)
//! as a `take` patch, the path "Bring into" writes ([`super::bring`],
//! `workspace::reach`). A map that holds the tag already (retail 05a and
//! 05b hold the carrier) takes nothing.
//!
//! | Refused | Why |
//! |---|---|
//! | a far structure | its draw is not built, so the preset would draw nothing in its place |
//! | the source map is not installed | the Index lists no such map |
//! | the source map has no such object tag | nothing to bring |
//! | the closure has a blocker | `reach` names it (a sound, a tag not held exactly) |
//!
//! [`App::far_check`] answers at pick and at save; [`App::far_copy`] writes
//! the takes.
use ::tags::repo::TagKey;
use ::workspace::edits::{key_text, parse_key};
use ::workspace::patches::World;
use content::package::Maps;
use sky_light::far::FarKind;
use sky_light::preset::SkyPreset;

use super::bring::Preview;
use crate::App;

/// Where one far item's object tag is read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// The installed map that holds it.
    pub from: String,
    /// `<group>:<path>`.
    pub tag: String,
}

/// The sources of `preset`'s far items, `find` answering for a map and a
/// tag path the tag's key text or why there is none. The first item that
/// cannot be satisfied refuses the preset.
pub fn sources(preset: &SkyPreset, find: &mut dyn FnMut(&str, &str) -> Result<String, String>) -> Result<Vec<Source>, String> {
    let mut out = Vec::new();
    for (i, f) in preset.far.iter().enumerate() {
        match f.kind().map_err(|e| format!("far[{i}]: {e}"))? {
            FarKind::Structure { .. } => {
                return Err(format!("far[{i}]: a far structure is not drawn yet, so this preset cannot be used"));
            }
            FarKind::Model { path, map } => {
                let tag = find(&map, &path).map_err(|why| format!("far[{i}]: {why}"))?;
                out.push(Source { from: map, tag });
            }
        }
    }
    Ok(out)
}

/// The object tag `path` of installed map `map`, as `world` indexes it.
pub fn find_in(world: &World, map: &str, path: &str) -> Result<String, String> {
    let info = world.maps.get(map).ok_or_else(|| format!("the source map {map} is not installed"))?;
    info.tags
        .iter()
        .find(|(k, holder)| holder.is_none() && ::tags::object::is_object_group(k.group) && k.path.eq_ignore_ascii_case(path))
        .map(|(k, _)| key_text(k))
        .ok_or_else(|| format!("{map} has no object tag {path}"))
}

impl App {
    /// Why `preset` cannot be used, from what the Index holds now (no
    /// Index yet: only what the preset says): the picker greys it with
    /// this.
    pub fn far_refusal(&self, preset: &SkyPreset) -> Option<String> {
        if preset.far.is_empty() {
            return None;
        }
        let world = self.patch_state.world.as_ref().map(|(_, _, w)| std::sync::Arc::clone(w));
        sources(preset, &mut |m, p| match &world {
            Some(w) => find_in(w, m, p),
            None => Ok(String::new()),
        })
        .err()
    }

    /// The takes `preset`'s far items need for the open map `map`, each with
    /// its closure counted, or why the preset is refused. Nothing is
    /// written.
    pub fn far_check(&mut self, preset: &SkyPreset, map: &str) -> Result<Vec<(Source, Preview)>, String> {
        if preset.far.is_empty() {
            return Ok(Vec::new());
        }
        let world = self
            .tree_world()
            .ok_or("the Index is not ready, so the preset's far items cannot be checked against the installed maps")?;
        let found = sources(preset, &mut |m, p| find_in(&world, m, p))?;
        let pkg = self.patch_package(None);
        let existing = self.patches_read(&pkg).unwrap_or_default();
        let mut out = Vec::new();
        for s in found {
            let key: TagKey = parse_key(&s.tag)?;
            if world.maps.get(map).is_some_and(|i| i.tags.contains_key(&key)) {
                continue;
            }
            let preview = self.bring_preview_take(&pkg, &key, &s.from, Maps::Names(vec![map.to_owned()]))?;
            if !preview.ok() {
                return Err(format!("far item {}: {}", s.tag, preview.problems().join("; ")));
            }
            let written = existing.iter().any(|p| {
                p.tag == preview.patch.tag
                    && p.take.as_ref().is_some_and(|t| t.from.eq_ignore_ascii_case(&s.from))
                    && p.maps_word() == preview.patch.maps_word()
            });
            if !written {
                out.push((s, preview));
            }
        }
        Ok(out)
    }

    /// Checks `preset` ([`Self::far_check`]) and writes the takes that
    /// bring its far items' tags into `map`; what was brought, for the
    /// answer.
    pub fn far_copy(&mut self, preset: &SkyPreset, map: &str) -> Result<Vec<String>, String> {
        let needs = self.far_check(preset, map)?;
        let pkg = self.patch_package(None);
        let mut said = Vec::new();
        for (s, first) in needs {
            // Each take is previewed again so it takes the next patch id.
            let key = parse_key(&s.tag)?;
            let preview = self.bring_preview_take(&pkg, &key, &s.from, Maps::Names(vec![map.to_owned()]))?;
            self.bring_write(&preview)?;
            said.push(format!("{} from {} into {map}: {}", s.tag, s.from, first.closure.iter().map(|(_, r)| r.summary()).collect::<Vec<_>>().join("; ")));
        }
        Ok(said)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(far: &str) -> SkyPreset {
        SkyPreset::parse(&format!("format: 1\nlabel: x\nfar:\n{far}")).unwrap()
    }

    const SHIP: &str = r"scenarios\objects\covenant\military\capital_ship\capital_ship";

    fn ship() -> SkyPreset {
        preset(&format!("  - source: {{model: '{SHIP}'}}\n    from_map: 05a_deltaapproach\n    replaces: [a]\n"))
    }

    #[test]
    fn a_preset_whose_sources_are_found_lists_them() {
        let mut asked = Vec::new();
        let got = sources(&ship(), &mut |m, p| {
            asked.push((m.to_owned(), p.to_owned()));
            Ok(format!("scen:{p}"))
        })
        .unwrap();
        assert_eq!(asked, [("05a_deltaapproach".to_owned(), SHIP.to_owned())]);
        assert_eq!(got, [Source { from: "05a_deltaapproach".into(), tag: format!("scen:{SHIP}") }]);
        assert!(sources(&SkyPreset::parse("format: 1\nlabel: x\n").unwrap(), &mut |_, _| Err("never".into())).unwrap().is_empty());
    }

    /// A source map that is not installed and a tag it lacks refuse the
    /// preset with the reason.
    #[test]
    fn a_missing_source_refuses_the_preset_with_its_reason() {
        let why = sources(&ship(), &mut |m, _| Err(format!("the source map {m} is not installed"))).unwrap_err();
        assert_eq!(why, "far[0]: the source map 05a_deltaapproach is not installed");
        let why = sources(&ship(), &mut |m, p| Err(format!("{m} has no object tag {p}"))).unwrap_err();
        assert!(why.contains("has no object tag") && why.contains("capital_ship"), "{why}");
    }

    /// A far structure is refused rather than left to draw nothing.
    #[test]
    fn a_far_structure_is_refused() {
        let city = preset(
            "  - source: {structure: {map: 03b_newmombasa, bsp: earthcity_4}}\n    replaces: [nm_bridge]\n    place: survey\n",
        );
        let why = sources(&city, &mut |_, _| Ok(String::new())).unwrap_err();
        assert!(why.contains("far structure is not drawn yet"), "{why}");
    }
}
