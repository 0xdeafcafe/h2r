//! A mix's weapons draw the HUD of the `hud` sandbox's weapon of their
//! role (`weapon.hud` on the role ladder, `crate::facets`; the build's
//! `weap +0x2b0`), on invented tags. No game data.

use std::collections::BTreeSet;

use map::FourCC;
use tags::defs::{Target, Val, decode, default_record, encode};
use tags::repo::{Body, LooseTag, RawRes, Region, TagKey, TagSource};
use vfs::level_map::Mix;

use crate::edit::def_of;
use crate::facets::Rung;
use crate::sandbox::{Sandbox, resolve};
use crate::sandbox_source::SandboxSource;

fn k(group: &[u8; 4], path: &str) -> TagKey {
    TagKey::new(FourCC(*group), path)
}

fn as_ref(key: &TagKey) -> Val {
    Val::Ref { group: key.group.as_u32(), target: Target::Key(key.clone()) }
}

#[derive(Default)]
struct Mem(Vec<LooseTag>);

impl TagSource for Mem {
    fn keys(&self) -> Vec<TagKey> {
        self.0.iter().map(|t| t.key.clone()).collect()
    }
    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        Ok(self.0.iter().find(|t| &t.key == key).cloned())
    }
    fn raw(&mut self, _: &RawRes) -> tags::repo::Result<Vec<u8>> {
        Err(tags::repo::Error::Invalid("no raw".into()))
    }
    fn groups(&self) -> Vec<map::TagGroup> {
        Vec::new()
    }
}

/// A weapon whose HUD is `hud`.
fn weapon(key: &TagKey, hud: &TagKey) -> LooseTag {
    let def = def_of(FourCC(*b"weap")).unwrap();
    let mut rec = default_record(def);
    rec.set("hud", as_ref(hud)).unwrap();
    encode(def, key.clone(), &rec, Region::Metadata).unwrap()
}

fn hud_of(tag: &LooseTag) -> Option<Val> {
    decode(def_of(tag.key.group).unwrap(), tag).unwrap().get("hud").cloned()
}

/// A sandbox whose HUD model is `hud` and whose automatic rifle is `rifle`.
fn sandbox(id: &str, prefix: &str, hud: &str, rifle: &str) -> Sandbox {
    let text = format!(
        "sandbox: {id}\nname: {id}\nprefix: '{prefix}'\nhealth: halo2\nhud: {hud}\nplayer:\n  \
         multiplayer: {{ group: bipd, path: '{prefix}unit' }}\n  campaign: {{ group: bipd, path: '{prefix}unit' }}\n\
         roles:\n  weapon.rifle.automatic: {{ group: weap, path: '{rifle}' }}\n"
    );
    Sandbox::parse(&format!("{id}.sandbox.yaml"), &text).unwrap()
}

fn mix(hud: &str, weapons: &str) -> Mix {
    Mix {
        campaign_overrides: Default::default(),
        multiplayer_characters: None,
        hud: hud.into(),
        weapons: weapons.into(),
        vehicles: hud.into(),
        bipeds: hud.into(),
        characters: hud.into(),
        gameplay: hud.into(),
        physics: hud.into(),
        campaign: hud.into(),
    }
}

