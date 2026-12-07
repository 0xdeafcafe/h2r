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
        hud: hud.into(),
        weapons: weapons.into(),
        vehicles: hud.into(),
        bipeds: hud.into(),
        gameplay: hud.into(),
        campaign: hud.into(),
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
