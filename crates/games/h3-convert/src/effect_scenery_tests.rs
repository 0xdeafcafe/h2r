//! Tests: effect scenery on an invented Halo 3 `efsc`, and (ignored)
//! Guardian's (`$H3_ISO`).

use map::FourCC;
use map::build::FixupKind;
use tags::repo::TagKey;

use super::*;

const CANNON: &str = "levels\\multi\\guardian\\fx\\mancannon\\mancannon";

fn cannon() -> Source {
    Source {
        key: TagKey::new(FourCC(*b"efsc"), format!("halo3\\{CANNON}")),
        bounding_radius: 1.0,
        bounding_offset: [0.0, 0.0, 0.5],
        effects: vec![(
            Attachment { group: "effe".into(), path: CANNON.into(), marker: "marker".into() },
            H3Id::new(0, 1),
        )],
        losses: Vec::new(),
    }
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

#[test]
fn an_effect_scenery_attaches_its_converted_effect_to_a_scenery_with_no_model() {
    let effect = TagKey::new(FourCC(*b"effe"), format!("halo3\\{CANNON}"));
    let c = convert(&cannon(), &[Some(effect.clone())]).unwrap();
    let root = &c.out.root;
    assert_eq!(c.out.key, TagKey::new(FourCC(*b"scen"), format!("halo3\\{CANNON}")));
    assert_eq!(u16::from_le_bytes([root.bytes[0], root.bytes[1]]), 6, "object type: scenery");
    assert_eq!(f32_at(&root.bytes, 4), 1.0);
    assert_eq!(f32_at(&root.bytes, 0x10), 0.5, "bounding offset z");
    // The attachments block (obje +0x94): one element naming the effect.
    let (count, child) = root
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Block { count, child } if f.offset == 0x94 => Some((*count, child)),
            _ => None,
        })
        .expect("an attachments block");
    assert_eq!(count, 1);
    let named: Vec<_> = child
        .fixups
        .iter()
        .filter_map(|f| match f.kind {
            FixupKind::TagRef(id) if f.offset == 0 => c.out.refs.key(id).cloned(),
            _ => None,
        })
        .collect();
    assert_eq!(named, [effect]);
    assert_eq!(i16::from_le_bytes([child.bytes[0xc], child.bytes[0xd]]), -1, "no change colour");
    let lines = c.losses.join("\n");
    assert!(lines.contains("marker \"marker\""), "{lines}");
}

#[test]
fn an_effect_with_no_part_halo_2_plays_is_named_and_none_left_is_refused() {
    let e = convert(&cannon(), &[None]).unwrap_err().to_string();
    assert!(e.contains("would play nothing"), "{e}");
    let mut s = cannon();
    s.losses.push("attachment ligh fx\\glow: only effects are attached".into());
    s.effects.push((Attachment { group: "effe".into(), path: "fx\\dud".into(), marker: String::new() }, H3Id::new(0, 2)));
    let kept = TagKey::new(FourCC(*b"effe"), format!("halo3\\{CANNON}"));
    let c = convert(&s, &[Some(kept), None]).unwrap();
    let lines = c.losses.join("\n");
    assert!(lines.contains("attachment ligh fx\\glow"), "{lines}");
    assert!(lines.contains("effect fx\\dud: has no part Halo 2 plays"), "{lines}");
}

/// Guardian's two effect scenery (`mancannon`, `holy_light_lift`) each hold
/// one `effe` attachment of their own path at the marker `marker`, over the
/// null object model (docs/games/h3/notes/2026-12-11-beam-effect-scenery-evidence.md).
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_s_effect_scenery_each_attach_their_effect() {
    let Some(iso) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let mut set = h3_map::disc::open_set(|| std::fs::File::open(&iso).map(std::io::BufReader::new), "guardian").unwrap();
    let id = set.main.singleton(h3_map::FourCc::new("scnr").unwrap()).unwrap();
    let path = set.main.tag_name(id).unwrap().to_owned();
    let scnr = set.main.read_typed(id).unwrap();
    let src = crate::scenario::read(&set.main, &scnr.root, &path).unwrap();
    let palette: std::collections::BTreeSet<_> =
        src.placements.iter().filter(|p| p.block == "effect_scenery").filter_map(|p| p.object.clone()).collect();
    assert!(!palette.is_empty(), "Guardian places effect scenery");
    for o in palette {
        let id = set.main.find_tag(&o.path, h3_map::FourCc::new("efsc").unwrap()).unwrap();
        let s = read(&mut set.main, id, "halo3\\").unwrap();
        assert_eq!(s.effects.len(), 1, "{}", o.path);
        assert_eq!(s.effects[0].0.path, o.path);
        assert_eq!(s.effects[0].0.marker, "marker");
        assert!(s.losses.is_empty(), "{}: {:?}", o.path, s.losses);
    }
}
