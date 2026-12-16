//! A 3D sky preset as Studio brings it into a map
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "Presets" and
//! "Far models and geometry"): what a preset draws is part of the level, so
//! Studio finds each source in the user's installed maps, refuses a pick it
//! cannot satisfy with the reason, and copies what the map lacks into the
//! map's package as `take` patches, the path "Bring into" writes
//! ([`super::bring`], `workspace::reach`). The patches carry the label
//! [`LABEL`], so the play copy finds them ([`sky_patches`],
//! [`App::sky_takes_into`]).
//!
//! | Taken | When | Closure |
//! |---|---|---|
//! | the donor `sky ` tag (the preset's `seed`) | a body's art is not among the level's own sky parts, or the level's parts are not read yet | its render model, the parts' shaders, their bitmaps |
//! | each far model's object tag | the map lacks it (retail 05a and 05b hold the carrier) | its model, shaders, bitmaps |
//!
//! The game loads every `sky ` tag of a map, so a donor sky in the map is
//! surveyed and its parts are the art a body wears
//! (`native_render::sky_paint`); the far tags load with the map's objects.
//!
//! | Refused | Why |
//! |---|---|
//! | a far structure | its draw is not built, so the preset would draw nothing in its place |
//! | the source map is not installed | the Index lists no such map |
//! | the source map has no such object tag | nothing to bring |
//! | no installed map holds the preset's `seed` sky | the art has no source |
//! | the level lacks a body's art and the preset names no `seed` | the art has no source |
//! | the closure has a blocker | `reach` names it (a sound, a tag not held exactly) |
//!
//! [`App::acquire_refusal`] answers for the picker's rows (`preset_list`'s
//! `refused`), with or without the level's sky read. [`App::acquire_check`]
//! answers at pick and at save and writes nothing; [`App::acquire_copy`]
//! writes the takes only after every check passed.
use std::collections::BTreeSet;
use std::path::Path;

use ::tags::repo::TagKey;
use ::workspace::edits::{key_text, parse_key};
use ::workspace::patches::{self, Patch, World};
use content::package::{Item, Maps};
use map::FourCC;
use sky_light::far::{FarKind, same_part};
use sky_light::preset::SkyPreset;
use sky_light::sky3d::SurveyPart;

use super::super::package_doc;
use super::bring::Preview;
use crate::App;

/// The label of the patches a 3D sky pick writes.
pub const LABEL: &str = "3D sky: ";

/// What a source is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// The donor sky the bodies' art is read from.
    Sky,
    /// A far model's object tag.
    Model,
}

/// Where one tag is read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub what: What,
    /// The installed map that holds it.
    pub from: String,
    /// `<group>:<path>`.
    pub tag: String,
}

/// What the level's own sky holds of a preset's body art.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Art {
    /// Every body's art is among the level's sky parts (or the level is the
    /// preset's own, or the preset has no bodies).
    Held,
    /// The level's sky parts are not read (no local survey yet).
    Unknown,
    /// These bodies' shaders are not among the level's sky parts.
    Missing(Vec<String>),
}

/// The art `preset`'s bodies wear against `have`, the open level's sky
/// parts when it has read them. A body that names no shader is matched by
/// the survey at load, so it asks nothing here.
pub fn art_of(preset: &SkyPreset, have: Option<&[SurveyPart]>, own: bool) -> Art {
    if own || preset.bodies.is_empty() {
        return Art::Held;
    }
    let Some(have) = have else { return Art::Unknown };
    let missing: Vec<String> = preset
        .bodies
        .iter()
        .filter_map(|b| b.art.shader.as_deref())
        .filter(|shader| !have.iter().any(|p| same_part(&p.shader, shader)))
        .map(str::to_owned)
        .collect();
    if missing.is_empty() { Art::Held } else { Art::Missing(missing) }
}

