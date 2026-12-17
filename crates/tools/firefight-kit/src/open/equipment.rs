//! Optional campaign equipment. Keep a complete group or retry with the
//! original set. In particular a tower needs both machines, and the sniper
//! needs its own class and its weapon. A loose tag name alone never enables it.
use super::{FourCC, Map, Result, TagQuery, ensure};
use std::io::Cursor;

pub(crate) const SNIPER: (&str, &str, &str, firefight::Faction) = (
    "jackal_sniper",
    r"objects\characters\jackal\ai\jackal_sniper",
    r"objects\characters\jackal\jackal",
    firefight::Faction::Covenant,
);
pub(crate) const BEAM: &str = r"objects\weapons\rifle\beam_rifle\beam_rifle";

#[derive(Clone, Copy, Debug)]
pub struct Equipment {
    pub name: &'static str,
    pub donor: &'static str,
    pub roots: &'static [(FourCC, &'static str)],
}

// Preferred first. Use the same Outskirts variant as the four actors.
// The opening effect comes from the same donor as the resupply capsule.
pub const EQUIPMENT: &[Equipment] = &[
    Equipment {
        name: "cargo",
        donor: super::CAMPAIGN_DONOR,
        roots: &[(
            FourCC(*b"bloc"),
            r"objects\gear\covenant\military\crate_space\crate_space",
        )],
    },
    Equipment {
        name: "plasma_turret",
        donor: super::CAMPAIGN_DONOR,
        roots: &[(
            FourCC(*b"vehi"),
            r"objects\vehicles\c_turret_ap\c_turret_ap",
        )],
    },
    Equipment {
        name: SNIPER.0,
        donor: super::CAMPAIGN_DONOR,
        roots: &[(FourCC(*b"char"), SNIPER.1), (FourCC(*b"weap"), BEAM)],
    },
    Equipment {
        name: "shadow",
        donor: super::CAMPAIGN_DONOR,
        roots: &[(FourCC(*b"vehi"), r"objects\vehicles\creep\creep")],
    },
    Equipment {
        name: "watchtower",
        donor: super::CAMPAIGN_DONOR,
        roots: &[
            (
                FourCC(*b"mach"),
                r"scenarios\objects\covenant\military\cov_watchtower\cov_watchtower_base\cov_watchtower_base",
            ),
            (
                FourCC(*b"mach"),
                r"scenarios\objects\covenant\military\cov_watchtower\cov_watchtower_pod\cov_watchtower_pod",
            ),
            (
                FourCC(*b"scen"),
                r"scenarios\objects\covenant\military\cov_watchtower\base_cap\base_cap",
            ),
        ],
    },
    Equipment {
        name: "cargo_a",
        donor: super::CAMPAIGN_DONOR,
        roots: &[(
            FourCC(*b"bloc"),
            r"objects\gear\covenant\military\crate_space_a\crate_space_a",
        )],
    },
    // Scenery only. Never copy a structure BSP, scenario or cinematic script.
    Equipment {
        name: "capital_ship",
        donor: super::CAMPAIGN_DONOR,
        roots: &[(
            FourCC(*b"scen"),
            r"scenarios\objects\covenant\military\capital_ship\capital_ship",
        )],
    },
    Equipment {
        name: "slipspace",
        donor: super::SUPPLY_DONOR,
        roots: &[
            (FourCC(*b"scen"), r"effects\cinematics\05\slipspace_open"),
            (FourCC(*b"effe"), r"effects\cinematics\05\slipspace_open"),
        ],
    },
];

#[derive(Debug)]
pub(crate) struct Omitted(pub &'static str, pub String);

impl std::fmt::Display for Omitted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.0, self.1)
    }
}
impl std::error::Error for Omitted {}

/// Outskirts' Shadow carries the Ghost in its cargo model variant. Change
/// only the freshly transplanted vehicle's obje.default_variant string
/// relocation. Never modify a source tag or an unrelated pinned vehicle.
pub(crate) fn cargo_variant(set: &mut map::build::TagSet, id: map::TagId) -> Result<()> {
    use map::build::{FixupKind, TagPayload};
    let has_variant = set
        .find(FourCC(*b"hlmt"), r"objects\vehicles\creep\creep")
        .and_then(|id| set.tag(id))
        .is_some_and(|t| match &t.payload {
            TagPayload::Built(model) => model.fixups.iter().any(|f| {
                f.offset == 0x50
                    && matches!(&f.kind, FixupKind::Block { child, .. }
                    if child.fixups.iter().any(|v| v.offset % 0x38 == 0
                        && matches!(&v.kind,FixupKind::StringId(s) if s == "cargo")))
            }),
            _ => false,
        });
    ensure!(has_variant, "Shadow has no cargo model");
    let Some(TagPayload::Built(vehicle)) = set.tag_mut(id).map(|t| &mut t.payload) else {
        anyhow::bail!("Shadow needs a transplanted vehicle");
    };
    let Some(FixupKind::StringId(variant)) = vehicle
        .fixups
        .iter_mut()
        .find(|f| f.offset == 0x30)
        .map(|f| &mut f.kind)
    else {
        anyhow::bail!("Shadow has no default variant field");
    };
    *variant = "cargo".into();
    Ok(())
}

