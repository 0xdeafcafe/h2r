//! The HUD step of `h2 import halo3`: every `chdt` of the map as a Halo 2
//! `nhdt` in the store, with the meter ramp bitmaps they name
//! (docs/games/h3/hud.md, "The importer step").
//!
//! The player's HUD (a `chdt` with a shield collection), each weapon's (a
//! `weapon_stats` collection) and the scoreboard (`ui\chud\scoreboard`,
//! which the sandbox's multiplayer globals name) are planned
//! ([`h3_convert::hud`]) and written
//! as `<halo3 path>_h3_hud`. A meter's ramp is a bitmap of its sprite's size
//! under the art's shape ([`h3_assets::ramp`]), stored once a sprite as
//! `<halo3 bitmap path>_ramp<sequence>`. The Halo 3 biped and weapons name
//! these HUDs themselves (`characters::spartan_biped`, `arsenal`). Each
//! HUD's owners are the map's `bipd` or `weap` tags that carry the HUD's
//! name (`ui\chud\<name>` and `...\<name>`), recorded as
//! [`HudStep::pairs`] for the report.

use std::collections::BTreeMap;
use std::io::{Read, Seek};
use std::panic::{AssertUnwindSafe, catch_unwind};

use h1_store::key::Game;
use h1_store::{Built, Refs, Source, Store};
use h3_convert::hud::{self, Shaders};
use h3_convert::objects::h3_key;
use h3_map::resource::MapSet;
use map::FourCC;
use tags::repo::TagKey;

use crate::h3_store_import::{CONVERTER, Counts, MapReport};
use crate::h3_store_level::note_variant;

/// The player's biped, by the last part of its path.
const PLAYER: &str = "mp_masterchief";

/// The scoreboard's `chdt`, by the last part of its path: the `chgd`'s
/// `mini_scoreboard_reference` (V: `ui\chud\scoreboard` on guardian and
/// riverworld).
const SCOREBOARD: &str = "scoreboard";

/// What the HUD step did.
#[derive(Clone, Debug, Default)]
pub struct HudStep {
    /// The `nhdt` tags put.
    pub huds: Counts,
    /// The ramp bitmaps put.
    pub ramps: Counts,
    /// The sprites put baked in their Halo 3 colours.
    pub tints: Counts,
    /// Each sprite drawn in Halo 2's HUD colour instead, with why:
    /// `<hud>: <widget>: <why>`.
    pub untinted: Vec<String>,
    /// Each HUD's owner and its `nhdt`, by key.
    pub pairs: Vec<(TagKey, TagKey)>,
    /// What each HUD leaves out: `<hud>: <widget>: <why>`.
    pub losses: Vec<String>,
}

impl HudStep {
    /// Its part of the import's report.
    pub fn line(&self) -> String {
        let n = |c: &Counts| c.new + c.reused + c.variant;
        format!(
            "HUDs {} ({} ramps, {} tinted sprites, {} sprites in Halo 2's colour, {} owners paired, {} widgets left out)",
            n(&self.huds),
            n(&self.ramps),
            n(&self.tints),
            self.untinted.len(),
            self.pairs.len(),
            self.losses.len()
        )
    }
}