#[test]
fn campaign_starting_weapons_follow_the_sandbox_without_moving_profiles() {
    let scnr = k(b"scnr", r"levels\test\test");
    let matg = k(b"matg", r"globals\globals");
    let smg = k(b"weap", r"rifle\smg");
    let ar = k(b"weap", r"b\rifle\ar");
    let def = def_of(scnr.group).unwrap();
    let mut scenario = default_record(def);
    scenario.set("scenario_type", Val::Int(0)).unwrap();
    let mut primary = default_record(def.child("player_starting_profiles").unwrap());
    let mut secondary = primary.clone();
    primary.set("primary_weapon", as_ref(&ar)).unwrap();
    primary.set("rounds_loaded", Val::Int(32)).unwrap();
    secondary.set("secondary_weapon", as_ref(&ar)).unwrap();
    secondary.set("rounds_total_2", Val::Int(90)).unwrap();
    scenario.set("player_starting_profiles", Val::Block(vec![primary, secondary])).unwrap();
    let tag = encode(def, scnr.clone(), &scenario, Region::Metadata).unwrap();
    let held = BTreeSet::from([smg.clone(), ar.clone(), k(b"bipd", "unit"), k(b"bipd", r"b\unit")]);
    let aa = sandbox("aa", "", "halo2", &smg.path);
    let bb = sandbox("bb", r"b\", "halo1", &ar.path);
    let mut unarmed = aa.clone();
    unarmed.roles.insert("weapon.rifle.automatic".into(), crate::sandbox::Row::None);
    // Dropping a populated slot clears the target and retains its group.
    // An unused slot still has the all-ones group from the default record.
    let empty = Val::Ref { group: ar.group.as_u32(), target: Target::Null };
    for (other, target, expected) in [(aa.clone(), "aa", as_ref(&smg)), (aa, "bb", as_ref(&ar)), (unarmed, "aa", empty)] {
        let set = resolve(vec![other, bb.clone()], &held).unwrap();
        let mut source = SandboxSource::new(Mem(vec![tag.clone()]), set, target, scnr.clone(), matg.clone()).unwrap();
        let built = decode(def, &source.read(&scnr).unwrap().unwrap()).unwrap();
        let mut want = scenario.clone();
        want.set("player_starting_profiles[0].primary_weapon", expected.clone()).unwrap();
        want.set("player_starting_profiles[1].secondary_weapon", expected).unwrap();
        assert_eq!(built.get("player_starting_profiles"), want.get("player_starting_profiles"));
    }
}

#[test]
fn a_mixed_weapon_takes_the_hud_sandboxs_weapon_hud() {
    let (smg, smg_hud) = (k(b"weap", r"rifle\smg"), k(b"nhdt", r"ui\hud\smg"));
    let (ar, ar_hud) = (k(b"weap", r"b\rifle\ar"), k(b"nhdt", r"b\rifle\ar_h1_weapon_hud"));
    let tags = vec![
        weapon(&smg, &smg_hud),
        weapon(&ar, &ar_hud),
        LooseTag { key: k(b"bipd", "unit"), body: Body::Tree(Default::default()) },
        LooseTag { key: k(b"bipd", r"b\unit"), body: Body::Tree(Default::default()) },
    ];
    let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    let set = vec![sandbox("aa", "", "halo2", &smg.path), sandbox("bb", r"b\", "halo1", &ar.path)];
    let scnr = k(b"scnr", r"levels\test\test");
    let matg = k(b"matg", r"globals\globals");

    // bb's weapons under aa's HUD: the rifle draws aa's SMG panel.
    let mut r = resolve(set.clone(), &held).unwrap();
    let m = mix("aa", "bb");
    r.add_mix(&m).unwrap();
    let mut src = SandboxSource::new(Mem(tags.clone()), r, &m.id(), scnr.clone(), matg.clone()).unwrap();
    assert_eq!(hud_of(&src.read(&ar).unwrap().unwrap()), Some(as_ref(&smg_hud)));
    assert_eq!(filled(&src), 1);
    let fill = &src.applied().fills[0];
    assert_eq!((fill.object.clone(), fill.rung, fill.donor.clone()), (ar.clone(), Rung::Role, Some(smg.clone())));
    // The HUD sandbox's own weapon is as stored.
    assert_eq!(hud_of(&src.read(&smg).unwrap().unwrap()), Some(as_ref(&smg_hud)));
    assert_eq!(filled(&src), 1);

    // One sandbox: every weapon keeps its own HUD.
    let r = resolve(set, &held).unwrap();
    let mut src = SandboxSource::new(Mem(tags.clone()), r, "bb", scnr.clone(), matg.clone()).unwrap();
    assert_eq!(hud_of(&src.read(&ar).unwrap().unwrap()), Some(as_ref(&ar_hud)));
    assert_eq!(filled(&src), 0);

    // Two sandboxes of one HUD model: the weapon is at home under either
    // (rung 1) and keeps its own.
    let same = vec![sandbox("aa", "", "halo2", &smg.path), sandbox("bb", r"b\", "halo2", &ar.path)];
    let mut r = resolve(same, &held).unwrap();
    r.add_mix(&m).unwrap();
    let mut src = SandboxSource::new(Mem(tags), r, &m.id(), scnr, matg).unwrap();
    assert_eq!(hud_of(&src.read(&ar).unwrap().unwrap()), Some(as_ref(&ar_hud)));
    assert_eq!(filled(&src), 0);
}

/// The `weapon.hud` fills the build wrote.
fn filled(src: &SandboxSource<Mem>) -> usize {
    src.applied().fills.iter().filter(|f| f.facet == "weapon.hud").count()
}

/// A weapon with a HUD and the pickup and swap prompt strings `pickup`
/// and `swap` (empty: none).
fn weapon_with_prompts(key: &TagKey, hud: &TagKey, pickup: &str, swap: &str) -> LooseTag {
    use tags::defs::Str;
    let def = def_of(FourCC(*b"weap")).unwrap();
    let mut rec = default_record(def);
    rec.set("hud", as_ref(hud)).unwrap();
    for (field, text) in [("pickup_message", pickup), ("swap_message", swap)] {
        let s = if text.is_empty() { Str::Null } else { Str::Text(text.into()) };
        rec.set(&format!("item.{field}"), Val::String(s)).unwrap();
    }
    encode(def, key.clone(), &rec, Region::Metadata).unwrap()
}

fn prompts_of(tag: &LooseTag) -> (Option<Val>, Option<Val>) {
    let rec = decode(def_of(tag.key.group).unwrap(), tag).unwrap();
    (rec.at("item.pickup_message").cloned(), rec.at("item.swap_message").cloned())
}

fn text(s: &str) -> Option<Val> {
    use tags::defs::Str;
    Some(Val::String(if s.is_empty() { Str::Null } else { Str::Text(s.into()) }))
}

/// A Halo 1 weapon (its prompts name rows of its level's own `hmt `) and a
/// Halo 3 weapon (no prompts) under Halo 2's HUD draw the prompt rows of
/// the HUD sandbox's weapon of their role, which Halo 2's HUD globals
/// carry; under their own HUD model they keep theirs.
#[test]
fn a_mixed_weapons_prompts_are_the_hud_sandboxs_weapons() {
    let (smg, smg_hud) = (k(b"weap", r"rifle\smg"), k(b"nhdt", r"ui\hud\smg"));
    let (h1, h1_hud) = (k(b"weap", r"h1\rifle\ar"), k(b"nhdt", r"h1\ar_hud"));
    let (h3, h3_hud) = (k(b"weap", r"h3\rifle\ar"), k(b"nhdt", r"h3\ar_hud"));
    let tags = vec![
        weapon_with_prompts(&smg, &smg_hud, "pick_up_smg", "swap_smg"),
        weapon_with_prompts(&h1, &h1_hud, "h1_pickup_route", "h1_swap_route"),
        weapon_with_prompts(&h3, &h3_hud, "", ""),
        LooseTag { key: k(b"bipd", "unit"), body: Body::Tree(Default::default()) },
        LooseTag { key: k(b"bipd", r"h1\unit"), body: Body::Tree(Default::default()) },
        LooseTag { key: k(b"bipd", r"h3\unit"), body: Body::Tree(Default::default()) },
    ];
    let held: BTreeSet<TagKey> = tags.iter().map(|t| t.key.clone()).collect();
    let scnr = k(b"scnr", r"levels\test\test");
    let matg = k(b"matg", r"globals\globals");

    for (other, prefix, weapon_key, hud_model) in
        [("h1", r"h1\", &h1, "halo1"), ("h3", r"h3\", &h3, "halo3")]
    {
        let rifle = weapon_key.path.clone();
        let set = vec![sandbox("aa", "", "halo2", &smg.path), sandbox(other, prefix, hud_model, &rifle)];
        // The other game's weapon under Halo 2's HUD: the SMG's rows.
        let mut r = resolve(set.clone(), &held).unwrap();
        let m = mix("aa", other);
        r.add_mix(&m).unwrap();
        let mut src = SandboxSource::new(Mem(tags.clone()), r, &m.id(), scnr.clone(), matg.clone()).unwrap();
        assert_eq!(
            prompts_of(&src.read(weapon_key).unwrap().unwrap()),
            (text("pick_up_smg"), text("swap_smg")),
            "{other}"
        );
        assert_eq!(filled(&src), 1);
        // Halo 2's own weapon is as stored.
        assert_eq!(prompts_of(&src.read(&smg).unwrap().unwrap()), (text("pick_up_smg"), text("swap_smg")));

        // Under its own sandbox the weapon keeps its prompts.
        let r = resolve(set, &held).unwrap();
        let mut src = SandboxSource::new(Mem(tags.clone()), r, other, scnr.clone(), matg.clone()).unwrap();
        let own = src.read(weapon_key).unwrap().unwrap();
        let want = if other == "h1" { (text("h1_pickup_route"), text("h1_swap_route")) } else { (text(""), text("")) };
        assert_eq!(prompts_of(&own), want, "{other}");
        assert_eq!(filled(&src), 0);
    }
}

/// Ranked characters carry a private biped with a shared model. Rebinding
/// the body must leave the script key, rank progression and tuning intact.
#[test]
fn campaign_character_variants_keep_their_identity_and_swap_only_the_unit() {
    use crate::sandbox::CharRow;
    use crate::sandbox_globals as sheets;
    let scnr = k(b"scnr", r"levels\test\test");
    let matg = k(b"matg", r"globals\globals");
    let character = k(b"char", r"b\officer");
    let variant = k(b"bipd", r"b\blue");
    let base = k(b"bipd", r"b\guard");
    let body = k(b"bipd", "guard");
    let rank = k(b"char", r"b\captain");
    let def = def_of(character.group).unwrap();
    let mut record = default_record(def);
    record.set("unit", as_ref(&variant)).unwrap();
    record.set("major", as_ref(&rank)).unwrap();
    let actor = encode(def, character.clone(), &record, Region::Metadata).unwrap();
    let mut tree = tags::repo::Tree::default();
    let mut node = tags::repo::Node { bytes: vec![0; 0x40], count: 1, size: 0x40, ..Default::default() };
    sheets::set_ref(&mut node, 0x34, Some(&k(b"hlmt", &base.path)));
    tree.nodes.push(node);
    let private = LooseTag { key: variant.clone(), body: Body::Tree(tree) };
    let mut aa = sandbox("aa", "", "halo2", "rifle");
    let mut bb = sandbox("bb", r"b\", "halo1", r"b\rifle");
    aa.characters.insert("guard".into(), CharRow::Pair { biped: body.clone(), char: None, keep_if_missing: false });
    bb.characters.insert("guard".into(), CharRow::Pair { biped: base.clone(), char: None, keep_if_missing: false });
    let held = BTreeSet::from([base, body.clone(), k(b"bipd", "unit"), k(b"bipd", r"b\unit"),
        k(b"weap", "rifle"), k(b"weap", r"b\rifle")]);
    for (player, cast, expected) in [("aa", "bb", &variant), ("bb", "aa", &body)] {
        let mut set = resolve(vec![aa.clone(), bb.clone()], &held).unwrap();
        let m = Mix { characters: cast.into(), ..Mix::uniform(player) }.for_campaign();
        set.add_mix(&m).unwrap();
        let mut source = SandboxSource::new(Mem(vec![actor.clone(), private.clone()]), set, &m.id(), scnr.clone(), matg.clone()).unwrap();
        let result = source.read(&character).unwrap().unwrap();
        assert_eq!(result.key, character);
        let mut want = actor.clone();
        let Body::Tree(ref mut t) = want.body else { panic!("character tree") };
        sheets::set_ref(&mut t.nodes[0], 0xc, Some(expected));
        assert_eq!(result.body, want.body);
        assert_eq!(source.applied().characters, usize::from(cast == "aa"));
    }
}