/// Inspect the packed file, including on a cache hit. The supply crate has
/// its own donor so it does not participate in the Outskirts fit order.
pub fn inventory(bytes: &[u8]) -> Result<Vec<&'static str>> {
    let map = Map::from_reader(Cursor::new(bytes))?;
    let has = |group, path| {
        map.tag(TagQuery::NameInGroup(path, group))
            .is_ok_and(|t| t.location.is_some())
    };
    let mut names: Vec<_> = EQUIPMENT
        .iter()
        .filter(|e| e.roots.iter().all(|&(g, p)| has(g, p)))
        .map(|e| e.name)
        .collect();
    if has(FourCC(*b"bloc"), super::SUPPLY_CRATE) {
        names.push("supply");
    }
    Ok(names)
}

pub(super) fn check_weapon(map: &mut Map<Cursor<&[u8]>>, row: i16, path: &str) -> Result<()> {
    let weapon = map.tag(TagQuery::NameInGroup(path, FourCC(*b"weap")))?.id;
    let id = map
        .scenario()
        .ok_or_else(|| anyhow::anyhow!("missing scenario"))?
        .id;
    let root = map.read_tag_bytes(id)?;
    let weapons =
        scenario_edit::scene::metadata_block(map, &root, 0x98, h1_campaign::scenario::PALETTE)?;
    ensure!(
        weapons
            .get(usize::try_from(row)?)
            .is_some_and(|r| r[4..8] == weapon.0.to_le_bytes()),
        "class weapon palette row {row} does not carry {path}"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::build::{Block, TagPayload};

    #[test]
    fn shadow_uses_the_cargo_variant_only_when_the_model_defines_it() {
        let mut set = crate::testkit::court_set(false);
        for group in [*b"hlmt", *b"vehi"] {
            set.add_group(FourCC(group), None, None);
        }
        let path = r"objects\vehicles\creep\creep";
        let mut body = Block::zeroed(0x40);
        body.string_id(0x30, "default");
        let id = set
            .add_tag(FourCC(*b"vehi"), path, TagPayload::Built(body))
            .unwrap();
        assert!(cargo_variant(&mut set, id).is_err());
        let mut variants = Block::zeroed(2 * 0x38);
        variants.string_id(0, "default").string_id(0x38, "cargo");
        let mut model = Block::zeroed(0x58);
        model.block(0x50, 2, variants);
        set.add_tag(FourCC(*b"hlmt"), path, TagPayload::Built(model))
            .unwrap();
        cargo_variant(&mut set, id).unwrap();
        let bytes = set.build().unwrap().0;
        let mut map = Map::from_reader(Cursor::new(&bytes)).unwrap();
        let data = map.read_tag_bytes(id).unwrap();
        let key = u32::from_le_bytes(data[0x30..0x34].try_into().unwrap());
        assert_eq!(
            map.strings()[(key & 0x00ff_ffff) as usize].as_deref(),
            Some("cargo")
        );
        assert_eq!(inventory(&bytes).unwrap(), ["shadow"]);
    }

    #[test]
    fn tower_and_slipspace_need_all_roots_in_the_correct_groups() {
        let mut set = crate::testkit::court_set(false);
        for group in [*b"mach", *b"scen", *b"effe"] {
            set.add_group(FourCC(group), None, None);
        }
        for (name, count) in [("watchtower", 3), ("slipspace", 2)] {
            let item = EQUIPMENT.iter().find(|e| e.name == name).unwrap();
            assert_eq!(item.roots.len(), count);
            for (i, &(group, path)) in item.roots.iter().enumerate() {
                set.add_tag(group, path, TagPayload::Built(Block::zeroed(4)))
                    .unwrap();
                let found = inventory(&set.clone().build().unwrap().0).unwrap();
                assert_eq!(found.contains(&name), i + 1 == count);
            }
        }
    }
}