fn last(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// The key of every tag of `group` whose path ends in `name`.
fn owners<R: Read + Seek>(set: &MapSet<R>, group: &str, name: &str, prefix: &str) -> Vec<TagKey> {
    let Some(code) = h3_map::FourCc::new(group) else { return Vec::new() };
    set.main
        .tags_of_group(code)
        .into_iter()
        .filter(|&id| set.main.tag_name(id).is_some_and(|n| last(n).eq_ignore_ascii_case(name)))
        .filter_map(|id| h3_key(&set.main, id, prefix).ok())
        .collect()
}

/// The score text stays visible at zero. Keep its backing in the ramp's
/// alpha channel, including when the meter has no filled texels.
fn ramp_shader(role: hud::Role) -> h3_assets::ramp::Shader {
    match role {
        hud::Role::Retail(r) if *r == hud::retail::BOMB_DEFUSAL => h3_assets::ramp::Shader::LegacyFilledOnly,
        _ => h3_assets::ramp::Shader::Legacy,
    }
}

/// A crosshair half's identity apart from its sprite and colours: its side
/// and what places the aim on it ([`hud::aim_column`]). None for a whole
/// sprite.
fn half_id(p: &hud::Piece) -> Option<String> {
    let half = p.half?;
    Some(format!("{}:{}:{:08x}:{:08x}:{}", half.word(), p.offset.0, p.registration[0].to_bits(), p.scale[0].to_bits(), p.flags & 1))
}

/// Keep replaceable pictures distinct from other widgets that use the same
/// source sprite and tint.
fn tint_variant(role: hud::Role, tint: &hud::Tint) -> String {
    let mut name = hud::tint_name(tint);
    if role == hud::Role::WeaponPicture {
        name.push_str("_weapon_picture");
    }
    name
}

/// Puts the map's HUDs, as the import's step: failures are named errors of
/// the report, never a stop.
pub fn hud<R: Read + Seek>(store: &mut Store, source: &Source, set: &mut MapSet<R>, report: &mut MapReport, variants: &mut BTreeMap<TagKey, String>, digits: Result<&h3_assets::ramp::DigitSheet, &str>) {
    let prefix = Game::Halo3.prefix();
    let Some(code) = h3_map::FourCc::new("chdt") else { return };
    let mut step = HudStep::default();
    let mut shaders = Shaders::default();
    let atlas = (|| -> Result<hud::DigitAtlas, String> {
        let sheet = digits?;
        let key = h3_convert::structure::key(prefix, FourCC(*b"bitm"), r"ui\chud\conduit_18_digits");
        let c = &sheet.bitmap;
        let b = Built::new_in(Game::Halo3, key.clone(), &c.root, &c.raw, Some(h3_convert::objects::SELF_ID), &Refs::new(), None)
            .map_err(|e| e.to_string())?;
        let o = store.put_built(source, CONVERTER, &b).map_err(|e| e.to_string())?;
        note_variant(variants, &b.tag.key, &o);
        step.tints.add(&o);
        Ok(hud::DigitAtlas { key, registration_y: (sheet.ink_top + sheet.ink_bottom) * 0.5 / sheet.height })
    })();
    match atlas {
        Ok(atlas) => shaders.digits = Some(atlas),
        Err(e) => step.untinted.push(format!("Conduit 18 digits: {e}")),
    }
    // Keep the source sprite height even when another row reuses the ramp.
    let mut ramps: BTreeMap<(u32, u8, bool), (TagKey, u32)> = BTreeMap::new();
    let mut pages = h3_map::bitmap::Pages::default();
    let mut tints: BTreeMap<(u32, u8, String), TagKey> = BTreeMap::new();
    // A crosshair half by its sprite, colour set and placement ([`half_id`]),
    // and each baked half by its name.
    let mut halves: BTreeMap<(u32, u8, String, String), TagKey> = BTreeMap::new();
    let mut baked_halves: BTreeMap<String, TagKey> = BTreeMap::new();
    let mut backings: BTreeMap<(u32, u8, u32), TagKey> = BTreeMap::new();
    let mut glows: BTreeMap<(u32, u8), TagKey> = BTreeMap::new();
    // The colours of `ui\chud\globals`; with none, every sprite is drawn in
    // Halo 2's colour and named.
    let palette = match hud::palette(&mut set.main) {
        Ok(p) => p,
        Err(e) => {
            step.untinted.push(format!("ui\\chud\\globals: {e}"));
            hud::Palette::default()
        }
    };
    for id in set.main.tags_of_group(code) {
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        let key = h3_convert::structure::key(prefix, FourCC(*b"nhdt"), &format!("{name}{}", hud::NHDT_SUFFIX));
        let built = catch_unwind(AssertUnwindSafe(|| -> Result<Option<(Built, hud::Plan, bool)>, String> {
            let chud = hud::read(&mut set.main, id).map_err(|e| e.to_string())?;
            let unit = chud.is_unit();
            // A turret's weapon HUD (the Shade's `v_shade`) has a crosshair
            // and no stats; `hud::plan_weapon` draws both kinds.
            let weapon = chud.is_weapon();
            let scoreboard = last(&name).eq_ignore_ascii_case(SCOREBOARD);
            let mut plan = match (unit, weapon, scoreboard) {
                (true, _, _) => hud::plan_unit(&chud),
                (_, true, _) => hud::plan_weapon(&chud),
                (_, _, true) => hud::plan_scoreboard(&chud),
                _ => return Ok(None),
            };
            let mut unshaped = Vec::new();
            // One ramp a meter sprite, of its size and shape.
            for p in plan.pieces.iter().filter(|p| p.role.meter()) {
                let Some(bitmap) = p.bitmap else { continue };
                let shader = ramp_shader(p.role);
                let legacy = shader == h3_assets::ramp::Shader::Legacy;
                if ramps.contains_key(&(bitmap.0, p.sequence, legacy)) {
                    continue;
                }
                let tag = set.main.read_typed(bitmap).map_err(|e| e.to_string())?;
                let bm = h3_map::bitmap::Bitmap::read(&tag).map_err(|e| e.to_string())?;
                // A meter whose sequence gives no sprite size gets no ramp:
                // `hud::nhdt` leaves it out by name, and the rest of the HUD
                // is written (a weapon names its HUD whatever its meters).
                let Some((w, h)) = hud::sprite_size(&bm, p.sequence) else { continue };
                let art = set.main.tag_name(bitmap).unwrap_or("?").to_owned();
                let rkey = h3_convert::structure::key(
                    prefix,
                    FourCC(*b"bitm"),
                    &format!("{art}_ramp{}{}", p.sequence, if legacy { "" } else { "_filled" }),
                );
                // The ramp takes the art's shape; art that does not decode
                // gives the sprite's rectangle, named.
                let c = match hud::sprite_texels(set, &mut pages, &bm, bitmap, p.sequence) {
                    Ok((w, h, texels)) => h3_assets::ramp::meter_ramp_masked(w, h, &h3_assets::ramp::mask(&texels), shader),
                    Err(e) => {
                        unshaped.push(format!("{}: ramp {art}[{}]: the sprite's rectangle, the art did not decode: {e}", p.name, p.sequence));
                        h3_assets::ramp::meter_ramp(w, h, shader)
                    }
                }
                .map_err(|e| e.to_string())?;
                let b = Built::new_in(Game::Halo3, rkey.clone(), &c.root, &c.raw, Some(h3_convert::objects::SELF_ID), &Refs::new(), None)
                    .map_err(|e| e.to_string())?;
                let o = store.put_built(source, CONVERTER, &b).map_err(|e| e.to_string())?;
                note_variant(variants, &b.tag.key, &o);
                step.ramps.add(&o);
                ramps.insert((bitmap.0, p.sequence, legacy), (rkey, h));
            }
            // Bake one image for each sprite and colour set, with a separate
            // image when a weapon picture shares the same source.
            let mut untinted = Vec::new();
            for p in plan.pieces.iter().filter(|p| {
                matches!(p.role, hud::Role::Static | hud::Role::WeaponPicture)
            }) {
                let Some(bitmap) = p.bitmap else { continue };
                let t = match hud::tint(p, &palette) {
                    Ok(t) => t,
                    Err(why) => {
                        untinted.push(format!("{}: {why}", p.name));
                        continue;
                    }
                };
                let tname = tint_variant(p.role, &t);
                let half = half_id(p);
                let done = match &half {
                    Some(id) => halves.contains_key(&(bitmap.0, p.sequence, tname.clone(), id.clone())),
                    None => tints.contains_key(&(bitmap.0, p.sequence, tname.clone())),
                };
                if done {
                    continue;
                }
                let tag = set.main.read_typed(bitmap).map_err(|e| e.to_string())?;
                let bm = h3_map::bitmap::Bitmap::read(&tag).map_err(|e| e.to_string())?;
                let (w, h, texels) = match hud::sprite_texels(set, &mut pages, &bm, bitmap, p.sequence) {
                    Ok(t) => t,
                    Err(e) => {
                        untinted.push(format!("{}: the art did not decode: {e}", p.name));
                        continue;
                    }
                };
                let art = set.main.tag_name(bitmap).unwrap_or("?").to_owned();
                // A crosshair half: the tinted sprite with the other side of
                // the aim clear, stored once a cut.
                let suffix = hud::half_name(p, w).unwrap_or_default();
                let bname = format!("{art}_tint{}_{tname}{suffix}", p.sequence);
                if let (Some(id), Some(k)) = (&half, baked_halves.get(&bname)) {
                    halves.insert((bitmap.0, p.sequence, tname, id.clone()), k.clone());
                    continue;
                }
                let tkey = h3_convert::structure::key(prefix, FourCC(*b"bitm"), &bname);
                let c = h3_assets::ramp::baked(w, h, &hud::half_texels(&hud::tinted(&texels, &t), w, p)).map_err(|e| e.to_string())?;
                let b = Built::new_in(Game::Halo3, tkey.clone(), &c.root, &c.raw, Some(h3_convert::objects::SELF_ID), &Refs::new(), None)
                    .map_err(|e| e.to_string())?;
                let o = store.put_built(source, CONVERTER, &b).map_err(|e| e.to_string())?;
                note_variant(variants, &b.tag.key, &o);
                step.tints.add(&o);
                match half {
                    Some(id) => {
                        baked_halves.insert(bname, tkey.clone());
                        halves.insert((bitmap.0, p.sequence, tname, id), tkey);
                    }
                    None => {
                        tints.insert((bitmap.0, p.sequence, tname), tkey);
                    }
                }
            }
            step.untinted.extend(untinted.into_iter().map(|u| format!("{name}: {u}")));
            // One backing a row sprite and unfilled alpha
            // (`hud::backing_texels`); a sprite that does not decode leaves
            // its row's backing out, named.
            for p in plan.pieces.iter().filter(|p| p.role.backing()) {
                let (Some(bitmap), Ok(unfilled)) = (p.bitmap, hud::unfilled_alpha(&p.render)) else { continue };
                if backings.contains_key(&(bitmap.0, p.sequence, unfilled.to_bits())) {
                    continue;
                }
                let tag = set.main.read_typed(bitmap).map_err(|e| e.to_string())?;
                let bm = h3_map::bitmap::Bitmap::read(&tag).map_err(|e| e.to_string())?;
                let (w, h, texels) = match hud::sprite_texels(set, &mut pages, &bm, bitmap, p.sequence) {
                    Ok(t) => t,
                    Err(e) => {
                        unshaped.push(format!("{}: its backing: the art did not decode: {e}", p.name));
                        continue;
                    }
                };
                let art = set.main.tag_name(bitmap).unwrap_or("?").to_owned();
                let percent = (unfilled * 100.0).round() as u32;
                let bkey = h3_convert::structure::key(prefix, FourCC(*b"bitm"), &format!("{art}_backing{}_{percent}", p.sequence));
                let c = h3_assets::ramp::baked(w, h, &hud::backing_texels(&texels, unfilled)).map_err(|e| e.to_string())?;
                let b = Built::new_in(Game::Halo3, bkey.clone(), &c.root, &c.raw, Some(h3_convert::objects::SELF_ID), &Refs::new(), None)
                    .map_err(|e| e.to_string())?;
                let o = store.put_built(source, CONVERTER, &b).map_err(|e| e.to_string())?;
                note_variant(variants, &b.tag.key, &o);
                step.tints.add(&o);
                backings.insert((bitmap.0, p.sequence, unfilled.to_bits()), bkey);
            }
            // One copy a glow sprite, its texels as they are: one image the
            // walk colours (`hud::Role::Glow`). Art that does not decode is
            // drawn from the converted bitmap, named.
            for p in plan.pieces.iter().filter(|p| p.role == hud::Role::Glow) {
                let Some(bitmap) = p.bitmap else { continue };
                if glows.contains_key(&(bitmap.0, p.sequence)) {
                    continue;
                }
                let tag = set.main.read_typed(bitmap).map_err(|e| e.to_string())?;
                let bm = h3_map::bitmap::Bitmap::read(&tag).map_err(|e| e.to_string())?;
                let (w, h, texels) = match hud::sprite_texels(set, &mut pages, &bm, bitmap, p.sequence) {
                    Ok(t) => t,
                    Err(e) => {
                        unshaped.push(format!("{}: its glow drawn from the whole bitmap, the art did not decode: {e}", p.name));
                        continue;
                    }
                };
                let art = set.main.tag_name(bitmap).unwrap_or("?").to_owned();
                let gkey = h3_convert::structure::key(prefix, FourCC(*b"bitm"), &format!("{art}_glow{}", p.sequence));
                let c = h3_assets::ramp::baked(w, h, &texels).map_err(|e| e.to_string())?;
                let b = Built::new_in(Game::Halo3, gkey.clone(), &c.root, &c.raw, Some(h3_convert::objects::SELF_ID), &Refs::new(), None)
                    .map_err(|e| e.to_string())?;
                let o = store.put_built(source, CONVERTER, &b).map_err(|e| e.to_string())?;
                note_variant(variants, &b.tag.key, &o);
                step.tints.add(&o);
                glows.insert((bitmap.0, p.sequence), gkey);
            }
            let ramp = |p: &hud::Piece| {
                ramps.get(&(p.bitmap?.0, p.sequence, ramp_shader(p.role) == h3_assets::ramp::Shader::Legacy))
            };
            if scoreboard {
                hud::align_score_rows(&mut plan, |p| ramp(p).map(|(_, h)| *h));
            }
            let (out, skipped) = hud::nhdt(&set.main, &plan, &name, prefix, &shaders, |p, _| {
                if p.role.meter() {
                    ramp(p).map(|(key, _)| key.clone())
                } else if p.role.backing() {
                    let unfilled = hud::unfilled_alpha(&p.render).ok()?;
                    backings.get(&(p.bitmap?.0, p.sequence, unfilled.to_bits())).cloned()
                } else if p.role == hud::Role::Glow {
                    glows.get(&(p.bitmap?.0, p.sequence)).cloned()
                } else {
                    let t = hud::tint(p, &palette).ok()?;
                    let variant = tint_variant(p.role, &t);
                    match half_id(p) {
                        Some(id) => halves.get(&(p.bitmap?.0, p.sequence, variant, id)).cloned(),
                        None => tints.get(&(p.bitmap?.0, p.sequence, variant)).cloned(),
                    }
                }
            })
            .map_err(|e| e.to_string())?;
            plan.losses.extend(skipped);
            plan.losses.extend(unshaped);
            Ok(Some((out.to_store().map_err(|e| e.to_string())?, plan, unit)))
        }));
        match built {
            Ok(Ok(None)) => {}
            Ok(Ok(Some((b, plan, unit)))) => {
                match store.put_built(source, CONVERTER, &b) {
                    Ok(o) => {
                        note_variant(variants, &b.tag.key, &o);
                        step.huds.add(&o);
                    }
                    Err(e) => {
                        report.errors.push((key, e.to_string()));
                        continue;
                    }
                }
                step.losses.extend(plan.losses.iter().map(|l| format!("{name}: {l}")));
                // The scoreboard's owner is the sandbox's multiplayer
                // globals (`scoreboard`), not a tag of the map.
                let owner = if unit {
                    owners(set, "bipd", PLAYER, prefix)
                } else if last(&name).eq_ignore_ascii_case(SCOREBOARD) {
                    Vec::new()
                } else {
                    owners(set, "weap", last(&name), prefix)
                };
                step.pairs.extend(owner.into_iter().map(|o| (o, b.tag.key.clone())));
            }
            Ok(Err(e)) => report.errors.push((key, e)),
            Err(_) => report.errors.push((key, "the conversion panicked".into())),
        }
    }
    report.hud = step;
}

#[cfg(test)]
mod tests {
    use super::*;
    use h3_assets::ramp::Shader;

    #[test]
    fn a_weapon_picture_with_the_same_sprite_and_tint_has_its_own_bitmap_key() {
        let tint = hud::Tint { crosshair: false, colours: [[0.5; 3]; 4], sa: 0.0 };
        let ordinary = tint_variant(hud::Role::Static, &tint);
        assert_eq!(ordinary, hud::tint_name(&tint));
        assert_eq!(tint_variant(hud::Role::WeaponPicture, &tint), format!("{ordinary}_weapon_picture"));
    }

    #[test]
    fn both_score_rows_keep_a_backing_at_zero_without_changing_the_arming_meter() {
        for score in [&hud::retail::PLAYER_SCORE, &hud::retail::OTHER_PLAYER_SCORE] {
            assert_eq!(ramp_shader(hud::Role::Retail(score)), Shader::Legacy);
        }
        assert_eq!(ramp_shader(hud::Role::Retail(&hud::retail::BOMB_DEFUSAL)), Shader::LegacyFilledOnly);
        assert_eq!(ramp_shader(hud::Role::Meter(0)), Shader::Legacy);
    }
}