/// The sources of `preset`: its donor sky when the level lacks the art
/// ([`Art`]), then each far model. `find_sky` answers for a sky tag path
/// (the map that holds it, its key text) and `find_model` for a map and an
/// object tag path (the key text); each says why there is none. The first
/// source that cannot be satisfied refuses the preset.
pub fn sources(
    preset: &SkyPreset, art: &Art, find_sky: &mut dyn FnMut(&str) -> Result<(String, String), String>,
    find_model: &mut dyn FnMut(&str, &str) -> Result<String, String>,
) -> Result<Vec<Source>, String> {
    let mut out = Vec::new();
    let seed = preset.seed.as_deref().filter(|s| !s.trim().is_empty());
    match (art, seed) {
        (Art::Held, _) | (Art::Unknown, None) => {}
        (Art::Missing(lacking), None) => {
            let names: Vec<&str> = lacking.iter().map(|s| s.rsplit(['\\', '/']).next().unwrap_or(s)).collect();
            return Err(format!("this level's sky lacks {} and the preset names no source sky (seed) to copy it from", names.join(", ")));
        }
        (Art::Unknown, Some(seed)) | (Art::Missing(_), Some(seed)) => {
            let (from, tag) = find_sky(seed).map_err(|why| format!("the art's source sky: {why}"))?;
            out.push(Source { what: What::Sky, from, tag });
        }
    }
    for (i, f) in preset.far.iter().enumerate() {
        match f.kind().map_err(|e| format!("far[{i}]: {e}"))? {
            FarKind::Structure { .. } => {
                return Err(format!("far[{i}]: a far structure is not drawn yet, so this preset cannot be used"));
            }
            FarKind::Model { path, map } => {
                let tag = find_model(&map, &path).map_err(|why| format!("far[{i}]: {why}"))?;
                out.push(Source { what: What::Model, from: map, tag });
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

/// The `sky ` tag `path` among the installed maps `world` indexes: the
/// first map that holds it of its own, and the tag's key text.
pub fn find_sky_in(world: &World, path: &str) -> Result<(String, String), String> {
    for (map, info) in &world.maps {
        let held = info.tags.iter().find(|(k, holder)| holder.is_none() && k.group == FourCC(*b"sky ") && k.path.eq_ignore_ascii_case(path));
        if let Some((k, _)) = held {
            return Ok((map.clone(), key_text(k)));
        }
    }
    Err(format!("no installed map holds the sky {path}"))
}

/// The patches of `list` a 3D sky pick wrote and that are on.
pub fn sky_patches(list: &[Patch]) -> Vec<Patch> {
    list.iter().filter(|p| p.on && p.take.is_some() && p.label.as_deref().is_some_and(|l| l.starts_with(LABEL))).cloned().collect()
}

/// The items of a package's manifest the lowering of `sky` made: what a
/// play copy applies.
pub fn sky_items(items: &[Item], sky: &[Patch]) -> Vec<Item> {
    items
        .iter()
        .filter(|i| {
            i.source.as_deref().is_some_and(|s| {
                sky.iter().any(|p| patches::derived_tag_source(&p.id, p.tag.split(':').next().unwrap_or_default()) == s)
            })
        })
        .cloned()
        .collect()
}

impl App {
    /// Why `preset` cannot be used, from what the Index holds now: the
    /// picker greys the row with this. With no Index yet only what the
    /// preset itself says is checked (`None` answers for what is not
    /// known). `have` is the level's sky parts when they are read: the
    /// picker is reachable before a local survey.
    pub fn acquire_refusal(&self, preset: &SkyPreset, own: bool, have: Option<&[SurveyPart]>) -> Option<String> {
        let art = art_of(preset, have, own);
        if let Some(why) = have.and_then(|parts| sky_light::far::check_anchors(&preset.far, parts).err()) {
            return Some(why);
        }
        let world = self.patch_state.world.as_ref().map(|(_, _, _, w)| std::sync::Arc::clone(w));
        match &world {
            Some(w) => sources(preset, &art, &mut |p| find_sky_in(w, p), &mut |m, p| find_in(w, m, p)).err(),
            // No Index: the checks that need none (a structure, a missing
            // seed for known missing art).
            None => sources(preset, &art, &mut |_| Ok((String::new(), String::new())), &mut |_, _| Ok(String::new())).err(),
        }
    }

    /// The takes `preset` needs for the open map `map`, each with its
    /// closure counted, or why the preset is refused. Nothing is written.
    pub fn acquire_check(
        &mut self, preset: &SkyPreset, map: &str, own: bool, have: Option<&[SurveyPart]>,
    ) -> Result<Vec<(Source, Preview)>, String> {
        let art = art_of(preset, have, own);
        if matches!(art, Art::Held) && preset.far.is_empty() {
            return Ok(Vec::new());
        }
        // The painted silhouette each far model is fitted to must be one that
        // fits: an unstable one is the refusal here, not a model the game
        // draws turned by guesswork.
        if let Some(parts) = have {
            sky_light::far::check_anchors(&preset.far, parts)?;
        }
        let world = self
            .tree_world()
            .ok_or("the Index is not ready, so the preset's sources cannot be checked against the installed maps")?;
        let found = sources(preset, &art, &mut |p| find_sky_in(&world, p), &mut |m, p| find_in(&world, m, p))?;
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
                return Err(format!("{} {}: {}", noun(s.what), s.tag, preview.problems().join("; ")));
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

    /// Checks `preset` ([`Self::acquire_check`]) and writes the takes that
    /// bring its art and far items into `map`; what was brought, for the
    /// answer. A refused preset writes nothing.
    pub fn acquire_copy(
        &mut self, preset: &SkyPreset, map: &str, own: bool, have: Option<&[SurveyPart]>,
    ) -> Result<Vec<String>, String> {
        let needs = self.acquire_check(preset, map, own, have)?;
        let pkg = self.patch_package(None);
        let mut said = Vec::new();
        for (s, first) in needs {
            // Each take is previewed again so it takes the next patch id.
            let key = parse_key(&s.tag)?;
            let mut preview = self.bring_preview_take(&pkg, &key, &s.from, Maps::Names(vec![map.to_owned()]))?;
            preview.patch.label = Some(format!("{LABEL}{}", preset.label));
            self.bring_write(&preview)?;
            said.push(format!("{} {} from {} into {map}: {}", noun(s.what), s.tag, s.from, first.closure.iter().map(|(_, r)| r.summary()).collect::<Vec<_>>().join("; ")));
        }
        Ok(said)
    }

    pub(crate) fn has_sky_takes(&self, map: &str) -> bool {
        sky_patches(&self.patches_read(&self.patch_package(None)).unwrap_or_default())
            .into_iter().any(|p| p.reaches(map, None))
    }

    /// Applies the 3D sky takes of the write target to the play copy `file`
    /// of `map` (the open document's bare name): the play copy is marked
    /// exact, so the package rewrite the game's served maps go through
    /// leaves it alone, and without this a pick's donor sky and far tags
    /// would be in the package and not in the map the game runs. Only the
    /// items the sky patches lowered to are applied (the copy holds the
    /// session's other edits already); the build is strict, so a refusal
    /// is an error with its reason and the copy is left as it was.
    /// `Ok(None)` when the target holds no sky takes for the map.
    pub fn sky_takes_into(&self, file: &Path, map: &str) -> Result<Option<String>, String> {
        let pkg = self.patch_package(None);
        let sky: Vec<Patch> = sky_patches(&self.patches_read(&pkg).unwrap_or_default())
            .into_iter()
            .filter(|p| p.reaches(map, None))
            .collect();
        if sky.is_empty() {
            return Ok(None);
        }
        let mut packages = package_doc::build_packages(&self.data_root(), &pkg).map_err(|e| e.to_string())?;
        for l in &mut packages {
            let items = std::mem::take(&mut l.package.manifest.items);
            if l.package.name() == pkg {
                l.package.manifest.items = sky_items(&items, &sky);
            }
        }
        let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let scope = ::workspace::scope_of_bytes(&bytes).ok_or_else(|| format!("{}: the header does not read", file.display()))?;
        let target = ::workspace::Target { name: map, scope };
        let strict = BTreeSet::from([pkg.clone()]);
        let built = ::workspace::build_map_settled(&bytes, &packages, &target, &strict, None)
            .map_err(|e| format!("the 3D sky's tags are not applied to the play copy: {e}"))?;
        if built.report.added.is_empty() {
            return Ok(None);
        }
        std::fs::write(file, &built.bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        Ok(Some(format!("3D sky: {} tags added to the play copy", built.report.added.len())))
    }

    /// The store launch's side of [`Self::sky_takes_into`]: a level the
    /// game builds from the shared level store has no play copy, so the
    /// donor sky and far tags of a 3D sky pick reach it only as the items of
    /// the write target package, which the game's boot set applies to the
    /// store's build (`workspace::level_sandbox`, `boot::store_status`).
    /// `Ok(())` when the target holds no sky takes for `map`, or its package
    /// is on in the set the game reads; otherwise the refusal names the
    /// package, so the map that runs never lacks what its sky draws.
    pub fn sky_takes_for_store(&self, map: &str) -> Result<(), String> {
        let pkg = self.patch_package(None);
        let takes = sky_patches(&self.patches_read(&pkg).unwrap_or_default()).into_iter().filter(|p| p.reaches(map, None)).count();
        if takes == 0 || self.package_set().on.iter().any(|e| e.loaded.package.name() == pkg) {
            return Ok(());
        }
        Err(store_sky_refusal(takes, &pkg, map))
    }
}

/// The refusal of a store launch whose sky takes sit in a package the game
/// does not apply.
fn store_sky_refusal(takes: usize, pkg: &str, map: &str) -> String {
    format!(
        "The 3D sky's {takes} take(s) for {map} are in the package {pkg}, which is not on in the game's package set, so the level the game builds from the store would lack the sky art and far models the pick drew. Turn {pkg} on or play in Map native."
    )
}

fn noun(what: What) -> &'static str {
    match what {
        What::Sky => "sky",
        What::Model => "far item",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sky_light::preset::PresetBody;
    use sky_light::sky3d::BodyKind;

    fn preset(far: &str) -> SkyPreset {
        SkyPreset::parse(&format!("format: 1\nlabel: x\nfar:\n{far}")).unwrap()
    }

    const SHIP: &str = r"scenarios\objects\covenant\military\capital_ship\capital_ship";
    const SEED: &str = r"scenarios\skies\multi\halo\coagulation";
    const RING: &str = r"scenarios\skies\multi\halo\coagulation\shaders\coag_ring";

    fn ship() -> SkyPreset {
        preset(&format!("  - source: {{model: '{SHIP}'}}\n    from_map: 05a_deltaapproach\n    replaces: [a]\n"))
    }

    /// A preset of one ring wearing `RING`, read from the sky `SEED`.
    fn halo() -> SkyPreset {
        let mut p = SkyPreset::parse(&format!("format: 1\nlabel: Delta Halo\nseed: '{SEED}'\n")).unwrap();
        p.bodies.push(PresetBody::surveyed(BodyKind::Ring, Some(RING)));
        p
    }

    fn part(shader: &str) -> SurveyPart {
        SurveyPart { shader: shader.into(), directions: Vec::new(), colour: [0.5; 3], coverage: 1.0, drawn: Vec::new(), bitmap: None }
    }

    #[test]
    fn a_far_model_whose_painted_silhouette_cannot_be_fitted_is_refused_at_pick() {
        // A painted carrier drawn as a line of texels has no stable angle.
        let mut p = part(r"a");
        p.shader = r"scenarios\skies\solo\deltatemple\shaders\capital_ship".into();
        p.drawn = (0..40).map(|i| [1.0, i as f32 * 0.002, 0.0]).collect();
        let mut preset = ship();
        preset.far[0].replaces = vec![p.shader.clone()];
        preset.far[0].place = sky_light::far::FarPlace::default();
        let why = sky_light::far::check_anchors(&preset.far, std::slice::from_ref(&p)).unwrap_err();
        assert!(why.contains("far[0]") && why.contains("line"), "{why}");
    }

    #[test]
    fn a_store_launch_whose_sky_takes_are_not_applied_names_the_package() {
        let why = store_sky_refusal(2, "scratch", "05a_deltaapproach");
        assert!(why.contains("scratch") && why.contains("05a_deltaapproach") && why.contains("2 take"));
    }

    fn never_sky(_: &str) -> Result<(String, String), String> {
        Err("never asked".into())
    }

    #[test]
    fn a_preset_whose_sources_are_found_lists_them() {
        let mut asked = Vec::new();
        let got = sources(&ship(), &Art::Held, &mut never_sky, &mut |m, p| {
            asked.push((m.to_owned(), p.to_owned()));
            Ok(format!("scen:{p}"))
        })
        .unwrap();
        assert_eq!(asked, [("05a_deltaapproach".to_owned(), SHIP.to_owned())]);
        assert_eq!(got, [Source { what: What::Model, from: "05a_deltaapproach".into(), tag: format!("scen:{SHIP}") }]);
        let bare = SkyPreset::parse("format: 1\nlabel: x\n").unwrap();
        assert!(sources(&bare, &Art::Held, &mut never_sky, &mut |_, _| Err("never".into())).unwrap().is_empty());
    }

    /// A source map that is not installed and a tag it lacks refuse the
    /// preset with the reason.
    #[test]
    fn a_missing_source_refuses_the_preset_with_its_reason() {
        let why = sources(&ship(), &Art::Held, &mut never_sky, &mut |m, _| Err(format!("the source map {m} is not installed"))).unwrap_err();
        assert_eq!(why, "far[0]: the source map 05a_deltaapproach is not installed");
        let why = sources(&ship(), &Art::Held, &mut never_sky, &mut |m, p| Err(format!("{m} has no object tag {p}"))).unwrap_err();
        assert!(why.contains("has no object tag") && why.contains("capital_ship"), "{why}");
    }

    /// A far structure is refused rather than left to draw nothing.
    #[test]
    fn a_far_structure_is_refused() {
        let city = preset("  - source: {structure: {map: 03b_newmombasa, bsp: earthcity_4}}\n    replaces: [nm_bridge]\n    place: survey\n");
        let why = sources(&city, &Art::Held, &mut never_sky, &mut |_, _| Ok(String::new())).unwrap_err();
        assert!(why.contains("far structure is not drawn yet"), "{why}");
    }

    /// What the level's sky holds of the art decides whether a donor sky is
    /// taken: its own parts need none, parts it lacks or parts not read yet
    /// take the seed's sky, whole names matching (another sky's `coag_ring`
    /// is another part).
    #[test]
    fn the_donor_sky_is_taken_when_the_level_lacks_the_art() {
        let p = halo();
        assert_eq!(art_of(&p, Some(&[part(RING)]), false), Art::Held);
        assert_eq!(art_of(&p, Some(&[part(&RING.to_ascii_uppercase())]), false), Art::Held, "any case");
        assert_eq!(art_of(&p, Some(&[part(r"scenarios\skies\solo\other\shaders\coag_ring")]), false), Art::Missing(vec![RING.into()]));
        assert_eq!(art_of(&p, Some(&[]), false), Art::Missing(vec![RING.into()]));
        assert_eq!(art_of(&p, None, false), Art::Unknown, "no local survey yet");
        assert_eq!(art_of(&p, Some(&[]), true), Art::Held, "the preset's own level");
        let mut asked = Vec::new();
        for art in [Art::Unknown, Art::Missing(vec![RING.into()])] {
            let got = sources(&p, &art, &mut |s| {
                asked.push(s.to_owned());
                Ok(("coagulation".into(), format!("sky :{s}")))
            }, &mut |_, _| Err("no far".into()))
            .unwrap();
            assert_eq!(got, [Source { what: What::Sky, from: "coagulation".into(), tag: format!("sky :{SEED}") }]);
        }
        assert_eq!(asked, [SEED, SEED]);
        assert!(sources(&p, &Art::Held, &mut never_sky, &mut |_, _| Err("no far".into())).unwrap().is_empty());
    }

    /// No installed map holds the seed sky, or the preset names none for art
    /// the level lacks: refused with the reason, before anything is written.
    #[test]
    fn art_with_no_source_sky_refuses_the_preset() {
        let why = sources(&halo(), &Art::Unknown, &mut |s| Err(format!("no installed map holds the sky {s}")), &mut |_, _| Ok(String::new())).unwrap_err();
        assert!(why.contains("the art's source sky") && why.contains("coagulation"), "{why}");
        let mut seedless = halo();
        seedless.seed = None;
        let why = sources(&seedless, &Art::Missing(vec![RING.into()]), &mut never_sky, &mut |_, _| Ok(String::new())).unwrap_err();
        assert!(why.contains("coag_ring") && why.contains("no source sky"), "{why}");
        // With the level's parts unread a seedless preset cannot be judged.
        assert!(sources(&seedless, &Art::Unknown, &mut never_sky, &mut |_, _| Ok(String::new())).unwrap().is_empty());
        // The picker's row says the same with no Index yet.
        let app = App::new();
        assert!(app.acquire_refusal(&seedless, false, Some(&[])).unwrap().contains("no source sky"));
        assert_eq!(app.acquire_refusal(&halo(), false, None), None, "unknown art with a seed is not refused without an Index");
    }

    /// The play copy applies only what the sky takes lowered to, by their
    /// derived files.
    #[test]
    fn the_play_copy_applies_only_the_sky_takes() {
        use content::package::Kind;
        let take = |id: &str, label: Option<&str>| {
            let mut p = Patch::take(id, "scen:scenarios\\skies\\multi\\halo\\coagulation", "coagulation", None, Maps::Names(vec!["custom".into()])).unwrap();
            p.label = label.map(str::to_owned);
            p
        };
        let list = vec![take("p-0001", Some("3D sky: Delta Halo")), take("p-0002", None)];
        let sky = sky_patches(&list);
        assert_eq!(sky.len(), 1);
        let item = |id: &str| Item {
            kind: Kind::Tag,
            source: Some(patches::derived_tag_source(id, "scen")),
            inputs: Vec::new(),
            tag: Some("scenarios\\skies\\multi\\halo\\coagulation".into()),
            maps: Maps::Names(vec!["custom".into()]),
            replaces: None,
            was: None,
            like: None,
            preset: None,
        };
        let kept = sky_items(&[item("p-0001"), item("p-0002")], &sky);
        assert_eq!(kept, vec![item("p-0001")], "another patch's take is not the sky's");
        let off = Patch { on: false, ..take("p-0003", Some("3D sky: x")) };
        assert!(sky_patches(&[off]).is_empty(), "a turned-off take is not applied");
    }
}
